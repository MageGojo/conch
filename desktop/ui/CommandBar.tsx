import { Input } from "nsh/base";
import {
  cleanup,
  computed,
  effect,
  type InputRef,
  keymap,
  Scroll,
  type ScrollRef,
  signal,
  Text,
  View,
  windowSize,
} from "nsh";
import { Button, Divider } from "./Controls";
import { Icon } from "./Icon";
import { card, center, colors as c, fill, label, mono, row } from "./theme";
import {
  approval,
  call,
  cancelApproval,
  environment,
  error,
  name,
  picker,
  preferences,
  selected,
  tab,
  type Usage,
} from "./workspace";
import { explain, suggestions } from "./commandGuide";

const current = () => tab(selected());
const env = () => environment(selected());
type Fill = (command: string) => void;

// Suggestions and history are opt-in. Selecting one fills the reviewed
// command line; it never writes to the active interactive shell.
export function CommandShelf(p: { fill: Fill }) {
  const picks = computed(() => suggestions("",env(),current().history()).slice(0,40));
  return <Scroll testID="command-starters" smoothWheel style={fill} contentStyle={{padding:6}}>
    <Each of={picks()} key={item=>item.command}>{item=>
      <View role="button" testID={"starter-"+item().command} onPress={()=>p.fill(item().command)}
        style={{...row,height:29,gap:10,paddingHorizontal:10,cursor:"pointer"}}
        hoverStyle={{backgroundColor:c().hover}}>
        <Text numberOfLines={1} style={{...mono,width:"36%",fontSize:12,color:c().accent}}>{item().command}</Text>
        <Text numberOfLines={1} style={{...label(),...fill}}>{item().info}</Text>
        <Text style={label()}>填入</Text>
      </View>}
    </Each>
  </Scroll>;
}

export function CommandBar(p: { submit: () => void; focus: (fn: () => void) => void }) {
  let input!: InputRef;
  let list: ScrollRef;
  const rowHeight = 37;
  const listHeight = () => Math.min(168, windowSize().height * 0.28);
  const focused = signal(false);
  const confirmClear = signal(false);
  const draft = () => current().draft();
  const menu = () => current().menu();
  const tip = computed(() => explain(draft(), env()));
  const choices = computed(() => {
    if (menu() === "closed" || (menu() === "auto" && !draft().trim())) return [];
    return suggestions(draft(), env(), current().history(), menu() === "history")
      .filter((v) => v.command.trim() !== draft().trim() || menu() === "history")
      .slice(0, menu() === "history" ? 60 : 4);
  });
  const active = () => Math.max(0, current().cursor());
  const close = () => {
    current().menu.set("closed");
    current().cursor.set(-1);
    confirmClear.set(false);
  };
  const focus = () => {
    input?.focus();
    input?.setSelection(draft().length);
  };
  p.focus(focus);
  function fillLine(value: string) {
    current().draft.set(value);
    close();
    focus();
  }
  function showHistory() {
    confirmClear.set(false);
    current().menu.set(menu() === "history" ? "closed" : "history");
    current().cursor.set(-1);
    focus();
  }
  function move(direction: number) {
    if (menu() !== "closed" && choices().length) {
      const n = choices().length;
      const old = current().cursor();
      const index = old < 0 ? (direction < 0 ? n - 1 : 0) : (old + direction + n) % n;
      current().cursor.set(index);
      if (n * rowHeight > listHeight()) {
        list?.scrollTo({
          y: Math.max(0, (index + 0.5) * rowHeight - listHeight() / 2),
          animated: false,
        });
      }
      return;
    }
    // Preserve the draft while walking back through this connection's recent lines.
    const t = current();
    const next = Math.max(-1, Math.min(t.history().length - 1, t.recall - direction));
    if (next === t.recall) return;
    if (t.recall === -1) t.stash = draft();
    t.recall = next;
    fillLine(next < 0 ? t.stash : t.history()[next].command);
  }
  function accept() {
    const item = choices()[active()];
    if (item) {
      current().recall = -1;
      fillLine(item.command);
    }
  }
  async function clearHistory() {
    if (!confirmClear()) {
      confirmClear.set(true);
      return;
    }
    const id = selected(), t = current();
    const rev = ++t.historyRevision;
    try {
      const items = await call<Usage[]>("commandHistory", { id, clear: true });
      if (t.historyRevision === rev) {
        t.history.set(items);
        t.recall = -1;
      }
      close();
    } catch {
      error.set("无法清除常用命令，请稍后重试。");
    }
  }
  effect(() => {
    if (!focused() || picker() || approval()) return;
    return keymap.bind({
      up: () => move(-1),
      down: () => move(1),
      "ctrl+r": showHistory,
      escape: () => {
        if (approval()) cancelApproval();
        else close();
      },
    }, { when: "always", overFocused: true });
  });
  effect(() => {
    if (!focused() || picker() || approval() || !choices().length) return;
    return keymap.bind("tab", accept, { when: "always", overFocused: true });
  });
  cleanup(() => p.focus(() => {}));
  return (
    <View style={{ backgroundColor: c().side, flexShrink: 0 }}>
      <Divider />
      {menu() === "history" || choices().length
        ? (
          <View testID="completion-list" style={{ padding: 10, gap: 5, backgroundColor: c().surface }}>
            <View style={{ ...row, gap: 8, paddingHorizontal: 5, minHeight: 22 }}>
              <Icon name={menu() === "history" ? "history" : "book"} size={14} color={c().accent} />
              <Text style={{ ...label(), flex: 1 }}>
                {menu() === "history" ? "此终端常用 · 按使用次数" : "命令建议"}
              </Text>
              {menu() === "history" && current().history().length
                ? (
                  <Button
                    compact
                    text={confirmClear() ? "确认清除" : "清除常用"}
                    id="forget-commands"
                    kind="danger"
                    click={clearHistory}
                  />
                )
                : <Text style={{ fontSize: 11, color: c().muted }}>↑ ↓ 选择　Tab 填入</Text>}
              <Button compact iconOnly icon="close" text="关闭建议" click={close} />
            </View>
            {!choices().length
              ? (
                <Text style={{ ...label(), padding: 9 }}>
                  没有匹配的常用命令。只记成功的常用操作，行首加空格可跳过记录。
                </Text>
              )
              : null}
            <Scroll ref={list} smoothWheel style={{ maxHeight: listHeight() }}>
              <Each of={choices()} key={(v) => v.command}>
                {(item, i) => (
                  <View
                    role="button"
                    testID={"suggest-" + item().command}
                    onPress={() => {
                      current().recall = -1;
                      fillLine(item().command);
                    }}
                    style={{
                      ...row,
                      height: rowHeight,
                      borderRadius: 7,
                      paddingHorizontal: 9,
                      gap: 10,
                      cursor: "pointer",
                      backgroundColor: i() === active() ? c().selected : "transparent",
                    }}
                    hoverStyle={{ backgroundColor: c().hover }}
                  >
                    <Text
                      numberOfLines={1}
                      style={{
                        ...mono,
                        fontWeight: "600",
                        fontSize: 13,
                        minWidth: 88,
                        maxWidth: "40%",
                        color: c().accent,
                      }}
                    >
                      {item().command}
                    </Text>
                    <Text numberOfLines={1} style={{ ...fill, fontSize: 12, color: c().text }}>
                      {item().info}
                    </Text>
                    {item().uses
                      ? <Text style={{ fontSize: 11, color: c().muted }}>{item().uses + " 次"}</Text>
                      : null}
                    <Icon name="arrow" size={13} color={c().muted} />
                  </View>
                )}
              </Each>
            </Scroll>
          </View>
        )
        : null}
      {tip().warning
        ? (
          <View testID="shell-warning" style={{ ...row, paddingHorizontal: 15, paddingTop: 10, gap: 7 }}>
            <Icon name="alert" color={c().danger} size={14} />
            <Text style={{ ...fill, color: c().danger, fontSize: 12 }}>{tip().warning}</Text>
          </View>
        )
        : null}
      <View style={{ ...row, gap: 9, paddingHorizontal: 14, paddingTop: 11 }}>
        <View
          style={{
            ...row,
            ...fill,
            gap: 8,
            paddingHorizontal: 11,
            height: 43,
            backgroundColor: c().input,
            borderColor: focused() ? c().accent : c().line,
            borderWidth: 1,
            borderRadius: 10,
          }}
        >
          <Icon name="prompt" color={c().accent} size={17} />
          <Input
            ref={input}
            autoFocus
            testID="command-input"
            value={draft()}
            style={{
              ...mono,
              flex: 1,
              height: 39,
              fontSize: preferences().font,
              color: c().fg,
              caretColor: c().accent,
              placeholderColor: c().muted,
              backgroundColor: "transparent",
            }}
            placeholder="输入命令，或用中文搜索用途…"
            onFocus={() => focused.set(true)}
            onBlur={() => focused.set(false)}
            onChange={({ value }) => {
              const t = current();
              t.draft.set(value);
              t.cursor.set(-1);
              t.recall = -1;
              if (t.menu() !== "history") t.menu.set(value.trim() ? "auto" : "closed");
              confirmClear.set(false);
            }}
            onSubmit={() => p.submit()}
            submitBehavior="submit"
          />
          <Button
            id="history"
            text="常用命令"
            iconOnly
            compact
            icon="history"
            kind={menu() === "history" ? "accent" : "plain"}
            click={showHistory}
          />
        </View>
        <Button
          id="run"
          text={current().running() ? "执行中" : "执行"}
          icon="enter"
          kind="primary"
          click={() => p.submit()}
        />
      </View>
      <View style={{ ...row, gap: 6, minHeight: 33, paddingHorizontal: 16, paddingVertical: 7 }}>
        <Text testID="command-info" style={{ ...fill, color: c().text, fontSize: 11.5 }}>
          {tip().info || (draft().startsWith(" ")
            ? "本条不记入常用命令"
            : draft()
            ? "回车执行当前输入，建议只会填入"
            : "↑ ↓ 历史　Tab 补全　回车执行")}
        </Text>
        {menu() !== "closed" ? <Text style={{ fontSize: 11, color: c().muted }}>Esc 收起</Text> : null}
      </View>
    </View>
  );
}
