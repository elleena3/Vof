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
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv } from "../lib/tauri";
import type { ProjectDetailsDto, ProjectSummary, StudioChunkDto } from "../types/ipc";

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
  const [busy, setBusy] = useState(false);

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
        filters: [{ name: "전자책 · 마크다운 · 텍스트", extensions: ["txt", "md", "markdown", "epub", "pdf"] }],
      });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      setBusy(true);
      const summary = await ipc<ProjectSummary>("create_project_from_files", { paths });
      await refreshProjects();
      await openProjectInWizard(summary, 1);
      showToast("pass", `'${summary.title}' 문서를 정규화 Markdown(.md)으로 불러왔습니다. 1단계에서 번역 언어를 설정하거나 바로 2단계로 넘어가세요.`);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleCreateFromPaste = async () => {
    if (!pasteBody.trim()) {
      showToast("warn", "본문 텍스트를 입력해 주세요.");
      return;
    }
    setBusy(true);
    try {
      const summary = await ipc<ProjectSummary>("create_project_from_pasted_text", {
        title: pasteTitle || "붙여넣은 오디오북",
        text: pasteBody,
      });
      setPasteOpen(false);
      setPasteTitle("");
      setPasteBody("");
      await refreshProjects();
      await openProjectInWizard(summary, 2);
      showToast("pass", "대본 분석을 마쳤습니다!");
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleTrash = async (projectId: string) => {
    try {
      await ipc("trash_project", { projectId });
      await refreshProjects();
      showToast("info", "프로젝트를 Windows 휴지통으로 안전하게 옮겼습니다.");
    } catch (e) {
      showToast("error", String(e));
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
        <h1 className="text-xl font-extrabold mb-3">새 오디오북 시작하기</h1>
        <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
          <button
            disabled={busy}
            onClick={handleOpenFiles}
            className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] hover:border-[var(--color-accent-500)] text-left transition group"
          >
            <FolderOpen className="w-7 h-7 text-[var(--color-accent-500)] mb-3" />
            <div className="font-bold text-base">내 책 파일 열기</div>
            <p className="text-xs text-[var(--color-text-secondary)] mt-1">
              .txt · .md · .epub · .pdf 지원 (자동 정규화 Markdown 변환 + 다국어 번역)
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
            <div className="font-bold text-base">글 복사·붙여넣기로 만들기</div>
            <p className="text-xs text-[var(--color-text-secondary)] mt-1">
              웹소설·블로그·짧은 대본을 복사해 바로 오디오북으로 변환합니다.
            </p>
          </button>
        </div>
      </section>

      {pasteOpen && (
        <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-accent-500)]/50 space-y-3">
          <div className="font-bold">글 붙여넣기</div>
          <input
            value={pasteTitle}
            onChange={(e) => setPasteTitle(e.target.value)}
            placeholder="책 제목 (예: 나의 첫 오디오북)"
            className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-sm outline-none"
          />
          <textarea
            rows={5}
            value={pasteBody}
            onChange={(e) => setPasteBody(e.target.value)}
            placeholder={'본문이나 대사를 붙여넣어 주세요.\n예: "안녕! 오늘 날씨가 정말 좋네."'}
            className="w-full px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-sm outline-none"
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
              대본 만들기 →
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
                    onClick={() => handleTrash(p.project_id)}
                    className="p-1.5 rounded-lg text-[var(--color-text-muted)] hover:text-[var(--color-status-fail)] hover:bg-[var(--color-bg-elevated)]"
                    title="휴지통으로 이동"
                  >
                    <Trash2 className="w-4 h-4" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
