// services/meetingExtrasService.ts
// Momentos marcados, fotos anexadas, modelo de resumo e identificação de falantes.

import { invoke } from "@tauri-apps/api/core";
import type { Attachment, Meeting } from "@/types";

/** Marca o momento atual da gravação como importante. Devolve o instante (ms). */
export async function markHighlight(): Promise<number> {
  return await invoke<number>("mark_highlight");
}

/** Reduz a foto (máx. 1600 px, JPEG) antes de salvar — fotos de celular passam de 5 MB. */
export async function shrinkImage(blob: Blob, maxSide = 1600): Promise<string> {
  const bitmap = await createImageBitmap(blob);
  const scale = Math.min(1, maxSide / Math.max(bitmap.width, bitmap.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(bitmap.width * scale);
  canvas.height = Math.round(bitmap.height * scale);
  canvas.getContext("2d")!.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  return canvas.toDataURL("image/jpeg", 0.85).replace(/^data:image\/jpeg;base64,/, "");
}

/** Anexa uma foto. `meetingId = null` → gravação em andamento. */
export async function addAttachment(meetingId: string | null, file: Blob, fileName: string): Promise<Attachment> {
  const dataBase64 = await shrinkImage(file);
  return await invoke<Attachment>("add_attachment", { meetingId, fileName, dataBase64 });
}

/** Foto como data URL (para <img>). */
export async function getAttachment(meetingId: string, attachmentId: string): Promise<string> {
  return await invoke<string>("get_attachment", { meetingId, attachmentId });
}

export async function deleteAttachment(meetingId: string, attachmentId: string): Promise<Meeting> {
  return await invoke<Meeting>("delete_attachment", { meetingId, attachmentId });
}

/** Troca o modelo de resumo de uma reunião salva (`null` = template do tipo de reunião). */
export async function setMeetingTemplate(meetingId: string, templateId: string | null): Promise<Meeting> {
  return await invoke<Meeting>("set_meeting_template", { meetingId, templateId });
}

/** Identifica quem falou no áudio da chamada. Devolve quantos trechos ganharam nome. */
export async function identifySpeakers(meetingId: string): Promise<number> {
  return await invoke<number>("identify_meeting_speakers", { meetingId });
}

/** "mm:ss" a partir de ms */
export function fmtOffset(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}
