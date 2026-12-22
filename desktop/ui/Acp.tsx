import { Clipboard, Scroll, Text, View, signal } from "nsh";
import { Button, Divider } from "./Controls";
import { card, colors as c, fill, heading, label, mono, row } from "./theme";
import { acp, action, call, notice } from "./workspace";
import { Activity } from "./Activity";

export function Acp(p:{access:JSX.Element;approvals:JSX.Element}){
  const confirm=signal(false);
  function copyConfig(){
    if(!confirm()){confirm.set(true);return;}
    confirm.set(false);
    action("copy-agent",async()=>{
      const config=await call<object>("acp",{action:"config"});
      if(await Clipboard.writeText(JSON.stringify(config,null,2))==="failed")throw Error("复制失败");
      notice.set("已复制接入配置，含访问令牌，请仅交给受信任的本机客户端。");
    });
  }
  return <Scroll testID="acp-page" smoothWheel style={fill} contentStyle={{padding:18,gap:14}}>
    {p.approvals}
    <View style={{...card(),padding:18,gap:11}}>
      <View style={{...row,gap:9}}>
        <Text style={{...heading(),...fill}}>允许外部 AI 调用 Conch</Text>
        <Text style={label()}>ACP v1 · stdio</Text>
      </View>
      <Text style={label()}>外部客户端启动 Conch 适配器。这里只接收请求，不启动 AI、不转发 MCP 授权。</Text>
      {p.access}
      <Divider/>
      <Text style={label()}>选择允许访问的连接，启动 ACP 后，将配置填入本机客户端的自定义 Agent。</Text>
      <View style={{...row,gap:8,flexWrap:"wrap"}}>
        <Text selectable style={{...mono,fontSize:12,color:c().accent,...fill}}>r-shell acp --stdio</Text>
        {acp().running ? <Button id="acp-copy" compact icon="copy" kind={confirm()?"danger":"accent"}
          text={confirm()?"确认复制（含令牌）":"复制接入配置"} click={copyConfig}/> : null}
      </View>
      <Text style={label()}>配置使用独立的 CONCH_ACP_TOKEN。长期授权可跨重启复用，撤销后失效。每次只接入一个客户端。</Text>
    </View>
    <View style={{...card(),padding:16,gap:9}}>
      <Text style={heading()}>外部调用示例</Text>
      <Text style={label()}>在客户端通过 session/prompt 发送一条文本。先列出授权连接，再打开会话。</Text>
      <Text selectable style={{...mono,color:c().fg,fontSize:13}}>{"/tools   ·   /connections   ·   /sessions\n/open <连接 ID>\n/stats <会话 ID>\n/close <会话 ID>"}</Text>
      <Text style={label()}>也可用 JSON 调用已授权工具。执行命令、写入文件仍需本机逐次确认。</Text>
      <Text selectable style={{...mono,color:c().fg,fontSize:12}}>{'{"tool":"ssh_sessions_list","arguments":{}}'}</Text>
      {acp().running?<Text selectable style={label()}>{acp().tools.map(t=>t[0]).join(" · ")}</Text>:null}
    </View>
    <Activity inbound />
  </Scroll>
}
