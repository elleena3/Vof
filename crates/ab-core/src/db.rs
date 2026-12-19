use crate::types::{
    ChapterDto, CharacterDto, ChunkStatus, ChunkTakeDto, EmotionTag, GlobalVoiceDto,
    ProjectSummary, StudioChunkDto,
};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

pub const CURRENT_GLOBAL_DB_VERSION: i32 = 1;
pub const CURRENT_PROJECT_DB_VERSION: i32 = 3;

#[derive(Clone)]
pub struct DbHandle {
    pub path: PathBuf,
    pub conn: Arc<Mutex<Connection>>,
}

impl DbHandle {
    pub fn open_global(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = open_with_safe_migration(db_path, CURRENT_GLOBAL_DB_VERSION, migrate_global_db)?;
        Ok(Self {
            path: db_path.to_path_buf(),
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn open_project(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn =
            open_with_safe_migration(db_path, CURRENT_PROJECT_DB_VERSION, migrate_project_db)?;
        Ok(Self {
            path: db_path.to_path_buf(),
            conn: Arc::new(Mutex::new(conn)),
        })
    }
}

pub fn open_with_safe_migration(
    db_path: &Path,
    target_version: i32,
    migrate_fn: impl FnOnce(&Connection, i32) -> Result<()>,
) -> Result<Connection> {
    let existed = db_path.exists();
    let conn = Connection::open(db_path)
        .with_context(|| format!("SQLite DB 열기 실패: {}", db_path.display()))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;",
    )?;
    let cur_ver: i32 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    if cur_ver < target_version {
        if existed && cur_ver > 0 {
            let bak = db_path.with_extension(format!("sqlite.v{}.bak", cur_ver));
            let _ = std::fs::copy(db_path, bak);
        }
        migrate_fn(&conn, cur_ver)?;
        conn.execute_batch(&format!("PRAGMA user_version = {};", target_version))?;
    }
    Ok(conn)
}

fn migrate_global_db(conn: &Connection, _from_ver: i32) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS projects_index (
            project_id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            author TEXT NOT NULL,
            book_mode TEXT NOT NULL,
            workspace_dir TEXT NOT NULL,
            cover_path TEXT,
            current_step INTEGER NOT NULL,
            progress_ratio REAL NOT NULL DEFAULT 0.0,
            total_duration_ms INTEGER NOT NULL DEFAULT 0,
            last_output_path TEXT,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS global_voices (
            voice_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            tags_json TEXT NOT NULL,
            gender TEXT NOT NULL,
            age_band TEXT NOT NULL,
            voice_prompt TEXT NOT NULL,
            anchor_wav_path TEXT NOT NULL,
            anchor_transcript TEXT NOT NULL,
            anchor_embedding BLOB NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS installed_models (
            model_id TEXT PRIMARY KEY,
            is_custom INTEGER NOT NULL DEFAULT 0,
            role TEXT NOT NULL,
            backend TEXT NOT NULL,
            local_root_dir TEXT NOT NULL,
            total_size_bytes INTEGER NOT NULL,
            verified_sha256 INTEGER NOT NULL DEFAULT 1,
            custom_endpoint_url TEXT,
            installed_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS benchmark_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            hardware_fingerprint TEXT NOT NULL,
            compute_device TEXT NOT NULL,
            stage TEXT NOT NULL,
            model_id TEXT NOT NULL,
            dataset_kind TEXT NOT NULL,
            raw_rtf REAL,
            effective_rtf REAL,
            avg_retries REAL,
            tokens_per_sec REAL,
            peak_ram_mb REAL NOT NULL,
            swap_pressure_events INTEGER NOT NULL,
            cer_score REAL,
            speaker_sim_score REAL,
            json_pass_rate REAL,
            user_blind_votes INTEGER NOT NULL DEFAULT 0,
            measured_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS night_queue (
            queue_id INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id TEXT NOT NULL,
            status TEXT NOT NULL,
            post_action TEXT NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS experiment_presets (
            preset_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            config_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

fn migrate_project_db(conn: &Connection, from_ver: i32) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS project_meta (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS chapters (
            chapter_idx INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            is_included INTEGER NOT NULL DEFAULT 1,
            source_filename TEXT
        );

        CREATE TABLE IF NOT EXISTS characters (
            canonical_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            aliases_json TEXT NOT NULL,
            role_type TEXT NOT NULL,
            gender TEXT NOT NULL,
            age_band TEXT NOT NULL,
            color_hex TEXT NOT NULL,
            voice_prompt TEXT NOT NULL,
            anchor_wav_path TEXT NOT NULL,
            anchor_transcript TEXT NOT NULL,
            anchor_embedding BLOB,
            intense_anchor_path TEXT,
            soft_anchor_path TEXT,
            preset_fallback TEXT,
            fixed_seed INTEGER NOT NULL,
            is_locked INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS character_merge_history (
            merge_id INTEGER PRIMARY KEY AUTOINCREMENT,
            target_id TEXT NOT NULL,
            merged_character_json TEXT NOT NULL,
            affected_chunk_ids_json TEXT NOT NULL,
            merged_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS pronunciation_dict (
            source_term TEXT PRIMARY KEY,
            spoken_form TEXT NOT NULL,
            is_regex INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS chunks (
            chunk_id TEXT PRIMARY KEY,
            chapter_idx INTEGER NOT NULL,
            seq_idx INTEGER NOT NULL,
            lang TEXT NOT NULL,
            speaker_id TEXT NOT NULL,
            speaker_confidence REAL NOT NULL,
            emotion TEXT NOT NULL,
            is_monologue INTEGER NOT NULL DEFAULT 0,
            continuation INTEGER NOT NULL DEFAULT 0,
            speed_rate REAL NOT NULL DEFAULT 1.0,
            pause_after_ms INTEGER NOT NULL DEFAULT 300,
            display_text TEXT NOT NULL,
            tts_input_text TEXT NOT NULL,
            verify_ref_text TEXT NOT NULL,
            content_hash TEXT NOT NULL,
            status TEXT NOT NULL,
            retry_count INTEGER NOT NULL DEFAULT 0,
            last_cer REAL,
            last_speaker_sim REAL,
            last_reason TEXT,
            wav_path TEXT,
            prev_wav_path TEXT,
            actual_duration_ms INTEGER,
            word_timestamps_json TEXT,
            sync_start_ms INTEGER,
            sync_end_ms INTEGER,
            FOREIGN KEY(chapter_idx) REFERENCES chapters(chapter_idx),
            FOREIGN KEY(speaker_id) REFERENCES characters(canonical_id)
        );
        CREATE INDEX IF NOT EXISTS idx_chunks_chapter_seq ON chunks(chapter_idx, seq_idx);
        CREATE INDEX IF NOT EXISTS idx_chunks_status ON chunks(status);

        CREATE TABLE IF NOT EXISTS chapter_cache (
            chapter_idx INTEGER PRIMARY KEY,
            chapter_title TEXT NOT NULL,
            aggregate_hash TEXT NOT NULL,
            m4a_path TEXT NOT NULL,
            duration_ms INTEGER NOT NULL,
            cues_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS edit_snapshots (
            snapshot_id INTEGER PRIMARY KEY AUTOINCREMENT,
            label TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            referenced_wavs_json TEXT NOT NULL DEFAULT '[]',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS chunk_takes (
            take_id TEXT PRIMARY KEY,
            chunk_id TEXT NOT NULL,
            take_index INTEGER NOT NULL,
            label TEXT NOT NULL,
            wav_path TEXT NOT NULL,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            model_id TEXT,
            model_name TEXT,
            speaker_id TEXT NOT NULL,
            preset_slot TEXT,
            voice_prompt TEXT,
            tts_input_text TEXT NOT NULL,
            speed_rate REAL NOT NULL DEFAULT 1.0,
            pause_after_ms INTEGER NOT NULL DEFAULT 300,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_chunk_takes_chunk ON chunk_takes(chunk_id, take_index);",
    )?;

    // v1 -> v2 안전 무손실 마이그레이션: 기존 프로젝트의 chunks 테이블에 자막 싱크 타임코드 컬럼 추가
    if from_ver > 0 && from_ver < 2 {
        let mut stmt = conn.prepare("PRAGMA table_info(chunks)")?;
        let existing_cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        if !existing_cols.iter().any(|c| c == "sync_start_ms") {
            conn.execute_batch("ALTER TABLE chunks ADD COLUMN sync_start_ms INTEGER;")?;
        }
        if !existing_cols.iter().any(|c| c == "sync_end_ms") {
            conn.execute_batch("ALTER TABLE chunks ADD COLUMN sync_end_ms INTEGER;")?;
        }
    }

    // v2 -> v3 안전 마이그레이션: 기존에 이미 생성된 문장 WAV를 #1 '최초본'으로 chunk_takes에 자동 등록
    if from_ver > 0 && from_ver < 3 {
        let now = Utc::now().to_rfc3339();
        let mut stmt = conn.prepare(
            "SELECT chunk_id, wav_path, COALESCE(actual_duration_ms, 0), speaker_id, tts_input_text, speed_rate, pause_after_ms
             FROM chunks
             WHERE wav_path IS NOT NULL AND TRIM(wav_path) != ''",
        )?;
        let rows: Vec<(String, String, i64, String, String, f64, i32)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();
        for (cid, wp, dur, spk, txt, spd, pause) in rows {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM chunk_takes WHERE chunk_id = ?1",
                    params![cid],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                let tid = format!("{}_t01", cid);
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO chunk_takes (
                        take_id, chunk_id, take_index, label, wav_path, duration_ms,
                        model_id, model_name, speaker_id, preset_slot, voice_prompt,
                        tts_input_text, speed_rate, pause_after_ms, created_at
                     ) VALUES (?1, ?2, 1, '최초본', ?3, ?4, NULL, NULL, ?5, NULL, NULL, ?6, ?7, ?8, ?9)",
                    params![tid, cid, wp, dur, spk, txt, spd, pause, now],
                );
            }
        }
    }
    Ok(())
}

pub fn content_hash_str(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    hex::encode(h.finalize())[..16].to_string()
}

pub fn check_db_integrity(conn: &Connection) -> Result<bool> {
    let res: String = conn.query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
    Ok(res.eq_ignore_ascii_case("ok"))
}

// --- Global DB helpers ---

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn set_setting(conn: &Connection, key: &str, value_json: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        params![key, value_json],
    )?;
    Ok(())
}

pub fn upsert_project_index(conn: &Connection, summary: &ProjectSummary) -> Result<()> {
    conn.execute(
        "INSERT INTO projects_index (
            project_id, title, author, book_mode, workspace_dir, cover_path,
            current_step, progress_ratio, total_duration_ms, last_output_path, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(project_id) DO UPDATE SET
            title = excluded.title,
            author = excluded.author,
            book_mode = excluded.book_mode,
            workspace_dir = excluded.workspace_dir,
            cover_path = excluded.cover_path,
            current_step = excluded.current_step,
            progress_ratio = excluded.progress_ratio,
            total_duration_ms = excluded.total_duration_ms,
            last_output_path = excluded.last_output_path,
            updated_at = excluded.updated_at",
        params![
            summary.project_id,
            summary.title,
            summary.author,
            summary.book_mode,
            summary.workspace_dir,
            summary.cover_path,
            summary.current_step,
            summary.progress_ratio,
            summary.total_duration_ms,
            summary.last_output_path,
            summary.updated_at,
        ],
    )?;
    Ok(())
}

pub fn list_projects_index(conn: &Connection) -> Result<Vec<ProjectSummary>> {
    let mut stmt = conn.prepare(
        "SELECT project_id, title, author, book_mode, workspace_dir, cover_path,
                current_step, progress_ratio, total_duration_ms, last_output_path, updated_at
         FROM projects_index ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ProjectSummary {
            project_id: r.get(0)?,
            title: r.get(1)?,
            author: r.get(2)?,
            book_mode: r.get(3)?,
            workspace_dir: r.get(4)?,
            cover_path: r.get(5)?,
            current_step: r.get(6)?,
            progress_ratio: r.get(7)?,
            total_duration_ms: r.get(8)?,
            last_output_path: r.get(9)?,
            updated_at: r.get(10)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

pub fn list_global_voices(conn: &Connection) -> Result<Vec<GlobalVoiceDto>> {
    let mut stmt = conn.prepare(
        "SELECT voice_id, display_name, tags_json, gender, age_band, voice_prompt,
                anchor_wav_path, anchor_transcript, created_at
         FROM global_voices ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let tags_json: String = r.get(2)?;
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        Ok(GlobalVoiceDto {
            voice_id: r.get(0)?,
            display_name: r.get(1)?,
            tags,
            gender: r.get(3)?,
            age_band: r.get(4)?,
            voice_prompt: r.get(5)?,
            anchor_wav_path: r.get(6)?,
            anchor_transcript: r.get(7)?,
            created_at: r.get(8)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

// --- Project DB helpers ---

pub fn get_project_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value_json FROM project_meta WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn set_project_meta(conn: &Connection, key: &str, value_json: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO project_meta (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        params![key, value_json],
    )?;
    Ok(())
}

pub fn list_chapters(conn: &Connection) -> Result<Vec<ChapterDto>> {
    let mut stmt = conn.prepare(
        "SELECT c.chapter_idx, c.title, c.is_included, c.source_filename,
                (SELECT COUNT(*) FROM chunks k WHERE k.chapter_idx = c.chapter_idx)
         FROM chapters c ORDER BY c.chapter_idx ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ChapterDto {
            chapter_idx: r.get(0)?,
            title: r.get(1)?,
            is_included: r.get::<_, i32>(2)? != 0,
            source_filename: r.get(3)?,
            chunk_count: r.get(4)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

pub fn list_characters(conn: &Connection) -> Result<Vec<CharacterDto>> {
    let mut stmt = conn.prepare(
        "SELECT c.canonical_id, c.display_name, c.aliases_json, c.role_type, c.gender, c.age_band,
                c.color_hex, c.voice_prompt, c.anchor_wav_path, c.anchor_transcript,
                c.intense_anchor_path, c.soft_anchor_path, c.preset_fallback, c.fixed_seed, c.is_locked,
                (SELECT COUNT(*) FROM chunks k WHERE k.speaker_id = c.canonical_id)
         FROM characters c ORDER BY
            CASE c.role_type WHEN 'Narrator' THEN 0 WHEN 'Main' THEN 1 WHEN 'Supporting' THEN 2 WHEN 'SystemVoice' THEN 3 ELSE 4 END,
            (SELECT COUNT(*) FROM chunks k WHERE k.speaker_id = c.canonical_id) DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let aliases_json: String = r.get(2)?;
        let aliases: Vec<String> = serde_json::from_str(&aliases_json).unwrap_or_default();
        Ok(CharacterDto {
            canonical_id: r.get(0)?,
            display_name: r.get(1)?,
            aliases,
            role_type: r.get(3)?,
            gender: r.get(4)?,
            age_band: r.get(5)?,
            color_hex: r.get(6)?,
            voice_prompt: r.get(7)?,
            anchor_wav_path: r.get(8)?,
            anchor_transcript: r.get(9)?,
            intense_anchor_path: r.get(10)?,
            soft_anchor_path: r.get(11)?,
            preset_fallback: r.get(12)?,
            fixed_seed: r.get(13)?,
            is_locked: r.get::<_, i32>(14)? != 0,
            line_count: r.get(15)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

pub fn get_chapter_chunks(
    conn: &Connection,
    chapter_idx: i32,
    only_flagged: bool,
) -> Result<Vec<StudioChunkDto>> {
    let sql = if only_flagged {
        "SELECT k.chunk_id, k.chapter_idx, k.seq_idx, k.lang, k.speaker_id,
                c.display_name, c.color_hex, k.speaker_confidence, k.emotion,
                k.is_monologue, k.speed_rate, k.pause_after_ms, k.display_text,
                k.tts_input_text, k.verify_ref_text, k.status, k.last_cer,
                k.last_speaker_sim, k.last_reason, k.wav_path, k.prev_wav_path,
                k.actual_duration_ms, k.sync_start_ms, k.sync_end_ms,
                (SELECT COUNT(*) FROM chunk_takes t WHERE t.chunk_id = k.chunk_id)
         FROM chunks k JOIN characters c ON k.speaker_id = c.canonical_id
         WHERE k.chapter_idx = ?1 AND k.status IN ('AmbiguousSpeaker', 'Warning', 'NeedsManualFix', 'RetryScheduled')
         ORDER BY k.seq_idx ASC"
    } else {
        "SELECT k.chunk_id, k.chapter_idx, k.seq_idx, k.lang, k.speaker_id,
                c.display_name, c.color_hex, k.speaker_confidence, k.emotion,
                k.is_monologue, k.speed_rate, k.pause_after_ms, k.display_text,
                k.tts_input_text, k.verify_ref_text, k.status, k.last_cer,
                k.last_speaker_sim, k.last_reason, k.wav_path, k.prev_wav_path,
                k.actual_duration_ms, k.sync_start_ms, k.sync_end_ms,
                (SELECT COUNT(*) FROM chunk_takes t WHERE t.chunk_id = k.chunk_id)
         FROM chunks k JOIN characters c ON k.speaker_id = c.canonical_id
         WHERE k.chapter_idx = ?1
         ORDER BY k.seq_idx ASC"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![chapter_idx], |r| {
        let emotion_s: String = r.get(8)?;
        let status_s: String = r.get(15)?;
        Ok(StudioChunkDto {
            chunk_id: r.get(0)?,
            chapter_idx: r.get(1)?,
            seq_idx: r.get(2)?,
            lang: r.get(3)?,
            speaker_id: r.get(4)?,
            speaker_name: r.get(5)?,
            speaker_color: r.get(6)?,
            speaker_confidence: r.get(7)?,
            emotion: EmotionTag::from_str_lossy(&emotion_s),
            is_monologue: r.get::<_, i32>(9)? != 0,
            speed_rate: r.get(10)?,
            pause_after_ms: r.get(11)?,
            display_text: r.get(12)?,
            tts_input_text: r.get(13)?,
            verify_ref_text: r.get(14)?,
            status: ChunkStatus::from_str_lossy(&status_s),
            last_cer: r.get(16)?,
            last_speaker_sim: r.get(17)?,
            last_reason: r.get(18)?,
            wav_path: r.get(19)?,
            prev_wav_path: r.get(20)?,
            actual_duration_ms: r.get(21)?,
            sync_start_ms: r.get(22)?,
            sync_end_ms: r.get(23)?,
            take_count: r.get::<_, i32>(24).unwrap_or(0),
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

pub struct NewChunkTakeInput<'a> {
    pub chunk_id: &'a str,
    pub wav_path: &'a str,
    pub duration_ms: i64,
    pub model_id: Option<&'a str>,
    pub model_name: Option<&'a str>,
    pub speaker_id: &'a str,
    pub preset_slot: Option<&'a str>,
    pub voice_prompt: Option<&'a str>,
    pub tts_input_text: &'a str,
    pub speed_rate: f64,
    pub pause_after_ms: i32,
}

/// 최초본(#1)이 아직 기록되지 않은 문장에 최초 녹음본을 안전하게 보존합니다.
/// 이미 #1 최초본이 존재하면 덮어쓰지 않고 그대로 유지합니다.
pub fn ensure_initial_chunk_take(
    conn: &Connection,
    input: &NewChunkTakeInput<'_>,
) -> Result<bool> {
    if input.wav_path.trim().is_empty() {
        return Ok(false);
    }
    let existing_cnt: i32 = conn
        .query_row(
            "SELECT COUNT(*) FROM chunk_takes WHERE chunk_id = ?1",
            params![input.chunk_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if existing_cnt > 0 {
        return Ok(false);
    }
    let take_id = format!("{}_t01", input.chunk_id);
    conn.execute(
        "INSERT INTO chunk_takes (
            take_id, chunk_id, take_index, label, wav_path, duration_ms,
            model_id, model_name, speaker_id, preset_slot, voice_prompt,
            tts_input_text, speed_rate, pause_after_ms, created_at
         ) VALUES (?1, ?2, 1, '최초본', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            take_id,
            input.chunk_id,
            input.wav_path,
            input.duration_ms,
            input.model_id,
            input.model_name,
            input.speaker_id,
            input.preset_slot,
            input.voice_prompt,
            input.tts_input_text,
            input.speed_rate,
            input.pause_after_ms,
            Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(true)
}

/// 문장 편집 후 새 버전(#2 2차 수정, #3 3차 수정...)을 이력에 누적 추가합니다.
/// (기존 wav가 있었는데 아직 #1 최초본 기록이 없다면 먼저 #1 최초본을 자동 보존한 뒤 #2를 추가합니다.)
pub fn append_chunk_take(
    conn: &Connection,
    input: &NewChunkTakeInput<'_>,
    custom_label: Option<&str>,
) -> Result<ChunkTakeDto> {
    let max_idx: i32 = conn
        .query_row(
            "SELECT COALESCE(MAX(take_index), 0) FROM chunk_takes WHERE chunk_id = ?1",
            params![input.chunk_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let next_idx = max_idx + 1;
    let label = custom_label
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            if next_idx == 1 {
                "최초본".to_string()
            } else {
                format!("{}차 수정", next_idx)
            }
        });
    let take_id = format!(
        "{}_t{:02}_{}",
        input.chunk_id,
        next_idx,
        &uuid::Uuid::new_v4().to_string()[..6]
    );
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO chunk_takes (
            take_id, chunk_id, take_index, label, wav_path, duration_ms,
            model_id, model_name, speaker_id, preset_slot, voice_prompt,
            tts_input_text, speed_rate, pause_after_ms, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            take_id,
            input.chunk_id,
            next_idx,
            label,
            input.wav_path,
            input.duration_ms,
            input.model_id,
            input.model_name,
            input.speaker_id,
            input.preset_slot,
            input.voice_prompt,
            input.tts_input_text,
            input.speed_rate,
            input.pause_after_ms,
            now,
        ],
    )?;
    Ok(ChunkTakeDto {
        take_id,
        chunk_id: input.chunk_id.to_string(),
        take_index: next_idx,
        label,
        wav_path: input.wav_path.to_string(),
        duration_ms: input.duration_ms,
        model_id: input.model_id.map(|s| s.to_string()),
        model_name: input.model_name.map(|s| s.to_string()),
        speaker_id: input.speaker_id.to_string(),
        preset_slot: input.preset_slot.map(|s| s.to_string()),
        voice_prompt: input.voice_prompt.map(|s| s.to_string()),
        tts_input_text: input.tts_input_text.to_string(),
        speed_rate: input.speed_rate,
        pause_after_ms: input.pause_after_ms,
        created_at: now,
        is_active: true,
    })
}

/// 특정 문장의 전체 저장 버전 목록 조회 (최초본 #1 → 2차 수정 → 3차 수정 순)
pub fn list_chunk_takes(conn: &Connection, chunk_id: &str) -> Result<Vec<ChunkTakeDto>> {
    let active_wav: Option<String> = conn
        .query_row(
            "SELECT wav_path FROM chunks WHERE chunk_id = ?1",
            params![chunk_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let mut stmt = conn.prepare(
        "SELECT take_id, chunk_id, take_index, label, wav_path, duration_ms,
                model_id, model_name, speaker_id, preset_slot, voice_prompt,
                tts_input_text, speed_rate, pause_after_ms, created_at
         FROM chunk_takes
         WHERE chunk_id = ?1
         ORDER BY take_index ASC",
    )?;
    let rows = stmt.query_map(params![chunk_id], |r| {
        let wp: String = r.get(4)?;
        let is_active = active_wav.as_deref() == Some(wp.as_str());
        Ok(ChunkTakeDto {
            take_id: r.get(0)?,
            chunk_id: r.get(1)?,
            take_index: r.get(2)?,
            label: r.get(3)?,
            wav_path: wp,
            duration_ms: r.get(5)?,
            model_id: r.get(6)?,
            model_name: r.get(7)?,
            speaker_id: r.get(8)?,
            preset_slot: r.get(9)?,
            voice_prompt: r.get(10)?,
            tts_input_text: r.get(11)?,
            speed_rate: r.get(12)?,
            pause_after_ms: r.get(13)?,
            created_at: r.get(14)?,
            is_active,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

/// 저장된 여러 버전 중 마음에 드는 하나를 현재 오디오북 적용본으로 전환 (모든 버전은 그대로 보존)
pub fn select_chunk_take_tx(
    conn: &mut Connection,
    chunk_id: &str,
    take_id: &str,
) -> Result<ChunkTakeDto> {
    let tx = conn.transaction()?;
    let take: ChunkTakeDto = tx
        .query_row(
            "SELECT take_id, chunk_id, take_index, label, wav_path, duration_ms,
                    model_id, model_name, speaker_id, preset_slot, voice_prompt,
                    tts_input_text, speed_rate, pause_after_ms, created_at
             FROM chunk_takes
             WHERE chunk_id = ?1 AND take_id = ?2",
            params![chunk_id, take_id],
            |r| {
                Ok(ChunkTakeDto {
                    take_id: r.get(0)?,
                    chunk_id: r.get(1)?,
                    take_index: r.get(2)?,
                    label: r.get(3)?,
                    wav_path: r.get(4)?,
                    duration_ms: r.get(5)?,
                    model_id: r.get(6)?,
                    model_name: r.get(7)?,
                    speaker_id: r.get(8)?,
                    preset_slot: r.get(9)?,
                    voice_prompt: r.get(10)?,
                    tts_input_text: r.get(11)?,
                    speed_rate: r.get(12)?,
                    pause_after_ms: r.get(13)?,
                    created_at: r.get(14)?,
                    is_active: true,
                })
            },
        )
        .map_err(|_| anyhow!("선택한 음성 버전을 찾을 수 없습니다."))?;

    if !Path::new(&take.wav_path).exists() {
        return Err(anyhow!(
            "선택한 버전의 WAV 파일이 디스크에 존재하지 않습니다: {}",
            take.wav_path
        ));
    }

    let hash = content_hash_str(&take.tts_input_text);
    tx.execute(
        "UPDATE chunks
         SET wav_path = ?1, actual_duration_ms = ?2, tts_input_text = ?3, verify_ref_text = ?3,
             content_hash = ?4, speaker_id = ?5, speed_rate = ?6, pause_after_ms = ?7,
             status = 'Passed', last_reason = NULL
         WHERE chunk_id = ?8",
        params![
            take.wav_path,
            take.duration_ms,
            take.tts_input_text,
            hash,
            take.speaker_id,
            take.speed_rate,
            take.pause_after_ms,
            chunk_id,
        ],
    )?;
    tx.commit()?;
    Ok(take)
}

/// 프로젝트 전체에 저장된 모든 최초본·수정본 버전 목록 조회 (삭제 전 용량 안내 및 보존 백업용)
pub fn list_all_project_takes(conn: &Connection) -> Result<Vec<ChunkTakeDto>> {
    let mut stmt = conn.prepare(
        "SELECT t.take_id, t.chunk_id, t.take_index, t.label, t.wav_path, t.duration_ms,
                t.model_id, t.model_name, t.speaker_id, t.preset_slot, t.voice_prompt,
                t.tts_input_text, t.speed_rate, t.pause_after_ms, t.created_at,
                CASE WHEN k.wav_path = t.wav_path THEN 1 ELSE 0 END
         FROM chunk_takes t
         LEFT JOIN chunks k ON k.chunk_id = t.chunk_id
         ORDER BY t.chunk_id ASC, t.take_index ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ChunkTakeDto {
            take_id: r.get(0)?,
            chunk_id: r.get(1)?,
            take_index: r.get(2)?,
            label: r.get(3)?,
            wav_path: r.get(4)?,
            duration_ms: r.get(5)?,
            model_id: r.get(6)?,
            model_name: r.get(7)?,
            speaker_id: r.get(8)?,
            preset_slot: r.get(9)?,
            voice_prompt: r.get(10)?,
            tts_input_text: r.get(11)?,
            speed_rate: r.get(12)?,
            pause_after_ms: r.get(13)?,
            created_at: r.get(14)?,
            is_active: r.get::<_, i32>(15).unwrap_or(0) != 0,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(Into::into)
}

/// 1클릭 인물 병합 + Undo 이력 기록
pub fn merge_characters_tx(
    conn: &mut Connection,
    target_id: &str,
    source_id: &str,
) -> Result<usize> {
    if target_id == source_id {
        return Ok(0);
    }
    let tx = conn.transaction()?;

    let source_char: CharacterDto = tx
        .query_row(
            "SELECT canonical_id, display_name, aliases_json, role_type, gender, age_band,
                    color_hex, voice_prompt, anchor_wav_path, anchor_transcript,
                    intense_anchor_path, soft_anchor_path, preset_fallback, fixed_seed, is_locked
             FROM characters WHERE canonical_id = ?1",
            params![source_id],
            |r| {
                let aliases_json: String = r.get(2)?;
                Ok(CharacterDto {
                    canonical_id: r.get(0)?,
                    display_name: r.get(1)?,
                    aliases: serde_json::from_str(&aliases_json).unwrap_or_default(),
                    role_type: r.get(3)?,
                    gender: r.get(4)?,
                    age_band: r.get(5)?,
                    color_hex: r.get(6)?,
                    voice_prompt: r.get(7)?,
                    anchor_wav_path: r.get(8)?,
                    anchor_transcript: r.get(9)?,
                    intense_anchor_path: r.get(10)?,
                    soft_anchor_path: r.get(11)?,
                    preset_fallback: r.get(12)?,
                    fixed_seed: r.get(13)?,
                    is_locked: r.get::<_, i32>(14)? != 0,
                    line_count: 0,
                })
            },
        )
        .with_context(|| format!("병합 대상 인물 '{}' 없음", source_id))?;

    let mut stmt = tx.prepare("SELECT chunk_id FROM chunks WHERE speaker_id = ?1")?;
    let affected_ids: Vec<String> = stmt
        .query_map(params![source_id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);

    let updated = tx.execute(
        "UPDATE chunks SET speaker_id = ?1 WHERE speaker_id = ?2",
        params![target_id, source_id],
    )?;

    // Merge aliases into target
    let target_aliases_json: String = tx.query_row(
        "SELECT aliases_json FROM characters WHERE canonical_id = ?1",
        params![target_id],
        |r| r.get(0),
    )?;
    let mut target_aliases: Vec<String> =
        serde_json::from_str(&target_aliases_json).unwrap_or_default();
    if !target_aliases.contains(&source_char.display_name) {
        target_aliases.push(source_char.display_name.clone());
    }
    for a in &source_char.aliases {
        if !target_aliases.contains(a) {
            target_aliases.push(a.clone());
        }
    }
    tx.execute(
        "UPDATE characters SET aliases_json = ?1 WHERE canonical_id = ?2",
        params![serde_json::to_string(&target_aliases)?, target_id],
    )?;

    tx.execute(
        "INSERT INTO character_merge_history (target_id, merged_character_json, affected_chunk_ids_json, merged_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            target_id,
            serde_json::to_string(&source_char)?,
            serde_json::to_string(&affected_ids)?,
            Utc::now().to_rfc3339()
        ],
    )?;

    tx.execute(
        "DELETE FROM characters WHERE canonical_id = ?1",
        params![source_id],
    )?;

    tx.commit()?;
    Ok(updated)
}

/// 직전 인물 병합 1클릭 취소
pub fn undo_last_character_merge_tx(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    let row: Option<(i64, String, String)> = tx
        .query_row(
            "SELECT merge_id, merged_character_json, affected_chunk_ids_json
             FROM character_merge_history ORDER BY merge_id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;

    let (merge_id, char_json, chunk_ids_json) =
        row.ok_or_else(|| anyhow!("되돌릴 인물 병합 이력이 없습니다."))?;
    let c: CharacterDto = serde_json::from_str(&char_json)?;
    let chunk_ids: Vec<String> = serde_json::from_str(&chunk_ids_json)?;

    tx.execute(
        "INSERT INTO characters (
            canonical_id, display_name, aliases_json, role_type, gender, age_band,
            color_hex, voice_prompt, anchor_wav_path, anchor_transcript,
            intense_anchor_path, soft_anchor_path, preset_fallback, fixed_seed, is_locked
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            c.canonical_id,
            c.display_name,
            serde_json::to_string(&c.aliases)?,
            c.role_type,
            c.gender,
            c.age_band,
            c.color_hex,
            c.voice_prompt,
            c.anchor_wav_path,
            c.anchor_transcript,
            c.intense_anchor_path,
            c.soft_anchor_path,
            c.preset_fallback,
            c.fixed_seed,
            if c.is_locked { 1 } else { 0 },
        ],
    )?;

    for cid in chunk_ids {
        tx.execute(
            "UPDATE chunks SET speaker_id = ?1 WHERE chunk_id = ?2",
            params![c.canonical_id, cid],
        )?;
    }

    tx.execute(
        "DELETE FROM character_merge_history WHERE merge_id = ?1",
        params![merge_id],
    )?;

    tx.commit()?;
    Ok(())
}

/// 30초 체험 동화 내장 프로젝트 시더
pub fn seed_demo_fairy_tale(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO chapters (chapter_idx, title, is_included, source_filename)
         VALUES (1, '1장. 별빛 시계탑의 작은 여우', 1, 'demo_fairy_tale.txt')",
        [],
    )?;

    let chars = [
        ("narrator", "해설자", "Narrator", "Neutral", "Adult", "#94A3B8", "차분하고 따뜻한 동화 해설자 목소리", 101),
        ("fox", "아기 여우 루미", "Main", "Female", "Child", "#60A5FA", "밝고 호기심 가득한 어린 여우 목소리", 202),
        ("owl", "시계공 부엉이", "Main", "Male", "Elder", "#F59E0B", "깊고 온화한 할아버지 부엉이 목소리", 303),
    ];
    for (id, name, role, gender, age, color, prompt, seed) in chars {
        tx.execute(
            "INSERT OR REPLACE INTO characters (
                canonical_id, display_name, aliases_json, role_type, gender, age_band,
                color_hex, voice_prompt, anchor_wav_path, anchor_transcript, fixed_seed, is_locked
             ) VALUES (?1, ?2, '[]', ?3, ?4, ?5, ?6, ?7, '', '', ?8, 1)",
            params![id, name, role, gender, age, color, prompt, seed],
        )?;
    }

    let lines = [
        ("narrator", "Neutral", 0, 350, "깊은 밤, 언덕 위 별빛 시계탑에서 은은한 종소리가 울려 퍼졌습니다."),
        ("fox", "Joyful", 0, 300, "\"할아버지! 오늘 밤에는 정말로 별이 내려오는 소리를 들을 수 있나요?\""),
        ("owl", "Soft", 0, 400, "\"허허, 귀를 가만히 기울여 보렴. 마음속 시계가 고요해지면 별빛도 노래를 부른단다.\""),
        ("narrator", "Soft", 0, 350, "아기 여우 루미가 숨을 고르자, 창문 너머로 반짝이는 은하수가 부드럽게 속삭였습니다."),
        ("fox", "Intense", 0, 500, "\"와, 정말이에요! 꼭 음악처럼 반짝거려요!\""),
    ];

    for (idx, (spk, emo, mono, pause_ms, text)) in lines.iter().enumerate() {
        let cid = format!("ch1_seq{:04}", idx + 1);
        let hash = content_hash_str(text);
        tx.execute(
            "INSERT OR REPLACE INTO chunks (
                chunk_id, chapter_idx, seq_idx, lang, speaker_id, speaker_confidence,
                emotion, is_monologue, continuation, speed_rate, pause_after_ms,
                display_text, tts_input_text, verify_ref_text, content_hash, status
             ) VALUES (?1, 1, ?2, 'ko', ?3, 0.99, ?4, ?5, 0, 1.0, ?6, ?7, ?7, ?7, ?8, 'Pending')",
            params![cid, (idx + 1) as i32, spk, emo, mono, pause_ms, text, hash],
        )?;
    }
    tx.commit()?;
    Ok(())
}
