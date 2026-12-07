// components/AnswerText.tsx
// Resposta da IA com citações clicáveis: [n] (fonte) e [mm:ss] (horário da reunião).

import React, { useMemo } from "react";
import { parseAnswer } from "@/services/knowledgeService";

interface AnswerTextProps {
  text: string;
  onCite?: (n: number) => void;
  onTime?: (ms: number) => void;
  className?: string;
}

export const AnswerText: React.FC<AnswerTextProps> = ({ text, onCite, onTime, className }) => {
  const parts = useMemo(() => parseAnswer(text), [text]);
  return (
    <div className={className ?? "whitespace-pre-wrap leading-relaxed select-text"}>
      {parts.map((p, i) => {
        if (p.kind === "text") return <React.Fragment key={i}>{p.text}</React.Fragment>;
        if (p.kind === "cite") {
          return onCite ? (
            <button key={i} onClick={() => onCite(p.n)}
                    className="inline-flex items-center justify-center min-w-[1.25rem] h-[1.1rem] px-1 mx-0.5 align-text-top rounded text-[10px] font-semibold bg-primary-500/15 text-primary-700 dark:text-primary-300 hover:bg-primary-500/30">
              {p.n}
            </button>
          ) : <React.Fragment key={i}>[{p.n}]</React.Fragment>;
        }
        return onTime ? (
          <button key={i} onClick={() => onTime(p.ms)}
                  className="font-mono text-[11px] px-1 rounded bg-blue-500/10 text-blue-700 dark:text-blue-300 hover:bg-blue-500/25">
            {p.label}
          </button>
        ) : <React.Fragment key={i}>[{p.label}]</React.Fragment>;
      })}
    </div>
  );
};
