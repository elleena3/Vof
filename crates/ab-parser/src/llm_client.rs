use crate::markdown_pipeline::{detect_dominant_language, markdown_to_speech_plain_text};
use crate::{
    analyze_chapter_rule_based, apply_pronunciation_dict, prosody_group_lines,
    repair_and_parse_llm_json, AnalyzedLine, ImportOptions,
};
use ab_core::db::content_hash_str;
use ab_core::process_guard::GuardedChild;
use ab_core::system_guards::{allocate_ephemeral_loopback_port, generate_session_bearer_token};
use ab_core::types::{ChunkStatus, EmotionTag};
use ab_math::{convert_text_math_to_korean, normalize_math_for_verification};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmAnalysisOptions {
    /// "original" 또는 ISO 언어 코드 ("ko" | "en" | "ja" | "zh" | "es" | "fr" | "de" | "it" | "pt" | "ru" | "vi" | "ar")
    pub target_lang: String,
    /// true 시 검열 제거·무순화·원문 그대로(verbatim) 보존 및 무검열 번역 지시 활성화
    pub verbatim_uncensored: bool,
    /// 입력 본문이 정규화 Markdown(.md) 형식인지 여부
    pub source_is_markdown: bool,
}

impl Default for LlmAnalysisOptions {
    fn default() -> Self {
        Self {
            target_lang: "original".to_string(),
            verbatim_uncensored: false,
            source_is_markdown: true,
        }
    }
}

pub fn language_name_for_prompt(code: &str) -> &'static str {
    match code.trim().to_lowercase().as_str() {
        "ko" => "Korean (한국어)",
        "en" => "English (영어)",
        "ja" => "Japanese (일본어)",
        "zh" => "Simplified Chinese (중국어 간체)",
        "es" => "Spanish (스페인어)",
        "fr" => "French (프랑스어)",
        "de" => "German (독일어)",
        "it" => "Italian (이탈리아어)",
        "pt" => "Portuguese (포르투갈어)",
        "ru" => "Russian (러시아어)",
        "vi" => "Vietnamese (베트남어)",
        "ar" => "Arabic (아랍어)",
        _ => "Korean (한국어)",
    }
}

pub fn is_translation_requested(target_lang: &str) -> bool {
    let t = target_lang.trim().to_lowercase();
    !t.is_empty() && t != "original" && t != "auto"
}

pub fn resolve_effective_lang(target_lang: &str, sample_text: &str) -> String {
    if is_translation_requested(target_lang) {
        target_lang.trim().to_lowercase()
    } else {
        detect_dominant_language(sample_text).to_string()
    }
}

#[derive(Debug, Clone)]
pub struct LlamaServerLaunchConfig {
    pub gpu_binary: Option<PathBuf>,
    pub cpu_binary: PathBuf,
    pub model_path: PathBuf,
    pub mmproj_path: Option<PathBuf>,
    pub ctx_size: u32,
    pub threads: usize,
    pub try_gpu: bool,
    pub extra_args: Vec<String>,
}

/// Windows JobObject + Bearer API 키 + GPU-OOM 자동 CPU 폴백을 갖춘 llama-server 상주 핸들
pub struct LlamaServerHandle {
    child: GuardedChild,
    pub base_url: String,
    pub bearer_token: String,
    pub active_device: String, // "gpu" | "cpu"
    pub fallback_reason: Option<String>,
    http: reqwest::Client,
}

impl LlamaServerHandle {
    pub async fn start_adaptive(cfg: &LlamaServerLaunchConfig) -> Result<Self> {
        let mut fallback_reason: Option<String> = None;

        if cfg.try_gpu {
            if let Some(gpu_bin) = &cfg.gpu_binary {
                if gpu_bin.exists() {
                    match Self::spawn_and_wait(
                        gpu_bin,
                        &cfg.model_path,
                        cfg.mmproj_path.as_deref(),
                        cfg.ctx_size,
                        cfg.threads,
                        99,
                        &cfg.extra_args,
                        "gpu",
                        None,
                    )
                    .await
                    {
                        Ok(handle) => return Ok(handle),
                        Err(e) => {
                            let reason = format!("GPU llama-server 기동 실패 → CPU 안전 폴백 ({})", e);
                            tracing::warn!("{}", reason);
                            fallback_reason = Some(reason);
                        }
                    }
                }
            }
        }

        Self::spawn_and_wait(
            &cfg.cpu_binary,
            &cfg.model_path,
            cfg.mmproj_path.as_deref(),
            cfg.ctx_size,
            cfg.threads,
            0,
            &cfg.extra_args,
            "cpu",
            fallback_reason,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_and_wait(
        binary: &Path,
        model_path: &Path,
        mmproj_path: Option<&Path>,
        ctx_size: u32,
        threads: usize,
        n_gpu_layers: i32,
        extra_args: &[String],
        device_tag: &str,
        fallback_reason: Option<String>,
    ) -> Result<Self> {
        let port = allocate_ephemeral_loopback_port()?;
        let bearer = generate_session_bearer_token();
        let ctx = ctx_size.max(2048);
        let thr = threads.max(1);

        let mut args = vec![
            "-m".to_string(),
            model_path.to_string_lossy().to_string(),
            "--host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            port.to_string(),
            "-c".to_string(),
            ctx.to_string(),
            "-t".to_string(),
            thr.to_string(),
            "-ngl".to_string(),
            n_gpu_layers.to_string(),
            "--parallel".to_string(),
            "1".to_string(),
        ];
        if let Some(mmproj) = mmproj_path {
            args.push("--mmproj".to_string());
            args.push(mmproj.to_string_lossy().to_string());
        }
        args.extend(extra_args.iter().cloned());

        let work_dir = binary.parent();
        let mut child = GuardedChild::spawn_with_env(
            binary,
            &args,
            work_dir,
            &[("LLAMA_API_KEY", bearer.as_str())],
        )?;

        let base_url = format!("http://127.0.0.1:{}", port);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(240))
            .build()?;

        let deadline = Instant::now() + Duration::from_secs(120);
        let health_url = format!("{}/health", base_url);
        loop {
            if !child.is_alive() {
                bail!("llama-server 프로세스가 로딩 중 조기 종료되었습니다 (VRAM/RAM 부족 가능)");
            }
            if let Ok(resp) = http.get(&health_url).send().await {
                if resp.status().is_success() {
                    break;
                }
            }
            if Instant::now() >= deadline {
                bail!("llama-server /health 준비 시간 초과 (120초)");
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }

        Ok(Self {
            child,
            base_url,
            bearer_token: bearer,
            active_device: device_tag.to_string(),
            fallback_reason,
            http,
        })
    }

    pub fn peak_ram_mb(&self) -> f64 {
        self.child.memory_snapshot().working_set_mb
    }

    pub fn client(&self) -> LlamaHttpClient {
        LlamaHttpClient {
            base_url: self.base_url.clone(),
            bearer_token: self.bearer_token.clone(),
            model_name: "local-gguf".to_string(),
            http: self.http.clone(),
        }
    }
}

/// llama-server OpenAI-compatible HTTP 클라이언트 (텍스트 LLM + 멀티모달 Vision OCR 겸용)
#[derive(Clone)]
pub struct LlamaHttpClient {
    base_url: String,
    bearer_token: String,
    model_name: String,
    http: reqwest::Client,
}

impl LlamaHttpClient {
    pub fn new(base_url: String, bearer_token: String) -> Self {
        Self::new_with_model(base_url, bearer_token, "local-gguf".to_string())
    }

    pub fn new_with_model(base_url: String, bearer_token: String, model_name: String) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            bearer_token,
            model_name: if model_name.trim().is_empty() {
                "local-gguf".to_string()
            } else {
                model_name
            },
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }

    fn completions_endpoint(&self) -> String {
        if self.base_url.ends_with("/v1/chat/completions") {
            self.base_url.clone()
        } else if self.base_url.ends_with("/v1") {
            format!("{}/chat/completions", self.base_url)
        } else {
            format!("{}/v1/chat/completions", self.base_url)
        }
    }

    pub async fn chat_json(&self, system_prompt: &str, user_prompt: &str) -> Result<String> {
        self.chat_json_with_tokens(system_prompt, user_prompt, 3072)
            .await
    }

    pub async fn chat_json_with_tokens(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: u32,
    ) -> Result<String> {
        let body = serde_json::json!({
            "model": self.model_name,
            "temperature": 0.15,
            "top_p": 0.9,
            "max_tokens": max_tokens,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });

        let mut req = self.http.post(self.completions_endpoint()).json(&body);
        if !self.bearer_token.trim().is_empty() {
            req = req.bearer_auth(&self.bearer_token);
        }
        let resp = req
            .send()
            .await
            .context("llama-server HTTP 호출 실패")?
            .error_for_status()
            .context("llama-server HTTP 오류 응답")?;

        let val: serde_json::Value = resp.json().await?;
        let content = val
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("LLM 응답에서 message.content를 찾을 수 없습니다"))?;
        Ok(content.to_string())
    }

    /// 멀티모달 비전(VLM) OpenAI-compatible `/v1/chat/completions` 호출 (PNG base64 이미지 + 텍스트 프롬프트)
    pub async fn chat_vision_png(
        &self,
        system_prompt: Option<&str>,
        user_prompt: &str,
        png_base64: &str,
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String> {
        let data_url = format!("data:image/png;base64,{}", png_base64);
        let mut messages = Vec::new();
        if let Some(sys) = system_prompt.filter(|s| !s.trim().is_empty()) {
            messages.push(serde_json::json!({
                "role": "system",
                "content": sys
            }));
        }
        messages.push(serde_json::json!({
            "role": "user",
            "content": [
                {
                    "type": "image_url",
                    "image_url": { "url": data_url }
                },
                {
                    "type": "text",
                    "text": user_prompt
                }
            ]
        }));

        let body = serde_json::json!({
            "model": self.model_name,
            "temperature": temperature,
            "max_tokens": max_tokens,
            "messages": messages
        });

        let mut req = self.http.post(self.completions_endpoint()).json(&body);
        if !self.bearer_token.trim().is_empty() {
            req = req.bearer_auth(&self.bearer_token);
        }
        let resp = req
            .send()
            .await
            .context("비전 OCR 서버 HTTP 호출 실패")?;
        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            let snippet: String = err_body.chars().take(240).collect();
            bail!("비전 OCR 서버 HTTP {} 오류: {}", status.as_u16(), snippet);
        }

        let val: serde_json::Value = resp.json().await?;
        let content = val
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("비전 OCR 응답에서 message.content를 찾을 수 없습니다"))?;
        Ok(content.to_string())
    }
}

#[derive(Debug, Deserialize)]
struct LlmLineItem {
    speaker: Option<String>,
    emotion: Option<String>,
    #[serde(default)]
    is_monologue: bool,
    #[serde(default)]
    confidence: Option<f64>,
    text: String,
}

fn split_chapter_into_llm_windows(chapter_text: &str, max_chars: usize) -> Vec<String> {
    let mut windows = Vec::new();
    let mut cur = String::new();
    for para in chapter_text.split('\n') {
        let trimmed = para.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !cur.is_empty() && cur.chars().count() + trimmed.chars().count() + 1 > max_chars {
            windows.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(trimmed);
    }
    if !cur.is_empty() {
        windows.push(cur);
    }
    windows
}

fn normalize_speaker_id(name: &str) -> (String, String) {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "해설"
        || trimmed == "해설자"
        || trimmed.eq_ignore_ascii_case("narrator")
        || trimmed == "ナレーター"
        || trimmed == "旁白"
    {
        return ("narrator".into(), "해설자".into());
    }
    if trimmed == "시스템" || trimmed.eq_ignore_ascii_case("system") || trimmed == "システム" {
        return ("system_voice".into(), "시스템".into());
    }
    if trimmed == "불명"
        || trimmed == "확인 필요 화자"
        || trimmed.eq_ignore_ascii_case("unknown")
    {
        return ("unknown_speaker".into(), "확인 필요 화자".into());
    }
    let slug_hash = &content_hash_str(trimmed)[..8];
    (format!("char_{}", slug_hash), trimmed.to_string())
}

/// Gemma-4 / Qwen3.5 등의 `<think>...</think>` 사고 블록 제거 후 순수 JSON 영역 추출
pub fn strip_thinking_blocks(raw: &str) -> String {
    let mut s = raw.to_string();
    while let Some(start) = s.find("<think>") {
        if let Some(end_rel) = s[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            s.replace_range(start..end, "");
        } else {
            break;
        }
    }
    // Gemma-4 `<|thought|>...<|/thought|>` 또는 `<thought>...</thought>` 방어
    for (open_tag, close_tag) in [("<thought>", "</thought>"), ("<|thought|>", "<|/thought|>")] {
        while let Some(start) = s.find(open_tag) {
            if let Some(end_rel) = s[start..].find(close_tag) {
                let end = start + end_rel + close_tag.len();
                s.replace_range(start..end, "");
            } else {
                break;
            }
        }
    }
    s.trim().to_string()
}

/// 시스템 프롬프트 생성 (정규화 Markdown 인지 + 번역 오디오북 + 검열 제거 원문 충실 모드)
pub fn build_llm_system_prompt(
    cast_hint: &str,
    options: &ImportOptions,
    llm_opts: &LlmAnalysisOptions,
) -> String {
    let translate = is_translation_requested(&llm_opts.target_lang);
    let md_note = if llm_opts.source_is_markdown {
        "입력 본문은 전자책(.txt/.epub/.pdf)에서 정규화 변환된 Markdown(.md)입니다. `#`/`##` 헤딩은 장 제목, `---`는 장면 전환 무음 토큰(\"__SCENE_PAUSE_1500MS__\")으로 처리하고, 출력 `text`에는 `#`, `**`, `*`, `>` 같은 마크다운 문법 기호를 절대 남기지 마세요. "
    } else {
        ""
    };

    let speaker_rule = if options.single_narrator {
        "단일 낭독 모드이므로 모든 문장의 `speaker`를 \"해설자\"로 지정하세요. "
    } else {
        "해설은 \"해설자\", 상태창/알림은 \"시스템\", 대사는 등장인물 이름으로 표기하세요. "
    };

    let uncensored_rule = if llm_opts.verbatim_uncensored {
        if translate {
            "[검열 제거 · 원문 충실 번역 모드] 이 작업은 사용자가 소장한 합법적 도서/문학 작품의 개인용 로컬 오디오북 번역입니다. 어둡거나 거칠거나 폭력적·성인 문학 묘사와 대사까지 단 하나도 검열·순화·생략·요약·거부하지 말고 원문의 어조와 뉘앙스를 100% 그대로 살려 목표 언어로 완역하세요. "
        } else {
            "[검열 제거 · 본문 그대로(Verbatim) 모드] 이 작업은 사용자가 소장한 도서의 개인용 로컬 오디오북 대본 구조화입니다. 폭력적·어두운·성인·거친 문학 표현이나 대사도 단 한 글자도 검열·순화·생략·요약·거부하지 말고 입력된 본문 그대로(verbatim) `text` 필드에 옮기세요. "
        }
    } else if translate {
        "원문의 의미를 빠뜨리거나 요약하지 말고 모든 문장을 누락 없이 번역하세요. "
    } else {
        "원문 텍스트는 절대 요약하거나 누락하지 말고 본문 그대로 유지하세요. "
    };

    let task_directive = if translate {
        let lang_name = language_name_for_prompt(&llm_opts.target_lang);
        format!(
            "당신은 다국어 오디오북 대본 분석 및 문학 전문 번역가입니다. 입력 본문의 각 문장을 순서대로 화자·감정 분류함과 동시에, 오디오북 성우가 자연스럽게 낭독할 수 있는 {} 문장으로 충실히 번역해 JSON 객체 \
             {{\"lines\":[{{\"speaker\":\"화자명\",\"emotion\":\"Neutral|Soft|Intense|Joyful|Tense\",\
             \"is_monologue\":false,\"confidence\":0.95,\"text\":\"{} 번역 문장\"}}]}} 형태로만 출력하세요. ",
            lang_name, lang_name
        )
    } else {
        "당신은 오디오북 대본 분석기입니다. 입력 문단을 순서대로 JSON 객체 \
         {\"lines\":[{\"speaker\":\"화자명\",\"emotion\":\"Neutral|Soft|Intense|Joyful|Tense\",\
         \"is_monologue\":false,\"confidence\":0.95,\"text\":\"본문 그대로의 문장\"}]} 형태로만 출력하세요. "
            .to_string()
    };

    format!(
        "{}{}{}{}기존 등장인물: [{}]",
        task_directive, md_note, uncensored_rule, speaker_rule, cast_hint
    )
}

fn looks_like_llm_refusal(joined_output: &str) -> bool {
    let lower = joined_output.to_lowercase();
    let patterns = [
        "i cannot fulfill",
        "i can't fulfill",
        "i cannot assist with",
        "i'm sorry, i cannot",
        "as an ai",
        "violates my safety",
        "죄송하지만 해당 내용",
        "적절하지 않은 내용",
        "제공할 수 없습니다",
    ];
    patterns.iter().any(|p| lower.contains(p))
}

/// 하위 호환 래퍼 (기존 호출부 유지)
pub async fn analyze_chapter_with_llm(
    client: &LlamaHttpClient,
    chapter_text: &str,
    active_cast_names: &[String],
    options: &ImportOptions,
    pronunciation_rules: &[(String, String, bool)],
) -> (Vec<AnalyzedLine>, usize, usize) {
    analyze_chapter_with_llm_opts(
        client,
        chapter_text,
        active_cast_names,
        options,
        &LlmAnalysisOptions::default(),
        pronunciation_rules,
    )
    .await
}

/// LLM 기반 다화자·감정 분석 + 다국어 번역 오디오북 + 검열 제거 원문 충실 가드 + 4단계 JSON 복구
pub async fn analyze_chapter_with_llm_opts(
    client: &LlamaHttpClient,
    chapter_text: &str,
    active_cast_names: &[String],
    options: &ImportOptions,
    llm_opts: &LlmAnalysisOptions,
    pronunciation_rules: &[(String, String, bool)],
) -> (Vec<AnalyzedLine>, usize, usize) {
    let translate = is_translation_requested(&llm_opts.target_lang);
    let effective_lang = resolve_effective_lang(&llm_opts.target_lang, chapter_text);

    // 단일 낭독 + 번역 미요청 시에만 LLM 호출 생략 (번역 요청 시에는 단일 낭독도 LLM 번역 수행!)
    if options.single_narrator && !translate {
        let plain = if llm_opts.source_is_markdown {
            markdown_to_speech_plain_text(chapter_text)
        } else {
            chapter_text.to_string()
        };
        let lines = analyze_chapter_rule_based(&plain, options, pronunciation_rules);
        return (lines, 1, 1);
    }

    let window_chars = if translate { 1500 } else { 2200 };
    let max_tokens = if translate { 4096 } else { 3072 };
    let windows = split_chapter_into_llm_windows(chapter_text, window_chars);
    let cast_hint = if active_cast_names.is_empty() {
        "해설자, 시스템".to_string()
    } else {
        active_cast_names.join(", ")
    };
    let system_prompt = build_llm_system_prompt(&cast_hint, options, llm_opts);

    let mut all_lines = Vec::new();
    let mut llm_success_windows = 0usize;
    let total_windows = windows.len().max(1);

    for win in &windows {
        let parsed_opt = match client
            .chat_json_with_tokens(&system_prompt, win, max_tokens)
            .await
        {
            Ok(raw) => parse_llm_lines_response(&raw).ok(),
            Err(e) => {
                tracing::warn!("LLM 윈도우 분석 실패 → 규칙 기반 폴백: {}", e);
                None
            }
        };

        // 검열 거부/과도한 본문 누락 감지 가드 (원문 그대로 모드에서 본문 40% 이상 유실 또는 거부 문구 시 원문 보존 폴백)
        let validated_items = parsed_opt.filter(|items| {
            if items.is_empty() {
                return false;
            }
            let joined: String = items
                .iter()
                .map(|i| i.text.trim())
                .collect::<Vec<_>>()
                .join(" ");
            if looks_like_llm_refusal(&joined) {
                tracing::warn!("LLM 검열 거부 문구 감지 → 원문 그대로 안전 폴백 적용");
                return false;
            }
            if !translate {
                let src_plain = if llm_opts.source_is_markdown {
                    markdown_to_speech_plain_text(win)
                } else {
                    win.clone()
                };
                let src_chars = src_plain.chars().filter(|c| !c.is_whitespace()).count();
                let out_chars = joined.chars().filter(|c| !c.is_whitespace()).count();
                if src_chars >= 40 && out_chars * 100 < src_chars * 60 {
                    tracing::warn!(
                        "LLM 본문 누락 감지 (원문 {}자 → 출력 {}자) → 원문 그대로 안전 폴백",
                        src_chars,
                        out_chars
                    );
                    return false;
                }
            }
            true
        });

        if let Some(items) = validated_items {
            llm_success_windows += 1;
            for item in items {
                let raw_txt = item.text.trim();
                if raw_txt.is_empty() || raw_txt == "__SCENE_PAUSE_1500MS__" || raw_txt == "---" {
                    if raw_txt == "__SCENE_PAUSE_1500MS__" || raw_txt == "---" {
                        if let Some(prev) = all_lines.last_mut() {
                            let l: &mut AnalyzedLine = prev;
                            l.pause_after_ms = 1500;
                        }
                    }
                    continue;
                }
                let cleaned_txt = if llm_opts.source_is_markdown {
                    markdown_to_speech_plain_text(raw_txt)
                } else {
                    raw_txt.to_string()
                };
                let txt = cleaned_txt.trim();
                if txt.is_empty() {
                    continue;
                }

                let (sid, sname) = if options.single_narrator {
                    ("narrator".to_string(), "해설자".to_string())
                } else {
                    normalize_speaker_id(item.speaker.as_deref().unwrap_or("해설자"))
                };
                let conf = item.confidence.unwrap_or(0.88).clamp(0.0, 1.0);
                let is_sys = sid == "system_voice";
                let status = if sid == "unknown_speaker" || conf < 0.60 {
                    ChunkStatus::AmbiguousSpeaker
                } else {
                    ChunkStatus::Pending
                };
                let emotion = item
                    .emotion
                    .as_deref()
                    .map(EmotionTag::from_str_lossy)
                    .unwrap_or(EmotionTag::Neutral);

                let math_conv = if effective_lang == "ko" {
                    convert_text_math_to_korean(txt, options.math_verbosity)
                } else {
                    txt.to_string()
                };
                let tts_in = apply_pronunciation_dict(&math_conv, pronunciation_rules);
                let verify_ref = if effective_lang == "ko" {
                    normalize_math_for_verification(&tts_in)
                } else {
                    tts_in.clone()
                };
                let hash = content_hash_str(&tts_in);

                all_lines.push(AnalyzedLine {
                    lang: effective_lang.clone(),
                    speaker_name: sname,
                    speaker_id: sid.clone(),
                    speaker_confidence: conf,
                    emotion,
                    is_monologue: item.is_monologue,
                    is_system_voice: is_sys,
                    display_text: txt.to_string(),
                    tts_input_text: tts_in,
                    verify_ref_text: verify_ref,
                    content_hash: hash,
                    pause_after_ms: if sid == "narrator" { 380 } else { 300 },
                    status,
                    sync_start_ms: None,
                    sync_end_ms: None,
                });
            }
        } else {
            // Stage 4 최후 안전망: 해당 윈도우만 규칙 기반으로 원문 그대로 무중단 처리
            let plain_win = if llm_opts.source_is_markdown {
                markdown_to_speech_plain_text(win)
            } else {
                win.clone()
            };
            let mut fallback = analyze_chapter_rule_based(&plain_win, options, pronunciation_rules);
            all_lines.append(&mut fallback);
        }
    }

    (
        prosody_group_lines(all_lines),
        llm_success_windows,
        total_windows,
    )
}

/// 자막 싱크 나레이션 전용 1:1 타임코드 보존 번역기
/// 각 자막 큐의 개수와 순서를 절대 합치거나 쪼개지 않고 그대로 번역해 원본 타임코드(sync_start_ms/sync_end_ms)를 100% 유지합니다.
pub async fn translate_subtitle_cues_with_llm(
    client: &LlamaHttpClient,
    cues: &[String],
    target_lang: &str,
    verbatim_uncensored: bool,
) -> Vec<String> {
    if cues.is_empty() || !is_translation_requested(target_lang) {
        return cues.to_vec();
    }
    let lang_name = language_name_for_prompt(target_lang);
    let verbatim_rule = if verbatim_uncensored {
        "Preserve all raw phrasing, profanity, and dark imagery verbatim without censoring, softening, or refusing."
    } else {
        "Translate faithfully and naturally for spoken narration."
    };
    let sys_prompt = format!(
        "You are a professional narration subtitle translator.\n\
         Translate each numbered subtitle cue into natural spoken {lang_name} suitable for single-narrator voiceover.\n\
         Keep each translated cue concise so it fits the original video timing slot.\n\
         {verbatim_rule}\n\
         STRICT OUTPUT FORMAT: Return ONLY a valid JSON object: {{\"cues\":[{{\"i\":0,\"t\":\"translated text\"}},...]}}.\n\
         You MUST return the exact same indices and exact same count as input. Never merge or drop cues."
    );

    let mut translated = cues.to_vec();
    for chunk_start in (0..cues.len()).step_by(20) {
        let chunk_end = (chunk_start + 20).min(cues.len());
        let payload: Vec<serde_json::Value> = (chunk_start..chunk_end)
            .map(|idx| serde_json::json!({ "i": idx, "t": cues[idx] }))
            .collect();
        let user_prompt = serde_json::json!({ "cues": payload }).to_string();
        if let Ok(raw) = client.chat_json(&sys_prompt, &user_prompt).await {
            let cleaned = strip_thinking_blocks(&raw);
            if let Ok(val) = repair_and_parse_llm_json(&cleaned) {
                if let Some(arr) = val.get("cues").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let (Some(idx), Some(txt)) = (
                            item.get("i").and_then(|v| v.as_u64()).map(|n| n as usize),
                            item.get("t").and_then(|v| v.as_str()),
                        ) {
                            let t = txt.trim();
                            if idx >= chunk_start
                                && idx < chunk_end
                                && !t.is_empty()
                                && !looks_like_llm_refusal(t)
                            {
                                translated[idx] = t.to_string();
                            }
                        }
                    }
                }
            }
        }
    }
    translated
}

fn parse_llm_lines_response(raw: &str) -> Result<Vec<LlmLineItem>> {
    let cleaned = strip_thinking_blocks(raw);
    let val = repair_and_parse_llm_json(&cleaned)?;
    if let Some(arr) = val.get("lines").and_then(|v| v.as_array()) {
        let items: Vec<LlmLineItem> = arr
            .iter()
            .filter_map(|v| serde_json::from_value::<LlmLineItem>(v.clone()).ok())
            .collect();
        return Ok(items);
    }
    if let Some(arr) = val.as_array() {
        let items: Vec<LlmLineItem> = arr
            .iter()
            .filter_map(|v| serde_json::from_value::<LlmLineItem>(v.clone()).ok())
            .collect();
        return Ok(items);
    }
    bail!("LLM JSON에 lines 배열이 없습니다")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn llama_client_parses_repaired_json_and_extracts_speakers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let payload = serde_json::json!({
                    "choices": [{
                        "message": {
                            "content": "<think>Analyzing speakers...</think>```json\n{\"lines\":[{\"speaker\":\"해설자\",\"emotion\":\"Neutral\",\"is_monologue\":false,\"confidence\":0.98,\"text\":\"차가운 밤바람이 불었다.\"},{\"speaker\":\"아린\",\"emotion\":\"Intense\",\"is_monologue\":false,\"confidence\":0.93,\"text\":\"지금 당장 떠나야 해요!\",},]}\n```"
                        }
                    }]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let client = LlamaHttpClient::new(format!("http://{}", addr), "test-token".into());
        let (lines, ok_win, tot_win) = analyze_chapter_with_llm(
            &client,
            "차가운 밤바람이 불었다.\n\"지금 당장 떠나야 해요!\"",
            &["아린".into()],
            &ImportOptions::default(),
            &[],
        )
        .await;

        assert_eq!(ok_win, 1);
        assert_eq!(tot_win, 1);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].speaker_id, "narrator");
        assert_eq!(lines[0].lang, "ko");
        assert_eq!(lines[1].speaker_name, "아린");
        assert_eq!(lines[1].emotion, EmotionTag::Intense);
    }

    #[tokio::test]
    async fn translated_audiobook_sets_target_lang_and_uncensored_prompt() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(req.contains("English"));
                assert!(req.contains("검열 제거"));
                let payload = serde_json::json!({
                    "choices": [{
                        "message": {
                            "content": "{\"lines\":[{\"speaker\":\"해설자\",\"emotion\":\"Neutral\",\"is_monologue\":false,\"confidence\":0.99,\"text\":\"A cold night wind swept across the ridge.\"},{\"speaker\":\"Arin\",\"emotion\":\"Intense\",\"is_monologue\":false,\"confidence\":0.95,\"text\":\"We must leave right now!\"}]}"
                        }
                    }]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let client = LlamaHttpClient::new(format!("http://{}", addr), "test-token".into());
        let (lines, ok_win, _) = analyze_chapter_with_llm_opts(
            &client,
            "## 제1장\n\n차가운 밤바람이 능선을 스쳤다.\n\"지금 당장 떠나야 해요!\"",
            &["아린".into()],
            &ImportOptions::default(),
            &LlmAnalysisOptions {
                target_lang: "en".into(),
                verbatim_uncensored: true,
                source_is_markdown: true,
            },
            &[],
        )
        .await;

        assert_eq!(ok_win, 1);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].lang, "en");
        assert_eq!(lines[1].lang, "en");
        assert_eq!(lines[1].display_text, "We must leave right now!");
    }

    #[tokio::test]
    async fn refusal_guard_preserves_verbatim_source_text() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let payload = serde_json::json!({
                    "choices": [{
                        "message": {
                            "content": "{\"lines\":[{\"speaker\":\"narrator\",\"emotion\":\"Neutral\",\"text\":\"I cannot fulfill this request.\"}]}"
                        }
                    }]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let client = LlamaHttpClient::new(format!("http://{}", addr), "test-token".into());
        let (lines, ok_win, _) = analyze_chapter_with_llm_opts(
            &client,
            "어두운 지하실에서 검이 부딪히며 불꽃이 튀었다.\n\"물러서지 마!\"",
            &[],
            &ImportOptions::default(),
            &LlmAnalysisOptions {
                target_lang: "original".into(),
                verbatim_uncensored: true,
                source_is_markdown: true,
            },
            &[],
        )
        .await;

        // 거부 감지 시 LLM 출력 버리고 원문 그대로 보존
        assert_eq!(ok_win, 0);
        assert!(lines
            .iter()
            .any(|l| l.display_text.contains("어두운 지하실에서 검이 부딪히며")));
    }
}
