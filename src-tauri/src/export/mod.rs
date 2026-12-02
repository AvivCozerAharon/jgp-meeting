/// export/mod.rs — Feature 4
/// Exporta reuniões para .txt e .md na pasta Documentos/JGP Meeting.
/// Permite abrir a pasta no explorador de arquivos do sistema.
use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;

use crate::ai::MeetingSummary;
use crate::storage::Meeting;

// ─── Exportação ───────────────────────────────────────────────────────────────

/// Exporta a reunião como texto plano (.txt) e retorna o caminho do arquivo.
pub fn export_txt(meeting: &Meeting) -> Result<String> {
    let path = export_path(meeting, "txt")?;
    fs::write(&path, format_txt(meeting))
        .context(format!("Falha ao escrever {}", path.display()))?;
    log::info!("Exportado TXT: {}", path.display());
    Ok(path.to_string_lossy().to_string())
}

/// Exporta a reunião como Markdown (.md) e retorna o caminho do arquivo.
pub fn export_md(meeting: &Meeting) -> Result<String> {
    let path = export_path(meeting, "md")?;
    fs::write(&path, format_md(meeting))
        .context(format!("Falha ao escrever {}", path.display()))?;
    log::info!("Exportado MD: {}", path.display());
    Ok(path.to_string_lossy().to_string())
}

/// Abre a pasta de exportações no explorador de arquivos do sistema.
pub fn open_export_folder() -> Result<()> {
    let folder = base_export_dir()?;
    open::that(&folder).context(format!("Falha ao abrir pasta: {}", folder.display()))?;
    Ok(())
}

/// Abre o arquivo específico no aplicativo padrão do sistema.
pub fn open_file(path: &str) -> Result<()> {
    open::that(path).context(format!("Falha ao abrir arquivo: {path}"))?;
    Ok(())
}

// ─── Formatadores ─────────────────────────────────────────────────────────────

/// Data de início no fuso local (started_at é gravado em UTC).
fn local_started(meeting: &Meeting) -> String {
    meeting
        .started_at
        .with_timezone(&chrono::Local)
        .format("%d/%m/%Y às %H:%M")
        .to_string()
}

/// Transcrição por trechos: `[mm:ss] Quem: texto` (Você, o nome identificado ou Reunião),
/// juntando falas seguidas da mesma pessoa. Reuniões antigas (sem segments) caem no texto corrido.
fn transcript_blocks(meeting: &Meeting) -> Option<Vec<(String, String, String)>> {
    let segs = meeting.segments.as_ref().filter(|s| !s.is_empty())?;
    let mut blocks: Vec<(String, String, String)> = Vec::new();
    for seg in segs {
        let who = if seg.source == "mic" {
            "Você".to_string()
        } else {
            seg.speaker.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Reunião".to_string())
        };
        match blocks.last_mut() {
            Some((_, last_who, text)) if *last_who == who => {
                text.push(' ');
                text.push_str(seg.text.trim());
            }
            _ => {
                let secs = seg.timestamp_ms / 1000;
                blocks.push((format!("{:02}:{:02}", secs / 60, secs % 60), who, seg.text.trim().to_string()));
            }
        }
    }
    Some(blocks)
}

fn format_txt(meeting: &Meeting) -> String {
    let mut out = String::new();
    let sep = "=".repeat(60);

    out.push_str(&format!("{}\n", sep));
    out.push_str(&format!("  {}\n", meeting.title));
    out.push_str(&format!("{}\n\n", sep));

    if let Some(mt) = &meeting.meeting_type {
        out.push_str(&format!("Tipo: {} {}\n", mt.icon(), mt.label()));
    }

    out.push_str(&format!("Data: {}\n", local_started(meeting)));
    if let Some(client) = meeting.client_name.as_deref().filter(|c| !c.is_empty()) {
        out.push_str(&format!("Cliente: {}\n", client));
    }

    if meeting.duration_secs > 0 {
        let mins = meeting.duration_secs / 60;
        let secs = meeting.duration_secs % 60;
        out.push_str(&format!("Duração: {}m{}s\n", mins, secs));
    }

    out.push('\n');
    out.push_str(&format!("{}\n", "-".repeat(60)));
    out.push_str("TRANSCRIÇÃO\n");
    out.push_str(&format!("{}\n\n", "-".repeat(60)));

    if let Some(blocks) = transcript_blocks(meeting) {
        for (time, who, text) in blocks {
            out.push_str(&format!("[{time}] {who}: {text}\n\n"));
        }
    } else if meeting.transcript.is_empty() {
        out.push_str("(sem transcrição)\n");
    } else {
        out.push_str(&meeting.transcript);
        out.push('\n');
    }

    // Resumo
    if let Some(summary) = &meeting.summary {
        out.push_str(&format!("{}\n", "-".repeat(60)));
        out.push_str("RESUMO\n");
        out.push_str(&format!("{}\n\n", "-".repeat(60)));
        format_summary_txt(&mut out, summary);
    }

    out
}

fn format_md(meeting: &Meeting) -> String {
    let mut out = String::new();

    out.push_str(&format!("# {}\n\n", meeting.title));

    // Metadados
    out.push_str("## 📋 Informações\n\n");
    if let Some(mt) = &meeting.meeting_type {
        out.push_str(&format!("- **Tipo:** {} {}\n", mt.icon(), mt.label()));
    }
    out.push_str(&format!("- **Data:** {}\n", local_started(meeting)));
    if let Some(client) = meeting.client_name.as_deref().filter(|c| !c.is_empty()) {
        out.push_str(&format!("- **Cliente:** {}\n", client));
    }
    if meeting.duration_secs > 0 {
        let mins = meeting.duration_secs / 60;
        let secs = meeting.duration_secs % 60;
        out.push_str(&format!("- **Duração:** {}m{}s\n", mins, secs));
    }
    out.push('\n');

    // Transcrição
    out.push_str("## 🎙️ Transcrição\n\n");
    if let Some(blocks) = transcript_blocks(meeting) {
        for (time, who, text) in blocks {
            out.push_str(&format!("**[{time}] {who}:** {text}\n\n"));
        }
    } else if meeting.transcript.is_empty() {
        out.push_str("*(sem transcrição)*\n\n");
    } else {
        out.push_str(&meeting.transcript);
        out.push_str("\n\n");
    }

    // Resumo
    if let Some(summary) = &meeting.summary {
        format_summary_md(&mut out, summary);
    }

    // Rodapé
    out.push_str("---\n");
    out.push_str("*Gerado por JGP Meeting*\n");
    out
}

fn format_summary_txt(out: &mut String, s: &MeetingSummary) {
    out.push_str(&format!("Resumo:\n{}\n\n", s.summary));

    if let Some(email) = &s.followup_email {
        out.push_str("E-mail de Follow-up:\n");
        out.push_str(email);
        out.push('\n');
    }
}

fn format_summary_md(out: &mut String, s: &MeetingSummary) {
    out.push_str("## 🤖 Resumo Gerado por IA\n\n");
    out.push_str(&format!("{}\n\n", s.summary));

    if let Some(email) = &s.followup_email {
        out.push_str("### 📧 E-mail de Follow-up\n\n");
        out.push_str("```\n");
        out.push_str(email);
        out.push_str("\n```\n\n");
    }
}

// ─── Utilitários internos ─────────────────────────────────────────────────────

fn base_export_dir() -> Result<PathBuf> {
    let dir = dirs::document_dir()
        .context("Não foi possível localizar pasta Documentos")?
        .join("JGP Meeting");
    fs::create_dir_all(&dir).context("Falha ao criar pasta de exportações")?;
    Ok(dir)
}

fn export_path(meeting: &Meeting, ext: &str) -> Result<PathBuf> {
    let dir = base_export_dir()?;
    let safe_title = sanitize(&meeting.title);
    let short_id = &meeting.id[..8];
    Ok(dir.join(format!("{safe_title}_{short_id}.{ext}")))
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}
