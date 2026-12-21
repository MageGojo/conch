//! Per-tab interactive shells, distinct from command blocks. Keystrokes are never logged.
use anyhow::{Context, Result, bail, ensure};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use r_shell_core::{native_backend::session::Sessions, pty::PtySession};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{Read, Write},
    num::NonZeroU16,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use tokio_util::sync::CancellationToken;

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols,
        rows,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn local(cols: u16, rows: u16) -> Result<PtySession> {
    let pair = native_pty_system().openpty(size(cols, rows))?;
    let mut cmd = CommandBuilder::new_default_prog();
    cmd.env("TERM", "xterm-256color");
    cmd.env_remove("CONCH_MCP_TOKEN");
    cmd.env_remove("CONCH_ACP_TOKEN");
    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let master = pair.master;
    let mut reader = master.try_clone_reader()?;
    let mut writer = master.take_writer()?;
    let (input_tx, mut input) = mpsc::channel::<Vec<u8>>(64);
    let (output, output_rx) = mpsc::channel(64);
    let (resize_tx, mut resize) = mpsc::channel::<(u32, u32)>(8);
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    std::thread::spawn(move || {
        let mut chunk = [0; 16384];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 || output.blocking_send(chunk[..n].to_owned()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Some(bytes) = input.blocking_recv() {
            if writer
                .write_all(&bytes)
                .and_then(|_| writer.flush())
                .is_err()
            {
                break;
            }
        }
    });
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _=stopped.cancelled()=>break,
                r=resize.recv()=>if let Some((cols,rows))=r{
                    if master.resize(size(cols as u16,rows as u16)).is_err(){break}
                }else{break},
            }
        }
        let _ = child.kill();
        let _ = tokio::task::spawn_blocking(move || child.wait()).await;
    });
    Ok(PtySession {
        input_tx,
        output_rx: Arc::new(AsyncMutex::new(output_rx)),
        resize_tx,
        cancel,
    })
}

struct Display {
    parser: Mutex<vt100::Parser>,
    revision: AtomicU64,
    closed: AtomicBool,
    pending: AtomicBool,
    token: u64,
    events: nsh_engine::HostSender,
}

impl Display {
    // One outstanding hint per tab, even while a noisy shell is in the background.
    // The snapshot, not the event, carries the screen contents.
    fn changed(&self) {
        self.revision.fetch_add(1, Ordering::Release);
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.events.send("ptyChanged", json!(self.token));
        }
    }
}
struct Tab {
    token: u64,
    pipe: PtySession,
    display: Arc<Display>,
}
impl Drop for Tab {
    fn drop(&mut self) {
        self.pipe.cancel.cancel();
    }
}

#[derive(Default)]
pub struct Interactive {
    tabs: AsyncMutex<HashMap<String, Arc<Tab>>>,
    next: AtomicU64,
}
impl Interactive {
    pub async fn close(&self, id: &str) {
        if let Some(tab) = self.tabs.lock().await.remove(id) {
            tab.pipe.cancel.cancel();
        }
    }
    pub async fn handle(
        &self,
        pool: &Sessions,
        id: &str,
        data: &Value,
        events: nsh_engine::HostSender,
    ) -> Result<Value> {
        let action = data["action"].as_str().unwrap_or("");
        let dimension = |k: &str, default: u64, max: u64| {
            NonZeroU16::new(data[k].as_u64().unwrap_or(default).clamp(2, max) as u16).unwrap()
        };
        let (cols, rows) = (dimension("cols", 80, 400), dimension("rows", 24, 180));
        if action == "open" {
            let pipe = if id.is_empty() {
                tokio::task::spawn_blocking(move || local(cols.get(), rows.get())).await??
            } else {
                pool.run_saved(id, false, |m| async move {
                    m.lease_pty(id, cols.get().into(), rows.get().into()).await
                })
                .await?
            };
            let token = self.next.fetch_add(1, Ordering::Relaxed) + 1;
            let display = Arc::new(Display {
                parser: Mutex::new(vt100::Parser::new(rows, cols, 2000)),
                revision: AtomicU64::new(1),
                closed: AtomicBool::new(false),
                pending: AtomicBool::new(false),
                token,
                events,
            });
            let reader = pipe.output_rx.clone();
            let cancel = pipe.cancel.clone();
            self.tabs.lock().await.insert(
                id.to_owned(),
                Arc::new(Tab {
                    token,
                    pipe,
                    display: display.clone(),
                }),
            );
            tokio::spawn(async move {
                let mut queue = reader.lock().await;
                loop {
                    tokio::select! {
                        _=cancel.cancelled()=>break,
                        chunk=queue.recv()=>if let Some(bytes)=chunk{
                            display.parser.lock().unwrap().process(&bytes);
                            display.changed();
                        }else{break},
                    }
                }
                display.closed.store(true, Ordering::Release);
                display.changed();
                cancel.cancel();
            });
            return Ok(json!(token));
        }
        let token = data["token"].as_u64().context("missing PTY token")?;
        let tab = {
            let mut tabs = self.tabs.lock().await;
            let tab = tabs
                .get(id)
                .filter(|t| t.token == token)
                .cloned()
                .context("交互会话已关闭，请重新打开")?;
            if action == "close" {
                tabs.remove(id);
                tab.pipe.cancel.cancel();
                return Ok(Value::Null);
            }
            tab
        };
        let display = &tab.display;
        match action {
            "input" => {
                let value = data["input"].as_str().context("missing PTY input")?;
                {
                    let mut parser = display.parser.lock().unwrap();
                    if parser.screen().scrollback() > 0 {
                        parser.screen_mut().set_scrollback(0);
                        display.changed();
                    }
                }
                ensure!(value.len() <= 65536, "input too large");
                tab.pipe
                    .input_tx
                    .send(value.as_bytes().to_vec())
                    .await
                    .context("PTY input closed")?;
            }
            "resize" => {
                tab.pipe
                    .resize_tx
                    .send((cols.get().into(), rows.get().into()))
                    .await
                    .context("PTY resize closed")?;
                display.parser.lock().unwrap().set_size(rows, cols);
                display.changed();
            }
            "scroll" => {
                let delta = data["rows"]
                    .as_i64()
                    .context("missing scroll offset")?
                    .clamp(-2000, 2000);
                let mut parser = display.parser.lock().unwrap();
                let screen = parser.screen_mut();
                let target = screen.scrollback().saturating_add_signed(delta as isize);
                screen.set_scrollback(target);
                display.changed();
            }
            "screen" => {
                // Re-arm before taking the snapshot. Concurrent output is either
                // visible in this snapshot or schedules another one.
                display.pending.swap(false, Ordering::AcqRel);
                let closed = display.closed.load(Ordering::Acquire);
                let revision = display.revision.load(Ordering::Acquire);
                if !closed && data["revision"].as_u64() == Some(revision) {
                    return Ok(Value::Null);
                }
                let parser = display.parser.lock().unwrap();
                let screen = parser.screen();
                let (y, x) = screen.cursor_position();
                return Ok(json!({"revision":revision,"closed":closed,"x":x,"y":y,
                    "offset":screen.scrollback(),"cursor":!screen.hide_cursor() && screen.scrollback()==0,"application":screen.application_cursor(),
                    "lines":screen.rows(0,screen.size().1.get()).collect::<Vec<_>>()}));
            }
            _ => bail!("invalid PTY action"),
        }
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fragmented_vt_sequences_and_alternate_screen() {
        let mut term = vt100::Parser::default();
        for b in "测试\x1b[31m ok\x1b[0m".as_bytes() {
            term.process(&[*b]);
        }
        assert_eq!(term.screen().contents(), "测试 ok");
        term.process(b"\x1b[?1049h");
        assert!(term.screen().alternate_screen());
        term.process(b"\x1b[?1049l");
        assert_eq!(term.screen().contents(), "测试 ok");
    }
}
