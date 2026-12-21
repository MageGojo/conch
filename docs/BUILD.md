# Conch 原生桌面与 CLI 独立构建

在仓库根目录执行。桌面使用 NSH 0.10.1 的 TSX 编译器和 GPUI Kit 1.0.0 的
`gpui-fast` 后端；视图随二进制编译，不需要另一个项目、全局 nsh、Node、Flutter 或 Dart。
需要 Rust stable（本机验证版本 1.100.1）、Go 1.26+ 和系统编译工具链；Python 3.9+ 仅用于下列便捷脚本。
macOS 需要 Xcode 工具，Windows 使用 MSVC，Linux 依赖见 CI 的 Linux 构建步骤。

`core/build.rs` 在构建机用 `CGO_ENABLED=0` 针对 Linux amd64 和 arm64 分别编译 `core/server/cmd/{sftp,ftp,git}`。Rust 通过 `include_bytes!` 把六个独立 ELF 放入 CLI 和桌面成品；不能用空文件替代。第一次构建需下载 go.sum 锁定的模块，离线构建前可在 core/server 运行 `go mod download && go mod verify` 预热 Go 缓存。目标主机不需要 Go、Python、包管理器或网络软件源。

```sh
python3 scripts/build.py --test            # 首次联网，检查、测试和构建 Release
python3 scripts/build.py --offline          # 使用本目录已下载的当前平台依赖
python3 scripts/build.py --offline --debug  # 调试版
./target/release/r-shell --version
./target/release/conch-desktop
```

只需要 CLI 时可直接运行 `cargo build --locked --release -p r-shell`。直接运行 Cargo 默认使用系统缓存；
若要复用脚本的缓存，在该命令前加 `CARGO_HOME="$PWD/.build-cache/cargo"`。
`cargo run --locked -p conch-desktop` 启动桌面端。首次启动不会自动连接远端。

## 移动或备份

- 复制整个项目目录，保留隐藏文件。只复制 Git 仓库也能联网恢复已提交的代码；
  未提交的工作树修改需要另行保留。不要单独搬走 cli、core 或 desktop。
- 离线还需保留 `.build-cache/cargo`；该目录由脚本生成，不进 Git。换系统或目标架构后先在线构建一次。
  `target/` 和 `dist/` 是可重建输出，不是源码。系统编译器、SDK 和链接器不随项目分发。
- 连接资料、密钥、known_hosts、设备授权和应用设置不在源码里。备份工程不能代替单独备份这些数据。
- `bash scripts/build_mac.sh` 打包当前架构的应用；已有 Release 时可加 `SKIP_BUILD=1`。
  Windows 使用 `scripts/build_win.ps1`。打包额外需要平台 adb 缓存 `vendor/adb` 或联网获取；
  编译不依赖 adb。图标默认读取仓库内的方形母版。
- 旧版 Rust 桥接库保留在 `desktop/rust/` 的独立工作区，供历史改动对照，不链接到新程序。

## 回归验证

`cargo test --locked --workspace` 覆盖编译后的 TSX 挂载与六个视图切换。Unix 上的
`reconnect_contract` 通过独立进程模拟 ADB：并发打开、离线恢复、只读重试、写操作不重放、显式断开。
不需要手机。实际设备另测 Wi-Fi 切换、休眠唤醒、USB 转发重启与权限失效。

`python3 scripts/check_mcp.py target/release/r-shell` 启动短生命周期的 stdio 和回环随机端口服务，
分别验证 2026-07-28 的 server/discover、无状态工具发现与调用，以及 2025-11-25 的会话握手。
不会接管默认端口或连接真实 SSH 主机。HTTP 传输无状态不代表 SSH 会话会丢失；
后者按项目会话 ID 保存在进程内。连接中断时仅读取、目录和监控允许一次重试。
命令或写操作断线后须先核实远端结果，再决定是否重新发起。

## 滚动与发布检查

- UI 使用 NSH 的 `smoothWheel` 合并离散滚轮输入，触控板沿用平台的像素和惯性事件。
  连接树与卡片分组虚拟列表复用父视口，不造第二条滚动条。终端和文件列表复用原生单元格。
- `cargo test --locked -p conch-desktop -- --nocapture` 检查挂载后的滚动属性、长列表末行可达、
  协议模式切换、设置持久化和主题切换。不要给只借用父视口的列表加独立滚动属性。
- Release 保留速度优化及 panic 展开，跨 crate 链接优化并去除符号表，NSH 在构建阶段压缩 TSX 包。
  macOS 打包只从内嵌 adb 副本裁掉应用不支持的 CPU 架构，不改下载缓存。切换平台请重新构建。
- `python3 scripts/check_mcp.py target/release/r-shell` 同时覆盖默认兼容模式及
  `--stateless` 模式的 stdio、HTTP、旧握手拒绝和元数据校验。仅使用空的 SSH 池和随机回环端口。

## 工作区回归

首次构建需要下载锁文件中固定的依赖，包括桌面 JS 运行时所需的兼容依赖。工作区内的 vendor/rsa-compat 只转发 Cargo 特性，底层实现来自锁定的上游发行提交。迁移、回环 MCP 与临时 OpenSSH 服务的边界见 [SECURITY_SCOPE](SECURITY_SCOPE.md)。

在独立检出目录中执行：

```sh
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo build --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
# 以下两项只在 macOS / Linux 以临时数据目录运行
python3 scripts/check_workspace.py target/debug/r-shell --rounds 100
python3 scripts/check_mcp.py target/debug/r-shell
```
