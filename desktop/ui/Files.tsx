import { DropImport } from "./DropImport";
import { GitPanel } from "./Git";
import { openServices } from "./Services";
import { cleanup, signal, List, Scroll, type ScrollRef, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Button, Divider, Field } from "./Controls";
import { Icon } from "./Icon";
import { ConnectionActions } from "./Navigation";
import { colors as c, fill, focus, heading, input, label, row } from "./theme";
import {
  browse, action, call, gitTarget, openGit, chooseConnection, machine, resumeTransfers, transfers,
  confirm,
  content,
  destination,
  dir,
  fileOp,
  files,
  listedPath, listedDir, listError, listingBusy, visit,
  local,
  name,
  remote,
  selected,
} from "./workspace";

// A fixed-height Input consumes wheel notches itself. Grow it to its
// text and let the single native viewport handle gestures and momentum.
function TextEditor() {
  let viewport: ScrollRef;
  let lastY = -1;
  return (
    <Scroll
      ref={viewport}
      smoothWheel
      testID="file-editor"
      style={{
        height: 130,
        borderRadius: 8,
        borderWidth: 1,
        borderColor: c().line,
        backgroundColor: c().input,
      }}
    >
      <Input
        multiline
        testID="file-text"
        style={{ ...input(), height: "auto", minHeight: 128, paddingVertical: 8, borderWidth: 0 }}
        value={content() ?? ""}
        onChange={({ value }) => content.set(value)}
        onCaretMove={async ({ bounds, pageBounds }) => {
          const y = bounds.origin.y;
          if (!bounds.size.height || lastY === y || !viewport) return;
          lastY = y;
          const frame = await viewport.measure();
          if (!frame || lastY !== y) return;
          const relative = pageBounds.origin.y - frame.pagePosition.y;
          const bottom = frame.bounds.size.height - bounds.size.height - 4;
          if (relative < 0 || relative > bottom) {
            viewport.scrollTo({ y: Math.max(0, y - (relative < 0 ? 4 : bottom)), animated: false });
          }
        }}
      />
    </Scroll>
  );
}

export function TransferStatus(){
  const progress=signal<{done:number;total:number}|null>(null);
  let pending=false, mounted=true;
  const timer=setInterval(async()=>{
    if(pending)return;
    const id=selected();
    if(!id||!transfers()){progress.set(null);return;}
    pending=true;
    try{
      const p=await call<{done:number;total:number}|null>("transferStatus",{id});
      if(mounted&&id===selected())progress.set(p);
    }catch{progress.set(null);}
    finally{pending=false;}
  },300);
  cleanup(()=>{mounted=false;clearInterval(timer);});
  return <View style={{...row,gap:8}}>
    {machine(selected())?.protocol==="SSH"?<Button compact text={resumeTransfers()?"已开启续传":"断点续传"}
      kind={resumeTransfers()?"accent":"plain"} click={()=>resumeTransfers.set(!resumeTransfers())}/>:null}
    {progress()?<View style={{...row,...fill,gap:8}}>
      <Text style={{...label(),...fill}}>{progress()!.done+" / "+progress()!.total+" B"}</Text>
      <Button text="取消传输" compact kind="danger" click={()=>action("cancelTransfer",async()=>{await call("cancelTransfer",{id:selected()});})}/>
    </View>:null}
  </View>;
}

export function Files() {
  return <View style={fill}>
    <If when={!!gitTarget() && gitTarget()===selected()} else={<FileBrowser/>}>
      <Each of={[gitTarget()]} key={id=>id}>{id=><GitPanel id={id()}/>}</Each>
    </If>
  </View>;
}

function FileBrowser(){
  function chooseLocal(save:boolean) {
    const id=selected(), path=remote(), directory=listedPath("");
    action("pick-local",async()=>{
      const result=await call<string|null>("pickLocal",{kind:save?"save":"file",name:path.split("/").pop()});
      if(!result || selected()!==id || path!==remote() || listedPath("")!==directory)return;
      local.set(result);
      if(!save){
        const file=result.replace(/\\/g,"/").split("/").pop()!;
        if(directory && dir().replace(/\/+$/,"")+"/"===directory)remote.set(listedPath(file));
        else remote.set("");
        content.set(null);
      }
      confirm.set("");
    });
  }
  return (
    <View style={fill}>
      <If
        when={!selected()}
        else={
          <DropImport content={<View style={fill}>
            <View style={{ ...row, height: 48, paddingHorizontal: 18, gap: 8 }}>
              <Icon name="folder" color={c().accent} />
              <Text style={{ ...heading(), flex: 1 }}>{name(selected())}</Text>
              <Text style={label()}>{machine(selected())?.protocol==="SSH"?"SFTP":machine(selected())?.protocol}</Text>
              <If when={machine(selected())?.protocol==="SSH"}><Button id="files-git" text="Git" icon="branch" compact click={()=>openGit(selected())}/></If>
              <If when={machine(selected())?.protocol!=="ADB"}><Button id="files-services" text="服务与命令" compact icon="cable"
                click={()=>openServices(selected(),"sftp")}/></If>
              <Button id="choose-files" text="选择连接" compact icon="server" click={chooseConnection} />
              <ConnectionActions />
            </View>
            <Divider />
            <View style={{ ...row, gap: 8, paddingHorizontal: 14, paddingVertical: 8 }}>
              <Button
                text="上级"
                icon="up"
                compact
                click={() => browse(dir().replace(/\/+$/, "") + "/..")}
              />
              <Input
                testID="files-dir"
                style={{ ...input(), flex: 1 }}
                focusStyle={focus()}
                value={dir()}
                onChange={({ value }) => dir.set(value)}
                onSubmit={() => browse(dir())}
              />
              <Button text={listingBusy()?"读取中":"打开"} compact kind="accent" click={() => browse(dir())} />
              <If when={machine(selected())?.protocol==="SSH"||machine(selected())?.protocol==="ADB"}>
                <Button compact text="返回终端" icon="terminal" id="return-terminal" click={()=>visit("终端",selected())}/>
              </If>
              <Button compact iconOnly icon="reboot" text="刷新目录" click={()=>browse(listedDir()||".")}/>
            </View>
            <Divider />
            <If when={!!listError()}><View style={{...row,paddingHorizontal:12,gap:8}}>
              <Text numberOfLines={2} style={{...label(),...fill,color:c().danger}}>{listError()}</Text>
              <If when={machine(selected())?.protocol==="SSH"}><Button compact text="SFTP 服务" icon="cable"
                click={()=>openServices(selected(),"sftp")}/></If>
            </View></If>
            <List
              smoothWheel
              testID="file-list"
              each={files()}
              keyExtractor={(f) => f.name}
              estimatedItemSize={35}
              style={{ ...fill, backgroundColor: c().surface }}
              contentStyle={{ padding: 8 }}
            >
              {(f) => (
                <View style={{ ...row, height: 35 }}>
                  <View
                    testID={"file-" + f().name}
                    style={{
                      ...row,
                      height: 35,
                      flex: 1,
                      gap: 10,
                      paddingHorizontal: 12,
                      borderRadius: 6,
                      cursor: "pointer",
                      backgroundColor: remote() === listedPath(f().name) ? c().selected : "transparent",
                    }}
                    hoverStyle={{ backgroundColor: c().hover }}
                    onPress={() => {
                      const path = listedPath(f().name);
                      if (f().dir) browse(path);
                      else {
                        remote.set(path);
                        content.set(null);
                        confirm.set("");
                        destination.set("");
                      }
                    }}
                  >
                    <Icon name={f().dir ? "folder" : "file"} color={f().dir ? c().accent : c().text} />
                    <Text numberOfLines={1} style={{ color: c().fg, fontSize: 13, flex: 1 }}>
                      {f().name}
                    </Text>
                    <Text style={label()}>{f().mode + "    " + f().size + " B"}</Text>
                  </View>
                  <If when={f().dir}>
                    <Button
                      id={"delete-folder-" + f().name}
                      compact
                      iconOnly
                      text={"删除文件夹 " + f().name}
                      icon="trash"
                      kind="danger"
                      click={() => fileOp("delete", undefined, listedPath(f().name))}
                    />
                  </If>
                </View>
              )}
            </List>
            <Divider />
            <View style={{ padding: 14, gap: 9, backgroundColor: c().side }}>
              <TransferStatus />
              <Field
                id="files-remote"
                hint="远端文件或文件夹完整路径"
                value={remote()}
                change={(v) => {
                  remote.set(v);
                  content.set(null);
                  confirm.set("");
                }}
              />
              <View style={{ ...row, gap: 10 }}>
                <View style={fill}>
                  <Field
                    id="files-local"
                    hint="本机文件完整路径（上传或下载）"
                    value={local()}
                    change={(v) => {local.set(v);confirm.set("");}}
                  />
                </View>
                <Button compact id="choose-upload" text="选文件" icon="upload" click={()=>chooseLocal(false)}/>
                <Button compact id="choose-download" text="另存为" icon="download" click={()=>chooseLocal(true)}/>
                <View style={fill}>
                  <Field
                    id="files-dest"
                    hint="重命名目标路径"
                    value={destination()}
                    change={(v) => destination.set(v)}
                  />
                </View>
              </View>
              <If when={content() !== null}><TextEditor /></If>
              <View style={{ ...row, gap: 6, flexWrap: "wrap" }}>
                <Button text="上传" icon="upload" kind="accent" click={() => fileOp("upload")} />
                <Button text="下载" icon="download" kind="accent" click={() => fileOp("download")} />
                <Button text="重命名" icon="edit" click={() => fileOp("rename")} />
                <Button id="open-text" text="打开文本" icon="file" click={() => fileOp("read")} />
                <If when={content() !== null}>
                  <Button text="保存文本" kind="primary" click={() => fileOp("write")} />
                </If>
                <View style={fill} />
                <Button
                  id="delete-file"
                  text="删除"
                  icon="trash"
                  kind="danger"
                  click={() => fileOp("delete")}
                />
              </View>
              <If when={!!confirm()}>
                <Text style={{ color: c().danger, fontSize: 12 }}>
                  {"再次点击同一按钮确认：" + remote() + "  ·  " + local()}
                </Text>
              </If>
            </View>
          </View>}/>
        }
      >
        <View style={{...fill,justifyContent:"center",alignItems:"center",gap:10}}>
          <Icon name="folder" size={30} color={c().muted}/>
          <Text style={heading()}>文件管理</Text>
          <Button id="choose-files" text="选择连接" icon="server" kind="primary" click={chooseConnection}/>
        </View>
      </If>
    </View>
  );
}
