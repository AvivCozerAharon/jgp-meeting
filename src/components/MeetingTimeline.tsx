// components/MeetingTimeline.tsx
// Linha do tempo da reunião no Histórico: temas (faixas), momentos marcados e fotos.
// Clicar leva ao trecho da transcrição.

import React, { useState } from "react";
import clsx from "clsx";
import { Bookmark, Image as ImageIcon, Sparkles } from "lucide-react";
import type { Meeting } from "@/types";
import { invoke } from "@tauri-apps/api/core";
import { fmtOffset } from "@/services/meetingExtrasService";

interface Props {
  meeting: Meeting;
  onSeek: (ms: number) => void;
  onChaptersGenerated: () => void;
}

const BAND_COLORS = [
  "bg-primary-500/25 hover:bg-primary-500/40",
  "bg-blue-500/20 hover:bg-blue-500/35",
  "bg-amber-500/20 hover:bg-amber-500/35",
  "bg-violet-500/20 hover:bg-violet-500/35",
];

export const MeetingTimeline: React.FC<Props> = ({ meeting, onSeek, onChaptersGenerated }) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const totalMs = Math.max(
    meeting.duration_secs * 1000,
    ...(meeting.segments ?? []).map((s) => s.timestamp_ms + 5000),
    1,
  );
  const chapters = meeting.chapters ?? [];
  const highlights = meeting.highlights ?? [];
  const photos = (meeting.attachments ?? []).filter((a) => a.offset_ms != null);
  const pct = (ms: number) => `${Math.min(100, (ms / totalMs) * 100)}%`;

  const generate = async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke("generate_meeting_chapters", { meetingId: meeting.id });
      onChaptersGenerated();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  if (!meeting.segments?.length || meeting.duration_secs < 60) return null;

  return (
    <div className="flex flex-col gap-1.5 mt-3">
      {/* Temas */}
      <div className="relative h-7 rounded-md bg-surface-100 dark:bg-surface-850 overflow-hidden">
        {chapters.map((c, i) => {
          const end = chapters[i + 1]?.start_ms ?? totalMs;
          return (
            <button key={i} onClick={() => onSeek(c.start_ms)} title={`${fmtOffset(c.start_ms)} · ${c.title}`}
                    className={clsx("absolute top-0 bottom-0 border-r border-white/60 dark:border-surface-900 px-1.5 text-left transition-colors overflow-hidden",
                                    BAND_COLORS[i % BAND_COLORS.length])}
                    style={{ left: pct(c.start_ms), width: `calc(${pct(end - c.start_ms)})` }}>
              <span className="block text-[10.5px] leading-7 font-medium truncate text-surface-800 dark:text-surface-200">{c.title}</span>
            </button>
          );
        })}
        {chapters.length === 0 && (
          <button onClick={generate} disabled={busy}
                  className="absolute inset-0 flex items-center justify-center gap-1.5 text-[11.5px] text-surface-500 hover:text-primary-500">
            <Sparkles className="w-3.5 h-3.5" /> {busy ? "Separando os temas…" : "Gerar os temas da reunião"}
          </button>
        )}
      </div>

      {/* Marcações e fotos */}
      <div className="relative h-5">
        <div className="absolute left-0 right-0 top-2 h-px bg-surface-200 dark:bg-surface-800" />
        {highlights.map((ms, i) => (
          <button key={`h${i}`} onClick={() => onSeek(ms)} title={`Momento marcado · ${fmtOffset(ms)}`}
                  className="absolute -translate-x-1/2 top-0 text-primary-500 hover:scale-125 transition-transform" style={{ left: pct(ms) }}>
            <Bookmark className="w-3.5 h-3.5 fill-current" />
          </button>
        ))}
        {photos.map((a) => (
          <button key={a.id} onClick={() => onSeek(a.offset_ms!)} title={`Foto · ${fmtOffset(a.offset_ms!)}`}
                  className="absolute -translate-x-1/2 top-0 text-blue-500 hover:scale-125 transition-transform" style={{ left: pct(a.offset_ms!) }}>
            <ImageIcon className="w-3.5 h-3.5" />
          </button>
        ))}
        <span className="absolute right-0 -top-0.5 text-[10px] font-mono text-surface-400 bg-white dark:bg-surface-950 pl-1">{fmtOffset(totalMs)}</span>
      </div>

      {chapters.length > 0 && (
        <div className="flex items-center gap-3 text-[11px] text-surface-400">
          <span>Clique num tema ou marcação para ir ao trecho</span>
          <button onClick={generate} disabled={busy} className="hover:text-surface-700 dark:hover:text-surface-200">
            {busy ? "Refazendo…" : "Refazer temas"}
          </button>
        </div>
      )}
      {error && <span className="text-xs text-red-500">{error}</span>}
    </div>
  );
};
