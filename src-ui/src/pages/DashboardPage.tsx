import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  FolderOpen,
  Sparkles,
  ClipboardPaste,
  Trash2,
  FolderSearch,
  Play,
  Cpu,
  Zap,
  AlertTriangle,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv } from "../lib/tauri";
import type {
  ProjectDetailsDto,
  ProjectStorageInfo,
  ProjectSummary,
  StudioChunkDto,
} from "../types/ipc";

export function DashboardPage() {
  const {
    profile,
    projects,
    setProjects,
    setActiveProject,
    setChunks,
    setTab,
    setWizardStep,
    showToast,
  } = useAppStore();

  const [pasteOpen, setPasteOpen] = useState(false);
  const [pasteTitle, setPasteTitle] = useState("");
  const [pasteBody, setPasteBody] = useState("");
  const [pasteMode, setPasteMode] = useState<"auto" | "book" | "script" | "subtitle">("auto");
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<ProjectStorageInfo | null>(null);
  const [deleteSavedTakes, setDeleteSavedTakes] = useState<boolean>(true);
  const [deleteBusy, setDeleteBusy] = useState<boolean>(false);

  const openProjectInWizard = async (summary: ProjectSummary, step?: 1 | 2 | 3 | 4 | 5) => {
    const details = await ipc<ProjectDetailsDto>("get_project_details", {
      projectId: summary.project_id,
    });
    const firstChap = details.chapters[0]?.chapter_idx ?? 1;
    const chunkList = await ipc<StudioChunkDto[]>("get_chapter_chunks_cmd", {
      projectId: summary.project_id,
      chapterIdx: firstChap,
      onlyFlagged: false,
    });
    setActiveProject(details);
    setChunks(chunkList);
    setWizardStep(step ?? ((Math.min(5, Math.max(1, summary.current_step)) as 1 | 2 | 3 | 4 | 5)));
    setTab("wizard");
  };

  const refreshProjects = async () => {
    const list = await ipc<ProjectSummary[]>("list_projects");
    setProjects(list);
  };

  const handleDemoFairyTale = async () => {
    setBusy(true);
    try {
      const summary = await ipc<ProjectSummary>("create_demo_fairy_tale_project");
      await refreshProjects();
      await openProjectInWizard(summary, 4);
      showToast("pass", "30초 체험 동화가 준비되었습니다! [제작 시작]을 눌러 바로 들어보세요.");
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleOpenFiles = async () => {
    if (!isTauriEnv()) {
      setTab("wizard");
      return;
    }
    try {
      const selected = await open({
        multiple: true,
        filters: [
          {
            name: "전자책 · 대본 · 자막 (SRT/VTT/ASS)",
            extensions: [
              "txt",
              "md",
              "markdown",
              "epub",
              "pdf",
              "srt",
              "vtt",
              "ass",
              "ssa",
              "fountain",
              "script",
            ],
          },
        ],
      });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      setBusy(true);
      const summary = await ipc<ProjectSummary>("create_project_from_files", { paths });
      await refreshProjects();
      await openProjectInWizard(summary, 1);
      const toastMsg =
        summary.book_mode === "SubtitleNarration"
          ? `'${summary.title}' 자막을 타임코드 싱크 나레이션 모드(단일 해설자 고정)로 불러왔습니다!`
          : summary.book_mode === "ScriptDrama"
          ? `'${summary.title}' 대본의 화자·감정 지시를 자동 분리해 불러왔습니다!`
          : `'${summary.title}' 문서를 정규화 Markdown(.md)으로 불러왔습니다. 1단계에서 번역 언어를 설정하거나 바로 2단계로 넘어가세요.`;
      showToast("pass", toastMsg);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleCreateFromPaste = async () => {
    if (!pasteBody.trim()) {
      showToast("warn", "본문, 대본 또는 자막 텍스트를 입력해 주세요.");
      return;
    }
    setBusy(true);
    try {
      const summary = await ipc<ProjectSummary>("create_project_from_pasted_text", {
        title:
          pasteTitle ||
          (pasteMode === "subtitle"
            ? "자막 싱크 나레이션"
            : pasteMode === "script"
            ? "내 대본 오디오북"
            : "붙여넣은 오디오북"),
        text: pasteBody,
        inputMode: pasteMode,
      });
      setPasteOpen(false);
      setPasteTitle("");
      setPasteBody("");
      setPasteMode("auto");
      await refreshProjects();
      await openProjectInWizard(summary, 2);
      const msg =
        summary.book_mode === "SubtitleNarration"
          ? "자막 타임코드 싱크 나레이션(단일 해설자 고정)으로 불러왔습니다!"
          : summary.book_mode === "ScriptDrama"
          ? "대본 화자·감정 지시를 자동 분리했습니다!"
          : "대본 분석을 마쳤습니다!";
      showToast("pass", msg);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleRequestDeleteProject = async (p: ProjectSummary) => {
    try {
      const info = await ipc<ProjectStorageInfo>("inspect_project_storage", {
        projectId: p.project_id,
      });
      setDeleteTarget(info);
      setDeleteSavedTakes(true);
    } catch {
      setDeleteTarget({
        project_id: p.project_id,
        title: p.title,
        takes_count: 0,
        saved_audio_bytes: 0,
        last_output_path: p.last_output_path,
      });
      setDeleteSavedTakes(true);
    }
  };

  const handleConfirmDeleteProject = async () => {
    if (!deleteTarget) return;
    setDeleteBusy(true);
    try {
      const preservedDir = await ipc<string | null>("trash_project", {
        projectId: deleteTarget.project_id,
        deleteSavedTakes,
      });
      setDeleteTarget(null);
      await refreshProjects();
      if (preservedDir) {
        showToast(
          "pass",
          `프로젝트를 삭제했고, 최초본·수정본 음성 저장본은 보존 폴더에 안전하게 보관했습니다: ${preservedDir}`
        );
      } else {
        showToast("info", "프로젝트와 저장된 최초본·수정본 음성을 Windows 휴지통으로 옮겼습니다.");
      }
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setDeleteBusy(false);
    }
  };

  return (
    <div className="p-6 max-w-6xl mx-auto space-y-6">
      {/* PC 환경 자동 진단 & 가변 운영 추천 배너 */}
      {profile && (
        <section className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <span className="px-2.5 py-0.5 rounded-full text-xs font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
                ✓ 자동 진단: {profile.tier_label}
              </span>
              <span className="px-2.5 py-0.5 rounded-full text-xs font-semibold bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)] flex items-center gap-1">
                {profile.gpu.name ? (
                  <>
                    <Zap className="w-3 h-3 text-[var(--color-accent-500)]" />
                    GPU 감지 ({profile.gpu.name}, {profile.gpu.vram_gb.toFixed(1)}GB VRAM)
                  </>
                ) : (
                  <>
                    <Cpu className="w-3 h-3 text-[var(--color-status-info)]" />
                    GPU 없음 — CPU 전용 안전 모드 자동 적용
                  </>
                )}
              </span>
            </div>
            <p className="text-xs text-[var(--color-text-secondary)]">
              추천 조합: 책 분석 <b>{profile.recommended_models.llm_id}</b> · 목소리{" "}
              <b>{profile.recommended_models.tts_id}</b> · 검수{" "}
              <b>{profile.recommended_models.asr_id ?? "경량 DSP 단독"}</b> · 가용 RAM{" "}
              {profile.available_ram_gb.toFixed(1)}GB / {profile.total_ram_gb.toFixed(1)}GB
            </p>
          </div>
          <button
            onClick={() => setTab("models")}
            className="px-3.5 py-2 rounded-xl bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-strong)] text-xs font-semibold"
          >
            내 PC 맞춤 모델 보기 →
          </button>
        </section>
      )}

      {/* 빠른 시작 3카드 */}
      <section>
        <h1 className="text-xl font-extrabold mb-3">새 오디오북 · 대본 · 자막 시작하기</h1>
        <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
          <button
            disabled={busy}
            onClick={handleOpenFiles}
            className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] hover:border-[var(--color-accent-500)] text-left transition group"
          >
            <FolderOpen className="w-7 h-7 text-[var(--color-accent-500)] mb-3" />
            <div className="font-bold text-base">책 · 대본 · 자막 파일 열기</div>
            <p className="text-xs text-[var(--color-text-secondary)] mt-1">
              .txt · .md · .epub · .pdf · 대본(.fountain) · 자막(.srt/.vtt/.ass 타임코드 싱크 나레이션)
            </p>
          </button>

          <button
            disabled={busy}
            onClick={handleDemoFairyTale}
            className="p-5 rounded-2xl bg-[var(--color-accent-soft)] border border-[var(--color-accent-500)]/50 hover:border-[var(--color-accent-500)] text-left transition"
          >
            <Sparkles className="w-7 h-7 text-[var(--color-accent-500)] mb-3" />
            <div className="font-bold text-base text-[var(--color-accent-500)]">
              30초 체험 동화 바로 해보기
            </div>
            <p className="text-xs text-[var(--color-text-secondary)] mt-1">
              대용량 모델 없이도 3명의 캐릭터 오디오북을 즉시 만들어 들어봅니다.
            </p>
          </button>

          <button
            disabled={busy}
            onClick={() => setPasteOpen(true)}
            className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] hover:border-[var(--color-accent-500)] text-left transition"
          >
            <ClipboardPaste className="w-7 h-7 text-[var(--color-status-info)] mb-3" />
            <div className="font-bold text-base">글 · 대본 · 자막 붙여넣기</div>
            <p className="text-xs text-[var(--color-text-secondary)] mt-1">
              웹소설, `화자: 대사` 대본, 또는 SRT/VTT 자막을 그대로 붙여넣어 오디오로 만듭니다.
            </p>
          </button>
        </div>
      </section>

      {pasteOpen && (
        <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-accent-500)]/50 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="font-bold">글 · 대본 · 자막 붙여넣기</div>
            <div className="flex flex-wrap gap-1.5">
              {(
                [
                  ["auto", "✨ 자동 감지"],
                  ["book", "📖 일반 글/소설"],
                  ["script", "🎭 대본 (화자: 대사)"],
                  ["subtitle", "🎬 자막 싱크 (나레이션 고정)"],
                ] as const
              ).map(([m, label]) => (
                <button
                  key={m}
                  onClick={() => setPasteMode(m)}
                  className={`px-2.5 py-1 rounded-full text-xs font-bold ${
                    pasteMode === m
                      ? "bg-[var(--color-accent-500)] text-[#121316]"
                      : "bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
          {pasteMode === "subtitle" && (
            <div className="text-xs text-[var(--color-status-info)] bg-[var(--color-status-info)]/10 px-3 py-2 rounded-lg">
              🎬 자막 모드는 대화체 화자 혼선을 막기 위해 <b>단일 해설자(나레이션)</b>로 고정되며, 원본 타임코드에 맞춰 오디오가 동기화됩니다.
            </div>
          )}
          <input
            value={pasteTitle}
            onChange={(e) => setPasteTitle(e.target.value)}
            placeholder="제목 (예: 다큐멘터리 자막 나레이션 / 단막극 대본)"
            className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-sm outline-none"
          />
          <textarea
            rows={6}
            value={pasteBody}
            onChange={(e) => setPasteBody(e.target.value)}
            placeholder={
              pasteMode === "subtitle"
                ? "SRT 또는 WebVTT 자막을 그대로 붙여넣어 주세요.\n예:\n1\n00:00:01,200 --> 00:00:04,500\n오늘 이야기는 깊은 숲에서 시작됩니다."
                : pasteMode === "script"
                ? "대본을 붙여넣어 주세요.\n예:\n해설: 비가 내리는 밤이었다.\n민수 (조용히): 정말 출발할 거야?\n유진 (화내며): 더는 기다릴 수 없어!"
                : '소설 본문, "화자: 대사" 대본, 또는 SRT/VTT 자막을 붙여넣으면 형식을 자동 인식합니다.'
            }
            className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-sm font-mono outline-none"
          />
          <div className="flex justify-end gap-2">
            <button
              onClick={() => setPasteOpen(false)}
              className="px-3.5 py-2 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold"
            >
              취소
            </button>
            <button
              disabled={busy}
              onClick={handleCreateFromPaste}
              className="px-4 py-2 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold"
            >
              {pasteMode === "subtitle"
                ? "싱크 나레이션 만들기 →"
                : pasteMode === "script"
                ? "대본 화자 분리하기 →"
                : "프로젝트 만들기 →"}
            </button>
          </div>
        </section>
      )}

      {/* 내 책장 목록 */}
      <section>
        <h2 className="text-lg font-bold mb-3">내 책장 ({projects.length})</h2>
        {projects.length === 0 ? (
          <div className="p-10 rounded-2xl border border-dashed border-[var(--color-border-strong)] text-center text-sm text-[var(--color-text-secondary)]">
            아직 만든 오디오북이 없어요. 위의 <b>[30초 체험 동화 바로 해보기]</b>로 첫 오디오북을 만들어 보세요!
          </div>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            {projects.map((p) => (
              <div
                key={p.project_id}
                className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex flex-col justify-between gap-3"
              >
                <div>
                  <div className="flex items-center justify-between gap-2">
                    <h3 className="font-bold truncate">{p.title}</h3>
                    <span className="px-2 py-0.5 rounded-full text-[11px] bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)] shrink-0">
                      {p.current_step}단계
                    </span>
                  </div>
                  <div className="text-xs text-[var(--color-text-secondary)] mt-1">
                    {p.author} · 진행률 {Math.round(p.progress_ratio * 100)}% ·{" "}
                    {(p.total_duration_ms / 1000).toFixed(1)}초
                  </div>
                </div>
                <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--color-border-subtle)]">
                  <div className="flex items-center gap-2">
                    <button
                      onClick={() => openProjectInWizard(p)}
                      className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold flex items-center gap-1"
                    >
                      <Play className="w-3.5 h-3.5" /> 이어하기
                    </button>
                    {p.last_output_path && (
                      <button
                        onClick={() =>
                          ipc("reveal_in_windows_explorer", { filePath: p.last_output_path })
                        }
                        className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs flex items-center gap-1"
                      >
                        <FolderSearch className="w-3.5 h-3.5" /> 파일 보기
                      </button>
                    )}
                  </div>
                  <button
                    onClick={() => handleRequestDeleteProject(p)}
                    className="p-1.5 rounded-lg text-[var(--color-text-muted)] hover:text-[var(--color-status-fail)] hover:bg-[var(--color-bg-elevated)]"
                    title="프로젝트 삭제"
                  >
                    <Trash2 className="w-4 h-4" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* 프로젝트 삭제 동의 모달 (최초본·수정본 저장본 함께 삭제 여부 확인) */}
      {deleteTarget && (
        <div className="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
          <div className="w-full max-w-md rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] p-5 space-y-4 shadow-2xl">
            <div className="flex items-start gap-2.5">
              <AlertTriangle className="w-5 h-5 text-[var(--color-status-warn)] shrink-0 mt-0.5" />
              <div className="space-y-1">
                <h3 className="font-extrabold text-base">프로젝트 삭제 확인</h3>
                <p className="text-xs text-[var(--color-text-secondary)]">
                  <b>'{deleteTarget.title}'</b> 프로젝트를 내 책장에서 삭제합니다.
                </p>
              </div>
            </div>

            <div className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs space-y-2">
              <div className="font-semibold">
                보관 중인 최초본·수정본 음성:{" "}
                <span className="text-[var(--color-accent-500)] font-mono">
                  {deleteTarget.takes_count}개 ({(deleteTarget.saved_audio_bytes / 1e6).toFixed(1)} MB)
                </span>
              </div>
              <label className="flex items-start gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  checked={deleteSavedTakes}
                  onChange={(e) => setDeleteSavedTakes(e.target.checked)}
                  className="mt-0.5"
                />
                <span>
                  <b>저장된 최초본·수정본 음성 파일까지 함께 삭제</b>하는 데 동의합니다 (Windows 휴지통 이동)
                </span>
              </label>
              <p className="text-[11px] text-[var(--color-text-muted)]">
                {deleteSavedTakes
                  ? "체크 시 작업 폴더의 최초본·수정본 WAV가 모두 휴지통으로 이동합니다. (이미 내보낸 outputs/ 완성 파일은 유지)"
                  : "체크 해제 시 최초본·수정본 WAV와 버전 목록을 saved_takes/ 백업 폴더로 안전하게 보관한 뒤 프로젝트만 삭제합니다."}
              </p>
            </div>

            <div className="flex justify-end gap-2">
              <button
                type="button"
                disabled={deleteBusy}
                onClick={() => setDeleteTarget(null)}
                className="px-3.5 py-2 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold"
              >
                취소
              </button>
              <button
                type="button"
                disabled={deleteBusy}
                onClick={handleConfirmDeleteProject}
                className={`px-4 py-2 rounded-lg text-xs font-extrabold disabled:opacity-50 ${
                  deleteSavedTakes
                    ? "bg-[var(--color-status-fail)] text-white"
                    : "bg-[var(--color-accent-500)] text-[#121316]"
                }`}
              >
                {deleteBusy
                  ? "처리 중..."
                  : deleteSavedTakes
                  ? "동의하고 저장본까지 삭제"
                  : "저장본 보존 후 프로젝트 삭제"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
