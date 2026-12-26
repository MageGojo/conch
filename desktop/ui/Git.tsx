import { cleanup, signal, Scroll, Text, View } from "nsh";
import { Button, Divider, Field } from "./Controls";
import { openServices } from "./Services";
import { card, colors as c, fill, heading, label, mono, row } from "./theme";
import { address, call, chooseConnection, machine, message, name, visit } from "./workspace";

type Action = "refs" | "clone" | "status" | "pull" | "push";
const actions: Record<Action,string> = {
  refs:"连接并查看分支", clone:"克隆", status:"本地状态", pull:"拉取", push:"推送",
};
const drafts = new Map<string,{local:string; remote:string; branch:string}>();

export function GitPanel(p: {id:string}) {
  const id=p.id, draft=drafts.get(id);
  const local=signal(draft?.local||""), remote=signal(draft?.remote||""), branch=signal(draft?.branch||"main");
  const approval=signal(""), busy=signal(""), result=signal(""), failure=signal(false);
  let mounted=true;
  cleanup(()=>{mounted=false;drafts.set(id,{local:local(),remote:remote(),branch:branch()});});
  function update(set:(s:string)=>void,value:string){approval.set("");set(value);}
  async function run(action:Action) {
    if(busy())return;
    const mutates=action!=="status"&&action!=="refs";
    const input={id,action,local:local().trim(),remote:remote().trim(),branch:branch().trim()};
    const key=JSON.stringify({...input,endpoint:machine(id)?address(machine(id)!):""});
    if(mutates && approval()!==key){approval.set(key);return;}
    busy.set(actions[action]);
    approval.set("");result.set("");failure.set(false);
    try {
      const output=await call<string>("git",{...input,confirmed:mutates});
      if(mounted)result.set(output);
    } catch(e) {
      if(mounted){failure.set(true);result.set(message(e));}
    } finally {if(mounted)busy.set("");}
  }
  return (
    <Scroll testID="git-panel" smoothWheel style={fill} contentStyle={{padding:20,gap:15}}>
      <View style={{...row,gap:9,flexWrap:"wrap"}}>
        <Text style={{...heading(),...fill}}>Git · {name(id)}</Text>
        <Button id="git-services" text="服务与命令" compact icon="cable" click={()=>openServices(id,"git",remote().trim(),repo=>update(v=>remote.set(v),repo))}/>
        <Button text="选择连接" icon="server" compact click={chooseConnection}/>
        <Button id="git-files" text="SFTP 文件" icon="folder" kind="accent" click={()=>visit("文件",id)}/>
      </View>
      <View style={{...card(),padding:16,gap:10}}>
        <Text style={label()}>{machine(id)?address(machine(id)!)+" · 使用此连接的 SSH 认证":""}</Text>
        <Divider/>
        <Text style={label()}>远端仓库路径</Text>
        <Field id="git-remote" value={remote()} hint="如 team/project.git 或 /srv/git/project.git" change={v=>update(x=>remote.set(x),v)}/>
        <Text style={label()}>本机工作目录</Text>
        <View style={{...row,gap:8}}>
          <View style={fill}><Field id="git-local" value={local()} hint="绝对路径，克隆时指定新目录" change={v=>update(x=>local.set(x),v)}/></View>
          <Button id="git-folder" text="选目录" compact icon="folder" click={async()=>{
            try {
              const path=await call<string|null>("pickLocal",{kind:"folder"});
              if(mounted&&path){local.set(path);approval.set("");}
            }catch(e){if(mounted){failure.set(true);result.set(message(e));}}
          }}/>
        </View>
        <Text style={label()}>远端分支</Text>
        <Field id="git-branch" value={branch()} hint="main" change={v=>update(x=>branch.set(x),v)}/>
        <View style={{...row,flexWrap:"wrap",gap:6}}>
          <Each of={Object.keys(actions) as Action[]} key={a=>a}>{a=>
            <Button id={"git-"+a()} text={actions[a()]} compact icon={a()==="push"?"upload":a()==="pull"?"download":"branch"}
              kind={a()==="refs"?"accent":"plain"} click={()=>run(a())}/>
          }</Each>
        </View>
        <Text style={label()}>推送只发送本地已提交的 HEAD，不强推。拉取仅允许快进。</Text>
        <If when={!!approval()}><View style={{gap:8}}>
          <Text style={{...label(),color:c().danger}}>
            {(approval()?actions[JSON.parse(approval()).action as Action]:"")+" · "+name(id)+" / "+remote()+" · "+(branch()||"—")+" ↔ "+local()}
          </Text>
          <View style={row}>
            <Button text="取消" click={()=>approval.set("")}/>
            <Button id="confirm-git" text="确认执行" kind="primary" click={()=>{if(approval())run(JSON.parse(approval()).action);}}/>
          </View>
        </View></If>
      </View>
      <If when={!!(busy()||result())}><View style={{...card(),padding:14}}>
        <Text selectable style={{...mono,fontSize:13,color:failure()?c().danger:c().fg}}>{busy()?busy()+"…":result()}</Text>
      </View></If>
    </Scroll>
  );
}
