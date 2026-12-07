// services/calendarService.ts
// Agenda do Outlook do usuário, lida pelo JGRC (calendar_meetings) com a sessão
// JGRC do app. Usada para avisar na hora da reunião e gravar já vinculado.

import { invoke } from "@tauri-apps/api/core";
import type { CalendarMeeting, CalendarLink, Meeting } from "@/types";

export interface MyMeetingsResponse {
  /** null quando não houve sincronização nesta chamada; false = agenda não compartilhada */
  calendar_shared: boolean | null;
  meetings: CalendarMeeting[];
  /** Endereço do JGRC (para montar event_path/register_path) */
  base_url?: string;
}

/** Reuniões do usuário logado no JGRC (janela -12h..+12h). `sync` relê a agenda na hora. */
export async function fetchMyMeetings(sync: boolean): Promise<MyMeetingsResponse> {
  return await invoke<MyMeetingsResponse>("jgrc_my_meetings", { sync });
}

/** Aba Agenda: todas as reuniões (qualquer status) entre `from` e `to` (até 31 dias). */
export async function fetchCalendarRange(from: Date, to: Date, sync: boolean): Promise<MyMeetingsResponse> {
  return await invoke<MyMeetingsResponse>("jgrc_my_meetings", {
    sync, from: from.toISOString(), to: to.toISOString(), all: true,
  });
}

/** Vincula uma gravação já feita a uma reunião da agenda (`null` desvincula). */
export async function linkCalendarMeeting(meetingId: string, link: CalendarLink | null): Promise<Meeting> {
  return await invoke<Meeting>("link_calendar_meeting", { meetingId, link });
}

/** Abre a janelinha "Gravar reunião com X?" (sempre visível). */
export async function openMeetingPrompt(meeting: CalendarMeeting): Promise<void> {
  await invoke("open_meeting_prompt", { meeting });
}

export async function closeMeetingPrompt(): Promise<void> {
  await invoke("close_meeting_prompt");
}

/** Reenvia o rascunho (resumo + ações) de uma gravação vinculada para o JGRC. */
export async function resendCalendarDraft(meetingId: string): Promise<string> {
  return await invoke<string>("send_calendar_draft", { meetingId });
}

/** Abre uma URL do JGRC no navegador padrão. */
export async function openJgrcUrl(url: string): Promise<void> {
  await invoke("open_jgrc_url", { url });
}

/** Abre o link do Teams/Zoom/Meet do convite. */
export async function openJoinUrl(url: string): Promise<void> {
  await invoke("open_meeting_join_url", { url });
}

export function toCalendarLink(meeting: CalendarMeeting): CalendarLink {
  const people = meeting.participants?.map((p) => p.name || p.email)
    ?? meeting.attendees.map((a) => a.name || a.email);
  return {
    id: meeting.id,
    subject: meeting.subject,
    client_name: meeting.client?.name ?? null,
    participants: people,
    ends_at: meeting.ends_at ? new Date(meeting.ends_at).toISOString() : null,
  };
}
