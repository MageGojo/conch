import { Clipboard, signal, Scroll, Text, View } from "nsh";
import { ContextMenu, Dialog, Input, MenuItem } from "nsh/base";
import { Button, Divider } from "./Controls";
import { type Glyph, Icon } from "./Icon";
import { openServices } from "./Services";
import { card, colors as c, fill, heading, label, row, input, focus } from "./theme";
import {
  action, call, groupTitle, namedGroups, machines, ungrouped, resetFilters, message,
  address,
  connect, openGit, fileOnly,
  disconnect,
  edit,
  error,
  type Machine,
  machine,
  notice,
  refresh,
  removeConnection,
  visit,
} from "./workspace";

// A virtual row can disappear while the confirmation is open. Keep only the
// displayed identity, never the selection or the row's next occupant.
type Target = { id: string; name: string; address: string };
const pending = signal<Target | null>(null);
// The same host can have a sidebar, canvas and list trigger. Only the clicked
// instance owns the popup, even when a previous row survives a page switch.
const menuOwner = signal(0);
let nextMenu = 0;
function menuState() {
  const id = ++nextMenu;
  return {
    open: () => menuOwner() === id,
    change: (event:{open:boolean}) => {
      if (event.open) menuOwner.set(id);
      else if (menuOwner() === id) menuOwner.set(0);
    },
  };
}

function Option(p: { id: string; icon: Glyph; text: string; danger?: boolean; run: () => void }) {
  const color = () => p.danger ? c().danger : c().fg;
  return (
    <MenuItem
      testID={"quick-" + p.id}
      accessibilityLabel={p.text}
      destructive={!!p.danger}
      onSelect={() => { menuOwner.set(0); p.run(); }}
      style={{
        ...row,
        height: 32,
        gap: 10,
        paddingHorizontal: 10,
        borderRadius: 6,
        cursor: "pointer",
        transitionProperty: "colors",
        transitionDuration: 85,
        transitionTimingFunction: "ease-out",
      }}
      hoverStyle={{ backgroundColor: c().hover }}
      focusStyle={{ backgroundColor: c().selected }}
      activeStyle={{ backgroundColor: c().tint }}
    >
      <Icon name={p.icon} size={15} color={p.danger ? c().danger : c().text} />
      <Text style={{ fontSize: 13, color: color() }}>{p.text}</Text>
    </MenuItem>
  );
}

export function ConnectionMenu(p: { item: Machine; trigger: JSX.Element }) {
  const id = p.item.connection_id;
  const popup=menuState();
  function choose(run: (m: Machine) => void) {
    const m = machine(id);
    if (m && p.item.connection_id === id) run(m);
    else error.set("连接已移除，请刷新列表。");
  }
  async function copy(m: Machine) {
    await action("copy-address", async () => {
      if (await Clipboard.writeText(address(m)) === "failed") throw Error("复制地址失败");
      notice.set("已复制连接地址");
    });
  }
  return (
    <ContextMenu
      open={popup.open()} onOpenChange={popup.change}
      trigger={p.trigger}
      margin={8}
      offset={3}
      popupStyle={{
        ...card(),
        width: 204,
        padding: 5,
        borderRadius: 11,
        boxShadow: "0 6px 24px #06142624",
        transitionProperty: "opacity, transform",
        transitionDuration: 125,
        transitionTimingFunction: "ease-out",
      }}
      popupStartingStyle={{ opacity: 0, transform: [{ translateY: -4 }, { scale: 0.98 }] }}
      popupEndingStyle={{ opacity: 0, transitionDuration: 85 }}
    >
      {popup.open() ? <>
      <Text numberOfLines={1} style={{ ...label(), paddingHorizontal: 10, paddingVertical: 7 }}>
        {p.item.name}
      </Text>
      {!fileOnly(id)?<Option id="terminal" icon="terminal" text="打开终端" run={() => choose(() => connect(id))} />:null}
      <Option id="files" icon="folder" text={p.item.protocol==="SSH"?"SFTP 文件管理":"文件管理"} run={() => choose(() => visit("文件", id))} />
      {p.item.protocol==="SSH"?<Option id="git" icon="branch" text="Git 仓库" run={() => choose(()=>openGit(id))}/>:null}
      {!fileOnly(id)?<Option id="monitor" icon="monitor" text="资源监控" run={() => choose(() => visit("监控", id))} />:null}
      <Divider />
      {p.item.protocol!=="ADB"?<Option id="services" icon="server" text={fileOnly(id)?"查看连接命令":"服务与连接命令…"} run={()=>choose(()=>openServices(id))}/>:null}
      <Option id="add-here" icon="plus" text="在此分组新增连接" run={() => choose(m => edit(undefined,m.folder))} />
      <Option id="new-group" icon="folder" text="新建分组…" run={() => openGroup("create")} />
      <Option id="move" icon="arrow" text="移动到分组…" run={() => choose(m => openGroup("move",m.folder,m.connection_id))} />
      <Option id="edit" icon="edit" text="编辑连接" run={() => choose(edit)} />
      <Option id="copy" icon="copy" text="复制连接地址" run={() => choose(copy)} />
      <Option id="refresh" icon="reboot" text="刷新连接列表" run={() => action("refresh", refresh)} />
      {p.item.connected
        ? (
          <>
            <Divider />
            <Option
              id="reconnect"
              icon="cable"
              text="重新连接"
              run={() => choose(() => connect(id, true))}
            />
            <Option
              id="disconnect"
              icon="power"
              text="断开连接"
              run={() => choose(() => disconnect(id))}
            />
          </>
        )
        : null}
      <Divider />
      <Option
        id="remove"
        icon="trash"
        text="删除连接…"
        danger
        run={() => choose((m) => pending.set({ id, name: m.name, address: address(m) }))}
      />
      </> : null}
    </ContextMenu>
  );
}

export function RemoveConnectionDialog() {
  function accept() {
    const target = pending();
    if (!target) return;
    pending.set(null);
    const m = machine(target.id);
    if (!m || m.name !== target.name || address(m) !== target.address) {
      error.set("连接信息已改变，未删除。请重新核对。");
      return;
    }
    removeConnection(target.id);
  }
  return (
    <Dialog
      role="alertdialog"
      accessibilityLabel="确认删除连接"
      animation="fade"
      open={!!pending()}
      onOpenChange={({ open }) => {
        if (!open) pending.set(null);
      }}
      backdropStyle={{ backgroundColor: "#06142666" }}
      style={{ ...card(), margin: "auto", width: 420, padding: 20, gap: 14 }}
    >
      <View style={{ ...row, gap: 9 }}>
        <Icon name="trash" color={c().danger} size={20} />
        <Text style={heading()}>确认删除连接？</Text>
      </View>
      <View style={{ padding: 12, borderRadius: 8, backgroundColor: c().input, gap: 5 }}>
        <Text numberOfLines={2} style={{ color: c().fg, fontSize: 14, fontWeight: "600" }}>
          {pending()?.name}
        </Text>
        <Text numberOfLines={4} style={label()}>{pending()?.address}</Text>
      </View>
      <Text style={{ fontSize: 13, color: c().text }}>
        将断开此连接并移除本地记录，不会删除设备上的文件。
      </Text>
      <View style={{ ...row, gap: 10 }}>
        <View style={fill} />
        <Button id="keep-connection" text="取消" click={() => pending.set(null)} />
        <Button id="remove-connection" kind="danger" text="确认删除" icon="trash" click={accept} />
      </View>
    </Dialog>
  );
}


type GroupAction = "create" | "rename" | "delete" | "move";
type Change = { kind: GroupAction; from: string; id: string; members: string[] };
const change = signal<Change | null>(null);
export function openGroup(kind: GroupAction, from = "", id = "") {
  const members = machines().filter(m => m.folder === from).map(m => m.connection_id);
  change.set({kind, from, id, members});
}

export function GroupMenu(p: { title?: string; trigger: JSX.Element }) {
  const current = () => p.title || "";
  const popup=menuState();
  return (
    <ContextMenu open={popup.open()} onOpenChange={popup.change} trigger={p.trigger} margin={8} offset={3}
      popupStyle={{...card(),width:202,padding:5,boxShadow:"0 6px 24px #06142624"}}>
      {popup.open() ? <>
      <Text numberOfLines={1} style={{...label(),padding:8}}>{groupTitle(current()) || "连接分组"}</Text>
      <Option id="add-here" icon="plus" text="新增连接" run={() => edit(undefined,current() || ungrouped)}/>
      <Option id="new-group" icon="folder" text="新建分组…" run={() => openGroup("create")}/>
      {current() && current() !== ungrouped
        ? <>
            <Divider/>
            <Option id="rename-group" icon="edit" text="重命名分组…" run={() => openGroup("rename",current())}/>
            <Option id="delete-group" icon="trash" danger text="删除分组…" run={() => openGroup("delete",current())}/>
          </>
        : null}
      </> : null}
    </ContextMenu>
  );
}

function GroupForm(p:{request:Change}) {
  const req=p.request;
  const text=signal(req.kind==="rename"?req.from:"");
  const saving=signal(false), failure=signal("");
  const titles={create:"新建分组",rename:"重命名分组",delete:"删除分组",move:"移动到分组"};
  async function apply(to=""){
    if (saving() || change()!==req)return;
    saving.set(true);
    failure.set("");
    const value=text().trim();
    const request=req.kind==="move"?{kind:req.kind,id:req.id,from:req.from,to}
      :req.kind==="delete"?{kind:req.kind,from:req.from,members:req.members}
      :req.kind==="rename"?{kind:req.kind,from:req.from,name:value}
      :{kind:req.kind,name:value};
    try{
      await call("group",request);
      await refresh();
      resetFilters(req.kind==="delete" ? ungrouped : req.kind==="move" ? to : value);
      if(change()===req)change.set(null);
    }catch(e){failure.set(message(e));}
    finally{saving.set(false);}
  }
  return <View style={{gap:14}}>
    <Text style={heading()}>{titles[req.kind]}</Text>
    <If
      when={req.kind==="delete"}
      else={
        <If
          when={req.kind==="move"}
          else={
            <Input testID="group-name" autoFocus value={text()} placeholder="分组名称"
              style={input()} focusStyle={focus()} onChange={({value})=>text.set(value)}
              onSubmit={()=>apply()}/>
          }
        >
          <Scroll smoothWheel style={{height:210}}>
            <Each of={[...new Set([ungrouped,...namedGroups()])].filter(v=>v!==req.from)} key={v=>v}>{v=>
              <Button id={"move-to-"+v()} icon="folder" text={groupTitle(v())} click={()=>apply(v())}/>
            }</Each>
            <If when={!namedGroups().some(n=>n!==req.from) && req.from===ungrouped}>
              <Button id="move-new" text="新建分组" icon="plus" click={()=>openGroup("create")}/>
            </If>
          </Scroll>
        </If>
      }
    >
      <Text style={label()}>{"删除「"+groupTitle(req.from)+"」后，"+req.members.length+" 个连接将移入未分组。不会删除连接、凭据或远程文件。"}</Text>
    </If>
    <If when={!!failure()}><Text style={{...label(),color:c().danger}}>{failure()}</Text></If>
    <View style={{...row,gap:8}}><View style={fill}/>
      <Button id="cancel-group" text="取消" click={()=>{if(!saving())change.set(null);}}/>
      <If when={req.kind!=="move"}><Button id="confirm-group" text={saving()?"正在保存…":req.kind==="delete"?"确认删除分组":"保存"}
        kind={req.kind==="delete"?"danger":"primary"} click={()=>apply()}/></If>
    </View>
  </View>;
}

export function GroupDialog() {
  return <Dialog open={!!change()} animation="fade" accessibilityLabel="管理连接分组"
    onOpenChange={({open})=>{if(!open)change.set(null);}}
    backdropStyle={{backgroundColor:"#06142666"}} style={{...card(),margin:"auto",width:410,padding:20}}>
    <Each of={change()?[change()!]:[]} key={r=>r.kind+":"+r.from}>{r=><GroupForm request={r()}/>}</Each>
  </Dialog>;
}
