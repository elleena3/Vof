import { useEffect } from "react";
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
import type { ModelCatalogItem, ProjectSummary, SystemProfile } from "./types/ipc";

export function App() {
  const {
    tab,
    toast,
    setProfile,
    setProjects,
    setModels,
    setHeartbeat,
    setBuildProgress,
    showToast,
  } = useAppStore();

  useEffect(() => {
    if (!isTauriEnv()) return;
    let unlisten: (() => void) | undefined;

    (async () => {
      try {
        const [prof, projs, catalog] = await Promise.all([
          ipc<SystemProfile>("get_hardware_profile"),
          ipc<ProjectSummary[]>("list_projects"),
          ipc<ModelCatalogItem[]>("get_model_catalog"),
        ]);
        setProfile(prof);
        setProjects(projs);
        setModels(catalog);
      } catch (e) {
        showToast("warn", String(e));
      }

      unlisten = await subscribeAppEvents((ev) => {
        if (ev.kind === "SystemHeartbeat") {
          setHeartbeat(ev.available_ram_gb, ev.battery_pct, ev.on_ac);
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
          showToast("warn", `GPU 메모리 부족으로 CPU 안전 모드로 자동 전환했습니다: ${ev.reason}`);
        }
      });
    })();

    // 한글 IME 조합 중 단축키 오작동 방지 가드
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      if (unlisten) unlisten();
    };
  }, [setBuildProgress, setHeartbeat, setModels, setProfile, setProjects, showToast]);

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-[var(--color-bg-canvas)] text-[var(--color-text-primary)]">
      <TitleBar />
      <div className="flex flex-1 min-h-0 overflow-hidden">
        <SidebarRail />
        <main className="flex-1 min-w-0 overflow-y-auto relative">
          {toast && (
            <div
              className={`sticky top-3 mx-6 z-20 px-4 py-2.5 rounded-xl text-xs font-semibold border shadow-lg ${
                toast.kind === "error"
                  ? "bg-[var(--color-status-fail)]/15 border-[var(--color-status-fail)]/50 text-[var(--color-status-fail)]"
                  : toast.kind === "warn"
                  ? "bg-[var(--color-status-warn)]/15 border-[var(--color-status-warn)]/50 text-[var(--color-status-warn)]"
                  : toast.kind === "pass"
                  ? "bg-[var(--color-status-pass)]/15 border-[var(--color-status-pass)]/50 text-[var(--color-status-pass)]"
                  : "bg-[var(--color-status-info)]/15 border-[var(--color-status-info)]/50 text-[var(--color-status-info)]"
              }`}
            >
              {toast.message}
            </div>
          )}

          {tab === "dashboard" && <DashboardPage />}
          {tab === "wizard" && <WizardPage />}
          {tab === "models" && <ModelHubPage />}
          {tab === "bench" && <BenchLabPage />}
          {tab === "voices" && <VoiceLibraryPage />}
          {tab === "doctor" && <DoctorPage />}
          {tab === "settings" && <SettingsPage />}
        </main>
      </div>
      <MiniPlayer />
    </div>
  );
}

export default App;
