/// VAD 선행 6대 DSP 불량 검출 (16kHz float32 모노 입력)
pub fn analyze_dsp(samples_16k: &[f32], syllable_count: usize) -> Option<String> {
    if samples_16k.is_empty() {
        return Some("빈 오디오".into());
    }
    let duration_sec = samples_16k.len() as f32 / 16_000.0;
    let rms = (samples_16k.iter().map(|s| s * s).sum::<f32>() / samples_16k.len().max(1) as f32)
        .sqrt();
    let rms_db = 20.0 * rms.max(1e-9).log10();
    let clip_ratio = samples_16k.iter().filter(|&&s| s.abs() >= 0.995).count() as f32
        / samples_16k.len().max(1) as f32;

    // 20ms 프레임 RMS 산출 후 양 끝단 무음(< 0.015) VAD 트리밍
    let frame_rms: Vec<f32> = samples_16k
        .chunks(320)
        .map(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt())
        .collect();
    let first = frame_rms.iter().position(|&r| r >= 0.015).unwrap_or(0);
    let last = frame_rms.iter().rposition(|&r| r >= 0.015).unwrap_or(0);
    let (mut cur, mut max_sil) = (0usize, 0usize);
    if last > first {
        for &r in &frame_rms[first..=last] {
            if r < 0.01 {
                cur += 1;
                max_sil = max_sil.max(cur);
            } else {
                cur = 0;
            }
        }
    }
    let max_internal_sil = max_sil as f32 * 0.02;
    let tail_abrupt = frame_rms
        .last()
        .map(|&l| l > 0.08 && l > rms * 0.65)
        .unwrap_or(false);
    let zcr = samples_16k
        .windows(2)
        .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
        .count() as f32
        / samples_16k.len().max(1) as f32;

    let min_s = if syllable_count < 3 {
        0.15
    } else {
        syllable_count as f32 / 8.5
    };
    let max_s = if syllable_count < 3 {
        1.8
    } else {
        (syllable_count as f32 / 1.8).max(2.5)
    };

    if rms_db < -48.0 {
        Some("무음/극저음량".into())
    } else if clip_ratio > 0.02 {
        Some("파형 클리핑 과다".into())
    } else if duration_sec < min_s || duration_sec > max_s {
        Some("음절 대비 길이 이상".into())
    } else if max_internal_sil > 1.25 {
        Some("유효 구간 내부 비정상 무음(>1.25s)".into())
    } else if tail_abrupt {
        Some("말꼬리 에너지 급단절".into())
    } else if zcr > 0.42 {
        Some("고주파 금속성 잡음 이상".into())
    } else {
        None
    }
}
