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
  RotateCcw,
  BookmarkPlus,
  HardDrive,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv } from "../lib/tauri";
import { DEFAULT_VOICE_SAMPLE_BY_LANG } from "../lib/voiceSamples";
import {
  OmniVoiceAttrPicker,
  TtsExpertOptionsPanel,
  isExpertParamsDefault,
} from "../components/TtsExpertOptionsPanel";
import type {
  CachedVoicePreviewEntry,
  EngineAutoInstallReport,
  EnginePackInfo,
  GlobalVoiceDto,
  ModelCatalogItem,
  ModelRole,
  TtsExpertParams,
  TtsModelProfile,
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

  // 목소리 모델 테스트 스튜디오 상태 (디스크 영구 캐시 + 워밍업 서버 + 모델별 전문가 옵션)
  const [testModel, setTestModel] = useState<ModelCatalogItem | null>(null);
  const [testProfile, setTestProfile] = useState<TtsModelProfile | null>(null);
  const [testExpertParams, setTestExpertParams] = useState<TtsExpertParams>({});
  const [savingExpert, setSavingExpert] = useState<boolean>(false);
  const [testPresets, setTestPresets] = useState<VoicePresetOption[]>([]);
  const [testPresetId, setTestPresetId] = useState<string>("");
  const [testLang, setTestLang] = useState<string>("ko");
  const [testText, setTestText] = useState<string>(DEFAULT_VOICE_SAMPLE_BY_LANG.ko);
  const [testPrompt, setTestPrompt] = useState<string>(VOICE_DESIGN_CHIPS[0].prompt);
  const [testRefWav, setTestRefWav] = useState<string>("");
  const [testRefText, setTestRefText] = useState<string>("");
  const [testSpeed, setTestSpeed] = useState<number>(1.0);
  const [testSeed, setTestSeed] = useState<number>(42);
  const [testBusy, setTestBusy] = useState<boolean>(false);
  const [testResult, setTestResult] = useState<VoicePreviewResult | null>(null);
  const [cachedPreviews, setCachedPreviews] = useState<CachedVoicePreviewEntry[]>([]);
  const [cachedCountByModel, setCachedCountByModel] = useState<Record<string, number>>({});
  const [savingGlobal, setSavingGlobal] = useState<boolean>(false);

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

  const reloadAllCachedCounts = async () => {
    if (!isTauriEnv()) return;
    try {
      const all = await ipc<CachedVoicePreviewEntry[]>("list_voice_preview_cache", {
        modelId: null,
      });
      const counts: Record<string, number> = {};
      for (const item of all) {
        counts[item.model_id] = (counts[item.model_id] ?? 0) + 1;
      }
      setCachedCountByModel(counts);
    } catch {
      // ignore
    }
  };

  const reloadModelCache = async (modelId: string) => {
    if (!isTauriEnv()) return;
    try {
      const items = await ipc<CachedVoicePreviewEntry[]>("list_voice_preview_cache", {
        modelId,
      });
      setCachedPreviews(items);
      setCachedCountByModel((prev) => ({ ...prev, [modelId]: items.length }));
    } catch {
      setCachedPreviews([]);
    }
  };

  useEffect(() => {
    reloadPacks();
    reloadAllCachedCounts();
  }, []);

  const findExactCacheFor = (
    model: ModelCatalogItem | null,
    presetId: string,
    lang: string,
    text: string,
    speed: number,
    prompt: string,
    seed: number,
    refWav: string
  ): CachedVoicePreviewEntry | undefined => {
    if (!model) return undefined;
    if (!isExpertParamsDefault(testExpertParams, testProfile)) return undefined;
    const normLang = lang.trim().toLowerCase();
    const normText = text.trim();
    const normSpeed = Math.round(speed * 100);
    const isVoiceDesign = model.backend === "crispasr_qwen3_voicedesign";
    const isOmniVoice = model.backend === "crispasr_omnivoice";
    const isCustomVoice = model.backend === "crispasr_qwen3_customvoice";
    const isCosyVoice3 = model.backend.includes("cosyvoice3");
    const isPresetOnly =
      model.backend === "crispasr_supertonic" || model.backend === "crispasr_kokoro";
    const isCloneBase = model.backend === "crispasr_qwen3_tts";
    const isSeeded = model.backend === "crispasr_voxcpm2" || model.backend === "crispasr_chatterbox";
    const refBaseName = refWav ? refWav.split(/[\\/]/).pop() ?? null : null;

    return cachedPreviews.find((e) => {
      if (e.model_id !== model.model_id) return false;
      if (e.lang.toLowerCase() !== normLang) return false;
      if (Math.round(e.speed_rate * 100) !== normSpeed) return false;
      if (e.text.trim() !== normText) return false;
      if (isPresetOnly) {
        return (e.preset_slot ?? "").toLowerCase() === presetId.toLowerCase();
      }
      if (isCustomVoice) {
        return (
          (e.preset_slot ?? "").toLowerCase() === presetId.toLowerCase() &&
          (e.voice_prompt ?? "").trim() === prompt.trim()
        );
      }
      if (isCosyVoice3) {
        if (refBaseName) return (e.ref_wav_name ?? null) === refBaseName;
        return !e.ref_wav_name && (e.preset_slot ?? "").toLowerCase() === presetId.toLowerCase();
      }
      if (isVoiceDesign) {
        return (e.voice_prompt ?? "").trim() === prompt.trim() && e.seed === seed;
      }
      if (isOmniVoice) {
        return (
          (e.voice_prompt ?? "").trim() === prompt.trim() &&
          e.seed === seed &&
          (e.ref_wav_name ?? null) === refBaseName
        );
      }
      if (isCloneBase) {
        return (e.ref_wav_name ?? null) === refBaseName;
      }
      if (isSeeded) {
        return e.seed === seed && (e.ref_wav_name ?? null) === refBaseName;
      }
      return true;
    });
  };

  const openVoiceTestStudio = async (m: ModelCatalogItem) => {
    setTestModel(m);
    setTestResult(null);
    const defaultLang = m.model_id === "kokoro_82m_en" ? "en" : "ko";
    setTestLang(defaultLang);
    setTestText(DEFAULT_VOICE_SAMPLE_BY_LANG[defaultLang] ?? DEFAULT_VOICE_SAMPLE_BY_LANG.ko);
    setTestSpeed(1.0);
    setTestSeed(42);
    setTestRefWav("");
    setTestRefText("");
    try {
      const [prof, savedExpert] = await Promise.all([
        ipc<TtsModelProfile>("get_tts_model_profile", { modelId: m.model_id }),
        ipc<TtsExpertParams>("get_tts_model_expert_params", { modelId: m.model_id }),
        reloadModelCache(m.model_id),
      ]);
      setTestProfile(prof);
      setTestExpertParams(savedExpert);
      setTestPresets(prof.presets);
      setTestPresetId(prof.presets[0]?.id ?? "");
      if (prof.omnivoice_vocab) {
        setTestPrompt("female, young adult, moderate pitch");
      } else if (m.backend === "crispasr_qwen3_voicedesign") {
        setTestPrompt(VOICE_DESIGN_CHIPS[0].prompt);
      } else {
        setTestPrompt("");
      }
    } catch {
      setTestProfile(null);
      setTestExpertParams({});
      setTestPresets([]);
      setTestPresetId("");
      setTestPrompt(m.supports_voice_design ? VOICE_DESIGN_CHIPS[0].prompt : "");
    }
  };

  const handleSaveTestExpertParams = async () => {
    if (!testModel) return;
    setSavingExpert(true);
    try {
      const saved = await ipc<TtsExpertParams>("set_tts_model_expert_params", {
        modelId: testModel.model_id,
        params: testExpertParams,
      });
      setTestExpertParams(saved);
      showToast(
        "pass",
        `'${testModel.display_name}' 전문가 옵션을 저장했습니다. 3·4단계 오디오북 제작에도 자동 적용됩니다.`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setSavingExpert(false);
    }
  };

  const handleResetTestExpertParams = async () => {
    if (!testModel) return;
    setSavingExpert(true);
    try {
      const reset = await ipc<TtsExpertParams>("set_tts_model_expert_params", {
        modelId: testModel.model_id,
        params: null,
      });
      setTestExpertParams(reset);
      showToast("info", `'${testModel.display_name}' 옵션을 오디오북 최적 기본값으로 복원했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setSavingExpert(false);
    }
  };

  const handlePlayCachedEntry = async (entry: CachedVoicePreviewEntry, restoreControls = false) => {
    if (restoreControls) {
      if (entry.preset_slot) setTestPresetId(entry.preset_slot);
      if (entry.voice_prompt != null) setTestPrompt(entry.voice_prompt);
      setTestLang(entry.lang);
      setTestSpeed(entry.speed_rate);
      setTestText(entry.text);
      setTestSeed(entry.seed);
    }
    try {
      const res = await ipc<VoicePreviewResult>("play_cached_voice_preview", {
        cacheKey: entry.cache_key,
      });
      setTestResult(res);
      setNowPlaying({
        url: res.audio_data_url,
        label: `⚡ 저장된 목소리 · ${res.engine_used}${res.preset_used ? ` [${res.preset_used}]` : ` [#${res.seed_used}]`}`,
      });
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleSelectPreset = (presetId: string) => {
    setTestPresetId(presetId);
    if (!testModel || testBusy) return;
    const hit = findExactCacheFor(
      testModel,
      presetId,
      testLang,
      testText,
      testSpeed,
      testPrompt,
      testSeed,
      testRefWav
    );
    if (hit) {
      handlePlayCachedEntry(hit, false);
    }
  };

  const handleRunVoicePreview = async (
    overridePreset?: string,
    overrideSeed?: number,
    forceRegenerate = false
  ) => {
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
        forceRegenerate,
        expertParams: testExpertParams,
      });
      setTestResult(res);
      setNowPlaying({
        url: res.audio_data_url,
        label: `${res.from_cache ? "⚡ 저장된 목소리" : "🎧 테스트"} · ${res.engine_used}${
          res.preset_used ? ` [${res.preset_used}]` : ""
        }`,
      });
      await reloadModelCache(testModel.model_id);
      showToast(
        "pass",
        res.from_cache
          ? `저장된 목소리 샘플을 즉시 불러왔습니다 (AI 재호출 없음)`
          : `AI 목소리 생성 및 자동 저장 완료 (${res.engine_used} · ${(res.elapsed_ms / 1000).toFixed(1)}초 소요)`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setTestBusy(false);
    }
  };

  const handleClearModelCache = async () => {
    if (!testModel) return;
    try {
      const freed = await ipc<number>("clear_voice_preview_cache", {
        modelId: testModel.model_id,
      });
      setTestResult(null);
      await reloadModelCache(testModel.model_id);
      showToast(
        "info",
        `'${testModel.display_name}' 저장된 목소리 샘플을 비웠습니다 (${(freed / 1e6).toFixed(2)} MB 확보).`
      );
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleSavePreviewToGlobalVoices = async () => {
    if (!testModel || !testResult) return;
    setSavingGlobal(true);
    try {
      const presetObj = testPresets.find((p) => p.id === testResult.preset_used);
      const displayName = presetObj
        ? `${testModel.display_name.split(" ")[0]} · ${presetObj.label}`
        : `${testModel.display_name.split(" ")[0]} 음색 #${testResult.seed_used}`;
      const saved = await ipc<GlobalVoiceDto>("save_preview_to_global_voices", {
        cacheKey: testResult.cache_key,
        displayName,
        gender: presetObj?.gender ?? null,
      });
      showToast(
        "pass",
        `'${saved.display_name}'을(를) 성우 보관함에 저장했습니다! 3단계 캐릭터 설정에서 바로 불러쓸 수 있습니다.`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setSavingGlobal(false);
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

      {/* 🎧 목소리 AI 모델 테스트 스튜디오 (한 번 생성한 샘플 자동 저장 · 재청취 0초 즉시 재생 · Windows 기계음 제외) */}
      {testModel && (() => {
        const currentExactCache = findExactCacheFor(
          testModel,
          testPresetId,
          testLang,
          testText,
          testSpeed,
          testPrompt,
          testSeed,
          testRefWav
        );
        const totalCacheBytes = cachedPreviews.reduce((acc, item) => acc + item.size_bytes, 0);

        return (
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
                  <span className="px-2 py-0.5 rounded-full text-[10px] font-bold bg-[var(--color-status-info)]/15 text-[var(--color-status-info)]">
                    ⚡ 1회 생성 후 자동 저장 · 재청취 즉시 재생
                  </span>
                </div>
                <p className="text-xs text-[var(--color-text-secondary)] mt-1">
                  한 번 생성해 들은 목소리는 자동 저장되어, 다른 성우로 바꿨다가 돌아와도 AI 재호출 없이 즉시 재생됩니다. (3단계 캐스팅 화면과도 자동 공유)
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
                <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-bold text-[var(--color-text-secondary)]">
                  <span>
                    성우 / 음색 선택 ({testPresets.length}종) — <b className="text-[var(--color-status-pass)]">✓ 저장됨</b> 표시는 클릭 즉시 0초 재생됩니다
                  </span>
                </div>
                <div className="grid grid-cols-2 sm:grid-cols-5 gap-1.5">
                  {testPresets.map((p) => {
                    const active = testPresetId === p.id;
                    const exactHit = findExactCacheFor(
                      testModel,
                      p.id,
                      testLang,
                      testText,
                      testSpeed,
                      testPrompt,
                      testSeed,
                      testRefWav
                    );
                    const hasAnySaved =
                      exactHit != null ||
                      cachedPreviews.some(
                        (e) => (e.preset_slot ?? "").toLowerCase() === p.id.toLowerCase()
                      );
                    return (
                      <button
                        key={p.id}
                        type="button"
                        onClick={() => handleSelectPreset(p.id)}
                        className={`px-2.5 py-2 rounded-xl border text-left transition space-y-1 ${
                          active
                            ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)] text-[var(--color-text-primary)]"
                            : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)] hover:border-[var(--color-border-strong)]"
                        }`}
                        title={
                          exactHit
                            ? "저장된 샘플이 있습니다 — 클릭하면 즉시 재생됩니다"
                            : p.description
                        }
                      >
                        <div className="text-xs font-bold truncate">{p.label}</div>
                        <div className="flex items-center justify-between text-[10px]">
                          {exactHit ? (
                            <span className="text-[var(--color-status-pass)] font-bold">
                              ✓ 저장됨 · 즉시 재생
                            </span>
                          ) : hasAnySaved ? (
                            <span className="text-[var(--color-status-info)] font-semibold">
                              ● 다른 문장 저장됨
                            </span>
                          ) : (
                            <span className="text-[var(--color-text-muted)]">미생성</span>
                          )}
                        </div>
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

            {/* 2) OmniVoice 구조화 속성 조합기 (48개 공식 허용 어휘 — HTTP 400 원천 차단) */}
            {testProfile?.omnivoice_vocab && (
              <div className="space-y-2 p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)]">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs font-bold text-[var(--color-text-primary)]">
                    OmniVoice 600+ 언어 음성 디자인 · 아래 속성 조합 또는 참조 WAV 복제 지원
                  </span>
                  <button
                    type="button"
                    disabled={testBusy}
                    onClick={() => {
                      const nextSeed = Math.floor(Math.random() * 90000) + 1000;
                      setTestSeed(nextSeed);
                      handleRunVoicePreview(undefined, nextSeed, false);
                    }}
                    className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] hover:bg-[var(--color-border-subtle)] text-[11px] font-bold flex items-center gap-1"
                  >
                    <Dices className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                    다른 음색 시드로 새로 뽑기 (#{testSeed})
                  </button>
                </div>
                <OmniVoiceAttrPicker
                  vocab={testProfile.omnivoice_vocab}
                  value={testPrompt}
                  onChange={setTestPrompt}
                />
              </div>
            )}

            {/* 2b) VoiceDesign / CustomVoice 자유 스타일 묘사 입력 + 빠른 프리셋 칩 */}
            {(testProfile
              ? testProfile.supports_freeform_instruct
              : testModel.supports_voice_design ||
                testModel.backend === "crispasr_qwen3_customvoice") && (
              <div className="space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <label className="text-xs font-bold text-[var(--color-text-secondary)]">
                    {testModel.backend === "crispasr_qwen3_voicedesign"
                      ? "목소리 분위기 묘사 (영문/한글 — VoiceDesign이 새 음색 창조)"
                      : "감정 · 낭독 스타일 지시 (선택 사항 · 비워두면 순수 성우 음색)"}
                  </label>
                  {testModel.backend === "crispasr_qwen3_voicedesign" && (
                    <button
                      type="button"
                      disabled={testBusy}
                      onClick={() => {
                        const nextSeed = Math.floor(Math.random() * 90000) + 1000;
                        setTestSeed(nextSeed);
                        handleRunVoicePreview(undefined, nextSeed, false);
                      }}
                      className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-[11px] font-bold flex items-center gap-1"
                    >
                      <Dices className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                      다른 음색 시드로 새로 뽑기 (#{testSeed})
                    </button>
                  )}
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {testModel.backend === "crispasr_qwen3_customvoice" && (
                    <button
                      type="button"
                      onClick={() => setTestPrompt("")}
                      className={`px-2.5 py-1 rounded-full text-[11px] font-semibold border ${
                        testPrompt.trim() === ""
                          ? "bg-[var(--color-accent-500)] text-[#121316] border-[var(--color-accent-500)]"
                          : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
                      }`}
                    >
                      기본 톤 (지시 없음)
                    </button>
                  )}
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

            {/* 2c) VoxCPM2 / Chatterbox 제로샷 시드 리롤 안내 */}
            {(testModel.backend === "crispasr_voxcpm2" ||
              testModel.backend === "crispasr_chatterbox") && (
              <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs">
                <span className="text-[var(--color-text-secondary)]">
                  {testModel.backend === "crispasr_voxcpm2"
                    ? "VoxCPM2 48kHz: 참조 WAV 없이 바로 제로샷 낭독하거나, 아래에서 3~10초 WAV를 넣어 음색을 복제할 수 있습니다."
                    : "Chatterbox Multilingual v3: 아래 [모델별 전문가 옵션]에서 감정 강도(Exaggeration)와 CFG 가이던스를 세밀하게 조절할 수 있습니다."}
                </span>
                <button
                  type="button"
                  disabled={testBusy}
                  onClick={() => {
                    const nextSeed = Math.floor(Math.random() * 90000) + 1000;
                    setTestSeed(nextSeed);
                    handleRunVoicePreview(undefined, nextSeed, false);
                  }}
                  className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] hover:bg-[var(--color-border-subtle)] text-[11px] font-bold flex items-center gap-1 shrink-0"
                >
                  <Dices className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                  다른 시드 (#{testSeed})
                </button>
              </div>
            )}

            {/* 3) 참조 WAV 복제 옵션 (Qwen3 0.6B Base · VoxCPM2 · CosyVoice 3 · OmniVoice 공용) */}
            {(testProfile ? testProfile.supports_wav_cloning : testModel.supports_cloning) && (
              <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="text-xs font-bold">
                    {testModel.backend === "crispasr_qwen3_tts"
                      ? "목소리 복제 참조 WAV (비워두면 공식 기본 AI 보이스팩으로 테스트)"
                      : "선택 사항 · 목소리 복제 참조 WAV (비워두면 위 내장 성우/제로샷으로 테스트)"}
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
                        선택 해제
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
                  if (DEFAULT_VOICE_SAMPLE_BY_LANG[next]) {
                    setTestText(DEFAULT_VOICE_SAMPLE_BY_LANG[next]);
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

            {/* 4) 모델 특성별 전문가 옵션 (접힘 기본 — 오디오북 최적 기본값 운영) */}
            <TtsExpertOptionsPanel
              profile={testProfile}
              params={testExpertParams}
              onChange={setTestExpertParams}
              onSave={handleSaveTestExpertParams}
              onReset={handleResetTestExpertParams}
              saving={savingExpert}
            />

            {/* 실행 버튼 + 재생기 + 성우 보관함 저장 */}
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={testBusy}
                  onClick={() => handleRunVoicePreview(undefined, undefined, false)}
                  className={`px-4 py-2.5 rounded-xl font-extrabold text-xs flex items-center gap-1.5 disabled:opacity-50 ${
                    currentExactCache
                      ? "bg-[var(--color-status-pass)] text-[#121316]"
                      : "bg-[var(--color-accent-500)] hover:bg-[var(--color-accent-600)] text-[#121316]"
                  }`}
                >
                  <Play className="w-4 h-4" />
                  {testBusy
                    ? "로컬 AI 목소리 생성 중..."
                    : currentExactCache
                    ? "⚡ 저장된 목소리 즉시 듣기"
                    : "▶ AI 목소리 생성 & 자동 저장"}
                </button>

                {(currentExactCache || testResult) && (
                  <button
                    type="button"
                    disabled={testBusy}
                    onClick={() => handleRunVoicePreview(undefined, undefined, true)}
                    className="px-3 py-2.5 rounded-xl bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-strong)] text-xs font-bold flex items-center gap-1.5 disabled:opacity-50"
                    title="저장본 대신 로컬 AI로 방금 조건을 새로 합성해 덮어씁니다"
                  >
                    <RotateCcw className="w-3.5 h-3.5" /> AI로 새로 생성
                  </button>
                )}
              </div>

              {testResult && (
                <div className="flex flex-wrap items-center gap-2 flex-1 min-w-[280px]">
                  <audio
                    key={`${testResult.cache_key}_${testResult.created_at}`}
                    controls
                    src={testResult.audio_data_url}
                    className="h-8 flex-1 min-w-[180px]"
                  />
                  <span
                    className={`px-2 py-1 rounded-lg text-[11px] font-bold shrink-0 ${
                      testResult.from_cache
                        ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]"
                        : "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)]"
                    }`}
                  >
                    {testResult.from_cache
                      ? `⚡ 저장본 즉시 재생 · ${(testResult.duration_ms / 1000).toFixed(1)}초`
                      : `✨ ${testResult.active_device.toUpperCase()} ${(testResult.elapsed_ms / 1000).toFixed(1)}초 생성 · 자동 저장`}
                  </span>
                  <button
                    type="button"
                    disabled={savingGlobal}
                    onClick={handleSavePreviewToGlobalVoices}
                    className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-strong)] text-[11px] font-bold flex items-center gap-1 shrink-0 disabled:opacity-50"
                    title="이 목소리를 글로벌 성우 보관함에 영구 등록해 3단계에서 바로 불러씁니다"
                  >
                    <BookmarkPlus className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                    {savingGlobal ? "저장 중..." : "성우함 저장"}
                  </button>
                </div>
              )}
            </div>

            {/* 저장된 목소리 샘플 히스토리 (VoiceDesign 뽑기 기록 + 프리셋 비교 0초 재생 스트립) */}
            {cachedPreviews.length > 0 && (
              <div className="pt-3 border-t border-[var(--color-border-subtle)] space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="text-[11px] font-bold text-[var(--color-text-secondary)] flex items-center gap-1.5">
                    <HardDrive className="w-3.5 h-3.5 text-[var(--color-status-pass)]" />
                    이 모델에 저장된 목소리 샘플 ({cachedPreviews.length}건 ·{" "}
                    {(totalCacheBytes / 1e6).toFixed(2)} MB) — 클릭하면 AI 재호출 없이 즉시 재생
                  </div>
                  <button
                    type="button"
                    onClick={handleClearModelCache}
                    className="text-[11px] text-[var(--color-text-muted)] hover:text-[var(--color-status-fail)] flex items-center gap-1"
                  >
                    <Trash2 className="w-3 h-3" /> 저장 샘플 비우기
                  </button>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {cachedPreviews.slice(0, 20).map((item) => {
                    const isCurrent = testResult?.cache_key === item.cache_key;
                    const primaryLabel = item.preset_slot
                      ? item.preset_slot
                      : item.ref_wav_name
                      ? item.ref_wav_name
                      : `시드 #${item.seed}`;
                    const promptHint = item.voice_prompt
                      ? ` · ${item.voice_prompt.slice(0, 18)}${item.voice_prompt.length > 18 ? "…" : ""}`
                      : "";
                    return (
                      <button
                        key={item.cache_key}
                        type="button"
                        onClick={() => handlePlayCachedEntry(item, true)}
                        className={`px-2.5 py-1 rounded-lg text-[11px] font-semibold border flex items-center gap-1 transition ${
                          isCurrent
                            ? "bg-[var(--color-status-pass)]/20 border-[var(--color-status-pass)] text-[var(--color-text-primary)]"
                            : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)] hover:border-[var(--color-border-strong)]"
                        }`}
                        title={`${item.text} (${item.lang.toUpperCase()} · ${item.speed_rate.toFixed(2)}x)`}
                      >
                        <Play className="w-3 h-3 text-[var(--color-status-pass)] shrink-0" />
                        <span>{primaryLabel}</span>
                        {promptHint && (
                          <span className="text-[var(--color-text-muted)]">{promptHint}</span>
                        )}
                        <span className="font-mono text-[10px] text-[var(--color-text-muted)]">
                          {(item.duration_ms / 1000).toFixed(1)}초
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}
          </section>
        );
      })()}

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
                      {m.tags.includes("48kHz") && (
                        <span className="px-1.5 py-0.5 rounded bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)] text-[10px] font-bold">
                          48kHz 스튜디오 음질
                        </span>
                      )}
                      {m.tags.includes("비상업용(CC-BY-NC)") && (
                        <span className="px-1.5 py-0.5 rounded bg-[var(--color-status-warn)]/15 text-[var(--color-status-warn)] text-[10px] font-bold">
                          ⚠ 비상업용 (CC-BY-NC)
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
                          title="이 AI 모델의 목소리를 바로 생성·저장해 들어봅니다"
                        >
                          <Volume2 className="w-3.5 h-3.5" /> 목소리 테스트
                          {(cachedCountByModel[m.model_id] ?? 0) > 0 && (
                            <span className="ml-0.5 px-1.5 py-0.2 rounded-full bg-[var(--color-status-pass)]/20 text-[var(--color-status-pass)] text-[10px] font-mono">
                              {cachedCountByModel[m.model_id]}
                            </span>
                          )}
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
