import { create } from "zustand";
import type {
  AppUpdateInfo,
  ComputeDevicePolicy,
  CpuNoiseMode,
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

interface AppStore {
  tab: NavTab;
  wizardStep: 1 | 2 | 3 | 4 | 5;
  theme: "dark" | "light";
  fontScale: FontScaleMode;
  expertMode: boolean;
  computePolicy: ComputeDevicePolicy;
  noiseMode: CpuNoiseMode;
  profile: SystemProfile | null;
  liveAvailableRamGb: number | null;
  batteryPct: number | null;
  onAcPower: boolean;
  updateInfo: AppUpdateInfo | null;
  projects: ProjectSummary[];
  activeProject: ProjectDetailsDto | null;
  activeChapterIdx: number;
  chunks: StudioChunkDto[];
  models: ModelCatalogItem[];
  buildProgress: { completed: number; total: number; currentId: string; etaSec: number } | null;
  nowPlaying: { url: string; label: string; chunkId?: string } | null;
  karaokeOpen: boolean;
  toast: { kind: "info" | "warn" | "error" | "pass"; message: string } | null;

  setTab: (tab: NavTab) => void;
  setWizardStep: (step: 1 | 2 | 3 | 4 | 5) => void;
  toggleTheme: () => void;
  setFontScale: (scale: FontScaleMode) => void;
  toggleExpertMode: () => void;
  setComputePolicy: (p: ComputeDevicePolicy) => void;
  setNoiseMode: (m: CpuNoiseMode) => void;
  setProfile: (p: SystemProfile) => void;
  setHeartbeat: (ram: number, bat: number | null, ac: boolean) => void;
  setUpdateInfo: (info: AppUpdateInfo | null) => void;
  setProjects: (list: ProjectSummary[]) => void;
  setActiveProject: (d: ProjectDetailsDto | null) => void;
  setActiveChapterIdx: (idx: number) => void;
  setChunks: (list: StudioChunkDto[]) => void;
  setModels: (list: ModelCatalogItem[]) => void;
  setBuildProgress: (p: AppStore["buildProgress"]) => void;
  setNowPlaying: (p: AppStore["nowPlaying"]) => void;
  setKaraokeOpen: (open: boolean) => void;
  showToast: (kind: "info" | "warn" | "error" | "pass", message: string) => void;
}

export const useAppStore = create<AppStore>((set) => ({
  tab: "dashboard",
  wizardStep: 1,
  theme: "dark",
  fontScale: "normal",
  expertMode: false,
  computePolicy: "Auto",
  noiseMode: "Balanced",
  profile: null,
  liveAvailableRamGb: null,
  batteryPct: null,
  onAcPower: true,
  updateInfo: null,
  projects: [],
  activeProject: null,
  activeChapterIdx: 1,
  chunks: [],
  models: [],
  buildProgress: null,
  nowPlaying: null,
  karaokeOpen: false,
  toast: null,

  setTab: (tab) => set({ tab }),
  setWizardStep: (wizardStep) => set({ wizardStep }),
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
  setProfile: (profile) =>
    set({
      profile,
      liveAvailableRamGb: profile.available_ram_gb,
      computePolicy: profile.recommended_policy,
    }),
  setHeartbeat: (liveAvailableRamGb, batteryPct, onAcPower) =>
    set({ liveAvailableRamGb, batteryPct, onAcPower }),
  setUpdateInfo: (updateInfo) => set({ updateInfo }),
  setProjects: (projects) => set({ projects }),
  setActiveProject: (activeProject) => set({ activeProject }),
  setActiveChapterIdx: (activeChapterIdx) => set({ activeChapterIdx }),
  setChunks: (chunks) => set({ chunks }),
  setModels: (models) => set({ models }),
  setBuildProgress: (buildProgress) => set({ buildProgress }),
  setNowPlaying: (nowPlaying) => set({ nowPlaying }),
  setKaraokeOpen: (karaokeOpen) => set({ karaokeOpen }),
  showToast: (kind, message) => set({ toast: { kind, message } }),
}));
