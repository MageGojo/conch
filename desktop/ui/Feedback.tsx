import { keymap, Scroll, signal, Text, View, windowSize } from "nsh";
import { Button } from "./Controls";
import { Icon } from "./Icon";
import { card, center, colors as c, fill, heading, label, mono, row } from "./theme";
import {
  approval,
  approve,
  cancelApproval,
  connect,
  dismiss,
  edit,
  error,
  machine,
  name,
  notice,
  problem,
} from "./workspace";

export function Feedback() {
  const detail = signal(false);
  return (
    <View
      style={{
        gap: 5,
        paddingHorizontal: 16,
        paddingVertical: 7,
        backgroundColor: c().surface,
        borderBottomWidth: 1,
        borderColor: c().subtle,
      }}
    >
      <View style={{ ...row, gap: 8 }}>
        <Icon name={error() ? "alert" : "check"} color={error() ? c().danger : c().good} />
        <Text selectable style={{ ...fill, fontSize: 13, color: error() ? c().danger : c().text }}>
          {error() || notice()}
        </Text>
        {problem()
          ? (
            <View style={{ ...row, gap: 6 }}>
              <Button
                id="retry-connection"
                compact
                icon="reboot"
                text="重试"
                kind="accent"
                click={() => connect(problem()!.id, true, problem()!.destination)}
              />
              <Button compact text="检查配置" click={() => edit(machine(problem()!.id))} />
              <Button compact text={detail() ? "收起" : "详情"} click={() => detail.set(!detail())} />
            </View>
          )
          : null}
        <Button text="关闭提示" compact iconOnly icon="close" click={dismiss} />
      </View>
      {detail() && problem() ? <Text selectable style={label()}>{problem()!.raw}</Text> : null}
    </View>
  );
}

export function DeletePrompt() {
  const pending = approval()!;
  keymap.bind("escape", cancelApproval, { when: "always" });
  return (
    <View
      testID="delete-prompt"
      style={{
        ...center,
        position: "absolute",
        left: 0,
        right: 0,
        top: 0,
        bottom: 0,
        backgroundColor: "#06142677",
        padding: 22,
      }}
      onPress={() => {}}
    >
      <View style={{ ...card(), width: Math.min(520, windowSize().width - 44), padding: 22, gap: 15 }}>
        <View style={{ ...row, gap: 9 }}>
          <Icon name="trash" size={21} color={c().danger} />
          <Text style={heading()}>确认删除？</Text>
        </View>
        <Text style={{ fontSize: 13, color: c().text }}>
          文件或文件夹可能无法恢复。请先核对设备和目标。
        </Text>
        <Scroll
          smoothWheel
          style={{
            maxHeight: Math.min(300, windowSize().height * 0.42),
            backgroundColor: c().input,
            borderRadius: 9,
          }}
          contentStyle={{ gap: 7, padding: 13 }}
        >
          <Text selectable style={{ ...label(), fontWeight: "600" }}>{"设备：" + name(pending.id)}</Text>
          {pending.cwd !== undefined
            ? <Text selectable style={label()}>{"目录：" + (pending.cwd || "登录时的默认目录")}</Text>
            : null}
          <Text style={label()}>
            {pending.cwd !== undefined ? "即将执行的完整命令" : "要删除的路径"}
          </Text>
          <Text selectable style={{ ...mono, color: c().fg, fontSize: 14 }}>{pending.input}</Text>
        </Scroll>
        <View style={{ ...row, justifyContent: "flex-end", gap: 12 }}>
          <Button id="cancel-delete" text="取消" click={cancelApproval} />
          <View
            testID="confirm-delete"
            role="button"
            accessibilityLabel="确认删除"
            onPress={approve}
            style={{
              ...row,
              ...center,
              gap: 6,
              cursor: "pointer",
              borderRadius: 8,
              height: 36,
              paddingHorizontal: 14,
              backgroundColor: "#C13949",
            }}
            activeStyle={{ opacity: 0.8 }}
          >
            <Icon name="trash" color="#FFFFFF" size={14} />
            <Text style={{ color: "#FFFFFF", fontWeight: "600", fontSize: 13 }}>确认删除</Text>
          </View>
        </View>
      </View>
    </View>
  );
}
