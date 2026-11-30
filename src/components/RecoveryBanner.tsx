// components/RecoveryBanner.tsx
// Gravações interrompidas (app fechou, travou ou o PC desligou no meio) que o
// backend recuperou do autosave no startup. Oferece abrir no Histórico e, se a
// gravação estava vinculada à agenda, mandar o rascunho ao JGRC.

import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AlertTriangle, ExternalLink, FileText, Send, X } from "lucide-react";
import { openJgrcUrl, resendCalendarDraft } from "@/services/calendarService";

interface RecoveredMeeting {
  id: string;
  title: string;
  duration_secs: number;
  transcript_chars: number;
  started_at: string;
  calendar_meeting_id: number | null;
  client_name: string | null;
}

type DraftState = { status: "sending" } | { status: "sent"; url: string } | { status: "error"; error: string };

interface Props {
  onOpenMeeting: (id: string) => void;
}

export function RecoveryBanner({ onOpenMeeting }: Props) {
  const [items, setItems] = useState<RecoveredMeeting[]>([]);
  const [drafts, setDrafts] = useState<Record<string, DraftState>>({});

  useEffect(() => {
    invoke<RecoveredMeeting[]>("take_recovered_meetings").then(setItems).catch(console.error);
  }, []);

  if (items.length === 0) return null;

  const dismiss = (id: string) => setItems((list) => list.filter((m) => m.id !== id));

  const sendDraft = async (id: string) => {
    setDrafts((d) => ({ ...d, [id]: { status: "sending" } }));
    try {
      const url = await resendCalendarDraft(id);
      setDrafts((d) => ({ ...d, [id]: { status: "sent", url } }));
    } catch (err) {
      setDrafts((d) => ({ ...d, [id]: { status: "error", error: String(err) } }));
    }
  };

  return (
    <div className="flex flex-col">
      {items.map((m) => {
        const draft = drafts[m.id];
        const when = new Date(m.started_at).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
        const minutes = Math.max(1, Math.round(m.duration_secs / 60));
        return (
          <div key={m.id} className="flex items-center gap-3 px-6 py-3 border-b border-amber-500/30 bg-amber-500/10">
            <AlertTriangle className="w-4 h-4 text-amber-500 flex-shrink-0" />
            <div className="flex-1 min-w-0">
              <div className="text-sm font-semibold text-surface-900 dark:text-surface-100 truncate">
                Gravação interrompida recuperada: {m.title.replace(" (recuperada)", "")}
              </div>
              <div className="text-xs text-surface-600 dark:text-surface-400">
                {when} · ~{minutes} min{m.client_name ? ` · ${m.client_name}` : ""} · salva até o último trecho transcrito
                {draft?.status === "error" && <span className="text-red-500"> · Rascunho não enviado: {draft.error}</span>}
              </div>
            </div>
            <button className="btn btn-sm" onClick={() => { onOpenMeeting(m.id); dismiss(m.id); }}>
              <FileText className="w-3.5 h-3.5" /> Abrir
            </button>
            {m.calendar_meeting_id != null && (
              draft?.status === "sent" ? (
                <button className="btn btn-sm btn-accent" onClick={() => openJgrcUrl(draft.url).catch(console.error)}>
                  <ExternalLink className="w-3.5 h-3.5" /> Revisar no JGRC
                </button>
              ) : (
                <button className="btn btn-sm btn-accent" disabled={draft?.status === "sending"} onClick={() => sendDraft(m.id)}>
                  <Send className="w-3.5 h-3.5" />
                  {draft?.status === "sending" ? "Enviando…" : draft?.status === "error" ? "Tentar de novo" : "Enviar rascunho ao JGRC"}
                </button>
              )
            )}
            <button className="btn btn-sm btn-ghost" onClick={() => dismiss(m.id)} title="Dispensar">
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
