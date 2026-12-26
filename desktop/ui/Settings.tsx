import { Office } from "./Office";
import { signal, Scroll, Text, View } from "nsh";
import { Button, Divider, Field } from "./Controls";
import { Icon } from "./Icon";
import { card, colors as c, fill, heading, label, row } from "./theme";
import { change, preferences, call, action, notice, refresh, service, showAgent, toggleMcp, acp, manage, manageAcp } from "./workspace";

function Choice(
  p: { title: string; values: number[]; value: number; unit: string; update: (n: number) => void },
) {
  return (
    <View style={{ ...row, flexWrap: "wrap", gap: 7, paddingVertical: 16 }}>
      <Text style={{ color: c().fg, fontSize: 14, flex: 1, minWidth: 104 }}>{p.title}</Text>
      {p.values.map((n) => (
        <Button
          text={String(n) + p.unit}
          kind={p.value === n ? "accent" : "plain"}
          click={() => p.update(n)}
        />
      ))}
    </View>
  );
}
function ImportProfiles(){
  const path=signal(""), preview=signal<{count:number;names:string[];digest:string}|null>(null);
  function submit(){
    const file=path(), approval=preview()?.digest;
    action("import-ssh",async()=>{
      const result=await call<{count:number;names:string[];digest:string}>("importOpenSSH",{path:file,approval:approval||null});
      if(!approval){if(path()===file)preview.set(result);return;}
      preview.set(null);notice.set("已导入 "+result.count+" 个连接");await refresh();
    });
  }
  return <View style={{...card(),padding:18,gap:10}}>
    <Text style={heading()}>导入 OpenSSH 连接</Text>
    <Text style={label()}>仅读取静态 Host 配置，不执行脚本。重名时取消整批导入，不覆盖原连接。</Text>
    <Field id="import-ssh-path" value={path()} hint="配置文件完整路径" change={v=>{path.set(v);preview.set(null);}}/>
    <If when={!!preview()}><Text style={label()}>{preview()?.names.join("、") || ""}</Text></If>
    <Button kind="accent" text={preview()?"确认导入 "+preview()!.count+" 个连接":"预览连接"} click={submit}/>
  </View>;
}
export function Settings() {
  return (
    <Scroll smoothWheel testID="settings-page" style={fill} contentStyle={{ padding: 24, gap: 18 }}>
      <Text style={{ ...heading(), fontSize: 20 }}>设置</Text>
      <View style={{ ...card(), paddingHorizontal: 20 }}>
        <View style={{ ...row, paddingVertical: 16, gap: 8 }}>
          <View style={{ ...fill, gap: 6 }}>
            <Text style={{ color: c().fg, fontSize: 14 }}>外观</Text>
            <Text style={label()}>切换后立即生效并保存</Text>
          </View>
          <Button
            id="theme-light"
            text="浅色"
            icon="sun"
            kind={preferences().theme === "light" ? "accent" : "plain"}
            click={() => change({ theme: "light" })}
          />
          <Button
            id="theme-dark"
            text="深色"
            icon="moon"
            kind={preferences().theme === "dark" ? "accent" : "plain"}
            click={() => change({ theme: "dark" })}
          />
        </View>
        <Divider />
        <Choice
          title="监控采样间隔"
          values={[1, 3, 5, 10]}
          value={preferences().seconds}
          unit=" 秒"
          update={(seconds) => change({ seconds })}
        />
        <Divider />
        <Choice
          title="终端字号"
          values={[12, 14, 16, 18, 20]}
          value={preferences().font}
          unit=""
          update={(font) => change({ font })}
        />
      </View>
      <View style={{ ...card(), padding: 18, gap: 10 }}>
        <View style={{...row,gap:10,flexWrap:"wrap"}}>
          <Icon name="network" color={c().accent} size={18} />
          <Text style={{...label(),flex:1}}>MCP · 令牌授权全部工具 · {service().running?"已开启":"已关闭"}</Text>
          <Button id="settings-toggle-mcp" compact text={service().running?(service().saved?"暂停 MCP":"停止 MCP"):service().saved?"恢复 MCP":"启动 MCP"} kind={service().running?"danger":"primary"} click={toggleMcp}/>
          <Button compact text="MCP 操作记录" click={()=>showAgent("MCP")}/>
          <Button compact text="ACP 服务" click={()=>showAgent("ACP")}/>
        </View>
        <Divider/>
        <View style={{...row,gap:10}}>
          <Text style={{...label(),...fill}}>开机自启动 · 登录系统后自动启动 Conch 并恢复永久令牌（不撤销永久有效）</Text>
          <Button id="settings-launch-login" compact text={service().launchAtLogin?"已开启":"已关闭"}
            kind={service().launchAtLogin?"accent":"plain"} click={()=>manage("launchAtLogin")}/>
        </View>
        <Divider/>
        {(["MCP","ACP"] as const).map(kind=>{
          const state=kind==="ACP"?acp:service;
          return <View style={{...row,gap:10}}>
            <Text style={{...label(),...fill}}>{kind+" · "+(state().saved?"永久令牌已保存（不撤销永久有效）":"首次授权后永久有效并自动恢复")}</Text>
            <If when={!!state().saved}><Button compact text={state().autoStart?"已开启":"已关闭"} kind={state().autoStart?"accent":"plain"}
              click={()=>kind==="ACP"?manageAcp("auto"):manage("auto")}/></If>
            <Button compact text={kind==="MCP"?"管理令牌":"管理授权"} click={()=>showAgent(kind)}/>
          </View>;
        })}
      </View>
      <ImportProfiles />
      <Office />
    </Scroll>
  );
}
