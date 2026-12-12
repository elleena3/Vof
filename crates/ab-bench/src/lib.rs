use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::Path;
use sysinfo::System;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchModelResult {
    pub model_id: String,
    pub display_name: String,
    pub compute_device: String,
    pub raw_rtf: f64,
    pub avg_retries: f64,
    pub effective_rtf: f64,
    pub first_pass_rate: f64,
    pub cer_score: f64,
    pub speaker_sim_score: f64,
    pub peak_ram_mb: f64,
    pub swap_pressure_events: u64,
    pub est_10h_book_minutes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchReport {
    pub report_id: String,
    pub stage: String, // "tts" | "llm" | "asr"
    pub dataset_kind: String, // "golden" | "user_book"
    pub measured_at: String,
    pub entries: Vec<BenchModelResult>,
}

/// 실질 속도: Effective RTF = Raw RTF * (1 + avg_retries)
pub fn compute_effective_rtf(raw_rtf: f64, avg_retries: f64) -> f64 {
    ((raw_rtf * (1.0 + avg_retries.max(0.0))) * 1000.0).round() / 1000.0
}

pub fn median_f64(mut vals: Vec<f64>) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = vals.len() / 2;
    if vals.len() % 2 == 1 {
        vals[mid]
    } else {
        (vals[mid - 1] + vals[mid]) / 2.0
    }
}

/// 모델 A -> 모델 B 연속 비교 전 OS RAM 회수 게이트 + 열 스로틀링 쿨다운
pub async fn wait_for_ram_recovery(
    min_available_ram_gb: f64,
    max_wait_ms: u64,
    cooldown_ms: u64,
) -> f64 {
    let mut sys = System::new();
    let mut waited = 0u64;
    let step = 500u64;
    let mut avail_gb;
    loop {
        sys.refresh_memory();
        avail_gb = sys.available_memory() as f64 / 1_073_741_824.0;
        if avail_gb >= min_available_ram_gb || waited >= max_wait_ms {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(step)).await;
        waited += step;
    }
    if cooldown_ms > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(cooldown_ms)).await;
    }
    (avail_gb * 10.0).round() / 10.0
}

/// 골든 테스트팩 5문장 (해설·흥분·속삭임·수식·초단문)
pub fn golden_korean_sentences() -> Vec<String> {
    vec![
        "고요한 새벽 안개 사이로 기차의 기적 소리가 멀리서 울려 퍼졌다.".into(),
        "지금 당장 멈춰! 저 문 너머에는 우리가 감당할 수 없는 비밀이 숨어 있다고!".into(),
        "쉿, 조용히 해. 발소리마저 들리지 않도록 천천히 숨을 죽여야 해.".into(),
        "이 식에서 삼 점 일 사 분의, 이 엑스 더하기 일은 항상 양수가 된다.".into(),
        "알겠어.".into(),
    ]
}

pub fn export_report_to_string(report: &BenchReport, format: &str) -> Result<String> {
    match format.to_lowercase().as_str() {
        "json" => Ok(serde_json::to_string_pretty(report)?),
        "csv" => {
            let mut out = String::from(
                "model_id,display_name,device,raw_rtf,avg_retries,effective_rtf,first_pass_rate,cer,speaker_sim,peak_ram_mb,swap_events,est_10h_min\n",
            );
            for e in &report.entries {
                out.push_str(&format!(
                    "{},{},{},{:.3},{:.3},{:.3},{:.3},{:.4},{:.3},{:.1},{},{}\n",
                    e.model_id,
                    e.display_name.replace(',', " "),
                    e.compute_device,
                    e.raw_rtf,
                    e.avg_retries,
                    e.effective_rtf,
                    e.first_pass_rate,
                    e.cer_score,
                    e.speaker_sim_score,
                    e.peak_ram_mb,
                    e.swap_pressure_events,
                    e.est_10h_book_minutes
                ));
            }
            Ok(out)
        }
        _ => {
            let mut out = format!(
                "# VoxForge Benchmark ({} · {})\n\n| 모델 | 장치 | Effective RTF | 1차 통과율 | CER | Peak RAM(MB) | 10시간 책 예상 |\n| :--- | :--- | ---: | ---: | ---: | ---: | ---: |\n",
                report.stage, report.measured_at
            );
            for e in &report.entries {
                out.push_str(&format!(
                    "| {} | {} | {:.3} | {:.1}% | {:.2}% | {:.0} | {}분 |\n",
                    e.display_name,
                    e.compute_device,
                    e.effective_rtf,
                    e.first_pass_rate * 100.0,
                    e.cer_score * 100.0,
                    e.peak_ram_mb,
                    e.est_10h_book_minutes
                ));
            }
            Ok(out)
        }
    }
}

pub fn export_report_file(report: &BenchReport, format: &str, dest: &Path) -> Result<()> {
    let body = export_report_to_string(report, format)?;
    std::fs::write(dest, body)?;
    Ok(())
}

pub fn new_report_id(stage: &str) -> String {
    format!("bench_{}_{}", stage, Utc::now().format("%Y%m%d_%H%M%S"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_rtf_and_median_and_export_work() {
        assert_eq!(compute_effective_rtf(0.4, 0.1), 0.44);
        assert_eq!(median_f64(vec![0.9, 0.3, 0.5]), 0.5);
        let rep = BenchReport {
            report_id: new_report_id("tts"),
            stage: "tts".into(),
            dataset_kind: "golden".into(),
            measured_at: Utc::now().to_rfc3339(),
            entries: vec![BenchModelResult {
                model_id: "supertonic3_onnx".into(),
                display_name: "Supertonic 3".into(),
                compute_device: "cpu".into(),
                raw_rtf: 0.25,
                avg_retries: 0.04,
                effective_rtf: compute_effective_rtf(0.25, 0.04),
                first_pass_rate: 0.96,
                cer_score: 0.02,
                speaker_sim_score: 0.88,
                peak_ram_mb: 650.0,
                swap_pressure_events: 0,
                est_10h_book_minutes: 156,
            }],
        };
        assert!(export_report_to_string(&rep, "csv").unwrap().contains("supertonic3_onnx"));
        assert!(export_report_to_string(&rep, "md").unwrap().contains("Supertonic 3"));
    }
}
