import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Package,
  CheckCircle2,
  Upload,
  Download,
  Pause,
  Trash2,
  Cpu,
  Zap,
} from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { ipc, isTauriEnv } from "../lib/tauri";
import type { EnginePackInfo, ModelCatalogItem, ModelRole } from "../types/ipc";

const ROLE_LABELS: Record<ModelRole, string> = {
  LlmAnalysis: "1. 책 분석 AI",
  TtsMain: "2. 목소리 AI (본편)",
  TtsAnchor: "2. 목소리 AI (창조)",
  AsrVerifier: "3. 발음 검수 AI",
  SpeakerGuard: "3. 음색 감시 AI",
};

export function ModelHubPage() {
  const {
    models,
    setModels,
    profile,
    expertMode,
    downloadProgress,
    setDownloadProgress,
    showToast,
  } = useAppStore();
  const [roleFilter, setRoleFilter] = useState<string>("ALL");
  const [packs, setPacks] = useState<EnginePackInfo[]>([]);
  const [showAllPacks, setShowAllPacks] = useState(false);

  const reloadModels = async () => {
    const list = await ipc<ModelCatalogItem[]>("get_model_catalog");
    setModels(list);
  };

  const reloadPacks = async () => {
    if (!isTauriEnv()) return;
    try {
      const list = await ipc<EnginePackInfo[]>("list_engine_packs");
      setPacks(list);
    } catch {
      // ignore in browser preview
    }
  };

  useEffect(() => {
    reloadPacks();
  }, []);

  const handleDownloadModel = async (m: ModelCatalogItem) => {
    try {
      showToast("info", `'${m.display_name}' 이어받기 다운로드를 시작합니다...`);
      const msg = await ipc<string>("download_model", { modelId: m.model_id });
      setDownloadProgress(m.model_id, null);
      await reloadModels();
      showToast("pass", msg);
    } catch (e) {
      setDownloadProgress(m.model_id, null);
      showToast("error", String(e));
    }
  };

  const handlePauseDownload = async (modelId: string) => {
    try {
      await ipc("cancel_model_download", { modelId });
      setDownloadProgress(modelId, null);
      showToast("info", "다운로드를 일시정지했습니다. 다시 누르면 이어서 받습니다.");
    } catch (e) {
      showToast("error", String(e));
    }
  };

  const handleDeleteModel = async (m: ModelCatalogItem) => {
    try {
      const freed = await ipc<number>("delete_model", { modelId: m.model_id });
      await reloadModels();
      showToast(
        "info",
        `'${m.display_name}' 삭제 완료 (${(freed / 1e9).toFixed(2)} GB 확보)`
      );
    } catch (e) {
      showToast("error", String(e));
    }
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

  const handleDownloadPack = async (p: EnginePackInfo) => {
    try {
      showToast("info", `'${p.display_name}' 다운로드 및 설치를 시작합니다...`);
      const msg = await ipc<string>("download_engine_pack", { packId: p.pack_id });
      setDownloadProgress(p.pack_id, null);
      await reloadPacks();
      showToast("pass", msg);
    } catch (e) {
      setDownloadProgress(p.pack_id, null);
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

  const recommendedPacks = packs.filter((p) => {
    if (!profile) return true;
    if (!profile.has_avx2) return p.target_device === "cpu_legacy";
    if (profile.gpu.supports_cuda) return p.target_device === "cuda";
    if (profile.gpu.supports_vulkan) return p.target_device === "vulkan";
    return false;
  });
  const visiblePacks = showAllPacks
    ? packs
    : recommendedPacks.length > 0
    ? recommendedPacks
    : packs.slice(0, 2);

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
            <Package className="w-6 h-6 text-[var(--color-accent-500)]" /> 모델 허브 · 실다운로드 & 가속팩
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            내 PC 환경({profile?.tier_label ?? "진단 중"})에 맞춰 구동 가능한 AI 모델과 GPU/구형 CPU 엔진 팩을 1클릭 이어받기합니다.
          </p>
        </div>
        <button
          onClick={handleRegisterCustom}
          className="px-3.5 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1.5"
        >
          <Upload className="w-3.5 h-3.5" /> 커스텀 .gguf/.onnx 드라이런 등록
        </button>
      </div>

      {/* PC 환경 맞춤 GPU 가속팩 / 구형 CPU 호환팩 섹션 */}
      {packs.length > 0 && (
        <section className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-bold">
              {profile?.gpu.name ? (
                <Zap className="w-4 h-4 text-[var(--color-accent-500)]" />
              ) : (
                <Cpu className="w-4 h-4 text-[var(--color-status-info)]" />
              )}
              <span>
                {!profile?.has_avx2
                  ? "구형 CPU 호환 엔진팩 (non-AVX2 안전 빌드 추천)"
                  : profile?.gpu.name
                  ? `GPU 가속 엔진팩 (${profile.gpu.name} 감지됨 · 기본 CPU 번들도 항상 대기)`
                  : "선택형 엔진 가속팩 (GPU 없음 — 기본 내장 CPU 엔진으로 즉시 동작)"}
              </span>
            </div>
            <button
              onClick={() => setShowAllPacks(!showAllPacks)}
              className="text-xs text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] underline"
            >
              {showAllPacks ? "추천 팩만 보기" : `전체 ${packs.length}종 보기`}
            </button>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            {visiblePacks.map((p) => {
              const live = downloadProgress[p.pack_id];
              const pct =
                live && live.totalBytes > 0
                  ? Math.min(100, Math.round((live.downloadedBytes / live.totalBytes) * 100))
                  : 0;
              return (
                <div
                  key={p.pack_id}
                  className="p-3 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] flex items-center justify-between gap-3"
                >
                  <div className="min-w-0">
                    <div className="text-xs font-bold truncate">{p.display_name}</div>
                    <div className="text-[11px] text-[var(--color-text-secondary)] mt-0.5">
                      {p.description} (약 {p.est_size_mb} MB)
                    </div>
                    {live && (
                      <div className="mt-1.5 text-[11px] font-mono text-[var(--color-accent-500)]">
                        {live.stage === "extracting"
                          ? "격리 폴더에 압축 해제 중..."
                          : `다운로드 중 ${pct}%`}
                      </div>
                    )}
                  </div>
                  {p.installed ? (
                    <span className="px-2.5 py-1 rounded-lg text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)] shrink-0">
                      ✓ 설치됨
                    </span>
                  ) : live ? (
                    <button
                      onClick={() => handlePauseDownload(p.pack_id)}
                      className="px-2.5 py-1.5 rounded-lg bg-[var(--color-status-warn)] text-[#121316] text-xs font-bold shrink-0"
                    >
                      취소
                    </button>
                  ) : (
                    <button
                      onClick={() => handleDownloadPack(p)}
                      className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-xs font-bold shrink-0 flex items-center gap-1"
                    >
                      <Download className="w-3.5 h-3.5" /> 설치
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </section>
      )}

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
        {filtered.map((m) => {
          const live = downloadProgress[m.model_id];
          const pct =
            live && live.totalBytes > 0
              ? Math.min(100, Math.round((live.downloadedBytes / live.totalBytes) * 100))
              : 0;
          const isInstalled = m.install_state.kind === "Installed";
          const isDefault = m.install_state.kind === "Installed" && m.install_state.is_default;
          const isBuiltin = m.download_size_gb === 0;

          return (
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

                <div className="grid grid-cols-3 gap-2 text-[11px] pt-1">
                  <div>
                    속도: {"●".repeat(m.scores.speed)}
                    {"○".repeat(5 - m.scores.speed)}
                  </div>
                  <div>
                    품질: {"●".repeat(m.scores.quality)}
                    {"○".repeat(5 - m.scores.quality)}
                  </div>
                  <div>
                    부담: {"●".repeat(m.scores.ram_burden)}
                    {"○".repeat(5 - m.scores.ram_burden)}
                  </div>
                </div>

                {live && (
                  <div className="pt-1 space-y-1">
                    <div className="flex justify-between text-[11px] font-mono text-[var(--color-accent-500)]">
                      <span>
                        {pct}% ({(live.downloadedBytes / 1e6).toFixed(1)} /{" "}
                        {(live.totalBytes / 1e6).toFixed(1)} MB)
                      </span>
                      <span>{live.speedMbps.toFixed(1)} MB/s</span>
                    </div>
                    <div className="w-full h-2 rounded-full bg-[var(--color-bg-elevated)] overflow-hidden">
                      <div
                        className="h-full bg-[var(--color-accent-500)] transition-all"
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                  </div>
                )}
              </div>

              <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--color-border-subtle)]">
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

                <div className="flex items-center gap-1.5 shrink-0">
                  {live ? (
                    <button
                      onClick={() => handlePauseDownload(m.model_id)}
                      className="px-3 py-1.5 rounded-lg bg-[var(--color-status-warn)] text-[#121316] text-xs font-bold flex items-center gap-1"
                    >
                      <Pause className="w-3.5 h-3.5" /> 일시정지
                    </button>
                  ) : isInstalled ? (
                    <>
                      <button
                        onClick={() => handleSetDefault(m)}
                        className={`px-3 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 ${
                          isDefault
                            ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]"
                            : "bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)]"
                        }`}
                      >
                        <CheckCircle2 className="w-3.5 h-3.5" />
                        {isDefault ? "기본 사용 중" : "기본 지정"}
                      </button>
                      {!isBuiltin && (
                        <button
                          onClick={() => handleDeleteModel(m)}
                          className="p-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-[var(--color-text-muted)] hover:text-[var(--color-status-fail)]"
                          title="모델 파일 삭제"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </>
                  ) : (
                    <button
                      disabled={m.compatibility === "Incompatible"}
                      onClick={() => handleDownloadModel(m)}
                      className={`px-3 py-1.5 rounded-lg text-xs font-bold flex items-center gap-1 ${
                        m.compatibility === "Incompatible"
                          ? "bg-[var(--color-bg-elevated)] text-[var(--color-text-muted)] cursor-not-allowed"
                          : "bg-[var(--color-accent-500)] text-[#121316]"
                      }`}
                    >
                      <Download className="w-3.5 h-3.5" /> 다운로드
                    </button>
                  )}
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
