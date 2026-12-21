import { cleanup, effect, signal, Text, View } from "nsh";
import { Dialog } from "nsh/base";
import { Button } from "./Controls";
import { action, address, browse, call, dir, error, listedDir, listingBusy, listError,
  machine, message, name, notice, selected, transfers } from "./workspace";
import { card, colors as c, fill, heading, label, row } from "./theme";

type Plan={ticket:number;files:number;folders:number;bytes:number;names:string[];id:string;path:string;endpoint:string};
function endpoint(){
  const m=machine(selected());
  return m?JSON.stringify([m.connection_id,m.protocol,m.host,m.port,m.username,m.tags]):"";
}

// The native side enumerates descendants. File data never passes through JS.
export function DropImport(p:{content:JSX.Element;compact?:boolean;bind?:(pick:(folder:boolean)=>void)=>void}){
  const dragging=signal(false),busy=signal(false),plan=signal<Plan|null>(null);
  let version=0,alive=true;
  function cancel(){
    const current=plan();
    if(current)call("importCancel",{ticket:current.ticket}).catch(()=>{});
    plan.set(null);
  }
  function valid(id:string,path:string,key:string){
    return alive && id===selected() && path===listedDir() && key===endpoint() &&
      !listingBusy() && !listError() && path===dir();
  }
  cleanup(()=>{alive=false;version++;cancel();});
  effect(()=>{
    const current=plan();
    if(current&&!valid(current.id,current.path,current.endpoint))cancel();
  });
  async function prepare(sources?:string[],kind="file"){
    const id=selected(),m=machine(id),path=listedDir(),key=endpoint();
    if(!m||!path||!valid(id,path,key)){error.set("请先打开要上传到的远端目录");return;}
    if(busy()||plan())return;
    const rev=++version;
    busy.set(true);
    try{
      if(!sources){
        const file=await call<string|null>("pickLocal",{kind});
        if(!file||!valid(id,path,key))return;
        sources=[file];
      }
      const info=await call<Plan>("importPlan",{id,path,sources,host:m.host,protocol:m.protocol,user:m.username,port:m.port});
      if(!valid(id,path,key)||rev!==version){
        await call("importCancel",{ticket:info.ticket});return;
      }
      plan.set({...info,id,path,endpoint:key});
    }catch(e){if(alive)error.set(message(e));}
    finally{if(alive)busy.set(false);}
  }
  p.bind?.(folder=>prepare(undefined,folder?"folder":"file"));
  function upload(){
    const job=plan();
    if(!job||!valid(job.id,job.path,job.endpoint)){cancel();return;}
    plan.set(null);
    action("import:"+job.id,async()=>{
      transfers.set(transfers()+1);
      try{
        await call("importRun",{id:job.id,path:job.path,ticket:job.ticket,confirmed:true});
        if(valid(job.id,job.path,job.endpoint))browse(job.path);
        notice.set(name(job.id)+" · 已导入 "+job.files+" 个文件、"+job.folders+" 个文件夹");
      }finally{transfers.set(transfers()-1);}
    });
  }
  return <View testID="file-drop-zone" style={{...fill,backgroundColor:c().surface}}
      onFileDragEnter={()=>dragging.set(true)} onFileDragLeave={()=>dragging.set(false)}
      onFileDrop={e=>{dragging.set(false);prepare(e.uris);}}>
    {!p.compact||busy()||dragging()?<View style={{...row,gap:6,paddingHorizontal:10,paddingVertical:4,backgroundColor:dragging()?c().tint:c().side}}>
      <Text numberOfLines={1} style={{...label(),...fill,color:dragging()?c().accent:c().text}}>
        {busy()?"正在扫描…":dragging()?"松开后核对上传目标":"拖入文件或文件夹到当前目录"}
      </Text>
      <Button compact text="导入文件" icon="upload" id="import-files" click={()=>prepare()}/>
      <Button compact text="导入文件夹" icon="folder" id="import-folder" click={()=>prepare(undefined,"folder")}/>
    </View>:null}
    {p.content}
    {dragging()?<View pointerEvents="none" style={{position:"absolute",top:0,bottom:0,left:0,right:0,
      borderWidth:2,borderRadius:9,borderColor:c().accent,backgroundColor:"#0284C71A"}}/>:null}
    <Dialog open={!!plan()} onOpenChange={({open})=>{if(!open)cancel();}} animation="fade"
      accessibilityLabel="确认导入" backdropStyle={{backgroundColor:"#06142666"}}
      style={{...card(),margin:"auto",padding:20,gap:13,width:460}}>
      <Text style={heading()}>确认上传</Text>
      <Text selectable style={label()}>{name(selected())+" · "+(machine(selected())?address(machine(selected())!):"")}</Text>
      <Text selectable style={{...label(),color:c().accent}}>{plan()?.path}</Text>
      <Text numberOfLines={3} style={label()}>{plan()?.names.join("、")}</Text>
      <Text style={label()}>{plan()?plan()!.files+" 个文件 · "+plan()!.folders+" 个目录 · "+plan()!.bytes+" B":""}</Text>
      <Text style={label()}>保留目录结构和空文件夹。遇到已有同名项目不覆盖；已上传的部分不会自动删除。</Text>
      <View style={{...row,gap:8}}><View style={fill}/>
        <Button id="cancel-import" text="取消" click={cancel}/>
        <Button id="confirm-import" text="确认上传" icon="upload" kind="primary" click={upload}/>
      </View>
    </Dialog>
  </View>;
}
