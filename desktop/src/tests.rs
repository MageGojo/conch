use super::*;
use nsh_core::{ApproxTextEngine, EventKind, EventPayload, MountBatch, MountItem, NodeId};
use nsh_engine::{Engine, EngineConfig, MountSink};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

#[derive(Default)]
struct Scene {
    keys: Arc<nsh_core::keymap::Keymap>,
    ids: HashMap<NodeId, String>,
    parents: HashMap<NodeId, NodeId>,
    menus: std::collections::HashSet<NodeId>,
    heights: HashMap<NodeId, f32>,
    expanded: HashMap<NodeId, bool>,
    transitions: usize,
    texts: HashMap<NodeId, String>,
    colors: HashMap<NodeId, u32>,
    scrolls: HashMap<NodeId, bool>,
    content_height: HashMap<NodeId, f32>,
    errors: Vec<String>,
}
struct Sink(Arc<Mutex<Scene>>);

impl MountSink for Sink {
    fn submit(&self, batch: MountBatch) {
        let mut s = self.0.lock().unwrap();
        for item in batch.items {
            match item {
                MountItem::Keymap(keys) => s.keys = keys,
                MountItem::Insert { parent, child, .. } => {
                    s.parents.insert(child, parent);
                }
                MountItem::Remove { id } => {
                    s.parents.remove(&id);
                }
                MountItem::Events { id, events } => {
                    if events.contains(EventKind::ContextMenu) {
                        s.menus.insert(id);
                    } else {
                        s.menus.remove(&id);
                    }
                }
                MountItem::Text { id, text, .. } => {
                    s.texts.insert(id, text.text.clone());
                }
                MountItem::Frame { id, frame } => {
                    s.heights.insert(id, frame.size.height.0);
                }
                MountItem::LayoutAnimation(layout) => {
                    if layout.update.is_some_and(|t| t.run_ms() > 0.) {
                        s.transitions += 1;
                    }
                }
                MountItem::ViewProps { id, props } => {
                    if let Some(expanded) = props.accessibility.state.expanded {
                        s.expanded.insert(id, expanded);
                    }
                    if let Some(key) = props.test_id {
                        s.ids.insert(id, key.to_string());
                    }
                }
                MountItem::ViewStyle { id, style } => {
                    s.colors.insert(id, style.background_color.0);
                }
                MountItem::ScrollContent { id, size } => {
                    s.content_height.insert(id, size.height.0);
                }
                MountItem::ScrollConfig { id, .. } => {
                    s.scrolls.entry(id).or_insert(false);
                }
                MountItem::ScrollBehavior { id, behavior } => {
                    s.scrolls.insert(id, behavior.smooth_wheel);
                }
                MountItem::Delete { id } => {
                    s.heights.remove(&id);
                    s.expanded.remove(&id);
                    s.scrolls.remove(&id);
                    s.content_height.remove(&id);
                    s.parents.remove(&id);
                    s.menus.remove(&id);
                    s.ids.remove(&id);
                    s.texts.remove(&id);
                    s.colors.remove(&id);
                }
                _ => {}
            }
        }
    }
    fn report_error(&self, message: &str) {
        self.0.lock().unwrap().errors.push(message.to_string());
    }
}

struct Preview {
    scene: Arc<Mutex<Scene>>,
    engine: Engine,
    settings: mpsc::Receiver<Value>,
    pty: mpsc::Receiver<(Value, nsh_engine::HostSender)>,
    executed: mpsc::Receiver<Value>,
    removed: mpsc::Receiver<Value>,
    disconnected: mpsc::Receiver<Value>,
    edits: mpsc::Receiver<Value>,
    layout_writes: mpsc::Receiver<Value>,
    saved: mpsc::Receiver<Value>,
}

impl Preview {
    fn new(theme: &str, width: f32) -> Self {
        Self::with_rows(theme, width, 0)
    }

    fn with_rows(theme: &str, width: f32, extra: usize) -> Self {
        Self::mock(theme, width, extra, false)
    }

    fn mock(theme: &str, width: f32, extra: usize, idle: bool) -> Self {
        let channel = HostChannel::new();
        let (tx, settings) = mpsc::channel();
        channel.set_params(serde_json::Map::from_iter([
            (
                "preferences".into(),
                json!({"seconds":5,"font":16,"autoMcp":false,"theme":theme}),
            ),
            ("terminal".into(), crate::terminal::params()),
        ]));
        let (layout_tx, layout_writes) = mpsc::channel();
        channel.handle("graphLayout", move |c| {
            if c.data()["action"] != "load" {
                layout_tx.send(c.data().clone()).unwrap();
            }
            c.resolve(json!({}))
        });
        let (edit_tx, edits) = mpsc::channel();
        let service_tx = edit_tx.clone();
        channel.handle("services",move |c|{
            let data=c.data().clone();
            let check=data["action"]=="check";
            let kind=data["kind"].as_str().unwrap();
            let state=match data["action"].as_str(){
                Some("install")=>"installed",Some("check")=>"deploy",_=>"preview"
            };
            let report=json!({"commands":[["连接",format!("fixture command: {kind}")]], "detail":"fixture plan",
                "platform":"Linux / arm64","bytes":3155000,"sha":"a".repeat(64),
                "removal":(state=="installed").then_some("b".repeat(64)),
                "uninstall":(state=="installed").then_some("fixture uninstall"),
                "approval":check.then_some("a".repeat(64)), "steps":["install fixture"],"install":"fixture install", "running":false,"state":state});
            service_tx.send(data).unwrap();
            c.resolve(report)
        });
        for command in ["group", "git"] {
            let tx = edit_tx.clone();
            channel.handle(command, move |c| {
                tx.send(c.data().clone()).unwrap();
                c.resolve(json!("OK"));
            });
        }
        channel.handle("office", |c| c.resolve(json!({"running":false})));
        channel.handle("topology", move |c| c.resolve(if idle {
            json!({"state":{},"routes":[],"files":{}})
        } else {
            json!({"state":{"test":"active","phone":"failed"},"routes":[{"id":"test","listen":9012,"destination":"localhost","port":22}],"files":{"test":1}})
        }));
        let (pty_tx, pty) = mpsc::channel();
        channel.handle("pty", move |c| {
            if matches!(c.data()["action"].as_str(), Some("input" | "screen")) {
                let _ = pty_tx.send((c.data().clone(), c.sender()));
            }
            let answer = match c.data()["action"].as_str() {
                Some("open") => json!(1),
                Some("screen") => json!({"lines":["PTY ready"],"closed":false,"revision":1}),
                _ => Value::Null,
            };
            c.resolve(answer)
        });
        channel.handle("commandHistory", |c| c.resolve(json!([])));
        channel.handle("terminalPlatform", |c| c.resolve(json!("ios")));
        channel.handle("settings", move |mut c| {
            let data = c.take_data();
            tx.send(data.clone()).unwrap();
            c.resolve(data)
        });
        let mut profiles = vec![
            json!({"connection_id":"test","name":"Fixture","username":"dev","folder":"Lab","host":"sample","protocol":"SSH","tags":[],"port":22,"connected":!idle}),
            json!({"connection_id":"phone","name":"Phone","username":"dev","folder":"Devices","host":"mobile","protocol":"SSH","tags":["ios"],"port":22}),
        ];
        for i in 0..extra {
            profiles.push(json!({"connection_id":format!("fixture-{i}"),"name":format!("Row {i}"),"username":"test","folder":"Lab","host":"sample","protocol":"SSH","tags":[],"port":22}));
        }
        let profiles = Arc::new(Mutex::new(profiles));
        let source = profiles.clone();
        channel.handle("connections", move |c| {
            c.resolve(json!(*source.lock().unwrap()))
        });
        channel.handle("processes", |c| {
            c.resolve(json!([{"cpu":4,"memory":2,"name":"sample"}]))
        });
        channel.handle("stats", |c| {
            c.resolve(json!({"os":"Sample","cpu":3,"memory":30,"disk":50,"cores":4,"volumes":[]}))
        });
        channel.handle("pickLocal", |c| {
            let path = if c.data()["kind"] == "file" {
                "/fixture/agent"
            } else {
                "/fixture/work"
            };
            c.resolve(json!(path));
        });
        let inbound = Mutex::new(false);
        let acp_saved = Mutex::new(false);
        let agent_tx = edit_tx.clone();
        channel.handle("acp", move |c| {
            let req = c.data();
            let mut enabled = inbound.lock().unwrap();
            let op = req["action"].as_str().unwrap_or("");
            let mut saved = acp_saved.lock().unwrap();
            if ["start", "stop", "approve", "deny", "revoke"].contains(&op) {
                agent_tx.send(req.clone()).unwrap();
            }
            if op == "start" {
                *enabled = true;
                *saved = *saved || req["grant"]["minutes"] == 0;
            }
            if op == "revoke" {
                *saved = false;
            }
            if op == "stop" || op == "revoke" {
                *enabled = false;
            }
            let answer = if op == "activity" {
                json!({"rows":[]})
            } else {
                json!({"running":*enabled,"saved":*saved,"tools":[],"pending":[],"revision":1})
            };
            c.resolve(answer);
        });
        for method in ["importPlan", "importRun", "importCancel"] {
            let drop_tx = edit_tx.clone();
            channel.handle(method, move |c| {
                let mut data = c.data().clone();
                data["method"] = json!(method);
                drop_tx.send(data).unwrap();
                c.resolve(json!({"ticket":77,"files":2,"folders":1,"bytes":14,"names":["demo"]}));
            });
        }
        let live = Mutex::new(false);
        let mcp_saved = Mutex::new(false);
        let seen = Mutex::new(true);
        channel.handle("mcp",move |c|{
            let mut running=live.lock().unwrap();
            let mut available=seen.lock().unwrap();
            let fixture=json!({"id":7,"time":1800000000,"tool":"ssh_exec","target":"test","client":"fixture-agent","status":"ok","ms":24});
            let result=match c.data()["action"].as_str().unwrap_or("") {
                "activity"=>json!({"rows":if *available {vec![fixture]}else{vec![]}}),
                "record"=>json!({"id":7,"request":"demo command","response":"demo output","status":"ok"}),
                "clear"=>{*available=false;json!({"rows":[]})}
                "audit"=>json!([{"id":8,"time":1800000000,"tool":"ssh_sessions_list","client":"archive","target":"hash","status":"ok"}]),
                op=>{
                    let mut saved=mcp_saved.lock().unwrap();
                    if op=="start"{
                        assert!(c.data()["grant"]["targets"].is_null());
                        *running=true;*saved=*saved||c.data()["grant"]["minutes"]==0;
                    }
                    if op=="stop"||op=="revoke"{*running=false;}
                    if op=="revoke"{*saved=false;}
                    json!({"running":*running,"saved":*saved,"url":"test","revision":if *available{1}else{2},"tools":r_shell_core::mcp::RShellMcpServer::tool_catalog()})
                }
            };
            c.resolve(result)
        });
        channel.handle("list", move |c| {
            let mut files = vec![
                json!({"name":"document.txt","mode":"rw","size":1024}),
                json!({"name":"temp folder","dir":true,"mode":"rw","size":0}),
            ];
            for i in 0..extra {
                files.push(json!({"name":format!("item-{i:04}.txt"), "mode":"rw","size":i}));
            }
            c.resolve(json!({"root":"/","files":files}))
        });
        channel.handle("read", |c| c.resolve(json!("file contents\n".repeat(100))));
        let (saved_tx, saved) = mpsc::channel();
        channel.handle("save", move |c| {
            let draft = c.data().clone();
            saved_tx.send(draft.clone()).unwrap();
            c.resolve(draft["id"].clone());
        });
        let (removed_tx, removed) = mpsc::channel();
        channel.handle("remove", move |c| {
            removed_tx.send(c.data().clone()).unwrap();
            c.resolve(Value::Null);
        });
        let (sent, executed) = mpsc::channel();
        let gate = Arc::new(crate::terminal::Terminal::default().gate);
        let cancel = gate.clone();
        channel.handle("cancelApproval", move |c| {
            cancel.cancel(c.data()["token"].as_u64().unwrap());
            c.resolve(Value::Null);
        });
        for op in ["command", "delete"] {
            let guard = gate.clone();
            let tx = sent.clone();
            channel.handle(op,move |c|{
                if let Some(prompt)=guard.check(op,c.data()).unwrap(){
                    c.resolve(prompt);
                    return
                }
                tx.send(c.data().clone()).unwrap();
                if op=="delete"{c.resolve(Value::Null);return}
                let cmd=c.data()["command"].as_str().unwrap().to_string();
                c.resolve(json!({"body":"sample output","cwd":format!("/private/{}/procursus/var/mobile","abcdef".repeat(24)),
                    "code":0,"history":[{"command":cmd,"uses":1}]}));
            });
        }
        channel.handle("connect",|c|c.reject("Connection timed out after 12 seconds. Please check the host address and network connectivity."));
        channel.handle("reconnect", |c| c.resolve(Value::Null));
        let (disconnect_tx, disconnected) = mpsc::channel();
        channel.handle("disconnect", move |c| {
            for row in profiles.lock().unwrap().iter_mut() {
                if row["connection_id"] == c.data()["id"] {
                    row["connected"] = json!(false);
                }
            }
            disconnect_tx.send(c.data().clone()).unwrap();
            c.resolve(Value::Null)
        });
        let mut cfg = EngineConfig::new(bundle());
        cfg.host = channel;
        cfg.ui_sets = vec![nsh_base::registry_of([ui_set::CONNECTION_CONTROLS])];
        cfg.viewport = nsh_core::Size::new(nsh_core::Points(width), nsh_core::Points(810.));
        let scene = Arc::new(Mutex::new(Scene::default()));
        let engine = Engine::start(cfg, || ApproxTextEngine, Sink(scene.clone())).unwrap();
        let app = Self {
            scene,
            engine,
            pty,
            settings,
            executed,
            removed,
            disconnected,
            edits,
            layout_writes,
            saved,
        };
        app.wait("Fixture");
        app
    }
    fn settle(&self) {
        let (tx, rx) = mpsc::channel();
        self.engine.control().flush(move |_| {
            let _ = tx.send(());
        });
        rx.recv_timeout(Duration::from_secs(3))
            .expect("engine flush");
        let errors = self.scene.lock().unwrap().errors.clone();
        assert!(errors.is_empty(), "{errors:?}");
    }
    fn wait(&self, label: &str) {
        for _ in 0..70 {
            self.settle();
            if self
                .scene
                .lock()
                .unwrap()
                .texts
                .values()
                .any(|s| s.contains(label))
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!(
            "missing {label}: {:?}",
            self.scene.lock().unwrap().texts.values()
        );
    }
    fn wait_node(&self, id: &str) {
        for _ in 0..80 {
            self.settle();
            if self.nodes(id).len() == 1 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("expected one mounted {id}");
    }
    fn wait_hidden(&self, id: &str) {
        for _ in 0..70 {
            self.settle();
            if self.nodes(id).is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("still mounted after close animation: {id}");
    }
    fn nodes(&self, test_id: &str) -> Vec<NodeId> {
        // Collapsible retains the detached slot for reuse. A live ID
        // alone does not mean the node is reachable from the window.
        let scene = self.scene.lock().unwrap();
        let attached = |mut id| {
            while let Some(parent) = scene.parents.get(&id) {
                id = *parent;
            }
            id == nsh_core::ROOT_ID
        };
        scene
            .ids
            .iter()
            .filter_map(|(id, v)| (v == test_id && attached(*id)).then_some(*id))
            .collect()
    }
    fn press(&self, test_id: &str) {
        let nodes = self.nodes(test_id);
        assert_eq!(nodes.len(), 1, "expected a single button: {test_id}");
        self.engine
            .control()
            .dispatch_event(nodes[0], EventKind::Press, EventPayload::None);
        self.settle();
    }
    // Just like GPUI, send the secondary click to the nearest listening
    // ancestor, not the left-click handler or an unrelated selected row.
    fn context(&self, id: &str) {
        self.open_menu(id, "删除连接…");
    }
    fn open_menu(&self, id: &str, label: &str) {
        self.settle();
        let mut node = self.nodes(id)[0];
        {
            let scene = self.scene.lock().unwrap();
            while !scene.menus.contains(&node) {
                node = *scene
                    .parents
                    .get(&node)
                    .unwrap_or_else(|| panic!("no context menu for {id}"));
            }
        }
        self.engine.control().dispatch_event(
            node,
            EventKind::ContextMenu,
            EventPayload::ContextMenu(nsh_core::ContextMenuEvent::default()),
        );
        self.wait(label);
    }
    fn smooth(&self, id: &str) {
        self.settle();
        let nodes = self.nodes(id);
        assert_eq!(nodes.len(), 1, "missing scroll view {id}");
        assert_eq!(
            self.scene.lock().unwrap().scrolls.get(&nodes[0]).copied(),
            Some(true),
            "smoothWheel not mounted on {id}"
        );
    }
    fn enter(&self, line: &str, count: u32) {
        let input = self.nodes("command-input")[0];
        self.engine
            .control()
            .dispatch_event(input, EventKind::Focus, EventPayload::None);
        self.engine.control().dispatch_event(
            input,
            EventKind::ChangeText,
            EventPayload::Text {
                text: line.into(),
                count,
            },
        );
        self.settle()
    }
    fn key(&self, name: &str) {
        let stroke = nsh_core::keymap::Keystroke::parse_with(name, true).unwrap();
        let matched = self.scene.lock().unwrap().keys.find(stroke, true, false);
        let binding = matched
            .fired()
            .unwrap_or_else(|| panic!("binding not installed: {name}"));
        self.engine.control().dispatch_event(
            nsh_core::ROOT_ID,
            EventKind::KeyCommand,
            EventPayload::Value(nsh_core::PayloadValue::Number(binding as f64)),
        );
        self.settle()
    }
    fn drag(&self, target: &str, dx: f32, dy: f32) {
        use nsh_core::{
            TouchEvent, TouchPhase, TouchPoint,
            geometry::{point, px},
        };
        let node = self.nodes(target)[0];
        for (i, (phase, k)) in [
            (TouchPhase::Start, 0.),
            (TouchPhase::Move, 0.3),
            (TouchPhase::Move, 1.),
            (TouchPhase::End, 1.),
        ]
        .into_iter()
        .enumerate()
        {
            let pos = point(px(81. + dx * k), px(76. + dy * k));
            let event = TouchEvent {
                phase,
                timestamp: 20. * i as f64,
                modifiers: Default::default(),
                activated: None,
                points: vec![TouchPoint {
                    id: 1,
                    target: node,
                    path: vec![node],
                    page: pos,
                    location: pos,
                    changed: true,
                    pointer_type: nsh_core::PointerType::Touch,
                    pressure: 0.5,
                    tilt_x: 0.,
                    tilt_y: 0.,
                    coalesced: vec![],
                    eraser: false,
                    barrel: false,
                }],
            };
            self.engine.control().dispatch_event(
                node,
                EventKind::Touch,
                EventPayload::Touch(Box::new(event)),
            );
            self.settle();
        }
    }
    fn canvas(&self) -> u32 {
        let id = self.nodes("shell")[0];
        self.scene.lock().unwrap().colors[&id]
    }
}

#[test]
fn sidebar_and_pages_use_the_same_selection_without_duplicate_rows() {
    let app = Preview::new("dark", 1250.);
    assert_eq!(app.nodes("add").len(), 1);
    assert_eq!(app.nodes("card-test").len(), 1);
    assert!(app.nodes("tree-test").is_empty());
    assert!(app.nodes("connection-tree").is_empty());
    assert!(app.nodes("toggle-sidebar").is_empty());
    app.press("group-Lab");
    app.wait_hidden("card-test");
    app.wait_node("card-phone");
    app.press("nav-MCP");
    app.wait("可用工具");
    app.wait("ssh_session_open");
    let catalog = r_shell_core::mcp::RShellMcpServer::tool_catalog();
    assert!(catalog.iter().any(|(name, _)| name == "ssh_stats"));
    app.wait(&format!("{} 个工具", catalog.len()));
    app.press("service-details");
    assert_eq!(app.nodes("toggle-mcp").len(), 1);
    app.press("service-details");
    assert_eq!(app.nodes("toggle-mcp").len(), 1);
    for (name, _) in r_shell_core::mcp::RShellMcpServer::tool_catalog() {
        assert_eq!(app.nodes(&format!("tool-{name}")).len(), 1, "{name}");
    }
    assert!(app.nodes("tree-test").is_empty());
    assert!(app.nodes("toggle-sidebar").is_empty());
    assert!(app.nodes("card-test").is_empty());
    app.press("nav-监控");
    app.wait_node("tree-test");
    app.press("group-Lab");
    app.wait_hidden("tree-test");
    app.press("group-Lab");
    app.press("tree-test");
    app.wait("当前：dev@sample:22");
    app.press("nav-终端");
    app.wait("PTY ready");
    app.wait_node("tab-test");
    assert!(app.nodes("nav-文件").is_empty());
    app.press("full-files");

    app.wait("document.txt");
    app.press("nav-监控");
    app.wait("CPU 使用率");
    app.press("nav-设置");
    app.wait("监控采样间隔");
    assert!(app.nodes("connection-tree").is_empty());
    assert!(app.nodes("toggle-sidebar").is_empty());
    app.press("nav-连接");
    app.press("add");
    app.wait("新建连接");
    assert!(app.nodes("add").is_empty());
    app.press("cancel-edit");
    app.wait_node("connection-grid");
}

#[test]
fn palette_switch_recolors_the_mounted_ui_preserves_preferences_and_restores_on_boot() {
    let app = Preview::new("dark", 1188.);
    assert_eq!(app.canvas(), 0x0B1220FF);
    app.press("nav-MCP");
    app.wait("ssh_exec");
    app.press("nav-连接");
    app.press("switch-theme");
    app.press("nav-MCP");
    app.wait_node("tool-ssh_exec");
    let saved = app.settings.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        saved,
        json!({"theme":"light","save":true,"seconds":5,"font":16,"autoMcp":false,"mcpMode":"compatible"})
    );
    assert_eq!(app.canvas(), 0xF4F7FCFF);
    assert_eq!(app.nodes("tool-ssh_exec").len(), 1);
    app.press("nav-设置");
    app.press("theme-dark");
    app.settle();
    assert_eq!(app.canvas(), 0x0B1220FF);
    assert_eq!(
        app.settings.recv_timeout(Duration::from_secs(2)).unwrap()["theme"],
        "dark"
    );
    drop(app);
    let app = Preview::new("light", 940.);
    assert_eq!(app.canvas(), 0xF4F7FCFF);
    assert!(app.nodes("toggle-sidebar").is_empty());
    app.press("switch-theme");
    assert_eq!(app.canvas(), 0x0B1220FF);
    app.press("nav-监控");
    app.press("toggle-sidebar");
    app.wait_hidden("connection-tree");
    app.press("nav-连接");
    app.wait_node("add");
    app.press("nav-监控");
    assert!(app.nodes("connection-tree").is_empty());
    app.press("toggle-sidebar");
    app.wait_node("connection-tree");
    app.wait_node("add");
}

#[test]
fn protocol_controls_are_visible_with_the_sidebar_and_details_hidden() {
    let app = Preview::new("light", 840.);
    app.press("quick-mcp-toggle");
    app.wait("MCP 已开启");
    app.press("mcp-status");
    app.wait_node("toggle-mcp");
    assert!(app.nodes("toggle-sidebar").is_empty());
    app.wait_hidden("connection-tree");
    app.press("service-details");
    app.wait_node("toggle-mcp");
    app.press("service-details");
    app.wait_node("record-7");
    app.press("record-7");
    app.wait("demo command");
    app.wait("demo output");
    app.press("mcp-history");
    app.wait_node("record-8");
    app.wait_hidden("record-content");
    app.press("mcp-live");
    app.wait_node("record-7");
    app.press("clear-activity");
    app.wait_hidden("record-7");
    app.press("toggle-mcp");
    app.wait("MCP 已关闭");
    app.press("tab-acp");
    app.wait_node("acp-page");
    app.wait_node("acp-start");
    app.press("tab-mcp");
    app.wait_node("toggle-mcp");
    app.press("nav-设置");
    app.press("settings-toggle-mcp");
    app.wait("MCP 已开启");
    app.press("nav-连接");
    app.press("acp-status");
    app.wait_node("acp-page");
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn desktop_grants_default_to_persistent_and_revoke_requires_confirmation() {
    let app = Preview::new("light", 840.);
    app.press("nav-MCP");
    app.wait_node("mcp-duration-0");
    app.press("toggle-mcp");
    app.wait_node("mcp-revoke");
    app.wait_node("copy-token");
    app.wait_node("copy-mcp-header");
    app.press("mcp-revoke");
    app.wait("确认撤销并停用");
    app.press("mcp-revoke");
    app.wait_hidden("mcp-revoke");
    app.press("tab-acp");
    app.wait_node("acp-duration-0");
    app.press("acp-start");
    let start = app.edits.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(start["grant"]["minutes"], 0);
    app.wait_node("acp-revoke");
    app.press("acp-stop");
    assert_eq!(
        app.edits.recv_timeout(Duration::from_secs(2)).unwrap()["action"],
        "stop"
    );
    app.wait_node("acp-revoke");
    app.press("acp-revoke");
    assert!(app.edits.try_recv().is_err());
    app.press("acp-revoke");
    assert_eq!(
        app.edits.recv_timeout(Duration::from_secs(2)).unwrap()["action"],
        "revoke"
    );
    app.wait_hidden("acp-revoke");
    app.press("acp-duration-15");
    app.press("acp-start");
    assert_eq!(
        app.edits.recv_timeout(Duration::from_secs(2)).unwrap()["grant"]["minutes"],
        15
    );
    app.wait_node("acp-stop");
    assert!(app.nodes("acp-revoke").is_empty());
}

#[test]
fn external_agent_can_be_granted_without_spawning_a_local_ai() {
    let app = Preview::new("dark", 950.);
    app.press("acp-status");
    app.wait_node("acp-page");
    assert!(app.nodes("acp-program").is_empty() && app.nodes("acp-prompt").is_empty());
    assert!(app.nodes("connection-tree").is_empty());
    app.press("choose-acp");
    app.press("pick-test");
    app.press("acp-grant");
    app.press("acp-start");
    let req = app.edits.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(req["action"], "start");
    assert_eq!(req["grant"]["targets"], json!(["test"]));
    assert!(req["program"].is_null() && req["prompt"].is_null());
    app.wait_node("acp-copy");
    app.press("nav-连接");
    app.wait("ACP 已开启");
    app.press("acp-status");
    app.wait_node("acp-stop");
    app.press("acp-stop");
    app.wait_node("acp-start");
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn connected_workspace_has_one_terminal_and_directory_with_confirmed_drop() {
    let app = Preview::new("dark", 1120.);
    app.context("card-test");
    app.press("quick-reconnect");
    for node in [
        "connection-workbench",
        "workbench-info",
        "workbench-terminal",
        "workbench-files",
        "file-drop-zone",
        "file-document.txt",
        "pty-view",
        "pty-input",
        "directory-tree",
        "directory-table",
        "dock-commands",
        "process-table",
    ] {
        app.wait_node(node)
    }
    assert!(app.nodes("connection-tree").is_empty());
    app.drag("workbench-divider", 0., -40.);
    app.press("toggle-remote-files");
    app.wait_hidden("file-list");
    app.press("toggle-remote-files");
    app.wait_node("file-list");
    app.engine.control().dispatch_event(
        app.nodes("file-drop-zone")[0],
        EventKind::FileDrop,
        EventPayload::FileDrop(vec![
            "file:///tmp/demo".into(),
            "file:///tmp/another.txt".into(),
        ]),
    );
    app.wait_node("confirm-import");
    let plan = app.edits.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(plan["method"], "importPlan");
    assert_eq!(plan["id"], "test");
    assert_eq!(plan["path"], "/");
    assert_eq!(plan["sources"].as_array().unwrap().len(), 2);
    assert!(app.edits.try_recv().is_err());
    app.press("confirm-import");
    let approved = app.edits.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(approved["ticket"], 77);
    assert_eq!(approved["method"], "importRun");
    assert_eq!(approved["confirmed"], true);
    app.wait("PTY ready");
    app.press("dock-commands");
    app.wait_hidden("file-list");
    app.wait_node("starter-ls");
    app.press("dock-files");
    app.wait_node("file-list");
    app.press("full-files");
    app.wait_node("tree-test");
    app.wait_hidden("workbench-files");
    app.press("return-terminal");
    app.wait_node("workbench-files");
    app.wait("PTY ready");

    app.press("back-to-hosts");
    app.wait_node("connection-grid");
}

#[test]
fn native_scrolling_and_modern_mcp_are_wired() {
    let app = Preview::new("dark", 1250.);
    app.smooth("connection-grid");
    app.press("nav-MCP");
    assert!(app.nodes("connection-tree").is_empty());
    app.wait("ssh_exec");
    app.smooth("mcp-page");
    app.press("mcp-stateless");
    assert_eq!(
        app.settings.recv_timeout(Duration::from_secs(2)).unwrap()["mcpMode"],
        "stateless"
    );
    app.press("mcp-compatible");
    assert_eq!(
        app.settings.recv_timeout(Duration::from_secs(2)).unwrap()["mcpMode"],
        "compatible"
    );
    app.press("nav-设置");
    app.smooth("settings-page");
    app.press("nav-监控");
    app.smooth("connection-tree");
    app.press("add");
    app.smooth("edit-page");
    app.press("nav-监控");
    app.smooth("monitor-page");
    app.press("nav-终端");
    app.smooth("terminal-tabs");
    app.wait_node("pty-view");
    app.press("toggle-pty");
    app.engine.control().dispatch_event(
        app.nodes("command-input")[0],
        EventKind::ChangeText,
        EventPayload::Text {
            text: "fixture".to_owned(),
            count: 1,
        },
    );
    app.settle();
    app.press("run");
    app.wait("sample output");
    app.smooth("command-blocks");
    app.smooth("workbench-info");
    app.press("nav-连接");
    app.press("files-test");

    app.wait("document.txt");
    app.smooth("file-list");
    app.press("file-document.txt");
    app.press("open-text");
    app.wait("保存文本");
    app.smooth("file-editor");
    assert_eq!(app.nodes("file-text").len(), 1);
}

#[test]
fn long_lists_recycle_and_still_reach_the_last_file() {
    let app = Preview::with_rows("light", 1250., 2000);
    let mounted = |prefix: &str| {
        app.scene
            .lock()
            .unwrap()
            .ids
            .values()
            .filter(|id| id.starts_with(prefix))
            .count()
    };
    let cards = mounted("card-");
    assert!((1..150).contains(&cards), "unexpected grid cells: {cards}");
    app.press("group-Lab");
    app.wait_hidden("card-test");
    app.wait_node("card-phone");
    app.press("group-Lab");
    app.wait_node("card-test");
    let grid = app.nodes("connection-grid")[0];
    // The grid reflows by width. Use its measured scroll limit rather than a fixed row count.
    let bottom = {
        let scene = app.scene.lock().unwrap();
        scene.content_height[&grid] - scene.heights[&grid]
    };
    println!("Connection grid limit after opening: {bottom}");
    assert!(bottom > 50000.);
    app.engine.control().scroll(
        grid,
        nsh_core::geometry::point(nsh_core::Points(0.), nsh_core::Points(bottom)),
        0,
    );
    app.wait_node("card-fixture-1999");
    assert!(mounted("card-") < 150);
    // Open a visible row: the first card is no longer mounted at the bottom.
    app.press("files-fixture-1999");
    app.wait("Fixture");
    let tree = mounted("tree-");
    assert!(
        (1..150).contains(&tree),
        "unexpected connection rows: {tree}"
    );
    let sidebar = app.nodes("connection-tree")[0];
    let scroll_to = |y| {
        app.engine.control().scroll(
            sidebar,
            nsh_core::geometry::point(nsh_core::Points(0.), nsh_core::Points(y)),
            0,
        )
    };
    app.press("group-Lab");
    app.wait_hidden("tree-test");
    app.press("group-Lab");
    scroll_to(70000.);
    app.wait("Row 1999");
    assert_eq!(app.nodes("tree-fixture-1999").len(), 1);
    assert!(mounted("tree-") < 150);
    scroll_to(0.);
    app.settle();
    app.press("tree-test");
    app.wait("document.txt");
    let files = mounted("file-item-");
    assert!(
        (1..150).contains(&files),
        "unexpected directory rows: {files}"
    );
    let list = app.nodes("file-list")[0];
    app.engine.control().scroll(
        list,
        nsh_core::geometry::point(nsh_core::Points(0.), nsh_core::Points(70000.)),
        0,
    );
    app.wait("item-1999.txt");
    assert!(mounted("file-item-") < 150);
    println!("2000 extra items: cards={cards} tree={tree} files={files}; bottom reachable");
}

#[test]
fn explains_fills_and_warns_without_blocking_execution() {
    let app = Preview::new("light", 1250.);
    app.press("nav-终端");
    app.press("dock-commands");
    app.wait("列出当前文件夹");
    app.wait("当前所在文件夹的完整路径");
    app.press("starter-ls");
    assert!(app.executed.try_recv().is_err());
    app.enter("pw", 1);
    app.wait("pwd");
    app.key("tab");
    app.press("run");
    assert_eq!(
        app.executed.recv_timeout(Duration::from_secs(2)).unwrap()["command"],
        "pwd"
    );
    app.wait("sample output");
    app.wait("…/procursus/var/mobile");
    app.key("up");
    app.press("run");
    assert_eq!(
        app.executed.recv_timeout(Duration::from_secs(2)).unwrap()["command"],
        "pwd"
    );
    app.press("nav-监控");
    app.press("tree-phone");
    app.press("nav-终端");
    app.press("toggle-pty");
    app.enter("Get-Process", 2);
    app.wait("这个命令不是本终端的命令");
    assert_eq!(app.nodes("shell-warning").len(), 1);
    app.press("run");
    let call = app.executed.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(call["id"], "phone");
    assert_eq!(call["command"], "Get-Process");
}

#[test]
fn terminal_and_files_need_distinct_positive_confirmation() {
    let app = Preview::new("dark", 1250.);
    app.press("nav-终端");
    app.press("toggle-pty");
    app.enter("rm -r 'test folder'", 1);
    app.press("run");
    app.wait("确认删除？");
    assert!(app.executed.try_recv().is_err());
    app.press("run");
    assert!(app.executed.try_recv().is_err());
    app.press("cancel-delete");
    assert!(app.nodes("delete-prompt").is_empty());
    app.press("run");
    app.wait("确认删除？");
    app.press("confirm-delete");
    assert_eq!(
        app.executed.recv_timeout(Duration::from_secs(2)).unwrap()["command"],
        "rm -r 'test folder'"
    );
    app.press("nav-连接");
    app.press("files-test");

    app.wait("document.txt");
    app.press("file-document.txt");
    app.press("delete-folder-temp folder");
    app.wait("/temp folder");
    assert!(app.executed.try_recv().is_err());
    app.press("cancel-delete");
    assert!(app.executed.try_recv().is_err());
    // Cancelling a folder action must preserve the selected document.
    app.press("delete-file");
    app.wait("确认删除？");
    app.wait("/document.txt");
    assert!(app.executed.try_recv().is_err());
    app.press("confirm-delete");
    assert_eq!(
        app.executed.recv_timeout(Duration::from_secs(2)).unwrap()["path"],
        "/document.txt"
    );
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn timeout_can_be_retried_without_replaying_a_command() {
    let app = Preview::new("light", 980.);
    app.press("terminal-phone");
    app.wait("连接超时（12 秒）");
    app.wait("唤醒手机");
    app.press("retry-connection");
    app.wait("PTY ready");
    assert!(app.nodes("retry-connection").is_empty());
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn context_menu_edits_the_clicked_card_and_preserves_the_sidebar_button() {
    let app = Preview::new("dark", 1250.);
    app.context("card-test");
    for id in [
        "terminal",
        "files",
        "monitor",
        "edit",
        "copy",
        "refresh",
        "reconnect",
        "disconnect",
        "remove",
    ] {
        assert_eq!(app.nodes(&format!("quick-{id}")).len(), 1, "{id}");
    }
    app.press("quick-edit");
    app.wait("编辑连接");
    app.press("save-edit");
    let saved = app.saved.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(saved["id"], "test");
    assert_eq!(saved["name"], "Fixture");
    app.wait("当前：dev@sample:22");
    app.press("nav-监控");
    app.press("more-phone");
    app.wait("编辑连接");
    app.press("cancel-edit");
    app.press("tree-test");
    app.wait("当前：dev@sample:22");
}

#[test]
fn secondary_click_does_not_select_and_only_an_explicit_confirmation_removes() {
    let app = Preview::new("light", 950.);
    app.press("nav-监控");
    app.press("tree-test");
    app.context("tree-phone");
    assert!(app.nodes("quick-disconnect").is_empty());
    app.wait("当前：dev@sample:22");
    assert!(app.nodes("tab-phone").is_empty());
    app.press("quick-remove");
    app.wait("确认删除连接？");
    assert!(app.removed.try_recv().is_err());
    app.press("keep-connection");
    assert!(app.removed.try_recv().is_err());
    app.wait("当前：dev@sample:22");
    app.context("tree-phone");
    app.press("quick-remove");
    app.wait("确认删除连接？");
    app.press("remove-connection");
    assert_eq!(
        app.removed.recv_timeout(Duration::from_secs(2)).unwrap(),
        json!({"id":"phone"})
    );
    assert!(app.removed.try_recv().is_err());
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn context_menu_routes_to_existing_connection_actions() {
    let app = Preview::new("dark", 1250.);
    app.context("card-test");
    app.press("quick-reconnect");
    app.wait("PTY ready");
    // Exercise cross-page routing from the remaining navigation tree.
    app.press("nav-监控");
    app.context("tree-phone");
    app.press("quick-files");
    app.wait("document.txt");
    app.wait("当前：dev@mobile:22");
    app.context("tree-test");
    app.press("quick-monitor");
    app.wait("CPU 使用率");
    app.wait("当前：dev@sample:22");
    assert!(app.removed.try_recv().is_err());
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn sidebar_groups_keep_hierarchy_and_animate_in_both_directions() {
    let app = Preview::new("light", 840.);
    app.press("nav-监控");
    let header = app.nodes("group-Lab")[0];
    let child = app.nodes("tree-test")[0];
    let scene = app.scene.lock().unwrap();
    let (parent_height, row_height) = (scene.heights[&header], scene.heights[&child]);
    assert!(
        row_height < parent_height && row_height >= 32.,
        "child {row_height} must be more compact than header {parent_height}"
    );
    println!("sidebar: header={parent_height}, child={row_height}");
    drop(scene);
    for open in [false, true, false, true] {
        let before = app.scene.lock().unwrap().transitions;
        app.press("group-Lab");
        let scene = app.scene.lock().unwrap();
        assert_eq!(scene.expanded.get(&header), Some(&open));
        assert!(
            scene.transitions > before,
            "no layout transition on open={open}"
        );
    }
    // Closing timers from interrupted reveals must not remove a reopened row.
    std::thread::sleep(Duration::from_millis(350));
    app.settle();
    assert_eq!(app.nodes("tree-test").len(), 1);
    assert_eq!(app.nodes("tree-phone").len(), 1);
    app.context("tree-test");
    app.press("quick-edit");
    app.wait("编辑连接");
}

#[test]
fn sidebar_groups_respect_reduced_motion() {
    let app = Preview::new("dark", 1250.);
    app.engine
        .control()
        .set_environment(nsh_core::platform::Environment {
            window: nsh_core::Size::new(nsh_core::Points(1250.), nsh_core::Points(810.)),
            reduce_motion: true,
            ..Default::default()
        });
    app.press("nav-监控");
    let before = app.scene.lock().unwrap().transitions;
    app.press("group-Lab");
    assert!(app.nodes("tree-test").is_empty());
    app.press("group-Lab");
    assert_eq!(app.nodes("tree-test").len(), 1);
    assert_eq!(app.scene.lock().unwrap().transitions, before);
}

#[test]
fn live_topology_filters_and_office_stays_opt_in() {
    let view = Preview::new("light", 1060.);
    view.press("toggle-topology");
    view.wait_node("graph-node-test");
    view.wait_node("graph-node-phone");
    view.press("graph-异常");
    view.wait_hidden("graph-node-test");
    view.wait_node("graph-node-phone");
    view.press("graph-转发");
    view.wait_hidden("graph-node-phone");
    view.wait_node("graph-node-test");
    view.press("nav-设置");
    view.wait_node("office-toggle");
}

#[test]
fn pty_sends_committed_text_once_and_confirms_a_multiline_paste() {
    use nsh_core::PayloadValue;
    let app = Preview::new("light", 1250.);
    app.press("nav-终端");
    app.wait("PTY ready");
    let input = app.nodes("pty-raw-input")[0];
    app.engine
        .control()
        .dispatch_event(input, EventKind::Focus, EventPayload::None);
    app.settle();
    let dispatch = |kind, payload| app.engine.control().dispatch_event(input, kind, payload);
    let key = |s: &str| {
        dispatch(
            EventKind::KeyPress,
            EventPayload::Map(vec![("key", PayloadValue::Str(s.into()))]),
        )
    };
    let paste = |s: &str| {
        dispatch(
            EventKind::Paste,
            EventPayload::Map(vec![("text", PayloadValue::Str(s.into()))]),
        )
    };
    let received = |expected: &str| {
        let mut actual = String::new();
        while actual.len() < expected.len() {
            let (v, _) = app.pty.recv_timeout(Duration::from_secs(2)).unwrap();
            if v["action"] == "input" {
                assert_eq!(v["token"], 1);
                actual.push_str(v["input"].as_str().unwrap());
            }
        }
        assert_eq!(actual, expected);
    };
    // A fast burst can outrun clearing the field. Changes contain prefixes;
    // only the key events carry committed text, including a complete IME word.
    let mut native = String::new();
    for (i, s) in ["c", "l", "e", "a", "r", "r", "中文"]
        .into_iter()
        .enumerate()
    {
        key(s);
        native.push_str(s);
        dispatch(
            EventKind::ChangeText,
            EventPayload::Text {
                text: native.clone(),
                count: i as u32 + 1,
            },
        );
    }
    key("Backspace");
    key("Enter");
    dispatch(
        EventKind::SubmitEditing,
        EventPayload::Text {
            text: native,
            count: 8,
        },
    );
    paste("plain");
    received("clearr中文\x7f\rplain");
    paste("one\ntwo");
    app.wait_node("pty-confirm-paste");
    assert!(app.pty.try_recv().is_err());
    app.press("pty-confirm-paste");
    received("one\ntwo");
    app.settle();
    assert!(app.pty.try_recv().is_err());
}

#[test]
fn pty_command_line_edits_locally_until_enter() {
    let app = Preview::new("light", 1250.);
    app.press("nav-终端");
    app.wait("PTY ready");
    let (initial, _) = app.pty.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(initial["action"], "screen");
    let raw = app.nodes("pty-raw-input")[0];
    let field = app.nodes("pty-input")[0];
    let dispatch = |id, kind, payload| app.engine.control().dispatch_event(id, kind, payload);
    dispatch(raw, EventKind::Blur, EventPayload::None);
    dispatch(field, EventKind::Focus, EventPayload::None);
    app.settle();
    for (n, value) in ["p", "pw", "pwx", "pw"].iter().enumerate() {
        dispatch(
            field,
            EventKind::ChangeText,
            EventPayload::Text {
                text: value.to_string(),
                count: n as u32 + 1,
            },
        );
    }
    app.settle();
    app.key("tab"); // Local completion only. Shell Tab must not fire.
    dispatch(field, EventKind::Blur, EventPayload::None);
    dispatch(raw, EventKind::Focus, EventPayload::None);
    app.settle();
    assert!(
        app.pty.try_recv().is_err(),
        "blur must not execute the draft"
    );
    app.key("left");
    let (arrow, _) = app.pty.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(arrow["input"], "\x1b[D");

    dispatch(raw, EventKind::Blur, EventPayload::None);
    dispatch(field, EventKind::Focus, EventPayload::None);
    // A stale key from the unfocused keyboard sink must not escape.
    dispatch(
        raw,
        EventKind::KeyPress,
        EventPayload::Map(vec![("key", nsh_core::PayloadValue::Str("z".into()))]),
    );
    app.settle();
    assert!(app.pty.try_recv().is_err());
    let submit = || {
        dispatch(
            field,
            EventKind::SubmitEditing,
            EventPayload::Text {
                text: "pwd".into(),
                count: 4,
            },
        )
    };
    submit();
    let (line, _) = app.pty.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(line["input"], "pwd\r");
    assert_eq!(line["token"], 1);
    assert_eq!(line["id"], "");
    submit(); // An already cleared editor cannot submit its previous contents again.
    app.settle();
    assert!(app.pty.try_recv().is_err());
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn pty_screen_is_woken_by_its_own_token_not_an_idle_timer() {
    let app = Preview::new("dark", 1250.);
    app.press("nav-终端");
    app.wait("PTY ready");
    let (first, events) = app.pty.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(first["action"], "screen");
    events.send("ptyChanged", json!(999)).unwrap();
    assert!(app.pty.recv_timeout(Duration::from_millis(160)).is_err());
    events.send("ptyChanged", json!(1)).unwrap();
    let (next, _) = app.pty.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(next["action"], "screen");
    assert_eq!(next["revision"], 1);
    app.press("toggle-pty");
    app.wait_hidden("pty-view");
    events.send("ptyChanged", json!(1)).unwrap();
    app.settle();
    assert!(app.pty.try_recv().is_err());
}

#[test]
fn pty_and_blocks_are_distinct_modes() {
    let view = Preview::new("dark", 1250.);
    view.press("nav-终端");
    view.wait("PTY ready");
    view.wait_node("pty-input");
    view.wait_node("directory-table");
    view.wait_node("workbench-info");
    assert!(view.nodes("command-input").is_empty());
    assert!(view.nodes("command-starters").is_empty());
    assert!(view.nodes("nav-文件").is_empty());
    assert!(view.nodes("connection-tree").is_empty());

    view.press("toggle-pty");
    view.wait_hidden("pty-view");
    assert_eq!(view.nodes("command-input").len(), 1);
}

#[test]
fn saved_connections_remain_available_without_any_session() {
    let app = Preview::mock("light", 1250., 0, true);
    assert!(
        app.nodes("nav-仪表盘").is_empty(),
        "don't replace the original terminal slot"
    );
    assert!(app.nodes("topology-page").is_empty());
    app.press("group-Lab");
    app.wait_hidden("card-test");
    app.press("toggle-topology");
    app.wait("暂无运行中的会话");
    assert!(app.nodes("card-test").is_empty());
    assert!(app.nodes("connection-grid").is_empty());
    app.press("graph-pick");
    app.wait_node("pick-phone");
    app.press("pick-phone");
    app.wait("当前：dev@mobile:22");
    app.wait_hidden("card-phone");
    app.wait_node("graph-preview-phone");
    app.press("toggle-topology");
    app.wait_hidden("topology-page");
    app.press("nav-终端");
    app.wait_node("terminal-tabs");
    app.press("choose-terminal");
    app.wait_node("pick-test");
    app.press("pick-test");
    app.wait("连接超时（12 秒）");
    app.press("retry-connection");
    app.wait_node("tab-test");
    app.press("nav-连接");
    app.wait_node("card-phone");
    assert!(app.nodes("topology-page").is_empty());
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn hidden_sidebar_and_empty_filters_never_trap_the_user() {
    let app = Preview::mock("dark", 840., 0, true);
    assert!(app.nodes("toggle-sidebar").is_empty());
    app.press("toggle-topology");
    app.wait_node("empty-pick");
    app.press("graph-异常");
    app.wait_node("graph-clear");
    app.press("graph-clear");
    app.wait_node("empty-pick");
    assert!(app.nodes("graph-next").is_empty());
    app.press("empty-pick");
    app.wait_node("picker-cancel");
    app.press("picker-cancel");
    app.wait_hidden("picker-list");
    app.press("nav-连接");
    app.wait_hidden("topology-page");
    app.wait_node("search");
    app.wait_node("card-test");
    app.wait_node("card-phone");
    app.press("select-card-phone");
    app.wait("当前：dev@mobile:22");
    app.press("select-card-phone");
    app.wait("连接超时（12 秒）");
    app.press("select-card-test");
    app.wait_hidden("retry-connection");
    app.wait("当前：dev@sample:22");
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn picker_cross_entry_is_scoped_and_does_not_require_sidebar() {
    let app = Preview::new("light", 980.);
    app.press("files-test");
    app.press("toggle-sidebar");
    app.press("choose-files");
    app.wait_node("pick-phone");
    app.press("pick-phone");
    app.wait("document.txt");
    app.wait("当前：dev@mobile:22");
    assert!(app.nodes("current-disconnect").is_empty());
    app.press("choose-files");
    app.wait_node("pick-test");
    app.press("pick-test");
    app.wait("当前：dev@sample:22");
    app.wait_node("current-disconnect");
    app.press("nav-监控");
    app.press("choose-monitor");
    app.wait_node("pick-phone");
    app.press("pick-phone");
    app.wait("Phone · 监控");
    app.press("nav-MCP");
    app.wait("令牌验证 · 全部工具");
    assert!(app.nodes("choose-mcp").is_empty());
    assert!(app.nodes("grant-target").is_empty());
    app.press("tab-acp");
    app.wait_node("choose-acp");
    app.press("choose-acp");
    app.wait_node("pick-test");
    app.press("pick-test");
    app.wait("当前：dev@sample:22");
    app.wait("尚未允许任何连接");
    assert!(app.executed.try_recv().is_err() && app.removed.try_recv().is_err());
}

#[test]
fn picker_search_is_private_and_can_be_cleared() {
    let app = Preview::new("dark", 1250.);
    app.press("group-Devices");
    app.wait_hidden("card-phone");
    app.press("graph-pick");
    app.wait_node("picker-search");
    let input = app.nodes("picker-search")[0];
    app.engine.control().dispatch_event(
        input,
        EventKind::ChangeText,
        EventPayload::Text {
            text: "mobile".into(),
            count: 1,
        },
    );
    app.wait_hidden("pick-test");
    app.wait_node("pick-phone");
    app.press("picker-cancel");
    app.wait_hidden("picker-search");
    assert!(app.nodes("card-phone").is_empty());
    app.press("graph-pick");
    app.wait_node("pick-test");
    app.press("pick-phone");
    app.wait_node("card-phone");
    app.wait_node("card-test");
}

#[test]
fn disconnecting_a_different_row_does_not_replace_the_active_terminal() {
    let app = Preview::new("dark", 1250.);
    app.press("select-card-test");
    app.press("nav-终端");
    app.wait_node("tab-test");
    app.press("nav-连接");
    app.press("select-card-phone");
    app.press("nav-终端");
    app.wait("当前：dev@mobile:22");
    app.context("tab-test");

    app.press("quick-disconnect");
    assert_eq!(
        app.disconnected
            .recv_timeout(Duration::from_secs(2))
            .unwrap(),
        json!({"id":"test"})
    );
    app.wait_hidden("quick-disconnect");
    app.wait_node("tab-phone");
    app.wait("当前：dev@mobile:22");
    assert!(app.nodes("connection-grid").is_empty());
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn optional_dashboard_occupies_the_entire_view_and_returns_to_cards() {
    let app = Preview::new("light", 1250.);
    for _ in 0..3 {
        app.press("toggle-topology");
        app.wait_node("graph-node-test");
        app.wait_hidden("card-test");
        app.wait_hidden("local-monitor");
        app.wait_node("graph-canvas");
        app.press("graph-forward-test");
        app.wait_node("forward-form-test");
        app.press("graph-异常");
        app.wait_hidden("forward-form-test");
        app.wait_node("graph-node-phone");
        app.press("toggle-topology");
        app.wait_hidden("topology-page");
        app.wait_node("card-phone");
    }
    app.press("toggle-topology");
    app.wait_node("graph-connect-test");
    app.press("graph-connect-test");
    app.wait_node("tab-test");
    app.press("nav-连接");
    app.wait_node("connection-grid");
    app.wait_hidden("topology-page");
    assert!(app.executed.try_recv().is_err());
}

#[test]
fn home_groups_reveal_cards_inline_and_animate_both_directions() {
    let app = Preview::new("light", 1250.);
    assert!(app.nodes("connection-tree").is_empty());
    assert!(app.nodes("toggle-sidebar").is_empty());
    app.wait_node("search");
    app.wait_node("add-group");
    let header = app.nodes("group-Lab")[0];
    for open in [false, true, false, true] {
        let before = app.scene.lock().unwrap().transitions;
        app.press("group-Lab");
        let scene = app.scene.lock().unwrap();
        assert_eq!(scene.expanded.get(&header), Some(&open));
        assert!(
            scene.transitions > before,
            "missing height animation for {open}"
        );
        drop(scene);
        app.wait_node("card-phone");
        assert!(app.nodes("tree-test").is_empty());
    }
    std::thread::sleep(Duration::from_millis(360));
    app.wait_node("card-test");
    app.press("groups-toggle");
    app.wait_hidden("card-test");
    app.wait_hidden("card-phone");
    app.wait_node("group-Lab");
    app.wait_node("group-Devices");
    app.press("groups-toggle");
    app.wait_node("card-phone");
    app.wait_node("card-test");
    app.open_menu("group-Lab", "重命名分组…");
    app.wait_node("quick-add-here");
    app.wait_node("quick-new-group");
    app.wait_node("quick-delete-group");
    app.press("quick-delete-group");
    app.wait("个连接将移入未分组");
    app.press("cancel-group");
    assert!(app.removed.try_recv().is_err());
    app.wait_node("card-test");
}

#[test]
fn home_search_and_other_pages_preserve_independent_group_state() {
    let app = Preview::new("dark", 810.);
    app.press("group-Lab");
    app.wait_hidden("card-test");
    app.press("toggle-topology");
    app.wait_node("graph-node-test");
    assert!(app.nodes("connection-tree").is_empty());
    app.press("toggle-topology");
    app.wait_node("card-phone");
    assert!(app.nodes("card-test").is_empty());
    let search = app.nodes("search")[0];
    app.engine.control().dispatch_event(
        search,
        EventKind::ChangeText,
        EventPayload::Text {
            text: "sample".into(),
            count: 1,
        },
    );
    app.wait_node("card-test");
    app.wait_hidden("card-phone");
    app.press("clear-search");
    app.wait_node("card-phone");
    app.wait_hidden("card-test");
    app.press("nav-监控");
    app.wait_node("tree-test");
    app.press("group-Devices");
    app.wait_hidden("tree-phone");
    app.press("nav-连接");
    app.wait_node("card-phone");
    assert!(app.nodes("card-test").is_empty());
    app.press("group-Lab");
    app.wait_node("card-test");
    app.press("add-to-Lab");
    app.wait_node("save-edit");
    app.press("save-edit");
    assert_eq!(
        app.saved.recv_timeout(Duration::from_secs(2)).unwrap()["folder"],
        "Lab"
    );
}

#[test]
fn home_card_groups_respect_reduced_motion() {
    let app = Preview::new("light", 950.);
    app.engine
        .control()
        .set_environment(nsh_core::platform::Environment {
            window: nsh_core::Size::new(nsh_core::Points(950.), nsh_core::Points(810.)),
            reduce_motion: true,
            ..Default::default()
        });
    app.settle();
    let before = app.scene.lock().unwrap().transitions;
    app.press("group-Lab");
    assert!(app.nodes("card-test").is_empty());
    app.press("group-Lab");
    app.wait_node("card-test");
    assert_eq!(app.scene.lock().unwrap().transitions, before);
}

#[test]
fn canvas_saves_distinct_host_and_hub_coordinates() {
    let app = Preview::new("light", 1250.);
    app.press("toggle-topology");
    app.wait_node("drag-test");
    app.drag("drag-local", 40., 50.);
    let first = app
        .layout_writes
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    assert_eq!(first["action"], "save");
    assert!(first["points"]["local"]["x"].is_number());
    app.drag("drag-test", 54., 89.);
    let next = app
        .layout_writes
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    assert_eq!(first["points"]["local"], next["points"]["local"]);
    assert_eq!(first["points"]["host:phone"], next["points"]["host:phone"]);
    assert_ne!(first["points"]["host:test"], next["points"]["host:test"]);
    app.press("graph-reset");
    assert_eq!(
        app.layout_writes
            .recv_timeout(Duration::from_secs(1))
            .unwrap()["action"],
        "reset"
    );
    assert!(app.executed.try_recv().is_err());
}
#[test]
fn folder_menu_uses_full_membership_and_never_removes_a_host() {
    let app = Preview::with_rows("dark", 1250., 2);
    app.engine.control().dispatch_event(
        app.nodes("search")[0],
        EventKind::ChangeText,
        EventPayload::Text {
            text: "Fixture".into(),
            count: 1,
        },
    );
    app.wait_hidden("card-fixture-0");
    app.open_menu("group-Lab", "重命名分组…");
    app.press("quick-delete-group");
    app.wait_node("confirm-group");
    app.press("confirm-group");
    assert_eq!(
        app.edits.recv_timeout(Duration::from_secs(1)).unwrap(),
        json!({"kind":"delete","from":"Lab","members":["test","fixture-0","fixture-1"]})
    );
    assert!(app.removed.try_recv().is_err());
}

#[test]
fn services_are_selected_per_host_and_only_install_the_confirmed_plan() {
    let app = Preview::new("light", 980.);
    let event = || app.edits.recv_timeout(Duration::from_secs(2)).unwrap();
    app.context("card-test");
    app.press("quick-services");
    app.wait("fixture command: ssh");
    let request = event();
    assert_eq!(request["action"], "preview");
    assert_eq!(request["id"], "test");
    app.press("service-sftp");
    app.wait("fixture command: sftp");
    assert_eq!(event()["action"], "preview");
    app.press("service-check");
    app.wait_node("service-install");
    assert_eq!(event()["action"], "check");
    app.press("service-install");
    app.wait_node("service-confirm");
    assert!(app.edits.try_recv().is_err());
    app.press("service-ftp");
    app.wait("fixture command: ftp");
    app.wait_hidden("service-confirm");
    assert_eq!(event()["approval"], "");
    app.press("service-check");
    app.wait_node("service-install");
    assert_eq!(event()["action"], "check");
    app.press("service-install");
    app.press("service-confirm");
    let approved = event();
    assert_eq!(approved["action"], "install");
    assert_eq!(approved["kind"], "ftp");
    assert_eq!(approved["approval"], "a".repeat(64));
    assert_eq!(approved["confirmed"], true);
    app.wait_node("ftp-start");
    app.press("service-uninstall");
    let uninstall = event();
    assert_eq!(uninstall["id"], "test");
    assert_eq!(uninstall["action"], "uninstall");
    assert_eq!(uninstall["kind"], "ftp");
    assert_eq!(uninstall["approval"], "b".repeat(64));
    assert_eq!(uninstall["confirmed"], true);
    app.wait_hidden("service-uninstall");
    app.press("service-close");
    app.wait_hidden("service-panel");
    app.press("git-test");
    app.press("git-services");
    app.wait("fixture command: git");
    assert_eq!(event()["kind"], "git");
    app.press("service-close");
    app.press("git-files");
    app.press("files-services");
    app.wait("fixture command: sftp");
    assert_eq!(event()["kind"], "sftp");
    assert!(app.saved.try_recv().is_err());
}

#[test]
fn git_switch_and_ftp_editor_do_not_submit_unconfirmed_changes() {
    let app = Preview::new("light", 980.);
    app.press("git-test");
    app.wait_node("git-panel");
    app.press("git-push");
    app.wait_node("confirm-git");
    assert!(app.edits.try_recv().is_err());
    app.press("git-files");
    app.wait_node("file-list");
    app.wait_node("choose-upload");
    app.wait_node("choose-download");
    app.press("add");
    app.press("protocol-FTP");
    app.wait("FTP 不加密");
    app.press("protocol-FTPS");
    app.wait("AUTH TLS");
    app.press("protocol-SFTP");
    app.wait("SFTP 走 SSH");
    app.press("protocol-Git");
    app.wait("Git 走 SSH");
    assert!(app.saved.try_recv().is_err());
}

#[test]
fn every_input_retains_node_identity_and_focus_across_keystrokes() {
    let app = Preview::new("dark", 1250.);
    let type_chars = |test_id: &str, steps: &[&str]| {
        app.wait_node(test_id);
        let original = app.nodes(test_id)[0];
        app.engine
            .control()
            .dispatch_event(original, EventKind::Focus, EventPayload::None);
        app.settle();
        for (idx, text) in steps.iter().enumerate() {
            app.engine.control().dispatch_event(
                original,
                EventKind::ChangeText,
                EventPayload::Text {
                    text: (*text).to_owned(),
                    count: (idx + 1) as u32,
                },
            );
            app.settle();
            let current = app.nodes(test_id);
            assert_eq!(
                current,
                vec![original],
                "input {test_id} was unmounted/recreated after typing {text:?}"
            );
        }
    };

    // 1. Dashboard search & Group dialog & Connection picker
    type_chars("search", &["F", "Fi", "Fix", ""]);
    app.press("add-group");
    type_chars("group-name", &["D", "De", "Dev"]);
    app.press("cancel-group");
    app.wait_hidden("group-name");
    app.press("graph-pick");
    type_chars("picker-search", &["p", "ph", "pho"]);
    app.press("picker-cancel");
    app.wait_hidden("picker-search");

    // 2. EditConnection: SSH password, publickey, FTP, ADB + verify persisted values on save
    app.press("add");
    for field in [
        "edit-name",
        "edit-folder",
        "edit-host",
        "edit-username",
        "edit-password",
        "edit-tags",
        "edit-description",
    ] {
        type_chars(field, &["a", "ab", "abc"]);
    }
    type_chars("edit-port", &["2", "22", "2222"]);
    app.press("save-edit");
    let saved = app.saved.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(saved["name"], "abc");
    assert_eq!(saved["host"], "abc");
    assert_eq!(saved["port"], "2222");
    assert_eq!(saved["username"], "abc");
    assert_eq!(saved["password"], "abc");
    assert_eq!(saved["description"], "abc");

    app.press("add");
    app.press("auth-publickey");
    type_chars("edit-key", &["/", "/k", "/key"]);
    type_chars("edit-passphrase", &["p", "pa", "pas"]);
    app.press("protocol-FTP");
    type_chars("edit-username", &["u", "us", "usr"]);
    type_chars("edit-password", &["s", "se", "sec"]);
    app.press("protocol-ADB");
    type_chars("edit-address", &["1", "10", "10.0.0.1:5555"]);
    type_chars("edit-code", &["9", "98", "987654"]);
    app.press("cancel-edit");
    app.wait_node("connection-grid");

    // 3. Topology forwards
    app.press("toggle-topology");
    app.wait_node("graph-forward-test");
    app.press("graph-forward-test");
    type_chars("forward-local", &["8", "80", "8080"]);
    type_chars("forward-dest", &["1", "12", "127.0.0.1"]);
    type_chars("forward-port", &["3", "30", "3000"]);
    app.press("toggle-topology");

    // 4. Files & multiline file editor & Git panel & Sidebar search
    app.press("files-test");
    app.wait("document.txt");
    type_chars("search", &["t", "te", "tes", ""]);
    type_chars("files-dir", &["/", "/t", "/tmp"]);
    type_chars("files-remote", &["/", "/d", "/document.txt"]);
    type_chars("files-local", &["/", "/l", "/local.txt"]);
    type_chars("files-dest", &["/", "/n", "/new.txt"]);
    app.press("file-document.txt");
    app.press("open-text");
    app.wait("保存文本");
    type_chars("file-text", &["h", "he", "hello world"]);
    app.press("files-git");
    type_chars("git-remote", &["t", "te", "team/repo.git"]);
    type_chars("git-local", &["/", "/w", "/work/repo"]);
    type_chars("git-branch", &["d", "de", "dev"]);

    // 5. Services dialog (git repo & ftp password)
    app.press("git-services");
    type_chars("service-repo", &["r", "re", "repo.git"]);
    app.press("service-ftp");
    app.wait("fixture command: ftp");
    app.press("service-check");
    app.wait_node("service-install");
    app.press("service-install");
    app.press("service-confirm");
    type_chars("ftp-password", &["p", "pw", "pwd1234567890"]);
    app.press("service-close");
    app.wait_hidden("service-panel");

    // 6. Terminal: interactive pty-input, directory-path, and command-input
    app.press("nav-终端");
    app.wait("PTY ready");
    type_chars("pty-input", &["l", "ls", "ls -la"]);
    type_chars("directory-path", &["/", "/v", "/var"]);
    app.press("toggle-pty");
    type_chars("command-input", &["e", "ec", "echo ok"]);

    // 7. MCP & ACP inputs
    app.press("nav-MCP");
    type_chars("mcp-client", &["c", "cu", "cursor"]);
    app.press("tab-acp");
    type_chars("acp-client", &["a", "ag", "agent"]);
    type_chars("acp-root", &["/", "/s", "/srv"]);

    // 8. Settings & Office inputs
    app.press("nav-设置");
    type_chars("import-ssh-path", &["/", "/e", "/etc/ssh/ssh_config"]);
    type_chars("office-address", &["1", "12", "127.0.0.1:2222"]);
    type_chars("office-key", &["s", "ss", "ssh-ed25519 AAAA"]);
}
