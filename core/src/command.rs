//! Shared exec contract. Transport success is distinct from process success.
use anyhow::{Result, bail};
use serde::Serialize;
pub const CAP: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize)]
pub struct CommandResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<u32>,
    pub signal: Option<String>,
    pub completed: bool,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interruption: Option<String>,
}

impl CommandResult {
    pub fn success(&self) -> bool {
        self.completed && self.exit_code == Some(0) && self.signal.is_none()
    }
    pub fn checked(self) -> Result<String> {
        if let Some(reason) = self.interruption {
            bail!("{reason}");
        }
        if !self.completed {
            bail!("Channel closed: exit status unknown");
        }
        if !self.success() {
            bail!(
                "Command failed with code: {:?}{}",
                self.exit_code,
                self.signal
                    .map(|s| format!(" signal {s}"))
                    .unwrap_or_default()
            )
        }
        if self.truncated {
            bail!("output truncated; use a file transfer")
        }
        Ok(self.stdout)
    }
}

#[derive(Default)]
pub(crate) struct Capture {
    out: Vec<u8>,
    err: Vec<u8>,
    truncated: bool,
    pub exit: Option<u32>,
    pub signal: Option<String>,
}
impl Capture {
    pub fn push(&mut self, stderr: bool, chunk: &[u8]) {
        let stream = if stderr { &mut self.err } else { &mut self.out };
        let n = chunk.len().min(CAP.saturating_sub(stream.len()));
        stream.extend_from_slice(&chunk[..n]);
        self.truncated |= n != chunk.len();
    }
    pub fn finish(self, interruption: Option<String>) -> CommandResult {
        CommandResult {
            completed: interruption.is_none() && (self.exit.is_some() || self.signal.is_some()),
            stdout: String::from_utf8_lossy(&self.out).into_owned(),
            stderr: String::from_utf8_lossy(&self.err).into_owned(),
            exit_code: self.exit,
            signal: self.signal,
            truncated: self.truncated,
            interruption,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_text_and_missing_exit() {
        let mut c = Capture::default();
        for byte in "中文".as_bytes() {
            c.push(false, &[*byte]);
        }
        c.push(true, b"diagnostic");
        let result = c.finish(None);
        assert_eq!(result.stdout, "中文");
        assert_eq!(result.stderr, "diagnostic");
        assert!(!result.completed && !result.success());
    }
    #[test]
    fn cap_is_independent_for_each_stream() {
        let mut c = Capture::default();
        c.push(false, &vec![b'x'; CAP + 1]);
        c.push(true, b"failure");
        c.exit = Some(7);
        let r = c.finish(None);
        assert_eq!(r.stdout.len(), CAP);
        assert!(r.completed && r.truncated && !r.success());
        assert_eq!(r.stderr, "failure");
    }
}
