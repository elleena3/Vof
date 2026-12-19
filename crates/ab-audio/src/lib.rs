use ab_core::types::{EmotionTag, ExportMode, StudioChunkDto};
use anyhow::{bail, Context, Result};
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const INTERNAL_SAMPLE_RATE: u32 = 24_000;
pub const VERIFIER_SAMPLE_RATE: u32 = 16_000;

/// Windows OS Error 32 파일 잠금을 차단하는 불변 해시 WAV 파일명
pub fn immutable_chunk_wav_name(
    chapter_idx: i32,
    seq_idx: i32,
    content_hash: &str,
    seed: i64,
) -> String {
    let h8 = if content_hash.len() >= 8 {
        &content_hash[..8]
    } else {
        content_hash
    };
    format!("ch{}_seq{:04}_{}_{}.wav", chapter_idx, seq_idx, h8, seed)
}

/// rubato 고품질 모노 리샘플러 (44.1kHz -> 24kHz, 24kHz -> 16kHz 등)
pub fn resample_mono(samples: &[f32], from_hz: u32, to_hz: u32) -> Result<Vec<f32>> {
    if samples.is_empty() || from_hz == to_hz {
        return Ok(samples.to_vec());
    }
    let ratio = to_hz as f64 / from_hz as f64;
    let params = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };
    let chunk_size = 1024usize.min(samples.len().max(64));
    let mut resampler = SincFixedIn::<f32>::new(ratio, 2.0, params, chunk_size, 1)?;
    let mut out = Vec::with_capacity(((samples.len() as f64) * ratio) as usize + 256);

    let mut pos = 0usize;
    while pos < samples.len() {
        let end = (pos + chunk_size).min(samples.len());
        let mut block = samples[pos..end].to_vec();
        if block.len() < chunk_size {
            block.resize(chunk_size, 0.0);
        }
        let waves = vec![block];
        let res = resampler.process(&waves, None)?;
        out.extend_from_slice(&res[0]);
        pos = end;
    }

    let expected_len = ((samples.len() as f64) * ratio).round() as usize;
    if out.len() > expected_len {
        out.truncate(expected_len);
    }
    Ok(out)
}

pub fn read_wav_f32_mono(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut reader = hound::WavReader::open(path)
        .with_context(|| format!("WAV 읽기 실패: {}", path.display()))?;
    let spec = reader.spec();
    let ch = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
        hound::SampleFormat::Int => {
            let max_v = ((1i64 << (spec.bits_per_sample - 1)) - 1) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max_v))
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let mono = if ch == 1 {
        raw
    } else {
        raw.chunks(ch)
            .map(|f| f.iter().sum::<f32>() / ch as f32)
            .collect()
    };
    Ok((mono, spec.sample_rate))
}

pub fn write_wav_f32_mono(path: &Path, samples: &[f32], sample_rate: u32) -> Result<i64> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for &s in samples {
        writer.write_sample(s.clamp(-1.0, 1.0))?;
    }
    writer.finalize()?;
    Ok(((samples.len() as f64 / sample_rate as f64) * 1000.0).round() as i64)
}

/// 경계 10ms 코사인 페이드 인/아웃
pub fn apply_cosine_fade(samples: &mut [f32], sample_rate: u32, fade_ms: f32) {
    let fade_n = ((sample_rate as f32 * fade_ms / 1000.0).round() as usize).min(samples.len() / 2);
    if fade_n == 0 {
        return;
    }
    for i in 0..fade_n {
        let g = 0.5 * (1.0 - (std::f32::consts::PI * i as f32 / fade_n as f32).cos());
        samples[i] *= g;
        let tail = samples.len() - 1 - i;
        samples[tail] *= g;
    }
}

/// -68 dBFS 컴포트 노이즈 (호흡 구간 완전 디지털 무음 부자연스러움 제거)
pub fn generate_comfort_noise(num_samples: usize, dbfs: f32, mut seed: u64) -> Vec<f32> {
    let amp = 10.0f32.powf(dbfs / 20.0);
    let mut out = Vec::with_capacity(num_samples);
    for _ in 0..num_samples {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let u = ((seed >> 33) as f32 / (u32::MAX as f32)) * 2.0 - 1.0;
        out.push(u * amp);
    }
    out
}

/// 감정 게인(Soft -3dB / Intense +2dB) + tanh 소프트 리미터
pub fn apply_emotion_gain_and_limiter(samples: &mut [f32], emotion: EmotionTag) {
    let gain_db: f32 = match emotion {
        EmotionTag::Soft => -3.0,
        EmotionTag::Intense => 2.0,
        EmotionTag::Joyful => 0.5,
        EmotionTag::Tense => 1.0,
        EmotionTag::Neutral => 0.0,
    };
    let lin = 10.0f32.powf(gain_db / 20.0);
    for s in samples.iter_mut() {
        *s = (*s * lin).tanh();
    }
}

/// 독백(속마음) 공간감 필터 (부드러운 로우패스 + 미세 초기 반사음)
pub fn apply_monologue_filter(samples: &mut [f32], sample_rate: u32) {
    let mut lp = 0.0f32;
    let alpha = 0.35f32;
    for s in samples.iter_mut() {
        lp = lp + alpha * (*s - lp);
        *s = lp;
    }
    let delay = (sample_rate as usize * 28) / 1000; // 28ms
    if samples.len() > delay {
        let orig = samples.to_vec();
        for i in delay..samples.len() {
            samples[i] = (samples[i] + orig[i - delay] * 0.14).clamp(-0.98, 0.98);
        }
    }
}

/// 앞뒤 과도한 TTS 무음 패딩 제거 (자막 싱크 여유 확보, 말끝 손실 방지를 위해 keep_pad_ms 보존)
pub fn trim_silence_f32(
    samples: &[f32],
    sample_rate: u32,
    threshold_dbfs: f32,
    keep_pad_ms: u32,
) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let thresh = 10.0f32.powf(threshold_dbfs / 20.0);
    let pad = (sample_rate as usize * keep_pad_ms as usize) / 1000;
    let Some(first) = samples.iter().position(|&s| s.abs() >= thresh) else {
        return samples.to_vec();
    };
    let last = samples
        .iter()
        .rposition(|&s| s.abs() >= thresh)
        .unwrap_or(samples.len() - 1);
    let start = first.saturating_sub(pad);
    let end = (last + 1 + pad).min(samples.len());
    samples[start..end].to_vec()
}

/// FFmpeg `atempo` 체인 생성 (단일 필터 범위 0.5~2.0을 초과해도 자동 직렬 분할)
pub fn build_ffmpeg_atempo_chain(tempo: f64) -> String {
    let mut rem = tempo.clamp(0.5, 4.0);
    let mut parts = Vec::new();
    while rem > 2.0 {
        parts.push("atempo=2.0".to_string());
        rem /= 2.0;
    }
    while rem < 0.5 {
        parts.push("atempo=0.5".to_string());
        rem /= 0.5;
    }
    parts.push(format!("atempo={:.4}", rem));
    parts.join(",")
}

/// 순수 Rust Hann-window 50% OLA 시간 압축 폴백 (FFmpeg 없을 때 피치 변화 없이 길이 맞춤)
fn ola_time_compress_f32(samples: &[f32], sample_rate: u32, tempo: f64) -> Vec<f32> {
    if samples.len() < 1024 || tempo <= 1.01 {
        return samples.to_vec();
    }
    let win_len = ((sample_rate as usize * 30) / 1000).max(256) & !1; // ~30ms 짝수 윈도우
    let syn_hop = win_len / 2;
    let ana_hop = ((syn_hop as f64) * tempo).round().max(1.0) as usize;
    let target_len = ((samples.len() as f64) / tempo).round().max(1.0) as usize;
    let mut out = vec![0.0f32; target_len + win_len];

    let hann: Vec<f32> = (0..win_len)
        .map(|i| {
            0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (win_len as f32)).cos())
        })
        .collect();

    let mut in_pos = 0usize;
    let mut out_pos = 0usize;
    while in_pos + win_len <= samples.len() && out_pos + win_len <= out.len() {
        for k in 0..win_len {
            out[out_pos + k] += samples[in_pos + k] * hann[k];
        }
        in_pos += ana_hop;
        out_pos += syn_hop;
    }
    out.truncate(target_len);
    out
}

/// 피치 보존 시간 맞춤 (FFmpeg `atempo` 우선 사용, 부재 시 순수 Rust OLA 폴백)
pub fn time_stretch_pcm_pitch_preserving(
    samples: &[f32],
    sample_rate: u32,
    tempo: f64,
    ffmpeg_bin: Option<&Path>,
) -> Result<Vec<f32>> {
    if samples.is_empty() || tempo <= 1.01 {
        return Ok(samples.to_vec());
    }
    if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
        let uid = format!(
            "vof_tempo_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let in_wav = std::env::temp_dir().join(format!("{}_in.wav", uid));
        let out_wav = std::env::temp_dir().join(format!("{}_out.wav", uid));
        if write_wav_f32_mono(&in_wav, samples, sample_rate).is_ok() {
            let af = build_ffmpeg_atempo_chain(tempo);
            let sr_s = sample_rate.to_string();
            let in_s = in_wav.to_string_lossy().to_string();
            let out_s = out_wav.to_string_lossy().to_string();
            let res = run_hidden_cmd(
                ff,
                &[
                    "-hide_banner",
                    "-y",
                    "-i",
                    &in_s,
                    "-af",
                    &af,
                    "-ar",
                    &sr_s,
                    "-ac",
                    "1",
                    &out_s,
                ],
            );
            let _ = std::fs::remove_file(&in_wav);
            if let Ok(output) = res {
                if output.status.success() && out_wav.exists() {
                    if let Ok((stretched, sr_out)) = read_wav_f32_mono(&out_wav) {
                        let _ = std::fs::remove_file(&out_wav);
                        return resample_mono(&stretched, sr_out, sample_rate);
                    }
                }
            }
            let _ = std::fs::remove_file(&out_wav);
        }
    }
    Ok(ola_time_compress_f32(samples, sample_rate, tempo))
}

/// 발화 구간(Active Speech) 기준 RMS/피크 안전 정규화 (-18 LUFS 근사, -1.5 dBTP 클램프)
/// 자막 싱크 트랙처럼 긴 무음 구간이 섞여 있어도 발화 구간이 과증폭되지 않도록 보호합니다.
pub fn normalize_loudness_fallback(samples: &mut [f32], target_lufs: f32, peak_dbtp: f32) {
    if samples.is_empty() {
        return;
    }
    let mut sum_sq = 0.0f64;
    let mut active_cnt = 0usize;
    for &s in samples.iter() {
        if s.abs() > 0.002 {
            sum_sq += (s as f64) * (s as f64);
            active_cnt += 1;
        }
    }
    let rms = if active_cnt > 128 {
        (sum_sq / active_cnt as f64).sqrt() as f32
    } else {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    };
    if rms < 1e-6 {
        return;
    }
    let cur_db = 20.0 * rms.log10();
    let gain_db = (target_lufs - cur_db).clamp(-18.0, 18.0);
    let gain = 10.0f32.powf(gain_db / 20.0);
    let peak_ceil = 10.0f32.powf(peak_dbtp / 20.0);
    for s in samples.iter_mut() {
        *s = (*s * gain).clamp(-peak_ceil, peak_ceil);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub chunk_id: String,
    pub speaker_name: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// 오디오북 문장·문단 이음새 제어 & 무음 트리밍 옵션 (기본값으로 자동 적용, 전문가 옵션에서 미세 조정 가능)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeamlessJoinOptions {
    pub trim_silence: bool,
    pub trim_threshold_db: f32,
    pub trim_keep_pad_ms: u32,
    pub sentence_gap_ms: u32,
    pub paragraph_gap_ms: u32,
    pub crossfade_ms: f32,
    pub comfort_noise_dbfs: f32,
    pub target_lufs: f32,
}

impl Default for SeamlessJoinOptions {
    fn default() -> Self {
        Self {
            trim_silence: true,
            trim_threshold_db: -42.0,
            trim_keep_pad_ms: 30,
            sentence_gap_ms: 280,
            paragraph_gap_ms: 650,
            crossfade_ms: 12.0,
            comfort_noise_dbfs: -68.0,
            target_lufs: -18.0,
        }
    }
}

/// 문장별 효과적인 무음 간격 계산 (편집실에서 개별 수정한 공백은 존중, 기본값 300ms 문장은 Seamless-Join 설정 적용)
pub fn resolve_seamless_pause_ms(
    chunk: &StudioChunkDto,
    next_chunk: Option<&StudioChunkDto>,
    opts: &SeamlessJoinOptions,
) -> u32 {
    let raw = chunk.pause_after_ms.max(0) as u32;
    let speaker_changed = next_chunk
        .map(|n| n.speaker_id != chunk.speaker_id)
        .unwrap_or(false);
    // 장면 전환·긴 문단 공백(>=600ms) 또는 화자 전환 시 paragraph_gap_ms 적용
    if raw >= 600 || speaker_changed {
        if raw >= 900 {
            raw
        } else {
            opts.paragraph_gap_ms
        }
    } else if raw == 0 {
        0
    } else if raw == 300 {
        // 기본 파서 공백(300ms)은 사용자가 지정한 sentence_gap_ms를 따름
        opts.sentence_gap_ms
    } else {
        // 사용자가 5단계 편집실에서 직접 바꾼 개별 공백은 그대로 존중
        raw
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterBuildResult {
    pub chapter_idx: i32,
    pub reused_cache: bool,
    pub audio_path: PathBuf,
    pub duration_ms: u64,
    pub cues: Vec<SubtitleCue>,
}

/// 챕터 집합 해시 산출 (변경 없는 챕터 0-WAV-Read 판단용)
pub fn compute_chapter_aggregate_hash(chunks: &[StudioChunkDto]) -> String {
    compute_chapter_aggregate_hash_with_opts(chunks, &SeamlessJoinOptions::default())
}

pub fn compute_chapter_aggregate_hash_with_opts(
    chunks: &[StudioChunkDto],
    opts: &SeamlessJoinOptions,
) -> String {
    let mut h = Sha256::new();
    h.update(
        format!(
            "sj:{}|{:.1}|{}|{}|{}|{:.1}|{:.1}|{:.1}\n",
            opts.trim_silence,
            opts.trim_threshold_db,
            opts.trim_keep_pad_ms,
            opts.sentence_gap_ms,
            opts.paragraph_gap_ms,
            opts.crossfade_ms,
            opts.comfort_noise_dbfs,
            opts.target_lufs
        )
        .as_bytes(),
    );
    for c in chunks {
        h.update(c.chunk_id.as_bytes());
        h.update(b"|");
        h.update(c.speaker_id.as_bytes());
        h.update(b"|");
        h.update(c.display_text.as_bytes());
        h.update(b"|");
        h.update(c.emotion.as_str().as_bytes());
        h.update(b"|");
        h.update(
            format!(
                "{:.3}|{}|{}|{:?}|{:?}|",
                c.speed_rate, c.pause_after_ms, c.is_monologue, c.sync_start_ms, c.sync_end_ms
            )
            .as_bytes(),
        );
        if let Some(p) = &c.wav_path {
            h.update(p.as_bytes());
        }
        h.update(b"\n");
    }
    hex::encode(h.finalize())
}

/// 0-WAV-Read 증분 챕터 빌드 (기본 Seamless-Join 적용)
pub fn build_or_reuse_chapter_cache(
    conn: &Connection,
    cache_dir: &Path,
    chapter_idx: i32,
    chapter_title: &str,
    chunks: &[StudioChunkDto],
    ffmpeg_bin: Option<&Path>,
) -> Result<ChapterBuildResult> {
    build_or_reuse_chapter_cache_with_opts(
        conn,
        cache_dir,
        chapter_idx,
        chapter_title,
        chunks,
        ffmpeg_bin,
        &SeamlessJoinOptions::default(),
    )
}

/// 0-WAV-Read 증분 챕터 빌드 (Seamless-Join 무음 트리밍·문장/문단 간격·페이드 제어 포함)
pub fn build_or_reuse_chapter_cache_with_opts(
    conn: &Connection,
    cache_dir: &Path,
    chapter_idx: i32,
    chapter_title: &str,
    chunks: &[StudioChunkDto],
    ffmpeg_bin: Option<&Path>,
    opts: &SeamlessJoinOptions,
) -> Result<ChapterBuildResult> {
    std::fs::create_dir_all(cache_dir)?;
    let agg_hash = compute_chapter_aggregate_hash_with_opts(chunks, opts);

    // 1. chapter_cache 조회 — 해시 일치 & 캐시 파일 존재 시 WAV 읽기 0회!
    let cached: Option<(String, String, i64, String)> = conn
        .query_row(
            "SELECT aggregate_hash, m4a_path, duration_ms, cues_json
             FROM chapter_cache WHERE chapter_idx = ?1",
            params![chapter_idx],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;

    if let Some((saved_hash, saved_path, saved_dur, saved_cues)) = cached {
        let p = PathBuf::from(&saved_path);
        if saved_hash == agg_hash && p.exists() {
            let cues: Vec<SubtitleCue> = serde_json::from_str(&saved_cues).unwrap_or_default();
            return Ok(ChapterBuildResult {
                chapter_idx,
                reused_cache: true,
                audio_path: p,
                duration_ms: saved_dur.max(0) as u64,
                cues,
            });
        }
    }

    // 2. 해시 불일치 → 자막 싱크 타임라인 모드 vs 일반 순차 조립 모드 분기
    let has_sync_timestamps = chunks.iter().any(|c| c.sync_start_ms.is_some());
    let mut assembled: Vec<f32> = Vec::new();
    let mut cues: Vec<SubtitleCue> = Vec::new();
    let fade_ms = opts.crossfade_ms.clamp(2.0, 60.0);

    if has_sync_timestamps {
        let synced_items: Vec<&StudioChunkDto> = chunks
            .iter()
            .filter(|c| c.wav_path.as_ref().map(|p| Path::new(p).exists()).unwrap_or(false))
            .collect();

        let mut max_end_ms = 0u64;
        for (idx, chunk) in synced_items.iter().enumerate() {
            let Some(ref wp) = chunk.wav_path else { continue };
            let (raw, sr) = read_wav_f32_mono(Path::new(wp))?;
            let resampled = resample_mono(&raw, sr, INTERNAL_SAMPLE_RATE)?;
            let mut pcm = if opts.trim_silence {
                trim_silence_f32(
                    &resampled,
                    INTERNAL_SAMPLE_RATE,
                    opts.trim_threshold_db.clamp(-60.0, -20.0),
                    opts.trim_keep_pad_ms.clamp(5, 150),
                )
            } else {
                resampled
            };

            let start_ms = chunk.sync_start_ms.unwrap_or(max_end_ms as i64).max(0) as u64;
            let raw_end = chunk
                .sync_end_ms
                .unwrap_or((start_ms + 1000) as i64)
                .max(start_ms as i64 + 150) as u64;
            let slot_ms = raw_end.saturating_sub(start_ms).max(150);

            let next_start_ms = synced_items
                .get(idx + 1)
                .and_then(|n| n.sync_start_ms)
                .map(|v| v.max(0) as u64);

            // 자연스러운 싱크 허용 창: 다음 자막 시작 50ms 전을 절대 침범하지 않으며,
            // 빈 여유가 있더라도 원본 슬롯 대비 최대 +25% / +350ms 이내로 피치 보존 배속 자동 맞춤
            let grace_end_ms =
                (raw_end + 350).min(start_ms + ((slot_ms as f64) * 1.25).round() as u64);
            let hard_end_ms = match next_start_ms {
                Some(ns) if ns > start_ms + 180 => ns - 50,
                _ => grace_end_ms,
            };
            let allowed_dur_ms = hard_end_ms.min(grace_end_ms).saturating_sub(start_ms).max(180);

            let actual_dur_ms =
                ((pcm.len() as f64 / INTERNAL_SAMPLE_RATE as f64) * 1000.0).round() as u64;
            if actual_dur_ms > allowed_dur_ms {
                let tempo = (actual_dur_ms as f64 / allowed_dur_ms as f64).clamp(1.0, 2.2);
                pcm = time_stretch_pcm_pitch_preserving(
                    &pcm,
                    INTERNAL_SAMPLE_RATE,
                    tempo,
                    ffmpeg_bin,
                )?;
            }

            apply_emotion_gain_and_limiter(&mut pcm, chunk.emotion);
            apply_cosine_fade(&mut pcm, INTERNAL_SAMPLE_RATE, fade_ms.min(12.0));

            let start_sample =
                ((start_ms as f64 / 1000.0) * INTERNAL_SAMPLE_RATE as f64).round() as usize;
            let needed = start_sample + pcm.len();
            if assembled.len() < needed {
                assembled.resize(needed, 0.0);
            }
            for (k, &s) in pcm.iter().enumerate() {
                assembled[start_sample + k] = (assembled[start_sample + k] + s).clamp(-0.98, 0.98);
            }

            let placed_end_ms = start_ms
                + ((pcm.len() as f64 / INTERNAL_SAMPLE_RATE as f64) * 1000.0).round() as u64;
            max_end_ms = max_end_ms.max(raw_end).max(placed_end_ms);

            cues.push(SubtitleCue {
                chunk_id: chunk.chunk_id.clone(),
                speaker_name: chunk.speaker_name.clone(),
                start_ms,
                end_ms: raw_end,
                text: chunk.display_text.clone(),
            });
        }

        // 마지막 자막 종료 시점 + 250ms 패딩까지 타임라인 길이 보존
        let min_total_samples =
            (((max_end_ms + 250) as f64 / 1000.0) * INTERNAL_SAMPLE_RATE as f64).round() as usize;
        if assembled.len() < min_total_samples {
            assembled.resize(min_total_samples, 0.0);
        }
    } else {
        let mut cursor_ms = 0u64;

        for (idx, chunk) in chunks.iter().enumerate() {
            let Some(ref wp) = chunk.wav_path else { continue };
            let path = Path::new(wp);
            if !path.exists() {
                continue;
            }
            let (raw, sr) = read_wav_f32_mono(path)?;
            let resampled = resample_mono(&raw, sr, INTERNAL_SAMPLE_RATE)?;
            let mut pcm = if opts.trim_silence {
                trim_silence_f32(
                    &resampled,
                    INTERNAL_SAMPLE_RATE,
                    opts.trim_threshold_db.clamp(-60.0, -20.0),
                    opts.trim_keep_pad_ms.clamp(5, 150),
                )
            } else {
                resampled
            };
            apply_emotion_gain_and_limiter(&mut pcm, chunk.emotion);
            if chunk.is_monologue {
                apply_monologue_filter(&mut pcm, INTERNAL_SAMPLE_RATE);
            }
            apply_cosine_fade(&mut pcm, INTERNAL_SAMPLE_RATE, fade_ms);

            let start_ms = cursor_ms;
            let dur_ms =
                ((pcm.len() as f64 / INTERNAL_SAMPLE_RATE as f64) * 1000.0).round() as u64;
            assembled.extend_from_slice(&pcm);
            cursor_ms += dur_ms;

            cues.push(SubtitleCue {
                chunk_id: chunk.chunk_id.clone(),
                speaker_name: chunk.speaker_name.clone(),
                start_ms,
                end_ms: cursor_ms,
                text: chunk.display_text.clone(),
            });

            let next_chunk = chunks.get(idx + 1);
            let pause_ms = resolve_seamless_pause_ms(chunk, next_chunk, opts);
            let pause_samples = (INTERNAL_SAMPLE_RATE as usize * pause_ms as usize) / 1000;
            if pause_samples > 0 {
                if opts.comfort_noise_dbfs <= -90.0 {
                    assembled.resize(assembled.len() + pause_samples, 0.0);
                } else {
                    let noise = generate_comfort_noise(
                        pause_samples,
                        opts.comfort_noise_dbfs.clamp(-85.0, -50.0),
                        (idx as u64 + 1) * 9973,
                    );
                    assembled.extend_from_slice(&noise);
                }
                cursor_ms += pause_ms as u64;
            }
        }
    }

    let eff_lufs = opts.target_lufs.clamp(-24.0, -12.0);
    normalize_loudness_fallback(&mut assembled, eff_lufs, -1.5);

    let wav_out = cache_dir.join(format!("chapter_{:04}_{}.wav", chapter_idx, &agg_hash[..8]));
    let real_dur_ms = write_wav_f32_mono(&wav_out, &assembled, INTERNAL_SAMPLE_RATE)? as u64;

    // FFmpeg가 있으면 2-Pass 선형 loudnorm(>=10초) + AAC m4a 캐시 생성, 없으면 마스터링 WAV 캐시 유지
    let final_cache_path = if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
        let m4a_out = cache_dir.join(format!("chapter_{:04}_{}.m4a", chapter_idx, &agg_hash[..8]));
        if encode_chapter_with_ffmpeg(ff, &wav_out, &m4a_out, real_dur_ms, eff_lufs).is_ok()
            && m4a_out.exists()
        {
            let _ = std::fs::remove_file(&wav_out);
            m4a_out
        } else {
            wav_out
        }
    } else {
        wav_out
    };

    let cues_json = serde_json::to_string(&cues)?;
    conn.execute(
        "INSERT INTO chapter_cache (chapter_idx, chapter_title, aggregate_hash, m4a_path, duration_ms, cues_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(chapter_idx) DO UPDATE SET
            chapter_title = excluded.chapter_title,
            aggregate_hash = excluded.aggregate_hash,
            m4a_path = excluded.m4a_path,
            duration_ms = excluded.duration_ms,
            cues_json = excluded.cues_json",
        params![
            chapter_idx,
            chapter_title,
            agg_hash,
            final_cache_path.to_string_lossy().to_string(),
            real_dur_ms as i64,
            cues_json
        ],
    )?;

    Ok(ChapterBuildResult {
        chapter_idx,
        reused_cache: false,
        audio_path: final_cache_path,
        duration_ms: real_dur_ms,
        cues,
    })
}

fn run_hidden_cmd(bin: &Path, args: &[&str]) -> Result<std::process::Output> {
    let mut cmd = std::process::Command::new(bin);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(cmd.output()?)
}

fn encode_chapter_with_ffmpeg(
    ffmpeg: &Path,
    wav_in: &Path,
    m4a_out: &Path,
    duration_ms: u64,
    target_lufs: f32,
) -> Result<()> {
    let in_s = wav_in.to_string_lossy().to_string();
    let out_s = m4a_out.to_string_lossy().to_string();
    let lufs_s = format!("{:.1}", target_lufs.clamp(-24.0, -12.0));
    // 10초 이상일 때 진정한 2-Pass 선형 loudnorm 적용, 10초 미만 단문은 이미 정규화된 WAV를 안전 인코딩
    if duration_ms >= 10_000 {
        let p1_filter = format!("loudnorm=I={}:TP=-1.5:LRA=11:print_format=json", lufs_s);
        let p1 = run_hidden_cmd(
            ffmpeg,
            &[
                "-hide_banner",
                "-y",
                "-i",
                &in_s,
                "-af",
                &p1_filter,
                "-f",
                "null",
                "-",
            ],
        )?;
        let stderr = String::from_utf8_lossy(&p1.stderr);
        if let (Some(start), Some(end)) = (stderr.rfind('{'), stderr.rfind('}')) {
            if end > start {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&stderr[start..=end]) {
                    let mi = v["input_i"].as_str().unwrap_or("-18.0");
                    let mtp = v["input_tp"].as_str().unwrap_or("-1.5");
                    let mlra = v["input_lra"].as_str().unwrap_or("7.0");
                    let mth = v["input_thresh"].as_str().unwrap_or("-28.0");
                    let off = v["target_offset"].as_str().unwrap_or("0.0");
                    if !mi.contains("inf") {
                        let af = format!(
                            "loudnorm=I={}:TP=-1.5:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
                            lufs_s, mi, mtp, mlra, mth, off
                        );
                        let p2 = run_hidden_cmd(
                            ffmpeg,
                            &[
                                "-hide_banner",
                                "-y",
                                "-i",
                                &in_s,
                                "-af",
                                &af,
                                "-c:a",
                                "aac",
                                "-b:a",
                                "128k",
                                &out_s,
                            ],
                        )?;
                        if p2.status.success() {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }

    let res = run_hidden_cmd(
        ffmpeg,
        &[
            "-hide_banner",
            "-y",
            "-i",
            &in_s,
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            &out_s,
        ],
    )?;
    if !res.status.success() {
        bail!("FFmpeg AAC 인코딩 실패");
    }
    Ok(())
}

/// SRT 자막 포맷터
pub fn render_srt(cues: &[SubtitleCue]) -> String {
    fn fmt_ts(ms: u64) -> String {
        let h = ms / 3_600_000;
        let m = (ms % 3_600_000) / 60_000;
        let s = (ms % 60_000) / 1000;
        let rem = ms % 1000;
        format!("{:02}:{:02}:{:02},{:03}", h, m, s, rem)
    }
    let mut out = String::new();
    for (i, c) in cues.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n[{}] {}\n\n",
            i + 1,
            fmt_ts(c.start_ms),
            fmt_ts(c.end_ms),
            c.speaker_name,
            c.text
        ));
    }
    out
}

/// 오프라인 자립형 HTML 카라오케 감상 패키지 생성
pub fn export_offline_html_package(
    title: &str,
    audio_file: &Path,
    cues: &[SubtitleCue],
    dest_zip: &Path,
) -> Result<()> {
    let file = std::fs::File::create(dest_zip)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();

    let audio_name = audio_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("audiobook.wav");
    zip.start_file(audio_name, opts)?;
    zip.write_all(&std::fs::read(audio_file)?)?;

    let cues_json = serde_json::to_string(cues)?;
    let html = format!(
        r#"<!doctype html><html lang="ko"><head><meta charset="utf-8"><title>{title}</title>
<style>body{{background:#121316;color:#F3F4F6;font-family:sans-serif;max-width:780px;margin:24px auto;padding:0 16px}}
.cue{{padding:10px 14px;border-radius:8px;margin:6px 0;background:#1A1C21;cursor:pointer}}
.cue.active{{background:#F59E0B;color:#121316;font-weight:700}}audio{{width:100%;margin:16px 0}}</style></head>
<body><h1>{title}</h1><audio id="p" controls src="{audio_name}"></audio><div id="list"></div>
<script>const cues={cues_json};const p=document.getElementById('p');const list=document.getElementById('list');
cues.forEach((c,i)=>{{const d=document.createElement('div');d.className='cue';d.id='c'+i;d.textContent='['+c.speaker_name+'] '+c.text;
d.onclick=()=>{{p.currentTime=c.start_ms/1000;p.play();}};list.appendChild(d);}});
p.ontimeupdate=()=>{{const ms=p.currentTime*1000;cues.forEach((c,i)=>{{const el=document.getElementById('c'+i);
const on=ms>=c.start_ms&&ms<=c.end_ms;el.classList.toggle('active',on);if(on)el.scrollIntoView({{block:'nearest'}});}});}};</script></body></html>"#
    );
    zip.start_file("index.html", opts)?;
    zip.write_all(html.as_bytes())?;
    zip.finish()?;
    Ok(())
}

/// 최종 4종 목적별 내보내기 오케스트레이터
pub fn export_project_audiobook(
    mode: ExportMode,
    title: &str,
    chapters: &[ChapterBuildResult],
    output_dir: &Path,
    ffmpeg_bin: Option<&Path>,
) -> Result<PathBuf> {
    std::fs::create_dir_all(output_dir)?;
    let safe_title: String = title
        .chars()
        .map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();

    // 전역 자막 오프셋 합성
    let mut all_cues = Vec::new();
    let mut offset_ms = 0u64;
    for ch in chapters {
        for cue in &ch.cues {
            all_cues.push(SubtitleCue {
                chunk_id: cue.chunk_id.clone(),
                speaker_name: cue.speaker_name.clone(),
                start_ms: cue.start_ms + offset_ms,
                end_ms: cue.end_ms + offset_ms,
                text: cue.text.clone(),
            });
        }
        offset_ms += ch.duration_ms;
    }

    // SRT는 항상 함께 저장
    let srt_path = output_dir.join(format!("{}.srt", safe_title));
    std::fs::write(&srt_path, render_srt(&all_cues))?;

    // 마스터 WAV 합본 (FFmpeg 없을 때 및 WAV+SRT/HTML용)
    let mut master_pcm = Vec::new();
    let all_m4a = chapters
        .iter()
        .all(|c| c.audio_path.extension().and_then(|s| s.to_str()) == Some("m4a"));

    if matches!(mode, ExportMode::M4bAudiobook) && all_m4a {
        if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
            let list_txt = output_dir.join(".vof_concat.txt");
            let mut list_body = String::new();
            for ch in chapters {
                let p = ch.audio_path.to_string_lossy().replace('\'', "'\\''");
                list_body.push_str(&format!("file '{}'\n", p));
            }
            std::fs::write(&list_txt, list_body)?;
            let out_m4b = output_dir.join(format!("{}.m4b", safe_title));
            let res = run_hidden_cmd(
                ff,
                &[
                    "-hide_banner",
                    "-y",
                    "-f",
                    "concat",
                    "-safe",
                    "0",
                    "-i",
                    &list_txt.to_string_lossy(),
                    "-c",
                    "copy",
                    &out_m4b.to_string_lossy(),
                ],
            )?;
            let _ = std::fs::remove_file(&list_txt);
            if res.status.success() && out_m4b.exists() {
                return Ok(out_m4b);
            }
        }
    }

    // Fallback 또는 WAV/MP3/HTML 조립 (.m4a 챕터도 FFmpeg concat으로 WAV 마스터로 변환)
    let wav_master = output_dir.join(format!("{}.wav", safe_title));
    if all_m4a {
        if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
            let list_txt = output_dir.join(".vof_concat_wav.txt");
            let mut list_body = String::new();
            for ch in chapters {
                let p = ch.audio_path.to_string_lossy().replace('\'', "'\\''");
                list_body.push_str(&format!("file '{}'\n", p));
            }
            std::fs::write(&list_txt, list_body)?;
            let sr_s = INTERNAL_SAMPLE_RATE.to_string();
            let res = run_hidden_cmd(
                ff,
                &[
                    "-hide_banner",
                    "-y",
                    "-f",
                    "concat",
                    "-safe",
                    "0",
                    "-i",
                    &list_txt.to_string_lossy(),
                    "-ar",
                    &sr_s,
                    "-ac",
                    "1",
                    &wav_master.to_string_lossy(),
                ],
            )?;
            let _ = std::fs::remove_file(&list_txt);
            if !res.status.success() {
                bail!("FFmpeg 챕터 오디오 합본 생성 실패");
            }
        }
    } else {
        for ch in chapters {
            if ch.audio_path.extension().and_then(|s| s.to_str()) == Some("wav") {
                let (s, sr) = read_wav_f32_mono(&ch.audio_path)?;
                let r = resample_mono(&s, sr, INTERNAL_SAMPLE_RATE)?;
                master_pcm.extend_from_slice(&r);
            } else if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
                let tmp_w = output_dir.join(format!(".vof_ch_{}.wav", ch.chapter_idx));
                let sr_s = INTERNAL_SAMPLE_RATE.to_string();
                let res = run_hidden_cmd(
                    ff,
                    &[
                        "-hide_banner",
                        "-y",
                        "-i",
                        &ch.audio_path.to_string_lossy(),
                        "-ar",
                        &sr_s,
                        "-ac",
                        "1",
                        &tmp_w.to_string_lossy(),
                    ],
                )?;
                if res.status.success() && tmp_w.exists() {
                    if let Ok((s, sr)) = read_wav_f32_mono(&tmp_w) {
                        if let Ok(r) = resample_mono(&s, sr, INTERNAL_SAMPLE_RATE) {
                            master_pcm.extend_from_slice(&r);
                        }
                    }
                    let _ = std::fs::remove_file(&tmp_w);
                }
            }
        }
        if !master_pcm.is_empty() {
            write_wav_f32_mono(&wav_master, &master_pcm, INTERNAL_SAMPLE_RATE)?;
        }
    }

    match mode {
        ExportMode::WavPlusSrt => Ok(wav_master),
        ExportMode::OfflineHtmlPackage => {
            let zip_path = output_dir.join(format!("{}_player.zip", safe_title));
            export_offline_html_package(title, &wav_master, &all_cues, &zip_path)?;
            Ok(zip_path)
        }
        ExportMode::Mp3Universal => {
            if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
                let mp3_out = output_dir.join(format!("{}.mp3", safe_title));
                let res = run_hidden_cmd(
                    ff,
                    &[
                        "-hide_banner",
                        "-y",
                        "-i",
                        &wav_master.to_string_lossy(),
                        "-c:a",
                        "libmp3lame",
                        "-b:a",
                        "128k",
                        &mp3_out.to_string_lossy(),
                    ],
                )?;
                if res.status.success() && mp3_out.exists() {
                    let _ = std::fs::remove_file(&wav_master);
                    return Ok(mp3_out);
                }
            }
            Ok(wav_master)
        }
        ExportMode::M4bAudiobook => {
            if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
                let m4b_out = output_dir.join(format!("{}.m4b", safe_title));
                let res = run_hidden_cmd(
                    ff,
                    &[
                        "-hide_banner",
                        "-y",
                        "-i",
                        &wav_master.to_string_lossy(),
                        "-c:a",
                        "aac",
                        "-b:a",
                        "128k",
                        &m4b_out.to_string_lossy(),
                    ],
                )?;
                if res.status.success() && m4b_out.exists() {
                    let _ = std::fs::remove_file(&wav_master);
                    return Ok(m4b_out);
                }
            }
            Ok(wav_master)
        }
    }
}

/// 기타 기능: 완성된 오디오북/자막 나레이션을 영상 파일(MP4/MKV/MOV/WEBM)에 무손실 영상 복사로 합치기
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoMuxOptions {
    pub video_path: String,
    pub output_path: Option<String>,
    pub keep_original_audio: bool,
    pub original_audio_volume: f32, // 0.0..1.0 (기본 0.18 = 원본 소리 18% 배경음)
    pub narration_volume: f32,      // 0.2..2.0 (기본 1.0)
    pub embed_subtitles_srt: bool,
    pub trim_to_shortest: bool,
}

impl Default for VideoMuxOptions {
    fn default() -> Self {
        Self {
            video_path: String::new(),
            output_path: None,
            keep_original_audio: false,
            original_audio_volume: 0.18,
            narration_volume: 1.0,
            embed_subtitles_srt: true,
            trim_to_shortest: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoMuxResult {
    pub output_path: String,
    pub size_bytes: u64,
    pub elapsed_ms: u64,
    pub mixed_original_audio: bool,
    pub embedded_subtitles: bool,
}

fn probe_video_has_audio_track(ffmpeg: &Path, video_path: &Path) -> bool {
    let v_s = video_path.to_string_lossy().to_string();
    if let Ok(out) = run_hidden_cmd(ffmpeg, &["-hide_banner", "-i", &v_s]) {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return stderr.contains("Audio:");
    }
    false
}

/// 테스트 가능한 FFmpeg 영상-나레이션 합치기 인자 생성기 (영상 스트림은 -c:v copy 무손실 초고속 복사)
pub fn build_video_mux_ffmpeg_args(
    video_path: &Path,
    narration_audio_path: &Path,
    srt_path: Option<&Path>,
    output_path: &Path,
    opts: &VideoMuxOptions,
    video_has_audio: bool,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-i".into(),
        video_path.to_string_lossy().to_string(),
        "-i".into(),
        narration_audio_path.to_string_lossy().to_string(),
    ];

    let include_srt = opts.embed_subtitles_srt
        && srt_path.map(|p| p.exists()).unwrap_or(false);
    if include_srt {
        if let Some(sp) = srt_path {
            args.push("-i".into());
            args.push(sp.to_string_lossy().to_string());
        }
    }

    let mix_orig = opts.keep_original_audio && video_has_audio;
    let orig_vol = opts.original_audio_volume.clamp(0.0, 1.0);
    let narr_vol = opts.narration_volume.clamp(0.2, 2.0);

    if mix_orig {
        let dur_mode = if opts.trim_to_shortest { "shortest" } else { "longest" };
        let fc = format!(
            "[0:a:0]volume={:.3}[bg];[1:a:0]volume={:.3}[vo];[bg][vo]amix=inputs=2:duration={}:dropout_transition=2:normalize=0[aout]",
            orig_vol, narr_vol, dur_mode
        );
        args.push("-filter_complex".into());
        args.push(fc);
        args.push("-map".into());
        args.push("0:v:0".into());
        args.push("-map".into());
        args.push("[aout]".into());
    } else {
        args.push("-map".into());
        args.push("0:v:0".into());
        args.push("-map".into());
        args.push("1:a:0".into());
        if (narr_vol - 1.0).abs() > 0.01 {
            args.push("-af".into());
            args.push(format!("volume={:.3}", narr_vol));
        }
    }

    if include_srt {
        args.push("-map".into());
        args.push("2:0".into());
    }

    let out_ext = output_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp4")
        .to_lowercase();

    // 영상 재인코딩 없이 무손실 초고속 복사
    args.push("-c:v".into());
    args.push("copy".into());

    // 오디오 AAC 192k (MP4/MKV/MOV 범용 호환)
    args.push("-c:a".into());
    args.push("aac".into());
    args.push("-b:a".into());
    args.push("192k".into());

    if include_srt {
        args.push("-c:s".into());
        args.push(if out_ext == "mkv" { "srt".into() } else { "mov_text".into() });
        args.push("-metadata:s:s:0".into());
        args.push("language=kor".into());
    }

    if opts.trim_to_shortest {
        args.push("-shortest".into());
    }
    if out_ext == "mp4" || out_ext == "mov" {
        args.push("-movflags".into());
        args.push("+faststart".into());
    }

    args.push(output_path.to_string_lossy().to_string());
    args
}

/// FFmpeg로 완성된 나레이션 오디오를 사용자 영상 파일에 합쳐 새 MP4/MKV 파일로 저장합니다.
pub fn mux_narration_into_video(
    ffmpeg_bin: &Path,
    video_path: &Path,
    narration_audio_path: &Path,
    srt_path: Option<&Path>,
    output_path: &Path,
    opts: &VideoMuxOptions,
) -> Result<VideoMuxResult> {
    if !ffmpeg_bin.exists() {
        bail!("FFmpeg 실행 파일을 찾을 수 없습니다.");
    }
    if !video_path.exists() {
        bail!("원본 영상 파일을 찾을 수 없습니다: {}", video_path.display());
    }
    if !narration_audio_path.exists() {
        bail!(
            "합칠 나레이션 오디오 파일이 없습니다: {}",
            narration_audio_path.display()
        );
    }
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let t0 = std::time::Instant::now();
    let video_has_audio = probe_video_has_audio_track(ffmpeg_bin, video_path);
    let args = build_video_mux_ffmpeg_args(
        video_path,
        narration_audio_path,
        srt_path,
        output_path,
        opts,
        video_has_audio,
    );
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = run_hidden_cmd(ffmpeg_bin, &arg_refs)?;
    if !out.status.success() || !output_path.exists() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        bail!("영상에 나레이션 합치기 실패: {}", tail);
    }
    let size_bytes = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
    Ok(VideoMuxResult {
        output_path: output_path.to_string_lossy().to_string(),
        size_bytes,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        mixed_original_audio: opts.keep_original_audio && video_has_audio,
        embedded_subtitles: opts.embed_subtitles_srt
            && srt_path.map(|p| p.exists()).unwrap_or(false),
    })
}

/// 스냅샷 참조 WAV까지 보호하는 고아 WAV / M4A 가비지 컬렉터 (v2.1 수정)
pub fn gc_orphan_audio_files(project_dir: &Path, conn: &Connection) -> Result<u64> {
    let mut keep: HashSet<PathBuf> = HashSet::new();

    {
        let mut stmt = conn.prepare("SELECT wav_path, prev_wav_path FROM chunks")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
        for row in rows.flatten() {
            if let Some(p) = row.0 {
                keep.insert(PathBuf::from(p));
            }
            if let Some(p) = row.1 {
                keep.insert(PathBuf::from(p));
            }
        }
    }
    {
        let mut stmt = conn.prepare("SELECT referenced_wavs_json FROM edit_snapshots")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for json_s in rows.flatten() {
            if let Ok(paths) = serde_json::from_str::<Vec<String>>(&json_s) {
                for p in paths {
                    keep.insert(PathBuf::from(p));
                }
            }
        }
    }
    {
        if let Ok(mut stmt) = conn.prepare("SELECT wav_path FROM chunk_takes") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for p in rows.flatten() {
                    if !p.trim().is_empty() {
                        keep.insert(PathBuf::from(p));
                    }
                }
            }
        }
    }
    {
        let mut stmt = conn.prepare("SELECT m4a_path FROM chapter_cache")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for p in rows.flatten() {
            keep.insert(PathBuf::from(p));
        }
    }

    let mut freed = 0u64;
    for sub in ["chunks", "chapter_cache"] {
        let dir = project_dir.join(sub);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() && !keep.contains(&p) {
                    if let Ok(meta) = entry.metadata() {
                        if std::fs::remove_file(&p).is_ok() {
                            freed += meta.len();
                        }
                    }
                }
            }
        }
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::db::{seed_demo_fairy_tale, DbHandle};
    use ab_core::types::ChunkStatus;

    #[test]
    fn resamples_44100_to_24000_and_16000_accurately() {
        let dur_sec = 0.5f64;
        let n_in = (44_100.0 * dur_sec) as usize;
        let pcm: Vec<f32> = (0..n_in)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin() * 0.3)
            .collect();
        let r24 = resample_mono(&pcm, 44_100, 24_000).unwrap();
        let r16 = resample_mono(&r24, 24_000, 16_000).unwrap();
        assert!((r24.len() as isize - 12_000).abs() <= 120);
        assert!((r16.len() as isize - 8_000).abs() <= 80);
    }

    #[test]
    fn chapter_cache_reuses_unchanged_chapter_with_zero_wav_reads() {
        let tmp = std::env::temp_dir().join(format!("vof_audio_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("chunks")).unwrap();

        let pdb = DbHandle::open_project(&tmp.join("project.sqlite")).unwrap();
        let mut conn = pdb.conn.blocking_lock();
        seed_demo_fairy_tale(&mut conn).unwrap();

        let wav = tmp.join("chunks/ch1_seq0001_aaaaaaaa_1.wav");
        let tone: Vec<f32> = (0..12_000).map(|i| (i as f32 * 0.05).sin() * 0.2).collect();
        write_wav_f32_mono(&wav, &tone, INTERNAL_SAMPLE_RATE).unwrap();

        let chunk = StudioChunkDto {
            chunk_id: "ch1_seq0001".into(),
            chapter_idx: 1,
            seq_idx: 1,
            lang: "ko".into(),
            speaker_id: "narrator".into(),
            speaker_name: "해설자".into(),
            speaker_color: "#94A3B8".into(),
            speaker_confidence: 1.0,
            emotion: EmotionTag::Neutral,
            is_monologue: false,
            speed_rate: 1.0,
            pause_after_ms: 200,
            display_text: "테스트 문장".into(),
            tts_input_text: "테스트 문장".into(),
            verify_ref_text: "테스트 문장".into(),
            status: ChunkStatus::Passed,
            last_cer: Some(0.0),
            last_speaker_sim: None,
            last_reason: None,
            wav_path: Some(wav.to_string_lossy().to_string()),
            prev_wav_path: None,
            actual_duration_ms: Some(500),
            sync_start_ms: None,
            sync_end_ms: None,
            take_count: 1,
        };

        let first = build_or_reuse_chapter_cache(
            &conn,
            &tmp.join("chapter_cache"),
            1,
            "1장",
            std::slice::from_ref(&chunk),
            None,
        )
        .unwrap();
        assert!(!first.reused_cache);

        // Delete original chunk WAV to PROVE second call performs 0 WAV disk reads!
        std::fs::remove_file(&wav).unwrap();
        let second = build_or_reuse_chapter_cache(
            &conn,
            &tmp.join("chapter_cache"),
            1,
            "1장",
            std::slice::from_ref(&chunk),
            None,
        )
        .unwrap();
        assert!(second.reused_cache);
        assert_eq!(first.duration_ms, second.duration_ms);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn synced_subtitle_timeline_places_audio_at_exact_timestamps_and_fits_overflow() {
        let tmp = std::env::temp_dir().join(format!("vof_sync_audio_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("chunks")).unwrap();

        let pdb = DbHandle::open_project(&tmp.join("project.sqlite")).unwrap();
        let mut conn = pdb.conn.blocking_lock();
        seed_demo_fairy_tale(&mut conn).unwrap();

        // Cue 1: 1000ms..2000ms 슬롯인데 WAV는 1800ms(오버플로우) → 자동 피치 보존 압축되어 Cue 2를 침범하지 않아야 함
        let wav1 = tmp.join("chunks/sub_1.wav");
        let tone1: Vec<f32> = (0..(INTERNAL_SAMPLE_RATE as usize * 18 / 10))
            .map(|i| (i as f32 * 0.08).sin() * 0.25)
            .collect();
        write_wav_f32_mono(&wav1, &tone1, INTERNAL_SAMPLE_RATE).unwrap();

        // Cue 2: 2600ms..3600ms 슬롯, WAV 500ms → 정확히 2600ms 지점에 배치
        let wav2 = tmp.join("chunks/sub_2.wav");
        let tone2: Vec<f32> = (0..(INTERNAL_SAMPLE_RATE as usize / 2))
            .map(|i| (i as f32 * 0.12).sin() * 0.25)
            .collect();
        write_wav_f32_mono(&wav2, &tone2, INTERNAL_SAMPLE_RATE).unwrap();

        let c1 = StudioChunkDto {
            chunk_id: "ch1_seq0001".into(),
            chapter_idx: 1,
            seq_idx: 1,
            lang: "ko".into(),
            speaker_id: "narrator".into(),
            speaker_name: "해설자".into(),
            speaker_color: "#94A3B8".into(),
            speaker_confidence: 1.0,
            emotion: EmotionTag::Neutral,
            is_monologue: false,
            speed_rate: 1.0,
            pause_after_ms: 0,
            display_text: "첫 번째 자막".into(),
            tts_input_text: "첫 번째 자막".into(),
            verify_ref_text: "첫 번째 자막".into(),
            status: ChunkStatus::Passed,
            last_cer: Some(0.0),
            last_speaker_sim: None,
            last_reason: None,
            wav_path: Some(wav1.to_string_lossy().to_string()),
            prev_wav_path: None,
            actual_duration_ms: Some(1800),
            sync_start_ms: Some(1000),
            sync_end_ms: Some(2000),
            take_count: 1,
        };
        let c2 = StudioChunkDto {
            chunk_id: "ch1_seq0002".into(),
            seq_idx: 2,
            display_text: "두 번째 자막".into(),
            tts_input_text: "두 번째 자막".into(),
            verify_ref_text: "두 번째 자막".into(),
            wav_path: Some(wav2.to_string_lossy().to_string()),
            actual_duration_ms: Some(500),
            sync_start_ms: Some(2600),
            sync_end_ms: Some(3600),
            ..c1.clone()
        };

        let built = build_or_reuse_chapter_cache(
            &conn,
            &tmp.join("chapter_cache"),
            1,
            "자막",
            &[c1, c2],
            None,
        )
        .unwrap();
        assert_eq!(built.cues.len(), 2);
        assert_eq!(built.cues[0].start_ms, 1000);
        assert_eq!(built.cues[0].end_ms, 2000);
        assert_eq!(built.cues[1].start_ms, 2600);
        assert_eq!(built.cues[1].end_ms, 3600);
        assert!(built.duration_ms >= 3800);

        let (pcm, sr) = read_wav_f32_mono(&built.audio_path).unwrap();
        assert_eq!(sr, INTERNAL_SAMPLE_RATE);
        // 0..950ms 구간은 무음이어야 함 (Cue 1이 정확히 1000ms부터 시작)
        let pre_peak = pcm[..(sr as usize * 95 / 100)]
            .iter()
            .map(|s| s.abs())
            .fold(0.0f32, f32::max);
        assert!(pre_peak < 1e-4, "1초 전 구간에 소리가 새어 나옴: {}", pre_peak);

        // 1100..1500ms 구간에는 Cue 1 소리가 존재
        let c1_peak = pcm[(sr as usize * 11 / 10)..(sr as usize * 15 / 10)]
            .iter()
            .map(|s| s.abs())
            .fold(0.0f32, f32::max);
        assert!(c1_peak > 0.05, "Cue 1 구간 소리 누락");

        // 2350..2550ms 구간은 Cue 1 압축 완료 후 Cue 2 시작 전 무음 간격 유지
        let gap_peak = pcm[(sr as usize * 235 / 100)..(sr as usize * 255 / 100)]
            .iter()
            .map(|s| s.abs())
            .fold(0.0f32, f32::max);
        assert!(gap_peak < 1e-3, "Cue 1이 Cue 2 직전 간격을 침범함: {}", gap_peak);

        // 2700..3000ms 구간에는 Cue 2 소리가 존재
        let c2_peak = pcm[(sr as usize * 27 / 10)..(sr as usize * 30 / 10)]
            .iter()
            .map(|s| s.abs())
            .fold(0.0f32, f32::max);
        assert!(c2_peak > 0.05, "Cue 2 구간 소리 누락");

        assert_eq!(build_ffmpeg_atempo_chain(2.5), "atempo=2.0,atempo=1.2500");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn seamless_join_trims_dead_silence_and_uses_paragraph_gap_on_speaker_change() {
        let mut padded = vec![0.0f32; INTERNAL_SAMPLE_RATE as usize / 2]; // 500ms 앞 무음
        padded.extend((0..4800).map(|i| (i as f32 * 0.1).sin() * 0.3)); // 200ms 발화
        padded.extend(vec![0.0f32; INTERNAL_SAMPLE_RATE as usize / 2]); // 500ms 뒤 무음
        let trimmed = trim_silence_f32(&padded, INTERNAL_SAMPLE_RATE, -42.0, 30);
        // 200ms 발화 + 앞뒤 30ms 패딩 ≈ 260ms (원본 1200ms 대비 대폭 단축)
        assert!(trimmed.len() < 7_200, "무음 트리밍 실패: len={}", trimmed.len());
        assert!(trimmed.len() >= 4_800, "발화가 과도하게 잘림: len={}", trimmed.len());

        let base_chunk = StudioChunkDto {
            chunk_id: "ch1_seq0001".into(),
            chapter_idx: 1,
            seq_idx: 1,
            lang: "ko".into(),
            speaker_id: "narrator".into(),
            speaker_name: "해설자".into(),
            speaker_color: "#94A3B8".into(),
            speaker_confidence: 1.0,
            emotion: EmotionTag::Neutral,
            is_monologue: false,
            speed_rate: 1.0,
            pause_after_ms: 300,
            display_text: "첫 문장".into(),
            tts_input_text: "첫 문장".into(),
            verify_ref_text: "첫 문장".into(),
            status: ChunkStatus::Passed,
            last_cer: Some(0.0),
            last_speaker_sim: None,
            last_reason: None,
            wav_path: None,
            prev_wav_path: None,
            actual_duration_ms: None,
            sync_start_ms: None,
            sync_end_ms: None,
            take_count: 1,
        };
        let same_spk = StudioChunkDto {
            chunk_id: "ch1_seq0002".into(),
            seq_idx: 2,
            ..base_chunk.clone()
        };
        let other_spk = StudioChunkDto {
            chunk_id: "ch1_seq0003".into(),
            seq_idx: 3,
            speaker_id: "hero".into(),
            speaker_name: "주인공".into(),
            ..base_chunk.clone()
        };
        let opts = SeamlessJoinOptions {
            sentence_gap_ms: 220,
            paragraph_gap_ms: 700,
            ..SeamlessJoinOptions::default()
        };
        assert_eq!(resolve_seamless_pause_ms(&base_chunk, Some(&same_spk), &opts), 220);
        assert_eq!(resolve_seamless_pause_ms(&base_chunk, Some(&other_spk), &opts), 700);
        // 설정이 바뀌면 챕터 캐시 해시도 달라져 자동 재마스터링돼야 함
        assert_ne!(
            compute_chapter_aggregate_hash_with_opts(std::slice::from_ref(&base_chunk), &opts),
            compute_chapter_aggregate_hash_with_opts(
                std::slice::from_ref(&base_chunk),
                &SeamlessJoinOptions::default()
            )
        );
    }

    #[test]
    fn video_mux_args_support_replace_mix_and_srt_embed() {
        let tmp_srt = std::env::temp_dir().join(format!("vof_mux_test_{}.srt", std::process::id()));
        std::fs::write(&tmp_srt, "1\n00:00:00,000 --> 00:00:02,000\n테스트\n").unwrap();

        let opts_mix = VideoMuxOptions {
            video_path: "in.mp4".into(),
            output_path: None,
            keep_original_audio: true,
            original_audio_volume: 0.2,
            narration_volume: 1.1,
            embed_subtitles_srt: true,
            trim_to_shortest: true,
        };
        let args = build_video_mux_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("narr.wav"),
            Some(&tmp_srt),
            Path::new("out.mp4"),
            &opts_mix,
            true,
        );
        assert!(args.iter().any(|a| a == "copy"));
        assert!(args.iter().any(|a| a.contains("amix=inputs=2")));
        assert!(args.iter().any(|a| a == "mov_text"));
        assert!(args.iter().any(|a| a == "-shortest"));

        let opts_replace = VideoMuxOptions {
            keep_original_audio: false,
            embed_subtitles_srt: false,
            ..VideoMuxOptions::default()
        };
        let args2 = build_video_mux_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("narr.wav"),
            Some(&tmp_srt),
            Path::new("out.mp4"),
            &opts_replace,
            true,
        );
        assert!(!args2.iter().any(|a| a.contains("amix")));
        assert!(!args2.iter().any(|a| a == "mov_text"));

        let _ = std::fs::remove_file(&tmp_srt);
    }
}
