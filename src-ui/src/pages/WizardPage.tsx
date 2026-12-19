import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Play,
  Pause,
  RotateCcw,
  Check,
  Download,
  Undo2,
  FolderSearch,
  RefreshCw,
  Sparkles,
  Mic,
  BookmarkPlus,
  GitMerge,
  Languages,
  FileText,
  ShieldCheck,
  FlaskConical,
  Dices,
  FolderOpen,
  Volume2,
  SlidersHorizontal,
  Film,
  ChevronDown,
  ChevronRight,
  History,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv, resolvePlayableAudioUrl } from "../lib/tauri";
import { defaultVoiceSampleForLang, effectivePreviewLang } from "../lib/voiceSamples";
import {
  OmniVoiceAttrPicker,
  TtsExpertOptionsPanel,
} from "../components/TtsExpertOptionsPanel";
import type {
  AnchorGenResult,
  BuildCheckpointStatus,
  BuildPipelineResult,
  CachedVoicePreviewEntry,
  ChunkTakeDto,
  EmotionTag,
  ExportMode,
  GlobalVoiceDto,
  LlmAnalysisSummary,
  ModelCatalogItem,
  PdfReconvertSummary,
  ProjectDetailsDto,
  ProjectMarkdownDto,
  ProjectSummary,
  ResynthResult,
  SeamlessJoinOptions,
  StudioChunkDto,
  TtsExpertParams,
  TtsModelProfile,
  VideoMuxResult,
  VoicePresetOption,
  VoicePreviewResult,
} from "../types/ipc";

const DEFAULT_SEAMLESS_JOIN: SeamlessJoinOptions = {
  trim_silence: true,
  trim_threshold_db: -42,
  trim_keep_pad_ms: 30,
  sentence_gap_ms: 280,
  paragraph_gap_ms: 650,
  crossfade_ms: 12,
  comfort_noise_dbfs: -68,
  target_lufs: -18,
};

const VOICE_STYLE_PRESETS: Array<{ label: string; prompt: string }> = [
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

const TARGET_LANGUAGES: Array<{ code: string; label: string }> = [
  { code: "original", label: "원문 언어 그대로 (번역 안 함)" },
  { code: "ko", label: "한국어 (Korean)로 번역 오디오북" },
  { code: "en", label: "영어 (English)로 번역 오디오북" },
  { code: "ja", label: "일본어 (日本語)로 번역 오디오북" },
  { code: "zh", label: "중국어 (中文)로 번역 오디오북" },
  { code: "es", label: "스페인어 (Español)로 번역 오디오북" },
  { code: "fr", label: "프랑스어 (Français)로 번역 오디오북" },
  { code: "de", label: "독일어 (Deutsch)로 번역 오디오북" },
  { code: "it", label: "이탈리아어 (Italiano)로 번역 오디오북" },
  { code: "pt", label: "포르투갈어 (Português)로 번역 오디오북" },
  { code: "ru", label: "러시아어 (Русский)로 번역 오디오북" },
  { code: "vi", label: "베트남어 (Tiếng Việt)로 번역 오디오북" },
];

const STEPS = [
  { id: 1 as const, label: "1. 책 · MD · 언어" },
  { id: 2 as const, label: "2. 대본 · 인물" },
  { id: 3 as const, label: "3. 목소리 고정" },
  { id: 4 as const, label: "4. 제작 · 검수" },
  { id: 5 as const, label: "5. 편집 · 저장" },
];

export function WizardPage() {
  const {
    wizardStep,
    setWizardStep,
    activeProject,
    setActiveProject,
    activeChapterIdx,
    setActiveChapterIdx,
    chunks,
    setChunks,
    models,
    setModels,
    setProjects,
    buildProgress,
    setBuildProgress,
    activeStageNotice,
    setActiveStageNotice,
    setNowPlaying,
    batteryPct,
    onAcPower,
    showToast,
    setTab,
    setPendingPdfComparePath,
  } = useAppStore();

  const [onlyFlagged, setOnlyFlagged] = useState(false);
  const [exportMode, setExportMode] = useState<ExportMode>("M4bAudiobook");
  const [cleanupOrphans, setCleanupOrphans] = useState(true);
  const [lastExportPath, setLastExportPath] = useState<string | null>(null);
  const [editingChunkId, setEditingChunkId] = useState<string | null>(null);
  const [editTtsText, setEditTtsText] = useState("");
  const [editDisplayToo, setEditDisplayToo] = useState(false);
  const [editPauseMs, setEditPauseMs] = useState(300);
  const [editSpeed, setEditSpeed] = useState(1.0);
  const [editSpeakerId, setEditSpeakerId] = useState("");
  const [editModelId, setEditModelId] = useState("");
  const [editModelProfile, setEditModelProfile] = useState<TtsModelProfile | null>(null);
  const [editPresetSlot, setEditPresetSlot] = useState("");
  const [editVoicePrompt, setEditVoicePrompt] = useState("");
  const [editBusy, setEditBusy] = useState(false);
  const [openTakesChunkId, setOpenTakesChunkId] = useState<string | null>(null);
  const [takesByChunk, setTakesByChunk] = useState<Record<string, ChunkTakeDto[]>>({});
  const [loadingTakesChunkId, setLoadingTakesChunkId] = useState<string | null>(null);
  const [llmBusy, setLlmBusy] = useState(false);
  const [mergeSource, setMergeSource] = useState("");
  const [mergeTarget, setMergeTarget] = useState("");
  const [promptDrafts, setPromptDrafts] = useState<Record<string, string>>({});
  const [presetDrafts, setPresetDrafts] = useState<Record<string, string>>({});
  const [selectedTtsModelId, setSelectedTtsModelId] = useState<string>("");
  const [activeTtsPresets, setActiveTtsPresets] = useState<VoicePresetOption[]>([]);
  const [activeTtsProfile, setActiveTtsProfile] = useState<TtsModelProfile | null>(null);
  const [activeTtsExpertParams, setActiveTtsExpertParams] = useState<TtsExpertParams>({});
  const [savingTtsExpert, setSavingTtsExpert] = useState<boolean>(false);
  const [cachedModelPreviews, setCachedModelPreviews] = useState<CachedVoicePreviewEntry[]>([]);
  const [previewBusyKey, setPreviewBusyKey] = useState<string | null>(null);
  const [globalVoices, setGlobalVoices] = useState<GlobalVoiceDto[]>([]);
  const [anchorBusyId, setAnchorBusyId] = useState<string | null>(null);
  const [sourceMd, setSourceMd] = useState<ProjectMarkdownDto | null>(null);
  const [showMdPreview, setShowMdPreview] = useState(false);
  const [targetLang, setTargetLang] = useState<string>("original");
  const [verbatimUncensored, setVerbatimUncensored] = useState<boolean>(false);
  const [pdfEngineId, setPdfEngineId] = useState<string>("surya_ocr_25_q8");
  const [pdfDpi, setPdfDpi] = useState<number>(150);
  const [pdfIncludeImg, setPdfIncludeImg] = useState<boolean>(true);
  const [pdfReconverting, setPdfReconverting] = useState<boolean>(false);
  // Step 4 체크포인트 이어하기 상태
  const [checkpoint, setCheckpoint] = useState<BuildCheckpointStatus | null>(null);
  const [pausingBuild, setPausingBuild] = useState<boolean>(false);
  // Step 5 Seamless-Join 마스터링 & 기타 기능(영상에 나레이션 합치기) 상태
  const [seamlessOpts, setSeamlessOpts] = useState<SeamlessJoinOptions>(DEFAULT_SEAMLESS_JOIN);
  const [showSeamlessPanel, setShowSeamlessPanel] = useState<boolean>(false);
  const [showVideoMuxPanel, setShowVideoMuxPanel] = useState<boolean>(false);
  const [muxVideoPath, setMuxVideoPath] = useState<string>("");
  const [muxKeepOrigAudio, setMuxKeepOrigAudio] = useState<boolean>(false);
  const [muxOrigVolume, setMuxOrigVolume] = useState<number>(0.18);
  const [muxEmbedSrt, setMuxEmbedSrt] = useState<boolean>(true);
  const [muxTrimShortest, setMuxTrimShortest] = useState<boolean>(false);
  const [muxBusy, setMuxBusy] = useState<boolean>(false);
  const [muxResult, setMuxResult] = useState<VideoMuxResult | null>(null);

  const listParentRef = useRef<HTMLDivElement | null>(null);
  const rowVirtualizer = useVirtualizer({
    count: chunks.length,
    getScrollElement: () => listParentRef.current,
    getItemKey: (index) => chunks[index]?.chunk_id ?? index,
    estimateSize: () => 132,
    overscan: 6,
  });

  const installedTtsModels = useMemo(
    () =>
      models.filter(
        (m) =>
          (m.role === "TtsMain" || m.role === "TtsAnchor") &&
          m.install_state.kind === "Installed"
      ),
    [models]
  );

  const activePid = activeProject?.summary.project_id ?? null;

  const reloadCheckpoint = async (pid: string | null = activePid) => {
    if (!pid || !isTauriEnv()) return;
    try {
      const status = await ipc<BuildCheckpointStatus>("get_build_checkpoint_status", {
        projectId: pid,
        chapterLimit: null,
      });
      setCheckpoint(status);
    } catch {
      setCheckpoint(null);
    }
  };

  useEffect(() => {
    if (!activePid) return;
    ipc<ProjectMarkdownDto>("get_project_source_markdown", { projectId: activePid })
      .then((dto) => {
        setSourceMd(dto);
        setTargetLang(dto.target_lang || "original");
        setVerbatimUncensored(dto.verbatim_uncensored);
      })
      .catch(() => {});
    ipc<SeamlessJoinOptions>("get_project_seamless_join_options", { projectId: activePid })
      .then(setSeamlessOpts)
      .catch(() => setSeamlessOpts(DEFAULT_SEAMLESS_JOIN));
    setMuxResult(null);
    void reloadCheckpoint(activePid);
  }, [activePid]);

  useEffect(() => {
    if (activePid && (wizardStep === 3 || wizardStep === 4)) {
      void reloadCheckpoint(activePid);
    }
  }, [activePid, wizardStep, selectedTtsModelId]);

  useEffect(() => {
    if (activeProject?.summary.book_mode === "SubtitleNarration") {
      setExportMode("WavPlusSrt");
    }
  }, [activeProject?.summary.book_mode]);

  useEffect(() => {
    const installedVlm = models.find(
      (m) =>
        m.role === "PdfVisionOcr" &&
        m.download_size_gb > 0 &&
        m.install_state.kind === "Installed"
    );
    if (installedVlm) {
      setPdfEngineId(installedVlm.model_id);
    }
  }, [models]);

  useEffect(() => {
    if (installedTtsModels.length === 0) {
      setSelectedTtsModelId("");
      setActiveTtsPresets([]);
      setActiveTtsProfile(null);
      setActiveTtsExpertParams({});
      setCachedModelPreviews([]);
      return;
    }
    const def =
      installedTtsModels.find(
        (m) => m.install_state.kind === "Installed" && m.install_state.is_default
      ) ?? installedTtsModels[0];
    setSelectedTtsModelId((prev) =>
      installedTtsModels.some((m) => m.model_id === prev) ? prev : def.model_id
    );
  }, [installedTtsModels]);

  useEffect(() => {
    if (!selectedTtsModelId) {
      setActiveTtsPresets([]);
      setActiveTtsProfile(null);
      setActiveTtsExpertParams({});
      setCachedModelPreviews([]);
      return;
    }
    ipc<TtsModelProfile>("get_tts_model_profile", { modelId: selectedTtsModelId })
      .then((prof) => {
        setActiveTtsProfile(prof);
        setActiveTtsPresets(prof.presets);
      })
      .catch(() => {
        setActiveTtsProfile(null);
        setActiveTtsPresets([]);
      });
    ipc<TtsExpertParams>("get_tts_model_expert_params", { modelId: selectedTtsModelId })
      .then(setActiveTtsExpertParams)
      .catch(() => setActiveTtsExpertParams({}));
    if (isTauriEnv()) {
      ipc<CachedVoicePreviewEntry[]>("list_voice_preview_cache", {
        modelId: selectedTtsModelId,
      })
        .then(setCachedModelPreviews)
        .catch(() => setCachedModelPreviews([]));
    }
  }, [selectedTtsModelId, wizardStep]);

  useEffect(() => {
    if (wizardStep === 3 && isTauriEnv()) {
      ipc<GlobalVoiceDto[]>("list_global_voices_cmd")
        .then(setGlobalVoices)
        .catch(() => {});
    }
  }, [wizardStep]);

  useEffect(() => {
    setEditingChunkId(null);
    setOpenTakesChunkId(null);
    setTakesByChunk({});
  }, [activePid, activeChapterIdx]);

  useEffect(() => {
    if (!editingChunkId || !editModelId) {
      setEditModelProfile(null);
      return;
    }
    let cancelled = false;
    ipc<TtsModelProfile>("get_tts_model_profile", { modelId: editModelId })
      .then((prof) => {
        if (cancelled) return;
        setEditModelProfile(prof);
        setEditPresetSlot((prev) => {
          if (prof.presets.length === 0) return "";
          if (prev && prof.presets.some((p) => p.id === prev)) return prev;
          // WAV 복제 모델(CosyVoice 3 등)은 기본으로 캐릭터 앵커 복제("")를 유지, 프리셋 전용 모델은 첫 성우 자동 선택
          return prof.supports_wav_cloning ? "" : prof.presets[0].id;
        });
      })
      .catch(() => {
        if (!cancelled) setEditModelProfile(null);
      });
    return () => {
      cancelled = true;
    };
  }, [editingChunkId, editModelId]);

  if (!activeProject) {
    return (
      <div className="p-10 text-center space-y-4">
        <p className="text-[var(--color-text-secondary)]">
          먼저 내 책장에서 프로젝트를 열거나 30초 체험 동화를 시작해 주세요.
        </p>
        <button
          onClick={() => setTab("dashboard")}
          className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
        >
          내 책장으로 이동
        </button>
      </div>
    );
  }

  const projectId = activeProject.summary.project_id;
  const isSubtitleNarration = activeProject.summary.book_mode === "SubtitleNarration";
  const isScriptDrama = activeProject.summary.book_mode === "ScriptDrama";

  const fmtSyncMs = (ms: number) => {
    const clamped = Math.max(0, Math.round(ms));
    const h = Math.floor(clamped / 3_600_000);
    const m = Math.floor((clamped % 3_600_000) / 60_000);
    const s = ((clamped % 60_000) / 1000).toFixed(2).padStart(5, "0");
    return h > 0
      ? `${h}:${String(m).padStart(2, "0")}:${s}`
      : `${String(m).padStart(2, "0")}:${s}`;
  };

  const defaultTtsModel = models.find(
    (m) =>
      (m.role === "TtsMain" || m.role === "TtsAnchor") &&
      m.install_state.kind === "Installed" &&
      m.install_state.is_default
  );
  const defaultLlmModel = models.find(
    (m) =>
      m.role === "LlmAnalysis" &&
      m.install_state.kind === "Installed" &&
      m.install_state.is_default
  );

  const persistLangOptions = async (nextLang: string, nextVerbatim: boolean) => {
    setTargetLang(nextLang);
    setVerbatimUncensored(nextVerbatim);
    await ipc("set_project_language_options", {
      projectId,
      targetLang: nextLang,
      verbatimUncensored: nextVerbatim,
    }).catch(() => {});
  };

  const reloadChunks = async (chapIdx = activeChapterIdx, flagged = onlyFlagged) => {
    const list = await ipc<StudioChunkDto[]>("get_chapter_chunks_cmd", {
      projectId,
      chapterIdx: chapIdx,
      onlyFlagged: flagged,
    });
    setChunks(list);
  };

  const reloadDetails = async () => {
    const details = await ipc<ProjectDetailsDto>("get_project_details", { projectId });
    setActiveProject(details);
  };

  const pdfVisionModels = models.filter((m) => m.role === "PdfVisionOcr");

  const handleReconvertPdf = async () => {
    setPdfReconverting(true);
    try {
      const res = await ipc<PdfReconvertSummary>("reconvert_project_pdf_with_vision", {
        projectId,
        engineId: pdfEngineId,
        dpi: pdfDpi,
        includeImageDescriptions: pdfIncludeImg,
        externalCfg: null,
      });
      const updatedMd = await ipc<ProjectMarkdownDto>("get_project_source_markdown", {
        projectId,
      });
      setSourceMd(updatedMd);
      await reloadDetails();
      setActiveChapterIdx(1);
      await reloadChunks(1, onlyFlagged);
      showToast(
        "pass",
        `PDF 정밀 재변환 완료 (${res.display_name} · ${res.active_device.toUpperCase()} · ${(
          res.elapsed_ms / 1000
        ).toFixed(1)}초 · 수식 ${res.metrics.math_formula_count}개, 표 ${
          res.metrics.table_row_count
        }행, 그림 설명 ${res.metrics.image_desc_count}개)`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setPdfReconverting(false);
      setActiveStageNotice(null);
    }
  };

  const handleRunLlmAnalysis = async () => {
    setLlmBusy(true);
    try {
      const summary = await ipc<LlmAnalysisSummary>("analyze_project_with_llm", {
        projectId,
        targetLang,
        verbatimUncensored,
      });
      await reloadDetails();
      await reloadChunks();
      const langNote =
        summary.target_lang !== "original"
          ? ` · ${summary.target_lang.toUpperCase()} 번역`
          : "";
      const verbNote = summary.verbatim_uncensored ? " · 검열제거 원문충실" : "";
      showToast(
        "pass",
        `AI 대본 분석 완료 (${summary.engine_used} · ${summary.active_device.toUpperCase()}${langNote}${verbNote} · ${summary.total_chunks}문장, 신규 인물 ${summary.discovered_characters}명)`
      );
    } catch (e) {
      showToast("warn", String(e));
    } finally {
      setLlmBusy(false);
      setActiveStageNotice(null);
    }
  };

  const handleMergeCharacters = async () => {
    if (!mergeSource || !mergeTarget || mergeSource === mergeTarget) {
      showToast("warn", "합칠 인물과 기준 인물을 서로 다르게 선택해 주세요.");
      return;
    }
    try {
      const n = await ipc<number>("merge_characters", {
        projectId,
        targetId: mergeTarget,
        sourceId: mergeSource,
      });
      setMergeSource("");
      await reloadDetails();
      await reloadChunks();
      showToast("pass", `인물 통합 완료 (${n}개 대사 반영 · 원하시면 합치기 취소 가능)`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const selectedTtsModel =
    installedTtsModels.find((m) => m.model_id === selectedTtsModelId) ??
    installedTtsModels[0] ??
    null;

  const handleSwitchActiveTtsModel = async (nextModelId: string) => {
    setSelectedTtsModelId(nextModelId);
    const target = installedTtsModels.find((m) => m.model_id === nextModelId);
    if (!target) return;
    try {
      await ipc("set_default_model", { role: target.role, modelId: target.model_id });
      const refreshed = await ipc<ModelCatalogItem[]>("get_model_catalog");
      setModels(refreshed);
      showToast("pass", `목소리 AI 모델을 '${target.display_name}'(으)로 전환했습니다.`);
    } catch (e) {
      showToast("warn", String(e));
    }
  };

  const handleSaveActiveTtsExpertParams = async () => {
    if (!selectedTtsModel) return;
    setSavingTtsExpert(true);
    try {
      const saved = await ipc<TtsExpertParams>("set_tts_model_expert_params", {
        modelId: selectedTtsModel.model_id,
        params: activeTtsExpertParams,
      });
      setActiveTtsExpertParams(saved);
      showToast(
        "pass",
        `'${selectedTtsModel.display_name}' 전문가 옵션을 저장했습니다. 전체 오디오북 제작에도 적용됩니다.`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setSavingTtsExpert(false);
    }
  };

  const handleResetActiveTtsExpertParams = async () => {
    if (!selectedTtsModel) return;
    setSavingTtsExpert(true);
    try {
      const reset = await ipc<TtsExpertParams>("set_tts_model_expert_params", {
        modelId: selectedTtsModel.model_id,
        params: null,
      });
      setActiveTtsExpertParams(reset);
      showToast("info", `'${selectedTtsModel.display_name}' 옵션을 기본값으로 복원했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setSavingTtsExpert(false);
    }
  };

  const handleGenerateAnchor = async (
    canonicalId: string,
    defaultPrompt: string,
    opts?: { presetSlot?: string; seed?: number; modelId?: string }
  ) => {
    setAnchorBusyId(canonicalId);
    try {
      const voicePrompt = promptDrafts[canonicalId] ?? defaultPrompt;
      const presetSlot = opts?.presetSlot ?? presetDrafts[canonicalId] ?? undefined;
      const res = await ipc<AnchorGenResult>("generate_character_voice_anchor", {
        projectId,
        canonicalId,
        voicePrompt,
        sampleText: null,
        modelId: opts?.modelId ?? (selectedTtsModel?.model_id || null),
        presetSlot: presetSlot || null,
        seed: opts?.seed ?? null,
        expertParams: activeTtsExpertParams,
      });
      await reloadDetails();
      const audioUrl = await resolvePlayableAudioUrl(res.anchor_wav_path, res.audio_data_url);
      setNowPlaying({
        url: audioUrl,
        label: `기준 목소리 미리듣기 (${res.engine_used}${res.preset_slot ? ` · ${res.preset_slot}` : ""})`,
      });
      showToast(
        "pass",
        `기준 목소리 변경·고정 완료 (${res.engine_used}${
          res.preset_slot ? ` · ${res.preset_slot}` : ""
        }${res.has_wespeaker_embedding ? " · WeSpeaker 256D 지문 저장" : ""})`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setAnchorBusyId(null);
    }
  };

  const handleImportVoiceWav = async (canonicalId: string) => {
    if (!isTauriEnv()) return;
    const selected = await open({
      multiple: false,
      filters: [{ name: "WAV 오디오 파일", extensions: ["wav"] }],
    });
    if (!selected || Array.isArray(selected)) return;
    setAnchorBusyId(canonicalId);
    try {
      const res = await ipc<AnchorGenResult>("import_character_voice_wav", {
        projectId,
        canonicalId,
        sourceWavPath: selected,
        transcript: promptDrafts[canonicalId] || null,
      });
      await reloadDetails();
      const audioUrl = await resolvePlayableAudioUrl(res.anchor_wav_path, res.audio_data_url);
      setNowPlaying({
        url: audioUrl,
        label: `등록된 참조 목소리 (${res.engine_used})`,
      });
      showToast("pass", "사용자 WAV를 기준 목소리로 등록했습니다. 복제 지원 AI 모델로 일관되게 낭독합니다.");
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setAnchorBusyId(null);
    }
  };

  const handleApplyGlobalVoice = async (canonicalId: string, voiceId: string) => {
    if (!voiceId) return;
    setAnchorBusyId(canonicalId);
    try {
      const res = await ipc<AnchorGenResult>("apply_global_voice_to_character", {
        projectId,
        canonicalId,
        voiceId,
      });
      await reloadDetails();
      const audioUrl = await resolvePlayableAudioUrl(res.anchor_wav_path, res.audio_data_url);
      setNowPlaying({
        url: audioUrl,
        label: `${res.engine_used}`,
      });
      showToast("pass", `${res.engine_used} 완료!`);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setAnchorBusyId(null);
    }
  };

  const handleSaveGlobalVoice = async (canonicalId: string) => {
    try {
      const v = await ipc<{ display_name: string }>("save_character_to_global_voices", {
        projectId,
        canonicalId,
      });
      ipc<GlobalVoiceDto[]>("list_global_voices_cmd")
        .then(setGlobalVoices)
        .catch(() => {});
      showToast("pass", `'${v.display_name}' 목소리를 글로벌 성우 보관함에 저장했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const findCachedPresetSample = (presetId: string): CachedVoicePreviewEntry | undefined => {
    if (!selectedTtsModel || !presetId) return undefined;
    const effLang = effectivePreviewLang(targetLang, selectedTtsModel.model_id);
    const defaultText = defaultVoiceSampleForLang(targetLang, selectedTtsModel.model_id).trim();
    const lowerPreset = presetId.toLowerCase();
    // 1) 언어·기본 문장까지 정확히 일치하는 캐시 우선
    const exact = cachedModelPreviews.find(
      (e) =>
        e.model_id === selectedTtsModel.model_id &&
        (e.preset_slot ?? "").toLowerCase() === lowerPreset &&
        e.lang.toLowerCase() === effLang &&
        e.text.trim() === defaultText
    );
    if (exact) return exact;
    // 2) 모델 허브에서 다른 테스트 문장으로 이미 들어본 같은 언어 샘플이 있으면 그대로 즉시 재사용
    return cachedModelPreviews.find(
      (e) =>
        e.model_id === selectedTtsModel.model_id &&
        (e.preset_slot ?? "").toLowerCase() === lowerPreset &&
        e.lang.toLowerCase() === effLang
    );
  };

  const handleQuickPreviewPreset = async (canonicalId: string, presetId: string) => {
    if (!selectedTtsModel || !presetId) return;
    const busyKey = `${canonicalId}:${presetId}`;
    setPreviewBusyKey(busyKey);
    try {
      const cachedHit = findCachedPresetSample(presetId);
      let res: VoicePreviewResult;
      if (cachedHit) {
        res = await ipc<VoicePreviewResult>("play_cached_voice_preview", {
          cacheKey: cachedHit.cache_key,
        });
      } else {
        const effLang = effectivePreviewLang(targetLang, selectedTtsModel.model_id);
        const sampleText = defaultVoiceSampleForLang(targetLang, selectedTtsModel.model_id);
        res = await ipc<VoicePreviewResult>("preview_tts_model_voice", {
          modelId: selectedTtsModel.model_id,
          text: sampleText,
          lang: effLang,
          presetSlot: presetId,
          voicePrompt: null,
          refWavPath: null,
          refText: null,
          seed: 42,
          speedRate: 1.0,
          forceRegenerate: false,
          expertParams: activeTtsExpertParams,
        });
        ipc<CachedVoicePreviewEntry[]>("list_voice_preview_cache", {
          modelId: selectedTtsModel.model_id,
        })
          .then(setCachedModelPreviews)
          .catch(() => {});
      }
      setNowPlaying({
        url: res.audio_data_url,
        label: `${res.from_cache ? "⚡ 저장된 성우 샘플" : "🎧 성우 샘플"} · ${res.engine_used} [${presetId}]`,
      });
      showToast(
        "pass",
        res.from_cache
          ? `[${presetId}] 저장된 목소리 샘플을 즉시 재생합니다 (AI 재호출 없음)`
          : `[${presetId}] 샘플 생성·자동 저장 완료 (${(res.elapsed_ms / 1000).toFixed(1)}초)`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setPreviewBusyKey(null);
    }
  };

  const handleStartBuild = async (chapterLimit: number | null, forceRestart = false) => {
    setWizardStep(4);
    setPausingBuild(false);
    const initialCompleted = forceRestart ? 0 : checkpoint?.completed_chunks ?? 0;
    const initialTotal = checkpoint?.total_chunks || chunks.length || 1;
    setBuildProgress({
      completed: initialCompleted,
      total: initialTotal,
      currentId: "",
      etaSec: 0,
    });
    try {
      const res = await ipc<BuildPipelineResult>("start_build_pipeline", {
        projectId,
        chapterLimit,
        forceRestart,
      });
      await Promise.all([
        reloadDetails(),
        reloadChunks(),
        reloadCheckpoint(projectId),
        ipc<ProjectSummary[]>("list_projects")
          .then(setProjects)
          .catch(() => {}),
      ]);
      if (res.status === "paused") {
        // 안전 일시정지 시 5단계로 넘어가지 않고 4단계에 머무르며 [이어서 제작하기] 대기
        setWizardStep(4);
        showToast("info", res.message);
      } else {
        setWizardStep(5);
        showToast("pass", res.message);
      }
    } catch (e) {
      await reloadCheckpoint(projectId);
      showToast("error", String(e));
    } finally {
      setBuildProgress(null);
      setActiveStageNotice(null);
      setPausingBuild(false);
    }
  };

  const handlePauseBuild = async () => {
    setPausingBuild(true);
    try {
      await ipc("pause_build_pipeline");
      showToast("info", "현재 문장 저장을 마친 뒤 안전하게 일시정지합니다...");
    } catch (e) {
      setPausingBuild(false);
      showToast("error", String(e));
    }
  };

  const openChunkEditor = (c: StudioChunkDto) => {
    const ch = activeProject.characters.find((x) => x.canonical_id === c.speaker_id);
    setEditingChunkId(c.chunk_id);
    setEditTtsText(c.tts_input_text);
    setEditPauseMs(c.pause_after_ms);
    setEditSpeed(c.speed_rate);
    setEditDisplayToo(false);
    setEditSpeakerId(c.speaker_id);
    setEditModelId(selectedTtsModel?.model_id ?? installedTtsModels[0]?.model_id ?? "");
    setEditPresetSlot(ch?.preset_fallback ?? "");
    setEditVoicePrompt(ch?.voice_prompt ?? "");
  };

  const handleEditSpeakerChange = (nextSpeakerId: string) => {
    setEditSpeakerId(nextSpeakerId);
    const ch = activeProject.characters.find((x) => x.canonical_id === nextSpeakerId);
    if (!ch) return;
    setEditVoicePrompt(ch.voice_prompt ?? "");
    if (editModelProfile && editModelProfile.presets.length > 0) {
      if (ch.preset_fallback && editModelProfile.presets.some((p) => p.id === ch.preset_fallback)) {
        setEditPresetSlot(ch.preset_fallback);
      } else if (editModelProfile.supports_wav_cloning) {
        setEditPresetSlot("");
      }
    }
  };

  const loadChunkTakes = async (chunkId: string) => {
    setLoadingTakesChunkId(chunkId);
    try {
      const list = await ipc<ChunkTakeDto[]>("list_chunk_takes_cmd", {
        projectId,
        chunkId,
      });
      setTakesByChunk((prev) => ({ ...prev, [chunkId]: list }));
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setLoadingTakesChunkId((prev) => (prev === chunkId ? null : prev));
    }
  };

  const toggleChunkTakes = (chunkId: string) => {
    if (openTakesChunkId === chunkId) {
      setOpenTakesChunkId(null);
      return;
    }
    setOpenTakesChunkId(chunkId);
    void loadChunkTakes(chunkId);
  };

  const handleSelectChunkTake = async (c: StudioChunkDto, take: ChunkTakeDto) => {
    try {
      await ipc<ChunkTakeDto>("select_chunk_take_cmd", {
        projectId,
        chunkId: c.chunk_id,
        takeId: take.take_id,
      });
      await Promise.all([reloadChunks(), loadChunkTakes(c.chunk_id)]);
      const url = await resolvePlayableAudioUrl(take.wav_path);
      setNowPlaying({
        url,
        label: `${c.speaker_name} · #${c.seq_idx} (#${take.take_index} ${take.label} 선택됨)`,
        chunkId: c.chunk_id,
      });
      showToast("pass", `#${take.take_index} ${take.label} 버전을 선택해 적용했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleResynth = async (c: StudioChunkDto) => {
    if (editBusy) return;
    setEditBusy(true);
    try {
      const res = await ipc<ResynthResult>("resynth_single_chunk", {
        input: {
          project_id: projectId,
          chunk_id: c.chunk_id,
          display_text: editDisplayToo ? editTtsText : c.display_text,
          tts_input_text: editTtsText,
          update_display_text: editDisplayToo,
          speaker_id: editSpeakerId || c.speaker_id,
          emotion: c.emotion as EmotionTag,
          speed_rate: editSpeed,
          pause_after_ms: editPauseMs,
          model_id: editModelId || null,
          preset_slot: editPresetSlot || null,
          voice_prompt: editVoicePrompt.trim() || null,
        },
      });
      setEditingChunkId(null);
      await reloadChunks();
      await loadChunkTakes(c.chunk_id);
      if (res.take_count >= 2) {
        setOpenTakesChunkId(c.chunk_id);
      }
      const audioUrl = await resolvePlayableAudioUrl(res.wav_path, res.audio_data_url);
      setNowPlaying({
        url: audioUrl,
        label: `#${c.seq_idx} · ${res.take_index <= 1 ? "최초본" : `${res.take_index}차 수정`} (${res.model_name})`,
        chunkId: c.chunk_id,
      });
      showToast(
        "pass",
        res.take_index <= 1
          ? `최초 음성을 저장했습니다 (${res.model_name}).`
          : `${res.take_index}차 수정본 생성 완료 (${res.model_name}). 아래 버전 목록에서 최초본과 비교해 원하는 버전을 선택하세요!`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setEditBusy(false);
    }
  };

  const handleUpdateSeamlessOpts = (patch: Partial<SeamlessJoinOptions>) => {
    const next = { ...seamlessOpts, ...patch };
    setSeamlessOpts(next);
    ipc<SeamlessJoinOptions>("set_project_seamless_join_options", {
      projectId,
      options: next,
    }).catch(() => {});
  };

  const handleResetSeamlessOpts = async () => {
    try {
      const reset = await ipc<SeamlessJoinOptions>("set_project_seamless_join_options", {
        projectId,
        options: null,
      });
      setSeamlessOpts(reset);
      showToast("info", "오디오북 이음새 마스터링을 기본값으로 복원했습니다.");
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handlePickMuxVideo = async () => {
    if (!isTauriEnv()) return;
    const selected = await open({
      multiple: false,
      filters: [{ name: "영상 파일", extensions: ["mp4", "mkv", "mov", "webm"] }],
    });
    if (selected && !Array.isArray(selected)) {
      setMuxVideoPath(selected);
      setMuxResult(null);
    }
  };

  const handleMuxNarrationToVideo = async () => {
    if (!muxVideoPath.trim()) {
      showToast("warn", "먼저 나레이션을 합칠 영상 파일(MP4/MKV/MOV/WEBM)을 선택해 주세요.");
      return;
    }
    setMuxBusy(true);
    try {
      const res = await ipc<VideoMuxResult>("mux_project_narration_to_video", {
        projectId,
        options: {
          video_path: muxVideoPath,
          output_path: null,
          keep_original_audio: muxKeepOrigAudio,
          original_audio_volume: muxOrigVolume,
          narration_volume: 1.0,
          embed_subtitles_srt: muxEmbedSrt,
          trim_to_shortest: muxTrimShortest,
        },
      });
      setMuxResult(res);
      showToast(
        "pass",
        `영상 합치기 완료 (${(res.size_bytes / 1e6).toFixed(1)} MB · ${(res.elapsed_ms / 1000).toFixed(1)}초)`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setMuxBusy(false);
    }
  };

  const handleExport = async () => {
    try {
      const outPath = await ipc<string>("export_audiobook", {
        options: {
          project_id: projectId,
          mode: exportMode,
          output_dir: null,
          cleanup_orphans_after: cleanupOrphans,
        },
      });
      setLastExportPath(outPath);
      showToast("pass", `오디오북 저장 완료: ${outPath}`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const statusBadge = (c: StudioChunkDto) => {
    if (c.status === "Passed") {
      return <span className="text-[var(--color-status-pass)]">✓ 통과</span>;
    }
    if (c.status === "AmbiguousSpeaker" || c.status === "Warning") {
      return <span className="text-[var(--color-status-warn)]">▲ 확인 필요</span>;
    }
    if (c.status === "NeedsManualFix") {
      return <span className="text-[var(--color-status-fail)]">✕ 수정 필요</span>;
    }
    return <span className="text-[var(--color-text-muted)]">● 대기</span>;
  };

  const targetLangLabel =
    TARGET_LANGUAGES.find((l) => l.code === targetLang)?.label ?? targetLang.toUpperCase();

  return (
    <div className="flex flex-col h-full min-h-0 overflow-hidden">
      {/* 56px 5단계 위자드 스텝 바 */}
      <div className="h-14 min-h-14 shrink-0 px-5 flex items-center justify-between bg-[var(--color-bg-surface)] border-b border-[var(--color-border-subtle)]">
        <div className="flex items-center gap-2 overflow-x-auto">
          {STEPS.map((s) => (
            <button
              key={s.id}
              onClick={() => setWizardStep(s.id)}
              className={`px-3 py-1.5 rounded-full text-xs font-bold whitespace-nowrap transition ${
                wizardStep === s.id
                  ? "bg-[var(--color-accent-500)] text-[#121316]"
                  : "bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
              }`}
            >
              {s.label}
            </button>
          ))}
        </div>
        <div className="flex items-center gap-2 text-xs">
          <select
            value={activeChapterIdx}
            onChange={(e) => {
              const idx = Number(e.target.value);
              setActiveChapterIdx(idx);
              reloadChunks(idx, onlyFlagged);
            }}
            className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)]"
          >
            {activeProject.chapters.map((ch) => (
              <option key={ch.chapter_idx} value={ch.chapter_idx} className="bg-[#1A1C21]">
                {ch.title} ({ch.chunk_count}문장)
              </option>
            ))}
          </select>
        </div>
      </div>

      {/* 단계별 메인 컨텐츠 */}
      <div className="flex-1 min-h-0 overflow-hidden p-5">
        {wizardStep === 1 && (
          <div className="max-w-3xl mx-auto space-y-4 overflow-y-auto h-full pb-6">
            <h2 className="text-lg font-bold">1단계: 책 정보 · 정규화 Markdown(.md) · 번역 언어 설정</h2>

            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-2 text-sm">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div><b>제목:</b> {activeProject.summary.title}</div>
                {sourceMd && (
                  <span className="px-2.5 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
                    ✓ {sourceMd.source_format.toUpperCase()} → 정규화 Markdown (.md) 변환 완료 ({sourceMd.total_chars.toLocaleString()}자)
                  </span>
                )}
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <span>
                  <b>낭독 방식:</b>{" "}
                  {isSubtitleNarration
                    ? "🎬 자막 싱크 나레이션 (단일 해설자 고정)"
                    : isScriptDrama
                    ? "🎭 대본 자동 화자 분리"
                    : activeProject.summary.book_mode}
                </span>
                <span>· <b>총 챕터:</b> {activeProject.chapters.length}개</span>
              </div>
              {isSubtitleNarration ? (
                <div className="text-xs text-[var(--color-status-info)] bg-[var(--color-status-info)]/10 px-3 py-2 rounded-lg">
                  🎬 <b>자막 타임코드 싱크 나레이션 모드</b>: 자막 대화체는 화자 구분이 불분명해 목소리가 흔들릴 수 있으므로 <b>단일 해설자(나레이션) 전용</b>으로 고정됩니다. 내보내기 시 각 자막의 원본 시작·종료 타임코드에 맞춰 오디오가 자동 동기화되며, 자막 슬롯보다 발화가 길면 피치 변화 없이 자연스럽게 배속 보정됩니다.
                </div>
              ) : isScriptDrama ? (
                <div className="text-xs text-[var(--color-status-pass)] bg-[var(--color-status-pass)]/10 px-3 py-2 rounded-lg">
                  🎭 <b>대본 모드 자동 인식</b>: <code>화자: 대사</code>·괄호 감정 지시·지문을 자동 분석해 등장인물 {activeProject.characters.length}명을 확정 등록했습니다. LLM 분석 없이도 바로 3단계에서 캐릭터별 목소리를 지정할 수 있습니다.
                </div>
              ) : (
                <p className="text-xs text-[var(--color-text-secondary)]">
                  PDF·EPUB·TXT·대본·자막 등 어떤 형식의 문서를 열어도 정규화 Markdown(.md)으로 먼저 변환한 뒤 화자 분석·번역을 수행합니다.
                </p>
              )}
            </div>

            {/* 번역 오디오북 목표 언어 & 검열제거 원문 충실 설정 */}
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-4">
              <div className="space-y-1.5">
                <label className="text-sm font-bold flex items-center gap-1.5">
                  <Languages className="w-4 h-4 text-[var(--color-accent-500)]" />
                  오디오북 목표 언어 (번역 오디오북 설정)
                </label>
                <p className="text-xs text-[var(--color-text-secondary)]">
                  원하는 나라의 언어를 선택하면 2단계에서 책 분석 AI(LLM)가 화자·감정 분석과 문학 번역을 동시에 처리하고, 4단계 목소리 AI가 해당 언어로 낭독합니다.
                </p>
                <select
                  value={targetLang}
                  onChange={(e) => persistLangOptions(e.target.value, verbatimUncensored)}
                  className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs font-semibold"
                >
                  {TARGET_LANGUAGES.map((l) => (
                    <option key={l.code} value={l.code} className="bg-[#1A1C21]">
                      {l.label}
                    </option>
                  ))}
                </select>
                {targetLang === "zh" && defaultTtsModel?.model_id === "supertonic3_onnx" && (
                  <div className="text-[11px] text-[var(--color-status-warn)] bg-[var(--color-status-warn)]/10 px-3 py-2 rounded-lg">
                    💡 현재 기본 목소리 AI가 Supertonic 3입니다. 중국어(中文) 번역 오디오북 낭독에는 [모델 허브]에서 <b>Qwen3-TTS (0.6B 또는 1.7B VoiceDesign)</b>를 기본 지정해 주세요.
                  </div>
                )}
              </div>

              <div className="flex items-start justify-between gap-3 pt-3 border-t border-[var(--color-border-subtle)]">
                <div>
                  <div className="text-sm font-bold flex items-center gap-1.5">
                    <ShieldCheck className="w-4 h-4 text-[var(--color-status-info)]" />
                    검열 제거 · 본문 그대로 (Verbatim) 모드
                  </div>
                  <p className="text-xs text-[var(--color-text-secondary)] mt-0.5">
                    소설·문학 원문이나 번역 결과에서 거친 대사·어두운 묘사를 순화·생략·요약하지 않고 본문 그대로 옮깁니다.
                    {defaultLlmModel?.uncensored_verbatim && (
                      <span className="text-[var(--color-status-pass)] font-semibold">
                        {" "}({defaultLlmModel.display_name} 사용 시 기본 활성화)
                      </span>
                    )}
                  </p>
                </div>
                <button
                  onClick={() => persistLangOptions(targetLang, !verbatimUncensored)}
                  className={`px-3.5 py-1.5 rounded-lg text-xs font-bold shrink-0 ${
                    verbatimUncensored
                      ? "bg-[var(--color-status-info)] text-[#121316]"
                      : "bg-[var(--color-bg-elevated)]"
                  }`}
                >
                  {verbatimUncensored ? "켜짐 (본문 그대로)" : "꺼짐"}
                </button>
              </div>
            </div>

            {/* PDF 프로젝트 전용: 정밀 비전 OCR 재변환 패널 */}
            {sourceMd?.source_format === "pdf" && sourceMd.source_pdf_path && (
              <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-accent-500)]/40 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="text-sm font-bold flex items-center gap-1.5">
                      <Sparkles className="w-4 h-4 text-[var(--color-accent-500)]" />
                      PDF 정밀 재변환 (수식 · 표 · 그림 설명 · 다단 레이아웃 보강)
                    </div>
                    <p className="text-xs text-[var(--color-text-secondary)] mt-0.5">
                      복잡한 수식(LaTeX), 다단 논문, 표, 도표 설명이 필요한 PDF라면 전문 비전 AI 모델(Surya 2.5 · MinerU 2.5 Pro · Chandra 2 · Docling)로 전체 페이지를 재변환해 Markdown 품질을 높일 수 있습니다.
                    </p>
                  </div>
                  <button
                    onClick={() => {
                      setPendingPdfComparePath(sourceMd.source_pdf_path ?? null);
                      setTab("bench");
                    }}
                    className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] border border-[var(--color-accent-500)]/40 text-xs font-bold flex items-center gap-1 shrink-0"
                  >
                    <FlaskConical className="w-3.5 h-3.5" /> 비교실에서 1~2페이지 먼저 테스트 →
                  </button>
                </div>

                <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
                  <select
                    value={pdfEngineId}
                    onChange={(e) => setPdfEngineId(e.target.value)}
                    className="px-2.5 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs font-semibold md:col-span-2"
                  >
                    {pdfVisionModels.map((m) => {
                      const installed = m.install_state.kind === "Installed";
                      return (
                        <option key={m.model_id} value={m.model_id} className="bg-[#1A1C21]">
                          {installed ? "✓ " : "(미설치) "}
                          {m.display_name}
                        </option>
                      );
                    })}
                  </select>

                  <select
                    value={pdfDpi}
                    onChange={(e) => setPdfDpi(Number(e.target.value))}
                    className="px-2.5 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
                  >
                    <option value={120} className="bg-[#1A1C21]">120 DPI (빠름)</option>
                    <option value={150} className="bg-[#1A1C21]">150 DPI (표준)</option>
                    <option value={192} className="bg-[#1A1C21]">192 DPI (정밀 수식)</option>
                  </select>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <label className="flex items-center gap-2 text-xs cursor-pointer">
                    <input
                      type="checkbox"
                      checked={pdfIncludeImg}
                      onChange={(e) => setPdfIncludeImg(e.target.checked)}
                    />
                    <span>그림·도표 설명(&gt; [그림 설명])을 오디오북 본문에 포함</span>
                  </label>
                  <button
                    disabled={pdfReconverting}
                    onClick={handleReconvertPdf}
                    className="px-3.5 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-xs disabled:opacity-50"
                  >
                    {pdfReconverting ? "정밀 재변환 진행 중..." : "🔬 선택한 모델로 전체 PDF 정밀 재변환"}
                  </button>
                </div>

                {pdfReconverting && activeStageNotice && (
                  <div className="text-xs font-semibold text-[var(--color-accent-500)] bg-[var(--color-accent-soft)] px-3 py-2 rounded-lg">
                    ⏳ {activeStageNotice}
                  </div>
                )}
              </div>
            )}

            {/* 정규화 Markdown 미리보기 */}
            {sourceMd && (
              <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-2">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-bold flex items-center gap-1.5">
                    <FileText className="w-4 h-4 text-[var(--color-accent-500)]" />
                    정규화 변환된 Markdown (.md) 원본 확인
                  </span>
                  <button
                    onClick={() => setShowMdPreview(!showMdPreview)}
                    className="text-xs px-2.5 py-1 rounded-lg bg-[var(--color-bg-elevated)] font-semibold"
                  >
                    {showMdPreview ? "미리보기 접기" : "변환된 .md 미리보기"}
                  </button>
                </div>
                {showMdPreview && (
                  <pre className="max-h-72 overflow-y-auto p-3 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-mono whitespace-pre-wrap leading-relaxed border border-[var(--color-border-subtle)]">
                    {sourceMd.markdown_preview}
                  </pre>
                )}
              </div>
            )}

            <button
              onClick={() => setWizardStep(2)}
              className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
            >
              다음: 등장인물 & 대본 분석{targetLang !== "original" ? " · 번역" : ""} →
            </button>
          </div>
        )}

        {wizardStep === 2 && (
          <div className="grid grid-cols-12 gap-4 h-full min-h-0">
            <div className="col-span-4 min-h-0 bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-4 flex flex-col gap-3 overflow-y-auto">
              <div className="flex items-center justify-between">
                <h3 className="font-bold text-sm">
                  {isSubtitleNarration
                    ? "나레이션 화자 (단일 고정)"
                    : `등장인물 (${activeProject.characters.length})`}
                </h3>
                {!isSubtitleNarration && (
                  <button
                    onClick={async () => {
                      try {
                        await ipc("undo_last_character_merge", { projectId });
                        await reloadDetails();
                        await reloadChunks();
                        showToast("info", "방금 인물 합치기를 되돌렸습니다.");
                      } catch (e) {
                        showToast("warn", String(e));
                      }
                    }}
                    className="text-xs px-2 py-1 rounded bg-[var(--color-bg-elevated)] flex items-center gap-1"
                  >
                    <Undo2 className="w-3 h-3" /> 합치기 취소
                  </button>
                )}
              </div>

              {isSubtitleNarration && (
                <div className="p-2.5 rounded-xl bg-[var(--color-status-info)]/10 border border-[var(--color-status-info)]/30 text-[11px] text-[var(--color-status-info)] leading-relaxed">
                  🔒 자막 파일은 대화체 화자 혼선으로 목소리가 깨지지 않도록 <b>단일 해설자 나레이션</b>으로 고정됩니다. 다른 언어로 번역해도 원본 타임코드 싱크가 1:1 유지됩니다.
                </div>
              )}

              {/* 빠른 번역 언어 & 검열제거 토글 */}
              <div className="p-2.5 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2">
                <div className="flex items-center gap-1.5 text-[11px] font-bold text-[var(--color-text-secondary)]">
                  <Languages className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                  목표 언어 · 원문 충실 설정
                </div>
                <select
                  value={targetLang}
                  onChange={(e) => persistLangOptions(e.target.value, verbatimUncensored)}
                  className="w-full px-2 py-1.5 rounded bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs"
                >
                  {TARGET_LANGUAGES.map((l) => (
                    <option key={l.code} value={l.code} className="bg-[#1A1C21]">
                      {l.label}
                    </option>
                  ))}
                </select>
                <label className="flex items-center gap-1.5 text-[11px] cursor-pointer">
                  <input
                    type="checkbox"
                    checked={verbatimUncensored}
                    onChange={(e) => persistLangOptions(targetLang, e.target.checked)}
                  />
                  <span>검열 제거 · 본문 그대로(Verbatim) 유지</span>
                </label>
              </div>

              <button
                disabled={llmBusy || (isSubtitleNarration && targetLang === "original")}
                onClick={handleRunLlmAnalysis}
                className="w-full py-2.5 px-3 rounded-xl bg-[var(--color-accent-soft)] border border-[var(--color-accent-500)]/50 text-[var(--color-accent-500)] font-bold text-xs flex items-center justify-center gap-1.5 disabled:opacity-50"
              >
                <Sparkles className="w-3.5 h-3.5 shrink-0" />
                {llmBusy
                  ? activeStageNotice ?? "AI 분석·번역 중..."
                  : isSubtitleNarration
                  ? targetLang !== "original"
                    ? `AI 자막 ${targetLang.toUpperCase()} 번역 (타임코드 싱크 유지)`
                    : "자막은 단일 해설자 고정 (번역 언어 선택 시 활성화)"
                  : targetLang !== "original"
                  ? `AI 화자 분석 및 ${targetLang.toUpperCase()} 번역 실행`
                  : verbatimUncensored
                  ? "AI 정밀 화자·감정 분석 (본문 그대로)"
                  : "설치된 LLM으로 정밀 화자·감정 분석"}
              </button>

              {targetLang !== "original" && (
                <div className="text-[11px] text-[var(--color-text-secondary)] px-1">
                  선택된 목표 언어: <b>{targetLangLabel}</b>{" "}
                  {isSubtitleNarration
                    ? "(원본 자막 타임코드 1:1 유지 번역)"
                    : "(정규화 .md 원문 기준으로 번역)"}
                </div>
              )}

              <div className="space-y-2">
                {activeProject.characters.map((ch) => (
                  <div
                    key={ch.canonical_id}
                    className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] flex items-center justify-between"
                  >
                    <div>
                      <div className="font-bold text-sm flex items-center gap-2">
                        <span
                          className="w-2.5 h-2.5 rounded-full inline-block"
                          style={{ backgroundColor: ch.color_hex }}
                        />
                        {ch.display_name}
                      </div>
                      <div className="text-[11px] text-[var(--color-text-secondary)]">
                        {ch.role_type} · 대사 {ch.line_count}문장
                      </div>
                    </div>
                  </div>
                ))}
              </div>

              {/* 인물 합치기 (Merge) — 자막 나레이션 모드에서는 숨김 */}
              {!isSubtitleNarration && activeProject.characters.length >= 2 && (
                <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2">
                  <div className="text-[11px] font-bold flex items-center gap-1 text-[var(--color-text-secondary)]">
                    <GitMerge className="w-3.5 h-3.5" /> 중복 인물 합치기
                  </div>
                  <div className="grid grid-cols-2 gap-1.5">
                    <select
                      value={mergeSource}
                      onChange={(e) => setMergeSource(e.target.value)}
                      className="px-2 py-1 rounded bg-[var(--color-bg-surface)] text-xs border border-[var(--color-border-subtle)]"
                    >
                      <option value="">합칠 인물...</option>
                      {activeProject.characters.map((c) => (
                        <option key={c.canonical_id} value={c.canonical_id} className="bg-[#1A1C21]">
                          {c.display_name}
                        </option>
                      ))}
                    </select>
                    <select
                      value={mergeTarget}
                      onChange={(e) => setMergeTarget(e.target.value)}
                      className="px-2 py-1 rounded bg-[var(--color-bg-surface)] text-xs border border-[var(--color-border-subtle)]"
                    >
                      <option value="">기준 인물...</option>
                      {activeProject.characters.map((c) => (
                        <option key={c.canonical_id} value={c.canonical_id} className="bg-[#1A1C21]">
                          {c.display_name}
                        </option>
                      ))}
                    </select>
                  </div>
                  <button
                    onClick={handleMergeCharacters}
                    className="w-full py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold"
                  >
                    선택한 두 인물 합치기
                  </button>
                </div>
              )}

              <button
                onClick={() => setWizardStep(3)}
                className="mt-auto w-full py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
              >
                {isSubtitleNarration
                  ? "다음: 해설자 목소리 고정 →"
                  : "다음: 캐릭터 목소리 고정 →"}
              </button>
            </div>

            <div className="col-span-8 min-h-0 overflow-hidden bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-4 flex flex-col">
              <div className="shrink-0 flex items-center justify-between pb-3">
                <div className="flex items-center gap-2">
                  <button
                    onClick={() => {
                      setOnlyFlagged(false);
                      reloadChunks(activeChapterIdx, false);
                    }}
                    className={`px-3 py-1 rounded-full text-xs font-semibold ${
                      !onlyFlagged ? "bg-[var(--color-accent-500)] text-[#121316]" : "bg-[var(--color-bg-elevated)]"
                    }`}
                  >
                    전체 보기 ({chunks.length})
                  </button>
                  <button
                    onClick={() => {
                      setOnlyFlagged(true);
                      reloadChunks(activeChapterIdx, true);
                    }}
                    className={`px-3 py-1 rounded-full text-xs font-semibold ${
                      onlyFlagged ? "bg-[var(--color-status-warn)] text-[#121316]" : "bg-[var(--color-bg-elevated)]"
                    }`}
                  >
                    ▲ 확인 필요만
                  </button>
                </div>
              </div>
              <div
                ref={listParentRef}
                className="flex-1 min-h-0 overflow-y-scroll pr-2"
                style={{ overflowAnchor: "none", scrollbarGutter: "stable" }}
              >
                <div
                  style={{ height: `${rowVirtualizer.getTotalSize()}px`, position: "relative" }}
                >
                  {rowVirtualizer.getVirtualItems().map((vRow) => {
                    const c = chunks[vRow.index];
                    if (!c) return null;
                    return (
                      <div
                        key={c.chunk_id}
                        data-index={vRow.index}
                        ref={rowVirtualizer.measureElement}
                        style={{
                          position: "absolute",
                          top: 0,
                          left: 0,
                          width: "100%",
                          transform: `translateY(${vRow.start}px)`,
                        }}
                        className="pb-2"
                      >
                        <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)]">
                          <div className="flex items-center justify-between text-xs mb-1">
                            <span className="font-bold flex flex-wrap items-center gap-1.5" style={{ color: c.speaker_color }}>
                              {c.speaker_name} · {c.emotion}
                              <span className="px-1.5 py-0.2 rounded bg-[var(--color-bg-surface)] text-[10px] font-mono text-[var(--color-text-secondary)]">
                                {c.lang.toUpperCase()}
                              </span>
                              {c.sync_start_ms != null && c.sync_end_ms != null && (
                                <span className="px-1.5 py-0.5 rounded bg-[var(--color-status-info)]/15 text-[10px] font-mono text-[var(--color-status-info)]">
                                  ⏱ {fmtSyncMs(c.sync_start_ms)} → {fmtSyncMs(c.sync_end_ms)} (
                                  {((c.sync_end_ms - c.sync_start_ms) / 1000).toFixed(1)}초)
                                </span>
                              )}
                            </span>
                            {statusBadge(c)}
                          </div>
                          <p className="text-sm leading-relaxed break-words">{c.display_text}</p>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>
          </div>
        )}

        {wizardStep === 3 && (
          <div className="max-w-5xl mx-auto space-y-5 overflow-y-auto h-full pb-6 pr-1">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div>
                <h2 className="text-lg font-bold">
                  {isSubtitleNarration
                    ? "3단계: 자막 나레이션 해설자 목소리 선택 · 고정"
                    : "3단계: 캐릭터 목소리 선택 · 변경 · 고정"}
                </h2>
                <p className="text-xs text-[var(--color-text-secondary)] mt-1">
                  다운로드한 로컬 AI 목소리 모델을 선택하고, 캐릭터별 성우 프리셋·목소리 묘사·참조 WAV를 자유롭게 바꿔 바로 들어볼 수 있습니다. (Windows 기계음 제외)
                </p>
              </div>
              <button
                onClick={() => setTab("models")}
                className="px-3 py-1.5 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1.5 shrink-0"
              >
                <Volume2 className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                모델 허브에서 목소리 테스트 · 추가 다운로드 →
              </button>
            </div>

            {/* 현재 사용할 목소리 AI 모델 선택기 */}
            {installedTtsModels.length === 0 ? (
              <div className="p-5 rounded-2xl bg-[var(--color-status-warn)]/10 border border-[var(--color-status-warn)]/40 flex flex-wrap items-center justify-between gap-3">
                <div className="space-y-1">
                  <div className="text-sm font-bold text-[var(--color-status-warn)]">
                    설치된 목소리 AI 모델이 없습니다 (Windows 기본 기계음은 제외되어 있습니다)
                  </div>
                  <p className="text-xs text-[var(--color-text-secondary)]">
                    [모델 허브 → 2. 목소리 AI]에서 <b>Supertonic 3</b>(초고속 10성우 · 210MB) 또는 <b>Qwen3-TTS 1.7B VoiceDesign / CustomVoice</b>를 다운로드해 주세요.
                  </p>
                </div>
                <button
                  onClick={() => setTab("models")}
                  className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-xs shrink-0"
                >
                  모델 허브로 이동 →
                </button>
              </div>
            ) : (
              <div className="space-y-3">
                <div className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex flex-wrap items-center justify-between gap-3">
                  <div className="space-y-0.5 min-w-[220px]">
                    <div className="text-xs font-bold flex items-center gap-1.5">
                      <Sparkles className="w-4 h-4 text-[var(--color-accent-500)]" />
                      현재 사용할 목소리 AI 모델 (설치됨 {installedTtsModels.length}종)
                    </div>
                    <p className="text-[11px] text-[var(--color-text-secondary)]">
                      {selectedTtsModel?.backend === "crispasr_supertonic"
                        ? "Supertonic 3: 아래 각 캐릭터 카드에서 10명의 내장 성우(F1~F5 여성 · M1~M5 남성)를 직접 골라 바꿀 수 있습니다."
                        : selectedTtsModel?.backend === "crispasr_qwen3_customvoice"
                        ? "Qwen3-TTS CustomVoice: 한국어 Sohee 포함 9명의 내장 성우와 감정 지시를 조합할 수 있습니다."
                        : selectedTtsModel?.backend === "crispasr_qwen3_voicedesign"
                        ? "Qwen3-TTS VoiceDesign: 목소리 묘사 문장과 [🎲 다른 음색 뽑기]로 원하는 음색을 무제한 창조합니다."
                        : selectedTtsModel?.backend?.includes("cosyvoice3")
                        ? "CosyVoice 3 RL: 한국어(FLEURS-KO) 등 8종 내장 성우를 바로 쓰거나 [샘플 WAV 등록]으로 3~10초 목소리 복제가 가능합니다."
                        : selectedTtsModel?.backend === "crispasr_voxcpm2"
                        ? "VoxCPM2 48kHz: 초고음질 48kHz 제로샷 낭독 또는 [샘플 WAV 등록]으로 30개 언어 자연스러운 복제를 지원합니다."
                        : selectedTtsModel?.backend === "crispasr_chatterbox"
                        ? "Chatterbox Multilingual v3: 23개 언어 감정 표현 특화 — 아래 [모델별 전문가 옵션]에서 감정 과장(Exaggeration)과 CFG를 조절하세요."
                        : selectedTtsModel?.backend === "crispasr_omnivoice"
                        ? "OmniVoice 0.6B: 600+ 언어 · 아래 성별/연령/음높이 조합 또는 [샘플 WAV 등록]으로 음색을 만듭니다 (비상업용 CC-BY-NC)."
                        : selectedTtsModel?.supports_cloning
                        ? "Qwen3-TTS 0.6B Base: [샘플 WAV 등록]이나 VoiceDesign으로 만든 기준 목소리를 그대로 복제해 낭독합니다."
                        : "선택한 로컬 AI 목소리 모델로 기준 음성을 생성합니다."}
                    </p>
                  </div>
                  <select
                    value={selectedTtsModel?.model_id ?? ""}
                    onChange={(e) => handleSwitchActiveTtsModel(e.target.value)}
                    className="px-3 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs font-bold min-w-[280px]"
                  >
                    {installedTtsModels.map((m) => (
                      <option key={m.model_id} value={m.model_id} className="bg-[#1A1C21]">
                        {m.display_name}
                      </option>
                    ))}
                  </select>
                </div>

                {/* 모델 아키텍처별 전문가 옵션 (접힘 기본 · 오디오북 최적 기본값 운영) */}
                <TtsExpertOptionsPanel
                  profile={activeTtsProfile}
                  params={activeTtsExpertParams}
                  onChange={setActiveTtsExpertParams}
                  onSave={handleSaveActiveTtsExpertParams}
                  onReset={handleResetActiveTtsExpertParams}
                  saving={savingTtsExpert}
                />
              </div>
            )}

            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              {activeProject.characters.map((ch) => {
                const draftPrompt = promptDrafts[ch.canonical_id] ?? ch.voice_prompt;
                const currentPreset =
                  presetDrafts[ch.canonical_id] ??
                  (ch.preset_fallback && activeTtsPresets.some((p) => p.id === ch.preset_fallback)
                    ? ch.preset_fallback
                    : activeTtsPresets[0]?.id ?? "");
                const isBusy = anchorBusyId === ch.canonical_id;
                const hasPresetPicker = activeTtsPresets.length > 0;
                const isVoiceDesign = selectedTtsModel?.backend === "crispasr_qwen3_voicedesign";
                const isOmniVoice = Boolean(activeTtsProfile?.omnivoice_vocab);
                const isCustomVoice = selectedTtsModel?.backend === "crispasr_qwen3_customvoice";
                const supportsFreeform = activeTtsProfile
                  ? activeTtsProfile.supports_freeform_instruct
                  : isVoiceDesign || isCustomVoice;
                const supportsWavClone = activeTtsProfile
                  ? activeTtsProfile.supports_wav_cloning
                  : Boolean(selectedTtsModel?.supports_cloning);
                const supportsSeedReroll =
                  isVoiceDesign ||
                  isOmniVoice ||
                  selectedTtsModel?.backend === "crispasr_voxcpm2" ||
                  selectedTtsModel?.backend === "crispasr_chatterbox";

                return (
                  <div
                    key={ch.canonical_id}
                    className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-bold flex items-center gap-2 min-w-0">
                        <span
                          className="w-3 h-3 rounded-full shrink-0"
                          style={{ backgroundColor: ch.color_hex }}
                        />
                        <span className="truncate">{ch.display_name}</span>
                        <span className="text-[11px] font-normal text-[var(--color-text-muted)]">
                          ({ch.line_count}문장)
                        </span>
                      </span>
                      <span className="text-[11px] px-2 py-0.5 rounded-full bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)] shrink-0">
                        {ch.is_locked
                          ? `🔒 고정됨${ch.preset_fallback ? ` · ${ch.preset_fallback}` : ` · #${ch.fixed_seed}`}`
                          : "대기"}
                      </span>
                    </div>

                    {/* 1) 내장 성우 프리셋 선택기 (Supertonic 3 / Qwen3 CustomVoice / CosyVoice 3 / Kokoro) + 공유 캐시 즉시 미리듣기 */}
                    {hasPresetPicker && (() => {
                      const cachedPreset = findCachedPresetSample(currentPreset);
                      const isQuickPreviewBusy = previewBusyKey === `${ch.canonical_id}:${currentPreset}`;
                      return (
                        <div className="space-y-1">
                          <label className="text-[11px] font-bold text-[var(--color-text-secondary)]">
                            성우 선택 (옆 [미리듣기]로 먼저 들어본 뒤 [이 목소리 적용·듣기]로 고정하세요)
                          </label>
                          <div className="flex items-center gap-1.5">
                            <select
                              value={currentPreset}
                              onChange={(e) =>
                                setPresetDrafts((prev) => ({
                                  ...prev,
                                  [ch.canonical_id]: e.target.value,
                                }))
                              }
                              className="flex-1 min-w-0 px-2.5 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs font-semibold"
                            >
                              {activeTtsPresets.map((p) => {
                                const saved = Boolean(findCachedPresetSample(p.id));
                                return (
                                  <option key={p.id} value={p.id} className="bg-[#1A1C21]">
                                    {p.label}
                                    {saved ? " [✓ 저장됨]" : ""}
                                  </option>
                                );
                              })}
                            </select>
                            <button
                              type="button"
                              disabled={isQuickPreviewBusy || isBusy || !currentPreset}
                              onClick={() => handleQuickPreviewPreset(ch.canonical_id, currentPreset)}
                              className={`px-2.5 py-2 rounded-lg text-xs font-bold flex items-center gap-1 shrink-0 border disabled:opacity-50 ${
                                cachedPreset
                                  ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)] border-[var(--color-status-pass)]/40 hover:bg-[var(--color-status-pass)]/25"
                                  : "bg-[var(--color-bg-elevated)] text-[var(--color-text-primary)] border-[var(--color-border-strong)] hover:bg-[var(--color-border-subtle)]"
                              }`}
                              title={
                                cachedPreset
                                  ? "이미 저장된 샘플이 있어 AI 재호출 없이 0초 즉시 재생됩니다"
                                  : "이 성우의 샘플 목소리를 생성해 자동 저장 후 바로 들려줍니다"
                              }
                            >
                              <Volume2 className="w-3.5 h-3.5" />
                              {isQuickPreviewBusy
                                ? "생성 중..."
                                : cachedPreset
                                ? "즉시 듣기"
                                : "미리듣기"}
                            </button>
                          </div>
                          {activeTtsPresets.find((p) => p.id === currentPreset) && (
                            <div className="text-[11px] text-[var(--color-text-muted)]">
                              {activeTtsPresets.find((p) => p.id === currentPreset)?.description}
                            </div>
                          )}
                        </div>
                      );
                    })()}

                    {/* 2) OmniVoice 구조화 속성 조합기 */}
                    {isOmniVoice && activeTtsProfile?.omnivoice_vocab && (
                      <OmniVoiceAttrPicker
                        compact
                        vocab={activeTtsProfile.omnivoice_vocab}
                        value={draftPrompt}
                        onChange={(next) =>
                          setPromptDrafts((prev) => ({
                            ...prev,
                            [ch.canonical_id]: next,
                          }))
                        }
                      />
                    )}

                    {/* 2b) 목소리 묘사 입력 (VoiceDesign / CustomVoice / Qwen3 0.6B Base 앵커 생성용) */}
                    {!isOmniVoice &&
                      (supportsFreeform || selectedTtsModel?.backend === "crispasr_qwen3_tts") && (
                        <div className="space-y-1.5">
                          <div className="flex flex-wrap gap-1">
                            {VOICE_STYLE_PRESETS.map((chip) => (
                              <button
                                key={chip.label}
                                type="button"
                                onClick={() =>
                                  setPromptDrafts((prev) => ({
                                    ...prev,
                                    [ch.canonical_id]: chip.prompt,
                                  }))
                                }
                                className={`px-2 py-0.5 rounded-full text-[10px] font-semibold border ${
                                  draftPrompt === chip.prompt
                                    ? "bg-[var(--color-accent-500)] text-[#121316] border-[var(--color-accent-500)]"
                                    : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
                                }`}
                              >
                                {chip.label}
                              </button>
                            ))}
                          </div>
                          <input
                            value={draftPrompt}
                            onChange={(e) =>
                              setPromptDrafts((prev) => ({
                                ...prev,
                                [ch.canonical_id]: e.target.value,
                              }))
                            }
                            placeholder={
                              isCustomVoice
                                ? "선택 사항: 감정·톤 지시 (예: 차분하고 따뜻한 어조로)"
                                : "목소리 분위기 묘사 (예: 차분하고 따뜻한 30대 여성 해설자)"
                            }
                            className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs outline-none"
                          />
                        </div>
                      )}

                    {/* 3) 성우 보관함에서 1클릭 적용 */}
                    {globalVoices.length > 0 && (
                      <select
                        defaultValue=""
                        disabled={isBusy}
                        onChange={(e) => {
                          const vid = e.target.value;
                          e.target.value = "";
                          if (vid) handleApplyGlobalVoice(ch.canonical_id, vid);
                        }}
                        className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-[11px]"
                      >
                        <option value="" className="bg-[#1A1C21]">
                          🎭 글로벌 성우 보관함에서 목소리 불러와 적용...
                        </option>
                        {globalVoices.map((gv) => (
                          <option key={gv.voice_id} value={gv.voice_id} className="bg-[#1A1C21]">
                            {gv.display_name} ({gv.gender} · {gv.age_band})
                          </option>
                        ))}
                      </select>
                    )}

                    <div className="flex flex-wrap gap-1.5 pt-1">
                      <button
                        disabled={isBusy || installedTtsModels.length === 0}
                        onClick={() =>
                          handleGenerateAnchor(ch.canonical_id, ch.voice_prompt, {
                            presetSlot: hasPresetPicker ? currentPreset : undefined,
                          })
                        }
                        className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold flex items-center gap-1 disabled:opacity-50"
                      >
                        <Mic className="w-3.5 h-3.5" />
                        {isBusy
                          ? "AI 생성 중..."
                          : hasPresetPicker
                          ? "이 목소리 적용·듣기"
                          : "기준 목소리 생성·고정"}
                      </button>

                      {supportsSeedReroll && (
                        <button
                          disabled={isBusy}
                          onClick={() => {
                            const nextSeed = Math.floor(Math.random() * 90000) + 1000;
                            handleGenerateAnchor(ch.canonical_id, ch.voice_prompt, {
                              seed: nextSeed,
                            });
                          }}
                          className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-xs font-semibold flex items-center gap-1 disabled:opacity-50"
                          title="새 랜덤 시드로 다른 음색을 다시 생성해 들어봅니다"
                        >
                          <Dices className="w-3.5 h-3.5 text-[var(--color-accent-500)]" /> 다른 음색 뽑기
                        </button>
                      )}

                      {supportsWavClone && (
                        <button
                          disabled={isBusy}
                          onClick={() => handleImportVoiceWav(ch.canonical_id)}
                          className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-xs font-semibold flex items-center gap-1 disabled:opacity-50"
                          title="내 PC의 3~10초 WAV 파일을 등록해 선택된 복제 모델(Qwen3/VoxCPM2/CosyVoice3/OmniVoice)로 복제합니다"
                        >
                          <FolderOpen className="w-3.5 h-3.5 text-[var(--color-accent-500)]" /> 샘플 WAV 등록
                        </button>
                      )}

                      {ch.anchor_wav_path && (
                        <button
                          onClick={async () => {
                            const url = await resolvePlayableAudioUrl(ch.anchor_wav_path);
                            setNowPlaying({
                              url,
                              label: `${ch.display_name} 기준 목소리${
                                ch.preset_fallback ? ` (${ch.preset_fallback})` : ""
                              }`,
                            });
                          }}
                          className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-xs font-semibold flex items-center gap-1"
                        >
                          <Play className="w-3 h-3 text-[var(--color-accent-500)]" /> 듣기
                        </button>
                      )}

                      {ch.anchor_wav_path && (
                        <button
                          onClick={() => handleSaveGlobalVoice(ch.canonical_id)}
                          className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] text-xs flex items-center gap-1"
                          title="글로벌 성우 보관함에 저장"
                        >
                          <BookmarkPlus className="w-3.5 h-3.5" /> 성우함 저장
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
            <div className="flex flex-wrap gap-3">
              <button
                disabled={installedTtsModels.length === 0}
                onClick={() => handleStartBuild(1, false)}
                className="px-4 py-2.5 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-sm font-bold disabled:opacity-50"
              >
                1챕터만 먼저 제작해보기
              </button>
              <button
                disabled={installedTtsModels.length === 0}
                onClick={() => handleStartBuild(null, false)}
                className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] text-sm font-extrabold disabled:opacity-50"
              >
                {checkpoint && checkpoint.completed_chunks > 0 && checkpoint.remaining_chunks > 0
                  ? `이어서 오디오북 제작 (${checkpoint.completed_chunks}/${checkpoint.total_chunks} 완료) →`
                  : "전체 오디오북 제작 시작 →"}
              </button>
            </div>
          </div>
        )}

        {wizardStep === 4 && (() => {
          const shownCompleted = buildProgress
            ? buildProgress.completed
            : checkpoint?.completed_chunks ?? 0;
          const shownTotal = buildProgress
            ? buildProgress.total
            : checkpoint?.total_chunks ?? chunks.length;
          const shownPct =
            shownTotal > 0 ? Math.min(100, Math.round((shownCompleted / shownTotal) * 100)) : 0;
          const hasPartialCheckpoint =
            !buildProgress &&
            checkpoint != null &&
            checkpoint.completed_chunks > 0 &&
            checkpoint.remaining_chunks > 0;
          const isAllDoneCheckpoint =
            !buildProgress &&
            checkpoint != null &&
            checkpoint.total_chunks > 0 &&
            checkpoint.remaining_chunks === 0;

          return (
            <div className="max-w-3xl mx-auto space-y-5">
              <h2 className="text-lg font-bold">4단계: 자동 제작 & AI 자체 검수</h2>
              <div className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-4">
                {activeStageNotice && (
                  <div className="px-3 py-2 rounded-xl bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] text-xs font-bold">
                    ⚡ {activeStageNotice}
                  </div>
                )}

                {hasPartialCheckpoint && (
                  <div className="p-3 rounded-xl bg-[var(--color-status-pass)]/10 border border-[var(--color-status-pass)]/30 text-xs space-y-1">
                    <div className="font-bold text-[var(--color-status-pass)]">
                      💾 저장된 체크포인트 감지됨 ({checkpoint.completed_chunks} / {checkpoint.total_chunks} 문장 완료 · {shownPct}%)
                    </div>
                    <p className="text-[var(--color-text-secondary)]">
                      일시정지·앱 종료·업데이트 이전까지 완성된 문장 WAV는 그대로 보존됩니다. <b>[이어서 제작하기]</b>를 누르면 남은{" "}
                      <b>{checkpoint.remaining_chunks}개 문장</b>부터 바로 이어서 합성합니다.
                    </p>
                  </div>
                )}

                {!buildProgress && checkpoint?.model_changed_since_checkpoint && (
                  <div className="p-3 rounded-xl bg-[var(--color-status-warn)]/12 border border-[var(--color-status-warn)]/35 text-xs text-[var(--color-status-warn)]">
                    ⚠ 이전 체크포인트(<code>{checkpoint.last_tts_model_id}</code>)와 현재 선택된 목소리 모델(
                    <code>{checkpoint.active_tts_model_id}</code>)이 다릅니다. 전체를 새 목소리로 통일하려면{" "}
                    <b>[처음부터 다시 제작]</b>을, 남은 문장만 이어가려면 <b>[이어서 제작하기]</b>를 선택하세요.
                  </div>
                )}

                <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
                  <span className="font-semibold">
                    {buildProgress
                      ? `진행 중: ${buildProgress.completed} / ${buildProgress.total} 문장 (${shownPct}% · 남은 시간 약 ${buildProgress.etaSec}초)`
                      : hasPartialCheckpoint
                      ? `일시정지됨: ${shownCompleted} / ${shownTotal} 문장 완료 (남은 ${checkpoint.remaining_chunks}문장)`
                      : isAllDoneCheckpoint
                      ? `모든 ${shownTotal}개 문장 제작이 완료되어 있습니다 (100%)`
                      : "제작을 시작할 준비가 되었습니다."}
                  </span>
                  <span className="text-xs text-[var(--color-text-secondary)]">
                    ☀ 절전 방지 · {onAcPower ? "AC 전원" : `배터리 ${batteryPct ?? "?"}% (20% 이하 자동저장)`}
                  </span>
                </div>

                <div className="w-full h-3 rounded-full bg-[var(--color-bg-elevated)] overflow-hidden">
                  <div
                    className="h-full bg-[var(--color-accent-500)] transition-all"
                    style={{ width: `${shownPct}%` }}
                  />
                </div>

                <div className="flex flex-wrap gap-3">
                  {!buildProgress ? (
                    <>
                      {hasPartialCheckpoint ? (
                        <>
                          <button
                            onClick={() => handleStartBuild(null, false)}
                            className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] hover:bg-[var(--color-accent-600)] text-[#121316] font-extrabold text-sm"
                          >
                            ▶ 이어서 제작하기 (남은 {checkpoint.remaining_chunks}문장)
                          </button>
                          <button
                            onClick={() => handleStartBuild(null, true)}
                            className="px-4 py-2.5 rounded-xl bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-strong)] text-xs font-bold flex items-center gap-1.5"
                            title="기존 완료 문장을 건너뛰지 않고 1번 문장부터 전부 새로 합성합니다"
                          >
                            <RotateCcw className="w-3.5 h-3.5" /> 처음부터 다시 제작
                          </button>
                        </>
                      ) : isAllDoneCheckpoint ? (
                        <>
                          <button
                            onClick={() => setWizardStep(5)}
                            className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] hover:bg-[var(--color-accent-600)] text-[#121316] font-extrabold text-sm"
                          >
                            5단계 편집 · 저장으로 이동 →
                          </button>
                          <button
                            onClick={() => handleStartBuild(null, true)}
                            className="px-4 py-2.5 rounded-xl bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-strong)] text-xs font-bold flex items-center gap-1.5"
                          >
                            <RotateCcw className="w-3.5 h-3.5" /> 처음부터 다시 제작
                          </button>
                        </>
                      ) : (
                        <button
                          onClick={() => handleStartBuild(null, false)}
                          className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
                        >
                          ▶ 지금 제작 시작
                        </button>
                      )}
                    </>
                  ) : (
                    <button
                      disabled={pausingBuild}
                      onClick={handlePauseBuild}
                      className="px-4 py-2 rounded-xl bg-[var(--color-status-warn)] text-[#121316] font-bold text-sm flex items-center gap-1 disabled:opacity-60"
                    >
                      <Pause className="w-4 h-4" />
                      {pausingBuild ? "현재 문장 저장 후 일시정지 중..." : "안전 일시정지"}
                    </button>
                  )}
                </div>
              </div>
            </div>
          );
        })()}

        {wizardStep === 5 && (
          <div className="grid grid-cols-12 gap-4 h-full min-h-0">
            {/* 좌측 스튜디오 편집기 (58%) */}
            <div className="col-span-7 min-h-0 overflow-hidden bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-4 flex flex-col">
              <div className="shrink-0 flex items-center justify-between pb-3">
                <div>
                  <h3 className="font-bold text-sm">스튜디오 문장 검수 · 편집 및 버전 선택</h3>
                  <p className="text-[11px] text-[var(--color-text-muted)]">
                    최초본은 자동 보존되며, 2차·3차 편집본이 생기면 [수정 전] 목록에서 비교 후 원하는 버전을 선택할 수 있습니다.
                  </p>
                </div>
                <button
                  onClick={() => {
                    const next = !onlyFlagged;
                    setOnlyFlagged(next);
                    reloadChunks(activeChapterIdx, next);
                  }}
                  className="shrink-0 px-2.5 py-1 rounded-full text-xs bg-[var(--color-bg-elevated)]"
                >
                  {onlyFlagged ? "전체 보기" : "▲ 확인 필요만"}
                </button>
              </div>
              <div className="flex-1 min-h-0 overflow-y-scroll space-y-2.5 pr-2" style={{ scrollbarGutter: "stable" }}>
                {chunks.map((c) => {
                  const isEditing = editingChunkId === c.chunk_id;
                  const takeCount = c.take_count ?? 0;
                  const takesOpen = openTakesChunkId === c.chunk_id;
                  const chunkTakes = takesByChunk[c.chunk_id] ?? [];
                  const selectedEditModel = installedTtsModels.find(
                    (m) => m.model_id === editModelId
                  );
                  const editIsOmniVoice = Boolean(editModelProfile?.omnivoice_vocab);
                  const editHasPresets = Boolean(
                    editModelProfile && editModelProfile.presets.length > 0
                  );
                  const editSupportsFreeform =
                    !editIsOmniVoice &&
                    (Boolean(editModelProfile?.supports_freeform_instruct) ||
                      selectedEditModel?.backend === "crispasr_qwen3_tts");
                  const editIsPureClone =
                    !editIsOmniVoice &&
                    !editHasPresets &&
                    !editSupportsFreeform &&
                    Boolean(editModelProfile?.supports_wav_cloning);

                  return (
                    <div
                      key={c.chunk_id}
                      className="p-3.5 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-1 text-xs">
                        <span className="font-bold flex flex-wrap items-center gap-1.5" style={{ color: c.speaker_color }}>
                          <span>
                            #{c.seq_idx} · {c.speaker_name} · {c.emotion}
                          </span>
                          {c.sync_start_ms != null && c.sync_end_ms != null && (
                            <span className="px-1.5 py-0.5 rounded bg-[var(--color-status-info)]/15 text-[10px] font-mono text-[var(--color-status-info)]">
                              ⏱ {fmtSyncMs(c.sync_start_ms)} → {fmtSyncMs(c.sync_end_ms)}
                            </span>
                          )}
                        </span>
                        <div className="flex items-center gap-2">
                          {c.last_cer !== null && (
                            <span className="font-mono text-[10px] px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)]">
                              CER {(c.last_cer * 100).toFixed(1)}%
                            </span>
                          )}
                          {c.last_speaker_sim !== null && (
                            <span className="font-mono text-[10px] px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)]">
                              유사도 {(c.last_speaker_sim * 100).toFixed(0)}%
                            </span>
                          )}
                          {statusBadge(c)}
                          <span className="text-[var(--color-text-muted)]">
                            {c.sync_start_ms != null && c.sync_end_ms != null
                              ? `슬롯 ${((c.sync_end_ms - c.sync_start_ms) / 1000).toFixed(1)}초`
                              : `⏱ ${(c.pause_after_ms / 1000).toFixed(1)}초`}
                          </span>
                        </div>
                      </div>
                      <p className="text-sm">{c.display_text}</p>
                      {c.last_reason && (
                        <div className="text-[11px] text-[var(--color-status-warn)]">
                          사유: {c.last_reason}
                        </div>
                      )}
                      {isEditing ? (
                        <div className="space-y-2.5 pt-2.5 border-t border-[var(--color-border-subtle)]">
                          <div className="space-y-1">
                            <div className="text-[11px] font-semibold text-[var(--color-text-secondary)]">
                              읽기 텍스트 · 발음 수정
                            </div>
                            <textarea
                              rows={2}
                              value={editTtsText}
                              onChange={(e) => setEditTtsText(e.target.value)}
                              className="w-full p-2 rounded-lg bg-[var(--color-bg-surface)] text-xs border border-[var(--color-border-strong)]"
                            />
                            <label className="flex items-center gap-1.5 text-[11px] text-[var(--color-text-secondary)]">
                              <input
                                type="checkbox"
                                checked={editDisplayToo}
                                onChange={(e) => setEditDisplayToo(e.target.checked)}
                              />
                              원문 자막도 같이 수정하기
                            </label>
                          </div>

                          <div className="grid grid-cols-1 sm:grid-cols-3 gap-2 text-xs">
                            <label className="space-y-1">
                              <span className="block text-[11px] text-[var(--color-text-secondary)]">
                                화자 (캐릭터)
                              </span>
                              <select
                                value={editSpeakerId}
                                onChange={(e) => handleEditSpeakerChange(e.target.value)}
                                className="w-full px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs"
                              >
                                {activeProject.characters.map((ch) => (
                                  <option key={ch.canonical_id} value={ch.canonical_id} className="bg-[#1A1C21]">
                                    {ch.display_name} ({ch.gender})
                                  </option>
                                ))}
                              </select>
                            </label>
                            <label className="space-y-1">
                              <span className="block text-[11px] text-[var(--color-text-secondary)]">
                                말하기 속도 (배속)
                              </span>
                              <input
                                type="number"
                                min={0.75}
                                max={1.4}
                                step={0.05}
                                value={editSpeed}
                                onChange={(e) => setEditSpeed(Number(e.target.value))}
                                className="w-full px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] font-mono text-xs"
                              />
                            </label>
                            <label className="space-y-1">
                              <span className="block text-[11px] text-[var(--color-text-secondary)]">
                                문장 뒤 쉬기 (ms)
                              </span>
                              <input
                                type="number"
                                min={0}
                                max={3000}
                                step={100}
                                value={editPauseMs}
                                onChange={(e) => setEditPauseMs(Number(e.target.value))}
                                className="w-full px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] font-mono text-xs"
                              />
                            </label>
                          </div>

                          <div className="p-2.5 rounded-lg bg-[var(--color-bg-surface)]/80 border border-[var(--color-border-subtle)] space-y-2">
                            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 text-xs">
                              <label className="space-y-1">
                                <span className="block text-[11px] font-semibold text-[var(--color-text-secondary)]">
                                  AI 목소리 모델 변경
                                </span>
                                <select
                                  value={editModelId}
                                  onChange={(e) => setEditModelId(e.target.value)}
                                  className="w-full px-2 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs"
                                >
                                  {installedTtsModels.length === 0 ? (
                                    <option value="" className="bg-[#1A1C21]">
                                      설치된 목소리 AI 모델 없음
                                    </option>
                                  ) : (
                                    installedTtsModels.map((m) => (
                                      <option key={m.model_id} value={m.model_id} className="bg-[#1A1C21]">
                                        {m.display_name}
                                        {m.install_state.kind === "Installed" && m.install_state.is_default
                                          ? " ★ 기본"
                                          : ""}
                                      </option>
                                    ))
                                  )}
                                </select>
                              </label>

                              {editHasPresets && editModelProfile && (
                                <label className="space-y-1">
                                  <span className="block text-[11px] font-semibold text-[var(--color-text-secondary)]">
                                    목소리 / 성우 선택
                                  </span>
                                  <select
                                    value={editPresetSlot}
                                    onChange={(e) => setEditPresetSlot(e.target.value)}
                                    className="w-full px-2 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs"
                                  >
                                    {editModelProfile.supports_wav_cloning && (
                                      <option value="" className="bg-[#1A1C21]">
                                        캐릭터 고정 목소리(앵커 복제) 유지
                                      </option>
                                    )}
                                    {editModelProfile.presets.map((p) => (
                                      <option key={p.id} value={p.id} className="bg-[#1A1C21]">
                                        {p.label} ({p.gender})
                                      </option>
                                    ))}
                                  </select>
                                </label>
                              )}
                            </div>

                            {editIsOmniVoice && editModelProfile?.omnivoice_vocab && (
                              <OmniVoiceAttrPicker
                                compact
                                vocab={editModelProfile.omnivoice_vocab}
                                value={editVoicePrompt}
                                onChange={setEditVoicePrompt}
                              />
                            )}

                            {editSupportsFreeform && (
                              <div className="space-y-1.5">
                                <div className="flex flex-wrap gap-1">
                                  {VOICE_STYLE_PRESETS.map((chip) => (
                                    <button
                                      key={chip.label}
                                      type="button"
                                      onClick={() => setEditVoicePrompt(chip.prompt)}
                                      className={`px-2 py-0.5 rounded-full text-[10px] font-semibold border ${
                                        editVoicePrompt === chip.prompt
                                          ? "bg-[var(--color-accent-500)] text-[#121316] border-[var(--color-accent-500)]"
                                          : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
                                      }`}
                                    >
                                      {chip.label}
                                    </button>
                                  ))}
                                </div>
                                <input
                                  value={editVoicePrompt}
                                  onChange={(e) => setEditVoicePrompt(e.target.value)}
                                  placeholder="목소리 분위기·톤 지시 (예: 차분하고 따뜻한 30대 여성 해설자)"
                                  className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs outline-none"
                                />
                              </div>
                            )}

                            {editIsPureClone && (
                              <div className="text-[11px] text-[var(--color-text-muted)]">
                                선택한 AI 모델은 위에서 고른 화자(캐릭터)의 3단계 기준 목소리를 복제해 새 버전을 생성합니다.
                              </div>
                            )}
                          </div>

                          <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                            <div className="flex gap-2">
                              <button
                                disabled={editBusy || installedTtsModels.length === 0}
                                onClick={() => handleResynth(c)}
                                className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold flex items-center gap-1.5 disabled:opacity-50"
                              >
                                <RefreshCw className={`w-3 h-3 ${editBusy ? "animate-spin" : ""}`} />
                                {editBusy ? "새 버전 생성 중..." : "새 버전 생성 (AI 합성)"}
                              </button>
                              <button
                                disabled={editBusy}
                                onClick={() => setEditingChunkId(null)}
                                className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-surface)] text-xs disabled:opacity-50"
                              >
                                취소
                              </button>
                            </div>
                            <span className="text-[10px] text-[var(--color-text-muted)]">
                              최초본·이전 수정본은 모두 보존되며 새 버전으로 추가됩니다.
                            </span>
                          </div>
                        </div>
                      ) : (
                        <>
                          <div className="flex flex-wrap items-center gap-2 pt-1">
                            {c.wav_path && (
                              <button
                                onClick={async () => {
                                  const url = await resolvePlayableAudioUrl(c.wav_path);
                                  setNowPlaying({
                                    url,
                                    label: `${c.speaker_name} · #${c.seq_idx} (현재 적용)`,
                                    chunkId: c.chunk_id,
                                  });
                                }}
                                className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] text-xs font-semibold flex items-center gap-1"
                              >
                                <Play className="w-3 h-3 text-[var(--color-accent-500)]" /> 듣기
                              </button>
                            )}
                            {takeCount >= 2 && (
                              <button
                                onClick={() => toggleChunkTakes(c.chunk_id)}
                                className={`px-2.5 py-1 rounded-lg text-xs font-semibold flex items-center gap-1 border transition ${
                                  takesOpen
                                    ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)] text-[var(--color-accent-500)]"
                                    : "bg-[var(--color-bg-surface)] border-[var(--color-border-subtle)] text-[var(--color-text-primary)] hover:border-[var(--color-border-strong)]"
                                }`}
                              >
                                <History className="w-3 h-3" /> 수정 전 ({takeCount}개 버전)
                              </button>
                            )}
                            <button
                              onClick={() => openChunkEditor(c)}
                              className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] hover:bg-[var(--color-border-subtle)] text-xs font-medium"
                            >
                              ✏ 편집 (발음·속도·목소리)
                            </button>
                            {c.status !== "Passed" && (
                              <button
                                onClick={async () => {
                                  await ipc("approve_chunk", { projectId, chunkId: c.chunk_id });
                                  await reloadChunks();
                                }}
                                className="px-2.5 py-1 rounded-lg bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)] text-xs font-semibold flex items-center gap-1"
                              >
                                <Check className="w-3 h-3" /> 괜찮음
                              </button>
                            )}
                          </div>

                          {takesOpen && (
                            <div className="mt-2 p-2.5 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] space-y-1.5">
                              <div className="flex items-center justify-between text-[11px]">
                                <span className="font-bold text-[var(--color-text-secondary)] flex items-center gap-1">
                                  <History className="w-3 h-3 text-[var(--color-accent-500)]" />
                                  저장된 음성 버전 목록 · 각 버전을 들어보고 마음에 드는 버전을 선택하세요
                                </span>
                                <button
                                  type="button"
                                  onClick={() => setOpenTakesChunkId(null)}
                                  className="text-[10px] text-[var(--color-text-muted)] hover:text-[var(--color-text-primary)]"
                                >
                                  닫기
                                </button>
                              </div>

                              {loadingTakesChunkId === c.chunk_id && chunkTakes.length === 0 ? (
                                <div className="text-[11px] text-[var(--color-text-muted)] py-1">
                                  버전 목록을 불러오는 중...
                                </div>
                              ) : chunkTakes.length === 0 ? (
                                <div className="text-[11px] text-[var(--color-text-muted)] py-1">
                                  저장된 버전이 없습니다.
                                </div>
                              ) : (
                                <div className="space-y-1.5">
                                  {chunkTakes.map((take) => (
                                    <div
                                      key={take.take_id}
                                      className={`p-2 rounded-lg border flex flex-wrap items-center justify-between gap-2 text-xs ${
                                        take.is_active
                                          ? "bg-[var(--color-status-pass)]/10 border-[var(--color-status-pass)]/40"
                                          : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)]"
                                      }`}
                                    >
                                      <div className="min-w-0 flex-1 space-y-0.5">
                                        <div className="flex flex-wrap items-center gap-1.5">
                                          <span className="font-mono text-[10px] px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)] text-[var(--color-text-muted)]">
                                            #{take.take_index}
                                          </span>
                                          <span className="font-bold">{take.label}</span>
                                          {take.is_active && (
                                            <span className="px-1.5 py-0.5 rounded-full text-[10px] font-bold bg-[var(--color-status-pass)]/20 text-[var(--color-status-pass)]">
                                              ✓ 적용 중
                                            </span>
                                          )}
                                          {take.model_name && (
                                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)] text-[var(--color-text-secondary)]">
                                              {take.model_name}
                                            </span>
                                          )}
                                          {take.preset_slot && (
                                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)] text-[var(--color-text-secondary)]">
                                              성우: {take.preset_slot}
                                            </span>
                                          )}
                                          <span className="font-mono text-[10px] text-[var(--color-text-muted)]">
                                            {take.speed_rate.toFixed(2)}x · {(take.duration_ms / 1000).toFixed(1)}초
                                          </span>
                                        </div>
                                        {take.tts_input_text && take.tts_input_text !== c.display_text && (
                                          <div className="text-[11px] text-[var(--color-text-muted)] truncate">
                                            읽기: {take.tts_input_text}
                                          </div>
                                        )}
                                      </div>

                                      <div className="shrink-0 flex items-center gap-1.5">
                                        <button
                                          type="button"
                                          onClick={async () => {
                                            const url = await resolvePlayableAudioUrl(take.wav_path);
                                            setNowPlaying({
                                              url,
                                              label: `${c.speaker_name} · #${c.seq_idx} (#${take.take_index} ${take.label})`,
                                              chunkId: c.chunk_id,
                                            });
                                          }}
                                          className="px-2 py-1 rounded-md bg-[var(--color-bg-surface)] hover:bg-[var(--color-border-subtle)] text-[11px] font-semibold flex items-center gap-1"
                                        >
                                          <Play className="w-3 h-3 text-[var(--color-accent-500)]" /> 듣기
                                        </button>
                                        {!take.is_active && (
                                          <button
                                            type="button"
                                            onClick={() => handleSelectChunkTake(c, take)}
                                            className="px-2.5 py-1 rounded-md bg-[var(--color-accent-500)] hover:bg-[var(--color-accent-600)] text-[#121316] text-[11px] font-bold flex items-center gap-1"
                                          >
                                            <Check className="w-3 h-3" /> 이 버전 선택
                                          </button>
                                        )}
                                      </div>
                                    </div>
                                  ))}
                                </div>
                              )}
                            </div>
                          )}
                        </>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>

            {/* 우측 4종 목적별 저장 패널 (42%) */}
            <div className="col-span-5 min-h-0 overflow-y-auto bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-5 flex flex-col justify-between gap-4">
              <div className="space-y-4">
                <h3 className="font-bold text-base">
                  {isSubtitleNarration
                    ? "자막 싱크 나레이션 오디오 내보내기"
                    : "오디오북 완성 및 내보내기"}
                </h3>
                {isSubtitleNarration && (
                  <div className="p-3 rounded-xl bg-[var(--color-status-info)]/10 border border-[var(--color-status-info)]/30 text-xs text-[var(--color-status-info)]">
                    🎬 <b>타임코드 싱크 자동 적용됨</b>: 모든 출력 형식(WAV/MP3/M4B)이 원본 자막 타임라인에 정확히 맞춰 배치되며, 슬롯 초과 문장은 피치 보존 자동 배속으로 다음 자막과 겹치지 않습니다. 영상 편집기(Premiere·DaVinci·CapCut)에는 <b>WAV + SRT</b> 또는 <b>MP3</b>를 추천합니다.
                  </div>
                )}
                <div className="space-y-2">
                  {(
                    [
                      ["M4bAudiobook", "📱 스마트폰 오디오북 (M4B + SRT)", "챕터 이동 · 0-WAV-Read 증분 조립"],
                      ["Mp3Universal", "🚗 범용 MP3 (자동차/USB/영상)", "어디서나 호환되는 128k MP3"],
                      [
                        "WavPlusSrt",
                        isSubtitleNarration
                          ? "🎬 영상 편집용 무손실 (WAV + SRT) ★ 싱크 추천"
                          : "🎬 영상 편집용 무손실 (WAV + SRT)",
                        "24kHz 마스터링 WAV + 원본 타임코드 자막",
                      ],
                      ["OfflineHtmlPackage", "🌐 오프라인 웹 감상 패키지 (HTML ZIP)", "브라우저만으로 카라오케 재생"],
                    ] as const
                  ).map(([id, title, desc]) => (
                    <button
                      key={id}
                      onClick={() => setExportMode(id)}
                      className={`w-full p-3 rounded-xl border text-left transition ${
                        exportMode === id
                          ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)]"
                          : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)]"
                      }`}
                    >
                      <div className="font-bold text-sm">{title}</div>
                      <div className="text-xs text-[var(--color-text-secondary)]">{desc}</div>
                    </button>
                  ))}
                </div>

                {/* 오디오북 이음새 마스터링 (Seamless-Join · 무음 트리밍 & 호흡 간격 — 기본 ON) */}
                {!isSubtitleNarration && (
                  <div className="rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] overflow-hidden">
                    <button
                      type="button"
                      onClick={() => setShowSeamlessPanel((v) => !v)}
                      className="w-full px-3 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--color-bg-surface)]/40"
                    >
                      <div className="flex items-center gap-1.5 text-xs font-bold">
                        {showSeamlessPanel ? (
                          <ChevronDown className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                        ) : (
                          <ChevronRight className="w-3.5 h-3.5 text-[var(--color-text-muted)]" />
                        )}
                        <SlidersHorizontal className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                        <span>오디오북 이음새 마스터링</span>
                      </div>
                      <span className="text-[10px] font-mono text-[var(--color-status-pass)]">
                        {seamlessOpts.trim_silence ? "무음정리 ON" : "무음정리 OFF"} ·{" "}
                        {seamlessOpts.sentence_gap_ms}/{seamlessOpts.paragraph_gap_ms}ms ·{" "}
                        {seamlessOpts.target_lufs}LUFS
                      </span>
                    </button>

                    {showSeamlessPanel && (
                      <div className="px-3 pb-3 pt-2 border-t border-[var(--color-border-subtle)] space-y-2.5 text-xs">
                        <label className="flex items-center justify-between gap-2">
                          <span className="font-semibold">문장 앞뒤 무음 자동 트리밍</span>
                          <input
                            type="checkbox"
                            checked={seamlessOpts.trim_silence}
                            onChange={(e) =>
                              handleUpdateSeamlessOpts({ trim_silence: e.target.checked })
                            }
                          />
                        </label>

                        <div className="grid grid-cols-2 gap-2">
                          <label className="space-y-1">
                            <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                              <span>문장 간 호흡</span>
                              <span className="font-mono">{seamlessOpts.sentence_gap_ms}ms</span>
                            </div>
                            <input
                              type="range"
                              min={0}
                              max={1200}
                              step={20}
                              value={seamlessOpts.sentence_gap_ms}
                              onChange={(e) =>
                                handleUpdateSeamlessOpts({
                                  sentence_gap_ms: Number(e.target.value),
                                })
                              }
                              className="w-full accent-[var(--color-accent-500)]"
                            />
                          </label>

                          <label className="space-y-1">
                            <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                              <span>문단·화자 전환</span>
                              <span className="font-mono">{seamlessOpts.paragraph_gap_ms}ms</span>
                            </div>
                            <input
                              type="range"
                              min={100}
                              max={2000}
                              step={50}
                              value={seamlessOpts.paragraph_gap_ms}
                              onChange={(e) =>
                                handleUpdateSeamlessOpts({
                                  paragraph_gap_ms: Number(e.target.value),
                                })
                              }
                              className="w-full accent-[var(--color-accent-500)]"
                            />
                          </label>

                          <label className="space-y-1">
                            <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                              <span>경계 페이드</span>
                              <span className="font-mono">{seamlessOpts.crossfade_ms}ms</span>
                            </div>
                            <input
                              type="range"
                              min={0}
                              max={60}
                              step={2}
                              value={seamlessOpts.crossfade_ms}
                              onChange={(e) =>
                                handleUpdateSeamlessOpts({ crossfade_ms: Number(e.target.value) })
                              }
                              className="w-full accent-[var(--color-accent-500)]"
                            />
                          </label>

                          <label className="space-y-1">
                            <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                              <span>목표 음량 (LUFS)</span>
                              <span className="font-mono">{seamlessOpts.target_lufs}</span>
                            </div>
                            <input
                              type="range"
                              min={-23}
                              max={-14}
                              step={1}
                              value={seamlessOpts.target_lufs}
                              onChange={(e) =>
                                handleUpdateSeamlessOpts({ target_lufs: Number(e.target.value) })
                              }
                              className="w-full accent-[var(--color-accent-500)]"
                            />
                          </label>
                        </div>

                        {seamlessOpts.trim_silence && (
                          <div className="grid grid-cols-2 gap-2">
                            <label className="space-y-1">
                              <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                                <span>무음 감지 임계</span>
                                <span className="font-mono">{seamlessOpts.trim_threshold_db}dB</span>
                              </div>
                              <input
                                type="range"
                                min={-55}
                                max={-28}
                                step={1}
                                value={seamlessOpts.trim_threshold_db}
                                onChange={(e) =>
                                  handleUpdateSeamlessOpts({
                                    trim_threshold_db: Number(e.target.value),
                                  })
                                }
                                className="w-full accent-[var(--color-accent-500)]"
                              />
                            </label>
                            <label className="space-y-1">
                              <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                                <span>앞뒤 여유 보존</span>
                                <span className="font-mono">{seamlessOpts.trim_keep_pad_ms}ms</span>
                              </div>
                              <input
                                type="range"
                                min={10}
                                max={100}
                                step={5}
                                value={seamlessOpts.trim_keep_pad_ms}
                                onChange={(e) =>
                                  handleUpdateSeamlessOpts({
                                    trim_keep_pad_ms: Number(e.target.value),
                                  })
                                }
                                className="w-full accent-[var(--color-accent-500)]"
                              />
                            </label>
                          </div>
                        )}

                        <div className="flex justify-end">
                          <button
                            type="button"
                            onClick={handleResetSeamlessOpts}
                            className="px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-[11px] flex items-center gap-1"
                          >
                            <RotateCcw className="w-3 h-3" /> 오디오북 기본값 복원
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                )}

                <label className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]">
                  <input
                    type="checkbox"
                    checked={cleanupOrphans}
                    onChange={(e) => setCleanupOrphans(e.target.checked)}
                  />
                  저장 완료 후 사용하지 않는 임시 WAV 자동 정리 (최초본 · 버전 이력 · 스냅샷 자동 보호)
                </label>

                <div className="space-y-2">
                  <button
                    onClick={handleExport}
                    className="w-full py-3 rounded-xl bg-[var(--color-accent-500)] hover:bg-[var(--color-accent-600)] text-[#121316] font-extrabold text-sm flex items-center justify-center gap-2"
                  >
                    <Download className="w-4 h-4" /> 오디오북 저장하기
                  </button>
                  {lastExportPath && (
                    <button
                      onClick={() => ipc("reveal_in_windows_explorer", { filePath: lastExportPath })}
                      className="w-full py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center justify-center gap-1.5"
                    >
                      <FolderSearch className="w-4 h-4 text-[var(--color-accent-500)]" />
                      오디오북 파일 탐색기에서 보기
                    </button>
                  )}
                </div>

                {/* 기타 기능: 완성된 나레이션을 영상(MP4/MKV/MOV/WEBM)에 무손실 비디오 복사로 합치기 */}
                <div className="pt-3 border-t border-[var(--color-border-subtle)]">
                  <div className="rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] overflow-hidden">
                    <button
                      type="button"
                      onClick={() => setShowVideoMuxPanel((v) => !v)}
                      className="w-full px-3 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--color-bg-surface)]/40"
                    >
                      <div className="flex items-center gap-1.5 text-xs font-bold">
                        {showVideoMuxPanel ? (
                          <ChevronDown className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                        ) : (
                          <ChevronRight className="w-3.5 h-3.5 text-[var(--color-text-muted)]" />
                        )}
                        <Film className="w-3.5 h-3.5 text-[var(--color-status-info)]" />
                        <span>기타 기능 · 완성된 나레이션을 영상에 합치기</span>
                      </div>
                      <span className="text-[10px] text-[var(--color-text-muted)]">MP4 · MKV</span>
                    </button>

                    {showVideoMuxPanel && (
                      <div className="px-3 pb-3 pt-2 border-t border-[var(--color-border-subtle)] space-y-2.5 text-xs">
                        <p className="text-[11px] text-[var(--color-text-secondary)]">
                          영상 화질 저하 없이(<code>-c:v copy</code> 무손실 고속 복사) 완성된 나레이션과 SRT 자막을 바로 입힙니다.
                        </p>

                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={handlePickMuxVideo}
                            className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1 shrink-0"
                          >
                            <FolderOpen className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                            원본 영상 선택
                          </button>
                          <div className="text-[11px] font-mono text-[var(--color-text-secondary)] truncate flex-1">
                            {muxVideoPath ? muxVideoPath.split(/[\\/]/).pop() : "선택된 영상 없음"}
                          </div>
                        </div>

                        <div className="grid grid-cols-2 gap-1.5">
                          <button
                            type="button"
                            onClick={() => setMuxKeepOrigAudio(false)}
                            className={`px-2 py-1.5 rounded-lg border text-[11px] font-bold ${
                              !muxKeepOrigAudio
                                ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)] text-[var(--color-text-primary)]"
                                : "bg-[var(--color-bg-surface)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
                            }`}
                          >
                            원본 소리 끄고 교체
                          </button>
                          <button
                            type="button"
                            onClick={() => setMuxKeepOrigAudio(true)}
                            className={`px-2 py-1.5 rounded-lg border text-[11px] font-bold ${
                              muxKeepOrigAudio
                                ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)] text-[var(--color-text-primary)]"
                                : "bg-[var(--color-bg-surface)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
                            }`}
                          >
                            원본 배경음과 믹싱
                          </button>
                        </div>

                        {muxKeepOrigAudio && (
                          <label className="block space-y-1">
                            <div className="flex justify-between text-[11px] text-[var(--color-text-secondary)]">
                              <span>원본 영상 음량 (덕킹)</span>
                              <span className="font-mono">{Math.round(muxOrigVolume * 100)}%</span>
                            </div>
                            <input
                              type="range"
                              min={0.05}
                              max={0.8}
                              step={0.05}
                              value={muxOrigVolume}
                              onChange={(e) => setMuxOrigVolume(Number(e.target.value))}
                              className="w-full accent-[var(--color-accent-500)]"
                            />
                          </label>
                        )}

                        <div className="flex flex-wrap gap-3 text-[11px] text-[var(--color-text-secondary)]">
                          <label className="flex items-center gap-1.5">
                            <input
                              type="checkbox"
                              checked={muxEmbedSrt}
                              onChange={(e) => setMuxEmbedSrt(e.target.checked)}
                            />
                            SRT 자막 트랙 포함
                          </label>
                          <label className="flex items-center gap-1.5">
                            <input
                              type="checkbox"
                              checked={muxTrimShortest}
                              onChange={(e) => setMuxTrimShortest(e.target.checked)}
                            />
                            짧은 쪽 길이에 맞추기
                          </label>
                        </div>

                        <button
                          type="button"
                          disabled={muxBusy || !muxVideoPath}
                          onClick={handleMuxNarrationToVideo}
                          className="w-full py-2 rounded-lg bg-[var(--color-status-info)] text-[#121316] font-extrabold text-xs flex items-center justify-center gap-1.5 disabled:opacity-40"
                        >
                          <Film className="w-3.5 h-3.5" />
                          {muxBusy ? "영상에 나레이션 합치는 중..." : "영상에 나레이션 합치기"}
                        </button>

                        {muxResult && (
                          <div className="p-2 rounded-lg bg-[var(--color-status-pass)]/10 border border-[var(--color-status-pass)]/30 space-y-1.5">
                            <div className="text-[11px] font-semibold text-[var(--color-status-pass)] truncate">
                              ✓ 완료: {muxResult.output_path.split(/[\\/]/).pop()} (
                              {(muxResult.size_bytes / 1e6).toFixed(1)} MB)
                            </div>
                            <button
                              type="button"
                              onClick={() =>
                                ipc("reveal_in_windows_explorer", {
                                  filePath: muxResult.output_path,
                                })
                              }
                              className="w-full py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-[11px] font-semibold flex items-center justify-center gap-1"
                            >
                              <FolderSearch className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                              완성된 영상 폴더 열기
                            </button>
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
