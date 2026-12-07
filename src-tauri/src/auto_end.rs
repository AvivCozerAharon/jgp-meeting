//! Fim da reunião automático: durante a gravação, olha o nível do áudio (chamada + microfone)
//! e o horário de fim da reunião da agenda.
//!
//! - Silêncio por N minutos → avisa (notificação do Windows + pill flutuante + tela) e, se
//!   ninguém responder em GRACE_SECS, para e finaliza a gravação.
//! - Passou 5 min do fim da reunião da agenda → só avisa (reunião estourar é normal).
//!
//! "Continuar gravando" (keep_recording) adia o aviso por SNOOZE_SECS.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager};

use crate::commands::{AppState, CaptureSession};
use crate::storage;

/// Depois do aviso de silêncio, quanto tempo até parar sozinho.
pub const GRACE_SECS: u64 = 120;
/// "Continuar gravando" adia novos avisos por este tempo.
const SNOOZE_SECS: u64 = 10 * 60;
/// Avisa quando passa este tempo do fim marcado na agenda.
const CALENDAR_OVERRUN_SECS: i64 = 5 * 60;

/// Até quando (epoch s) os avisos ficam adiados.
static SNOOZE_UNTIL: AtomicU64 = AtomicU64::new(0);

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::warn!("Notificação não exibida: {e}");
    }
}

/// O pill flutuante ganha uma segunda linha com a pergunta enquanto há aviso.
fn overlay_expanded(app: &AppHandle, expanded: bool) {
    if let Some(w) = app.get_webview_window("compliance") {
        let _ = w.set_size(tauri::LogicalSize::new(340.0, if expanded { 118.0 } else { 64.0 }));
    }
}

fn clear_notice(app: &AppHandle) {
    overlay_expanded(app, false);
    let _ = app.emit("meeting-end-cleared", ());
}

fn raise_notice(app: &AppHandle, payload: serde_json::Value) {
    overlay_expanded(app, true);
    let _ = app.emit("meeting-end-suspected", payload);
}

/// "Continuar gravando": cancela o aviso atual e adia novos.
#[tauri::command]
pub fn keep_recording(app: AppHandle) {
    SNOOZE_UNTIL.store(now_epoch() + SNOOZE_SECS, Ordering::SeqCst);
    clear_notice(&app);
}

/// Monitora a gravação desta sessão até ela acabar.
pub fn spawn(app: AppHandle, session: Arc<CaptureSession>, calendar_end: Option<chrono::DateTime<chrono::Utc>>) {
    SNOOZE_UNTIL.store(0, Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        let mut settings = storage::load_settings().unwrap_or_default();
        let mut tick: u32 = 0;
        let mut last_voice = Instant::now();
        // Some(instante do aviso) enquanto o aviso de silêncio está de pé
        let mut silence_notice: Option<Instant> = None;
        let mut calendar_noticed = false;

        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let state = app.state::<AppState>();
            if !state.capture_state.is_capturing() || !Arc::ptr_eq(&state.current_session(), &session) {
                break;
            }
            tick += 1;
            if tick % 15 == 0 {
                settings = storage::load_settings().unwrap_or_default();
            }
            if !settings.auto_end_detection {
                last_voice = Instant::now();
                continue;
            }

            // Fora do registro: silêncio intencional, não conta
            if state.capture_state.is_paused() {
                last_voice = Instant::now();
                continue;
            }

            // Fala recente em qualquer fonte (marcada na captura, acima do limiar de silêncio)
            let cap = &state.capture_state;
            let last_ms = cap.last_system_voice_ms.load(Ordering::Relaxed).max(cap.last_mic_voice_ms.load(Ordering::Relaxed));
            if crate::audio::epoch_ms().saturating_sub(last_ms) < 2_000 {
                last_voice = Instant::now();
                if silence_notice.take().is_some() {
                    clear_notice(&app);
                }
            }

            let snoozed = now_epoch() < SNOOZE_UNTIL.load(Ordering::SeqCst);
            if snoozed {
                if silence_notice.take().is_some() {
                    clear_notice(&app);
                }
                last_voice = Instant::now();
                continue;
            }

            // ── Silêncio prolongado ──
            let silent = last_voice.elapsed().as_secs();
            let limit = u64::from(settings.end_silence_minutes.max(1)) * 60;
            match silence_notice {
                None if silent >= limit => {
                    silence_notice = Some(Instant::now());
                    let stop_in = settings.auto_stop_on_silence.then_some(GRACE_SECS);
                    raise_notice(&app, serde_json::json!({ "reason": "silence", "silent_secs": silent, "stop_in_secs": stop_in }));
                    let body = match stop_in {
                        Some(s) => format!("{} min sem fala. A gravação para sozinha em {} min — abra o app para continuar.", silent / 60, s / 60),
                        None => format!("{} min sem fala. Pare a gravação se a reunião acabou.", silent / 60),
                    };
                    notify(&app, "A reunião acabou?", &body);
                }
                Some(at) if settings.auto_stop_on_silence && at.elapsed().as_secs() >= GRACE_SECS => {
                    log::info!("Gravação parada por silêncio ({} s sem fala)", silent);
                    let _ = app.emit("request-stop-recording", "silence");
                    notify(&app, "Gravação finalizada", "Parei a gravação depois do silêncio. O resumo está sendo gerado.");
                    break;
                }
                _ => {}
            }

            // ── Horário da agenda ──
            if let (Some(end), false) = (calendar_end, calendar_noticed) {
                if (chrono::Utc::now() - end).num_seconds() >= CALENDAR_OVERRUN_SECS {
                    calendar_noticed = true;
                    let local = end.with_timezone(&chrono::Local).format("%H:%M");
                    // Não sobrepõe o aviso de silêncio (que tem contagem)
                    if silence_notice.is_none() {
                        raise_notice(&app, serde_json::json!({ "reason": "calendar", "ends_at": end.to_rfc3339(), "stop_in_secs": null }));
                    }
                    notify(&app, "Ainda gravando", &format!("A reunião da agenda terminava às {local}. Pare a gravação se já acabou."));
                }
            }
        }
    });
}
