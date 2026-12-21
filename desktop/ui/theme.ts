import { preferences } from "./workspace";

const dark = {
  canvas: "#0B1220",
  side: "#0F1A30",
  surface: "#111A2E",
  tile: "#16213B",
  hover: "#1B2A45",
  selected: "#223451",
  subtle: "#1C2A43",
  line: "#263550",
  soft: "#203651",
  tint: "#153650",
  fg: "#E6EDF7",
  text: "#99ABCA",
  muted: "#7488A9",
  quiet: "#607595",
  accent: "#38BDF8",
  brand: "#32BDF2",
  ink: "#05192C",
  good: "#34D399",
  goodBg: "#123D40",
  danger: "#FB8086",
  lavender: "#9399FF",
  track: "#253550",
  input: "#0C1425",
};
const light: typeof dark = {
  canvas: "#F4F7FC",
  side: "#F9FBFF",
  surface: "#FFFFFF",
  tile: "#FFFFFF",
  hover: "#EEF4FD",
  selected: "#DDEEFF",
  subtle: "#E2E9F3",
  line: "#D3DEED",
  soft: "#E7EFF9",
  tint: "#E0F2FF",
  fg: "#152944",
  text: "#465D7D",
  muted: "#607695",
  quiet: "#7486A1",
  accent: "#0376AF",
  brand: "#0786C6",
  ink: "#FFFFFF",
  good: "#087D61",
  goodBg: "#DDF7EE",
  danger: "#BC3548",
  lavender: "#6152C7",
  track: "#E3EBF5",
  input: "#F5F8FC",
};
export const colors = () => preferences().theme === "light" ? light : dark;
export const row = { flexDirection: "row", alignItems: "center" } as const;
export const center = { alignItems: "center", justifyContent: "center" } as const;
export const fill = { flex: 1, minWidth: 0, minHeight: 0 } as const;
export const mono = { fontFamily: "monospace" } as const;
export const card = () => ({
  borderRadius: 14,
  borderWidth: 1,
  borderColor: colors().line,
  backgroundColor: colors().surface,
});
export const label = () => ({ fontSize: 12, color: colors().text });
export const heading = () => ({ fontSize: 16, fontWeight: "700", color: colors().fg } as const);
export const input = () => ({
  height: 36,
  paddingHorizontal: 11,
  borderWidth: 1,
  borderRadius: 8,
  borderColor: colors().line,
  backgroundColor: colors().input,
  fontSize: 13,
  color: colors().fg,
  placeholderColor: colors().muted,
  caretColor: colors().accent,
});
export const focus = () => ({ borderColor: colors().accent });
