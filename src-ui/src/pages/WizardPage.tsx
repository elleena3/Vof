import { useEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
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
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, toAssetUrl } from "../lib/tauri";
import type {
  AnchorGenResult,
  EmotionTag,
  ExportMode,
  LlmAnalysisSummary,
  PdfReconvertSummary,
  ProjectDetailsDto,
  ProjectMarkdownDto,
  StudioChunkDto,
} from "../types/ipc";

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
  const [llmBusy, setLlmBusy] = useState(false);
  const [mergeSource, setMergeSource] = useState("");
  const [mergeTarget, setMergeTarget] = useState("");
  const [promptDrafts, setPromptDrafts] = useState<Record<string, string>>({});
  const [anchorBusyId, setAnchorBusyId] = useState<string | null>(null);
  const [sourceMd, setSourceMd] = useState<ProjectMarkdownDto | null>(null);
  const [showMdPreview, setShowMdPreview] = useState(false);
  const [targetLang, setTargetLang] = useState<string>("original");
  const [verbatimUncensored, setVerbatimUncensored] = useState<boolean>(false);
  const [pdfEngineId, setPdfEngineId] = useState<string>("surya_ocr_25_q8");
  const [pdfDpi, setPdfDpi] = useState<number>(150);
  const [pdfIncludeImg, setPdfIncludeImg] = useState<boolean>(true);
  const [pdfReconverting, setPdfReconverting] = useState<boolean>(false);

  const listParentRef = useRef<HTMLDivElement | null>(null);
  const rowVirtualizer = useVirtualizer({
    count: chunks.length,
    getScrollElement: () => listParentRef.current,
    estimateSize: () => 136,
    overscan: 6,
  });

  const activePid = activeProject?.summary.project_id ?? null;

  useEffect(() => {
    if (!activePid) return;
    ipc<ProjectMarkdownDto>("get_project_source_markdown", { projectId: activePid })
      .then((dto) => {
        setSourceMd(dto);
        setTargetLang(dto.target_lang || "original");
        setVerbatimUncensored(dto.verbatim_uncensored);
      })
      .catch(() => {});
  }, [activePid]);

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

  const handleGenerateAnchor = async (canonicalId: string, defaultPrompt: string) => {
    setAnchorBusyId(canonicalId);
    try {
      const voicePrompt = promptDrafts[canonicalId] ?? defaultPrompt;
      const res = await ipc<AnchorGenResult>("generate_character_voice_anchor", {
        projectId,
        canonicalId,
        voicePrompt,
        sampleText: null,
      });
      await reloadDetails();
      setNowPlaying({
        url: toAssetUrl(res.anchor_wav_path) ?? "",
        label: `기준 목소리 미리듣기 (${res.engine_used})`,
      });
      showToast(
        "pass",
        `기준 목소리 고정 완료 (${res.engine_used}${res.has_wespeaker_embedding ? " · WeSpeaker 256D 지문 저장" : ""})`
      );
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
      showToast("pass", `'${v.display_name}' 목소리를 글로벌 성우 보관함에 저장했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleStartBuild = async (chapterLimit: number | null) => {
    setWizardStep(4);
    setBuildProgress({ completed: 0, total: chunks.length || 1, currentId: "", etaSec: 0 });
    try {
      const msg = await ipc<string>("start_build_pipeline", { projectId, chapterLimit });
      await reloadDetails();
      await reloadChunks();
      showToast("pass", msg);
      setWizardStep(5);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setBuildProgress(null);
      setActiveStageNotice(null);
    }
  };

  const handleResynth = async (c: StudioChunkDto) => {
    try {
      await ipc("update_chunk_pause_or_speed", {
        projectId,
        chunkId: c.chunk_id,
        pauseMs: editPauseMs,
        speed: editSpeed,
      });
      await ipc("resynth_single_chunk", {
        input: {
          project_id: projectId,
          chunk_id: c.chunk_id,
          display_text: editDisplayToo ? editTtsText : c.display_text,
          tts_input_text: editTtsText,
          update_display_text: editDisplayToo,
          speaker_id: c.speaker_id,
          emotion: c.emotion as EmotionTag,
          speed_rate: editSpeed,
        },
      });
      setEditingChunkId(null);
      await reloadChunks();
      showToast("pass", "해당 문장을 새로 녹음했습니다. 수정 전(A)/수정 후(B)를 비교해 보세요!");
    } catch (e) {
      showToast("error", String(e));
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
    <div className="flex flex-col h-full">
      {/* 56px 5단계 위자드 스텝 바 */}
      <div className="h-14 min-h-14 px-5 flex items-center justify-between bg-[var(--color-bg-surface)] border-b border-[var(--color-border-subtle)]">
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
      <div className="flex-1 overflow-hidden p-5">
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
          <div className="grid grid-cols-12 gap-4 h-full">
            <div className="col-span-4 bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-4 flex flex-col gap-3 overflow-y-auto">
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

            <div className="col-span-8 bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-4 flex flex-col">
              <div className="flex items-center justify-between pb-3">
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
              <div ref={listParentRef} className="flex-1 overflow-y-auto">
                <div
                  style={{ height: `${rowVirtualizer.getTotalSize()}px`, position: "relative" }}
                >
                  {rowVirtualizer.getVirtualItems().map((vRow) => {
                    const c = chunks[vRow.index];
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
                          <p className="text-sm leading-relaxed">{c.display_text}</p>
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
          <div className="max-w-4xl mx-auto space-y-5 overflow-y-auto h-full pb-6">
            <div>
              <h2 className="text-lg font-bold">
                {isSubtitleNarration
                  ? "3단계: 자막 나레이션 해설자 목소리 고정"
                  : "3단계: 캐릭터 목소리 고정 (앵커 생성 · 성우함 저장)"}
              </h2>
              <p className="text-xs text-[var(--color-text-secondary)] mt-1">
                {isSubtitleNarration
                  ? "영상 전체를 일관된 톤으로 읽을 해설자 목소리를 설정하고 [기준 목소리 생성·고정]을 눌러 주세요."
                  : "목소리 분위기를 적고 [기준 목소리 생성]을 누르면 설치된 목소리 AI(Qwen3-TTS VoiceDesign/0.6B 또는 Supertonic 3)로 기준 음성을 만들어 고정합니다."}
              </p>
            </div>
            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              {activeProject.characters.map((ch) => {
                const draft = promptDrafts[ch.canonical_id] ?? ch.voice_prompt;
                const isBusy = anchorBusyId === ch.canonical_id;
                return (
                  <div
                    key={ch.canonical_id}
                    className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-2.5"
                  >
                    <div className="flex items-center justify-between">
                      <span className="font-bold flex items-center gap-2">
                        <span
                          className="w-3 h-3 rounded-full"
                          style={{ backgroundColor: ch.color_hex }}
                        />
                        {ch.display_name}
                      </span>
                      <span className="text-xs px-2 py-0.5 rounded-full bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
                        {ch.is_locked ? "🔒 고정됨" : "대기"}
                      </span>
                    </div>
                    <input
                      value={draft}
                      onChange={(e) =>
                        setPromptDrafts((prev) => ({ ...prev, [ch.canonical_id]: e.target.value }))
                      }
                      placeholder="예: 차분하고 따뜻한 30대 여성 해설자, 느린 호흡"
                      className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs outline-none"
                    />
                    <div className="flex flex-wrap gap-2 pt-1">
                      <button
                        disabled={isBusy}
                        onClick={() => handleGenerateAnchor(ch.canonical_id, ch.voice_prompt)}
                        className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold flex items-center gap-1"
                      >
                        <Mic className="w-3.5 h-3.5" />
                        {isBusy ? "생성 중..." : "기준 목소리 생성·고정"}
                      </button>
                      {ch.anchor_wav_path && (
                        <button
                          onClick={() =>
                            setNowPlaying({
                              url: toAssetUrl(ch.anchor_wav_path) ?? "",
                              label: `${ch.display_name} 기준 목소리`,
                            })
                          }
                          className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1"
                        >
                          <Play className="w-3 h-3 text-[var(--color-accent-500)]" /> 듣기
                        </button>
                      )}
                      <button
                        onClick={() => handleSaveGlobalVoice(ch.canonical_id)}
                        className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs flex items-center gap-1"
                        title="글로벌 성우 보관함에 저장"
                      >
                        <BookmarkPlus className="w-3.5 h-3.5" /> 성우함 저장
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
            <div className="flex flex-wrap gap-3">
              <button
                onClick={() => handleStartBuild(1)}
                className="px-4 py-2.5 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-sm font-bold"
              >
                1챕터만 먼저 제작해보기
              </button>
              <button
                onClick={() => handleStartBuild(null)}
                className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] text-sm font-extrabold"
              >
                전체 오디오북 제작 시작 →
              </button>
            </div>
          </div>
        )}

        {wizardStep === 4 && (
          <div className="max-w-3xl mx-auto space-y-5">
            <h2 className="text-lg font-bold">4단계: 자동 제작 & AI 자체 검수</h2>
            <div className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-4">
              {activeStageNotice && (
                <div className="px-3 py-2 rounded-xl bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] text-xs font-bold">
                  ⚡ {activeStageNotice}
                </div>
              )}
              <div className="flex items-center justify-between text-sm">
                <span className="font-semibold">
                  {buildProgress
                    ? `진행 중: ${buildProgress.completed} / ${buildProgress.total} 문장 (남은 시간 약 ${buildProgress.etaSec}초)`
                    : "제작을 시작할 준비가 되었습니다."}
                </span>
                <span className="text-xs text-[var(--color-text-secondary)]">
                  ☀ 절전 방지 · {onAcPower ? "AC 전원" : `배터리 ${batteryPct ?? "?"}% (20% 이하 자동저장)`}
                </span>
              </div>
              <div className="w-full h-3 rounded-full bg-[var(--color-bg-elevated)] overflow-hidden">
                <div
                  className="h-full bg-[var(--color-accent-500)] transition-all"
                  style={{
                    width: buildProgress
                      ? `${Math.round((buildProgress.completed / Math.max(1, buildProgress.total)) * 100)}%`
                      : "0%",
                  }}
                />
              </div>
              <div className="flex gap-3">
                {!buildProgress ? (
                  <button
                    onClick={() => handleStartBuild(null)}
                    className="px-5 py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
                  >
                    ▶ 지금 제작 시작
                  </button>
                ) : (
                  <button
                    onClick={() => ipc("pause_build_pipeline")}
                    className="px-4 py-2 rounded-xl bg-[var(--color-status-warn)] text-[#121316] font-bold text-sm flex items-center gap-1"
                  >
                    <Pause className="w-4 h-4" /> 안전 일시정지
                  </button>
                )}
              </div>
            </div>
          </div>
        )}

        {wizardStep === 5 && (
          <div className="grid grid-cols-12 gap-4 h-full">
            {/* 좌측 스튜디오 편집기 (58%) */}
            <div className="col-span-7 bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-4 flex flex-col">
              <div className="flex items-center justify-between pb-3">
                <h3 className="font-bold text-sm">스튜디오 문장 검수 · A/B 재합성</h3>
                <button
                  onClick={() => {
                    const next = !onlyFlagged;
                    setOnlyFlagged(next);
                    reloadChunks(activeChapterIdx, next);
                  }}
                  className="px-2.5 py-1 rounded-full text-xs bg-[var(--color-bg-elevated)]"
                >
                  {onlyFlagged ? "전체 보기" : "▲ 확인 필요만"}
                </button>
              </div>
              <div ref={listParentRef} className="flex-1 overflow-y-auto space-y-2.5 pr-1">
                {chunks.map((c) => {
                  const isEditing = editingChunkId === c.chunk_id;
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
                        <div className="space-y-2 pt-2 border-t border-[var(--color-border-subtle)]">
                          <textarea
                            rows={2}
                            value={editTtsText}
                            onChange={(e) => setEditTtsText(e.target.value)}
                            className="w-full p-2 rounded-lg bg-[var(--color-bg-surface)] text-xs border border-[var(--color-border-strong)]"
                          />
                          <div className="flex flex-wrap items-center gap-4 text-xs">
                            <label className="flex items-center gap-1.5">
                              문장 뒤 쉬기(ms):
                              <input
                                type="number"
                                min={0}
                                max={3000}
                                step={100}
                                value={editPauseMs}
                                onChange={(e) => setEditPauseMs(Number(e.target.value))}
                                className="w-20 px-2 py-0.5 rounded bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] font-mono"
                              />
                            </label>
                            <label className="flex items-center gap-1.5">
                              말하기 속도:
                              <input
                                type="number"
                                min={0.75}
                                max={1.4}
                                step={0.05}
                                value={editSpeed}
                                onChange={(e) => setEditSpeed(Number(e.target.value))}
                                className="w-16 px-2 py-0.5 rounded bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] font-mono"
                              />
                            </label>
                          </div>
                          <label className="flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                            <input
                              type="checkbox"
                              checked={editDisplayToo}
                              onChange={(e) => setEditDisplayToo(e.target.checked)}
                            />
                            원문 자막도 같이 수정하기
                          </label>
                          <div className="flex gap-2">
                            <button
                              onClick={() => handleResynth(c)}
                              className="px-3 py-1 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold flex items-center gap-1"
                            >
                              <RefreshCw className="w-3 h-3" /> 이 문장만 다시 만들기
                            </button>
                            <button
                              onClick={() => setEditingChunkId(null)}
                              className="px-3 py-1 rounded-lg bg-[var(--color-bg-surface)] text-xs"
                            >
                              취소
                            </button>
                          </div>
                        </div>
                      ) : (
                        <div className="flex flex-wrap items-center gap-2 pt-1">
                          {c.wav_path && (
                            <button
                              onClick={() =>
                                setNowPlaying({
                                  url: toAssetUrl(c.wav_path) ?? "",
                                  label: `${c.speaker_name} · #${c.seq_idx} (현재)`,
                                  chunkId: c.chunk_id,
                                })
                              }
                              className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] text-xs font-semibold flex items-center gap-1"
                            >
                              <Play className="w-3 h-3 text-[var(--color-accent-500)]" /> 듣기
                            </button>
                          )}
                          {c.prev_wav_path && (
                            <>
                              <button
                                onClick={() =>
                                  setNowPlaying({
                                    url: toAssetUrl(c.prev_wav_path) ?? "",
                                    label: `${c.speaker_name} · #${c.seq_idx} (수정 전 A)`,
                                    chunkId: c.chunk_id,
                                  })
                                }
                                className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] text-xs"
                              >
                                ▶ 수정 전(A)
                              </button>
                              <button
                                onClick={async () => {
                                  await ipc("revert_chunk_to_prev_wav", {
                                    projectId,
                                    chunkId: c.chunk_id,
                                  });
                                  await reloadChunks();
                                  showToast("info", "수정 전 음성으로 되돌렸습니다.");
                                }}
                                className="px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] text-xs flex items-center gap-1"
                              >
                                <RotateCcw className="w-3 h-3" /> 되돌리기
                              </button>
                            </>
                          )}
                          <button
                            onClick={() => {
                              setEditingChunkId(c.chunk_id);
                              setEditTtsText(c.tts_input_text);
                              setEditPauseMs(c.pause_after_ms);
                              setEditSpeed(c.speed_rate);
                              setEditDisplayToo(false);
                            }}
                            className="px-2.5 py-1 rounded-lg bg-[var(--color-bg-surface)] text-xs"
                          >
                            ✏ 발음·속도 수정/재합성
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
                      )}
                    </div>
                  );
                })}
              </div>
            </div>

            {/* 우측 4종 목적별 저장 패널 (42%) */}
            <div className="col-span-5 bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] rounded-2xl p-5 flex flex-col justify-between gap-4">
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

                <label className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]">
                  <input
                    type="checkbox"
                    checked={cleanupOrphans}
                    onChange={(e) => setCleanupOrphans(e.target.checked)}
                  />
                  저장 완료 후 사용하지 않는 임시 WAV 자동 정리 (스냅샷 보호)
                </label>
              </div>

              <div className="space-y-3">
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
                    파일 탐색기에서 바로 보기
                  </button>
                )}
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
