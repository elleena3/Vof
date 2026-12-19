#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod state;

use ab_core::system_guards::query_power_status;
use ab_core::types::AppEvent;
use state::AppState;
use sysinfo::System;
use tauri::{Emitter, Manager};

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let resource_dir = app
                .path()
                .resource_dir()
                .unwrap_or_else(|_| std::env::current_dir().unwrap_or_default());
            let app_state = AppState::initialize(resource_dir)?;
            let data_root = app_state.current_data_root();

            // 동적 다중 드라이브 안전 개방 (tauri.conf.json에 위험한 "**" 대신 실제 데이터 폴더만 허용)
            let _ = app
                .asset_protocol_scope()
                .allow_directory(&data_root, true);

            app.manage(app_state);

            // 실시간 RAM / 배터리 하트비트 발행 + 유휴 미리듣기 TTS 서버 자동 정리 (5초 주기)
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut sys = System::new();
                loop {
                    sys.refresh_memory();
                    let avail_gb =
                        (sys.available_memory() as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
                    let pwr = query_power_status();
                    let _ = handle.emit(
                        "voxforge-event",
                        AppEvent::SystemHeartbeat {
                            available_ram_gb: avail_gb,
                            battery_pct: pwr.battery_percent,
                            on_ac: pwr.on_ac_power,
                        },
                    );
                    if let Some(st) = handle.try_state::<AppState>() {
                        st.evict_idle_preview_tts_server(std::time::Duration::from_secs(180))
                            .await;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::run_hardware_profile,
            commands::get_hardware_profile,
            commands::set_compute_device_policy,
            commands::set_cpu_noise_mode,
            commands::get_defender_exclusion_powershell_cmd,
            commands::run_doctor_diagnostics,
            commands::cleanup_orphan_and_temp_files,
            commands::check_app_update_manual,
            commands::install_app_update,
            commands::get_model_catalog,
            commands::download_model,
            commands::cancel_model_download,
            commands::delete_model,
            commands::list_engine_packs,
            commands::get_auto_install_engines_setting,
            commands::set_auto_install_engines_setting,
            commands::ensure_recommended_engine_packs,
            commands::download_engine_pack,
            commands::set_default_model,
            commands::register_custom_model,
            commands::list_projects,
            commands::list_global_voices_cmd,
            commands::create_demo_fairy_tale_project,
            commands::create_project_from_files,
            commands::create_project_from_pasted_text,
            commands::get_project_source_markdown,
            commands::set_project_language_options,
            commands::analyze_project_with_llm,
            commands::get_tts_model_voice_presets,
            commands::get_tts_model_profile,
            commands::get_tts_model_expert_params,
            commands::set_tts_model_expert_params,
            commands::preview_tts_model_voice,
            commands::list_voice_preview_cache,
            commands::play_cached_voice_preview,
            commands::clear_voice_preview_cache,
            commands::save_preview_to_global_voices,
            commands::release_preview_tts_server,
            commands::read_audio_data_url,
            commands::generate_character_voice_anchor,
            commands::import_character_voice_wav,
            commands::apply_global_voice_to_character,
            commands::save_character_to_global_voices,
            commands::get_project_details,
            commands::get_chapter_chunks_cmd,
            commands::merge_characters,
            commands::undo_last_character_merge,
            commands::get_build_checkpoint_status,
            commands::start_build_pipeline,
            commands::pause_build_pipeline,
            commands::approve_chunk,
            commands::resynth_single_chunk,
            commands::list_chunk_takes_cmd,
            commands::select_chunk_take_cmd,
            commands::revert_chunk_to_prev_wav,
            commands::update_chunk_pause_or_speed,
            commands::get_project_seamless_join_options,
            commands::set_project_seamless_join_options,
            commands::export_audiobook,
            commands::mux_project_narration_to_video,
            commands::reveal_in_windows_explorer,
            commands::inspect_project_storage,
            commands::trash_project,
            commands::run_benchmark,
            commands::export_bench_report,
            commands::allow_data_directory_scope,
            commands::inspect_pdf_document,
            commands::compare_pdf_to_markdown,
            commands::reconvert_project_pdf_with_vision,
            commands::create_project_from_markdown_result,
            commands::save_text_to_file,
        ])
        .run(tauri::generate_context!())
        .expect("VoxForge Tauri 애플리케이션 실행 실패");
}
