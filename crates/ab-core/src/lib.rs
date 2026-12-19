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
        assert!(types::is_version_newer("0.5.0", "0.6.0"));
        assert!(!types::is_version_newer("0.4.1", "v0.4.1"));
        assert!(!types::is_version_newer("0.4.1", "v0.4.0"));
    }

    #[test]
    fn project_db_v1_to_v2_migration_adds_sync_columns() {
        let tmp = std::env::temp_dir().join(format!("vof_mig_v2_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let db_path = tmp.join("project.sqlite");

        // 구버전(v1) DB 시뮬레이션 (sync_start_ms / sync_end_ms 컬럼 없음)
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE chapters (chapter_idx INTEGER PRIMARY KEY, title TEXT NOT NULL, is_included INTEGER NOT NULL DEFAULT 1, source_filename TEXT);
                 CREATE TABLE characters (canonical_id TEXT PRIMARY KEY, display_name TEXT NOT NULL, aliases_json TEXT NOT NULL, role_type TEXT NOT NULL, gender TEXT NOT NULL, age_band TEXT NOT NULL, color_hex TEXT NOT NULL, voice_prompt TEXT NOT NULL, anchor_wav_path TEXT NOT NULL, anchor_transcript TEXT NOT NULL, anchor_embedding BLOB, intense_anchor_path TEXT, soft_anchor_path TEXT, preset_fallback TEXT, fixed_seed INTEGER NOT NULL, is_locked INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE chunks (chunk_id TEXT PRIMARY KEY, chapter_idx INTEGER NOT NULL, seq_idx INTEGER NOT NULL, lang TEXT NOT NULL, speaker_id TEXT NOT NULL, speaker_confidence REAL NOT NULL, emotion TEXT NOT NULL, is_monologue INTEGER NOT NULL DEFAULT 0, continuation INTEGER NOT NULL DEFAULT 0, speed_rate REAL NOT NULL DEFAULT 1.0, pause_after_ms INTEGER NOT NULL DEFAULT 300, display_text TEXT NOT NULL, tts_input_text TEXT NOT NULL, verify_ref_text TEXT NOT NULL, content_hash TEXT NOT NULL, status TEXT NOT NULL, retry_count INTEGER NOT NULL DEFAULT 0, last_cer REAL, last_speaker_sim REAL, last_reason TEXT, wav_path TEXT, prev_wav_path TEXT, actual_duration_ms INTEGER, word_timestamps_json TEXT);
                 INSERT INTO chapters VALUES (1, '1장', 1, NULL);
                 INSERT INTO characters VALUES ('narrator', '해설자', '[]', 'Narrator', 'Neutral', 'Adult', '#94A3B8', '', '', '', NULL, NULL, NULL, NULL, 101, 1);
                 INSERT INTO chunks (chunk_id, chapter_idx, seq_idx, lang, speaker_id, speaker_confidence, emotion, display_text, tts_input_text, verify_ref_text, content_hash, status)
                 VALUES ('ch1_seq0001', 1, 1, 'ko', 'narrator', 0.95, 'Neutral', '기존 문장', '기존 문장', '기존 문장', 'abc', 'Pending');
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }

        // v2로 열면 자동 마이그레이션 후 기존 청크 조회 및 싱크 타임코드 저장 가능
        let pdb = db::DbHandle::open_project(&db_path).unwrap();
        {
            let conn = pdb.conn.blocking_lock();
            let chunks = db::get_chapter_chunks(&conn, 1, false).unwrap();
            assert_eq!(chunks.len(), 1);
            assert_eq!(chunks[0].sync_start_ms, None);
            assert_eq!(chunks[0].sync_end_ms, None);
            conn.execute(
                "UPDATE chunks SET sync_start_ms = 1200, sync_end_ms = 4800 WHERE chunk_id = 'ch1_seq0001'",
                [],
            )
            .unwrap();
            let updated = db::get_chapter_chunks(&conn, 1, false).unwrap();
            assert_eq!(updated[0].sync_start_ms, Some(1200));
            assert_eq!(updated[0].sync_end_ms, Some(4800));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn chunk_checkpoint_resume_requires_done_status_and_valid_wav() {
        let tmp = std::env::temp_dir().join(format!("vof_resume_chk_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let good_wav = tmp.join("good.wav");
        std::fs::write(&good_wav, vec![0u8; 256]).unwrap();
        let tiny_wav = tmp.join("tiny.wav");
        std::fs::write(&tiny_wav, vec![0u8; 44]).unwrap();

        let make_chunk = |status: types::ChunkStatus, wav: Option<String>| types::StudioChunkDto {
            chunk_id: "c1".into(),
            chapter_idx: 1,
            seq_idx: 1,
            lang: "ko".into(),
            speaker_id: "narrator".into(),
            speaker_name: "해설자".into(),
            speaker_color: "#fff".into(),
            speaker_confidence: 1.0,
            emotion: types::EmotionTag::Neutral,
            is_monologue: false,
            speed_rate: 1.0,
            pause_after_ms: 300,
            display_text: "테스트".into(),
            tts_input_text: "테스트".into(),
            verify_ref_text: "테스트".into(),
            status,
            last_cer: None,
            last_speaker_sim: None,
            last_reason: None,
            wav_path: wav,
            prev_wav_path: None,
            actual_duration_ms: Some(1200),
            sync_start_ms: None,
            sync_end_ms: None,
            take_count: 1,
        };

        let good_s = good_wav.to_string_lossy().to_string();
        assert!(make_chunk(types::ChunkStatus::Passed, Some(good_s.clone())).is_resumable_checkpoint());
        assert!(make_chunk(types::ChunkStatus::Warning, Some(good_s.clone())).is_resumable_checkpoint());
        assert!(!make_chunk(types::ChunkStatus::Pending, Some(good_s.clone())).is_resumable_checkpoint());
        assert!(!make_chunk(types::ChunkStatus::NeedsManualFix, Some(good_s)).is_resumable_checkpoint());
        assert!(!make_chunk(types::ChunkStatus::Passed, None).is_resumable_checkpoint());
        assert!(
            !make_chunk(
                types::ChunkStatus::Passed,
                Some(tiny_wav.to_string_lossy().to_string())
            )
            .is_resumable_checkpoint()
        );
        assert!(
            !make_chunk(
                types::ChunkStatus::Passed,
                Some(tmp.join("missing.wav").to_string_lossy().to_string())
            )
            .is_resumable_checkpoint()
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn chunk_takes_history_preserves_initial_and_switches_active_take() {
        let tmp = std::env::temp_dir().join(format!("vof_takes_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let db_path = tmp.join("project.sqlite");
        let w1 = tmp.join("t1.wav");
        let w2 = tmp.join("t2.wav");
        let w3 = tmp.join("t3.wav");
        std::fs::write(&w1, vec![1u8; 256]).unwrap();
        std::fs::write(&w2, vec![2u8; 256]).unwrap();
        std::fs::write(&w3, vec![3u8; 256]).unwrap();
        let w1s = w1.to_string_lossy().to_string();
        let w2s = w2.to_string_lossy().to_string();
        let w3s = w3.to_string_lossy().to_string();

        let pdb = db::DbHandle::open_project(&db_path).unwrap();
        let mut conn = pdb.conn.blocking_lock();
        db::seed_demo_fairy_tale(&mut conn).unwrap();
        let chunks = db::get_chapter_chunks(&conn, 1, false).unwrap();
        let cid = chunks[0].chunk_id.clone();

        // #1 최초본 저장 → take_count == 1 (수정 전 버튼 미노출 조건)
        conn.execute(
            "UPDATE chunks SET wav_path = ?1, actual_duration_ms = 1000, status = 'Passed' WHERE chunk_id = ?2",
            rusqlite::params![w1s, cid],
        )
        .unwrap();
        let inserted = db::ensure_initial_chunk_take(
            &conn,
            &db::NewChunkTakeInput {
                chunk_id: &cid,
                wav_path: &w1s,
                duration_ms: 1000,
                model_id: Some("supertonic3_onnx"),
                model_name: Some("Supertonic 3"),
                speaker_id: "narrator",
                preset_slot: Some("F1"),
                voice_prompt: None,
                tts_input_text: "최초 텍스트",
                speed_rate: 1.0,
                pause_after_ms: 300,
            },
        )
        .unwrap();
        assert!(inserted);
        assert_eq!(db::get_chapter_chunks(&conn, 1, false).unwrap()[0].take_count, 1);

        // #2 2차 수정 & #3 3차 수정 (다른 AI 모델)
        let t2 = db::append_chunk_take(
            &conn,
            &db::NewChunkTakeInput {
                chunk_id: &cid,
                wav_path: &w2s,
                duration_ms: 1150,
                model_id: Some("cosyvoice3_rl_q4k"),
                model_name: Some("CosyVoice 3 RL"),
                speaker_id: "narrator",
                preset_slot: Some("fleurs-ko"),
                voice_prompt: None,
                tts_input_text: "이차 수정 텍스트",
                speed_rate: 0.95,
                pause_after_ms: 350,
            },
            None,
        )
        .unwrap();
        let t3 = db::append_chunk_take(
            &conn,
            &db::NewChunkTakeInput {
                chunk_id: &cid,
                wav_path: &w3s,
                duration_ms: 1200,
                model_id: Some("voxcpm2_q4k"),
                model_name: Some("VoxCPM2 48kHz"),
                speaker_id: "narrator",
                preset_slot: None,
                voice_prompt: None,
                tts_input_text: "삼차 수정 텍스트",
                speed_rate: 1.05,
                pause_after_ms: 400,
            },
            None,
        )
        .unwrap();
        assert_eq!(t2.take_index, 2);
        assert_eq!(t2.label, "2차 수정");
        assert_eq!(t3.take_index, 3);
        assert_eq!(t3.label, "3차 수정");
        assert_eq!(db::get_chapter_chunks(&conn, 1, false).unwrap()[0].take_count, 3);

        // #2 선택 → chunks.wav_path가 w2s로 전환되며 3개 버전 모두 그대로 보존됨
        db::select_chunk_take_tx(&mut conn, &cid, &t2.take_id).unwrap();
        let takes = db::list_chunk_takes(&conn, &cid).unwrap();
        assert_eq!(takes.len(), 3);
        assert!(!takes[0].is_active);
        assert!(takes[1].is_active);
        assert!(!takes[2].is_active);

        // #1 최초본 다시 선택 가능 (별도 되돌리기 버튼 불필요)
        db::select_chunk_take_tx(&mut conn, &cid, &takes[0].take_id).unwrap();
        let takes_after = db::list_chunk_takes(&conn, &cid).unwrap();
        assert!(takes_after[0].is_active);
        assert_eq!(takes_after.len(), 3);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
