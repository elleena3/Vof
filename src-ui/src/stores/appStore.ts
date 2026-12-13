import { create } from "zustand";
import type {
  AppUpdateInfo,
  ComputeDevicePolicy,
  CpuNoiseMode,
  EngineAutoInstallReport,
  ModelCatalogItem,
  ProjectDetailsDto,
  ProjectSummary,
  StudioChunkDto,
  SystemProfile,
} from "../types/ipc";

export type NavTab =
  | "onboarding"
  | "dashboard"
  | "wizard"
  | "voices"
  | "models"
  | "bench"
  | "doctor"
  | "settings";

export type FontScaleMode = "normal" | "large" | "xlarge";

export interface DownloadLiveProgress {
  downloadedBytes: number;
  totalBytes: number;
  speedMbps: number;
  stage: string;
}

interface AppStore {
  tab: NavTab;
  wizardStep: 1 | 2 | 3 | 4 | 5;
  theme: "dark" | "light";
  fontScale: FontScaleMode;
  expertMode: boolean;
  computePolicy: ComputeDevicePolicy;
  noiseMode: CpuNoiseMode;
  autoInstallEngines: boolean;
  engineAutoStatus: EngineAutoInstallReport | null;
  profile: SystemProfile | null;
  liveAvailableRamGb: number | null;
  batteryPct: number | null;
  onAcPower: boolean;
  updateInfo: AppUpdateInfo | null;
  updateDownloadProgress: { downloadedBytes: number; totalBytes: number } | null;
  projects: ProjectSummary[];
  activeProject: ProjectDetailsDto | null;
  activeChapterIdx: number;
  chunks: StudioChunkDto[];
  models: ModelCatalogItem[];
  downloadProgress: Record<string, DownloadLiveProgress>;
  activeStageNotice: string | null;
  buildProgress: { completed: number; total: number; currentId: string; etaSec: number } | null;
  nowPlaying: { url: string; label: string; chunkId?: string } | null;
  karaokeOpen: boolean;
  pendingPdfComparePath: string | null;
  toast: { kind: "info" | "warn" | "error" | "pass"; message: string } | null;

  setTab: (tab: NavTab) => void;
  setWizardStep: (step: 1 | 2 | 3 | 4 | 5) => void;
  toggleTheme: () => void;
  setFontScale: (scale: FontScaleMode) => void;
  toggleExpertMode: () => void;
  setComputePolicy: (p: ComputeDevicePolicy) => void;
  setNoiseMode: (m: CpuNoiseMode) => void;
  setAutoInstallEngines: (enabled: boolean) => void;
  setEngineAutoStatus: (report: EngineAutoInstallReport | null) => void;
  setProfile: (p: SystemProfile) => void;
  setHeartbeat: (ram: number, bat: number | null, ac: boolean) => void;
  setUpdateInfo: (info: AppUpdateInfo | null) => void;
  setUpdateDownloadProgress: (p: { downloadedBytes: number; totalBytes: number } | null) => void;
  setProjects: (list: ProjectSummary[]) => void;
  setActiveProject: (d: ProjectDetailsDto | null) => void;
  setActiveChapterIdx: (idx: number) => void;
  setChunks: (list: StudioChunkDto[]) => void;
  setModels: (list: ModelCatalogItem[]) => void;
  setDownloadProgress: (modelId: string, prog: DownloadLiveProgress | null) => void;
  setActiveStageNotice: (msg: string | null) => void;
  setBuildProgress: (p: AppStore["buildProgress"]) => void;
  setNowPlaying: (p: AppStore["nowPlaying"]) => void;
  setKaraokeOpen: (open: boolean) => void;
  setPendingPdfComparePath: (path: string | null) => void;
  showToast: (kind: "info" | "warn" | "error" | "pass", message: string) => void;
  clearToast: () => void;
}

export const useAppStore = create<AppStore>((set) => ({
  tab: "dashboard",
  wizardStep: 1,
  theme: "dark",
  fontScale: "normal",
  expertMode: false,
  computePolicy: "Auto",
  noiseMode: "Balanced",
  autoInstallEngines: true,
  engineAutoStatus: null,
  profile: null,
  liveAvailableRamGb: null,
  batteryPct: null,
  onAcPower: true,
  updateInfo: null,
  updateDownloadProgress: null,
  projects: [],
  activeProject: null,
  activeChapterIdx: 1,
  chunks: [],
  models: [],
  downloadProgress: {},
  activeStageNotice: null,
  buildProgress: null,
  nowPlaying: null,
  karaokeOpen: false,
  pendingPdfComparePath: null,
  toast: null,

  setTab: (tab) => set((s) => (s.tab === tab ? {} : { tab, toast: null })),
  setWizardStep: (wizardStep) =>
    set((s) => (s.wizardStep === wizardStep ? {} : { wizardStep, toast: null })),
  toggleTheme: () =>
    set((s) => {
      const next = s.theme === "dark" ? "light" : "dark";
      document.documentElement.setAttribute("data-theme", next);
      return { theme: next };
    }),
  setFontScale: (fontScale) => {
    document.documentElement.setAttribute("data-font-scale", fontScale);
    set({ fontScale });
  },
  toggleExpertMode: () => set((s) => ({ expertMode: !s.expertMode })),
  setComputePolicy: (computePolicy) => set({ computePolicy }),
  setNoiseMode: (noiseMode) => set({ noiseMode }),
  setAutoInstallEngines: (autoInstallEngines) => set({ autoInstallEngines }),
  setEngineAutoStatus: (engineAutoStatus) => set({ engineAutoStatus }),
  setProfile: (profile) =>
    set({
      profile,
      liveAvailableRamGb: profile.available_ram_gb,
      computePolicy: profile.recommended_policy,
    }),
  setHeartbeat: (liveAvailableRamGb, batteryPct, onAcPower) =>
    set({ liveAvailableRamGb, batteryPct, onAcPower }),
  setUpdateInfo: (updateInfo) => set({ updateInfo }),
  setUpdateDownloadProgress: (updateDownloadProgress) => set({ updateDownloadProgress }),
  setProjects: (projects) => set({ projects }),
  setActiveProject: (activeProject) => set({ activeProject }),
  setActiveChapterIdx: (activeChapterIdx) => set({ activeChapterIdx }),
  setChunks: (chunks) => set({ chunks }),
  setModels: (models) => set({ models }),
  setDownloadProgress: (modelId, prog) =>
    set((s) => {
      const next = { ...s.downloadProgress };
      if (!prog) {
        delete next[modelId];
      } else {
        next[modelId] = prog;
      }
      return { downloadProgress: next };
    }),
  setActiveStageNotice: (activeStageNotice) => set({ activeStageNotice }),
  setBuildProgress: (buildProgress) => set({ buildProgress }),
  setNowPlaying: (nowPlaying) => set({ nowPlaying }),
  setKaraokeOpen: (karaokeOpen) => set({ karaokeOpen }),
  setPendingPdfComparePath: (pendingPdfComparePath) => set({ pendingPdfComparePath }),
  showToast: (kind, message) => set({ toast: { kind, message } }),
  clearToast: () => set({ toast: null }),
}));
