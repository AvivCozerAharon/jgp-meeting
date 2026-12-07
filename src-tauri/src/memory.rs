//! Memória (fatos duradouros sobre clientes, pessoas e preferências) e Receitas (perguntas
//! salvas, usadas como /comando nos chats). Ficam em memory.json e recipes.json.
//!
//! A memória entra no resumo, no e-mail de follow-up e nas perguntas: os fatos "gerais" sempre,
//! os de um assunto (cliente/pessoa) só quando a reunião fala dele. Depois de cada resumo, a IA
//! sugere fatos novos — só valem depois que o usuário aprova.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::storage::{self, Meeting};

// ─── Memória ─────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MemoryFact {
    pub id: String,
    /// Sobre quem/o quê (cliente, pessoa, fundo); vazio = vale para tudo
    #[serde(default)]
    pub subject: String,
    pub text: String,
    /// "active" (entra nos prompts) ou "suggested" (aguardando aprovação)
    pub status: String,
    #[serde(default)]
    pub source_meeting_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

fn memory_path() -> Result<PathBuf> {
    Ok(storage::app_data_dir()?.join("memory.json"))
}

pub fn load_facts() -> Result<Vec<MemoryFact>> {
    let path = memory_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let json = fs::read_to_string(&path).context("Falha ao ler a memória")?;
    serde_json::from_str(&json).context("Falha ao parsear a memória")
}

fn save_facts(facts: &[MemoryFact]) -> Result<()> {
    let json = serde_json::to_string_pretty(facts)?;
    storage::atomic_write(&memory_path()?, json.as_bytes())
}

static MEMORY_LOCK: parking_lot::Mutex<()> = parking_lot::const_mutex(());

fn update_facts<R>(f: impl FnOnce(&mut Vec<MemoryFact>) -> R) -> Result<R> {
    let _guard = MEMORY_LOCK.lock();
    let mut facts = load_facts()?;
    let out = f(&mut facts);
    save_facts(&facts)?;
    Ok(out)
}

fn norm(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Fatos ativos que valem para esta reunião: os gerais + os cujo assunto aparece no título,
/// cliente, participantes ou transcrição.
pub fn relevant_facts(meeting: &Meeting) -> Vec<MemoryFact> {
    let haystack = norm(&format!(
        "{} {} {} {}",
        meeting.title,
        meeting.client_name.clone().unwrap_or_default(),
        meeting.participants.join(" "),
        meeting.transcript,
    ));
    load_facts()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.status == "active")
        .filter(|f| f.subject.trim().is_empty() || haystack.contains(&norm(&f.subject)))
        .collect()
}

/// Bloco de texto para o system prompt (vazio se não houver fatos).
pub fn prompt_block(facts: &[MemoryFact]) -> String {
    if facts.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\n\nMEMÓRIA (fatos que o usuário confirmou sobre clientes, pessoas e preferências — use como \
        contexto; não repita no texto se não for relevante):\n",
    );
    for f in facts {
        if f.subject.trim().is_empty() {
            out.push_str(&format!("- {}\n", f.text.trim()));
        } else {
            out.push_str(&format!("- [{}] {}\n", f.subject.trim(), f.text.trim()));
        }
    }
    out
}

/// Atalho: bloco de memória para uma reunião salva.
pub fn prompt_block_for(meeting: &Meeting) -> String {
    prompt_block(&relevant_facts(meeting))
}

/// Guarda sugestões vindas da IA, sem repetir fatos que já existem.
pub fn add_suggestions(meeting_id: &str, items: Vec<(String, String)>) -> Result<usize> {
    update_facts(|facts| {
        let mut added = 0;
        for (subject, text) in items {
            let text = text.trim().to_string();
            if text.is_empty() || facts.iter().any(|f| norm(&f.text) == norm(&text)) {
                continue;
            }
            facts.push(MemoryFact {
                id: Uuid::new_v4().to_string(),
                subject: subject.trim().to_string(),
                text,
                status: "suggested".into(),
                source_meeting_id: Some(meeting_id.to_string()),
                created_at: Utc::now(),
            });
            added += 1;
        }
        added
    })
}

/// Depois do resumo: a IA sugere fatos duradouros (aguardam aprovação na tela Memória).
pub async fn suggest_from_meeting(meeting_id: &str) -> Result<usize> {
    let settings = storage::load_settings().unwrap_or_default();
    if !settings.memory_suggestions {
        return Ok(0);
    }
    let (api_key, endpoint) = crate::commands::summary_credentials_pub(&settings);
    if api_key.is_empty() {
        return Ok(0);
    }
    let meeting = storage::load_meeting(meeting_id)?;
    let summary = meeting.summary.as_ref().map(|s| s.summary.clone()).unwrap_or_default();
    if summary.trim().is_empty() {
        return Ok(0);
    }
    let known: Vec<String> = load_facts()?.into_iter().map(|f| format!("[{}] {}", f.subject, f.text)).collect();
    let items = crate::ai::extract_memory_facts(
        &meeting.title,
        meeting.client_name.as_deref().unwrap_or(""),
        &summary,
        &known,
        &api_key,
        &settings.summary_model,
        endpoint,
    )
    .await?;
    add_suggestions(meeting_id, items)
}

// ─── Comandos: Memória ───────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_memory() -> Result<Vec<MemoryFact>, String> {
    let mut facts = load_facts().map_err(|e| e.to_string())?;
    facts.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(facts)
}

/// Cria (id vazio) ou altera um fato. Fato criado à mão já nasce ativo.
#[tauri::command]
pub async fn save_memory_fact(id: Option<String>, subject: String, text: String, status: Option<String>) -> Result<(), String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Escreva o fato.".into());
    }
    update_facts(|facts| match id.as_deref().and_then(|id| facts.iter_mut().find(|f| f.id == id)) {
        Some(f) => {
            f.subject = subject.trim().to_string();
            f.text = text;
            if let Some(s) = status {
                f.status = s;
            }
        }
        None => facts.push(MemoryFact {
            id: Uuid::new_v4().to_string(),
            subject: subject.trim().to_string(),
            text,
            status: status.unwrap_or_else(|| "active".into()),
            source_meeting_id: None,
            created_at: Utc::now(),
        }),
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_memory_fact(id: String) -> Result<(), String> {
    update_facts(|facts| facts.retain(|f| f.id != id)).map_err(|e| e.to_string())
}

/// Pede sugestões de memória para uma reunião já resumida (botão no Histórico).
#[tauri::command]
pub async fn suggest_memory_from_meeting(meeting_id: String) -> Result<usize, String> {
    suggest_from_meeting(&meeting_id).await.map_err(|e| format!("Erro ao sugerir memória: {e}"))
}

// ─── Receitas ────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Recipe {
    pub id: String,
    /// Atalho sem a barra (ex.: "objecoes")
    pub command: String,
    pub name: String,
    pub prompt: String,
}

fn recipe(command: &str, name: &str, prompt: &str) -> Recipe {
    Recipe { id: command.into(), command: command.into(), name: name.into(), prompt: prompt.into() }
}

fn default_recipes() -> Vec<Recipe> {
    vec![
        recipe("objecoes", "Objeções", "Liste as objeções e preocupações levantadas pelo cliente, com quem levantou, o contexto e como respondemos (ou se ficou sem resposta)."),
        recipe("proximos", "Próximos passos", "Liste os próximos passos combinados: o que, quem faz e prazo. Separe o que é nosso do que é do cliente."),
        recipe("promessas", "Promessas", "Liste tudo que alguém da JGP prometeu enviar, verificar ou fazer (\"te mando\", \"vou verificar\", \"volto com\"), com o trecho onde foi dito."),
        recipe("ddq", "Perguntas de due diligence", "Liste as perguntas de due diligence feitas (equipe, processo, risco, compliance, operacional, ESG), a resposta dada e as que ficaram pendentes."),
        recipe("concorrentes", "Concorrentes citados", "Liste gestoras e fundos concorrentes mencionados, em que contexto e o que foi dito sobre eles."),
        recipe("gestor", "Resumo para o gestor", "Escreva um resumo de 5 linhas para o gestor do fundo: quem é o cliente, o que quer, o interesse no fundo, a principal objeção e o próximo passo."),
        recipe("mudou", "O que mudou", "Compare com as reuniões anteriores com o mesmo cliente: o que mudou na posição, no interesse, nas objeções e nas pessoas envolvidas?"),
    ]
}

fn recipes_path() -> Result<PathBuf> {
    Ok(storage::app_data_dir()?.join("recipes.json"))
}

pub fn load_recipes() -> Result<Vec<Recipe>> {
    let path = recipes_path()?;
    if !path.exists() {
        return Ok(default_recipes());
    }
    let json = fs::read_to_string(&path).context("Falha ao ler as receitas")?;
    serde_json::from_str(&json).context("Falha ao parsear as receitas")
}

#[tauri::command]
pub async fn get_recipes() -> Result<Vec<Recipe>, String> {
    load_recipes().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_recipes(recipes: Vec<Recipe>) -> Result<(), String> {
    let clean: Vec<Recipe> = recipes
        .into_iter()
        .map(|mut r| {
            r.command = r.command.trim().trim_start_matches('/').to_lowercase().replace(' ', "-");
            r
        })
        .filter(|r| !r.command.is_empty() && !r.prompt.trim().is_empty())
        .collect();
    let json = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    storage::atomic_write(&recipes_path().map_err(|e| e.to_string())?, json.as_bytes()).map_err(|e| e.to_string())
}

/// Troca "/comando resto" pelo prompt da receita (+ resto como complemento).
pub fn expand_recipe(question: &str) -> String {
    let q = question.trim();
    let Some(rest) = q.strip_prefix('/') else { return q.to_string() };
    let (cmd, extra) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    match load_recipes().unwrap_or_default().into_iter().find(|r| r.command.eq_ignore_ascii_case(cmd)) {
        Some(r) if extra.trim().is_empty() => r.prompt,
        Some(r) => format!("{}\n\nComplemento: {}", r.prompt, extra.trim()),
        None => q.to_string(),
    }
}
