import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  FlaskConical,
  Stethoscope,
  Settings,
  RefreshCw,
  Copy,
  Sun,
  Moon,
  Users,
  Download,
  Play,
  FileDown,
  FileText,
  FolderOpen,
  Sparkles,
  Server,
  Cloud,
  CheckCircle2,
  AlertTriangle,
  BookOpen,
} from "lucide-react";
import { useAppStore, FontScaleMode } from "../stores/appStore";
import { ipc, isTauriEnv, resolvePlayableAudioUrl } from "../lib/tauri";
import type {
  AppUpdateInfo,
  BenchReport,
  ComputeDevicePolicy,
  CpuNoiseMode,
  DoctorReport,
  GlobalVoiceDto,
  PdfCompareEntry,
  PdfInspectInfo,
  ProjectDetailsDto,
  ProjectSummary,
  StudioChunkDto,
} from "../types/ipc";

const LOCAL_PDF_ENGINES: Array<{
  id: string;
  label: string;
  family: string;
  badge: string;
}> = [
  {
    id: "unpdf_fast_builtin",
    label: "내장 고속 unpdf (텍스트 PDF 전용 · 0GB)",
    family: "자체 Pure-Rust",
    badge: "항상 준비됨 · 1초",
  },
  {
    id: "surya_ocr_25_q8",
    label: "Surya OCR 2.5 (Marker 계열 · 0.84GB)",
    family: "Marker / Datalab",
    badge: "CPU·GPU 겸용 · 한국어/스캔 추천",
  },
  {
    id: "mineru25_pro_12b",
    label: "MinerU 2.5 Pro 1.2B (2단계 수식·표 · 1.73GB)",
    family: "MinerU / OpenDataLab",
    badge: "논문·다단·수식 최상",
  },
  {
    id: "chandra_ocr_2_q4",
    label: "Chandra OCR 2 4B (그림 설명+SOTA · 3.43GB)",
    family: "Datalab SOTA",
    badge: "GPU 권장 · 도표/차트 설명",
  },
  {
    id: "granite_docling_258m",
    label: "Granite-Docling 258M (IBM 초경량 · 0.37GB)",
    family: "Docling / IBM",
    badge: "영문 표 초경량 CPU",
  },
];

export function BenchLabPage() {
  const {
    models,
    activeStageNotice,
    setActiveStageNotice,
    pendingPdfComparePath,
    setPendingPdfComparePath,
    setTab,
    setProjects,
    setActiveProject,
    setActiveChapterIdx,
    setChunks,
    setWizardStep,
    showToast,
  } = useAppStore();

  const [stage, setStage] = useState<"tts" | "llm" | "asr" | "pdf">("tts");
  const [report, setReport] = useState<BenchReport | null>(null);
  const [running, setRunning] = useState(false);

  // PDF → MD 비교실 상태
  const [pdfPath, setPdfPath] = useState<string>("");
  const [pdfInfo, setPdfInfo] = useState<PdfInspectInfo | null>(null);
  const [inspectingPdf, setInspectingPdf] = useState(false);
  const [pageRange, setPageRange] = useState<string>("1-2");
  const [pdfDpi, setPdfDpi] = useState<number>(150);
  const [includeImgDesc, setIncludeImgDesc] = useState<boolean>(true);
  const [selectedEngines, setSelectedEngines] = useState<string[]>([
    "unpdf_fast_builtin",
    "surya_ocr_25_q8",
    "mineru25_pro_12b",
  ]);
  const [showExternalPanel, setShowExternalPanel] = useState<boolean>(false);
  const [geminiApiKey, setGeminiApiKey] = useState<string>("");
  const [geminiModel, setGeminiModel] = useState<string>("gemini-2.5-flash");
  const [extBaseUrl, setExtBaseUrl] = useState<string>("http://127.0.0.1:8000/v1");
  const [extModelName, setExtModelName] = useState<string>("MinerU2.5-2509-1.2B");
  const [extApiKey, setExtApiKey] = useState<string>("");
  const [pdfComparing, setPdfComparing] = useState<boolean>(false);
  const [pdfEntries, setPdfEntries] = useState<PdfCompareEntry[]>([]);

  const isLocalModelInstalled = (id: string) => {
    if (id === "unpdf_fast_builtin") return true;
    const found = models.find((m) => m.model_id === id);
    return found?.install_state.kind === "Installed";
  };

  const inspectSelectedPdf = async (path: string) => {
    setPdfPath(path);
    setPdfEntries([]);
    setInspectingPdf(true);
    try {
      const info = await ipc<PdfInspectInfo>("inspect_pdf_document", { pdfPath: path });
      setPdfInfo(info);
      setPageRange(info.page_count >= 2 ? "1-2" : "1");
    } catch (e) {
      setPdfInfo(null);
      showToast("error", String(e));
    } finally {
      setInspectingPdf(false);
    }
  };

  useEffect(() => {
    if (pendingPdfComparePath) {
      const target = pendingPdfComparePath;
      setPendingPdfComparePath(null);
      setStage("pdf");
      inspectSelectedPdf(target);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pendingPdfComparePath]);

  const handlePickPdf = async () => {
    if (!isTauriEnv()) return;
    const file = await open({
      multiple: false,
      filters: [{ name: "PDF 문서", extensions: ["pdf"] }],
    });
    if (!file || Array.isArray(file)) return;
    await inspectSelectedPdf(file);
  };

  const toggleEngine = (id: string) => {
    setSelectedEngines((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  };

  const runPdfCompare = async () => {
    if (!pdfPath) {
      showToast("warn", "먼저 비교 테스트할 PDF 파일을 선택해 주세요.");
      return;
    }
    if (selectedEngines.length === 0) {
      showToast("warn", "비교할 PDF 변환 모델을 1개 이상 체크해 주세요.");
      return;
    }
    setPdfComparing(true);
    setPdfEntries([]);
    try {
      const res = await ipc<PdfCompareEntry[]>("compare_pdf_to_markdown", {
        req: {
          pdf_path: pdfPath,
          page_range: pageRange.trim() || "1-2",
          dpi: pdfDpi,
          include_image_descriptions: includeImgDesc,
          engine_ids: selectedEngines,
          gemini_config: selectedEngines.includes("gemini_flash_api")
            ? {
                base_url: null,
                api_key: geminiApiKey.trim(),
                model_name: geminiModel.trim() || "gemini-2.5-flash",
              }
            : null,
          external_openai_config: selectedEngines.includes("external_openai_vision")
            ? {
                base_url: extBaseUrl.trim(),
                api_key: extApiKey.trim() || null,
                model_name: extModelName.trim() || "default",
              }
            : null,
        },
      });
      setPdfEntries(res);
      const okCount = res.filter((r) => r.status === "ok").length;
      showToast(
        okCount > 0 ? "pass" : "warn",
        `PDF → MD 비교 완료 (${okCount}/${res.length}개 엔진 성공)`
      );
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setPdfComparing(false);
      setActiveStageNotice(null);
    }
  };

  const handleSaveEntryMd = async (entry: PdfCompareEntry) => {
    if (!isTauriEnv() || !entry.markdown.trim()) return;
    try {
      const base = (pdfInfo?.file_name ?? "document").replace(/\.pdf$/i, "");
      const dest = await save({
        defaultPath: `${base}_${entry.engine_id}.md`,
        filters: [{ name: "Markdown 문서", extensions: ["md"] }],
      });
      if (!dest) return;
      await ipc("save_text_to_file", { dest, content: entry.markdown });
      showToast("pass", `Markdown 저장 완료: ${dest}`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleCreateBookFromEntry = async (entry: PdfCompareEntry) => {
    if (!entry.markdown.trim()) return;
    try {
      const base = (pdfInfo?.file_name ?? "PDF 오디오북").replace(/\.pdf$/i, "");
      const summary = await ipc<ProjectSummary>("create_project_from_markdown_result", {
        title: `${base} (${entry.engine_id})`,
        markdown: entry.markdown,
        sourcePdfPath: pdfPath || null,
        options: null,
      });
      const [projs, details, chs] = await Promise.all([
        ipc<ProjectSummary[]>("list_projects"),
        ipc<ProjectDetailsDto>("get_project_details", { projectId: summary.project_id }),
        ipc<StudioChunkDto[]>("get_chapter_chunks_cmd", {
          projectId: summary.project_id,
          chapterIdx: 1,
          onlyFlagged: false,
        }),
      ]);
      setProjects(projs);
      setActiveProject(details);
      setActiveChapterIdx(1);
      setChunks(chs);
      setWizardStep(1);
      setTab("wizard");
      showToast("pass", `'${entry.display_name}' 변환 결과로 오디오북 프로젝트를 생성했습니다!`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const runBench = async () => {
    if (stage === "pdf") {
      await runPdfCompare();
      return;
    }
    setRunning(true);
    try {
      const modelsToBench =
        stage === "tts"
          ? ["supertonic3_onnx", "qwen3_06b_base", "qwen3_17b_anchor"]
          : stage === "llm"
          ? ["qwen35_4b_q4", "qwen35_9b_q4", "huihui_gemma4_12b_abliterated"]
          : ["qwen3_asr_06b", "cohere_transcribe2_nano", "qwen3_asr_17b"];
      const rep = await ipc<BenchReport>("run_benchmark", {
        stage,
        modelIds: modelsToBench,
        customTexts: null,
      });
      setReport(rep);
      showToast("pass", "벤치마크 측정을 완료했습니다! (global.sqlite에 이력 저장됨)");
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setRunning(false);
    }
  };

  const handleExportReport = async (format: "csv" | "md") => {
    if (!report || !isTauriEnv()) return;
    try {
      const dest = await save({
        defaultPath: `${report.report_id}.${format}`,
        filters: [
          {
            name: format === "csv" ? "CSV 파일" : "Markdown 리포트",
            extensions: [format],
          },
        ],
      });
      if (!dest) return;
      await ipc("export_bench_report", { report, format, dest });
      showToast("pass", `벤치마크 리포트 저장 완료: ${dest}`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  return (
    <div className="p-6 max-w-6xl mx-auto space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-extrabold flex items-center gap-2">
            <FlaskConical className="w-6 h-6 text-[var(--color-accent-500)]" /> 4단계 통합 모델 비교실
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            목소리(TTS) · 책 분석(LLM) · 발음 검수(ASR)는 물론, 내 PDF 문서를 MinerU · Surya(Marker) · Chandra · Docling · Gemini Flash로 직접 비교 테스트합니다.
          </p>
        </div>
        {stage !== "pdf" && (
          <div className="flex items-center gap-2">
            {report && (
              <>
                <button
                  onClick={() => handleExportReport("csv")}
                  className="px-3 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1"
                >
                  <FileDown className="w-3.5 h-3.5" /> CSV
                </button>
                <button
                  onClick={() => handleExportReport("md")}
                  className="px-3 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1"
                >
                  <FileDown className="w-3.5 h-3.5" /> Markdown
                </button>
              </>
            )}
            <button
              disabled={running}
              onClick={runBench}
              className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
            >
              {running ? "측정 중..." : "▶ 비교 테스트 시작"}
            </button>
          </div>
        )}
      </div>

      <div className="flex flex-wrap gap-2">
        {(
          [
            ["tts", "🎤 목소리(TTS) 비교"],
            ["llm", "🧠 책 분석(LLM) 비교"],
            ["asr", "👂 발음 검수(ASR) 비교"],
            ["pdf", "📄 PDF → MD 비교실 (MinerU · Marker · Docling · Gemini)"],
          ] as const
        ).map(([k, label]) => (
          <button
            key={k}
            onClick={() => setStage(k)}
            className={`px-3.5 py-2 rounded-xl text-xs font-bold ${
              stage === k
                ? "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] border border-[var(--color-accent-500)]/50"
                : "bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]"
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {stage !== "pdf" && report && (
        <div className="rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] overflow-x-auto">
          <table className="w-full text-xs text-left">
            <thead className="bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]">
              <tr>
                <th className="p-3">모델</th>
                <th className="p-3">장치</th>
                <th className="p-3">Effective RTF</th>
                <th className="p-3">1차 통과율</th>
                <th className="p-3">CER</th>
                <th className="p-3">Peak RAM</th>
                <th className="p-3">10시간 책 예상</th>
              </tr>
            </thead>
            <tbody>
              {report.entries.map((e) => (
                <tr key={e.model_id} className="border-t border-[var(--color-border-subtle)]">
                  <td className="p-3 font-bold">{e.display_name}</td>
                  <td className="p-3 font-mono uppercase">{e.compute_device}</td>
                  <td className="p-3 font-mono">{e.effective_rtf.toFixed(3)}</td>
                  <td className="p-3">{(e.first_pass_rate * 100).toFixed(1)}%</td>
                  <td className="p-3">{(e.cer_score * 100).toFixed(2)}%</td>
                  <td className="p-3 font-mono">{e.peak_ram_mb.toFixed(0)} MB</td>
                  <td className="p-3">약 {e.est_10h_book_minutes}분</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {stage === "pdf" && (
        <div className="space-y-5">
          {/* 1. PDF 파일 선택 & 자동 성격 진단 */}
          <section className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="space-y-0.5">
                <div className="text-sm font-bold flex items-center gap-1.5">
                  <FileText className="w-4 h-4 text-[var(--color-accent-500)]" />
                  1. 비교 테스트할 PDF 문서 선택 & 자동 진단
                </div>
                <p className="text-xs text-[var(--color-text-secondary)]">
                  동일한 PDF 페이지 이미지를 여러 엔진에 순차 투입해 수식(LaTeX)·표·그림 설명·속도를 공정하게 비교합니다.
                </p>
              </div>
              <button
                onClick={handlePickPdf}
                disabled={inspectingPdf || pdfComparing}
                className="px-3.5 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-xs flex items-center gap-1.5"
              >
                <FolderOpen className="w-4 h-4" />
                {inspectingPdf ? "PDF 진단 중..." : pdfPath ? "다른 PDF 선택" : "PDF 파일 선택"}
              </button>
            </div>

            {pdfPath && (
              <div className="text-xs font-mono text-[var(--color-text-secondary)] bg-[var(--color-bg-elevated)] px-3 py-2 rounded-lg truncate">
                {pdfPath}
              </div>
            )}

            {pdfInfo && (
              <div
                className={`p-3 rounded-xl border text-xs space-y-1.5 ${
                  pdfInfo.is_scanned
                    ? "bg-[var(--color-status-warn)]/10 border-[var(--color-status-warn)]/40"
                    : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)]"
                }`}
              >
                <div className="flex flex-wrap items-center gap-2 font-bold">
                  <span>{pdfInfo.file_name}</span>
                  <span className="px-2 py-0.5 rounded-full text-[11px] bg-[var(--color-bg-surface)]">
                    총 {pdfInfo.page_count}쪽
                  </span>
                  <span className="px-2 py-0.5 rounded-full text-[11px] bg-[var(--color-bg-surface)]">
                    페이지당 평균 {pdfInfo.avg_chars_per_page}자
                  </span>
                  <span className="px-2 py-0.5 rounded-full text-[11px] bg-[var(--color-bg-surface)]">
                    표 {pdfInfo.detected_table_count}개 · 이미지 {pdfInfo.embedded_image_count}개
                  </span>
                  <span className="px-2 py-0.5 rounded-full text-[11px] bg-[var(--color-accent-soft)] text-[var(--color-accent-500)]">
                    추천: {pdfInfo.recommended_model_id}
                  </span>
                </div>
                <p className="text-[var(--color-text-secondary)]">{pdfInfo.summary_ko}</p>
              </div>
            )}

            {/* 페이지 범위 · DPI · 그림 설명 옵션 */}
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3 pt-1">
              <label className="text-xs space-y-1">
                <span className="font-semibold text-[var(--color-text-secondary)]">
                  테스트 페이지 범위 (최대 10쪽)
                </span>
                <input
                  value={pageRange}
                  onChange={(e) => setPageRange(e.target.value)}
                  placeholder="예: 1-2 또는 1,3,5"
                  className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs font-mono"
                />
              </label>

              <label className="text-xs space-y-1">
                <span className="font-semibold text-[var(--color-text-secondary)]">
                  래스터 해상도 (DPI)
                </span>
                <select
                  value={pdfDpi}
                  onChange={(e) => setPdfDpi(Number(e.target.value))}
                  className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
                >
                  <option value={120} className="bg-[#1A1C21]">120 DPI (빠름 · CPU 추천)</option>
                  <option value={150} className="bg-[#1A1C21]">150 DPI (표준 권장)</option>
                  <option value={192} className="bg-[#1A1C21]">192 DPI (작은 수식·첨자 정밀)</option>
                </select>
              </label>

              <label className="flex items-center gap-2 text-xs font-semibold pt-5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={includeImgDesc}
                  onChange={(e) => setIncludeImgDesc(e.target.checked)}
                />
                <span>그림·도표 설명(&gt; [그림 설명]) 포함</span>
              </label>
            </div>
          </section>

          {/* 2. 비교할 모델 선택 (내장 + 로컬 GGUF 4대 계열 + 외부/Gemini) */}
          <section className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="text-sm font-bold flex items-center gap-1.5">
                <Sparkles className="w-4 h-4 text-[var(--color-accent-500)]" />
                2. 비교할 PDF → MD 변환 엔진 선택 (Zero-Python 로컬 + 클라우드/외부 서버)
              </div>
              <button
                onClick={() => setTab("models")}
                className="text-xs px-2.5 py-1 rounded-lg bg-[var(--color-bg-elevated)] hover:text-[var(--color-accent-500)] font-semibold"
              >
                모델 허브에서 미설치 모델 다운로드 →
              </button>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
              {LOCAL_PDF_ENGINES.map((eng) => {
                const installed = isLocalModelInstalled(eng.id);
                const checked = selectedEngines.includes(eng.id);
                return (
                  <label
                    key={eng.id}
                    className={`p-3 rounded-xl border flex items-start gap-2.5 cursor-pointer transition ${
                      checked
                        ? "bg-[var(--color-accent-soft)]/50 border-[var(--color-accent-500)]/60"
                        : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)]"
                    }`}
                  >
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() => toggleEngine(eng.id)}
                      className="mt-0.5"
                    />
                    <div className="flex-1 min-w-0 space-y-0.5">
                      <div className="flex flex-wrap items-center justify-between gap-1">
                        <span className="text-xs font-bold">{eng.label}</span>
                        <span
                          className={`px-1.5 py-0.5 rounded text-[10px] font-bold ${
                            installed
                              ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]"
                              : "bg-[var(--color-status-warn)]/15 text-[var(--color-status-warn)]"
                          }`}
                        >
                          {installed ? "✓ 설치됨" : "미설치"}
                        </span>
                      </div>
                      <div className="text-[11px] text-[var(--color-text-secondary)]">
                        {eng.family} · {eng.badge}
                      </div>
                    </div>
                  </label>
                );
              })}
            </div>

            {/* 외부 / 클라우드 비교 확장 패널 (Gemini Flash API + 외부 로컬 Python/vLLM/Ollama) */}
            <div className="pt-2 border-t border-[var(--color-border-subtle)] space-y-2.5">
              <button
                onClick={() => setShowExternalPanel(!showExternalPanel)}
                className="text-xs font-bold text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] flex items-center gap-1.5"
              >
                <Server className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                {showExternalPanel ? "▼" : "▶"} 클라우드 / 외부 Python 서버 비교 연동 (Google Gemini Flash · 로컬 vLLM/Ollama/MinerU·Marker·Docling 서버)
              </button>

              {showExternalPanel && (
                <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                  {/* Google Gemini Flash API */}
                  <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2">
                    <label className="flex items-center gap-2 text-xs font-bold cursor-pointer">
                      <input
                        type="checkbox"
                        checked={selectedEngines.includes("gemini_flash_api")}
                        onChange={() => toggleEngine("gemini_flash_api")}
                      />
                      <Cloud className="w-3.5 h-3.5 text-[var(--color-status-info)]" />
                      Google Gemini Flash API (설치 없이 무료 AI Studio 키로 비교)
                    </label>
                    <input
                      type="password"
                      value={geminiApiKey}
                      onChange={(e) => setGeminiApiKey(e.target.value)}
                      placeholder="Google AI Studio API Key (AIza...)"
                      className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs font-mono"
                    />
                    <input
                      value={geminiModel}
                      onChange={(e) => setGeminiModel(e.target.value)}
                      placeholder="모델명 (기본: gemini-2.5-flash)"
                      className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs font-mono"
                    />
                  </div>

                  {/* 외부 로컬 OpenAI 호환 Vision 서버 */}
                  <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] space-y-2">
                    <label className="flex items-center gap-2 text-xs font-bold cursor-pointer">
                      <input
                        type="checkbox"
                        checked={selectedEngines.includes("external_openai_vision")}
                        onChange={() => toggleEngine("external_openai_vision")}
                      />
                      <Server className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
                      외부 로컬 Vision 서버 (Python MinerU · Marker · vLLM · Ollama)
                    </label>
                    <input
                      value={extBaseUrl}
                      onChange={(e) => setExtBaseUrl(e.target.value)}
                      placeholder="Base URL (예: http://127.0.0.1:8000/v1 또는 11434/v1)"
                      className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs font-mono"
                    />
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        value={extModelName}
                        onChange={(e) => setExtModelName(e.target.value)}
                        placeholder="모델명"
                        className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs font-mono"
                      />
                      <input
                        type="password"
                        value={extApiKey}
                        onChange={(e) => setExtApiKey(e.target.value)}
                        placeholder="API Key (선택)"
                        className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-xs font-mono"
                      />
                    </div>
                  </div>
                </div>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-3 pt-2">
              <div className="text-xs text-[var(--color-text-secondary)]">
                {activeStageNotice ? (
                  <span className="text-[var(--color-accent-500)] font-bold">
                    ⏳ {activeStageNotice}
                  </span>
                ) : (
                  "메모리 안전을 위해 선택한 로컬 모델은 한 번에 하나씩 순차 실행 후 RAM/VRAM을 즉시 해제합니다."
                )}
              </div>
              <button
                disabled={pdfComparing || !pdfPath}
                onClick={runPdfCompare}
                className="px-4 py-2.5 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm disabled:opacity-50"
              >
                {pdfComparing
                  ? "PDF 변환 비교 실행 중..."
                  : `▶ 선택한 ${selectedEngines.length}개 모델 비교 시작`}
              </button>
            </div>
          </section>

          {/* 3. 정량 비교 요약 테이블 */}
          {pdfEntries.length > 0 && (
            <>
              <div className="rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] overflow-x-auto">
                <table className="w-full text-xs text-left">
                  <thead className="bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]">
                    <tr>
                      <th className="p-3">모델 / 엔진</th>
                      <th className="p-3">상태</th>
                      <th className="p-3">장치</th>
                      <th className="p-3">소요 시간</th>
                      <th className="p-3">글자 수</th>
                      <th className="p-3">수식 (LaTeX)</th>
                      <th className="p-3">표 행수</th>
                      <th className="p-3">그림 설명</th>
                      <th className="p-3">헤딩</th>
                    </tr>
                  </thead>
                  <tbody>
                    {pdfEntries.map((ent) => (
                      <tr
                        key={ent.engine_id}
                        className="border-t border-[var(--color-border-subtle)]"
                      >
                        <td className="p-3 font-bold">{ent.display_name}</td>
                        <td className="p-3">
                          {ent.status === "ok" ? (
                            <span className="text-[var(--color-status-pass)] font-bold inline-flex items-center gap-1">
                              <CheckCircle2 className="w-3.5 h-3.5" /> 성공
                            </span>
                          ) : ent.status === "not_installed" ? (
                            <span className="text-[var(--color-status-warn)] font-bold">
                              미설치
                            </span>
                          ) : (
                            <span className="text-[var(--color-status-fail)] font-bold inline-flex items-center gap-1">
                              <AlertTriangle className="w-3.5 h-3.5" /> 오류
                            </span>
                          )}
                        </td>
                        <td className="p-3 font-mono uppercase">{ent.active_device}</td>
                        <td className="p-3 font-mono">
                          {(ent.elapsed_ms / 1000).toFixed(2)}초
                        </td>
                        <td className="p-3 font-mono">
                          {ent.metrics.total_chars.toLocaleString()}
                        </td>
                        <td className="p-3 font-mono">{ent.metrics.math_formula_count}개</td>
                        <td className="p-3 font-mono">{ent.metrics.table_row_count}행</td>
                        <td className="p-3 font-mono">{ent.metrics.image_desc_count}개</td>
                        <td className="p-3 font-mono">{ent.metrics.heading_count}개</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>

              {/* 4. 나란히 보기 Markdown 결과 카드 */}
              <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                {pdfEntries.map((ent) => (
                  <div
                    key={ent.engine_id}
                    className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex flex-col gap-3"
                  >
                    <div className="flex flex-wrap items-start justify-between gap-2">
                      <div>
                        <div className="font-bold text-sm">{ent.display_name}</div>
                        <div className="text-[11px] text-[var(--color-text-secondary)]">
                          장치: {ent.active_device.toUpperCase()} ·{" "}
                          {(ent.elapsed_ms / 1000).toFixed(2)}초 · 수식{" "}
                          {ent.metrics.math_formula_count} · 표 {ent.metrics.table_row_count}행 ·
                          그림 설명 {ent.metrics.image_desc_count}
                        </div>
                      </div>
                      {ent.status === "ok" && (
                        <div className="flex items-center gap-1.5">
                          <button
                            onClick={() => handleSaveEntryMd(ent)}
                            className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1"
                          >
                            <FileDown className="w-3.5 h-3.5" /> .md 저장
                          </button>
                          <button
                            onClick={() => handleCreateBookFromEntry(ent)}
                            className="px-2.5 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold flex items-center gap-1"
                          >
                            <BookOpen className="w-3.5 h-3.5" /> 이 결과로 오디오북 만들기
                          </button>
                        </div>
                      )}
                    </div>

                    {ent.status === "ok" ? (
                      <pre className="max-h-96 overflow-y-auto p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs font-mono whitespace-pre-wrap leading-relaxed">
                        {ent.markdown || "(추출된 텍스트 없음)"}
                      </pre>
                    ) : (
                      <div className="p-3 rounded-xl bg-[var(--color-status-warn)]/10 border border-[var(--color-status-warn)]/30 text-xs space-y-2">
                        <p className="text-[var(--color-status-warn)]">{ent.error_message}</p>
                        {ent.status === "not_installed" && (
                          <button
                            onClick={() => setTab("models")}
                            className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] font-bold text-xs"
                          >
                            모델 허브에서 다운로드하기 →
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
}

export function VoiceLibraryPage() {
  const { setNowPlaying } = useAppStore();
  const [voices, setVoices] = useState<GlobalVoiceDto[]>([]);
  useEffect(() => {
    ipc<GlobalVoiceDto[]>("list_global_voices_cmd")
      .then(setVoices)
      .catch(() => {});
  }, []);

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-4">
      <h1 className="text-xl font-extrabold flex items-center gap-2">
        <Users className="w-6 h-6 text-[var(--color-accent-500)]" /> 글로벌 성우 보관함
      </h1>
      {voices.length === 0 ? (
        <div className="p-10 rounded-2xl border border-dashed border-[var(--color-border-strong)] text-center text-sm text-[var(--color-text-secondary)]">
          저장된 공용 캐릭터 목소리가 아직 없습니다. 3단계에서 마음에 드는 목소리를 [성우함 저장]해 여러 책에서 재사용할 수 있습니다.
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {voices.map((v) => (
            <div
              key={v.voice_id}
              className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex items-start justify-between gap-3"
            >
              <div>
                <div className="font-bold">{v.display_name}</div>
                <div className="text-xs text-[var(--color-text-secondary)] mt-1">
                  {v.voice_prompt || `${v.gender} · ${v.age_band}`}
                </div>
              </div>
              {v.anchor_wav_path && (
                <button
                  onClick={async () => {
                    const url = await resolvePlayableAudioUrl(v.anchor_wav_path);
                    setNowPlaying({
                      url,
                      label: `${v.display_name} (성우 보관함)`,
                    });
                  }}
                  className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1 shrink-0"
                >
                  <Play className="w-3.5 h-3.5 text-[var(--color-accent-500)]" /> 듣기
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function DoctorPage() {
  const { showToast, setProfile } = useAppStore();
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [psCmd, setPsCmd] = useState<string>("");

  const runCheck = async () => {
    try {
      const p = await ipc<import("../types/ipc").SystemProfile>("run_hardware_profile");
      setProfile(p);
      const r = await ipc<DoctorReport>("run_doctor_diagnostics");
      setReport(r);
      const cmd = await ipc<string>("get_defender_exclusion_powershell_cmd");
      setPsCmd(cmd);
      showToast("pass", "7대 환경 + 런타임 전체 점검을 완료했습니다.");
    } catch (e) {
      showToast("error", String(e));
    }
  };

  useEffect(() => {
    runCheck();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const fmtGb = (bytes: number) => `${(bytes / 1e9).toFixed(2)} GB`;

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-5">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-extrabold flex items-center gap-2">
            <Stethoscope className="w-6 h-6 text-[var(--color-accent-500)]" /> 자가 진단 닥터 & 디스크 가계부
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            OneDrive 충돌 · Defender 격리 · CPU/RAM/GPU · 격리 ONNX DLL · DB 무결성을 1클릭 점검합니다.
          </p>
        </div>
        <button
          onClick={runCheck}
          className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-xs flex items-center gap-1.5"
        >
          <RefreshCw className="w-3.5 h-3.5" /> 1클릭 전체 점검
        </button>
      </div>

      {report && (
        <>
          <div className="space-y-2.5">
            {report.checks.map((c) => {
              const badge =
                c.status === "Pass"
                  ? "✓ 정상"
                  : c.status === "Warn"
                  ? "▲ 주의"
                  : "✕ 조치 필요";
              const cls =
                c.status === "Pass"
                  ? "text-[var(--color-status-pass)]"
                  : c.status === "Warn"
                  ? "text-[var(--color-status-warn)]"
                  : "text-[var(--color-status-fail)]";
              return (
                <div
                  key={c.id}
                  className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex items-start justify-between gap-4"
                >
                  <div>
                    <div className="font-bold text-sm">{c.title}</div>
                    <div className="text-xs text-[var(--color-text-secondary)] mt-0.5">
                      {c.summary}
                    </div>
                  </div>
                  <span className={`text-xs font-bold shrink-0 ${cls}`}>{badge}</span>
                </div>
              );
            })}
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]">
              <div className="text-xs text-[var(--color-text-secondary)]">AI 모델 용량</div>
              <div className="text-lg font-extrabold font-mono mt-1">{fmtGb(report.models_bytes)}</div>
            </div>
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]">
              <div className="text-xs text-[var(--color-text-secondary)]">작업 공간 (임시 WAV 포함)</div>
              <div className="text-lg font-extrabold font-mono mt-1">{fmtGb(report.temp_wav_bytes)}</div>
            </div>
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]">
              <div className="text-xs text-[var(--color-text-secondary)]">완성 오디오북</div>
              <div className="text-lg font-extrabold font-mono mt-1">{fmtGb(report.output_bytes)}</div>
            </div>
          </div>

          {psCmd && (
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-2">
              <div className="text-xs font-bold">
                Windows 보안(Defender) 오탐 시 제외 폴더 등록 PowerShell 명령
              </div>
              <div className="flex items-center gap-2">
                <code className="flex-1 p-2 rounded bg-[var(--color-bg-elevated)] font-mono text-[11px] overflow-x-auto">
                  {psCmd}
                </code>
                <button
                  onClick={() => {
                    navigator.clipboard?.writeText(psCmd);
                    showToast("pass", "PowerShell 명령을 클립보드에 복사했습니다.");
                  }}
                  className="px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1"
                >
                  <Copy className="w-3.5 h-3.5" /> 복사
                </button>
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}

export function SettingsPage() {
  const {
    theme,
    toggleTheme,
    fontScale,
    setFontScale,
    computePolicy,
    setComputePolicy,
    noiseMode,
    setNoiseMode,
    autoInstallEngines,
    setAutoInstallEngines,
    setEngineAutoStatus,
    expertMode,
    toggleExpertMode,
    updateInfo,
    setUpdateInfo,
    updateDownloadProgress,
    setUpdateDownloadProgress,
    showToast,
  } = useAppStore();

  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);

  const checkUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const info = await ipc<AppUpdateInfo>("check_app_update_manual");
      setUpdateInfo(info);
      if (info.status === "UpdateAvailable" && info.latest_version) {
        showToast(
          "pass",
          `새 버전 v${info.latest_version} 업데이트가 있습니다! [지금 업데이트]를 눌러 설치하세요.`
        );
      } else if (info.status === "UpToDate") {
        showToast("pass", `이미 최신 버전(v${info.current_version})을 사용 중입니다.`);
      } else if (info.status === "Offline") {
        showToast("warn", "인터넷 연결을 확인해 주세요 (GitHub 업데이트 서버 접속 불가).");
      } else {
        showToast("warn", info.release_notes ?? `업데이트 확인 상태: ${info.status}`);
      }
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    setInstallingUpdate(true);
    setUpdateDownloadProgress({ downloadedBytes: 0, totalBytes: 0 });
    try {
      showToast("info", "최신 Windows 설치 파일을 다운로드하고 있습니다...");
      const msg = await ipc<string>("install_app_update", { deferIfBusy: true });
      showToast("pass", msg);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setInstallingUpdate(false);
      setUpdateDownloadProgress(null);
    }
  };

  const updatePct =
    updateDownloadProgress && updateDownloadProgress.totalBytes > 0
      ? Math.min(
          100,
          Math.round(
            (updateDownloadProgress.downloadedBytes / updateDownloadProgress.totalBytes) * 100
          )
        )
      : 0;

  return (
    <div className="p-6 max-w-4xl mx-auto space-y-5">
      <h1 className="text-xl font-extrabold flex items-center gap-2">
        <Settings className="w-6 h-6 text-[var(--color-accent-500)]" /> 설정 · 업데이트
      </h1>

      {/* 1. 앱 업데이트 섹션 */}
      <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <div className="font-bold flex items-center gap-2">
              <span>VoxForge-RS v{updateInfo?.current_version ?? "0.4.1"}</span>
              {updateInfo?.status === "UpToDate" && (
                <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
                  ✓ 최신 버전
                </span>
              )}
              {updateInfo?.status === "UpdateAvailable" && updateInfo.latest_version && (
                <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-accent-soft)] text-[var(--color-accent-500)]">
                  ✨ v{updateInfo.latest_version} 출시됨
                </span>
              )}
            </div>
            <div className="text-xs text-[var(--color-text-secondary)] mt-0.5 whitespace-pre-line">
              {updateInfo?.release_notes ??
                "GitHub Releases(elleena3/Vof)에서 최신 버전을 자동으로 확인하고 1클릭 업데이트합니다."}
            </div>
          </div>
          <div className="flex gap-2">
            <button
              disabled={checkingUpdate || installingUpdate}
              onClick={checkUpdate}
              className="px-3.5 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs font-bold flex items-center gap-1.5"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdate ? "animate-spin" : ""}`} />
              {checkingUpdate ? "확인 중..." : "지금 업데이트 확인"}
            </button>
            {updateInfo?.status === "UpdateAvailable" && (
              <button
                disabled={installingUpdate}
                onClick={handleInstallUpdate}
                className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] text-xs font-extrabold flex items-center gap-1"
              >
                <Download className="w-3.5 h-3.5" />
                {installingUpdate ? "다운로드 중..." : "지금 업데이트"}
              </button>
            )}
          </div>
        </div>

        {installingUpdate && updateDownloadProgress && (
          <div className="space-y-1 pt-2 border-t border-[var(--color-border-subtle)]">
            <div className="flex justify-between text-[11px] font-mono text-[var(--color-accent-500)]">
              <span>최신 설치 파일 다운로드 중...</span>
              <span>
                {updatePct}% ({(updateDownloadProgress.downloadedBytes / 1e6).toFixed(1)} /{" "}
                {(updateDownloadProgress.totalBytes / 1e6).toFixed(1)} MB)
              </span>
            </div>
            <div className="w-full h-2 rounded-full bg-[var(--color-bg-elevated)] overflow-hidden">
              <div
                className="h-full bg-[var(--color-accent-500)] transition-all"
                style={{ width: `${updatePct}%` }}
              />
            </div>
          </div>
        )}
      </section>

      {/* 2. 화면 · 접근성 · 가변 연산 정책 */}
      <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-4">
        <h2 className="font-bold text-sm">화면 및 적응형 연산 운영</h2>
        <div className="flex items-center justify-between text-sm">
          <span>화면 테마</span>
          <button
            onClick={toggleTheme}
            className="px-3.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1.5"
          >
            {theme === "dark" ? <Moon className="w-3.5 h-3.5" /> : <Sun className="w-3.5 h-3.5" />}
            {theme === "dark" ? "Warm Dark Studio" : "Paper Light"}
          </button>
        </div>

        <div className="flex items-center justify-between text-sm">
          <span>글자 크기 (저시력 배율)</span>
          <div className="flex gap-1.5">
            {(
              [
                ["normal", "보통 (1.0x)"],
                ["large", "크게 (1.15x)"],
                ["xlarge", "아주 크게 (1.3x)"],
              ] as Array<[FontScaleMode, string]>
            ).map(([k, label]) => (
              <button
                key={k}
                onClick={() => setFontScale(k)}
                className={`px-3 py-1.5 rounded-lg text-xs font-semibold ${
                  fontScale === k
                    ? "bg-[var(--color-accent-500)] text-[#121316]"
                    : "bg-[var(--color-bg-elevated)]"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex items-center justify-between text-sm">
          <div>
            <div>연산 장치 운영 방식</div>
            <div className="text-xs text-[var(--color-text-secondary)]">
              GPU가 없는 저사양 PC는 자동으로 CPU 전용 모드로 동작하며, GPU 메모리 부족 시에도 CPU로 무중단 폴백합니다.
            </div>
          </div>
          <select
            value={computePolicy}
            onChange={async (e) => {
              const policy = e.target.value as ComputeDevicePolicy;
              setComputePolicy(policy);
              await ipc("set_compute_device_policy", { policy }).catch(() => {});
              showToast("info", `연산 장치 정책을 '${policy}'로 저장했습니다.`);
              if (autoInstallEngines && policy !== "CpuOnly") {
                ipc<import("../types/ipc").EngineAutoInstallReport>("ensure_recommended_engine_packs")
                  .then((rep) => {
                    setEngineAutoStatus(rep);
                    if (rep.newly_installed_packs.length > 0) {
                      showToast("pass", rep.summary_message);
                    }
                  })
                  .catch(() => {});
              }
            }}
            className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
          >
            <option value="Auto" className="bg-[#1A1C21]">자동 맞춤 (GPU/CPU 추천)</option>
            <option value="CpuOnly" className="bg-[#1A1C21]">CPU 전용 고정 (저사양·저전력)</option>
            <option value="Vulkan" className="bg-[#1A1C21]">Vulkan GPU 우선</option>
            <option value="Cuda" className="bg-[#1A1C21]">NVIDIA CUDA 우선</option>
          </select>
        </div>

        <div className="flex items-center justify-between text-sm">
          <div>
            <div>⚡ 사양 맞춤 필수 엔진 자동 설치</div>
            <div className="text-xs text-[var(--color-text-secondary)]">
              앱 실행 시 내 PC(NVIDIA CUDA · AMD/Intel Vulkan · 구형 non-AVX2 CPU)에 필요한 엔진 팩을 자동으로 내려받아 설치합니다.
            </div>
          </div>
          <button
            onClick={async () => {
              const next = !autoInstallEngines;
              setAutoInstallEngines(next);
              await ipc("set_auto_install_engines_setting", { enabled: next }).catch(() => {});
              showToast(
                "info",
                next
                  ? "필수 엔진 자동 설치를 켰습니다."
                  : "필수 엔진 자동 설치를 껐습니다 (모델 허브에서 수동 설치 가능)."
              );
            }}
            className={`px-3.5 py-1.5 rounded-lg text-xs font-bold shrink-0 ${
              autoInstallEngines
                ? "bg-[var(--color-status-pass)] text-[#121316]"
                : "bg-[var(--color-bg-elevated)]"
            }`}
          >
            {autoInstallEngines ? "켜짐 (추천)" : "꺼짐"}
          </button>
        </div>

        <div className="flex items-center justify-between text-sm">
          <div>
            <div>CPU 소음 · 발열 제한 모드</div>
            <div className="text-xs text-[var(--color-text-secondary)]">
              노트북 팬 소음이나 멀티태스킹이 필요할 때 CPU 추론 스레드 비중을 조절합니다.
            </div>
          </div>
          <select
            value={noiseMode}
            onChange={async (e) => {
              const mode = e.target.value as CpuNoiseMode;
              setNoiseMode(mode);
              await ipc("set_cpu_noise_mode", { mode }).catch(() => {});
              showToast("info", `CPU 소음 모드를 '${mode}'로 저장했습니다.`);
            }}
            className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
          >
            <option value="Quiet" className="bg-[#1A1C21]">조용함 (50% 코어 · 저소음)</option>
            <option value="Balanced" className="bg-[#1A1C21]">균형 (75% 코어 · 기본 추천)</option>
            <option value="Max" className="bg-[#1A1C21]">최대 성능 (전체 물리 코어)</option>
          </select>
        </div>

        <div className="flex items-center justify-between text-sm pt-2 border-t border-[var(--color-border-subtle)]">
          <span>🔬 전문가·연구 모드 (엔진 백엔드·티어 상세 표기)</span>
          <button
            onClick={toggleExpertMode}
            className={`px-3.5 py-1.5 rounded-lg text-xs font-bold ${
              expertMode
                ? "bg-[var(--color-status-info)] text-[#121316]"
                : "bg-[var(--color-bg-elevated)]"
            }`}
          >
            {expertMode ? "켜짐" : "꺼짐"}
          </button>
        </div>
      </section>
    </div>
  );
}
