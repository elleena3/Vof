import { useEffect, useRef, useState } from "react";
import { Play, Pause, Subtitles, X } from "lucide-react";
import { useAppStore } from "../stores/appStore";
import { toAssetUrl } from "../lib/tauri";

export function MiniPlayer() {
  const { nowPlaying, karaokeOpen, setKaraokeOpen, chunks, setNowPlaying } = useAppStore();
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);

  useEffect(() => {
    if (nowPlaying?.url && audioRef.current) {
      audioRef.current.src = nowPlaying.url;
      audioRef.current
        .play()
        .then(() => setIsPlaying(true))
        .catch(() => setIsPlaying(false));
    } else {
      setIsPlaying(false);
    }
  }, [nowPlaying]);

  return (
    <>
      {karaokeOpen && (
        <div className="fixed inset-x-0 bottom-16 top-10 z-30 bg-[var(--color-bg-canvas)]/95 backdrop-blur-md p-6 flex flex-col">
          <div className="flex items-center justify-between pb-4 border-b border-[var(--color-border-subtle)]">
            <div>
              <h2 className="text-lg font-bold">🎬 카라오케 자막 감상 모드</h2>
              <p className="text-xs text-[var(--color-text-secondary)]">
                문장을 클릭하면 해당 녹음 구간을 바로 재생해 확인할 수 있어요.
              </p>
            </div>
            <button
              onClick={() => setKaraokeOpen(false)}
              className="px-3 py-1.5 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] flex items-center gap-1 text-sm"
            >
              <X className="w-4 h-4" /> 닫기
            </button>
          </div>
          <div className="flex-1 overflow-y-auto py-4 space-y-2 max-w-3xl mx-auto w-full">
            {chunks.length === 0 ? (
              <div className="text-center text-[var(--color-text-muted)] py-16">
                재생할 대본 문장이 없습니다. 먼저 프로젝트를 열어 제작해 보세요.
              </div>
            ) : (
              chunks.map((c) => {
                const isActive = nowPlaying?.chunkId === c.chunk_id;
                return (
                  <button
                    key={c.chunk_id}
                    type="button"
                    onClick={() => {
                      if (c.wav_path) {
                        setNowPlaying({
                          url: toAssetUrl(c.wav_path) ?? "",
                          label: `${c.speaker_name} · #${c.seq_idx}`,
                          chunkId: c.chunk_id,
                        });
                      }
                    }}
                    className={`w-full text-left p-4 rounded-xl border transition ${
                      isActive
                        ? "bg-[var(--color-accent-soft)] border-[var(--color-accent-500)] text-[var(--color-text-primary)]"
                        : "bg-[var(--color-bg-surface)] border-[var(--color-border-subtle)] text-[var(--color-text-secondary)] hover:border-[var(--color-border-strong)]"
                    }`}
                  >
                    <div className="text-xs font-bold mb-1" style={{ color: c.speaker_color }}>
                      {c.speaker_name} · #{c.seq_idx}
                      {c.wav_path ? "" : " (미제작)"}
                    </div>
                    <div className="text-base leading-relaxed">{c.display_text}</div>
                  </button>
                );
              })
            )}
          </div>
        </div>
      )}

      <footer className="h-16 min-h-16 px-4 flex items-center justify-between gap-4 bg-[var(--color-bg-surface)] border-t border-[var(--color-border-subtle)]">
        <div className="flex items-center gap-3 min-w-0 flex-1">
          <button
            onClick={() => {
              const el = audioRef.current;
              if (!el || !nowPlaying?.url) return;
              if (el.paused) {
                el.play().catch(() => {});
              } else {
                el.pause();
              }
            }}
            className="w-9 h-9 rounded-full bg-[var(--color-accent-500)] text-[#121316] flex items-center justify-center shrink-0 hover:bg-[var(--color-accent-600)]"
            title="재생/일시정지"
          >
            {isPlaying ? <Pause className="w-4 h-4" /> : <Play className="w-4 h-4 ml-0.5" />}
          </button>

          <div className="min-w-0 flex-1">
            <div className="text-xs font-semibold truncate">
              {nowPlaying
                ? nowPlaying.label
                : "재생 중인 문장이 없습니다 (스튜디오에서 문장을 눌러 들어보세요)"}
            </div>
            <audio
              ref={audioRef}
              controls
              className="w-full h-7 mt-1"
              onPlay={() => setIsPlaying(true)}
              onPause={() => setIsPlaying(false)}
              onEnded={() => {
                setIsPlaying(false);
                setNowPlaying(null);
              }}
            />
          </div>
        </div>

        <button
          onClick={() => setKaraokeOpen(!karaokeOpen)}
          className="px-3 py-2 rounded-lg bg-[var(--color-bg-elevated)] hover:bg-[var(--color-border-subtle)] border border-[var(--color-border-subtle)] text-xs font-semibold flex items-center gap-1.5 shrink-0"
        >
          <Subtitles className="w-4 h-4 text-[var(--color-accent-500)]" />
          카라오케 보기
        </button>
      </footer>
    </>
  );
}
