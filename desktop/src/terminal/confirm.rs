//! Local desktop input gate. Never used by MCP.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Confirmations(Mutex<State>);

#[derive(Default)]
struct State {
    sequence: u64,
    pending: Option<Request>,
}

struct Request {
    when: Instant,
    operation: String,
    connection: String,
    cwd: String,
    input: String,
}

impl Confirmations {
    pub fn cancel(&self, token: u64) {
        let mut state = self.0.lock().unwrap();
        if token == state.sequence {
            state.pending = None;
        }
    }

    /// Before I/O, require a second identical request with a one-use ticket.
    pub fn check(&self, operation: &str, data: &Value) -> Result<Option<Value>> {
        let text = |key: &str| data[key].as_str().unwrap_or_default();
        let input = match operation {
            "delete" => {
                let target = text("path");
                let path = target.trim().trim_end_matches(['/', '\\']);
                ensure!(
                    !path.is_empty()
                        && !path.ends_with(':')
                        && !path.starts_with('-')
                        && !path.split(['/', '\\']).any(|s| s == "." || s == "..")
                        && !target.chars().any(char::is_control),
                    "不能删除根目录或含有特殊路径段的目标，请选择具体文件或文件夹"
                );
                target
            }
            "command" if destructive(text("command")) => text("command"),
            _ => {
                ensure!(data.get("approval").is_none(), "操作已改变，请重新确认");
                return Ok(None);
            }
        };
        let mut state = self.0.lock().unwrap();
        if let Some(token) = data.get("approval") {
            ensure!(
                token.as_u64() == Some(state.sequence)
                    && state
                        .pending
                        .take()
                        .is_some_and(|old| old.operation == operation
                            && old.connection == text("id")
                            && old.cwd == text("cwd")
                            && old.input == input
                            && old.when.elapsed() < Duration::from_secs(120)),
                "删除确认已过期或目标已改变，未执行。请重新检查目标。"
            );
            return Ok(None);
        }
        state.sequence += 1;
        state.pending = Some(Request {
            when: Instant::now(),
            operation: operation.into(),
            connection: text("id").into(),
            cwd: text("cwd").into(),
            input: input.into(),
        });
        Ok(Some(json!({"confirmation":state.sequence})))
    }
}

fn delete_verb(word: &str) -> bool {
    let base = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        base.trim_end_matches(".exe"),
        "rm" | "rmdir"
            | "unlink"
            | "trash"
            | "trash-put"
            | "del"
            | "erase"
            | "rd"
            | "remove-item"
            | "ri"
            | "remove-itemproperty"
            | "shred"
            | "srm"
            | "remove"
    )
}

fn dangerous_segment(words: &[String], depth: u8) -> bool {
    if depth > 12 {
        return true;
    }
    let Some((command, args)) = words.split_first() else {
        return false;
    };
    if delete_verb(command) {
        return true;
    }
    let name = command
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(command)
        .to_ascii_lowercase();
    match name.trim_end_matches(".exe") {
        "git" => args.iter().any(|a| matches!(a.as_str(), "rm" | "clean")),
        "find" => {
            args.iter().any(|a| a == "-delete" || delete_verb(a))
                || args.iter().any(|a| a.starts_with("-exec"))
                    && args.iter().any(|a| destructive_inner(a, depth + 1))
        }
        "rsync" => args.iter().any(|a| a.starts_with("--delete")),
        "sh" | "bash" | "zsh" | "fish" | "dash" | "cmd" | "pwsh" | "powershell" | "eval"
        | "ssh" | "su" | "adb" | "xargs" => args
            .iter()
            .any(|a| delete_verb(a) || destructive_inner(a, depth + 1)),
        "sudo" | "command" | "env" | "exec" | "doas" | "nohup" | "busybox" | "toybox"
        | "builtin" | "time" | "then" | "else" | "if" | "do" | "!" => {
            if args.iter().any(|a| delete_verb(a)) {
                return true;
            }
            let mut tail = args;
            while let Some((word, rest)) = tail.split_first() {
                if matches!(
                    word.as_str(),
                    "-u" | "-g" | "-h" | "--user" | "--group" | "-C" | "--chdir"
                ) {
                    tail = rest.get(1..).unwrap_or_default();
                } else if word.starts_with('-') || word.contains('=') {
                    tail = rest;
                } else {
                    return dangerous_segment(tail, depth + 1);
                }
            }
            false
        }
        _ if command.contains('=') => dangerous_segment(args, depth + 1),
        _ => false,
    }
}

// Preserve quoted arguments; split command boundaries before shell tokenization.
// This analyzes common shell syntax, never expands or evaluates user input.
fn destructive_inner(line: &str, depth: u8) -> bool {
    if depth > 12 {
        return true;
    }
    let mut segment = String::new();
    let mut quote = None;
    let mut escaped = false;
    let check = |s: &str| {
        let words =
            shlex::split(s).unwrap_or_else(|| s.split_whitespace().map(str::to_string).collect());
        dangerous_segment(&words, depth)
    };
    for ch in line.chars() {
        if escaped {
            segment.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            segment.push(ch);
            continue;
        }
        if ch == '\'' || ch == '"' {
            if quote == Some(ch) {
                quote = None
            } else if quote.is_none() {
                quote = Some(ch)
            }
        }
        if quote.is_none()
            && matches!(
                ch,
                ';' | '<' | '>' | '&' | '|' | '\n' | '(' | ')' | '{' | '}' | '\x60'
            )
        {
            if check(&segment) {
                return true;
            }
            segment.clear();
        } else {
            segment.push(ch);
        }
    }
    check(&segment)
}

pub fn destructive(line: &str) -> bool {
    if destructive_inner(line, 0) {
        return true;
    }
    // Also cover nested substitutions and Windows paths with backslashes.
    (line.contains("$(") || line.contains('\x60') || line.contains('\\'))
        && line
            .split(|c: char| c.is_whitespace() || ";|&()<>{}'\"\x60".contains(c))
            .any(delete_verb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletion_is_detected_in_shell_and_file_commands() {
        for line in [
            "rm test",
            "rm -rf './folder name'",
            "ls;rm x",
            "cd tmp && sudo -u user /bin/rm -r a",
            "echo foo | xargs rm",
            "find . -type f -delete",
            "sh -c 'rm x'",
            "unlink a",
            "rmdir path",
            "Remove-Item -Recurse .\\folder",
            "cmd /c del x",
            "git clean -fd",
            "adb shell rm /sdcard/x",
            "echo \"$(rm foo)\"",
            "A=1 /bin/rm file",
            "busybox rm x",
            "sudo -u user sh -c 'rm -r foo'",
            "rm>/dev/null foo",
            "env A=1 sh -c 'rm foo'",
            "find . -exec /bin/rm {} +",
            "powershell -Command 'Remove-Item foo'",
        ] {
            assert!(destructive(line), "{line}");
        }
        for line in [
            "ls",
            "pwd",
            "ll",
            "echo 'rm file'",
            "cat report-rm.txt",
            "grep rm file",
            "printf 'a;rm b'",
        ] {
            assert!(!destructive(line), "{line}");
        }
    }

    #[test]
    fn file_browser_rejects_ambiguous_or_root_targets_before_a_prompt() {
        let gate = Confirmations::default();
        for path in [
            "/",
            "//",
            "/.",
            "../",
            "C:\\",
            "/tmp/..",
            "/home/../tmp",
            "-rf",
        ] {
            assert!(gate.check("delete", &json!({"path":path})).is_err());
        }
    }

    #[test]
    fn a_second_press_must_match_every_field_and_cannot_be_replayed() {
        let gate = Confirmations::default();
        for (operation, field, value) in [
            ("command", "command", "rm -rf demo"),
            ("delete", "path", "/demo"),
        ] {
            let mut d = json!({"id":"a","cwd":"/tmp"});
            d[field] = json!(value);
            let prompt = gate.check(operation, &d).unwrap().unwrap();
            d["approval"] = prompt["confirmation"].clone();
            assert!(gate.check(operation, &d).unwrap().is_none());
            assert!(gate.check(operation, &d).is_err());
            for key in ["id", "cwd", field] {
                let mut changed = d.clone();
                changed.as_object_mut().unwrap().remove("approval");
                let p = gate.check(operation, &changed).unwrap().unwrap();
                changed["approval"] = p["confirmation"].clone();
                changed[key] = json!("other");
                assert!(gate.check(operation, &changed).is_err());
            }
        }
    }
}
