import { useEffect } from "react";
import { X } from "lucide-react";
import { TitleBar } from "./components/TitleBar";
import { SidebarRail } from "./components/SidebarRail";
import { MiniPlayer } from "./components/MiniPlayer";
import { DashboardPage } from "./pages/DashboardPage";
import { WizardPage } from "./pages/WizardPage";
import { ModelHubPage } from "./pages/ModelHubPage";
import {
  BenchLabPage,
  DoctorPage,
  SettingsPage,
  VoiceLibraryPage,
} from "./pages/BenchDoctorSettingsPages";
import { useAppStore } from "./stores/appStore";
import { ipc, isTauriEnv, subscribeAppEvents } from "./lib/tauri";
import type {
  AppUpdateInfo,
  EngineAutoInstallReport,
  ModelCatalogItem,
  ProjectSummary,
  SystemProfile,
} from "./types/ipc";

export function App() {
  const {
    tab,
    toast,
    clearToast,
    setProfile,
    setProjects,
    setModels,
    setAutoInstallEngines,
    setEngineAutoStatus,
    setUpdateInfo,
    setUpdateDownloadProgress,
    setHeartbeat,
    setBuildProgress,
    setDownloadProgress,
    setActiveStageNotice,
    showToast,
  } = useAppStore();

  useEffect(() => {
    if (!isTauriEnv()) return;
    let unlisten: (() => void) | undefined;

    (async () => {
      try {
        const [prof, projs, catalog, autoEng] = await Promise.all([
          ipc<SystemProfile>("get_hardware_profile"),
          ipc<ProjectSummary[]>("list_projects"),
          ipc<ModelCatalogItem[]>("get_model_catalog"),
          ipc<boolean>("get_auto_install_engines_setting").catch(() => true),
        ]);
        setProfile(prof);
        setProjects(projs);
        setModels(catalog);
        setAutoInstallEngines(autoEng);
      } catch (e) {
        showToast("warn", String(e));
      }

      unlisten = await subscribeAppEvents((ev) => {
        if (ev.kind === "SystemHeartbeat") {
          setHeartbeat(ev.available_ram_gb, ev.battery_pct, ev.on_ac);
        } else if (ev.kind === "UpdateDownloadProgress") {
          setUpdateDownloadProgress({
            downloadedBytes: ev.downloaded_bytes,
            totalBytes: ev.total_bytes,
          });
        } else if (ev.kind === "ModelDownloadProgress") {
          if (ev.stage === "completed") {
            setDownloadProgress(ev.model_id, null);
            ipc<ModelCatalogItem[]>("get_model_catalog")
              .then(setModels)
              .catch(() => {});
          } else {
            setDownloadProgress(ev.model_id, {
              downloadedBytes: ev.downloaded_bytes,
              totalBytes: ev.total_bytes,
              speedMbps: ev.speed_mbps,
              stage: ev.stage,
            });
          }
        } else if (ev.kind === "StageSwitched") {
          const label =
            ev.stage === "llm_analysis"
              ? `책 분석·번역 AI 가동 중 (${ev.model_id})`
              : ev.stage === "pdf_vision"
              ? `PDF 정밀 비전 변환 AI 가동 중 (${ev.model_id})`
              : ev.stage === "tts_synthesis"
              ? `목소리 AI 가동 중 (${ev.model_id})`
              : ev.stage === "asr_verify"
              ? `발음 검수 AI 가동 중 (${ev.model_id})`
              : `${ev.stage} (${ev.model_id})`;
          setActiveStageNotice(label);
        } else if (ev.kind === "PdfVisionProgress") {
          if (ev.phase === "completed") {
            setActiveStageNotice(null);
          } else {
            setActiveStageNotice(
              `PDF 정밀 변환 중 (${ev.model_id}): ${ev.current_page} / ${ev.total_pages}페이지 처리 중...`
            );
          }
        } else if (ev.kind === "LlmPrefillHeartbeat") {
          if (ev.phase === "completed") {
            setActiveStageNotice(null);
          } else if (ev.phase.startsWith("translating_")) {
            const langCode = ev.phase.replace("translating_", "").toUpperCase();
            setActiveStageNotice(
              `${ev.chapter_idx}장 AI 화자 분석 및 ${langCode} 번역 중... (${ev.elapsed_sec}초 경과)`
            );
          } else {
            setActiveStageNotice(
              `${ev.chapter_idx}장 AI 대본 분석 중... (${ev.elapsed_sec}초 경과)`
            );
          }
        } else if (ev.kind === "ChunkProgress") {
          setBuildProgress({
            completed: ev.completed,
            total: ev.total,
            currentId: ev.current_chunk_id,
            etaSec: ev.eta_sec,
          });
        } else if (ev.kind === "BatteryAutoPaused") {
          showToast(
            "warn",
            `배터리 ${ev.battery_pct}% 이하 도달로 안전 체크포인트 저장 후 일시정지했습니다.`
          );
        } else if (ev.kind === "ComputeFallbackToCpu") {
          showToast(
            "warn",
            `GPU 메모리 부족 또는 드라이버 문제로 CPU 안전 모드로 자동 전환했습니다: ${ev.reason}`
          );
        }
      });

      // 백그라운드 GitHub Releases 최신 버전 확인 (새 버전 있을 때만 알림)
      ipc<AppUpdateInfo>("check_app_update_manual")
        .then((info) => {
          setUpdateInfo(info);
          if (info.status === "UpdateAvailable" && info.latest_version) {
            showToast(
              "info",
              `새 버전 VoxForge v${info.latest_version} 업데이트가 출시되었습니다! [설정]에서 1클릭 업데이트할 수 있습니다.`
            );
          }
        })
        .catch(() => {});

      // 내 PC 사양에 맞는 필수 엔진(GPU 가속팩 / 구형 CPU 호환팩) 백그라운드 자동 설치
      ipc<EngineAutoInstallReport>("ensure_recommended_engine_packs")
        .then((report) => {
          setEngineAutoStatus(report);
          if (report.newly_installed_packs.length > 0) {
            showToast("pass", report.summary_message);
          } else if (report.failed_packs.length > 0) {
            showToast("warn", report.summary_message);
          }
        })
        .catch(() => {});
    })();

    // 한글 IME 조합 중 단축키 오작동 방지 가드 + Esc로 알림 닫기
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {
        useAppStore.getState().clearToast();
      }
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      if (unlisten) unlisten();
    };
  }, [
    setActiveStageNotice,
    setAutoInstallEngines,
    setBuildProgress,
    setDownloadProgress,
    setEngineAutoStatus,
    setHeartbeat,
    setModels,
    setProfile,
    setProjects,
    setUpdateDownloadProgress,
    setUpdateInfo,
    showToast,
  ]);

  useEffect(() => {
    if (!toast) return;
    if (toast.kind === "error") return;
    const ms = toast.kind === "warn" ? 8000 : 4500;
    const timer = window.setTimeout(() => clearToast(), ms);
    return () => window.clearTimeout(timer);
  }, [toast, clearToast]);

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-[var(--color-bg-canvas)] text-[var(--color-text-primary)]">
      <TitleBar />
      <div className="flex flex-1 min-h-0 overflow-hidden">
        <SidebarRail />
        <div className="flex-1 min-w-0 flex flex-col min-h-0 overflow-hidden">
          {toast && (
            <div className="shrink-0 px-5 py-2 bg-[var(--color-bg-canvas)] border-b border-[var(--color-border-subtle)]">
              <div
                role="status"
                className={`px-3.5 py-2.5 rounded-xl text-xs font-semibold border border-l-4 shadow-md flex items-start justify-between gap-3 bg-[var(--color-bg-elevated)] text-[var(--color-text-primary)] ${
                  toast.kind === "error"
                    ? "border-[var(--color-status-fail)]/40 border-l-[var(--color-status-fail)]"
                    : toast.kind === "warn"
                    ? "border-[var(--color-status-warn)]/40 border-l-[var(--color-status-warn)]"
                    : toast.kind === "pass"
                    ? "border-[var(--color-status-pass)]/40 border-l-[var(--color-status-pass)]"
                    : "border-[var(--color-status-info)]/40 border-l-[var(--color-status-info)]"
                }`}
              >
                <div className="flex items-start gap-2.5 min-w-0 flex-1">
                  <span
                    className={`px-1.5 py-0.5 rounded text-[10px] font-bold shrink-0 mt-0.5 ${
                      toast.kind === "error"
                        ? "bg-[var(--color-status-fail)] text-white"
                        : toast.kind === "warn"
                        ? "bg-[var(--color-status-warn)] text-[#121316]"
                        : toast.kind === "pass"
                        ? "bg-[var(--color-status-pass)] text-[#121316]"
                        : "bg-[var(--color-status-info)] text-[#121316]"
                    }`}
                  >
                    {toast.kind === "error"
                      ? "오류"
                      : toast.kind === "warn"
                      ? "주의"
                      : toast.kind === "pass"
                      ? "완료"
                      : "안내"}
                  </span>
                  <span className="min-w-0 flex-1 break-words whitespace-pre-line leading-relaxed">
                    {toast.message}
                  </span>
                </div>
                <button
                  onClick={clearToast}
                  className="px-2 py-1 rounded-lg bg-[var(--color-bg-surface)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-subtle)] text-[11px] font-semibold flex items-center gap-1 shrink-0"
                  title="알림 닫기"
                >
                  <X className="w-3.5 h-3.5" /> 닫기
                </button>
              </div>
            </div>
          )}

          <main
            className={`flex-1 min-w-0 min-h-0 relative ${
              tab === "wizard" ? "overflow-hidden" : "overflow-y-auto"
            }`}
          >
            {tab === "dashboard" && <DashboardPage />}
            {tab === "wizard" && <WizardPage />}
            {tab === "models" && <ModelHubPage />}
            {tab === "bench" && <BenchLabPage />}
            {tab === "voices" && <VoiceLibraryPage />}
            {tab === "doctor" && <DoctorPage />}
            {tab === "settings" && <SettingsPage />}
          </main>
        </div>
      </div>
      <MiniPlayer />
    </div>
  );
}

export default App;
