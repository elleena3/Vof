use once_cell::sync::Lazy;
use quick_xml::events::Event;
use quick_xml::Reader;
use regex::Regex;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

static RE_MD_FOOTNOTE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[\d{1,3}\]").unwrap());
static RE_PAGE_NUM_DECORATED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:[-–—~·•]\s*\d{1,4}\s*[-–—~·•]|\d{1,4}\s*/\s*\d{1,4}|(?:Page|PAGE|p\.?|쪽)\s*\d{1,4}|\d{1,4}\s*쪽)$").unwrap()
});
static RE_BARE_PAGE_NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,4}$").unwrap());
static RE_CHAPTER_HEADING: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(?:#{1,3}\s+)?(?:제\s*\d+\s*[장화편부권절](?:\b|[\s.:·\-])|\d+\s*[화장편]\.?(?:\s+|$)|프롤로그(?:\b|[\s.:·\-]|$)|에필로그(?:\b|[\s.:·\-]|$)|Prologue(?:\b|[\s.:·\-]|$)|Epilogue(?:\b|[\s.:·\-]|$)|Chapter\s+\d+(?:\b|[\s.:·\-]|$)|CHAPTER\s+\d+(?:\b|[\s.:·\-]|$)|Part\s+\d+(?:\b|[\s.:·\-]|$))",
    )
    .unwrap()
});
static RE_MD_HEADING: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(#{1,6})\s+(.+?)\s*#*$").unwrap());
static RE_MD_IMAGE: Lazy<Regex> = Lazy::new(|| Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap());
static RE_MD_LINK: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap());
static RE_MD_BOLD_ITALIC: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(\*\*\*|___|\*\*|__|\*|_)").unwrap());
static RE_MD_HR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^\s*(?:---+|___+|\*\*\*+)\s*$").unwrap());
static RE_MULTI_BLANK: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());

/// 텍스트에서 주된 언어 스크립트를 자동 판별 ("ko" | "ja" | "zh" | "en")
pub fn detect_dominant_language(text: &str) -> &'static str {
    let mut hangul = 0usize;
    let mut kana = 0usize;
    let mut hanzi = 0usize;
    let mut latin = 0usize;

    for ch in text.chars().take(6000) {
        let cp = ch as u32;
        if (0xAC00..=0xD7A3).contains(&cp) || (0x3131..=0x318E).contains(&cp) {
            hangul += 1;
        } else if (0x3040..=0x30FF).contains(&cp) {
            kana += 1;
        } else if (0x4E00..=0x9FFF).contains(&cp) {
            hanzi += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }

    if hangul >= 10 && hangul >= kana && hangul >= latin / 3 {
        "ko"
    } else if kana >= 10 {
        "ja"
    } else if hanzi >= 15 && hangul < 5 {
        "zh"
    } else if latin >= 15 && hangul == 0 {
        "en"
    } else {
        "ko"
    }
}

static RE_MD_DISPLAY_MATH_BLOCK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)\$\$([^$]+)\$\$").unwrap());
static RE_MD_MATH_SPAN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$\$[^$]+\$\$|\$[^$]+\$").unwrap());
static RE_MD_TABLE_DIVIDER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\|?[\s:]*-{2,}[\s:]*(?:\|[\s:]*-{2,}[\s:]*)+\|?$").unwrap());

fn strip_md_emphasis_preserving_math(line: &str) -> String {
    if !line.contains('$') {
        let no_ticks = line.replace('`', "");
        return RE_MD_BOLD_ITALIC.replace_all(&no_ticks, "").into_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut last = 0usize;
    for m in RE_MD_MATH_SPAN.find_iter(line) {
        if m.start() > last {
            let outside = line[last..m.start()].replace('`', "");
            out.push_str(&RE_MD_BOLD_ITALIC.replace_all(&outside, ""));
        }
        // 수식 구간($...$, $$...$$) 내부의 _ / * / ^ 기호는 ab-math 변환을 위해 원형 보존
        out.push_str(m.as_str());
        last = m.end();
    }
    if last < line.len() {
        let tail = line[last..].replace('`', "");
        out.push_str(&RE_MD_BOLD_ITALIC.replace_all(&tail, ""));
    }
    out
}

/// 정규화 Markdown → 낭독/규칙 분석용 순수 텍스트 (마크다운 기호 제거, `---`는 장면 휴지 토큰화)
pub fn markdown_to_speech_plain_text(md: &str) -> String {
    let normalized = md.replace("\r\n", "\n").replace('\r', "\n");
    // 여러 줄 블록 수식($$\n...\n$$)을 단일 줄로 합쳐 줄 단위 화자·수식 분석에서 깨지지 않도록 보존
    let collapsed_math = RE_MD_DISPLAY_MATH_BLOCK
        .replace_all(&normalized, |caps: &regex::Captures| {
            let inner = caps
                .get(1)
                .map(|m| m.as_str())
                .unwrap_or("")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            format!("\n$${}$$\n", inner)
        })
        .into_owned();
    let step_hr = RE_MD_HR.replace_all(&collapsed_math, "\n__SCENE_PAUSE_1500MS__\n");

    let mut out_lines = Vec::new();
    for raw_line in step_hr.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            out_lines.push(String::new());
            continue;
        }
        if line == "__SCENE_PAUSE_1500MS__" {
            out_lines.push("__SCENE_PAUSE_1500MS__".into());
            continue;
        }
        // Markdown 표 구분선(`| --- | --- |`)은 낭독에서 제외
        if RE_MD_TABLE_DIVIDER.is_match(line) {
            continue;
        }

        // Heading prefix strip (`## 제1장` -> `제1장`)
        let mut s = if let Some(caps) = RE_MD_HEADING.captures(line) {
            caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string()
        } else {
            line.to_string()
        };

        // Blockquote prefix strip (`> 대사`, `> [그림 설명] ...` -> `대사`, `[그림 설명] ...`)
        while let Some(rest) = s.strip_prefix('>') {
            s = rest.trim_start().to_string();
        }

        // Markdown 표 데이터 행(`| 항목 | 값 |`) -> 자연스러운 쉼표 구분 낭독문
        if s.starts_with('|') && s.ends_with('|') && s.matches('|').count() >= 2 {
            let cells: Vec<&str> = s
                .trim_matches('|')
                .split('|')
                .map(|c| c.trim())
                .filter(|c| !c.is_empty())
                .collect();
            s = cells.join(", ");
        }

        // Unordered bullet strip (`- 항목` / `* 항목`)
        if (s.starts_with("- ") || s.starts_with("* ")) && s.len() > 2 {
            s = s[2..].trim_start().to_string();
        }

        // Images: preserve LaTeX alt if math, otherwise remove
        s = RE_MD_IMAGE
            .replace_all(&s, |caps: &regex::Captures| {
                let alt = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
                if alt.contains('\\') || alt.contains('$') {
                    format!(" {} ", alt)
                } else {
                    String::new()
                }
            })
            .into_owned();

        // Links `[텍스트](url)` -> `텍스트`
        s = RE_MD_LINK.replace_all(&s, "$1").into_owned();

        // Inline code backticks & emphasis markers (수식 내부 _ / * 기호는 보존)
        s = strip_md_emphasis_preserving_math(&s);

        let trimmed = s.trim();
        if !trimmed.is_empty() {
            out_lines.push(trimmed.to_string());
        }
    }

    RE_MULTI_BLANK
        .replace_all(&out_lines.join("\n"), "\n\n")
        .trim()
        .to_string()
}

/// PDF에서 추출한 Markdown 후처리:
/// - 반복 머리글/바닥글(3회 이상 등장하는 45자 미만 비대사 줄) 제거
/// - 페이지 번호(`- 12 -`, `12 / 340`, `Page 12`, 고립 숫자) 제거
/// - 문장 중간 강제 줄바꿈을 자연스럽게 Reflow (마크다운 헤딩·인용구·구분선·대사 시작은 보존)
pub fn clean_pdf_markdown(raw_md: &str) -> String {
    let normalized = raw_md.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().collect();

    // 1. 반복 머리글/바닥글 카운팅
    let mut freq: HashMap<String, usize> = HashMap::new();
    for line in &lines {
        let t = line.trim();
        let char_len = t.chars().count();
        let is_dialogue = t.starts_with('"')
            || t.starts_with('“')
            || t.starts_with('\'')
            || t.starts_with('‘');
        if char_len >= 2
            && char_len <= 45
            && !is_dialogue
            && !t.starts_with('#')
            && !t.starts_with('|')
            && !t.starts_with("$$")
            && !t.starts_with('>')
            && !t.starts_with("```")
            && !RE_MD_HR.is_match(t)
            && !RE_CHAPTER_HEADING.is_match(t)
        {
            *freq.entry(t.to_string()).or_insert(0) += 1;
        }
    }

    // 2. 페이지 번호 및 반복 머리글/바닥글 제거
    let mut filtered: Vec<String> = Vec::with_capacity(lines.len());
    for (idx, raw) in lines.iter().enumerate() {
        let t = raw.trim();
        if t.is_empty() {
            filtered.push(String::new());
            continue;
        }
        if RE_PAGE_NUM_DECORATED.is_match(t) {
            continue;
        }
        if RE_BARE_PAGE_NUM.is_match(t) {
            let prev_blank = idx == 0 || lines[idx - 1].trim().is_empty();
            let next_blank = idx + 1 >= lines.len() || lines[idx + 1].trim().is_empty();
            if prev_blank || next_blank {
                continue;
            }
        }
        if let Some(&cnt) = freq.get(t) {
            if cnt >= 3 {
                continue;
            }
        }
        filtered.push(t.to_string());
    }

    // 3. 마크다운 구조 보존 Reflow (표·블록 수식·코드블록은 원형 보존)
    let mut blocks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_display_math = false;
    let mut math_buf: Vec<String> = Vec::new();
    let mut table_buf: Vec<String> = Vec::new();

    for line in filtered {
        let t = line.trim();

        // 블록 수식 ($$ ... $$) 원형 보존
        if in_display_math {
            math_buf.push(t.to_string());
            if t == "$$" || (t.ends_with("$$") && t.len() > 2) {
                blocks.push(math_buf.join("\n"));
                math_buf.clear();
                in_display_math = false;
            }
            continue;
        }
        if t == "$$" || (t.starts_with("$$") && !t[2..].contains("$$")) {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
            if !table_buf.is_empty() {
                blocks.push(table_buf.join("\n"));
                table_buf.clear();
            }
            in_display_math = true;
            math_buf.push(t.to_string());
            continue;
        }

        // Markdown 표 행 연속 블록 보존
        let is_table_row = t.starts_with('|') && t.contains('|');
        if is_table_row {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
            table_buf.push(t.to_string());
            continue;
        } else if !table_buf.is_empty() {
            blocks.push(table_buf.join("\n"));
            table_buf.clear();
        }

        if t.is_empty() {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
            continue;
        }

        let is_md_heading = t.starts_with('#');
        let is_chapter_line = !is_md_heading && RE_CHAPTER_HEADING.is_match(t) && t.chars().count() <= 60;
        let is_hr = RE_MD_HR.is_match(t);
        let is_quote_block = t.starts_with('>');
        let is_list_item = t.starts_with("- ") || t.starts_with("* ");
        let is_single_line_display_math = t.starts_with("$$") && t.ends_with("$$") && t.len() > 4;
        let starts_dialogue = t.starts_with('"')
            || t.starts_with('“')
            || t.starts_with('\'')
            || t.starts_with('‘')
            || t.starts_with('[')
            || t.starts_with('【');

        if is_md_heading
            || is_chapter_line
            || is_hr
            || is_quote_block
            || is_list_item
            || is_single_line_display_math
        {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
            if is_chapter_line {
                blocks.push(format!("## {}", t));
            } else {
                blocks.push(t.to_string());
            }
            continue;
        }

        if cur.is_empty() {
            cur.push_str(t);
        } else if starts_dialogue
            || cur.ends_with(['.', '?', '!', '"', '”', '…', '」', '』'])
            || cur.chars().count() > 80
        {
            blocks.push(std::mem::take(&mut cur));
            cur.push_str(t);
        } else {
            // 하이픈으로 끝나는 영문 줄바꿈 결합
            if cur.ends_with('-')
                && cur
                    .chars()
                    .rev()
                    .nth(1)
                    .map_or(false, |c| c.is_ascii_alphabetic())
                && t.chars().next().map_or(false, |c| c.is_ascii_alphabetic())
            {
                cur.pop();
                cur.push_str(t);
            } else {
                cur.push(' ');
                cur.push_str(t);
            }
        }
    }
    if !cur.is_empty() {
        blocks.push(cur);
    }
    if !math_buf.is_empty() {
        blocks.push(math_buf.join("\n"));
    }
    if !table_buf.is_empty() {
        blocks.push(table_buf.join("\n"));
    }

    RE_MULTI_BLANK
        .replace_all(&blocks.join("\n\n"), "\n\n")
        .trim()
        .to_string()
}

/// 정규화 Markdown 문서를 헤딩(`#`, `##`) 또는 장 제목 패턴(`제1장`, `1화`, `Chapter 1`) 기준으로 챕터 분할
pub fn split_markdown_into_chapters(md: &str, default_title: &str) -> Vec<(String, String)> {
    let normalized = md.replace("\r\n", "\n").replace('\r', "\n");
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut current_title: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    for raw_line in normalized.lines() {
        let trimmed = raw_line.trim();
        let heading_title = if let Some(caps) = RE_MD_HEADING.captures(trimmed) {
            let level = caps.get(1).map(|m| m.as_str().len()).unwrap_or(1);
            let title_text = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            if level <= 2 && !title_text.is_empty() {
                Some(title_text.to_string())
            } else {
                None
            }
        } else if RE_CHAPTER_HEADING.is_match(trimmed) && trimmed.chars().count() <= 60 {
            Some(trimmed.to_string())
        } else {
            None
        };

        if let Some(new_title) = heading_title {
            let prev_body = current_lines.join("\n").trim().to_string();
            if !prev_body.is_empty() {
                sections.push((
                    current_title
                        .take()
                        .unwrap_or_else(|| default_title.to_string()),
                    std::mem::take(&mut current_lines),
                ));
            } else {
                current_lines.clear();
            }
            current_title = Some(new_title);
        } else {
            current_lines.push(raw_line.to_string());
        }
    }

    let tail_body = current_lines.join("\n").trim().to_string();
    if !tail_body.is_empty() {
        sections.push((
            current_title.unwrap_or_else(|| default_title.to_string()),
            current_lines,
        ));
    }

    let result: Vec<(String, String)> = sections
        .into_iter()
        .map(|(title, lines)| {
            let body = RE_MULTI_BLANK
                .replace_all(&lines.join("\n"), "\n\n")
                .trim()
                .to_string();
            (title, body)
        })
        .filter(|(_, body)| !body.is_empty())
        .collect();

    if result.is_empty() {
        vec![(default_title.to_string(), normalized.trim().to_string())]
    } else {
        result
    }
}

/// 책 전체를 단일 정규화 Markdown(`.md`) 문서로 조합
pub fn assemble_book_markdown(title: &str, author: &str, chapters: &[(String, String)]) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", title.trim()));
    if !author.trim().is_empty() && author.trim() != "작자 미상" {
        out.push_str(&format!("> 저자: {}\n\n", author.trim()));
    }
    for (ch_title, ch_md) in chapters {
        out.push_str(&format!("## {}\n\n", ch_title.trim()));
        out.push_str(ch_md.trim());
        out.push_str("\n\n");
    }
    out.trim().to_string()
}

/// XHTML → 정규화 Markdown 변환 (`h1/h2/h3`→`#/##/###`, `<hr>`→`---`, `<blockquote>`→`> `, `<img alt="LaTeX">` 보존)
pub fn strip_xhtml_to_markdown(
    xhtml: &str,
    exclude_tables: bool,
    strip_footnotes: bool,
) -> (Option<String>, String) {
    let mut reader = Reader::from_str(xhtml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut title: Option<String> = None;
    let mut in_title_tag = false;
    let mut in_heading_level: u8 = 0;
    let mut in_blockquote = false;
    let mut skip_depth = 0usize;
    let mut in_sup = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if matches!(tag.as_str(), "script" | "style") {
                    skip_depth += 1;
                } else if exclude_tables && tag == "table" {
                    skip_depth += 1;
                } else if strip_footnotes && tag == "sup" {
                    in_sup = true;
                } else if skip_depth == 0 {
                    match tag.as_str() {
                        "title" => in_title_tag = true,
                        "h1" => {
                            in_heading_level = 1;
                            out.push_str("\n\n# ");
                        }
                        "h2" => {
                            in_heading_level = 2;
                            out.push_str("\n\n## ");
                        }
                        "h3" => {
                            in_heading_level = 3;
                            out.push_str("\n\n### ");
                        }
                        "blockquote" => {
                            in_blockquote = true;
                            out.push_str("\n\n> ");
                        }
                        "p" | "div" => {
                            out.push_str(if in_blockquote { "\n> " } else { "\n\n" });
                        }
                        "li" => {
                            out.push_str("\n- ");
                        }
                        "br" => out.push('\n'),
                        "hr" => out.push_str("\n\n---\n\n"),
                        _ => {}
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if skip_depth == 0 {
                    if tag == "img" {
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
                    } else if tag == "br" {
                        out.push('\n');
                    } else if tag == "hr" {
                        out.push_str("\n\n---\n\n");
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if matches!(tag.as_str(), "script" | "style") || (exclude_tables && tag == "table")
                {
                    skip_depth = skip_depth.saturating_sub(1);
                } else if strip_footnotes && tag == "sup" {
                    in_sup = false;
                } else if skip_depth == 0 {
                    match tag.as_str() {
                        "title" => in_title_tag = false,
                        "h1" | "h2" | "h3" => {
                            in_heading_level = 0;
                            out.push_str("\n\n");
                        }
                        "blockquote" => {
                            in_blockquote = false;
                            out.push_str("\n\n");
                        }
                        "p" | "div" | "li" => out.push('\n'),
                        _ => {}
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if skip_depth == 0 && !in_sup {
                    let s = t.unescape().unwrap_or_default();
                    let trimmed = s.trim();
                    if in_title_tag {
                        if title.is_none() && !trimmed.is_empty() {
                            title = Some(trimmed.to_string());
                        }
                    } else if !trimmed.is_empty() {
                        if in_heading_level > 0 && title.is_none() {
                            title = Some(trimmed.to_string());
                        }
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
        RE_MD_FOOTNOTE.replace_all(&out, "").into_owned()
    } else {
        out
    };
    let compact = RE_MULTI_BLANK
        .replace_all(&cleaned, "\n\n")
        .trim()
        .to_string();
    (title, compact)
}

fn percent_decode_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Ok(h1), Ok(h2)) = (
                std::str::from_utf8(&bytes[i + 1..i + 2])
                    .map_err(|_| ())
                    .and_then(|s| u8::from_str_radix(s, 16).map_err(|_| ())),
                std::str::from_utf8(&bytes[i + 2..i + 3])
                    .map_err(|_| ())
                    .and_then(|s| u8::from_str_radix(s, 16).map_err(|_| ())),
            ) {
                out.push((h1 << 4) | h2);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn resolve_relative_zip_path(base_dir: &str, href: &str) -> String {
    let clean_href = percent_decode_path(href.split('#').next().unwrap_or(href));
    if base_dir.is_empty() {
        clean_href.trim_start_matches('/').to_string()
    } else {
        let joined = format!("{}/{}", base_dir.trim_end_matches('/'), clean_href);
        let mut parts: Vec<&str> = Vec::new();
        for seg in joined.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                other => parts.push(other),
            }
        }
        parts.join("/")
    }
}

/// EPUB `META-INF/container.xml` → `content.opf` `<spine>` 실제 읽기 순서 + 제목/저자 메타데이터 추출
pub fn resolve_epub_spine_and_meta(
    archive: &mut zip::ZipArchive<std::fs::File>,
) -> (Option<String>, Option<String>, Vec<String>) {
    // 1. META-INF/container.xml에서 OPF 경로 추출
    let opf_path = {
        let Ok(mut f) = archive.by_name("META-INF/container.xml") else {
            return (None, None, Vec::new());
        };
        let mut xml = String::new();
        if f.read_to_string(&mut xml).is_err() {
            return (None, None, Vec::new());
        }
        extract_opf_path_from_container(&xml)
    };

    let Some(opf_rel) = opf_path else {
        return (None, None, Vec::new());
    };

    // 2. OPF 파일 파싱
    let opf_xml = {
        let Ok(mut f) = archive.by_name(&opf_rel) else {
            return (None, None, Vec::new());
        };
        let mut xml = String::new();
        if f.read_to_string(&mut xml).is_err() {
            return (None, None, Vec::new());
        }
        xml
    };

    let base_dir = Path::new(&opf_rel)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("");
    parse_opf_spine_and_meta(&opf_xml, base_dir)
}

pub fn extract_opf_path_from_container(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"rootfile" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"full-path" {
                            let val = String::from_utf8_lossy(&attr.value).trim().to_string();
                            if !val.is_empty() {
                                return Some(val);
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

pub fn parse_opf_spine_and_meta(
    opf_xml: &str,
    base_dir: &str,
) -> (Option<String>, Option<String>, Vec<String>) {
    let mut reader = Reader::from_str(opf_xml);
    let mut buf = Vec::new();
    let mut title: Option<String> = None;
    let mut author: Option<String> = None;
    let mut in_title = false;
    let mut in_creator = false;
    let mut manifest: HashMap<String, (String, String)> = HashMap::new();
    let mut spine_ids: Vec<String> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if name == "title" {
                    in_title = true;
                } else if name == "creator" {
                    in_creator = true;
                } else if name == "item" {
                    record_manifest_item(&e, &mut manifest);
                } else if name == "itemref" {
                    record_spine_itemref(&e, &mut spine_ids);
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if name == "item" {
                    record_manifest_item(&e, &mut manifest);
                } else if name == "itemref" {
                    record_spine_itemref(&e, &mut spine_ids);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if name == "title" {
                    in_title = false;
                } else if name == "creator" {
                    in_creator = false;
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.unescape().unwrap_or_default().trim().to_string();
                if !s.is_empty() {
                    if in_title && title.is_none() {
                        title = Some(s);
                    } else if in_creator && author.is_none() {
                        author = Some(s);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let mut ordered_paths = Vec::new();
    for idref in spine_ids {
        if let Some((href, media)) = manifest.get(&idref) {
            let lower_href = href.to_lowercase();
            let is_doc = media.contains("xhtml")
                || media.contains("html")
                || lower_href.ends_with(".xhtml")
                || lower_href.ends_with(".html")
                || lower_href.ends_with(".htm");
            if is_doc && !lower_href.contains("nav.") {
                ordered_paths.push(resolve_relative_zip_path(base_dir, href));
            }
        }
    }
    (title, author, ordered_paths)
}

fn record_manifest_item(
    e: &quick_xml::events::BytesStart<'_>,
    manifest: &mut HashMap<String, (String, String)>,
) {
    let mut id = String::new();
    let mut href = String::new();
    let mut media = String::new();
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"id" => id = String::from_utf8_lossy(&attr.value).to_string(),
            b"href" => href = String::from_utf8_lossy(&attr.value).to_string(),
            b"media-type" => media = String::from_utf8_lossy(&attr.value).to_lowercase(),
            _ => {}
        }
    }
    if !id.is_empty() && !href.is_empty() {
        manifest.insert(id, (href, media));
    }
}

fn record_spine_itemref(e: &quick_xml::events::BytesStart<'_>, spine_ids: &mut Vec<String>) {
    let mut idref = String::new();
    let mut linear = true;
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"idref" => idref = String::from_utf8_lossy(&attr.value).to_string(),
            b"linear" => {
                let v = String::from_utf8_lossy(&attr.value);
                if v.eq_ignore_ascii_case("no") {
                    linear = false;
                }
            }
            _ => {}
        }
    }
    if linear && !idref.is_empty() {
        spine_ids.push(idref);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_pdf_page_numbers_headers_and_splits_chapters() {
        let raw_pdf_md = r#"
어둠의 연대기
- 1 -

제1장 여명의 시작

차가운 바람이 성벽을
스치고 지나갔다.

"누구냐!"

어둠의 연대기
2 / 120

제2장 비밀의 문

어둠의 연대기
Page 3

낡은 열쇠가 자물쇠 안에서 천천히 돌아갔다.
"#;
        let cleaned = clean_pdf_markdown(raw_pdf_md);
        assert!(!cleaned.contains("어둠의 연대기"));
        assert!(!cleaned.contains("- 1 -"));
        assert!(!cleaned.contains("2 / 120"));
        assert!(!cleaned.contains("Page 3"));
        assert!(cleaned.contains("차가운 바람이 성벽을 스치고 지나갔다."));

        let chapters = split_markdown_into_chapters(&cleaned, "본문");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].0, "제1장 여명의 시작");
        assert_eq!(chapters[1].0, "제2장 비밀의 문");
        assert!(chapters[0].1.contains("\"누구냐!\""));
    }

    #[test]
    fn parses_epub_opf_spine_order_and_metadata() {
        let opf = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>별빛 연대기</dc:title>
    <dc:creator>홍길동</dc:creator>
  </metadata>
  <manifest>
    <item id="ch2" href="Text/z_intro.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch1" href="Text/a_ending.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="ch2"/>
    <itemref idref="ch1"/>
  </spine>
</package>"#;
        let (title, author, spine) = parse_opf_spine_and_meta(opf, "OEBPS");
        assert_eq!(title.as_deref(), Some("별빛 연대기"));
        assert_eq!(author.as_deref(), Some("홍길동"));
        assert_eq!(
            spine,
            vec!["OEBPS/Text/z_intro.xhtml", "OEBPS/Text/a_ending.xhtml"]
        );
    }

    #[test]
    fn converts_xhtml_to_markdown_and_strips_for_speech() {
        let xhtml = r#"<html><body><h1>제1장</h1><p>안녕<sup>1</sup> <b>세상</b></p><hr/><blockquote>"조용히 해."</blockquote><table><tr><td>표</td></tr></table></body></html>"#;
        let (title, md) = strip_xhtml_to_markdown(xhtml, true, true);
        assert_eq!(title.as_deref(), Some("제1장"));
        assert!(md.contains("# 제1장"));
        assert!(md.contains("---"));
        assert!(md.contains("> \"조용히 해.\""));
        assert!(!md.contains("표"));

        let speech = markdown_to_speech_plain_text(&md);
        assert!(!speech.contains('#'));
        assert!(!speech.contains('>'));
        assert!(speech.contains("__SCENE_PAUSE_1500MS__"));
        assert!(speech.contains("\"조용히 해.\""));
    }

    #[test]
    fn detects_dominant_language_across_scripts() {
        assert_eq!(detect_dominant_language("오늘 밤 하늘에 별이 가득하다."), "ko");
        assert_eq!(detect_dominant_language("The cold wind blew across the ancient ridge."), "en");
        assert_eq!(detect_dominant_language("静かな夜に星が降ってくる物語です。"), "ja");
        assert_eq!(detect_dominant_language("这是一个关于星辰与古老钟楼的传奇故事。"), "zh");
    }

    #[test]
    fn preserves_display_math_tables_and_image_descriptions_for_speech() {
        let md = r#"
## 수식과 표

**강조**와 $\sum_{i=1}^{n} x_i$ 식이 있다.

$$
\int_{0}^{\infty} e^{-x} dx = 1
$$

> [그림 설명] 연도별 매출 증가를 보여주는 막대 그래프

| 연도 | 매출 |
| --- | --- |
| 2025 | 100억 |
"#;
        let cleaned = clean_pdf_markdown(md);
        assert!(cleaned.contains("$$"), "cleaned: {}", cleaned);
        assert!(cleaned.contains("| 연도 | 매출 |"), "cleaned: {}", cleaned);

        let speech = markdown_to_speech_plain_text(&cleaned);
        assert!(speech.contains(r"$\sum_{i=1}^{n} x_i$"), "math underscores lost: {}", speech);
        assert!(speech.contains(r"$$\int_{0}^{\infty} e^{-x} dx = 1$$"), "display math broken: {}", speech);
        assert!(speech.contains("[그림 설명] 연도별 매출 증가를 보여주는 막대 그래프"), "image caption lost: {}", speech);
        assert!(speech.contains("2025, 100억"), "table row broken: {}", speech);
        assert!(!speech.contains("---"), "table divider leaked: {}", speech);
        assert!(!speech.contains("**"), "bold markers leaked: {}", speech);
    }
}
