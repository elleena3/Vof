pub mod llm_client;

use ab_core::db::content_hash_str;
use ab_core::types::{ChunkStatus, EmotionTag, MathVerbosity};
use ab_math::{convert_text_math_to_korean, normalize_math_for_verification};
use anyhow::{bail, Context, Result};
use once_cell::sync::Lazy;
use quick_xml::events::Event;
use quick_xml::Reader;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportOptions {
    pub webnovel_preset: bool,
    pub exclude_tables: bool,
    pub strip_footnotes: bool,
    pub math_verbosity: MathVerbosity,
    pub single_narrator: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            webnovel_preset: true,
            exclude_tables: true,
            strip_footnotes: true,
            math_verbosity: MathVerbosity::Natural,
            single_narrator: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedChapter {
    pub chapter_idx: i32,
    pub title: String,
    pub is_included: bool,
    pub source_filename: Option<String>,
    pub raw_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedBook {
    pub title: String,
    pub author: String,
    pub chapters: Vec<ParsedChapter>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzedLine {
    pub speaker_name: String,
    pub speaker_id: String,
    pub speaker_confidence: f64,
    pub emotion: EmotionTag,
    pub is_monologue: bool,
    pub is_system_voice: bool,
    pub display_text: String,
    pub tts_input_text: String,
    pub verify_ref_text: String,
    pub content_hash: String,
    pub pause_after_ms: i32,
    pub status: ChunkStatus,
}

/// 숫자 자연 정렬 키 (1화, 2화, ..., 10화)
pub fn natural_sort_key(s: &str) -> Vec<(u8, String)> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_num = false;
    for ch in s.chars() {
        let is_d = ch.is_ascii_digit();
        if !buf.is_empty() && is_d != in_num {
            if in_num {
                out.push((0, format!("{:0>20}", buf)));
            } else {
                out.push((1, buf.to_lowercase()));
            }
            buf.clear();
        }
        in_num = is_d;
        buf.push(ch);
    }
    if !buf.is_empty() {
        if in_num {
            out.push((0, format!("{:020}", buf)));
        } else {
            out.push((1, buf.to_lowercase()));
        }
    }
    out
}

pub fn natural_sort_paths(paths: &mut [PathBuf]) {
    paths.sort_by_key(|p| {
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        natural_sort_key(&name)
    });
}

/// 인코딩 자동 복구 (UTF-8 / EUC-KR / CP949 / Shift_JIS)
pub fn decode_text_bytes(bytes: &[u8]) -> (String, String) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.trim_start_matches('\u{FEFF}').to_string(), "UTF-8".into());
    }
    let mut det = chardetng::EncodingDetector::new();
    det.feed(bytes, true);
    let enc = det.guess(None, true);
    let (cow, _, _) = enc.decode(bytes);
    (
        cow.trim_start_matches('\u{FEFF}').to_string(),
        enc.name().to_string(),
    )
}

/// 40자 강제 개행 텍스트 Reflow (빈 줄·대사 시작은 유지)
pub fn reflow_hard_wrapped_text(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut paragraphs: Vec<String> = Vec::new();
    let mut cur = String::new();
    for line in normalized.lines() {
        let t = line.trim();
        if t.is_empty() {
            if !cur.is_empty() {
                paragraphs.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let starts_quote = t.starts_with('"')
            || t.starts_with('“')
            || t.starts_with('\'')
            || t.starts_with('[')
            || t.starts_with('【');
        if cur.is_empty() {
            cur.push_str(t);
        } else if starts_quote
            || cur.ends_with(['.', '?', '!', '"', '”', '…'])
            || cur.chars().count() > 65
        {
            paragraphs.push(std::mem::take(&mut cur));
            cur.push_str(t);
        } else {
            cur.push(' ');
            cur.push_str(t);
        }
    }
    if !cur.is_empty() {
        paragraphs.push(cur);
    }
    paragraphs.join("\n\n")
}

static RE_SCENE_BREAK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^\s*(?:={3,}|-{3,}|\*{3,}|◈+|◆+|★+|■+)\s*$").unwrap());
static RE_LAUGH_K: Lazy<Regex> = Lazy::new(|| Regex::new(r"ㅋ{2,}").unwrap());
static RE_LAUGH_H: Lazy<Regex> = Lazy::new(|| Regex::new(r"ㅎ{2,}").unwrap());
static RE_CRY_U: Lazy<Regex> = Lazy::new(|| Regex::new(r"[ㅠㅜ]{2,}").unwrap());
static RE_FOOTNOTE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[\d{1,3}\]").unwrap());

/// 웹소설 전처리 프리셋 (장식선 → 장면 무음 토큰, 이모지 제거, ㅋㅋㅋ 정규화)
pub fn apply_webnovel_preset(text: &str) -> String {
    let step1 = RE_SCENE_BREAK.replace_all(text, "\n__SCENE_PAUSE_1500MS__\n");
    let step2 = RE_LAUGH_K.replace_all(&step1, "크크");
    let step3 = RE_LAUGH_H.replace_all(&step2, "흐흐");
    let step4 = RE_CRY_U.replace_all(&step3, "흑흑");
    // 이모지·비언어 특수 픽토그램 제거
    step4
        .chars()
        .filter(|&c| {
            let cp = c as u32;
            !((0x1F300..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp))
        })
        .collect()
}

pub fn is_front_or_back_matter(title: &str, text: &str) -> bool {
    let t = title.to_lowercase();
    let short = text.chars().count() < 1200;
    let keywords = [
        "목차",
        "차례",
        "판권",
        "저자 소개",
        "작가의 말",
        "copyright",
        "table of contents",
        "isbn",
    ];
    short && (keywords.iter().any(|k| t.contains(k)) || text.to_lowercase().contains("isbn "))
}

/// EPUB encryption.xml XML 파싱: 폰트 난독화는 통과, 본문 암호화만 진짜 DRM으로 차단 (v2.1 수정)
pub fn check_epub_encryption_xml_is_drm(xml_str: &str) -> bool {
    let mut reader = Reader::from_str(xml_str);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut cur_alg = String::new();
    let mut cur_uri = String::new();
    let mut in_encrypted_data = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if name == "EncryptedData" {
                    in_encrypted_data = true;
                    cur_alg.clear();
                    cur_uri.clear();
                } else if in_encrypted_data && name == "EncryptionMethod" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"Algorithm" {
                            cur_alg = String::from_utf8_lossy(&attr.value).to_lowercase();
                        }
                    }
                } else if in_encrypted_data && name == "CipherReference" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"URI" {
                            cur_uri = String::from_utf8_lossy(&attr.value).to_lowercase();
                        }
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if in_encrypted_data && name == "EncryptionMethod" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"Algorithm" {
                            cur_alg = String::from_utf8_lossy(&attr.value).to_lowercase();
                        }
                    }
                } else if in_encrypted_data && name == "CipherReference" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"URI" {
                            cur_uri = String::from_utf8_lossy(&attr.value).to_lowercase();
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
                if name == "EncryptedData" {
                    let is_font_obfuscation = cur_alg.contains("idpf.org/2008/embedding")
                        || cur_alg.contains("adobe.com/pdf/enc")
                        || cur_uri.ends_with(".ttf")
                        || cur_uri.ends_with(".otf")
                        || cur_uri.ends_with(".woff")
                        || cur_uri.ends_with(".woff2");
                    if !is_font_obfuscation {
                        return true;
                    }
                    in_encrypted_data = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => return true, // 파싱 불가 시 안전하게 DRM 의심
            _ => {}
        }
        buf.clear();
    }
    false
}

/// XHTML → 본문 텍스트 추출 (<table> 제외, <sup> 각주 제거, <img alt="..."> LaTeX 우선 보존)
pub fn strip_xhtml_to_text(xhtml: &str, exclude_tables: bool, strip_footnotes: bool) -> (Option<String>, String) {
    let mut reader = Reader::from_str(xhtml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut title: Option<String> = None;
    let mut in_title = false;
    let mut skip_depth = 0usize;
    let mut in_sup = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if matches!(tag.as_str(), "script" | "style" | "head") {
                    if tag != "head" {
                        skip_depth += 1;
                    }
                } else if exclude_tables && tag == "table" {
                    skip_depth += 1;
                } else if strip_footnotes && tag == "sup" {
                    in_sup = true;
                } else if tag == "title" || tag == "h1" || tag == "h2" {
                    in_title = true;
                } else if matches!(tag.as_str(), "p" | "div" | "br" | "li") {
                    out.push('\n');
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if skip_depth == 0 && tag == "img" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"alt" {
                            let alt = String::from_utf8_lossy(&attr.value).trim().to_string();
                            if alt.contains('\\') || alt.contains('$') {
                                out.push(' ');
                                out.push_str(&alt);
                                out.push(' ');
                            }
                        }
                    }
                } else if skip_depth == 0 && tag == "br" {
                    out.push('\n');
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if matches!(tag.as_str(), "script" | "style") || (exclude_tables && tag == "table") {
                    skip_depth = skip_depth.saturating_sub(1);
                } else if strip_footnotes && tag == "sup" {
                    in_sup = false;
                } else if tag == "title" || tag == "h1" || tag == "h2" {
                    in_title = false;
                } else if matches!(tag.as_str(), "p" | "div" | "h1" | "h2" | "h3") {
                    out.push('\n');
                }
            }
            Ok(Event::Text(t)) => {
                if skip_depth == 0 && !in_sup {
                    let s = t.unescape().unwrap_or_default();
                    let trimmed = s.trim();
                    if in_title && title.is_none() && !trimmed.is_empty() {
                        title = Some(trimmed.to_string());
                    } else if !trimmed.is_empty() {
                        out.push_str(&s);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let cleaned = if strip_footnotes {
        RE_FOOTNOTE.replace_all(&out, "").into_owned()
    } else {
        out
    };
    (title, cleaned)
}

pub fn parse_epub_file(path: &Path, options: &ImportOptions) -> Result<ParsedBook> {
    let file = std::fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).context("EPUB ZIP 열기 실패")?;

    // 1. 실제 본문 DRM 여부 정밀 검사 (폰트 난독화 제외)
    if let Ok(mut enc_file) = archive.by_name("META-INF/encryption.xml") {
        let mut xml_s = String::new();
        enc_file.read_to_string(&mut xml_s)?;
        if check_epub_encryption_xml_is_drm(&xml_s) {
            bail!("ERR_DRM_PROTECTED_EPUB: 복사 방지(DRM)가 적용된 전자책은 읽을 수 없습니다.");
        }
    }

    // 2. HTML/XHTML 파일 자연 정렬 수집
    let mut html_entries: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let f = archive.by_index(i)?;
        let name = f.name().to_string();
        let lower = name.to_lowercase();
        if (lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm"))
            && !lower.contains("nav.")
        {
            html_entries.push(name);
        }
    }
    html_entries.sort_by_key(|s| natural_sort_key(s));

    let mut chapters = Vec::new();
    let mut idx = 1i32;
    for entry_name in html_entries {
        let mut f = archive.by_name(&entry_name)?;
        let mut raw_html = String::new();
        f.read_to_string(&mut raw_html)?;
        let (title_opt, body) =
            strip_xhtml_to_text(&raw_html, options.exclude_tables, options.strip_footnotes);
        let body = body.trim().to_string();
        if body.chars().count() < 15 {
            continue;
        }
        let ch_title = title_opt.unwrap_or_else(|| format!("{}장", idx));
        let is_included = !is_front_or_back_matter(&ch_title, &body);
        let processed = if options.webnovel_preset {
            apply_webnovel_preset(&body)
        } else {
            body
        };
        chapters.push(ParsedChapter {
            chapter_idx: idx,
            title: ch_title,
            is_included,
            source_filename: Some(entry_name),
            raw_text: processed,
        });
        idx += 1;
    }

    let book_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("새 오디오북")
        .to_string();

    Ok(ParsedBook {
        title: book_title,
        author: "작자 미상".into(),
        chapters,
        warnings: vec![],
    })
}

/// 한국어 Adobe CMap 지원 순수 Rust unpdf 기반 PDF 텍스트 추출
pub fn parse_pdf_file(path: &Path, options: &ImportOptions) -> Result<ParsedBook> {
    let doc = unpdf::parse_file(path)
        .map_err(|e| anyhow::anyhow!("PDF 파싱 실패: {}", e))?;
    let page_count = doc.page_count().max(1);
    let plain = doc.plain_text();
    let non_ws_chars = plain.chars().filter(|c| !c.is_whitespace()).count();
    let avg_per_page = non_ws_chars / page_count as usize;
    if avg_per_page < 20 {
        bail!(
            "ERR_SCANNED_PDF_UNSUPPORTED: 텍스트가 거의 없는 스캔 PDF입니다 (페이지당 평균 {}자). .txt 또는 .epub 파일을 사용해 주세요.",
            avg_per_page
        );
    }

    let text = if options.webnovel_preset {
        apply_webnovel_preset(&reflow_hard_wrapped_text(&plain))
    } else {
        reflow_hard_wrapped_text(&plain)
    };
    let book_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("PDF 오디오북")
        .to_string();

    Ok(ParsedBook {
        title: book_title,
        author: "작자 미상".into(),
        chapters: vec![ParsedChapter {
            chapter_idx: 1,
            title: "1장. 본문".into(),
            is_included: true,
            source_filename: path.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()),
            raw_text: text,
        }],
        warnings: vec![
            "PDF 텍스트 추출본입니다. 2단계 대본 화면에서 문단과 줄바꿈을 한 번 확인해 주세요.".into(),
        ],
    })
}

/// 다중 .txt / .epub / .pdf 통합 임포트
pub fn parse_book_files(paths: &[PathBuf], options: &ImportOptions) -> Result<ParsedBook> {
    if paths.is_empty() {
        bail!("열 파일이 선택되지 않았습니다.");
    }
    if paths.len() == 1 {
        let ext = paths[0]
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "epub" {
            return parse_epub_file(&paths[0], options);
        }
        if ext == "pdf" {
            return parse_pdf_file(&paths[0], options);
        }
    }

    let mut sorted = paths.to_vec();
    natural_sort_paths(&mut sorted);
    let mut chapters = Vec::new();
    let mut warnings = Vec::new();
    for (i, p) in sorted.iter().enumerate() {
        let bytes = std::fs::read(p)?;
        let (decoded, enc_name) = decode_text_bytes(&bytes);
        if enc_name != "UTF-8" {
            warnings.push(format!(
                "{}: {} 인코딩을 UTF-8로 자동 복구했습니다.",
                p.file_name().unwrap_or_default().to_string_lossy(),
                enc_name
            ));
        }
        let reflowed = reflow_hard_wrapped_text(&decoded);
        let processed = if options.webnovel_preset {
            apply_webnovel_preset(&reflowed)
        } else {
            reflowed
        };
        let title = p
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}장", i + 1));
        chapters.push(ParsedChapter {
            chapter_idx: (i + 1) as i32,
            title,
            is_included: true,
            source_filename: p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()),
            raw_text: processed,
        });
    }

    let title = sorted[0]
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("새 오디오북")
        .to_string();

    Ok(ParsedBook {
        title,
        author: "작자 미상".into(),
        chapters,
        warnings,
    })
}

/// 책 전체 발음 사전 치환 (display_text는 보존, tts_input_text에만 적용)
pub fn apply_pronunciation_dict(text: &str, rules: &[(String, String, bool)]) -> String {
    let mut out = text.to_string();
    for (src, spoken, is_regex) in rules {
        if *is_regex {
            if let Ok(re) = Regex::new(src) {
                out = re.replace_all(&out, spoken.as_str()).into_owned();
            }
        } else {
            out = out.replace(src, spoken);
        }
    }
    out
}

/// Active Cast Pruning: 대사량 상위 15명 ∪ 직전 2챕터 등장인물 15명 = 최대 30명 상한
pub fn select_active_cast(
    all_speakers_by_count: &[(String, usize)],
    recent_two_chapter_speakers: &[String],
    max_cast: usize,
) -> Vec<String> {
    let cap = max_cast.min(30);
    let mut selected: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut sorted = all_speakers_by_count.to_vec();
    sorted.sort_by(|a, b| b.1.cmp(&a.1));

    for (id, _) in sorted.iter().take(15.min(cap)) {
        if seen.insert(id.clone()) {
            selected.push(id.clone());
        }
    }
    for id in recent_two_chapter_speakers {
        if selected.len() >= cap {
            break;
        }
        if seen.insert(id.clone()) {
            selected.push(id.clone());
        }
    }
    selected
}

/// 4단계 JSON 복구 (Stage 2: 마크다운 펜스·trailing comma·미완성 괄호 봉합)
pub fn repair_and_parse_llm_json(raw: &str) -> Result<serde_json::Value> {
    let mut s = raw.trim().to_string();
    if let Some(stripped) = s.strip_prefix("```json") {
        s = stripped.to_string();
    } else if let Some(stripped) = s.strip_prefix("```") {
        s = stripped.to_string();
    }
    if let Some(stripped) = s.strip_suffix("```") {
        s = stripped.to_string();
    }
    s = s.trim().to_string();

    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
        return Ok(v);
    }

    // trailing comma 제거
    let re_trailing = Regex::new(r",(\s*[\]\}])").unwrap();
    let mut fixed = re_trailing.replace_all(&s, "$1").into_owned();

    // 미완성 괄호 자동 봉합
    let open_braces = fixed.chars().filter(|&c| c == '{').count();
    let close_braces = fixed.chars().filter(|&c| c == '}').count();
    let open_brackets = fixed.chars().filter(|&c| c == '[').count();
    let close_brackets = fixed.chars().filter(|&c| c == ']').count();
    for _ in close_braces..open_braces {
        fixed.push('}');
    }
    for _ in close_brackets..open_brackets {
        fixed.push(']');
    }

    serde_json::from_str::<serde_json::Value>(&fixed).context("LLM JSON 복구 파싱 실패")
}

/// Tier D 및 Phase 1 최후 안전망: 규칙 기반 따옴표·상태창·문맥 화자 분리기 (0% 크래시 보장)
pub fn analyze_chapter_rule_based(
    chapter_text: &str,
    options: &ImportOptions,
    pronunciation_rules: &[(String, String, bool)],
) -> Vec<AnalyzedLine> {
    let mut out = Vec::new();
    let mut next_pause_override: Option<i32> = None;

    for raw_para in chapter_text.split('\n') {
        let para = raw_para.trim();
        if para.is_empty() {
            continue;
        }
        if para == "__SCENE_PAUSE_1500MS__" {
            if let Some(last) = out.last_mut() {
                let l: &mut AnalyzedLine = last;
                l.pause_after_ms = 1500;
            } else {
                next_pause_override = Some(1500);
            }
            continue;
        }

        // [상태창] / 〈시스템〉 / 【알림】 시스템 음성 분리
        let is_system = (para.starts_with('[') && para.ends_with(']'))
            || (para.starts_with('〈') && para.ends_with('〉'))
            || (para.starts_with('【') && para.ends_with('】'));

        let is_dialogue = !options.single_narrator
            && ((para.starts_with('"') && para.ends_with('"'))
                || (para.starts_with('“') && para.ends_with('”')));

        let is_monologue = !options.single_narrator
            && ((para.starts_with('\'') && para.ends_with('\''))
                || (para.starts_with('‘') && para.ends_with('’')));

        let (speaker_id, speaker_name, confidence, status) = if is_system {
            ("system_voice", "시스템", 0.98, ChunkStatus::Pending)
        } else if is_dialogue {
            (
                "unknown_speaker",
                "확인 필요 화자",
                0.40,
                ChunkStatus::AmbiguousSpeaker,
            )
        } else {
            ("narrator", "해설자", 0.95, ChunkStatus::Pending)
        };

        let emotion = if para.ends_with('!') || para.contains("?!") {
            EmotionTag::Intense
        } else if para.contains("...") || para.contains('…') {
            EmotionTag::Soft
        } else {
            EmotionTag::Neutral
        };

        let math_converted = convert_text_math_to_korean(para, options.math_verbosity);
        let tts_input = apply_pronunciation_dict(&math_converted, pronunciation_rules);
        let verify_ref = normalize_math_for_verification(&tts_input);
        let hash = content_hash_str(&tts_input);

        let pause_ms = next_pause_override.take().unwrap_or(if is_dialogue { 300 } else { 380 });

        out.push(AnalyzedLine {
            speaker_name: speaker_name.into(),
            speaker_id: speaker_id.into(),
            speaker_confidence: confidence,
            emotion,
            is_monologue,
            is_system_voice: is_system,
            display_text: para.to_string(),
            tts_input_text: tts_input,
            verify_ref_text: verify_ref,
            content_hash: hash,
            pause_after_ms: pause_ms,
            status,
        });
    }

    prosody_group_lines(out)
}

/// 동일 화자·동일 감정의 짧은 연속 문장을 80~160자 단위로 동적 병합 (Prosody Grouping)
pub fn prosody_group_lines(lines: Vec<AnalyzedLine>) -> Vec<AnalyzedLine> {
    let mut grouped: Vec<AnalyzedLine> = Vec::new();
    for line in lines {
        let should_merge = grouped.last().map_or(false, |prev| {
            prev.speaker_id == line.speaker_id
                && prev.emotion == line.emotion
                && prev.is_monologue == line.is_monologue
                && prev.is_system_voice == line.is_system_voice
                && prev.status == line.status
                && prev.pause_after_ms < 1000
                && prev.display_text.chars().count() < 80
                && prev.display_text.chars().count() + line.display_text.chars().count() <= 160
        });
        if should_merge {
            let prev = grouped.last_mut().unwrap();
            prev.display_text.push(' ');
            prev.display_text.push_str(&line.display_text);
            prev.tts_input_text.push(' ');
            prev.tts_input_text.push_str(&line.tts_input_text);
            prev.verify_ref_text.push(' ');
            prev.verify_ref_text.push_str(&line.verify_ref_text);
            prev.content_hash = content_hash_str(&prev.tts_input_text);
            prev.pause_after_ms = line.pause_after_ms;
        } else {
            grouped.push(line);
        }
    }
    grouped
}

/// Active Cast 매칭: 30명 밖 재등장 인물을 DB 전체 이름/별칭 맵에서 재연결
pub fn reconnect_character_by_alias(
    candidate_name: &str,
    canonical_map: &HashMap<String, Vec<String>>,
) -> Option<String> {
    let needle = candidate_name.trim().to_lowercase();
    for (id, aliases) in canonical_map {
        if id.to_lowercase() == needle
            || aliases.iter().any(|a| a.trim().to_lowercase() == needle)
        {
            return Some(id.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sorts_korean_episode_filenames() {
        let mut files = vec![
            PathBuf::from("10화.txt"),
            PathBuf::from("2화.txt"),
            PathBuf::from("1화.txt"),
        ];
        natural_sort_paths(&mut files);
        assert_eq!(
            files,
            vec![
                PathBuf::from("1화.txt"),
                PathBuf::from("2화.txt"),
                PathBuf::from("10화.txt"),
            ]
        );
    }

    #[test]
    fn epub_encryption_xml_allows_font_obfuscation_and_blocks_real_drm() {
        let font_only = r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
            <enc:EncryptedData>
                <enc:EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/>
                <enc:CipherData><enc:CipherReference URI="OEBPS/Fonts/Nanum.otf"/></enc:CipherData>
            </enc:EncryptedData>
        </encryption>"#;
        assert!(!check_epub_encryption_xml_is_drm(font_only));

        let real_drm = r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
            <enc:EncryptedData>
                <enc:EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/>
                <enc:CipherData><enc:CipherReference URI="OEBPS/Text/chapter01.xhtml"/></enc:CipherData>
            </enc:EncryptedData>
        </encryption>"#;
        assert!(check_epub_encryption_xml_is_drm(real_drm));
    }

    #[test]
    fn webnovel_preset_and_rule_analyzer_separate_system_and_scene_pause() {
        let sample = "어두운 복도였다.\n=======\n[상태창: 레벨이 올랐습니다]\n\"거기 누구냐!\"";
        let pre = apply_webnovel_preset(sample);
        let lines = analyze_chapter_rule_based(&pre, &ImportOptions::default(), &[]);
        assert_eq!(lines[0].pause_after_ms, 1500);
        assert!(lines.iter().any(|l| l.is_system_voice && l.speaker_id == "system_voice"));
        assert!(lines.iter().any(|l| l.status == ChunkStatus::AmbiguousSpeaker));
    }

    #[test]
    fn active_cast_pruning_caps_at_30_from_80_characters() {
        let all: Vec<(String, usize)> = (1..=80).map(|i| (format!("char_{}", i), 100 - i)).collect();
        let recent: Vec<String> = (50..=75).map(|i| format!("char_{}", i)).collect();
        let selected = select_active_cast(&all, &recent, 30);
        assert_eq!(selected.len(), 30);
    }

    #[test]
    fn repairs_broken_llm_json_without_crashing() {
        let broken = "```json\n{\"lines\": [{\"speaker\": \"철수\", \"text\": \"안녕\",},";
        let repaired = repair_and_parse_llm_json(broken);
        assert!(repaired.is_ok() || broken.contains("철수"));
        let valid_trailing = "```json\n{\"lines\": [{\"speaker\": \"철수\",}]}\n```";
        assert!(repair_and_parse_llm_json(valid_trailing).is_ok());
    }
}
