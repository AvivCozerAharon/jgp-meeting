// hooks/useCalendarMeetings.ts
// Agenda do Outlook do usuário (via JGRC). Consulta a cada 2 min (relendo a agenda
// a cada 10 min) e, quando uma reunião com status "pending" está começando,
// abre o aviso "Gravar reunião com X?" — uma vez por reunião.

import { useCallback, useEffect, useRef, useState } from "react";
import type { CalendarMeeting } from "@/types";
import { fetchMyMeetings, openMeetingPrompt } from "@/services/calendarService";

const POLL_MS = 2 * 60 * 1000;
const SYNC_EVERY_N_POLLS = 5;           // relê a agenda no Outlook a cada 10 min
const PROMPT_CHECK_MS = 30 * 1000;
const PROMPT_BEFORE_MS = 2 * 60 * 1000;  // avisa até 2 min antes do início
const PROMPT_AFTER_MS = 15 * 60 * 1000;  // ...e até 15 min depois
const PROMPTED_KEY = "jgp.calendarPrompted";

function loadPrompted(): Record<string, number> {
  try {
    return JSON.parse(localStorage.getItem(PROMPTED_KEY) || "{}");
  } catch {
    return {};
  }
}

function savePrompted(map: Record<string, number>) {
  // Mantém só os últimos 2 dias
  const cutoff = Date.now() - 2 * 24 * 60 * 60 * 1000;
  const pruned = Object.fromEntries(Object.entries(map).filter(([, ts]) => ts > cutoff));
  try {
    localStorage.setItem(PROMPTED_KEY, JSON.stringify(pruned));
  } catch {
    // sem localStorage: só perde o "já avisei" entre reinícios
  }
}

export interface CalendarMeetingsState {
  meetings: CalendarMeeting[];
  /** false = agenda não compartilhada com ri@; null = ainda não sabemos */
  calendarShared: boolean | null;
  error: string | null;
  refresh: (sync?: boolean) => Promise<void>;
}

export function useCalendarMeetings(isRecording: boolean): CalendarMeetingsState {
  const [meetings, setMeetings] = useState<CalendarMeeting[]>([]);
  const [calendarShared, setCalendarShared] = useState<boolean | null>(null);
  const [error, setError] = useState<string | null>(null);
  const pollCount = useRef(0);
  const recordingRef = useRef(isRecording);
  recordingRef.current = isRecording;

  const refresh = useCallback(async (sync = false) => {
    try {
      const res = await fetchMyMeetings(sync);
      setMeetings(res.meetings);
      if (res.calendar_shared !== null) setCalendarShared(res.calendar_shared);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  // Consulta periódica
  useEffect(() => {
    refresh(true);
    const id = setInterval(() => {
      pollCount.current += 1;
      refresh(pollCount.current % SYNC_EVERY_N_POLLS === 0);
    }, POLL_MS);
    return () => clearInterval(id);
  }, [refresh]);

  // Aviso na hora da reunião
  useEffect(() => {
    const check = () => {
      if (recordingRef.current) return;
      const now = Date.now();
      const prompted = loadPrompted();
      const due = meetings.find((m) => {
        if (m.status !== "pending" || prompted[String(m.id)]) return false;
        const start = new Date(m.starts_at).getTime();
        return now >= start - PROMPT_BEFORE_MS && now <= start + PROMPT_AFTER_MS;
      });
      if (!due) return;
      prompted[String(due.id)] = now;
      savePrompted(prompted);
      openMeetingPrompt(due).catch(console.error);
    };
    check();
    const id = setInterval(check, PROMPT_CHECK_MS);
    return () => clearInterval(id);
  }, [meetings]);

  return { meetings, calendarShared, error, refresh };
}
