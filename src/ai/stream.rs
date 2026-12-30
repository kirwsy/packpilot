use super::*;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    sync::{atomic::Ordering, mpsc},
    time::Duration,
};

fn error(e: impl ToString) -> HttpError {
    HttpError {
        status: 0,
        body: e.to_string(),
    }
}
fn retryable(e: &HttpError) -> bool {
    matches!(e.status, 429 | 502 | 503 | 504)
        || (e.status == 0
            && ["connection reset", "10054", "os error 104", "os error 54"]
                .iter()
                .any(|s| e.body.to_lowercase().contains(s)))
}

// The caller can stop even while the socket is blocked waiting for a header or a token.
pub(super) fn request(
    req: ureq::Request,
    mut body: Value,
    tx: &Sender<Event>,
    abort: &Arc<AtomicBool>,
) -> Result<Reply, HttpError> {
    body["stream"] = json!(true);
    let (out, rx) = mpsc::channel();
    let stop = abort.clone();
    let events = tx.clone();
    std::thread::spawn(move || {
        let mut visible = false;
        for attempt in 0..=2 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let mut retry_after = None;
            let result = match req.clone().send_json(&body) {
                Ok(resp) => parse(
                    BufReader::new(resp.into_reader()),
                    body.get("system").is_some(),
                    |s| {
                        if stop.load(Ordering::Relaxed) {
                            return Err(error("Parado."));
                        }
                        if !s.is_empty() {
                            visible = true;
                            let _ = events.send(Event::TextDelta(s.into()));
                        }
                        Ok(())
                    },
                ),
                Err(e) => {
                    if let ureq::Error::Status(_, ref r) = e {
                        retry_after = r
                            .header("Retry-After")
                            .and_then(|v| v.trim().parse::<u64>().ok());
                    }
                    Err(http::from_ureq(e))
                }
            };
            if visible || attempt == 2 || !result.as_ref().is_err_and(retryable) {
                let _ = out.send(result);
                return;
            }
            let delay = retry_after.unwrap_or(1 << attempt).min(10);
            let _ = events.send(Event::Progress(format!(
                "Conexão instável. Nova tentativa em {delay} s ({} de 2)…",
                attempt + 1
            )));
            for _ in 0..delay * 20 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
    while !abort.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        }
    }
    Err(error("Resposta interrompida."))
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
    initial: Value,
}

fn parse(
    mut reader: impl BufRead,
    anthropic: bool,
    mut emit: impl FnMut(&str) -> Result<(), HttpError>,
) -> Result<Reply, HttpError> {
    let mut text = String::new();
    let mut calls = BTreeMap::<u64, Call>::new();
    let mut end = false;
    let mut truncated = false;
    let mut line = String::new();
    let mut hidden = false;
    let mut pending = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).map_err(error)? == 0 {
            break;
        }
        let raw = line.trim();
        if raw.starts_with('{') {
            reader.read_to_string(&mut line).map_err(error)?;
            let v = serde_json::from_str(&line).map_err(error)?;
            return if anthropic {
                parse_anthropic(v)
            } else {
                parse_openai(v)
            };
        }
        let Some(data) = raw.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data == "[DONE]" {
            end = true;
            break;
        }
        if data.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(data).map_err(error)?;
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            return Err(error(e));
        }
        let delta = if anthropic {
            let idx = v["index"].as_u64().unwrap_or_default();
            let b = &v["content_block"];
            let d = &v["delta"];
            match v["type"].as_str() {
                Some("message_stop") => {
                    end = true;
                    break;
                }
                Some("message_delta") => {
                    truncated = d["stop_reason"] == "max_tokens";
                    None
                }
                Some("content_block_start") if b["type"] == "tool_use" => {
                    calls.insert(
                        idx,
                        Call {
                            id: b["id"].as_str().unwrap_or_default().into(),
                            name: b["name"].as_str().unwrap_or_default().into(),
                            initial: b["input"].clone(),
                            ..Default::default()
                        },
                    );
                    None
                }
                Some("content_block_start") => b["text"].as_str(),
                Some("content_block_delta") if d["type"] == "input_json_delta" => {
                    calls
                        .get_mut(&idx)
                        .ok_or_else(|| error("Bloco de ferramenta incompleto."))?
                        .args
                        .push_str(d["partial_json"].as_str().unwrap_or_default());
                    None
                }
                Some("content_block_delta") if d["type"] == "text_delta" => d["text"].as_str(),
                _ => None,
            }
        } else {
            let c = &v["choices"][0];
            if c["finish_reason"].is_string() {
                end = true;
                truncated = c["finish_reason"] == "length";
            }
            let d = &c["delta"];
            for t in d["tool_calls"].as_array().into_iter().flatten() {
                let call = calls
                    .entry(t["index"].as_u64().unwrap_or_default())
                    .or_default();
                call.id.push_str(t["id"].as_str().unwrap_or_default());
                call.name
                    .push_str(t["function"]["name"].as_str().unwrap_or_default());
                call.args
                    .push_str(t["function"]["arguments"].as_str().unwrap_or_default());
            }
            d["content"].as_str()
        };
        // Hold incomplete reasoning tags until they can be classified.
        pending.push_str(delta.unwrap_or_default());
        while !pending.is_empty() {
            let tag = if hidden { "</think>" } else { "<think>" };
            if let Some(i) = pending.find(tag) {
                if !hidden {
                    text.push_str(&pending[..i]);
                    emit(&pending[..i])?;
                }
                pending.drain(..i + tag.len());
                hidden = !hidden;
            } else {
                let i = pending
                    .rfind('<')
                    .filter(|&i| tag.starts_with(&pending[i..]))
                    .unwrap_or(pending.len());
                if !hidden {
                    text.push_str(&pending[..i]);
                    emit(&pending[..i])?;
                }
                pending.drain(..i);
                break;
            }
        }
    }
    if !end {
        return Err(error(
            "A conexão terminou antes de a IA concluir a resposta.",
        ));
    }
    if !hidden {
        text.push_str(&pending);
    }
    let tools = calls
        .into_values()
        .map(|c| {
            let args = if c.args.is_empty() && c.initial.is_object() {
                c.initial
            } else {
                json!(c.args)
            };
            json!({"id":c.id,"function":{"name":c.name,"arguments":args}})
        })
        .collect::<Vec<_>>();
    parse_openai(
        json!({"choices":[{"message":{"content":text,"tool_calls":tools},"finish_reason":if truncated{"length"}else{"stop"}}]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn openai_fragments() {
        let rows = [
            json!({"choices":[{"delta":{"content":"Olá","tool_calls":[{"index":0,"id":"a","function":{"name":"re","arguments":"{\"x\":"}}]}}]}),
            json!({"choices":[{"delta":{"content":"!","tool_calls":[{"index":0,"function":{"name":"ad","arguments":"1}"}}]}}]}),
        ];
        let data = format!("data: {}\n\ndata: {}\ndata: [DONE]\n", rows[0], rows[1]);
        let mut seen = vec![];
        let r = parse(data.as_bytes(), false, |s| {
            seen.push(s.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, ["Olá", "!"]);
        assert_eq!(r.tool_calls[0].name, "read");
        assert_eq!(r.tool_calls[0].args["x"], 1);
    }
    #[test]
    fn anthropic_fragments() {
        let data = r#"event: content_block_delta
data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"Oi"}}
data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","name":"test","id":"b","input":{}}}
data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"x\":"}}
data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"2}"}}
data: {"type":"message_stop"}
"#;
        let r = parse(data.as_bytes(), true, |_| Ok(())).unwrap();
        assert_eq!(r.text, "Oi");
        assert_eq!(r.tool_calls[0].id, "b");
        assert_eq!(r.tool_calls[0].args["x"], 2);
    }
    #[test]
    fn fallback_and_incomplete() {
        assert_eq!(
            parse(
                &b"{\n\"choices\":[{\"message\":{\"content\":\"OK\"}}]}"[..],
                false,
                |_| Ok(())
            )
            .unwrap()
            .text,
            "OK"
        );
        assert!(parse(&b"data: {}\n"[..], false, |_| Ok(())).is_err());
    }
    #[test]
    fn transient_only() {
        for status in [429, 502, 503, 504, 400, 401, 500] {
            assert_eq!(
                retryable(&HttpError {
                    status,
                    body: String::new()
                }),
                matches!(status, 429 | 502 | 503 | 504)
            );
        }
        assert!(retryable(&error("Connection reset by peer")));
        assert!(!retryable(&error("invalid model")));
    }

    #[test]
    fn retries_before_first_delta_and_streams_before_done() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (release, wait) = mpsc::channel();
        let server = std::thread::spawn(move || {
            for status in [429, 503, 200] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&socket);
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(len) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = len.trim().parse().unwrap();
                    }
                }
                let mut buf = vec![0; size];
                reader.read_exact(&mut buf).unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&buf).unwrap()["stream"],
                    true
                );
                if status != 200 {
                    write!(socket,"HTTP/1.1 {status} Busy\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    continue;
                }
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {{\"choices\":[{{\"delta\":{{\"content\":\"Oi\"}}}}]}}\n\n").unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                write!(socket, "data: [DONE]\n\n").unwrap();
            }
        });
        let (tx, rx) = mpsc::channel();
        let client = std::thread::spawn(move || {
            request(
                http::agent(5).post(&format!("http://{addr}")),
                json!({}),
                &tx,
                &Arc::default(),
            )
        });
        for _ in 0..2 {
            assert!(matches!(
                rx.recv_timeout(Duration::from_secs(5)),
                Ok(Event::Progress(_))
            ));
        }
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(5)),Ok(Event::TextDelta(t)) if t=="Oi")
        );
        release.send(()).unwrap();
        assert_eq!(client.join().unwrap().unwrap().text, "Oi");
        server.join().unwrap();
    }
}
