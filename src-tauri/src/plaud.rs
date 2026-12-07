//! Conexão com o Plaud pelo MCP oficial (https://mcp.plaud.ai) — o mesmo caminho que o
//! Claude/ChatGPT usam ao "conectar o Plaud". O app se registra como cliente OAuth
//! ("JGP Meeting", registro dinâmico), o usuário autoriza no navegador e o app passa a
//! ler as gravações: lista, transcrição (com falantes) e resumo.
//!
//! A cada 10 min (e no "Sincronizar agora"), gravações novas viram reuniões no Histórico,
//! vinculadas à reunião da agenda do mesmo horário, com o nosso resumo e o rascunho no JGRC.
//!
//! Exige conta Plaud com aparelho vinculado (regra do Plaud). Estado em plaud.json
//! (tokens criptografados com DPAPI). As primeiras respostas brutas ficam em plaud_debug/
//! para ajustar o formato se o Plaud mudar algo.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::storage::{self, Meeting, TranscriptSegment};

const BASE: &str = "https://mcp.plaud.ai";
const REDIRECT_URI: &str = "http://localhost:8199/auth/callback";
const CALLBACK_PORT: u16 = 8199;
const SCOPE: &str = "files-all file-sources file-notes file-audio";
const SYNC_EVERY: Duration = Duration::from_secs(10 * 60);
/// Na primeira sincronização, traz as gravações dos últimos dias
const INITIAL_DAYS: i64 = 7;

// ─── Estado ──────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
struct PlaudState {
    client_id: Option<String>,
    /// Criptografados (crypto::encrypt_string)
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    /// epoch ms
    expires_at: Option<i64>,
    account: Option<String>,
    connected_at: Option<DateTime<Utc>>,
    last_sync: Option<DateTime<Utc>>,
    last_error: Option<String>,
    /// file_id do Plaud → id da reunião
    #[serde(default)]
    synced: HashMap<String, String>,
}

static STATE_LOCK: parking_lot::Mutex<()> = parking_lot::const_mutex(());
static SYNC_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn state_path() -> Result<PathBuf> {
    Ok(storage::app_data_dir()?.join("plaud.json"))
}

fn load_state() -> PlaudState {
    state_path()
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn update_state(f: impl FnOnce(&mut PlaudState)) -> Result<PlaudState> {
    let _g = STATE_LOCK.lock();
    let mut st = load_state();
    f(&mut st);
    storage::atomic_write(&state_path()?, serde_json::to_string_pretty(&st)?.as_bytes())?;
    Ok(st)
}

fn connected(st: &PlaudState) -> bool {
    !st.access_token.is_empty() && st.client_id.is_some()
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_default()
}

// ─── OAuth ───────────────────────────────────────────────────────────────────

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn random_token() -> String {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    b64url(&bytes)
}

fn pkce_challenge(verifier: &str) -> String {
    use sha2::{Digest, Sha256};
    b64url(&Sha256::digest(verifier.as_bytes()))
}

/// Registro dinâmico do cliente (RFC 7591), uma vez por instalação.
async fn ensure_client_id() -> Result<String> {
    if let Some(id) = load_state().client_id {
        return Ok(id);
    }
    let resp = http()
        .post(format!("{BASE}/register"))
        .json(&json!({
            "client_name": "JGP Meeting",
            "redirect_uris": [REDIRECT_URI],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        }))
        .send()
        .await
        .context("Falha ao falar com o Plaud")?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    let id = body["client_id"].as_str().filter(|s| !s.is_empty());
    match id {
        Some(id) if status.is_success() => {
            let id = id.to_string();
            let saved = id.clone();
            update_state(move |s| s.client_id = Some(saved))?;
            Ok(id)
        }
        _ => bail!("Plaud recusou o registro do app ({status}): {body}"),
    }
}

fn save_tokens(body: &Value, keep_refresh: Option<&str>) -> Result<()> {
    let access = body["access_token"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("Plaud não devolveu o acesso: {body}"))?;
    let refresh = body["refresh_token"].as_str().map(String::from).or(keep_refresh.map(String::from)).unwrap_or_default();
    let expires_at = body["expires_in"].as_i64().map(|s| Utc::now().timestamp_millis() + s * 1000);
    let enc_access = crate::crypto::encrypt_string(access).map_err(|e| anyhow!(e))?;
    let enc_refresh = crate::crypto::encrypt_string(&refresh).map_err(|e| anyhow!(e))?;
    update_state(move |s| {
        s.access_token = enc_access;
        s.refresh_token = enc_refresh;
        s.expires_at = expires_at;
        s.last_error = None;
    })?;
    Ok(())
}

/// Espera o navegador voltar em http://localhost:8199/auth/callback e devolve (code, state).
async fn wait_for_callback() -> Result<(String, String)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // "localhost" pode resolver para IPv4 ou IPv6: escuta nos dois
    let v4 = TcpListener::bind(("127.0.0.1", CALLBACK_PORT)).await;
    let v6 = TcpListener::bind(("::1", CALLBACK_PORT)).await;
    if v4.is_err() && v6.is_err() {
        bail!("A porta {CALLBACK_PORT} está ocupada (outro login do Plaud aberto?). Feche e tente de novo.");
    }
    let accept = async {
        loop {
            let conn = tokio::select! {
                Ok((s, _)) = async { match &v4 { Ok(l) => l.accept().await, Err(_) => std::future::pending().await } } => s,
                Ok((s, _)) = async { match &v6 { Ok(l) => l.accept().await, Err(_) => std::future::pending().await } } => s,
                else => continue,
            };
            let mut stream = conn;
            let mut buf = vec![0u8; 8192];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            if !path.starts_with("/auth/callback") {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                continue;
            }
            let url = reqwest::Url::parse(&format!("http://localhost{path}"))?;
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let ok = q.contains_key("code");
            let msg = if ok {
                "<h2>JGP Meeting conectado ao Plaud</h2><p>Pode fechar esta janela e voltar ao app.</p>"
            } else {
                "<h2>Não foi possível conectar</h2><p>Volte ao JGP Meeting e tente de novo.</p>"
            };
            let html = format!("<!doctype html><meta charset=utf-8><body style=\"font-family:system-ui;padding:40px\">{msg}</body>");
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
            let _ = stream.write_all(resp.as_bytes()).await;
            if let Some(err) = q.get("error") {
                bail!("Plaud recusou: {err} {}", q.get("error_description").cloned().unwrap_or_default());
            }
            return Ok::<_, anyhow::Error>((q.get("code").cloned().unwrap_or_default(), q.get("state").cloned().unwrap_or_default()));
        }
    };
    tokio::time::timeout(Duration::from_secs(5 * 60), accept)
        .await
        .map_err(|_| anyhow!("Tempo esgotado esperando a autorização no navegador."))?
}

async fn connect_flow() -> Result<String> {
    let client_id = ensure_client_id().await?;
    let verifier = random_token();
    let state = random_token();
    let mut url = reqwest::Url::parse(&format!("{BASE}/authorize"))?;
    url.query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", REDIRECT_URI)
        .append_pair("response_type", "code")
        .append_pair("code_challenge", &pkce_challenge(&verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("scope", SCOPE)
        .append_pair("resource", &format!("{BASE}/mcp"));

    let waiter = tokio::spawn(wait_for_callback());
    tokio::time::sleep(Duration::from_millis(200)).await;
    open::that(url.as_str()).context("Não foi possível abrir o navegador")?;
    let (code, got_state) = waiter.await.map_err(|e| anyhow!(e))??;
    if code.is_empty() || got_state != state {
        bail!("Resposta de autorização inválida — tente de novo.");
    }

    let resp = http()
        .post(format!("{BASE}/token"))
        .header("Accept", "application/json")
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT_URI),
            ("client_id", client_id.as_str()),
            ("code_verifier", verifier.as_str()),
            ("resource", &format!("{BASE}/mcp")),
        ])
        .send()
        .await?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!("Plaud recusou o acesso ({status}): {body}");
    }
    save_tokens(&body, None)?;

    // Nome da conta (só para mostrar)
    let mut mcp = Mcp::new(&access_token().await?);
    mcp.initialize().await?;
    let user = mcp.call_tool("get_current_user", json!({})).await.unwrap_or(Value::Null);
    let account = ["nickname", "name", "email", "user_name"]
        .iter()
        .find_map(|k| user.get(*k).and_then(|v| v.as_str()).or_else(|| user["user"].get(*k).and_then(|v| v.as_str())))
        .map(String::from);
    let acc = account.clone();
    update_state(move |s| {
        s.account = acc;
        s.connected_at = Some(Utc::now());
    })?;
    Ok(account.unwrap_or_else(|| "conta Plaud".into()))
}

/// Acesso válido (renova pelo refresh token quando está para vencer).
async fn access_token() -> Result<String> {
    let st = load_state();
    if !connected(&st) {
        bail!("Plaud não conectado.");
    }
    let access = crate::crypto::decrypt_string(&st.access_token).map_err(|e| anyhow!(e))?;
    let fresh = st.expires_at.map(|e| e - 60_000 > Utc::now().timestamp_millis()).unwrap_or(true);
    if fresh {
        return Ok(access);
    }
    let refresh = crate::crypto::decrypt_string(&st.refresh_token).map_err(|e| anyhow!(e))?;
    if refresh.is_empty() {
        bail!("Acesso ao Plaud expirou — conecte de novo.");
    }
    let resp = http()
        .post(format!("{BASE}/token"))
        .header("Accept", "application/json")
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", st.client_id.as_deref().unwrap_or("")),
            ("resource", &format!("{BASE}/mcp")),
        ])
        .send()
        .await?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        if status.as_u16() == 400 || status.as_u16() == 401 {
            let _ = update_state(|s| {
                s.access_token.clear();
                s.refresh_token.clear();
                s.last_error = Some("Acesso ao Plaud expirou — conecte de novo.".into());
            });
        }
        bail!("Plaud recusou a renovação do acesso ({status}).");
    }
    save_tokens(&body, Some(&refresh))?;
    Ok(body["access_token"].as_str().unwrap_or_default().to_string())
}

// ─── Cliente MCP (Streamable HTTP) ───────────────────────────────────────────

struct Mcp {
    token: String,
    session: Option<String>,
    next_id: u64,
    client: reqwest::Client,
}

impl Mcp {
    fn new(token: &str) -> Self {
        Self { token: token.to_string(), session: None, next_id: 1, client: http() }
    }

    async fn post(&mut self, body: &Value) -> Result<Option<Value>> {
        let mut req = self
            .client
            .post(format!("{BASE}/mcp"))
            .bearer_auth(&self.token)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18")
            .json(body);
        if let Some(s) = &self.session {
            req = req.header("Mcp-Session-Id", s);
        }
        let resp = req.send().await.context("Falha ao falar com o Plaud")?;
        if let Some(s) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            self.session = Some(s.to_string());
        }
        let status = resp.status();
        if status.as_u16() == 401 {
            bail!("Acesso ao Plaud negado (401) — conecte de novo.");
        }
        if status.as_u16() == 202 || body.get("id").is_none() {
            return Ok(None);
        }
        let is_sse = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|c| c.contains("text/event-stream"))
            .unwrap_or(false);
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("Plaud respondeu {status}: {}", text.chars().take(300).collect::<String>());
        }
        let id = body["id"].clone();
        let msg = if is_sse {
            text.lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
                .find(|v| v["id"] == id)
                .ok_or_else(|| anyhow!("Resposta do Plaud sem o resultado esperado"))?
        } else {
            serde_json::from_str::<Value>(&text)?
        };
        if let Some(err) = msg.get("error") {
            bail!("Plaud: {}", err["message"].as_str().unwrap_or(&err.to_string()));
        }
        Ok(Some(msg["result"].clone()))
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        Ok(self.post(&body).await?.unwrap_or(Value::Null))
    }

    async fn initialize(&mut self) -> Result<()> {
        self.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "JGP Meeting", "version": env!("CARGO_PKG_VERSION") }
            }),
        )
        .await?;
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let _ = self.post(&note).await;
        Ok(())
    }

    async fn tool_names(&mut self) -> Vec<String> {
        self.rpc("tools/list", json!({}))
            .await
            .ok()
            .and_then(|r| r["tools"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|t| t["name"].as_str().map(String::from))
            .collect()
    }

    /// Resultado estruturado da ferramenta (ou o JSON/texto do primeiro bloco de texto).
    async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let r = self.rpc("tools/call", json!({ "name": name, "arguments": args })).await?;
        let text: String = r["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["type"] == "text")
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if r["isError"].as_bool().unwrap_or(false) {
            bail!("{name}: {}", text.chars().take(300).collect::<String>());
        }
        if let Some(s) = r.get("structuredContent").filter(|v| !v.is_null()) {
            return Ok(s.clone());
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}

// ─── Leitura tolerante do formato ────────────────────────────────────────────

fn first_str(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(|x| match x {
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }))
}

fn first_array(v: &Value, keys: &[&str]) -> Vec<Value> {
    if let Some(a) = v.as_array() {
        return a.clone();
    }
    keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_array()).cloned()).unwrap_or_default()
}

/// Data: epoch (s ou ms) ou texto (RFC 3339 / "AAAA-MM-DD HH:MM:SS", tratado como UTC).
fn parse_time(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::Number(n) => {
            let x = n.as_f64()?;
            let ms = if x > 1e12 { x } else { x * 1000.0 };
            Utc.timestamp_millis_opt(ms as i64).single()
        }
        Value::String(s) => {
            if let Ok(n) = s.trim().parse::<f64>() {
                return parse_time(&json!(n));
            }
            DateTime::parse_from_rfc3339(s)
                .map(|d| d.with_timezone(&Utc))
                .ok()
                .or_else(|| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok().map(|n| Utc.from_utc_datetime(&n)))
        }
        _ => None,
    }
}

fn time_field(v: &Value, keys: &[&str]) -> Option<DateTime<Utc>> {
    keys.iter().find_map(|k| v.get(*k).and_then(parse_time))
}

/// Instante de uma fala, em ms desde o início. Chave com "ms" → ms; número com fração → segundos;
/// inteiro → ms (formato do Plaud); "hh:mm:ss" → texto.
fn offset_ms(item: &Value) -> u64 {
    for k in ["start_ms", "start_time_ms", "begin_ms"] {
        if let Some(n) = item.get(k).and_then(|v| v.as_f64()) {
            return n as u64;
        }
    }
    for k in ["start_time", "start", "begin_time", "startTime", "offset", "timestamp"] {
        match item.get(k) {
            Some(Value::Number(n)) => {
                let x = n.as_f64().unwrap_or(0.0);
                return if n.is_f64() && x.fract() != 0.0 { (x * 1000.0) as u64 } else { x as u64 };
            }
            Some(Value::String(s)) => {
                let parts: Vec<f64> = s.split(':').filter_map(|p| p.trim().parse().ok()).collect();
                if !parts.is_empty() {
                    let secs = parts.iter().fold(0.0, |acc, p| acc * 60.0 + p);
                    return (secs * 1000.0) as u64;
                }
            }
            _ => {}
        }
    }
    0
}

/// Transcrição em texto puro: "[00:01:23] Nome: fala" ou "Nome: fala" por linha.
fn segments_from_text(text: &str) -> Vec<TranscriptSegment> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (ts, rest) = match line.strip_prefix('[').and_then(|l| l.split_once(']')) {
            Some((t, r)) => (offset_ms(&json!({ "start": t })), r.trim()),
            None => (out.last().map(|s: &TranscriptSegment| s.timestamp_ms).unwrap_or(0), line),
        };
        let (speaker, said) = match rest.split_once(':') {
            Some((who, said)) if who.chars().count() <= 40 && !who.contains('.') => (Some(who.trim().to_string()), said.trim()),
            _ => (None, rest),
        };
        if !said.is_empty() {
            out.push(TranscriptSegment { source: "system".into(), timestamp_ms: ts, text: said.to_string(), speaker });
        }
    }
    out
}

fn segments_from_items(items: &[Value]) -> Vec<TranscriptSegment> {
    items
        .iter()
        .filter_map(|it| {
            let text = first_str(it, &["content", "text", "sentence", "transcript", "words"])?;
            let speaker = first_str(it, &["speaker", "speaker_name", "original_speaker", "speaker_label", "role"]);
            Some(TranscriptSegment { source: "system".into(), timestamp_ms: offset_ms(it), text, speaker })
        })
        .collect()
}

// ─── Leitura de uma gravação ─────────────────────────────────────────────────

struct Recording {
    id: String,
    title: String,
    started_at: Option<DateTime<Utc>>,
    duration_secs: Option<u64>,
}

fn recording_from(v: &Value) -> Option<Recording> {
    let id = first_str(v, &["file_id", "id", "fileId"])?;
    let title = first_str(v, &["name", "filename", "file_name", "title"]).unwrap_or_else(|| "Gravação Plaud".into());
    let started_at = time_field(v, &["start_at", "start_time", "record_time", "created_at_show", "created_at", "create_time"]);
    let duration_secs = ["duration", "duration_ms", "duration_seconds"].iter().find_map(|k| {
        let n = v.get(*k)?.as_f64()?;
        Some(if k.ends_with("ms") || n > 50_000.0 { (n / 1000.0) as u64 } else { n as u64 })
    });
    Some(Recording { id, title, started_at, duration_secs })
}

/// Lê todas as páginas de um conteúdo (V2 read_content ou legado get_transcript/get_note).
async fn read_all(mcp: &mut Mcp, tool: &str, base_args: Value, max_pages: usize) -> Result<(Vec<Value>, String, Value)> {
    let mut items = Vec::new();
    let mut text = String::new();
    let mut first = Value::Null;
    let mut cursor: Option<String> = None;
    for _ in 0..max_pages {
        let mut args = base_args.clone();
        if let Some(c) = &cursor {
            args["cursor"] = json!(c);
        }
        let page = mcp.call_tool(tool, args).await?;
        if first.is_null() {
            first = page.clone();
        }
        items.extend(first_array(&page, &["items", "segments", "marks"]));
        if let Some(t) = page.get("text").and_then(|t| t.as_str()) {
            text.push_str(t);
        } else if let Value::String(s) = &page {
            text.push_str(s);
        }
        cursor = page.get("next_cursor").and_then(|c| c.as_str()).map(String::from);
        let complete = page.get("complete").and_then(|c| c.as_bool()).unwrap_or(cursor.is_none());
        if complete || cursor.is_none() {
            break;
        }
    }
    Ok((items, text, first))
}

/// Transcrição e resumo de uma gravação. None = ainda não transcrita no Plaud.
async fn fetch_content(mcp: &mut Mcp, tools: &[String], file_id: &str, debug: &mut Value) -> Result<Option<(Vec<TranscriptSegment>, String)>> {
    let has = |t: &str| tools.iter().any(|x| x == t);
    let mut segments = Vec::new();
    let mut summary = String::new();

    if has("get_recording") && has("read_content") {
        let rec = mcp.call_tool("get_recording", json!({ "file_id": file_id })).await?;
        debug["get_recording"] = rec.clone();
        let contents = first_array(&rec, &["contents", "content_list"]);
        let pick = |kinds: &[&str]| {
            contents
                .iter()
                .find(|c| {
                    let t = c["content_type"].as_str().or(c["type"].as_str()).unwrap_or("").to_uppercase();
                    kinds.contains(&t.as_str()) && c["availability"].as_str() != Some("unsupported")
                })
                .cloned()
        };
        let locate = |c: &Value| {
            let mut a = json!({ "file_id": file_id });
            match c["content_id"].as_str() {
                Some(id) => a["content_id"] = json!(id),
                None => a["object_id"] = c["object_id"].clone(),
            }
            a
        };
        if let Some(c) = pick(&["TRANSCRIPT", "POLISHED_TRANSCRIPT"]) {
            let mut args = locate(&c);
            args["limit"] = json!(500);
            let (items, text, first) = read_all(mcp, "read_content", args, 40).await?;
            debug["transcript_first_page"] = first;
            segments = if items.is_empty() { segments_from_text(&text) } else { segments_from_items(&items) };
        }
        if let Some(c) = pick(&["SUMMARY"]) {
            let mut args = locate(&c);
            args["limit"] = json!(16000);
            if let Ok((_, text, _)) = read_all(mcp, "read_content", args, 5).await {
                summary = text;
            }
        }
    } else {
        // Ferramentas antigas
        let (items, text, first) =
            read_all(mcp, "get_transcript", json!({ "file_id": file_id, "block": "transaction", "limit": 500 }), 40).await?;
        debug["transcript_first_page"] = first;
        segments = if items.is_empty() { segments_from_text(&text) } else { segments_from_items(&items) };
        if let Ok((_, text, _)) = read_all(mcp, "get_note", json!({ "file_id": file_id, "note_index": 0, "limit": 16000 }), 5).await {
            summary = text;
        }
    }

    segments.retain(|s| !s.text.trim().is_empty());
    if segments.is_empty() {
        return Ok(None);
    }
    segments.sort_by_key(|s| s.timestamp_ms);
    Ok(Some((segments, summary)))
}

fn save_debug(file_id: &str, value: &Value) {
    let Ok(dir) = storage::app_data_dir().map(|d| d.join("plaud_debug")) else { return };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    // Só as primeiras (bastam para ver o formato)
    if fs::read_dir(&dir).map(|r| r.count()).unwrap_or(0) >= 5 {
        return;
    }
    let safe: String = file_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    let _ = fs::write(dir.join(format!("{safe}.json")), serde_json::to_string_pretty(value).unwrap_or_default());
}

// ─── Sincronização ───────────────────────────────────────────────────────────

/// Traz as gravações novas do Plaud. Devolve quantas viraram reunião.
pub async fn sync(app: &AppHandle) -> Result<usize> {
    let _guard = SYNC_LOCK.lock().await;
    let st = load_state();
    if !connected(&st) {
        return Ok(0);
    }
    let result = sync_inner(app, &st).await;
    let err = result.as_ref().err().map(|e| e.to_string());
    let _ = update_state(|s| {
        s.last_sync = Some(Utc::now());
        s.last_error = err;
    });
    result
}

async fn sync_inner(app: &AppHandle, st: &PlaudState) -> Result<usize> {
    let mut mcp = Mcp::new(&access_token().await?);
    mcp.initialize().await?;
    let tools = mcp.tool_names().await;
    let since = st.connected_at.unwrap_or_else(Utc::now) - chrono::Duration::days(INITIAL_DAYS);

    let listing = if tools.iter().any(|t| t == "list_recordings") {
        mcp.call_tool("list_recordings", json!({ "limit": 50, "start_date": since.timestamp_millis() })).await?
    } else {
        mcp.call_tool("list_files", json!({ "page": 1, "page_size": 50 })).await?
    };
    let recordings: Vec<Recording> = first_array(&listing, &["items", "recordings", "data", "files", "list"])
        .iter()
        .filter_map(recording_from)
        .filter(|r| r.started_at.map(|d| d >= since).unwrap_or(true))
        .collect();

    let mut imported = 0;
    for rec in recordings {
        if st.synced.contains_key(&rec.id) || load_state().synced.contains_key(&rec.id) {
            continue;
        }
        let mut debug = json!({ "listing_item": listing_item(&listing, &rec.id) });
        let content = fetch_content(&mut mcp, &tools, &rec.id, &mut debug).await;
        save_debug(&rec.id, &debug);
        let (segments, plaud_summary) = match content {
            Ok(Some(c)) => c,
            Ok(None) => continue, // ainda processando no Plaud: tenta na próxima
            Err(e) => {
                log::warn!("Plaud: gravação {} não lida: {e}", rec.id);
                continue;
            }
        };
        let meeting_id = create_meeting(&rec, segments, &plaud_summary)?;
        let fid = rec.id.clone();
        let mid = meeting_id.clone();
        update_state(move |s| {
            s.synced.insert(fid, mid);
        })?;
        imported += 1;
        let _ = app.emit("plaud-synced", json!({ "meeting_id": meeting_id, "title": rec.title }));

        // Agenda → nosso resumo (Memória, modelos, ações) → rascunho no JGRC
        crate::commands::auto_link_calendar(&meeting_id).await;
        crate::commands::summarize_and_draft(app, &meeting_id).await;
        // Sem IA configurada: fica o resumo do Plaud
        if !plaud_summary.trim().is_empty() {
            let text = plaud_summary.clone();
            let _ = storage::update_meeting(&meeting_id, move |m| {
                if m.summary.is_none() {
                    m.summary = Some(crate::ai::MeetingSummary { summary: text, ..Default::default() });
                }
            });
        }
    }
    Ok(imported)
}

fn listing_item(listing: &Value, id: &str) -> Value {
    first_array(listing, &["items", "recordings", "data", "files", "list"])
        .into_iter()
        .find(|v| first_str(v, &["file_id", "id", "fileId"]).as_deref() == Some(id))
        .unwrap_or(Value::Null)
}

fn create_meeting(rec: &Recording, segments: Vec<TranscriptSegment>, _plaud_summary: &str) -> Result<String> {
    let settings = storage::load_settings().unwrap_or_default();
    let mut m = Meeting::new();
    m.title = rec.title.clone();
    if let Some(d) = rec.started_at {
        m.started_at = d;
    }
    let last_ms = segments.last().map(|s| s.timestamp_ms).unwrap_or(0);
    m.duration_secs = rec.duration_secs.unwrap_or(last_ms / 1000 + 5);
    m.ended_at = Some(m.started_at + chrono::Duration::seconds(m.duration_secs as i64));
    m.meeting_type = Some(settings.default_meeting_type.clone());
    let rules = crate::corrections::parse(&settings.transcript_corrections);
    let segments: Vec<TranscriptSegment> = segments
        .into_iter()
        .map(|mut s| {
            s.text = crate::corrections::apply(&s.text, &rules);
            s
        })
        .collect();
    m.transcript = segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
    m.segments = Some(segments);
    m.final_pass = Some("plaud".into());
    storage::save_meeting(&m).context("Erro ao salvar a reunião")?;
    Ok(m.id)
}

/// Sincroniza a cada 10 min enquanto conectado.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(45)).await;
        loop {
            if connected(&load_state()) {
                match sync(&app).await {
                    Ok(n) if n > 0 => log::info!("Plaud: {n} gravação(ões) nova(s)"),
                    Ok(_) => {}
                    Err(e) => log::warn!("Plaud: sincronização falhou: {e}"),
                }
            }
            tokio::time::sleep(SYNC_EVERY).await;
        }
    });
}

// ─── Comandos ────────────────────────────────────────────────────────────────

#[derive(Serialize)]
pub struct PlaudStatus {
    connected: bool,
    account: Option<String>,
    last_sync: Option<DateTime<Utc>>,
    last_error: Option<String>,
    imported: usize,
}

#[tauri::command]
pub fn plaud_status() -> PlaudStatus {
    let st = load_state();
    PlaudStatus {
        connected: connected(&st),
        account: st.account.clone(),
        last_sync: st.last_sync,
        last_error: st.last_error.clone(),
        imported: st.synced.len(),
    }
}

/// Abre o navegador para autorizar; volta quando conectado (ou erro).
#[tauri::command]
pub async fn plaud_connect(app: AppHandle) -> Result<String, String> {
    let account = connect_flow().await.map_err(|e| {
        let msg = e.to_string();
        let _ = update_state(|s| s.last_error = Some(msg.clone()));
        msg
    })?;
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = sync(&app2).await;
        let _ = app2.emit("plaud-sync-done", ());
    });
    Ok(account)
}

#[tauri::command]
pub async fn plaud_disconnect() -> Result<(), String> {
    let st = load_state();
    // Revoga no Plaud (melhor esforço)
    if let (Ok(token), Some(cid)) = (crate::crypto::decrypt_string(&st.refresh_token), st.client_id.clone()) {
        if !token.is_empty() {
            let _ = http()
                .post(format!("{BASE}/revoke"))
                .form(&[("token", token.as_str()), ("client_id", cid.as_str()), ("token_type_hint", "refresh_token")])
                .send()
                .await;
        }
    }
    update_state(|s| {
        s.access_token.clear();
        s.refresh_token.clear();
        s.expires_at = None;
        s.account = None;
        s.last_error = None;
    })
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn plaud_sync_now(app: AppHandle) -> Result<usize, String> {
    let n = sync(&app).await.map_err(|e| e.to_string())?;
    let _ = app.emit("plaud-sync-done", ());
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_items_and_text() {
        let items = vec![
            json!({ "start_time": 1500, "speaker": "Speaker 1", "content": "Bom dia" }),
            json!({ "start_time": 3.25, "speaker": "Speaker 2", "content": "Olá" }),
        ];
        let segs = segments_from_items(&items);
        assert_eq!(segs[0].timestamp_ms, 1500);
        assert_eq!(segs[1].timestamp_ms, 3250);
        assert_eq!(segs[1].speaker.as_deref(), Some("Speaker 2"));

        let segs = segments_from_text("[00:01:05] Ana: tudo bem\nsem falante aqui");
        assert_eq!(segs[0].timestamp_ms, 65_000);
        assert_eq!(segs[0].speaker.as_deref(), Some("Ana"));
        assert_eq!(segs[1].speaker, None);
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_time(&json!(1_700_000_000_000i64)).unwrap().timestamp(), 1_700_000_000);
        assert_eq!(parse_time(&json!(1_700_000_000)).unwrap().timestamp(), 1_700_000_000);
        assert!(parse_time(&json!("2026-12-07T14:00:00Z")).is_some());
        assert!(parse_time(&json!("2026-12-07 14:00:00")).is_some());
    }

    #[test]
    fn pkce_is_base64url_sha256() {
        // RFC 7636, apêndice B
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }
}
