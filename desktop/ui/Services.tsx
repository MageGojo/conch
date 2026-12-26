import { Clipboard, Scroll, signal, Text, View, windowSize, cleanup } from "nsh";
import { Dialog } from "nsh/base";
import { Badge, Button, Divider, Field } from "./Controls";
import { card, colors as c, fill, heading, label, mono, row } from "./theme";
import { address, call, machine, type Machine, message, serviceType } from "./workspace";

type Target = { profile: Machine; kind: string; repo: string; select?: (path:string)=>void };
type Report = {
  state: string; detail: string; commands: [string,string][]; steps: string[];
  platform:string; bytes:number; sha:string; removal:string|null; uninstall:string|null;
  approval: string | null; install: string | null; running: boolean;
};
const target = signal<Target|null>(null);
const titles: Record<string,string> = { ssh:"SSH",sftp:"SFTP",ftp:"FTP",ftps:"FTPS",git:"Git" };

export function openServices(id:string, kind="", repo="", select?:(path:string)=>void) {
  const profile=machine(id);
  if(!profile || profile.protocol==="ADB")return;
  const initial=profile.protocol==="SSH" ? kind || serviceType(profile).toLowerCase() : profile.protocol.toLowerCase();
  target.set({profile,kind:initial,repo,select});
}

function Panel(p:{target:Target}) {
  const initial=p.target, profile=initial.profile, ssh=profile.protocol==="SSH";
  const kind=signal(initial.kind), repo=signal(initial.repo), password=signal("");
  const report=signal<Report|null>(null), busy=signal(""), warn=signal(""), copied=signal("");
  const confirm=signal("");
  const choices=ssh ? ["ssh","sftp","ftp","git"] : [initial.kind];
  const ready=()=>["installed","ready"].includes(report()?.state || "");
  const ftp=()=>ssh && kind()==="ftp";
  let serial=0;
  cleanup(()=>{serial++;password.set("");});
  async function run(action:string) {
    if(busy())return;
    const request=++serial;
    const approval=action==="install"?confirm():action==="uninstall"?report()?.removal || "":"";
    if(action==="uninstall"&&!approval)return;
    confirm.set("");warn.set("");copied.set("");
    if(action==="preview")report.set(null);
    else busy.set(action==="check"?"正在检测…":action==="uninstall"?"正在卸载并核验…":action==="install"?"正在部署并验证…":action==="start"?"正在启动…":"正在停止…");
    try {
      const result=await call<Report>("services",{
        id:profile.connection_id, user:profile.username, host:profile.host, port:profile.port, protocol:profile.protocol,
        action, kind:kind(), repo:kind()==="git"?repo().trim():"",
        approval, confirmed:(action==="install"||action==="uninstall") && !!approval, temporary:action==="start"?password():"",
      });
      if(request===serial){
        const previous=report();
        if((action==="start"||action==="stop")&&previous?.removal&&ftp()){
          report.set({...previous,running:result.running});
        }else report.set(result);
      }
    } catch(e) {
      if(request===serial){warn.set(message(e));if(action==="install"||action==="uninstall"||action==="check")report.set(null);}
    } finally {
      if(request===serial){busy.set("");password.set("");}
    }
  }
  async function copy(cmd:string) {
    try {
      if(await Clipboard.writeText(cmd)==="failed")throw Error("无法访问剪贴板");
      copied.set(cmd);
    }catch(e){warn.set(message(e));}
  }
  function select(k:string){
    if(!busy()){kind.set(k);run("preview");}
  }
  function install(){
    const key=report()?.approval;
    if(!key||busy())return;
    if(confirm()!==key){confirm.set(key);return;}
    run("install");
  }
  run("preview");
  return (
    <View testID="service-panel" style={{...fill,gap:12}}>
      <View style={{...row,gap:8}}>
        <Text style={heading()}>服务与连接命令</Text>
        <Badge text="内置服务端 v2" tone="accent"/>
        <View style={fill}/>
        <Button text="关闭" id="service-close" compact icon="close" click={()=>target.set(null)}/>
      </View>
      <View style={{...row,gap:9}}>
        <Text numberOfLines={1} style={{...label(),...fill}}>{profile.name+"  ·  "+address(profile)}</Text>
        {report()?.running?<Button compact kind="danger" id="ftp-stop" text="停止临时 FTP" icon="power" click={()=>run("stop")}/>:null}
      </View>
      <View style={{...row,gap:6}}>
        {choices.map(k=><Button id={"service-"+k} text={titles[k]} compact kind={kind()===k?"accent":"plain"} click={()=>select(k)}/>)}
        <View style={fill}/>
        {ssh && kind()!=="ssh" && !busy()?<Button id="service-check" compact text="检测服务" kind="primary" icon="search" click={()=>run("check")}/>:null}
      </View>
      <Divider/>
      <Scroll testID="service-scroll" smoothWheel style={fill} contentStyle={{gap:12,paddingBottom:10}}>
        <If when={kind()==="git"}><View style={{gap:6}}>
          <Text style={label()}>远端仓库（可选）</Text>
          <Field id="service-repo" value={repo()} hint="如 project.git，留空只检查 Git" change={v=>{if(!busy()){repo.set(v);run("preview");}}}/>
        </View></If>
        <If when={!!(busy()||warn())}><Text selectable style={{...label(),color:warn()?c().danger:c().accent}}>{busy()||warn()}</Text></If>
        <If when={!!report()}>
          <View style={{...row,gap:8}}>
            <If when={ready()}><Badge text="可用" tone="good"/></If>
            <Text style={{...label(),...fill}}>{report()?.detail || ""}</Text>
          </View>
          <If when={!!report()?.platform && (!!report()?.removal || report()?.state==="deploy" || report()?.state==="ready")}>
            <View style={{backgroundColor:c().input,borderRadius:10,padding:10,gap:6}}>
              <View style={{...row,gap:6}}>
                <Text style={{...label(),...fill}}>{titles[kind()]+"  ·  "+(report()?.platform || "")+"  ·  "+((report()?.bytes || 0)/1048576).toFixed(1)+" MiB"}</Text>
                <If when={!!report()?.removal&&!busy()}><Button compact id="service-uninstall" kind="danger" text="一键卸载" icon="trash" click={()=>run("uninstall")}/></If>
              </View>
              <Text selectable style={{...mono,fontSize:11,color:c().muted}}>{"SHA-256  "+(report()?.sha || "")}</Text>
              <If when={!!report()?.removal}><View style={{...row,gap:6}}>
                <Text style={{...label(),...fill}}>{ftp()?"卸载会停止临时 FTP，保留上传文件。":"仅移除内置程序，不删除目录中的数据。"}</Text>
                <Button compact text={copied()===report()?.uninstall?"已复制":"复制卸载命令"} icon="copy" click={()=>copy(report()!.uninstall!)}/>
              </View></If>
            </View>
          </If>
          <If when={!!report()?.approval && !busy()}><View style={{...card(),padding:12,gap:9}}>
            <Text style={{fontWeight:"600",fontSize:13,color:c().fg}}>待确认 · {titles[kind()]}</Text>
            <Text selectable style={{...mono,...label()}}>{report()?.steps.join("\n") || ""}</Text>
            <If when={!!confirm()}><Text style={{...label(),color:c().danger}}>{"将在 "+address(profile)+" 执行以上操作，请核对目标。"}</Text></If>
            <View style={{...row,gap:6}}>
              <If when={!!confirm()}><Button id="service-cancel" text="取消" compact click={()=>confirm.set("")}/></If>
              <Button id={confirm()?"service-confirm":"service-install"} compact kind="primary"
                text={confirm()?"确认执行":report()?.state==="create"?"创建裸仓库":report()?.state==="ready"?"改用内置版":"上传并部署"} click={install}/>
              <View style={fill}/>
              <Button text={copied()===report()?.install?"已复制":"复制执行命令"} compact icon="copy" click={()=>copy(report()!.install!)}/>
            </View>
          </View></If>
          <If when={kind()==="git" && ready() && !!repo().trim() && !!initial.select}>
            <Button text="在 Git 面板使用此仓库" kind="accent" compact click={()=>{initial.select!(repo().trim());target.set(null);}}/>
          </If>
          <If
            when={ftp() && !!report()?.running}
            else={
              <If when={ftp() && ready()}>
                <View style={{gap:8}}>
                  <Text style={label()}>临时 FTP · 只共享 ~/Conch-FTP，不使用 SSH 口令</Text>
                  <View style={{...row,gap:8}}>
                    <View style={fill}><Field id="ftp-password" masked hint="单独设置 12–128 位临时口令" value={password()} change={v=>password.set(v)}/></View>
                    <Button id="ftp-start" text="启动隧道" kind="accent" click={()=>run("start")}/>
                  </View>
                </View>
              </If>
            }
          >
            <Text style={{...label(),color:c().good}}>FTP 正在运行 · 127.0.0.1:2121 · 用户 conch。关闭窗口后仍可使用，点停止或退出应用结束。</Text>
          </If>
          <Text style={{fontSize:13,fontWeight:"600",color:c().fg}}>本机连接命令</Text>
          <Each of={report()?.commands || []} key={item=>item[1]}>{item=>
            <View style={{backgroundColor:c().input,borderRadius:9,padding:11,gap:6}}>
              <View style={{...row,gap:8}}>
                <Text style={{...label(),...fill}}>{item()[0]}</Text>
                <Button compact text={copied()===item()[1]?"已复制":"复制"} icon="copy" click={()=>copy(item()[1])}/>
              </View>
              <Text selectable style={{...mono,fontSize:13,color:c().fg}}>{item()[1]}</Text>
            </View>}
          </Each>
          <Text style={label()}>命令不含口令。r-shell 使用已保存的认证；系统命令使用本机客户端的认证配置。</Text>
        </If>
      </Scroll>
    </View>
  );
}

export function ServiceDialog(){
  return <Dialog open={!!target()} onOpenChange={({open})=>{if(!open)target.set(null);}}
    animation="fade" accessibilityLabel="服务与连接命令" backdropStyle={{backgroundColor:"#06142666"}}
    style={{...card(),margin:"auto",padding:18,width:Math.min(618,windowSize().width-42),height:Math.min(596,windowSize().height-54)}}>
    <Each of={target()?[target()!]:[]} key={t=>t.profile.connection_id+":"+t.kind}>{t=><Panel target={t()}/>}</Each>
  </Dialog>;
}
