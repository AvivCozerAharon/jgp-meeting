// final_pass.rs — transcrição final com o ElevenLabs Scribe v2 (opcional).
//
// Durante a gravação a transcrição ao vivo segue com o provider normal (gpt-4o-transcribe).
// Em paralelo, os trechos de áudio da chamada (sistema) são gravados num arquivo PCM, cada um
// na sua posição no tempo (silêncio nos intervalos). Ao parar, o arquivo inteiro vai para o
// Scribe v2 com separação de falantes e termos fixos; as falas do sistema da transcrição ao
// vivo são trocadas pelas do Scribe (o microfone continua sendo "Você").
//
// Liga em Configurações → Modelos & APIs → Transcrição final. Arquivo: meetings/audio/{id}.pcm
// (apagado depois de um envio bem-sucedido; fica se falhar, para tentar de novo).

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::audio::{to_whisper_format, AudioChunk};
use crate::storage::{self, TranscriptSegment};

pub const SAMPLE_RATE: u32 = 16_000;
const ENDPOINT: &str = "https://api.elevenlabs.io/v1/speech-to-text";
const MODEL: &str = "scribe_v2";

pub fn audio_path(meeting_id: &str) -> Result<PathBuf> {
    if meeting_id.contains(['/', '\\', '.']) {
        anyhow::bail!("ID de reunião inválido");
    }
    let dir = storage::app_data_dir()?.join("meetings").join("audio");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{meeting_id}.pcm")))
}

/// Extensões aceitas no "Importar áudio" (o Scribe aceita todas).
pub const IMPORT_EXTENSIONS: &[&str] = &["mp3", "m4a", "wav", "ogg", "opus", "webm", "aac", "flac", "mp4", "mpeg", "wma"];

/// Áudio importado de fora (celular, gravador): meetings/audio/{id}.import.{ext}
pub fn import_path(meeting_id: &str, ext: &str) -> Result<PathBuf> {
    let pcm = audio_path(meeting_id)?;
    Ok(pcm.with_file_name(format!("{meeting_id}.import.{ext}")))
}

/// Arquivo importado já guardado para esta reunião, se houver.
fn find_import(meeting_id: &str) -> Option<PathBuf> {
    IMPORT_EXTENSIONS.iter().filter_map(|ext| import_path(meeting_id, ext).ok()).find(|p| p.exists())
}

fn mime_for(ext: &str) -> &'static str {
    match ext {
        "mp3" | "mpeg" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "mp4" => "video/mp4",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "webm" => "audio/webm",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

/// Liga a transcrição final? (provider escolhido + chave preenchida)
pub fn enabled(settings: &storage::AppSettings) -> bool {
    settings.final_pass_provider == "elevenlabs" && !settings.elevenlabs_api_key.trim().is_empty()
}

// ─── Gravação do áudio da chamada ────────────────────────────────────────────

/// Escreve os trechos do áudio do sistema (16 kHz mono i16) na posição do tempo em que ocorreram.
pub struct TimelineWriter {
    file: File,
    /// Tamanho atual em amostras
    len: u64,
}

impl TimelineWriter {
    pub fn create(meeting_id: &str) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(audio_path(meeting_id)?)
            .context("Falha ao criar o arquivo de áudio da transcrição final")?;
        Ok(Self { file, len: 0 })
    }

    /// `start_ms`: início do trecho desde o começo da gravação.
    pub fn write_chunk(&mut self, chunk: &AudioChunk, start_ms: u64) -> Result<()> {
        let samples = to_whisper_format(&chunk.samples, chunk.sample_rate, chunk.channels)?;
        let offset = start_ms * SAMPLE_RATE as u64 / 1000;
        if offset > self.len {
            // Silêncio entre o fim do último trecho e este
            self.file.seek(SeekFrom::Start(self.len * 2))?;
            let gap = vec![0u8; ((offset - self.len) * 2) as usize];
            self.file.write_all(&gap)?;
        } else {
            self.file.seek(SeekFrom::Start(offset * 2))?;
        }
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes())
            .collect();
        self.file.write_all(&bytes)?;
        self.len = self.len.max(offset + samples.len() as u64);
        Ok(())
    }
}

fn pcm_to_wav(pcm: &[u8]) -> Result<Vec<u8>> {
    let spec = hound::WavSpec { channels: 1, sample_rate: SAMPLE_RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut cursor = std::io::Cursor::new(Vec::with_capacity(pcm.len() + 44));
    {
        let mut w = hound::WavWriter::new(&mut cursor, spec)?;
        for pair in pcm.chunks_exact(2) {
            w.write_sample(i16::from_le_bytes([pair[0], pair[1]]))?;
        }
        w.finalize()?;
    }
    Ok(cursor.into_inner())
}

// ─── Scribe v2 ───────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct ScribeWord {
    text: String,
    #[serde(default)]
    start: f64,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    speaker_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ScribeResponse {
    #[serde(default)]
    words: Vec<ScribeWord>,
}

/// Envia o áudio da chamada ao Scribe v2 e devolve as falas por falante ("speaker_0"...).
async fn transcribe(
    meeting_id: &str,
    api_key: &str,
    language: &str,
    keyterms: &[String],
    zero_retention: bool,
) -> Result<Vec<TranscriptSegment>> {
    // Áudio importado (arquivo original) ou o da chamada gravado pelo app (PCM → WAV)
    let (bytes, file_name, mime) = match find_import(meeting_id) {
        Some(path) => {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            let bytes = fs::read(&path).context("Áudio importado não encontrado")?;
            (bytes, format!("audio.{ext}"), mime_for(&ext))
        }
        None => {
            let pcm = fs::read(audio_path(meeting_id)?).context("Áudio da gravação não encontrado")?;
            if pcm.len() < SAMPLE_RATE as usize * 2 {
                return Ok(Vec::new());
            }
            (pcm_to_wav(&pcm)?, "chamada.wav".to_string(), "audio/wav")
        }
    };

    let mut form = reqwest::multipart::Form::new()
        .text("model_id", MODEL)
        .text("diarize", "true")
        .text("tag_audio_events", "false")
        .text("timestamps_granularity", "word")
        .part("file", reqwest::multipart::Part::bytes(bytes).file_name(file_name).mime_str(mime)?);
    if !language.is_empty() {
        form = form.text("language_code", language.to_string());
    }
    for term in keyterms {
        form = form.text("keyterms", term.clone());
    }
    // Retenção zero: parâmetro de URL, só para clientes Enterprise (fora disso a API recusa)
    let url = if zero_retention { format!("{ENDPOINT}?enable_logging=false") } else { ENDPOINT.to_string() };

    let resp = crate::http_client::get_long_client()
        .post(url)
        .header("xi-api-key", api_key)
        .multipart(form)
        .timeout(std::time::Duration::from_secs(15 * 60))
        .send()
        .await
        .context("Falha ao chamar o ElevenLabs")?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!("ElevenLabs ({status}): {}", body.chars().take(300).collect::<String>());
    }
    let parsed: ScribeResponse = resp.json().await.context("Resposta inválida do ElevenLabs")?;
    Ok(group_turns(&parsed.words))
}

/// Junta as palavras em falas: troca de falante, pausa > 1,5 s ou fala com mais de ~30 s.
fn group_turns(words: &[ScribeWord]) -> Vec<TranscriptSegment> {
    let mut out: Vec<TranscriptSegment> = Vec::new();
    let mut last_start = 0.0f64;
    let mut last_end = 0.0f64;
    for w in words {
        if w.kind == "audio_event" {
            continue;
        }
        let speaker = w.speaker_id.clone().unwrap_or_else(|| "speaker_0".into());
        if w.kind == "spacing" {
            if let Some(seg) = out.last_mut() {
                if seg.speaker.as_deref() == Some(speaker.as_str()) {
                    seg.text.push_str(&w.text);
                }
            }
            continue;
        }
        let new_turn = match out.last() {
            None => true,
            Some(seg) => seg.speaker.as_deref() != Some(speaker.as_str()) || w.start - last_end > 1.5 || w.start - last_start > 30.0,
        };
        if new_turn {
            last_start = w.start;
            out.push(TranscriptSegment {
                source: "system".into(),
                timestamp_ms: (w.start * 1000.0) as u64,
                text: w.text.clone(),
                speaker: Some(speaker),
            });
        } else if let Some(seg) = out.last_mut() {
            seg.text.push_str(&w.text);
        }
        last_end = w.start;
    }
    for seg in out.iter_mut() {
        seg.text = seg.text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    out.retain(|s| !s.text.is_empty());
    out
}

/// Termos fixos para o Scribe: vocabulário da reunião (participantes, cliente, contatos e
/// fundos do JGRC) + vocabulário das Configurações.
fn keyterms(settings: &storage::AppSettings, meeting: &storage::Meeting) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for t in meeting
        .vocabulary
        .iter()
        .map(String::as_str)
        .chain(meeting.participants.iter().map(String::as_str))
        .chain(settings.whisper_glossary.split([',', ';', '\n']))
    {
        let t = t.trim();
        if !t.is_empty() && t.chars().count() <= 50 && !terms.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            terms.push(t.to_string());
        }
    }
    terms.truncate(150);
    terms
}

/// Faz a transcrição final da reunião salva e troca as falas do sistema pelas do Scribe.
/// Devolve quantas falas vieram. Os rótulos "speaker_N" viram nomes (participantes do
/// convite) pela IA de resumo, quando houver chave; senão "Participante N".
pub async fn run(meeting_id: &str) -> Result<usize, String> {
    let settings = storage::load_settings().unwrap_or_default();
    if settings.elevenlabs_api_key.trim().is_empty() {
        return Err("Configure a chave do ElevenLabs.".into());
    }
    let meeting = storage::load_meeting(meeting_id).map_err(|e| format!("Reunião não encontrada: {e}"))?;
    // "" / "auto" (ou outro idioma) → o Scribe detecta sozinho, inclusive português e inglês misturados
    let language = match settings.transcription_language.as_str() {
        "pt" => "por",
        "en" => "eng",
        "es" => "spa",
        _ => "",
    };
    let mut turns = transcribe(
        meeting_id,
        &settings.elevenlabs_api_key,
        language,
        &keyterms(&settings, &meeting),
        settings.elevenlabs_zero_retention,
    )
    .await
    .map_err(|e| e.to_string())?;
    if turns.is_empty() {
        return Ok(0);
    }

    let rules = crate::corrections::parse(&settings.transcript_corrections);
    for t in turns.iter_mut() {
        t.text = crate::corrections::apply(&t.text, &rules);
    }

    // speaker_N → nome
    let names = name_speakers(&turns, &meeting, &settings).await;
    for t in turns.iter_mut() {
        if let Some(id) = t.speaker.clone() {
            t.speaker = Some(names.get(&id).cloned().unwrap_or_else(|| participant_label(&id)));
        }
    }

    let count = turns.len();
    storage::update_meeting(meeting_id, move |m| {
        let mut segs: Vec<TranscriptSegment> = m
            .segments
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.source != "system")
            .collect();
        segs.extend(turns);
        segs.sort_by_key(|s| s.timestamp_ms);
        m.transcript = segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
        // Áudio importado: a duração vem da última fala
        if m.duration_secs == 0 {
            m.duration_secs = segs.last().map(|s| s.timestamp_ms / 1000 + 5).unwrap_or(0);
        }
        m.segments = Some(segs);
        m.final_pass = Some(format!("elevenlabs:{MODEL}"));
    })
    .map_err(|e| format!("Erro ao salvar: {e}"))?;

    if let Ok(path) = audio_path(meeting_id) {
        let _ = fs::remove_file(path);
    }
    if let Some(path) = find_import(meeting_id) {
        let _ = fs::remove_file(path);
    }
    Ok(count)
}

fn participant_label(speaker_id: &str) -> String {
    let n = speaker_id.trim_start_matches("speaker_").parse::<usize>().map(|n| n + 1).unwrap_or(1);
    format!("Participante {n}")
}

async fn name_speakers(
    turns: &[TranscriptSegment],
    meeting: &storage::Meeting,
    settings: &storage::AppSettings,
) -> HashMap<String, String> {
    let (api_key, endpoint) = crate::commands::summary_credentials_pub(settings);
    if api_key.is_empty() {
        return HashMap::new();
    }
    let sample: Vec<(String, String)> = turns
        .iter()
        .take(200)
        .map(|t| (t.speaker.clone().unwrap_or_default(), t.text.clone()))
        .collect();
    crate::ai::name_speaker_ids(&sample, &meeting.participants, &api_key, &settings.summary_model, endpoint)
        .await
        .unwrap_or_default()
}

/// Ainda há áudio guardado (o envio falhou) — dá para tentar de novo.
pub fn has_pending_audio(meeting_id: &str) -> bool {
    audio_path(meeting_id).map(|p| p.exists()).unwrap_or(false) || find_import(meeting_id).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_words_into_turns_by_speaker_and_pause() {
        let json = r#"{"words":[
            {"text":"Bom","start":0.0,"type":"word","speaker_id":"speaker_0"},
            {"text":" ","start":0.2,"type":"spacing","speaker_id":"speaker_0"},
            {"text":"dia.","start":0.3,"type":"word","speaker_id":"speaker_0"},
            {"text":"Olá","start":1.0,"type":"word","speaker_id":"speaker_1"},
            {"text":" ","start":1.2,"type":"spacing","speaker_id":"speaker_1"},
            {"text":"tudo","start":1.3,"type":"word","speaker_id":"speaker_1"},
            {"text":"(risos)","start":1.5,"type":"audio_event","speaker_id":"speaker_1"},
            {"text":"bem?","start":4.0,"type":"word","speaker_id":"speaker_1"}
        ]}"#;
        let resp: ScribeResponse = serde_json::from_str(json).unwrap();
        let turns = group_turns(&resp.words);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].text, "Bom dia.");
        assert_eq!(turns[0].speaker.as_deref(), Some("speaker_0"));
        assert_eq!(turns[1].text, "Olá tudo");
        assert_eq!(turns[1].timestamp_ms, 1000);
        assert_eq!(turns[2].text, "bem?"); // pausa de 2,7 s abre outra fala
        assert_eq!(participant_label("speaker_1"), "Participante 2");
    }
}
