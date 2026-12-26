import { GraphCanvas } from "./GraphCanvas";
import { ConnectionMenu } from "./ConnectionMenu";
import { cleanup, computed, effect, signal, Scroll, Text, View } from "nsh";
import { Badge, Button, Divider, Field } from "./Controls";
import { Icon } from "./Icon";
import { card, colors as c, fill, heading, label, row } from "./theme";
import {
  action, address, call, chooseConnection, connect, connecting, disconnect, edit,
  machine, machines, name, refresh, select, selected, tabs, visit, groups, fileOnly, openGit,
} from "./workspace";

type State = "active" | "idle" | "failed" | "connecting";
type Route = { id: string; listen: number; destination: string; port: number };
type Snapshot = { state: Record<string, State>; routes: Route[]; files: Record<string, number> };
type Node = { id: string; state: State | "offline"; routes: Route[]; files: number };
const labels = { active: "活动", idle: "空闲", failed: "异常", connecting: "连接中", offline: "未连接" };
const connected = (n: Node) => n.state === "active" || n.state === "idle";
const color = (s: Node["state"]) =>
  s === "failed" ? c().danger : s === "active" ? c().good : s === "connecting" ? c().accent : c().muted;


function Metric(p: { title: string; value: string }) {
  return (
    <View style={{ ...fill, backgroundColor: c().canvas, padding: 8, borderRadius: 7, gap: 4 }}>
      <Text style={label()}>{p.title}</Text>
      <Text style={heading()}>{p.value}</Text>
    </View>
  );
}

function Endpoint(p: { node: Node; toggle: () => void }) {
  const id = () => p.node.id;
  const offline = () => p.node.state === "offline";
  const busy = () => p.node.state === "connecting" || connecting() === id();
  const tile = (
    <View
      testID={(offline() ? "graph-preview-" : "graph-node-") + id()}
      style={{
        ...card(), height: 108, overflow:"hidden",
        boxShadow: "0 3px 12px #07142a14",
        borderColor: selected() === id() ? c().accent : c().line,
      }}
    >
      <View style={{height:3,backgroundColor:color(p.node.state)}}/>
      <View role="button" testID={"graph-select-" + id()} onPress={() => select(id())}
        style={{ ...row, paddingHorizontal:12, gap:10, height:60, cursor:"grab",backgroundColor:c().side }}>
        <View style={{padding:8,borderRadius:8,backgroundColor:p.node.state==="active"?c().goodBg:c().soft}}>
          <Icon name="network" size={16} color={color(p.node.state)} />
        </View>
        <View style={{...fill,gap:5}}>
          <View style={{...row,gap:8}}>
            <Text numberOfLines={1} style={{ ...heading(), flexShrink:1, fontSize:14 }}>{name(id())}</Text>
            <Badge text={machine(id())?.protocol || "—"}/>
          </View>
          <Text numberOfLines={1} style={label()}>{machine(id()) ? address(machine(id())!) : ""}</Text>
        </View>
      </View>
      <Divider/>
      <View style={{ ...row, gap: 3, paddingHorizontal:9,height:42 }}>
        <View style={{...row,gap:4,paddingHorizontal:5,paddingVertical:3,borderRadius:6,
          backgroundColor:p.node.state==="active"?c().goodBg:c().canvas}}>
          <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: color(p.node.state) }} />
          <Text style={{ ...label(), color: color(p.node.state) }}>{labels[p.node.state]}</Text>
        </View>
        <View style={fill} />
        {connected(p.node) && machine(id())?.protocol === "SSH"
          ? <Button compact id={"graph-forward-" + id()} text={"转发 " + p.node.routes.length}
              icon="cable" click={p.toggle} />
          : null}
        {machine(id())?.protocol === "SSH"
          ? <Button compact iconOnly text="Git" icon="branch" id={"graph-git-"+id()} click={()=>openGit(id())} /> : null}
        <Button compact iconOnly id={"graph-files-" + id()} icon="folder" text={machine(id())?.protocol==="SSH"?"SFTP":"文件"}
          click={() => visit("文件", id())} />
        <Button compact id={"graph-connect-" + id()} kind="accent"
          icon={p.node.state === "failed" ? "reboot" : fileOnly(id()) ? "folder" : "terminal"}
          text={busy() ? "连接中…" : connected(p.node) ? (fileOnly(id()) ? "文件" : "终端") : offline() ? "连接" : "重试"}
          click={() => {
            if (busy()) return;
            if (connected(p.node)) visit(fileOnly(id()) ? "文件" : "终端", id());
            else connect(id(), p.node.state === "failed");
          }} />
        {connected(p.node)
          ? <Button compact iconOnly id={"graph-stop-" + id()} icon="power" kind="danger"
              text="断开" click={() => disconnect(id())} />
          : null}
      </View>
    </View>
  );
  return <ConnectionMenu item={machine(id())!} trigger={tile} />;
}

function Forwards(p: { id: string; routes: Route[]; reload: () => Promise<void> }) {
  const local = signal("0"), destination = signal("127.0.0.1"), port = signal("");
  function change(route?: Route) {
    const id = p.id;
    action("forward:" + id, async () => {
      if (route && route.id !== id) return;
      await call("forward", {
        id, action: route ? "stop" : "start", listen: route ? String(route.listen) : local(),
        destination: destination(), port: port(),
      });
      await p.reload();
    });
  }
  return (
    <View testID={"forward-form-" + p.id} style={{ padding: 14, gap: 9 }}>
      <Text style={heading()}>{"本地转发 · " + name(p.id)}</Text>
      <Text style={label()}>本机仅监听回环地址。端口 0 表示自动分配。</Text>
      <View style={{ ...row, gap: 8 }}>
        <View style={{ width: 86 }}><Field id="forward-local" hint="本机端口" value={local()} change={v => local.set(v)} /></View>
        <Icon name="arrow" />
        <View style={fill}><Field id="forward-dest" hint="目标主机" value={destination()} change={v => destination.set(v)} /></View>
        <View style={{ width: 90 }}><Field id="forward-port" hint="目标端口" value={port()} change={v => port.set(v)} /></View>
        <Button text="启动" kind="accent" click={() => change()} />
      </View>
      <Each of={p.routes} key={r => String(r.listen)}>{r =>
        <View style={{ ...row, gap: 6 }}>
          <Text style={{ ...label(), ...fill }}>{"127.0.0.1:" + r().listen + "  →  " + r().destination + ":" + r().port}</Text>
          <Button compact text="停止" kind="danger" click={() => change(r())} />
        </View>
      }</Each>
    </View>
  );
}

// Optional full canvas, independent of the saved connection grid.
export function Topology() {
  const data = signal<Snapshot>({ state: {}, routes: [], files: {} });
  const filter = signal("会话"), reset = signal(0), live = signal(true);
  const target = signal(""), warning = signal(""), ready = signal(false);
  let mounted = true, revision = 0, pending = false;
  async function poll(manual = false) {
    if (!mounted || (!manual && (pending || !live()))) return;
    const request = ++revision;
    pending = true;
    try {
      const next = await call<Snapshot>("topology");
      if (!mounted || request !== revision) return;
      if (JSON.stringify(next) !== JSON.stringify(data())) data.set(next);
      warning.set("");
      ready.set(true);
      if (!["active", "idle"].includes(next.state[target()])) target.set("");

    } catch {
      if (mounted && request === revision) warning.set("无法读取会话状态，请刷新。");
    } finally {
      if (request === revision) pending = false;
    }
  }
  const nodes = computed<Node[]>(() => Object.keys(data().state)
    .filter(id => !!machine(id))
    .map(id => ({
      id, state: data().state[id], routes: data().routes.filter(r => r.id === id),
      files: machine(id)?.protocol === "SSH" ? data().files[id] || 0 : 0,
    })));
  const scope = computed(() => groups()
    .flatMap(([, members]) => members.map(c => c.connection_id)));
  const shown = computed<Node[]>(() => {
    const catalog = new Map(nodes().map(n => [n.id,n]));
    const matches: Node[] = [];
    for (const id of scope()) {
      const node = catalog.get(id);
      if (filter() === "转发" && !node?.routes.length) continue;
      if (filter() === "异常" && node?.state !== "failed") continue;
      if (filter() === "会话" && !node && selected() !== id) continue;
      matches.push(node || {id,state:"offline",routes:[],files:0});
    }
    return matches;
  });
  const links = computed(() => shown().map(n=>({
    id:n.id,color:color(n.state),online:connected(n),offline:n.state==="offline",
  })));
  const count = (state: State) => nodes().filter(n => n.state === state).length;
  const terminals = () => nodes().filter(n => connected(n) && tabs().includes(n.id)).length;
  const chooseFilter = (f:string) => { target.set(""); filter.set(f); };
  effect(() => {
    if (selected()) chooseFilter("会话");
  });
  const reload = async () => { await Promise.all([refresh(), poll(true)]); };
  function toggleLive() {
    live.set(!live());
    if (live()) poll(true);
    else { revision++; pending = false; }
  }
  poll();
  const timer = setInterval(() => poll(), 1500);
  cleanup(() => { mounted = false; revision++; clearInterval(timer); });
  const hub = (
    <View testID="graph-hub" style={{ ...card(), ...fill, overflow:"hidden", borderColor:c().accent,boxShadow:"0 4px 18px #1479bc21" }}>
      <View style={{ ...row, paddingHorizontal:14, height:42, gap:9,backgroundColor:c().side }}>
        <Icon name="laptop" color={c().accent} size={19}/><Text style={heading()}>此电脑</Text>
        <View style={fill}/>
        <Button compact iconOnly text="本机监控" icon="monitor" click={()=>visit("监控","")}/>
      </View>
      <Divider/>
      <View style={{...fill,padding:10,gap:8}}>
        <View style={{...row,...fill,gap:7}}>
          <Metric title="连接池" value={String(nodes().filter(connected).length)}/>
          <Metric title="终端" value={terminals()+" + "+(tabs().includes("") ? 1 : 0)}/>
        </View>
        <View style={{...row,...fill,gap:7}}>
          <Metric title="SFTP" value={String(nodes().reduce((sum,n)=>sum+n.files,0))}/>
          <Metric title="端口转发" value={String(data().routes.length)}/>
        </View>
      </View>
    </View>
  );
  const empty = (
    <View style={{...card(),padding:14,gap:10}}>
      <Text style={heading()}>{filter()!=="会话"?"没有匹配的会话":ready()?"暂无运行中的会话":"正在读取会话…"}</Text>
      {filter()!=="会话" ? <Button id="graph-clear" text="返回会话" kind="accent" click={()=>chooseFilter("会话")}/>
        : machines().length ? <Button id="empty-pick" text="选择连接" kind="accent" click={chooseConnection}/>
        : <Button id="empty-create" text="添加连接" kind="accent" click={()=>edit()}/>}
    </View>
  );
  return (
    <View testID="topology-page" style={{ ...fill, backgroundColor:c().surface }}>
      <View style={{ ...row, paddingHorizontal:14, paddingVertical:8, gap:7, flexWrap:"wrap" }}>
        <Icon name="network" color={c().accent} />
        <Text style={label()}>{count("active")+" 活动 · "+count("idle")+" 空闲 · "+count("failed")+" 异常"}</Text>
        <Button compact id="live-graph" text={live()?"实时":"已暂停"} kind={live()?"accent":"plain"} click={toggleLive}/>
        <View style={fill}/>
        {["会话","全部","转发","异常"].map(f=>
          <Button compact id={"graph-"+f} text={f} kind={filter()===f?"accent":"plain"} click={()=>chooseFilter(f)}/>
        )}
        <Button compact text="刷新" id="graph-refresh" iconOnly icon="reboot" click={()=>action("snapshot",reload)}/>
        <Button compact text="重置布局" id="graph-reset" icon="history"
          click={()=>{chooseFilter("会话");reset.set(reset()+1);poll(true);}}/>
      </View>
      <Divider/>
      <If when={!!warning()}><Text style={{...label(),color:c().danger,padding:8}}>{warning()}</Text></If>
      <GraphCanvas links={links()} hub={hub} empty={empty} reset={reset()}
        node={id=><Endpoint node={shown().find(n=>n.id===id) || {id,state:"offline",routes:[],files:0}}
          toggle={()=>target.set(id===target()?"":id)} />}/>
      <Each of={shown().filter(n=>n.id===target()&&connected(n))} key={n=>n.id}>{n=>
        <View style={{position:"absolute",zIndex:9,bottom:62,left:12,right:12,...card(),maxHeight:245,overflow:"hidden"}}>
          <Scroll smoothWheel><Forwards id={n().id} routes={n().routes} reload={reload}/></Scroll>
          <Button text="关闭转发面板" compact click={()=>target.set("")}/>
        </View>
      }</Each>
    </View>
  );
}
