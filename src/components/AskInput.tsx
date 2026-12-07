// components/AskInput.tsx
// Campo de pergunta com receitas: digitar "/" abre a lista (/objecoes, /proximos...),
// e os chips embaixo disparam a receita direto.

import React, { useEffect, useMemo, useRef, useState } from "react";
import clsx from "clsx";
import { Send, Wand2 } from "lucide-react";
import { getRecipes, type Recipe } from "@/services/knowledgeService";

interface AskInputProps {
  onAsk: (question: string) => void;
  disabled?: boolean;
  placeholder?: string;
  /** Mostra as receitas como chips embaixo do campo */
  showChips?: boolean;
  compact?: boolean;
  autoFocus?: boolean;
}

export const AskInput: React.FC<AskInputProps> = ({ onAsk, disabled, placeholder, showChips = true, compact, autoFocus }) => {
  const [value, setValue] = useState("");
  const [recipes, setRecipes] = useState<Recipe[]>([]);
  const [highlight, setHighlight] = useState(0);
  const ref = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    getRecipes().then(setRecipes).catch(() => setRecipes([]));
  }, []);

  // "/obj" (sem espaço ainda) → sugestões
  const slash = value.startsWith("/") && !/\s/.test(value) ? value.slice(1).toLowerCase() : null;
  const suggestions = useMemo(
    () => (slash === null ? [] : recipes.filter((r) => r.command.startsWith(slash) || r.name.toLowerCase().includes(slash))),
    [slash, recipes],
  );
  useEffect(() => setHighlight(0), [slash]);

  const submit = (q = value) => {
    const t = q.trim();
    if (!t || disabled) return;
    onAsk(t);
    setValue("");
  };

  const pick = (r: Recipe) => {
    setValue(`/${r.command} `);
    setTimeout(() => ref.current?.focus(), 0);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (suggestions.length) {
      if (e.key === "ArrowDown") { e.preventDefault(); setHighlight((h) => (h + 1) % suggestions.length); return; }
      if (e.key === "ArrowUp") { e.preventDefault(); setHighlight((h) => (h - 1 + suggestions.length) % suggestions.length); return; }
      if (e.key === "Tab") { e.preventDefault(); pick(suggestions[highlight]); return; }
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(`/${suggestions[highlight].command}`); return; }
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submit();
    }
  };

  return (
    <div className="flex flex-col gap-2 flex-shrink-0">
      <div className="relative flex gap-2">
        {suggestions.length > 0 && (
          <div className="absolute bottom-full left-0 mb-1 w-72 max-h-64 overflow-y-auto z-20 rounded-xl border border-surface-200 dark:border-surface-700 bg-white dark:bg-surface-850 shadow-lg py-1">
            {suggestions.map((r, i) => (
              <button
                key={r.id}
                onMouseDown={(e) => { e.preventDefault(); submit(`/${r.command}`); }}
                onMouseEnter={() => setHighlight(i)}
                className={clsx("w-full text-left px-3 py-1.5 text-xs", i === highlight && "bg-primary-500/10")}
              >
                <span className="font-mono text-primary-600 dark:text-primary-400">/{r.command}</span>
                <span className="text-surface-500 ml-2">{r.name}</span>
              </button>
            ))}
          </div>
        )}
        <textarea
          ref={ref}
          autoFocus={autoFocus}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={placeholder ?? "Pergunte ou use / para receitas (Enter envia)"}
          disabled={disabled}
          rows={compact ? 1 : 2}
          className={clsx(
            "flex-1 px-3 py-2 text-sm rounded-xl border resize-none",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-400 dark:placeholder:text-surface-600 disabled:opacity-60",
          )}
        />
        <button
          onClick={() => submit()}
          disabled={!value.trim() || disabled}
          className="flex items-center justify-center w-9 h-9 mt-0.5 rounded-xl bg-primary-500 text-white hover:bg-primary-600 disabled:opacity-50 disabled:cursor-not-allowed flex-shrink-0"
        >
          <Send className="w-4 h-4" />
        </button>
      </div>
      {showChips && recipes.length > 0 && (
        <div className="flex flex-wrap gap-1">
          <Wand2 className="w-3.5 h-3.5 text-surface-400 mt-1" />
          {recipes.map((r) => (
            <button key={r.id} className="chip !text-[11px]" disabled={disabled} onClick={() => submit(`/${r.command}`)} title={r.prompt}>
              {r.name}
            </button>
          ))}
        </div>
      )}
    </div>
  );
};

/** Pergunta exibida: "/objecoes" vira o nome da receita. */
export function displayQuestion(q: string, recipes: Recipe[]): string {
  if (!q.startsWith("/")) return q;
  const [cmd, ...rest] = q.slice(1).split(/\s+/);
  const r = recipes.find((x) => x.command === cmd.toLowerCase());
  return r ? `${r.name}${rest.length ? ` — ${rest.join(" ")}` : ""}` : q;
}
