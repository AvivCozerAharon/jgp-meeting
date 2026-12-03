// main.rs — JGP Meeting
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod audio;
mod commands;
mod corrections;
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

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Erro ao executar JGP Meeting");
}

// ─── Feature 14: System Tray ──────────────────────────────────────────────────

fn setup_tray(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::{
        menu::{Menu, MenuItem, PredefinedMenuItem},
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    };

    let show_item = MenuItem::with_id(app, "show", "Mostrar JGP Meeting", true, None::<&str>)?;
    let record_item = MenuItem::with_id(app, "toggle-record", "⏺  Iniciar Gravação", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&show_item, &record_item, &separator, &quit_item])?;

    let _tray = TrayIconBuilder::new()
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("JGP Meeting")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            "toggle-record" => {
                let _ = app.emit("toggle-recording", ());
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
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        })
        .build(app)?;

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
