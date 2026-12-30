//! Talking to the AI the person chose: OpenAI-style chat completions or the
//! Anthropic Messages API. Both are turned into the same `Reply`.

mod stream;
use crate::agent::{Event, Msg, ToolCall};
use std::sync::{atomic::AtomicBool, mpsc::Sender, Arc};
use crate::http::{self, HttpError};
use crate::storage::ApiFormat;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct AiConfig {
    pub format: ApiFormat,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub effort: String,
    pub max_tokens: u32,
    pub cli_id: String,
}

pub struct ToolDef {
    pub name: &'static str,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    /// True when the answer was cut off by the token limit.
    pub truncated: bool,
}

fn base(cfg: &AiConfig) -> String {
    cfg.base_url.trim().trim_end_matches('/').to_string()
}

fn anthropic_url(cfg: &AiConfig, tail: &str) -> String {
    let b = base(cfg);
    if b.ends_with("/v1") {
        format!("{b}/{tail}")
    } else {
        format!("{b}/v1/{tail}")
    }
}

pub fn chat(cfg: &AiConfig, system: &str, msgs: &[Msg], tools: &[ToolDef]) -> Result<Reply, String> {
    chat_live(cfg,system,msgs,tools,&std::sync::mpsc::channel().0,&Arc::default())
}

pub fn chat_live(cfg: &AiConfig, system: &str, msgs: &[Msg], tools: &[ToolDef], tx:&Sender<Event>, abort:&Arc<AtomicBool>) -> Result<Reply,String> {
    crate::storage::validate_api_key(&cfg.api_key)?;
    match cfg.format {
        ApiFormat::Cli => crate::cli::chat_cli(cfg, system, msgs, tools, tx, abort),
        ApiFormat::OpenAi => chat_openai(cfg, system, msgs, tools, tx, abort).map_err(|e| friendly_error(cfg, &e)),
        ApiFormat::Anthropic => chat_anthropic(cfg, system, msgs, tools, tx, abort).map_err(|e| friendly_error(cfg, &e)),
    }
}

fn chat_openai(cfg: &AiConfig, system: &str, msgs: &[Msg], tools: &[ToolDef], tx:&Sender<Event>, abort:&Arc<AtomicBool>) -> Result<Reply, HttpError> {
    let mut messages = vec![json!({"role": "system", "content": system})];
    for m in msgs {
        match m {
            Msg::User(t) => messages.push(json!({"role": "user", "content": t})),
            Msg::UserWithImages { text, images } => {
                let mut parts: Vec<Value> = vec![json!({"type": "text", "text": if text.is_empty() { "Analise esta imagem." } else { text.as_str() }})];
                for img in images {
                    if let Some((mime, b64)) = crate::storage::encode_image_for_ai(std::path::Path::new(&img.path)) {
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": {"url": format!("data:{mime};base64,{b64}")}
                        }));
                    }
                }
                messages.push(json!({"role": "user", "content": parts}));
            }
            Msg::Assistant { text, tool_calls } => {
                let mut o = json!({"role": "assistant"});
                if tool_calls.is_empty() {
                    o["content"] = json!(text);
                } else {
                    o["content"] = if text.is_empty() { Value::Null } else { json!(text) };
                    o["tool_calls"] = Value::Array(
                        tool_calls
                            .iter()
                            .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}}))
                            .collect(),
                    );
                }
                messages.push(o);
            }
            Msg::ToolResult { id, name, content } => {
                messages.push(json!({"role": "tool", "tool_call_id": id, "name": name, "content": content}))
            }
        }
    }
    let tool_list: Vec<Value> = tools
        .iter()
        .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
        .collect();
    let mut body = json!({"model": cfg.model.trim(), "messages": messages});
    if !tool_list.is_empty() {
        body["tools"] = Value::Array(tool_list);
        body["tool_choice"] = json!("auto");
    }
    let url = format!("{}/chat/completions", base(cfg));
    let mut req = http::agent(600).post(&url).set("Content-Type", "application/json");
    if !cfg.api_key.trim().is_empty() {
        req = req.set("Authorization", &format!("Bearer {}", cfg.api_key.trim()));
    }
    if url.contains("openrouter.ai") {
        req = req.set("X-Title", "Packpilot");
    }
    stream::request(req,body,tx,abort)
}

fn parse_openai(resp: Value)->Result<Reply,HttpError>{
    if let Some(err) = resp.get("error") {
        return Err(HttpError { status: 0, body: err.to_string() });
    }
    let choice = resp["choices"].get(0).cloned().unwrap_or(Value::Null);
    let message = &choice["message"];
    let mut reply = Reply::default();
    reply.text = match &message["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(""),
        _ => String::new(),
    };
    reply.text = strip_think(&reply.text);
    if let Some(calls) = message["tool_calls"].as_array() {
        for (i, c) in calls.iter().enumerate() {
            let name = c["function"]["name"].as_str().unwrap_or("").to_string();
            let raw = &c["function"]["arguments"];
            let args = match raw {
                Value::String(s) if s.trim().is_empty() => json!({}),
                Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|e| {
                    crate::health::lenient_json(s).unwrap_or_else(|| json!({"__invalid_json": s, "__error": e.to_string()}))
                }),
                Value::Object(_) => raw.clone(),
                _ => json!({}),
            };
            let id = c["id"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| format!("call_{}_{}", i, crate::storage::now_secs()));
            reply.tool_calls.push(ToolCall { id, name, args });
        }
    }
    reply.truncated = choice["finish_reason"].as_str() == Some("length");
    Ok(reply)
}

/// Local reasoning models sometimes put their thinking in <think> tags.
fn strip_think(text: &str) -> String {
    let mut s = text.to_string();
    while let (Some(a), Some(b)) = (s.find("<think>"), s.find("</think>")) {
        if b < a {
            break;
        }
        s.replace_range(a..b + "</think>".len(), "");
    }
    s.trim().to_string()
}

fn chat_anthropic(cfg: &AiConfig, system: &str, msgs: &[Msg], tools: &[ToolDef], tx:&Sender<Event>, abort:&Arc<AtomicBool>) -> Result<Reply, HttpError> {
    // Anthropic wants strictly alternating user/assistant turns; tool results ride in user turns.
    let mut turns: Vec<(String, Vec<Value>)> = Vec::new();
    let push = |role: &str, block: Value, turns: &mut Vec<(String, Vec<Value>)>| {
        if let Some(last) = turns.last_mut() {
            if last.0 == role {
                last.1.push(block);
                return;
            }
        }
        turns.push((role.to_string(), vec![block]));
    };
    for m in msgs {
        match m {
            Msg::User(t) => push("user", json!({"type": "text", "text": if t.is_empty() { " " } else { t }}), &mut turns),
            Msg::UserWithImages { text, images } => {
                for img in images {
                    if let Some((mime, b64)) = crate::storage::encode_image_for_ai(std::path::Path::new(&img.path)) {
                        push(
                            "user",
                            json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": mime,
                                    "data": b64
                                }
                            }),
                            &mut turns,
                        );
                    }
                }
                push("user", json!({"type": "text", "text": if text.is_empty() { "Analise esta imagem." } else { text.as_str() }}), &mut turns);
            }
            Msg::Assistant { text, tool_calls } => {
                if !text.is_empty() || tool_calls.is_empty() {
                    let t = if text.is_empty() { "…" } else { text.as_str() };
                    push("assistant", json!({"type": "text", "text": t}), &mut turns);
                }
                for c in tool_calls {
                    let input = if c.args.is_object() { c.args.clone() } else { json!({}) };
                    push("assistant", json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input}), &mut turns);
                }
            }
            Msg::ToolResult { id, content, .. } => {
                push("user", json!({"type": "tool_result", "tool_use_id": id, "content": content}), &mut turns)
            }
        }
    }
    let messages: Vec<Value> = turns.into_iter().map(|(role, blocks)| json!({"role": role, "content": blocks})).collect();
    let tool_list: Vec<Value> = tools.iter().map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema})).collect();
    let max_tokens = if cfg.max_tokens == 0 { 16384 } else { cfg.max_tokens };
    let mut body = json!({"model": cfg.model.trim(), "max_tokens": max_tokens, "system": system, "messages": messages});
    if !tool_list.is_empty() {
        body["tools"] = Value::Array(tool_list);
    }
    let req = http::agent(600)
        .post(&anthropic_url(cfg, "messages"))
        .set("Content-Type", "application/json")
        .set("x-api-key", cfg.api_key.trim())
        .set("anthropic-version", "2023-06-01");
    stream::request(req,body,tx,abort)
}

fn parse_anthropic(resp:Value)->Result<Reply,HttpError>{
    if let Some(err)=resp.get("error"){return Err(HttpError{status:0,body:err.to_string()});}
    let mut reply = Reply::default();
    if let Some(blocks) = resp["content"].as_array() {
        for b in blocks {
            match b["type"].as_str() {
                Some("text") => reply.text.push_str(b["text"].as_str().unwrap_or("")),
                Some("tool_use") => reply.tool_calls.push(ToolCall {
                    id: b["id"].as_str().unwrap_or("").to_string(),
                    name: b["name"].as_str().unwrap_or("").to_string(),
                    args: b["input"].clone(),
                }),
                _ => {}
            }
        }
    }
    reply.truncated = resp["stop_reason"].as_str() == Some("max_tokens");
    Ok(reply)
}

/// The model names the service offers, for the picker in Settings.
pub fn list_models(cfg: &AiConfig) -> Result<Vec<String>, String> {
    crate::storage::validate_api_key(&cfg.api_key)?;
    if cfg.format == ApiFormat::Cli {
        return Ok(crate::cli::cli_spec(&cfg.cli_id)
            .map(|s| s.suggested_models.iter().filter(|m| !m.is_empty()).map(|m| m.to_string()).collect())
            .unwrap_or_default());
    }
    let result = match cfg.format {
        ApiFormat::Cli => unreachable!(),
        ApiFormat::OpenAi => {
            let mut req = http::agent(60).get(&format!("{}/models", base(cfg)));
            if !cfg.api_key.trim().is_empty() {
                req = req.set("Authorization", &format!("Bearer {}", cfg.api_key.trim()));
            }
            req.call().map_err(http::from_ureq)
        }
        ApiFormat::Anthropic => http::agent(60)
            .get(&format!("{}?limit=1000", anthropic_url(cfg, "models")))
            .set("x-api-key", cfg.api_key.trim())
            .set("anthropic-version", "2023-06-01")
            .call()
            .map_err(http::from_ureq),
    };
    let resp = result.map_err(|e| friendly_error(cfg, &e))?;
    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
    Ok(model_names(&v))
}

fn model_names(v:&Value)->Vec<String>{
    let mut names: Vec<String> = v["data"]
        .as_array()
        .or_else(|| v["models"].as_array())
        .map(|a| a.iter().filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str().or_else(||m["model"].as_str())).map(|s| s.trim_start_matches("models/").to_string())).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}

pub fn local_models(provider:&str,url:&str,key:&str)->Result<Vec<String>,String>{
    crate::storage::validate_api_key(key)?;
    let host=url.trim().trim_end_matches('/').trim_end_matches("/v1");
    let timeout=std::time::Duration::from_secs(2);
    let client=ureq::AgentBuilder::new().timeout_connect(timeout).timeout_read(timeout).timeout(timeout).build();
    let get=|path:&str|->Result<Vec<String>,String>{
        let mut req=client.get(&format!("{host}{path}"));
        if !key.trim().is_empty(){req=req.set("Authorization",&format!("Bearer {}",key.trim()));}
        let data:Value=req.call().map_err(|_|"Não consegui conectar. Verifique se o servidor está ligado.")?.into_json().map_err(|_|"Resposta inválida do servidor local.")?;
        Ok(model_names(&data))
    };
    if provider=="ollama"{
        if let Ok(names)=get("/api/tags"){if !names.is_empty(){return Ok(names);}}
    }
    get("/v1/models")
}

#[test]
fn local_model_lists(){
    assert_eq!(model_names(&json!({"models":[{"name":"qwen:7b"},{"model":"qwen:7b"}]})),["qwen:7b"]);
    assert_eq!(model_names(&json!({"data":[{"id":"local/model"}]})),["local/model"]);
}

/// Turn an HTTP failure into a sentence a player understands.
pub fn friendly_error(cfg: &AiConfig, e: &HttpError) -> String {
    let detail = e.body.chars().take(400).collect::<String>();
    match e.status {
        0 if cfg.base_url.contains("localhost") || cfg.base_url.contains("127.0.0.1") => format!(
            "Não consegui falar com a IA local em {}. Ela está aberta? (Ollama ou o servidor do LM Studio precisam estar rodando.) Detalhe: {detail}",
            cfg.base_url
        ),
        0 => format!("Não consegui falar com a IA ({detail})."),
        401 | 403 => format!("A chave da API foi recusada. Confira a chave em Configurações. Detalhe: {detail}"),
        404 => format!("O serviço não encontrou o modelo \"{}\" ou o endereço está errado. Use \"Carregar modelos\" em Configurações. Detalhe: {detail}", cfg.model),
        402 => format!("O serviço da IA pede crédito/pagamento na sua conta deles. Detalhe: {detail}"),
        429 => format!("Muitas mensagens seguidas ou sem crédito na sua conta da IA. Espere um pouco e tente de novo. Detalhe: {detail}"),
        400 if detail.to_lowercase().contains("tool") => format!(
            "Esse modelo parece não aceitar ferramentas (tool calling), que o Packpilot precisa para instalar mods. Escolha outro modelo. Detalhe: {detail}"
        ),
        s => format!("A IA respondeu com erro {s}. Detalhe: {detail}"),
    }
}
