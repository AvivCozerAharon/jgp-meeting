// components/LiveAskCard.tsx
// Perguntar durante a reunião: "o que ele disse sobre o prazo?", "/promessas"...
// Responde só com o que já foi transcrito; respostas curtas.

import React, { useEffect, useState } from "react";
import { HelpCircle, AlertCircle, X } from "lucide-react";
import { askLive, getRecipes, type Recipe } from "@/services/knowledgeService";
import { AskInput, displayQuestion } from "./AskInput";
import { AnswerText } from "./AnswerText";
import { Spinner } from "./LoadingSpinner";

interface QA {
  id: number;
  question: string;
  answer?: string;
  error?: string;
}

let nextId = 0;

export const LiveAskCard: React.FC = () => {
  const [items, setItems] = useState<QA[]>([]);
  const [loading, setLoading] = useState(false);
  const [recipes, setRecipes] = useState<Recipe[]>([]);

  useEffect(() => {
    getRecipes().then(setRecipes).catch(() => {});
  }, []);

  const ask = async (question: string) => {
    const id = nextId++;
    setItems((xs) => [{ id, question }, ...xs].slice(0, 4));
    setLoading(true);
    try {
      const answer = await askLive(question);
      setItems((xs) => xs.map((x) => (x.id === id ? { ...x, answer } : x)));
    } catch (e) {
      setItems((xs) => xs.map((x) => (x.id === id ? { ...x, error: String(e) } : x)));
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="card p-4 flex flex-col gap-2.5">
      <div className="flex items-center gap-2 font-semibold text-sm text-surface-900 dark:text-surface-100">
        <HelpCircle className="w-4 h-4" /> Perguntar ao vivo
      </div>
      <AskInput onAsk={ask} disabled={loading} compact placeholder="O que foi dito sobre…? (ou /promessas)" showChips={false} />
      {items.length === 0 ? (
        <p className="text-[12.5px] text-surface-500 leading-relaxed">
          Perdeu algo? Pergunte sobre o que já foi falado. Os horários levam ao trecho.
        </p>
      ) : (
        <div className="flex flex-col gap-2 max-h-72 overflow-y-auto">
          {items.map((it) => (
            <div key={it.id} className="rounded-lg bg-surface-50 dark:bg-surface-800/60 border border-surface-100 dark:border-surface-700 p-2.5">
              <div className="flex items-start gap-1 text-[11px] font-semibold text-primary-600 dark:text-primary-400">
                <span className="flex-1">{displayQuestion(it.question, recipes)}</span>
                <button className="text-surface-400 hover:text-surface-600" onClick={() => setItems((xs) => xs.filter((x) => x.id !== it.id))}>
                  <X className="w-3 h-3" />
                </button>
              </div>
              {it.answer ? (
                <AnswerText
                  text={it.answer}
                  className="mt-1 text-[12.5px] text-surface-700 dark:text-surface-300 whitespace-pre-wrap leading-relaxed select-text"
                  onTime={(ms) => {
                    const rows = Array.from(document.querySelectorAll<HTMLElement>("[data-ts]"));
                    const target = rows.filter((r) => Number(r.dataset.ts) <= ms + 1500).pop() ?? rows[0];
                    target?.scrollIntoView({ behavior: "smooth", block: "center" });
                  }}
                />
              ) : it.error ? (
                <div className="mt-1 flex items-start gap-1 text-[12px] text-red-500"><AlertCircle className="w-3.5 h-3.5 mt-0.5" />{it.error}</div>
              ) : (
                <div className="mt-1"><Spinner size="xs" /></div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
};
