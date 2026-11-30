// MeetingPrompt.tsx
// Janelinha sempre visível aberta na hora de uma reunião com cliente da agenda:
// "Gravar reunião com X?" — 1 clique inicia a gravação já vinculada à reunião.

import { useEffect, useLayoutEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { Mic, X } from "lucide-react";
import jgpLogo from "../assets/marca-jgp-white.png";
import type { CalendarMeeting } from "@/types";
import { toCalendarLink } from "@/services/calendarService";

function hhmm(iso: string | null): string {
  if (!iso) return "";
  return new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

export const MeetingPrompt = () => {
  const [meeting, setMeeting] = useState<CalendarMeeting | null>(null);

  useLayoutEffect(() => {
    document.documentElement.style.setProperty("background", "transparent", "important");
    document.body.style.setProperty("background", "transparent", "important");
    document.documentElement.className = "";
    document.body.className = "";
  }, []);

  useEffect(() => {
    invoke<CalendarMeeting | null>("get_meeting_prompt").then(setMeeting).catch(console.error);
    const unlisten = listen<CalendarMeeting>("meeting-prompt-updated", (e) => setMeeting(e.payload));
    return () => { unlisten.then((fn) => fn()); };
  }, []);

  const close = () => invoke("close_meeting_prompt").catch(() => {});

  const record = async () => {
    if (!meeting) return;
    await emit("start-linked-recording", toCalendarLink(meeting));
    close();
  };

  if (!meeting) return null;

  const who = meeting.client?.name
    ?? meeting.attendees.map((a) => a.name || a.email).slice(0, 2).join(", ");

  return (
    <div
      data-tauri-drag-region
      className="h-screen w-screen flex items-center gap-3 px-3 rounded-xl text-white select-none"
      style={{ background: "rgba(12,15,23,0.96)", border: "1px solid rgba(47,185,9,0.5)" }}
    >
      <img src={jgpLogo} alt="JGP" className="h-5 opacity-90 pointer-events-none" />
      <div className="flex-1 min-w-0 pointer-events-none">
        <div className="text-[11px] text-white/60">Reunião começando · {hhmm(meeting.starts_at)}</div>
        <div className="text-sm font-semibold truncate">{meeting.subject || "Reunião"}</div>
        {who && <div className="text-[11px] text-white/70 truncate">{who}</div>}
      </div>
      <button
        onClick={record}
        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-[#2fb909] hover:bg-[#269507]"
      >
        <Mic className="w-3.5 h-3.5" /> Gravar
      </button>
      <button onClick={close} title="Agora não" className="p-1.5 rounded-lg text-white/60 hover:text-white hover:bg-white/10">
        <X className="w-4 h-4" />
      </button>
    </div>
  );
};
