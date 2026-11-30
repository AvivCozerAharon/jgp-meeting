// services/calendarService.ts
// Agenda do Outlook do usuário, lida pelo JGRC (calendar_meetings) com a sessão
// JGRC do app. Usada para avisar na hora da reunião e gravar já vinculado.

import { invoke } from "@tauri-apps/api/core";
import type { CalendarMeeting, CalendarLink } from "@/types";

export interface MyMeetingsResponse {
  /** null quando não houve sincronização nesta chamada; false = agenda não compartilhada */
  calendar_shared: boolean | null;
  meetings: CalendarMeeting[];
}

/** Reuniões do usuário logado no JGRC (janela -12h..+12h). `sync` relê a agenda na hora. */
export async function fetchMyMeetings(sync: boolean): Promise<MyMeetingsResponse> {
  return await invoke<MyMeetingsResponse>("jgrc_my_meetings", { sync });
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

export function toCalendarLink(meeting: CalendarMeeting): CalendarLink {
  return { id: meeting.id, subject: meeting.subject, client_name: meeting.client?.name ?? null };
}
