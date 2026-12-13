pub mod db;
pub mod process_guard;
pub mod system_guards;
pub mod types;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn detects_onedrive_paths() {
        assert!(system_guards::is_onedrive_managed_path(Path::new(
            r"C:\Users\alice\OneDrive\Documents\book"
        )));
        assert!(!system_guards::is_onedrive_managed_path(Path::new(
            r"C:\Users\alice\AppData\Local\VoxForge"
        )));
    }

    #[test]
    fn battery_pause_triggers_at_or_below_20_percent_off_ac() {
        let low = system_guards::PowerStatus {
            on_ac_power: false,
            battery_percent: Some(20),
        };
        let plugged = system_guards::PowerStatus {
            on_ac_power: true,
            battery_percent: Some(15),
        };
        let high = system_guards::PowerStatus {
            on_ac_power: false,
            battery_percent: Some(55),
        };
        assert!(system_guards::should_pause_for_battery(low, 20));
        assert!(!system_guards::should_pause_for_battery(plugged, 20));
        assert!(!system_guards::should_pause_for_battery(high, 20));
    }

    #[test]
    fn ephemeral_port_and_bearer_token_work() {
        let port = system_guards::allocate_ephemeral_loopback_port().unwrap();
        assert!(port > 0);
        let tok = system_guards::generate_session_bearer_token();
        assert!(tok.starts_with("vf_") && tok.len() > 20);
    }

    #[test]
    fn global_and_project_db_migration_and_merge_undo() {
        let tmp = std::env::temp_dir().join(format!("vof_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let gdb = db::DbHandle::open_global(&tmp.join("global.sqlite")).unwrap();
        {
            let conn = gdb.conn.blocking_lock();
            assert!(db::check_db_integrity(&conn).unwrap());
            db::set_setting(&conn, "compute_device_policy", "\"Auto\"").unwrap();
            assert_eq!(
                db::get_setting(&conn, "compute_device_policy").unwrap(),
                Some("\"Auto\"".to_string())
            );
        }

        let pdb = db::DbHandle::open_project(&tmp.join("project.sqlite")).unwrap();
        {
            let mut conn = pdb.conn.blocking_lock();
            db::seed_demo_fairy_tale(&mut conn).unwrap();
            let chars_before = db::list_characters(&conn).unwrap();
            assert_eq!(chars_before.len(), 3);

            // Merge owl into fox, then undo
            let moved = db::merge_characters_tx(&mut conn, "fox", "owl").unwrap();
            assert_eq!(moved, 1);
            assert_eq!(db::list_characters(&conn).unwrap().len(), 2);

            db::undo_last_character_merge_tx(&mut conn).unwrap();
            assert_eq!(db::list_characters(&conn).unwrap().len(), 3);
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn guarded_child_terminates_cleanly_on_drop() {
        #[cfg(unix)]
        {
            let child = process_guard::GuardedChild::spawn(
                Path::new("/bin/sleep"),
                &["30".to_string()],
                None,
            )
            .unwrap();
            let pid = child.pid();
            assert!(pid > 0);
            drop(child);
            // Verify process no longer exists
            let exists = Path::new(&format!("/proc/{}", pid)).exists();
            assert!(!exists, "사이드카 프로세스가 Drop 후에도 잔존함");
        }
    }

    #[test]
    fn models_manifest_deserializes_cleanly_with_v040_models() {
        let json = include_str!("../../../config/models_manifest.json");
        let manifest: types::ModelManifest = serde_json::from_str(json).unwrap();
        let gemma = manifest
            .models
            .iter()
            .find(|m| m.model_id == "huihui_gemma4_12b_abliterated")
            .expect("Huihui-Gemma-4-12B-abliterated missing");
        assert!(gemma.uncensored_verbatim);
        let vd = manifest
            .models
            .iter()
            .find(|m| m.model_id == "qwen3_17b_anchor")
            .expect("Qwen3-TTS 1.7B VoiceDesign missing");
        assert_eq!(vd.role, types::ModelRole::TtsMain);
        assert!(vd.supports_voice_design);
        assert!(manifest.models.iter().any(|m| m.model_id == "qwen3_asr_06b"));
        assert!(manifest.models.iter().any(|m| m.model_id == "qwen3_asr_17b"));
        for pdf_id in [
            "unpdf_fast_builtin",
            "surya_ocr_25_q8",
            "mineru25_pro_12b",
            "chandra_ocr_2_q4",
            "granite_docling_258m",
        ] {
            let m = manifest
                .models
                .iter()
                .find(|m| m.model_id == pdf_id)
                .unwrap_or_else(|| panic!("PDF Vision OCR model {} missing", pdf_id));
            assert_eq!(m.role, types::ModelRole::PdfVisionOcr);
            if !m.is_builtin {
                assert!(
                    m.files.iter().any(|f| f.role_tag == "mmproj"),
                    "{} must include mmproj vision projector file",
                    pdf_id
                );
            }
        }
    }

    #[test]
    fn semver_update_comparison_works() {
        assert!(types::is_version_newer("0.3.1", "v0.4.0"));
        assert!(types::is_version_newer("0.4.0", "0.4.1"));
        assert!(types::is_version_newer("0.4.9", "0.5.0"));
        assert!(!types::is_version_newer("0.4.1", "v0.4.1"));
        assert!(!types::is_version_newer("0.4.1", "v0.4.0"));
    }
}
