use super::*;
use crate::agent::Event;
use std::{
    io::{BufRead, BufReader, Read},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

// Hold a complete fence until the existing parser can distinguish code from a tool call.
#[derive(Default)]
struct Visible {
    pending: String,
}
impl Visible {
    fn feed(&mut self, chunk: &str) -> String {
        self.pending.push_str(chunk);
        let mut out = String::new();
        while !self.pending.is_empty() {
            if self.pending.starts_with("```") {
                let Some(end) = self.pending[3..].find("```").map(|i| i + 6) else {
                    break;
                };
                out.push_str(&parse_cli_reply(&self.pending[..end]).text);
                self.pending.drain(..end);
            } else if self.pending.starts_with("<think>") {
                let Some(end) = self.pending.find("</think>") else {
                    break;
                };
                self.pending.drain(..end + 8);
            } else if "```".starts_with(&self.pending) || "<think>".starts_with(&self.pending) {
                break;
            } else {
                let end = self
                    .pending
                    .char_indices()
                    .skip(1)
                    .find(|(_, c)| matches!(c, '`' | '<'))
                    .map_or(self.pending.len(), |(i, _)| i);
                out.push_str(&self.pending[..end]);
                self.pending.drain(..end);
            }
        }
        out
    }
}

pub(super) fn run(
    bin: &str,
    args: &[String],
    input: &str,
    id: &str,
    tx: &mpsc::Sender<Event>,
    abort: &AtomicBool,
) -> Result<(bool, String, String), String> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let mut cmd = if id == "cli_gemini" {
        direct_cmd(bin, &args)
    } else {
        hidden_cmd(bin, &args)
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Não consegui abrir {bin}. {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_owned();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let mut stderr = child.stderr.take().unwrap();
    let err = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });
    let stdout = child.stdout.take().unwrap();
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = Vec::new();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if send
                        .send(String::from_utf8_lossy(&line).into_owned())
                        .is_err()
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    let mut raw = String::new();
    let mut visible = Visible::default();
    let mut eof = false;
    loop {
        if abort.load(Ordering::Relaxed) {
            #[cfg(windows)]
            {
                // Windows npm shims run underneath cmd.exe. Stop only this invocation's tree.
                let _ = direct_cmd("taskkill", &["/PID", &child.id().to_string(), "/T", "/F"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err("Parado.".into());
        }
        if eof {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Ok((status.success(), raw, err.join().unwrap_or_default()));
            }
            std::thread::sleep(Duration::from_millis(40));
            continue;
        }
        match recv.recv_timeout(Duration::from_millis(40)) {
            Ok(line) => {
                raw.push_str(&line);
                let v: Value = if matches!(id, "cli_claude" | "cli_gemini") {
                    serde_json::from_str(&line).unwrap_or_default()
                } else {
                    Value::Null
                };
                let delta = match id {
                    "cli_claude" if v["event"]["delta"]["type"] == "text_delta" => {
                        v["event"]["delta"]["text"].as_str()
                    }
                    "cli_gemini" if v["step_update"]["step_type"] == "agent_response" => {
                        v["step_update"]["text_delta"].as_str()
                    }
                    "cli_claude" | "cli_gemini" => None,
                    _ => Some(line.as_str()),
                };
                if let Some(d) = delta {
                    let s = visible.feed(d);
                    if !s.is_empty() {
                        let _ = tx.send(Event::TextDelta(s));
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => eof = true,
        }
    }
}
#[test]
fn hides_split_fences() {
    let mut f = Visible::default();
    let text = [
        "Olá `",
        "``mod",
        "bot_tool\n{\"name\":\"test\",\"arguments\":{}}\n``",
        "` fim",
    ]
    .map(|s| f.feed(s))
    .concat();
    assert_eq!(text, "Olá  fim");
}
