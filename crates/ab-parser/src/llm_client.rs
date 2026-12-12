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
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct LlamaServerLaunchConfig {
    pub gpu_binary: Option<PathBuf>,
    pub cpu_binary: PathBuf,
    pub model_path: PathBuf,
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
            .timeout(Duration::from_secs(180))
            .build()?;

        let deadline = Instant::now() + Duration::from_secs(90);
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
                bail!("llama-server /health 준비 시간 초과 (90초)");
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
            http: self.http.clone(),
        }
    }
}

/// llama-server OpenAI-compatible HTTP 클라이언트 (테스트/모킹 용이)
#[derive(Clone)]
pub struct LlamaHttpClient {
    base_url: String,
    bearer_token: String,
    http: reqwest::Client,
}

impl LlamaHttpClient {
    pub fn new(base_url: String, bearer_token: String) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            bearer_token,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(180))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }

    pub async fn chat_json(&self, system_prompt: &str, user_prompt: &str) -> Result<String> {
        let body = serde_json::json!({
            "model": "local-gguf",
            "temperature": 0.1,
            "top_p": 0.9,
            "max_tokens": 2048,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });

        let resp = self
            .http
            .post(format!("{}/v1/chat/completions", self.base_url))
            .bearer_auth(&self.bearer_token)
            .json(&body)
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
    {
        return ("narrator".into(), "해설자".into());
    }
    if trimmed == "시스템" || trimmed.eq_ignore_ascii_case("system") {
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

/// LLM 기반 다화자/감정 대본 분석 + 4단계 JSON 복구 + 파싱 실패 시 규칙 기반 안전 폴백
pub async fn analyze_chapter_with_llm(
    client: &LlamaHttpClient,
    chapter_text: &str,
    active_cast_names: &[String],
    options: &ImportOptions,
    pronunciation_rules: &[(String, String, bool)],
) -> (Vec<AnalyzedLine>, usize, usize) {
    if options.single_narrator {
        let lines = analyze_chapter_rule_based(chapter_text, options, pronunciation_rules);
        return (lines, 1, 1);
    }

    let windows = split_chapter_into_llm_windows(chapter_text, 2200);
    let cast_hint = if active_cast_names.is_empty() {
        "해설자, 시스템".to_string()
    } else {
        active_cast_names.join(", ")
    };
    let system_prompt = format!(
        "당신은 한국어 오디오북 대본 분석기입니다. 입력 문단을 순서대로 JSON 객체 \
         {{\"lines\":[{{\"speaker\":\"화자명\",\"emotion\":\"Neutral|Soft|Intense|Joyful|Tense\",\
         \"is_monologue\":false,\"confidence\":0.95,\"text\":\"원문 문장\"}}]}} 형태로만 출력하세요. \
         원문 텍스트는 절대 요약하거나 누락하지 마세요. 해설은 \"해설자\", 상태창/알림은 \"시스템\"으로 표기하세요. \
         기존 등장인물: [{}]",
        cast_hint
    );

    let mut all_lines = Vec::new();
    let mut llm_success_windows = 0usize;
    let total_windows = windows.len().max(1);

    for win in &windows {
        let parsed_opt = match client.chat_json(&system_prompt, win).await {
            Ok(raw) => parse_llm_lines_response(&raw).ok(),
            Err(e) => {
                tracing::warn!("LLM 윈도우 분석 실패 → 규칙 기반 폴백: {}", e);
                None
            }
        };

        if let Some(items) = parsed_opt.filter(|v| !v.is_empty()) {
            llm_success_windows += 1;
            for item in items {
                let txt = item.text.trim();
                if txt.is_empty() || txt == "__SCENE_PAUSE_1500MS__" {
                    if txt == "__SCENE_PAUSE_1500MS__" {
                        if let Some(prev) = all_lines.last_mut() {
                            let l: &mut AnalyzedLine = prev;
                            l.pause_after_ms = 1500;
                        }
                    }
                    continue;
                }
                let (sid, sname) =
                    normalize_speaker_id(item.speaker.as_deref().unwrap_or("해설자"));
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

                let math_conv = convert_text_math_to_korean(txt, options.math_verbosity);
                let tts_in = apply_pronunciation_dict(&math_conv, pronunciation_rules);
                let verify_ref = normalize_math_for_verification(&tts_in);
                let hash = content_hash_str(&tts_in);

                all_lines.push(AnalyzedLine {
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
                });
            }
        } else {
            // Stage 4 최후 안전망: 해당 윈도우만 규칙 기반으로 무중단 처리
            let mut fallback = analyze_chapter_rule_based(win, options, pronunciation_rules);
            all_lines.append(&mut fallback);
        }
    }

    (prosody_group_lines(all_lines), llm_success_windows, total_windows)
}

fn parse_llm_lines_response(raw: &str) -> Result<Vec<LlmLineItem>> {
    let val = repair_and_parse_llm_json(raw)?;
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
                            "content": "```json\n{\"lines\":[{\"speaker\":\"해설자\",\"emotion\":\"Neutral\",\"is_monologue\":false,\"confidence\":0.98,\"text\":\"차가운 밤바람이 불었다.\"},{\"speaker\":\"아린\",\"emotion\":\"Intense\",\"is_monologue\":false,\"confidence\":0.93,\"text\":\"지금 당장 떠나야 해요!\",},]}\n```"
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
        assert_eq!(lines[1].speaker_name, "아린");
        assert_eq!(lines[1].emotion, EmotionTag::Intense);
    }
}
