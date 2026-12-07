//! Pasta vigiada: áudios que chegam numa pasta (ex.: OneDrive, compartilhados do celular)
//! viram reuniões sozinhos — mesmo caminho do "Importar áudio".
//!
//! A cada minuto: arquivos de áudio na pasta (sem subpastas), parados há pelo menos 30 s
//! (o OneDrive terminou de baixar), ainda não importados. Depois de importar, o arquivo vai
//! para a subpasta "Importados" (no celular dá para ver que já entrou).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tauri::{AppHandle, Emitter};

use crate::final_pass::IMPORT_EXTENSIONS;
use crate::storage;

const IMPORTED_DIR: &str = "Importados";
const SETTLE_SECS: u64 = 30;

static SCAN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn registry_path() -> anyhow::Result<PathBuf> {
    Ok(storage::app_data_dir()?.join("inbox_imported.json"))
}

/// Arquivos já importados: "nome|tamanho" → id da reunião (caso mover falhe).
fn load_registry() -> HashMap<String, String> {
    registry_path()
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_registry(reg: &HashMap<String, String>) {
    if let (Ok(p), Ok(json)) = (registry_path(), serde_json::to_string_pretty(reg)) {
        let _ = storage::atomic_write(&p, json.as_bytes());
    }
}

fn key_for(path: &Path, size: u64) -> String {
    format!("{}|{size}", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
}

/// Pasta sugerida: OneDrive da empresa (ou pessoal) \ JGP Meeting \ Gravações.
pub fn default_folder() -> Option<PathBuf> {
    let base = std::env::var("OneDriveCommercial")
        .or_else(|_| std::env::var("OneDrive"))
        .ok()
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join("OneDrive")))?;
    Some(base.join("JGP Meeting").join("Gravações"))
}

/// Uma varredura. Devolve quantos arquivos começaram a ser importados.
pub async fn scan(app: &AppHandle) -> Result<usize, String> {
    let _guard = SCAN_LOCK.lock().await;
    let settings = storage::load_settings().unwrap_or_default();
    let folder = PathBuf::from(settings.inbox_folder.trim());
    if !settings.inbox_enabled || settings.inbox_folder.trim().is_empty() {
        return Ok(0);
    }
    if !folder.is_dir() {
        return Err(format!("Pasta não encontrada: {}", folder.display()));
    }
    let mut registry = load_registry();
    let now = SystemTime::now();
    let mut started = 0;

    let entries = fs::read_dir(&folder).map_err(|e| format!("Erro ao ler a pasta: {e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if !IMPORT_EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }
        // Ainda chegando (OneDrive baixando / celular enviando)
        let settled = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .map(|age| age >= Duration::from_secs(SETTLE_SECS))
            .unwrap_or(false);
        if !settled || meta.len() < 10_000 {
            continue;
        }
        let key = key_for(&path, meta.len());
        if registry.contains_key(&key) {
            continue;
        }

        match crate::commands::import_audio_core(app.clone(), path.to_string_lossy().to_string(), None).await {
            Ok(meeting_id) => {
                log::info!("Pasta vigiada: {} → reunião {meeting_id}", path.display());
                registry.insert(key, meeting_id.clone());
                save_registry(&registry);
                started += 1;
                // Move para "Importados" (o áudio já foi copiado para o app)
                let done_dir = folder.join(IMPORTED_DIR);
                if fs::create_dir_all(&done_dir).is_ok() {
                    if let Some(name) = path.file_name() {
                        let _ = fs::rename(&path, done_dir.join(name));
                    }
                }
                let _ = app.emit("inbox-imported", serde_json::json!({ "meeting_id": meeting_id, "file": path.file_name().map(|n| n.to_string_lossy().to_string()) }));
            }
            Err(e) => {
                log::warn!("Pasta vigiada: falha ao importar {}: {e}", path.display());
                let _ = app.emit("inbox-error", e.clone());
                // Sem chave do ElevenLabs etc.: não insiste em todos os arquivos agora
                break;
            }
        }
    }
    Ok(started)
}

/// Varre a pasta a cada minuto enquanto o app estiver aberto.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            if let Err(e) = scan(&app).await {
                log::debug!("Pasta vigiada: {e}");
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

#[tauri::command]
pub fn inbox_default_folder() -> Result<String, String> {
    let dir = default_folder().ok_or("OneDrive não encontrado neste computador.")?;
    fs::create_dir_all(&dir).map_err(|e| format!("Erro ao criar a pasta: {e}"))?;
    Ok(dir.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn inbox_scan_now(app: AppHandle) -> Result<usize, String> {
    scan(&app).await
}

#[tauri::command]
pub fn inbox_open_folder(path: String) -> Result<(), String> {
    let p = PathBuf::from(path.trim());
    if !p.is_dir() {
        return Err("Pasta não encontrada.".into());
    }
    open::that(p).map_err(|e| format!("Erro ao abrir: {e}"))
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app.dialog().file().set_title("Pasta das gravações").blocking_pick_folder();
    Ok(picked.and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().to_string()))
}
