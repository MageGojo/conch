import { cleanup, signal, Text, View } from "nsh";
import { Button, Field } from "./Controls";
import { card, colors as c, heading, label, row } from "./theme";
import { action, call } from "./workspace";

type Info = { running:boolean; user?:string; address?:string; fingerprint?:string };

export function Office() {
  const state=signal<Info>({running:false}), address=signal("127.0.0.1:2222");
  const key=signal(""), armed=signal(false), problem=signal("");
  let revision=0;
  async function status(){
    const ticket=++revision;
    try {
      const info=await call<Info>("office",{action:"status"});
      if(ticket===revision){state.set(info);problem.set("");}
    }catch{if(ticket===revision) problem.set("无法读取服务状态");}
  }
  status();
  const timer=setInterval(status,4000);
  cleanup(()=>{++revision;clearInterval(timer);});
  function switchHost() {
    const start=!state().running;
    if(start&&!armed()){armed.set(true);return;}
    const request={action:start?"start":"stop",address:address(),publicKey:key(),confirmed:armed()};
    armed.set(false);
    action("office-control",async()=>{
      ++revision;
      const result=await call<Info>("office",request);
      ++revision;
      state.set(result);
      key.set("");
    });
  }
  return <View style={{...card(),padding:18,gap:10}}>
    <View style={{...row,gap:10}}><Text style={{...heading(),flex:1}}>远程办公 · OpenSSH</Text>
      <Text style={{...label(),color:state().running?c().good:c().muted}}>{problem() || (state().running?"正在监听":"未启动")}</Text>
    </View>
    <If
      when={state().running}
      else={
        <View style={{gap:8}}>
          <Text style={label()}>用另一台电脑的公钥登录本机当前账户。默认仅本机；局域网或异地办公请填写本机 LAN / VPN 地址和端口。</Text>
          <Field id="office-address" hint="本机地址:端口" value={address()} change={v=>{address.set(v);armed.set(false);}}/>
          <Field id="office-key" hint="客户端 OpenSSH 公钥（.pub 文件中的一行）" value={key()} change={v=>{key.set(v);armed.set(false);}}/>
          <If when={armed()}><Text style={{...label(),color:c().danger}}>确认允许该公钥以你的本地账户访问终端和文件？仅本次运行有效。</Text></If>
        </View>
      }
    >
      <View style={{gap:7}}>
        <Text selectable style={label()}>{(state().user || "")+" @ "+(state().address || "")}</Text>
        <Text selectable style={label()}>{"主机指纹  "+(state().fingerprint || "")}</Text>
        <Text style={label()}>停止监听会拒绝新连接；已有的交互会话请单独退出。</Text>
      </View>
    </If>
    <View style={row}>
      <Button id="office-toggle" text={state().running?"停止监听":armed()?"确认开放访问":"启动 OpenSSH"} icon={state().running?"stop":"play"}
        kind={state().running||armed()?"danger":"accent"} click={switchHost}/>
      <If when={armed()}><Button text="取消" click={()=>armed.set(false)}/></If>
    </View>
  </View>;
}
