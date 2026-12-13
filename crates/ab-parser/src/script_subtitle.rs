use crate::markdown_pipeline::detect_dominant_language;
use crate::{apply_pronunciation_dict, AnalyzedLine, ImportOptions, ParsedBook, ParsedChapter};
use ab_core::db::content_hash_str;
use ab_core::types::{BookMode, ChunkStatus, EmotionTag};
use ab_math::{convert_text_math_to_korean, normalize_math_for_verification};
use anyhow::{bail, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSubtitleCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

static RE_SRT_VTT_TIMELINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^\s*(?:(\d{1,2}):)?(\d{1,2}):(\d{2})[,.](\d{1,3})\s*-->\s*(?:(\d{1,2}):)?(\d{1,2}):(\d{2})[,.](\d{1,3})(?:\s.*)?$",
    )
    .unwrap()
});
static RE_ASS_TIME: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\s*(\d{1,2}):(\d{2}):(\d{2})[.,](\d{1,3})\s*$").unwrap());
static RE_ASS_OVERRIDE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{[^}]*\}").unwrap());
static RE_HTML_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
static RE_SCRIPT_COLON: Lazy<Regex> = Lazy::new(|| {
    // 화자명: 대사  또는  화자명 (감정/지시): 대사
    Regex::new(
        r#"^([^\s:：\[\]()（）「」『』“”"'0-9][^:：\[\]()（）「」『』“”"']{0,18}?)(?:\s*[(\[（]([^)\]）]{1,24})[)\]）])?\s*[:：]\s*(.+)$"#,
    )
    .unwrap()
});
static RE_SCRIPT_BRACKET_SPEAKER: Lazy<Regex> = Lazy::new(|| {
    // [화자명] 대사  (단독 [상태창]은 대사가 없으므로 매칭 안 됨)
    Regex::new(r"^\[([^\[\]:：0-9][^\[\]]{0,15})\]\s+(.+)$").unwrap()
});
static RE_SCENE_HEADING: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(?:#{1,3}\s+.+|(?:INT\.|EXT\.|INT/EXT\.|I/E\.|S#\s*\d+|SCENE\s+\d+|씬\s*\d+|제\s*\d+\s*[막장씬]).*)$",
    )
    .unwrap()
});
static RE_URL_PREFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^https?://").unwrap());

pub fn format_ms_srt_timecode(ms: i64) -> String {
    let clamped = ms.max(0) as u64;
    let h = clamped / 3_600_000;
    let m = (clamped % 3_600_000) / 60_000;
    let s = (clamped % 60_000) / 1000;
    let rem = clamped % 1000;
    format!("{:02}:{:02}:{:02},{:03}", h, m, s, rem)
}

fn parse_ms_fraction(frac: &str) -> i64 {
    match frac.len() {
        1 => frac.parse::<i64>().unwrap_or(0) * 100,
        2 => frac.parse::<i64>().unwrap_or(0) * 10,
        _ => frac[..3].parse::<i64>().unwrap_or(0),
    }
}

fn parse_ass_timestamp_ms(ts: &str) -> Option<i64> {
    let caps = RE_ASS_TIME.captures(ts)?;
    let h: i64 = caps.get(1)?.as_str().parse().ok()?;
    let m: i64 = caps.get(2)?.as_str().parse().ok()?;
    let s: i64 = caps.get(3)?.as_str().parse().ok()?;
    let frac = parse_ms_fraction(caps.get(4)?.as_str());
    Some(h * 3_600_000 + m * 60_000 + s * 1000 + frac)
}

fn clean_subtitle_narration_text(raw: &str) -> String {
    // ASS 오버라이드 태그 {\an8}, HTML/VTT 태그 <i>, <v Speaker> 제거
    let no_ass = RE_ASS_OVERRIDE.replace_all(raw, "");
    let no_html = RE_HTML_TAG.replace_all(&no_ass, "");
    let decoded = no_html
        .replace(r"\N", " ")
        .replace(r"\n", " ")
        .replace(r"\h", " ")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"");

    // 나레이션 전용 정제: 자막 줄 앞의 대화 구분 하이픈("- ") 및 순수 음표 기호 제거
    let mut parts = Vec::new();
    for line in decoded.lines() {
        let mut t = line.trim();
        while let Some(rest) = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("– "))
            .or_else(|| t.strip_prefix("— "))
            .or_else(|| t.strip_prefix("♪"))
            .or_else(|| t.strip_prefix("♫"))
        {
            t = rest.trim();
        }
        t = t.trim_end_matches(['♪', '♫']).trim();
        if !t.is_empty() {
            parts.push(t);
        }
    }
    parts
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 텍스트가 SRT / WebVTT / ASS 자막 형식인지 자동 감지
pub fn looks_like_subtitle_text(text: &str) -> bool {
    let norm = text.trim_start_matches('\u{feff}');
    if norm.starts_with("WEBVTT") {
        return true;
    }
    if norm.contains("[Events]") && norm.contains("Dialogue:") {
        return true;
    }
    let mut timeline_hits = 0usize;
    for line in norm.lines().take(80) {
        if RE_SRT_VTT_TIMELINE.is_match(line) {
            timeline_hits += 1;
            if timeline_hits >= 1 {
                return true;
            }
        }
    }
    false
}

/// SRT 및 WebVTT 자막 파싱 → 시간순 `RawSubtitleCue` 목록
pub fn parse_srt_or_vtt_cues(raw: &str) -> Vec<RawSubtitleCue> {
    let norm = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<&str> = norm.lines().collect();
    let mut cues = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i].trim();
        if line.is_empty()
            || line.starts_with("WEBVTT")
            || line.starts_with("NOTE")
            || line.starts_with("STYLE")
            || line.starts_with("REGION")
        {
            if line.starts_with("NOTE") || line.starts_with("STYLE") || line.starts_with("REGION") {
                i += 1;
                while i < lines.len() && !lines[i].trim().is_empty() {
                    i += 1;
                }
            } else {
                i += 1;
            }
            continue;
        }

        if let Some(caps) = RE_SRT_VTT_TIMELINE.captures(line) {
            let s_h: i64 = caps
                .get(1)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let s_m: i64 = caps
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let s_s: i64 = caps
                .get(3)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let s_ms = caps
                .get(4)
                .map(|m| parse_ms_fraction(m.as_str()))
                .unwrap_or(0);

            let e_h: i64 = caps
                .get(5)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let e_m: i64 = caps
                .get(6)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let e_s: i64 = caps
                .get(7)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(0);
            let e_ms = caps
                .get(8)
                .map(|m| parse_ms_fraction(m.as_str()))
                .unwrap_or(0);

            let start_ms = s_h * 3_600_000 + s_m * 60_000 + s_s * 1000 + s_ms;
            let raw_end_ms = e_h * 3_600_000 + e_m * 60_000 + e_s * 1000 + e_ms;
            let end_ms = if raw_end_ms > start_ms {
                raw_end_ms
            } else {
                start_ms + 1000
            };

            i += 1;
            let mut text_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() {
                if RE_SRT_VTT_TIMELINE.is_match(lines[i]) {
                    break;
                }
                text_lines.push(lines[i]);
                i += 1;
            }
            let cleaned = clean_subtitle_narration_text(&text_lines.join("\n"));
            if !cleaned.is_empty() {
                cues.push(RawSubtitleCue {
                    start_ms,
                    end_ms,
                    text: cleaned,
                });
            }
        } else {
            i += 1;
        }
    }

    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    cues
}

/// ASS / SSA 자막 파싱 → 시간순 `RawSubtitleCue` 목록
pub fn parse_ass_cues(raw: &str) -> Vec<RawSubtitleCue> {
    let norm = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut in_events = false;
    let mut start_idx = 1usize;
    let mut end_idx = 2usize;
    let mut text_idx = 9usize;
    let mut cues = Vec::new();

    for raw_line in norm.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_events = line.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Format:") {
            let cols: Vec<String> = rest.split(',').map(|s| s.trim().to_lowercase()).collect();
            if let Some(p) = cols.iter().position(|c| c == "start") {
                start_idx = p;
            }
            if let Some(p) = cols.iter().position(|c| c == "end") {
                end_idx = p;
            }
            if let Some(p) = cols.iter().position(|c| c == "text") {
                text_idx = p;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("Dialogue:") {
            let parts: Vec<&str> = rest.splitn(text_idx + 1, ',').collect();
            if parts.len() <= text_idx {
                continue;
            }
            let Some(start_ms) = parse_ass_timestamp_ms(parts[start_idx]) else {
                continue;
            };
            let raw_end = parse_ass_timestamp_ms(parts[end_idx]).unwrap_or(start_ms + 1000);
            let end_ms = if raw_end > start_ms {
                raw_end
            } else {
                start_ms + 1000
            };
            let cleaned = clean_subtitle_narration_text(parts[text_idx]);
            if !cleaned.is_empty() {
                cues.push(RawSubtitleCue {
                    start_ms,
                    end_ms,
                    text: cleaned,
                });
            }
        }
    }

    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    cues
}

/// 자막(.srt / .vtt / .ass / .ssa) → 단일 해설자 고정 + 타임코드 싱크 `ParsedBook`
/// 대화체는 화자 혼선으로 목소리 유지가 어려우므로 무조건 `narrator`(해설자) 1인으로 고정합니다.
pub fn parse_subtitle_text_to_book(
    title: &str,
    source_format: &str,
    raw_text: &str,
    options: &ImportOptions,
) -> Result<ParsedBook> {
    let cues = if source_format.eq_ignore_ascii_case("ass")
        || source_format.eq_ignore_ascii_case("ssa")
        || (raw_text.contains("[Events]") && raw_text.contains("Dialogue:"))
    {
        parse_ass_cues(raw_text)
    } else {
        parse_srt_or_vtt_cues(raw_text)
    };

    if cues.is_empty() {
        bail!("자막 파일에서 유효한 타임코드 큐를 찾지 못했습니다. (.srt / .vtt / .ass 형식을 확인해 주세요)");
    }

    let joined_sample: String = cues
        .iter()
        .take(40)
        .map(|c| c.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let detected_lang = detect_dominant_language(&joined_sample).to_string();

    let mut analyzed = Vec::with_capacity(cues.len());
    let mut md_lines = Vec::with_capacity(cues.len() + 4);
    let mut plain_lines = Vec::with_capacity(cues.len());

    let total_end_ms = cues.iter().map(|c| c.end_ms).max().unwrap_or(0);
    let total_min = total_end_ms / 60_000;
    let total_sec = (total_end_ms % 60_000) / 1000;

    md_lines.push(format!("# {}", title.trim()));
    md_lines.push(format!(
        "> 자막 싱크 나레이션 모드 (단일 해설자 고정 · 총 {}개 큐 · 길이 {:02}:{:02})",
        cues.len(),
        total_min,
        total_sec
    ));
    md_lines.push(String::new());

    for cue in &cues {
        let math_converted = if detected_lang == "ko" {
            convert_text_math_to_korean(&cue.text, options.math_verbosity)
        } else {
            cue.text.clone()
        };
        let tts_input = apply_pronunciation_dict(&math_converted, &[]);
        let verify_ref = if detected_lang == "ko" {
            normalize_math_for_verification(&tts_input)
        } else {
            tts_input.clone()
        };
        let hash = content_hash_str(&format!("{}:{}:{}", cue.start_ms, cue.end_ms, tts_input));

        md_lines.push(format!(
            "- `[{} --> {}]` {}",
            format_ms_srt_timecode(cue.start_ms),
            format_ms_srt_timecode(cue.end_ms),
            cue.text
        ));
        plain_lines.push(cue.text.clone());

        analyzed.push(AnalyzedLine {
            lang: detected_lang.clone(),
            speaker_name: "해설자".into(),
            speaker_id: "narrator".into(),
            speaker_confidence: 1.0,
            emotion: EmotionTag::Neutral,
            is_monologue: false,
            is_system_voice: false,
            display_text: cue.text.clone(),
            tts_input_text: tts_input,
            verify_ref_text: verify_ref,
            content_hash: hash,
            // 타임코드 기반 싱크 배치이므로 인위적 후행 휴지는 0으로 두고 원본 타임라인으로 배치
            pause_after_ms: 0,
            status: ChunkStatus::Pending,
            sync_start_ms: Some(cue.start_ms),
            sync_end_ms: Some(cue.end_ms),
        });
    }

    let chapter_title = format!(
        "자막 싱크 나레이션 ({}개 큐 · {:02}:{:02})",
        cues.len(),
        total_min,
        total_sec
    );
    let normalized_markdown = md_lines.join("\n");

    Ok(ParsedBook {
        title: title.trim().to_string(),
        author: "자막 나레이션".into(),
        chapters: vec![ParsedChapter {
            chapter_idx: 1,
            title: chapter_title,
            is_included: true,
            source_filename: None,
            raw_text: plain_lines.join("\n"),
            markdown_content: normalized_markdown.clone(),
            pre_analyzed_lines: analyzed,
        }],
        warnings: vec![
            "자막 파일은 목소리 일관성 유지 및 타임코드 싱크 보장을 위해 단일 해설자(나레이션) 모드로 자동 고정되었습니다."
                .into(),
        ],
        source_format: source_format.to_lowercase(),
        normalized_markdown,
        book_mode_override: Some(BookMode::SubtitleNarration.as_str().to_string()),
    })
}

// ============================================================================
// 대본 (Script / Screenplay) 자동 화자·감정 파서
// ============================================================================

fn parse_script_speaker_line(line: &str) -> Option<(String, Option<String>, String)> {
    let t = line.trim();
    if t.is_empty() || RE_URL_PREFIX.is_match(t) || t.starts_with('#') {
        return None;
    }

    if let Some(caps) = RE_SCRIPT_BRACKET_SPEAKER.captures(t) {
        let speaker = caps.get(1)?.as_str().trim().to_string();
        let speech = caps.get(2)?.as_str().trim().to_string();
        if !speaker.is_empty() && !speech.is_empty() {
            return Some((speaker, None, speech));
        }
    }

    if let Some(caps) = RE_SCRIPT_COLON.captures(t) {
        let speaker = caps.get(1)?.as_str().trim();
        let cue = caps.get(2).map(|m| m.as_str().trim().to_string());
        let speech = caps.get(3)?.as_str().trim();
        // 문장 부호/URL/메타 라벨 오탐 방지
        if speaker.is_empty()
            || speech.is_empty()
            || speaker.contains('.')
            || speaker.contains('?')
            || speaker.contains('!')
            || speaker.contains('/')
            || speaker.chars().count() > 14
            || matches!(
                speaker.to_lowercase().as_str(),
                "http" | "https" | "note" | "제목" | "저자" | "날짜" | "출처" | "참고" | "예시"
            )
        {
            return None;
        }
        return Some((speaker.to_string(), cue, speech.to_string()));
    }

    None
}

fn infer_emotion_from_cue(cue: Option<&str>, speech: &str) -> EmotionTag {
    if let Some(c) = cue {
        let low = c.to_lowercase();
        if low.contains("속삭")
            || low.contains("조용")
            || low.contains("나지막")
            || low.contains("슬프")
            || low.contains("한숨")
            || low.contains("부드")
            || low.contains("whisper")
            || low.contains("soft")
            || low.contains("sad")
            || low.contains("quiet")
        {
            return EmotionTag::Soft;
        }
        if low.contains("화")
            || low.contains("소리")
            || low.contains("외치")
            || low.contains("격앙")
            || low.contains("분노")
            || low.contains("단호")
            || low.contains("shout")
            || low.contains("angry")
            || low.contains("yell")
            || low.contains("intense")
        {
            return EmotionTag::Intense;
        }
        if low.contains("웃")
            || low.contains("기쁘")
            || low.contains("밝")
            || low.contains("신나")
            || low.contains("명랑")
            || low.contains("laugh")
            || low.contains("happy")
            || low.contains("joy")
        {
            return EmotionTag::Joyful;
        }
        if low.contains("긴장")
            || low.contains("떨")
            || low.contains("다급")
            || low.contains("급히")
            || low.contains("불안")
            || low.contains("놀라")
            || low.contains("tense")
            || low.contains("urgent")
            || low.contains("fear")
        {
            return EmotionTag::Tense;
        }
    }
    if speech.ends_with('!') || speech.contains("?!") {
        EmotionTag::Intense
    } else if speech.contains("...") || speech.contains('…') {
        EmotionTag::Soft
    } else {
        EmotionTag::Neutral
    }
}

fn canonical_script_speaker(name: &str) -> (String, String, bool) {
    let trimmed = name.trim();
    let low = trimmed.to_lowercase();
    if matches!(
        low.as_str(),
        "해설" | "해설자" | "나레이션" | "내레이션" | "나레이터" | "내레이터" | "지문" | "narrator" | "nar" | "narration"
    ) {
        return ("narrator".into(), "해설자".into(), false);
    }
    if matches!(low.as_str(), "시스템" | "안내" | "안내방송" | "system" | "ai") {
        return ("system_voice".into(), "시스템".into(), true);
    }
    let id = format!("spk_{}", &content_hash_str(trimmed)[..6]);
    (id, trimmed.to_string(), false)
}

/// 텍스트가 대본(`화자: 대사` / `[화자] 대사`) 형식인지 자동 판별
pub fn looks_like_script_text(text: &str) -> bool {
    let mut non_empty = 0usize;
    let mut matched = 0usize;
    let mut distinct_speakers = HashSet::new();

    for raw in text.lines().take(120) {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        non_empty += 1;
        if let Some((spk, _, _)) = parse_script_speaker_line(t) {
            matched += 1;
            distinct_speakers.insert(spk);
        }
    }

    if matched >= 3 && (matched * 100 / non_empty.max(1)) >= 30 {
        return true;
    }
    matched >= 2 && distinct_speakers.len() >= 2 && (matched * 100 / non_empty.max(1)) >= 40
}

/// 대본 텍스트(`화자: 대사`, `화자 (감정): 대사`, `[화자] 대사`, 씬 헤딩) → 확정 화자 `ParsedBook`
pub fn parse_script_text_to_book(
    title: &str,
    source_format: &str,
    raw_text: &str,
    options: &ImportOptions,
) -> ParsedBook {
    let norm = raw_text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let detected_lang = detect_dominant_language(&norm).to_string();

    let mut sections: Vec<(String, Vec<AnalyzedLine>, Vec<String>)> = Vec::new();
    let mut cur_title = "1장. 대본".to_string();
    let mut cur_lines: Vec<AnalyzedLine> = Vec::new();
    let mut cur_md: Vec<String> = Vec::new();

    for raw_line in norm.lines() {
        let t = raw_line.trim();
        if t.is_empty() {
            continue;
        }
        // 씬/장 구분 헤딩 (`# 씬 1`, `INT. 거실 - 밤`, `S# 1`)
        if RE_SCENE_HEADING.is_match(t) && t.chars().count() <= 80 {
            let clean_heading = t.trim_start_matches('#').trim().to_string();
            if !cur_lines.is_empty() {
                sections.push((
                    std::mem::replace(&mut cur_title, clean_heading),
                    std::mem::take(&mut cur_lines),
                    std::mem::take(&mut cur_md),
                ));
            } else {
                cur_title = clean_heading;
            }
            continue;
        }
        if t == "---" || t == "***" {
            if let Some(last) = cur_lines.last_mut() {
                last.pause_after_ms = 1500;
            }
            cur_md.push("---".into());
            continue;
        }

        let (speaker_id, speaker_name, is_system, emotion, spoken_text, display_text, is_dialogue) =
            if let Some((raw_spk, cue, speech)) = parse_script_speaker_line(t) {
                let (sid, sname, is_sys) = if options.single_narrator {
                    ("narrator".into(), "해설자".into(), false)
                } else {
                    canonical_script_speaker(&raw_spk)
                };
                let emo = infer_emotion_from_cue(cue.as_deref(), &speech);
                let clean_speech = speech
                    .trim_matches(|c| c == '"' || c == '“' || c == '”')
                    .trim()
                    .to_string();
                let disp = if let Some(c) = &cue {
                    format!("({}) {}", c, clean_speech)
                } else {
                    clean_speech.clone()
                };
                (
                    sid,
                    sname,
                    is_sys,
                    emo,
                    clean_speech,
                    disp,
                    true,
                )
            } else {
                // 단독 지문/해설 줄: `(문이 천천히 열린다)` 등 괄호 제거 후 해설자 낭독
                let stripped = if (t.starts_with('(') && t.ends_with(')'))
                    || (t.starts_with('（') && t.ends_with('）'))
                {
                    t[1..t.len() - 1].trim().to_string()
                } else {
                    t.to_string()
                };
                if stripped.is_empty() {
                    continue;
                }
                (
                    "narrator".into(),
                    "해설자".into(),
                    false,
                    EmotionTag::Neutral,
                    stripped.clone(),
                    stripped,
                    false,
                )
            };

        if spoken_text.is_empty() {
            continue;
        }

        let math_converted = if detected_lang == "ko" {
            convert_text_math_to_korean(&spoken_text, options.math_verbosity)
        } else {
            spoken_text.clone()
        };
        let tts_input = apply_pronunciation_dict(&math_converted, &[]);
        let verify_ref = if detected_lang == "ko" {
            normalize_math_for_verification(&tts_input)
        } else {
            tts_input.clone()
        };
        let hash = content_hash_str(&format!("{}:{}", speaker_id, tts_input));

        cur_md.push(format!("**{}**: {}", speaker_name, display_text));
        cur_lines.push(AnalyzedLine {
            lang: detected_lang.clone(),
            speaker_name,
            speaker_id,
            speaker_confidence: 1.0,
            emotion,
            is_monologue: false,
            is_system_voice: is_system,
            display_text,
            tts_input_text: tts_input,
            verify_ref_text: verify_ref,
            content_hash: hash,
            pause_after_ms: if is_dialogue { 280 } else { 380 },
            status: ChunkStatus::Pending,
            sync_start_ms: None,
            sync_end_ms: None,
        });
    }

    if !cur_lines.is_empty() {
        sections.push((cur_title, cur_lines, cur_md));
    }

    let mut chapters = Vec::new();
    let mut full_md_parts = vec![format!("# {}", title.trim())];

    for (idx, (ch_title, lines, md_lines)) in sections.into_iter().enumerate() {
        let ch_md = md_lines.join("\n\n");
        let raw_plain = lines
            .iter()
            .map(|l| format!("{}: {}", l.speaker_name, l.display_text))
            .collect::<Vec<_>>()
            .join("\n");
        full_md_parts.push(format!("## {}\n\n{}", ch_title, ch_md));
        chapters.push(ParsedChapter {
            chapter_idx: (idx + 1) as i32,
            title: ch_title,
            is_included: true,
            source_filename: None,
            raw_text: raw_plain,
            markdown_content: ch_md,
            pre_analyzed_lines: lines,
        });
    }

    let mode = if options.single_narrator {
        BookMode::SingleNarrator
    } else {
        BookMode::ScriptDrama
    };

    ParsedBook {
        title: title.trim().to_string(),
        author: "대본".into(),
        chapters,
        warnings: vec![
            "대본 형식(화자: 대사)을 자동 인식해 등장인물과 감정 지시를 확정 분리했습니다.".into(),
        ],
        source_format: source_format.to_lowercase(),
        normalized_markdown: full_md_parts.join("\n\n"),
        book_mode_override: Some(mode.as_str().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_and_forces_single_narrator_with_exact_timestamps() {
        let srt = "\u{feff}1\r\n00:00:01,200 --> 00:00:04,800\r\n- 안녕하세요?\r\n<i>오늘 이야기를 시작합니다.</i>\r\n\r\n2\r\n00:00:05,500 --> 00:00:08,000\r\n♪ 바람이 불어옵니다. ♪\r\n";
        assert!(looks_like_subtitle_text(srt));
        let book = parse_subtitle_text_to_book("영상 자막", "srt", srt, &ImportOptions::default())
            .unwrap();
        assert_eq!(
            book.book_mode_override.as_deref(),
            Some("SubtitleNarration")
        );
        assert_eq!(book.chapters.len(), 1);
        let lines = &book.chapters[0].pre_analyzed_lines;
        assert_eq!(lines.len(), 2);
        // 자막은 대화체라도 무조건 단일 해설자(narrator)로 고정
        assert_eq!(lines[0].speaker_id, "narrator");
        assert_eq!(lines[0].sync_start_ms, Some(1200));
        assert_eq!(lines[0].sync_end_ms, Some(4800));
        assert_eq!(lines[0].display_text, "안녕하세요? 오늘 이야기를 시작합니다.");
        assert_eq!(lines[1].speaker_id, "narrator");
        assert_eq!(lines[1].sync_start_ms, Some(5500));
        assert_eq!(lines[1].sync_end_ms, Some(8000));
        assert_eq!(lines[1].display_text, "바람이 불어옵니다.");
    }

    #[test]
    fn parses_webvtt_and_ass_subtitles_cleanly() {
        let vtt = "WEBVTT\n\nNOTE 주석 블록\n무시되어야 함\n\n00:02.500 --> 00:05.100 align:start\n<v Alice>Welcome to the forest.\n";
        assert!(looks_like_subtitle_text(vtt));
        let vtt_cues = parse_srt_or_vtt_cues(vtt);
        assert_eq!(vtt_cues.len(), 1);
        assert_eq!(vtt_cues[0].start_ms, 2500);
        assert_eq!(vtt_cues[0].end_ms, 5100);
        assert_eq!(vtt_cues[0].text, "Welcome to the forest.");

        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:10.25,0:00:13.75,Default,Hero,0,0,0,,{\\an8}첫 번째 줄\\N두 번째 줄\n";
        assert!(looks_like_subtitle_text(ass));
        let ass_cues = parse_ass_cues(ass);
        assert_eq!(ass_cues.len(), 1);
        assert_eq!(ass_cues[0].start_ms, 10_250);
        assert_eq!(ass_cues[0].end_ms, 13_750);
        assert_eq!(ass_cues[0].text, "첫 번째 줄 두 번째 줄");
    }

    #[test]
    fn parses_korean_and_fountain_scripts_with_deterministic_speakers_and_emotions() {
        let script = r#"
# 씬 1. 비 오는 역 앞

해설: 밤비가 우산 위로 떨어졌다.
민수 (조용히): 정말 떠나야 해?
유진 (화내며): 더는 기다릴 수 없어!
[시스템] 열차가 곧 출발합니다.
(기적 소리가 울린다)

S# 2. 열차 안
민수: 안녕, 잘 지내.
"#;
        assert!(looks_like_script_text(script));
        let book =
            parse_script_text_to_book("비 오는 밤", "script", script, &ImportOptions::default());
        assert_eq!(book.book_mode_override.as_deref(), Some("ScriptDrama"));
        assert_eq!(book.chapters.len(), 2);

        let ch1 = &book.chapters[0].pre_analyzed_lines;
        assert_eq!(ch1.len(), 5);
        assert_eq!(ch1[0].speaker_id, "narrator");
        assert_eq!(ch1[1].speaker_name, "민수");
        assert_eq!(ch1[1].emotion, EmotionTag::Soft);
        assert_eq!(ch1[1].tts_input_text, "정말 떠나야 해?");
        assert_eq!(ch1[2].speaker_name, "유진");
        assert_eq!(ch1[2].emotion, EmotionTag::Intense);
        assert_eq!(ch1[3].speaker_id, "system_voice");
        assert_eq!(ch1[4].speaker_id, "narrator");
        assert_eq!(ch1[4].tts_input_text, "기적 소리가 울린다");

        // 챕터가 바뀌어도 민수의 speaker_id는 동일해야 함
        let ch2 = &book.chapters[1].pre_analyzed_lines;
        assert_eq!(ch2[0].speaker_id, ch1[1].speaker_id);
    }

    #[test]
    fn normal_prose_with_timestamps_is_not_misdetected_as_script() {
        let prose = "오전 12:30에 기차가 도착했다.\n그는 천천히 걸어 나왔다.\nhttps://example.com 에 안내가 있었다.";
        assert!(!looks_like_script_text(prose));
        assert!(!looks_like_subtitle_text(prose));
    }
}
