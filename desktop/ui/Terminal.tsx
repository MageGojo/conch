import { Interactive } from "./Interactive";
import { ConnectionMenu } from "./ConnectionMenu";
import { Clipboard, List, type ListRef, Scroll, Text, View } from "nsh";
import { Button, Divider, Dot } from "./Controls";
import { Icon } from "./Icon";
import { card, colors as c, fill, mono, row } from "./theme";
import {
  approval, browse, machine, openPty, showConnections, toggleMode,
  type Block,
  call,
  closeTab,
  connecting,
  picker,
  chooseConnection,
  environment,
  error,
  message,
  name,
  notice,
  page,
  preferences,
  selected,
  tab,
  tabs,
  type Usage,
  visit,
} from "./workspace";
import { compactPath, explain, failureHelp, mismatchText, platformName } from "./commandGuide";
import { connectionHelp } from "./connectionHelp";
import { CommandBar } from "./CommandBar";

const current = () => tab(selected());
const env = () => environment(selected());
let nextBlock = 0;
type Response = {
  body: string;
  code: number;
  cwd: string;
  platform?: string;
  missing?: boolean;
  correction?: string;
  history?: Usage[];
  historyWarning?: boolean;
};

async function copy(value: string, what: string) {
  try {
    const status = await Clipboard.writeText(value);
    if (status === "failed") throw Error();
    notice.set("已复制" + what);
  } catch {
    error.set("无法复制，请手动选择文本。");
  }
}

function CommandBlock(p: { block: Block; fill: (s: string) => void }) {
  const block = () => p.block;
  const ok = () => block().code === 0;
  const first = () => block().cmd.split(/\s+/)[0];
  const rest = () => block().cmd.slice(first().length);
  return (
    <View style={{ ...card(), borderRadius: 11, overflow: "hidden" }}>
      <View style={{ ...row, paddingHorizontal: 12, paddingVertical: 7, gap: 8 }}>
        <Icon name={ok() ? "check" : "alert"} color={ok() ? c().good : c().danger} size={15} />
        <Text selectable style={{ ...mono, ...fill, fontSize: preferences().font, color: c().fg }}>
          <Text style={{ fontWeight: "600", color: c().accent }}>{first()}</Text>
          <Text style={{ color: c().text }}>{rest()}</Text>
        </Text>
        <Text style={{ fontSize: 11, color: c().muted }}>{block().ms + " ms"}</Text>
        <View
          style={{
            backgroundColor: ok() ? c().goodBg : c().input,
            paddingHorizontal: 7,
            paddingVertical: 3,
            borderRadius: 5,
          }}
        >
          <Text style={{ fontSize: 11, color: ok() ? c().good : c().danger, fontWeight: "600" }}>
            {ok() ? "成功" : block().code < 0 ? "未完成" : "退出 " + block().code}
          </Text>
        </View>
        <Button text="填入" compact icon="reboot" click={() => p.fill(block().cmd)} />
        {block().body
          ? (
            <Button
              text="复制输出"
              compact
              iconOnly
              icon="copy"
              click={() => copy(block().body, "输出")}
            />
          )
          : null}
      </View>
      {block().info
        ? (
          <Text style={{ fontSize: 12, color: c().text, paddingHorizontal: 14, paddingBottom: 9 }}>
            {block().info}
          </Text>
        )
        : null}
      {block().warning
        ? (
          <View style={{ ...row, paddingHorizontal: 13, paddingBottom: 10, gap: 7 }}>
            <Text style={{ ...fill, color: c().danger, fontSize: 12 }}>{block().warning}</Text>
            {block().correction
              ? (
                <Button
                  text={"填入 " + block().correction}
                  kind="accent"
                  compact
                  click={() => p.fill(block().correction!)}
                />
              )
              : null}
          </View>
        )
        : null}
      {block().body
        ? (
          <View
            style={{
              paddingHorizontal: 14,
              paddingVertical: 12,
              borderTopWidth: 1,
              borderColor: c().subtle,
              backgroundColor: c().input,
            }}
          >
            <Text selectable style={{ ...mono, color: c().fg, fontSize: preferences().font }}>
              {block().body.trimEnd()}
            </Text>
          </View>
        )
        : null}
    </View>
  );
}

function Tab(p: { id: string }) {
  const active=()=>p.id===selected();
  const trigger=<View style={{...row,height:35,borderRightWidth:1,borderRightColor:c().subtle,
    paddingTop:2,
    backgroundColor:active()?c().surface:"transparent",paddingHorizontal:5}}>
    {active()?<View style={{position:"absolute",left:0,right:0,top:0,height:2,backgroundColor:c().accent}}/>:null}
    <View role="button" testID={"tab-"+(p.id||"local")} onPress={()=>visit("终端",p.id)}
      style={{...row,cursor:"pointer",height:32,paddingHorizontal:7,gap:6}}>
      <Dot compact online={!p.id||!!machine(p.id)?.connected}/>
      <Text numberOfLines={1} style={{fontSize:12,maxWidth:160,color:active()?c().fg:c().text,fontWeight:active()?"600":"400"}}>{name(p.id)}</Text>
    </View>
    {p.id?<Button compact iconOnly text="关闭标签" icon="close" click={()=>closeTab(p.id)}/>:null}
  </View>;
  return machine(p.id)?<ConnectionMenu item={machine(p.id)!} trigger={trigger}/>:trigger;
}

export function Terminal() {
  let focus = () => {};
  let results: ListRef | undefined;

  function fillLine(value: string) {
    const t = current();
    t.draft.set(value);
    t.cursor.set(-1);
    t.recall = -1;
    t.menu.set("closed");
    focus();
  }

  async function submit(ticket?: number) {
    const id = selected(), t = tab(id), raw = t.draft(), command = raw.trim(), cwd = t.cwd();
    if (!command || t.running() || approval() || connecting() || picker()) return;
    if (command === "clear" || (env() === "windows" && command === "cls")) {
      t.blocks.set([]);
      fillLine("");
      return;
    }
    const start = Date.now();
    const before = env();
    const info = explain(command, before);
    t.running.set(true);
    t.menu.set("closed");
    t.recall = -1;
    t.cursor.set(-1);
    if (ticket === undefined) error.set("");
    const append = (result: Omit<Block, "id" | "cmd" | "ms">) => {
      t.blocks.set([
        { id: ++nextBlock, cmd: command, ms: Date.now() - start, ...result },
        ...t.blocks().slice(0, 99),
      ]);
      if (selected() === id && page() === "终端" && t === current()) {
        results?.scrollToOffset({ offset: 0, animated: false });
      }
    };
    try {
      const out = await call<Response | { confirmation: number }>("command", {
        id,
        cwd,
        command: raw,
        ...(ticket === undefined ? {} : { approval: ticket }),
      });
      if ("confirmation" in out) {
        const token = out.confirmation;
        const same = () =>
          page() === "终端" && selected() === id && current() === t && t.cwd() === cwd &&
          t.draft() === raw;
        if (!same()) {
          await call("cancelApproval", { token });
          return;
        }
        approval.set({
          id,
          token,
          cwd,
          input: command,
          execute: () => {
            if (same()) submit(token);
            else error.set("命令或目录已改变，未执行删除。");
          },
        });
        return;
      }
      if (t.draft() === raw) t.draft.set("");
      t.cwd.set(out.cwd);
      if(page()==="终端" && current()===t && selected()===id && out.cwd && cwd!==out.cwd) browse(out.cwd);
      if (out.platform) t.detected.set(out.platform);
      if (out.history) {
        t.historyRevision++;
        t.history.set(out.history);
      }
      if (out.historyWarning) notice.set("命令已执行，但常用记录保存失败。");
      const help = explain(command, out.platform || before);
      append({
        body: out.body,
        code: out.code,
        info: help.info,
        correction: out.correction,
        warning: failureHelp(out.code, out.body, out.missing === true, out.correction) || help.warning,
      });
    } catch (e) {
      const rawError = message(e);
      const hint = connectionHelp(rawError, platformName(before) === "iOS" ? "iOS" : before);
      const missing = /not found|not recognized|不是内部或外部命令/.test(rawError);
      append({
        body: hint === rawError ? rawError : "",
        code: -1,
        info: info.info,
        warning: missing ? mismatchText : hint === rawError ? info.warning : hint,
      });
    } finally {
      t.running.set(false);
    }
  }

  return <View style={{...fill,backgroundColor:c().surface}}>
    <View style={{...row,height:36,backgroundColor:c().side}}>
      <Button compact iconOnly text="连接管理" icon="folder" id="back-to-hosts" click={showConnections}/>
      <Scroll smoothWheel horizontal testID="terminal-tabs" style={fill} contentStyle={{...row}}>
        <Each of={tabs()} key={id=>id}>{id=><Tab id={id()}/>}</Each>
        <Button compact iconOnly text="新建会话" icon="plus" id="choose-terminal" click={chooseConnection}/>
      </Scroll>
      <Button compact id="toggle-pty" icon="terminal" text={current().blocksMode()?"交互终端":"命令块"}
        click={()=>toggleMode(selected())}/>
      <If when={current().blocksMode()}>
        <Button compact iconOnly id="clear-screen" text="清空命令块" icon="broom"
          click={()=>current().blocks.set([])}/>
      </If>
    </View>
    <Divider/>
    <If
      when={current().blocksMode()}
      else={
        <If
          when={current().pty() > 0}
          else={
            <View style={{...fill,padding:14,gap:9}}>
              <Text style={{...mono,color:current().openError()?c().danger:c().text,fontSize:preferences().font}}>
                {current().openError() || "正在打开终端…"}
              </Text>
              <If when={!!current().openError()}>
                <View style={row}>
                  <Button id="retry-pty" text="重试终端" compact icon="reboot" click={()=>openPty(selected())}/>
                  <Button text="切换到命令块" compact click={()=>toggleMode(selected())}/>
                </View>
              </If>
            </View>
          }
        >
          <Each of={[{id:selected(),token:current().pty()}]} key={s=>s.id+":"+s.token}>
            {s=><Interactive id={s().id}/>}
          </Each>
        </If>
      }
    >
      <View style={fill}>
        <If when={!!current().cwd()}>
          <View style={{...row,paddingHorizontal:12,height:27,gap:6}}>
            <Text numberOfLines={1} selectable style={{...mono,...fill,fontSize:12,color:c().text}}>{compactPath(current().cwd(),48)}</Text>
            <Button text="复制路径" compact iconOnly icon="copy" click={()=>copy(current().cwd(),"完整路径")}/>
          </View>
        </If>
        <List ref={(node)=>results=node} testID="command-blocks" smoothWheel style={fill}
          each={current().blocks()} keyExtractor={block=>String(block.id)} estimatedItemSize={102}
          contentStyle={{padding:12,gap:10}}>
          {block=><CommandBlock block={block()} fill={fillLine}/>}
        </List>
        <CommandBar submit={()=>submit()} focus={(fn)=>focus=fn}/>
      </View>
    </If>
  </View>;
}
