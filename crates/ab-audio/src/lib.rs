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

/// 단문(<10초) 가드 포함 선형 RMS/피크 안전 정규화 (-18 LUFS 근사, -1.5 dBTP 클램프)
pub fn normalize_loudness_fallback(samples: &mut [f32], target_lufs: f32, peak_dbtp: f32) {
    if samples.is_empty() {
        return;
    }
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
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
    let mut h = Sha256::new();
    for c in chunks {
        h.update(c.chunk_id.as_bytes());
        h.update(b"|");
        h.update(c.display_text.as_bytes());
        h.update(b"|");
        h.update(c.emotion.as_str().as_bytes());
        h.update(b"|");
        h.update(format!("{:.3}|{}|{}|", c.speed_rate, c.pause_after_ms, c.is_monologue).as_bytes());
        if let Some(p) = &c.wav_path {
            h.update(p.as_bytes());
        }
        h.update(b"\n");
    }
    hex::encode(h.finalize())
}

/// 0-WAV-Read 증분 챕터 빌드: 해시와 캐시 파일 일치 시 WAV 디스크 읽기 0회로 즉시 반환
pub fn build_or_reuse_chapter_cache(
    conn: &Connection,
    cache_dir: &Path,
    chapter_idx: i32,
    chapter_title: &str,
    chunks: &[StudioChunkDto],
    ffmpeg_bin: Option<&Path>,
) -> Result<ChapterBuildResult> {
    std::fs::create_dir_all(cache_dir)?;
    let agg_hash = compute_chapter_aggregate_hash(chunks);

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

    // 2. 해시 불일치 → 해당 챕터 청크만 24kHz 조립
    let mut assembled: Vec<f32> = Vec::new();
    let mut cues: Vec<SubtitleCue> = Vec::new();
    let mut cursor_ms = 0u64;

    for (idx, chunk) in chunks.iter().enumerate() {
        let Some(ref wp) = chunk.wav_path else { continue };
        let path = Path::new(wp);
        if !path.exists() {
            continue;
        }
        let (raw, sr) = read_wav_f32_mono(path)?;
        let mut pcm = resample_mono(&raw, sr, INTERNAL_SAMPLE_RATE)?;
        apply_emotion_gain_and_limiter(&mut pcm, chunk.emotion);
        if chunk.is_monologue {
            apply_monologue_filter(&mut pcm, INTERNAL_SAMPLE_RATE);
        }
        apply_cosine_fade(&mut pcm, INTERNAL_SAMPLE_RATE, 10.0);

        let start_ms = cursor_ms;
        let dur_ms = ((pcm.len() as f64 / INTERNAL_SAMPLE_RATE as f64) * 1000.0).round() as u64;
        assembled.extend_from_slice(&pcm);
        cursor_ms += dur_ms;

        cues.push(SubtitleCue {
            chunk_id: chunk.chunk_id.clone(),
            speaker_name: chunk.speaker_name.clone(),
            start_ms,
            end_ms: cursor_ms,
            text: chunk.display_text.clone(),
        });

        let pause_samples = (INTERNAL_SAMPLE_RATE as usize * chunk.pause_after_ms.max(0) as usize) / 1000;
        if pause_samples > 0 {
            let noise = generate_comfort_noise(pause_samples, -68.0, (idx as u64 + 1) * 9973);
            assembled.extend_from_slice(&noise);
            cursor_ms += chunk.pause_after_ms.max(0) as u64;
        }
    }

    normalize_loudness_fallback(&mut assembled, -18.0, -1.5);

    let wav_out = cache_dir.join(format!("chapter_{:04}_{}.wav", chapter_idx, &agg_hash[..8]));
    let real_dur_ms = write_wav_f32_mono(&wav_out, &assembled, INTERNAL_SAMPLE_RATE)? as u64;

    // FFmpeg가 있으면 2-Pass 선형 loudnorm(>=10초) + AAC m4a 캐시 생성, 없으면 마스터링 WAV 캐시 유지
    let final_cache_path = if let Some(ff) = ffmpeg_bin.filter(|p| p.exists()) {
        let m4a_out = cache_dir.join(format!("chapter_{:04}_{}.m4a", chapter_idx, &agg_hash[..8]));
        if encode_chapter_with_ffmpeg(ff, &wav_out, &m4a_out, real_dur_ms).is_ok() && m4a_out.exists() {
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
) -> Result<()> {
    let in_s = wav_in.to_string_lossy().to_string();
    let out_s = m4a_out.to_string_lossy().to_string();
    // 10초 이상일 때 진정한 2-Pass 선형 loudnorm 적용, 10초 미만 단문은 이미 정규화된 WAV를 안전 인코딩
    if duration_ms >= 10_000 {
        let p1 = run_hidden_cmd(
            ffmpeg,
            &[
                "-hide_banner",
                "-y",
                "-i",
                &in_s,
                "-af",
                "loudnorm=I=-18:TP=-1.5:LRA=11:print_format=json",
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
                            "loudnorm=I=-18:TP=-1.5:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
                            mi, mtp, mlra, mth, off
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

    // Fallback 또는 WAV/MP3/HTML 조립
    for ch in chapters {
        if ch.audio_path.extension().and_then(|s| s.to_str()) == Some("wav") {
            let (s, sr) = read_wav_f32_mono(&ch.audio_path)?;
            let r = resample_mono(&s, sr, INTERNAL_SAMPLE_RATE)?;
            master_pcm.extend_from_slice(&r);
        }
    }
    let wav_master = output_dir.join(format!("{}.wav", safe_title));
    if !master_pcm.is_empty() {
        write_wav_f32_mono(&wav_master, &master_pcm, INTERNAL_SAMPLE_RATE)?;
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
}
