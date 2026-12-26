import { cleanup, effect, host, keymap, signal, Text, View, type InputRef } from "nsh";
import { Input } from "nsh/base";
import { Button } from "./Controls";
import { suggestions } from "./commandGuide";
import { colors as c, fill, label, mono, row } from "./theme";
import { call, connecting, environment, error, message, notice, picker, preferences, selected, tab, openPty } from "./workspace";

type Screen = { revision:number; closed:boolean; x:number; y:number; cursor:boolean; application:boolean; offset?:number; lines:string[] };

export function Interactive(p:{id:string}){
  const id=p.id, token=tab(id).pty(), font=()=>preferences().font, h=()=>font()+5, w=()=>font()*.61;
  const display=signal<Screen|null>(null), text=signal(""), paste=signal("");
  const focus=signal<"shell"|"editor"|null>(null);
  const draft=tab(id).ptyDraft, resumeDraft=!!draft();
  let recall=-1, stash="";
  const options=signal(false);
  let wheel=0;
  function scroll(rows:number){
    if(!rows||!alive||selected()!==id||picker())return;
    call("pty",{id,token,action:"scroll",rows}).catch(()=>{});
  }
  function restart(){
    tab(id).pty.set(0);
    openPty(id);
  }
  let shell!:InputRef, editor!:InputRef, alive=true, size="";
  let writing=false;
  const buffered:string[]=[];
  async function write(value:string){
    writing=true;
    try {
      // Send the first key immediately. Coalesce only while the bridge is busy.
      while(value && alive){
        await call("pty",{id,token,action:"input",input:value});
        value=buffered.shift()||"";
      }
    } catch(e){
      buffered.length=0;
      if(alive)error.set(message(e));
    } finally {writing=false;}
  }
  function writable(){
    return alive && !display()?.closed && selected()===id && tab(id).pty()===token && !picker() && !connecting();
  }
  function send(value:string){
    if(!value||!writable())return;
    if(!writing){void write(value);return;}
    // Never join a large paste to the next keystroke past the 64 KiB PTY limit.
    const tail=buffered.length-1;
    if(tail>=0 && buffered[tail].length+value.length<=16384)buffered[tail]+=value;
    else buffered.push(value);
  }
  function insert(value:string){
    if(focus()!=="shell"||!value||paste())return;
    if(/[\r\n]/.test(value))paste.set(value);else send(value);
  }

  function blur(from:"shell"|"editor"){
    if(focus()===from)focus.set(null);
  }

  // The visible command line is independent of the PTY's keyboard sink.
  // Keep the draft local across focus changes and send one complete line on Enter.
  function submitLine(){
    if(focus()!=="editor"||!writable()||paste()||!draft())return;
    send(draft()+"\r");
    draft.set("");
    recall=-1;stash="";
  }
  function fillLine(value:string){
    draft.set(value);
    editor?.focus();
    editor?.setSelection(value.length);
  }
  function history(step:number){
    const items=tab(id).history();
    if(!items.length){
      if(step<0)return;
      notice.set("暂无常用命令。点击上方终端后按 ↑ 查看 Shell 历史。");
      editor?.focus();
      return;
    }
    const next=Math.max(-1,Math.min(items.length-1,recall+step));
    if(next===recall)return;
    if(recall<0)stash=draft();
    recall=next;
    fillLine(next<0?stash:items[next].command);
  }
  function complete(){
    if(!draft().trim())return;
    const match=suggestions(draft(),environment(id),tab(id).history())[0];
    if(match){recall=-1;fillLine(match.command);}
  }

  // The native editor reports cumulative values until a clear reaches it.
  // Only a committed key or a reported paste is PTY input, never that value.
  let clear:ReturnType<typeof setTimeout>|undefined;
  function reset(value:string){
    text.set(value);
    if(clear===undefined)clear=setTimeout(()=>{clear=undefined;text.set("");},0);
  }

  let reading=false, dirty=false, last=0;
  let timer:ReturnType<typeof setTimeout>|undefined;
  function requestScreen(){
    if(!alive||display()?.closed)return;
    dirty=true;
    if(reading||timer!==undefined)return;
    // Wake immediately after idle, cap continuous output at one frame per 16 ms.
    const elapsed=Date.now()-last;
    if(elapsed>=0 && elapsed<16)timer=setTimeout(read,16-elapsed);
    else void read();
  }
  async function read(){
    timer=undefined;reading=true;dirty=false;last=Date.now();
    try{
      const frame=await call<Screen|null>("pty",{id,token,action:"screen",revision:display()?.revision||0});
      if(alive&&frame)display.set(frame);
    }catch(e){
      if(alive){error.set(message(e));if(tab(id).pty()===token){tab(id).openError.set(message(e));tab(id).pty.set(0);}}
    }finally{
      reading=false;
      if(dirty)requestScreen();
    }
  }
  const off=host.on("ptyChanged",changed=>{if(changed===token)requestScreen();});
  requestScreen();
  cleanup(()=>{
    alive=false;off();buffered.length=0;
    if(timer!==undefined)clearTimeout(timer);
    if(clear!==undefined)clearTimeout(clear);
  });
  const arrow=(suffix:string)=>send((display()?.application?"\x1bO":"\x1b[")+suffix);
  effect(()=>{
    if(!focus()||selected()!==id||paste()||picker()||connecting())return;
    if(focus()==="editor")return keymap.bind({
      up:()=>history(1),down:()=>history(-1),tab:complete,escape:()=>shell?.focus(),
    },{when:"always",overFocused:true});
    return keymap.bind({
      up:()=>arrow("A"),down:()=>arrow("B"),right:()=>arrow("C"),left:()=>arrow("D"),
      home:()=>arrow("H"),end:()=>arrow("F"),delete:()=>send("\x1b[3~"),
      escape:()=>send("\x1b"),tab:()=>send("\t"),
      "ctrl+c":()=>send("\x03"),"ctrl+d":()=>send("\x04"),"ctrl+l":()=>send("\x0c"),
      "ctrl+a":()=>send("\x01"),"ctrl+e":()=>send("\x05"),"ctrl+r":()=>send("\x12"),
      "ctrl+u":()=>send("\x15"),"ctrl+z":()=>send("\x1a"),
    },{when:"always",overFocused:true});
  });
  return <View testID="pty-view" style={{...fill,paddingHorizontal:12,paddingTop:10,paddingBottom:8,gap:6,backgroundColor:c().surface}}>
    <View testID="pty-screen" style={{...fill,overflow:"hidden"}} onPress={()=>shell?.focus()}
      onWheel={e=>{
        wheel-=e.delta.y*(e.deltaMode==="lines"?3:1/h());
        const rows=Math.trunc(wheel);
        if(rows){scroll(rows);wheel-=rows;}
      }}
      onLayout={({bounds})=>{
      const cols=Math.max(2,Math.floor(bounds.size.width/w())), rows=Math.max(2,Math.floor(bounds.size.height/h()));
      if(bounds.size.width<50||bounds.size.height<50||size===cols+"x"+rows)return;
      size=cols+"x"+rows;
      call("pty",{id,token,action:"resize",cols,rows}).catch(e=>{if(alive)error.set(message(e));});
    }}>
      <Text selectable style={{...mono,fontSize:font(),lineHeight:h(),color:c().fg}}>{display()?.lines.join("\n")||""}</Text>
      {/* Keep direct PTY input on the screen, including IME positioning and secret prompts. */}
      <Input ref={shell} testID="pty-raw-input" accessibilityLabel="直接输入终端"
        autoFocus={!resumeDraft} masked autoCorrect={false} autoCapitalize="none" pointerEvents="none" value={text()}
        style={{position:"absolute",width:1,height:h(),left:(display()?.x||0)*w(),top:(display()?.y||0)*h(),
          opacity:0.02,padding:0,backgroundColor:"transparent",color:"transparent",caretColor:"transparent"}}
        onFocus={()=>focus.set("shell")} onBlur={()=>blur("shell")}
        pasteBehavior="report" onPaste={e=>insert(e.text)}
        onKeyPress={({key})=>{
          if(key==="Enter"||key==="Escape")return; // submit / keymap
          insert(key==="Backspace"?"\x7f":key);
        }}
        onChange={({value})=>reset(value)}
        onSubmit={()=>{if(focus()==="shell"&&!paste())send("\r");}} submitBehavior="submit"/>
      <If when={focus()==="shell"&&!!display()?.cursor&&!display()?.closed}><View style={{position:"absolute",left:(display()?.x||0)*w(),top:(display()?.y||0)*h(),width:w(),height:h(),backgroundColor:c().accent,opacity:.45}}/></If>
    </View>
    <If when={!!display()?.offset}><View style={row}>
      <Button compact icon="down" text={"返回实时终端 · "+(display()?.offset || 0)+" 行"} click={()=>scroll(-2000)}/>
    </View></If>
    <If when={!!paste()}><View style={{...row,gap:8}}><Text style={{...label(),...fill}}>粘贴包含换行，可能立即执行命令。</Text>
      <Button text="取消" click={()=>paste.set("")}/><Button id="pty-confirm-paste" text="确认发送" kind="danger" click={()=>{send(paste());paste.set("");}}/></View></If>
    <If when={options()}><View style={{...row,gap:5,flexWrap:"wrap"}}>
      <Button compact text="Esc" click={()=>send("\x1b")}/>
      <Button compact text="Ctrl+C" click={()=>send("\x03")}/>
      <Button compact text="Ctrl+D" click={()=>send("\x04")}/>
      <Button compact text="清屏" icon="broom" click={()=>send("\x0c")}/>
      <Text style={{...label(),...fill}}>密码和交互程序请点击上方终端输入。</Text>
    </View></If>
    <View style={{...row,height:35,gap:5,paddingHorizontal:6,borderRadius:7,
      borderWidth:1,borderColor:focus()==="editor"?c().accent:c().line,backgroundColor:c().input}}>
      <Input ref={editor} testID="pty-input" accessibilityLabel="命令输入" autoFocus={resumeDraft}
        value={draft()} readonly={!!display()?.closed} autoCorrect={false} autoCapitalize="none"
        style={{...mono,...fill,height:30,fontSize:13,color:c().fg,caretColor:c().accent,
          backgroundColor:c().input,paddingHorizontal:8}}
        placeholder={display()?.closed?"会话已结束":"输入命令，回车发送 · Esc 返回终端"}
        onFocus={()=>focus.set("editor")} onBlur={()=>blur("editor")}
        onChange={({value})=>{recall=-1;stash="";draft.set(value);}}
        onSubmit={submitLine} submitBehavior="submit"/>
      <If
        when={!!display()?.closed}
        else={
          <>
            <Button compact id="pty-history" icon="history" text="历史" click={()=>history(1)}/>
            <Button compact id="pty-options" icon="settings" text="选项" kind={options()?"accent":"plain"} click={()=>options.set(!options())}/>
            <Button compact iconOnly text="中断 Ctrl+C" icon="stop" click={()=>send("\x03")}/>
          </>
        }
      >
        <Button compact text="重新打开" icon="reboot" click={restart}/>
      </If>
    </View>
  </View>;
}
