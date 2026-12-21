# Conch

[English](README.md) · **简体中文**

Conch 是一个用 Rust 写的 SSH 客户端。一个 `r-shell` 二进制就能管理已保存的连接、
执行远程命令、打开交互式 shell、用 SFTP 传文件,以及打印一份系统状态快照。

它还内置一个可选的 MCP 服务器,让 AI 助手(Cursor、Claude 以及其他 MCP 客户端)
通过一条持久的 SSH 会话来操作服务器,而不必每一步都重新起一个 `ssh` 进程。

另外还有一个桌面应用 —— 基于同一套 Rust 核心、用 NSH 0.10 TSX + GPUI Kit Fast 做界面 —— 带标签页终端、
文件浏览器和实时监控。

<p align="center">
  <a href="https://github.com/MageGojo/conch/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/MageGojo/conch?label=download&sort=semver"></a>
  <a href="https://github.com/MageGojo/conch/actions/workflows/release.yml"><img alt="发布构建" src="https://img.shields.io/github/actions/workflow/status/MageGojo/conch/release.yml?label=release%20build"></a>
  <img alt="平台" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-blue">
  <img alt="语言" src="https://img.shields.io/badge/built%20with-Rust-orange?logo=rust">
  <a href="#许可证"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-green"></a>
</p>

## 截图

<p align="center">
  <img src="docs/gui/screenshots/conch-connections.png" alt="Conch 连接主页" width="900"><br>
  <em>连接主页 —— 已保存的主机按分组排列,并内置一张「本机监控」卡片。</em>
</p>

<p align="center">
  <img src="docs/gui/screenshots/conch-command-blocks.png" alt="Conch 命令块终端" width="900"><br>
  <em>命令块终端 —— 每条命令与它的输出各成一块,带退出码、耗时,工作目录在块之间持续保持。</em>
</p>

<p align="center">
  <img src="docs/gui/screenshots/conch-monitor.png" alt="Conch 实时监控" width="900"><br>
  <em>实时监控 —— CPU、内存、磁盘与网络,实时走势图。</em>
</p>

## 目录

- [截图](#截图)
- [功能](#功能)
- [安装](#安装)
- [快速上手](#快速上手)
- [命令](#命令)
- [MCP 服务器](#mcp-服务器)
- [认证](#认证)
- [配置](#配置)
- [安全](#安全)
- [开发](#开发)
- [项目结构](#项目结构)
- [许可证](#许可证)

## 功能

| 命令 | 说明 |
| --- | --- |
| `connections` | 增删改查已保存的主机 |
| `exec` | 在远程主机上执行单条命令 |
| `shell` | 打开交互式 PTY shell |
| `ls` | 列出远程目录 |
| `upload` / `download` | 通过 SFTP、FTP 或显式 FTPS 传文件 |
| `git` | 通过已保存的 SSH 连接访问 Git 仓库 |
| `service` | 查看连接命令，按需检测或部署单个服务端组件 |
| `stats` | 一次性的 CPU / 内存 / 磁盘 / 网络快照 |
| `mcp` | 启动本地 MCP 服务器 |

桌面与命令行共用 SSH / ADB 连接资料。目录优先走 SFTP，资源监控按平台采集。桌面支持连接拓扑、命令块及交互 PTY，支持本机回环端口转发和主动开启的 OpenSSH 远程办公。升级前请阅读[旧数据迁移、恢复及访问授权](docs/SECURITY_SCOPE.md)。

### 连接、仪表盘与文件上传

连接页在图标栏右侧直接显示分组卡片。点击组名可展开或收起本组，也可以「全部收起」或「全部展开」。顶部可搜索连接、主机和分组；清空搜索会恢复之前的折叠状态。点「仪表盘」进入整页画布，拖动本机或任意服务器可保存位置；拖动空白处平移，右下角显示缩略图。点「返回连接列表」恢复卡片。右键分组可新增连接、新建组、重命名或删除组。删除组只将其中的连接移入「未分组」。

「终端」默认打开交互式 Shell。左侧是主机和资源信息，右上是会话标签和终端，右下可切换「文件 / 命令」。拖动分隔条调整高度，点击右侧箭头折叠。交互模式下可用目录树或路径栏切换文件夹；命令块返回的新工作目录会同步到文件区。把文件或文件夹拖入远端文件区，核对目标和数量后确认上传。主导航不再单列「文件」，完整文件管理器仍可从文件区的「…」或连接卡片打开。

文件页支持 SFTP、FTP、显式 FTPS 和本机文件选择。FTP 不加密传输；优先使用 SFTP 或 FTPS。Git 使用已保存的 SSH 认证和系统 Git，填写仓库路径即可查看分支、克隆、快进拉取、查看本机状态或推送已提交的 HEAD。

```sh
r-shell connections add --protocol ftps --name files --host example.invalid --username deploy
r-shell ls -c files --json
r-shell git -c <SSH_ID> refs --remote team/project.git
r-shell git -c <SSH_ID> push --local <ABSOLUTE_REPO> --remote team/project.git --branch main --confirm
```

### 服务端按需安装与连接命令

右键连接选「服务与连接命令」，或在文件、Git 页面打开「服务与命令」。预览和复制命令不联网。「检测服务」使用选中的 SSH 连接，已有可用服务不重复安装。以下命令只预览或检测：

```bash
r-shell service -c YOUR_PROFILE ssh
r-shell service -c YOUR_PROFILE sftp --check
r-shell service -c YOUR_PROFILE git --repo project.git --check
r-shell service -c YOUR_PROFILE ftp --check
```

桌面端和 CLI 均内置 Linux x86_64、ARM64 的 SFTP、FTP、Git 独立服务端。核对主机、架构、大小和摘要后点击「上传并部署」，或执行检测返回的 `--install PLAN_SHA256`。仅通过 SSH 上传所选程序并校验，远端无需软件源、sudo 或额外运行时。已有系统服务可以继续使用，也可以改用内置版。新建裸仓库单独确认。

再次检测后可「一键卸载」，命令行也会显示 `--uninstall PLAN_SHA256` 命令。仅移除匹配的内置程序和记录，不删除仓库或上传文件，不卸载系统服务。

临时 FTP 使用普通 SSH 账号。安装后点击「启动隧道」或运行 `r-shell service -c YOUR_PROFILE ftp --start`，单独设置本次口令。仅共享远端 ~/Conch-FTP 目录。本机 FTP 客户端以被动模式访问 127.0.0.1:2121，用户名 conch。在面板停止或在启动终端按 Ctrl+C 会关闭对应隧道，保留上传文件。详见[运行范围和清理](docs/SECURITY_SCOPE.md)。

## 安装

### 桌面应用

预编译的桌面版在
[releases 页面](https://github.com/MageGojo/conch/releases/latest)。运行时已经打包好,
不用再装别的东西。

| 平台 | 文件 |
| --- | --- |
| Windows x64(安装器) | `Conch-windows-x64-setup.exe` |
| Windows x64(免安装) | `Conch-windows-x64.zip` |
| macOS | `Conch-macos.zip` |

目前还没做代码签名。macOS 首次打开时右键 `Conch.app` → **打开**;Windows 上如果
SmartScreen 拦截,点 **更多信息 → 仍要运行**。

### 命令行版(CLI)

| 平台 | 文件 |
| --- | --- |
| macOS(Apple Silicon) | `r-shell-macos-apple-silicon.dmg` |
| macOS(Intel) | `r-shell-macos-intel.dmg` |
| Windows x64 | `r-shell-windows-x64-installer.exe` |

macOS 上挂载 DMG,把二进制拷到 `PATH` 目录:

```bash
sudo cp /Volumes/Conch/r-shell /usr/local/bin/r-shell
sudo chmod +x /usr/local/bin/r-shell
xattr -dr com.apple.quarantine /usr/local/bin/r-shell   # 清除 Gatekeeper 隔离标记
r-shell --version
```

Windows 上运行安装器(它会把 `r-shell` 加进 `PATH`),然后开一个新终端。

### 源码编译

构建机需要 Rust 和 Cargo([rustup.rs](https://rustup.rs))、Go 1.26+。不需要 OpenSSL 或 libssh ——
Conch 用的是纯 Rust 的 `russh`。

```bash
git clone https://github.com/MageGojo/conch.git
cd conch
cargo build --locked --release -p r-shell
sudo install -m 0755 target/release/r-shell /usr/local/bin/r-shell
```

不想安装,也可以直接用 Cargo 运行:

```bash
cargo run --manifest-path cli/Cargo.toml -- <命令> [选项]
```

## 快速上手

```bash
# 保存一个连接
r-shell connections add --name prod --host 203.0.113.10 --username deploy \
  --auth publickey --key-path ~/.ssh/id_ed25519

# 使用它
r-shell connections list
r-shell exec -c prod -- uptime
r-shell shell -c prod
r-shell upload   -c prod ./app.tar.gz /tmp/app.tar.gz
r-shell download -c prod /tmp/app.tar.gz ./app-copy.tar.gz
```

每个需要连主机的命令都接受一个目标:要么是已保存的连接(`-c <id|名称>`),要么直接
内联给出连接信息。如果需要密码但没提供,会提示你输入(不回显)。

通用目标参数(`exec`、`shell`、`ls`、`upload`、`download`、`stats` 都支持):

| 参数 | 别名 | 说明 | 默认值 |
| --- | --- | --- | --- |
| `--connection <id\|名称>` | `-c` | 使用已保存的连接 | — |
| `--host <主机>` | | 临时主机(IP 或主机名) | — |
| `--user <用户>` | `-u` | 临时 SSH 用户名 | — |
| `--port <端口>` | `-p` | 临时 SSH 端口 | `22` |
| `--password <密码>` | | 临时密码(更推荐用提示输入) | — |
| `--key-path <路径>` | | 私钥路径 | — |
| `--passphrase <口令>` | | 加密密钥的口令 | — |
| `--insecure` | | 跳过主机密钥校验 | `false` |

## 命令

任何时候都可以用 `r-shell --help` 或 `r-shell <命令> --help` 查看完整选项。

### connections

已保存的连接存放在本地 `workspace.sqlite3`(见 [配置](#配置))。

```bash
r-shell connections list [--json]

r-shell connections add \
  --name prod --host 203.0.113.10 --username deploy --port 22 \
  --auth publickey --key-path ~/.ssh/id_ed25519 \
  --folder Work --description "生产环境 Web 服务器"

r-shell connections update <id> --port 2222 --folder Staging
r-shell connections remove <id>
```

必填:`--name`、`--host`、`--username`。`--auth` 取 `password` 或 `publickey`
(默认 `password`);`--port` 默认 `22`;`--folder` 默认 `All Connections`。
`update` 接受一个连接 id,再加上要修改的字段。

### exec

执行单条命令并打印输出。`--` 之后的内容原样发给主机。

```bash
r-shell exec -c prod -- uname -a
r-shell exec -c prod -- "ls -la /var/www && df -h"
r-shell exec --host 203.0.113.10 --user deploy -- systemctl status nginx
```

### shell

raw 模式下的完整交互式 PTY(支持 vim、htop、less 等)。会话卡住时按 `Ctrl-]`
可强制退出本地循环。

```bash
r-shell shell -c prod
```

### ls

```bash
r-shell ls -c prod /var/log
r-shell ls -c prod /var/log --json
r-shell ls -c prod              # 默认 home 目录
```

输出列:类型(`DIR`/`FILE`/`LNK`)、权限、大小、修改时间、名称。

### upload / download

支持 SFTP、FTP 和显式 FTPS，SSH 传输支持 `--resume`。

```bash
r-shell upload   -c prod ./local.tar.gz /tmp/remote.tar.gz
r-shell download -c prod /tmp/remote.log ./local.log
```

### stats

按平台采集并打印快照，可加 `--json`。

```bash
r-shell stats -c prod
```

```text
OS:      Linux 6.1.0
Uptime:  12d 4h 31m
CPU:     7.4%  (8 cores, load 0.42)
Memory:  61.2%  (4.9/7.8 GB)
Disk:    40.0%  (3.8/9.5 GB)
Network: down 1.5 KB/s  up 320 B/s
```

### mcp

## MCP 服务器

桌面底部常驻 MCP 开关，点击旁边的状态文字可进入「MCP 服务」。页头的启停按钮不随服务信息收起。「设置」中的随应用启动选项独立于当前服务开关。打开「操作记录 → 本次调用 → 详情」可查看客户端、目标、工具、耗时、请求参数与结果预览。独立 CLI 或 stdio 进程只有审计摘要。

**ACP 服务由外部 AI 调用 Conch**，不再从 Conch 启动 AI。点底部「ACP」，选择连接并授权，启动后点「复制接入配置」，粘到支持 [ACP v1](https://agentclientprotocol.com/protocol/v1/transports) 的本机客户端自定义 Agent 设置。配置含临时令牌，请勿提交或公开。

外部客户端发送 `/connections`、`/open <连接 ID>`、`/stats <会话 ID>`。发送 `/tools` 查看可用工具。也可用一条 JSON 文本 `{"tool":"ssh_sessions_list","arguments":{}}`。命令行适配器为 `r-shell acp --stdio`，通过环境变量 `CONCH_ACP_TOKEN` 使用本次授权。

用 `r-shell mcp --stdio --allow <连接ID> --minutes 30` 开放限时只读巡检。默认不开放任何主机。通过 ssh_session_open 建立会话后调用 ssh_stats 获取结构化快照。仅在需要时指定读目录、写入、管理或执行权限。写入与命令必须本地逐次批准。

HTTP 模式通过安全环境提供 CONCH_MCP_TOKEN，客户端使用 Bearer 认证；桌面启动时生成本次专用令牌。兼容旧版及新版协议，--stateless 仅接受新版。详见[权限与撤销](docs/SECURITY_SCOPE.md)。

## 认证

- **密码** —— `--auth password` 配 `--password`,或省略它,在连接时提示输入。
- **公钥** —— `--auth publickey` 配 `--key-path`(加密密钥再加 `--passphrase`)。
  `~/` 开头的路径会被展开。

主机密钥按 `~/.ssh/known_hosts` 校验,采用首次信任(TOFU):首次连接记录密钥,后续连接
必须一致。不一致会中止连接(可能是中间人攻击),需要先删掉 `known_hosts` 里对应那行。
`--insecure` 会完全跳过这项检查 —— 只建议用于临时或本地测试主机。

## 配置

旧版 JSON 仍可直接读取；首次写入或主动迁移时加密备份原文件，密码与私钥口令进入系统凭据库。元数据存放位置：

| 系统 | 路径 |
| --- | --- |
| macOS | `~/Library/Application Support/r-shell/workspace.sqlite3` |
| Linux | `~/.local/share/r-shell/workspace.sqlite3` |
| Windows | `%LOCALAPPDATA%\r-shell\workspace.sqlite3` |

在 Unix 上,这个文件及其目录以仅属主权限创建(`0600` / `0700`)。

## 安全

- 主机密钥按 `known_hosts` 校验(首次信任);密钥变更会中止连接,除非传 `--insecure`。
- 密码、私钥、口令绝不被打印,也不会由 MCP 调用返回 —— 列表响应只暴露
  `has_password` / `has_private_key_path`。
- 密码提示不回显。
- `workspace.sqlite3` 在 Unix 上仅属主可读写。
- MCP 服务器只绑定 localhost,拒绝非回环的 `Host`/`Origin`(防 DNS 重绑定与跨域访问)。

## 开发

运行 `cargo run --locked -p conch-desktop` 启动原生桌面版，Cargo 会编译并嵌入 TSX。
[独立构建与恢复](docs/BUILD.md) 介绍如何在本目录缓存依赖、离线编译和验证两个程序。
MCP 的 stdio 和 Streamable HTTP 入口支持 2026-07-28 无状态请求及旧版初始化握手。

根目录的 `package.json` 是对 Cargo 的薄封装:

```bash
pnpm dev      # cargo run -- --help
pnpm check    # cargo check
pnpm test     # cargo test
pnpm build    # cargo build
pnpm fmt      # cargo fmt
```

也可以直接用 Cargo,加上 `--manifest-path cli/Cargo.toml`。版本号通过
`pnpm version:patch|minor|major` 升级,会同步更新 `package.json`、三个包的清单、
`Cargo.lock` 和 `CHANGELOG.md`。

## 项目结构

```text
conch/
├── cli/         # r-shell:CLI + MCP 服务器(Rust)
├── core/        # 共享的 SSH / MCP 核心库
├── desktop/     # 桌面应用(NSH 0.10 TSX + GPUI Kit Fast 界面 + Rust 核心)
├── packaging/   # macOS .dmg 与 Windows 安装器脚本
├── scripts/     # 构建、打包和版本管理
└── .github/     # CI:测试与发布构建
```

## 许可证

MIT,见 [LICENSE](LICENSE)。由 [极数本源 ApiZero](https://apizero.cn/) 团队维护,
欢迎在 [GitHub](https://github.com/MageGojo/conch) 提 issue 和 PR。
