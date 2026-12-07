/// storage/mod.rs
/// Persistência local de reuniões e configurações em arquivos JSON.
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::ai::MeetingSummary;

// ─── MeetingType (Feature 8) ──────────────────────────────────────────────────

/// Tipo de reunião — determina o template de IA usado na geração do resumo.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MeetingType {
    #[default]
    General,
    Standup,
    OneOnOne,
    Retrospective,
    Commercial,
    Interview,
}

impl MeetingType {
    pub fn label(&self) -> &'static str {
        match self {
            Self::General => "Reunião Geral",
            Self::Standup => "Daily Standup",
            Self::OneOnOne => "1:1",
            Self::Retrospective => "Retrospectiva",
            Self::Commercial => "Comercial",
            Self::Interview => "Entrevista",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::General => "🏢",
            Self::Standup => "⚡",
            Self::OneOnOne => "👥",
            Self::Retrospective => "🔄",
            Self::Commercial => "💼",
            Self::Interview => "🎯",
        }
    }
}

// ─── Tag ──────────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Tag {
    pub id: String,
    pub name: String,
    /// One of the 10 fixed hex color values from the frontend palette
    pub color: String,
}

// ─── TranscriptSegment ────────────────────────────────────────────────────────

/// Um segmento de fala da transcrição, com fonte e timestamp.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TranscriptSegment {
    /// "mic" ou "system"
    pub source: String,
    /// Milissegundos desde o início da gravação (start do chunk, não o fim)
    pub timestamp_ms: u64,
    pub text: String,
    /// Quem falou (só no áudio do sistema), identificado pela IA depois da gravação
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// Foto anexada à reunião (slide, quadro, documento) — entra no resumo.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Attachment {
    pub id: String,
    pub file_name: String,
    /// Momento da gravação em que foi anexada (ms desde o início), se foi durante
    #[serde(default)]
    pub offset_ms: Option<u64>,
    pub added_at: DateTime<Utc>,
}

/// Modelo de resumo criado pelo usuário (Configurações → Modelos de resumo).
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SummaryTemplate {
    pub id: String,
    pub name: String,
    /// O que o resumo deve cobrir e em que formato
    pub instructions: String,
}

fn default_summary_templates() -> Vec<SummaryTemplate> {
    vec![
        SummaryTemplate {
            id: "alocador".into(),
            name: "Reunião com alocador".into(),
            instructions: "Organize em seções curtas: Perfil do investidor (tipo, tamanho, mandato, \
                restrições); Fundos e estratégias discutidos; Interesse demonstrado (aplicar, resgatar, \
                valores e prazos citados); Objeções e dúvidas; Concorrentes mencionados; Próximos passos \
                com responsáveis."
                .into(),
        },
        SummaryTemplate {
            id: "due_diligence".into(),
            name: "Due diligence".into(),
            instructions: "Organize por tema da diligência (equipe, processo de investimento, risco, \
                compliance, operacional, ESG). Para cada tema, registre as perguntas feitas e o que foi \
                respondido. Termine com pendências: documentos ou respostas a enviar, com responsável."
                .into(),
        },
    ]
}

// ─── Meeting ──────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub duration_secs: u64,
    pub transcript: String,
    pub summary: Option<MeetingSummary>,
    /// Feature 8: tipo de reunião para template de IA
    pub meeting_type: Option<MeetingType>,
    /// Segmentos de fala com fonte e timestamp (None em reuniões antigas)
    #[serde(default)]
    pub segments: Option<Vec<TranscriptSegment>>,
    /// ID do evento no JGRC após exportação (None = ainda não exportado)
    #[serde(default)]
    pub jgrc_event_id: Option<String>,
    /// URL completa do evento no JGRC (ex: https://jgrc.jgp.com.br/events/123)
    #[serde(default)]
    pub jgrc_event_url: Option<String>,
    /// Tags aplicadas à reunião (lista de IDs de Tag)
    #[serde(default)]
    pub tags: Vec<String>,
    /// Reunião da agenda do Outlook (calendar_meetings no JGRC) vinculada a esta gravação
    #[serde(default)]
    pub calendar_meeting_id: Option<i64>,
    /// Cliente identificado na reunião da agenda
    #[serde(default)]
    pub client_name: Option<String>,
    /// Link do rascunho no JGRC (Reuniões do Outlook → Registrar)
    #[serde(default)]
    pub jgrc_draft_url: Option<String>,
    /// Próximos passos extraídos pela IA (enviados no rascunho do JGRC)
    #[serde(default)]
    pub actions: Option<Vec<crate::ai::ActionItem>>,
    /// Momentos marcados como importantes durante a gravação (ms desde o início)
    #[serde(default)]
    pub highlights: Vec<u64>,
    /// Nomes dos participantes (da reunião da agenda) — ajudam a identificar quem falou
    #[serde(default)]
    pub participants: Vec<String>,
    /// Modelo de resumo do usuário (SummaryTemplate.id); None = template do tipo de reunião
    #[serde(default)]
    pub template_id: Option<String>,
    /// Fotos anexadas (arquivos em meetings/attachments/{id}/)
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Transcrição final aplicada (ex.: "elevenlabs:scribe_v2"); None = só a transcrição ao vivo
    #[serde(default)]
    pub final_pass: Option<String>,
    /// Termos da reunião (fundos, cliente, contatos, participantes) usados na transcrição e no resumo
    #[serde(default)]
    pub vocabulary: Vec<String>,
    /// Temas da reunião ao longo do tempo (linha do tempo do Histórico)
    #[serde(default)]
    pub chapters: Vec<crate::ai::Chapter>,
    /// Mapa da reunião (one-pager visual gerado pela IA; formato em ai::generate_visual)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<serde_json::Value>,
}

impl Meeting {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            title: format!("Reunião {}", chrono::Local::now().format("%d/%m/%Y %H:%M")),
            started_at: Utc::now(),
            ended_at: None,
            duration_secs: 0,
            transcript: String::new(),
            summary: None,
            meeting_type: None,
            segments: None,
            jgrc_event_id: None,
            jgrc_event_url: None,
            tags: Vec::new(),
            calendar_meeting_id: None,
            client_name: None,
            jgrc_draft_url: None,
            actions: None,
            highlights: Vec::new(),
            participants: Vec::new(),
            template_id: None,
            attachments: Vec::new(),
            final_pass: None,
            vocabulary: Vec::new(),
            chapters: Vec::new(),
            visual: None,
        }
    }
}

impl Default for Meeting {
    fn default() -> Self {
        Self::new()
    }
}

// ─── CalibrationSnapshot ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationSnapshot {
    pub name: String,
    pub created_at: String,
    pub mic_auto_gain: bool,
    pub mic_gain_max: f32,
    pub mic_silence_threshold: f32,
    pub mic_noise_gate_ratio: f32,
    pub mic_noise_gate_hold_secs: f32,
}

// ─── AppSettings ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppSettings {
    pub openai_api_key: String,
    #[serde(default = "default_language")]
    pub transcription_language: String,
    pub summary_model: String,
    pub chunk_duration_secs: f32,

    /// Provider de transcrição: "openai", "groq", "google_cloud", "local"
    #[serde(default = "default_transcription_provider")]
    pub transcription_provider: String,

    /// API key do Groq (para whisper-large-v3-turbo)
    #[serde(default)]
    pub groq_api_key: String,

    /// API key do Google Cloud (legado — mantido apenas para não quebrar settings.json existente)
    #[serde(default)]
    pub google_cloud_api_key: String,

    /// API key do OpenRouter (para geração de resumos com qualquer modelo)
    #[serde(default)]
    pub openrouter_api_key: String,

    /// Provider usado para geração de resumos: "openai" | "openrouter"
    #[serde(default = "default_summary_provider")]
    pub summary_provider: String,

    /// Feature 1: amostras com RMS abaixo deste valor são descartadas (não vão ao Whisper)
    pub silence_threshold: f32,

    /// Feature 5: captura microfone junto com o áudio do sistema.
    /// Default true: sem o mic ativo, a voz do próprio usuário não é capturada
    /// (WASAPI loopback só capta o que sai nos alto-falantes).
    #[serde(default = "default_capture_mic")]
    pub capture_microphone: bool,

    /// Feature 8: tipo de reunião padrão
    pub default_meeting_type: MeetingType,

    /// Feature 13: atalho global para iniciar/parar gravação (ex: "ctrl+shift+r")
    #[serde(default = "default_hotkey")]
    pub global_hotkey: String,

    /// Atalho global para mutar/desmutar microfone (ex: "ctrl+shift+m")
    #[serde(default = "default_mute_hotkey")]
    pub mute_mic_hotkey: String,

    /// Atalho global para pausar/retomar transcrição (ex: "ctrl+shift+p")
    #[serde(default = "default_pause_hotkey")]
    pub pause_hotkey: String,

    /// Feature 15: gerar resumo automaticamente ao parar a gravação
    #[serde(default)]
    pub auto_summary: bool,

    /// Detecta o fim da reunião (silêncio prolongado / horário da agenda) e avisa
    #[serde(default = "default_true")]
    pub auto_end_detection: bool,

    /// Minutos sem fala (chamada e microfone) para considerar que a reunião acabou
    #[serde(default = "default_end_silence_minutes")]
    pub end_silence_minutes: u32,

    /// Depois do aviso de silêncio, para e finaliza sozinho se ninguém responder
    #[serde(default = "default_true")]
    pub auto_stop_on_silence: bool,

    /// Pasta vigiada: áudios que chegam nela (ex.: OneDrive, do celular) viram reuniões
    #[serde(default)]
    pub inbox_enabled: bool,
    #[serde(default)]
    pub inbox_folder: String,

    /// Fechar a janela deixa o app na bandeja do Windows (em vez de encerrar)
    #[serde(default = "default_true")]
    pub close_to_tray: bool,

    /// Depois do resumo, a IA sugere fatos para a Memória (aguardam aprovação)
    #[serde(default = "default_true")]
    pub memory_suggestions: bool,

    /// Microfone selecionado pelo usuário (ID WASAPI).
    /// String vazia = microfone padrão do sistema.
    #[serde(default)]
    pub selected_microphone: String,

    /// Ganho automático (AGC) do microfone: normaliza o volume para melhorar transcrição.
    /// Default true — microfones geralmente têm volume mais baixo que loopback do sistema.
    #[serde(default = "default_true")]
    pub mic_auto_gain: bool,

    /// Fator de ganho máximo aplicado ao microfone quando AGC está ativo.
    /// Valores típicos: 2.0–8.0. Default 4.0 = amplifica até 4x o volume original.
    #[serde(default = "default_mic_gain")]
    pub mic_gain_max: f32,

    /// Threshold de silêncio separado para o microfone.
    /// Default 0.003 — mais sensível que o padrão do sistema (0.005) porque
    /// microfones tipicamente captam sinal mais fraco.
    #[serde(default = "default_mic_silence_threshold")]
    pub mic_silence_threshold: f32,

    /// Noise gate adaptativo: multiplica o baseline de ruído ambiente por este fator
    /// para definir o threshold dinâmico. 0.0 = desativado (usa mic_silence_threshold fixo).
    /// Ex: 3.0 = só passa som 3× acima do ruído ambiente da sala.
    #[serde(default = "default_noise_gate_ratio")]
    pub mic_noise_gate_ratio: f32,

    /// Segundos de hold após detectar voz: continua enviando áudio mesmo abaixo do
    /// threshold por este tempo, evitando cortar fim de palavras/frases.
    #[serde(default = "default_noise_gate_hold")]
    pub mic_noise_gate_hold_secs: f32,

    /// Ganho automático (AGC) para o áudio do sistema (loopback).
    /// Default true — áudio do Teams/Zoom via loopback pode ser muito baixo dependendo
    /// do volume do Windows, causando chunks descartados como silenciosos.
    #[serde(default = "default_true")]
    pub system_auto_gain: bool,

    /// Fator de ganho máximo para o áudio do sistema quando AGC está ativo.
    /// Default 3.0 — menor que mic (4.0) pois loopback geralmente é menos distorcido.
    #[serde(default = "default_system_gain")]
    pub system_gain_max: f32,

    /// Prompt de contexto enviado ao Whisper para melhorar a transcrição.
    /// Ex: "Reunião de investimentos na JGP, gestora de fundos."
    #[serde(default)]
    pub whisper_prompt: String,

    /// Termos, nomes próprios ou siglas enviados ao Whisper como vocabulário de contexto.
    /// Separados por vírgula ou nova linha. Ex: "JGP, Vorcaro, CDI"
    #[serde(default)]
    pub whisper_glossary: String,

    /// Correções automáticas aplicadas ao texto transcrito, uma por linha:
    /// "errado -> certo" (palavra inteira, sem diferenciar maiúsculas). Ex: "fidique -> FIDC"
    #[serde(default)]
    pub transcript_corrections: String,

    /// Padrões (substring, case-insensitive) que indicam hallucination do Whisper.
    /// Se qualquer padrão aparecer no texto transcrito, o segmento é descartado.
    /// Default inclui padrões comuns em PT-BR e EN (ex: "se inscreva", "thanks for watching").
    #[serde(default = "default_hallucination_patterns")]
    pub hallucination_patterns: Vec<String>,

    // ─── Integração JGRC ──────────────────────────────────────────────────────
    /// URL base do JGRC (ex: "http://localhost:3000")
    #[serde(default)]
    pub jgrc_url: String,
    /// E-mail para login no JGRC
    #[serde(default)]
    pub jgrc_email: String,
    /// Senha para login no JGRC
    #[serde(default)]
    pub jgrc_password: String,

    /// Tema da interface: "dark", "light" ou "system"
    #[serde(default = "default_theme")]
    pub theme: String,

    /// Cookie de sessão do JGRC capturado via WebView login
    #[serde(default)]
    pub jgrc_session_cookie: String,

    // Campos legados — mantidos com serde(default) para não quebrar settings.json existente
    #[serde(default)]
    pub jgrc_token: String,
    #[serde(default)]
    pub jgrc_event_type_id: String,
    #[serde(default)]
    pub jgrc_responsible_id: String,

    /// Wizard de configuração inicial foi concluído
    #[serde(default)]
    pub setup_done: bool,

    /// Empresa associada à reunião: "jgp" | "regia" | None
    #[serde(default)]
    pub company: Option<String>,

    /// Perfis de calibração salvos pelo usuário (max 3).
    #[serde(default)]
    pub calibration_snapshots: Vec<CalibrationSnapshot>,

    /// Atalho global para marcar um momento importante durante a gravação
    #[serde(default = "default_highlight_hotkey")]
    pub highlight_hotkey: String,

    /// Modelos de resumo do usuário (além dos tipos de reunião)
    #[serde(default = "default_summary_templates")]
    pub summary_templates: Vec<SummaryTemplate>,

    /// Identificar quem falou no áudio do sistema ao fim da gravação (uma chamada extra à IA)
    #[serde(default = "default_true")]
    pub identify_speakers: bool,

    /// Modelo de transcrição da OpenAI: "gpt-4o-transcribe" (padrão) ou "whisper-1"
    #[serde(default = "default_openai_transcription_model")]
    pub openai_transcription_model: String,

    /// Transcrição final ao parar: "" (desligada) ou "elevenlabs" (Scribe v2, separa por voz)
    #[serde(default)]
    pub final_pass_provider: String,
    #[serde(default)]
    pub elevenlabs_api_key: String,
    /// Pede ao ElevenLabs para não guardar áudio/texto (só funciona no plano Enterprise)
    #[serde(default)]
    pub elevenlabs_zero_retention: bool,
}

pub const DEFAULT_OPENAI_TRANSCRIPTION_MODEL: &str = "gpt-4o-transcribe";

fn default_openai_transcription_model() -> String {
    DEFAULT_OPENAI_TRANSCRIPTION_MODEL.to_string()
}

fn default_highlight_hotkey() -> String {
    "ctrl+shift+h".to_string()
}

fn default_hotkey() -> String {
    "ctrl+shift+r".to_string()
}

fn default_mute_hotkey() -> String {
    "ctrl+shift+m".to_string()
}

fn default_pause_hotkey() -> String {
    "ctrl+shift+p".to_string()
}

fn default_transcription_provider() -> String {
    "openai".to_string()
}

fn default_summary_provider() -> String {
    "openai".to_string()
}

fn default_capture_mic() -> bool {
    true
}

fn default_true() -> bool {
    true
}

fn default_mic_gain() -> f32 {
    4.0
}

fn default_end_silence_minutes() -> u32 {
    3
}

fn default_system_gain() -> f32 {
    3.0
}

fn default_mic_silence_threshold() -> f32 {
    0.004
}

fn default_noise_gate_ratio() -> f32 {
    3.0
}

fn default_noise_gate_hold() -> f32 {
    0.4
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_language() -> String {
    "pt".to_string()
}

fn default_hallucination_patterns() -> Vec<String> {
    vec![
        "inscrever no canal".into(),
        "ativar as notificac".into(),
        "se inscreva".into(),
        "obrigado por assistir".into(),
        "thanks for watching".into(),
        "subscribe to the channel".into(),
        "don't forget to subscribe".into(),
        "like and subscribe".into(),
        "smash the like button".into(),
        "leave a comment".into(),
        "click the link".into(),
        "check out the description".into(),
        "follow me on".into(),
        "background music".into(),
        "no copyright".into(),
        "royalty free".into(),
        "(applause)".into(),
        "(laughter)".into(),
        "(music)".into(),
        "sponsored by".into(),
        "vou me despedir".into(),
        "ate o proximo video".into(),
        "nos vemos no proximo".into(),
        "obrigado pela atencao".into(),
        "muito obrigado a todos".into(),
        "esse video foi".into(),
        "esse e o meu canal".into(),
    ]
}

impl Default for AppSettings {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl AppSettings {
    pub fn with_defaults() -> Self {
        Self {
            openai_api_key: String::new(),
            transcription_language: "pt".to_string(),
            summary_model: "gpt-4o-mini".to_string(),
            chunk_duration_secs: 10.0,
            transcription_provider: "openai".to_string(),
            groq_api_key: String::new(),
            google_cloud_api_key: String::new(),
            openrouter_api_key: String::new(),
            summary_provider: "openai".to_string(),
            silence_threshold: 0.002,
            capture_microphone: true,
            default_meeting_type: MeetingType::General,
            global_hotkey: "ctrl+shift+r".to_string(),
            mute_mic_hotkey: "ctrl+shift+m".to_string(),
            pause_hotkey: "ctrl+shift+p".to_string(),
            auto_summary: false,
            memory_suggestions: true,
            close_to_tray: true,
            inbox_enabled: false,
            inbox_folder: String::new(),
            auto_end_detection: true,
            end_silence_minutes: default_end_silence_minutes(),
            auto_stop_on_silence: true,
            selected_microphone: String::new(),
            mic_auto_gain: true,
            mic_gain_max: 4.0,
            mic_silence_threshold: 0.004,
            mic_noise_gate_ratio: 3.0,
            mic_noise_gate_hold_secs: 0.4,
            system_auto_gain: true,
            system_gain_max: 3.0,
            whisper_prompt: "JGP, gestora, fundo, renda fixa, ações, multimercado, \
                FII, NTN-B, IPCA, CDI, benchmark, drawdown, volatilidade, cotista, \
                mandato, alocação, hedge, debêntures, cupom, duration, spread, \
                yield, carry, valuation, follow-on, IPO, CVM, B3"
                .to_string(),
            whisper_glossary: "JGP, Régia, André Jakuski, FIP, CDI, IPCA, IBOV, Ibovespa, JGP Strategy, JGP Credit, JGP Hedge, benchmark, alocação, gestora, fundo multimercado, renda fixa, renda variável, B3, CVM, Selic, IRR, NAV, drawdown, volatilidade, follow-on, debenture, LCI, LCA".to_string(),
            transcript_corrections: String::new(),
            hallucination_patterns: default_hallucination_patterns(),
            theme: "dark".to_string(),
            jgrc_url: String::new(),
            jgrc_email: String::new(),
            jgrc_password: String::new(),
            jgrc_session_cookie: String::new(),
            jgrc_token: String::new(),
            jgrc_event_type_id: String::new(),
            jgrc_responsible_id: String::new(),
            setup_done: false,
            company: None,
            calibration_snapshots: vec![],
            highlight_hotkey: default_highlight_hotkey(),
            summary_templates: default_summary_templates(),
            identify_speakers: true,
            openai_transcription_model: default_openai_transcription_model(),
            final_pass_provider: String::new(),
            elevenlabs_api_key: String::new(),
            elevenlabs_zero_retention: false,
        }
    }
}

// ─── Helpers internos ─────────────────────────────────────────────────────────

/// Escrita atômica em disco: grava em `{path}.tmp`, faz flush + sync_all
/// (FlushFileBuffers no Windows, fsync no POSIX) e só então renomeia para `path`.
///
/// Garantias:
/// - Crash no meio do write → `path` original intacto; sobra `{path}.tmp` que pode
///   ser limpo no startup.
/// - Queda de energia após retorno → conteúdo está no disco físico, não só em cache.
/// - `rename` é atômico em NTFS e POSIX: o arquivo final nunca aparece parcialmente
///   escrito para outro leitor.
pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(".tmp");
    let tmp: PathBuf = tmp_os.into();

    {
        let mut f = fs::File::create(&tmp)
            .with_context(|| format!("Falha ao criar arquivo temporário {}", tmp.display()))?;
        f.write_all(data)
            .with_context(|| format!("Falha ao escrever em {}", tmp.display()))?;
        f.sync_all()
            .with_context(|| format!("Falha no fsync de {}", tmp.display()))?;
    }

    fs::rename(&tmp, path).with_context(|| {
        format!("Falha ao renomear {} → {}", tmp.display(), path.display())
    })?;

    Ok(())
}

pub fn app_data_dir() -> Result<PathBuf> {
    let base =
        dirs::data_dir().context("Não foi possível determinar o diretório de dados do usuário")?;
    let app_dir = base.join("jgp-meeting");
    fs::create_dir_all(&app_dir).context("Falha ao criar diretório de dados")?;
    Ok(app_dir)
}

fn meeting_file_path(id: &str) -> Result<PathBuf> {
    let dir = app_data_dir()?.join("meetings");
    fs::create_dir_all(&dir).context("Falha ao criar diretório de reuniões")?;
    Ok(dir.join(format!("{id}.json")))
}

/// Pasta das fotos de uma reunião: meetings/attachments/{meeting_id}/
fn attachments_dir(meeting_id: &str) -> Result<PathBuf> {
    if meeting_id.contains(['/', '\\', '.']) {
        anyhow::bail!("ID de reunião inválido");
    }
    Ok(app_data_dir()?.join("meetings").join("attachments").join(meeting_id))
}

fn attachment_path(meeting_id: &str, attachment_id: &str) -> Result<PathBuf> {
    if attachment_id.contains(['/', '\\', '.']) {
        anyhow::bail!("ID de anexo inválido");
    }
    Ok(attachments_dir(meeting_id)?.join(format!("{attachment_id}.jpg")))
}

/// Grava a foto (JPEG já reduzido pela UI) e devolve o registro para a reunião.
pub fn save_attachment(meeting_id: &str, file_name: &str, bytes: &[u8], offset_ms: Option<u64>) -> Result<Attachment> {
    let attachment = Attachment {
        id: Uuid::new_v4().simple().to_string(),
        file_name: file_name.chars().take(200).collect(),
        offset_ms,
        added_at: Utc::now(),
    };
    let path = attachment_path(meeting_id, &attachment.id)?;
    fs::create_dir_all(path.parent().unwrap()).context("Falha ao criar pasta de anexos")?;
    atomic_write(&path, bytes)?;
    Ok(attachment)
}

pub fn read_attachment(meeting_id: &str, attachment_id: &str) -> Result<Vec<u8>> {
    let path = attachment_path(meeting_id, attachment_id)?;
    fs::read(&path).with_context(|| format!("Anexo não encontrado: {}", path.display()))
}

pub fn delete_attachment_file(meeting_id: &str, attachment_id: &str) -> Result<()> {
    let path = attachment_path(meeting_id, attachment_id)?;
    if path.exists() {
        fs::remove_file(&path)?;
    }
    Ok(())
}

fn in_progress_dir() -> Result<PathBuf> {
    let dir = app_data_dir()?.join("meetings").join("in_progress");
    fs::create_dir_all(&dir).context("Falha ao criar diretório in_progress")?;
    Ok(dir)
}

fn in_progress_file_path(id: &str) -> Result<PathBuf> {
    Ok(in_progress_dir()?.join(format!("{id}.json")))
}

fn settings_file_path() -> Result<PathBuf> {
    Ok(app_data_dir()?.join("settings.json"))
}

fn tags_file_path() -> Result<PathBuf> {
    Ok(app_data_dir()?.join("tags.json"))
}

pub fn load_tags() -> Result<Vec<Tag>> {
    let path = tags_file_path()?;
    if !path.exists() {
        return Ok(vec![
            Tag { id: "jgp".to_string(),   name: "JGP".to_string(),   color: "#22c55e".to_string() },
            Tag { id: "regia".to_string(), name: "Régia".to_string(), color: "#3b82f6".to_string() },
        ]);
    }
    let json = fs::read_to_string(&path).context("Falha ao ler tags")?;
    serde_json::from_str(&json).context("Falha ao parsear tags")
}

pub fn save_tags(tags: &[Tag]) -> Result<()> {
    let path = tags_file_path()?;
    let json = serde_json::to_string_pretty(tags).context("Falha ao serializar tags")?;
    atomic_write(&path, json.as_bytes()).context("Falha ao salvar tags")?;
    log::info!("Tags salvas ({} tags)", tags.len());
    Ok(())
}

// ─── Reuniões ─────────────────────────────────────────────────────────────────

/// Serializa todas as escritas de reunião. Sem isso, dois fluxos que fazem
/// load → altera → save na mesma reunião (ex: re-save do draining e auto-resumo)
/// se sobrescrevem e um deles perde o que gravou.
static MEETING_IO: Lazy<parking_lot::Mutex<()>> = Lazy::new(|| parking_lot::Mutex::new(()));

fn write_meeting_unlocked(meeting: &Meeting) -> Result<()> {
    let path = meeting_file_path(&meeting.id)?;
    let json = serde_json::to_string_pretty(meeting).context("Falha ao serializar reunião")?;
    atomic_write(&path, json.as_bytes())
        .with_context(|| format!("Falha ao gravar {}", path.display()))?;
    log::info!("Reunião {} salva em {}", meeting.id, path.display());
    Ok(())
}

pub fn save_meeting(meeting: &Meeting) -> Result<()> {
    let _guard = MEETING_IO.lock();
    write_meeting_unlocked(meeting)
}

/// Lê a reunião do disco, aplica `f` e grava, tudo sob o mesmo lock.
/// Use sempre que for alterar uma reunião já salva.
pub fn update_meeting<F: FnOnce(&mut Meeting)>(id: &str, f: F) -> Result<Meeting> {
    let _guard = MEETING_IO.lock();
    let mut meeting = load_meeting(id)?;
    f(&mut meeting);
    write_meeting_unlocked(&meeting)?;
    Ok(meeting)
}

pub fn load_meeting(id: &str) -> Result<Meeting> {
    let path = meeting_file_path(id)?;
    let json = fs::read_to_string(&path).context(format!(
        "Arquivo de reunião não encontrado: {}",
        path.display()
    ))?;
    serde_json::from_str(&json).context("Falha ao deserializar reunião")
}

// ─── Índice da lista (histórico) ──────────────────────────────────────────────
//
// A lista do histórico só precisa de metadados + prévia. Em vez de abrir e
// parsear o JSON inteiro de todas as reuniões a cada abertura, guardamos uma
// versão "leve" de cada uma em meetings_index.json, validada pelo mtime/tamanho
// do arquivo: só reuniões novas ou alteradas são parseadas de novo.

#[derive(Serialize, Deserialize, Clone)]
struct IndexEntry {
    mtime_us: u64,
    size: u64,
    item: Meeting,
}

/// Prévia da transcrição na lista (o card mostra ~20 palavras).
const LIST_TRANSCRIPT_PREVIEW_CHARS: usize = 400;
const LIST_SUMMARY_PREVIEW_CHARS: usize = 300;

static MEETING_INDEX: Lazy<parking_lot::Mutex<Option<HashMap<String, IndexEntry>>>> =
    Lazy::new(|| parking_lot::Mutex::new(None));

/// Texto da transcrição em minúsculas para a busca, por (id, mtime).
static SEARCH_CACHE: Lazy<parking_lot::Mutex<HashMap<String, (u64, String)>>> =
    Lazy::new(|| parking_lot::Mutex::new(HashMap::new()));

fn index_file_path() -> Result<PathBuf> {
    Ok(app_data_dir()?.join("meetings_index.json"))
}

fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((idx, _)) => s[..idx].to_string(),
        None => s.to_string(),
    }
}

/// Versão leve para a lista: sem segments, transcrição e resumo cortados.
fn to_list_item(m: Meeting) -> Meeting {
    Meeting {
        transcript: truncate_chars(&m.transcript, LIST_TRANSCRIPT_PREVIEW_CHARS),
        segments: None,
        summary: m.summary.map(|s| MeetingSummary {
            summary: truncate_chars(&s.summary, LIST_SUMMARY_PREVIEW_CHARS),
            followup_email: None,
            summary_en: None,
        }),
        ..m
    }
}

fn file_stamp(meta: &fs::Metadata) -> (u64, u64) {
    let mtime_us = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    (mtime_us, meta.len())
}

/// Lista as reuniões salvas em versão leve (ver `to_list_item`), mais recentes primeiro.
pub fn list_meetings() -> Result<Vec<Meeting>> {
    let dir = app_data_dir()?.join("meetings");
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut guard = MEETING_INDEX.lock();
    if guard.is_none() {
        let loaded = index_file_path()
            .ok()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|json| serde_json::from_str::<HashMap<String, IndexEntry>>(&json).ok())
            .unwrap_or_default();
        *guard = Some(loaded);
    }
    let index = guard.as_mut().expect("índice inicializado acima");

    let mut changed = false;
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for entry in fs::read_dir(&dir).context("Falha ao ler diretório de reuniões")?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else { continue };
        let (mtime_us, size) = file_stamp(&meta);
        seen.insert(id.clone());

        let fresh = index
            .get(&id)
            .map(|e| e.mtime_us == mtime_us && e.size == size)
            .unwrap_or(false);
        if fresh {
            continue;
        }

        let parsed = fs::read_to_string(&path)
            .ok()
            .and_then(|json| serde_json::from_str::<Meeting>(&json).ok());
        match parsed {
            Some(m) => {
                index.insert(id, IndexEntry { mtime_us, size, item: to_list_item(m) });
            }
            None => {
                index.remove(&id);
            }
        }
        changed = true;
    }

    let before = index.len();
    index.retain(|id, _| seen.contains(id));
    if index.len() != before {
        changed = true;
    }

    if changed {
        match (index_file_path(), serde_json::to_string(&*index)) {
            (Ok(p), Ok(json)) => {
                if let Err(e) = atomic_write(&p, json.as_bytes()) {
                    log::warn!("Falha ao gravar índice de reuniões: {e}");
                }
            }
            _ => log::warn!("Falha ao serializar índice de reuniões"),
        }
    }

    let mut meetings: Vec<Meeting> = index.values().map(|e| e.item.clone()).collect();
    meetings.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    Ok(meetings)
}

/// Busca `query` (case-insensitive) no título e na transcrição completa.
/// Retorna os IDs que batem. A transcrição em minúsculas fica em cache por mtime.
pub fn search_meetings(query: &str) -> Result<Vec<String>> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let dir = app_data_dir()?.join("meetings");
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut cache = SEARCH_CACHE.lock();
    let mut hits = Vec::new();
    for entry in fs::read_dir(&dir).context("Falha ao ler diretório de reuniões")?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else { continue };
        let (mtime_us, _) = file_stamp(&meta);

        let cached = cache.get(&id).filter(|(m, _)| *m == mtime_us).map(|(_, t)| t.clone());
        let text = match cached {
            Some(t) => t,
            None => {
                let Some(m) = fs::read_to_string(&path)
                    .ok()
                    .and_then(|json| serde_json::from_str::<Meeting>(&json).ok())
                else {
                    continue;
                };
                let t = format!("{}\n{}", m.title, m.transcript).to_lowercase();
                cache.insert(id.clone(), (mtime_us, t.clone()));
                t
            }
        };
        if text.contains(&q) {
            hits.push(id);
        }
    }
    Ok(hits)
}

pub fn delete_meeting(id: &str) -> Result<()> {
    let _guard = MEETING_IO.lock();
    let path = meeting_file_path(id)?;
    if path.exists() {
        fs::remove_file(&path).context(format!("Falha ao remover {}", path.display()))?;
        log::info!("Reunião {id} removida");
    }
    if let Ok(dir) = attachments_dir(id) {
        let _ = fs::remove_dir_all(dir);
    }
    // Áudio guardado para a transcrição final (só existe se o envio falhou)
    let _ = fs::remove_file(app_data_dir()?.join("meetings").join("audio").join(format!("{id}.pcm")));
    Ok(())
}

// ─── Autosave de gravação em andamento ────────────────────────────────────────

/// Salva um snapshot da reunião em andamento em `meetings/in_progress/{id}.json`.
///
/// Chamado periodicamente pelo worker de captura para que, em caso de crash, queda
/// de energia ou kill do processo, a transcrição até o último checkpoint sobreviva.
/// Usa `atomic_write` — o arquivo nunca aparece parcialmente escrito.
pub fn save_in_progress(meeting: &Meeting) -> Result<()> {
    let path = in_progress_file_path(&meeting.id)?;
    let json = serde_json::to_string_pretty(meeting).context("Falha ao serializar snapshot")?;
    atomic_write(&path, json.as_bytes())
        .with_context(|| format!("Falha ao gravar snapshot em {}", path.display()))?;
    Ok(())
}

/// Remove o snapshot de uma reunião em andamento (chamado após `save_meeting`
/// concluir com sucesso). Idempotente — não falha se o arquivo já não existe.
pub fn delete_in_progress(id: &str) -> Result<()> {
    let path = in_progress_file_path(id)?;
    if path.exists() {
        fs::remove_file(&path)
            .with_context(|| format!("Falha ao remover snapshot {}", path.display()))?;
        log::debug!("Snapshot in_progress de {id} removido");
    }
    Ok(())
}

/// Resultado da recuperação de uma reunião que estava em andamento quando o app
/// terminou inesperadamente.
#[derive(Debug, Clone, Serialize)]
pub struct RecoveredMeeting {
    pub id: String,
    pub title: String,
    pub duration_secs: u64,
    pub transcript_chars: usize,
    pub started_at: DateTime<Utc>,
    /// Gravação vinculada à agenda: a UI oferece enviar o rascunho ao JGRC
    pub calendar_meeting_id: Option<i64>,
    pub client_name: Option<String>,
}

/// Escaneia `meetings/in_progress/` e recupera reuniões que ficaram pendentes.
///
/// Para cada snapshot encontrado:
/// - Se a reunião final já existe em `meetings/{id}.json` (crash entre save final
///   e delete do snapshot), apenas remove o snapshot órfão.
/// - Caso contrário, marca como recuperada (`ended_at = Now`, sufixo no título),
///   move para `meetings/` e remove o snapshot.
///
/// Snapshots inválidos (parse falha) são deixados no disco para inspeção manual.
pub fn recover_in_progress_meetings() -> Result<Vec<RecoveredMeeting>> {
    let dir = in_progress_dir()?;
    let mut recovered: Vec<RecoveredMeeting> = Vec::new();

    let entries = match fs::read_dir(&dir) {
        Ok(it) => it,
        Err(e) => {
            log::warn!("Não foi possível ler {}: {e}", dir.display());
            return Ok(recovered);
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }

        let json = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("Falha ao ler snapshot {}: {e} — deixado no disco", path.display());
                continue;
            }
        };

        let mut meeting: Meeting = match serde_json::from_str(&json) {
            Ok(m) => m,
            Err(e) => {
                log::warn!(
                    "Snapshot {} inválido: {e} — deixado no disco para inspeção",
                    path.display()
                );
                continue;
            }
        };

        // Snapshot órfão: a reunião final já está salva (crash entre save_meeting
        // e delete_in_progress). Apenas remove o snapshot.
        let final_path = meeting_file_path(&meeting.id)?;
        if final_path.exists() {
            let _ = fs::remove_file(&path);
            log::info!("Snapshot órfão de {} removido (final já salvo)", meeting.id);
            continue;
        }

        // Recuperação real: marca como finalizada agora e promove.
        if meeting.ended_at.is_none() {
            meeting.ended_at = Some(Utc::now());
        }
        if !meeting.title.contains("(recuperada)") {
            meeting.title = format!("{} (recuperada)", meeting.title);
        }

        match save_meeting(&meeting) {
            Ok(_) => {
                let _ = fs::remove_file(&path);
                log::info!(
                    "Reunião {} recuperada ({} chars, {} s)",
                    meeting.id,
                    meeting.transcript.len(),
                    meeting.duration_secs
                );
                recovered.push(RecoveredMeeting {
                    id: meeting.id.clone(),
                    title: meeting.title.clone(),
                    duration_secs: meeting.duration_secs,
                    transcript_chars: meeting.transcript.len(),
                    started_at: meeting.started_at,
                    calendar_meeting_id: meeting.calendar_meeting_id,
                    client_name: meeting.client_name.clone(),
                });
            }
            Err(e) => {
                log::error!(
                    "Falha ao promover snapshot {}: {e} — snapshot mantido no disco",
                    meeting.id
                );
            }
        }
    }

    Ok(recovered)
}

// ─── Configurações ────────────────────────────────────────────────────────────

pub fn load_settings() -> Result<AppSettings> {
    let path = settings_file_path()?;
    if !path.exists() {
        return Ok(AppSettings::with_defaults());
    }
    let json = fs::read_to_string(&path).context("Falha ao ler configurações")?;
    let mut settings: AppSettings = serde_json::from_str(&json)
        .context("Falha ao parsear configurações")
        .or_else(|_| Ok::<AppSettings, anyhow::Error>(AppSettings::with_defaults()))?;

    // Decrypt sensitive fields. On failure (e.g. old plain-text settings),
    // reset field to empty string so the user can re-enter the key.
    settings.openai_api_key = crate::crypto::decrypt_string(&settings.openai_api_key)
        .unwrap_or_else(|e| {
            log::warn!("openai_api_key decrypt failed (resetting to empty): {e}");
            String::new()
        });
    settings.groq_api_key =
        crate::crypto::decrypt_string(&settings.groq_api_key).unwrap_or_else(|e| {
            log::warn!("groq_api_key decrypt failed (resetting to empty): {e}");
            String::new()
        });
    settings.openrouter_api_key = crate::crypto::decrypt_string(&settings.openrouter_api_key)
        .unwrap_or_else(|e| {
            log::warn!("openrouter_api_key decrypt failed (resetting to empty): {e}");
            String::new()
        });
    settings.google_cloud_api_key = crate::crypto::decrypt_string(&settings.google_cloud_api_key)
        .unwrap_or_else(|e| {
            log::warn!("google_cloud_api_key decrypt failed (resetting to empty): {e}");
            String::new()
        });
    settings.jgrc_session_cookie = crate::crypto::decrypt_string(&settings.jgrc_session_cookie)
        .unwrap_or_else(|e| {
            log::warn!("jgrc_session_cookie decrypt failed (resetting to empty): {e}");
            String::new()
        });

    Ok(settings)
}

pub fn save_settings(settings: &AppSettings) -> Result<()> {
    let path = settings_file_path()?;

    // Clone and encrypt sensitive fields before serializing to disk.
    // If any encryption fails, abort — never write a partially-protected file.
    let mut storable = settings.clone();
    storable.openai_api_key = crate::crypto::encrypt_string(&settings.openai_api_key)
        .map_err(|e| anyhow::anyhow!("Falha ao encriptar openai_api_key: {e}"))?;
    storable.groq_api_key = crate::crypto::encrypt_string(&settings.groq_api_key)
        .map_err(|e| anyhow::anyhow!("Falha ao encriptar groq_api_key: {e}"))?;
    storable.openrouter_api_key = crate::crypto::encrypt_string(&settings.openrouter_api_key)
        .map_err(|e| anyhow::anyhow!("Falha ao encriptar openrouter_api_key: {e}"))?;
    storable.google_cloud_api_key =
        crate::crypto::encrypt_string(&settings.google_cloud_api_key)
            .map_err(|e| anyhow::anyhow!("Falha ao encriptar google_cloud_api_key: {e}"))?;
    storable.jgrc_session_cookie = crate::crypto::encrypt_string(&settings.jgrc_session_cookie)
        .map_err(|e| anyhow::anyhow!("Falha ao encriptar jgrc_session_cookie: {e}"))?;

    let json =
        serde_json::to_string_pretty(&storable).context("Falha ao serializar configurações")?;
    atomic_write(&path, json.as_bytes()).context("Falha ao salvar configurações")?;
    log::info!("Configurações salvas");
    Ok(())
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};
    static SETTINGS_FILE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    fn settings_test_lock() -> &'static Mutex<()> {
        SETTINGS_FILE_LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn test_save_load_roundtrip_encrypts_sensitive_fields() {
        let _guard = settings_test_lock().lock().unwrap();
        // Save settings with a known API key
        let mut settings = AppSettings::with_defaults();
        settings.openai_api_key = "sk-roundtrip-test-key".to_string();
        settings.groq_api_key = "gsk-roundtrip-groq".to_string();

        save_settings(&settings).expect("save should succeed");

        // The raw JSON on disk must NOT contain the plain-text key
        let path = settings_file_path().unwrap();
        let raw_json = std::fs::read_to_string(&path).unwrap();
        assert!(
            !raw_json.contains("sk-roundtrip-test-key"),
            "plain openai_api_key must not appear in settings.json"
        );
        assert!(
            !raw_json.contains("gsk-roundtrip-groq"),
            "plain groq_api_key must not appear in settings.json"
        );

        // load_settings must decrypt back to the original values
        let loaded = load_settings().expect("load should succeed");
        assert_eq!(loaded.openai_api_key, "sk-roundtrip-test-key");
        assert_eq!(loaded.groq_api_key, "gsk-roundtrip-groq");

        // Clean up: restore empty settings
        let _ = save_settings(&AppSettings::with_defaults());
    }

    #[test]
    fn test_plaintext_keys_in_old_settings_return_empty_on_load() {
        let _guard = settings_test_lock().lock().unwrap();
        // Simulate a pre-encryption settings.json by writing plain-text JSON directly
        let path = settings_file_path().unwrap();
        let old = AppSettings::with_defaults();
        // Get a clean base JSON then patch in a plain-text key before writing
        let mut json_value: serde_json::Value = serde_json::to_value(&old).unwrap();
        json_value["openai_api_key"] = serde_json::json!("sk-old-plain-text-key");
        std::fs::write(&path, serde_json::to_string_pretty(&json_value).unwrap()).unwrap();

        let loaded = load_settings().expect("load should not fail");
        assert_eq!(
            loaded.openai_api_key, "",
            "old plain-text key must be reset to empty string"
        );

        // Clean up
        let _ = save_settings(&AppSettings::with_defaults());
    }
}
