// pages/MainPage.tsx
// Página "Gravar" (redesign): três estados —
//   pronto para gravar (agenda de hoje + últimas gravações),
//   gravando (transcrição ao vivo + reunião vinculada),
//   finalizando (PostRecordingPanel: transcrição → resumo → rascunho no JGRC).

import React, { useState, useCallback, useEffect } from "react";
import clsx from "clsx";
import {
  Mic, MicOff, AlertCircle, X, Volume2, Play, Square, CalendarDays, History, Link2, Sparkles, Check,
  Bookmark, Image as ImageIcon, EyeOff, Clock,
} from "lucide-react";
import { PhotoStrip } from "@/components/PhotoStrip";
import { LiveAskCard } from "@/components/LiveAskCard";
import { fmtOffset, markHighlight } from "@/services/meetingExtrasService";
import { getSettings } from "@/services/storageService";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useAudioCapture } from "@/hooks/useAudioCapture";
import { useTranscription } from "@/hooks/useTranscription";
import { useDetection } from "@/hooks/useDetection";
import { useDraining } from "@/hooks/useDraining";
import { useLevel } from "@/hooks/useLevel";
import { WaveformBars } from "@/components/WaveformBars";
import { TranscriptionPanel } from "@/components/TranscriptionPanel";
import { DetectionBanner } from "@/components/DetectionBanner";
import { PostRecordingPanel } from "@/components/PostRecordingPanel";
import type { Attachment, CalendarLink, CalendarMeeting, Meeting, MeetingType, SummaryTemplate } from "@/types";
import { MEETING_TYPE_LABELS } from "@/types";
import type { CalendarMeetingsState } from "@/hooks/useCalendarMeetings";
import { toCalendarLink } from "@/services/calendarService";
import { listMeetings } from "@/services/storageService";

// ─── Medidores ao vivo (assinam o nível sozinhos — ver hooks/useLevel.ts) ─────

interface LiveWaveformProps {
  event: "audio-level" | "mic-level";
  isActive: boolean;
  color: string;
  barCount?: number;
  className?: string;
  "aria-label": string;
}

const LiveWaveform = React.memo(function LiveWaveform(props: LiveWaveformProps) {
  const level = useLevel(props.event, props.isActive);
  return (
    <WaveformBars
      level={props.isActive ? level : 0}
      isActive={props.isActive}
      color={props.color}
      barCount={props.barCount}
      className={props.className}
      aria-label={props["aria-label"]}
    />
  );
});

function formatDuration(s: number): string {
  const m = Math.floor(s / 60).toString().padStart(2, "0");
  const sec = Math.floor(s % 60).toString().padStart(2, "0");
  return `${m}:${sec}`;
}

function fmtCountdown(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function hhmm(iso: string | null | undefined): string {
  if (!iso) return "";
  return new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

const TYPE_CHIPS: MeetingType[] = ["general", "commercial", "one_on_one", "standup", "retrospective", "interview"];

interface MainPageProps {
  onMeetingSaved?: (meetingId: string) => void;
  /** Callback para informar App.tsx se está gravando (para Navigation indicator) */
  onRecordingChange?: (isRecording: boolean) => void;
  /** Agenda do Outlook (via JGRC) — reuniões para gravar vinculado */
  calendar?: CalendarMeetingsState;
  /** Abre uma reunião no Histórico */
  onOpenMeeting?: (meetingId: string) => void;
  /** Abre a aba Agenda */
  onOpenCalendar?: () => void;
}

/** Gravação que acabou de parar e está sendo finalizada */
interface PostState {
  meetingId: string;
  link: CalendarLink | null;
  duration: number;
}

export const MainPage: React.FC<MainPageProps> = ({ onMeetingSaved, onRecordingChange, calendar, onOpenMeeting, onOpenCalendar }) => {
  const [captureState, captureActions] = useAudioCapture();
  const [transcriptionState, transcriptionActions] = useTranscription();
  const draining = useDraining();

  const [meetingType, setMeetingType] = useState<MeetingType>("general");
  const [micActive, setMicActive] = useState(false);
  const [activeLink, setActiveLink] = useState<CalendarLink | null>(null);
  const [post, setPost] = useState<PostState | null>(null);
  const [recent, setRecent] = useState<Meeting[]>([]);
  // Modelos de resumo do usuário (Configurações) e o escolhido para a próxima gravação
  const [templates, setTemplates] = useState<SummaryTemplate[]>([]);
  const [templateId, setTemplateId] = useState<string | null>(null);
  const [highlightHotkey, setHighlightHotkey] = useState("ctrl+shift+h");
  // Gravação em andamento: momentos marcados e fotos
  const [marks, setMarks] = useState<number[]>([]);
  const [livePhotos, setLivePhotos] = useState<Attachment[]>([]);

  useEffect(() => {
    getSettings().then((s) => {
      setTemplates(s.summary_templates ?? []);
      if (s.highlight_hotkey) setHighlightHotkey(s.highlight_hotkey);
    }).catch(console.error);
  // recarrega ao terminar uma gravação (pode ter editado os modelos nas Configurações)
  }, [captureState.isCapturing]);

  // Marcação feita pelo botão ou pelo atalho global
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    listen<number>("highlight-marked", (e) => setMarks((m) => [...m, e.payload]))
      .then((fn) => { if (cancelled) fn(); else unlisten = fn; })
      .catch(console.error);
    return () => { cancelled = true; unlisten?.(); };
  }, []);

  const { isCapturing, micMuted, processingSource, error, duration, isPaused } = captureState;

  // Reporta estado de gravação ao App.tsx (para o indicador na Navigation)
  useEffect(() => {
    onRecordingChange?.(isCapturing);
  }, [isCapturing, onRecordingChange]);

  // Microfone "ativo" na sessão: marca na primeira vez que chega sinal.
  useEffect(() => {
    if (!isCapturing) {
      setMicActive(false);
      return;
    }
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    listen<number>("mic-level", (e) => {
      if (e.payload > 0.001) setMicActive(true);
    })
      .then((fn) => { if (cancelled) fn(); else unlisten = fn; })
      .catch(console.error);
    return () => { cancelled = true; unlisten?.(); };
  }, [isCapturing]);

  const { detectedApps, showBanner, dismiss } = useDetection(isCapturing);

  // Últimas gravações (tela inicial)
  const loadRecent = useCallback(() => {
    listMeetings().then((list) => setRecent(list.slice(0, 4))).catch(console.error);
  }, []);
  useEffect(() => { loadRecent(); }, [loadRecent, post]);

  // ── Iniciar / parar ─────────────────────────────────────────────────────────

  // `link`: reunião da agenda do Outlook — a gravação nasce vinculada (tipo Comercial)
  const handleStart = useCallback(async (link?: CalendarLink | null) => {
    setPost(null);
    setActiveLink(link ?? null);
    setMarks([]);
    setLivePhotos([]);
    await captureActions.start(link ? "commercial" : meetingType, link ?? null, templateId);
    transcriptionActions.clearTranscript();
    transcriptionActions.unmuteUpdates();
    invoke("open_compliance_window").catch(console.error);
  }, [captureActions, transcriptionActions, meetingType, templateId]);

  const handleStop = useCallback(async () => {
    // O cleanup (e a tela "Finalizando") vem do listener de "recording-stopped",
    // que cobre o stop pelo botão, pelo overlay e pelo atalho.
    await captureActions.stop();
  }, [captureActions]);

  // Atalhos globais
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<void>("toggle-recording", () => {
      if (isCapturing) handleStop();
      else handleStart();
    }).then((fn) => { unlisten = fn; }).catch(console.error);
    return () => { unlisten?.(); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isCapturing]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<void>("toggle-mic-mute", () => {
      if (isCapturing) captureActions.toggleMicMute();
    }).then((fn) => { unlisten = fn; }).catch(console.error);
    return () => { unlisten?.(); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isCapturing, captureActions]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<void>("toggle-pause", () => {
      if (isCapturing) captureActions.togglePause();
    }).then((fn) => { unlisten = fn; }).catch(console.error);
    return () => { unlisten?.(); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isCapturing, captureActions]);

  // Fim da reunião detectado (silêncio / horário da agenda): aviso com contagem e, no
  // silêncio sem resposta, o backend pede para parar.
  const [endNotice, setEndNotice] = useState<{ reason: "silence" | "calendar"; deadline: number | null; endsAt?: string } | null>(null);
  const [tickNow, setNow] = useState(Date.now());
  useEffect(() => {
    const subs = [
      listen<{ reason: "silence" | "calendar"; stop_in_secs: number | null; ends_at?: string }>("meeting-end-suspected", (e) => {
        setEndNotice({
          reason: e.payload.reason,
          deadline: e.payload.stop_in_secs ? Date.now() + e.payload.stop_in_secs * 1000 : null,
          endsAt: e.payload.ends_at,
        });
      }),
      listen("meeting-end-cleared", () => setEndNotice(null)),
    ];
    return () => { subs.forEach((p) => p.then((fn) => fn()).catch(() => {})); };
  }, []);
  useEffect(() => {
    if (!endNotice?.deadline) return;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [endNotice]);
  useEffect(() => {
    if (!isCapturing) setEndNotice(null);
  }, [isCapturing]);
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<string>("request-stop-recording", () => {
      if (isCapturing) handleStop();
    }).then((fn) => { unlisten = fn; }).catch(console.error);
    return () => { unlisten?.(); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isCapturing]);
  const keepRecording = () => {
    setEndNotice(null);
    invoke("keep_recording").catch(console.error);
  };

  // Parou (qualquer origem): abre "Finalizando" se a reunião foi salva
  const lastDuration = React.useRef(0);
  lastDuration.current = duration || lastDuration.current;
  const linkRef = React.useRef<CalendarLink | null>(null);
  linkRef.current = activeLink;
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<string>("recording-stopped", (e) => {
      if (e.payload) {
        onMeetingSaved?.(e.payload);
        setPost({ meetingId: e.payload, link: linkRef.current, duration: lastDuration.current });
      }
      setActiveLink(null);
      transcriptionActions.muteUpdates();
      transcriptionActions.clearTranscript();
    }).then((fn) => { unlisten = fn; }).catch(console.error);
    return () => { unlisten?.(); };
  }, [onMeetingSaved, transcriptionActions]);

  // Aviso da agenda ("Gravar reunião com X?") → inicia a gravação já vinculada
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    listen<CalendarLink>("start-linked-recording", (e) => {
      if (isCapturing) return;
      getCurrentWindow().setFocus().catch(() => {});
      handleStart(e.payload);
    })
      .then((fn) => { if (cancelled) fn(); else unlisten = fn; })
      .catch(console.error);
    return () => { cancelled = true; unlisten?.(); };
  }, [isCapturing, handleStart]);

  // Rascunho enviado: atualiza a agenda (a reunião sai de "a gravar")
  const refreshCalendar = calendar?.refresh;
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    listen("calendar-draft-sent", () => refreshCalendar?.(false))
      .then((fn) => { if (cancelled) fn(); else unlisten = fn; })
      .catch(console.error);
    return () => { cancelled = true; unlisten?.(); };
  }, [refreshCalendar]);

  // Reuniões da agenda de hoje ainda a gravar: de 15 min atrás até o fim do dia
  const now = Date.now();
  const today = (calendar?.meetings ?? []).filter((m) => {
    if (m.status !== "pending") return false;
    const start = new Date(m.starts_at);
    return start.getTime() >= now - 15 * 60 * 1000 && start.toDateString() === new Date().toDateString();
  }).slice(0, 5);
  const linkedMeeting: CalendarMeeting | undefined = activeLink
    ? calendar?.meetings.find((m) => m.id === activeLink.id)
    : undefined;

  // ── Cabeçalho ───────────────────────────────────────────────────────────────

  const header = isCapturing ? (
    <>
      <div className="min-w-0">
        <div className="page-title truncate">{activeLink?.subject || "Gravação em andamento"}</div>
        <div className="page-sub">
          {activeLink ? `${activeLink.client_name ?? "Reunião da agenda"} · vinculada à agenda` : MEETING_TYPE_LABELS[meetingType]}
        </div>
      </div>
      <div className="flex-1" />
      <span className={clsx("tag", isPaused ? "tag-warn" : "tag-red")}>
        <span className={clsx("w-2 h-2 rounded-full", isPaused ? "bg-amber-500" : "bg-red-500 animate-pulse")} />
        {isPaused ? "Pausado" : "Gravando"}
      </span>
    </>
  ) : (
    <>
      <div>
        <div className="page-title">{post ? "Finalizando" : "Gravar"}</div>
        <div className="page-sub">{post ? (post.link?.subject ?? "Gravação encerrada") : "Transcrição em tempo real · Teams, Zoom, Meet ou presencial"}</div>
      </div>
      <div className="flex-1" />
      {!post && <span className="tag tag-green"><Check className="w-3 h-3" /> Pronto para gravar</span>}
    </>
  );

  return (
    <div className="flex flex-col h-full bg-surface-100 dark:bg-surface-950">
      <div className="page-header">{header}</div>

      {/* Avisos */}
      {error && (
        <div className="mx-6 mt-4 flex items-start gap-2 p-3 rounded-xl text-sm bg-red-500/10 text-red-700 dark:text-red-400 flex-shrink-0">
          <AlertCircle className="w-4 h-4 mt-0.5 flex-shrink-0" />
          <span className="flex-1">{error}</span>
          <button onClick={captureActions.clearError} className="opacity-60 hover:opacity-100"><X className="w-4 h-4" /></button>
        </div>
      )}
      {showBanner && !isCapturing && !post && (
        <div className="mx-6 mt-4 flex-shrink-0">
          <DetectionBanner apps={detectedApps} onStartRecording={() => handleStart()} onDismiss={dismiss} />
        </div>
      )}

      <div className="flex-1 min-h-0 overflow-auto p-6">
        {isCapturing ? (
          /* ── Gravando ─────────────────────────────────────────────────── */
          <div className="grid grid-cols-[1fr_320px] gap-5 h-full">
            <div className="card flex flex-col min-h-0">
              <div className="flex items-center gap-3.5 px-5 py-4 border-b border-surface-200 dark:border-surface-800">
                <span className={clsx("w-2.5 h-2.5 rounded-full", isPaused ? "bg-amber-500" : "bg-red-500 animate-pulse")} />
                <span className="font-mono text-[26px] font-semibold tracking-tight tabular-nums text-surface-950 dark:text-surface-100">
                  {formatDuration(duration)}
                </span>
                <LiveWaveform event="audio-level" isActive={!isPaused} color="bg-primary-500" barCount={40}
                              className="flex-1 h-8" aria-label="Nível do áudio" />
                <span className={clsx("tag", isPaused && "!text-amber-600 dark:!text-amber-400")}>
                  {isPaused ? <EyeOff className="w-3 h-3" /> : <Sparkles className="w-3 h-3" />}
                  {isPaused ? "Fora do registro" : processingSource ? "Transcrevendo…" : "Ouvindo"}
                </span>
              </div>
              {endNotice && (
                <div className="flex items-center gap-3 px-5 py-2.5 text-[13px] bg-blue-500/10 text-blue-800 dark:text-blue-300 border-b border-blue-500/20">
                  <Clock className="w-4 h-4 flex-shrink-0" />
                  <span className="flex-1">
                    {endNotice.reason === "silence"
                      ? endNotice.deadline
                        ? <>Ninguém fala há alguns minutos — a reunião acabou? Paro sozinho em <b className="font-mono">{fmtCountdown(endNotice.deadline - tickNow)}</b>.</>
                        : <>Ninguém fala há alguns minutos — a reunião acabou?</>
                      : <>A reunião da agenda terminava às <b>{hhmm(endNotice.endsAt)}</b>. Já acabou?</>}
                  </span>
                  <button className="btn btn-sm" onClick={keepRecording}>Continuar gravando</button>
                  <button className="btn btn-sm btn-danger" onClick={() => { setEndNotice(null); handleStop(); }}>
                    <Square className="w-3.5 h-3.5" /> Parar agora
                  </button>
                </div>
              )}
              {isPaused && (
                <div className="flex items-center gap-2 px-5 py-2 text-[12.5px] bg-amber-500/10 text-amber-700 dark:text-amber-400 border-b border-amber-500/20">
                  <EyeOff className="w-3.5 h-3.5" />
                  Fora do registro: nada está sendo gravado nem transcrito (nem para a transcrição final). Clique em Retomar para voltar.
                </div>
              )}
              <div className="flex-1 min-h-0">
                <TranscriptionPanel
                  segments={transcriptionState.segments}
                  meetingId={null}
                  isCapturing={isCapturing}
                  processingSource={processingSource}
                  duration={duration}
                  className="h-full !border-0 !shadow-none !rounded-none !bg-transparent"
                />
              </div>
              <div className="flex items-center gap-2 px-5 py-3.5 border-t border-surface-200 dark:border-surface-800">
                <button className={clsx("btn", micMuted && "!text-red-500")} onClick={captureActions.toggleMicMute}>
                  {micMuted ? <MicOff className="w-4 h-4" /> : <Mic className="w-4 h-4" />}{micMuted ? "Mic mutado" : "Mutar mic"}
                </button>
                <button className={clsx("btn", isPaused && "!text-amber-500")} onClick={captureActions.togglePause}
                        title="Fora do registro: para de gravar e transcrever até retomar — o trecho não fica guardado em lugar nenhum">
                  {isPaused ? <Play className="w-4 h-4" /> : <EyeOff className="w-4 h-4" />}{isPaused ? "Retomar" : "Fora do registro"}
                </button>
                <button className="btn" onClick={() => markHighlight().catch(console.error)}
                        title={`Marca este momento como importante — o resumo dá destaque (${highlightHotkey.replace(/\+/g, " ")})`}>
                  <Bookmark className="w-4 h-4" /> Marcar momento{marks.length > 0 && <span className="tag tag-green !py-0">{marks.length}</span>}
                </button>
                <div className="flex-1" />
                <span className="text-xs text-surface-500">Ctrl Shift R para parar</span>
                <button className="btn btn-danger" onClick={handleStop}>
                  <Square className="w-4 h-4" /> Parar e finalizar
                </button>
              </div>
            </div>

            <div className="flex flex-col gap-4 min-h-0 overflow-y-auto">
              <LiveAskCard />
              <div className="card p-4 flex flex-col gap-3">
                <div className="flex items-center gap-2 font-semibold text-sm text-surface-900 dark:text-surface-100">
                  <Link2 className="w-4 h-4" /> {activeLink ? "Reunião vinculada" : "Sem reunião vinculada"}
                </div>
                {activeLink ? (
                  <>
                    {activeLink.client_name && <Row k="Cliente" v={<b>{activeLink.client_name}</b>} />}
                    {linkedMeeting && <Row k="Horário" v={<span className="font-mono">{hhmm(linkedMeeting.starts_at)}–{hhmm(linkedMeeting.ends_at)}</span>} />}
                    <Row k="Destino" v="Rascunho no JGRC" />
                    {linkedMeeting && linkedMeeting.attendees.length > 0 && (
                      <div className="flex flex-col gap-2 pt-1">
                        {linkedMeeting.attendees.slice(0, 6).map((a) => (
                          <div key={a.email} className="flex items-center gap-2 text-[13px] text-surface-800 dark:text-surface-200">
                            <span className="w-6 h-6 rounded-full bg-surface-200 dark:bg-surface-700 flex items-center justify-center text-[10px] font-bold">
                              {(a.name || a.email)[0].toUpperCase()}
                            </span>
                            <span className="truncate">{a.name || a.email}</span>
                          </div>
                        ))}
                      </div>
                    )}
                  </>
                ) : (
                  <p className="text-[13px] text-surface-500 leading-relaxed">
                    Gravação avulsa. Depois você pode exportar para o JGRC pelo Histórico.
                  </p>
                )}
              </div>
              <div className="card p-4 flex flex-col gap-2.5">
                <div className="flex items-center gap-2 font-semibold text-sm text-surface-900 dark:text-surface-100">
                  <Bookmark className="w-4 h-4" /> Momentos marcados
                </div>
                {marks.length === 0 ? (
                  <p className="text-[12.5px] text-surface-500 leading-relaxed">
                    Aperte <span className="font-mono text-xs">{highlightHotkey.replace(/\+/g, " ")}</span> ou “Marcar momento”
                    quando algo importante for dito. O resumo dá destaque a esses trechos.
                  </p>
                ) : (
                  <div className="flex flex-wrap gap-1.5">
                    {marks.map((ms, i) => <span key={i} className="tag tag-green font-mono">{fmtOffset(ms)}</span>)}
                  </div>
                )}
              </div>
              <div className="card p-4 flex flex-col gap-2.5">
                <div className="flex items-center gap-2 font-semibold text-sm text-surface-900 dark:text-surface-100">
                  <ImageIcon className="w-4 h-4" /> Fotos
                </div>
                <p className="text-[12.5px] text-surface-500 leading-relaxed">Slide, quadro ou documento: anexe ou cole (Ctrl+V). Entram no resumo.</p>
                <PhotoStrip meetingId={null} attachments={livePhotos} onChange={setLivePhotos} pasteEnabled compact />
              </div>
              <div className="card p-4 flex flex-col gap-2.5">
                <div className="font-semibold text-sm text-surface-900 dark:text-surface-100">Fontes de áudio</div>
                <div className="flex items-center gap-2 text-[13px]">
                  <Volume2 className="w-4 h-4 text-blue-500" /><span className="w-20">Sistema</span>
                  <LiveWaveform event="audio-level" isActive color="bg-blue-500" aria-label="Nível do sistema" />
                </div>
                <div className="flex items-center gap-2 text-[13px]">
                  <Mic className={clsx("w-4 h-4", micMuted ? "text-surface-400" : "text-emerald-500")} />
                  <span className="w-20">{micMuted ? "Mic mutado" : micActive ? "Microfone" : "Mic (sem sinal)"}</span>
                  <LiveWaveform event="mic-level" isActive={!micMuted} color="bg-emerald-500" aria-label="Nível do microfone" />
                </div>
              </div>
            </div>
          </div>
        ) : post ? (
          /* ── Finalizando ──────────────────────────────────────────────── */
          <PostRecordingPanel
            meetingId={post.meetingId}
            link={post.link}
            durationSecs={post.duration}
            draining={draining.isDraining && (draining.meetingId === post.meetingId || draining.meetingId === null)}
            drainDone={draining.total - draining.pending}
            drainTotal={draining.total}
            onOpenMeeting={(id) => { setPost(null); onOpenMeeting?.(id); }}
            onDismiss={() => setPost(null)}
          />
        ) : (
          /* ── Pronto para gravar ───────────────────────────────────────── */
          <div className="grid grid-cols-[1fr_340px] gap-5">
            <div className="flex flex-col gap-5">
              <div className="card p-6 flex flex-col gap-5">
                <div className="flex items-center gap-4">
                  <button
                    onClick={() => handleStart()}
                    className="w-16 h-16 rounded-full bg-primary-500 hover:bg-primary-600 text-white flex items-center justify-center shadow-lg shadow-primary-500/30 transition-transform hover:scale-105 focus:outline-none"
                    title="Começar a gravar"
                  >
                    <Mic className="w-7 h-7" />
                  </button>
                  <div>
                    <div className="text-[22px] font-semibold tracking-tight text-surface-950 dark:text-surface-100">Começar a gravar</div>
                    <div className="text-sm text-surface-500">
                      Captura o áudio da chamada e o seu microfone. <span className="font-mono text-xs px-1.5 py-0.5 rounded bg-surface-100 dark:bg-surface-800 border border-surface-200 dark:border-surface-700">Ctrl Shift R</span>
                    </div>
                  </div>
                </div>
                <div>
                  <div className="text-xs text-surface-500 mb-2">Tipo de reunião (define o modelo do resumo)</div>
                  <div className="flex flex-wrap gap-1.5">
                    {TYPE_CHIPS.map((t) => (
                      <button key={t} className={clsx("chip", !templateId && meetingType === t && "chip-on")}
                              onClick={() => { setMeetingType(t); setTemplateId(null); }}>
                        {MEETING_TYPE_LABELS[t]}
                      </button>
                    ))}
                  </div>
                  {templates.length > 0 && (
                    <>
                      <div className="text-xs text-surface-500 mt-3 mb-2">Seus modelos</div>
                      <div className="flex flex-wrap gap-1.5">
                        {templates.map((t) => (
                          <button key={t.id} title={t.instructions}
                                  className={clsx("chip", templateId === t.id && "chip-on")}
                                  onClick={() => setTemplateId(templateId === t.id ? null : t.id)}>
                            <Sparkles className="w-3 h-3" /> {t.name}
                          </button>
                        ))}
                      </div>
                    </>
                  )}
                </div>
              </div>

              <div className="card p-5">
                <div className="flex items-center gap-2 mb-2 font-semibold text-sm text-surface-900 dark:text-surface-100">
                  <History className="w-4 h-4" /> Últimas gravações
                </div>
                {recent.length === 0 ? (
                  <p className="text-[13px] text-surface-500 py-2">Nenhuma gravação ainda.</p>
                ) : recent.map((m) => (
                  <button key={m.id} onClick={() => onOpenMeeting?.(m.id)}
                          className="w-full flex items-center gap-3 py-2.5 border-t first:border-t-0 border-surface-200 dark:border-surface-800 text-left hover:opacity-80">
                    <span className="font-mono text-xs text-surface-500 w-12">{hhmm(m.started_at)}</span>
                    <span className="flex-1 min-w-0 truncate text-[13.5px] font-medium text-surface-900 dark:text-surface-100">{m.title}</span>
                    <MeetingStatusTag meeting={m} />
                  </button>
                ))}
              </div>
            </div>

            <div className="card self-start overflow-hidden">
              <div className="flex items-center gap-2 px-4 pt-4 font-semibold text-sm text-surface-900 dark:text-surface-100">
                <CalendarDays className="w-4 h-4" /> Agenda de hoje <span className="font-normal text-surface-500">· Outlook</span>
                <span className="flex-1" />
                {onOpenCalendar && (
                  <button className="text-xs font-medium text-primary-600 dark:text-primary-400 hover:underline" onClick={onOpenCalendar}>
                    Ver agenda
                  </button>
                )}
              </div>
              <div className="mt-2.5">
                {calendar?.error ? (
                  <p className="px-4 pb-4 text-[12.5px] text-surface-500 leading-relaxed">
                    Entre no JGRC (Configurações → JGRC) para ver sua agenda aqui.
                  </p>
                ) : calendar?.calendarShared === false ? (
                  <p className="px-4 pb-4 text-[12.5px] text-surface-500 leading-relaxed">
                    Sua agenda ainda não está compartilhada com <b>ri@jgp.com.br</b>. No Outlook: compartilhar calendário →
                    ri@jgp.com.br → "Pode exibir todos os detalhes".
                  </p>
                ) : today.length === 0 ? (
                  <p className="px-4 pb-4 text-[12.5px] text-surface-500">Nenhuma reunião para gravar hoje.</p>
                ) : today.map((m) => {
                  const start = new Date(m.starts_at).getTime();
                  const isNow = now >= start - 5 * 60 * 1000 && now <= start + 30 * 60 * 1000;
                  return (
                    <div key={m.id} className={clsx("flex items-center gap-3 px-4 py-3 border-t first:border-t-0 border-surface-200 dark:border-surface-800",
                                                   isNow && "border-l-[3px] border-l-primary-500 bg-primary-500/10")}>
                      <div className="w-12 text-center flex-shrink-0">
                        <div className="font-mono font-semibold text-sm text-surface-950 dark:text-surface-100">{hhmm(m.starts_at)}</div>
                        <div className="text-[11px] text-surface-500">{isNow ? "agora" : m.ends_at ? `até ${hhmm(m.ends_at)}` : ""}</div>
                      </div>
                      <div className="flex-1 min-w-0">
                        <div className="font-semibold text-[13.5px] truncate text-surface-900 dark:text-surface-100">{m.subject || "Reunião"}</div>
                        <div className="text-xs text-surface-500 truncate">
                          {m.client?.name ?? m.attendees.map((a) => a.name || a.email).slice(0, 2).join(", ")}{m.online ? " · Teams" : ""}
                        </div>
                      </div>
                      <button className={clsx("btn btn-sm", isNow && "btn-accent")} onClick={() => handleStart(toCalendarLink(m))}>
                        <Mic className="w-3 h-3" /> Gravar
                      </button>
                    </div>
                  );
                })}
              </div>
              <div className="px-4 py-3.5 text-[12px] text-surface-500 leading-relaxed border-t border-surface-200 dark:border-surface-800 flex gap-1.5">
                <Link2 className="w-3.5 h-3.5 flex-shrink-0 mt-0.5" />
                Gravações iniciadas daqui já nascem vinculadas à reunião e viram rascunho no JGRC ao final.
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};

const Row: React.FC<{ k: string; v: React.ReactNode }> = ({ k, v }) => (
  <div className="flex gap-2.5 text-[12.5px]">
    <span className="w-[72px] flex-shrink-0 text-surface-500">{k}</span>
    <span className="text-surface-800 dark:text-surface-200 min-w-0">{v}</span>
  </div>
);

/** Status da reunião no CRM: registrada / rascunho / local */
export const MeetingStatusTag: React.FC<{ meeting: Meeting }> = ({ meeting }) => {
  if (meeting.jgrc_event_id) return <span className="tag tag-green"><Check className="w-3 h-3" /> Registrada</span>;
  if (meeting.jgrc_draft_url) return <span className="tag tag-warn">Rascunho no JGRC</span>;
  return <span className="tag">Local</span>;
};
