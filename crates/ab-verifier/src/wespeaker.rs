use crate::fbank::compute_wespeaker_kaldi_fbank_80;
use ab_downloader::init_isolated_ort;
use anyhow::{anyhow, Result};
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

/// 격리 ONNX Runtime DLL 기반 WeSpeaker ResNet34 256차원 화자 음색 임베딩 추출기.
/// non-AVX2 구형 CPU에서는 `init_isolated_ort`가 크래시(SIGILL) 없이 안전하게 에러를 반환합니다.
pub struct WeSpeakerGuard {
    session: Session,
    input_name: String,
}

impl WeSpeakerGuard {
    pub fn load(model_path: &Path, runtime_dir: &Path, has_avx2: bool) -> Result<Self> {
        let env = init_isolated_ort(runtime_dir, has_avx2)?;
        let session = Session::builder(env)
            .map_err(|e| anyhow!("WeSpeaker 세션 빌더 생성 실패: {}", e))?
            .with_intra_threads(2)
            .map_err(|e| anyhow!("WeSpeaker 스레드 설정 실패: {}", e))?
            .commit_from_file(model_path)
            .map_err(|e| anyhow!("WeSpeaker ONNX 로드 실패 ({}): {}", model_path.display(), e))?;
        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .unwrap_or_else(|| "feats".to_string());
        Ok(Self {
            session,
            input_name,
        })
    }

    /// 16kHz 모노 PCM → Kaldi 80-bin Fbank (* 32768.0) → L2 정규화 256D 화자 임베딩
    pub fn extract_embedding(&mut self, pcm_16k: &[f32]) -> Result<Vec<f32>> {
        let fbank = compute_wespeaker_kaldi_fbank_80(pcm_16k);
        let shape: [usize; 3] = [fbank.shape()[0], fbank.shape()[1], fbank.shape()[2]];
        let (flat, _) = fbank.into_raw_vec_and_offset();
        let tensor = Tensor::from_array((shape, flat))
            .map_err(|e| anyhow!("WeSpeaker 입력 텐서 변환 실패: {}", e))?;
        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => tensor])
            .map_err(|e| anyhow!("WeSpeaker 추론 실패: {}", e))?;
        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow!("WeSpeaker 출력 임베딩 추출 실패: {}", e))?;
        Ok(l2_normalize(data))
    }
}

pub fn l2_normalize(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter().map(|x| x / norm).collect()
}

pub fn embedding_to_bytes(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub fn bytes_to_embedding(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Some(out)
}
