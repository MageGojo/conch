import { cleanup, effect, signal, Text, View } from "nsh";
import { Button } from "./Controls";
import { card, colors as c, fill, heading, label, mono, row } from "./theme";
import { acp, call, machine, message, service } from "./workspace";

type Entry={id:number; time:number; status:string; client:string; target:string; tool:string; ms?:number};
type Detail={id:number;request:string;response:string;status:string};
const states:Record<string,string>={running:"进行中",ok:"成功",failed:"失败",denied:"拒绝或超时",cancelled:"已取消",
  authenticated:"令牌已验证",requested:"申请审批",approved:"已允许","failed-or-denied":"失败或拒绝"};
function clock(time:number){
  const d=new Date(time*1000);
  return [d.getMonth()+1,d.getDate()].map(n=>String(n).padStart(2,"0")).join("/")+" "+
    [d.getHours(),d.getMinutes(),d.getSeconds()].map(n=>String(n).padStart(2,"0")).join(":");
}

export function Activity(p:{inbound?:boolean}){
  const api=p.inbound?"acp":"mcp";
  const rows=signal<Entry[]>([]), audit=signal(false), chosen=signal(0), detail=signal<Detail|null>(null);
  const failure=signal(""), refresh=signal(0);
  let mounted=true, sequence=0, read=0;
  cleanup(()=>{mounted=false;});
  effect(()=>{
    const historical=audit();
    refresh();
    if(!historical)(p.inbound?acp():service()).revision;
    const serial=++sequence;
    call<Entry[]|{rows:Entry[]}>(api,{action:historical?"audit":"activity"}).then(value=>{
      if(!mounted||sequence!==serial)return;
      const items=Array.isArray(value)?value:value.rows;
      rows.set(Array.isArray(items)?items:[]);
      failure.set("");
    }).catch(e=>{if(mounted&&sequence===serial)failure.set(message(e));});
  });
  effect(()=>{
    const id=chosen(), current=rows().find(r=>r.id===id),serial=++read;
    if(!current||audit()){detail.set(null);return;}
    call<Detail>(api,{action:"record",event:id}).then(result=>{
      if(mounted&&read===serial)detail.set(result);
    }).catch(e=>{if(mounted&&read===serial)failure.set(message(e));});
  });
  function tab(history:boolean){
    chosen.set(0);rows.set([]);audit.set(history);refresh.set(refresh()+1);
  }
  async function clear(){
    try{
      await call(api,{action:"clear"});
      if(mounted)tab(false);
    }catch(e){if(mounted)failure.set(message(e));}
  }
  function expand(id:number){
    detail.set(null);chosen.set(chosen()===id?0:id);
  }
  return <View testID="mcp-activity" style={{gap:9}}>
    <View style={{...row,gap:6,flexWrap:"wrap"}}>
      <Text style={{...heading(),fontSize:15}}>操作记录</Text>
      <Button id="mcp-live" compact text="本次调用" kind={!audit()?"accent":"plain"} click={()=>tab(false)}/>
      {!p.inbound?<Button id="mcp-history" compact text="审计历史" kind={audit()?"accent":"plain"} click={()=>tab(true)}/>:null}
      <View style={fill}/>
      {!audit()&&rows().length?<Button compact id="clear-activity" text="清空本次" click={clear}/>:null}
      <Button compact iconOnly icon="reboot" id="reload-activity" text="刷新记录" click={()=>refresh.set(refresh()+1)}/>
    </View>
    <Text style={label()}>{audit()?"最近 100 条 · 包含独立 CLI / stdio，历史只保留别名、工具和状态。"
      :"本次桌面服务最近 64 次调用 · 点击查看输入和结果预览，正文不写入审计库。"}</Text>
    {failure()?<Text style={{...label(),color:c().danger}}>{failure()}</Text>:null}
    <View style={{...card(),overflow:"hidden"}}>
      {!rows().length?<Text style={{...label(),padding:16}}>{audit()?"暂无审计记录":(p.inbound?acp():service()).running?"等待客户端调用工具…":"还没有调用记录"}</Text>:null}
      <Each of={rows()} key={item=>(audit()?"a":"l")+item.id}>{item=>
        <View style={{borderBottomWidth:1,borderColor:c().subtle}}>
          <View testID={"record-"+item().id} role={audit()?undefined:"button"}
            onPress={()=>{if(!audit())expand(item().id);}}
            style={{...row,padding:12,gap:9,cursor:audit()?"default":"pointer"}}
            hoverStyle={{backgroundColor:audit()?c().surface:c().hover}}>
            <View style={{...fill,gap:5}}>
              <Text numberOfLines={1} style={{...mono,fontSize:13,color:c().fg}}>{item().tool}</Text>
              <Text numberOfLines={1} style={label()}>{clock(item().time)+"  ·  "+item().client+
                (item().target?"  →  "+(audit()?item().target:machine(item().target)?.name||item().target):"")}</Text>
            </View>
            <Text style={{...label(),color:item().status==="ok"?c().good:["denied","failed","failed-or-denied"].includes(item().status)?c().danger:c().text}}>
              {(states[item().status]||item().status)+(item().ms!=null&&item().status!=="running"?" · "+item().ms+" ms":"")}
            </Text>
            {!audit()?<Text style={{...label(),color:c().accent}}>{chosen()===item().id?"收起":"详情"}</Text>:null}
          </View>
          {!audit()&&chosen()===item().id&&detail()?.id===item().id?
            <View testID="record-content" style={{padding:14,gap:7,backgroundColor:c().input}}>
              <Text style={label()}>请求参数</Text>
              <Text selectable style={{...mono,fontSize:12,color:c().fg}}>{detail()!.request}</Text>
              <Text style={label()}>返回内容</Text>
              <Text selectable style={{...mono,fontSize:12,color:c().fg}}>{detail()!.response||"等待结果…"}</Text>
            </View>:null}
        </View>}
      </Each>
    </View>
  </View>;
}
