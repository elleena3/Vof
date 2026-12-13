import { useEffect, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import {
  FlaskConical,
  Stethoscope,
  Settings,
  RefreshCw,
  Copy,
  Sun,
  Moon,
  Users,
  Download,
  Play,
  FileDown,
} from "lucide-react";
import { useAppStore, FontScaleMode } from "../stores/appStore";
import { ipc, isTauriEnv, toAssetUrl } from "../lib/tauri";
import type {
  AppUpdateInfo,
  BenchReport,
  ComputeDevicePolicy,
  CpuNoiseMode,
  DoctorReport,
  GlobalVoiceDto,
} from "../types/ipc";

export function BenchLabPage() {
  const { showToast } = useAppStore();
  const [stage, setStage] = useState<"tts" | "llm" | "asr">("tts");
  const [report, setReport] = useState<BenchReport | null>(null);
  const [running, setRunning] = useState(false);

  const runBench = async () => {
    setRunning(true);
    try {
      const models =
        stage === "tts"
          ? ["supertonic3_onnx", "qwen3_06b_base", "qwen3_17b_anchor"]
          : stage === "llm"
          ? ["qwen35_4b_q4", "qwen35_9b_q4", "huihui_gemma4_12b_abliterated"]
          : ["qwen3_asr_06b", "cohere_transcribe2_nano", "qwen3_asr_17b"];
      const rep = await ipc<BenchReport>("run_benchmark", {
        stage,
        modelIds: models,
        customTexts: null,
      });
      setReport(rep);
      showToast("pass", "벤치마크 측정을 완료했습니다! (global.sqlite에 이력 저장됨)");
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setRunning(false);
    }
  };

  const handleExportReport = async (format: "csv" | "md") => {
    if (!report || !isTauriEnv()) return;
    try {
      const dest = await save({
        defaultPath: `${report.report_id}.${format}`,
        filters: [
          {
            name: format === "csv" ? "CSV 파일" : "Markdown 리포트",
            extensions: [format],
          },
        ],
      });
      if (!dest) return;
      await ipc("export_bench_report", { report, format, dest });
      showToast("pass", `벤치마크 리포트 저장 완료: ${dest}`);
    } catch (e) {
      showToast("error", String(e));
    }
  };

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-extrabold flex items-center gap-2">
            <FlaskConical className="w-6 h-6 text-[var(--color-accent-500)]" /> 3단계 통합 모델 비교실
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            Effective RTF · 1차 통과율 · Peak RAM을 내 PC의 설치된 실모델로 직접 측정 비교합니다.
          </p>
        </div>
        <div className="flex items-center gap-2">
          {report && (
            <>
              <button
                onClick={() => handleExportReport("csv")}
                className="px-3 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1"
              >
                <FileDown className="w-3.5 h-3.5" /> CSV
              </button>
              <button
                onClick={() => handleExportReport("md")}
                className="px-3 py-2 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-xs font-semibold flex items-center gap-1"
              >
                <FileDown className="w-3.5 h-3.5" /> Markdown
              </button>
            </>
          )}
          <button
            disabled={running}
            onClick={runBench}
            className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-sm"
          >
            {running ? "측정 중..." : "▶ 비교 테스트 시작"}
          </button>
        </div>
      </div>

      <div className="flex gap-2">
        {(
          [
            ["tts", "🎤 목소리(TTS) 비교"],
            ["llm", "🧠 책 분석(LLM) 비교"],
            ["asr", "👂 발음 검수(ASR) 비교"],
          ] as const
        ).map(([k, label]) => (
          <button
            key={k}
            onClick={() => setStage(k)}
            className={`px-3.5 py-2 rounded-xl text-xs font-bold ${
              stage === k
                ? "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)] border border-[var(--color-accent-500)]/50"
                : "bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]"
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {report && (
        <div className="rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] overflow-x-auto">
          <table className="w-full text-xs text-left">
            <thead className="bg-[var(--color-bg-elevated)] text-[var(--color-text-secondary)]">
              <tr>
                <th className="p-3">모델</th>
                <th className="p-3">장치</th>
                <th className="p-3">Effective RTF</th>
                <th className="p-3">1차 통과율</th>
                <th className="p-3">CER</th>
                <th className="p-3">Peak RAM</th>
                <th className="p-3">10시간 책 예상</th>
              </tr>
            </thead>
            <tbody>
              {report.entries.map((e) => (
                <tr key={e.model_id} className="border-t border-[var(--color-border-subtle)]">
                  <td className="p-3 font-bold">{e.display_name}</td>
                  <td className="p-3 font-mono uppercase">{e.compute_device}</td>
                  <td className="p-3 font-mono">{e.effective_rtf.toFixed(3)}</td>
                  <td className="p-3">{(e.first_pass_rate * 100).toFixed(1)}%</td>
                  <td className="p-3">{(e.cer_score * 100).toFixed(2)}%</td>
                  <td className="p-3 font-mono">{e.peak_ram_mb.toFixed(0)} MB</td>
                  <td className="p-3">약 {e.est_10h_book_minutes}분</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

export function VoiceLibraryPage() {
  const { setNowPlaying } = useAppStore();
  const [voices, setVoices] = useState<GlobalVoiceDto[]>([]);
  useEffect(() => {
    ipc<GlobalVoiceDto[]>("list_global_voices_cmd")
      .then(setVoices)
      .catch(() => {});
  }, []);

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-4">
      <h1 className="text-xl font-extrabold flex items-center gap-2">
        <Users className="w-6 h-6 text-[var(--color-accent-500)]" /> 글로벌 성우 보관함
      </h1>
      {voices.length === 0 ? (
        <div className="p-10 rounded-2xl border border-dashed border-[var(--color-border-strong)] text-center text-sm text-[var(--color-text-secondary)]">
          저장된 공용 캐릭터 목소리가 아직 없습니다. 3단계에서 마음에 드는 목소리를 [성우함 저장]해 여러 책에서 재사용할 수 있습니다.
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {voices.map((v) => (
            <div
              key={v.voice_id}
              className="p-4 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex items-start justify-between gap-3"
            >
              <div>
                <div className="font-bold">{v.display_name}</div>
                <div className="text-xs text-[var(--color-text-secondary)] mt-1">
                  {v.voice_prompt || `${v.gender} · ${v.age_band}`}
                </div>
              </div>
              {v.anchor_wav_path && (
                <button
                  onClick={() =>
                    setNowPlaying({
                      url: toAssetUrl(v.anchor_wav_path) ?? "",
                      label: `${v.display_name} (성우 보관함)`,
                    })
                  }
                  className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1 shrink-0"
                >
                  <Play className="w-3.5 h-3.5 text-[var(--color-accent-500)]" /> 듣기
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function DoctorPage() {
  const { showToast, setProfile } = useAppStore();
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [psCmd, setPsCmd] = useState<string>("");

  const runCheck = async () => {
    try {
      const p = await ipc<import("../types/ipc").SystemProfile>("run_hardware_profile");
      setProfile(p);
      const r = await ipc<DoctorReport>("run_doctor_diagnostics");
      setReport(r);
      const cmd = await ipc<string>("get_defender_exclusion_powershell_cmd");
      setPsCmd(cmd);
      showToast("pass", "7대 환경 + 런타임 전체 점검을 완료했습니다.");
    } catch (e) {
      showToast("error", String(e));
    }
  };

  useEffect(() => {
    runCheck();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const fmtGb = (bytes: number) => `${(bytes / 1e9).toFixed(2)} GB`;

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-5">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-extrabold flex items-center gap-2">
            <Stethoscope className="w-6 h-6 text-[var(--color-accent-500)]" /> 자가 진단 닥터 & 디스크 가계부
          </h1>
          <p className="text-xs text-[var(--color-text-secondary)] mt-1">
            OneDrive 충돌 · Defender 격리 · CPU/RAM/GPU · 격리 ONNX DLL · DB 무결성을 1클릭 점검합니다.
          </p>
        </div>
        <button
          onClick={runCheck}
          className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] font-bold text-xs flex items-center gap-1.5"
        >
          <RefreshCw className="w-3.5 h-3.5" /> 1클릭 전체 점검
        </button>
      </div>

      {report && (
        <>
          <div className="space-y-2.5">
            {report.checks.map((c) => {
              const badge =
                c.status === "Pass"
                  ? "✓ 정상"
                  : c.status === "Warn"
                  ? "▲ 주의"
                  : "✕ 조치 필요";
              const cls =
                c.status === "Pass"
                  ? "text-[var(--color-status-pass)]"
                  : c.status === "Warn"
                  ? "text-[var(--color-status-warn)]"
                  : "text-[var(--color-status-fail)]";
              return (
                <div
                  key={c.id}
                  className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] flex items-start justify-between gap-4"
                >
                  <div>
                    <div className="font-bold text-sm">{c.title}</div>
                    <div className="text-xs text-[var(--color-text-secondary)] mt-0.5">
                      {c.summary}
                    </div>
                  </div>
                  <span className={`text-xs font-bold shrink-0 ${cls}`}>{badge}</span>
                </div>
              );
            })}
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]">
              <div className="text-xs text-[var(--color-text-secondary)]">AI 모델 용량</div>
              <div className="text-lg font-extrabold font-mono mt-1">{fmtGb(report.models_bytes)}</div>
            </div>
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]">
              <div className="text-xs text-[var(--color-text-secondary)]">작업 공간 (임시 WAV 포함)</div>
              <div className="text-lg font-extrabold font-mono mt-1">{fmtGb(report.temp_wav_bytes)}</div>
            </div>
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)]">
              <div className="text-xs text-[var(--color-text-secondary)]">완성 오디오북</div>
              <div className="text-lg font-extrabold font-mono mt-1">{fmtGb(report.output_bytes)}</div>
            </div>
          </div>

          {psCmd && (
            <div className="p-4 rounded-xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-2">
              <div className="text-xs font-bold">
                Windows 보안(Defender) 오탐 시 제외 폴더 등록 PowerShell 명령
              </div>
              <div className="flex items-center gap-2">
                <code className="flex-1 p-2 rounded bg-[var(--color-bg-elevated)] font-mono text-[11px] overflow-x-auto">
                  {psCmd}
                </code>
                <button
                  onClick={() => {
                    navigator.clipboard?.writeText(psCmd);
                    showToast("pass", "PowerShell 명령을 클립보드에 복사했습니다.");
                  }}
                  className="px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1"
                >
                  <Copy className="w-3.5 h-3.5" /> 복사
                </button>
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );
}

export function SettingsPage() {
  const {
    theme,
    toggleTheme,
    fontScale,
    setFontScale,
    computePolicy,
    setComputePolicy,
    noiseMode,
    setNoiseMode,
    autoInstallEngines,
    setAutoInstallEngines,
    setEngineAutoStatus,
    expertMode,
    toggleExpertMode,
    updateInfo,
    setUpdateInfo,
    updateDownloadProgress,
    setUpdateDownloadProgress,
    showToast,
  } = useAppStore();

  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);

  const checkUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const info = await ipc<AppUpdateInfo>("check_app_update_manual");
      setUpdateInfo(info);
      if (info.status === "UpdateAvailable" && info.latest_version) {
        showToast(
          "pass",
          `새 버전 v${info.latest_version} 업데이트가 있습니다! [지금 업데이트]를 눌러 설치하세요.`
        );
      } else if (info.status === "UpToDate") {
        showToast("pass", `이미 최신 버전(v${info.current_version})을 사용 중입니다.`);
      } else if (info.status === "Offline") {
        showToast("warn", "인터넷 연결을 확인해 주세요 (GitHub 업데이트 서버 접속 불가).");
      } else {
        showToast("warn", info.release_notes ?? `업데이트 확인 상태: ${info.status}`);
      }
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    setInstallingUpdate(true);
    setUpdateDownloadProgress({ downloadedBytes: 0, totalBytes: 0 });
    try {
      showToast("info", "최신 Windows 설치 파일을 다운로드하고 있습니다...");
      const msg = await ipc<string>("install_app_update", { deferIfBusy: true });
      showToast("pass", msg);
    } catch (e) {
      showToast("error", String(e));
    } finally {
      setInstallingUpdate(false);
      setUpdateDownloadProgress(null);
    }
  };

  const updatePct =
    updateDownloadProgress && updateDownloadProgress.totalBytes > 0
      ? Math.min(
          100,
          Math.round(
            (updateDownloadProgress.downloadedBytes / updateDownloadProgress.totalBytes) * 100
          )
        )
      : 0;

  return (
    <div className="p-6 max-w-4xl mx-auto space-y-5">
      <h1 className="text-xl font-extrabold flex items-center gap-2">
        <Settings className="w-6 h-6 text-[var(--color-accent-500)]" /> 설정 · 업데이트
      </h1>

      {/* 1. 앱 업데이트 섹션 */}
      <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <div className="font-bold flex items-center gap-2">
              <span>VoxForge-RS v{updateInfo?.current_version ?? "0.4.1"}</span>
              {updateInfo?.status === "UpToDate" && (
                <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]">
                  ✓ 최신 버전
                </span>
              )}
              {updateInfo?.status === "UpdateAvailable" && updateInfo.latest_version && (
                <span className="px-2 py-0.5 rounded-full text-[11px] font-bold bg-[var(--color-accent-soft)] text-[var(--color-accent-500)]">
                  ✨ v{updateInfo.latest_version} 출시됨
                </span>
              )}
            </div>
            <div className="text-xs text-[var(--color-text-secondary)] mt-0.5 whitespace-pre-line">
              {updateInfo?.release_notes ??
                "GitHub Releases(elleena3/Vof)에서 최신 버전을 자동으로 확인하고 1클릭 업데이트합니다."}
            </div>
          </div>
          <div className="flex gap-2">
            <button
              disabled={checkingUpdate || installingUpdate}
              onClick={checkUpdate}
              className="px-3.5 py-2 rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-strong)] text-xs font-bold flex items-center gap-1.5"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdate ? "animate-spin" : ""}`} />
              {checkingUpdate ? "확인 중..." : "지금 업데이트 확인"}
            </button>
            {updateInfo?.status === "UpdateAvailable" && (
              <button
                disabled={installingUpdate}
                onClick={handleInstallUpdate}
                className="px-4 py-2 rounded-xl bg-[var(--color-accent-500)] text-[#121316] text-xs font-extrabold flex items-center gap-1"
              >
                <Download className="w-3.5 h-3.5" />
                {installingUpdate ? "다운로드 중..." : "지금 업데이트"}
              </button>
            )}
          </div>
        </div>

        {installingUpdate && updateDownloadProgress && (
          <div className="space-y-1 pt-2 border-t border-[var(--color-border-subtle)]">
            <div className="flex justify-between text-[11px] font-mono text-[var(--color-accent-500)]">
              <span>최신 설치 파일 다운로드 중...</span>
              <span>
                {updatePct}% ({(updateDownloadProgress.downloadedBytes / 1e6).toFixed(1)} /{" "}
                {(updateDownloadProgress.totalBytes / 1e6).toFixed(1)} MB)
              </span>
            </div>
            <div className="w-full h-2 rounded-full bg-[var(--color-bg-elevated)] overflow-hidden">
              <div
                className="h-full bg-[var(--color-accent-500)] transition-all"
                style={{ width: `${updatePct}%` }}
              />
            </div>
          </div>
        )}
      </section>

      {/* 2. 화면 · 접근성 · 가변 연산 정책 */}
      <section className="p-5 rounded-2xl bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-4">
        <h2 className="font-bold text-sm">화면 및 적응형 연산 운영</h2>
        <div className="flex items-center justify-between text-sm">
          <span>화면 테마</span>
          <button
            onClick={toggleTheme}
            className="px-3.5 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] text-xs font-semibold flex items-center gap-1.5"
          >
            {theme === "dark" ? <Moon className="w-3.5 h-3.5" /> : <Sun className="w-3.5 h-3.5" />}
            {theme === "dark" ? "Warm Dark Studio" : "Paper Light"}
          </button>
        </div>

        <div className="flex items-center justify-between text-sm">
          <span>글자 크기 (저시력 배율)</span>
          <div className="flex gap-1.5">
            {(
              [
                ["normal", "보통 (1.0x)"],
                ["large", "크게 (1.15x)"],
                ["xlarge", "아주 크게 (1.3x)"],
              ] as Array<[FontScaleMode, string]>
            ).map(([k, label]) => (
              <button
                key={k}
                onClick={() => setFontScale(k)}
                className={`px-3 py-1.5 rounded-lg text-xs font-semibold ${
                  fontScale === k
                    ? "bg-[var(--color-accent-500)] text-[#121316]"
                    : "bg-[var(--color-bg-elevated)]"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex items-center justify-between text-sm">
          <div>
            <div>연산 장치 운영 방식</div>
            <div className="text-xs text-[var(--color-text-secondary)]">
              GPU가 없는 저사양 PC는 자동으로 CPU 전용 모드로 동작하며, GPU 메모리 부족 시에도 CPU로 무중단 폴백합니다.
            </div>
          </div>
          <select
            value={computePolicy}
            onChange={async (e) => {
              const policy = e.target.value as ComputeDevicePolicy;
              setComputePolicy(policy);
              await ipc("set_compute_device_policy", { policy }).catch(() => {});
              showToast("info", `연산 장치 정책을 '${policy}'로 저장했습니다.`);
              if (autoInstallEngines && policy !== "CpuOnly") {
                ipc<import("../types/ipc").EngineAutoInstallReport>("ensure_recommended_engine_packs")
                  .then((rep) => {
                    setEngineAutoStatus(rep);
                    if (rep.newly_installed_packs.length > 0) {
                      showToast("pass", rep.summary_message);
                    }
                  })
                  .catch(() => {});
              }
            }}
            className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
          >
            <option value="Auto" className="bg-[#1A1C21]">자동 맞춤 (GPU/CPU 추천)</option>
            <option value="CpuOnly" className="bg-[#1A1C21]">CPU 전용 고정 (저사양·저전력)</option>
            <option value="Vulkan" className="bg-[#1A1C21]">Vulkan GPU 우선</option>
            <option value="Cuda" className="bg-[#1A1C21]">NVIDIA CUDA 우선</option>
          </select>
        </div>

        <div className="flex items-center justify-between text-sm">
          <div>
            <div>⚡ 사양 맞춤 필수 엔진 자동 설치</div>
            <div className="text-xs text-[var(--color-text-secondary)]">
              앱 실행 시 내 PC(NVIDIA CUDA · AMD/Intel Vulkan · 구형 non-AVX2 CPU)에 필요한 엔진 팩을 자동으로 내려받아 설치합니다.
            </div>
          </div>
          <button
            onClick={async () => {
              const next = !autoInstallEngines;
              setAutoInstallEngines(next);
              await ipc("set_auto_install_engines_setting", { enabled: next }).catch(() => {});
              showToast(
                "info",
                next
                  ? "필수 엔진 자동 설치를 켰습니다."
                  : "필수 엔진 자동 설치를 껐습니다 (모델 허브에서 수동 설치 가능)."
              );
            }}
            className={`px-3.5 py-1.5 rounded-lg text-xs font-bold shrink-0 ${
              autoInstallEngines
                ? "bg-[var(--color-status-pass)] text-[#121316]"
                : "bg-[var(--color-bg-elevated)]"
            }`}
          >
            {autoInstallEngines ? "켜짐 (추천)" : "꺼짐"}
          </button>
        </div>

        <div className="flex items-center justify-between text-sm">
          <div>
            <div>CPU 소음 · 발열 제한 모드</div>
            <div className="text-xs text-[var(--color-text-secondary)]">
              노트북 팬 소음이나 멀티태스킹이 필요할 때 CPU 추론 스레드 비중을 조절합니다.
            </div>
          </div>
          <select
            value={noiseMode}
            onChange={async (e) => {
              const mode = e.target.value as CpuNoiseMode;
              setNoiseMode(mode);
              await ipc("set_cpu_noise_mode", { mode }).catch(() => {});
              showToast("info", `CPU 소음 모드를 '${mode}'로 저장했습니다.`);
            }}
            className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
          >
            <option value="Quiet" className="bg-[#1A1C21]">조용함 (50% 코어 · 저소음)</option>
            <option value="Balanced" className="bg-[#1A1C21]">균형 (75% 코어 · 기본 추천)</option>
            <option value="Max" className="bg-[#1A1C21]">최대 성능 (전체 물리 코어)</option>
          </select>
        </div>

        <div className="flex items-center justify-between text-sm pt-2 border-t border-[var(--color-border-subtle)]">
          <span>🔬 전문가·연구 모드 (엔진 백엔드·티어 상세 표기)</span>
          <button
            onClick={toggleExpertMode}
            className={`px-3.5 py-1.5 rounded-lg text-xs font-bold ${
              expertMode
                ? "bg-[var(--color-status-info)] text-[#121316]"
                : "bg-[var(--color-bg-elevated)]"
            }`}
          >
            {expertMode ? "켜짐" : "꺼짐"}
          </button>
        </div>
      </section>
    </div>
  );
}
