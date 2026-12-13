import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Package,
  CheckCircle2,
  Upload,
  Download,
  Pause,
  Trash2,
  Cpu,
  Zap,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Volume2,
  Play,
  Dices,
  FolderOpen,
  X,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv } from "../lib/tauri";
import type {
  EngineAutoInstallReport,
  EnginePackInfo,
  ModelCatalogItem,
  ModelRole,
  VoicePresetOption,
  VoicePreviewResult,
} from "../types/ipc";

const ROLE_LABELS: Record<ModelRole, string> = {
  LlmAnalysis: "1. 책 분석 · 번역 AI",
  TtsMain: "2. 목소리 AI",
  TtsAnchor: "2. 목소리 AI",
  AsrVerifier: "3. 발음 · 번역 검수 AI (ASR)",
  SpeakerGuard: "3. 화자 음색 지문 감시 AI (256D)",
  PdfVisionOcr: "4. PDF 정밀 변환 AI (OCR · 수식 · 표)",
};

const VOICE_DESIGN_CHIPS: Array<{ label: string; prompt: string }> = [
  {
    label: "차분한 여성 해설자",
    prompt: "Warm, calm, articulate 30s female audiobook narrator with gentle pacing",
  },
  {
    label: "중후한 남성 낭독자",
    prompt: "Deep, resonant, composed 40s male storyteller with steady warm voice",
  },
  {
    label: "밝은 20대 여성",
    prompt: "Bright, clear, lively young 20s woman voice with expressive tone",
  },
  {
    label: "부드러운 젊은 남성",
    prompt: "Soft, gentle, friendly 20s male voice with natural cadence",
  },
  {
    label: "카리스마 남성",
    prompt: "Confident, crisp, authoritative adult male voice with strong delivery",
  },
  {
    label: "따뜻한 어르신",
    prompt: "Kind, warm, gentle elderly storyteller voice with slow soothing rhythm",
  },
];

const TEST_SAMPLE_BY_LANG: Record<string, string> = {
  ko: "안녕하세요. 다운로드한 로컬 AI 목소리 테스트입니다. 차분하고 자연스러운 억양으로 이야기를 들려드립니다.",
  en: "Hello. This is a live local AI voice test in VoxForge. I will narrate your story clearly and naturally.",
  ja: "こんにちは。ダウンロードしたローカルAI音声のテストです。自然で聞き取りやすい声でお届けします。",
  zh: "你好，这是本地AI语音模型测试。我将用清晰自然的声音为您朗读这段故事。",
};

export function ModelHubPage() {
  const {
    models,
    setModels,
    profile,
    expertMode,
    autoInstallEngines,
    engineAutoStatus,
    setEngineAutoStatus,
    downloadProgress,
    setDownloadProgress,
    setNowPlaying,
    showToast,
  } = useAppStore();
  const [roleFilter, setRoleFilter] = useState<string>("ALL");
  const [packs, setPacks] = useState<EnginePackInfo[]>([]);
  const [showAllPacks, setShowAllPacks] = useState(false);
  const [autoBusy, setAutoBusy] = useState(false);

  // 목소리 모델 테스트 스튜디오 상태
  const [testModel, setTestModel] = useState<ModelCatalogItem | null>(null);
  const [testPresets, setTestPresets] = useState<VoicePresetOption[]>([]);
  const [testPresetId, setTestPresetId] = useState<string>("");
  const [testLang, setTestLang] = useState<string>("ko");
  const [testText, setTestText] = useState<string>(TEST_SAMPLE_BY_LANG.ko);
  const [testPrompt, setTestPrompt] = useState<string>(VOICE_DESIGN_CHIPS[0].prompt);
  const [testRefWav, setTestRefWav] = useState<string>("");
  const [testRefText, setTestRefText] = useState<string>("");
  const [testSpeed, setTestSpeed] = useState<number>(1.0);
  const [testSeed, setTestSeed] = useState<number>(42);
  const [testBusy, setTestBusy] = useState<boolean>(false);
  const [testResult, setTestResult] = useState<VoicePreviewResult | null>(null);

  const reloadModels = async () => {
    const list = await ipc<ModelCatalogItem[]>("get_model_catalog");
    setModels(list);
  };

  const reloadPacks = async () => {
    if (!isTauriEnv()) return;
    try {
      const list = await ipc<EnginePackInfo[]>("list_engine_packs");
      setPacks(list);
    } catch {
      // ignore in browser preview
    }
  };

  useEffect(() => {
    reloadPacks();
  }, []);

  const openVoiceTestStudio = async (m: ModelCatalogItem) => {
    setTestModel(m);
    setTestResult(null);
    const defaultLang = m.model_id === "kokoro_82m_en" ? "en" : "ko";
    setTestLang(defaultLang);
    setTestText(TEST_SAMPLE_BY_LANG[defaultLang] ?? TEST_SAMPLE_BY_LANG.ko);
    try {
      const presets = await ipc<VoicePresetOption[]>("get_tts_model_voice_presets", {
        modelId: m.model_id,
      });
      setTestPresets(presets);
      setTestPresetId(presets[0]?.id ?? "");
    } catch {
      setTestPresets([]);
      setTestPresetId("");
    }
  };

  const handleRunVoicePreview = async (overridePreset?: string, overrideSeed?: number) => {
    if (!testModel) return;
    setTestBusy(true);
    try {
      const usedPreset = overridePreset ?? testPresetId;
      const usedSeed = overrideSeed ?? testSeed;
      const res = await ipc<VoicePreviewResult>("preview_tts_model_voice", {
        modelId: testModel.model_id,
        text: testText,
        lang: testLang,
        presetSlot: usedPreset || null,
        voicePrompt: testPrompt || null,
        refWavPath: testRefWav || null,
        refText: testRefText || null,
        seed: usedSeed,
        speedRate: testSpeed,
      });
      setTestResult(res);
      setNowPlaying({
        url: res.audio_data_url,
        label: `🎧 테스트 · ${res.engine_used}${res.preset_used ? ` [${res.preset_used}]` : ""}`,
      });
      showToast(
        "pass",
        `AI 목소리 테스트 생성 완료 (${res.engine_used} · ${(res.elapsed_ms / 1000).toFixed(1)}초 소요)`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setTestBusy(false);
    }
  };

  const handlePickTestRefWav = async () => {
    if (!isTauriEnv()) return;
    const selected = await open({
      multiple: false,
      filters: [{ name: "WAV 오디오 샘플", extensions: ["wav"] }],
    });
    if (selected && !Array.isArray(selected)) {
      setTestRefWav(selected);
    }
  };

  const handleEnsureRequiredEngines = async () => {
    setAutoBusy(true);
    try {
      const rep = await ipc<EngineAutoInstallReport>("ensure_recommended_engine_packs");
      setEngineAutoStatus(rep);
      await reloadPacks();
      showToast(rep.failed_packs.length > 0 ? "warn" : "pass", rep.summary_message);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setAutoBusy(false);
    }
  };

  const handleDownloadModel = async (m: ModelCatalogItem) => {
    try {
      showToast("info", `'${m.display_name}' 이어받기 다운로드를 시작합니다...`);
      const msg = await ipc<string>("download_model", { modelId: m.model_id });
      setDownloadProgress(m.model_id, null);
      await reloadModels();
      showToast("pass", msg);
    } catch (e) {
      setDownloadProgress(m.model_id, null);
      showToast("error", String(e));
    }
  };

  const handlePauseDownload = async (modelId: string) => {
    try {
      await ipc("cancel_model_download", { modelId });
      setDownloadProgress(modelId, null);
      showToast("info", "다운로드를 일시정지했습니다. 다시 누르면 이어서 받습니다.");
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleDeleteModel = async (m: ModelCatalogItem) => {
    try {
      const freed = await ipc<number>("delete_model", { modelId: m.model_id });
      await reloadModels();
      showToast(
        "info",
        `'${m.display_name}' 삭제 완료 (${(freed / 1e9).toFixed(2)} GB 확보)`
      );
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleSetDefault = async (m: ModelCatalogItem) => {
    try {
      await ipc("set_default_model", { role: m.role, modelId: m.model_id });
      await reloadModels();
      showToast("pass", `'${m.display_name}'을(를) 기본 모델로 지정했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleDownloadPack = async (p: EnginePackInfo) => {
    try {
      showToast("info", `'${p.display_name}' 다운로드 및 설치를 시작합니다...`);
      const msg = await ipc<string>("download_engine_pack", { packId: p.pack_id });
      setDownloadProgress(p.pack_id, null);
      await reloadPacks();
      showToast("pass", msg);
    } catch (e) {
      setDownloadProgress(p.pack_id, null);
      showToast("error", String(e));
    }
  };

  const handleRegisterCustom = async () => {
    if (!isTauriEnv()) return;
    try {
      const file = await open({
        multiple: false,
        filters: [{ name: "AI 모델", extensions: ["gguf", "onnx"] }],
      });
      if (!file || Array.isArray(file)) return;
      const summary = await ipc<string>("register_custom_model", {
        role: "LlmAnalysis",
        filePath: file,
      });
      showToast("pass", summary);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const filtered =
    roleFilter === "ALL"
      ? models
      : roleFilter === "TtsMain"
      ? models.filter((m) => m.role === "TtsMain" || m.role === "TtsAnchor")
      : roleFilter === "VERIFY_GROUP"
      ? models.filter((m) => m.role === "AsrVerifier" || m.role === "SpeakerGuard")
      : models.filter((m) => m.role === roleFilter);

  const recommendedPacks = packs.filter((p) => {
    if (!profile) return true;
    if (!profile.has_avx2) return p.target_device === "cpu_legacy";
    if (profile.gpu.supports_cuda && profile.gpu.vram_gb >= 4.0) return p.target_device === "cuda";
    if (profile.gpu.supports_vulkan && profile.gpu.vram_gb >= 4.0)
      return p.target_device === "vulkan";
    return false;
  });
  const visiblePacks = showAllPacks
    ? packs
    : recommendedPacks.length > 0
    ? recommendedPacks
    : packs.slice(0, 2);

  const compatBadge = (m: ModelCatalogItem) => {
    if (m.compatibility === "Optimal") {
      return (
        <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
          ✓ 쾌적
        </span>
      );
    }
    if (m.compatibility === "Caution") {
      return (
        <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-warn)]/15 text-[var(--color-status-warn)]">
          ▲ 주의
        </span>
      );
    }
    return (
      <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-lock)]/20 text-[var(--color-status-lock)]">
        🔒 사양 부족
      </span>
    );
  };

  return (
    <div className="p-6 max-w-6xl mx-auto space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-extrabold flex items-center gap-2">
            <Package className="w-6 h-6 text-[var(--color-accent-500)]" /> 모델 허브 · 필수 엔진 자동설치 & AI 모델
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            내 PC 환경({profile?.tier_label ?? "진단 중"})에 맞는 CPU/GPU 필수 엔진은 자동 설치되며, 원하는 AI 모델을 1클릭 이어받기합니다.
          </p>
        </div>
        <button
          onClick={handleRegisterCustom}
          className="px-3.5 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1.5"
        >
          <Upload className="w-3.5 h-3.5" /> 커스텀 .gguf/.onnx 드라이런 등록
        </button>
      </div>

      {/* 필수 엔진 자동 설치 상태 배너 + 가속팩 목록 */}
      <section className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="space-y-1">
            <div className="flex items-center gap-2 text-sm font-bold">
              {profile?.gpu.name ? (
                <Zap className="w-4 h-4 text-[var(--color-accent-500)]" />
              ) : (
                <Cpu className="w-4 h-4 text-[var(--color-status-info)]" />
              )}
              <span>
                필수 엔진 자동 관리 ·{" "}
                {autoInstallEngines ? (
                  <span className="text-[var(--color-status-pass)]">자동 설치 켜짐</span>
                ) : (
                  <span className="text-[var(--color-text-muted)]">수동 모드</span>
                )}
              </span>
            </div>
            <p className="text-xs text-[var(--color-text-secondary)]">
              {engineAutoStatus?.summary_message ??
                (!profile?.has_avx2
                  ? "구형 CPU(non-AVX2) 감지됨 — 호환 안전 엔진팩을 자동 설치합니다."
                  : profile?.gpu.name
                  ? `${profile.gpu.name} (${profile.gpu.vram_gb.toFixed(1)}GB VRAM) 감지됨 — 기본 CPU 번들 외 GPU 가속팩을 자동 설치합니다.`
                  : "기본 CPU 엔진(llama-cpu · CrispASR CPU · FFmpeg)이 이미 내장되어 즉시 사용할 수 있습니다.")}
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              disabled={autoBusy}
              onClick={handleEnsureRequiredEngines}
              className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${autoBusy ? "animate-spin" : ""}`} />
              {autoBusy ? "점검·설치 중..." : "사양 맞춤 자동 설치 점검"}
            </button>
            {packs.length > 0 && (
              <button
                onClick={() => setShowAllPacks(!showAllPacks)}
                className="text-xs text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] underline"
              >
                {showAllPacks ? "추천 팩만 보기" : `전체 ${packs.length}종 보기`}
              </button>
            )}
          </div>
        </div>

        {packs.length > 0 && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            {visiblePacks.map((p) => {
              const live = downloadProgress[p.pack_id];
              const pct =
                live && live.totalBytes > 0
                  ? Math.min(100, Math.round((live.downloadedBytes / live.totalBytes) * 100))
                  : 0;
              return (
                <div
                  key={p.pack_id}
                  className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] flex items-center justify-between gap-3"
                >
                  <div className="min-w-0">
                    <div className="text-xs font-bold truncate">{p.display_name}</div>
                    <div className="text-[11px] text-[var(--color-text-secondary)] mt-0.5">
                      {p.description} (약 {p.est_size_mb} MB)
                    </div>
                    {live && (
                      <div className="mt-1.5 text-[11px] font-mono text-[var(--color-accent-500)]">
                        {live.stage === "extracting"
                          ? "격리 폴더에 압축 해제 중..."
                          : `자동 다운로드 중 ${pct}%`}
                      </div>
                    )}
                  </div>
                  {p.installed ? (
                    <span className="px-2.5 py-1 rounded-lg text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)] shrink-0">
                      ✓ 설치됨
                    </span>
                  ) : live ? (
                    <button
                      onClick={() => handlePauseDownload(p.pack_id)}
                      className="px-2.5 py-1.5 rounded-lg bg-[var(--color-status-warn)] text-[#121316] text-xs font-bold shrink-0"
                    >
                      취소
                    </button>
                  ) : (
                    <button
                      onClick={() => handleDownloadPack(p)}
                      className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold shrink-0 flex items-center gap-1"
                    >
                      <Download className="w-3.5 h-3.5" /> 설치
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* 통합 역할 필터 칩 (목소리 창조 모델은 2. 목소리 AI로 통합, 4. PDF 정밀 변환 AI 추가) */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap gap-2">
          {[
            ["ALL", "전체"],
            ["LlmAnalysis", "1. 책 분석 · 번역 AI"],
            ["TtsMain", "2. 목소리 AI (낭독 · 창조 통합)"],
            ["VERIFY_GROUP", "3. 발음 · 음색 검수 AI"],
            ["PdfVisionOcr", "4. PDF 정밀 변환 AI (OCR · 수식 · 표)"],
          ].map(([k, label]) => (
            <button
              key={k}
              onClick={() => setRoleFilter(k)}
              className={`px-3 py-1.5 rounded-full text-xs font-semibold ${
                roleFilter === k
                  ? "bg-[var(--color-accent-500)] text-[#121316]"
                  : "bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
              }`}
            >
              {label}
            </button>
          ))}
        </div>
        {roleFilter === "PdfVisionOcr" && (
          <button
            onClick={() => useAppStore.getState().setTab("bench")}
            className="px-3 py-1.5 rounded-xl bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] border border-[var(--color-accent-500)]/40 text-xs font-bold"
          >
            📄 PDF → MD 비교실에서 내 문서 테스트 →
          </button>
        )}
      </div>

      {roleFilter === "PdfVisionOcr" && (
        <div className="p-3.5 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs text-[var(--color-text-secondary)] space-y-1">
          <div className="font-bold text-[var(--color-text-primary)]">
            💡 하이브리드 PDF → Markdown 정밀 변환 가이드 (Zero-Python 네이티브 GGUF)
          </div>
          <p>
            • <b>일반 텍스트 PDF</b>: 내장 고속 <code>unpdf</code>(0GB)가 1초 만에 무료 변환 ·{" "}
            <b>한국어/스캔/CPU 겸용</b>: <b>Surya OCR 2.5</b>(Marker 계열) ·{" "}
            <b>수식·다단 논문·한중일</b>: <b>MinerU 2.5 Pro 1.2B</b> ·{" "}
            <b>그림·도표 설명+최고 품질(GPU)</b>: <b>Chandra OCR 2</b> ·{" "}
            <b>영문 표 초경량 CPU</b>: <b>Granite-Docling 258M</b>(IBM Docling)
          </p>
        </div>
      )}

      {/* 🎧 목소리 AI 모델 테스트 스튜디오 (다운로드한 목소리 모델 즉시 들어보기 · Windows 기계음 제외) */}
      {testModel && (
        <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border-2 border-[var(--color-accent-500)]/60 shadow-lg space-y-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-base font-extrabold flex items-center gap-1.5">
                  <Volume2 className="w-5 h-5 text-[var(--color-accent-500)]" />
                  목소리 모델 테스트 · {testModel.display_name}
                </h2>
                <span className="px-2 py-0.5 rounded-full text-[10px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
                  로컬 AI 실음성 · Windows 기계음 제외
                </span>
              </div>
              <p className="text-xs text-[var(--color-text-secondary)] mt-1">
                다운로드한 모델의 성우·톤을 바꿔가며 바로 들어볼 수 있습니다. 마음에 드는 모델은 [기본 지정] 후 3단계에서 캐릭터별로 적용하세요.
              </p>
            </div>
            <button
              onClick={() => setTestModel(null)}
              className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-xs font-semibold flex items-center gap-1"
            >
              <X className="w-3.5 h-3.5" /> 테스트 닫기
            </button>
          </div>

          {/* 1) 내장 성우 프리셋이 있는 모델 (Supertonic 3 10종 / Qwen3 CustomVoice 9종 / Kokoro) */}
          {testPresets.length > 0 && (
            <div className="space-y-2">
              <div className="text-xs font-bold text-[var(--color-text-secondary)]">
                성우 / 음색 선택 ({testPresets.length}종) — 클릭해서 다른 목소리로 바꿔 들어보세요
              </div>
              <div className="grid grid-cols-2 sm:grid-cols-5 gap-1.5">
                {testPresets.map((p) => {
                  const active = testPresetId === p.id;
                  return (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => setTestPresetId(p.id)}
                      className={`px-2.5 py-2 rounded-xl border text-left transition ${
                        active
                          ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)] text-[var(--color-text-primary)]"
                          : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)] hover:border-[var(--color-border-strong)]"
                      }`}
                    >
                      <div className="text-xs font-bold truncate">{p.label}</div>
                    </button>
                  );
                })}
              </div>
              {testPresets.find((p) => p.id === testPresetId) && (
                <div className="text-[11px] text-[var(--color-text-secondary)] bg-[var(--color-bg-elevated)] px-3 py-1.5 rounded-lg">
                  💡 {testPresets.find((p) => p.id === testPresetId)?.description}
                </div>
              )}
            </div>
          )}

          {/* 2) VoiceDesign / CustomVoice 스타일 묘사 입력 + 빠른 프리셋 칩 */}
          {(testModel.supports_voice_design ||
            testModel.backend === "crispasr_qwen3_customvoice") && (
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <label className="text-xs font-bold text-[var(--color-text-secondary)]">
                  {testModel.supports_voice_design
                    ? "목소리 분위기 묘사 (영문/한글 — VoiceDesign이 새 음색 창조)"
                    : "감정 · 낭독 스타일 지시 (선택 사항)"}
                </label>
                {testModel.supports_voice_design && (
                  <button
                    type="button"
                    disabled={testBusy}
                    onClick={() => {
                      const nextSeed = Math.floor(Math.random() * 90000) + 1000;
                      setTestSeed(nextSeed);
                      handleRunVoicePreview(undefined, nextSeed);
                    }}
                    className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-[11px] font-bold flex items-center gap-1"
                  >
                    <Dices className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                    다른 음색 시드로 바로 뽑기 (#{testSeed})
                  </button>
                )}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {VOICE_DESIGN_CHIPS.map((chip) => (
                  <button
                    key={chip.label}
                    type="button"
                    onClick={() => setTestPrompt(chip.prompt)}
                    className={`px-2.5 py-1 rounded-full text-[11px] font-semibold border ${
                      testPrompt === chip.prompt
                        ? "bg-[var(--color-accent-500)] text-[#121316] border-[var(--color-accent-500)]"
                        : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
                    }`}
                  >
                    {chip.label}
                  </button>
                ))}
              </div>
              <input
                value={testPrompt}
                onChange={(e) => setTestPrompt(e.target.value)}
                placeholder="예: Warm, calm 30s Korean female narrator with soft breathing"
                className="w-full px-3 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs outline-none"
              />
            </div>
          )}

          {/* 3) Qwen3-TTS 0.6B Base (목소리 복제 모델): 참조 WAV 선택 옵션 */}
          {testModel.supports_cloning && (
            <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="text-xs font-bold">
                  목소리 복제 참조 WAV (비워두면 공식 기본 AI 보이스팩으로 테스트)
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={handlePickTestRefWav}
                    className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1"
                  >
                    <FolderOpen className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                    샘플 WAV 선택
                  </button>
                  {testRefWav && (
                    <button
                      type="button"
                      onClick={() => {
                        setTestRefWav("");
                        setTestRefText("");
                      }}
                      className="px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] text-[11px]"
                    >
                      기본팩으로 초기화
                    </button>
                  )}
                </div>
              </div>
              {testRefWav && (
                <div className="space-y-1.5">
                  <div className="text-[11px] font-mono text-[var(--color-status-info)] truncate">
                    선택됨: {testRefWav}
                  </div>
                  <input
                    value={testRefText}
                    onChange={(e) => setTestRefText(e.target.value)}
                    placeholder="참조 WAV 안에서 말하는 실제 대사를 적어주면 복제 정확도가 높아집니다"
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs"
                  />
                </div>
              )}
            </div>
          )}

          {/* 언어 · 속도 · 테스트 문장 */}
          <div className="grid grid-cols-1 md:grid-cols-4 gap-2.5">
            <select
              value={testLang}
              onChange={(e) => {
                const next = e.target.value;
                setTestLang(next);
                if (TEST_SAMPLE_BY_LANG[next]) {
                  setTestText(TEST_SAMPLE_BY_LANG[next]);
                }
              }}
              className="px-3 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs font-semibold"
            >
              {testModel.supported_langs.map((lc) => (
                <option key={lc} value={lc} className="bg-[#1A1C21]">
                  언어: {lc.toUpperCase()}
                </option>
              ))}
            </select>
            <label className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs">
              <span>속도</span>
              <input
                type="number"
                min={0.7}
                max={1.4}
                step={0.05}
                value={testSpeed}
                onChange={(e) => setTestSpeed(Number(e.target.value) || 1.0)}
                className="w-16 bg-transparent text-right font-mono outline-none"
              />
            </label>
            <input
              value={testText}
              onChange={(e) => setTestText(e.target.value)}
              placeholder="테스트로 읽어볼 문장을 입력하세요"
              className="md:col-span-2 px-3 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs outline-none"
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3">
            <button
              type="button"
              disabled={testBusy}
              onClick={() => handleRunVoicePreview()}
              className="px-4 py-2.5 rounded-xl bg-[var(--color-accent-500)] hover:bg-[var(--color-accent-600)] text-[#121316] font-extrabold text-xs flex items-center gap-1.5 disabled:opacity-50"
            >
              <Play className="w-4 h-4" />
              {testBusy ? "로컬 AI 목소리 생성 중..." : "▶ AI 목소리 생성 & 바로 듣기"}
            </button>

            {testResult && (
              <div className="flex flex-wrap items-center gap-2.5 flex-1 min-w-[260px]">
                <audio controls src={testResult.audio_data_url} className="h-8 flex-1 min-w-[200px]" />
                <span className="text-[11px] font-mono text-[var(--color-status-pass)] shrink-0">
                  {testResult.active_device.toUpperCase()} · {(testResult.elapsed_ms / 1000).toFixed(1)}초 생성 ·{" "}
                  {(testResult.duration_ms / 1000).toFixed(1)}초 음성
                </span>
              </div>
            )}
          </div>
        </section>
      )}

      {/* 모델 카드 그리드 */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {filtered.map((m) => {
          const live = downloadProgress[m.model_id];
          const pct =
            live && live.totalBytes > 0
              ? Math.min(100, Math.round((live.downloadedBytes / live.totalBytes) * 100))
              : 0;
          const isInstalled = m.install_state.kind === "Installed";
          const isDefault = m.install_state.kind === "Installed" && m.install_state.is_default;
          const isBuiltin = m.download_size_gb === 0;
          const isVoiceModel = m.role === "TtsMain" || m.role === "TtsAnchor";

          return (
            <div
              key={m.model_id}
              className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex flex-col justify-between gap-3"
            >
              <div className="space-y-2">
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <div className="text-[11px] text-[var(--color-text-muted)] font-semibold flex flex-wrap items-center gap-1.5">
                      <span>
                        {ROLE_LABELS[m.role]} {expertMode ? `· ${m.backend}` : ""}
                      </span>
                      {m.supports_voice_design && (
                        <span className="px-1.5 py-0.5 rounded bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] text-[10px] font-bold inline-flex items-center gap-0.5">
                          <Sparkles className="w-2.5 h-2.5" /> 목소리 창조 · 단독 낭독
                        </span>
                      )}
                      {m.uncensored_verbatim && m.role === "LlmAnalysis" && !isBuiltin && (
                        <span className="px-1.5 py-0.5 rounded bg-[var(--color-status-info)]/15 text-[var(--color-status-info)] text-[10px] font-bold inline-flex items-center gap-0.5">
                          <ShieldCheck className="w-2.5 h-2.5" /> 검열제거 · 본문 그대로
                        </span>
                      )}
                    </div>
                    <h3 className="font-bold text-sm mt-0.5">
                      {m.display_name}{" "}
                      {m.is_new && (
                        <span className="ml-1 px-1.5 py-0.5 rounded bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] text-[10px]">
                          ✨ NEW
                        </span>
                      )}
                    </h3>
                  </div>
                  {compatBadge(m)}
                </div>

                <p className="text-xs text-[var(--color-text-secondary)]">{m.short_guide}</p>

                {m.incompat_reason && (
                  <div className="text-[11px] text-[var(--color-status-warn)] bg-[var(--color-status-warn)]/10 px-2.5 py-1.5 rounded-lg">
                    {m.incompat_reason}
                  </div>
                )}

                <div className="flex flex-wrap gap-1.5 text-[11px]">
                  <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)] font-mono">
                    용량 {m.download_size_gb.toFixed(2)} GB
                  </span>
                  <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)] font-mono">
                    필요 RAM {m.min_available_ram_gb} GB
                  </span>
                  <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)]">
                    장치: {m.supported_devices.join(" / ").toUpperCase()}
                  </span>
                  <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)]">
                    언어: {m.supported_langs.slice(0, 4).join(", ").toUpperCase()}
                    {m.supported_langs.length > 4 ? ` +${m.supported_langs.length - 4}` : ""}
                  </span>
                </div>

                <div className="grid grid-cols-3 gap-2 text-[11px] pt-1">
                  <div>
                    속도: {"●".repeat(m.scores.speed)}
                    {"○".repeat(5 - m.scores.speed)}
                  </div>
                  <div>
                    품질: {"●".repeat(m.scores.quality)}
                    {"○".repeat(5 - m.scores.quality)}
                  </div>
                  <div>
                    부담: {"●".repeat(m.scores.ram_burden)}
                    {"○".repeat(5 - m.scores.ram_burden)}
                  </div>
                </div>

                {live && (
                  <div className="pt-1 space-y-1">
                    <div className="flex justify-between text-[11px] font-mono text-[var(--color-accent-500)]">
                      <span>
                        {pct}% ({(live.downloadedBytes / 1e6).toFixed(1)} /{" "}
                        {(live.totalBytes / 1e6).toFixed(1)} MB)
                      </span>
                      <span>{live.speedMbps.toFixed(1)} MB/s</span>
                    </div>
                    <div className="w-full h-2 rounded-full bg-[var(--color-bg-elevated)] overflow-hidden">
                      <div
                        className="h-full bg-[var(--color-accent-500)] transition-all"
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                  </div>
                )}
              </div>

              <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--color-border-subtle)]">
                <div className="flex flex-wrap gap-1">
                  {m.tags.slice(0, 3).map((t) => (
                    <span
                      key={t}
                      className="text-[10px] px-2 py-0.5 rounded-full bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]"
                    >
                      #{t}
                    </span>
                  ))}
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  {live ? (
                    <button
                      onClick={() => handlePauseDownload(m.model_id)}
                      className="px-3 py-1.5 rounded-lg bg-[var(--color-status-warn)] text-[#121316] text-xs font-bold flex items-center gap-1"
                    >
                      <Pause className="w-3.5 h-3.5" /> 일시정지
                    </button>
                  ) : isInstalled ? (
                    <>
                      {isVoiceModel && (
                        <button
                          onClick={() => openVoiceTestStudio(m)}
                          className={`px-2.5 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 border ${
                            testModel?.model_id === m.model_id
                              ? "bg-[var(--color-accent-500)] text-[#121316] border-[var(--color-accent-500)]"
                              : "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] border-[var(--color-accent-500)]/40 hover:bg-[var(--color-accent-500)] hover:text-[#121316]"
                          }`}
                          title="이 AI 모델의 목소리를 바로 생성해 들어봅니다"
                        >
                          <Volume2 className="w-3.5 h-3.5" /> 목소리 테스트
                        </button>
                      )}
                      <button
                        onClick={() => handleSetDefault(m)}
                        className={`px-3 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 ${
                          isDefault
                            ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]"
                            : "bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)]"
                        }`}
                      >
                        <CheckCircle2 className="w-3.5 h-3.5" />
                        {isDefault ? "기본 사용 중" : "기본 지정"}
                      </button>
                      {!isBuiltin && (
                        <button
                          onClick={() => handleDeleteModel(m)}
                          className="p-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-[var(--color-text-muted)] hover:text-[var(--color-status-fail)]"
                          title="모델 파일 삭제"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </>
                  ) : (
                    <button
                      disabled={m.compatibility === "Incompatible"}
                      onClick={() => handleDownloadModel(m)}
                      className={`px-3 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 ${
                        m.compatibility === "Incompatible"
                          ? "bg-[var(--color-bg-elevated)] text-[var(--color-text-muted)] cursor-not-allowed"
                          : "bg-[var(--color-accent-500)] text-[#121316]"
                      }`}
                    >
                      <Download className="w-3.5 h-3.5" /> 다운로드
                    </button>
                  )}
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
