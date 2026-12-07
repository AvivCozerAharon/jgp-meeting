//! Perguntas sobre as reuniões: sobre todas (com fontes citadas), sobre uma reunião salva e
//! sobre a reunião em andamento. Todas aceitam receitas ("/objecoes") e usam a memória.

use serde::Serialize;
use tauri::State;

use crate::ai;
use crate::commands::{summary_credentials_pub, AppState};
use crate::memory;
use crate::storage::{self, Meeting, TranscriptSegment};

/// Limite de texto mandado à IA na pergunta global (~12k tokens).
const MAX_CONTEXT_CHARS: usize = 48_000;
const MAX_MEETINGS: usize = 8;
const EXCERPTS_PER_MEETING: usize = 4;

#[derive(Debug, Serialize, Clone)]
pub struct AskSource {
    /// Número citado na resposta ([n])
    pub n: usize,
    pub meeting_id: String,
    pub title: String,
    pub date: String,
    /// Onde o trecho começa (None = resumo da reunião)
    pub timestamp_ms: Option<u64>,
    pub excerpt: String,
}

#[derive(Debug, Serialize)]
pub struct AskAnswer {
    pub answer: String,
    pub sources: Vec<AskSource>,
}

fn credentials() -> Result<(storage::AppSettings, String, &'static str), String> {
    let settings = storage::load_settings().unwrap_or_default();
    let (key, endpoint) = summary_credentials_pub(&settings);
    if key.is_empty() {
        return Err("Configure a chave da IA de resumos.".into());
    }
    Ok((settings, key, endpoint))
}

/// Minúsculas e sem acento (busca tolerante).
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

const STOPWORDS: &[&str] = &[
    "que", "qual", "quais", "quem", "como", "onde", "quando", "sobre", "para", "com", "das", "dos", "uma",
    "um", "por", "nas", "nos", "pela", "pelo", "este", "esta", "esse", "essa", "isso", "foi", "ser", "tem",
    "teve", "disse", "falou", "falamos", "reuniao", "reunioes", "cliente", "clientes", "ultima", "ultimo",
    "mais", "muito", "ainda", "entre", "depois", "antes", "todas", "todos", "algum", "alguma",
];

fn question_words(q: &str) -> Vec<String> {
    fold(q)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4 && !STOPWORDS.contains(w))
        .map(String::from)
        .collect()
}

fn count(hay: &str, term: &str) -> usize {
    if term.is_empty() { 0 } else { hay.matches(term).count() }
}

fn speaker_name(s: &TranscriptSegment) -> String {
    if s.source == "mic" {
        "Eu".into()
    } else {
        s.speaker.clone().filter(|x| !x.trim().is_empty()).unwrap_or_else(|| "Outros".into())
    }
}

fn fmt_ts(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Pontua a reunião pelos termos (título/cliente/participantes valem mais).
fn score(m: &Meeting, terms: &[String]) -> usize {
    let head = fold(&format!("{} {} {}", m.title, m.client_name.clone().unwrap_or_default(), m.participants.join(" ")));
    let body = fold(&format!(
        "{} {}",
        m.summary.as_ref().map(|s| s.summary.as_str()).unwrap_or(""),
        m.transcript
    ));
    terms.iter().map(|t| count(&head, t) * 8 + count(&body, t).min(6)).sum()
}

/// Trechos da reunião em volta dos termos: (timestamp do início, texto "[mm:ss] Nome: ...").
fn excerpts(m: &Meeting, terms: &[String]) -> Vec<(u64, String)> {
    let segs = m.segments.as_deref().unwrap_or(&[]);
    let mut hits: Vec<(usize, usize)> = segs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let t = fold(&s.text);
            (i, terms.iter().map(|term| count(&t, term)).sum::<usize>())
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let mut used: Vec<(usize, usize)> = Vec::new();
    let mut out = Vec::new();
    for (i, _) in hits {
        if out.len() >= EXCERPTS_PER_MEETING {
            break;
        }
        let (from, to) = (i.saturating_sub(2), (i + 3).min(segs.len()));
        if used.iter().any(|&(a, b)| from < b && a < to) {
            continue;
        }
        used.push((from, to));
        let text = segs[from..to]
            .iter()
            .map(|s| format!("[{}] {}: {}", fmt_ts(s.timestamp_ms), speaker_name(s), s.text.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        out.push((segs[from].timestamp_ms, text));
    }
    out.sort_by_key(|(ts, _)| *ts);
    out
}

fn load_all_meetings() -> Vec<Meeting> {
    storage::list_meetings()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| storage::load_meeting(&m.id).ok())
        .collect()
}

/// Pergunta sobre todas as reuniões. Responde citando [n]; `sources` traz cada número.
#[tauri::command]
pub async fn ask_all_meetings(question: String) -> Result<AskAnswer, String> {
    let (settings, key, endpoint) = credentials()?;
    let prompt = memory::expand_recipe(&question);
    if prompt.trim().is_empty() {
        return Err("Escreva a pergunta.".into());
    }

    let mut terms: Vec<String> = ai::search_terms(&prompt, &key, &settings.summary_model, endpoint)
        .await
        .unwrap_or_default()
        .iter()
        .map(|t| fold(t))
        .collect();
    terms.extend(question_words(&question));
    terms.sort();
    terms.dedup();

    let terms_b = terms.clone();
    let meetings = tauri::async_runtime::spawn_blocking(move || {
        let mut all: Vec<(usize, Meeting)> = load_all_meetings().into_iter().map(|m| (score(&m, &terms_b), m)).collect();
        // Com termos que batem: as mais pertinentes (desempate: mais recente); sem nada: as mais recentes
        if all.iter().any(|(s, _)| *s > 0) {
            all.retain(|(s, _)| *s > 0);
            all.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.started_at.cmp(&a.1.started_at)));
        } else {
            all.sort_by(|a, b| b.1.started_at.cmp(&a.1.started_at));
        }
        all.into_iter().take(MAX_MEETINGS).map(|(_, m)| m).collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())?;

    if meetings.is_empty() {
        return Ok(AskAnswer { answer: "Não há reuniões salvas ainda.".into(), sources: Vec::new() });
    }

    let mut sources: Vec<AskSource> = Vec::new();
    let mut block = String::new();
    'outer: for m in &meetings {
        let date = m.started_at.with_timezone(&chrono::Local).format("%d/%m/%Y").to_string();
        let mut items: Vec<(Option<u64>, String)> = Vec::new();
        if let Some(s) = m.summary.as_ref().filter(|s| !s.summary.trim().is_empty()) {
            items.push((None, s.summary.chars().take(1500).collect()));
        }
        items.extend(excerpts(m, &terms).into_iter().map(|(ts, t)| (Some(ts), t)));
        if items.is_empty() {
            items.push((Some(0), m.transcript.chars().take(1500).collect()));
        }
        for (ts, text) in items {
            let n = sources.len() + 1;
            let kind = if ts.is_none() { "resumo" } else { "trecho" };
            let entry = format!(
                "[{n}] {} — {date}{} ({kind})\n{text}\n\n",
                m.title,
                m.client_name.as_deref().map(|c| format!(" — cliente: {c}")).unwrap_or_default(),
            );
            if block.len() + entry.len() > MAX_CONTEXT_CHARS {
                break 'outer;
            }
            block.push_str(&entry);
            sources.push(AskSource {
                n,
                meeting_id: m.id.clone(),
                title: m.title.clone(),
                date: date.clone(),
                timestamp_ms: ts,
                excerpt: text.chars().take(400).collect(),
            });
        }
    }

    // Memória: fatos gerais + os dos assuntos que aparecem nas reuniões escolhidas
    let names = fold(&format!(
        "{} {question}",
        meetings
            .iter()
            .map(|m| format!("{} {} {}", m.title, m.client_name.clone().unwrap_or_default(), m.participants.join(" ")))
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let facts: Vec<memory::MemoryFact> = memory::load_facts()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.status == "active" && (f.subject.trim().is_empty() || names.contains(&fold(f.subject.trim()))))
        .collect();

    let answer = ai::answer_across_meetings(&prompt, &block, &memory::prompt_block(&facts), &key, &settings.summary_model, endpoint)
        .await
        .map_err(|e| format!("Erro ao responder: {e}"))?;
    Ok(AskAnswer { answer, sources })
}

/// Pergunta sobre uma reunião salva (aba "Perguntar" do Histórico).
pub async fn ask_saved_meeting(meeting_id: &str, question: &str, model: Option<String>) -> Result<String, String> {
    let (settings, key, endpoint) = credentials()?;
    let meeting = storage::load_meeting(meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    let transcript = match meeting.segments.as_deref().filter(|s| !s.is_empty()) {
        Some(segs) => ai::render_timed(segs),
        None => meeting.transcript.clone(),
    };
    if transcript.trim().is_empty() {
        return Err("Transcrição vazia — não é possível responder perguntas".into());
    }
    let model = model.unwrap_or(settings.summary_model.clone());
    ai::ask_meeting(&memory::expand_recipe(question), &transcript, &memory::prompt_block_for(&meeting), false, &key, &model, endpoint)
        .await
        .map_err(|e| format!("Erro ao responder pergunta: {e}"))
}

/// Pergunta sobre a reunião em andamento (painel da gravação).
#[tauri::command]
pub async fn ask_live(state: State<'_, AppState>, question: String) -> Result<String, String> {
    let (settings, key, endpoint) = credentials()?;
    let session = state.current_session();
    let segs = session.sorted_segments();
    if segs.is_empty() {
        return Err("Ainda não há fala transcrita.".into());
    }
    let meeting = state.current_meeting.lock().clone().unwrap_or_default();
    let mut ctx = meeting.clone();
    ctx.transcript = crate::commands::join_segments_pub(&segs);
    ai::ask_meeting(
        &memory::expand_recipe(&question),
        &ai::render_timed(&segs),
        &memory::prompt_block_for(&ctx),
        true,
        &key,
        &settings.summary_model,
        endpoint,
    )
    .await
    .map_err(|e| format!("Erro ao responder: {e}"))
}

/// Mapa (one-pager visual) da reunião; salvo em `meeting.visual`.
#[tauri::command]
pub async fn generate_meeting_visual(meeting_id: String) -> Result<serde_json::Value, String> {
    let (settings, key, endpoint) = credentials()?;
    let meeting = storage::load_meeting(&meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    let transcript = match meeting.segments.as_deref().filter(|s| !s.is_empty()) {
        Some(segs) => ai::render_timed(segs),
        None => meeting.transcript.clone(),
    };
    if transcript.trim().len() < 50 {
        return Err("Transcrição muito curta.".into());
    }
    let summary = meeting.summary.as_ref().map(|s| s.summary.clone()).unwrap_or_default();
    let visual = ai::generate_visual(&meeting.title, &transcript, &summary, &memory::prompt_block_for(&meeting), &key, &settings.summary_model, endpoint)
        .await
        .map_err(|e| format!("Erro ao gerar o mapa: {e}"))?;
    let to_save = visual.clone();
    storage::update_meeting(&meeting_id, move |m| m.visual = Some(to_save)).map_err(|e| format!("Erro ao salvar: {e}"))?;
    Ok(visual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_and_words() {
        assert_eq!(fold("Régia AÇÃO"), "regia acao");
        assert_eq!(question_words("O que a Fundação disse sobre crédito?"), vec!["fundacao", "credito"]);
    }
}
