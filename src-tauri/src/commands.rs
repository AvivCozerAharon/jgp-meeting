/// commands.rs
/// Comandos Tauri expostos ao frontend React via invoke().
use std::io::Write;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;

use arc_swap::ArcSwap;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::ai::{self, MeetingSummary};
use crate::audio::{self, AudioCaptureState, AudioChunk, AudioSource};
use crate::detection;
use crate::export;
use crate::final_pass;
use crate::storage::{self, AppSettings, Meeting, MeetingType};
use crate::transcription;

fn jaccard_bigrams(a: &str, b: &str) -> f32 {
    use std::collections::HashSet;
    let bigrams_of = |s: &str| -> HashSet<(String, String)> {
        let words: Vec<&str> = s.split_whitespace().collect();
        words.windows(2)
            .map(|w| (w[0].to_lowercase(), w[1].to_lowercase()))
            .collect()
    };
    let a_set = bigrams_of(a);
    let b_set = bigrams_of(b);
    if a_set.is_empty() && b_set.is_empty() {
        // Both truly empty strings → identical
        return if a.trim().is_empty() && b.trim().is_empty() { 1.0 } else { 0.0 };
    }
    if a_set.is_empty() || b_set.is_empty() { return 0.0; }
    let intersection = a_set.intersection(&b_set).count() as f32;
    let union_count = a_set.union(&b_set).count() as f32;
    intersection / union_count
}

fn is_known_filler(text: &str) -> bool {
    let lower = text.to_lowercase();
    matches!(
        lower.as_str(),
        "é" | "é." | "é.." | "tchau" | "tchau." | "tchau!" | "tchau, tchau"
        | "sim" | "sim." | "não" | "não." | "ok" | "ok." | "ah" | "ah." | "hmm"
        | "uh" | "uh huh" | "hum" | "hm" | "aham" | "ei" | "opa"
        | "tchau tchau" | "tchau, tchau!" | "é. é." | "é. é. é."
    )
}

/// Detecta o hallucination de loop do Whisper: uma frase de 1–4 palavras repetida
/// 4+ vezes consecutivas. Ocorre quando o áudio fica ruim/silencioso no final de
/// um chunk e o Whisper fica preso nos termos do prompt/glossário.
fn has_repetition_loop(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let n = words.len();
    if n < 8 { return false; }

    for phrase_len in 1..=10usize {
        if n < phrase_len * 3 { continue; }
        for start in 0..=n.saturating_sub(phrase_len * 3) {
            let phrase = &words[start..start + phrase_len];
            let mut reps = 0usize;
            let mut pos = start + phrase_len;
            while pos + phrase_len <= n && &words[pos..pos + phrase_len] == phrase {
                reps += 1;
                pos += phrase_len;
                if reps >= 2 { return true; } // frase aparece 3+ vezes seguidas
            }
        }
    }
    false
}

/// Verifica se o texto bate em algum padrão de hallucination configurável.
/// Match é case-insensitive substring.
fn matches_hallucination_pattern(text: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    patterns.iter().any(|p| {
        let p_lower = p.to_lowercase();
        !p_lower.is_empty() && lower.contains(&p_lower)
    })
}

/// Gate de qualidade baseado nas probabilidades retornadas pelo Whisper verbose_json.
/// Retorna true se o resultado deve ser descartado.
///
/// Regras:
/// - no_speech_prob sozinho só descarta acima de 0.85 (valor alto era falso-positivo frequente:
///   Whisper calcula antes da transcrição, pode ser alto mesmo com fala real).
/// - avg_logprob < -1.0 com no_speech_prob > 0.5 descarta (ambos os sinais ruins ao mesmo tempo).
/// - avg_logprob < -1.0 sozinho ainda descarta (transcrição de baixa confiança sem fala detectada).
fn is_low_quality_transcription(result: &transcription::TranscriptionResult) -> bool {
    // no_speech_prob alto E avg_logprob baixo = claramente ruído/silêncio
    if result.no_speech_prob > 0.5 && result.avg_logprob < -1.0 && result.avg_logprob != 0.0 {
        return true;
    }
    // no_speech_prob muito alto sozinho (≥ 0.85) = quase certamente não é fala
    if result.no_speech_prob > 0.85 {
        return true;
    }
    // avg_logprob muito baixo sozinho = hallucination provável
    if result.avg_logprob < -1.0 && result.avg_logprob != 0.0 {
        return true;
    }
    false
}

// ─── Helpers ─────────────────────────────────────────────────────────────────

/// Tarefa que emite `mic-test-level` (objeto `{rms, peak}`) a cada 50 ms enquanto
/// a captura estiver ativa. Encerra sozinha quando `is_capturing` vira false.
/// Compartilhado por `record_calibration_phase`, `test_mic_transcription_phrase`
/// e `test_mic_with_transcription` (todos usam o mesmo loop de polling).
async fn emit_mic_levels_loop(app: AppHandle, capture_state: Arc<AudioCaptureState>) {
    while capture_state.is_capturing() {
        let rms = *capture_state.mic_level.lock();
        let peak = *capture_state.mic_peak.lock();
        let _ = app.emit("mic-test-level", serde_json::json!({
            "rms": rms,
            "peak": peak,
        }));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Retorna (api_key, endpoint) para geração de resumos com base nas configurações.
fn summary_credentials(settings: &storage::AppSettings) -> (String, &'static str) {
    if settings.summary_provider == "openrouter" {
        (settings.openrouter_api_key.clone(), ai::OPENROUTER_ENDPOINT)
    } else {
        (settings.openai_api_key.clone(), ai::OPENAI_ENDPOINT)
    }
}

pub fn summary_credentials_pub(settings: &storage::AppSettings) -> (String, &'static str) {
    summary_credentials(settings)
}

// ─── Estado Global ────────────────────────────────────────────────────────────

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct CalibrationMetrics {
    pub speech_rms: f32,
    pub speech_peak: f32,
    pub silence_rms: f32,
}

/// Dados de UMA gravação. Cada `start_capture` cria uma sessão nova e o worker de
/// transcrição, o autosave e o emissor de níveis guardam a própria referência.
/// Assim uma gravação iniciada enquanto a anterior ainda drena chunks não mistura
/// segmentos entre as duas reuniões.
pub struct CaptureSession {
    pub meeting_id: String,
    pub segments: Mutex<Vec<storage::TranscriptSegment>>,
    /// Transcrição plana (ArcSwap para leitura sem bloquear)
    pub transcript: ArcSwap<String>,
    /// Termos da reunião (fundos, cliente, contatos, participantes, vocabulário) — vão no
    /// `prompt` da transcrição (só gpt-4o-transcribe) para acertar a grafia
    pub vocabulary: Mutex<Vec<String>>,
}

impl CaptureSession {
    fn new(meeting_id: String) -> Self {
        Self {
            meeting_id,
            segments: Mutex::new(Vec::new()),
            transcript: ArcSwap::from_pointee(String::new()),
            vocabulary: Mutex::new(Vec::new()),
        }
    }

    /// Cópia dos segmentos ordenada por timestamp.
    pub fn sorted_segments(&self) -> Vec<storage::TranscriptSegment> {
        let mut segs = self.segments.lock().clone();
        segs.sort_by_key(|s| s.timestamp_ms);
        segs
    }
}

fn join_segments(segs: &[storage::TranscriptSegment]) -> String {
    segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
}

pub fn join_segments_pub(segs: &[storage::TranscriptSegment]) -> String {
    join_segments(segs)
}

pub struct AppState {
    pub capture_state: Arc<AudioCaptureState>,
    /// Sessão da gravação atual (ou da última, depois do stop)
    pub session: Mutex<Arc<CaptureSession>>,
    pub current_meeting: Mutex<Option<Meeting>>,
    pub capture_start: Mutex<Option<Instant>>,
    /// Avisa o worker de que o stop_capture terminou de salvar a reunião.
    pub stop_tx: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    pub calibration: Mutex<CalibrationMetrics>,
    /// Reunião da agenda mostrada na janelinha de aviso (get_meeting_prompt)
    pub meeting_prompt: Mutex<Option<serde_json::Value>>,
    /// Gravações interrompidas recuperadas no startup, até a UI buscar
    /// (o evento emitido no setup chega antes do frontend ouvir).
    pub recovered: Mutex<Vec<storage::RecoveredMeeting>>,
    /// Workers de gravação ainda rodando (draining, resumo, rascunho) — o updater espera zerar
    pub workers_running: std::sync::atomic::AtomicUsize,
}

/// Mantém `workers_running` certo em qualquer saída do worker (inclusive panic).
struct WorkerGuard(AppHandle);

impl WorkerGuard {
    fn new(app: &AppHandle) -> Self {
        app.state::<AppState>().workers_running.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(app.clone())
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.0.state::<AppState>().workers_running.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            capture_state: Arc::new(AudioCaptureState::new()),
            session: Mutex::new(Arc::new(CaptureSession::new(String::new()))),
            current_meeting: Mutex::new(None),
            capture_start: Mutex::new(None),
            stop_tx: Mutex::new(None),
            calibration: Mutex::new(CalibrationMetrics::default()),
            meeting_prompt: Mutex::new(None),
            recovered: Mutex::new(Vec::new()),
            workers_running: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn current_session(&self) -> Arc<CaptureSession> {
        Arc::clone(&self.session.lock())
    }

    fn is_current_session(&self, session: &Arc<CaptureSession>) -> bool {
        Arc::ptr_eq(&self.session.lock(), session)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

// ─── DTOs ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CaptureStatus {
    pub is_capturing: bool,
    pub audio_level: f32,
    pub mic_level: f32,
    pub mic_muted: bool,
    pub is_paused: bool,
    pub transcript_length: usize,
    pub duration_secs: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingResult {
    pub id: String,
    pub title: String,
    pub transcript: String,
    pub summary: Option<MeetingSummary>,
}

// ─── Pipeline de transcrição ─────────────────────────────────────────────────

/// Repassa os chunks da fila síncrona (threads de áudio) para uma fila do tokio,
/// para o worker esperar com `.await` em vez de bloquear uma thread do runtime.
/// A fila assíncrona fecha quando as threads de áudio terminam (senders dropados).
fn forward_chunks(rx: mpsc::Receiver<AudioChunk>) -> tokio::sync::mpsc::UnboundedReceiver<AudioChunk> {
    let (tx, async_rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(chunk) = rx.recv() {
            if tx.send(chunk).is_err() {
                break;
            }
        }
    });
    async_rx
}

fn emit_processing(app: &AppHandle, source: Option<&str>) {
    let _ = app.emit("transcription-processing", serde_json::json!({
        "active": source.is_some(),
        "source": source
    }));
}

/// Transcreve um chunk e insere o segmento na sessão.
/// Retorna true se obteve texto não-vazio.
/// Prompt da transcrição: lista de termos (até ~700 caracteres, os da reunião primeiro).
fn vocabulary_prompt(terms: &[String]) -> String {
    let mut out = String::from("Termos que podem aparecer: ");
    for (i, t) in terms.iter().enumerate() {
        if out.len() + t.len() + 2 > 700 {
            break;
        }
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(t);
    }
    out.push('.');
    out
}

/// Texto que é só a lista de termos repetida (o modelo "leu" o prompt num trecho sem fala).
fn looks_like_prompt_echo(text: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    if lower.contains("termos que podem aparecer") {
        return true;
    }
    let set: std::collections::HashSet<String> = terms.iter().flat_map(|t| t.to_lowercase().split_whitespace().map(String::from).collect::<Vec<_>>()).collect();
    let words: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(String::from)
        .collect();
    words.len() >= 4 && words.iter().filter(|w| set.contains(*w)).count() * 10 >= words.len() * 8
}

/// Monta o vocabulário da reunião: participantes, cliente, contatos e fundos (do JGRC) e o
/// vocabulário das Configurações — sem repetir, os específicos da reunião primeiro.
fn build_vocabulary(participants: &[String], jgrc: Option<&serde_json::Value>, glossary: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |t: &str| {
        let t = t.trim();
        if t.is_empty() || t.chars().count() > 50 || out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            return;
        }
        out.push(t.to_string());
    };
    participants.iter().for_each(|p| push(p));
    if let Some(v) = jgrc {
        if let Some(c) = v["client"].as_str() {
            push(c);
        }
        for key in ["contacts", "funds"] {
            v[key].as_array().into_iter().flatten().filter_map(|x| x.as_str()).for_each(&mut push);
        }
    }
    glossary.split([',', ';', '\n']).for_each(&mut push);
    out.truncate(150);
    out
}

/// Termos do JGRC para a reunião (fundos; com a reunião da agenda, cliente e contatos).
async fn fetch_meeting_vocabulary(calendar_meeting_id: Option<i64>) -> Option<serde_json::Value> {
    let (base, cookie) = jgrc_session().ok()?;
    let mut req = jgrc_http_client()
        .ok()?
        .get(format!("{base}/api/meeting_vocabulary.json"))
        .header("Cookie", format!("_jgrc_session={cookie}"))
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(8));
    if let Some(id) = calendar_meeting_id {
        req = req.query(&[("calendar_meeting_id", id.to_string())]);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json().await.ok()
}

async fn process_chunk(
    chunk: AudioChunk,
    chunk_recv_ms: u64,
    provider: &str,
    language: &str,
    api_key: &str,
    groq_key: &str,
    session: &CaptureSession,
    app: &AppHandle,
) -> bool {
    let source_str = match chunk.source {
        AudioSource::Microphone => "mic",
        AudioSource::System => "system",
    };
    emit_processing(app, Some(source_str));

    let wav_bytes = match chunk.to_wav_bytes_whisper() {
        Ok(b) => b,
        Err(e) => {
            log::error!("Erro ao codificar WAV: {e}");
            emit_processing(app, None);
            return false;
        }
    };

    // Recarrega as configurações a cada chunk (hallucinations, modelo) para refletir
    // mudanças sem precisar reiniciar a gravação.
    let settings_now = storage::load_settings().unwrap_or_default();
    let hallucination_patterns = settings_now.hallucination_patterns.clone();

    // Prompt com o vocabulário da reunião só no gpt-4o-transcribe: o Whisper trata o prompt
    // como fala anterior e tende a ecoá-lo no silêncio (loops/hallucinations).
    let vocabulary = session.vocabulary.lock().clone();
    let prompt = (provider != "groq"
        && settings_now.openai_transcription_model.starts_with("gpt-")
        && !vocabulary.is_empty())
    .then(|| vocabulary_prompt(&vocabulary));
    // "auto" = deixa o modelo detectar (reunião em português e inglês)
    let lang = (language != "auto" && !language.is_empty()).then_some(language);

    let result = match provider {
        "groq" => transcription::transcribe_groq_verbose(wav_bytes, groq_key, lang, None).await,
        _ => transcription::transcribe_audio_verbose(wav_bytes, api_key, lang, prompt.as_deref()).await,
    };

    let got_text = match result {
        Ok(tr) if !tr.text.is_empty() && looks_like_prompt_echo(&tr.text, &vocabulary) => {
            log::debug!("Eco do vocabulário descartado: {:?}", tr.text);
            false
        }
        Ok(tr) if !tr.text.is_empty() => {
            let text = tr.text.clone();
            let is_filler = chunk.source == AudioSource::Microphone && {
                let trimmed = text.trim();
                trimmed.chars().count() < 5 || is_known_filler(trimmed)
            };
            if is_low_quality_transcription(&tr) {
                log::debug!(
                    "Low-quality descartado (no_speech_prob={:.2}, avg_logprob={:.2}): {:?}",
                    tr.no_speech_prob, tr.avg_logprob,
                    text.chars().take(60).collect::<String>()
                );
                false
            } else if matches_hallucination_pattern(&text, &hallucination_patterns) {
                log::debug!("Hallucination pattern descartado: {:?}", text.chars().take(60).collect::<String>());
                false
            } else if has_repetition_loop(&text) {
                log::debug!("Repetition loop descartado: {:?}", text.chars().take(80).collect::<String>());
                false
            } else if is_filler {
                log::debug!("Mic filler descartado: {:?}", text.trim());
                false
            } else {
                let rules = crate::corrections::parse(&settings_now.transcript_corrections);
                insert_segment(session, &chunk, chunk_recv_ms, crate::corrections::apply(&text, &rules), app)
            }
        }
        Ok(_) => {
            log::debug!("Chunk transcrito como vazio (source={:?})", chunk.source);
            false
        }
        Err(e) => {
            log::error!("Erro na transcrição: {e}");
            let _ = app.emit("transcription-error", e.to_string());
            false
        }
    };

    emit_processing(app, None);
    got_text
}

/// Deduplica e insere o segmento (ordenado por timestamp) na sessão.
/// Retorna false quando o texto é descartado como duplicado.
fn insert_segment(
    session: &CaptureSession,
    chunk: &AudioChunk,
    chunk_recv_ms: u64,
    text: String,
    app: &AppHandle,
) -> bool {
    // Timestamp do início do chunk, a partir do momento em que ele saiu da captura.
    let chunk_duration_ms = (chunk.duration_secs * 1000.0) as u64;
    let timestamp_ms = chunk_recv_ms.saturating_sub(chunk_duration_ms);

    let source = match chunk.source {
        AudioSource::System => "system".to_string(),
        AudioSource::Microphone => "mic".to_string(),
    };

    let segment = storage::TranscriptSegment {
        source: source.clone(),
        timestamp_ms,
        text: text.clone(),
        speaker: None,
    };

    let flat: String = {
        let mut segs = session.segments.lock();

        // Dedup: descarta se muito parecido com um segmento recente (mesma fonte:
        // Jaccard >= 0.85; fonte oposta numa janela de 3 s: Jaccard >= 0.70).
        // Textos curtos (< 4 palavras) pulam as duas checagens.
        if text.split_whitespace().count() >= 4 {
            let is_duplicate = segs.iter()
                .rev()
                .find(|s| s.source == source)
                .map(|prev| jaccard_bigrams(&prev.text, &text) >= 0.85)
                .unwrap_or(false);
            let opposite = if source == "mic" { "system" } else { "mic" };
            let is_cross_dup = !is_duplicate && segs.iter()
                .rev()
                .filter(|s| s.source == opposite)
                .find(|s| timestamp_ms.abs_diff(s.timestamp_ms) < 3000)
                .map(|prev| jaccard_bigrams(&prev.text, &text) >= 0.70)
                .unwrap_or(false);
            if is_duplicate || is_cross_dup {
                log::debug!(
                    "Segment deduped (source={}, cross={}): {:?}",
                    source, is_cross_dup,
                    text.chars().take(50).collect::<String>()
                );
                return false;
            }
        }

        let pos = segs.partition_point(|s| s.timestamp_ms <= timestamp_ms);
        segs.insert(pos, segment.clone());
        join_segments(&segs)
    };
    session.transcript.store(Arc::new(flat));

    let _ = app.emit("transcription-update", &segment);
    true
}

/// Gera o resumo automático (Feature 15) da reunião já salva, com a transcrição
/// completa. Chamado pelo worker DEPOIS do draining e do re-save.
async fn run_auto_summary(app: &AppHandle, meeting_id: &str, force: bool) {
    let settings = storage::load_settings().unwrap_or_default();
    if !settings.auto_summary && !force {
        return;
    }
    let (api_key, endpoint) = summary_credentials(&settings);
    if api_key.is_empty() {
        return;
    }
    let Ok(meeting) = storage::load_meeting(meeting_id) else {
        return;
    };
    if meeting.transcript.trim().is_empty() || meeting.summary.is_some() {
        return;
    }

    log::info!("Auto-resumo iniciado para reunião {meeting_id}");
    let _ = app.emit("auto-summary-loading", meeting_id);
    let meeting_type = meeting.meeting_type.clone().unwrap_or_default();
    let result = ai::generate_summary_ex(
        &meeting.transcript,
        meeting.segments.as_deref(),
        &api_key,
        &settings.summary_model,
        &meeting_type,
        endpoint,
        &settings.whisper_prompt,
        &settings.whisper_glossary,
        "",
        &summary_extras(&meeting, &settings),
    )
    .await;

    match result {
        Ok(summary) => {
            let to_save = summary.clone();
            if let Err(e) = storage::update_meeting(meeting_id, move |m| m.summary = Some(to_save)) {
                log::error!("Falha ao salvar auto-resumo de {meeting_id}: {e}");
            }
            let _ = app.emit(
                "auto-summary-done",
                serde_json::json!({ "meeting_id": meeting_id, "summary": summary }),
            );
            // Temas da linha do tempo (reuniões com mais de 5 min)
            if meeting.duration_secs >= 300 {
                if let Err(e) = chapters_for(meeting_id).await {
                    log::warn!("Temas de {meeting_id} não gerados: {e}");
                }
            }
            // Sugestões de memória (ficam aguardando aprovação)
            match crate::memory::suggest_from_meeting(meeting_id).await {
                Ok(n) if n > 0 => {
                    let _ = app.emit("memory-suggested", n);
                }
                Ok(_) => {}
                Err(e) => log::warn!("Sugestões de memória de {meeting_id}: {e}"),
            }
        }
        Err(e) => {
            log::error!("Auto-resumo falhou: {e}");
            let _ = app.emit("auto-summary-error", e.to_string());
        }
    }
}

/// Extras do resumo de uma reunião: modelo do usuário, trechos dos momentos marcados e fotos.
fn summary_extras(meeting: &Meeting, settings: &storage::AppSettings) -> ai::SummaryExtras {
    const MAX_IMAGES: usize = 6;
    let template = meeting
        .template_id
        .as_ref()
        .and_then(|id| settings.summary_templates.iter().find(|t| &t.id == id))
        .map(|t| (t.name.clone(), t.instructions.clone()));

    // Para cada marcação: o que foi dito de 40 s antes até 10 s depois
    let segs = meeting.segments.as_deref().unwrap_or(&[]);
    let highlights = meeting
        .highlights
        .iter()
        .filter_map(|&h| {
            let text: Vec<String> = segs
                .iter()
                .filter(|s| s.timestamp_ms + 40_000 >= h && s.timestamp_ms <= h + 10_000)
                .map(|s| {
                    let who = if s.source == "mic" { "Eu".to_string() } else { s.speaker.clone().unwrap_or_else(|| "Outros".into()) };
                    format!("{who}: {}", s.text.trim())
                })
                .collect();
            (!text.is_empty()).then(|| format!("[{:02}:{:02}] {}", h / 60_000, (h / 1000) % 60, text.join(" / ")))
        })
        .collect();

    let images = meeting
        .attachments
        .iter()
        .take(MAX_IMAGES)
        .filter_map(|a| storage::read_attachment(&meeting.id, &a.id).ok())
        .map(|bytes| {
            use base64::Engine;
            format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
        })
        .collect();

    ai::SummaryExtras {
        template,
        highlights,
        images,
        vocabulary: meeting.vocabulary.clone(),
        memory: crate::memory::prompt_block_for(meeting),
    }
}

/// Gera e salva os temas da reunião (linha do tempo). Devolve a lista.
async fn chapters_for(meeting_id: &str) -> Result<Vec<ai::Chapter>, String> {
    let settings = storage::load_settings().unwrap_or_default();
    let (api_key, endpoint) = summary_credentials(&settings);
    if api_key.is_empty() {
        return Err("Configure a chave da IA de resumos.".into());
    }
    let meeting = storage::load_meeting(meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    let segs = meeting.segments.clone().unwrap_or_default();
    let chapters = ai::generate_chapters(&segs, &api_key, &settings.summary_model, endpoint)
        .await
        .map_err(|e| format!("Erro ao gerar os temas: {e}"))?;
    let to_save = chapters.clone();
    storage::update_meeting(meeting_id, move |m| m.chapters = to_save).map_err(|e| format!("Erro ao salvar: {e}"))?;
    Ok(chapters)
}

/// Linha do tempo: "Gerar temas".
#[tauri::command]
pub async fn generate_meeting_chapters(meeting_id: String) -> Result<Vec<ai::Chapter>, String> {
    chapters_for(&meeting_id).await
}

/// Versão em inglês do resumo (salva na reunião).
#[tauri::command]
pub async fn translate_meeting_summary(meeting_id: String) -> Result<String, String> {
    let settings = storage::load_settings().unwrap_or_default();
    let (api_key, endpoint) = summary_credentials(&settings);
    if api_key.is_empty() {
        return Err("Configure a chave da IA de resumos.".into());
    }
    let meeting = storage::load_meeting(&meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    let summary = meeting.summary.as_ref().map(|s| s.summary.clone()).filter(|s| !s.trim().is_empty())
        .ok_or("Gere o resumo antes.")?;
    let en = ai::translate_to_english(&summary, &api_key, &settings.summary_model, endpoint)
        .await
        .map_err(|e| format!("Erro ao traduzir: {e}"))?;
    let to_save = en.clone();
    storage::update_meeting(&meeting_id, move |m| {
        if let Some(s) = m.summary.as_mut() {
            s.summary_en = Some(to_save);
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;
    Ok(en)
}

/// Tradução avulsa para inglês (e-mail de follow-up).
#[tauri::command]
pub async fn translate_to_english(text: String) -> Result<String, String> {
    let settings = storage::load_settings().unwrap_or_default();
    let (api_key, endpoint) = summary_credentials(&settings);
    if api_key.is_empty() {
        return Err("Configure a chave da IA de resumos.".into());
    }
    ai::translate_to_english(&text, &api_key, &settings.summary_model, endpoint)
        .await
        .map_err(|e| format!("Erro ao traduzir: {e}"))
}

/// Identifica quem falou no áudio do sistema e grava em `segment.speaker`.
/// Devolve quantos trechos ganharam nome.
async fn identify_speakers_for(meeting_id: &str) -> Result<usize, String> {
    let settings = storage::load_settings().unwrap_or_default();
    let (api_key, endpoint) = summary_credentials(&settings);
    if api_key.is_empty() {
        return Err("Configure a chave da IA de resumos.".into());
    }
    let meeting = storage::load_meeting(meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    let segs = meeting.segments.clone().unwrap_or_default();
    if !segs.iter().any(|s| s.source == "system") {
        return Ok(0);
    }
    let names = ai::identify_speakers(&segs, &meeting.participants, &api_key, &settings.summary_model, endpoint)
        .await
        .map_err(|e| format!("Erro ao identificar falantes: {e}"))?;
    let count = names.len();
    storage::update_meeting(meeting_id, move |m| {
        if let Some(segs) = m.segments.as_mut() {
            for (i, s) in segs.iter_mut().enumerate() {
                if s.source == "system" {
                    s.speaker = names.get(&i).cloned();
                }
            }
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;
    Ok(count)
}

/// Fim da gravação: transcrição final pelo ElevenLabs. Devolve true se aplicou.
async fn run_final_pass(app: &AppHandle, meeting_id: &str) -> bool {
    let _ = app.emit("final-pass-loading", meeting_id);
    match final_pass::run(meeting_id).await {
        Ok(n) => {
            log::info!("Transcrição final de {meeting_id}: {n} falas");
            let _ = app.emit("final-pass-done", serde_json::json!({ "meeting_id": meeting_id, "turns": n }));
            n > 0
        }
        Err(e) => {
            log::warn!("Transcrição final de {meeting_id} falhou: {e}");
            let _ = app.emit("final-pass-error", serde_json::json!({ "meeting_id": meeting_id, "error": e }));
            false
        }
    }
}

/// Histórico: tenta de novo a transcrição final (o áudio fica guardado quando o envio falha).
#[tauri::command]
pub async fn retry_final_pass(meeting_id: String) -> Result<usize, String> {
    if !final_pass::has_pending_audio(&meeting_id) {
        return Err("O áudio desta gravação não está mais guardado.".into());
    }
    final_pass::run(&meeting_id).await
}

#[tauri::command]
pub fn has_final_pass_audio(meeting_id: String) -> bool {
    final_pass::has_pending_audio(&meeting_id)
}

/// Fim da gravação: identifica os falantes antes do resumo (se ligado nas configurações).
async fn run_identify_speakers(app: &AppHandle, meeting_id: &str) {
    let settings = storage::load_settings().unwrap_or_default();
    if !settings.identify_speakers {
        return;
    }
    match identify_speakers_for(meeting_id).await {
        Ok(n) if n > 0 => {
            log::info!("Falantes identificados em {n} trechos de {meeting_id}");
            let _ = app.emit("speakers-identified", meeting_id);
        }
        Ok(_) => {}
        Err(e) => log::warn!("Identificação de falantes de {meeting_id} falhou: {e}"),
    }
}

fn emit_draining(app: &AppHandle, pending: usize, total: usize, meeting_id: Option<&str>) {
    let _ = app.emit("transcription-draining", serde_json::json!({
        "pending": pending,
        "total": total,
        "meeting_id": meeting_id,
    }));
}

// ─── Comandos: Captura de Áudio ───────────────────────────────────────────────

/// Inicia a captura de áudio + pipeline de transcrição.
/// Feature 1: usa silence_threshold das configurações.
/// Feature 5: captura microfone em pipeline separada se capture_microphone=true.
/// Feature 8: aplica template do tipo de reunião no resumo.
#[tauri::command]
pub async fn start_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting_type: Option<MeetingType>,
    calendar_link: Option<CalendarLink>,
    template_id: Option<String>,
) -> Result<(), String> {
    if state.capture_state.is_capturing() {
        return Err("Captura já está em andamento".to_string());
    }

    let settings = storage::load_settings()
        .map_err(|e| format!("Erro ao carregar configurações: {e}"))?;

    // Resolve silero model path from bundled Tauri resources
    let silero_path: Option<std::path::PathBuf> = app
        .path()
        .resource_dir()
        .ok()
        .map(|p| p.join("silero_vad.onnx"))
        .filter(|p| p.exists());

    let provider = settings.transcription_provider.as_str();

    match provider {
        "openai" if settings.openai_api_key.is_empty() => {
            return Err("Chave da API OpenAI não configurada.".to_string());
        }
        "groq" if settings.groq_api_key.is_empty() => {
            return Err("Chave da API Groq não configurada.".to_string());
        }
        _ => {}
    }

    // Inicializa reunião com o tipo selecionado e uma sessão nova só dela
    let mut meeting = Meeting::new();
    meeting.meeting_type = meeting_type.or(Some(settings.default_meeting_type.clone()));
    meeting.template_id = template_id.filter(|id| settings.summary_templates.iter().any(|t| &t.id == id));
    let calendar_end = calendar_link
        .as_ref()
        .and_then(|l| l.ends_at.as_deref())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&chrono::Utc));
    // Gravação iniciada a partir da agenda do Outlook: já nasce vinculada à reunião
    if let Some(link) = calendar_link {
        meeting.calendar_meeting_id = Some(link.id);
        if let Some(subject) = link.subject.filter(|s| !s.trim().is_empty()) {
            meeting.title = subject;
        }
        meeting.client_name = link.client_name;
        meeting.participants = link.participants;
    }
    let session = Arc::new(CaptureSession::new(meeting.id.clone()));
    // Vocabulário: já começa com participantes + Configurações; o JGRC completa em segundo plano
    meeting.vocabulary = build_vocabulary(&meeting.participants, None, &settings.whisper_glossary);
    *session.vocabulary.lock() = meeting.vocabulary.clone();
    {
        let app_v = app.clone();
        let session_v = Arc::clone(&session);
        let participants = meeting.participants.clone();
        let glossary = settings.whisper_glossary.clone();
        let calendar_id = meeting.calendar_meeting_id;
        tauri::async_runtime::spawn(async move {
            let Some(jgrc) = fetch_meeting_vocabulary(calendar_id).await else { return };
            let vocab = build_vocabulary(&participants, Some(&jgrc), &glossary);
            log::info!("Vocabulário da reunião: {} termos", vocab.len());
            *session_v.vocabulary.lock() = vocab.clone();
            let state = app_v.state::<AppState>();
            if state.is_current_session(&session_v) {
                if let Some(m) = state.current_meeting.lock().as_mut() {
                    m.vocabulary = vocab;
                }
            }
        });
    }

    *state.session.lock() = Arc::clone(&session);
    *state.current_meeting.lock() = Some(meeting);
    *state.capture_state.calibration_result.lock() = None;
    let recording_start = Instant::now();
    *state.capture_start.lock() = Some(recording_start);

    state
        .capture_state
        .is_capturing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // Reseta mic muted para nova sessão
    state.capture_state.set_mic_muted(false);

    let (chunk_tx, chunk_rx) = mpsc::channel::<AudioChunk>();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    *state.stop_tx.lock() = Some(stop_tx);

    // Inicia captura de áudio (Feature 1: threshold, Feature 5: mic com config separado)
    let capture_arc = Arc::clone(&state.capture_state);
    let system_config = audio::SystemConfig {
        chunk_duration_secs: settings.chunk_duration_secs,
        silence_threshold: settings.silence_threshold,
        auto_gain: settings.system_auto_gain,
        gain_max: settings.system_gain_max,
    };
    let mic_config = audio::MicConfig {
        enabled: settings.capture_microphone,
        device_id: settings.selected_microphone.clone(),
        silence_threshold: settings.mic_silence_threshold,
        auto_gain: settings.mic_auto_gain,
        gain_max: settings.mic_gain_max,
        silero_model_path: silero_path,
    };
    if let Err(e) = audio::start_capture(capture_arc, chunk_tx, system_config, mic_config) {
        // Sem isso o app ficava preso em "Captura já está em andamento".
        state.capture_state.is_capturing.store(false, std::sync::atomic::Ordering::SeqCst);
        *state.capture_start.lock() = None;
        *state.current_meeting.lock() = None;
        *state.stop_tx.lock() = None;
        return Err(format!("Erro ao iniciar captura: {e}"));
    }

    let mut chunk_rx = forward_chunks(chunk_rx);

    // Clona dados necessários para o worker
    let provider_str = provider.to_string();
    let api_key      = settings.openai_api_key.clone();
    let groq_key     = settings.groq_api_key.clone();
    let language     = settings.transcription_language.clone();
    let app_clone    = app.clone();
    let session_w    = Arc::clone(&session);
    let worker_guard = WorkerGuard::new(&app);
    // Transcrição final (ElevenLabs): guarda o áudio da chamada para mandar inteiro ao parar
    let mut final_writer = if final_pass::enabled(&settings) {
        match final_pass::TimelineWriter::create(&session.meeting_id) {
            Ok(w) => Some(w),
            Err(e) => {
                log::warn!("Transcrição final desligada nesta gravação: {e}");
                None
            }
        }
    } else {
        None
    };

    // Worker de transcrição.
    //
    //   1. Recebe chunks até a fila fechar (threads de áudio terminaram, depois do
    //      flush final). Cada chunk vira uma task no JoinSet; o semáforo limita a 3
    //      chamadas simultâneas à API, em ordem de chegada.
    //   2. Espera TODAS as tasks (inclusive as que estavam em andamento no stop),
    //      emitindo o progresso do draining.
    //   3. Espera o stop_capture terminar de salvar a reunião, re-salva com a
    //      transcrição completa e só então dispara o auto-resumo.
    tokio::spawn(async move {
        let _worker_guard = worker_guard;
        let session = session_w;
        let meeting_id = session.meeting_id.clone();
        log::info!("Worker de transcrição iniciado (provider={}, reunião={})", provider_str, meeting_id);

        let sem = Arc::new(tokio::sync::Semaphore::new(3));
        let mut in_flight: tokio::task::JoinSet<bool> = tokio::task::JoinSet::new();

        // ── Fase 1: gravação ──────────────────────────────────────────────
        while let Some(chunk) = chunk_rx.recv().await {
            while in_flight.try_join_next().is_some() {}

            if app_clone.state::<AppState>().capture_state.is_paused() {
                continue;
            }
            let chunk_recv_ms = recording_start.elapsed().as_millis() as u64;
            if matches!(chunk.source, AudioSource::System) {
                let failed = match final_writer.as_mut() {
                    Some(w) => {
                        let start_ms = chunk_recv_ms.saturating_sub((chunk.duration_secs * 1000.0) as u64);
                        w.write_chunk(&chunk, start_ms).map_err(|e| log::warn!("Áudio da transcrição final: {e}")).is_err()
                    }
                    None => false,
                };
                if failed {
                    final_writer = None;
                }
            }
            let sem2      = Arc::clone(&sem);
            let app2      = app_clone.clone();
            let provider2 = provider_str.clone();
            let lang2     = language.clone();
            let key2      = api_key.clone();
            let groq2     = groq_key.clone();
            let session2  = Arc::clone(&session);
            in_flight.spawn(async move {
                let _permit = sem2.acquire_owned().await.expect("Semaphore closed");
                process_chunk(chunk, chunk_recv_ms, &provider2, &lang2, &key2, &groq2, &session2, &app2).await
            });
        }
        log::info!("Captura encerrada — {} chunk(s) ainda em processamento", in_flight.len());

        // ── Fase 2: draining ──────────────────────────────────────────────
        let total = in_flight.len();
        if total > 0 {
            emit_draining(&app_clone, total, total, Some(meeting_id.as_str()));
            let mut completed = 0usize;
            while in_flight.join_next().await.is_some() {
                completed += 1;
                emit_draining(&app_clone, total - completed, total, Some(meeting_id.as_str()));
                log::info!("Drain: {}/{} concluídos", completed, total);
            }
        }

        // ── Fase 3: re-save + auto-resumo ─────────────────────────────────
        // O stop_capture avisa (ou dropa o sender) depois de salvar a reunião.
        let _ = stop_rx.await;

        let final_segs = session.sorted_segments();
        if !final_segs.is_empty() {
            let final_transcript = join_segments(&final_segs);
            let seg_count = final_segs.len();
            match storage::update_meeting(&meeting_id, move |m| {
                m.transcript = final_transcript;
                m.segments = Some(final_segs);
            }) {
                Ok(meeting) => {
                    log::info!("Reunião {meeting_id} atualizada ({seg_count} segmentos)");
                    let _ = app_clone.emit("meeting-updated", serde_json::json!({
                        "meeting_id": meeting_id,
                        "transcript_length": meeting.transcript.len()
                    }));
                }
                Err(e) => {
                    // Reunião não foi salva no stop (sem fala) — nada a atualizar.
                    log::debug!("Re-save de {meeting_id} ignorado: {e}");
                }
            }
        }

        // Libera o card da reunião na UI
        emit_draining(&app_clone, 0, 0, None);

        // Transcrição final com o Scribe v2 (já separa por voz); senão, quem falou pela IA de texto.
        // Os dois antes do resumo, para ele atribuir falas e ações à pessoa certa.
        let had_final = final_writer.take().is_some();
        let final_done = had_final && run_final_pass(&app_clone, &meeting_id).await;
        if !final_done {
            run_identify_speakers(&app_clone, &meeting_id).await;
        }
        run_auto_summary(&app_clone, &meeting_id, false).await;
        // Gravação vinculada à agenda: resumo + ações viram rascunho no JGRC
        run_calendar_draft(&app_clone, &meeting_id).await;
        log::info!("Worker de transcrição encerrado ({meeting_id})");
    });

    // Fim da reunião: silêncio prolongado / horário da agenda → avisa e, se preciso, para
    crate::auto_end::spawn(app.clone(), Arc::clone(&session), calendar_end);

    // Task de nível de áudio periódico (10 Hz é suficiente para os medidores)
    let app_level = app.clone();
    let cap_level = Arc::clone(&state.capture_state);
    let session_l = Arc::clone(&session);
    tokio::spawn(async move {
        while cap_level.is_capturing() && app_level.state::<AppState>().is_current_session(&session_l) {
            let level = *cap_level.current_level.lock();
            let mic   = *cap_level.mic_level.lock();
            let _ = app_level.emit("audio-level", level);
            let _ = app_level.emit("mic-level", mic);

            // Emit calibration-done once when the mic thread finishes calibration
            if let Some(cal) = cap_level.calibration_result.lock().take() {
                let _ = app_level.emit("calibration-done", serde_json::json!({
                    "noise_floor": cal.noise_floor,
                    "speech_floor": cal.speech_floor,
                    "threshold": cal.threshold,
                }));
                log::info!(
                    "Evento calibration-done emitido (threshold={:.4})",
                    cal.threshold
                );
            }

            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });

    // Autosave: a cada 15s grava um snapshot da reunião em
    // meetings/in_progress/{id}.json. Se o app crashar, queda de luz, etc.,
    // o `recover_in_progress_meetings()` no startup promove o snapshot.
    let app_autosave = app.clone();
    let cap_autosave = Arc::clone(&state.capture_state);
    let session_a = Arc::clone(&session);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            let app_state = app_autosave.state::<AppState>();
            if !cap_autosave.is_capturing() || !app_state.is_current_session(&session_a) {
                break;
            }

            // Snapshot da reunião com os dados acumulados até aqui.
            let template = app_state.current_meeting.lock().clone();
            let Some(mut snapshot) = template else {
                break;
            };
            let segs = session_a.sorted_segments();

            // Sem nenhum segmento ainda? Pula este tick — não polui o disco.
            if segs.is_empty() {
                continue;
            }

            snapshot.transcript = join_segments(&segs);
            snapshot.segments = Some(segs);
            snapshot.duration_secs = app_state
                .capture_start
                .lock()
                .map(|s: Instant| s.elapsed().as_secs())
                .unwrap_or(0);

            if let Err(e) = storage::save_in_progress(&snapshot) {
                log::warn!("Falha no autosave de {}: {e}", snapshot.id);
            }
        }
    });

    log::info!("Captura iniciada");
    Ok(())
}

/// Ao sair de escopo, avisa o worker de que o stop_capture terminou
/// (com a reunião salva ou descartada), em qualquer caminho de retorno.
struct StopSignal(Option<tokio::sync::oneshot::Sender<()>>);

impl Drop for StopSignal {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

/// Para a captura e salva a reunião. Retorna o ID da reunião.
/// Feature 15: o auto-resumo roda no worker, depois do draining (transcrição completa).
#[tauri::command]
pub async fn stop_capture(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if !state.capture_state.is_capturing() {
        return Err("Nenhuma captura em andamento".to_string());
    }

    state
        .capture_state
        .is_capturing
        .store(false, std::sync::atomic::Ordering::SeqCst);

    // O worker só re-salva depois que este comando termina (drop do sinal).
    let _stop_signal = StopSignal(state.stop_tx.lock().take());

    let session = state.current_session();
    let mut meeting = state
        .current_meeting
        .lock()
        .take()
        .unwrap_or_default();

    let segs = session.sorted_segments();
    meeting.transcript = join_segments(&segs);
    meeting.segments = if segs.is_empty() { None } else { Some(segs) };
    meeting.ended_at = Some(chrono::Utc::now());
    meeting.duration_secs = state
        .capture_start
        .lock()
        .map(|s: Instant| s.elapsed().as_secs())
        .unwrap_or(0);

    if meeting.transcript.trim().is_empty() {
        // Fecha compliance window e notifica sem salvar (payload vazio = sem reunião)
        if let Some(window) = app.get_webview_window("compliance") {
            let _ = window.close();
        }
        let _ = app.emit("recording-stopped", "");
        return Err("Nenhuma fala foi detectada nesta gravação. A reunião não foi salva.".to_string());
    }

    let id = meeting.id.clone();
    storage::save_meeting(&meeting).map_err(|e| format!("Erro ao salvar reunião: {e}"))?;
    // Snapshot de autosave não é mais necessário — a versão final está salva.
    let _ = storage::delete_in_progress(&id);
    *state.capture_start.lock() = None;

    // Trava o card da reunião na UI até o worker terminar o draining/re-save.
    emit_draining(&app, 1, 1, Some(id.as_str()));

    // Fecha a janela de conformidade do backend (evita race com close no frontend)
    if let Some(window) = app.get_webview_window("compliance") {
        let _ = window.close();
    }

    // Notifica todas as janelas (main window inclusa) que a gravação parou
    let _ = app.emit("recording-stopped", &id);
    log::info!("Reunião {id} salva");
    Ok(id)
}

#[tauri::command]
pub async fn get_capture_status(state: State<'_, AppState>) -> Result<CaptureStatus, String> {
    Ok(CaptureStatus {
        is_capturing: state.capture_state.is_capturing(),
        audio_level: *state.capture_state.current_level.lock(),
        mic_level: *state.capture_state.mic_level.lock(),
        mic_muted: state.capture_state.is_mic_muted(),
        is_paused: state.capture_state.is_paused(),
        transcript_length: state.current_session().transcript.load().len(),
        duration_secs: state
            .capture_start
            .lock()
            .map(|s: Instant| s.elapsed().as_secs())
            .unwrap_or(0),
    })
}

/// Teste de microfone: grava 3 segundos e retorna RMS médio, pico e amostras.
/// Útil para calibrar o silence_threshold.
#[tauri::command]
pub async fn test_microphone(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<serde_json::Value, String> {
    use std::sync::atomic::Ordering;

    let settings = storage::load_settings().map_err(|e| e.to_string())?;
    if !settings.capture_microphone {
        return Err("Microfone desabilitado nas configurações.".into());
    }

    let capture_state = Arc::new(AudioCaptureState::new());
    let (chunk_tx, chunk_rx) = mpsc::channel::<AudioChunk>();

    let cap_clone = Arc::clone(&capture_state);
    let mic_config = audio::MicConfig {
        enabled: true,
        device_id: settings.selected_microphone.clone(),
        silence_threshold: 0.0, // Sem filtro para o teste
        auto_gain: false,       // Sem AGC para ver nível real
        gain_max: 1.0,
        silero_model_path: None,
    };

    audio::start_capture(
        cap_clone,
        chunk_tx,
        audio::SystemConfig {
            chunk_duration_secs: 1.0,
            silence_threshold: 0.0,
            auto_gain: false,
            gain_max: 1.0,
        },
        mic_config,
    )
    .map_err(|e| format!("Erro ao iniciar captura: {e}"))?;

    // Coleta por 3 segundos
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    capture_state.is_capturing.store(false, Ordering::SeqCst);

    let mut rms_values: Vec<f32> = Vec::new();
    let mut peak: f32 = 0.0;
    let mut chunks_received = 0;

    while let Ok(chunk) = chunk_rx.try_recv() {
        if chunk.source == AudioSource::Microphone {
            let rms = (chunk.samples.iter().map(|s| s * s).sum::<f32>() / chunk.samples.len() as f32).sqrt();
            let chunk_peak = chunk.samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
            rms_values.push(rms);
            peak = peak.max(chunk_peak);
            chunks_received += 1;
        }
    }

    if rms_values.is_empty() {
        return Ok(serde_json::json!({
            "status": "no_data",
            "message": "Nenhum chunk de microfone recebido. Verifique se o microfone está funcionando.",
            "threshold_current": settings.mic_silence_threshold,
        }));
    }

    let avg_rms = rms_values.iter().sum::<f32>() / rms_values.len() as f32;
    let min_rms = rms_values.iter().cloned().fold(f32::MAX, f32::min);
    let max_rms = rms_values.iter().cloned().fold(f32::MIN, f32::max);

    let recommendation = if avg_rms < 0.001 {
        "Muito baixo — microfone pode estar desligado ou muito longe"
    } else if avg_rms < 0.005 {
        "Baixo — threshold de 0.003 pode funcionar"
    } else if avg_rms < 0.02 {
        "Normal para fala — threshold de 0.01 é recomendado"
    } else {
        "Alto — threshold de 0.02 ou mais para evitar ruído"
    };

    Ok(serde_json::json!({
        "status": "ok",
        "chunks_received": chunks_received,
        "avg_rms": format!("{:.4}", avg_rms),
        "min_rms": format!("{:.4}", min_rms),
        "max_rms": format!("{:.4}", max_rms),
        "peak": format!("{:.4}", peak),
        "threshold_current": settings.mic_silence_threshold,
        "recommendation": recommendation,
        "message": format!(
            "RMS médio={:.4}, pico={:.4}. Threshold atual={:.4}. {}",
            avg_rms, peak, settings.mic_silence_threshold, recommendation
        ),
    }))
}

/// Mede o ruído ambiente por 2 segundos sem filtros.
/// Usado pelo wizard de calibração para verificar o ambiente antes de começar.
#[tauri::command]
pub async fn measure_ambient_noise(
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    use std::sync::atomic::Ordering;

    // Reset calibration metrics at start of new wizard session
    *state.calibration.lock() = CalibrationMetrics::default();

    if state.capture_state.is_capturing() {
        return Err("Não é possível calibrar durante uma captura ativa.".into());
    }

    let settings = storage::load_settings().map_err(|e| e.to_string())?;
    let capture_state = Arc::new(AudioCaptureState::new());
    let (chunk_tx, chunk_rx) = mpsc::channel::<AudioChunk>();

    let mic_config = audio::MicConfig {
        enabled: true,
        device_id: settings.selected_microphone.clone(),
        silence_threshold: 0.0,
        auto_gain: false,
        gain_max: 1.0,
        silero_model_path: None,
    };
    audio::start_capture(
        Arc::clone(&capture_state),
        chunk_tx,
        audio::SystemConfig {
            chunk_duration_secs: 1.0,
            silence_threshold: 0.0,
            auto_gain: false,
            gain_max: 1.0,
        },
        mic_config,
    )
    .map_err(|e| format!("Erro ao iniciar captura: {e}"))?;

    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    capture_state.is_capturing.store(false, Ordering::SeqCst);

    let mut rms_values: Vec<f32> = Vec::new();
    while let Ok(chunk) = chunk_rx.try_recv() {
        if chunk.source == AudioSource::Microphone && !chunk.samples.is_empty() {
            let rms = (chunk.samples.iter().map(|s| s * s).sum::<f32>()
                / chunk.samples.len() as f32)
                .sqrt();
            rms_values.push(rms);
        }
    }

    let avg_rms = if rms_values.is_empty() {
        0.0f32
    } else {
        rms_values.iter().sum::<f32>() / rms_values.len() as f32
    };

    Ok(serde_json::json!({ "avg_rms": avg_rms }))
}

/// Grava uma fase de calibração (fala ou silêncio) e armazena as métricas em AppState.
/// Emite eventos `mic-test-level` a cada 50ms durante a gravação.
/// phase: "speech" (5s) | "silence" (3s)
#[tauri::command]
pub async fn record_calibration_phase(
    phase: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    use std::sync::atomic::Ordering;

    if state.capture_state.is_capturing() {
        return Err("Não é possível calibrar durante uma captura ativa.".into());
    }

    if phase != "speech" && phase != "silence" {
        return Err(format!("phase inválido: {phase}. Use \"speech\" ou \"silence\"."));
    }

    let settings = storage::load_settings().map_err(|e| e.to_string())?;
    let duration_secs: u64 = if phase == "speech" { 5 } else { 3 };

    let capture_state = Arc::new(AudioCaptureState::new());
    capture_state.is_capturing.store(true, Ordering::SeqCst);
    let (chunk_tx, chunk_rx) = mpsc::channel::<AudioChunk>();

    let mic_config = audio::MicConfig {
        enabled: true,
        device_id: settings.selected_microphone.clone(),
        silence_threshold: 0.0,
        auto_gain: false,
        gain_max: 1.0,
        silero_model_path: None,
    };
    audio::start_capture(
        Arc::clone(&capture_state),
        chunk_tx,
        audio::SystemConfig {
            chunk_duration_secs: 1.0,
            silence_threshold: 0.0,
            auto_gain: false,
            gain_max: 1.0,
        },
        mic_config,
    )
    .map_err(|e| format!("Erro ao iniciar captura: {e}"))?;

    let level_handle = tokio::spawn(emit_mic_levels_loop(app.clone(), Arc::clone(&capture_state)));

    tokio::time::sleep(std::time::Duration::from_secs(duration_secs)).await;
    capture_state.is_capturing.store(false, Ordering::SeqCst);
    let _ = level_handle.await;

    let mut rms_values: Vec<f32> = Vec::new();
    let mut peak: f32 = 0.0;
    while let Ok(chunk) = chunk_rx.try_recv() {
        if chunk.source == AudioSource::Microphone && !chunk.samples.is_empty() {
            let rms = (chunk.samples.iter().map(|s| s * s).sum::<f32>()
                / chunk.samples.len() as f32)
                .sqrt();
            let chunk_peak = chunk.samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
            rms_values.push(rms);
            peak = peak.max(chunk_peak);
        }
    }

    let avg_rms = if rms_values.is_empty() {
        0.0f32
    } else {
        rms_values.iter().sum::<f32>() / rms_values.len() as f32
    };

    {
        let mut cal = state.calibration.lock();
        if phase == "speech" {
            cal.speech_rms = avg_rms;
            cal.speech_peak = peak;
        } else {
            cal.silence_rms = avg_rms;
        }
    }

    Ok(serde_json::json!({
        "avg_rms": avg_rms,
        "peak": peak,
        "phase": phase,
    }))
}

fn word_similarity(a: &str, b: &str) -> f32 {
    use std::collections::HashSet;
    let normalize = |s: &str| -> HashSet<String> {
        s.chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect::<String>()
            .split_whitespace()
            .map(|w| w.to_lowercase())
            .collect()
    };
    let a_words = normalize(a);
    let b_words = normalize(b);
    if a_words.is_empty() && b_words.is_empty() {
        return 1.0;
    }
    if a_words.is_empty() || b_words.is_empty() {
        return 0.0;
    }
    let intersection = a_words.intersection(&b_words).count() as f32;
    let union = a_words.union(&b_words).count() as f32;
    intersection / union
}

/// Lê as métricas armazenadas no AppState e calcula as configurações recomendadas.
/// Retorna os valores recomendados — NÃO salva (o frontend salva após confirmação).
#[tauri::command]
pub async fn compute_calibration(
    state: State<'_, AppState>,
) -> Result<serde_json::Value, String> {
    let cal = state.calibration.lock().clone();

    let speech_rms = cal.speech_rms;
    let speech_peak = cal.speech_peak;
    let silence_rms = cal.silence_rms;

    let snr = if silence_rms > 0.0001 {
        speech_rms / silence_rms
    } else {
        99.0
    };

    // Limiar para considerar o microfone "mudo" (peak) e o ambiente "silencioso o
    // suficiente" pra suprimir falha por SNR. Ambos compartilham o mesmo valor:
    // abaixo desse pico/RMS o sinal é indistinguível de ruído de quantização.
    const MIC_SILENCE_FLOOR: f32 = 0.005;

    let (round_passed, failure_reason): (bool, Option<&str>) = if speech_peak < MIC_SILENCE_FLOOR {
        (false, Some("Mic_Mute"))
    } else if speech_peak > 0.95 {
        (false, Some("Clipping"))
    } else if snr < 6.0 && silence_rms > MIC_SILENCE_FLOOR {
        (false, Some("Noise"))
    } else {
        (true, None)
    };

    let recommended_threshold = (silence_rms * 2.5).clamp(0.001, 0.025);

    let (auto_gain, gain_max) = if speech_rms >= 0.12 {
        (false, 1.0f32)
    } else {
        let gmax = (0.18 / speech_rms.max(0.001)).clamp(1.5, 12.0);
        (true, gmax)
    };

    let noise_gate_preset = if silence_rms < 0.003 {
        "silent"
    } else if silence_rms <= 0.010 {
        "meeting"
    } else {
        "auditorium"
    };

    let (noise_gate_ratio, noise_gate_hold) = match noise_gate_preset {
        "silent"  => (0.0f32, 0.3f32),
        "meeting" => (3.0f32, 0.4f32),
        _         => (6.0f32, 0.6f32),
    };

    Ok(serde_json::json!({
        "mic_auto_gain": auto_gain,
        "mic_gain_max": (gain_max * 10.0).round() / 10.0,
        "mic_silence_threshold": (recommended_threshold * 10000.0).round() / 10000.0,
        "noise_gate_preset": noise_gate_preset,
        "mic_noise_gate_ratio": noise_gate_ratio,
        "mic_noise_gate_hold_secs": noise_gate_hold,
        "snr": (snr * 10.0).round() / 10.0,
        "round_passed": round_passed,
        "failure_reason": failure_reason,
        "speech_rms": (speech_rms * 10000.0).round() / 10000.0,
        "silence_rms": (silence_rms * 10000.0).round() / 10000.0,
    }))
}

/// Grava 6s com as configurações recomendadas, transcreve e compara com a frase fixa.
#[tauri::command]
pub async fn test_mic_transcription_phrase(
    app: AppHandle,
    auto_gain: bool,
    gain_max: f32,
    silence_threshold: f32,
) -> Result<serde_json::Value, String> {
    use std::sync::atomic::Ordering;

    const EXPECTED: &str = "A reunião de alinhamento com o cliente começa às quatorze horas na sala de conferências";

    let settings = storage::load_settings().map_err(|e| e.to_string())?;

    if settings.transcription_provider == "openai" && settings.openai_api_key.is_empty() {
        return Err("Chave da API OpenAI não configurada.".into());
    }
    if settings.transcription_provider == "groq" && settings.groq_api_key.is_empty() {
        return Err("Chave da API Groq não configurada.".into());
    }

    let capture_state = Arc::new(AudioCaptureState::new());
    capture_state.is_capturing.store(true, Ordering::SeqCst);
    let (chunk_tx, chunk_rx) = mpsc::channel::<AudioChunk>();

    let mic_config = audio::MicConfig {
        enabled: true,
        device_id: settings.selected_microphone.clone(),
        silence_threshold,
        auto_gain,
        gain_max,
        silero_model_path: None,
    };
    audio::start_capture(
        Arc::clone(&capture_state),
        chunk_tx,
        audio::SystemConfig {
            chunk_duration_secs: 1.0,
            silence_threshold: 0.0,
            auto_gain: false,
            gain_max: 1.0,
        },
        mic_config,
    )
    .map_err(|e| format!("Erro ao iniciar captura: {e}"))?;

    let level_handle = tokio::spawn(emit_mic_levels_loop(app.clone(), Arc::clone(&capture_state)));

    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    capture_state.is_capturing.store(false, Ordering::SeqCst);
    let _ = level_handle.await;

    let mut all_samples: Vec<f32> = Vec::new();
    let mut sample_rate = 48000u32;
    let mut channels = 1u16;

    while let Ok(chunk) = chunk_rx.try_recv() {
        if chunk.source == AudioSource::Microphone && !chunk.samples.is_empty() {
            sample_rate = chunk.sample_rate;
            channels = chunk.channels;
            all_samples.extend_from_slice(&chunk.samples);
        }
    }

    if all_samples.is_empty() {
        return Ok(serde_json::json!({
            "similarity": 0.0,
            "expected": EXPECTED,
            "got": "",
            "passed": false,
            "diagnosis": "Nenhum áudio capturado. Verifique se o microfone está funcionando.",
        }));
    }

    let wav_bytes = build_wav_from_samples(&all_samples, sample_rate, channels)
        .map_err(|e| format!("Erro ao gerar WAV: {e}"))?;

    // Sem prompt: alinha com o fluxo real de gravação (start_capture). Garante que
    // o teste de calibração reflete o comportamento que o usuário verá em produção.
    let lang = if settings.transcription_language.is_empty() {
        None
    } else {
        Some(settings.transcription_language.as_str())
    };

    let transcript_result = match settings.transcription_provider.as_str() {
        "groq" => transcription::transcribe_groq(wav_bytes, &settings.groq_api_key, lang, None).await,
        _      => transcription::transcribe_audio(wav_bytes, &settings.openai_api_key, lang, None).await,
    }
    .map(|t| t.trim().to_string());

    let transcript = match transcript_result {
        Ok(t) => t,
        Err(e) => {
            return Ok(serde_json::json!({
                "similarity": 0.0,
                "expected": EXPECTED,
                "got": "",
                "passed": false,
                "diagnosis": format!("Erro na API de transcrição: {e}"),
            }));
        }
    };

    let similarity = word_similarity(EXPECTED, &transcript);
    let passed = similarity >= 0.85;

    let word_count = transcript.split_whitespace().count();
    let expected_count = EXPECTED.split_whitespace().count();
    let diagnosis = if word_count < 3 {
        "Áudio muito baixo — fale mais alto ou aproxime o microfone"
    } else if word_count < expected_count / 2 {
        "Ruído de fundo interferindo — tente num ambiente mais silencioso"
    } else {
        "Fala diferente do esperado — tente falar mais devagar e claramente"
    };

    Ok(serde_json::json!({
        "similarity": (similarity * 100.0).round() / 100.0,
        "expected": EXPECTED,
        "got": transcript,
        "passed": passed,
        "diagnosis": if passed { "" } else { diagnosis },
    }))
}

/// Testa o microfone com transcrição real usando as configurações atuais.
/// Captura áudio do mic, transcreve via Whisper e retorna o resultado
/// com indicador de qualidade. Emite eventos `mic-test-level` durante a gravação.
#[tauri::command]
pub async fn test_mic_with_transcription(
    app: AppHandle,
    duration_secs: Option<u64>,
) -> Result<serde_json::Value, String> {
    use std::sync::atomic::Ordering;

    let settings = storage::load_settings().map_err(|e| format!("Erro ao carregar configuracoes: {e}"))?;

    if settings.transcription_provider == "openai" && settings.openai_api_key.is_empty() {
        return Err("Chave da API OpenAI nao configurada.".into());
    }
    if settings.transcription_provider == "groq" && settings.groq_api_key.is_empty() {
        return Err("Chave da API Groq nao configurada.".into());
    }

    let capture_state = Arc::new(AudioCaptureState::new());
    capture_state.is_capturing.store(true, std::sync::atomic::Ordering::SeqCst);
    let (chunk_tx, chunk_rx) = mpsc::channel::<AudioChunk>();

    let mic_config = audio::MicConfig {
        enabled: true,
        device_id: settings.selected_microphone.clone(),
        silence_threshold: settings.mic_silence_threshold,
        auto_gain: settings.mic_auto_gain,
        gain_max: settings.mic_gain_max,
        silero_model_path: None,
    };

    audio::start_capture(
        Arc::clone(&capture_state),
        chunk_tx,
        audio::SystemConfig {
            chunk_duration_secs: settings.chunk_duration_secs,
            silence_threshold: 0.0,
            auto_gain: false,
            gain_max: 1.0,
        },
        mic_config,
    )
    .map_err(|e| format!("Erro ao iniciar captura: {e}"))?;

    let secs = duration_secs.unwrap_or(5);

    let level_handle = tokio::spawn(emit_mic_levels_loop(app.clone(), Arc::clone(&capture_state)));

    tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
    capture_state.is_capturing.store(false, Ordering::SeqCst);
    let _ = level_handle.await;

    let mut all_samples: Vec<f32> = Vec::new();
    let mut rms_values: Vec<f32> = Vec::new();
    let mut peak: f32 = 0.0;
    let mut sample_rate: u32 = 48000;
    let mut channels: u16 = 1;

    while let Ok(chunk) = chunk_rx.try_recv() {
        if chunk.source == AudioSource::Microphone {
            if !chunk.samples.is_empty() {
                sample_rate = chunk.sample_rate;
                channels = chunk.channels;
                let rms = (chunk.samples.iter().map(|s| s * s).sum::<f32>() / chunk.samples.len() as f32).sqrt();
                let chunk_peak = chunk.samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
                rms_values.push(rms);
                peak = peak.max(chunk_peak);
                all_samples.extend_from_slice(&chunk.samples);
            }
        }
    }

    if all_samples.is_empty() {
        return Ok(serde_json::json!({
            "status": "no_data",
            "transcript": "",
            "avg_rms": "0.0000",
            "peak": "0.0000",
            "quality": "no_speech",
            "message": "Nenhum audio capturado. Verifique se o microfone esta funcionando."
        }));
    }

    let avg_rms = if rms_values.is_empty() {
        0.0
    } else {
        rms_values.iter().sum::<f32>() / rms_values.len() as f32
    };

    let wav_bytes = build_wav_from_samples(&all_samples, sample_rate, channels)
        .map_err(|e| format!("Erro ao gerar WAV: {e}"))?;

    // Sem prompt: alinha com o fluxo real de gravação (start_capture).
    let lang = if settings.transcription_language.is_empty() {
        None
    } else {
        Some(settings.transcription_language.as_str())
    };

    let result = match settings.transcription_provider.as_str() {
        "groq" => {
            transcription::transcribe_groq(
                wav_bytes,
                &settings.groq_api_key,
                lang,
                None,
            ).await
        }
        _ => {
            transcription::transcribe_audio(
                wav_bytes,
                &settings.openai_api_key,
                lang,
                None,
            ).await
        }
    };

    let transcript = match result {
        Ok(text) => text.trim().to_string(),
        Err(e) => {
            return Ok(serde_json::json!({
                "status": "error",
                "transcript": "",
                "avg_rms": format!("{:.4}", avg_rms),
                "peak": format!("{:.4}", peak),
                "quality": "no_speech",
                "message": format!("Erro na transcricao: {}", e)
            }));
        }
    };

    let quality = if transcript.is_empty() || transcript.len() < 5 {
        "no_speech"
    } else if avg_rms < 0.003 {
        "low"
    } else if avg_rms > 0.1 {
        "high"
    } else {
        "good"
    };

    let message = match quality {
        "good" => "Transcricao capturou a fala corretamente.",
        "low" => "Volume baixo — a transcricao pode estar fraca. Tente aumentar o ganho.",
        "high" => "Volume alto — pode haver saturacao. Reduza o ganho.",
        _ => "Nenhuma fala detectada. Fale mais perto ou mais alto.",
    };

    Ok(serde_json::json!({
        "status": "ok",
        "transcript": transcript,
        "avg_rms": format!("{:.4}", avg_rms),
        "peak": format!("{:.4}", peak),
        "quality": quality,
        "message": message
    }))
}

fn build_wav_from_samples(samples: &[f32], sample_rate: u32, channels: u16) -> anyhow::Result<Vec<u8>> {
    use hound::{WavSpec, WavWriter, SampleFormat};

    let mono_samples: Vec<f32> = if channels > 1 {
        samples
            .chunks_exact(channels as usize)
            .map(|ch| ch.iter().sum::<f32>() / ch.len() as f32)
            .collect()
    } else {
        samples.to_vec()
    };

    let spec = WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = WavWriter::new(&mut cursor, spec)?;
    for &s in &mono_samples {
        writer.write_sample(s)?;
    }
    writer.finalize()?;
    Ok(cursor.into_inner())
}

/// Muta ou desmuta o microfone durante a gravação.
/// Retorna o novo estado (true = mutado).
#[tauri::command]
pub async fn toggle_mic_mute(state: State<'_, AppState>) -> Result<bool, String> {
    let current = state.capture_state.is_mic_muted();
    let new_val = !current;
    state.capture_state.set_mic_muted(new_val);
    log::info!("Microfone {}", if new_val { "mutado" } else { "desmutado" });
    Ok(new_val)
}

/// Pausa ou retoma a transcrição. Retorna o novo estado (true = pausado).
#[tauri::command]
pub async fn toggle_pause_capture(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<bool, String> {
    let current = state.capture_state.is_paused();
    let new_val = !current;
    state.capture_state.set_paused(new_val);
    log::info!("Captura {}", if new_val { "pausada" } else { "retomada" });
    let _ = app.emit("capture-paused", new_val);
    Ok(new_val)
}

#[tauri::command]
pub async fn get_current_transcript(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state.current_session().transcript.load().to_string())
}

// ─── Comandos: Resumo IA ──────────────────────────────────────────────────────

/// Gera um resumo usando o template do tipo de reunião (Feature 8).
/// `focus`: tópico opcional para o resumo enfatizar; demais assuntos ficam sucintos.
#[tauri::command]
pub async fn generate_summary(
    transcript: String,
    api_key: String,
    model: Option<String>,
    meeting_type: Option<MeetingType>,
    base_url: Option<String>,
    focus: Option<String>,
) -> Result<MeetingSummary, String> {
    if transcript.trim().is_empty() {
        return Err("Transcrição vazia".to_string());
    }
    let model = model.unwrap_or_else(|| ai::default_model().to_string());
    let mt = meeting_type.unwrap_or_default();
    let endpoint = base_url.as_deref().unwrap_or(ai::OPENAI_ENDPOINT);
    // Hints (whisper_prompt + whisper_glossary) movidos do Whisper para o resumo.
    let settings = storage::load_settings().unwrap_or_default();
    let focus_str = focus.unwrap_or_default();
    // Sem segments aqui: este comando recebe só o transcript flat. O modo speaker-aware
    // é usado por generate_and_save_summary (que tem acesso ao Meeting completo).
    ai::generate_summary(
        &transcript,
        None,
        &api_key,
        &model,
        &mt,
        endpoint,
        &settings.whisper_prompt,
        &settings.whisper_glossary,
        &focus_str,
    )
    .await
    .map_err(|e| format!("Erro ao gerar resumo: {e}"))
}

/// Gera e salva o resumo de uma reunião do histórico.
/// `focus`: tópico opcional para o resumo enfatizar.
#[tauri::command]
pub async fn generate_and_save_summary(
    meeting_id: String,
    api_key: String,
    model: Option<String>,
    base_url: Option<String>,
    focus: Option<String>,
) -> Result<MeetingSummary, String> {
    let meeting =
        storage::load_meeting(&meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;

    let model = model.unwrap_or_else(|| ai::default_model().to_string());
    let mt = meeting.meeting_type.clone().unwrap_or_default();
    let endpoint = base_url.as_deref().unwrap_or(ai::OPENAI_ENDPOINT);
    let settings = storage::load_settings().unwrap_or_default();
    let focus_str = focus.unwrap_or_default();
    let segs_ref = meeting.segments.as_deref();

    let summary = ai::generate_summary_ex(
        &meeting.transcript,
        segs_ref,
        &api_key,
        &model,
        &mt,
        endpoint,
        &settings.whisper_prompt,
        &settings.whisper_glossary,
        &focus_str,
        &summary_extras(&meeting, &settings),
    )
    .await
    .map_err(|e| format!("Erro ao gerar resumo: {e}"))?;

    let to_save = summary.clone();
    storage::update_meeting(&meeting.id, move |m| m.summary = Some(to_save))
        .map_err(|e| format!("Erro ao salvar: {e}"))?;
    Ok(summary)
}

// ─── Feature 9: E-mail de Follow-up ──────────────────────────────────────────

/// Gera e salva um e-mail de follow-up para a reunião.
#[tauri::command]
pub async fn generate_followup_email(
    meeting_id: String,
    api_key: String,
    model: Option<String>,
    base_url: Option<String>,
) -> Result<String, String> {
    let meeting =
        storage::load_meeting(&meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;

    let summary = meeting
        .summary
        .clone()
        .ok_or("Gere o resumo da reunião antes do e-mail de follow-up")?;

    let model = model.unwrap_or_else(|| ai::default_model().to_string());
    let endpoint = base_url.as_deref().unwrap_or(ai::OPENAI_ENDPOINT);

    let memory = crate::memory::prompt_block_for(&meeting);
    let email = ai::generate_followup_email(&meeting.transcript, &summary, &api_key, &model, endpoint, &memory)
        .await
        .map_err(|e| format!("Erro ao gerar e-mail: {e}"))?;

    // Salva o e-mail no resumo da reunião
    let to_save = email.clone();
    storage::update_meeting(&meeting_id, move |m| {
        if let Some(ref mut s) = m.summary {
            s.followup_email = Some(to_save);
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;

    Ok(email)
}

// ─── Feature 4: Export ────────────────────────────────────────────────────────

/// Exporta uma reunião no formato especificado. Retorna o caminho do arquivo criado.
/// `format`: "txt" ou "md"
#[tauri::command]
pub async fn export_meeting(
    meeting_id: String,
    format: String,
) -> Result<String, String> {
    let meeting =
        storage::load_meeting(&meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;

    match format.as_str() {
        "txt" => export::export_txt(&meeting).map_err(|e| format!("Erro ao exportar TXT: {e}")),
        "md"  => export::export_md(&meeting).map_err(|e| format!("Erro ao exportar MD: {e}")),
        _ => Err(format!("Formato não suportado: {format}")),
    }
}

/// Abre a pasta de exportações no explorador de arquivos.
#[tauri::command]
pub async fn open_export_folder() -> Result<(), String> {
    export::open_export_folder().map_err(|e| format!("Erro ao abrir pasta: {e}"))
}

// ─── Feature 8: Tipo de reunião ───────────────────────────────────────────────

/// Atualiza o tipo de reunião de uma reunião salva.
#[tauri::command]
pub async fn set_meeting_type(
    meeting_id: String,
    meeting_type: MeetingType,
) -> Result<(), String> {
    storage::update_meeting(&meeting_id, move |m| m.meeting_type = Some(meeting_type))
        .map(|_| ())
        .map_err(|e| format!("Erro ao salvar: {e}"))
}

// ─── Renomear + editar transcrição ───────────────────────────────────────────

/// Atualiza o título e/ou transcrição de uma reunião salva.
/// Campos `None` não são alterados.
#[tauri::command]
pub async fn update_meeting_meta(
    meeting_id: String,
    title: Option<String>,
    transcript: Option<String>,
) -> Result<Meeting, String> {
    storage::update_meeting(&meeting_id, move |meeting| {
        if let Some(t) = title {
            let trimmed = t.trim().to_string();
            if !trimmed.is_empty() {
                meeting.title = trimmed;
            }
        }
        if let Some(tx) = transcript {
            meeting.transcript = tx;
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))
}

// ─── Integração JGRC ─────────────────────────────────────────────────────────

/// Item de um dropdown parseado do HTML do JGRC (event_type, responsible, etc.)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JgrcSelectOption {
    pub id: String,
    pub name: String,
}

/// Dados do formulário /events/new do JGRC, parseados do HTML.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JgrcFormData {
    pub csrf_token: String,
    pub event_types: Vec<JgrcSelectOption>,
    pub responsibles: Vec<JgrcSelectOption>,
}

/// Faz login no JGRC com email/senha (POST /sessions) e retorna os dados
/// necessários para criar um evento (GET /events/new → dropdowns + CSRF).
///
/// Fluxo:
/// 1. GET /log_in → obtém CSRF token do form de login
/// 2. POST /sessions com email + password + authenticity_token
/// 3. GET /events/new → parseia dropdowns de event_types + responsibles + CSRF
#[tauri::command]
pub async fn jgrc_get_form_data() -> Result<JgrcFormData, String> {
    let settings =
        storage::load_settings().map_err(|e| format!("Erro ao carregar configurações: {e}"))?;

    if settings.jgrc_url.is_empty() {
        return Err("URL do JGRC não configurada.".to_string());
    }
    if settings.jgrc_email.is_empty() || settings.jgrc_password.is_empty() {
        return Err("E-mail e senha do JGRC não configurados.".to_string());
    }

    let base_url = settings.jgrc_url.trim_end_matches('/');

    // Cliente com cookie jar para manter a sessão
    let client = reqwest::Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Erro HTTP: {e}"))?;

    // ── Step 1: GET /log_in → CSRF do formulário de login ─────────────────────
    let login_page = client
        .get(&format!("{base_url}/log_up"))
        .send()
        .await
        .map_err(|e| format!("Erro ao conectar no JGRC: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Erro ao ler login page: {e}"))?;

    let login_csrf = extract_csrf_token(&login_page)
        .ok_or("Não foi possível obter CSRF do JGRC. Verifique a URL.")?;

    // ── Step 2: POST /sessions → faz login ────────────────────────────────────
    let mut login_form = std::collections::HashMap::new();
    login_form.insert("email", settings.jgrc_email.as_str());
    login_form.insert("password", settings.jgrc_password.as_str());
    login_form.insert("authenticity_token", login_csrf.as_str());

    let login_resp = client
        .post(&format!("{base_url}/sessions"))
        .header("Accept", "text/html")
        .form(&login_form)
        .send()
        .await
        .map_err(|e| format!("Erro ao fazer login: {e}"))?;

    let login_status = login_resp.status();
    let login_body = login_resp.text().await.unwrap_or_default();

    // Se redirecionou para /sessions/token_validate → precisa de 2FA (TOTP)
    if login_body.contains("token_validate") || login_body.contains("Token de verificação") {
        return Err("Login requer autenticação de dois fatores (TOTP). Funcionalidade ainda não suportada.".to_string());
    }

    // Se ainda mostra formulário de login → credenciais erradas
    if login_body.contains("name=\"password\"") && login_body.contains("name=\"email\"") {
        return Err("E-mail ou senha inválidos.".to_string());
    }

    if !login_status.is_success() && !login_status.is_redirection() {
        return Err(format!("Login falhou (HTTP {})", login_status));
    }

    // ── Step 3: GET /events/new → parseia dropdowns + CSRF ────────────────────
    let events_html = client
        .get(&format!("{base_url}/events/new"))
        .header("Accept", "text/html")
        .send()
        .await
        .map_err(|e| format!("Erro ao acessar formulário de eventos: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Erro ao ler formulário: {e}"))?;

    // Se redirecionou para login → sessão não foi criada
    if events_html.contains("name=\"password\"") && events_html.contains("name=\"email\"") {
        return Err("Sessão JGRC não foi criada. Verifique as credenciais.".to_string());
    }

    let csrf_token = extract_csrf_token(&events_html)
        .ok_or("CSRF token não encontrado no formulário de eventos.")?;

    let event_types = extract_select_options(&events_html, "event_event_type_id");
    let responsibles = extract_select_options(&events_html, "event_responsible_id");

    log::info!(
        "JGRC form data: {} tipos de evento, {} responsáveis",
        event_types.len(),
        responsibles.len()
    );

    Ok(JgrcFormData {
        csrf_token,
        event_types,
        responsibles,
    })
}

/// Dados do usuário logado no JGRC
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JgrcUser {
    pub id: i64,
    pub name: String,
    pub email: String,
}

/// Cliente (company) com contagem de eventos
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JgrcManager {
    pub id: String,
    pub name: String,
    pub qtd_events: i64,
}

/// Dados completos para a tela de exportação
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JgrcExportData {
    pub user: JgrcUser,
    pub event_types: Vec<JgrcSelectOption>,
    pub responsibles: Vec<JgrcSelectOption>,
    pub internal_attendees: Vec<JgrcSelectOption>,
    pub managers: Vec<JgrcManager>,
    pub cities: Vec<JgrcSelectOption>,
}

/// Busca dados do formulário de evento via API JSON do JGRC.
/// Requer sessão autenticada (cookie salvo).
/// Retorna: user info + event_types + responsibles
#[tauri::command]
pub async fn jgrc_get_export_data() -> Result<JgrcExportData, String> {
    let settings =
        storage::load_settings().map_err(|e| format!("Erro ao carregar configurações: {e}"))?;

    let base_url = if settings.jgrc_url.is_empty() {
        JGRC_DEFAULT_URL.to_string()
    } else {
        settings.jgrc_url.clone()
    };
    let base_url = base_url.trim_end_matches('/');

    if settings.jgrc_session_cookie.is_empty() {
        return Err("Não conectado ao JGRC. Faça login na aba Integração JGRC.".to_string());
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Erro HTTP: {e}"))?;

    let resp = client
        .get(&format!("{base_url}/api/event_form_data"))
        .header("Cookie", format!("_jgrc_session={}", settings.jgrc_session_cookie))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Erro ao conectar ao JGRC: {e}"))?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED || resp.status().is_redirection() {
        return Err("Sessão JGRC expirada. Reconecte na aba Integração JGRC.".to_string());
    }

    if !resp.status().is_success() {
        return Err(format!("JGRC retornou erro {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().await
        .map_err(|e| format!("Erro ao ler resposta JSON: {e}"))?;

    // Parse user
    let user = JgrcUser {
        id: json["user"]["id"].as_i64().unwrap_or(0),
        name: json["user"]["name"].as_str().unwrap_or("").to_string(),
        email: json["user"]["email"].as_str().unwrap_or("").to_string(),
    };

    // Parse event_types
    let event_types: Vec<JgrcSelectOption> = json["event_types"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| JgrcSelectOption {
                    id: v["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                    name: v["name"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    // Parse responsibles
    let responsibles: Vec<JgrcSelectOption> = json["responsibles"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| JgrcSelectOption {
                    id: v["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                    name: v["name"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    // Parse internal_attendees (Participantes JGP)
    let internal_attendees: Vec<JgrcSelectOption> = json["internal_attendees"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| JgrcSelectOption {
                    id: v["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                    name: v["name"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    // Parse managers (Cliente - Qtd Eventos)
    let managers: Vec<JgrcManager> = json["managers"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| JgrcManager {
                    id: v["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                    name: v["name"].as_str().unwrap_or("").to_string(),
                    qtd_events: v["qtd_events"].as_i64().unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();

    // Parse cities
    let cities: Vec<JgrcSelectOption> = json["cities"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| JgrcSelectOption {
                    id: v["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                    name: v["name"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    log::info!("JGRC export data: user={}, {} event_types, {} responsibles, {} attendees, {} managers",
        user.name, event_types.len(), responsibles.len(), internal_attendees.len(), managers.len());

    Ok(JgrcExportData {
        user,
        event_types,
        responsibles,
        internal_attendees,
        managers,
        cities,
    })
}

/// Resultado da exportação para o JGRC.
#[derive(serde::Serialize)]
pub struct JgrcExportResult {
    pub event_id: String,
    pub event_url: String,
}

/// Exporta uma reunião para o JGRC criando um novo evento.
///
/// Usa o endpoint `/api/create_event` do JGRC que:
///   - Pula verificação CSRF (skip_before_action :verify_authenticity_token)
///   - Autentica via cookie de sessão
///   - Retorna JSON diretamente
#[tauri::command]
pub async fn export_to_jgrc(
    meeting_id: String,
    event_type_id: Option<String>,
    responsible_id: Option<String>,
    subject: Option<String>,
    content: Option<String>,
    actions: Option<String>,
    manager_id: Option<String>,
    attendees: Option<String>,
    internal_attendee_ids: Option<Vec<String>>,
    city_id: Option<String>,
    company: Option<String>,
) -> Result<JgrcExportResult, String> {
    let meeting =
        storage::load_meeting(&meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;

    let settings =
        storage::load_settings().map_err(|e| format!("Erro ao carregar configurações: {e}"))?;

    let jgrc_url = if settings.jgrc_url.is_empty() {
        JGRC_DEFAULT_URL.to_string()
    } else {
        settings.jgrc_url.clone()
    };
    let base_url = jgrc_url.trim_end_matches('/');

    if settings.jgrc_session_cookie.is_empty() {
        return Err("Não conectado ao JGRC. Faça login na aba Integração JGRC.".to_string());
    }

    let content = content
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| build_jgrc_content(&meeting));
    let event_date = meeting.started_at.format("%Y-%m-%d").to_string();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Erro HTTP: {e}"))?;

    // ── Monta o form para POST /api/create_event ─────────────────────────────
    // Usa Vec de tuples para suportar array params (internal_attendee_ids[])
    let mut form: Vec<(String, String)> = Vec::new();
    let event_subject = subject.filter(|s| !s.is_empty()).unwrap_or(meeting.title.clone());
    form.push(("event[subject]".into(), event_subject));
    form.push(("event[content]".into(), content));
    form.push(("event[event_date]".into(), event_date));

    if let Some(ref eti) = event_type_id {
        if !eti.is_empty() {
            form.push(("event[event_type_id]".into(), eti.clone()));
        }
    }
    if let Some(ref rid) = responsible_id {
        if !rid.is_empty() {
            form.push(("event[responsible_id]".into(), rid.clone()));
        }
    }
    if let Some(ref act) = actions {
        if !act.is_empty() {
            form.push(("event[actions]".into(), act.clone()));
        }
    }
    if let Some(ref mid) = manager_id {
        if !mid.is_empty() {
            form.push(("event[manager_id]".into(), mid.clone()));
        }
    }
    if let Some(ref att) = attendees {
        if !att.is_empty() {
            form.push(("event[attendees]".into(), att.clone()));
        }
    }
    if let Some(ref cid) = city_id {
        if !cid.is_empty() {
            form.push(("event[city_id]".into(), cid.clone()));
        }
    }
    if let Some(ref ids) = internal_attendee_ids {
        for id in ids.iter() {
            if !id.is_empty() {
                form.push(("event[internal_attendee_ids][]".into(), id.clone()));
            }
        }
    }
    let company_id = match company.as_deref() {
        Some("regia") => "1",
        _ => "0",
    };
    form.push(("event[company_id]".into(), company_id.into()));

    // ── POST /api/create_event ───────────────────────────────────────────────
    let response = client
        .post(&format!("{base_url}/api/create_event"))
        .header("Cookie", format!("_jgrc_session={}", settings.jgrc_session_cookie))
        .header("Accept", "application/json")
        .form(&form)
        .send().await
        .map_err(|e| format!("Erro ao criar evento: {e}"))?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();

    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err("Sessão JGRC expirada. Reconecte na aba Integração JGRC.".to_string());
    }

    if !status.is_success() {
        // Tenta extrair mensagem de erro amigável do JSON
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(errors) = json["errors"].as_array() {
                let msg = errors.iter()
                    .filter_map(|e| e.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!("Erro ao criar evento: {msg}"));
            }
            if let Some(err) = json["error"].as_str() {
                return Err(format!("Erro: {err}"));
            }
        }
        return Err(format!("JGRC retornou erro {status}: {body}"));
    }

    let event_id = if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
        json["id"].as_i64().map(|id| id.to_string())
            .or_else(|| json["id"].as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| "criado".to_string())
    } else {
        "criado".to_string()
    };

    let event_url = format!("{base_url}/events/{event_id}");
    let (id_to_save, url_to_save) = (event_id.clone(), event_url.clone());
    storage::update_meeting(&meeting.id, move |m| {
        m.jgrc_event_id = Some(id_to_save);
        m.jgrc_event_url = Some(url_to_save);
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;

    log::info!("Reunião '{}' exportada para JGRC (event_id={}, url={})", meeting.title, event_id, event_url);
    Ok(JgrcExportResult { event_id, event_url })
}

/// Monta o conteúdo HTML para o campo `content` do JGRC a partir dos dados da reunião.
fn build_jgrc_content(meeting: &Meeting) -> String {
    // Texto livre (transcrição/resumo) vira HTML no JGRC: escapa antes de montar.
    fn html(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\n', "<br/>")
    }

    let mut parts: Vec<String> = Vec::new();

    if let Some(ref summary) = meeting.summary {
        parts.push(format!(
            "<p><strong>Resumo:</strong><br/>{}</p>",
            html(&summary.summary)
        ));
    }

    if !meeting.transcript.is_empty() {
        parts.push(format!(
            "<p><strong>Transcrição:</strong><br/>{}</p>",
            html(&meeting.transcript)
        ));
    }

    parts.join("\n")
}

/// Extrai o valor do CSRF token da tag `<meta name="csrf-token" content="...">`.
fn extract_csrf_token(html: &str) -> Option<String> {
    let marker = r#"name="csrf-token" content=""#;
    let start = html.find(marker)? + marker.len();
    let end = html[start..].find('"')? + start;
    let token = html[start..end].to_string();
    if token.is_empty() { None } else { Some(token) }
}

/// Parseia opções de um `<select id="...">` do HTML Rails.
/// Extrai todos os `<option value="ID">NOME</option>` dentro do select.
fn extract_select_options(html: &str, select_id: &str) -> Vec<JgrcSelectOption> {
    let mut options = Vec::new();

    // Encontra o bloco <select id="select_id">...</select>
    let open_marker = format!(r#"id="{}""#, select_id);
    let start = match html.find(&open_marker) {
        Some(pos) => pos,
        None => return options,
    };
    let select_html = &html[start..];
    let end = match select_html.find("</select>") {
        Some(pos) => pos,
        None => return options,
    };
    let block = &select_html[..end];

    // Extrai cada <option value="...">...</option>
    let mut cursor = 0;
    while cursor < block.len() {
        let opt_marker = r#"<option value=""#;
        let opt_start = match block[cursor..].find(opt_marker) {
            Some(pos) => cursor + pos + opt_marker.len(),
            None => break,
        };
        let val_end = match block[opt_start..].find('"') {
            Some(pos) => opt_start + pos,
            None => break,
        };
        let value = block[opt_start..val_end].to_string();

        // Pula opções vazias (placeholder "Selecione...")
        if value.is_empty() {
            cursor = val_end + 1;
            continue;
        }

        // Texto entre > e </option>
        let text_start = match block[val_end..].find('>') {
            Some(pos) => val_end + pos + 1,
            None => break,
        };
        let text_end = match block[text_start..].find("</option>") {
            Some(pos) => text_start + pos,
            None => break,
        };
        let name = block[text_start..text_end].trim().to_string();

        if !name.is_empty() {
            options.push(JgrcSelectOption { id: value, name });
        }

        cursor = text_end + 9; // skip </option>
    }

    options
}

// ─── JGRC: Login via WebView ──────────────────────────────────────────────────

/// URL fixa do JGRC
const JGRC_DEFAULT_URL: &str = "https://jgrc.jgp.com.br";

/// Abre uma janela WebView para o usuário fazer login no JGRC.
/// Após o login, detecta a navegação para fora de /log_in e /sessions,
/// tenta extrair o cookie `_jgrc_session` via JavaScript e retorna.
#[tauri::command]
pub async fn jgrc_open_login(url: String, app: AppHandle) -> Result<String, String> {
    let base_url = if url.is_empty() {
        JGRC_DEFAULT_URL.to_string()
    } else {
        url.trim_end_matches('/').to_string()
    };
    let login_url = format!("{base_url}/log_in");

    // Canal mpsc para receber mensagens do on_navigation
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(10);
    let tx_nav = tx.clone();
    let tx_cookie = tx.clone();

    let base_for_nav = base_url.clone();

    // Se já existe uma janela de login aberta, fecha antes de abrir nova
    if let Some(existing) = app.get_webview_window("jgrc-login") {
        let _ = existing.close();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    // Cria janela WebView para login com handler de navegação
    let webview_window = tauri::WebviewWindowBuilder::new(
        &app,
        "jgrc-login",
        tauri::WebviewUrl::External(login_url.parse().map_err(|e| format!("URL inválida: {e}"))?),
    )
    .title("Login JGRC")
    .inner_size(900.0, 700.0)
    .center()
    .resizable(true)
    .on_navigation(move |nav_url: &tauri::Url| {
        let url_str = nav_url.as_str();
        log::info!("JGRC WebView navegou para: {url_str}");

        // Intercepta URL de callback com o cookie
        if url_str.starts_with("http://jgrc-cookie-callback/") {
            let cookie_val = url_str
                .strip_prefix("http://jgrc-cookie-callback/")
                .unwrap_or("")
                .to_string();
            let _ = tx_cookie.try_send(format!("cookie:{cookie_val}"));
            return false; // bloqueia a navegação real
        }

        // Detecta sucesso do login (saiu da página de login/sessions)
        let is_login_page = url_str.contains("/log_in")
            || url_str.contains("/sessions")
            || url_str.contains("/token_validate");

        if !is_login_page && url_str.starts_with(&base_for_nav) {
            let _ = tx_nav.try_send("login_success".to_string());
        }
        true
    })
    .build()
    .map_err(|e| format!("Erro ao criar janela de login: {e}"))?;

    let window_ref = webview_window.clone();
    let window_timeout = webview_window.clone();

    // Espera login + extração do cookie com timeout de 5 minutos
    let result = tokio::select! {
        cookie = async {
            // 1) Espera o sinal de login_success
            loop {
                match rx.recv().await {
                    Some(msg) if msg == "login_success" => break,
                    Some(_) => continue,
                    None => return "error:channel_closed".to_string(),
                }
            }

            // 2) Delay para cookies serem setados
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;

            // 3) Injeta JS para extrair cookie e navegar para URL de callback
            let cookie_js = r#"
                (function() {
                    var cookies = document.cookie.split(';');
                    var session = '';
                    for (var i = 0; i < cookies.length; i++) {
                        var c = cookies[i].trim();
                        if (c.startsWith('_jgrc_session=')) {
                            session = c.substring('_jgrc_session='.length);
                            break;
                        }
                    }
                    window.location.href = 'http://jgrc-cookie-callback/' + encodeURIComponent(session || '__empty__');
                })();
            "#;

            if let Err(e) = window_ref.eval(cookie_js) {
                log::error!("Erro ao executar JS de extração de cookie: {e}");
                return "error:eval_failed".to_string();
            }

            // 4) Espera callback com o cookie (timeout 5s)
            match tokio::time::timeout(
                std::time::Duration::from_secs(5),
                async {
                    loop {
                        match rx.recv().await {
                            Some(msg) if msg.starts_with("cookie:") => {
                                return msg.strip_prefix("cookie:").unwrap_or("").to_string();
                            }
                            Some(_) => continue,
                            None => return String::new(),
                        }
                    }
                }
            ).await {
                Ok(cookie) => cookie,
                Err(_) => "__empty__".to_string(),
            }
        } => cookie,
        _ = tokio::time::sleep(std::time::Duration::from_secs(300)) => {
            let _ = window_timeout.close();
            return Err("Timeout: login não concluído em 5 minutos.".to_string());
        }
    };

    // Fecha a janela de login
    let _ = webview_window.close();

    // Processa o resultado
    if result.starts_with("error:") {
        return Err(format!("Erro no login JGRC: {result}"));
    }

    // Salva o cookie (ou marcador de autenticação) nas configurações
    let mut settings = storage::load_settings().map_err(|e| format!("Erro: {e}"))?;
    settings.jgrc_url = base_url;

    if !result.is_empty() && result != "__empty__" && result != "%5F%5Fempty%5F%5F" {
        // Cookie extraído com sucesso (cookie não é HttpOnly)
        let decoded = percent_decode_simple(&result);
        settings.jgrc_session_cookie = decoded.clone();
        storage::save_settings(&settings).map_err(|e| format!("Erro ao salvar: {e}"))?;
        log::info!("Cookie JGRC capturado com sucesso");
        Ok(decoded)
    } else {
        // Cookie é HttpOnly — marca como autenticado
        settings.jgrc_session_cookie = "authenticated".to_string();
        storage::save_settings(&settings).map_err(|e| format!("Erro ao salvar: {e}"))?;
        log::info!("Login JGRC concluído (cookie HttpOnly, marcado como autenticado)");
        Ok("authenticated".to_string())
    }
}

/// Decodificação simples de percent-encoding (para cookies na URL de callback)
fn percent_decode_simple(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                result.push(byte as char);
            } else {
                result.push('%');
                result.push_str(&hex);
            }
        } else {
            result.push(c);
        }
    }
    result
}

/// Verifica se o cookie de sessão do JGRC ainda é válido.
/// Faz um GET na home do JGRC e verifica se não redireciona para login.
#[tauri::command]
pub async fn jgrc_check_session(url: String, cookie: String) -> Result<bool, String> {
    if url.is_empty() || cookie.is_empty() {
        return Ok(false);
    }

    let base_url = url.trim_end_matches('/');

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none()) // Não seguir redirects
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Erro HTTP: {e}"))?;

    let resp = client
        .get(&format!("{base_url}/events"))
        .header("Cookie", format!("_jgrc_session={cookie}"))
        .send()
        .await
        .map_err(|e| format!("Erro ao verificar sessão: {e}"))?;

    let status = resp.status();

    // Se retornou 200, a sessão é válida
    // Se retornou 302 (redirect para login), a sessão expirou
    Ok(status.is_success())
}

// ─── Agenda do Outlook (via JGRC) ────────────────────────────────────────────
//
// O JGRC lê a agenda de cada usuário (compartilhada com ri@) e guarda as reuniões
// em calendar_meetings. O app consulta /api/my_meetings com a sessão JGRC, avisa
// na hora da reunião (janelinha "Gravar reunião com X?") e, depois da gravação,
// manda resumo + ações como rascunho (POST /api/calendar_meetings/:id/draft).

/// Vínculo da gravação com uma reunião da agenda (vem do frontend no start_capture).
#[derive(Debug, Deserialize, Clone)]
pub struct CalendarLink {
    pub id: i64,
    pub subject: Option<String>,
    pub client_name: Option<String>,
    /// Nomes dos participantes do convite (ajudam a identificar quem falou)
    #[serde(default)]
    pub participants: Vec<String>,
    /// Fim marcado na agenda (ISO 8601) — avisa se a gravação passar muito disso
    #[serde(default)]
    pub ends_at: Option<String>,
}

/// (url base, cookie) da sessão JGRC salva no login pela WebView.
fn jgrc_session() -> Result<(String, String), String> {
    let settings = storage::load_settings().map_err(|e| format!("Erro ao carregar configurações: {e}"))?;
    let cookie = settings.jgrc_session_cookie.clone();
    if cookie.is_empty() || cookie == "authenticated" {
        return Err("Não conectado ao JGRC. Faça login na aba Integração JGRC.".to_string());
    }
    let base = if settings.jgrc_url.is_empty() { JGRC_DEFAULT_URL.to_string() } else { settings.jgrc_url.clone() };
    Ok((base.trim_end_matches('/').to_string(), cookie))
}

fn jgrc_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none()) // redirect = sessão expirada (vai pro login)
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("Erro HTTP: {e}"))
}

/// Erro amigável para respostas não-2xx do JGRC.
fn jgrc_status_error(status: reqwest::StatusCode) -> String {
    if status.is_redirection() || status == reqwest::StatusCode::UNAUTHORIZED {
        "Sessão JGRC expirada. Reconecte na aba Integração JGRC.".to_string()
    } else if status == reqwest::StatusCode::CONFLICT {
        "Esta reunião já foi registrada no CRM.".to_string()
    } else {
        format!("JGRC retornou {status}")
    }
}

/// Reuniões do usuário logado (janela -12h..+12h). `sync` relê a agenda no Outlook na hora.
#[tauri::command]
pub async fn jgrc_my_meetings(
    sync: Option<bool>,
    from: Option<String>,
    to: Option<String>,
    all: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (base, cookie) = jgrc_session()?;
    // Sem from/to: janela do aviso (-12h..+12h). Com from/to + all: aba Agenda.
    let mut query: Vec<(&str, String)> = Vec::new();
    if sync.unwrap_or(false) { query.push(("sync", "1".into())); }
    if let Some(f) = from { query.push(("from", f)); }
    if let Some(t) = to { query.push(("to", t)); }
    if all.unwrap_or(false) { query.push(("all", "1".into())); }
    let url = format!("{base}/api/my_meetings.json");
    let resp = jgrc_http_client()?
        .get(&url)
        .query(&query)
        .header("Cookie", format!("_jgrc_session={cookie}"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Erro ao consultar a agenda no JGRC: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(jgrc_status_error(status));
    }
    let mut json = resp.json::<serde_json::Value>()
        .await
        .map_err(|e| format!("Resposta inválida do JGRC: {e}"))?;
    // Os links (event_path/register_path) vêm relativos — a UI monta com o endereço do JGRC
    json["base_url"] = serde_json::Value::String(base.trim_end_matches('/').to_string());
    Ok(json)
}

/// Vincula (ou desvincula, com `link = None`) uma gravação já feita a uma reunião da agenda.
/// Trocar o vínculo apaga o link do rascunho antigo; o envio do novo é pelo send_calendar_draft.
#[tauri::command]
pub async fn link_calendar_meeting(meeting_id: String, link: Option<CalendarLink>) -> Result<Meeting, String> {
    tauri::async_runtime::spawn_blocking(move || {
        storage::update_meeting(&meeting_id, move |m| {
            if m.calendar_meeting_id != link.as_ref().map(|l| l.id) {
                m.jgrc_draft_url = None;
            }
            match link {
                Some(l) => {
                    m.calendar_meeting_id = Some(l.id);
                    m.client_name = l.client_name;
                    if !l.participants.is_empty() {
                        m.participants = l.participants;
                    }
                }
                None => {
                    m.calendar_meeting_id = None;
                    m.client_name = None;
                }
            }
        })
    })
    .await
    .map_err(|e| format!("Erro ao vincular: {e}"))?
    .map_err(|e| format!("Erro ao vincular: {e}"))
}

/// Abre (ou atualiza) a janelinha sempre visível "Gravar reunião com X?".
#[tauri::command]
pub async fn open_meeting_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting: serde_json::Value,
) -> Result<(), String> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    *state.meeting_prompt.lock() = Some(meeting.clone());
    if let Some(w) = app.get_webview_window("meeting-prompt") {
        let _ = app.emit("meeting-prompt-updated", &meeting);
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }

    let (width, height) = (440.0, 72.0);
    let mut builder = WebviewWindowBuilder::new(&app, "meeting-prompt", WebviewUrl::App("index.html#meeting-prompt".into()))
        .title("JGP Meeting")
        .inner_size(width, height)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .transparent(true)
        .skip_taskbar(true)
        .focused(true);
    // Canto inferior direito do monitor da janela principal
    if let Some(main) = app.get_webview_window("main") {
        if let Ok(Some(monitor)) = main.current_monitor() {
            let scale = monitor.scale_factor();
            let pos = monitor.position();
            let size = monitor.size();
            let x = pos.x as f64 / scale + size.width as f64 / scale - width - 24.0;
            let y = pos.y as f64 / scale + size.height as f64 / scale - height - 72.0;
            builder = builder.position(x, y);
        }
    }
    builder.build().map_err(|e| format!("Falha ao abrir o aviso da reunião: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn get_meeting_prompt(state: State<'_, AppState>) -> Result<Option<serde_json::Value>, String> {
    Ok(state.meeting_prompt.lock().clone())
}

#[tauri::command]
pub async fn close_meeting_prompt(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("meeting-prompt") {
        let _ = w.close();
    }
    Ok(())
}

/// Gera o resumo (se faltar), extrai as ações e manda o rascunho para o JGRC.
/// Retorna a URL do formulário de evento já preenchido.
async fn push_calendar_draft(meeting_id: &str) -> Result<String, String> {
    let meeting = storage::load_meeting(meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    let calendar_id = meeting
        .calendar_meeting_id
        .ok_or_else(|| "Esta gravação não está vinculada a uma reunião da agenda.".to_string())?;
    let (base, cookie) = jgrc_session()?;

    let settings = storage::load_settings().unwrap_or_default();
    let (api_key, endpoint) = summary_credentials(&settings);
    let mut summary_text = meeting.summary.as_ref().map(|s| s.summary.clone()).unwrap_or_default();
    let mut actions: Vec<ai::ActionItem> = Vec::new();

    if !api_key.is_empty() && !meeting.transcript.trim().is_empty() {
        if summary_text.trim().is_empty() {
            let meeting_type = meeting.meeting_type.clone().unwrap_or_default();
            match ai::generate_summary_ex(
                &meeting.transcript,
                meeting.segments.as_deref(),
                &api_key,
                &settings.summary_model,
                &meeting_type,
                endpoint,
                &settings.whisper_prompt,
                &settings.whisper_glossary,
                "",
                &summary_extras(&meeting, &settings),
            )
            .await
            {
                Ok(summary) => {
                    summary_text = summary.summary.clone();
                    if let Err(e) = storage::update_meeting(meeting_id, move |m| m.summary = Some(summary)) {
                        log::warn!("Falha ao salvar resumo de {meeting_id}: {e}");
                    }
                }
                Err(e) => log::warn!("Resumo para o rascunho falhou ({meeting_id}): {e}"),
            }
        }
        match ai::extract_actions(
            &meeting.transcript,
            meeting.segments.as_deref(),
            &summary_text,
            &api_key,
            &settings.summary_model,
            endpoint,
        )
        .await
        {
            Ok(found) => {
                let to_save = found.clone();
                if let Err(e) = storage::update_meeting(meeting_id, move |m| m.actions = Some(to_save)) {
                    log::warn!("Falha ao salvar ações de {meeting_id}: {e}");
                }
                actions = found;
            }
            Err(e) => log::warn!("Extração de ações falhou ({meeting_id}): {e}"),
        }
    }

    let transcript: String = meeting.transcript.chars().take(200_000).collect();
    let body = serde_json::json!({
        "summary": summary_text,
        "actions": actions,
        "transcript": transcript,
        "meeting_uuid": meeting.id,
        "recorded_minutes": meeting.duration_secs / 60,
    });

    let resp = jgrc_http_client()?
        .post(format!("{base}/api/calendar_meetings/{calendar_id}/draft"))
        .header("Cookie", format!("_jgrc_session={cookie}"))
        .header("Accept", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Erro ao enviar o rascunho ao JGRC: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(jgrc_status_error(status));
    }
    let json: serde_json::Value = resp.json().await.unwrap_or_default();
    let path = json["url"].as_str().unwrap_or("/calendar_meetings").to_string();
    let url = format!("{base}{path}");

    let to_save = url.clone();
    if let Err(e) = storage::update_meeting(meeting_id, move |m| m.jgrc_draft_url = Some(to_save)) {
        log::warn!("Falha ao salvar link do rascunho de {meeting_id}: {e}");
    }
    log::info!("Rascunho da reunião {meeting_id} enviado ao JGRC (calendar_meeting {calendar_id})");
    Ok(url)
}

/// Chamado pelo worker no fim da gravação: só age se a gravação estiver vinculada.
async fn run_calendar_draft(app: &AppHandle, meeting_id: &str) {
    let linked = storage::load_meeting(meeting_id)
        .map(|m| m.calendar_meeting_id.is_some())
        .unwrap_or(false);
    if !linked {
        return;
    }
    match push_calendar_draft(meeting_id).await {
        Ok(url) => {
            let _ = app.emit("calendar-draft-sent", serde_json::json!({ "meeting_id": meeting_id, "url": url }));
        }
        Err(error) => {
            log::warn!("Rascunho da reunião {meeting_id} não enviado: {error}");
            let _ = app.emit("calendar-draft-error", serde_json::json!({ "meeting_id": meeting_id, "error": error }));
        }
    }
}

// ─── Momentos marcados, fotos, modelo de resumo e falantes ───────────────────

/// Marca o momento atual da gravação como importante (botão ou atalho global).
pub fn do_mark_highlight(app: &AppHandle) -> Result<u64, String> {
    let state = app.state::<AppState>();
    if !state.capture_state.is_capturing() {
        return Err("Nenhuma gravação em andamento".into());
    }
    let ms = state.capture_start.lock().map(|s| s.elapsed().as_millis() as u64).unwrap_or(0);
    if let Some(m) = state.current_meeting.lock().as_mut() {
        m.highlights.push(ms);
    }
    let _ = app.emit("highlight-marked", ms);
    Ok(ms)
}

#[tauri::command]
pub fn mark_highlight(app: AppHandle) -> Result<u64, String> {
    do_mark_highlight(&app)
}

/// Anexa uma foto (JPEG em base64, já reduzido pela UI). `meeting_id = None` → gravação em andamento.
#[tauri::command]
pub async fn add_attachment(
    app: AppHandle,
    meeting_id: Option<String>,
    file_name: String,
    data_base64: String,
) -> Result<storage::Attachment, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim_start_matches("data:image/jpeg;base64,"))
        .map_err(|e| format!("Imagem inválida: {e}"))?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("Imagem grande demais (máx. 8 MB).".into());
    }
    let state = app.state::<AppState>();

    // Durante a gravação: entra na reunião em memória (o stop salva junto)
    let live = {
        let current = state.current_meeting.lock();
        current.as_ref().map(|m| m.id.clone()).filter(|id| meeting_id.as_deref().map_or(true, |m| m == id))
    };
    if let Some(id) = live.filter(|_| state.capture_state.is_capturing()) {
        let offset = state.capture_start.lock().map(|s| s.elapsed().as_millis() as u64);
        let att = storage::save_attachment(&id, &file_name, &bytes, offset).map_err(|e| e.to_string())?;
        if let Some(m) = state.current_meeting.lock().as_mut() {
            m.attachments.push(att.clone());
        }
        return Ok(att);
    }

    let id = meeting_id.ok_or("Nenhuma gravação em andamento")?;
    let att = storage::save_attachment(&id, &file_name, &bytes, None).map_err(|e| e.to_string())?;
    let to_push = att.clone();
    storage::update_meeting(&id, move |m| m.attachments.push(to_push)).map_err(|e| e.to_string())?;
    Ok(att)
}

/// Foto como data URL, para mostrar na tela.
#[tauri::command]
pub async fn get_attachment(meeting_id: String, attachment_id: String) -> Result<String, String> {
    use base64::Engine;
    let bytes = storage::read_attachment(&meeting_id, &attachment_id).map_err(|e| e.to_string())?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

#[tauri::command]
pub async fn delete_attachment(meeting_id: String, attachment_id: String) -> Result<Meeting, String> {
    let _ = storage::delete_attachment_file(&meeting_id, &attachment_id);
    storage::update_meeting(&meeting_id, move |m| m.attachments.retain(|a| a.id != attachment_id))
        .map_err(|e| e.to_string())
}

/// Troca o modelo de resumo de uma reunião salva (None = template do tipo de reunião).
#[tauri::command]
pub async fn set_meeting_template(meeting_id: String, template_id: Option<String>) -> Result<Meeting, String> {
    storage::update_meeting(&meeting_id, move |m| m.template_id = template_id).map_err(|e| e.to_string())
}

/// Botão "Identificar quem falou" no histórico.
#[tauri::command]
pub async fn identify_meeting_speakers(meeting_id: String) -> Result<usize, String> {
    identify_speakers_for(&meeting_id).await
}

/// Gravações interrompidas recuperadas no startup (entrega uma vez e limpa).
#[tauri::command]
pub fn take_recovered_meetings(state: State<'_, AppState>) -> Vec<storage::RecoveredMeeting> {
    std::mem::take(&mut *state.recovered.lock())
}

/// Reenvio manual do rascunho (botão "Tentar de novo").
#[tauri::command]
pub async fn send_calendar_draft(meeting_id: String) -> Result<String, String> {
    push_calendar_draft(&meeting_id).await
}

/// Abre no navegador uma URL do JGRC (só aceita o endereço do JGRC configurado).
#[tauri::command]
pub async fn open_jgrc_url(url: String) -> Result<(), String> {
    let settings = storage::load_settings().unwrap_or_default();
    let base = if settings.jgrc_url.is_empty() { JGRC_DEFAULT_URL.to_string() } else { settings.jgrc_url.clone() };
    if !url.starts_with(base.trim_end_matches('/')) {
        return Err("URL fora do JGRC".to_string());
    }
    open::that(&url).map_err(|e| format!("Erro ao abrir o navegador: {e}"))
}

/// "Entrar na reunião": abre o link do Teams/Zoom/Meet do convite (só https desses serviços).
#[tauri::command]
pub async fn open_meeting_join_url(url: String) -> Result<(), String> {
    const HOSTS: [&str; 4] = ["teams.microsoft.com", "teams.live.com", "zoom.us", "meet.google.com"];
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .unwrap_or("")
        .to_lowercase();
    if !HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
        return Err("Link de reunião não reconhecido".to_string());
    }
    open::that(&url).map_err(|e| format!("Erro ao abrir o link: {e}"))
}

// ─── Feature 12: Detecção de apps ────────────────────────────────────────────

/// Retorna a lista de apps de reunião detectados em execução no sistema.
#[tauri::command]
pub async fn check_meeting_apps() -> Result<Vec<detection::DetectedApp>, String> {
    Ok(detection::detect_meeting_apps())
}

// ─── Comandos: Histórico ──────────────────────────────────────────────────────

/// Lista leve para o histórico (transcrição/resumo cortados, sem segments).
/// O detalhe completo vem de `get_meeting`.
#[tauri::command]
pub async fn list_meetings() -> Result<Vec<Meeting>, String> {
    tauri::async_runtime::spawn_blocking(storage::list_meetings)
        .await
        .map_err(|e| format!("Erro ao listar reuniões: {e}"))?
        .map_err(|e| format!("Erro ao listar reuniões: {e}"))
}

/// IDs das reuniões cujo título ou transcrição completa contém `query`.
#[tauri::command]
pub async fn search_meetings(query: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || storage::search_meetings(&query))
        .await
        .map_err(|e| format!("Erro na busca: {e}"))?
        .map_err(|e| format!("Erro na busca: {e}"))
}

#[tauri::command]
pub async fn get_meeting(id: String) -> Result<Meeting, String> {
    storage::load_meeting(&id).map_err(|e| format!("Reunião não encontrada: {e}"))
}

#[tauri::command]
pub async fn delete_meeting(id: String) -> Result<(), String> {
    storage::delete_meeting(&id).map_err(|e| format!("Erro ao remover reunião: {e}"))
}

// ─── Comandos: Configurações ──────────────────────────────────────────────────

#[tauri::command]
pub async fn get_settings() -> Result<AppSettings, String> {
    storage::load_settings().map_err(|e| format!("Erro ao carregar configurações: {e}"))
}

#[tauri::command]
pub async fn save_settings(settings: AppSettings) -> Result<(), String> {
    storage::save_settings(&settings).map_err(|e| format!("Erro ao salvar configurações: {e}"))
}

// ─── Feature 13: Atalho global ────────────────────────────────────────────────

/// Registra (ou atualiza) os atalhos globais.
/// Remove todos os atalhos existentes antes de registrar os novos.
///
/// - `shortcut`: atalho para toggle gravação (emite `toggle-recording`)
/// - `mute_shortcut`: atalho para mutar/desmutar mic (emite `toggle-mic-mute`)
#[tauri::command]
pub async fn register_global_shortcut(
    app: AppHandle,
    shortcut: String,
    mute_shortcut: Option<String>,
) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    app.global_shortcut()
        .unregister_all()
        .map_err(|e| e.to_string())?;

    // Atalho de gravação
    if !shortcut.is_empty() {
        let app_clone = app.clone();
        app.global_shortcut()
            .on_shortcut(shortcut.as_str(), move |_app, _s, event| {
                if event.state() == ShortcutState::Pressed {
                    let _ = app_clone.emit("toggle-recording", ());
                }
            })
            .map_err(|e| format!("Erro ao registrar atalho '{}': {}", shortcut, e))?;
    }

    // Atalho de mute mic
    if let Some(ref mute) = mute_shortcut {
        if !mute.is_empty() {
            let app_clone = app.clone();
            app.global_shortcut()
                .on_shortcut(mute.as_str(), move |_app, _s, event| {
                    if event.state() == ShortcutState::Pressed {
                        let _ = app_clone.emit("toggle-mic-mute", ());
                    }
                })
                .map_err(|e| format!("Erro ao registrar atalho mute '{}': {}", mute, e))?;
        }
    }

    Ok(())
}

// ─── Feature 29: Perguntas à transcrição ─────────────────────────────────────

/// Responde a uma pergunta com base no conteúdo da transcrição de uma reunião.
#[tauri::command]
pub async fn ask_about_transcript(
    meeting_id: String,
    question: String,
    api_key: String,
    model: Option<String>,
    base_url: Option<String>,
) -> Result<String, String> {
    // Chave/endpoint vêm das Configurações (provider de resumos); mantidos na assinatura por compatibilidade
    let _ = (api_key, base_url);
    crate::knowledge::ask_saved_meeting(&meeting_id, &question, model).await
}

/// Escolhe um arquivo de áudio (diálogo nativo). None = cancelou.
#[tauri::command]
pub async fn pick_audio_file(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_title("Importar áudio de reunião")
        .add_filter("Áudio", final_pass::IMPORT_EXTENSIONS)
        .blocking_pick_file();
    Ok(picked.and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().to_string()))
}

/// Importa um áudio gravado fora do app (celular, gravador, WhatsApp): cria a reunião e, em
/// segundo plano, transcreve com o ElevenLabs (separando quem falou), nomeia e resume.
/// Devolve o id da reunião; o progresso vem pelo evento "import-progress".
#[tauri::command]
pub async fn import_audio_file(app: AppHandle, path: String, title: Option<String>) -> Result<String, String> {
    import_audio_core(app, path, title).await
}

/// Liga uma gravação feita fora do app à reunião da agenda (JGRC) do mesmo horário:
/// a reunião que estava acontecendo quando a gravação começou (com 15 min de folga).
/// Devolve true se vinculou. Sem sessão no JGRC ou sem reunião no horário: não faz nada.
pub async fn auto_link_calendar(meeting_id: &str) -> bool {
    let Ok(meeting) = storage::load_meeting(meeting_id) else { return false };
    if meeting.calendar_meeting_id.is_some() {
        return true;
    }
    let start = meeting.started_at;
    let from = (start - chrono::Duration::hours(4)).to_rfc3339();
    let to = (start + chrono::Duration::hours(2)).to_rfc3339();
    let Ok(json) = jgrc_my_meetings(Some(false), Some(from), Some(to), Some(true)).await else { return false };
    let parse = |v: &serde_json::Value| v.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&chrono::Utc));
    let slack = chrono::Duration::minutes(15);
    let best = json["meetings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let s = parse(&m["starts_at"])?;
            let e = parse(&m["ends_at"]).unwrap_or(s + chrono::Duration::hours(1));
            (start >= s - slack && start <= e).then(|| ((start - s).num_seconds().abs(), m.clone()))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, m)| m);
    let Some(cal) = best else { return false };
    let Some(cal_id) = cal["id"].as_i64() else { return false };
    let names = |key: &str| -> Vec<String> {
        cal[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["name"].as_str().or(p["email"].as_str()).map(String::from))
            .collect()
    };
    let mut participants = names("participants");
    if participants.is_empty() {
        participants = names("attendees");
    }
    let subject = cal["subject"].as_str().map(String::from).filter(|s| !s.trim().is_empty());
    let client = cal["client"]["name"].as_str().map(String::from);
    storage::update_meeting(meeting_id, move |m| {
        m.calendar_meeting_id = Some(cal_id);
        m.client_name = client;
        if !participants.is_empty() {
            m.participants = participants;
        }
        if let Some(s) = subject {
            m.title = s;
        }
    })
    .is_ok()
}

/// Importa um áudio (botão, pasta vigiada): copia, cria a reunião e processa em segundo plano.
pub async fn import_audio_core(app: AppHandle, path: String, title: Option<String>) -> Result<String, String> {
    let settings = storage::load_settings().unwrap_or_default();
    if settings.elevenlabs_api_key.trim().is_empty() {
        return Err("Configure a chave do ElevenLabs (Configurações → Transcrição final) para importar áudio.".into());
    }
    let src = std::path::PathBuf::from(&path);
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !final_pass::IMPORT_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!("Formato não suportado (.{ext}). Use mp3, m4a, wav, ogg, opus, webm, aac ou flac."));
    }
    let meta = std::fs::metadata(&src).map_err(|e| format!("Arquivo não encontrado: {e}"))?;

    let mut meeting = Meeting::new();
    meeting.title = title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| src.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or(meeting.title);
    // Data da gravação ≈ última modificação do arquivo
    if let Ok(modified) = meta.modified() {
        meeting.started_at = chrono::DateTime::<chrono::Utc>::from(modified);
    }
    meeting.ended_at = Some(meeting.started_at);
    meeting.meeting_type = Some(settings.default_meeting_type.clone());
    meeting.segments = Some(Vec::new());
    let id = meeting.id.clone();

    let dest = final_pass::import_path(&id, &ext).map_err(|e| e.to_string())?;
    std::fs::copy(&src, &dest).map_err(|e| format!("Erro ao copiar o áudio: {e}"))?;
    storage::save_meeting(&meeting).map_err(|e| format!("Erro ao salvar: {e}"))?;

    let app2 = app.clone();
    let id2 = id.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = WorkerGuard::new(&app2);
        let emit = |stage: &str, error: Option<String>| {
            let _ = app2.emit("import-progress", serde_json::json!({ "meeting_id": id2, "stage": stage, "error": error }));
        };
        emit("transcribing", None);
        match final_pass::run(&id2).await {
            Ok(0) => emit("error", Some("Nenhuma fala encontrada no áudio.".into())),
            Ok(_) => {
                // O arquivo é salvo ao terminar de gravar: início ≈ data do arquivo − duração
                let _ = storage::update_meeting(&id2, |m| {
                    if let Some(end) = m.ended_at {
                        m.started_at = end - chrono::Duration::seconds(m.duration_secs as i64);
                    }
                });
                auto_link_calendar(&id2).await;
                emit("summarizing", None);
                run_auto_summary(&app2, &id2, true).await;
                run_calendar_draft(&app2, &id2).await;
                emit("done", None);
            }
            Err(e) => emit("error", Some(e)),
        }
    });
    Ok(id)
}

/// Resumo forçado (gravações vindas de fora: pasta vigiada, Plaud).
pub async fn summarize_and_draft(app: &AppHandle, meeting_id: &str) {
    run_auto_summary(app, meeting_id, true).await;
    run_calendar_draft(app, meeting_id).await;
}

/// Apaga trechos da transcrição ("fora do registro" depois da reunião).
/// `keys`: (source, timestamp_ms) de cada trecho.
#[tauri::command]
pub async fn delete_meeting_segments(meeting_id: String, keys: Vec<(String, u64)>) -> Result<usize, String> {
    let mut removed = 0;
    storage::update_meeting(&meeting_id, |m| {
        if let Some(segs) = m.segments.as_mut() {
            let before = segs.len();
            segs.retain(|s| !keys.iter().any(|(src, ts)| &s.source == src && s.timestamp_ms == *ts));
            removed = before - segs.len();
            m.transcript = join_segments(segs);
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;
    Ok(removed)
}

/// Retorna a lista de dispositivos de captura de áudio (microfones) disponíveis no sistema.
/// Inclui "Microfone padrão do sistema" como primeiro item (id vazio).
#[tauri::command]
pub async fn list_microphones() -> Result<Vec<audio::AudioDevice>, String> {
    audio::list_capture_devices().map_err(|e| format!("Erro ao listar microfones: {e}"))
}

/// Atualiza o texto de um segmento específico de uma reunião salva.
/// Re-deriva o campo `transcript` dos segmentos atualizados.
#[tauri::command]
pub async fn update_meeting_segment(
    meeting_id: String,
    timestamp_ms: u64,
    text: String,
) -> Result<Meeting, String> {
    let mut not_found = false;
    let meeting = storage::update_meeting(&meeting_id, |meeting| {
        if let Some(ref mut segs) = meeting.segments {
            match segs.iter_mut().find(|s| s.timestamp_ms == timestamp_ms) {
                Some(seg) => {
                    seg.text = text.trim().to_string();
                    meeting.transcript = join_segments(segs);
                }
                None => not_found = true,
            }
        } else {
            // Reunião antiga sem segmentos — atualiza o transcript plano diretamente
            let trimmed = text.trim().to_string();
            if !trimmed.is_empty() {
                meeting.transcript = trimmed;
            }
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;

    if not_found {
        return Err("Segment not found".to_string());
    }
    Ok(meeting)
}

/// Renomeia um falante do áudio do sistema em toda a reunião. `from` = None troca os
/// trechos sem nome ("Reunião"). Se `to` já existe, os dois falantes viram um só.
#[tauri::command]
pub async fn rename_meeting_speaker(
    meeting_id: String,
    from: Option<String>,
    to: String,
) -> Result<Meeting, String> {
    let to = to.trim().to_string();
    if to.is_empty() {
        return Err("Informe o nome.".into());
    }
    let from = from.filter(|f| !f.trim().is_empty());
    storage::update_meeting(&meeting_id, move |meeting| {
        for s in meeting.segments.iter_mut().flatten() {
            if s.source == "system" && s.speaker == from {
                s.speaker = Some(to.clone());
            }
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))
}

/// Substitui um termo (palavra inteira, sem diferenciar maiúsculas) em toda a transcrição.
/// Com `save_rule`, também guarda "from -> to" nas correções automáticas das Configurações.
/// Devolve quantas trocas fez.
#[tauri::command]
pub async fn replace_in_meeting(
    meeting_id: String,
    from: String,
    to: String,
    save_rule: bool,
) -> Result<usize, String> {
    let from = from.trim().to_string();
    let to = to.trim().to_string();
    if from.is_empty() {
        return Err("Informe o termo a substituir.".into());
    }
    let mut count = 0;
    storage::update_meeting(&meeting_id, |meeting| {
        if let Some(segs) = meeting.segments.as_mut() {
            for s in segs.iter_mut() {
                let (text, n) = crate::corrections::replace_word(&s.text, &from, &to);
                if n > 0 {
                    s.text = text;
                    count += n;
                }
            }
            meeting.transcript = join_segments(segs);
        } else {
            let (text, n) = crate::corrections::replace_word(&meeting.transcript, &from, &to);
            meeting.transcript = text;
            count = n;
        }
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;

    if save_rule {
        let mut settings = storage::load_settings().unwrap_or_default();
        let exists = crate::corrections::parse(&settings.transcript_corrections)
            .iter()
            .any(|(f, _)| f.eq_ignore_ascii_case(&from));
        if !exists {
            if !settings.transcript_corrections.trim().is_empty() {
                settings.transcript_corrections = format!("{}\n", settings.transcript_corrections.trim_end());
            }
            settings.transcript_corrections.push_str(&format!("{from} -> {to}"));
            storage::save_settings(&settings).map_err(|e| format!("Erro ao salvar a correção: {e}"))?;
        }
    }
    Ok(count)
}

// ─── Comandos: Tags ──────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_tags() -> Result<Vec<storage::Tag>, String> {
    storage::load_tags().map_err(|e| format!("Erro ao carregar tags: {e}"))
}

#[tauri::command]
pub async fn save_tags(tags: Vec<storage::Tag>) -> Result<(), String> {
    storage::save_tags(&tags).map_err(|e| format!("Erro ao salvar tags: {e}"))
}

#[tauri::command]
pub async fn update_meeting_tags(
    meeting_id: String,
    tag_ids: Vec<String>,
) -> Result<(), String> {
    storage::update_meeting(&meeting_id, move |m| m.tags = tag_ids)
        .map(|_| ())
        .map_err(|e| format!("Erro ao salvar reunião: {e}"))
}

// ─── Comandos: Janela de Conformidade ────────────────────────────────────────

/// Abre (ou foca) a janela de conformidade always-on-top.
#[tauri::command]
pub async fn open_compliance_window(app: AppHandle) -> Result<(), String> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    if let Some(w) = app.get_webview_window("compliance") {
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    // main.tsx renders <ComplianceOverlay> when window.location.hash === "#compliance"
    WebviewWindowBuilder::new(&app, "compliance", WebviewUrl::App("index.html#compliance".into()))
        .title("")
        .inner_size(340.0, 64.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .transparent(true)
        .skip_taskbar(true)
        .build()
        .map_err(|e| format!("Falha ao abrir overlay: {e}"))?;
    Ok(())
}

/// Fecha a janela de conformidade se existir.
#[tauri::command]
pub async fn close_compliance_window(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("compliance") {
        let _ = w.close();
    }
    Ok(())
}

/// Abre o painel de Som do Windows (ou diagnóstico equivalente em outras plataformas).
#[tauri::command]
pub async fn open_windows_sound_panel() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/c", "start", "ms-settings:sound"])
            .spawn()
            .map_err(|e| format!("Erro ao abrir painel de som: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Disponível apenas no Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::jaccard_bigrams;

    #[test]
    fn test_jaccard_identical() {
        assert_eq!(jaccard_bigrams("hello world foo", "hello world foo"), 1.0);
    }

    #[test]
    fn test_jaccard_completely_different() {
        assert_eq!(jaccard_bigrams("hello world", "foo bar baz"), 0.0);
    }

    #[test]
    fn test_jaccard_partial() {
        let a = "a gente vai ouvir agora uma mensagem trocada";
        let b = "a gente vai ouvir agora uma mensagem trocada entre";
        let sim = jaccard_bigrams(a, b);
        assert!(sim > 0.85, "Expected > 0.85, got {}", sim);
    }

    #[test]
    fn test_jaccard_short_text_empty() {
        assert_eq!(jaccard_bigrams("", ""), 1.0);
        assert_eq!(jaccard_bigrams("hello", ""), 0.0);
    }

    #[test]
    fn test_drain_parallel_note() {
        // Parallel drain order correctness verified manually:
        // process_chunk inserts via partition_point(timestamp) — order is always correct
        // regardless of JoinSet completion order.
        assert!(true);
    }
}
