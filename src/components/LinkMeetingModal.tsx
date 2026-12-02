// components/LinkMeetingModal.tsx
// Vincula depois uma gravação a uma reunião do Outlook (ou o contrário). Lista as candidatas
// do mesmo dia, a mais próxima do horário primeiro, e ao escolher já manda o rascunho
// (resumo + ações) para o JGRC — a menos que a reunião já esteja registrada lá.

import React, { useEffect, useMemo, useState } from "react";
import clsx from "clsx";
import { CalendarDays, Check, Link2, Mic, X } from "lucide-react";
import type { CalendarMeeting, Meeting } from "@/types";
import { fetchCalendarRange, linkCalendarMeeting, resendCalendarDraft, toCalendarLink } from "@/services/calendarService";
import { listMeetings } from "@/services/storageService";

type Props =
  | { mode: "calendar"; recording: Meeting; onClose: () => void; onLinked: (r: LinkResult) => void }
  | { mode: "recording"; calendarMeeting: CalendarMeeting; onClose: () => void; onLinked: (r: LinkResult) => void };

export interface LinkResult {
  meeting: Meeting;
  /** Rascunho enviado ao JGRC */
  draftUrl?: string;
  draftError?: string;
}

function dayBounds(iso: string): [Date, Date] {
  const d = new Date(iso);
  const start = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  return [start, new Date(start.getTime() + 24 * 60 * 60 * 1000 - 1)];
}

const hhmm = (iso: string) => new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
const minutesApart = (a: string, b: string) => Math.abs(new Date(a).getTime() - new Date(b).getTime()) / 60000;

export const LinkMeetingModal: React.FC<Props> = (props) => {
  const anchor = props.mode === "calendar" ? props.recording.started_at : props.calendarMeeting.starts_at;
  const [calendarItems, setCalendarItems] = useState<CalendarMeeting[] | null>(null);
  const [recordingItems, setRecordingItems] = useState<Meeting[] | null>(null);
  const [selected, setSelected] = useState<number | string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const [from, to] = dayBounds(anchor);
    if (props.mode === "calendar") {
      fetchCalendarRange(from, to, false)
        .then((res) => setCalendarItems(res.meetings.filter((m) => m.status !== "ignored")))
        .catch((e) => setError(String(e)));
    } else {
      const cmId = props.calendarMeeting.id;
      listMeetings()
        .then((list) => setRecordingItems(list.filter((m) => {
          const t = new Date(m.started_at).getTime();
          return t >= from.getTime() && t <= to.getTime() && (m.calendar_meeting_id == null || m.calendar_meeting_id === cmId);
        })))
        .catch((e) => setError(String(e)));
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const sortedCalendar = useMemo(
    () => (calendarItems ?? []).slice().sort((a, b) => minutesApart(a.starts_at, anchor) - minutesApart(b.starts_at, anchor)),
    [calendarItems, anchor]
  );
  const sortedRecordings = useMemo(
    () => (recordingItems ?? []).slice().sort((a, b) => minutesApart(a.started_at, anchor) - minutesApart(b.started_at, anchor)),
    [recordingItems, anchor]
  );

  // Pré-seleciona a candidata mais próxima (até 45 min de diferença)
  useEffect(() => {
    if (selected != null) return;
    if (props.mode === "calendar" && sortedCalendar[0] && minutesApart(sortedCalendar[0].starts_at, anchor) <= 45) {
      setSelected(props.recording.calendar_meeting_id ?? sortedCalendar[0].id);
    }
    if (props.mode === "recording" && sortedRecordings[0] && minutesApart(sortedRecordings[0].started_at, anchor) <= 45) {
      setSelected(sortedRecordings[0].id);
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sortedCalendar, sortedRecordings]);

  const confirm = async () => {
    if (selected == null) return;
    setBusy(true);
    setError(null);
    try {
      const cm = props.mode === "calendar"
        ? sortedCalendar.find((m) => m.id === selected)!
        : props.calendarMeeting;
      const recordingId = props.mode === "calendar" ? props.recording.id : String(selected);
      const meeting = await linkCalendarMeeting(recordingId, toCalendarLink(cm));
      if (cm.status === "registered") {
        props.onLinked({ meeting });
        return;
      }
      try {
        const draftUrl = await resendCalendarDraft(recordingId);
        props.onLinked({ meeting: { ...meeting, jgrc_draft_url: draftUrl }, draftUrl });
      } catch (e) {
        props.onLinked({ meeting, draftError: String(e) });
      }
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  const loading = props.mode === "calendar" ? calendarItems === null : recordingItems === null;
  const empty = props.mode === "calendar" ? sortedCalendar.length === 0 : sortedRecordings.length === 0;
  const dayLabel = new Date(anchor).toLocaleDateString("pt-BR", { weekday: "long", day: "2-digit", month: "2-digit" });

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-6" onClick={props.onClose}>
      <div className="card w-full max-w-[560px] max-h-[80vh] flex flex-col !bg-white dark:!bg-surface-900 shadow-2xl" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-start gap-3 px-5 py-4 border-b border-surface-200 dark:border-surface-800">
          <Link2 className="w-5 h-5 text-primary-500 mt-0.5" />
          <div className="flex-1 min-w-0">
            <div className="font-semibold text-surface-950 dark:text-surface-100">
              {props.mode === "calendar" ? "Vincular a uma reunião do Outlook" : "Vincular uma gravação"}
            </div>
            <div className="text-xs text-surface-500 mt-0.5">
              {props.mode === "calendar"
                ? <>Gravação “{props.recording.title}” · {hhmm(props.recording.started_at)} · reuniões de {dayLabel}</>
                : <>Reunião “{props.calendarMeeting.subject || "Reunião"}” · {hhmm(props.calendarMeeting.starts_at)} · gravações de {dayLabel}</>}
            </div>
          </div>
          <button className="btn btn-sm btn-ghost" onClick={props.onClose}><X className="w-4 h-4" /></button>
        </div>

        <div className="flex-1 overflow-y-auto p-2">
          {loading ? (
            <p className="p-4 text-sm text-surface-500">Carregando…</p>
          ) : empty ? (
            <p className="p-4 text-sm text-surface-500">
              {props.mode === "calendar" ? "Nenhuma reunião da agenda nesse dia." : "Nenhuma gravação livre nesse dia."}
            </p>
          ) : props.mode === "calendar" ? sortedCalendar.map((m, i) => (
            <Option key={m.id} active={selected === m.id} onClick={() => setSelected(m.id)}
                    icon={<CalendarDays className="w-4 h-4" />}
                    time={hhmm(m.starts_at)}
                    title={m.subject || "Reunião"}
                    sub={[m.client?.name, m.attendees.map((a) => a.name || a.email).slice(0, 2).join(", ")].filter(Boolean).join(" · ")}
                    badge={m.status === "registered" ? "Já registrada" : m.status === "draft" ? "Já tem rascunho" : i === 0 && minutesApart(m.starts_at, anchor) <= 45 ? "Mais provável" : undefined} />
          )) : sortedRecordings.map((m, i) => (
            <Option key={m.id} active={selected === m.id} onClick={() => setSelected(m.id)}
                    icon={<Mic className="w-4 h-4" />}
                    time={hhmm(m.started_at)}
                    title={m.title}
                    sub={m.duration_secs > 0 ? `${Math.max(1, Math.round(m.duration_secs / 60))} min gravados` : ""}
                    badge={i === 0 && minutesApart(m.started_at, anchor) <= 45 ? "Mais provável" : undefined} />
          ))}
        </div>

        {error && <div className="mx-5 mb-2 p-2.5 rounded-lg bg-red-500/10 text-xs text-red-600 dark:text-red-400">{error}</div>}

        <div className="flex items-center gap-2 px-5 py-3.5 border-t border-surface-200 dark:border-surface-800">
          <span className="flex-1 text-xs text-surface-500">Ao vincular, o resumo e as ações vão como rascunho para o JGRC.</span>
          <button className="btn btn-sm btn-ghost" onClick={props.onClose}>Cancelar</button>
          <button className="btn btn-sm btn-accent" disabled={selected == null || busy} onClick={confirm}>
            <Check className="w-3.5 h-3.5" /> {busy ? "Vinculando…" : "Vincular"}
          </button>
        </div>
      </div>
    </div>
  );
};

const Option: React.FC<{ active: boolean; onClick: () => void; icon: React.ReactNode; time: string; title: string; sub: string; badge?: string }> =
  ({ active, onClick, icon, time, title, sub, badge }) => (
    <button onClick={onClick}
            className={clsx("w-full flex items-center gap-3 px-3 py-2.5 rounded-lg text-left transition-colors",
                            active ? "bg-primary-500/10 ring-1 ring-primary-500" : "hover:bg-surface-100 dark:hover:bg-surface-850")}>
      <span className="text-surface-400">{icon}</span>
      <span className="font-mono text-sm font-semibold w-12 text-surface-900 dark:text-surface-100">{time}</span>
      <span className="flex-1 min-w-0">
        <span className="block text-[13.5px] font-medium truncate text-surface-900 dark:text-surface-100">{title}</span>
        {sub && <span className="block text-xs text-surface-500 truncate">{sub}</span>}
      </span>
      {badge && <span className={clsx("tag", badge === "Mais provável" ? "tag-green" : "")}>{badge}</span>}
    </button>
  );
