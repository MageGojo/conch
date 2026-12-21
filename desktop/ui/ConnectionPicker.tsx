import { computed, List, signal, Text, View, windowSize } from "nsh";
import { Dialog, Input } from "nsh/base";
import { Badge, Button, Dot } from "./Controls";
import { Icon } from "./Icon";
import { card, colors as c, fill, focus, heading, input, label, row } from "./theme";
import { fileOnly, address, edit, machines, matches, pick, picker, selected } from "./workspace";

// All saved profiles are available, regardless of sidebar visibility, filters or transport state.
function Choices() {
  const query = signal("");
  const results = computed(() => {
    const key = query().trim().toLowerCase();
    return machines().filter(m => matches(m, key));
  });
  const action = (id:string) => {
    if(fileOnly(id) && (picker()==="终端"||picker()==="监控")) return "打开文件";
    switch (picker()) {
      case "文件": return "打开文件";
      case "监控": return "查看监控";
      case "终端": return "打开终端";
      default: return "选择";
    }
  };
  return (
    <View style={{ gap: 12 }}>
      <View style={{ ...row, gap: 8 }}>
        <Icon name="server" color={c().accent} />
        <Text style={heading()}>选择连接</Text>
        <Badge text={String(results().length)} />
        <View style={fill} />
        <Button id="picker-cancel" text="取消" compact click={() => picker.set(null)} />
      </View>
      <Input
        autoFocus
        testID="picker-search"
        placeholder="搜索名称、分组、主机或标签"
        value={query()}
        style={input()}
        focusStyle={focus()}
        onChange={({ value }) => query.set(value)}
        onSubmit={() => {
          if (results().length === 1) pick(results()[0].connection_id);
        }}
      />
      {results().length
        ? (
          <List
            testID="picker-list"
            smoothWheel
            each={results()}
            keyExtractor={item => item.connection_id}
            estimatedItemSize={58}
            style={{ height: Math.min(348, windowSize().height - 218, results().length * 58) }}
          >
            {(item) => (
              <View style={{
                ...row, gap: 8, paddingHorizontal: 10, height: 58, borderRadius: 8,
                backgroundColor: selected() === item().connection_id ? c().selected : "transparent",
              }} hoverStyle={{ backgroundColor: c().hover }}>
                <View
                  testID={"pick-" + item().connection_id}
                  accessibilityLabel={item().name}
                  role="button"
                  style={{ ...fill, ...row, gap: 9, height: 56, cursor: "pointer" }}
                  onPress={() => pick(item().connection_id)}
                >
                  <Dot online={item().connected} />
                  <View style={{ ...fill, gap: 4 }}>
                    <Text numberOfLines={1} style={{ fontSize: 14, fontWeight: "600", color: c().fg }}>
                      {item().name}
                    </Text>
                    <Text numberOfLines={1} style={label()}>{item().folder + "  ·  " + address(item())}</Text>
                  </View>
                  <Text style={{ ...label(), color: c().accent }}>
                    {selected() === item().connection_id && action(item().connection_id) === "选择" ? "已选" : action(item().connection_id)}
                  </Text>
                </View>
                {picker() === "连接"
                  ? <Button compact id={"picker-connect-" + item().connection_id}
                      text={fileOnly(item().connection_id) ? "文件" : item().connected ? "打开终端" : "连接"} icon="terminal" kind="accent"
                      click={() => pick(item().connection_id, true)} />
                  : null}
              </View>
            )}
          </List>
        )
        : <Text style={label()}>{machines().length ? "没有匹配的连接，请更换关键词。" : "尚未保存连接。"}</Text>}
      <View style={{ ...row, gap: 8 }}>
        <Text numberOfLines={1} style={{ ...label(), ...fill }}>
          {picker() === "MCP" ? "选择不会自动授权。" : "绿点表示已连接。"}
        </Text>
        <Button text="新建连接" id="picker-add" compact icon="plus" click={() => edit()} />
      </View>
    </View>
  );
}

export function ConnectionPicker() {
  return (
    <Dialog
      open={picker() !== null}
      onOpenChange={({ open }) => { if (!open) picker.set(null); }}
      accessibilityLabel="选择已保存连接"
      backdropStyle={{ backgroundColor: "#06142666" }}
      style={{ ...card(), margin: "auto", width: Math.min(520, windowSize().width - 44), padding: 18 }}
    >
      {picker() ? <Choices /> : null}
    </Dialog>
  );
}
