import {
  BookOpen,
  Sparkles,
  Users,
  Package,
  FlaskConical,
  Stethoscope,
  Settings,
  Microscope,
  Cpu,
} from "lucide-react";
import { useAppStore, NavTab } from "../stores/appStore";

const NAV_ITEMS: Array<{ id: NavTab; label: string; icon: typeof BookOpen }> = [
  { id: "dashboard", label: "내 책장", icon: BookOpen },
  { id: "wizard", label: "오디오북 만들기", icon: Sparkles },
  { id: "voices", label: "성우 보관함", icon: Users },
  { id: "models", label: "모델 허브", icon: Package },
  { id: "bench", label: "모델 비교실", icon: FlaskConical },
  { id: "doctor", label: "자가 진단 닥터", icon: Stethoscope },
];

export function SidebarRail() {
  const { tab, setTab, expertMode, toggleExpertMode, profile } = useAppStore();

  return (
    <aside className="w-52 shrink-0 flex flex-col justify-between bg-[var(--color-bg-surface)] border-r border-[var(--color-border-subtle)] p-2.5">
      <nav className="flex flex-col gap-1">
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const active = tab === item.id;
          return (
            <button
              key={item.id}
              onClick={() => setTab(item.id)}
              className={`flex items-center gap-2.5 px-3 py-2 rounded-lg text-sm font-medium transition text-left ${
                active
                  ? "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] border border-[var(--color-accent-500)]/40"
                  : "text-[var(--color-text-secondary)] hover:bg-[var(--color-bg-elevated)] hover:text-[var(--color-text-primary)]"
              }`}
            >
              <Icon className="w-4 h-4 shrink-0" />
              <span className="truncate">{item.label}</span>
            </button>
          );
        })}
      </nav>

      <div className="flex flex-col gap-2 pt-3 border-t border-[var(--color-border-subtle)]">
        <button
          onClick={() => setTab("settings")}
          className={`flex items-center gap-2.5 px-3 py-2 rounded-lg text-sm font-medium text-left ${
            tab === "settings"
              ? "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)]"
              : "text-[var(--color-text-secondary)] hover:bg-[var(--color-bg-elevated)]"
          }`}
        >
          <Settings className="w-4 h-4 shrink-0" />
          <span>설정 · 업데이트</span>
        </button>

        <button
          onClick={toggleExpertMode}
          className={`flex items-center justify-between px-3 py-2 rounded-lg text-xs font-semibold border ${
            expertMode
              ? "bg-[var(--color-status-info)]/15 border-[var(--color-status-info)]/40 text-[var(--color-status-info)]"
              : "bg-[var(--color-bg-elevated)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
          }`}
        >
          <span className="flex items-center gap-1.5">
            <Microscope className="w-3.5 h-3.5" /> 전문가 모드
          </span>
          <span>{expertMode ? "ON" : "OFF"}</span>
        </button>

        {/* 적응형 PC 티어 요약 카드 */}
        <button
          onClick={() => setTab("doctor")}
          className="p-2.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-left hover:border-[var(--color-accent-500)]/50 transition"
        >
          <div className="flex items-center gap-1.5 text-xs font-bold text-[var(--color-text-primary)]">
            <Cpu className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
            <span>{profile ? profile.tier_label : "PC 진단 중..."}</span>
          </div>
          {profile && (
            <div className="mt-1 text-[11px] text-[var(--color-text-secondary)] leading-snug">
              <div>
                {profile.gpu.name
                  ? `GPU: ${profile.gpu.vram_gb.toFixed(0)}GB · `
                  : "CPU 전용 · "}
                {profile.physical_cores}코어
              </div>
              {expertMode && (
                <div className="font-mono text-[10px] text-[var(--color-text-muted)]">
                  {profile.tier} · {profile.active_device} · {profile.pipeline_mode}
                </div>
              )}
            </div>
          )}
        </button>
      </div>
    </aside>
  );
}
