# GUI 监控 · Channel send error 僵死会话自愈

日期：2026-08-10

## 现象

- 仅「咸鱼云控」等经 `xy-portmux` 的 Linux 连接：右侧监控显示 **监控已断开 · Channel send error**
- iPhone / 抖音 / Win-Dev 等其它连接正常
- CLI `r-shell stats -c 咸鱼云控` **能采到数据**（每次新开会话）
- 点「重试」仍失败

## 根因

1. GUI `ensure_session` 原先只看 `has_connection`（map 里有没有 Handle），**不检查 russh sender 是否已关**。
2. 远端 `xy-portmux` 重启 / NAT 掐断后，TCP 会话死了，但进程内仍缓存旧 `Handle`；再 `channel_open_session` → russh `Error::SendError` → 文案 **Channel send error**。
3. 监控流每次重试仍 `ensure_session` → 命中僵死条目 → **永远打不开新 channel**。CLI 每次新建连接，所以看起来「服务器好好的」。

## 修复（只动会话生命周期，不改各平台采集命令）

| 文件 | 改动 |
|---|---|
| `core/src/ssh.rs` | `SshClient::is_closed()` |
| `core/src/native_backend.rs` | `is_connection_alive`；`is_transport_dead_error`（含 Channel send error）+ 单测 |
| `desktop/rust/src/api/mod.rs` | `ensure_session` 发现僵死则 `close` 再开；新增 `reopen_session` |
| `desktop/rust/src/api/monitor.rs` | 采集遇 transport-dead 错误时强制 `reopen_session` 再采一次 |

不影响：其它连接的协议/采集脚本；不主动关仍存活的会话。

## 验收

- `cargo test -p r-shell-core transport_dead`
- `r-shell stats -c 咸鱼云控 --insecure` 仍绿
- `bash scripts/build_mac.sh` 覆盖 `/Applications/Conch.app` 后重启 Conch，选「咸鱼云控」监控应恢复 live；点重试不应再卡在 Channel send error
