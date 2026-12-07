// pages/HistoryPage.tsx
// Histórico (redesign): lista à esquerda + detalhe à direita.
// Detalhe com abas Resumo / Ações / Transcrição / Perguntas / E-mail e
// coluna lateral com o status no JGRC, tags e arquivo (exportar / excluir).

import React, { useState, useEffect, useRef, useMemo } from "react";
import clsx from "clsx";
import {
  Clock, RefreshCw, Calendar, AlertCircle, X, Mail, LayoutList, Search, MessageCircle,
  Pencil, Check, Upload, ExternalLink, ListChecks, FileText, Trash2, Building2, CalendarDays, Link2, Send,
  Sparkles, Bookmark, Users, FileAudio, Map as MapIcon,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { pickAudioFile, importAudioFile } from "@/services/knowledgeService";
import { MeetingVisualView } from "@/components/MeetingVisualView";
import { LinkMeetingModal } from "@/components/LinkMeetingModal";
import { PhotoStrip } from "@/components/PhotoStrip";
import { MeetingTimeline } from "@/components/MeetingTimeline";
import { fmtOffset, identifySpeakers, setMeetingTemplate } from "@/services/meetingExtrasService";
import { useMeetingHistory } from "@/hooks/useMeetingHistory";
import { useDraining } from "@/hooks/useDraining";
import { SummaryPanel } from "@/components/SummaryPanel";
import { LoadingOverlay } from "@/components/LoadingSpinner";
import { ExportMenu } from "@/components/ExportMenu";
import { FollowupEmail } from "@/components/FollowupEmail";
import { TranscriptQA } from "@/components/TranscriptQA";
import { JgrcExportModal } from "@/components/JgrcExportModal";
import { TagPicker } from "@/components/TagPicker";
import { TranscriptionPanel } from "@/components/TranscriptionPanel";
import { MeetingStatusTag } from "@/pages/MainPage";
import { getSettings, getTags, formatMeetingDate, formatMeetingDuration } from "@/services/storageService";
import { linkCalendarMeeting, openJgrcUrl, resendCalendarDraft } from "@/services/calendarService";
import type { Meeting, AppSettings, Tag } from "@/types";
import { MEETING_TYPE_LABELS } from "@/types";

interface HistoryPageProps {
  /** Reunião a abrir ao entrar (vinda da tela Gravar / Perguntar) */
  focusMeetingId?: string | null;
  /** Instante a mostrar na transcrição (fonte citada no Perguntar) */
  focusTimestamp?: number | null;
  /** Muda a cada pedido de foco (abrir a mesma reunião de novo) */
  focusNonce?: number;
}

/** "Hoje", "Ontem" ou a data por extenso — agrupa a lista */
function dayLabel(iso: string): string {
  const d = new Date(iso);
  const today = new Date();
  const yesterday = new Date();
  yesterday.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Hoje";
  if (d.toDateString() === yesterday.toDateString()) return "Ontem";
  return d.toLocaleDateString("pt-BR", { weekday: "short", day: "2-digit", month: "short", year: "numeric" });
}

function hhmm(iso: string): string {
  return new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

export const HistoryPage: React.FC<HistoryPageProps> = ({ focusMeetingId, focusTimestamp, focusNonce }) => {
  const [state, actions] = useMeetingHistory();
  const { meetings, allMeetings, isLoading, selectedMeeting, isGeneratingSummary, error, searchQuery } = state;
  const draining = useDraining();

  const [allTags, setAllTags] = useState<Tag[]>([]);
  const [activeTagFilter, setActiveTagFilter] = useState<string | null>(null);

  useEffect(() => {
    getTags().then(setAllTags).catch(console.error);
  }, []);

  const isDrainingMeeting = (id: string) => draining.isDraining && draining.meetingId === id;

  const handleOpenMeeting = (id: string) => {
    if (isDrainingMeeting(id)) return;
    actions.selectMeeting(id);
  };

  // Abre a reunião pedida pela tela Gravar; senão, a mais recente
  const autoSelected = useRef(false);
  const [seekRequest, setSeekRequest] = useState<{ id: string; ts: number; nonce: number } | null>(null);
  useEffect(() => {
    if (focusMeetingId) {
      autoSelected.current = true;
      actions.selectMeeting(focusMeetingId);
      setSeekRequest(focusTimestamp != null ? { id: focusMeetingId, ts: focusTimestamp, nonce: focusNonce ?? Date.now() } : null);
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusMeetingId, focusNonce]);

  // ── Importar áudio (gravado fora do app) ──
  const [importing, setImporting] = useState<{ id: string; stage: string } | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  useEffect(() => {
    const p = listen<{ meeting_id: string; stage: string; error?: string | null }>("import-progress", (e) => {
      const { meeting_id, stage, error } = e.payload;
      if (stage === "done" || stage === "error") {
        setImporting(null);
        if (error) setImportError(`Importação: ${error}`);
        actions.refresh();
        actions.selectMeeting(meeting_id);
      } else {
        setImporting({ id: meeting_id, stage });
      }
    });
    // Gravações que chegam sozinhas (Plaud, pasta vigiada): só atualiza a lista
    const others = [listen("plaud-synced", () => actions.refresh()), listen("inbox-imported", () => actions.refresh())];
    return () => {
      p.then((fn) => fn()).catch(() => {});
      others.forEach((o) => o.then((fn) => fn()).catch(() => {}));
    };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const handleImport = async () => {
    setImportError(null);
    try {
      const path = await pickAudioFile();
      if (!path) return;
      const id = await importAudioFile(path);
      setImporting({ id, stage: "transcribing" });
      actions.refresh();
      actions.selectMeeting(id);
    } catch (e) {
      setImportError(String(e));
    }
  };
  useEffect(() => {
    if (autoSelected.current || isLoading || selectedMeeting || allMeetings.length === 0) return;
    autoSelected.current = true;
    const first = allMeetings.find((m) => !isDrainingMeeting(m.id));
    if (first) actions.selectMeeting(first.id);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isLoading, allMeetings]);

  const filteredMeetings = useMemo(
    () => meetings.filter((m) => !activeTagFilter || (m.tags ?? []).includes(activeTagFilter)),
    [meetings, activeTagFilter]
  );

  const usedTags = useMemo(
    () => allTags.filter((tag) => allMeetings.some((m) => (m.tags ?? []).includes(tag.id))),
    [allTags, allMeetings]
  );

  const groups = useMemo(() => {
    const out: { label: string; items: Meeting[] }[] = [];
    for (const m of filteredMeetings) {
      const label = dayLabel(m.started_at);
      const last = out[out.length - 1];
      if (last && last.label === label) last.items.push(m);
      else out.push({ label, items: [m] });
    }
    return out;
  }, [filteredMeetings]);

  return (
    <div className="flex flex-col h-full bg-surface-100 dark:bg-surface-950">
      <div className="page-header">
        <div>
          <div className="page-title">Histórico</div>
          <div className="page-sub">
            {allMeetings.length === 0
              ? "Nenhuma gravação"
              : searchQuery || activeTagFilter
              ? `${filteredMeetings.length} de ${allMeetings.length} gravações`
              : `${allMeetings.length} gravações`}
          </div>
        </div>
        <div className="flex-1" />
        {importing && (
          <span className="flex items-center gap-1.5 text-xs text-surface-500">
            <RefreshCw className="w-3.5 h-3.5 animate-spin" />
            {importing.stage === "summarizing" ? "Resumindo o áudio importado…" : "Transcrevendo o áudio importado (alguns minutos)…"}
          </span>
        )}
        <button className="btn btn-sm" onClick={handleImport} disabled={!!importing}
                title="Áudio gravado no celular, gravador ou WhatsApp (mp3, m4a, wav, ogg, opus…): transcreve separando quem falou e resume">
          <FileAudio className="w-3.5 h-3.5" /> Importar áudio
        </button>
        <button className="btn btn-sm btn-ghost" onClick={actions.refresh} disabled={isLoading}>
          <RefreshCw className={clsx("w-3.5 h-3.5", isLoading && "animate-spin")} /> Atualizar
        </button>
      </div>

      {importError && (
        <div className="mx-6 mt-4 flex items-start gap-2 p-3 rounded-xl text-sm bg-red-500/10 text-red-700 dark:text-red-400 flex-shrink-0">
          <AlertCircle className="w-4 h-4 mt-0.5 flex-shrink-0" />
          <span className="flex-1">{importError}</span>
          <button onClick={() => setImportError(null)} className="opacity-60 hover:opacity-100"><X className="w-4 h-4" /></button>
        </div>
      )}

      {error && !selectedMeeting && (
        <div className="mx-6 mt-4 flex items-start gap-2 p-3 rounded-xl text-sm bg-red-500/10 text-red-700 dark:text-red-400 flex-shrink-0">
          <AlertCircle className="w-4 h-4 mt-0.5 flex-shrink-0" />
          <span className="flex-1">{error}</span>
          <button onClick={actions.clearError} className="opacity-60 hover:opacity-100"><X className="w-4 h-4" /></button>
        </div>
      )}

      <div className="flex-1 min-h-0 flex">
        {/* ── Lista ─────────────────────────────────────────────────────── */}
        <div className="w-[320px] flex-shrink-0 flex flex-col border-r border-surface-200 dark:border-surface-800 bg-white dark:bg-surface-900">
          <div className="p-3 flex flex-col gap-2 border-b border-surface-200 dark:border-surface-800">
            <div className="relative">
              <Search className="absolute left-3 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-surface-400 pointer-events-none" />
              <input
                type="text"
                value={searchQuery}
                onChange={(e) => actions.setSearchQuery(e.target.value)}
                placeholder="Buscar em títulos e transcrições…"
                className="input-base pl-9 pr-8"
              />
              {searchQuery && (
                <button onClick={() => actions.setSearchQuery("")}
                        className="absolute right-2.5 top-1/2 -translate-y-1/2 text-surface-400 hover:text-surface-600">
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>
            {usedTags.length > 0 && (
              <div className="flex flex-wrap gap-1">
                <button className={clsx("chip", activeTagFilter === null && "chip-on")} onClick={() => setActiveTagFilter(null)}>Todas</button>
                {usedTags.map((tag) => (
                  <button key={tag.id}
                          className={clsx("chip", activeTagFilter === tag.id && "chip-on")}
                          onClick={() => setActiveTagFilter(tag.id === activeTagFilter ? null : tag.id)}>
                    <span className="w-2 h-2 rounded-full" style={{ backgroundColor: tag.color }} />
                    {tag.name}
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="flex-1 overflow-y-auto">
            {isLoading ? (
              <LoadingOverlay message="Carregando reuniões..." className="h-40" />
            ) : filteredMeetings.length === 0 ? (
              <div className="p-6 text-center text-[13px] text-surface-500">
                {searchQuery || activeTagFilter ? "Nada encontrado." : "Suas gravações aparecem aqui."}
              </div>
            ) : groups.map((g) => (
              <div key={g.label}>
                <div className="px-4 pt-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-surface-400">{g.label}</div>
                {g.items.map((m) => {
                  const active = selectedMeeting?.id === m.id;
                  const busy = isDrainingMeeting(m.id);
                  return (
                    <button
                      key={m.id}
                      onClick={() => handleOpenMeeting(m.id)}
                      disabled={busy}
                      className={clsx(
                        "w-full text-left px-4 py-2.5 border-l-[3px] transition-colors",
                        active
                          ? "border-l-primary-500 bg-primary-500/10"
                          : "border-l-transparent hover:bg-surface-100 dark:hover:bg-surface-850",
                        busy && "opacity-60 cursor-wait"
                      )}
                    >
                      <div className="flex items-center gap-2">
                        <span className="flex-1 min-w-0 truncate text-[13.5px] font-semibold text-surface-900 dark:text-surface-100">{m.title}</span>
                        <span className="font-mono text-[11px] text-surface-400">{hhmm(m.started_at)}</span>
                      </div>
                      <div className="flex items-center gap-2 mt-1">
                        <span className="text-xs text-surface-500 truncate flex-1 min-w-0">
                          {busy
                            ? `Transcrevendo… ${Math.round(draining.progress)}%`
                            : [m.client_name, m.duration_secs > 0 ? formatMeetingDuration(m.duration_secs) : null].filter(Boolean).join(" · ")}
                        </span>
                        {(m.tags ?? []).slice(0, 3).map((id) => {
                          const tag = allTags.find((t) => t.id === id);
                          return tag ? <span key={id} className="w-2 h-2 rounded-full flex-shrink-0" style={{ backgroundColor: tag.color }} title={tag.name} /> : null;
                        })}
                        {(m.jgrc_event_id || m.jgrc_draft_url) && <MeetingStatusTag meeting={m} />}
                      </div>
                    </button>
                  );
                })}
              </div>
            ))}
          </div>
        </div>

        {/* ── Detalhe ───────────────────────────────────────────────────── */}
        <div className="flex-1 min-w-0">
          {selectedMeeting ? (
            <MeetingDetailView
              key={selectedMeeting.id}
              meeting={selectedMeeting}
              allTags={allTags}
              onGenerateSummary={actions.generateSummary}
              isGeneratingSummary={isGeneratingSummary}
              error={error}
              onClearError={actions.clearError}
              onUpdateMeta={actions.updateMeta}
              onDelete={async (id) => { await actions.remove(id); autoSelected.current = false; }}
              onReload={() => { actions.selectMeeting(selectedMeeting.id); actions.refresh(); }}
              onTagsChange={() => actions.refresh()}
              onTagsUpdated={(updated) => setAllTags(updated)}
              seekRequest={seekRequest?.id === selectedMeeting.id ? seekRequest : null}
              isImporting={importing?.id === selectedMeeting.id}
            />
          ) : !isLoading && (
            <div className="h-full flex flex-col items-center justify-center gap-3 text-center">
              <div className="w-14 h-14 rounded-2xl bg-surface-200 dark:bg-surface-850 flex items-center justify-center">
                <Clock className="w-7 h-7 text-surface-400" />
              </div>
              <p className="text-sm text-surface-500 max-w-xs">
                {allMeetings.length === 0 ? "Nenhuma reunião gravada ainda." : "Selecione uma reunião na lista."}
              </p>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

// ─── Vista de Detalhe ──────────────────────────────────────────────────────────

type DetailTab = "summary" | "map" | "actions" | "transcript" | "qa" | "email";

interface MeetingDetailViewProps {
  meeting: Meeting;
  allTags: Tag[];
  onGenerateSummary: (id: string, focus?: string) => Promise<void>;
  isGeneratingSummary: boolean;
  error: string | null;
  onClearError: () => void;
  onUpdateMeta: (id: string, title?: string, transcript?: string) => Promise<void>;
  onDelete: (id: string) => Promise<void>;
  /** Recarrega a reunião (depois de vincular/desvincular da agenda) */
  onReload: () => void;
  onTagsChange: (meetingId: string, newTagIds: string[]) => void;
  onTagsUpdated: (tags: Tag[]) => void;
  /** Ir até um instante da transcrição ao abrir (fonte do Perguntar) */
  seekRequest?: { ts: number; nonce: number } | null;
  /** Áudio importado ainda transcrevendo */
  isImporting?: boolean;
}

const MeetingDetailView: React.FC<MeetingDetailViewProps> = ({
  meeting, allTags, onGenerateSummary, isGeneratingSummary, error, onClearError,
  onUpdateMeta, onDelete, onReload, onTagsChange, onTagsUpdated, seekRequest, isImporting,
}) => {
  // Fonte citada no Perguntar: abre na Transcrição já no trecho (espera os segmentos chegarem)
  const segCount = meeting.segments?.length ?? 0;
  const lastSeek = useRef<number | null>(null);
  useEffect(() => {
    if (!seekRequest || segCount === 0 || lastSeek.current === seekRequest.nonce) return;
    lastSeek.current = seekRequest.nonce;
    seekTo(seekRequest.ts);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seekRequest?.nonce, segCount]);

  // Linha do tempo → vai para a aba Transcrição e rola até a fala daquele instante
  const seekTo = (ms: number) => {
    setTab("transcript");
    setTimeout(() => {
      const rows = Array.from(document.querySelectorAll<HTMLElement>("[data-ts]"));
      const target = rows.filter((r) => Number(r.dataset.ts) <= ms + 1500).pop() ?? rows[0];
      if (!target) return;
      target.scrollIntoView({ behavior: "smooth", block: "center" });
      target.classList.add("ring-2", "ring-primary-500");
      setTimeout(() => target.classList.remove("ring-2", "ring-primary-500"), 2000);
    }, 120);
  };

  // Versão em inglês do resumo e do e-mail
  const [summaryLang, setSummaryLang] = useState<"pt" | "en">("pt");
  const [translating, setTranslating] = useState(false);
  const [translateError, setTranslateError] = useState<string | null>(null);
  const [emailEn, setEmailEn] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  const translateSummary = async () => {
    setTranslating(true);
    setTranslateError(null);
    try {
      await invoke<string>("translate_meeting_summary", { meetingId: meeting.id });
      onReload();
    } catch (e) {
      setTranslateError(String(e));
    } finally {
      setTranslating(false);
    }
  };

  const translateEmail = async (text: string) => {
    setTranslating(true);
    setTranslateError(null);
    try {
      setEmailEn(await invoke<string>("translate_to_english", { text }));
    } catch (e) {
      setTranslateError(String(e));
    } finally {
      setTranslating(false);
    }
  };

  const copy = (key: string, text: string) => {
    navigator.clipboard.writeText(text).then(() => {
      setCopied(key);
      setTimeout(() => setCopied(null), 1500);
    }).catch(console.error);
  };

  const [speakersBusy, setSpeakersBusy] = useState(false);
  const [speakersMsg, setSpeakersMsg] = useState<string | null>(null);

  const runIdentifySpeakers = async () => {
    setSpeakersBusy(true);
    setSpeakersMsg(null);
    try {
      const n = await identifySpeakers(meeting.id);
      setSpeakersMsg(n > 0 ? `${n} trechos com nome. Gere o resumo de novo para usar os nomes.` : "Não foi possível separar as falas.");
      onReload();
    } catch (e) {
      setSpeakersMsg(String(e));
    } finally {
      setSpeakersBusy(false);
    }
  };

  // Áudio guardado porque a transcrição final falhou → dá para tentar de novo
  const [finalAudio, setFinalAudio] = useState(false);
  useEffect(() => {
    invoke<boolean>("has_final_pass_audio", { meetingId: meeting.id }).then(setFinalAudio).catch(() => setFinalAudio(false));
  }, [meeting.id, meeting.final_pass]);

  const runRetryFinalPass = async () => {
    setSpeakersBusy(true);
    setSpeakersMsg(null);
    try {
      const n = await invoke<number>("retry_final_pass", { meetingId: meeting.id });
      setSpeakersMsg(`${n} falas na transcrição final. Gere o resumo de novo para usar.`);
      onReload();
    } catch (e) {
      setSpeakersMsg(String(e));
    } finally {
      setSpeakersBusy(false);
    }
  };

  const [linkOpen, setLinkOpen] = useState(false);
  const [linkBusy, setLinkBusy] = useState(false);
  const [linkNotice, setLinkNotice] = useState<{ ok: boolean; text: string } | null>(null);

  const unlink = async () => {
    setLinkBusy(true);
    try {
      await linkCalendarMeeting(meeting.id, null);
      setLinkNotice(null);
      onReload();
    } catch (e) {
      setLinkNotice({ ok: false, text: String(e) });
    } finally {
      setLinkBusy(false);
    }
  };

  const sendDraft = async () => {
    setLinkBusy(true);
    try {
      await resendCalendarDraft(meeting.id);
      setLinkNotice({ ok: true, text: "Rascunho enviado ao JGRC." });
      onReload();
    } catch (e) {
      setLinkNotice({ ok: false, text: `Rascunho não enviado: ${e}` });
    } finally {
      setLinkBusy(false);
    }
  };
  const [tab, setTab] = useState<DetailTab>(meeting.summary ? "summary" : "transcript");
  const [settings, setSettings] = useState<Partial<AppSettings>>({});
  const [email, setEmail] = useState<string | null>(meeting.summary?.followup_email ?? null);

  const [editingTitle, setEditingTitle] = useState(false);
  const [titleValue, setTitleValue] = useState(meeting.title);
  const [isSavingTitle, setIsSavingTitle] = useState(false);
  const titleInputRef = useRef<HTMLInputElement>(null);

  const [jgrcModalOpen, setJgrcModalOpen] = useState(false);
  const [jgrcEventId, setJgrcEventId] = useState<string | null>(meeting.jgrc_event_id ?? null);
  const [jgrcEventUrl, setJgrcEventUrl] = useState<string | null>(meeting.jgrc_event_url ?? null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    getSettings().then(setSettings).catch(console.error);
  }, []);

  useEffect(() => {
    if (editingTitle) {
      titleInputRef.current?.focus();
      titleInputRef.current?.select();
    }
  }, [editingTitle]);

  const summaryStatus = isGeneratingSummary ? "loading" : meeting.summary ? "done" : "idle";
  const apiKey = settings.openai_api_key ?? "";
  const model = settings.summary_model;
  const jgrcConfigured = !!settings.jgrc_session_cookie;
  const actions = meeting.actions ?? [];
  const hasTranscript = !!(meeting.transcript || meeting.segments?.length);

  const handleTitleSave = async () => {
    const trimmed = titleValue.trim();
    if (!trimmed || trimmed === meeting.title) {
      setEditingTitle(false);
      setTitleValue(meeting.title);
      return;
    }
    setIsSavingTitle(true);
    try {
      await onUpdateMeta(meeting.id, trimmed);
    } finally {
      setIsSavingTitle(false);
      setEditingTitle(false);
    }
  };

  const handleTitleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Enter") handleTitleSave();
    if (e.key === "Escape") {
      setTitleValue(meeting.title);
      setEditingTitle(false);
    }
  };

  const handleJgrcExported = (eventId: string, eventUrl: string) => {
    setJgrcModalOpen(false);
    setJgrcEventId(eventId);
    setJgrcEventUrl(eventUrl);
  };

  const tabs: { id: DetailTab; label: string; icon: React.ReactNode; count?: number }[] = [
    { id: "summary", label: "Resumo", icon: <LayoutList className="w-3.5 h-3.5" /> },
    { id: "map", label: "Mapa", icon: <MapIcon className="w-3.5 h-3.5" /> },
    { id: "actions", label: "Ações", icon: <ListChecks className="w-3.5 h-3.5" />, count: actions.length || undefined },
    { id: "transcript", label: "Transcrição", icon: <FileText className="w-3.5 h-3.5" /> },
    { id: "qa", label: "Perguntas", icon: <MessageCircle className="w-3.5 h-3.5" /> },
    { id: "email", label: "E-mail", icon: <Mail className="w-3.5 h-3.5" /> },
  ];

  return (
    <div className="flex flex-col h-full">
      {/* Cabeçalho da reunião */}
      <div className="px-6 pt-5 pb-0 flex-shrink-0">
        {editingTitle ? (
          <div className="flex items-center gap-1.5">
            <input
              ref={titleInputRef}
              value={titleValue}
              onChange={(e) => setTitleValue(e.target.value)}
              onBlur={handleTitleSave}
              onKeyDown={handleTitleKeyDown}
              disabled={isSavingTitle}
              className="flex-1 min-w-0 text-xl font-semibold bg-white dark:bg-surface-900 text-surface-950 dark:text-surface-100 border border-primary-400 rounded-lg px-2 py-0.5 focus:outline-none focus:ring-2 focus:ring-primary-500"
            />
            <button onClick={handleTitleSave} disabled={isSavingTitle} className="btn btn-sm btn-ghost" title="Salvar título">
              <Check className="w-4 h-4" />
            </button>
          </div>
        ) : (
          <div className="flex items-center gap-1.5 group">
            <h1 className="text-xl font-semibold tracking-tight text-surface-950 dark:text-surface-100 truncate">{meeting.title}</h1>
            <button onClick={() => setEditingTitle(true)}
                    className="opacity-0 group-hover:opacity-100 p-1 rounded text-surface-400 hover:text-surface-600 dark:hover:text-surface-300 transition-opacity"
                    title="Renomear reunião">
              <Pencil className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1 mt-1 text-xs text-surface-500">
          <span className="flex items-center gap-1"><Calendar className="w-3 h-3" />{formatMeetingDate(meeting.started_at)}</span>
          {meeting.duration_secs > 0 && (
            <span className="flex items-center gap-1"><Clock className="w-3 h-3" />{formatMeetingDuration(meeting.duration_secs)}</span>
          )}
          {meeting.meeting_type && <span>{MEETING_TYPE_LABELS[meeting.meeting_type]}</span>}
          {meeting.client_name && <span className="flex items-center gap-1"><Building2 className="w-3 h-3" />{meeting.client_name}</span>}
        </div>

        <MeetingTimeline meeting={meeting} onSeek={seekTo} onChaptersGenerated={onReload} />

        <div className="flex gap-1 mt-4 border-b border-surface-200 dark:border-surface-800">
          {tabs.map((t) => (
            <button
              key={t.id}
              onClick={() => setTab(t.id)}
              className={clsx(
                "flex items-center gap-1.5 px-3 py-2 -mb-px text-[13px] font-medium border-b-2 transition-colors",
                tab === t.id
                  ? "border-primary-500 text-surface-950 dark:text-surface-100"
                  : "border-transparent text-surface-500 hover:text-surface-800 dark:hover:text-surface-200"
              )}
            >
              {t.icon}{t.label}
              {t.count !== undefined && <span className="tag !py-0 !px-1.5 !text-[10px]">{t.count}</span>}
            </button>
          ))}
        </div>
      </div>

      {error && (
        <div className="mx-6 mt-4 flex items-start gap-2 p-3 rounded-xl text-sm bg-red-500/10 text-red-700 dark:text-red-400 flex-shrink-0">
          <AlertCircle className="w-4 h-4 mt-0.5 flex-shrink-0" />
          <span className="flex-1">{error}</span>
          <button onClick={onClearError} className="opacity-60 hover:opacity-100"><X className="w-4 h-4" /></button>
        </div>
      )}

      <div className="flex-1 min-h-0 flex gap-5 p-6">
        {/* Conteúdo da aba */}
        <div className="flex-1 min-w-0 flex flex-col min-h-0">
          {tab === "summary" && (settings.summary_templates ?? []).length > 0 && (
            <div className="flex items-center gap-2 mb-3 text-xs text-surface-500">
              <Sparkles className="w-3.5 h-3.5" /> Modelo do resumo:
              <select
                className="input-base !w-auto !py-1 !text-xs"
                value={meeting.template_id ?? ""}
                onChange={(e) => setMeetingTemplate(meeting.id, e.target.value || null).then(onReload).catch(console.error)}
              >
                <option value="">Tipo da reunião{meeting.meeting_type ? ` (${MEETING_TYPE_LABELS[meeting.meeting_type]})` : ""}</option>
                {(settings.summary_templates ?? []).map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
              </select>
              <span className="text-surface-400">vale para o próximo “Gerar resumo”.</span>
            </div>
          )}
          {tab === "summary" && meeting.summary?.summary && (
            <div className="flex items-center gap-1 mb-3">
              {(["pt", "en"] as const).map((l) => (
                <button key={l} className={clsx("chip", summaryLang === l && "chip-on")} onClick={() => setSummaryLang(l)}>
                  {l === "pt" ? "Português" : "English"}
                </button>
              ))}
              {translateError && <span className="text-xs text-red-500 ml-2">{translateError}</span>}
            </div>
          )}
          {tab === "summary" && summaryLang === "en" && meeting.summary?.summary && (
            <div className="card p-5 flex-1 min-h-0 overflow-y-auto flex flex-col gap-3">
              {meeting.summary.summary_en ? (
                <>
                  <p className="text-sm leading-relaxed whitespace-pre-wrap select-text text-surface-800 dark:text-surface-200">{meeting.summary.summary_en}</p>
                  <div className="flex gap-2">
                    <button className="btn btn-sm" onClick={() => copy("sum", meeting.summary!.summary_en!)}>
                      {copied === "sum" ? <Check className="w-3.5 h-3.5" /> : <FileText className="w-3.5 h-3.5" />} {copied === "sum" ? "Copiado" : "Copiar"}
                    </button>
                    <button className="btn btn-sm btn-ghost" disabled={translating} onClick={translateSummary}>
                      {translating ? "Traduzindo…" : "Traduzir de novo"}
                    </button>
                  </div>
                </>
              ) : (
                <div className="flex flex-col items-start gap-2">
                  <p className="text-sm text-surface-500">Versão em inglês do resumo, para cliente ou investidor estrangeiro.</p>
                  <button className="btn btn-sm btn-accent" disabled={translating} onClick={translateSummary}>
                    <Sparkles className="w-3.5 h-3.5" /> {translating ? "Traduzindo…" : "Gerar versão em inglês"}
                  </button>
                </div>
              )}
            </div>
          )}
          {tab === "summary" && (summaryLang === "pt" || !meeting.summary?.summary) && (
            <SummaryPanel
              summary={meeting.summary}
              status={summaryStatus}
              error={error}
              onGenerate={(focus) => onGenerateSummary(meeting.id, focus)}
              canGenerate={hasTranscript}
              className="flex-1 min-h-0"
            />
          )}

          {tab === "actions" && (
            <div className="card p-5 overflow-y-auto">
              {actions.length === 0 ? (
                <p className="text-[13px] text-surface-500 leading-relaxed">
                  Nenhuma ação separada ainda. As ações são extraídas automaticamente nas gravações
                  vinculadas à agenda, junto com o rascunho enviado ao JGRC.
                </p>
              ) : actions.map((a, i) => (
                <div key={i} className="flex gap-3 items-start py-3 border-t first:border-t-0 border-surface-200 dark:border-surface-800">
                  <span className="w-4 h-4 mt-0.5 rounded border border-surface-300 dark:border-surface-600 flex-shrink-0" />
                  <div className="text-sm text-surface-800 dark:text-surface-200 select-text">
                    {a.title}
                    {(a.owner || a.due) && (
                      <div className="text-xs text-surface-500 mt-0.5">
                        {[a.owner, a.due && `até ${new Date(a.due + "T12:00:00").toLocaleDateString("pt-BR")}`].filter(Boolean).join(" · ")}
                      </div>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}

          {tab === "transcript" && (
            <div className="flex flex-wrap items-center gap-2 mb-3">
              {(meeting.highlights ?? []).length > 0 && (
                <span className="flex flex-wrap items-center gap-1.5 text-xs text-surface-500">
                  <Bookmark className="w-3.5 h-3.5" /> Momentos marcados:
                  {meeting.highlights!.map((ms, i) => <span key={i} className="tag tag-green font-mono">{fmtOffset(ms)}</span>)}
                </span>
              )}
              <span className="flex-1" />
              {meeting.final_pass && (
                meeting.final_pass === "plaud" ? (
                  <span className="tag tag-green" title="Gravada no Plaud; transcrição e falantes vindos do Plaud">
                    <Check className="w-3 h-3" /> Plaud
                  </span>
                ) : (
                  <span className="tag tag-green" title="Transcrição refeita ao final, com separação das pessoas pela voz">
                    <Check className="w-3 h-3" /> Transcrição final · ElevenLabs
                  </span>
                )
              )}
              {!meeting.final_pass && finalAudio && (
                <button className="btn btn-sm btn-accent" disabled={speakersBusy} onClick={runRetryFinalPass}
                        title="O envio ao ElevenLabs falhou; o áudio ficou guardado">
                  <RefreshCw className={clsx("w-3.5 h-3.5", speakersBusy && "animate-spin")} /> Tentar transcrição final de novo
                </button>
              )}
              {meeting.segments?.some((s) => s.source === "system") && (
                <button className="btn btn-sm" disabled={speakersBusy} onClick={runIdentifySpeakers}
                        title="A IA separa as falas do áudio da chamada por pessoa">
                  <Users className="w-3.5 h-3.5" />
                  {speakersBusy ? "Identificando…" : meeting.segments?.some((s) => s.speaker) ? "Identificar de novo" : "Identificar quem falou"}
                </button>
              )}
              {speakersMsg && <span className="text-xs text-surface-500 w-full text-right">{speakersMsg}</span>}
            </div>
          )}
          {tab === "transcript" && (
            <TranscriptionPanel
              segments={meeting.segments ?? []}
              legacyTranscript={!meeting.segments?.length ? meeting.transcript : undefined}
              meetingId={meeting.id}
              isCapturing={false}
              processingSource={null}
              participants={meeting.participants}
              onChanged={onReload}
              className="flex-1 min-h-0"
            />
          )}

          {tab === "qa" && (
            <div className="card flex-1 min-h-0 p-4 flex flex-col overflow-hidden">
              <TranscriptQA meetingId={meeting.id} apiKey={apiKey} model={model} hasTranscript={!!meeting.transcript} onSeek={seekTo} />
            </div>
          )}

          {tab === "map" && (
            <MeetingVisualView meeting={meeting} canGenerate={hasTranscript && !isImporting} onGenerated={onReload} className="flex-1 min-h-0" />
          )}

          {tab === "email" && (
            <div className="card flex-1 min-h-0 p-4 overflow-y-auto flex flex-col gap-3">
              <FollowupEmail meetingId={meeting.id} apiKey={apiKey} model={model} existingEmail={email} onGenerated={(e) => { setEmail(e); setEmailEn(null); }} />
              {email && (
                <div className="border-t border-surface-200 dark:border-surface-800 pt-3 flex flex-col gap-2">
                  {emailEn ? (
                    <>
                      <div className="text-xs font-semibold text-surface-500">English version</div>
                      <p className="text-sm leading-relaxed whitespace-pre-wrap select-text text-surface-800 dark:text-surface-200">{emailEn}</p>
                      <button className="btn btn-sm self-start" onClick={() => copy("email", emailEn)}>
                        {copied === "email" ? <Check className="w-3.5 h-3.5" /> : <FileText className="w-3.5 h-3.5" />} {copied === "email" ? "Copiado" : "Copiar em inglês"}
                      </button>
                    </>
                  ) : (
                    <button className="btn btn-sm self-start" disabled={translating} onClick={() => translateEmail(email)}>
                      <Sparkles className="w-3.5 h-3.5" /> {translating ? "Traduzindo…" : "Versão em inglês"}
                    </button>
                  )}
                  {translateError && <span className="text-xs text-red-500">{translateError}</span>}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Coluna lateral */}
        <div className="w-[260px] flex-shrink-0 flex flex-col gap-4 overflow-y-auto">
          <div className="card p-4 flex flex-col gap-3">
            <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">JGRC</div>
            {jgrcEventId ? (
              <>
                <span className="tag tag-green self-start"><Check className="w-3 h-3" /> Registrada · #{jgrcEventId}</span>
                {jgrcEventUrl && (
                  <button className="btn btn-sm" onClick={() => openJgrcUrl(jgrcEventUrl).catch(console.error)}>
                    <ExternalLink className="w-3.5 h-3.5" /> Abrir evento
                  </button>
                )}
              </>
            ) : meeting.jgrc_draft_url ? (
              <>
                <span className="tag tag-warn self-start">Rascunho aguardando revisão</span>
                <p className="text-xs text-surface-500 leading-relaxed">Confira o resumo e registre a reunião em Reuniões do Outlook.</p>
                <button className="btn btn-sm btn-accent" onClick={() => openJgrcUrl(meeting.jgrc_draft_url!).catch(console.error)}>
                  <ExternalLink className="w-3.5 h-3.5" /> Revisar no JGRC
                </button>
              </>
            ) : jgrcConfigured ? (
              <>
                <p className="text-xs text-surface-500 leading-relaxed">Reunião ainda não registrada no CRM.</p>
                <button className="btn btn-sm btn-accent" onClick={() => setJgrcModalOpen(true)}>
                  <Upload className="w-3.5 h-3.5" /> Exportar para o JGRC
                </button>
              </>
            ) : (
              <p className="text-xs text-surface-500 leading-relaxed">Entre no JGRC em Configurações para exportar reuniões.</p>
            )}
            {jgrcEventId && jgrcConfigured && (
              <button className="text-xs text-surface-500 hover:text-surface-800 dark:hover:text-surface-200 self-start" onClick={() => setJgrcModalOpen(true)}>
                Reenviar para o JGRC
              </button>
            )}

            {jgrcConfigured && !jgrcEventId && (
              <div className="flex flex-col gap-2 pt-3 mt-1 border-t border-surface-200 dark:border-surface-800">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-surface-700 dark:text-surface-300">
                  <CalendarDays className="w-3.5 h-3.5" /> Reunião do Outlook
                </div>
                {meeting.calendar_meeting_id ? (
                  <>
                    <span className="text-xs text-surface-500">
                      Vinculada{meeting.client_name ? <> · <b className="text-surface-700 dark:text-surface-300">{meeting.client_name}</b></> : ""}
                    </span>
                    {!meeting.jgrc_draft_url && (
                      <button className="btn btn-sm btn-accent" disabled={linkBusy} onClick={sendDraft}>
                        <Send className="w-3.5 h-3.5" /> Enviar rascunho ao JGRC
                      </button>
                    )}
                    <div className="flex gap-3">
                      <button className="text-xs text-surface-500 hover:text-surface-800 dark:hover:text-surface-200" onClick={() => setLinkOpen(true)}>Trocar</button>
                      <button className="text-xs text-surface-500 hover:text-red-500" disabled={linkBusy} onClick={unlink}>Desvincular</button>
                    </div>
                  </>
                ) : (
                  <>
                    <span className="text-xs text-surface-500 leading-relaxed">Gravou sem vincular? Escolha a reunião da agenda; o resumo e as ações vão como rascunho.</span>
                    <button className="btn btn-sm" onClick={() => setLinkOpen(true)}>
                      <Link2 className="w-3.5 h-3.5" /> Vincular à reunião do Outlook
                    </button>
                  </>
                )}
                {linkNotice && (
                  <span className={clsx("text-xs", linkNotice.ok ? "text-primary-600 dark:text-primary-400" : "text-red-500")}>{linkNotice.text}</span>
                )}
              </div>
            )}
          </div>

          <div className="card p-4 flex flex-col gap-2">
            <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">Fotos</div>
            <span className="text-xs text-surface-500 leading-relaxed">Slides, quadro, documentos. Entram no próximo resumo gerado.</span>
            <PhotoStrip meetingId={meeting.id} attachments={meeting.attachments ?? []} onChange={() => onReload()} />
          </div>

          <div className="card p-4 flex flex-col gap-2">
            <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">Tags</div>
            <div className="flex items-center gap-2 flex-wrap">
              <TagPicker
                meetingId={meeting.id}
                currentTagIds={meeting.tags ?? []}
                allTags={allTags}
                onTagsChange={(newIds) => onTagsChange(meeting.id, newIds)}
                onTagsUpdated={onTagsUpdated}
              />
            </div>
          </div>

          <div className="card p-4 flex flex-col gap-2.5">
            <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">Arquivo</div>
            <ExportMenu meetingId={meeting.id} />
            {confirmDelete ? (
              <div className="flex flex-col gap-2 p-2.5 rounded-lg bg-red-500/10">
                <span className="text-xs text-red-700 dark:text-red-400">Excluir a gravação e a transcrição? Não dá para desfazer.</span>
                <div className="flex gap-2">
                  <button className="btn btn-sm btn-danger" onClick={() => onDelete(meeting.id)}>Excluir</button>
                  <button className="btn btn-sm btn-ghost" onClick={() => setConfirmDelete(false)}>Cancelar</button>
                </div>
              </div>
            ) : (
              <button className="btn btn-sm btn-ghost !justify-start !text-red-500" onClick={() => setConfirmDelete(true)}>
                <Trash2 className="w-3.5 h-3.5" /> Excluir gravação
              </button>
            )}
          </div>
        </div>
      </div>

      {linkOpen && (
        <LinkMeetingModal
          mode="calendar"
          recording={meeting}
          onClose={() => setLinkOpen(false)}
          onLinked={(r) => {
            setLinkOpen(false);
            setLinkNotice(r.draftError
              ? { ok: false, text: `Vinculada, mas o rascunho não foi enviado: ${r.draftError}` }
              : { ok: true, text: r.draftUrl ? "Vinculada e rascunho enviado ao JGRC." : "Vinculada." });
            onReload();
          }}
        />
      )}

      {jgrcModalOpen && (
        <JgrcExportModal
          meeting={meeting}
          settings={settings}
          onClose={() => setJgrcModalOpen(false)}
          onExported={handleJgrcExported}
        />
      )}
    </div>
  );
};
