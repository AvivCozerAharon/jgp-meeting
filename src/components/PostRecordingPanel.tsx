// components/PostRecordingPanel.tsx
// Tela "Finalizando" depois do stop: acompanha a transcrição dos últimos trechos,
// o resumo/ações e (gravação vinculada à agenda) o envio do rascunho ao JGRC.
// Quando termina, mostra resumo + ações e os próximos passos.

import React, { useEffect, useState } from "react";
import clsx from "clsx";
import { Check, ExternalLink, FileText, Mic, Sparkles, AlertCircle } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import type { CalendarLink, Meeting } from "@/types";
import { getMeeting, getSettings } from "@/services/storageService";
import { openJgrcUrl, resendCalendarDraft } from "@/services/calendarService";

interface Props {
  meetingId: string;
  link: CalendarLink | null;
  durationSecs: number;
  /** Ainda há trechos desta reunião sendo transcritos */
  draining: boolean;
  drainDone: number;
  drainTotal: number;
  onOpenMeeting: (id: string) => void;
  onDismiss: () => void;
}

type StepState = "todo" | "run" | "done" | "error";

function fmt(s: number): string {
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

export const PostRecordingPanel: React.FC<Props> = ({
  meetingId, link, durationSecs, draining, drainDone, drainTotal, onOpenMeeting, onDismiss,
}) => {
  const [autoSummary, setAutoSummary] = useState<boolean | null>(null);
  const [summaryState, setSummaryState] = useState<StepState>("todo");
  const [draftState, setDraftState] = useState<StepState>("todo");
  const [draftUrl, setDraftUrl] = useState<string | null>(null);
  const [draftError, setDraftError] = useState<string | null>(null);
  const [meeting, setMeeting] = useState<Meeting | null>(null);
  // Transcrição final (ElevenLabs), quando ligada nas Configurações
  const [finalState, setFinalState] = useState<StepState | null>(null);
  const [finalError, setFinalError] = useState<string | null>(null);

  useEffect(() => {
    getSettings().then((s) => setAutoSummary(!!s.auto_summary)).catch(() => setAutoSummary(false));
  }, []);

  // Eventos do backend para esta reunião
  useEffect(() => {
    let cancelled = false;
    const unlisteners: (() => void)[] = [];
    const add = (p: Promise<() => void>) =>
      p.then((fn) => { if (cancelled) fn(); else unlisteners.push(fn); }).catch(console.error);

    add(listen<string>("final-pass-loading", (e) => { if (e.payload === meetingId) setFinalState("run"); }));
    add(listen<{ meeting_id: string }>("final-pass-done", (e) => { if (e.payload.meeting_id === meetingId) setFinalState("done"); }));
    add(listen<{ meeting_id: string; error: string }>("final-pass-error", (e) => {
      if (e.payload.meeting_id !== meetingId) return;
      setFinalState("error");
      setFinalError(e.payload.error);
    }));
    add(listen<string>("auto-summary-loading", (e) => { if (e.payload === meetingId) setSummaryState("run"); }));
    add(listen<{ meeting_id: string }>("auto-summary-done", (e) => { if (e.payload.meeting_id === meetingId) setSummaryState("done"); }));
    add(listen<string>("auto-summary-error", () => setSummaryState((s) => (s === "run" ? "error" : s))));
    add(listen<{ meeting_id: string; url: string }>("calendar-draft-sent", (e) => {
      if (e.payload.meeting_id !== meetingId) return;
      setSummaryState("done");
      setDraftState("done");
      setDraftUrl(e.payload.url);
    }));
    add(listen<{ meeting_id: string; error: string }>("calendar-draft-error", (e) => {
      if (e.payload.meeting_id !== meetingId) return;
      setSummaryState((s) => (s === "done" ? s : "done"));
      setDraftState("error");
      setDraftError(e.payload.error);
    }));
    return () => { cancelled = true; unlisteners.forEach((fn) => fn()); };
  }, [meetingId]);

  // Etapas em andamento depois que a transcrição termina
  useEffect(() => {
    if (draining) return;
    if (link) {
      setSummaryState((s) => (s === "todo" ? "run" : s));
      setDraftState((s) => (s === "todo" ? "run" : s));
    }
  }, [draining, link]);

  const transcriptState: StepState = draining ? "run" : "done";
  const finished = !draining && (link ? draftState === "done" || draftState === "error" : autoSummary ? summaryState === "done" || summaryState === "error" : true);

  // Recarrega a reunião ao terminar (resumo + ações gravados pelo backend)
  useEffect(() => {
    if (!finished) return;
    getMeeting(meetingId).then(setMeeting).catch(console.error);
  }, [finished, meetingId]);

  const retry = async () => {
    setDraftState("run");
    setDraftError(null);
    try {
      const url = await resendCalendarDraft(meetingId);
      setDraftUrl(url);
      setDraftState("done");
      getMeeting(meetingId).then(setMeeting).catch(console.error);
    } catch (err) {
      setDraftState("error");
      setDraftError(String(err));
    }
  };

  const steps: { label: string; detail?: string; state: StepState }[] = [
    { label: "Transcrevendo os últimos trechos", detail: draining && drainTotal > 0 ? `${drainDone} de ${drainTotal}` : undefined, state: transcriptState },
  ];
  if (finalState) {
    steps.push({
      label: "Transcrição final e separação por voz",
      detail: finalState === "error" ? `Não deu certo — ficou a transcrição ao vivo. ${finalError ?? ""}` : "ElevenLabs Scribe v2",
      state: finalState,
    });
  }
  if (link) {
    steps.push({ label: "Escrevendo o resumo e separando as ações", state: summaryState });
    steps.push({ label: "Enviando rascunho ao JGRC", detail: "Reuniões do Outlook", state: draftState });
  } else if (autoSummary) {
    steps.push({ label: "Escrevendo o resumo", state: summaryState === "todo" && !draining ? "run" : summaryState });
  }

  const summary = meeting?.summary?.summary;
  const actions = meeting?.actions ?? [];

  return (
    <div className="card max-w-[720px] mx-auto p-7">
      <h2 className="text-xl font-semibold tracking-tight text-surface-950 dark:text-surface-100">
        Gravação encerrada · <span className="font-mono">{fmt(durationSecs)}</span>
      </h2>
      <p className="text-sm text-surface-500 mt-1">
        {link
          ? <>O app termina a transcrição, escreve o resumo, separa as ações e manda tudo como rascunho para o JGRC.</>
          : <>O app termina a transcrição{autoSummary ? " e escreve o resumo" : ""}.</>}
      </p>

      <div className="flex flex-col gap-1 my-5">
        {steps.map((s, i) => (
          <div key={i} className={clsx("flex items-center gap-3 px-3 py-2.5 rounded-lg", s.state === "run" && "bg-primary-500/10")}>
            <div className={clsx(
              "w-[26px] h-[26px] rounded-full flex items-center justify-center flex-shrink-0 border-2 text-xs",
              s.state === "done" && "bg-primary-500 border-primary-500 text-white",
              s.state === "run" && "border-primary-500 text-primary-500",
              s.state === "error" && "bg-red-500 border-red-500 text-white",
              s.state === "todo" && "border-surface-300 dark:border-surface-700 text-surface-400"
            )}>
              {s.state === "done" ? <Check className="w-3.5 h-3.5" />
                : s.state === "error" ? <AlertCircle className="w-3.5 h-3.5" />
                : s.state === "run" ? <span className="w-3.5 h-3.5 rounded-full border-2 border-current border-r-transparent animate-spin" />
                : i + 1}
            </div>
            <div>
              <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">{s.label}</div>
              {s.detail && <div className="text-xs text-surface-500">{s.detail}</div>}
            </div>
          </div>
        ))}
      </div>

      {draftState === "error" && draftError && (
        <div className="flex items-center gap-2 p-3 mb-4 rounded-lg bg-red-500/10 text-red-600 dark:text-red-400 text-sm">
          <AlertCircle className="w-4 h-4 flex-shrink-0" />
          <span className="flex-1">Não foi possível enviar o rascunho: {draftError}</span>
          <button onClick={retry} className="font-semibold hover:underline">Tentar de novo</button>
        </div>
      )}

      {finished && summary && (
        <div className="p-4 rounded-xl bg-surface-50 dark:bg-surface-850 border border-surface-200 dark:border-surface-800 leading-relaxed text-sm text-surface-800 dark:text-surface-200 select-text">
          <div className="flex items-center gap-1.5 font-semibold mb-1.5"><Sparkles className="w-4 h-4" /> Resumo</div>
          <p className="whitespace-pre-wrap">{summary}</p>
        </div>
      )}

      {finished && actions.length > 0 && (
        <div className="mt-3 p-4 rounded-xl bg-surface-50 dark:bg-surface-850 border border-surface-200 dark:border-surface-800 text-sm">
          <div className="font-semibold mb-1 text-surface-900 dark:text-surface-100">Ações</div>
          {actions.map((a, i) => (
            <div key={i} className="flex gap-2.5 items-start py-2 border-t first:border-t-0 border-surface-200 dark:border-surface-800">
              <span className="w-4 h-4 mt-0.5 rounded border border-surface-300 dark:border-surface-600 flex-shrink-0" />
              <div className="text-surface-800 dark:text-surface-200">
                {a.title}
                {(a.owner || a.due) && (
                  <div className="text-xs text-surface-500">
                    {[a.owner, a.due && `até ${new Date(a.due + "T12:00:00").toLocaleDateString("pt-BR")}`].filter(Boolean).join(" · ")}
                  </div>
                )}
              </div>
            </div>
          ))}
        </div>
      )}

      {finished && (
        <div className="flex flex-wrap gap-2 mt-5">
          {draftUrl && (
            <button className="btn btn-accent" onClick={() => openJgrcUrl(draftUrl).catch(console.error)}>
              <ExternalLink className="w-4 h-4" /> Revisar e registrar no JGRC
            </button>
          )}
          <button className="btn" onClick={() => onOpenMeeting(meetingId)}>
            <FileText className="w-4 h-4" /> {summary ? "Abrir no histórico" : "Abrir no histórico e gerar resumo"}
          </button>
          <button className="btn btn-ghost" onClick={onDismiss}>
            <Mic className="w-4 h-4" /> Nova gravação
          </button>
        </div>
      )}
    </div>
  );
};
