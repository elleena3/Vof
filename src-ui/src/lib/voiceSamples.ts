/**
 * 모델 허브 [목소리 테스트]와 3단계 [성우 프리셋 빠른 미리듣기]가
 * 동일한 디스크 영구 캐시 키를 100% 공유하도록 언어별 기본 테스트 문장을 통합 관리합니다.
 */
export const DEFAULT_VOICE_SAMPLE_BY_LANG: Record<string, string> = {
  ko: "안녕하세요. 다운로드한 로컬 AI 목소리 테스트입니다. 차분하고 자연스러운 억양으로 이야기를 들려드립니다.",
  en: "Hello. This is a live local AI voice test in VoxForge. I will narrate your story clearly and naturally.",
  ja: "こんにちは。ダウンロードしたローカルAI音声のテストです。自然で聞き取りやすい声でお届けします。",
  zh: "你好，这是本地AI语音模型测试。我将用清晰自然的声音为您朗读这段故事。",
};

export function defaultVoiceSampleForLang(lang: string | null | undefined, modelId?: string): string {
  const norm = (lang ?? "").trim().toLowerCase();
  if (norm && norm !== "original" && DEFAULT_VOICE_SAMPLE_BY_LANG[norm]) {
    return DEFAULT_VOICE_SAMPLE_BY_LANG[norm];
  }
  if (modelId === "kokoro_82m_en") {
    return DEFAULT_VOICE_SAMPLE_BY_LANG.en;
  }
  return DEFAULT_VOICE_SAMPLE_BY_LANG.ko;
}

export function effectivePreviewLang(lang: string | null | undefined, modelId?: string): string {
  const norm = (lang ?? "").trim().toLowerCase();
  if (norm && norm !== "original") {
    return norm;
  }
  return modelId === "kokoro_82m_en" ? "en" : "ko";
}
