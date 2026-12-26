import { Clipboard, computed, effect, List, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Button, Divider } from "./Controls";
import { DropImport } from "./DropImport";
import { TransferStatus } from "./Files";
import { Icon } from "./Icon";
import { colors as c, fill, focus, input, label, row } from "./theme";
import { action, browse, call, dir, files, type FileItem, listError, listedDir, listedPath,
  machine, openGit, notice, selected, transfers, visit } from "./workspace";

const small=()=>({...label(),fontSize:11.5});
function parent(path:string){
  const slash=path.lastIndexOf("/");
  if(slash<=0)return "/";
  if(slash===2&&path[1]===":")return path.slice(0,3);
  return path.slice(0,slash);
}
function size(bytes:number){
  if(bytes<1024)return bytes+" B";
  if(bytes<1048576)return (bytes/1024).toFixed(1)+" KB";
  if(bytes<1073741824)return (bytes/1048576).toFixed(1)+" MB";
  return (bytes/1073741824).toFixed(1)+" GB";
}
function modified(seconds?:number){
  if(!seconds)return "—";
  const d=new Date(seconds*1000);
  const pad=(n:number)=>String(n).padStart(2,"0");
  return d.getFullYear()+"/"+pad(d.getMonth()+1)+"/"+pad(d.getDate())+" "+pad(d.getHours())+":"+pad(d.getMinutes());
}

type Branch={path:string;title:string;depth:number;open:boolean};
function Folders(){
  const cache=signal(new Map<string,string[]>());
  const expanded=signal<string[]>([]);
  const root=()=>listedDir().match(/^[A-Za-z]:\//)?.[0] || "/";
  effect(()=>{
    const path=listedDir(),entries=files();
    if(!path)return;
    const chain=[path];
    while(chain[0]!==root() && chain.length<128)chain.unshift(parent(chain[0]));
    const next=new Map<string,string[]>();
    for(let i=1;i<chain.length;i++)next.set(chain[i-1],[chain[i]]);
    next.set(path,entries.filter(f=>f.dir).map(f=>listedPath(f.name)));
    cache.set(next);expanded.set(chain);
  });
  const nodes=computed(()=>{
    const result:Branch[]=[],branches=cache(),open=new Set(expanded());
    function walk(path:string,depth:number){
      if(depth>128)return;
      result.push({path,depth,open:open.has(path),title:path.split("/").pop()||path});
      if(open.has(path))for(const child of branches.get(path)||[])walk(child,depth+1);
    }
    walk(root(),0);
    return result;
  });
  function toggle(path:string){
    if(expanded().includes(path)){expanded.set(expanded().filter(x=>x!==path));return;}
    const id=selected(),origin=cache();
    action("branch:"+id+":"+path,async()=>{
      const data=await call<{files:FileItem[]}>("list",{id,path});
      if(selected()!==id||origin!==cache())return;
      const children=data.files.filter(f=>f.dir).map(f=>path.replace(/\/$/,"")+"/"+f.name);
      const next=new Map(cache());
      next.set(path,children);cache.set(next);expanded.set([...expanded(),path]);
    });
  }
  return <List testID="directory-tree" smoothWheel style={fill} each={nodes()} estimatedItemSize={25}
    keyExtractor={item=>item.path} contentStyle={{paddingVertical:3}}>
    {item=><View style={{...row,height:25,paddingLeft:Math.min(item().depth,6)*9,overflow:"hidden",
      backgroundColor:listedDir()===item().path?c().selected:"transparent"}} hoverStyle={{backgroundColor:c().hover}}>
      <View role="button" testID={"branch-"+item().path} onPress={()=>toggle(item().path)}
        accessibilityState={{expanded:item().open}} style={{height:25,width:19,alignItems:"center",justifyContent:"center",cursor:"pointer"}}>
        <Icon name={item().open?"down":"right"} size={11} color={c().muted}/>
      </View>
      <View role="button" testID={"folder-"+item().path} onPress={()=>browse(item().path)}
        style={{...row,...fill,gap:4,height:25,cursor:"pointer"}}>
        <Icon name="folder" size={13} color={c().accent}/>
        <Text numberOfLines={1} style={{...small(),...fill,color:c().fg}}>{item().title}</Text>
      </View>
    </View>}
  </List>;
}

function FileTable(p:{chosen:ReturnType<typeof fileSignal>}){
  const width=signal(730),sort=signal("name"),desc=signal(false);
  const columns=computed(()=>[
    {key:"name",title:"文件名",width:0},
    {key:"size",title:"大小",width:79},
    {key:"type",title:"类型",width:60},
    ...(width()>=405?[{key:"modified",title:"修改时间",width:123}]:[]),
    ...(width()>=540?[{key:"mode",title:"权限",width:98}]:[]),
    ...(width()>=650?[{key:"owner",title:"用户 / 组",width:88}]:[]),
  ]);
  const kind=(f:FileItem)=>f.link?"链接":f.dir?"文件夹":"文件";
  const value=(f:FileItem,key:string)=>key==="type"?kind(f):f[key as keyof FileItem]??"";
  const show=(f:FileItem,key:string)=>key==="size"?(f.dir?"":size(f.size)):key==="modified"?modified(f.modified):String(value(f,key)||"—");
  const sorted=computed(()=>{
    const key=sort(),direction=desc()?-1:1;
    return [...files()].sort((a,b)=>{
      if(!!a.dir!==!!b.dir)return a.dir?-1:1;
      const x=value(a,key),y=value(b,key);
      return direction*(x<y?-1:x>y?1:0);
    });
  });
  const select=(f:FileItem)=>{
    if(f.dir)browse(listedPath(f.name));
    else chosen.set(listedPath(f.name));
  };
  const chosen=p.chosen;
  return <View testID="directory-table" style={fill} onLayout={({bounds})=>width.set(bounds.size.width)}>
    <View style={{...row,height:26,backgroundColor:c().side,borderBottomWidth:1,borderColor:c().line}}>
      {columns().map(col=><View role="button" onPress={()=>{
        desc.set(sort()===col.key&&!desc());sort.set(col.key);
      }} style={{...row,...(col.width?{width:col.width}:fill),height:26,paddingHorizontal:7,gap:4,
        borderRightWidth:1,borderRightColor:c().subtle,cursor:"pointer"}} hoverStyle={{backgroundColor:c().hover}}>
        <Text style={{...small(),fontWeight:"600"}}>{col.title}</Text>
        {sort()===col.key?<Icon name={desc()?"down":"up"} size={11} color={c().accent}/>:null}
      </View>)}
    </View>
    <List testID="file-list" smoothWheel style={fill} each={sorted()} estimatedItemSize={25} keyExtractor={f=>f.name}>
      {(f,i)=><View role="button" testID={"file-"+f().name} onPress={()=>select(f())}
        style={{...row,height:25,cursor:"pointer",backgroundColor:chosen()===listedPath(f().name)?c().selected:i()%2?c().side:c().surface}}
        hoverStyle={{backgroundColor:c().hover}}>
        {columns().map(col=><View style={{...row,...(col.width?{width:col.width}:fill),paddingHorizontal:7,gap:5}}>
          {col.key==="name"?<Icon name={f().dir?"folder":"file"} size={14} color={f().dir?c().accent:c().muted}/>:null}
          <Text numberOfLines={1} style={{...small(),...fill,color:col.key==="name"?c().fg:c().text}}>{show(f(),col.key)}</Text>
        </View>)}
      </View>}
    </List>
  </View>;
}

const fileSignal=()=>signal("");
export function DirectoryDock(p:{id:string}){
  const currentFile=fileSignal();
  const id=p.id,width=signal(920),last:string[]=[];
  let pick:(folder:boolean)=>void=()=>{};
  let back=false;
  const canBack=signal(false);
  effect(()=>{
    const root=listedDir();
    currentFile.set("");
    if(!root)return;
    if(!back && last[last.length-1]!==root){last.push(root);if(last.length>60)last.shift();}
    back=false;canBack.set(last.length>1);
  });
  function goBack(){
    if(last.length<2)return;
    last.pop();back=true;browse(last[last.length-1]);
  }
  async function download(){
    const path=currentFile();
    if(!id||!path)return;
    await action("file:"+id,async()=>{
      const target=await call<string|null>("pickLocal",{kind:"save",name:path.split("/").pop()});
      if(!target||id!==selected()||path!==currentFile())return;
      transfers.set(transfers()+1);
      try{await call("download",{id,path,local:target,resume:false});notice.set("已下载 "+path);}
      finally{transfers.set(transfers()-1);}
    });
  }
  const content=<View testID="workbench-files" style={fill} onLayout={({bounds})=>width.set(bounds.size.width)}>
    <View style={{...row,height:33,paddingHorizontal:6,gap:4}}>
      <Input testID="directory-path" style={{...input(),...fill,height:26,borderWidth:0,paddingHorizontal:6,backgroundColor:"transparent",fontSize:12}}
        focusStyle={focus()} value={dir()} onChange={({value})=>dir.set(value)} onSubmit={()=>browse(dir())}/>
      <If when={canBack()}><Button compact text="返回" icon="history" iconOnly click={goBack}/></If>
      <Button compact text="刷新" icon="reboot" iconOnly click={()=>browse(listedDir()||".")}/>
      <Button compact text="上级" icon="up" iconOnly click={()=>browse(parent(listedDir()||"/"))}/>
      {id?<>
        <Button compact id="dock-download" text="下载选中文件" icon="download" iconOnly click={download}/>
        <Button compact id="dock-upload" text="上传文件" icon="upload" iconOnly click={()=>pick(false)}/>
        <Button compact id="dock-folder" text="上传文件夹" icon="folder" iconOnly click={()=>pick(true)}/>
        <If when={machine(id)?.protocol==="SSH"}><Button compact text="Git 仓库" icon="branch" iconOnly click={()=>openGit(id)}/></If>
        <Button compact id="full-files" text="更多文件操作" icon="more" iconOnly click={()=>visit("文件",id)}/>
      </>:<Button compact text="复制路径" icon="copy" iconOnly click={()=>action("copy-path",async()=>{
        if(await Clipboard.writeText(currentFile()||listedDir())==="failed")throw Error("无法复制路径");
        notice.set("已复制路径");
      })}/>}
    </View>
    <Divider/>
    <If when={!!id && transfers() > 0}><TransferStatus/></If>
    <If when={!!listError()}><Text numberOfLines={2} style={{...small(),color:c().danger,padding:6}}>{listError()}</Text></If>
    <View style={{...fill,flexDirection:"row"}}>
      <View style={{width:Math.round(Math.min(188,Math.max(126,width()*.17))),borderRightWidth:1,borderColor:c().line}}>
        <Folders/>
      </View>
      <FileTable chosen={currentFile}/>
    </View>
  </View>;
  return id?<DropImport compact bind={fn=>pick=fn} content={content}/>:content;
}
