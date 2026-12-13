use crate::llm_client::{strip_thinking_blocks, LlamaHttpClient};
use crate::markdown_pipeline::{
    assemble_book_markdown, clean_pdf_markdown, markdown_to_speech_plain_text,
    split_markdown_into_chapters,
};
use crate::{apply_webnovel_preset, is_front_or_back_matter, ImportOptions, ParsedBook, ParsedChapter};
use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use unpdf::parser::raster::{PageRegion, RasterGaps, RasterOptions, RasteredPage};
use unpdf::parser::PdfParser;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PdfVisionProtocol {
    SuryaOcr25,
    MinerU25Pro,
    ChandraOcr2,
    GraniteDocling,
    ExternalOpenAi,
    GeminiFlash,
}

impl PdfVisionProtocol {
    pub fn from_backend_str(backend: &str) -> Self {
        match backend {
            "llama_vlm_surya" => Self::SuryaOcr25,
            "llama_vlm_mineru" => Self::MinerU25Pro,
            "llama_vlm_chandra" => Self::ChandraOcr2,
            "llama_vlm_docling" => Self::GraniteDocling,
            "gemini_flash_api" => Self::GeminiFlash,
            _ => Self::ExternalOpenAi,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfInspectInfo {
    pub file_name: String,
    pub page_count: u32,
    pub total_text_chars: usize,
    pub avg_chars_per_page: usize,
    pub is_scanned: bool,
    pub embedded_image_count: usize,
    pub detected_table_count: usize,
    pub recommended_mode: String, // "fast_text" | "hybrid_vision" | "vision_required"
    pub recommended_model_id: String,
    pub summary_ko: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfMarkdownMetrics {
    pub total_chars: usize,
    pub math_formula_count: usize,
    pub table_row_count: usize,
    pub image_desc_count: usize,
    pub heading_count: usize,
}

#[derive(Debug, Clone)]
pub struct RenderedPdfPage {
    pub page_num: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RenderedPdfPage {
    pub fn to_png_base64(&self) -> String {
        rgba_to_png_base64(self.width, self.height, &self.rgba)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalVisionConfig {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model_name: Option<String>,
}

/// PDF 파일의 페이지 수, 텍스트 밀도, 스캔 여부, 이미지/표 존재 여부를 초고속 진단
pub fn inspect_pdf_file(path: &Path) -> Result<PdfInspectInfo> {
    let doc = unpdf::parse_file(path).map_err(|e| anyhow::anyhow!("PDF 점검 실패: {}", e))?;
    let page_count = doc.page_count().max(1);
    let plain = doc.plain_text();
    let total_text_chars = plain.chars().filter(|c| !c.is_whitespace()).count();
    let avg_chars_per_page = total_text_chars / page_count as usize;
    let is_scanned = avg_chars_per_page < 20;

    let mut embedded_image_count = 0usize;
    let mut detected_table_count = 0usize;
    for page in &doc.pages {
        embedded_image_count += page.images.len();
        for blk in &page.elements {
            if matches!(blk, unpdf::Block::Table(_)) {
                detected_table_count += 1;
            }
        }
    }

    let (recommended_mode, recommended_model_id, summary_ko) = if is_scanned {
        (
            "vision_required".to_string(),
            "surya_ocr_25_q8".to_string(),
            format!(
                "스캔(이미지) PDF입니다 (페이지당 평균 {}자). 로컬 비전 OCR AI(Surya 2.5 / MinerU 2.5 Pro / Chandra 2)로 변환해야 합니다.",
                avg_chars_per_page
            ),
        )
    } else if embedded_image_count > 0 || detected_table_count > 0 {
        (
            "hybrid_vision".to_string(),
            "mineru25_pro_12b".to_string(),
            format!(
                "텍스트 PDF({}쪽, 표 {}개·이미지 {}개 감지). 일반 낭독은 내장 고속 unpdf로 1초 완료, 수식·표·그림 설명이 중요하면 MinerU 2.5 Pro / Surya 2.5 정밀 변환을 권장합니다.",
                page_count, detected_table_count, embedded_image_count
            ),
        )
    } else {
        (
            "fast_text".to_string(),
            "unpdf_fast_builtin".to_string(),
            format!(
                "깨끗한 디지털 텍스트 PDF입니다 ({}쪽, 페이지당 평균 {}자). 내장 고속 unpdf로 1초 만에 정확하게 변환됩니다.",
                page_count, avg_chars_per_page
            ),
        )
    };

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("document.pdf")
        .to_string();

    Ok(PdfInspectInfo {
        file_name,
        page_count,
        total_text_chars,
        avg_chars_per_page,
        is_scanned,
        embedded_image_count,
        detected_table_count,
        recommended_mode,
        recommended_model_id,
        summary_ko,
    })
}

/// 페이지 범위 문자열("1-2", "1,3,5-7", "all", "") → 중복 제거된 1-based 오름차순 페이지 목록
pub fn parse_page_range_spec(spec: &str, max_pages: u32) -> Vec<u32> {
    let max_p = max_pages.max(1);
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return (1..=max_p).collect();
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            let start = a.trim().parse::<u32>().unwrap_or(1).clamp(1, max_p);
            let end = b.trim().parse::<u32>().unwrap_or(max_p).clamp(start, max_p);
            for n in start..=end {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        } else if let Ok(n) = p.parse::<u32>() {
            let clamped = n.clamp(1, max_p);
            if !out.contains(&clamped) {
                out.push(clamped);
            }
        }
    }
    if out.is_empty() {
        vec![1]
    } else {
        out.sort_unstable();
        out
    }
}

/// 고속 내장 unpdf로 지정 페이지만 Markdown 추출 (비교 테스트실 베이스라인)
pub fn extract_fast_text_pages_markdown(path: &Path, page_nums: &[u32]) -> Result<String> {
    let doc = unpdf::parse_file(path).map_err(|e| anyhow::anyhow!("PDF 파싱 실패: {}", e))?;
    let mut render_opts =
        unpdf::RenderOptions::new().with_cleanup_preset(unpdf::CleanupPreset::Aggressive);
    if !page_nums.is_empty() && page_nums.len() < doc.page_count() as usize {
        render_opts = render_opts.with_pages(unpdf::PageSelection::Pages(page_nums.to_vec()));
    }
    let rendered = unpdf::render::to_markdown(&doc, &render_opts).unwrap_or_default();
    let cleaned = clean_pdf_markdown(&rendered);
    if cleaned.trim().is_empty() {
        Ok("*(텍스트 레이어가 없는 스캔 페이지입니다 — 비전 OCR AI 모델을 선택해 변환해 주세요)*".into())
    } else {
        Ok(cleaned)
    }
}

/// 순수 Rust `unpdf` raster 피처로 PDF 지정 페이지를 RGBA 비트맵으로 렌더링
pub fn render_pdf_pages_subset(
    path: &Path,
    page_nums: &[u32],
    dpi: f32,
) -> Result<Vec<RenderedPdfPage>> {
    let parser = PdfParser::open(path).map_err(|e| anyhow::anyhow!("PDF 열기 실패: {}", e))?;
    let safe_dpi = dpi.clamp(72.0, 240.0);
    let mut pages = Vec::with_capacity(page_nums.len());

    for &pnum in page_nums {
        // 초대형 도면 PDF에서 메모리 폭주 방지를 위해 폭 2200px 이하로 DPI 자동 캡핑
        let effective_dpi = if let Ok(sz) = parser.page_size(pnum, PageRegion::Crop) {
            let (pw, ph) = sz.pixels(safe_dpi);
            let max_edge = pw.max(ph);
            if max_edge > 2200 {
                (safe_dpi * (2200.0 / max_edge as f32)).max(72.0)
            } else {
                safe_dpi
            }
        } else {
            safe_dpi
        };

        let opts = RasterOptions {
            dpi: effective_dpi,
            region: PageRegion::Crop,
        };
        let rendered = parser
            .render_page(pnum, &opts)
            .map_err(|e| anyhow::anyhow!("PDF {}페이지 래스터 렌더링 실패: {}", pnum, e))?;

        pages.push(RenderedPdfPage {
            page_num: pnum,
            width: rendered.width,
            height: rendered.height,
            rgba: rendered.rgba,
        });
    }
    Ok(pages)
}

/// RGBA 버퍼를 순수 Rust PNG + Base64로 인코딩 (추가 이미지 크레이트 불필요)
pub fn rgba_to_png_base64(width: u32, height: u32, rgba: &[u8]) -> String {
    let rp = RasteredPage {
        width,
        height,
        rgba: rgba.to_vec(),
        gaps: RasterGaps::default(),
        substituted_text_runs: 0,
    };
    let png_bytes = rp.to_png();
    B64_STD.encode(&png_bytes)
}

/// 순수 Rust 양선형(Bilinear) RGBA 리사이즈 (MinerU 2.5 1036×1036 전역 레이아웃용)
pub fn resize_rgba_bilinear(
    src_w: u32,
    src_h: u32,
    src: &[u8],
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Vec::new();
    }
    if src_w == dst_w && src_h == dst_h {
        return src.to_vec();
    }
    let mut dst = vec![255u8; (dst_w as usize) * (dst_h as usize) * 4];
    let sx_scale = (src_w as f32) / (dst_w as f32);
    let sy_scale = (src_h as f32) / (dst_h as f32);

    for dy in 0..dst_h {
        let fy = ((dy as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let wy = fy - y0 as f32;

        for dx in 0..dst_w {
            let fx = ((dx as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let wx = fx - x0 as f32;

            let i00 = ((y0 * src_w + x0) as usize) * 4;
            let i10 = ((y0 * src_w + x1) as usize) * 4;
            let i01 = ((y1 * src_w + x0) as usize) * 4;
            let i11 = ((y1 * src_w + x1) as usize) * 4;
            let o = ((dy * dst_w + dx) as usize) * 4;

            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                dst[o + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

/// 정규화 좌표 `[0.0..1.0]` 기준 RGBA 영역 크롭 (+ 소폭 패딩)
pub fn crop_rgba_normalized(
    width: u32,
    height: u32,
    rgba: &[u8],
    bbox: [f32; 4],
    pad_px: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if width == 0 || height == 0 {
        return None;
    }
    let x0 = ((bbox[0].clamp(0.0, 1.0) * width as f32).floor() as u32).saturating_sub(pad_px);
    let y0 = ((bbox[1].clamp(0.0, 1.0) * height as f32).floor() as u32).saturating_sub(pad_px);
    let x1 = (((bbox[2].clamp(0.0, 1.0) * width as f32).ceil() as u32) + pad_px).min(width);
    let y1 = (((bbox[3].clamp(0.0, 1.0) * height as f32).ceil() as u32) + pad_px).min(height);
    if x1 <= x0 + 4 || y1 <= y0 + 4 {
        return None;
    }
    let cw = x1 - x0;
    let ch = y1 - y0;
    let mut out = vec![255u8; (cw as usize) * (ch as usize) * 4];
    for row in 0..ch {
        let src_start = (((y0 + row) * width + x0) as usize) * 4;
        let src_end = src_start + (cw as usize) * 4;
        let dst_start = (row * cw) as usize * 4;
        if src_end <= rgba.len() {
            out[dst_start..dst_start + (cw as usize) * 4].copy_from_slice(&rgba[src_start..src_end]);
        }
    }
    Some((cw, ch, out))
}

// ============================================================================
// 공식 학습 계약 프롬프트 (Surya 2.5 / Chandra 2 / MinerU 2.5 Pro / Granite-Docling)
// ============================================================================

/// Surya 2.5 공식 `HIGH_ACCURACY_BBOX_PROMPT` (datalab-to/surya/surya/inference/prompts.py)
pub const SURYA_25_FULL_PAGE_PROMPT: &str =
    "OCR this image to HTML. Each block is a div with data-label and data-bbox (x0 y0 x1 y1, normalized 0-1000).";

/// Chandra OCR 2 공식 `OCR_LAYOUT_PROMPT` (datalab-to/chandra/chandra/prompts.py)
pub const CHANDRA_2_OCR_LAYOUT_PROMPT: &str = r#"OCR this image to HTML, arranged as layout blocks. Each layout block should be a div with the data-bbox attribute representing the bounding box of the block in x0 y0 x1 y1 format. Bboxes are normalized 0-1000. The data-label attribute is the label for the block.
Use the following labels:
- Caption
- Footnote
- Equation-Block
- List-Group
- Page-Header
- Page-Footer
- Image
- Section-Header
- Table
- Text
- Complex-Block
- Code-Block
- Form
- Table-Of-Contents
- Figure
- Chemical-Block
- Diagram
- Bibliography
- Blank-Page
Only use these tags ['math', 'br', 'i', 'b', 'u', 'del', 'sup', 'sub', 'table', 'tr', 'td', 'p', 'th', 'div', 'pre', 'h1', 'h2', 'h3', 'h4', 'h5', 'ul', 'ol', 'li', 'input', 'a', 'span', 'img', 'hr', 'tbody', 'small', 'caption', 'strong', 'thead', 'big', 'code', 'chem'], and these attributes ['class', 'colspan', 'rowspan', 'display', 'checked', 'type', 'border', 'value', 'style', 'href', 'alt', 'align', 'data-bbox', 'data-label'].
Guidelines:
* Inline math: Surround math with <math>...</math> tags. Math expressions should be rendered in KaTeX-compatible LaTeX. Use display for block math.
* Tables: Use colspan and rowspan attributes to match table structure.
* Formatting: Maintain consistent formatting with the image, including spacing, indentation, subscripts/superscripts, and special characters.
* Images: Include a description of any images in the alt attribute of an <img> tag. Do not fill out the src property. Describe in detail inside the div tag. Also convert charts to high fidelity data, and convert diagrams to mermaid.
* Forms: Mark checkboxes and radio buttons properly.
* Text: join lines together properly into paragraphs using <p>...</p> tags. Use <br> tags for line breaks within paragraphs, but only when absolutely necessary to maintain meaning.
* Chemistry: Use <chem>...</chem> tags for chemical formulas with reactive SMILES.
* Lists: Preserve indents and proper list markers.
* Use the simplest possible HTML structure that accurately represents the content of the block.
* Make sure the text is accurate and easy for a human to read and interpret. Reading order should be correct and natural."#;

/// IBM Granite-Docling 258M 공식 프롬프트
pub const GRANITE_DOCLING_PROMPT: &str = "Convert this page to docling.";

/// MinerU 2.5 Pro 공식 2단계 프롬프트 (opendatalab/mineru-vl-utils)
pub const MINERU_SYSTEM_PROMPT: &str = "You are a helpful assistant.";
pub const MINERU_LAYOUT_PROMPT: &str = "\nLayout Detection:";
pub const MINERU_TEXT_PROMPT: &str = "\nText Recognition:";
pub const MINERU_TABLE_PROMPT: &str = "\nTable Recognition:";
pub const MINERU_FORMULA_PROMPT: &str = "\nFormula Recognition:";
pub const MINERU_IMAGE_PROMPT: &str = "\nImage Analysis:";

/// 범용 외부/클라우드 Vision LLM (Gemini Flash / OpenAI 호환 서버) PDF→MD 프롬프트
pub fn general_vision_markdown_prompt(include_image_descriptions: bool) -> String {
    let img_rule = if include_image_descriptions {
        "- 그림·도표·그래프·삽화가 있으면 오디오북 청취자가 이해할 수 있도록 핵심 내용을 `> [그림 설명] ...` 인용 블록으로 간결하고 정확하게 서술하세요."
    } else {
        "- 장식성 이미지는 생략하고 본문 텍스트·표·수식만 충실히 추출하세요."
    };
    format!(
        "이 문서 페이지를 정확하고 읽기 쉬운 표준 Markdown(.md)으로 변환해 주세요.\n\
         규칙:\n\
         - 페이지 머리글·바닥글·페이지 번호는 제외하세요.\n\
         - 다단 레이아웃은 사람의 자연스러운 읽기 순서대로 이어 주세요.\n\
         - 제목은 `#`, `##`, `###` 마크다운 헤딩을 사용하세요.\n\
         - 인라인 수식은 `$...$`, 독립 블록 수식은 `$$...$$` LaTeX 문법으로 정확히 복원하세요.\n\
         - 표는 표준 Markdown 파이프 표(`| ... |`)로 복원하세요.\n\
         {}\n\
         - 원문 언어를 바꾸거나 요약·생략하지 말고 본문 내용 그대로 Markdown만 출력하세요 (코드 펜스 ```markdown 감싸기 금지).",
        img_rule
    )
}

// ============================================================================
// 출력 포맷 → 표준 Markdown(.md) 파서 (4대 생태계 전부 순수 Rust 지원)
// ============================================================================

static RE_SURYA_COMPACT_HDR: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"<\|([A-Za-z][A-Za-z0-9_-]*)\|><\|(\d+)\|><\|(\d+)\|><\|(\d+)\|><\|(\d+)\|>").unwrap()
});
static RE_DIV_LAYOUT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<div\b[^>]*data-label=["']([^"']+)["'][^>]*>(.*?)</div>"#).unwrap()
});
static RE_MATH_BLOCK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<math\b[^>]*display=["']block["'][^>]*>(.*?)</math>"#).unwrap()
});
static RE_MATH_INLINE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<math\b[^>]*>(.*?)</math>").unwrap());
static RE_HTML_TABLE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<table\b[^>]*>(.*?)</table>").unwrap());
static RE_HTML_IMG_ALT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?is)<img\b[^>]*alt=["']([^"']+)["'][^>]*/?>"#).unwrap());
static RE_HTML_HEADING: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<h([1-6])\b[^>]*>(.*?)</h[1-6]>").unwrap());
static RE_HTML_LI: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
static RE_HTML_P: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<p\b[^>]*>(.*?)</p>").unwrap());
static RE_HTML_PRE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<pre\b[^>]*>(.*?)</pre>").unwrap());
static RE_HTML_BR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
static RE_ANY_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());
static RE_SPECIAL_TOKEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"<\|[^|]+\|>").unwrap());
static RE_MULTI_BLANK_V: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());

fn decode_html_entities_simple(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// HTML `<table>...</table>` (Surya 2.5의 닫는 태그 생략 & `data-kind="ghost"` 포함) → 표준 Markdown 표
pub fn html_table_inner_to_markdown(inner: &str) -> String {
    static RE_TR_SPLIT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<tr\b[^>]*>").unwrap());
    static RE_CELL_SPLIT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<t[hd]\b([^>]*)>").unwrap());

    let mut rows: Vec<Vec<String>> = Vec::new();
    for raw_row in RE_TR_SPLIT.split(inner).skip(1) {
        let row_body = raw_row.split("</tr>").next().unwrap_or(raw_row);
        let mut cells = Vec::new();
        let matches: Vec<_> = RE_CELL_SPLIT.captures_iter(row_body).collect();
        for (i, cap) in matches.iter().enumerate() {
            let full = cap.get(0).unwrap();
            let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if attrs.contains("ghost") {
                cells.push(String::new());
                continue;
            }
            let start = full.end();
            let end = matches
                .get(i + 1)
                .map(|next| next.get(0).unwrap().start())
                .unwrap_or(row_body.len());
            let cell_raw = &row_body[start..end];
            let cell_clean = cell_raw
                .replace("</td>", "")
                .replace("</th>", "")
                .replace("</tr>", "");
            let cell_math = convert_math_tags_inline(&cell_clean);
            let cell_txt = decode_html_entities_simple(&RE_ANY_TAG.replace_all(&cell_math, " "));
            let normalized = cell_txt
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace('|', "\\|");
            cells.push(normalized);
        }
        if !cells.is_empty() && cells.iter().any(|c| !c.is_empty()) {
            rows.push(cells);
        }
    }

    if rows.is_empty() {
        return String::new();
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    let mut md = String::new();
    for (r_idx, row) in rows.iter().enumerate() {
        md.push('|');
        for c in 0..cols {
            let val = row.get(c).map(|s| s.as_str()).unwrap_or("");
            md.push(' ');
            md.push_str(val);
            md.push_str(" |");
        }
        md.push('\n');
        if r_idx == 0 {
            md.push('|');
            for _ in 0..cols {
                md.push_str(" --- |");
            }
            md.push('\n');
        }
    }
    md
}

fn convert_math_tags_inline(html: &str) -> String {
    let step1 = RE_MATH_BLOCK.replace_all(html, |caps: &regex::Captures| {
        let expr = decode_html_entities_simple(caps.get(1).map(|m| m.as_str()).unwrap_or("")).trim().to_string();
        if expr.is_empty() {
            String::new()
        } else {
            format!("\n\n$$\n{}\n$$\n\n", expr)
        }
    });
    RE_MATH_INLINE
        .replace_all(&step1, |caps: &regex::Captures| {
            let expr = decode_html_entities_simple(caps.get(1).map(|m| m.as_str()).unwrap_or("")).trim().to_string();
            if expr.is_empty() {
                String::new()
            } else {
                format!("${}$", expr)
            }
        })
        .into_owned()
}

/// HTML 블록 조각 → 정제 Markdown
pub fn html_fragment_to_markdown(html: &str, include_image_descriptions: bool) -> String {
    let mut s = convert_math_tags_inline(html);

    // 1. 표 변환
    s = RE_HTML_TABLE
        .replace_all(&s, |caps: &regex::Captures| {
            let tbl = html_table_inner_to_markdown(caps.get(1).map(|m| m.as_str()).unwrap_or(""));
            if tbl.is_empty() {
                String::new()
            } else {
                format!("\n\n{}\n\n", tbl.trim())
            }
        })
        .into_owned();

    // 2. 이미지 alt 설명 처리
    s = RE_HTML_IMG_ALT
        .replace_all(&s, |caps: &regex::Captures| {
            let alt = decode_html_entities_simple(caps.get(1).map(|m| m.as_str()).unwrap_or(""))
                .trim()
                .to_string();
            if include_image_descriptions && !alt.is_empty() {
                format!("\n\n> [그림 설명] {}\n\n", alt)
            } else {
                String::new()
            }
        })
        .into_owned();

    // 3. 코드 블록 / 헤딩 / 목록 / 문단
    s = RE_HTML_PRE
        .replace_all(&s, |caps: &regex::Captures| {
            let inner = decode_html_entities_simple(&RE_ANY_TAG.replace_all(
                caps.get(1).map(|m| m.as_str()).unwrap_or(""),
                "",
            ));
            format!("\n\n```\n{}\n```\n\n", inner.trim())
        })
        .into_owned();

    s = RE_HTML_HEADING
        .replace_all(&s, |caps: &regex::Captures| {
            let lvl = caps
                .get(1)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(2)
                .clamp(1, 6);
            let txt = decode_html_entities_simple(&RE_ANY_TAG.replace_all(
                caps.get(2).map(|m| m.as_str()).unwrap_or(""),
                "",
            ));
            let t = txt.trim();
            if t.is_empty() {
                String::new()
            } else {
                format!("\n\n{} {}\n\n", "#".repeat(lvl), t)
            }
        })
        .into_owned();

    s = RE_HTML_LI
        .replace_all(&s, |caps: &regex::Captures| {
            let txt = decode_html_entities_simple(&RE_ANY_TAG.replace_all(
                caps.get(1).map(|m| m.as_str()).unwrap_or(""),
                "",
            ));
            let t = txt.trim();
            if t.is_empty() {
                String::new()
            } else {
                format!("\n- {}", t)
            }
        })
        .into_owned();

    s = RE_HTML_BR.replace_all(&s, "\n").into_owned();
    s = RE_HTML_P
        .replace_all(&s, |caps: &regex::Captures| {
            let txt = decode_html_entities_simple(&RE_ANY_TAG.replace_all(
                caps.get(1).map(|m| m.as_str()).unwrap_or(""),
                "",
            ));
            let t = txt.trim();
            if t.is_empty() {
                String::new()
            } else {
                format!("\n\n{}\n\n", t)
            }
        })
        .into_owned();

    let stripped = RE_ANY_TAG.replace_all(&s, "");
    let cleaned = decode_html_entities_simple(&RE_SPECIAL_TOKEN.replace_all(&stripped, ""));
    RE_MULTI_BLANK_V
        .replace_all(&cleaned, "\n\n")
        .trim()
        .to_string()
}

fn is_header_footer_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    matches!(
        l.as_str(),
        "page-header"
            | "pageheader"
            | "page_header"
            | "header"
            | "page-footer"
            | "pagefooter"
            | "page_footer"
            | "footer"
            | "page_number"
            | "pagenumber"
            | "blank-page"
            | "blankpage"
            | "abandon"
    )
}

fn is_visual_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    matches!(l.as_str(), "image" | "figure" | "picture" | "diagram" | "chart")
}

fn is_heading_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    matches!(
        l.as_str(),
        "section-header" | "sectionheader" | "section_header" | "title"
    )
}

/// Surya 2.5 출력(`<|Label|><|x0|>...` 압축 포맷 또는 `<div data-label="...">`) → 정제 Markdown
pub fn convert_surya_output_to_markdown(raw: &str, include_image_descriptions: bool) -> String {
    let text = strip_thinking_blocks(raw);
    let compact_matches: Vec<_> = RE_SURYA_COMPACT_HDR.captures_iter(&text).collect();

    if !compact_matches.is_empty() {
        let mut out_blocks = Vec::new();
        for (i, cap) in compact_matches.iter().enumerate() {
            let label = cap.get(1).map(|m| m.as_str()).unwrap_or("Text");
            let body_start = cap.get(0).unwrap().end();
            let body_end = compact_matches
                .get(i + 1)
                .map(|m| m.get(0).unwrap().start())
                .unwrap_or(text.len());
            let body = text[body_start..body_end].trim();
            if body.is_empty() || is_header_footer_label(label) {
                continue;
            }
            if is_visual_label(label) && !include_image_descriptions {
                continue;
            }
            let md = html_fragment_to_markdown(body, include_image_descriptions);
            if md.is_empty() {
                continue;
            }
            if is_heading_label(label) && !md.starts_with('#') {
                out_blocks.push(format!("## {}", md));
            } else if is_visual_label(label) && !md.starts_with("> [그림 설명]") {
                out_blocks.push(format!("> [그림 설명] {}", md.replace('\n', " ")));
            } else if label.eq_ignore_ascii_case("Equation")
                || label.eq_ignore_ascii_case("Equation-Block")
            {
                if md.contains('$') {
                    out_blocks.push(md);
                } else {
                    out_blocks.push(format!("$$\n{}\n$$", md));
                }
            } else {
                out_blocks.push(md);
            }
        }
        return RE_MULTI_BLANK_V
            .replace_all(&out_blocks.join("\n\n"), "\n\n")
            .trim()
            .to_string();
    }

    convert_chandra_output_to_markdown(&text, include_image_descriptions)
}

/// Chandra OCR 2 출력(`<div data-bbox="..." data-label="...">...</div>`) → 정제 Markdown
pub fn convert_chandra_output_to_markdown(raw: &str, include_image_descriptions: bool) -> String {
    let text = strip_thinking_blocks(raw);
    let mut out_blocks = Vec::new();
    let mut matched_any = false;

    for cap in RE_DIV_LAYOUT.captures_iter(&text) {
        matched_any = true;
        let label = cap.get(1).map(|m| m.as_str()).unwrap_or("Text");
        let inner = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
        if inner.is_empty() || is_header_footer_label(label) {
            continue;
        }
        if is_visual_label(label) && !include_image_descriptions {
            continue;
        }
        let md = html_fragment_to_markdown(inner, include_image_descriptions);
        if md.is_empty() {
            continue;
        }
        if is_heading_label(label) && !md.starts_with('#') {
            out_blocks.push(format!("## {}", md));
        } else if is_visual_label(label) && !md.starts_with("> [그림 설명]") {
            out_blocks.push(format!("> [그림 설명] {}", md.replace('\n', " ")));
        } else if label.eq_ignore_ascii_case("Equation-Block") && !md.contains('$') {
            out_blocks.push(format!("$$\n{}\n$$", md));
        } else {
            out_blocks.push(md);
        }
    }

    if matched_any {
        RE_MULTI_BLANK_V
            .replace_all(&out_blocks.join("\n\n"), "\n\n")
            .trim()
            .to_string()
    } else {
        html_fragment_to_markdown(&text, include_image_descriptions)
    }
}

// ============================================================================
// MinerU 2.5 Pro 2단계 파이프라인 (Layout Detection → Crop → Region Recognition)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct MinerULayoutBlock {
    pub bbox: [f32; 4], // normalized [0.0..1.0]
    pub block_type: String,
    pub angle: u16,
}

static RE_MINERU_BLOCK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"<\|box_start\|>\s*([0-9.]+)\s+([0-9.]+)\s+([0-9.]+)\s+([0-9.]+)\s*<\|box_end\|>\s*<\|ref_start\|>\s*([a-zA-Z0-9_-]+)\s*<\|ref_end\|>",
    )
    .unwrap()
});

/// MinerU 2.5 1단계 `Layout Detection:` 출력에서 바운딩 박스와 블록 유형 파싱
pub fn parse_mineru_layout_blocks(raw: &str) -> Vec<MinerULayoutBlock> {
    let mut blocks = Vec::new();
    for cap in RE_MINERU_BLOCK.captures_iter(raw) {
        let vals: Vec<f32> = (1..=4)
            .filter_map(|i| cap.get(i)?.as_str().parse::<f32>().ok())
            .collect();
        if vals.len() != 4 {
            continue;
        }
        // MinerU2.5는 0..1000 정수 좌표 또는 0.0..1.0 실수 좌표 출력
        let max_v = vals.iter().copied().fold(0.0f32, f32::max);
        let scale = if max_v > 1.5 { 1000.0 } else { 1.0 };
        let x0 = (vals[0] / scale).clamp(0.0, 1.0);
        let y0 = (vals[1] / scale).clamp(0.0, 1.0);
        let x1 = (vals[2] / scale).clamp(0.0, 1.0);
        let y1 = (vals[3] / scale).clamp(0.0, 1.0);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let btype = cap
            .get(5)
            .map(|m| m.as_str().trim().to_lowercase())
            .unwrap_or_else(|| "text".into());
        blocks.push(MinerULayoutBlock {
            bbox: [x0, y0, x1, y1],
            block_type: btype,
            angle: 0,
        });
    }
    blocks
}

/// OTSL 표 마크업(`<fcel>`, `<ecel>`, `<lcel>`, `<ucel>`, `<nl>`) → 표준 Markdown 파이프 표
/// (MinerU 2.5 Pro & IBM Granite-Docling 258M 공용!)
pub fn convert_otsl_to_markdown_table(otsl: &str) -> String {
    static RE_LOC_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"<loc_\d+>").unwrap());
    let cleaned = RE_LOC_TAG.replace_all(otsl, "");
    let cleaned = cleaned
        .replace("<otsl>", "")
        .replace("</otsl>", "")
        .replace("<ched>", "<fcel>")
        .replace("<rhed>", "<fcel>")
        .replace("<srow>", "<fcel>");

    let mut rows: Vec<Vec<String>> = Vec::new();
    for raw_row in cleaned.split("<nl>") {
        let r = raw_row.trim();
        if r.is_empty() {
            continue;
        }
        let mut cells: Vec<String> = Vec::new();
        let mut rest = r;
        while let Some(pos) = rest.find('<') {
            let after = &rest[pos..];
            let token_end = match after.find('>') {
                Some(e) => e + 1,
                None => break,
            };
            let tag = &after[..token_end];
            rest = &after[token_end..];
            let next_tag = rest.find('<').unwrap_or(rest.len());
            let cell_val = rest[..next_tag]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace('|', "\\|");
            rest = &rest[next_tag..];

            match tag {
                "<fcel>" => cells.push(cell_val),
                "<ecel>" | "<lcel>" | "<ucel>" | "<xcel>" => cells.push(String::new()),
                _ => {}
            }
        }
        if !cells.is_empty() && cells.iter().any(|c| !c.is_empty()) {
            rows.push(cells);
        }
    }

    if rows.is_empty() {
        return String::new();
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    let mut md = String::new();
    for (idx, row) in rows.iter().enumerate() {
        md.push('|');
        for c in 0..cols {
            let val = row.get(c).map(|s| s.as_str()).unwrap_or("");
            md.push(' ');
            md.push_str(val);
            md.push_str(" |");
        }
        md.push('\n');
        if idx == 0 {
            md.push('|');
            for _ in 0..cols {
                md.push_str(" --- |");
            }
            md.push('\n');
        }
    }
    md.trim().to_string()
}

/// IBM Granite-Docling 258M DocTags XML 출력 → 정제 Markdown
pub fn convert_doctags_to_markdown(raw: &str, include_image_descriptions: bool) -> String {
    static RE_LOC: Lazy<Regex> = Lazy::new(|| Regex::new(r"<loc_\d+>").unwrap());
    static RE_DOC_BLOCK: Lazy<Regex> = Lazy::new(|| {
        Regex::new(
            r"(?is)<(title|section_header_level_[1-6]|text|paragraph|formula|otsl|list_item|code|caption|picture|page_header|page_footer|footnote)>(.*?)</(?:title|section_header_level_[1-6]|text|paragraph|formula|otsl|list_item|code|caption|picture|page_header|page_footer|footnote)>",
        )
        .unwrap()
    });

    let text = strip_thinking_blocks(raw);
    let no_loc = RE_LOC.replace_all(&text, "");
    let mut out = Vec::new();
    let mut matched = false;

    for cap in RE_DOC_BLOCK.captures_iter(&no_loc) {
        matched = true;
        let tag = cap
            .get(1)
            .map(|m| m.as_str().to_lowercase())
            .unwrap_or_default();
        let inner = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
        if inner.is_empty() || tag == "page_header" || tag == "page_footer" {
            continue;
        }
        match tag.as_str() {
            "title" => out.push(format!("# {}", decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, "")).trim())),
            t if t.starts_with("section_header_level_") => {
                let lvl = t
                    .chars()
                    .last()
                    .and_then(|c| c.to_digit(10))
                    .unwrap_or(2)
                    .clamp(1, 6) as usize;
                let clean = decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, ""));
                out.push(format!("{} {}", "#".repeat(lvl), clean.trim()));
            }
            "formula" => {
                let clean = decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, ""));
                let expr = clean.trim().trim_matches('$').trim();
                if !expr.is_empty() {
                    out.push(format!("$$\n{}\n$$", expr));
                }
            }
            "otsl" => {
                let tbl = convert_otsl_to_markdown_table(inner);
                if !tbl.is_empty() {
                    out.push(tbl);
                }
            }
            "list_item" => {
                let clean = decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, ""));
                out.push(format!("- {}", clean.trim()));
            }
            "code" => {
                let clean = decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, ""));
                out.push(format!("```\n{}\n```", clean.trim()));
            }
            "picture" | "caption" => {
                if include_image_descriptions {
                    let clean = decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, ""));
                    let t = clean.trim();
                    if !t.is_empty() {
                        out.push(format!("> [그림 설명] {}", t));
                    }
                }
            }
            _ => {
                let clean = decode_html_entities_simple(&RE_ANY_TAG.replace_all(inner, ""));
                let t = clean.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
        }
    }

    if matched {
        RE_MULTI_BLANK_V
            .replace_all(&out.join("\n\n"), "\n\n")
            .trim()
            .to_string()
    } else {
        decode_html_entities_simple(&RE_ANY_TAG.replace_all(&no_loc, ""))
            .trim()
            .to_string()
    }
}

/// MinerU 2.5 Pro 1페이지 전체 2단계 실행 (Layout Detection on 1036² → Native Crop Recognition → Markdown)
pub async fn convert_page_with_mineru_two_stage(
    client: &LlamaHttpClient,
    page: &RenderedPdfPage,
    include_image_descriptions: bool,
) -> Result<String> {
    // 1단계: 1036×1036 전역 레이아웃 검출
    let layout_rgba = resize_rgba_bilinear(page.width, page.height, &page.rgba, 1036, 1036);
    let layout_b64 = rgba_to_png_base64(1036, 1036, &layout_rgba);
    let layout_raw = client
        .chat_vision_png(
            Some(MINERU_SYSTEM_PROMPT),
            MINERU_LAYOUT_PROMPT,
            &layout_b64,
            2048,
            0.0,
        )
        .await
        .context("MinerU 2.5 1단계 레이아웃 검출 실패")?;

    let blocks = parse_mineru_layout_blocks(&layout_raw);
    if blocks.is_empty() {
        // 안전 폴백: 레이아웃 박스가 없으면 페이지 전체를 Text Recognition으로 단일 인식
        let full_b64 = page.to_png_base64();
        let fallback_txt = client
            .chat_vision_png(
                Some(MINERU_SYSTEM_PROMPT),
                MINERU_TEXT_PROMPT,
                &full_b64,
                4096,
                0.0,
            )
            .await?;
        return Ok(strip_thinking_blocks(&fallback_txt));
    }

    // 2단계: 각 검출 영역을 원본 고해상도에서 크롭해 유형별 전용 프롬프트로 정밀 인식
    let mut md_blocks = Vec::new();
    for blk in blocks {
        if is_header_footer_label(&blk.block_type)
            || blk.block_type == "aside_text"
            || blk.block_type == "page_footnote"
        {
            continue;
        }
        let is_img = is_visual_label(&blk.block_type);
        if is_img && !include_image_descriptions {
            continue;
        }

        let Some((cw, ch, crop_rgba)) =
            crop_rgba_normalized(page.width, page.height, &page.rgba, blk.bbox, 6)
        else {
            continue;
        };
        let crop_b64 = rgba_to_png_base64(cw, ch, &crop_rgba);

        let (prompt, max_tok) = match blk.block_type.as_str() {
            "table" => (MINERU_TABLE_PROMPT, 3072),
            "equation" | "interline_equation" | "formula" => (MINERU_FORMULA_PROMPT, 1024),
            "image" | "figure" | "chart" | "diagram" => (MINERU_IMAGE_PROMPT, 1024),
            _ => (MINERU_TEXT_PROMPT, 2048),
        };

        let raw_rec = match client
            .chat_vision_png(Some(MINERU_SYSTEM_PROMPT), prompt, &crop_b64, max_tok, 0.0)
            .await
        {
            Ok(s) => strip_thinking_blocks(&s),
            Err(e) => {
                tracing::warn!("MinerU 블록({}) 인식 스킵: {}", blk.block_type, e);
                continue;
            }
        };
        if raw_rec.trim().is_empty() {
            continue;
        }

        match blk.block_type.as_str() {
            "title" => md_blocks.push(format!("## {}", raw_rec.trim())),
            "equation" | "interline_equation" | "formula" => {
                let expr = raw_rec.trim().trim_matches('$').trim();
                if !expr.is_empty() {
                    md_blocks.push(format!("$$\n{}\n$$", expr));
                }
            }
            "table" => {
                if raw_rec.contains("<fcel>") || raw_rec.contains("<nl>") {
                    let tbl = convert_otsl_to_markdown_table(&raw_rec);
                    if !tbl.is_empty() {
                        md_blocks.push(tbl);
                    }
                } else if raw_rec.to_lowercase().contains("<table") {
                    md_blocks.push(html_fragment_to_markdown(&raw_rec, false));
                } else {
                    md_blocks.push(raw_rec);
                }
            }
            "image" | "figure" | "chart" | "diagram" => {
                md_blocks.push(format!("> [그림 설명] {}", raw_rec.trim().replace('\n', " ")));
            }
            _ => md_blocks.push(raw_rec.trim().to_string()),
        }
    }

    Ok(RE_MULTI_BLANK_V
        .replace_all(&md_blocks.join("\n\n"), "\n\n")
        .trim()
        .to_string())
}

/// Google Gemini Flash API로 단일 PDF 페이지 이미지 → Markdown 변환 (비교 테스트용)
pub async fn convert_page_with_gemini_api(
    api_key: &str,
    model_name: &str,
    page: &RenderedPdfPage,
    include_image_descriptions: bool,
) -> Result<String> {
    if api_key.trim().is_empty() {
        bail!("Gemini API 키가 입력되지 않았습니다. Google AI Studio 무료 API 키를 입력해 주세요.");
    }
    let model = if model_name.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        model_name.trim()
    };
    let png_b64 = page.to_png_base64();
    let prompt = general_vision_markdown_prompt(include_image_descriptions);

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model
    );
    let body = serde_json::json!({
        "contents": [{
            "parts": [
                {
                    "inline_data": {
                        "mime_type": "image/png",
                        "data": png_b64
                    }
                },
                { "text": prompt }
            ]
        }],
        "generationConfig": {
            "temperature": 0.1,
            "maxOutputTokens": 8192
        }
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()?;
    let resp = client
        .post(&url)
        .header("x-goog-api-key", api_key.trim())
        .json(&body)
        .send()
        .await
        .context("Gemini API 네트워크 연결 실패")?;
    let status = resp.status();
    if !status.is_success() {
        let err_txt = resp.text().await.unwrap_or_default();
        let snippet: String = err_txt.chars().take(260).collect();
        bail!("Gemini API HTTP {} 오류: {}", status.as_u16(), snippet);
    }

    let val: serde_json::Value = resp.json().await?;
    let text = val
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("Gemini API 응답에서 텍스트를 추출하지 못했습니다."))?;
    Ok(strip_markdown_code_fence(text))
}

fn strip_markdown_code_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed
        .strip_prefix("```markdown")
        .or_else(|| trimmed.strip_prefix("```md"))
        .or_else(|| trimmed.strip_prefix("```"))
    {
        rest.trim().trim_end_matches("```").trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// 단일 페이지를 지정된 비전 프로토콜로 Markdown 변환
pub async fn convert_single_page_with_vision(
    protocol: PdfVisionProtocol,
    llama_client: Option<&LlamaHttpClient>,
    external_cfg: Option<&ExternalVisionConfig>,
    page: &RenderedPdfPage,
    include_image_descriptions: bool,
) -> Result<String> {
    match protocol {
        PdfVisionProtocol::SuryaOcr25 => {
            let client = llama_client.context("Surya 2.5 llama-server 클라이언트가 없습니다")?;
            let png_b64 = page.to_png_base64();
            let raw = client
                .chat_vision_png(None, SURYA_25_FULL_PAGE_PROMPT, &png_b64, 8192, 0.0)
                .await?;
            Ok(convert_surya_output_to_markdown(
                &raw,
                include_image_descriptions,
            ))
        }
        PdfVisionProtocol::ChandraOcr2 => {
            let client = llama_client.context("Chandra 2 llama-server 클라이언트가 없습니다")?;
            let png_b64 = page.to_png_base64();
            let raw = client
                .chat_vision_png(None, CHANDRA_2_OCR_LAYOUT_PROMPT, &png_b64, 8192, 0.0)
                .await?;
            Ok(convert_chandra_output_to_markdown(
                &raw,
                include_image_descriptions,
            ))
        }
        PdfVisionProtocol::MinerU25Pro => {
            let client = llama_client.context("MinerU 2.5 llama-server 클라이언트가 없습니다")?;
            convert_page_with_mineru_two_stage(client, page, include_image_descriptions).await
        }
        PdfVisionProtocol::GraniteDocling => {
            let client =
                llama_client.context("Granite-Docling llama-server 클라이언트가 없습니다")?;
            let png_b64 = page.to_png_base64();
            let raw = client
                .chat_vision_png(None, GRANITE_DOCLING_PROMPT, &png_b64, 6144, 0.0)
                .await?;
            Ok(convert_doctags_to_markdown(&raw, include_image_descriptions))
        }
        PdfVisionProtocol::GeminiFlash => {
            let cfg = external_cfg.context("Gemini API 설정이 필요합니다")?;
            let key = cfg.api_key.as_deref().unwrap_or("");
            let model = cfg.model_name.as_deref().unwrap_or("gemini-2.5-flash");
            convert_page_with_gemini_api(key, model, page, include_image_descriptions).await
        }
        PdfVisionProtocol::ExternalOpenAi => {
            let cfg = external_cfg.context("외부 Vision 서버 설정이 필요합니다")?;
            let base = cfg
                .base_url
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!("외부 서버 URL을 입력해 주세요 (예: http://127.0.0.1:8000/v1)")
                })?;
            let client = LlamaHttpClient::new_with_model(
                base.to_string(),
                cfg.api_key.clone().unwrap_or_default(),
                cfg.model_name
                    .clone()
                    .unwrap_or_else(|| "default".to_string()),
            );
            let png_b64 = page.to_png_base64();
            let prompt = general_vision_markdown_prompt(include_image_descriptions);
            let raw = client
                .chat_vision_png(None, &prompt, &png_b64, 6144, 0.1)
                .await?;
            Ok(strip_markdown_code_fence(&strip_thinking_blocks(&raw)))
        }
    }
}

/// 변환된 Markdown에서 수식·표·그림 설명·헤딩 통계를 계산 (비교 테스트실 정량 지표)
pub fn compute_markdown_metrics(md: &str) -> PdfMarkdownMetrics {
    static RE_BLOCK_DOLLAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)\$\$.+?\$\$").unwrap());
    static RE_INLINE_DOLLAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\$[^$\n]+\$").unwrap());

    let total_chars = md.chars().filter(|c| !c.is_whitespace()).count();
    let block_math = RE_BLOCK_DOLLAR.find_iter(md).count();
    let without_block = RE_BLOCK_DOLLAR.replace_all(md, "");
    let inline_math = RE_INLINE_DOLLAR.find_iter(&without_block).count();

    let mut table_row_count = 0usize;
    let mut image_desc_count = 0usize;
    let mut heading_count = 0usize;
    for line in md.lines() {
        let t = line.trim();
        if t.starts_with('|') && t.ends_with('|') && !t.contains("---") {
            table_row_count += 1;
        }
        if t.contains("[그림 설명]") {
            image_desc_count += 1;
        }
        if t.starts_with("# ") || t.starts_with("## ") || t.starts_with("### ") {
            heading_count += 1;
        }
    }

    PdfMarkdownMetrics {
        total_chars,
        math_formula_count: block_math + inline_math,
        table_row_count,
        image_desc_count,
        heading_count,
    }
}

/// 비전 AI(또는 외부 변환기)가 생성한 정제 Markdown 문자열 → VoxForge `ParsedBook` 챕터로 즉시 조립
pub fn build_parsed_book_from_markdown(
    title: &str,
    source_format: &str,
    full_md: &str,
    options: &ImportOptions,
    warning_msg: Option<String>,
) -> ParsedBook {
    let sections = split_markdown_into_chapters(full_md, "1장. 본문");
    let mut chapters = Vec::new();
    let mut md_sections = Vec::new();
    for (idx, (ch_title, ch_md)) in sections.into_iter().enumerate() {
        let speech_plain = markdown_to_speech_plain_text(&ch_md);
        if speech_plain.trim().is_empty() {
            continue;
        }
        let is_included = !is_front_or_back_matter(&ch_title, &speech_plain);
        let processed = if options.webnovel_preset {
            apply_webnovel_preset(&speech_plain)
        } else {
            speech_plain
        };
        md_sections.push((ch_title.clone(), ch_md.clone()));
        chapters.push(ParsedChapter {
            chapter_idx: (idx + 1) as i32,
            title: ch_title,
            is_included,
            source_filename: Some(format!("{}.md", title)),
            raw_text: processed,
            markdown_content: ch_md,
            pre_analyzed_lines: Vec::new(),
        });
    }

    let normalized_markdown = assemble_book_markdown(title, "작자 미상", &md_sections);
    ParsedBook {
        title: title.to_string(),
        author: "작자 미상".into(),
        chapters,
        warnings: warning_msg.into_iter().collect(),
        source_format: source_format.to_string(),
        normalized_markdown,
        book_mode_override: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_ranges_cleanly() {
        assert_eq!(parse_page_range_spec("1-2", 10), vec![1, 2]);
        assert_eq!(parse_page_range_spec("1, 3, 5-7", 10), vec![1, 3, 5, 6, 7]);
        assert_eq!(parse_page_range_spec("all", 3), vec![1, 2, 3]);
        assert_eq!(parse_page_range_spec("99", 5), vec![5]);
    }

    #[test]
    fn converts_surya_25_compact_tokens_with_math_and_tables() {
        let raw = concat!(
            "<|PageHeader|><|50|><|10|><|950|><|40|>머리글 12쪽",
            "<|SectionHeader|><|100|><|60|><|800|><|110|><h2>제1장 미적분 기초</h2>",
            "<|Text|><|100|><|130|><|900|><|220|><p>적분 공식은 <math>\\int_0^1 x^2 dx = \\frac{1}{3}</math> 입니다.</p>",
            "<|Table|><|100|><|240|><|900|><|400|><table><tr><th>항목<th>값<tr><td>속도<td>9.8</table>",
            "<|PageFooter|><|450|><|950|><|550|><|980|>- 1 -"
        );
        let md = convert_surya_output_to_markdown(raw, true);
        assert!(!md.contains("머리글"));
        assert!(!md.contains("- 1 -"));
        assert!(md.contains("## 제1장 미적분 기초"));
        assert!(md.contains(r"$\int_0^1 x^2 dx = \frac{1}{3}$"));
        assert!(md.contains("| 항목 | 값 |"));
        assert!(md.contains("| 속도 | 9.8 |"));
    }

    #[test]
    fn converts_chandra_layout_html_preserving_image_descriptions_and_math() {
        let raw = r#"
<div data-bbox="0 0 1000 50" data-label="Page-Header">Header</div>
<div data-bbox="50 80 950 140" data-label="Section-Header"><h1>양자역학 개론</h1></div>
<div data-bbox="50 160 950 260" data-label="Text"><p>슈뢰딩거 방정식 <math display="block">i\hbar \frac{\partial \psi}{\partial t} = \hat{H}\psi</math></p></div>
<div data-bbox="50 300 950 550" data-label="Figure"><img alt="파동함수의 확률 밀도 그래프가 중앙에서 최대값을 보임" /></div>
"#;
        let md_with_img = convert_chandra_output_to_markdown(raw, true);
        assert!(!md_with_img.contains("Header"));
        assert!(md_with_img.contains("# 양자역학 개론"));
        assert!(md_with_img.contains("$$"));
        assert!(md_with_img.contains("> [그림 설명] 파동함수의 확률 밀도 그래프"));

        let md_no_img = convert_chandra_output_to_markdown(raw, false);
        assert!(!md_no_img.contains("[그림 설명]"));
    }

    #[test]
    fn parses_mineru_layout_boxes_and_otsl_tables() {
        let layout_out = "<|box_start|>081 149 918 409<|box_end|><|ref_start|>table<|ref_end|>\
                          <|box_start|>100 450 900 520<|box_end|><|ref_start|>equation<|ref_end|>";
        let blocks = parse_mineru_layout_blocks(layout_out);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].block_type, "table");
        assert!((blocks[0].bbox[0] - 0.081).abs() < 0.001);
        assert_eq!(blocks[1].block_type, "equation");

        let otsl = "<fcel>모델<fcel>점수<nl><fcel>MinerU 2.5 Pro<fcel>95.72<nl>";
        let md_tbl = convert_otsl_to_markdown_table(otsl);
        assert!(md_tbl.contains("| 모델 | 점수 |"));
        assert!(md_tbl.contains("| MinerU 2.5 Pro | 95.72 |"));
    }

    #[test]
    fn converts_granite_docling_doctags_to_markdown() {
        let raw = "<doctag><page_header><loc_10><loc_10>Page 1</page_header>\
                   <section_header_level_1><loc_50><loc_80>Financial Summary</section_header_level_1>\
                   <text><loc_50><loc_120>Revenue grew by 20%.</text>\
                   <formula><loc_50><loc_180>E = mc^2</formula>\
                   <otsl><fcel>Year<fcel>Rev<nl><fcel>2026<fcel>100M<nl></otsl></doctag>";
        let md = convert_doctags_to_markdown(raw, true);
        assert!(!md.contains("Page 1"));
        assert!(md.contains("# Financial Summary"));
        assert!(md.contains("Revenue grew by 20%."));
        assert!(md.contains("E = mc^2"));
        assert!(md.contains("| 2026 | 100M |"));
    }

    #[test]
    fn computes_markdown_quality_metrics() {
        let md = "# 제목\n\n본문 $x^2 + 1$ 그리고\n\n$$\n\\frac{a}{b}\n$$\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n> [그림 설명] 막대 그래프";
        let m = compute_markdown_metrics(md);
        assert_eq!(m.heading_count, 1);
        assert_eq!(m.math_formula_count, 2);
        assert_eq!(m.table_row_count, 2);
        assert_eq!(m.image_desc_count, 1);
    }

    #[test]
    fn pure_rust_rgba_resize_crop_and_png_base64_work() {
        let rgba = vec![200u8; 32 * 32 * 4];
        let resized = resize_rgba_bilinear(32, 32, &rgba, 16, 16);
        assert_eq!(resized.len(), 16 * 16 * 4);
        let (cw, ch, cropped) = crop_rgba_normalized(32, 32, &rgba, [0.25, 0.25, 0.75, 0.75], 0).unwrap();
        assert_eq!((cw, ch), (16, 16));
        let b64 = rgba_to_png_base64(cw, ch, &cropped);
        assert!(b64.starts_with("iVBORw0KGgo")); // Valid PNG header base64!
    }
}
