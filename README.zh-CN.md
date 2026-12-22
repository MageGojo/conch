# Conch

[English](README.md) · **简体中文** · [下载](https://github.com/MageGojo/conch/releases) · [桌面操作指南](desktop/README.md) · [构建说明](docs/BUILD.md) · [MIT 许可证](LICENSE)

[![测试状态](https://github.com/MageGojo/conch/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/MageGojo/conch/actions/workflows/test.yml)

Conch 是适用于 macOS、Windows 和 Linux 的原生 SSH 客户端。在同一个窗口里可以操作终端、查看主机负载、浏览远端目录和上传文件。桌面应用和命令行工具 `r-shell` 共用 Rust 核心与本机连接资料。

![Conch 终端工作区：左侧是主机监控，右侧是交互终端、独立命令输入框和远端文件目录](docs/gui/screenshots/terminal-workspace.png)

图中已连接一台隔离的演示服务器。底部输入框里的 `du -sh src` 仍是草稿，没有发给服务器。**全新安装时连接列表为空，MCP 和 ACP 均未启动。** 截图里的主机和文件仅用于演示。

## 下载与启动

**桌面版：** 在 [Releases](https://github.com/MageGojo/conch/releases) 选择适合系统的文件。macOS 解压桌面版 ZIP，将 Conch 移到“应用程序”；Windows 可使用安装器，或完整解压便携版 ZIP 后启动。各版本提供的安装包不同。本页介绍 `main` 分支，如果下载的版本与截图不同，请从源码运行。

**源码版：** 安装 Rust stable、Go 1.26 或更高版本，以及[对应系统的编译工具](docs/BUILD.md)。Go 用于编译内置服务端，即使只编译 CLI 也需要。桌面界面随程序一起编译，不需要浏览器或 Node.js 运行时。

```sh
git clone https://github.com/MageGojo/conch.git
cd conch
cargo run --locked -p conch-desktop
```

只需要命令行时，执行 `cargo build --locked --release -p r-shell`，再运行 `./target/release/r-shell --help`。Windows 的输出文件是 `target\release\r-shell.exe`。下文假设 `r-shell` 已加入 PATH。

## 第一次连接

1. 在「连接」页点击「添加连接」，选择 SSH，填写主机和用户名，选择密码、私钥或 SSH Agent。首次连接请向管理员核对主机指纹。
2. 点击「连接」打开会话。**点击上方终端**可直接输入按键，适合密码提示、Shell 补全和全屏程序。
3. **点击下方输入框**可先在本地编辑命令。按回车才整行发送一次，按 Esc 返回终端但不发送草稿。不同会话分别保留草稿。
4. 在下方「文件」面板选中远端目录，拖入文件或文件夹，核对目标和数量后确认上传。拖动分隔条可以调整高度，点右侧箭头可以收起面板。

| 连接分组 | 实时仪表盘 |
| --- | --- |
| [![按分组显示 SSH 和 FTPS 连接](docs/gui/screenshots/conch-connections.png)](docs/gui/screenshots/conch-connections.png) | [![可拖动节点、查看会话状态和小地图的连接拓扑](docs/gui/screenshots/connection-dashboard.png)](docs/gui/screenshots/connection-dashboard.png) |
| 可按主机或分组搜索，右键移动连接、重命名分组。 | 可切换「会话」和「全部」。拖动节点后，位置会保存在本机。 |

需要逐条查看输出、退出码和耗时时，可切换到「命令块」。命令块返回的新工作目录会同步到文件区；交互终端不会解析你输入的 `cd`，请通过目录树或路径栏切换目录。详见[桌面操作指南](desktop/README.md)。

## 命令行示例

将 `dev.example.test` 和 `demo` 替换成自己的主机和账号。以下示例使用已有的 SSH Agent。连接重名时，用连接 ID 代替名称。

```sh
r-shell connections add --name dev --host dev.example.test --username demo --auth agent
r-shell connections list --json
r-shell exec -c dev --json uname -s
r-shell stats -c dev --json
r-shell shell -c dev
```

```sh
r-shell ls -c dev --json /home/demo/app
r-shell upload -c dev ./demo.txt /home/demo/app/demo.txt
r-shell download -c dev /home/demo/app/demo.txt ./copy.txt
r-shell git -c dev refs --remote team/project.git
```

| 任务 | 操作 |
| --- | --- |
| 导入 OpenSSH 配置 | 用 `r-shell connections import-openssh ~/.ssh/config` 预览，核对后加 `--approve` 和返回的摘要再执行。 |
| 断点续传 | SSH 上传和下载支持 `--resume`，继续前先校验已传输部分。 |
| 操作 Git 仓库 | 本机需安装 Git。远端填仓库路径，不填带凭据的 URL。克隆、拉取和推送需加 `--confirm`。 |
| 本地端口转发 | `r-shell forward -c dev --listen 8080 --destination 127.0.0.1 --destination-port 80` 只在本机回环地址监听，Ctrl+C 停止。 |
| 远程办公 | `r-shell office --help` 查看如何为当前账号临时开启仅限公钥的 OpenSSH 服务。提供终端与文件访问，不是屏幕共享。 |
| 管理 Android 设备 | 选择 ADB，使用已授权的设备。桌面安装包内置 adb；自行编译时也可以使用本机已有的 adb。 |

### 通过 SSH 按需部署服务

SFTP 和 Git 使用 SSH 认证。FTP 和显式 FTPS 连接只提供文件操作，跨网络传输建议使用 FTPS。如果 Linux 服务器缺少相应服务，可以用已保存的 SSH 连接检查：

```sh
r-shell service -c dev ssh
r-shell service -c dev sftp --check
r-shell service -c dev git --repo project.git --check
r-shell service -c dev ftp --check
```

第一条在本机预览连接命令，其余命令会连接服务器检查环境，但不会安装。核对计划后再执行返回的安装或卸载命令。Conch 通过 SSH 只上传所选的 Linux x86-64 或 ARM64 可执行文件，不需要服务器的软件源或 sudo，也不会代装 SSH。

SFTP 和 Git 通过 SSH 按需运行。临时 FTP 需要非 root 账号，使用独立临时口令，只共享 `~/Conch-FTP`。卸载已校验的组件会保留文件和仓库。详见[运行条件与清理范围](docs/SECURITY_SCOPE.md)。

## 让外部 AI 客户端调用 Conch

Conch 提供工具，不会主动启动 AI 模型。**选中连接不等于授权。** MCP 和 ACP 的授权范围、令牌与启动设置相互独立。

**桌面端：** 选择连接并点击「授权选中连接」，选择「长期」后启动服务。MCP 复制访问令牌，ACP 复制接入配置，分别在客户端配置一次。重启 Conch 后会恢复原授权；暂停保留令牌，「撤销授权」让旧配置失效。临时使用可选 15、30 或 60 分钟。旧版临时令牌无法在原进程退出后恢复。

- **MCP：** 支持启动 stdio 服务的本机客户端可以使用下方示例。授权对象为已保存的 `dev`，有效期 30 分钟，不开放执行命令或写文件。命令行启动 Streamable HTTP 时，通过密钥管理器提供独立的 `CONCH_MCP_TOKEN`，默认地址为 `http://127.0.0.1:9123/mcp`。
- **ACP：** 在桌面端「ACP 服务」中选择并授权连接，启动服务，将适配器配置复制到受信任的本机客户端。外部客户端启动 `r-shell acp --stdio` 或桌面包内的适配器。配置含访问凭据，请勿公开。可先调用 `/connections`，再使用 `/open <id>` 和 `/stats <session_id>`。

```json
{
  "mcpServers": {
    "conch": {
      "command": "r-shell",
      "args": ["mcp", "--stdio", "--client", "local", "--allow", "dev", "--minutes", "30"]
    }
  }
}
```

开放目录读写、命令执行或连接管理前，请先查看[授权与调用记录](desktop/README.md#external-clients)。

## 本机数据与升级

连接资料使用 SQLite，口令由系统凭据库管理。程序可以直接读取旧版 `workspace.json`。首次编辑或运行 `r-shell connections migrate` 前，**备份原文件并保留系统凭据库**。只复制数据库不能迁移口令。请勿公开恢复文件、服务令牌、私钥或含有真实主机信息的截图。

[存储、迁移与权限说明](docs/SECURITY_SCOPE.md) · [构建和打包脚本](scripts/README.md) · [持续集成](.github/workflows/test.yml) · [报告问题](https://github.com/MageGojo/conch/issues)
