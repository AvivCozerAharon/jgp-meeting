// main.rs — JGP Meeting
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod audio;
mod commands;
mod auto_end;
mod corrections;
mod inbox;
mod plaud;
mod knowledge;
mod memory;
mod crypto;
mod detection;
mod export;
mod final_pass;
mod http_client;
mod storage;
mod transcription;
mod updater;

use commands::AppState;
use tauri::{Emitter, Manager};

fn main() {
    env_logger::Builder::from_default_env()
        .filter_level(if cfg!(debug_assertions) {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Warn
        })
        .init();

    log::info!("JGP Meeting iniciando...");

    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(AppState::new())
        .manage(updater::PendingUpdate::default())
        .invoke_handler(tauri::generate_handler![
            // Captura de áudio
            commands::start_capture,
            commands::stop_capture,
            commands::get_capture_status,
            commands::toggle_mic_mute,
            commands::get_current_transcript,
            // Resumo IA (Feature 8: templates)
            commands::generate_summary,
            commands::generate_and_save_summary,
            // Feature 9: E-mail de follow-up
            commands::generate_followup_email,
            // Feature 4: Exportação
            commands::export_meeting,
            commands::open_export_folder,
            // Feature 8: Tipo de reunião
            commands::set_meeting_type,
            // Feature 12: Detecção de apps
            commands::check_meeting_apps,
            // Histórico
            commands::list_meetings,
            commands::search_meetings,
            commands::get_meeting,
            commands::delete_meeting,
            // Configurações
            commands::get_settings,
            commands::save_settings,
            // Feature 13: Atalho global
            commands::register_global_shortcut,
            // Feature 29: Perguntas à transcrição
            commands::ask_about_transcript,
            // Microfones disponíveis
            commands::list_microphones,
            // Teste de microfone (debug)
            commands::test_microphone,
            // Teste de microfone com transcrição interativa
            commands::test_mic_with_transcription,
            // Renomear + editar transcrição
            commands::update_meeting_meta,
            commands::update_meeting_segment,
            commands::rename_meeting_speaker,
            commands::replace_in_meeting,
            commands::delete_meeting_segments,
            auto_end::keep_recording,
            // Gravações de fora: pasta vigiada e Plaud
            inbox::inbox_default_folder,
            inbox::inbox_scan_now,
            inbox::inbox_open_folder,
            inbox::pick_folder,
            plaud::plaud_status,
            plaud::plaud_connect,
            plaud::plaud_disconnect,
            plaud::plaud_sync_now,
            commands::pick_audio_file,
            commands::import_audio_file,
            // Perguntas (todas as reuniões / ao vivo), mapa, memória e receitas
            knowledge::ask_all_meetings,
            knowledge::ask_live,
            knowledge::generate_meeting_visual,
            memory::get_memory,
            memory::save_memory_fact,
            memory::delete_memory_fact,
            memory::suggest_memory_from_meeting,
            memory::get_recipes,
            memory::save_recipes,
            // Integração JGRC
            commands::export_to_jgrc,
            commands::jgrc_open_login,
            commands::jgrc_check_session,
            commands::jgrc_get_export_data,
            // Agenda do Outlook (via JGRC)
            commands::jgrc_my_meetings,
            commands::open_meeting_prompt,
            commands::get_meeting_prompt,
            commands::close_meeting_prompt,
            commands::send_calendar_draft,
            commands::take_recovered_meetings,
            commands::link_calendar_meeting,
            commands::open_meeting_join_url,
            commands::mark_highlight,
            commands::add_attachment,
            commands::get_attachment,
            commands::delete_attachment,
            commands::set_meeting_template,
            commands::identify_meeting_speakers,
            commands::retry_final_pass,
            commands::generate_meeting_chapters,
            commands::translate_meeting_summary,
            commands::translate_to_english,
            commands::has_final_pass_audio,
            updater::get_pending_update,
            updater::install_update_now,
            commands::open_jgrc_url,
            // Tags
            commands::get_tags,
            commands::save_tags,
            commands::update_meeting_tags,
            // Pausa
            commands::toggle_pause_capture,
            // Janela de conformidade
            commands::open_compliance_window,
            commands::close_compliance_window,
            // Wizard de calibração de microfone
            commands::measure_ambient_noise,
            commands::record_calibration_phase,
            commands::compute_calibration,
            commands::test_mic_transcription_phrase,
            // Painel de som do Windows
            commands::open_windows_sound_panel,
        ])
        .setup(|app| {
            #[cfg(debug_assertions)]
            if let Some(window) = app.get_webview_window("main") {
                window.open_devtools();
            }

            // Feature 14: System Tray
            setup_tray(app)?;

            // Feature 13: Atalho global (carregado das configurações)
            setup_global_shortcut(app);

            // Recupera reuniões que ficaram em andamento (crash, queda de luz, kill).
            // Snapshots autosaved em meetings/in_progress/ são promovidos para
            // meetings/ e ficam no AppState até a UI buscar (take_recovered_meetings).
            match storage::recover_in_progress_meetings() {
                Ok(recovered) if !recovered.is_empty() => {
                    log::info!("{} reunião(ões) recuperada(s) do autosave", recovered.len());
                    let _ = app.emit("meetings-recovered", &recovered);
                    *app.state::<AppState>().recovered.lock() = recovered;
                }
                Ok(_) => {}
                Err(e) => log::warn!("Falha na recuperação de reuniões em andamento: {e}"),
            }

            // Atualização automática em segundo plano (ver updater.rs)
            updater::spawn(app.handle().clone());

            // Gravações de fora do app: pasta vigiada (1 min) e Plaud (10 min)
            inbox::spawn(app.handle().clone());
            plaud::spawn(app.handle().clone());

            Ok(())
        })
        // Fechar a janela principal só esconde: o app segue na bandeja (setinha do Windows),
        // gravando se estiver gravando. Sair de verdade é pelo menu do ícone → "Sair".
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && storage::load_settings().map(|s| s.close_to_tray).unwrap_or(true) {
                    api.prevent_close();
                    let _ = window.hide();
                    let _ = window.emit("hidden-to-tray", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("Erro ao executar JGP Meeting");
}

// ─── Feature 14: System Tray ──────────────────────────────────────────────────

/// Ícone de gravando: o ícone do app com uma bolinha vermelha no canto.
fn recording_icon(base: &tauri::image::Image<'_>) -> tauri::image::Image<'static> {
    let (w, h) = (base.width(), base.height());
    let mut rgba = base.rgba().to_vec();
    let r = (w.min(h) as f32) * 0.24;
    let (cx, cy) = (w as f32 - r - 1.0, h as f32 - r - 1.0);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let i = ((y * w + x) * 4) as usize;
            if d <= r {
                rgba[i..i + 4].copy_from_slice(&[239, 68, 68, 255]);
            } else if d <= r + 1.5 {
                rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    tauri::image::Image::new_owned(rgba, w, h)
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Mantém o ícone da bandeja em dia com a gravação: ícone com bolinha vermelha, dica com o
/// tempo ("Gravando 12:34") e o menu com Parar / Fora do registro / Marcar momento.
fn spawn_tray_updater(
    app: tauri::AppHandle,
    tray: tauri::tray::TrayIcon,
    record: tauri::menu::MenuItem<tauri::Wry>,
    pause: tauri::menu::MenuItem<tauri::Wry>,
    mark: tauri::menu::MenuItem<tauri::Wry>,
) {
    let idle_icon = app
        .default_window_icon()
        .map(|i| tauri::image::Image::new_owned(i.rgba().to_vec(), i.width(), i.height()));
    let rec_icon = idle_icon.as_ref().map(recording_icon);
    tauri::async_runtime::spawn(async move {
        let mut last: Option<(bool, bool)> = None;
        loop {
            let state = app.state::<AppState>();
            let capturing = state.capture_state.is_capturing();
            let paused = state.capture_state.is_paused();
            if last != Some((capturing, paused)) {
                last = Some((capturing, paused));
                let _ = record.set_text(if capturing { "⏹  Parar e finalizar" } else { "⏺  Iniciar gravação" });
                let _ = pause.set_enabled(capturing);
                let _ = pause.set_text(if paused { "▶  Retomar (sair do fora do registro)" } else { "🙈  Fora do registro" });
                let _ = mark.set_enabled(capturing && !paused);
                let icon = if capturing { rec_icon.clone() } else { idle_icon.clone() };
                let _ = tray.set_icon(icon);
            }
            let tip = if capturing {
                let secs = state.capture_start.lock().map(|t| t.elapsed().as_secs()).unwrap_or(0);
                format!(
                    "JGP Meeting — {} {:02}:{:02}",
                    if paused { "fora do registro" } else { "gravando" },
                    secs / 60,
                    secs % 60
                )
            } else {
                "JGP Meeting".to_string()
            };
            let _ = tray.set_tooltip(Some(&tip));
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

fn setup_tray(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::{
        menu::{Menu, MenuItem, PredefinedMenuItem},
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    };

    let show_item = MenuItem::with_id(app, "show", "Mostrar JGP Meeting", true, None::<&str>)?;
    let record_item = MenuItem::with_id(app, "toggle-record", "⏺  Iniciar gravação", true, None::<&str>)?;
    let pause_item = MenuItem::with_id(app, "toggle-pause", "🙈  Fora do registro", false, None::<&str>)?;
    let mark_item = MenuItem::with_id(app, "mark", "🔖  Marcar momento", false, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let separator2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&show_item, &separator, &record_item, &pause_item, &mark_item, &separator2, &quit_item],
    )?;

    let tray = TrayIconBuilder::with_id("main-tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("JGP Meeting")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "toggle-record" => {
                let _ = app.emit("toggle-recording", ());
            }
            "toggle-pause" => {
                let _ = app.emit("toggle-pause", ());
            }
            "mark" => {
                let _ = commands::mark_highlight(app.clone());
            }
            "quit" => {
                // Atualização baixada e nada em andamento: o instalador fecha e reabre o app
                if !updater::app_busy(app) && updater::install_pending(app) {
                    return;
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;

    spawn_tray_updater(app.handle().clone(), tray, record_item, pause_item, mark_item);
    Ok(())
}

// ─── Feature 13: Atalho global ────────────────────────────────────────────────

fn setup_global_shortcut(app: &mut tauri::App) {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let settings = storage::load_settings().unwrap_or_default();

    // Atalho de gravação
    let hotkey = settings.global_hotkey.clone();
    if !hotkey.is_empty() {
        let app_handle = app.handle().clone();
        if let Err(e) = app.global_shortcut().on_shortcut(
            hotkey.as_str(),
            move |_app, _s, event| {
                if event.state() == ShortcutState::Pressed {
                    let _ = app_handle.emit("toggle-recording", ());
                }
            },
        ) {
            log::warn!("Falha ao registrar atalho global '{hotkey}': {e}");
        } else {
            log::info!("Atalho global '{hotkey}' registrado");
        }
    }

    // Atalho de mute mic
    let mute_hotkey = settings.mute_mic_hotkey.clone();
    if !mute_hotkey.is_empty() {
        let app_handle = app.handle().clone();
        if let Err(e) = app.global_shortcut().on_shortcut(
            mute_hotkey.as_str(),
            move |_app, _s, event| {
                if event.state() == ShortcutState::Pressed {
                    let _ = app_handle.emit("toggle-mic-mute", ());
                }
            },
        ) {
            log::warn!("Falha ao registrar atalho mute mic '{mute_hotkey}': {e}");
        } else {
            log::info!("Atalho mute mic '{mute_hotkey}' registrado");
        }
    }

    // Atalho de pausa
    let pause_hotkey = settings.pause_hotkey.clone();
    if !pause_hotkey.is_empty() {
        let app_handle = app.handle().clone();
        if let Err(e) = app.global_shortcut().on_shortcut(
            pause_hotkey.as_str(),
            move |_app, _s, event| {
                if event.state() == ShortcutState::Pressed {
                    let _ = app_handle.emit("toggle-pause", ());
                }
            },
        ) {
            log::warn!("Falha ao registrar atalho pause '{pause_hotkey}': {e}");
        } else {
            log::info!("Atalho pause '{pause_hotkey}' registrado");
        }
    }

    // Atalho de marcar momento importante
    let highlight_hotkey = settings.highlight_hotkey.clone();
    if !highlight_hotkey.is_empty() {
        let app_handle = app.handle().clone();
        if let Err(e) = app.global_shortcut().on_shortcut(
            highlight_hotkey.as_str(),
            move |_app, _s, event| {
                if event.state() == ShortcutState::Pressed {
                    let _ = commands::do_mark_highlight(&app_handle);
                }
            },
        ) {
            log::warn!("Falha ao registrar atalho de marcar momento '{highlight_hotkey}': {e}");
        } else {
            log::info!("Atalho de marcar momento '{highlight_hotkey}' registrado");
        }
    }
}
