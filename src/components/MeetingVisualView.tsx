// components/MeetingVisualView.tsx
// Mapa da reunião: one-pager visual (essencial, interesse, temas, números, objeções e
// próximos passos) para bater o olho ou mandar ao gestor — copia como imagem ou texto.

import React, { useRef, useState } from "react";
import clsx from "clsx";
import { toBlob } from "html-to-image";
import { Map as MapIcon, Sparkles, RefreshCw, Image as ImageIcon, FileText, Check, AlertCircle, Building2, Target, ShieldAlert, ArrowRight, Hash } from "lucide-react";
import { generateMeetingVisual, type MeetingVisual } from "@/services/knowledgeService";
import { formatMeetingDate } from "@/services/storageService";
import type { Meeting } from "@/types";

const TOPIC_COLORS = ["#22c55e", "#3b82f6", "#a855f7", "#f59e0b", "#ef4444", "#14b8a6"];

function visualAsText(m: Meeting, v: MeetingVisual): string {
  const lines: string[] = [`${m.title} — ${formatMeetingDate(m.started_at)}`];
  if (v.headline) lines.push("", v.headline);
  if (v.client) lines.push(`Cliente: ${v.client}`);
  if (v.interest) lines.push(`Interesse: ${v.interest}/5${v.interest_label ? ` (${v.interest_label})` : ""}`);
  for (const t of v.topics ?? []) {
    lines.push("", t.title.toUpperCase(), ...t.points.map((p) => `• ${p}`));
  }
  if (v.numbers?.length) lines.push("", "NÚMEROS", ...v.numbers.map((n) => `• ${n.label}: ${n.value}`));
  if (v.objections?.length) lines.push("", "OBJEÇÕES", ...v.objections.map((o) => `• ${o}`));
  if (v.next_steps?.length) lines.push("", "PRÓXIMOS PASSOS", ...v.next_steps.map((s) => `• ${s.who ? `${s.who}: ` : ""}${s.what}${s.when ? ` (${s.when})` : ""}`));
  return lines.join("\n");
}

interface Props {
  meeting: Meeting;
  canGenerate: boolean;
  onGenerated: () => void;
  className?: string;
}

export const MeetingVisualView: React.FC<Props> = ({ meeting, canGenerate, onGenerated, className }) => {
  const [visual, setVisual] = useState<MeetingVisual | null>(meeting.visual ?? null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<"img" | "txt" | null>(null);
  const boardRef = useRef<HTMLDivElement>(null);

  const generate = async () => {
    setBusy(true);
    setError(null);
    try {
      setVisual(await generateMeetingVisual(meeting.id));
      onGenerated();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const flash = (k: "img" | "txt") => {
    setCopied(k);
    setTimeout(() => setCopied(null), 1800);
  };

  const copyImage = async () => {
    if (!boardRef.current) return;
    try {
      const bg = getComputedStyle(document.body).backgroundColor || "#ffffff";
      const blob = await toBlob(boardRef.current, { pixelRatio: 2, backgroundColor: bg });
      if (!blob) throw new Error("Falha ao gerar a imagem");
      await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
      flash("img");
    } catch (e) {
      setError(`Não deu para copiar a imagem: ${e}`);
    }
  };

  const copyText = async () => {
    if (!visual) return;
    await navigator.clipboard.writeText(visualAsText(meeting, visual));
    flash("txt");
  };

  if (!visual) {
    return (
      <div className={clsx("card p-8 flex flex-col items-center justify-center gap-3 text-center", className)}>
        <div className="w-14 h-14 rounded-2xl bg-primary-500/10 flex items-center justify-center">
          <MapIcon className="w-7 h-7 text-primary-500" />
        </div>
        <p className="text-sm text-surface-500 max-w-sm">
          Um one-pager visual da reunião: o essencial, interesse do cliente, temas, números citados, objeções e próximos passos.
        </p>
        <button className="btn btn-accent" onClick={generate} disabled={busy || !canGenerate}>
          <Sparkles className={clsx("w-4 h-4", busy && "animate-pulse")} /> {busy ? "Montando o mapa…" : "Gerar mapa"}
        </button>
        {error && <p className="text-xs text-red-500">{error}</p>}
      </div>
    );
  }

  const interest = Math.max(0, Math.min(5, Math.round(visual.interest ?? 0)));

  return (
    <div className={clsx("flex flex-col gap-3 min-h-0", className)}>
      <div className="flex items-center gap-2 flex-shrink-0">
        <button className="btn btn-sm" onClick={copyImage}>
          {copied === "img" ? <Check className="w-3.5 h-3.5" /> : <ImageIcon className="w-3.5 h-3.5" />} {copied === "img" ? "Imagem copiada" : "Copiar como imagem"}
        </button>
        <button className="btn btn-sm" onClick={copyText}>
          {copied === "txt" ? <Check className="w-3.5 h-3.5" /> : <FileText className="w-3.5 h-3.5" />} {copied === "txt" ? "Copiado" : "Copiar texto"}
        </button>
        <div className="flex-1" />
        <button className="btn btn-sm btn-ghost" onClick={generate} disabled={busy || !canGenerate}>
          <RefreshCw className={clsx("w-3.5 h-3.5", busy && "animate-spin")} /> {busy ? "Gerando…" : "Gerar de novo"}
        </button>
      </div>
      {error && (
        <div className="flex items-center gap-1.5 text-xs text-red-500"><AlertCircle className="w-3.5 h-3.5" />{error}</div>
      )}

      <div className="flex-1 min-h-0 overflow-y-auto">
        <div ref={boardRef} className="p-5 rounded-2xl bg-surface-50 dark:bg-surface-950 flex flex-col gap-4">
          {/* Centro: o essencial */}
          <div className="relative rounded-2xl p-5 bg-white dark:bg-surface-900 border border-surface-200 dark:border-surface-800 shadow-card">
            <div className="flex items-center gap-2 text-[11px] uppercase tracking-wider font-semibold text-surface-400">
              <MapIcon className="w-3.5 h-3.5" /> {meeting.title} · {formatMeetingDate(meeting.started_at)}
            </div>
            <div className="mt-2 text-lg font-semibold leading-snug text-surface-950 dark:text-surface-50">{visual.headline}</div>
            <div className="flex flex-wrap items-center gap-4 mt-3 text-sm">
              {visual.client && (
                <span className="flex items-center gap-1.5 text-surface-600 dark:text-surface-300"><Building2 className="w-4 h-4" />{visual.client}</span>
              )}
              {interest > 0 && (
                <span className="flex items-center gap-2 text-surface-600 dark:text-surface-300" title={visual.interest_label}>
                  <Target className="w-4 h-4" /> Interesse
                  <span className="flex gap-1">
                    {[1, 2, 3, 4, 5].map((i) => (
                      <span key={i} className={clsx("w-2.5 h-2.5 rounded-full", i <= interest ? "bg-primary-500" : "bg-surface-200 dark:bg-surface-700")} />
                    ))}
                  </span>
                  {visual.interest_label && <span className="text-xs text-surface-400">{visual.interest_label}</span>}
                </span>
              )}
            </div>
          </div>

          {/* Ramos: temas */}
          {(visual.topics ?? []).length > 0 && (
            <div className="grid gap-3" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(220px, 1fr))" }}>
              {visual.topics!.map((t, i) => {
                const color = TOPIC_COLORS[i % TOPIC_COLORS.length];
                return (
                  <div key={i} className="rounded-xl p-3.5 bg-white dark:bg-surface-900 border border-surface-200 dark:border-surface-800" style={{ borderTop: `3px solid ${color}` }}>
                    <div className="text-[13px] font-semibold mb-1.5" style={{ color }}>{t.title}</div>
                    <ul className="flex flex-col gap-1">
                      {t.points.map((p, k) => (
                        <li key={k} className="flex gap-1.5 text-[13px] leading-snug text-surface-700 dark:text-surface-300">
                          <span className="mt-[7px] w-1 h-1 rounded-full flex-shrink-0" style={{ backgroundColor: color }} />{p}
                        </li>
                      ))}
                    </ul>
                  </div>
                );
              })}
            </div>
          )}

          {/* Rodapé: números, objeções, próximos passos */}
          <div className="grid gap-3 md:grid-cols-3">
            {(visual.numbers ?? []).length > 0 && (
              <div className="rounded-xl p-3.5 bg-white dark:bg-surface-900 border border-surface-200 dark:border-surface-800">
                <div className="flex items-center gap-1.5 text-[13px] font-semibold text-surface-800 dark:text-surface-200 mb-2"><Hash className="w-4 h-4" />Números citados</div>
                {visual.numbers!.map((n, i) => (
                  <div key={i} className="flex items-baseline justify-between gap-3 py-1 border-t first:border-t-0 border-surface-100 dark:border-surface-800 text-[13px]">
                    <span className="text-surface-500">{n.label}</span>
                    <span className="font-semibold text-surface-900 dark:text-surface-100 text-right">{n.value}</span>
                  </div>
                ))}
              </div>
            )}
            {(visual.objections ?? []).length > 0 && (
              <div className="rounded-xl p-3.5 bg-amber-500/5 border border-amber-400/40">
                <div className="flex items-center gap-1.5 text-[13px] font-semibold text-amber-700 dark:text-amber-400 mb-2"><ShieldAlert className="w-4 h-4" />Objeções</div>
                <ul className="flex flex-col gap-1">
                  {visual.objections!.map((o, i) => <li key={i} className="text-[13px] leading-snug text-surface-700 dark:text-surface-300">• {o}</li>)}
                </ul>
              </div>
            )}
            {(visual.next_steps ?? []).length > 0 && (
              <div className="rounded-xl p-3.5 bg-primary-500/5 border border-primary-500/40">
                <div className="flex items-center gap-1.5 text-[13px] font-semibold text-primary-700 dark:text-primary-400 mb-2"><ArrowRight className="w-4 h-4" />Próximos passos</div>
                <ul className="flex flex-col gap-1.5">
                  {visual.next_steps!.map((s, i) => (
                    <li key={i} className="text-[13px] leading-snug text-surface-700 dark:text-surface-300">
                      {s.who && <span className="font-semibold">{s.who}: </span>}{s.what}
                      {s.when && <span className="text-surface-400"> · {s.when}</span>}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
