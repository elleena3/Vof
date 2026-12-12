import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Package, CheckCircle2, Upload } from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv } from "../lib/tauri";
import type { ModelCatalogItem, ModelRole } from "../types/ipc";

const ROLE_LABELS: Record<ModelRole, string> = {
  LlmAnalysis: "1. 책 분석 AI",
  TtsMain: "2. 목소리 AI (본편)",
  TtsAnchor: "2. 목소리 AI (창조)",
  AsrVerifier: "3. 발음 검수 AI",
  SpeakerGuard: "3. 음색 감시 AI",
};

export function ModelHubPage() {
  const { models, setModels, profile, expertMode, showToast } = useAppStore();
  const [roleFilter, setRoleFilter] = useState<string>("ALL");

  const reloadModels = async () => {
    const list = await ipc<ModelCatalogItem[]>("get_model_catalog");
    setModels(list);
  };

  const handleSetDefault = async (m: ModelCatalogItem) => {
    try {
      await ipc("set_default_model", { role: m.role, modelId: m.model_id });
      await reloadModels();
      showToast("pass", `'${m.display_name}'을(를) 기본 모델로 지정했습니다.`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleRegisterCustom = async () => {
    if (!isTauriEnv()) return;
    try {
      const file = await open({
        multiple: false,
        filters: [{ name: "AI 모델", extensions: ["gguf", "onnx"] }],
      });
      if (!file || Array.isArray(file)) return;
      const summary = await ipc<string>("register_custom_model", {
        role: "LlmAnalysis",
        filePath: file,
      });
      showToast("pass", summary);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const filtered =
    roleFilter === "ALL" ? models : models.filter((m) => m.role === roleFilter);

  const compatBadge = (m: ModelCatalogItem) => {
    if (m.compatibility === "Optimal") {
      return (
        <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
          ✓ 쾌적
        </span>
      );
    }
    if (m.compatibility === "Caution") {
      return (
        <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-warn)]/15 text-[var(--color-status-warn)]">
          ▲ 주의
        </span>
      );
    }
    return (
      <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-lock)]/20 text-[var(--color-status-lock)]">
        🔒 사양 부족
      </span>
    );
  };

  return (
    <div className="p-6 max-w-6xl mx-auto space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-extrabold flex items-center gap-2">
            <Package className="w-6 h-6 text-[var(--color-accent-500)]" /> 모델 허브
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            내 PC 환경({profile?.tier_label ?? "진단 중"})에 맞춰 구동 가능한 모델과 CPU/GPU 호환 여부를 자동 판별합니다.
          </p>
        </div>
        <button
          onClick={handleRegisterCustom}
          className="px-3.5 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1.5"
        >
          <Upload className="w-3.5 h-3.5" /> 커스텀 .gguf/.onnx 드라이런 등록
        </button>
      </div>

      {/* 역할 필터 칩 */}
      <div className="flex flex-wrap gap-2">
        {[
          ["ALL", "전체"],
          ["LlmAnalysis", "1. 책 분석 AI"],
          ["TtsMain", "2. 목소리 AI"],
          ["TtsAnchor", "2. 목소리 창조"],
          ["AsrVerifier", "3. 발음 검수"],
          ["SpeakerGuard", "3. 음색 감시"],
        ].map(([k, label]) => (
          <button
            key={k}
            onClick={() => setRoleFilter(k)}
            className={`px-3 py-1.5 rounded-full text-xs font-semibold ${
              roleFilter === k
                ? "bg-[var(--color-accent-500)] text-[#121316]"
                : "bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] text-[var(--color-text-secondary)]"
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {/* 모델 카드 그리드 */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {filtered.map((m) => (
          <div
            key={m.model_id}
            className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex flex-col justify-between gap-3"
          >
            <div className="space-y-2">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <div className="text-[11px] text-[var(--color-text-muted)] font-semibold">
                    {ROLE_LABELS[m.role]} {expertMode ? `· ${m.backend}` : ""}
                  </div>
                  <h3 className="font-bold text-sm mt-0.5">
                    {m.display_name}{" "}
                    {m.is_new && (
                      <span className="ml-1 px-1.5 py-0.5 rounded bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] text-[10px]">
                        ✨ NEW
                      </span>
                    )}
                  </h3>
                </div>
                {compatBadge(m)}
              </div>

              <p className="text-xs text-[var(--color-text-secondary)]">{m.short_guide}</p>

              {m.incompat_reason && (
                <div className="text-[11px] text-[var(--color-status-warn)] bg-[var(--color-status-warn)]/10 px-2.5 py-1.5 rounded-lg">
                  {m.incompat_reason}
                </div>
              )}

              <div className="flex flex-wrap gap-1.5 text-[11px]">
                <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)] font-mono">
                  용량 {m.download_size_gb.toFixed(2)} GB
                </span>
                <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)] font-mono">
                  필요 RAM {m.min_available_ram_gb} GB
                </span>
                <span className="px-2 py-0.5 rounded bg-[var(--color-bg-elevated)]">
                  장치: {m.supported_devices.join(" / ").toUpperCase()}
                </span>
              </div>

              {/* 3축 미니 게이지 */}
              <div className="grid grid-cols-3 gap-2 text-[11px] pt-1">
                <div>속도: {"●".repeat(m.scores.speed)}{"○".repeat(5 - m.scores.speed)}</div>
                <div>품질: {"●".repeat(m.scores.quality)}{"○".repeat(5 - m.scores.quality)}</div>
                <div>부담: {"●".repeat(m.scores.ram_burden)}{"○".repeat(5 - m.scores.ram_burden)}</div>
              </div>
            </div>

            <div className="flex items-center justify-between pt-2 border-t border-[var(--color-border-subtle)]">
              <div className="flex flex-wrap gap-1">
                {m.tags.slice(0, 3).map((t) => (
                  <span
                    key={t}
                    className="text-[10px] px-2 py-0.5 rounded-full bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]"
                  >
                    #{t}
                  </span>
                ))}
              </div>
              {m.install_state.kind === "Installed" ? (
                <button
                  onClick={() => handleSetDefault(m)}
                  className={`px-3 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 ${
                    m.install_state.is_default
                      ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]"
                      : "bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)]"
                  }`}
                >
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  {m.install_state.is_default ? "기본 사용 중" : "기본으로 쓰기"}
                </button>
              ) : (
                <button
                  onClick={() => handleSetDefault(m)}
                  className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold"
                >
                  선택 · 준비
                </button>
              )}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
