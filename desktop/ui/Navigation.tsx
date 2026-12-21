import { ConnectionMenu, GroupMenu, openGroup } from "./ConnectionMenu";
import { LayoutAnimation, reduceMotion, signal, List, Scroll, Text, View, windowSize } from "nsh";
import { Collapsible, Input } from "nsh/base";
import { Badge, Button, Divider, Dot, Hint } from "./Controls";
import { type Glyph, Icon } from "./Icon";
import { center, colors as c, fill, focus, heading, input, row } from "./theme";
import {
  address,
  acp, acpWaiting, mcpBusy, service, showAgent, toggleMcp, waiting,
  change,
  collapsed,
  connect,
  disconnect,
  edit,
  editor,
  groupTitle,
  treeGroups,
  type Machine,
  machine,
  machines,
  type Page,
  page,
  pages,
  platform, primary, fileOnly,
  preferences,
  treeQuery,
  selected,
  showConnections,
  sidebarHidden as hidden,
  connecting,
  toggleGroup,
  transfers,
  version,
  visit,
} from "./workspace";

const icons: Record<Page, Glyph> = {
  连接: "server",
  终端: "terminal",
  文件: "folder",
  监控: "monitor",
  MCP: "network",
  设置: "settings",
};

const supportsSidebar = () => ["文件","监控"].includes(page()) && windowSize().width >= 720;
export const sidebarWidth = () =>
  !supportsSidebar() || hidden() ? 0 : windowSize().width < 980 ? 212 : 264;

function NavItem(p: { to: Page }) {
  const active = () => !editor() && (page()==="文件"?"终端":page()) === p.to;
  return (
    <View
      role="button"
      testID={"nav-" + p.to}
      accessibilityLabel={p.to}
      tooltip={<Hint text={p.to==="MCP"?"MCP / ACP":p.to} />}
      onPress={() => p.to === "连接" ? showConnections() : p.to==="MCP" ? showAgent("MCP") : visit(p.to)}
      style={{ ...row, ...center, height: 46, cursor: "pointer" }}
    >
      {active()
        ? (
          <View
            style={{
              position: "absolute",
              left: 0,
              width: 3,
              height: 22,
              borderRadius: 2,
              backgroundColor: c().accent,
            }}
          />
        )
        : null}
      <View
        style={{
          ...center,
          width: 38,
          height: 38,
          borderRadius: 9,
          backgroundColor: active() ? c().selected : "transparent",
        }}
        hoverStyle={{ backgroundColor: active() ? c().selected : c().hover }}
      >
        <Icon name={icons[p.to]} size={20} color={active() ? c().accent : c().text} />
      </View>
    </View>
  );
}

export function Navigation() {
  return (
    <View style={{ width: 56, paddingVertical: 12, backgroundColor: c().side }}>
      <View
        style={{
          ...center,
          marginBottom: 16,
          alignSelf: "center",
          width: 34,
          height: 34,
          borderRadius: 9,
          backgroundColor: c().brand,
        }}
      >
        <Icon name="terminal" size={21} color={c().ink} />
      </View>
      <Each of={pages.filter((p) => p !== "设置")} key={(p) => p}>{(p) => <NavItem to={p()} />}</Each>
      <View style={fill} />
      {supportsSidebar()
        ? (
          <View style={{ alignSelf: "center" }}>
            <Button
              text={hidden() ? "显示侧栏" : "收起侧栏"}
              id="toggle-sidebar"
              icon="panel"
              iconOnly
              click={() => {
                if(!reduceMotion())LayoutAnimation.configureNext({duration:185,update:{type:"easeInEaseOut"},create:{type:"easeInEaseOut",property:"opacity"},delete:{type:"easeInEaseOut",property:"opacity"}});
                hidden.set(!hidden());
              }}
            />
          </View>
        )
        : null}
      <NavItem to="设置" />
    </View>
  );
}

// Match the virtual list estimate to the actual two-line row.
const connectionHeight = 35;

function ConnectionRow(p: { machine: Machine }) {
  const item = () => p.machine;
  const id = () => item().connection_id;
  const selectedHere = () => selected() === id();
  const phone = () => ["iOS","Android","ADB"].includes(platform(item()));
  let last: { id: string; at: number } | undefined;
  function activate() {
    const now = Date.now();
    const target = id();
    if (last?.id === target && now - last.at < 350) primary(target);
    else if(fileOnly(target) && (page()==="终端"||page()==="监控")) visit("文件",target);
    else visit(page(), target);
    last = { id: target, at: now };
  }
  const trigger = (
    <View
      style={{
        ...row,
        gap: 3,
        height: connectionHeight,
        marginLeft: 34,
        marginRight: 8,
        paddingRight: 4,
        borderRadius: 6,
        borderLeftWidth: 2,
        borderLeftColor: selectedHere() ? c().accent : "transparent",
        backgroundColor: selectedHere() ? c().selected : "transparent",
      }}
      hoverStyle={{ backgroundColor: selectedHere() ? c().selected : c().hover }}
    >
      <View
        role="button"
        testID={"tree-" + id()}
        onPress={activate}
        accessibilityLabel={item().name}
        style={{ ...fill, ...row, paddingLeft: 9, cursor: "pointer", height: connectionHeight, gap: 8 }}
      >
        <Dot compact online={item().connected} />
        <View style={{ ...fill, gap: 1 }}>
          <View style={{ ...row, gap: 5 }}>
            <Text
              style={{
                numberOfLines: 1,
                minWidth: 0,
                flexShrink: 1,
                color: selectedHere() ? c().accent : c().fg,
                fontWeight: selectedHere() ? "600" : "400",
                fontSize: 12,
              }}
            >
              {item().name}
            </Text>
            <Icon
              name={phone() ? "phone" : item().auth_method === "publickey" ? "key" : "lock"}
              size={11}
              color={phone() ? c().accent : c().muted}
            />
          </View>
          <Text
            style={{
              numberOfLines: 1,
              textOverflow: "ellipsis-middle",
              color: c().muted,
              fontSize: 10.5,
            }}
          >
            {address(item())}
          </Text>
        </View>
      </View>
      <Button
        id={"more-" + id()}
        text="编辑连接"
        icon="more"
        compact
        iconOnly
        kind="subtle"
        click={() => edit(item())}
      />
    </View>
  );
  return <ConnectionMenu item={item()} trigger={trigger} />;
}

export function Chevron(p:{open:boolean}) {
  return <View style={{transform:[{rotate:p.open?"90deg":"0deg"}],transitionProperty:"transform",
      transitionDuration:reduceMotion()?0:160,transitionTimingFunction:"ease-out"}}>
    <Icon name="right" size={13} color={c().muted}/>
  </View>;
}

function Group(p: { title: string; members: Machine[] }) {
  const open = () => !collapsed().includes(p.title);
  const trigger = (
    <View style={{...row, marginHorizontal:6, paddingRight:8, borderRadius:7, height:38}}
        hoverStyle={{backgroundColor:c().hover}}>
      <View testID={"group-"+p.title} role="button" accessibilityState={{expanded:open()}}
          onPress={() => toggleGroup(p.title)}
          style={{...fill,...row,height:38,gap:6,paddingLeft:8,cursor:"pointer"}}>
        <Chevron open={open()}/>
        <Icon name="folder" size={15} color={c().text}/>
        <Text numberOfLines={1} style={{...fill,fontSize:13,fontWeight:"600",color:c().fg}}>
          {groupTitle(p.title)}
        </Text>
        <Badge text={String(p.members.length)}/>
      </View>
    </View>
  );
  return <View style={{marginTop:2}}>
    <GroupMenu title={p.title} trigger={trigger}/>
    <Collapsible open={open()} reveal content={
      <View>
        <List viewport="parent" each={p.members} estimatedItemSize={connectionHeight} keyExtractor={m=>m.connection_id}>
          {m=><ConnectionRow machine={m()}/>}
        </List>
        {!p.members.length?<View style={{paddingLeft:30}}>
          <Button text="添加到此组" compact icon="plus" click={()=>edit(undefined,p.title)}/>
        </View>:null}
      </View>
    }/>
  </View>;
}

function GroupList(){
  const open=signal(true);
  const bar=(
    <View style={{...row,marginHorizontal:10,paddingLeft:4}}>
      <View role="button" testID="groups-toggle" accessibilityState={{expanded:open()}}
        onPress={()=>open.set(!open())} style={{...fill,...row,height:32,gap:6,cursor:"pointer"}}>
        <Chevron open={open()}/>
        <Text style={{fontSize:12,color:c().muted,fontWeight:"600"}}>连接分组</Text>
      </View>
      <Button id="add-group" text="新建分组" iconOnly compact icon="plus" click={()=>openGroup("create")}/>
    </View>
  );
  return <View>
    <GroupMenu trigger={bar}/>
    <Collapsible reveal open={open()||!!treeQuery()} content={
      <View>
        <Each of={treeGroups()} key={g=>g[0]}>{group=><Group title={group()[0]} members={group()[1]}/>}</Each>
        {!treeGroups().length?<Text style={{padding:15,color:c().muted,fontSize:12}}>
          {machines().length?"没有匹配项":"暂无分组"}
        </Text>:null}
      </View>
    }/>
  </View>;
}

export function ThemeButton() {
  return (
    <Button
      iconOnly
      id="switch-theme"
      text={preferences().theme === "dark" ? "切换浅色" : "切换深色"}
      icon={preferences().theme === "dark" ? "sun" : "moon"}
      click={() => change({ theme: preferences().theme === "dark" ? "light" : "dark" })}
    />
  );
}

export function ConnectionSearch(p: { value: string; change: (value: string) => void }) {
  return (
    <View
      style={{
        ...row,
        borderRadius: 8,
        borderWidth: 1,
        borderColor: c().line,
        paddingHorizontal: 10,
        gap: 9,
        height: 34,
        backgroundColor: c().tile,
      }}
      focusWithinStyle={focus()}
    >
      <Icon name="search" size={15} color={c().muted} />
      <Input
        testID="search"
        value={p.value}
        placeholder="搜索连接 / 主机 / 分组"
        style={{
          ...input(),
          height: 30,
          flex: 1,
          borderWidth: 0,
          backgroundColor: "transparent",
          paddingHorizontal: 0,
          fontSize: 12,
        }}
        onChange={({ value }) => p.change(value)}
      />
      {p.value
        ? <Button id="clear-search" text="清空搜索" icon="close" compact iconOnly click={() => p.change("")} />
        : null}
    </View>
  );
}

export function Sidebar() {
  return (
    <View
      style={{
        width: sidebarWidth(),
        flexShrink: 0,
        backgroundColor: c().side,
        borderRightWidth: 1,
        borderColor: c().subtle,
      }}
    >
      <View style={{ ...row, height: 55, paddingHorizontal: 14 }}>
        <Text style={{ ...heading(), flex: 1, fontSize: 17 }}>Conch</Text>
        <ThemeButton />
      </View>
      <Divider />
      <View style={{ marginHorizontal: 12, marginVertical: 9 }}>
        <ConnectionSearch value={treeQuery()} change={value => {
          treeQuery.set(value);
          collapsed.set([]);
        }} />
      </View>
      <Scroll smoothWheel testID="connection-tree" style={fill} contentStyle={{ paddingVertical: 7 }}>
        <Each of={[page()]} key={v=>v}>{()=><GroupList/>}</Each>
      </Scroll>
      {!editor()
        ? (
          <View>
            <Divider />
            <View style={{ padding: 12 }}>
              <Button wide text="添加连接" id="add" icon="plus" kind="primary" click={() => edit()} />
            </View>
          </View>
        )
        : null}
    </View>
  );
}

export function StatusBar() {
  const current = () => machine(selected());
  return (
    <View
      style={{
        ...row,
        height: 28,
        paddingHorizontal: 15,
        gap: 7,
        borderTopWidth: 1,
        borderColor: c().subtle,
        backgroundColor: c().side,
      }}
    >
      <Icon name="bolt" size={12} color={current()?.connected ? c().good : c().muted} />
      <Text style={{ fontSize: 11, color: c().text }}>{current()?.connected ? "已连接" : "未连接"}</Text>
      <View style={{ width: 8 }} />
      <Icon name="folder" size={12} color={c().muted} />
      <Text style={{ fontSize: 11, color: c().text }}>
        {(current() && current()?.protocol !== "SSH" ? current()?.protocol : "SFTP") +
          (transfers() ? " 传输中 · " + transfers() : " 待命")}
      </Text>
      <View style={{width:1,height:14,backgroundColor:c().line,marginHorizontal:5}} />
      <View testID="mcp-status" role="button" onPress={()=>showAgent("MCP")}
        style={{...row,gap:5,height:26,cursor:"pointer"}}>
        <Dot compact online={service().running}/>
        <Text style={{fontSize:11,fontWeight:"600",color:waiting()?c().danger:service().running?c().good:c().text}}>
          {waiting()?"MCP · "+waiting()+" 待审批":service().running?"MCP 已开启":"MCP 已关闭"}
        </Text>
      </View>
      <View role="checkbox" testID="quick-mcp-toggle" accessibilityLabel="MCP 服务开关"
        accessibilityState={{checked:service().running,busy:mcpBusy()}}
        tooltip={<Hint text={service().running?"停止 MCP":"启动 MCP"}/>}
        onPress={toggleMcp} style={{...center,width:35,height:27,cursor:"pointer",opacity:mcpBusy()?0.55:1}}>
        <View style={{width:32,height:18,padding:2,borderRadius:9,backgroundColor:service().running?c().brand:c().quiet}}>
          <View style={{width:14,height:14,borderRadius:7,backgroundColor:"#FFFFFF",
            transform:[{translateX:service().running?14:0}],transitionProperty:"transform",
            transitionDuration:reduceMotion()?0:150,transitionTimingFunction:"ease-out"}}/>
        </View>
      </View>
      <View testID="acp-status" role="button" onPress={()=>showAgent("ACP")}
        style={{...row,height:26,cursor:"pointer",gap:5}}>
        <Dot compact online={acp().running}/>
        <Text style={{fontSize:11,fontWeight:"600",color:acpWaiting()?c().danger:acp().running?c().good:c().text}}>
          {acpWaiting()?"ACP 待审批":acp().running?"ACP 已开启":"ACP"}
        </Text>
      </View>
      <Text numberOfLines={1} style={{...fill,textAlign:"right",fontSize:11,color:c().muted}}>
        {current() ? "当前：" + address(current()!) : "Conch · v" + version}
      </Text>
    </View>
  );
}

export function ConnectionActions() {
  return (
    <>
      {selected()
        ? (
          <View style={{ ...row, gap: 5 }}>
            <Button compact text={connecting() === selected() ? "连接中…" : machine(selected())?.connected ? "重新连接" : "连接"}
              id="current-connect" icon="reboot" click={() => connect(selected(), true, page())} />
            {machine(selected())?.connected
              ? (
                <Button compact text="断开" icon="power" kind="danger" id="current-disconnect"
                  click={() => disconnect(selected())} />
              )
              : null}
          </View>
        )
        : null}
    </>
  );
}
