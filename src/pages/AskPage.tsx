// pages/AskPage.tsx
// Perguntar sobre TODAS as reuniões: a IA busca os trechos pertinentes e responde citando
// as fontes [n]; cada fonte abre a reunião no ponto exato.

import React, { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { Sparkles, User, Bot, AlertCircle, FileText, Quote, Trash2 } from "lucide-react";
import { askAllMeetings, getRecipes, type AskAnswer, type AskSource, type Recipe } from "@/services/knowledgeService";
import { AskInput, displayQuestion } from "@/components/AskInput";
import { AnswerText } from "@/components/AnswerText";
import { Spinner } from "@/components/LoadingSpinner";

interface Turn {
  id: number;
  question: string;
  result?: AskAnswer;
  error?: string;
}

interface AskPageProps {
  onOpenMeeting: (meetingId: string, timestampMs?: number | null) => void;
}

const EXAMPLES = [
  "O que os clientes têm falado sobre crédito privado?",
  "Quem pediu material ou lâmina e ainda não recebeu?",
  "Quais objeções apareceram sobre o Strategy este mês?",
  "Resuma tudo o que já conversamos com a última fundação que visitei.",
];

function fmtTs(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

const SourceCard: React.FC<{ s: AskSource; domId: string; active: boolean; onOpen: () => void }> = ({ s, domId, active, onOpen }) => (
  <button
    id={domId}
    onClick={onOpen}
    className={clsx(
      "w-full text-left p-2.5 rounded-xl border transition-colors",
      active
        ? "border-primary-500 bg-primary-500/10"
        : "border-surface-200 dark:border-surface-700 hover:bg-surface-100 dark:hover:bg-surface-800",
    )}
  >
    <div className="flex items-center gap-2 text-[11px] text-surface-500">
      <span className="inline-flex items-center justify-center min-w-[1.25rem] h-[1.1rem] px-1 rounded font-semibold bg-primary-500/15 text-primary-700 dark:text-primary-300">{s.n}</span>
      <span className="font-semibold text-surface-800 dark:text-surface-200 truncate">{s.title}</span>
      <span className="flex-shrink-0">{s.date}</span>
      <span className="flex-shrink-0 flex items-center gap-1">
        {s.timestamp_ms === null ? <><FileText className="w-3 h-3" />resumo</> : <><Quote className="w-3 h-3" />{fmtTs(s.timestamp_ms)}</>}
      </span>
    </div>
    <div className="mt-1 text-xs text-surface-600 dark:text-surface-400 line-clamp-3 whitespace-pre-wrap">{s.excerpt}</div>
  </button>
);

export const AskPage: React.FC<AskPageProps> = ({ onOpenMeeting }) => {
  const [turns, setTurns] = useState<Turn[]>([]);
  const [loading, setLoading] = useState(false);
  const [recipes, setRecipes] = useState<Recipe[]>([]);
  const [activeCite, setActiveCite] = useState<{ turn: number; n: number } | null>(null);
  const [showAll, setShowAll] = useState<Record<number, boolean>>({});
  const bottomRef = useRef<HTMLDivElement>(null);
  const idRef = useRef(0);

  useEffect(() => {
    getRecipes().then(setRecipes).catch(() => {});
  }, []);
  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [turns.length, loading]);

  const ask = async (question: string) => {
    const id = idRef.current++;
    setTurns((t) => [...t, { id, question }]);
    setLoading(true);
    try {
      const result = await askAllMeetings(question);
      setTurns((t) => t.map((x) => (x.id === id ? { ...x, result } : x)));
    } catch (e) {
      setTurns((t) => t.map((x) => (x.id === id ? { ...x, error: String(e) } : x)));
    } finally {
      setLoading(false);
    }
  };

  const cite = (turnId: number, n: number) => {
    setActiveCite({ turn: turnId, n });
    setShowAll((s) => ({ ...s, [turnId]: true }));
    setTimeout(() => document.getElementById(`src-${turnId}-${n}`)?.scrollIntoView({ behavior: "smooth", block: "nearest" }), 50);
  };

  return (
    <div className="flex flex-col h-full bg-surface-100 dark:bg-surface-950">
      <div className="page-header">
        <div>
          <div className="page-title">Perguntar</div>
          <div className="page-sub">Sobre todas as suas reuniões — a resposta cita de onde tirou</div>
        </div>
        <div className="flex-1" />
        {turns.length > 0 && (
          <button className="btn btn-sm btn-ghost" onClick={() => setTurns([])} disabled={loading}>
            <Trash2 className="w-3.5 h-3.5" /> Limpar
          </button>
        )}
      </div>

      <div className="flex-1 min-h-0 flex flex-col max-w-4xl w-full mx-auto px-6 py-4 gap-3">
        <div className="flex-1 min-h-0 overflow-y-auto space-y-5 pr-1">
          {turns.length === 0 && (
            <div className="h-full flex flex-col items-center justify-center gap-4 text-center">
              <div className="w-14 h-14 rounded-2xl bg-primary-500/10 flex items-center justify-center">
                <Sparkles className="w-7 h-7 text-primary-500" />
              </div>
              <p className="text-sm text-surface-500 max-w-md">
                Pergunte qualquer coisa sobre o histórico. A IA procura nas transcrições e resumos e mostra as fontes.
              </p>
              <div className="flex flex-col gap-1.5 w-full max-w-md">
                {EXAMPLES.map((ex) => (
                  <button key={ex} className="text-left text-[13px] px-3 py-2 rounded-xl border border-surface-200 dark:border-surface-800 bg-white dark:bg-surface-900 hover:border-primary-500 text-surface-700 dark:text-surface-300"
                          onClick={() => ask(ex)} disabled={loading}>
                    {ex}
                  </button>
                ))}
              </div>
            </div>
          )}

          {turns.map((t) => {
            const cited = new Set((t.result?.answer.match(/\[(\d{1,3})\]/g) ?? []).map((c) => Number(c.slice(1, -1))));
            const sources = t.result?.sources ?? [];
            const visible = showAll[t.id] ? sources : sources.filter((s) => cited.has(s.n));
            return (
              <div key={t.id} className="space-y-2">
                <div className="flex items-start gap-2 justify-end">
                  <div className="max-w-[80%] bg-primary-500 text-white text-sm rounded-2xl rounded-tr-sm px-3.5 py-2">
                    {displayQuestion(t.question, recipes)}
                  </div>
                  <div className="w-7 h-7 rounded-full bg-primary-100 dark:bg-primary-500/20 flex items-center justify-center flex-shrink-0">
                    <User className="w-4 h-4 text-primary-600 dark:text-primary-400" />
                  </div>
                </div>
                <div className="flex items-start gap-2">
                  <div className="w-7 h-7 rounded-full bg-surface-200 dark:bg-surface-800 flex items-center justify-center flex-shrink-0">
                    <Bot className="w-4 h-4 text-surface-500" />
                  </div>
                  <div className="flex-1 min-w-0 card p-4 space-y-3">
                    {!t.result && !t.error && (
                      <div className="flex items-center gap-2 text-sm text-surface-500"><Spinner size="xs" /> Procurando nas reuniões…</div>
                    )}
                    {t.error && (
                      <div className="flex items-start gap-1.5 text-sm text-red-600 dark:text-red-400">
                        <AlertCircle className="w-4 h-4 mt-0.5 flex-shrink-0" />{t.error}
                      </div>
                    )}
                    {t.result && (
                      <>
                        <AnswerText text={t.result.answer} onCite={(n) => cite(t.id, n)}
                                    className="text-sm text-surface-800 dark:text-surface-200 whitespace-pre-wrap leading-relaxed select-text" />
                        {sources.length > 0 && (
                          <div className="space-y-1.5">
                            <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-surface-400">
                              Fontes
                              {visible.length < sources.length && (
                                <button className="normal-case font-normal tracking-normal text-primary-600 hover:underline"
                                        onClick={() => setShowAll((s) => ({ ...s, [t.id]: true }))}>
                                  ver todas ({sources.length})
                                </button>
                              )}
                            </div>
                            {visible.map((s) => (
                              <SourceCard key={s.n} s={s} domId={`src-${t.id}-${s.n}`}
                                          active={activeCite?.turn === t.id && activeCite.n === s.n}
                                          onOpen={() => onOpenMeeting(s.meeting_id, s.timestamp_ms)} />
                            ))}
                          </div>
                        )}
                      </>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
          <div ref={bottomRef} />
        </div>

        <AskInput onAsk={ask} disabled={loading} placeholder="Pergunte sobre todas as reuniões ou use / para receitas" autoFocus />
      </div>
    </div>
  );
};
