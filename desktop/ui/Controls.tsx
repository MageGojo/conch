import { Text, View } from "nsh";
import { Input } from "nsh/base";
import { type Glyph, Icon } from "./Icon";
import { center, colors as c, focus, input, row } from "./theme";

type ButtonProps = {
  text: string;
  icon?: Glyph;
  click: () => void;
  id?: string;
  kind?: "primary" | "danger" | "accent" | "plain" | "subtle";
  compact?: boolean;
  iconOnly?: boolean;
  wide?: boolean;
};
export function Hint(p: { text: string }) {
  return (
    <View
      style={{
        borderRadius: 6,
        paddingVertical: 5,
        paddingHorizontal: 9,
        borderColor: c().line,
        borderWidth: 1,
        backgroundColor: c().surface,
      }}
    >
      <Text style={{ fontSize: 12, color: c().fg }}>{p.text}</Text>
    </View>
  );
}

export function Button(p: ButtonProps) {
  const tint = () =>
    p.kind === "primary"
      ? c().ink
      : p.kind === "danger"
      ? c().danger
      : p.kind === "accent"
      ? c().accent
      : p.kind === "subtle"
      ? c().muted
      : c().text;
  return (
    <View
      role="button"
      testID={p.id}
      accessibilityLabel={p.text}
      tooltip={p.iconOnly ? <Hint text={p.text} /> : undefined}
      onPress={() => p.click()}
      style={{
        ...row,
        ...center,
        gap: 6,
        cursor: "pointer",
        flexShrink: 0,
        height: p.compact ? 27 : 36,
        width: p.iconOnly ? (p.compact ? 26 : 36) : p.wide ? "100%" : undefined,
        paddingHorizontal: p.iconOnly ? 0 : p.compact ? 5 : 13,
        borderRadius: p.compact ? 6 : 8,
        backgroundColor: p.kind === "primary"
          ? c().brand
          : p.kind === "accent"
          ? c().tint
          : "transparent",
      }}
      hoverStyle={{ backgroundColor: p.kind === "primary" ? c().brand : c().hover }}
      activeStyle={{ opacity: 0.73 }}
    >
      {p.icon ? <Icon name={p.icon} color={tint()} size={p.compact ? 14 : 16} /> : null}
      {!p.iconOnly
        ? (
          <Text style={{ fontSize: p.compact ? 12 : 13, fontWeight: "600", color: tint() }}>
            {p.text}
          </Text>
        )
        : null}
    </View>
  );
}

export function Field(
  p: { id?: string; hint: string; value: string; change: (v: string) => void; masked?: boolean; submit?: () => void },
) {
  return (
    <Input
      testID={p.id}
      style={input()}
      focusStyle={focus()}
      placeholder={p.hint}
      accessibilityLabel={p.hint}
      value={p.value}
      masked={!!p.masked}
      onSubmit={() => p.submit?.()}
      onChange={({ value }) => p.change(value)}
    />
  );
}

export function Dot(p: { online: boolean; compact?: boolean }) {
  return (
    <View
      style={{
        width: p.compact ? 6 : 8,
        height: p.compact ? 6 : 8,
        borderRadius: 4,
        flexShrink: 0,
        backgroundColor: p.online ? c().good : c().quiet,
      }}
    />
  );
}

export function Badge(p: { text: string; tone?: "good" | "accent" | "muted" }) {
  return (
    <View
      style={{
        ...center,
        borderRadius: 6,
        paddingHorizontal: 6,
        height: 18,
        backgroundColor: p.tone === "good" ? c().goodBg : p.tone === "accent" ? c().tint : c().soft,
      }}
    >
      <Text
        style={{
          fontSize: 10.5,
          fontWeight: "600",
          color: p.tone === "good" ? c().good : p.tone === "accent" ? c().accent : c().muted,
        }}
      >
        {p.text}
      </Text>
    </View>
  );
}

export function Divider() {
  return <View style={{ height: 1, flexShrink: 0, backgroundColor: c().subtle }} />;
}

export function Empty(p: { icon: Glyph; title: string; hint: string }) {
  return (
    <View style={{ ...center, gap: 10, flex: 1, padding: 30 }}>
      <Icon name={p.icon} size={30} color={c().muted} />
      <Text style={{ color: c().fg, fontWeight: "600", fontSize: 15 }}>{p.title}</Text>
      <Text style={{ fontSize: 13, color: c().text }}>{p.hint}</Text>
    </View>
  );
}
