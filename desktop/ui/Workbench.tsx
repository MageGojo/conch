import { Canvas, Clipboard, PanResponder, Scroll, Text, View, signal, windowSize } from "nsh";
import { Button, Divider, Dot, Hint } from "./Controls";
import { CommandShelf } from "./CommandBar";
import { DirectoryDock } from "./DirectoryDock";
import { Terminal } from "./Terminal";
import {
  action, connect, disconnect, dock, edit, folded, machine, monitorError, name,
  notice, processes, selected, stats, tab, traffic, visit,
} from "./workspace";
import { colors as c, fill, label, row } from "./theme";

const paneRatio=signal(0.31);
const small=()=>({...label(),fontSize:11.5});
const percent=(n?:number|null)=>n==null?"—":Math.round(n)+"%";
function Meter(p:{label:string;value?:number|null;size?:string}){
  return <View style={{...row,gap:5}}>
    <Text style={{...small(),width:30}}>{p.label}</Text>
    <View style={{...row,...fill,height:19,backgroundColor:c().soft,borderRadius:3,overflow:"hidden",paddingHorizontal:4}}>
      <View style={{position:"absolute",left:0,height:19,width:Math.max(0,Math.min(100,p.value||0))+"%",
        backgroundColor:(p.value||0)>90?c().danger:c().accent,opacity:0.16}}/>
      <Text style={{...small(),color:c().fg}}>{percent(p.value)}</Text>
      <Text numberOfLines={1} style={{...fill,textAlign:"right",color:c().text,fontSize:10}}>{p.size||""}</Text>
    </View>
  </View>;
}

function Plot(p:{delay?:boolean}){
  return <Canvas style={{height:p.delay?48:66}} draw={(ctx,s)=>{
    const data=traffic(),max=Math.max(1,...data.map(d=>p.delay?d.delay:Math.max(d.rx,d.tx)));
    ctx.lineWidth=0.7;ctx.strokeStyle=c().line;ctx.beginPath();
    for(let i=1;i<=4;i++){ctx.moveTo(0,s.height*i/4);ctx.lineTo(s.width,s.height*i/4);}
    ctx.stroke();
    const line=(field:"rx"|"tx"|"delay",color:string)=>{
      ctx.strokeStyle=color;ctx.lineWidth=1.5;ctx.beginPath();
      data.forEach((d,i)=>{
        const x=s.width-(data.length-1-i)*s.width/49;
        const y=s.height-2-d[field]*(s.height-6)/max;
        if(i)ctx.lineTo(x,y);else ctx.moveTo(x,y);
      });
      ctx.stroke();
    };
    if(p.delay)line("delay",c().accent);
    else{line("rx",c().good);line("tx",c().accent);}
  }}/>;
}

function ProcessTable(){
  const key=signal<"cpu"|"memory">("cpu");
  const widths={memory:38,cpu:42};
  const cell=()=>({...small(),lineHeight:16,numberOfLines:1,textOverflow:"ellipsis" as const});
  const top=()=>[...processes()].sort((a,b)=>b[key()]-a[key()]).slice(0,6);
  return <View testID="process-table" style={{borderWidth:1,borderColor:c().line,borderRadius:4,overflow:"hidden",minHeight:106}}>
    <View style={{...row,backgroundColor:c().soft,height:24}}>
      {(["memory","cpu"] as const).map(field=>
        <View role="button" testID={"sort-"+field} onPress={()=>key.set(field)}
          style={{width:widths[field],height:24,alignItems:"center",justifyContent:"center",cursor:"pointer",backgroundColor:key()===field?c().tint:c().soft}}>
          <Text style={{...small(),fontWeight:"600",color:key()===field?c().accent:c().text}}>{field==="cpu"?"CPU":"内存"}</Text>
        </View>)}
      <Text style={{...small(),paddingLeft:5}}>进程</Text>
    </View>
    {top().map(item=><View style={{...row,height:20,overflow:"hidden"}}>
      <Text style={{...cell(),width:widths.memory,textAlign:"center"}}>{item.memory.toFixed(1)}</Text>
      <Text style={{...cell(),width:widths.cpu,textAlign:"center"}}>{item.cpu.toFixed(1)}</Text>
      <View tooltip={<Hint text={item.name}/>} accessibilityLabel={item.name}
        style={{...fill,height:20,justifyContent:"center",paddingLeft:5,paddingRight:4,overflow:"hidden"}}>
        <Text style={cell()}>{item.name}</Text>
      </View>
    </View>)}
    {!processes().length?<Text style={{...small(),padding:9}}>{stats()?"暂无进程数据":"等待采样…"}</Text>:null}
  </View>;
}

function HostInfo(){
  const host=()=>machine(selected());
  const ip=()=>host()?.host||"127.0.0.1";
  const online=()=>!selected()||!!host()?.connected;
  const copy=()=>action("copy-host",async()=>{
    if(await Clipboard.writeText(ip())==="failed")throw Error("复制失败");
    notice.set("已复制 IP / 主机名");
  });
  return <Scroll testID="workbench-info" smoothWheel
    style={{width:windowSize().width<960?178:202,flexShrink:0,backgroundColor:c().side,borderRightWidth:1,borderColor:c().line}}
    contentStyle={{padding:10,gap:8}}>
    <View style={{...row,gap:6}}>
      <Dot compact online={online()}/>
      <Text numberOfLines={1} style={{...fill,fontWeight:"600",fontSize:13,color:c().fg}}>{name(selected())}</Text>
      {host()?<>
        <Button compact iconOnly id="current-connect" icon="reboot" text="重新连接" click={()=>connect(selected(),true)}/>
        {online()?<Button compact iconOnly id="current-disconnect" icon="power" kind="danger" text="断开" click={()=>disconnect(selected())}/>:null}
      </>:null}
    </View>
    <View style={{...row,gap:4}}>
      <Text numberOfLines={1} selectable style={{...small(),...fill}}>{"IP  "+ip()}</Text>
      <Button compact iconOnly icon="copy" text="复制主机" id="copy-host" click={copy}/>
    </View>
    {host()?<View style={{...row,gap:4}}>
      <Text numberOfLines={1} selectable style={{...small(),...fill}}>{(host()!.protocol==="ADB"?"ADB":host()!.username)+"  ·  端口 "+host()!.port}</Text>
      <Button compact iconOnly icon="edit" text="编辑" click={()=>edit(host()!)}/>
    </View>:null}
    <Button compact text="系统信息" icon="monitor" kind="accent" click={()=>visit("监控")}/>
    {monitorError()?<Text numberOfLines={2} style={{...small(),color:c().danger}}>{monitorError()}</Text>:null}
    <Text numberOfLines={1} style={small()}>{stats()?.os||"等待系统信息"}</Text>
    <Text numberOfLines={1} style={small()}>{"运行  "+(stats()?.uptime||"—")}</Text>
    <Text numberOfLines={1} style={small()}>{"负载  "+(stats()?.load?.toFixed(2)||"—")+"  ·  "+(stats()?.cores||"—")+" 核"}</Text>
    <Meter label="CPU" value={stats()?.cpu}/>
    <Meter label="内存" value={stats()?.memory} size={stats()?.ram}/>
    <Meter label="交换" value={stats()?.swap} size={stats()?.swapSize}/>
    <ProcessTable/>
    <View style={{...row,gap:6,flexWrap:"wrap"}}>
      <Text style={{...small(),color:c().accent}}>{"↑ "+(stats()?.tx||"—")}</Text>
      <Text style={{...small(),color:c().good}}>{"↓ "+(stats()?.rx||"—")}</Text>
    </View>
    <Plot/>
    <Text style={small()}>{"采样耗时  "+(traffic().length?traffic()[traffic().length-1].delay+" ms":"—")}</Text>
    <Plot delay/>
    <Divider/>
    <View style={row}>
      <Text style={{...small(),...fill}}>路径</Text>
      <Text style={small()}>可用 / 总量</Text>
    </View>
    {(stats()?.volumes||[]).map(v=><View style={{...row,gap:4}}>
      <Text numberOfLines={1} style={{...small(),...fill}}>{v.name}</Text>
      <Text style={{...small(),fontSize:10.5}}>{v.space||percent(v.used)}</Text>
    </View>)}
    {!stats()?.volumes?.length?<Text style={small()}>{"磁盘使用  "+percent(stats()?.disk)}</Text>:null}
  </Scroll>;
}

export function Workbench(){
  const height=signal(700);
  const panel=()=>Math.max(126,Math.min(Math.max(148,height()*paneRatio()),height()-215));
  let start=0,original=0;
  const resize=PanResponder.create({
    onStartShouldSetPanResponder:e=>{start=e.pageY;original=folded()?0:panel();return false;},
    onMoveShouldSetPanResponder:e=>Math.abs(e.pageY-start)>3,
    onPanResponderGrant:()=>folded.set(false),
    onPanResponderMove:e=>paneRatio.set(Math.max(.16,Math.min(.68,(original+start-e.pageY)/height()))),
    onPanResponderRelease:()=>{},
    onPanResponderTerminate:()=>{},
  }).panHandlers;
  function choose(kind:"files"|"commands"){dock.set(kind);folded.set(false);}
  function fillCommand(command:string){
    const t=tab(selected());
    t.blocksMode.set(true);
    t.draft.set(command);t.menu.set("closed");t.cursor.set(-1);t.recall=-1;
  }
  return <View testID="connection-workbench" style={{...row,...fill,alignItems:"stretch"}}>
    <HostInfo/>
    <View style={fill} onLayout={({bounds})=>height.set(bounds.size.height)}>
      <View testID="workbench-terminal" style={{...fill,overflow:"hidden"}}><Terminal/></View>
      <View testID="workbench-divider" {...resize} style={{height:8,alignItems:"center",justifyContent:"center",
        cursor:"row-resize",backgroundColor:c().side,borderTopWidth:1,borderTopColor:c().line}}>
        <View style={{width:36,height:3,borderRadius:2,backgroundColor:c().quiet}}/>
      </View>
      <View style={{...row,height:29,backgroundColor:c().side,borderBottomWidth:1,borderColor:c().line}}>
        {(["files","commands"] as const).map(k=>
          <View role="button" testID={"dock-"+k} onPress={()=>choose(k)}
            style={{height:29,paddingHorizontal:16,justifyContent:"center",cursor:"pointer",
              paddingTop:2,
              borderRightWidth:1,borderRightColor:c().line,backgroundColor:dock()===k?c().surface:c().side}}>
            {dock()===k?<View style={{position:"absolute",left:0,right:0,top:0,height:2,backgroundColor:c().accent}}/>:null}
            <Text style={{fontSize:12,fontWeight:"600",color:dock()===k?c().accent:c().text}}>{k==="files"?"文件":"命令"}</Text>
          </View>)}
        <View style={fill}/>
        <Button compact iconOnly id="toggle-remote-files" text={folded()?"展开下栏":"收起下栏"}
          icon={folded()?"up":"down"} click={()=>folded.set(!folded())}/>
      </View>
      <If when={!folded()}>
        <View style={{height:panel(),overflow:"hidden",backgroundColor:c().surface}}>
          <If when={dock()==="files"} else={<CommandShelf fill={fillCommand}/>}>
            <Each of={[selected()]} key={id=>id}>{id=><DirectoryDock id={id()}/>}</Each>
          </If>
        </View>
      </If>
    </View>
  </View>;
}
