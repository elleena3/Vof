use ndarray::Array3;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f32::consts::PI;

fn hz_to_mel_htk(hz: f32) -> f32 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

fn mel_to_hz_htk(mel: f32) -> f32 {
    700.0 * (10.0f32.powf(mel / 2595.0) - 1.0)
}

fn build_mel_filterbank(
    n_mels: usize,
    n_fft: usize,
    sample_rate: f32,
    f_min: f32,
    f_max: f32,
) -> Vec<Vec<f32>> {
    let n_bins = n_fft / 2 + 1;
    let mel_min = hz_to_mel_htk(f_min);
    let mel_max = hz_to_mel_htk(f_max);
    let mut mel_points = Vec::with_capacity(n_mels + 2);
    for i in 0..(n_mels + 2) {
        let m = mel_min + (mel_max - mel_min) * (i as f32) / ((n_mels + 1) as f32);
        mel_points.push(mel_to_hz_htk(m));
    }
    let bin_points: Vec<f32> = mel_points
        .iter()
        .map(|&hz| hz * (n_fft as f32) / sample_rate)
        .collect();

    let mut bank = vec![vec![0.0f32; n_bins]; n_mels];
    for m in 0..n_mels {
        let left = bin_points[m];
        let center = bin_points[m + 1];
        let right = bin_points[m + 2];
        for (k, slot) in bank[m].iter_mut().enumerate() {
            let kf = k as f32;
            if kf > left && kf < center {
                *slot = (kf - left) / (center - left).max(1e-6);
            } else if kf >= center && kf < right {
                *slot = (right - kf) / (right - center).max(1e-6);
            }
        }
    }
    bank
}

fn compute_log_mel_frames(
    pcm_16k: &[f32],
    scale: f32,
    pre_emphasis: f32,
    use_hamming: bool,
    n_mels: usize,
    f_min: f32,
    f_max: f32,
) -> Vec<Vec<f32>> {
    let frame_len = 400usize; // 25ms @ 16kHz
    let hop_len = 160usize;   // 10ms @ 16kHz
    let n_fft = 512usize;
    let n_bins = n_fft / 2 + 1;

    if pcm_16k.len() < frame_len {
        return vec![vec![0.0f32; n_mels]];
    }

    // Scaling + Pre-emphasis
    let mut pre = Vec::with_capacity(pcm_16k.len());
    for (i, &s) in pcm_16k.iter().enumerate() {
        let cur = s * scale;
        let prev = if i == 0 { cur } else { pcm_16k[i - 1] * scale };
        pre.push(cur - pre_emphasis * prev);
    }

    let window: Vec<f32> = (0..frame_len)
        .map(|n| {
            let theta = 2.0 * PI * (n as f32) / ((frame_len - 1) as f32);
            if use_hamming {
                0.54 - 0.46 * theta.cos()
            } else {
                0.5 - 0.5 * theta.cos()
            }
        })
        .collect();

    let mel_bank = build_mel_filterbank(n_mels, n_fft, 16_000.0, f_min, f_max);
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n_fft);

    let n_frames = (pre.len() - frame_len) / hop_len + 1;
    let mut frames = Vec::with_capacity(n_frames);
    let mut buf = vec![Complex::new(0.0f32, 0.0f32); n_fft];

    for f_idx in 0..n_frames {
        let start = f_idx * hop_len;
        for i in 0..frame_len {
            buf[i] = Complex::new(pre[start + i] * window[i], 0.0);
        }
        for slot in buf.iter_mut().skip(frame_len) {
            *slot = Complex::new(0.0, 0.0);
        }
        fft.process(&mut buf);

        let power: Vec<f32> = buf[..n_bins].iter().map(|c| c.norm_sqr()).collect();
        let mut mel_frame = vec![0.0f32; n_mels];
        for m in 0..n_mels {
            let energy: f32 = mel_bank[m]
                .iter()
                .zip(power.iter())
                .map(|(&w, &p)| w * p)
                .sum();
            mel_frame[m] = energy.max(1e-10).ln();
        }
        frames.push(mel_frame);
    }
    frames
}

/// WeSpeaker ResNet34 ONNX 전용: 16-bit 스케일(* 32768.0) + Hamming + 80-bin Kaldi Fbank + 발화별 CMN
/// 출력 shape: [1, T, 80]
pub fn compute_wespeaker_kaldi_fbank_80(pcm_16k: &[f32]) -> Array3<f32> {
    let mut frames = compute_log_mel_frames(pcm_16k, 32768.0, 0.97, true, 80, 20.0, 7600.0);
    let t = frames.len().max(1);
    let mut mean = [0.0f32; 80];
    for f in &frames {
        for (m, &v) in f.iter().enumerate() {
            mean[m] += v;
        }
    }
    for m in &mut mean {
        *m /= t as f32;
    }
    for f in &mut frames {
        for (m, v) in f.iter_mut().enumerate() {
            *v -= mean[m];
        }
    }
    let mut arr = Array3::<f32>::zeros((1, t, 80));
    for (ti, f) in frames.iter().enumerate() {
        for (mi, &val) in f.iter().enumerate() {
            arr[[0, ti, mi]] = val;
        }
    }
    arr
}

/// Cohere Transcribe 2 ONNX(선택적 직접 추론) 전용: [-1.0, 1.0] + Hann + 128-bin NeMo Log-Mel + 채널별 정규화
/// 출력 shape: [1, 128, T]
pub fn compute_cohere_nemo_fbank_128(pcm_16k: &[f32]) -> Array3<f32> {
    let frames = compute_log_mel_frames(pcm_16k, 1.0, 0.97, false, 128, 0.0, 8000.0);
    let t = frames.len().max(1);
    let mut mean = [0.0f32; 128];
    let mut var = [0.0f32; 128];
    for f in &frames {
        for (m, &v) in f.iter().enumerate() {
            mean[m] += v;
        }
    }
    for m in &mut mean {
        *m /= t as f32;
    }
    for f in &frames {
        for (m, &v) in f.iter().enumerate() {
            let d = v - mean[m];
            var[m] += d * d;
        }
    }
    let mut arr = Array3::<f32>::zeros((1, 128, t));
    for (ti, f) in frames.iter().enumerate() {
        for (mi, &val) in f.iter().enumerate() {
            let std = (var[mi] / (t as f32)).sqrt().max(1e-5);
            arr[[0, mi, ti]] = (val - mean[mi]) / std;
        }
    }
    arr
}
