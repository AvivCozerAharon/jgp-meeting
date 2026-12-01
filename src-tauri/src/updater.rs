// updater.rs — atualização automática em segundo plano.
//
// Procura versão nova ao abrir (depois de 15 s) e a cada 3 h, baixa sem perguntar e:
//   - logo depois de abrir (o usuário ainda não começou nada) instala na hora;
//   - mais tarde, deixa pronta: a UI mostra "Reiniciar agora" e o "Sair" da bandeja instala.
// Nunca instala com gravação em andamento ou com a gravação anterior ainda finalizando
// (transcrição dos últimos trechos, resumo, rascunho no JGRC).
//
// Feito no Rust (e não pelo plugin JS) para não depender de permissões da janela.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::commands::AppState;

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(3 * 60 * 60);
/// Até quanto tempo depois de abrir o app ainda instala sem perguntar
const AUTO_INSTALL_WINDOW: Duration = Duration::from_secs(3 * 60);

/// Atualização baixada esperando um momento seguro para instalar
#[derive(Default)]
pub struct PendingUpdate(pub Mutex<Option<(Update, Vec<u8>)>>);

#[derive(Clone, serde::Serialize)]
struct UpdateReady {
    version: String,
    notes: String,
}

/// Gravando ou ainda finalizando a última gravação
pub fn app_busy(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    state.capture_state.is_capturing() || state.workers_running.load(Ordering::SeqCst) > 0
}

pub fn spawn(app: AppHandle) {
    let started = Instant::now();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK_DELAY).await;
        loop {
            if app.state::<PendingUpdate>().0.lock().is_none() {
                if let Err(e) = check_and_download(&app).await {
                    log::warn!("Verificação de atualização falhou: {e}");
                }
            }
            if started.elapsed() < AUTO_INSTALL_WINDOW && !app_busy(&app) {
                install_pending(&app);
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

async fn check_and_download(app: &AppHandle) -> Result<(), String> {
    let Some(update) = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())? else {
        return Ok(());
    };
    log::info!("Atualização {} encontrada — baixando em segundo plano", update.version);
    let bytes = update.download(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    let ready = UpdateReady { version: update.version.clone(), notes: update.body.clone().unwrap_or_default() };
    *app.state::<PendingUpdate>().0.lock() = Some((update, bytes));
    let _ = app.emit("update-ready", ready);
    Ok(())
}

/// Instala a atualização baixada (o instalador fecha e reabre o app). Devolve false se não havia.
pub fn install_pending(app: &AppHandle) -> bool {
    let Some((update, bytes)) = app.state::<PendingUpdate>().0.lock().take() else {
        return false;
    };
    log::info!("Instalando atualização {}", update.version);
    if let Err(e) = update.install(bytes) {
        log::error!("Falha ao instalar atualização: {e}");
        return false;
    }
    true
}

/// Versão já baixada (para a UI mostrar o aviso se abriu depois do evento)
#[tauri::command]
pub fn get_pending_update(app: AppHandle) -> Option<serde_json::Value> {
    app.state::<PendingUpdate>().0.lock().as_ref().map(|(u, _)| {
        serde_json::json!({ "version": u.version, "notes": u.body.clone().unwrap_or_default() })
    })
}

/// Botão "Reiniciar agora"
#[tauri::command]
pub fn install_update_now(app: AppHandle) -> Result<(), String> {
    if app_busy(&app) {
        return Err("Termine a gravação antes de atualizar.".into());
    }
    if install_pending(&app) { Ok(()) } else { Err("Nenhuma atualização pronta.".into()) }
}
