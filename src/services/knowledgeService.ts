// services/knowledgeService.ts
// Perguntas (todas as reuniões / ao vivo), mapa da reunião, memória, receitas e importar áudio.

import { invoke } from "@tauri-apps/api/core";

export interface AskSource {
  n: number;
  meeting_id: string;
  title: string;
  date: string;
  /** null = resumo da reunião */
  timestamp_ms: number | null;
  excerpt: string;
}

export interface AskAnswer {
  answer: string;
  sources: AskSource[];
}

export interface MemoryFact {
  id: string;
  subject: string;
  text: string;
  status: "active" | "suggested";
  source_meeting_id?: string | null;
  created_at: string;
}

export interface Recipe {
  id: string;
  command: string;
  name: string;
  prompt: string;
}

export interface MeetingVisual {
  headline?: string;
  client?: string;
  interest?: number;
  interest_label?: string;
  topics?: { title: string; points: string[] }[];
  numbers?: { label: string; value: string }[];
  objections?: string[];
  next_steps?: { who: string; what: string; when?: string }[];
}

export const askAllMeetings = (question: string) => invoke<AskAnswer>("ask_all_meetings", { question });
export const askLive = (question: string) => invoke<string>("ask_live", { question });
export const generateMeetingVisual = (meetingId: string) => invoke<MeetingVisual>("generate_meeting_visual", { meetingId });

export const getMemory = () => invoke<MemoryFact[]>("get_memory");
export const saveMemoryFact = (fact: { id?: string | null; subject: string; text: string; status?: string }) =>
  invoke<void>("save_memory_fact", { id: fact.id ?? null, subject: fact.subject, text: fact.text, status: fact.status ?? null });
export const deleteMemoryFact = (id: string) => invoke<void>("delete_memory_fact", { id });
export const suggestMemoryFromMeeting = (meetingId: string) => invoke<number>("suggest_memory_from_meeting", { meetingId });

export const getRecipes = () => invoke<Recipe[]>("get_recipes");
export const saveRecipes = (recipes: Recipe[]) => invoke<void>("save_recipes", { recipes });

export const deleteMeetingSegments = (meetingId: string, keys: [string, number][]) =>
  invoke<number>("delete_meeting_segments", { meetingId, keys });

export const pickAudioFile = () => invoke<string | null>("pick_audio_file");
export const importAudioFile = (path: string, title?: string) => invoke<string>("import_audio_file", { path, title: title ?? null });

/** Partes de uma resposta: texto, citação [n] ou horário [mm:ss]. */
export type AnswerPart = { kind: "text"; text: string } | { kind: "cite"; n: number } | { kind: "time"; ms: number; label: string };

export function parseAnswer(answer: string): AnswerPart[] {
  const parts: AnswerPart[] = [];
  const re = /\[(\d{1,3})\]|\[(\d{1,2}):(\d{2})(?::(\d{2}))?\]/g;
  let last = 0;
  for (let m = re.exec(answer); m; m = re.exec(answer)) {
    if (m.index > last) parts.push({ kind: "text", text: answer.slice(last, m.index) });
    if (m[1]) {
      parts.push({ kind: "cite", n: Number(m[1]) });
    } else {
      const [a, b, c] = [Number(m[2]), Number(m[3]), m[4] ? Number(m[4]) : null];
      const ms = c === null ? (a * 60 + b) * 1000 : (a * 3600 + b * 60 + c) * 1000;
      parts.push({ kind: "time", ms, label: m[0].slice(1, -1) });
    }
    last = m.index + m[0].length;
  }
  if (last < answer.length) parts.push({ kind: "text", text: answer.slice(last) });
  return parts;
}
