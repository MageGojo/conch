import { host } from "nsh";

export type Usage = { command: string; uses: number };
type Hint = [string, string, string, string];
type Metadata = { guide: Hint[]; local: string };
const meta = host.params.terminal as Metadata;
export const localPlatform = meta.local;
export const guide = meta.guide;
export const mismatchText = "这个命令不是本终端的命令";

const platforms: Record<string, string> = {
  macos: "macOS",
  ios: "iOS",
  android: "Android",
  linux: "Linux",
  windows: "PowerShell",
  posix: "Unix",
  unix: "Unix",
  "desktop-unix": "macOS / Linux",
  unknown: "远端",
};
export const platformName = (kind: string) => platforms[kind] || "远端";

const catalog = new Map(guide.map((entry) => [entry[0].toLowerCase(), entry]));
function supported(scope: string, kind: string) {
  if (scope === "all" || kind === "unknown") return true;
  if (scope === "unix") return kind !== "windows";
  if (kind === "posix") return scope !== "windows";
  if (scope === "desktop-unix") return kind === "macos" || kind === "linux";
  return scope === kind;
}

export function explain(command: string, kind: string) {
  const text = command.trim().replace(/\s+/g, " ").toLowerCase();
  const head = text.split(" ")[0];
  const entry = catalog.get(text) || catalog.get(text.split(" ").slice(0, 2).join(" ")) ||
    catalog.get(head);
  if (!entry) return { info: "", warning: "" };
  const mismatch = !supported(entry[2], kind);
  const info = head === "ll"
    ? (kind === "windows"
      ? "查看详细列表和隐藏文件 · Get-ChildItem -Force"
      : "查看详细列表和隐藏文件 · 相当于 ls -la")
    : text.startsWith("cd ") && !catalog.has(text)
    ? "切换到指定文件夹"
    : head === "ls" && text.includes(" -") && !catalog.has(text)
    ? [
      "列出文件和文件夹",
      / -[a-z]*a/.test(text) ? "包括隐藏文件" : "",
      / -[a-z]*l/.test(text) ? "显示详情" : "",
    ].filter(Boolean).join("，")
    : entry[1];
  return {
    info,
    warning: mismatch ? mismatchText + " · 通常用于 " + platformName(entry[2]) + "，仍可执行。" : "",
  };
}

// Work on local data only. Neither typing nor accepting a completion executes anything.
export function suggestions(raw: string, kind: string, history: Usage[], onlyHistory = false) {
  const query = raw.trim().toLowerCase();
  const result: { command: string; info: string; uses: number }[] = [];
  const seen = new Set<string>();
  function add(command: string, info: string, uses: number) {
    if (!command || seen.has(command)) return;
    seen.add(command);
    result.push({ command, info, uses });
  }
  for (const item of [...history].sort((a, b) => b.uses - a.uses)) {
    const d = explain(item.command, kind);
    if (!d.warning && (item.command.toLowerCase().startsWith(query) || d.info.includes(query))) {
      add(item.command, d.info || "这台设备上用过的命令", item.uses);
    }
  }
  if (!onlyHistory) {
    for (const [key, info, scope, example] of guide) {
      if (!example || !supported(scope, kind)) continue;
      if (
        key.toLowerCase().startsWith(query) || example.toLowerCase().startsWith(query) ||
        info.includes(query)
      ) {
        add(example, explain(example, kind).info || info, 0);
      }
    }
  }
  return result;
}

export function compactPath(path: string, limit: number) {
  if (!path) return "~";
  const clean = path.replace(/[\r\n\t]/g, " ");
  if (Array.from(clean).length <= limit) return clean;
  const sep = clean.includes("/") ? "/" : "\\";
  const parts = clean.split(sep).filter(Boolean);
  let tail = parts.pop() || "";
  while (parts.length && Array.from(tail + parts[parts.length - 1]).length + 3 <= limit) {
    tail = parts.pop() + sep + tail;
  }
  if (Array.from(tail).length + 2 > limit) tail = Array.from(tail).slice(2 - limit).join("");
  return "…" + sep + tail;
}

export function failureHelp(code: number, output: string, missing: boolean, correction?: string) {
  if (code === 0 && !missing) return "";
  if (missing || code === 127) {
    return mismatchText + "。" +
      (correction ? "是不是想输入 " + correction + "？" : "可能未安装，或者命令名拼错了。");
  }
  if (code === 126 || /permission denied|access is denied/i.test(output)) {
    return "没有执行或访问权限，请检查当前用户和文件权限。";
  }
  if (/no such file|cannot find path|not a directory/i.test(output)) {
    return "找不到这个路径。用 pwd 查看当前位置，再用 ls 核对文件名。";
  }
  if (code === 2) return "参数或语法可能不正确，请检查选项和引号。";
  if (code === -1) return "没有收到完整的执行结果，请先确认设备上的实际状态，不要直接重复执行。";
  return "";
}
