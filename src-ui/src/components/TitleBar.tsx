import { Minus, Square, X, RefreshCw, Cpu, Zap, Volume2, Bell } from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, windowControls } from "../lib/tauri";
import type { AppUpdateInfo, ComputeDevicePolicy, CpuNoiseMode } from "../types/ipc";

export function TitleBar() {
  const {
    activeProject,
    profile,
    liveAvailableRamGb,
    computePolicy,
    noiseMode,
    updateInfo,
    setComputePolicy,
    setNoiseMode,
    setUpdateInfo,
    setTab,
    showToast,
  } = useAppStore();

  const ram = liveAvailableRamGb ?? profile?.available_ram_gb ?? 0;
  const ramStatus =
    ram >= 12 ? { icon: "✓", cls: "text-[var(--color-status-pass)]" } : ram >= 6 ? { icon: "▲", cls: "text-[var(--color-status-warn)]" } : { icon: "✕", cls: "text-[var(--color-status-fail)]" };

  const onPolicyChange = async (policy: ComputeDevicePolicy) => {
    setComputePolicy(policy);
    try {
      await ipc("set_compute_device_policy", { policy });
      showToast("pass", `연산 모드를 '${policy}'로 변경했습니다.`);
    } catch {
      // 브라우저 프리뷰 모드 무시
    }
  };

  const onNoiseChange = async (mode: CpuNoiseMode) => {
    setNoiseMode(mode);
    try {
      await ipc("set_cpu_noise_mode", { mode });
    } catch {
      // ignore
    }
  };

  const onCheckUpdate = async () => {
    try {
      const info = await ipc<AppUpdateInfo>("check_app_update_manual");
      setUpdateInfo(info);
      if (info.status === "UpToDate") {
        showToast("pass", `최신 버전입니다 (v${info.current_version})`);
      } else if (info.status === "UpdateAvailable") {
        showToast("info", `새 버전 v${info.latest_version}이 있습니다!`);
      } else if (info.status === "LocalBuildUnconfigured") {
        showToast("info", `현재 v${info.current_version} (로컬/미연결 빌드)`);
      } else {
        showToast("warn", info.release_notes ?? "업데이트 확인 중 오프라인 상태입니다.");
      }
    } catch (e) {
      showToast("warn", String(e));
    }
  };

  return (
    <header
      data-tauri-drag-region
      className="h-10 min-h-10 px-3 flex items-center justify-between bg-[var(--color-bg-surface)] border-b border-[var(--color-border-subtle)] text-xs"
    >
      <div data-tauri-drag-region className="flex items-center gap-2.5 min-w-0">
        <span className="inline-flex items-center justify-center w-6 h-6 rounded-md bg-[var(--color-accent-500)] text-[#121316] font-extrabold text-[11px]">
          VF
        </span>
        <span className="font-bold tracking-tight">VoxForge</span>
        {activeProject && (
          <span className="text-[var(--color-text-secondary)] truncate max-w-60">
            | {activeProject.summary.title}
          </span>
        )}
      </div>

      <div className="flex items-center gap-2">
        {updateInfo?.status === "UpdateAvailable" && (
          <button
            onClick={() => setTab("settings")}
            className="flex items-center gap-1 px-2 py-1 rounded-full bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] font-semibold hover:opacity-90"
          >
            <Bell className="w-3.5 h-3.5" /> v{updateInfo.latest_version} 업데이트
          </button>
        )}

        {/* 가변 연산 모드 선택 (저사양 CPU-only <-> GPU 자동 가속) */}
        <label className="flex items-center gap-1 px-2 py-1 rounded-full bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)]">
          {computePolicy === "CpuOnly" ? (
            <Cpu className="w-3.5 h-3.5 text-[var(--color-status-info)]" />
          ) : (
            <Zap className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
          )}
          <select
            aria-label="연산 장치 모드"
            value={computePolicy}
            onChange={(e) => onPolicyChange(e.target.value as ComputeDevicePolicy)}
            className="bg-transparent text-[var(--color-text-primary)] outline-none cursor-pointer"
          >
            <option value="Auto" className="bg-[#1A1C21]">자동 맞춤 (GPU/CPU)</option>
            <option value="CpuOnly" className="bg-[#1A1C21]">CPU 전용 (저사양·안정)</option>
            <option value="Vulkan" className="bg-[#1A1C21]">Vulkan GPU 가속</option>
            <option value="Cuda" className="bg-[#1A1C21]">NVIDIA CUDA 가속</option>
          </select>
        </label>

        {/* CPU 소음 3단 모드 */}
        <label className="flex items-center gap-1 px-2 py-1 rounded-full bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)]">
          <Volume2 className="w-3.5 h-3.5 text-[var(--color-text-secondary)]" />
          <select
            aria-label="CPU 소음 모드"
            value={noiseMode}
            onChange={(e) => onNoiseChange(e.target.value as CpuNoiseMode)}
            className="bg-transparent text-[var(--color-text-primary)] outline-none cursor-pointer"
          >
            <option value="Quiet" className="bg-[#1A1C21]">조용 (50%)</option>
            <option value="Balanced" className="bg-[#1A1C21]">보통 (권장)</option>
            <option value="Max" className="bg-[#1A1C21]">최대 속도</option>
          </select>
        </label>

        {/* 가용 RAM 신호등 (색약 보호: 도형 + 텍스트 병기) */}
        <span
          className={`px-2 py-1 rounded-full bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] font-mono ${ramStatus.cls}`}
          title="현재 즉시 사용 가능한 시스템 RAM"
        >
          {ramStatus.icon} 여유 {ram.toFixed(1)}GB
        </span>

        {/* 빠른 수동 업데이트 확인 */}
        <button
          onClick={onCheckUpdate}
          title="지금 업데이트 확인"
          className="p-1.5 rounded-md hover:bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]"
        >
          <RefreshCw className="w-3.5 h-3.5" />
        </button>

        {/* Windows 창 제어 버튼 */}
        <div className="flex items-center ml-1 border-l border-[var(--color-border-subtle)] pl-1">
          <button
            onClick={() => windowControls.minimize()}
            className="p-1.5 hover:bg-[var(--color-bg-elevated)] rounded"
            title="최소화"
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <button
            onClick={() => windowControls.toggleMaximize()}
            className="p-1.5 hover:bg-[var(--color-bg-elevated)] rounded"
            title="최대화/복원"
          >
            <Square className="w-3 h-3" />
          </button>
          <button
            onClick={() => windowControls.close()}
            className="p-1.5 hover:bg-[var(--color-status-fail)] hover:text-white rounded"
            title="닫기"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </header>
  );
}
