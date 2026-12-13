import { useState } from "react";
import { SlidersHorizontal, RotateCcw, Save, AlertTriangle, ChevronDown, ChevronRight } from "lucide-react";
import type {
  OmniVoiceInstructSchema,
  TtsExpertKnobSpec,
  TtsExpertParams,
  TtsModelProfile,
} from "../types/ipc";

export function isExpertParamsDefault(
  params: TtsExpertParams,
  profile: TtsModelProfile | null
): boolean {
  if (!profile) return true;
  for (const knob of profile.expert_knobs) {
    const cur = params[knob.key] ?? knob.default_value;
    const def = profile.default_expert_params[knob.key] ?? knob.default_value;
    if (Math.abs(Number(cur) - Number(def)) > 1e-4) {
      return false;
    }
  }
  return true;
}

export function parseOmniVoicePrompt(
  prompt: string,
  vocab: OmniVoiceInstructSchema
): { gender: string; age: string; pitch: string; style: string } {
  const tokens = prompt
    .split(/[,，]/)
    .map((t) => t.trim().toLowerCase())
    .filter(Boolean);
  const pick = (choices: Array<{ value: string }>) =>
    choices.find((c) => c.value && tokens.includes(c.value.toLowerCase()))?.value ?? "";
  return {
    gender: pick(vocab.genders),
    age: pick(vocab.ages),
    pitch: pick(vocab.pitches),
    style: pick(vocab.styles),
  };
}

export function composeOmniVoicePrompt(parts: {
  gender: string;
  age: string;
  pitch: string;
  style: string;
}): string {
  return [parts.gender, parts.age, parts.pitch, parts.style]
    .map((s) => s.trim())
    .filter(Boolean)
    .join(", ");
}

interface OmniVoiceAttrPickerProps {
  vocab: OmniVoiceInstructSchema;
  value: string;
  onChange: (nextPrompt: string) => void;
  compact?: boolean;
}

export function OmniVoiceAttrPicker({
  vocab,
  value,
  onChange,
  compact = false,
}: OmniVoiceAttrPickerProps) {
  const parsed = parseOmniVoicePrompt(value, vocab);
  const update = (field: keyof typeof parsed, nextVal: string) => {
    onChange(composeOmniVoicePrompt({ ...parsed, [field]: nextVal }));
  };

  return (
    <div className="space-y-1.5">
      <div className="text-[11px] font-bold text-[var(--color-text-secondary)]">
        OmniVoice 목소리 속성 조합 (공식 허용 속성 자동 검증)
      </div>
      <div className={`grid ${compact ? "grid-cols-2" : "grid-cols-2 sm:grid-cols-4"} gap-1.5`}>
        <select
          value={parsed.gender}
          onChange={(e) => update("gender", e.target.value)}
          className="px-2 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
        >
          {vocab.genders.map((c) => (
            <option key={c.value || "auto_g"} value={c.value} className="bg-[#1A1C21]">
              성별: {c.label}
            </option>
          ))}
        </select>
        <select
          value={parsed.age}
          onChange={(e) => update("age", e.target.value)}
          className="px-2 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
        >
          {vocab.ages.map((c) => (
            <option key={c.value || "auto_a"} value={c.value} className="bg-[#1A1C21]">
              연령: {c.label}
            </option>
          ))}
        </select>
        <select
          value={parsed.pitch}
          onChange={(e) => update("pitch", e.target.value)}
          className="px-2 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
        >
          {vocab.pitches.map((c) => (
            <option key={c.value || "auto_p"} value={c.value} className="bg-[#1A1C21]">
              음높이: {c.label}
            </option>
          ))}
        </select>
        <select
          value={parsed.style}
          onChange={(e) => update("style", e.target.value)}
          className="px-2 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] text-xs"
        >
          {vocab.styles.map((c) => (
            <option key={c.value || "auto_s"} value={c.value} className="bg-[#1A1C21]">
              스타일: {c.label}
            </option>
          ))}
        </select>
      </div>
      {value.trim() && (
        <div className="text-[10px] font-mono text-[var(--color-text-muted)]">
          적용 지시어: {value}
        </div>
      )}
    </div>
  );
}

interface TtsExpertOptionsPanelProps {
  profile: TtsModelProfile | null;
  params: TtsExpertParams;
  onChange: (next: TtsExpertParams) => void;
  onSave?: () => Promise<void> | void;
  onReset?: () => Promise<void> | void;
  saving?: boolean;
  defaultOpen?: boolean;
}

export function TtsExpertOptionsPanel({
  profile,
  params,
  onChange,
  onSave,
  onReset,
  saving = false,
  defaultOpen = false,
}: TtsExpertOptionsPanelProps) {
  const [open, setOpen] = useState(defaultOpen);
  if (!profile) return null;

  const isDefault = isExpertParamsDefault(params, profile);
  const hasKnobs = profile.expert_knobs.length > 0;

  const updateKnob = (knob: TtsExpertKnobSpec, raw: number) => {
    const clamped = Math.min(knob.max, Math.max(knob.min, raw));
    const val = knob.is_integer ? Math.round(clamped) : Number(clamped.toFixed(2));
    onChange({
      ...params,
      [knob.key]: val,
    });
  };

  return (
    <div className="rounded-xl bg-[var(--color-bg-elevated)] border border-[var(--color-border-subtle)] overflow-hidden">
      {profile.non_commercial_notice && (
        <div className="px-3 py-2 bg-[var(--color-status-warn)]/12 border-b border-[var(--color-status-warn)]/30 text-[11px] text-[var(--color-status-warn)] flex items-start gap-2">
          <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
          <span>{profile.non_commercial_notice}</span>
        </div>
      )}

      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="w-full px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-left hover:bg-[var(--color-bg-surface)]/50 transition"
      >
        <div className="flex flex-wrap items-center gap-2 text-xs font-bold">
          {open ? (
            <ChevronDown className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
          ) : (
            <ChevronRight className="w-3.5 h-3.5 text-[var(--color-text-muted)]" />
          )}
          <SlidersHorizontal className="w-3.5 h-3.5 text-[var(--color-accent-500)]" />
          <span>모델별 전문가 옵션 ({profile.expert_knobs.length}개)</span>
          <span
            className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
              isDefault
                ? "bg-[var(--color-status-pass)]/15 text-[var(--color-status-pass)]"
                : "bg-[var(--color-accent-soft)] text-[var(--color-accent-500)]"
            }`}
          >
            {isDefault ? "오디오북 최적 기본값 운영 중" : "사용자 맞춤 적용됨"}
          </span>
        </div>

        <div className="flex items-center gap-1.5 text-[10px] font-mono text-[var(--color-text-muted)]">
          <span className="px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)]">
            {(profile.native_sample_rate / 1000).toFixed(1)}kHz
          </span>
          <span className="px-1.5 py-0.5 rounded bg-[var(--color-bg-surface)]">
            {profile.license_label}
          </span>
        </div>
      </button>

      {open && (
        <div className="px-3.5 pb-3.5 pt-2 border-t border-[var(--color-border-subtle)] space-y-3">
          {!hasKnobs ? (
            <p className="text-xs text-[var(--color-text-secondary)]">
              이 모델은 별도 미세조정 없이 오디오북 최적 기본 설정으로 동작합니다.
            </p>
          ) : (
            <>
              <p className="text-[11px] text-[var(--color-text-secondary)]">
                일반 사용자는 기본값 그대로 쓰셔도 충분합니다. 이 모델의 아키텍처가 지원하는 고급 파라미터만 표시됩니다.
              </p>
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                {profile.expert_knobs.map((knob) => {
                  const val = Number(params[knob.key] ?? knob.default_value);
                  return (
                    <div
                      key={knob.key}
                      className="p-2.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-subtle)] space-y-1.5"
                    >
                      <div className="flex items-center justify-between gap-2 text-xs">
                        <span className="font-bold">{knob.label}</span>
                        <span className="font-mono text-[var(--color-accent-500)] font-bold">
                          {knob.is_integer ? Math.round(val) : val.toFixed(2)}
                          <span className="text-[10px] text-[var(--color-text-muted)] font-normal ml-1">
                            (기본 {knob.is_integer ? knob.default_value : knob.default_value.toFixed(2)})
                          </span>
                        </span>
                      </div>
                      <input
                        type="range"
                        min={knob.min}
                        max={knob.max}
                        step={knob.step}
                        value={val}
                        onChange={(e) => updateKnob(knob, Number(e.target.value))}
                        className="w-full accent-[var(--color-accent-500)] cursor-pointer"
                      />
                      <div className="text-[10px] text-[var(--color-text-muted)] leading-snug">
                        {knob.description}
                      </div>
                    </div>
                  );
                })}
              </div>

              <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                <button
                  type="button"
                  disabled={saving || isDefault}
                  onClick={() => {
                    onChange({ ...profile.default_expert_params });
                    if (onReset) void onReset();
                  }}
                  className="px-2.5 py-1.5 rounded-lg bg-[var(--color-bg-surface)] border border-[var(--color-border-strong)] text-[11px] font-semibold flex items-center gap-1 disabled:opacity-40"
                >
                  <RotateCcw className="w-3 h-3" /> 기본값 복원
                </button>
                {onSave && (
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => void onSave()}
                    className="px-3 py-1.5 rounded-lg bg-[var(--color-accent-500)] text-[#121316] text-[11px] font-bold flex items-center gap-1 disabled:opacity-50"
                  >
                    <Save className="w-3 h-3" />
                    {saving ? "저장 중..." : "이 모델 기본 설정으로 저장"}
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
}
