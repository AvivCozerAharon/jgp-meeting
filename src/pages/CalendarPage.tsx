// pages/CalendarPage.tsx
// Agenda do Outlook (via JGRC) por semana: reuniões com status no CRM e a gravação
// vinculada. Daqui dá para gravar já vinculado, vincular depois uma gravação feita
// sem vínculo e abrir o registro no JGRC.

import React, { useCallback, useEffect, useMemo, useState } from "react";
import clsx from "clsx";
import {
  CalendarDays, ChevronLeft, ChevronRight, RefreshCw, Mic, Link2, ExternalLink, FileText,
  MapPin, Video, Building2, Users, Send, Check, AlertCircle, X, HelpCircle, Copy,
} from "lucide-react";
import type { CalendarLink, CalendarMeeting, CalendarParticipant, Meeting } from "@/types";
import { fetchCalendarRange, openJgrcUrl, openJoinUrl, resendCalendarDraft, toCalendarLink } from "@/services/calendarService";
import { listMeetings } from "@/services/storageService";
import { LinkMeetingModal, type LinkResult } from "@/components/LinkMeetingModal";

interface Props {
  isRecording: boolean;
  onRecord: (link: CalendarLink) => void;
  onOpenMeeting: (id: string) => void;
}

const DAY_MS = 24 * 60 * 60 * 1000;

function startOfWeek(d: Date): Date {
  const day = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const offset = (day.getDay() + 6) % 7; // segunda = 0
  return new Date(day.getTime() - offset * DAY_MS);
}

const hhmm = (iso: string) => new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
const sameDay = (a: Date, b: Date) => a.toDateString() === b.toDateString();

const STATUS: Record<CalendarMeeting["status"], { label: string; css: string }> = {
  pending: { label: "Sem gravação", css: "" },
  draft: { label: "Rascunho no JGRC", css: "tag-warn" },
  registered: { label: "Registrada", css: "tag-green" },
  ignored: { label: "Ignorada", css: "" },
};

export const CalendarPage: React.FC<Props> = ({ isRecording, onRecord, onOpenMeeting }) => {
  const [weekStart, setWeekStart] = useState(() => startOfWeek(new Date()));
  const [meetings, setMeetings] = useState<CalendarMeeting[]>([]);
  const [baseUrl, setBaseUrl] = useState("");
  const [shared, setShared] = useState<boolean | null>(null);
  const [loading, setLoading] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recordings, setRecordings] = useState<Meeting[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [linking, setLinking] = useState<CalendarMeeting | null>(null);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);

  const weekEnd = useMemo(() => new Date(weekStart.getTime() + 7 * DAY_MS - 1), [weekStart]);

  const load = useCallback(async (sync: boolean) => {
    sync ? setSyncing(true) : setLoading(true);
    try {
      const res = await fetchCalendarRange(weekStart, weekEnd, sync);
      setMeetings(res.meetings);
      if (res.base_url) setBaseUrl(res.base_url);
      if (res.calendar_shared !== null) setShared(res.calendar_shared);
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      sync ? setSyncing(false) : setLoading(false);
    }
  }, [weekStart, weekEnd]);

  const loadRecordings = useCallback(() => {
    listMeetings().then(setRecordings).catch(console.error);
  }, []);

  // Mostra o que o JGRC já tem e, em seguida, relê a semana no Outlook
  useEffect(() => {
    setSelectedId(null);
    load(false).then(() => load(true));
  }, [load]);
  useEffect(() => { loadRecordings(); }, [loadRecordings]);

  const recordingByCalendarId = useMemo(() => {
    const map = new Map<number, Meeting>();
    for (const r of recordings) if (r.calendar_meeting_id != null) map.set(r.calendar_meeting_id, r);
    return map;
  }, [recordings]);

  const days = useMemo(() => {
    const out: { date: Date; items: CalendarMeeting[] }[] = [];
    for (let i = 0; i < 7; i++) {
      const date = new Date(weekStart.getTime() + i * DAY_MS);
      const items = meetings.filter((m) => sameDay(new Date(m.starts_at), date));
      const weekend = i >= 5;
      if (!weekend || items.length > 0) out.push({ date, items });
    }
    return out;
  }, [meetings, weekStart]);

  // Seleção padrão: a próxima reunião (ou a última da semana)
  useEffect(() => {
    if (selectedId != null || meetings.length === 0) return;
    const now = Date.now();
    const next = meetings.find((m) => new Date(m.ends_at ?? m.starts_at).getTime() >= now) ?? meetings[meetings.length - 1];
    setSelectedId(next.id);
  }, [meetings, selectedId]);

  const selected = meetings.find((m) => m.id === selectedId) ?? null;
  const today = new Date();
  const isCurrentWeek = sameDay(startOfWeek(today), weekStart);
  const fmtDay = (d: Date) => d.toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });

  const handleLinked = (r: LinkResult) => {
    setLinking(null);
    loadRecordings();
    load(false);
    setNotice(r.draftError
      ? { ok: false, text: `Gravação vinculada, mas o rascunho não foi enviado: ${r.draftError}` }
      : { ok: true, text: r.draftUrl ? "Gravação vinculada e rascunho enviado ao JGRC." : "Gravação vinculada." });
  };

  return (
    <div className="flex flex-col h-full bg-surface-100 dark:bg-surface-950">
      <div className="page-header">
        <div>
          <div className="page-title">Agenda</div>
          <div className="page-sub">Semana de {fmtDay(weekStart)} a {fmtDay(weekEnd)} · Outlook</div>
        </div>
        <div className="flex-1" />
        <div className="flex items-center gap-1.5">
          <button className="btn btn-sm" onClick={() => setWeekStart(new Date(weekStart.getTime() - 7 * DAY_MS))} title="Semana anterior">
            <ChevronLeft className="w-4 h-4" />
          </button>
          <button className="btn btn-sm" disabled={isCurrentWeek} onClick={() => setWeekStart(startOfWeek(new Date()))}>Hoje</button>
          <button className="btn btn-sm" onClick={() => setWeekStart(new Date(weekStart.getTime() + 7 * DAY_MS))} title="Próxima semana">
            <ChevronRight className="w-4 h-4" />
          </button>
          <button className="btn btn-sm btn-ghost" onClick={() => load(true)} disabled={syncing} title="Reler a agenda no Outlook">
            <RefreshCw className={clsx("w-3.5 h-3.5", syncing && "animate-spin")} /> {syncing ? "Atualizando…" : "Atualizar"}
          </button>
        </div>
      </div>

      {(error || shared === false || notice) && (
        <div className="px-6 pt-4 flex flex-col gap-2 flex-shrink-0">
          {error && <Banner ok={false} text={`Não foi possível ler a agenda: ${error}`} />}
          {shared === false && <Banner ok={false} text="Sua agenda não está compartilhada com ri@jgp.com.br. No Outlook: compartilhar calendário → ri@jgp.com.br → “Pode exibir todos os detalhes”." />}
          {notice && <Banner ok={notice.ok} text={notice.text} onClose={() => setNotice(null)} />}
        </div>
      )}

      <div className="flex-1 min-h-0 grid grid-cols-[1fr_340px] gap-5 p-6">
        {/* ── Semana ───────────────────────────────────────────────────── */}
        <div className="overflow-y-auto pr-1">
          {loading && meetings.length === 0 ? (
            <p className="text-sm text-surface-500">Carregando…</p>
          ) : days.map(({ date, items }) => {
            const isToday = sameDay(date, today);
            return (
              <div key={date.toISOString()} className="mb-4">
                <div className={clsx("flex items-center gap-2 mb-2 text-[11px] font-bold uppercase tracking-wider",
                                     isToday ? "text-primary-500" : "text-surface-400")}>
                  {date.toLocaleDateString("pt-BR", { weekday: "long", day: "2-digit", month: "2-digit" })}
                  {isToday && <span className="tag tag-green !py-0">hoje</span>}
                  <span className="flex-1 h-px bg-surface-200 dark:bg-surface-800" />
                </div>
                {items.length === 0 ? (
                  <p className="text-xs text-surface-400 pl-1 pb-1">Sem reuniões.</p>
                ) : items.map((m) => {
                  const start = new Date(m.starts_at).getTime();
                  const end = new Date(m.ends_at ?? m.starts_at).getTime() || start + 3600000;
                  const live = Date.now() >= start && Date.now() <= end;
                  const recording = recordingByCalendarId.get(m.id);
                  return (
                    <button key={m.id} onClick={() => setSelectedId(m.id)}
                            className={clsx("card w-full flex items-center gap-4 px-4 py-3 mb-2 text-left transition-colors",
                                            selectedId === m.id ? "!border-primary-500 ring-1 ring-primary-500" : "hover:!border-surface-300 dark:hover:!border-surface-700",
                                            m.status === "ignored" && "opacity-60")}>
                      <div className="w-14 flex-shrink-0">
                        <div className="font-mono font-semibold text-[15px] text-surface-950 dark:text-surface-100">{hhmm(m.starts_at)}</div>
                        <div className="text-[11px] text-surface-500">{m.ends_at ? `até ${hhmm(m.ends_at)}` : ""}</div>
                      </div>
                      <div className="flex-1 min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="font-semibold text-[13.5px] truncate text-surface-900 dark:text-surface-100">{m.subject || "Reunião"}</span>
                          {live && <span className="tag tag-red !py-0">agora</span>}
                        </div>
                        <div className="text-xs text-surface-500 truncate mt-0.5">
                          {[m.client?.name, m.online ? "Online" : m.location, m.attendees.length ? `${m.attendees.length} externo(s)` : null].filter(Boolean).join(" · ")}
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5 flex-shrink-0">
                        {m.participants && m.participants.length > 0 && (
                          <span className="flex mr-1" title={m.participants.map((p) => p.name || p.email).join(", ")}>
                            {[...m.participants].sort((a, b) => Number(a.internal) - Number(b.internal)).slice(0, 4).map((p) => (
                              <span key={p.email}
                                    className={clsx("w-6 h-6 -ml-1.5 first:ml-0 rounded-full border-2 border-white dark:border-surface-900 flex items-center justify-center text-[9px] font-bold",
                                                    p.internal ? "bg-surface-200 dark:bg-surface-700 text-surface-700 dark:text-surface-200" : "bg-regia text-white",
                                                    p.response === "declined" && "opacity-40")}>
                                {initials(p)}
                              </span>
                            ))}
                            {m.participants.length > 4 && (
                              <span className="w-6 h-6 -ml-1.5 rounded-full border-2 border-white dark:border-surface-900 bg-surface-100 dark:bg-surface-800 text-[9px] font-bold text-surface-500 flex items-center justify-center">
                                +{m.participants.length - 4}
                              </span>
                            )}
                          </span>
                        )}
                        {recording && <span className="tag"><Mic className="w-3 h-3" /> Gravada</span>}
                        <span className={clsx("tag", STATUS[m.status].css)}>{STATUS[m.status].label}</span>
                      </div>
                    </button>
                  );
                })}
              </div>
            );
          })}
        </div>

        {/* ── Detalhe ──────────────────────────────────────────────────── */}
        <div className="overflow-y-auto">
          {selected ? (
            <Detail
              meeting={selected}
              recording={recordingByCalendarId.get(selected.id)}
              baseUrl={baseUrl}
              isRecording={isRecording}
              onRecord={() => onRecord(toCalendarLink(selected))}
              onOpenMeeting={onOpenMeeting}
              onLink={() => setLinking(selected)}
              onDraftSent={(ok, text) => { setNotice({ ok, text }); load(false); loadRecordings(); }}
            />
          ) : (
            <div className="card p-6 text-center text-sm text-surface-500">
              <CalendarDays className="w-8 h-8 mx-auto mb-2 text-surface-300" />
              {meetings.length === 0 && !loading ? "Nenhuma reunião nesta semana." : "Selecione uma reunião."}
            </div>
          )}
        </div>
      </div>

      {linking && (
        <LinkMeetingModal mode="recording" calendarMeeting={linking} onClose={() => setLinking(null)} onLinked={handleLinked} />
      )}
    </div>
  );
};

const Banner: React.FC<{ ok: boolean; text: string; onClose?: () => void }> = ({ ok, text, onClose }) => (
  <div className={clsx("flex items-start gap-2 p-3 rounded-xl text-sm",
                       ok ? "bg-primary-500/10 text-primary-700 dark:text-primary-300" : "bg-red-500/10 text-red-700 dark:text-red-400")}>
    {ok ? <Check className="w-4 h-4 mt-0.5 flex-shrink-0" /> : <AlertCircle className="w-4 h-4 mt-0.5 flex-shrink-0" />}
    <span className="flex-1">{text}</span>
    {onClose && <button onClick={onClose} className="opacity-60 hover:opacity-100 text-xs">fechar</button>}
  </div>
);

interface DetailProps {
  meeting: CalendarMeeting;
  recording?: Meeting;
  baseUrl: string;
  isRecording: boolean;
  onRecord: () => void;
  onOpenMeeting: (id: string) => void;
  onLink: () => void;
  onDraftSent: (ok: boolean, text: string) => void;
}

const Detail: React.FC<DetailProps> = ({ meeting: m, recording, baseUrl, isRecording, onRecord, onOpenMeeting, onLink, onDraftSent }) => {
  const [sending, setSending] = useState(false);
  const now = Date.now();
  const start = new Date(m.starts_at).getTime();
  const end = new Date(m.ends_at ?? m.starts_at).getTime() || start + 3600000;
  const canRecord = !recording && m.status === "pending" && now >= start - 30 * 60000 && now <= end + 15 * 60000;
  const open = (path?: string | null) => { if (path && baseUrl) openJgrcUrl(baseUrl + path).catch(console.error); };

  const sendDraft = async () => {
    if (!recording) return;
    setSending(true);
    try {
      await resendCalendarDraft(recording.id);
      onDraftSent(true, "Rascunho enviado ao JGRC.");
    } catch (e) {
      onDraftSent(false, `Rascunho não enviado: ${e}`);
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="flex flex-col gap-4">
      <div className="card p-5 flex flex-col gap-3">
        <div>
          <div className="font-semibold text-[15px] text-surface-950 dark:text-surface-100 leading-snug">{m.subject || "Reunião"}</div>
          <div className="text-xs text-surface-500 mt-1">
            {new Date(m.starts_at).toLocaleDateString("pt-BR", { weekday: "long", day: "2-digit", month: "long" })} · {hhmm(m.starts_at)}{m.ends_at ? `–${hhmm(m.ends_at)}` : ""}
          </div>
        </div>
        <div className="flex flex-col gap-1.5 text-[13px] text-surface-700 dark:text-surface-300">
          {m.client && <Row icon={<Building2 className="w-3.5 h-3.5" />}><b>{m.client.name}</b></Row>}
          {m.online ? <Row icon={<Video className="w-3.5 h-3.5" />}>Online</Row>
            : m.location ? <Row icon={<MapPin className="w-3.5 h-3.5" />}>{m.location}</Row> : null}
          {!m.participants && (
            <Row icon={<Users className="w-3.5 h-3.5" />}>
              {m.attendees.length > 0
                ? <>{m.attendees.map((a) => a.name || a.email).join(", ")}{m.internal_count ? ` + ${m.internal_count} da JGP/Régia` : ""}</>
                : <>Só participantes da JGP/Régia{m.internal_count ? ` (${m.internal_count})` : ""}</>}
            </Row>
          )}
        </div>
        <div className="flex items-center gap-2 flex-wrap">
          <span className={clsx("tag", STATUS[m.status].css)}>{STATUS[m.status].label}</span>
          <span className="flex-1" />
          {m.join_url && (
            <button className="btn btn-sm" onClick={() => openJoinUrl(m.join_url!).catch(console.error)}>
              <Video className="w-3.5 h-3.5" /> Entrar na reunião
            </button>
          )}
        </div>
      </div>

      {m.participants && m.participants.length > 0 && <Participants list={m.participants} />}

      <div className="card p-5 flex flex-col gap-2.5">
        <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">Gravação</div>
        {recording ? (
          <>
            <button className="text-left p-3 rounded-lg bg-surface-50 dark:bg-surface-850 border border-surface-200 dark:border-surface-800 hover:border-primary-500"
                    onClick={() => onOpenMeeting(recording.id)}>
              <div className="flex items-center gap-2 text-[13px] font-medium text-surface-900 dark:text-surface-100">
                <Mic className="w-3.5 h-3.5 text-primary-500" /> <span className="truncate">{recording.title}</span>
              </div>
              <div className="text-xs text-surface-500 mt-0.5">
                {hhmm(recording.started_at)} · {Math.max(1, Math.round(recording.duration_secs / 60))} min{recording.summary ? " · com resumo" : ""}
              </div>
            </button>
            <button className="btn btn-sm" onClick={() => onOpenMeeting(recording.id)}><FileText className="w-3.5 h-3.5" /> Abrir no histórico</button>
            {m.status === "pending" && (
              <button className="btn btn-sm btn-accent" disabled={sending} onClick={sendDraft}>
                <Send className="w-3.5 h-3.5" /> {sending ? "Enviando…" : "Enviar rascunho ao JGRC"}
              </button>
            )}
          </>
        ) : canRecord ? (
          <>
            <p className="text-xs text-surface-500">A gravação já nasce vinculada e vira rascunho no JGRC ao final.</p>
            <button className="btn btn-accent" disabled={isRecording} onClick={onRecord}>
              <Mic className="w-4 h-4" /> {isRecording ? "Já existe uma gravação em andamento" : "Gravar agora"}
            </button>
            <button className="btn btn-sm btn-ghost" onClick={onLink}><Link2 className="w-3.5 h-3.5" /> Vincular gravação já feita</button>
          </>
        ) : m.status === "registered" ? (
          <p className="text-xs text-surface-500">Registrada no JGRC sem gravação do JGP Meeting.</p>
        ) : start > now ? (
          <p className="text-xs text-surface-500">O botão de gravar aparece 30 min antes do início, e o aviso abre sozinho na hora.</p>
        ) : (
          <>
            <p className="text-xs text-surface-500">Gravou essa reunião sem vincular? Vincule agora: o resumo e as ações vão como rascunho para o JGRC.</p>
            <button className="btn btn-sm btn-accent" onClick={onLink}><Link2 className="w-3.5 h-3.5" /> Vincular gravação</button>
          </>
        )}
      </div>

      {(m.event_path || m.register_path) && (
        <div className="card p-5 flex flex-col gap-2.5">
          <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">JGRC</div>
          {m.event_path ? (
            <button className="btn btn-sm" onClick={() => open(m.event_path)}><ExternalLink className="w-3.5 h-3.5" /> Ver evento registrado</button>
          ) : (
            <button className={clsx("btn btn-sm", m.status === "draft" && "btn-accent")} onClick={() => open(m.register_path)}>
              <ExternalLink className="w-3.5 h-3.5" /> {m.status === "draft" ? "Revisar e registrar" : "Registrar sem gravação"}
            </button>
          )}
        </div>
      )}
    </div>
  );
};

const RESPONSE: Record<string, { label: string; css: string; icon: React.ReactNode }> = {
  accepted: { label: "Aceitou", css: "text-primary-500", icon: <Check className="w-3 h-3" /> },
  organizer: { label: "Organizador", css: "text-primary-500", icon: <Check className="w-3 h-3" /> },
  declined: { label: "Recusou", css: "text-red-500", icon: <X className="w-3 h-3" /> },
  tentativelyAccepted: { label: "Talvez", css: "text-amber-500", icon: <HelpCircle className="w-3 h-3" /> },
};

function initials(p: CalendarParticipant): string {
  const label = p.name || p.email.split("@")[0];
  const parts = label.split(/[\s._-]+/).filter(Boolean);
  return (parts.length > 1 ? parts[0][0] + parts[parts.length - 1][0] : label.slice(0, 2)).toUpperCase();
}

const Participants: React.FC<{ list: CalendarParticipant[] }> = ({ list }) => {
  const [copied, setCopied] = useState(false);
  const external = list.filter((p) => !p.internal);
  const internal = list.filter((p) => p.internal);
  const accepted = list.filter((p) => p.response === "accepted" || p.organizer).length;

  const copyEmails = () => {
    navigator.clipboard.writeText(external.map((p) => p.email).join("; ")).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    }).catch(console.error);
  };

  const group = (title: string, items: CalendarParticipant[], ext: boolean) => items.length > 0 && (
    <div>
      <div className="text-[11px] font-semibold uppercase tracking-wider text-surface-400 mb-1.5">{title} · {items.length}</div>
      <div className="flex flex-col gap-2">
        {items.map((p) => {
          const r = p.organizer ? RESPONSE.organizer : RESPONSE[p.response ?? ""];
          return (
            <div key={p.email} className={clsx("flex items-center gap-2.5", p.response === "declined" && "opacity-50")}>
              <span className={clsx("w-7 h-7 rounded-full flex items-center justify-center text-[10px] font-bold flex-shrink-0",
                                    ext ? "bg-regia text-white" : "bg-surface-200 dark:bg-surface-700 text-surface-700 dark:text-surface-200")}>
                {initials(p)}
              </span>
              <div className="flex-1 min-w-0">
                <div className="text-[13px] font-medium truncate text-surface-900 dark:text-surface-100">
                  {p.name || p.email}
                  {p.optional && <span className="font-normal text-surface-400"> · opcional</span>}
                </div>
                {p.name && <div className="text-[11.5px] text-surface-500 truncate select-text">{p.email}</div>}
              </div>
              <span className={clsx("flex items-center gap-1 text-[11px] font-medium flex-shrink-0", r ? r.css : "text-surface-400")}>
                {r ? <>{r.icon}{r.label}</> : "Sem resposta"}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );

  return (
    <div className="card p-5 flex flex-col gap-3.5">
      <div className="flex items-center gap-2">
        <Users className="w-4 h-4 text-surface-500" />
        <span className="font-semibold text-sm text-surface-900 dark:text-surface-100">Participantes</span>
        <span className="text-xs text-surface-500">{accepted} de {list.length} confirmados</span>
        <span className="flex-1" />
        {external.length > 0 && (
          <button className="text-xs text-surface-500 hover:text-surface-800 dark:hover:text-surface-200 flex items-center gap-1" onClick={copyEmails}>
            {copied ? <><Check className="w-3 h-3" /> Copiado</> : <><Copy className="w-3 h-3" /> Copiar e-mails</>}
          </button>
        )}
      </div>
      {group("Externos", external, true)}
      {group("JGP / Régia", internal, false)}
    </div>
  );
};

const Row: React.FC<{ icon: React.ReactNode; children: React.ReactNode }> = ({ icon, children }) => (
  <div className="flex items-start gap-2"><span className="text-surface-400 mt-0.5">{icon}</span><span className="min-w-0">{children}</span></div>
);
