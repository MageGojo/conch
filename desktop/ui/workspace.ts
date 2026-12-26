import { computed, host, setColorScheme, signal } from "nsh";

import { connectionHelp } from "./connectionHelp";
import { localPlatform, type Usage } from "./commandGuide";
export const pages = ["连接", "终端", "监控", "MCP", "设置"] as const;
// Files stays available as a detail view, not a second navigation destination.
export type Page = typeof pages[number] | "文件";
export type Machine = {
  connection_id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  protocol: string;
  folder: string;
  auth_method: string;
  tags: string[];
  description: string;
  connected: boolean;
  has_password?: boolean;
};
type McpMode = "compatible" | "stateless";
type Preferences = {
  mcpMode: McpMode;
  theme: "light" | "dark";
  seconds: number;
  font: number;
  autoMcp: boolean;
};
export type Block = {
  id: number;
  cmd: string;
  code: number;
  body: string;
  ms: number;
  info: string;
  warning: string;
  correction?: string;
};
type Grant = {client:string; targets:string[]; root:string|null; exec:boolean; write:boolean; manage:boolean; minutes:number};
const emptyGrant=(inbound=false):Grant=>({
  client:inbound?"external":"local",targets:[],root:null,exec:false,write:false,manage:false,minutes:0,
});
export const grant=signal<Grant>(emptyGrant());
type Service = {
  revision?: number; waiting?:number;
  saved?:boolean; autoStart?:boolean; launchAtLogin?:boolean; warning?:string;
  grant?: Grant;
  pending?: {request:string;client:string;tool:string;summary:unknown}[];
  mode?: McpMode;
  protocol?: string;
  running: boolean;
  url: string;
  tools: [string, string][];
  uptime?: number;
};
type Metrics = {
  cpu: number | null;
  memory: number;
  disk: number;
  cores: number;
  os: string;
  uptime: string;
  rx: string | null;
  tx: string | null;
  ram: string;
  space: string;
  swap?: number; swapSize?: string; load?: number;
  rxRate?: number; txRate?: number;
  volumes: { name: string; used: number; space?: string }[];
};
export type FileItem = { name: string; dir: boolean; mode: string; size: number; modified?: number; owner?: string; link?:boolean };
export type Draft = {
  id: string;
  name: string;
  host: string;
  port: string;
  protocol: string;
  username: string;
  folder: string;
  auth: string;
  tags: string;
  description: string;
  password: string;
  key: string;
  passphrase: string;
  address: string;
  code: string;
};

export const call = <T>(op: string, args: object = {}) => host.call(op, args) as Promise<T>;
export const version = String(host.params.version || "");
export const page = signal<Page>("连接");
// The graph is an opt-in panel on the connection screen, never a navigation destination.
export const topologyOpen = signal(false);
export const workbench = () => page() === "终端";
export const dock = signal<"files"|"commands">("files");
export const folded = signal(false);
export const processes = signal<{name:string;cpu:number;memory:number}[]>([]);
export const traffic = signal<{rx:number;tx:number;delay:number}[]>([]);
export const listError = signal("");
export const listingBusy = signal(false);
export const gitTarget = signal("");
export function fileOnly(id:string) {return ["FTP","FTPS"].includes(machine(id)?.protocol || "");}
export function serviceType(m:Machine) {
  if(m.protocol!=="SSH")return m.protocol;
  if(m.tags.includes("open:git"))return "Git";
  if(m.tags.includes("open:sftp"))return "SFTP";
  return "SSH";
}
export function openGit(id:string) {
  if(machine(id)?.protocol !== "SSH")return;
  visit("文件",id,true);
}
export function primary(id:string) {
  const profile=machine(id);
  if(!profile)return;
  const entry=serviceType(profile);
  if(entry==="Git")openGit(id);
  else if(entry==="SFTP" || fileOnly(id))visit("文件",id);
  else connect(id);
}
export const sidebarHidden = signal(false);
export const picker = signal<Page | null>(null);
export const selected = signal("");
export const machines = signal<Machine[]>([]);
export const query = signal("");
// Home cards and the compact navigation tree are separate presentations.
export const treeQuery = signal("");
export const foldedCards = signal<string[]>([]);
export const namedGroups = signal<string[]>([]);
export const ungrouped = "All Connections";
export const groupTitle = (s:string) => s===ungrouped ? "未分组" : s;
export const collapsed = signal<string[]>([]);
export const error = signal("");
export const notice = signal("");
export const problem = signal<{ id: string; raw: string; destination: Page } | null>(null);
export const connecting = signal("");
type Approval = { id: string; token: number; input: string; cwd?: string; execute: () => void };
export const approval = signal<Approval | null>(null);

export function cancelApproval() {
  const pending = approval();
  approval.set(null);
  if (pending) call("cancelApproval", { token: pending.token }).catch(() => {});
}

export function approve() {
  const pending = approval();
  if (!pending || selected() !== pending.id) {
    cancelApproval();
    return;
  }
  approval.set(null);
  pending.execute();
}

export function dismiss() {
  error.set("");
  notice.set("");
  problem.set(null);
  connecting.set("");
}

export const editor = signal<Draft | null>(null);
export const confirm = signal("");
export const tabs = signal([""]);
export const service = signal<Service>({ running: false, url: "", tools: [] });
export const stats = signal<Metrics | null>(null);
export const trend = signal<number[]>([]);
export const monitorError = signal("");
export const dir = signal("");
// A typed but unopened path must never redirect an action on the visible rows.
export const listedDir = signal("");
export function listedPath(filename: string) {
  return listedDir().replace(/\/+$/, "") + "/" + filename;
}
export const files = signal<FileItem[]>([]);
export const remote = signal("");
export const local = signal("");
export const content = signal<string | null>(null);
export const destination = signal("");
export const transfers = signal(0);
export const resumeTransfers=signal(false);
export const preferences = signal<Preferences>({
  theme: "dark",
  seconds: 3,
  font: 14,
  autoMcp: false,
  mcpMode: "compatible",
  ...(host.params.preferences as Preferences || {}),
});
const byId = computed(() => new Map(machines().map((c) => [c.connection_id, c])));
export const machine = (id: string) => byId().get(id);
export const name = (id: string) => id ? machine(id)?.name || "未连接" : "本机";
export const message = (e: unknown) => e instanceof Error ? e.message : String(e);

export function platform(c: Machine) {
  if(serviceType(c)!=="SSH")return serviceType(c);
  if (c.protocol.toUpperCase() === "ADB") return "ADB";
  const has = (tag: string) => c.tags.some((t) => [tag, "platform:" + tag].includes(t.toLowerCase()));
  if (has("ios") || /iphone|ipad/i.test(c.name)) return "iOS";
  if (has("android")) return "Android";
  return "SSH";
}

export function address(c: Machine) {
  const user = c.username && c.protocol !== "ADB" ? c.username + "@" : "";
  return user + c.host + ":" + c.port;
}

export function matches(c: Machine, search: string) {
  return !search || [c.name, c.folder, groupTitle(c.folder), address(c), ...c.tags].some(v => v.toLowerCase().includes(search));
}

function grouped(value: string) {
  const search = value.trim().toLowerCase();
  const result = new Map<string, Machine[]>();
  for(const group of namedGroups()) if(!search || groupTitle(group).toLowerCase().includes(search)) result.set(group,[]);
  for (const c of machines()) {
    if (!matches(c, search)) {
      continue;
    }
    if (!result.has(c.folder)) result.set(c.folder, []);
    result.get(c.folder)!.push(c);
  }
  return [...result.entries()];
}
export const groups = computed(() => grouped(query()));
export const treeGroups = computed(() => grouped(treeQuery()));

export function resetFilters(reveal = "") {
  query.set("");
  treeQuery.set("");
  collapsed.set([]);
  if (reveal && foldedCards().includes(reveal)) {
    foldedCards.set(foldedCards().filter(title => title !== reveal));
  }
}

export function showConnections() {
  query.set("");
  visit("连接");
}

export function chooseConnection() {
  if (approval() || editor()) return;
  dismiss();
  picker.set(page());
}

export function pick(id: string, terminal = false) {
  const origin = picker();
  const c = machine(id);
  if (!origin || origin !== page() || !c) return;
  picker.set(null);
  resetFilters(c.folder);
  if(terminal){primary(id);return;}
  if(fileOnly(id) && (origin==="终端"||origin==="监控")){visit("文件",id);return;}
  if (origin === "终端") {
    if (c.connected) visit("终端", id);
    else connect(id);
  } else if (origin==="文件" && gitTarget() && c.protocol==="SSH"){
    openGit(id);
  } else if (origin === "连接" || origin === "MCP") {
    // Merely choosing a host never executes a command or grants MCP access.
    dismiss();
    select(id);
  } else {
    visit(origin, id);
  }
}

export function toggleGroup(group: string, state = collapsed) {
  const previous = state();
  state.set(previous.includes(group) ? previous.filter(g => g !== group) : [...previous, group]);
}

const busy = new Set<string>();
export async function action(key: string, work: () => Promise<void>) {
  if (busy.has(key)) return;
  busy.add(key);
  if (!connecting()) dismiss();
  try {
    await work();
  } catch (e) {
    error.set(connectionHelp(message(e)));
  } finally {
    busy.delete(key);
  }
}

// Apply the palette immediately. Serialize writes so rapid switches cannot restore an older theme.
let saving = Promise.resolve();
export function change(fields: Partial<Preferences>) {
  const next = { ...preferences(), ...fields };
  preferences.set(next);
  if (fields.theme) setColorScheme(fields.theme);
  saving = saving.then(async () => {
    await call("settings", { ...next, save: true });
  }).catch((e) => error.set("偏好设置未保存：" + message(e)));
}

function terminalState() {
  return {
    pty: signal(0),
    ptyDraft: signal(""),
    blocksMode: signal(false),
    openError: signal(""),
    generation: 0,
    switching: signal(false),
    cwd: signal(""),
    directory: "",
    draft: signal(""),
    blocks: signal<Block[]>([]),
    running: signal(false),
    history: signal<Usage[]>([]),
    historyRevision: 0,
    recall: -1,
    stash: "",
    detected: signal(""),
    cursor: signal(-1),
    menu: signal<"auto" | "history" | "closed">("closed"),
  };
}
const sessions = new Map<string, ReturnType<typeof terminalState>>();
export function tab(id: string) {
  if (!sessions.has(id)) sessions.set(id, terminalState());
  return sessions.get(id)!;
}

export function environment(id: string) {
  if (!id) return localPlatform;
  const detected = tab(id).detected();
  if (detected) return detected;
  const c = machine(id);
  if (!c) return "unknown";
  const tag = platform(c);
  if (tag === "iOS") return "ios";
  if (tag === "ADB" || tag === "Android") return "android";
  const keys = c.tags.join(" ").toLowerCase();
  if (/windows|powershell/.test(keys) || /^win([ -]|$)/i.test(c.name)) return "windows";
  if (/linux|ubuntu|debian/.test(keys)) return "linux";
  if (/darwin|macos/.test(keys)) return "macos";
  return "unknown";
}

// The PTY belongs to the tab, not to a render. Switching views must never
// start another shell, and closing a tab invalidates any pending open.
export async function openPty(id:string) {
  const state=tab(id);
  if(state.switching()||state.pty())return;
  const generation=++state.generation;
  state.openError.set("");
  state.switching.set(true);
  try {
    const token=await call<number>("pty",{id,action:"open",cols:100,rows:24});
    if(state!==sessions.get(id)||generation!==state.generation) {
      await call("pty",{id,action:"close",token}).catch(()=>{});
      return;
    }
    state.ptyDraft.set("");
    state.pty.set(token);
  } catch(e){
    if(generation===state.generation)state.openError.set(message(e));
  } finally {
    if(generation===state.generation)state.switching.set(false);
  }
}
export function toggleMode(id:string){
  const state=tab(id);
  if(approval()||picker()||state.running())return;
  state.blocksMode.set(!state.blocksMode());
  if(!state.blocksMode())openPty(id);
}
export function prepareTerminal(id: string) {
  const t = tab(id);
  if(!t.blocksMode())openPty(id);
  const rev = ++t.historyRevision;
  call<Usage[]>("commandHistory", { id }).then((items) => {
    if (t.historyRevision === rev) t.history.set(items);
  }).catch(() => {
    if (selected() === id) error.set("读取常用命令失败，仍可正常执行命令。");
  });
  if (id) {
    call<string | null>("terminalPlatform", { id }).then((kind) => {
      if (kind) t.detected.set(kind);
    }).catch(() => {/* The explicit connect and execution paths report failures. */});
  }
}

let selection = 0;
function clearSample() {
  stats.set(null);
  trend.set([]);
  processes.set([]);
  traffic.set([]);
  monitorError.set("");
}
export function select(id: string) {
  if (selected() === id) return;
  selection++;
  cancelApproval();
  dismiss();
  selected.set(id);
  clearSample();
  listingBusy.set(false);
  listError.set("");
  dir.set(id ? tab(id).directory : "");
  listedDir.set("");
  files.set([]);
  remote.set("");
  content.set(null);
  confirm.set("");
  local.set("");
  destination.set("");
  error.set("");
  notice.set("");
}

let requested = 0, applied = 0;
export async function refresh() {
  const revision = ++requested;
  const catalog = await call<{hosts: Machine[]; folders: string[]} | Machine[]>("connections");
  const rows = Array.isArray(catalog) ? catalog : catalog.hosts;
  const names = Array.isArray(catalog) ? [...new Set(rows.map(c => c.folder))] : catalog.folders;
  if (revision < applied) return;
  applied = revision;
  if (JSON.stringify(namedGroups()) !== JSON.stringify(names)) {
    namedGroups.set(names);
    const present = new Set(names);
    for (const state of [foldedCards, collapsed]) {
      if (state().some(name => !present.has(name))) state.set(state().filter(name => present.has(name)));
    }
  }
  if (JSON.stringify(rows) === JSON.stringify(machines())) return;
  const exists = new Set(rows.map(c => c.connection_id));
  const removedTarget = !!selected() && !exists.has(selected());
  machines.set(rows);

  for (const id of tabs()) if (id && !exists.has(id)) closeTab(id, false);
  // Closing a remote tab clears selected(). Never silently turn a removed remote into a local shell.
  if (removedTarget && !editor()) visit("连接", "");
}

export function closeTab(id: string, switchTab = true) {
  if (!id) return;
  tabs.set(tabs().filter((x) => x !== id));
  const pty=sessions.get(id)?.pty();
  if(pty)call("pty",{action:"close",id,token:pty}).catch(()=>{});
  sessions.delete(id);
  if (id === selected()) {
    const fallback = tabs()[tabs().length - 1] || "";
    if (switchTab && page() === "终端" && !editor()) visit("终端", fallback);
    else select("");
  }
}

export function visit(next: Page, id = selected(), git = false) {
  if(fileOnly(id) && (next==="终端" || next==="监控"))id="";
  gitTarget.set(git?id:"");
  if (page() !== next) {selection++; listingBusy.set(false);}
  topologyOpen.set(false);
  picker.set(null);
  cancelApproval();
  dismiss();
  select(id);
  editor.set(null);
  confirm.set("");
  page.set(next);
  error.set("");
  notice.set("");
  if (next === "终端") {
    if (!tabs().includes(id)) tabs.set([...tabs(), id]);
    prepareTerminal(id);
  }
  if ((next === "文件" && id && !git) || workbench()) browse(tab(id).directory || tab(id).cwd() || ".");
  if (next === "MCP") {manage(""); if(agentTab()==="ACP")manageAcp("");}
  if (next === "终端" || next === "监控") sample(true);
}

export async function connect(id: string, force = false, destination: Page = "终端") {
  const key = "open:" + id;
  if (!id || !machine(id) || busy.has(key)) return;
  if (fileOnly(id)) destination = "文件";
  if (page() === "连接") select(id);
  if (force) {
    const state=tab(id);
    state.generation++;
    state.switching.set(false);
    state.pty.set(0);
  }
  const token = ++selection;
  busy.add(key);
  dismiss();
  connecting.set(id);
  notice.set((force ? "正在重新连接 " : "正在连接 ") + name(id) + "…");
  try {
    await call(force ? "reconnect" : "connect", { id });
    await refresh();
    if (token === selection && connecting() === id && machine(id)) {
      tab(id).detected.set("");
      visit(destination, id);
    }
  } catch (e) {
    if (token !== selection || connecting() !== id) return;
    const raw = message(e), c = machine(id);
    problem.set({ id, raw, destination });
    error.set(name(id) + " · " + connectionHelp(raw, c ? platform(c) : "SSH", c?.host, c?.port));
  } finally {
    busy.delete(key);
    if (connecting() === id) {
      connecting.set("");
      notice.set("");
    }
  }
}

export function disconnect(id: string) {
  action("end:" + id, async () => {
    const leave = selected() === id;
    await call("disconnect", { id });
    if (leave && selected() === id && page() !== "连接") visit("连接", "");
    closeTab(id, false);
    await refresh();
  });
}

export function removeConnection(id: string) {
  action("remove", async () => {
    await call("remove", { id });
    // A shortcut may target a different row. Don't close an unrelated editor or tab.
    const editing = editor()?.id === id;
    const inUse = selected() === id;
    closeTab(id, false);
    if (editing) editor.set(null);
    if (inUse && !editor()) visit("连接", "");
    await refresh();
  });
}

export function edit(c?: Machine, group?: string) {
  picker.set(null);
  cancelApproval();
  dismiss();
  editor.set({
    id: c?.connection_id || "",
    name: c?.name || "",
    host: c?.host || "",
    port: String(c?.port || 22),
    protocol: c ? serviceType(c) : "SSH",
    username: c?.username || "",
    folder: c?.folder || group || "",
    auth: c?.auth_method || "password",
    tags: c?.tags.filter(t=>!["open:sftp","open:git"].includes(t)).join(", ") || "",
    description: c?.description || "",
    password: "",
    key: "",
    passphrase: "",
    address: "",
    code: "",
  });
  confirm.set("");
  error.set("");
  notice.set("");
}

const sampling = new Set<number>();
export async function sample(foreground=false) {
  if (sampling.has(selection) || editor() || !["监控", "终端"].includes(page())) return;
  const id = selected(), epoch = selection;
  sampling.add(epoch);
  try {
    const start=Date.now();
    const snapshot = await call<Metrics>("stats", { id, foreground:foreground===true });
    if (epoch !== selection) return;
    stats.set(snapshot);
    if(workbench()){
      const delay=Math.max(0,Date.now()-start);
      traffic.set([...traffic().slice(-49),{rx:snapshot.rxRate||0,tx:snapshot.txRate||0,delay}]);
      const list=await call<ReturnType<typeof processes>>("processes",{id}).catch(()=>[]);
      if(epoch!==selection)return;
      processes.set(list);
    }
    monitorError.set("");
    if (snapshot.cpu != null) trend.set([...trend().slice(-49), snapshot.cpu]);
  } catch (e) {
    if (epoch === selection) {
      monitorError.set(connectionHelp(message(e), machine(id) ? platform(machine(id)!) : "SSH"));
    }
  } finally {
    sampling.delete(epoch);
  }
}

let listing = 0;
export function browse(path: string) {
  const id = selected(), n = ++listing, epoch = selection;
  if (!id && !workbench()) return;
  listError.set("");listingBusy.set(true);
  action("list:" + n, async () => {
    let data: { root: string; files: FileItem[] };
    try {
      data = await call<typeof data>("list", { id, path });
    } catch (e) {
      if(n===listing&&epoch===selection){
        listError.set(message(e));
        if(!workbench())throw e;
      }
      return;
    } finally { if(n===listing)listingBusy.set(false); }
    if (n !== listing || epoch !== selection) return;
    tab(id).directory=data.root;
    if (id && !machine(id)?.connected) refresh().catch(() => {});
    listedDir.set(data.root);
    dir.set(data.root);
    files.set(data.files);
    remote.set("");
    content.set(null);
    confirm.set("");
    destination.set("");
  });
}

export function fileOp(op: string, ticket?: number, rowPath?: string) {
  if (approval() || picker()) return;
  const id = selected(), path = rowPath ?? remote(), epoch = selection, list = listing;
  const unchanged = () =>
    epoch === selection && (page() === "文件" || workbench()) && list === listing &&
    id === selected() && (rowPath !== undefined || path === remote());
  if (!path || !id) {
    error.set("请先选择远端文件");
    return;
  }
  if ((op === "upload" || op === "download") && !local()) {
    error.set("请填写本机文件路径");
    return;
  }
  if (op === "rename" && !destination()) {
    error.set("请填写目标路径");
    return;
  }
  const key = JSON.stringify([op, id, path, local(), destination(),resumeTransfers(),content()]);
  if (op !== "read" && op !== "delete" && confirm() !== key) {
    confirm.set(key);
    return;
  }
  confirm.set("");
  action("file:" + id, async () => {
    transfers.set(transfers() + 1);
    try {
      if (op === "delete") {
        const result = await call<{ confirmation: number } | null>(
          "delete",
          { id, path, ...(rowPath ? {directory:true} : {}), ...(ticket===undefined?{}:{approval:ticket}) },
        );
        if (!unchanged()) {
          if (result?.confirmation) await call("cancelApproval", { token: result.confirmation });
          return;
        }
        if (result?.confirmation) {
          const token = result.confirmation;
          approval.set({
            id,
            token,
            input: path,
            execute: () => {
              if (unchanged()) fileOp("delete", token, rowPath);
              else error.set("设备或目标已改变，未执行删除。");
            },
          });
        } else {
          browse(listedDir());
          notice.set("已删除所选项目");
        }
        return;
      }
      const result = await call<string>(op, {
        id,
        path,
        local: local(),
        resume: resumeTransfers() && machine(id)?.protocol==="SSH",
        content: content(),
        to: destination(),
      });
      if (epoch !== selection || remote() !== path) return;
      if (op === "read") {
        content.set(result);
        return;
      }
      browse(dir());
      notice.set("文件操作成功");
    } finally {
      transfers.set(transfers() - 1);
    }
  });
}

export const agentTab = signal<"MCP" | "ACP">("MCP");
export function showAgent(tab:"MCP"|"ACP"){
  agentTab.set(tab);
  if(page()!=="MCP" || editor())visit("MCP");
  else if(tab==="MCP")manage("");
  else manageAcp("");
}
export const mcpBusy=signal(false);
type ServiceAction = "" | "restore" | "start" | "stop" | "revoke" | "auto" | "launchAtLogin" | "approve" | "deny";
export const acp=signal<Service>({running:false,url:"stdio",tools:[]});
export const acpGrant=signal<Grant>(emptyGrant(true));
export const acpBusy=signal(false);
export const acpWaiting=signal(0);

function updateMcp(next:Service){
  service.set(next);
}
function control(inbound:boolean,op:ServiceAction,request:string){
  const kind=inbound?"acp":"mcp", pending=inbound?acpBusy:mcpBusy;
  const state=inbound?acp:service, draft=inbound?acpGrant:grant;
  return action(kind,async()=>{
    if(op)pending.set(true);
    try {
      const enabled = op === "launchAtLogin" ? !state().launchAtLogin : !state().autoStart;
      const next=await call<Service>(kind,{
        action:op, request, enabled,
        ...(!inbound?{mode:preferences().mcpMode}:{}),
        ...(op==="start"&&!state().saved?{grant:inbound?draft():{client:draft().client.trim().replace(/\s+/g,"-")||"local",minutes:draft().minutes}}:{}),
      });
      if(inbound){
        acp.set(next);acpWaiting.set(next.pending?.length||0);
        if(op==="launchAtLogin")service.set({...service(),launchAtLogin:next.launchAtLogin});
      } else {
        updateMcp(next);
        if(next.launchAtLogin!==undefined)acp.set({...acp(),launchAtLogin:next.launchAtLogin});
      }
      if(op==="revoke"&&!next.saved)draft.set(emptyGrant(inbound));
      if(next.warning)error.set(kind.toUpperCase()+" · "+next.warning);
      else if(op==="revoke")notice.set(kind.toUpperCase()+" 授权已撤销，旧配置已失效");
      else if(op==="launchAtLogin")notice.set(next.launchAtLogin?"已开启开机自启动，永久令牌随系统启动自动生效":"已关闭开机自启动");
      else if(op==="stop"&&next.saved)notice.set("服务已暂停，永久令牌与开机自启保留。");
    }finally{if(op)pending.set(false);}
  });
}
export const manage=(op:ServiceAction,request="")=>control(false,op,request);
export const manageAcp=(op:ServiceAction,request="")=>control(true,op,request);
export function toggleMcp(){
  if(!mcpBusy())manage(service().running?"stop":"start");
}
let readingAcp=false;
async function pollAcp(){
  if(readingAcp||acpBusy()||!acp().running)return;
  readingAcp=true;
  const old=acp(),visible=page()==="MCP"&&agentTab()==="ACP"&&!editor();
  try{
    const next=await call<Service>("acp",{action:visible?"":"pulse"});
    if(old!==acp()||acpBusy())return;
    acpWaiting.set(next.waiting||next.pending?.length||0);
    if(!next.running)acp.set({...old,running:false,pending:[],grant:undefined});
    else if(visible&&(old.revision!==next.revision||JSON.stringify(old.pending)!==JSON.stringify(next.pending)))acp.set(next);
  }catch{/* a status refresh must never replay a call */}
  finally{readingAcp=false;}
}
let reading=false;
async function pollMcp(){
  if(reading||busy.has("mcp")||!service().running)return;
  reading=true;
  const old=service(), visible=page()==="MCP"&&!editor();
  try{
    const next=await call<Service>("mcp",{action:visible?"":"pulse"});
    if(old!==service()||busy.has("mcp"))return;
    if(!next.running){updateMcp(visible?next:{...old,running:false,pending:[],grant:undefined});return;}
    if(visible && next.revision!==old.revision)updateMcp(next);
  }catch{/* The next status refresh will retry. */}
  finally{reading=false;}
}
export function start() {
  setColorScheme(preferences().theme);
  // Restore only explicitly saved grants, never create a replacement token at startup.
  manage("restore");
  manageAcp("restore");
  setInterval(pollMcp,1000);
  setInterval(pollAcp,1000);
  const load = () => refresh().catch((e) => error.set(message(e)));
  load();
  setInterval(load, 5000);
  async function poll() {
    await sample();
    setTimeout(poll, preferences().seconds * 1000);
  }
  poll();
}
