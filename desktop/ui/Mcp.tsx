import { cleanup, Clipboard, Scroll, signal, Text, View, windowSize } from "nsh";
import { Collapsible } from "nsh/base";
import { Activity } from "./Activity";
import { Acp } from "./Acp";
import { acp, acpGrant, grant as mcpGrant, manageAcp, acpBusy, agentTab, showAgent, mcpBusy, toggleMcp } from "./workspace";
import { Button, Divider, Dot, Field } from "./Controls";
import { type Glyph, Icon } from "./Icon";
import { card, center, colors as c, fill, heading, label, row } from "./theme";
import { action, call, change, chooseConnection, selected, machine, manage, name, notice, preferences, service } from "./workspace";

// Localize the enabled router entries, not a second definition of available tools.
const labels: Record<string, [Glyph, string]> = {
  ssh_session_open: ["cable", "打开或复用持久会话"],
  ssh_stats: ["monitor", "读取资源快照（只读）"],
  ssh_exec: ["terminal", "在已建立的会话上执行命令"],
  ssh_read_file: ["file", "读取远程文件"],
  ssh_write_file: ["file", "写入或覆盖远程文件"],
  ssh_list_dir: ["folder", "列出远程目录"],
  ssh_sessions_list: ["cable", "列出当前活跃会话"],
  ssh_session_close: ["cable", "关闭持久会话"],
  r_shell_ssh_connections_list: ["server", "列出已保存的连接（脱敏）"],
  r_shell_ssh_connection_create: ["server", "创建并保存连接"],
  r_shell_ssh_connection_update: ["server", "更新已保存的连接"],
  r_shell_ssh_connection_delete: ["server", "删除已保存的连接"],
  r_shell_ssh_tabs_list: ["terminal", "列出已打开的终端标签"],
};
const order = Object.keys(labels);
const entries = () =>
  [...service().tools].sort(([a], [b]) => {
    const rank = (key: string) => order.includes(key) ? order.indexOf(key) : order.length;
    return rank(a) - rank(b);
  });

function Tool(p: { tool: [string, string]; index: number }) {
  const [name, description] = p.tool;
  const [icon, title] = labels[name] || ["terminal", description];
  const small = () => windowSize().width < 935;
  return (
    <View
      testID={"tool-" + name}
      style={{
        ...row,
        minHeight: 55,
        paddingHorizontal: 16,
        gap: 13,
        borderTopColor: c().subtle,
        borderTopWidth: p.index ? 1 : 0,
      }}
      hoverStyle={{ backgroundColor: c().hover }}
    >
      <View style={{ ...center, width: 30, height: 30, borderRadius: 8, backgroundColor: c().soft }}>
        <Icon name={icon} color={c().accent} size={15} />
      </View>
      <View
        style={{
          ...fill,
          flexDirection: small() ? "column" : "row",
          alignItems: small() ? "flex-start" : "center",
          gap: small() ? 3 : 16,
          paddingVertical: small() ? 10 : 0,
        }}
      >
        <Text
          selectable
          style={{ width: small() ? "100%" : 241, fontWeight: "600", fontSize: 13, color: c().fg }}
        >
          {name}
        </Text>
        {!small() ? <View style={{ width: 1, height: 16, backgroundColor: c().subtle }} /> : null}
        <Text style={{ color: c().text, fontSize: 13, flexShrink: 1 }}>{title}</Text>
      </View>
    </View>
  );
}

function Endpoint(p: { text: string; title: string }) {
  function copy() {
    action("copy", async () => {
      const result = await Clipboard.writeText(p.text);
      if (result === "failed") throw Error("复制失败");
      notice.set("已复制" + p.title);
    });
  }
  return (
    <View style={{ ...row, gap: 10 }}>
      <Text style={{ ...label(), width: 67, fontWeight: "600" }}>{p.title}</Text>
      <View
        style={{
          ...fill,
          borderWidth: 1,
          borderColor: c().subtle,
          backgroundColor: c().input,
          paddingHorizontal: 12,
          height: 38,
          borderRadius: 8,
          justifyContent: "center",
        }}
      >
        <Text selectable numberOfLines={1} style={{ fontSize: 13, color: c().accent }}>{p.text}</Text>
      </View>
      <Button text={"复制" + p.title} iconOnly icon="copy" click={copy} />
    </View>
  );
}

function Uptime() {
  const since = Date.now() - (service().uptime || 0) * 1000;
  const elapsed = signal(Math.floor((Date.now() - since) / 1000));
  const timer = setInterval(() => elapsed.set(Math.floor((Date.now() - since) / 1000)), 1000);
  cleanup(() => clearInterval(timer));
  const format = () =>
    [Math.floor(elapsed() / 3600), Math.floor(elapsed() / 60) % 60, elapsed() % 60]
      .map((n) => String(n).padStart(2, "0")).join(":");
  return <Text style={label()}>{format()}</Text>;
}

function copyMcp(header: boolean) {
  action("copy-token", async () => {
    const token = await call<string>("mcp", {action:"copyToken"});
    if (await Clipboard.writeText(header ? "Bearer " + token : token) === "failed") throw Error("复制失败");
    notice.set(header ? "已复制 Authorization 的值，包含 Bearer 前缀" : "已复制令牌，不含 Bearer 前缀");
  });
}

function McpAccess() {
  const duration = () => service().grant?.minutes ?? mcpGrant().minutes;
  return <View style={{gap:9}}>
    <Text style={label()}>令牌验证通过即可使用全部连接和工具，包括执行命令、读写文件和管理连接，无需逐次审批。</Text>
    <View style={{...row,gap:8,flexWrap:"wrap"}}>
      <If
        when={service().running || !!service().saved}
        else={
          <View style={{...row,gap:8,flexWrap:"wrap"}}>
            <View style={{width:150}}><Field id="mcp-client" hint="审计名称（可选）" value={mcpGrant().client} change={client=>mcpGrant.set({...mcpGrant(),client})}/></View>
            {[0,15,30,60].map(n=><Button id={"mcp-duration-"+n} compact text={n?n+" 分钟":"永久有效"}
              kind={duration()===n?"accent":"plain"} click={()=>mcpGrant.set({...mcpGrant(),minutes:n})}/>)}
          </View>
        }
      >
        <Text style={{...label(),...fill}}>{service().saved ? "永久有效 · 开机自启动，不撤销永久有效" : duration()+" 分钟 · 停止或到期后失效"}</Text>
      </If>
      <Button compact text={service().launchAtLogin?"开机自启动：开":"开机自启动：关"}
        id="mcp-launch-login" kind={service().launchAtLogin?"accent":"plain"} click={()=>manage("launchAtLogin")}/>
      <If when={!!service().saved}>
        <Button compact text={service().autoStart?"随应用启动：开":"随应用启动：关"}
          id="auto-mcp" kind={service().autoStart?"accent":"plain"} click={()=>manage("auto")}/>
      </If>
    </View>
    <If when={service().running || !!service().saved}>
      <View style={{...row,gap:9,flexWrap:"wrap"}}>
        <Text style={label()}>请求头 Authorization</Text>
        <Button id="copy-mcp-header" compact text="复制 Bearer 值" icon="copy" click={()=>copyMcp(true)}/>
      </View>
    </If>
    <If when={!!service().warning}><Text style={{...label(),color:c().danger}}>{service().warning}</Text></If>
  </View>;
}

function AcpAccess(){
  const grant=acpGrant;
  const service=acp;
  const now=()=>service().grant||grant();
  const tag="acp";
  const duration=()=>now().minutes ? now().minutes+" 分钟" : "永久有效";
  const summary=()=>service().saved&&!service().running
    ?"永久授权已保存 · 恢复服务时复用原配置（不撤销永久有效）"
    :duration()+" · "+(now().targets.map(id=>name(id)).join("、")||"尚未允许任何连接");
  const toggle=(id:string)=>{
    if(!id)return;
    const before=grant().targets;
    grant.set({...grant(), targets:before.includes(id)?before.filter(v=>v!==id):[...before,id]});
  };
  const copyToken=()=>action("copy-token",async()=>{
    const token=await call<string>("acp",{action:"copyToken"});
    const status=await Clipboard.writeText(token);
    if(status==="failed")throw Error("复制失败");
    notice.set("已复制访问令牌，请仅交给受信任的客户端");
  });
  return <View style={{gap:9}}>
    <View style={{...row,gap:8,flexWrap:"wrap"}}>
      <Text style={{...label(),...fill}}>{summary()}</Text>
      <Button compact text={service().launchAtLogin?"开机自启动：开":"开机自启动：关"}
        id={"login-"+tag} kind={service().launchAtLogin?"accent":"plain"}
        click={()=>manageAcp("launchAtLogin")}/>
      <If when={!!service().saved}>
        <Button compact text={service().autoStart?"随应用启动：开":"随应用启动：关"}
          id={"auto-"+tag} kind={service().autoStart?"accent":"plain"}
          click={()=>manageAcp("auto")}/>
      </If>
    </View>
    <If when={!!service().warning}><Text style={{...label(),color:c().danger}}>{service().warning}</Text></If>
    <If
      when={!!service().saved && !service().running}
      else={
        <If
          when={service().running}
          else={
            <View style={{gap:8}}>
              <View style={{...row,gap:8,flexWrap:"wrap"}}>
                <View style={{...fill,minWidth:100}}><Field id="acp-client" hint="客户端名称" value={grant().client} change={v=>grant.set({...grant(),client:v})}/></View>
                <Button id={"choose-acp"} text={machine(selected()) ? name(selected()) : "选择连接"} icon="server" compact
                  kind="accent" click={chooseConnection}/>
                <If when={!!machine(selected())}>
                  <Button id={"acp-grant"} text={grant().targets.includes(selected())?"移除选中连接":"授权选中连接"}
                    kind="accent" click={()=>toggle(selected())}/>
                </If>
                {[0,15,30,60].map(n=><Button id={tag+"-duration-"+n} compact text={n?n+" 分钟":"永久有效"} kind={grant().minutes===n?"accent":"plain"} click={()=>grant.set({...grant(),minutes:n})}/>)}
              </View>
              <If when={grant().minutes===0}><Text style={label()}>首次启动将授权保存在系统凭据库，开机自动恢复，不撤销永久有效。敏感操作仍需逐次审批。</Text></If>
              <Field id="acp-root" hint="可选：远程可读目录（绝对路径，留空仅巡检）" value={grant().root||""} change={v=>grant.set({...grant(),root:v||null,write:!!v&&grant().write})}/>
              <View style={{...row,gap:8,flexWrap:"wrap"}}>
                <Text style={label()}>逐次审批</Text>
                <Button compact text="执行命令" kind={grant().exec?"danger":"plain"} click={()=>grant.set({...grant(),exec:!grant().exec})}/>
                <If when={!!grant().root}><Button compact text="写入文件" kind={grant().write?"danger":"plain"} click={()=>grant.set({...grant(),write:!grant().write})}/></If>
                <Button compact text="重置为只读" click={()=>grant.set({...grant(),root:null,targets:[],exec:false,write:false,manage:false})}/>
              </View>
            </View>
          }
        >
          <View style={{gap:8}}>
            <View style={{...row,gap:8,flexWrap:"wrap"}}>
              <Text style={label()}>{now().client+(service().saved?" · 暂停保留令牌，不撤销永久有效":" · 停止或到期后失效")}</Text>
              <Button id={"copy-acp-token"} compact text="复制访问令牌" icon="key" kind="accent" click={copyToken}/>
            </View>
          </View>
        </If>
      }
    >
      <View style={{...row,gap:8,flexWrap:"wrap"}}>
        <Text style={{...label(),...fill}}>恢复不会更换令牌。更改授权范围或更换客户端，请先撤销。</Text>
        <Button id={"copy-acp-token"} compact text="复制访问令牌" icon="key" kind="accent" click={copyToken}/>
      </View>
    </If>
  </View>;
}

function ProtocolMode() {
  const mode = () => service().running ? service().mode : preferences().mcpMode;
  return (
    <View style={{ ...row, flexWrap: "wrap", gap: 8 }}>
      <Text style={{ ...label(), width: 67, fontWeight: "600" }}>协议模式</Text>
      <If
        when={service().running || !!service().saved}
        else={
          <View style={{ ...row, gap: 6 }}>
            <Button
              compact
              text="自动兼容"
              id="mcp-compatible"
              kind={mode() === "compatible" ? "accent" : "plain"}
              click={() => change({ mcpMode: "compatible" })}
            />
            <Button
              compact
              text="仅新版 · 无状态"
              id="mcp-stateless"
              kind={mode() === "stateless" ? "accent" : "plain"}
              click={() => change({ mcpMode: "stateless" })}
            />
          </View>
        }
      >
        <Text style={label()}>
          {service().saved&&!service().running?"沿用已保存的模式":mode() === "stateless" ? "仅新版 · 无状态" : "自动兼容"}
        </Text>
      </If>
      <View style={fill} />
      <Text style={{ ...label(), color: c().muted }}>{service().protocol || ""}</Text>
    </View>
  );
}

function ServiceCard() {
  const stdio = signal(false);
  const running = () => service().running;
  return (
    <View style={{ ...card(), padding: 20, gap: 16 }}>
      <View style={{ ...row, gap: 10, flexWrap: "wrap" }}>
        <Text style={label()}>Streamable HTTP · 仅本机</Text>
        <If when={running()}><Uptime /></If>
        <View style={fill}/>
      </View>
      <Divider />
      <ProtocolMode />
      <McpAccess />
      <Endpoint title="MCP 端点" text={service().url} />
      <View
        role="button"
        onPress={() => stdio.set(!stdio())}
        style={{ ...row, gap: 5, cursor: "pointer" }}
      >
        <Icon name={stdio() ? "down" : "right"} size={14} />
        <Text style={label()}>独立 stdio（不使用桌面令牌）</Text>
      </View>
      <If when={stdio()}>
        <Endpoint
          title="本机命令"
          text={"r-shell mcp --stdio --allow <连接ID>" + (preferences().mcpMode === "stateless" ? " --stateless" : "")}
        />
      </If>
    </View>
  );
}

function McpBody() {
  const expanded = signal(!service().running);
  return (
    <Scroll smoothWheel testID="mcp-page" style={fill} contentStyle={{ padding: 18, gap: 14 }}>
      <View style={{ ...row, gap: 10 }}>
        <Text style={{ ...heading(), fontSize: 15 }}>令牌验证 · 全部工具</Text>
        <Text numberOfLines={1} style={{...label(),...fill}}>
          {service().running ? service().url : "仅本机 · HTTP / stdio"}
        </Text>
        <If when={service().running || !!service().saved}>
          <Button id="copy-token" compact text="复制访问令牌" icon="key" kind="accent" click={()=>copyMcp(false)}/>
        </If>
        <Button id="service-details" compact text={expanded() ? "收起" : "展开"}
          icon={expanded() ? "up" : "down"} click={() => expanded.set(!expanded())}/>
      </View>
      <Collapsible open={expanded()} reveal content={<ServiceCard/>}/>
      <Activity />
      <View style={{ ...row, gap: 9, marginTop: 5 }}>
        <Text style={heading()}>可用工具</Text>
        <Text style={{ fontSize: 12, color: c().muted }}>(Available Tools)</Text>
        <View style={fill} />
        <View
          style={{
            ...center,
            height: 23,
            paddingHorizontal: 11,
            borderRadius: 12,
            backgroundColor: c().tint,
          }}
        >
          <Text style={{ fontSize: 11, fontWeight: "600", color: c().accent }}>
            {service().tools.length + " 个工具"}
          </Text>
        </View>
      </View>
      <View style={{ ...card(), overflow: "hidden" }}>
        <Each of={entries()} key={(tool) => tool[0]}>
          {(tool, index) => <Tool tool={tool()} index={index()} />}
        </Each>
      </View>
    </Scroll>
  );
}

// Status and control belong to the fixed header, never to a conditional
// service card or its scroll viewport.
function Revoke(p:{inbound:boolean}){
  const confirm=signal(false);
  const tag=p.inbound?"acp":"mcp";
  function revoke(){
    if(!confirm()){confirm.set(true);return;}
    confirm.set(false);
    if(p.inbound)manageAcp("revoke");else manage("revoke");
  }
  return <View style={{...row,gap:5}}>
    <If when={confirm()}><Button compact text="取消" click={()=>confirm.set(false)}/></If>
    <Button compact kind="danger" id={tag+"-revoke"} text={confirm()?"确认撤销并停用":"撤销授权"} click={revoke}/>
  </View>;
}

export function Mcp() {
  const mcp=()=>agentTab()==="MCP";
  return <View style={fill}>
    <View style={{...row,flexWrap:"wrap",paddingHorizontal:16,paddingVertical:11,gap:8,
      borderBottomWidth:1,borderColor:c().subtle}}>
      <Button id="tab-mcp" icon="network" text="MCP 服务" kind={mcp()?"accent":"plain"} click={()=>showAgent("MCP")}/>
      <Button id="tab-acp" icon="terminal" text="ACP 服务" kind={!mcp()?"accent":"plain"} click={()=>showAgent("ACP")}/>
      <View style={fill}/>
      <Dot online={mcp()?service().running:acp().running}/>
      <Text style={label()}>{mcp()?(service().running?"运行中":"已停止"):(acp().running?"等待调用":"已停止")}</Text>
      <If when={mcp() && !!service().saved}><Revoke inbound={false}/></If>
      <If when={!mcp() && !!acp().saved}><Revoke inbound={true}/></If>
      <If
        when={mcp()}
        else={
          <Button id={acp().running?"acp-stop":"acp-start"} text={acpBusy()?"处理中…":acp().running?(acp().saved?"暂停 ACP":"停止 ACP"):acp().saved?"恢复 ACP":"启动 ACP"}
            kind={acp().running?"danger":"primary"} icon={acp().running?"stop":"play"}
            click={()=>manageAcp(acp().running?"stop":"start")}/>
        }
      >
        <Button id="toggle-mcp" text={mcpBusy()?"处理中…":service().running?(service().saved?"暂停 MCP":"停止 MCP"):service().saved?"恢复 MCP":"启动 MCP"}
          icon={service().running?"stop":"play"} kind={service().running?"danger":"primary"} click={toggleMcp}/>
      </If>
    </View>
    <If
      when={mcp()}
      else={
        <Acp access={<AcpAccess/>} approvals={<View style={{gap:8}}>
          <Each of={acp().pending||[]} key={p=>p.request}>{(p)=>
            <View style={{...card(),padding:12,gap:8}}>
              <Text style={heading()}>{p().client+" · "+p().tool}</Text>
              <Text selectable style={label()}>{JSON.stringify(p().summary)}</Text>
              <View style={{...row,gap:6}}>
                <Button id={"acp-deny-"+p().request} text="拒绝" click={()=>manageAcp("deny",p().request)}/>
                <Button id={"acp-allow-"+p().request} text="仅允许这一次" kind="danger" click={()=>manageAcp("approve",p().request)}/>
              </View>
            </View>
          }</Each>
        </View>}/>
      }
    >
      <McpBody/>
    </If>
  </View>;
}
