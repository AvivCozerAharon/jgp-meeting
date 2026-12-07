// components/TranscriptionPanel.tsx
import React, { useEffect, useRef, useState, useCallback, useMemo } from "react";
import clsx from "clsx";
import { FileText, Copy, Check, Mic, Volume2, Search, ChevronUp, ChevronDown, X, Replace, Pencil, Trash2 } from "lucide-react";
import { deleteMeetingSegments } from "@/services/knowledgeService";
import { invoke } from "@tauri-apps/api/core";
import { ProcessingBadge } from "./LoadingSpinner";
import { RecordingDot } from "./AudioIndicator";
import type { TranscriptSegment } from "@/types";

// ─── parseTranscript export (kept for backward compat with HistoryPage) ────────

type SegmentSource = "mic" | "system" | null;

interface ParsedSegment {
  source: SegmentSource;
  text: string;
}

/**
 * Divide o texto da transcrição em segmentos baseados nos prefixos [Você] e [Reunião].
 * Transcrições antigas sem prefixos são retornadas como segmento único sem source.
 */
export function parseTranscript(text: string): ParsedSegment[] {
  if (!text.trim()) return [];

  const parts = text.split(/(\[(?:Você|Reunião)\])/);
  const segments: ParsedSegment[] = [];

  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];

    if (part === "[Você]") {
      const nextText = parts[i + 1]?.trim() || "";
      if (nextText) {
        segments.push({ source: "mic", text: nextText });
      }
      i++;
    } else if (part === "[Reunião]") {
      const nextText = parts[i + 1]?.trim() || "";
      if (nextText) {
        segments.push({ source: "system", text: nextText });
      }
      i++;
    } else if (part.trim()) {
      segments.push({ source: null, text: part.trim() });
    }
  }

  return segments;
}

// ─── TranscriptionPanel ───────────────────────────────────────────────────────

interface TranscriptionPanelProps {
  segments: TranscriptSegment[];
  /** Transcript plano para reuniões antigas (sem segments) */
  legacyTranscript?: string;
  /** Meeting ID — necessário para persistir edições. Null durante gravação ao vivo. */
  meetingId?: string | null;
  isCapturing: boolean;
  processingSource?: "mic" | "system" | null;
  duration?: number;
  className?: string;
  /** Participantes do convite — sugestões ao renomear um falante */
  participants?: string[];
  /** Chamado depois de editar/renomear/substituir, para o pai recarregar a reunião */
  onChanged?: () => void;
}

function formatTimer(secs: number): string {
  const m = Math.floor(secs / 60).toString().padStart(2, "0");
  const s = (secs % 60).toString().padStart(2, "0");
  return `${m}:${s}`;
}

const SIMULTANEOUS_THRESHOLD_MS = 2000;
// Mesmo falante continua no mesmo bloco; quebra só em pausa longa ou bloco muito comprido
const GROUP_MAX_GAP_MS = 10_000;
const GROUP_MAX_SPAN_MS = 90_000;

function formatOffset(ms: number): string {
  const total = Math.floor(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60).toString().padStart(2, "0");
  const s = (total % 60).toString().padStart(2, "0");
  return h > 0 ? `${h}:${m}:${s}` : `${m}:${s}`;
}

function speakerKey(seg: TranscriptSegment): string {
  return seg.source === "mic" ? "mic" : `system:${seg.speaker || ""}`;
}

interface SegmentGroup {
  key: string;
  source: "mic" | "system";
  speaker: string | null | undefined;
  startMs: number;
  segments: TranscriptSegment[];
}

function groupSegments(segments: TranscriptSegment[]): SegmentGroup[] {
  const groups: SegmentGroup[] = [];
  for (const seg of segments) {
    const cur = groups[groups.length - 1];
    const last = cur?.segments[cur.segments.length - 1];
    if (
      cur && last &&
      speakerKey(cur.segments[0]) === speakerKey(seg) &&
      seg.timestamp_ms - last.timestamp_ms <= GROUP_MAX_GAP_MS &&
      seg.timestamp_ms - cur.startMs <= GROUP_MAX_SPAN_MS
    ) {
      cur.segments.push(seg);
    } else {
      groups.push({
        key: `${seg.source}-${seg.timestamp_ms}`,
        source: seg.source,
        speaker: seg.speaker,
        startMs: seg.timestamp_ms,
        segments: [seg],
      });
    }
  }
  return groups;
}

// ─── Busca ────────────────────────────────────────────────────────────────────

/** Minúsculas e sem acento, mantendo o mesmo tamanho (os índices batem com o original). */
function fold(s: string): string {
  let out = "";
  for (let i = 0; i < s.length; i++) out += (s[i].normalize("NFD")[0] ?? s[i]).toLowerCase()[0] ?? s[i];
  return out;
}

/** Posições de `foldedQuery` em `text` (busca sem acento e sem maiúsculas). */
function findMatches(text: string, foldedQuery: string): number[] {
  if (!foldedQuery) return [];
  const hay = fold(text);
  const out: number[] = [];
  for (let i = hay.indexOf(foldedQuery); i !== -1; i = hay.indexOf(foldedQuery, i + foldedQuery.length)) out.push(i);
  return out;
}

/** Ocorrências como palavra inteira (mesma regra do substituir no backend). */
function countWholeWord(texts: string[], term: string): number {
  if (!term.trim()) return 0;
  const esc = term.trim().replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const re = new RegExp(`(?<![\\p{L}\\p{N}])${esc}(?![\\p{L}\\p{N}])`, "giu");
  return texts.reduce((n, t) => n + (t.match(re)?.length ?? 0), 0);
}

interface SegmentSpanProps {
  segment: TranscriptSegment;
  isLast: boolean;
  isCapturing: boolean;
  meetingId: string | null | undefined;
  /** Busca já "dobrada" (fold) */
  query: string;
  /** Índice global da 1ª ocorrência deste trecho */
  matchBase: number;
  /** Ocorrência ativa relativa a este trecho (-1 = nenhuma aqui) */
  activeLocal: number;
  onEdited?: () => void;
}

/** Um trecho dentro do bloco do falante — clicável para editar individualmente. */
const SegmentSpanInner: React.FC<SegmentSpanProps> = ({
  segment,
  isLast,
  isCapturing,
  meetingId,
  query,
  matchBase,
  activeLocal,
  onEdited,
}) => {
  const [editing, setEditing] = useState(false);
  const [editText, setEditText] = useState(segment.text);
  // displayText tracks the last saved value locally so the UI doesn't revert
  // to the stale prop after save (parent never re-fetches segments on edit)
  const [displayText, setDisplayText] = useState(segment.text);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  // Sync from prop only when the segment text changes externally (not on edit toggle)
  useEffect(() => {
    if (!editing) {
      setEditText(segment.text);
      setDisplayText(segment.text);
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [segment.text]);

  useEffect(() => {
    if (editing) textareaRef.current?.focus();
  }, [editing]);

  const handleClick = useCallback((e: React.MouseEvent) => {
    if (isCapturing) return;
    // Não abre edição se o usuário está só selecionando texto para copiar
    if (window.getSelection()?.toString()) return;
    e.stopPropagation();
    setEditing(true);
  }, [isCapturing]);

  const handleSave = useCallback(async () => {
    setEditing(false);
    const trimmed = editText.trim();
    if (trimmed === displayText || !meetingId) return;
    setDisplayText(trimmed);
    setEditText(trimmed);
    try {
      await invoke("update_meeting_segment", {
        meetingId,
        timestampMs: segment.timestamp_ms,
        text: trimmed,
      });
      onEdited?.();
    } catch (e) {
      console.error("Erro ao salvar segmento:", e);
      setDisplayText(displayText);
      setEditText(displayText);
    }
  }, [editText, displayText, segment.timestamp_ms, meetingId, onEdited]);

  const highlighted = useMemo(() => {
    const positions = findMatches(displayText, query);
    if (!positions.length) return displayText;
    const nodes: React.ReactNode[] = [];
    let cursor = 0;
    positions.forEach((pos, k) => {
      if (pos > cursor) nodes.push(displayText.slice(cursor, pos));
      nodes.push(
        <mark
          key={k}
          data-match={matchBase + k}
          className={clsx(
            "rounded-sm text-inherit",
            k === activeLocal ? "bg-amber-400 text-surface-900 dark:text-surface-900" : "bg-amber-200/70 dark:bg-amber-500/30",
          )}
        >
          {displayText.slice(pos, pos + query.length)}
        </mark>
      );
      cursor = pos + query.length;
    });
    if (cursor < displayText.length) nodes.push(displayText.slice(cursor));
    return nodes;
  }, [displayText, query, matchBase, activeLocal]);

  const handleKeyDown = useCallback((e: React.KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      textareaRef.current?.blur();
    } else if (e.key === "Escape") {
      setEditing(false);
      setEditText(displayText);
    }
  }, [displayText]);

  // Apagar o trecho (fora do registro). onMouseDown para não disparar o blur/salvar antes.
  const handleDelete = useCallback(async (e: React.MouseEvent) => {
    e.preventDefault();
    if (!meetingId) return;
    setEditing(false);
    try {
      await deleteMeetingSegments(meetingId, [[segment.source, segment.timestamp_ms]]);
      onEdited?.();
    } catch (err) {
      console.error("Erro ao apagar trecho:", err);
    }
  }, [meetingId, segment.source, segment.timestamp_ms, onEdited]);

  if (editing) {
    return (
      <span className="block">
        <textarea
          ref={textareaRef}
          value={editText}
          onChange={e => setEditText(e.target.value)}
          onBlur={handleSave}
          onKeyDown={handleKeyDown}
          className={clsx(
            "block w-full my-1 text-sm leading-relaxed resize-none bg-transparent outline-none",
            "text-surface-700 dark:text-surface-300",
            "border-b border-primary-400 dark:border-primary-500"
          )}
          rows={Math.max(2, Math.ceil(editText.length / 90), editText.split("\n").length)}
        />
        <span className="flex items-center gap-3 text-[11px] text-surface-400">
          Enter salva · Esc cancela
          <button onMouseDown={handleDelete} className="flex items-center gap-1 text-red-500 hover:underline"
                  title="Remove este trecho da transcrição (fora do registro). Gere o resumo de novo depois.">
            <Trash2 className="w-3 h-3" />Apagar trecho
          </button>
        </span>
      </span>
    );
  }

  return (
    <span
      data-ts={segment.timestamp_ms}
      onClick={handleClick}
      className={clsx(
        "rounded-sm transition-colors duration-100",
        !isCapturing && "cursor-text hover:bg-surface-100 dark:hover:bg-surface-700/50",
      )}
    >
      {highlighted}
      {isLast && isCapturing && (
        <span className="inline-block w-0.5 h-4 bg-primary-500 ml-0.5 align-middle animate-pulse" />
      )}
    </span>
  );
};

// memo: os trechos só redesenham quando o próprio segmento (ou seus props) muda.
const SegmentSpan = React.memo(SegmentSpanInner);

interface SpeakerLabelProps {
  speaker: string | null | undefined;
  canRename: boolean;
  listId: string;
  onRename: (from: string | null, to: string) => Promise<void>;
}

/** Nome do falante do áudio da chamada; clicável para renomear em toda a reunião. */
const SpeakerLabel: React.FC<SpeakerLabelProps> = ({ speaker, canRename, listId, onRename }) => {
  const current = speaker || "Reunião";
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (editing) inputRef.current?.select();
  }, [editing]);

  const commit = async () => {
    const to = value.trim();
    if (!to || to === current) {
      setEditing(false);
      return;
    }
    setBusy(true);
    try {
      await onRename(speaker || null, to);
      setEditing(false);
    } catch (e) {
      console.error("Erro ao renomear falante:", e);
    } finally {
      setBusy(false);
    }
  };

  if (editing) {
    return (
      <input
        ref={inputRef}
        list={listId}
        value={value}
        disabled={busy}
        onChange={e => setValue(e.target.value)}
        onBlur={commit}
        onKeyDown={e => {
          if (e.key === "Enter") { e.preventDefault(); commit(); }
          else if (e.key === "Escape") setEditing(false);
        }}
        placeholder="Nome de quem falou"
        className="text-xs font-semibold px-1.5 py-0.5 rounded-md w-48 outline-none bg-white dark:bg-surface-900 border border-blue-400 dark:border-blue-500/60 text-blue-700 dark:text-blue-300"
      />
    );
  }

  return (
    <button
      type="button"
      disabled={!canRename}
      onClick={() => { setValue(speaker || ""); setEditing(true); }}
      title={canRename ? "Renomear este falante em toda a reunião (mesmo nome de outro = junta os dois)" : undefined}
      className={clsx(
        "group/spk flex items-center gap-1 text-xs font-semibold text-blue-600 dark:text-blue-400 rounded",
        canRename && "hover:underline decoration-dotted underline-offset-2 cursor-pointer",
      )}
    >
      <Volume2 className="w-3 h-3" />{current}
      {canRename && <Pencil className="w-2.5 h-2.5 opacity-0 group-hover/spk:opacity-60 transition-opacity" />}
    </button>
  );
};

interface SegmentBlockProps {
  group: SegmentGroup;
  isLastGroup: boolean;
  isCapturing: boolean;
  meetingId: string | null | undefined;
  showSimultaneousMarker: boolean;
  processingSource: "mic" | "system" | null;
  query: string;
  matchBases: Map<string, number>;
  activeMatch: number;
  speakerListId: string;
  onRenameSpeaker: (from: string | null, to: string) => Promise<void>;
  onEdited?: () => void;
}

/** Bloco de um falante (estilo Plaud): cabeçalho com hora + nome, texto corrido. */
const SegmentBlock: React.FC<SegmentBlockProps> = ({
  group,
  isLastGroup,
  isCapturing,
  meetingId,
  showSimultaneousMarker,
  processingSource,
  query,
  matchBases,
  activeMatch,
  speakerListId,
  onRenameSpeaker,
  onEdited,
}) => {
  const isMic = group.source === "mic";
  const isProcessing = isLastGroup && processingSource === group.source;
  const canDelete = !!meetingId && !isCapturing;
  const [confirmDelete, setConfirmDelete] = useState(false);

  const deleteBlock = async () => {
    if (!meetingId) return;
    try {
      await deleteMeetingSegments(meetingId, group.segments.map(s => [s.source, s.timestamp_ms] as [string, number]));
      onEdited?.();
    } catch (err) {
      console.error("Erro ao apagar bloco:", err);
    } finally {
      setConfirmDelete(false);
    }
  };

  return (
    <>
      {showSimultaneousMarker && (
        <div className="flex items-center gap-2 -my-1">
          <div className="flex-1 border-t border-dashed border-surface-200 dark:border-surface-700" />
          <span className="text-[9px] text-surface-300 dark:text-surface-600 flex-shrink-0">simultâneo</span>
          <div className="flex-1 border-t border-dashed border-surface-200 dark:border-surface-700" />
        </div>
      )}
      <div className="group/block">
        <div className="flex items-center gap-2 mb-1">
          <span className="text-[11px] font-mono tabular-nums text-surface-400 dark:text-surface-500">
            {formatOffset(group.startMs)}
          </span>
          {isMic ? (
            <span className="flex items-center gap-1 text-xs font-semibold text-emerald-600 dark:text-emerald-400">
              <Mic className="w-3 h-3" />Você
            </span>
          ) : (
            <SpeakerLabel
              speaker={group.speaker}
              canRename={!!meetingId && !isCapturing}
              listId={speakerListId}
              onRename={onRenameSpeaker}
            />
          )}
          {isProcessing && (
            <span className={clsx(
              "w-1.5 h-1.5 rounded-full animate-pulse",
              isMic ? "bg-emerald-400" : "bg-blue-400",
            )} />
          )}
          {canDelete && (
            confirmDelete ? (
              <span className="ml-auto flex items-center gap-2 text-[11px]">
                <span className="text-surface-500">Apagar este bloco (fora do registro)?</span>
                <button onClick={deleteBlock} className="font-semibold text-red-500 hover:underline">Apagar</button>
                <button onClick={() => setConfirmDelete(false)} className="text-surface-400 hover:underline">Cancelar</button>
              </span>
            ) : (
              <button onClick={() => setConfirmDelete(true)}
                      title="Apagar este bloco da transcrição (fora do registro)"
                      className="ml-auto p-0.5 rounded text-surface-300 hover:text-red-500 opacity-0 group-hover/block:opacity-100 transition-opacity">
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            )
          )}
        </div>
        <p className="text-sm leading-relaxed text-surface-700 dark:text-surface-300 whitespace-pre-wrap selection:bg-primary-100 dark:selection:bg-primary-500/30">
          {group.segments.map((seg, i) => {
            const key = `${seg.source}-${seg.timestamp_ms}`;
            const base = matchBases.get(key) ?? -1;
            return (
              <React.Fragment key={key}>
                {i > 0 && " "}
                <SegmentSpan
                  segment={seg}
                  isLast={isLastGroup && i === group.segments.length - 1}
                  isCapturing={isCapturing}
                  meetingId={meetingId}
                  query={base >= 0 ? query : ""}
                  matchBase={base}
                  activeLocal={base >= 0 && activeMatch >= base ? activeMatch - base : -1}
                  onEdited={onEdited}
                />
              </React.Fragment>
            );
          })}
        </p>
      </div>
    </>
  );
};

const TranscriptionPanelInner: React.FC<TranscriptionPanelProps> = ({
  segments,
  legacyTranscript,
  meetingId,
  isCapturing,
  processingSource = null,
  duration = 0,
  className,
  participants,
  onChanged,
}) => {
  const scrollRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const isAtBottomRef = useRef(true);
  const [copied, setCopied] = useState(false);

  const groups = useMemo(() => groupSegments(segments), [segments]);
  const hasSegments = segments.length > 0;
  const hasLegacy = !hasSegments && !!legacyTranscript?.trim();
  const isEmpty = !hasSegments && !hasLegacy;
  const canEdit = !!meetingId && !isCapturing;

  const fullText = hasSegments
    ? segments.map(s => s.text).join(" ")
    : legacyTranscript ?? "";

  // ─── Busca / substituir ─────────────────────────────────────────────────────
  const [searchOpen, setSearchOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [activeMatch, setActiveMatch] = useState(0);
  const [replaceWith, setReplaceWith] = useState("");
  const [saveRule, setSaveRule] = useState(true);
  const [replaceBusy, setReplaceBusy] = useState(false);
  const [replaceMsg, setReplaceMsg] = useState<string | null>(null);

  const foldedQuery = searchOpen ? fold(search.trim()) : "";
  const { matchBases, totalMatches } = useMemo(() => {
    const bases = new Map<string, number>();
    let total = 0;
    if (foldedQuery) {
      for (const g of groups) {
        for (const s of g.segments) {
          const n = findMatches(s.text, foldedQuery).length;
          if (n) {
            bases.set(`${s.source}-${s.timestamp_ms}`, total);
            total += n;
          }
        }
      }
    }
    return { matchBases: bases, totalMatches: total };
  }, [groups, foldedQuery]);
  const wholeWordCount = useMemo(
    () => (canEdit && searchOpen ? countWholeWord(segments.map(s => s.text), search) : 0),
    [canEdit, searchOpen, segments, search],
  );

  useEffect(() => setActiveMatch(0), [foldedQuery]);
  useEffect(() => {
    if (!totalMatches) return;
    scrollRef.current
      ?.querySelector(`[data-match="${activeMatch}"]`)
      ?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [activeMatch, totalMatches, foldedQuery]);

  const openSearch = useCallback(() => {
    setSearchOpen(true);
    setTimeout(() => searchRef.current?.select(), 0);
  }, []);
  const closeSearch = () => {
    setSearchOpen(false);
    setReplaceMsg(null);
  };
  const step = (dir: 1 | -1) => {
    if (totalMatches) setActiveMatch(m => (m + dir + totalMatches) % totalMatches);
  };

  // Ctrl+F abre a busca
  useEffect(() => {
    if (!hasSegments) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        openSearch();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [hasSegments, openSearch]);

  const handleReplace = async () => {
    if (!meetingId || !search.trim()) return;
    setReplaceBusy(true);
    setReplaceMsg(null);
    try {
      const n = await invoke<number>("replace_in_meeting", {
        meetingId,
        from: search.trim(),
        to: replaceWith.trim(),
        saveRule,
      });
      setReplaceMsg(
        `${n} ${n === 1 ? "troca" : "trocas"}` +
        (saveRule ? " · vai corrigir sozinho nas próximas reuniões" : ""),
      );
      onChanged?.();
    } catch (e) {
      setReplaceMsg(String(e));
    } finally {
      setReplaceBusy(false);
    }
  };

  // ─── Falantes ───────────────────────────────────────────────────────────────
  const speakerListId = `speakers-${meetingId ?? "live"}`;
  const speakerOptions = useMemo(() => {
    const names = new Set<string>();
    segments.forEach(s => s.source === "system" && s.speaker && names.add(s.speaker));
    participants?.forEach(p => p.trim() && names.add(p.trim()));
    return [...names].sort((a, b) => a.localeCompare(b, "pt-BR"));
  }, [segments, participants]);

  const handleRenameSpeaker = useCallback(async (from: string | null, to: string) => {
    if (!meetingId) return;
    await invoke("rename_meeting_speaker", { meetingId, from, to });
    onChanged?.();
  }, [meetingId, onChanged]);

  useEffect(() => {
    if (!isCapturing) {
      isAtBottomRef.current = true;
      return;
    }
    if (!isAtBottomRef.current) return;
    const el = scrollRef.current;
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }, [segments, isCapturing]);

  const handleScroll = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    isAtBottomRef.current = el.scrollTop + el.clientHeight >= el.scrollHeight - 20;
  }, []);

  const handleCopy = async () => {
    if (!fullText) return;
    const copyText = hasSegments
      ? groups
          .map(g => `${formatOffset(g.startMs)} ${g.source === "mic" ? "Você" : g.speaker || "Reunião"}\n${g.segments.map(s => s.text.trim()).join(" ")}`)
          .join("\n\n")
      : fullText;
    try {
      await navigator.clipboard.writeText(copyText);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {}
  };

  return (
    <div
      className={clsx(
        "flex flex-col rounded-2xl overflow-hidden",
        "bg-white border border-surface-100 shadow-card",
        "dark:bg-surface-800/60 dark:border-surface-700/50 dark:shadow-none",
        className
      )}
    >
      <div className="flex items-center justify-between px-4 py-3 border-b border-surface-100 dark:border-surface-700/50 flex-shrink-0">
        <div className="flex items-center gap-2">
          <FileText className="w-4 h-4 text-surface-400 dark:text-surface-500" />
          <span className="text-sm font-semibold text-surface-700 dark:text-surface-200">Transcrição</span>
          {isCapturing && (
            <div className="flex items-center gap-1.5 ml-1">
              <RecordingDot isActive />
              <span className="text-xs font-mono text-primary-600 dark:text-primary-400 font-medium">
                {formatTimer(duration)}
              </span>
            </div>
          )}
        </div>
        <div className="flex items-center gap-2">
          {processingSource && <ProcessingBadge />}
          {hasSegments && (
            <button
              onClick={() => (searchOpen ? closeSearch() : openSearch())}
              title="Buscar na transcrição (Ctrl+F)"
              className={clsx(
                "flex items-center gap-1 px-2 py-1 rounded-lg text-xs font-medium transition-all duration-150",
                searchOpen
                  ? "bg-primary-50 text-primary-600 dark:bg-primary-500/20 dark:text-primary-400"
                  : "text-surface-400 hover:text-surface-600 hover:bg-surface-50 dark:hover:text-surface-300 dark:hover:bg-surface-700/50"
              )}
            >
              <Search className="w-3.5 h-3.5" />Buscar
            </button>
          )}
          {!isEmpty && (
            <button
              onClick={handleCopy}
              title="Copiar transcrição"
              className={clsx(
                "flex items-center gap-1 px-2 py-1 rounded-lg text-xs font-medium transition-all duration-150",
                copied
                  ? "bg-primary-50 text-primary-600 dark:bg-primary-500/20 dark:text-primary-400"
                  : "text-surface-400 hover:text-surface-600 hover:bg-surface-50 dark:hover:text-surface-300 dark:hover:bg-surface-700/50"
              )}
            >
              {copied ? <><Check className="w-3.5 h-3.5" />Copiado!</> : <><Copy className="w-3.5 h-3.5" />Copiar</>}
            </button>
          )}
          {!isEmpty && (
            <span className="text-xs text-surface-400 dark:text-surface-500">
              {fullText.split(/\s+/).filter(Boolean).length} palavras
            </span>
          )}
        </div>
      </div>

      {searchOpen && hasSegments && (
        <div className="px-4 py-2 border-b border-surface-100 dark:border-surface-700/50 flex-shrink-0 space-y-2 bg-surface-50/50 dark:bg-surface-900/30">
          <div className="flex items-center gap-2">
            <div className="flex-1 flex items-center gap-2 px-2.5 py-1.5 rounded-lg border border-surface-200 dark:border-surface-700 bg-white dark:bg-surface-800">
              <Search className="w-3.5 h-3.5 text-surface-400 flex-shrink-0" />
              <input
                ref={searchRef}
                value={search}
                onChange={e => { setSearch(e.target.value); setReplaceMsg(null); }}
                onKeyDown={e => {
                  if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
                  else if (e.key === "Escape") closeSearch();
                }}
                placeholder="Buscar na transcrição…"
                className="flex-1 min-w-0 text-sm bg-transparent outline-none text-surface-800 dark:text-surface-200 placeholder:text-surface-400"
              />
              <span className="text-xs tabular-nums text-surface-400 flex-shrink-0">
                {foldedQuery ? (totalMatches ? `${activeMatch + 1}/${totalMatches}` : "0") : ""}
              </span>
            </div>
            <button onClick={() => step(-1)} disabled={!totalMatches} title="Anterior (Shift+Enter)"
                    className="p-1.5 rounded-lg text-surface-500 hover:bg-surface-100 dark:hover:bg-surface-700/50 disabled:opacity-40">
              <ChevronUp className="w-4 h-4" />
            </button>
            <button onClick={() => step(1)} disabled={!totalMatches} title="Próxima (Enter)"
                    className="p-1.5 rounded-lg text-surface-500 hover:bg-surface-100 dark:hover:bg-surface-700/50 disabled:opacity-40">
              <ChevronDown className="w-4 h-4" />
            </button>
            <button onClick={closeSearch} title="Fechar (Esc)"
                    className="p-1.5 rounded-lg text-surface-500 hover:bg-surface-100 dark:hover:bg-surface-700/50">
              <X className="w-4 h-4" />
            </button>
          </div>
          {canEdit && (
            <div className="flex flex-wrap items-center gap-2">
              <div className="flex-1 min-w-[12rem] flex items-center gap-2 px-2.5 py-1.5 rounded-lg border border-surface-200 dark:border-surface-700 bg-white dark:bg-surface-800">
                <Replace className="w-3.5 h-3.5 text-surface-400 flex-shrink-0" />
                <input
                  value={replaceWith}
                  onChange={e => { setReplaceWith(e.target.value); setReplaceMsg(null); }}
                  onKeyDown={e => { if (e.key === "Enter" && wholeWordCount) { e.preventDefault(); handleReplace(); } }}
                  placeholder="Substituir por…"
                  className="flex-1 min-w-0 text-sm bg-transparent outline-none text-surface-800 dark:text-surface-200 placeholder:text-surface-400"
                />
              </div>
              <label className="flex items-center gap-1.5 text-xs text-surface-500 cursor-pointer select-none"
                     title="Guarda a troca nas Correções Automáticas (Configurações) e aplica em toda transcrição nova">
                <input type="checkbox" checked={saveRule} onChange={e => setSaveRule(e.target.checked)} className="accent-primary-500" />
                Corrigir sempre
              </label>
              <button
                onClick={handleReplace}
                disabled={replaceBusy || !wholeWordCount}
                title="Troca a palavra inteira, sem diferenciar maiúsculas"
                className="btn btn-sm"
              >
                {replaceBusy ? "Substituindo…" : `Substituir ${wholeWordCount || ""}`.trim()}
              </button>
              {replaceMsg && <span className="text-xs text-surface-500 w-full">{replaceMsg}</span>}
            </div>
          )}
        </div>
      )}

      <div ref={scrollRef} className="flex-1 overflow-y-auto p-4 min-h-0" onScroll={handleScroll}>
        <datalist id={speakerListId}>
          {speakerOptions.map(n => <option key={n} value={n} />)}
        </datalist>
        {isEmpty ? (
          <div className="h-full flex flex-col items-center justify-center gap-3 text-center py-12">
            <div className={clsx("w-12 h-12 rounded-full flex items-center justify-center", isCapturing ? "bg-primary-50 dark:bg-primary-500/10 animate-pulse-slow" : "bg-surface-50 dark:bg-surface-800")}>
              <FileText className={clsx("w-6 h-6", isCapturing ? "text-primary-400" : "text-surface-300 dark:text-surface-600")} />
            </div>
            <div>
              <p className="text-sm font-medium text-surface-500 dark:text-surface-400">
                {isCapturing ? "Aguardando fala..." : "Nenhuma transcrição ainda"}
              </p>
              <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
                {isCapturing ? "O texto aparecerá aqui conforme a reunião avança" : "Pressione Start Listening para iniciar"}
              </p>
            </div>
          </div>
        ) : hasLegacy ? (
          <div className="py-1">
            <p className="text-sm leading-relaxed text-surface-700 dark:text-surface-300 whitespace-pre-wrap">
              {legacyTranscript}
            </p>
          </div>
        ) : (
          <div className="space-y-4">
            {groups.map((group, i) => {
              const prev = groups[i - 1];
              const prevLast = prev?.segments[prev.segments.length - 1];
              const showSimultaneous = !!prevLast &&
                Math.abs(group.startMs - prevLast.timestamp_ms) < SIMULTANEOUS_THRESHOLD_MS &&
                group.source !== prev.source;
              return (
                <SegmentBlock
                  key={group.key}
                  group={group}
                  isLastGroup={i === groups.length - 1}
                  isCapturing={isCapturing}
                  meetingId={meetingId}
                  showSimultaneousMarker={showSimultaneous}
                  processingSource={processingSource}
                  query={foldedQuery}
                  matchBases={matchBases}
                  activeMatch={activeMatch}
                  speakerListId={speakerListId}
                  onRenameSpeaker={handleRenameSpeaker}
                  onEdited={onChanged}
                />
              );
            })}
          </div>
        )}
      </div>

      {!isEmpty && (
        <div className="px-4 py-2 border-t border-surface-50 dark:border-surface-700/30 bg-surface-50/50 dark:bg-surface-900/30 flex-shrink-0">
          <p className="text-xs text-surface-400 dark:text-surface-500">
            {fullText.length.toLocaleString("pt-BR")} caracteres
          </p>
        </div>
      )}
    </div>
  );
};

// memo: a transcricao so redesenha quando segments/estado mudam, nao a cada
// atualizacao dos medidores de nivel da pagina.
export const TranscriptionPanel = React.memo(TranscriptionPanelInner);
