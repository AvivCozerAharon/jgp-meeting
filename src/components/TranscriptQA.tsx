// components/TranscriptQA.tsx
// Perguntas sobre a transcrição de uma reunião, com receitas (/comando) e horários clicáveis.

import React, { useState, useRef, useEffect } from "react";
import { MessageCircle, AlertCircle, User, Bot } from "lucide-react";
import { askAboutTranscript } from "@/services/aiSummaryService";
import { getRecipes, type Recipe } from "@/services/knowledgeService";
import { AskInput, displayQuestion } from "./AskInput";
import { AnswerText } from "./AnswerText";
import { Spinner } from "./LoadingSpinner";

interface QAPair {
  question: string;
  answer: string;
  id: number;
}

interface TranscriptQAProps {
  meetingId: string;
  apiKey: string;
  model?: string;
  hasTranscript: boolean;
  /** Clique num horário da resposta → vai até o trecho na transcrição */
  onSeek?: (ms: number) => void;
}

export const TranscriptQA: React.FC<TranscriptQAProps> = ({
  meetingId,
  apiKey,
  model,
  hasTranscript,
  onSeek,
}) => {
  const [pairs, setPairs] = useState<QAPair[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recipes, setRecipes] = useState<Recipe[]>([]);
  const bottomRef = useRef<HTMLDivElement>(null);
  const idRef = useRef(0);

  useEffect(() => {
    getRecipes().then(setRecipes).catch(() => {});
  }, []);

  // Scroll para o fim ao adicionar novas respostas
  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [pairs, isLoading]);

  const handleAsk = async (q: string) => {
    if (isLoading) return;
    setIsLoading(true);
    setError(null);
    try {
      const answer = await askAboutTranscript(meetingId, q, apiKey, model);
      setPairs((prev) => [...prev, { question: q, answer, id: idRef.current++ }]);
    } catch (err) {
      setError(String(err));
    } finally {
      setIsLoading(false);
    }
  };

  if (!hasTranscript) {
    return (
      <div className="flex flex-col items-center justify-center h-full gap-3 text-center py-8">
        <MessageCircle className="w-8 h-8 text-surface-300 dark:text-surface-600" />
        <p className="text-sm text-surface-400 dark:text-surface-500">
          Esta reunião não possui transcrição para consultar.
        </p>
      </div>
    );
  }

  return (
    <div className="flex flex-col h-full gap-3">
      <div className="flex-1 overflow-y-auto space-y-3 min-h-0">
        {pairs.length === 0 && !isLoading && (
          <div className="flex flex-col items-center justify-center py-8 gap-2 text-center">
            <MessageCircle className="w-8 h-8 text-surface-300 dark:text-surface-600" />
            <p className="text-xs text-surface-400 dark:text-surface-500 leading-relaxed">
              Pergunte sobre esta reunião ou use uma receita abaixo.
              <br />
              Os horários na resposta levam ao trecho da transcrição.
            </p>
          </div>
        )}

        {pairs.map((pair) => (
          <div key={pair.id} className="space-y-2">
            <div className="flex items-start gap-2 justify-end">
              <div className="max-w-[85%] bg-primary-500 text-white text-xs rounded-2xl rounded-tr-sm px-3 py-2 leading-relaxed">
                {displayQuestion(pair.question, recipes)}
              </div>
              <div className="w-6 h-6 rounded-full bg-primary-100 dark:bg-primary-500/20 flex items-center justify-center flex-shrink-0">
                <User className="w-3.5 h-3.5 text-primary-600 dark:text-primary-400" />
              </div>
            </div>
            <div className="flex items-start gap-2">
              <div className="w-6 h-6 rounded-full bg-surface-100 dark:bg-surface-700 flex items-center justify-center flex-shrink-0">
                <Bot className="w-3.5 h-3.5 text-surface-500 dark:text-surface-400" />
              </div>
              <div className="max-w-[85%] bg-surface-50 dark:bg-surface-800/60 border border-surface-100 dark:border-surface-700 text-surface-700 dark:text-surface-200 text-[13px] rounded-2xl rounded-tl-sm px-3 py-2">
                <AnswerText text={pair.answer} onTime={onSeek} />
              </div>
            </div>
          </div>
        ))}

        {isLoading && (
          <div className="flex items-start gap-2">
            <div className="w-6 h-6 rounded-full bg-surface-100 dark:bg-surface-700 flex items-center justify-center flex-shrink-0">
              <Bot className="w-3.5 h-3.5 text-surface-500" />
            </div>
            <div className="bg-surface-50 dark:bg-surface-800/60 border border-surface-100 dark:border-surface-700 rounded-2xl rounded-tl-sm px-3 py-2">
              <Spinner size="xs" />
            </div>
          </div>
        )}

        <div ref={bottomRef} />
      </div>

      {error && (
        <div className="flex items-start gap-1.5 p-2 bg-red-50 dark:bg-red-500/10 border border-red-200 dark:border-red-500/20 rounded-xl flex-shrink-0">
          <AlertCircle className="w-3.5 h-3.5 text-red-500 mt-0.5 flex-shrink-0" />
          <p className="text-xs text-red-700 dark:text-red-400">{error}</p>
        </div>
      )}

      <AskInput onAsk={handleAsk} disabled={isLoading} placeholder="Pergunte sobre esta reunião ou use / para receitas" />
    </div>
  );
};
