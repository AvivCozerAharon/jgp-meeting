// pages/SettingsPage.tsx
// Configurações (redesign): seções na coluna da esquerda, conteúdo à direita.

import React, { useState } from "react";
import { Settings, Keyboard, Link, Cpu, Sparkles } from "lucide-react";
import clsx from "clsx";
import { SettingsPanel } from "@/components/SettingsModal";

export type SettingsTab = "config" | "modelos" | "templates" | "shortcuts" | "jgrc";

const TABS: { id: SettingsTab; label: string; hint: string; icon: React.ElementType }[] = [
  { id: "config",    label: "Geral",          hint: "Tema, áudio e microfone",        icon: Settings },
  { id: "modelos",   label: "Modelos & APIs", hint: "Transcrição e resumos",          icon: Cpu },
  { id: "templates", label: "Modelos de resumo", hint: "Seus formatos e quem falou",  icon: Sparkles },
  { id: "shortcuts", label: "Atalhos",        hint: "Gravar, mutar e pausar",         icon: Keyboard },
  { id: "jgrc",      label: "JGRC",           hint: "Login, agenda e exportação",     icon: Link },
];

export const SettingsPage: React.FC = () => {
  const [activeTab, setActiveTab] = useState<SettingsTab>("config");
  const current = TABS.find((t) => t.id === activeTab)!;

  return (
    <div className="flex flex-col h-full bg-surface-100 dark:bg-surface-950">
      <div className="page-header">
        <div>
          <div className="page-title">Configurações</div>
          <div className="page-sub">{current.label} · {current.hint}</div>
        </div>
      </div>

      <div className="flex-1 min-h-0 flex">
        <nav className="w-[220px] flex-shrink-0 p-3 flex flex-col gap-0.5 border-r border-surface-200 dark:border-surface-800 bg-white dark:bg-surface-900">
          {TABS.map(({ id, label, hint, icon: Icon }) => (
            <button
              key={id}
              onClick={() => setActiveTab(id)}
              className={clsx(
                "flex items-start gap-2.5 px-3 py-2 rounded-lg text-left transition-colors",
                activeTab === id
                  ? "bg-primary-500/10 text-surface-950 dark:text-surface-100"
                  : "text-surface-600 dark:text-surface-400 hover:bg-surface-100 dark:hover:bg-surface-850"
              )}
            >
              <Icon className={clsx("w-4 h-4 mt-0.5 flex-shrink-0", activeTab === id && "text-primary-500")} />
              <span>
                <span className="block text-[13.5px] font-medium">{label}</span>
                <span className="block text-[11.5px] text-surface-500">{hint}</span>
              </span>
            </button>
          ))}
        </nav>

        <div className="flex-1 overflow-y-auto p-6">
          <SettingsPanel activeTab={activeTab} className="!max-w-2xl" />
        </div>
      </div>
    </div>
  );
};
