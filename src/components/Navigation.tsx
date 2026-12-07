// components/Navigation.tsx
// Sidebar do app (redesign): marca, páginas, gravação/finalização em andamento
// e status da conexão com o JGRC no rodapé.

import React, { useEffect, useState } from "react";
import clsx from "clsx";
import { Mic, History, Settings, Loader2, Check, AlertCircle, CalendarDays, Sparkles, Brain } from "lucide-react";
import type { AppPage } from "@/types";
import { getSettings } from "@/services/storageService";
import jgpLogo from "../assets/marca-jgp-white.png";

interface NavItem {
  id: AppPage;
  label: string;
  icon: React.ElementType;
}

const NAV_ITEMS: NavItem[] = [
  { id: "main", label: "Gravar", icon: Mic },
  { id: "calendar", label: "Agenda", icon: CalendarDays },
  { id: "history", label: "Histórico", icon: History },
  { id: "ask", label: "Perguntar", icon: Sparkles },
  { id: "memory", label: "Memória", icon: Brain },
  { id: "settings", label: "Configurações", icon: Settings },
];

interface NavigationProps {
  currentPage: AppPage;
  onNavigate: (page: AppPage) => void;
  isRecording?: boolean;
  /** Draining: transcrição pós-stop em andamento */
  isDraining?: boolean;
  /** Progresso do draining (0 a 1) */
  drainingProgress?: number;
  /** Chunks pendentes */
  drainingPending?: number;
  /** Total de chunks */
  drainingTotal?: number;
  /** Sugestões novas de memória aguardando aprovação */
  memoryBadge?: number;
}

export const Navigation: React.FC<NavigationProps> = ({
  currentPage,
  onNavigate,
  isRecording = false,
  isDraining = false,
  drainingProgress = 0,
  drainingPending = 0,
  drainingTotal = 0,
  memoryBadge = 0,
}) => {
  const [jgrcConnected, setJgrcConnected] = useState<boolean | null>(null);

  // Status do JGRC no rodapé (relê ao trocar de página: o login acontece nas Configurações)
  useEffect(() => {
    getSettings()
      .then((s) => setJgrcConnected(!!s.jgrc_session_cookie && s.jgrc_session_cookie !== "authenticated"))
      .catch(() => setJgrcConnected(false));
  }, [currentPage]);

  return (
    <aside className="w-[220px] flex-shrink-0 flex flex-col gap-0.5 px-2.5 py-3.5 bg-white dark:bg-surface-900 border-r border-surface-200 dark:border-surface-800">
      {/* Marca */}
      <div className="flex items-center gap-2.5 px-2 pb-4 pt-1">
        <div className="w-[30px] h-[30px] rounded-lg bg-black border border-surface-700 flex items-center justify-center">
          <img src={jgpLogo} alt="JGP" className="h-3 pointer-events-none" />
        </div>
        <div className="leading-tight">
          <div className="text-sm font-bold tracking-tight text-surface-950 dark:text-surface-100">JGP Meeting</div>
          <div className="text-[11px] text-surface-500">Reuniões transcritas</div>
        </div>
      </div>

      {NAV_ITEMS.map(({ id, label, icon: Icon }) => {
        const active = currentPage === id;
        return (
          <button
            key={id}
            onClick={() => onNavigate(id)}
            className={clsx(
              "flex items-center gap-2.5 h-9 px-2.5 rounded-lg text-[13.5px] font-medium transition-colors focus:outline-none",
              active
                ? "bg-primary-500/10 text-primary-600 dark:text-primary-400"
                : "text-surface-600 dark:text-surface-400 hover:bg-surface-100 dark:hover:bg-surface-800 hover:text-surface-950 dark:hover:text-surface-100"
            )}
          >
            <Icon className="w-4 h-4" />
            {label}
            {id === "main" && isRecording && <span className="ml-auto w-2 h-2 rounded-full bg-red-500 animate-pulse" />}
            {id === "memory" && memoryBadge > 0 && (
              <span className="ml-auto text-[10px] font-semibold px-1.5 rounded-full bg-amber-500 text-white" title="Sugestões de memória para aprovar">
                {memoryBadge}
              </span>
            )}
          </button>
        );
      })}

      <div className="flex-1" />

      {/* Gravação em andamento (visível de qualquer página) */}
      {isRecording && currentPage !== "main" && (
        <button
          onClick={() => onNavigate("main")}
          className="flex items-center gap-2 mb-2 p-2.5 rounded-xl bg-red-500/10 text-red-600 dark:text-red-400 text-xs font-semibold text-left"
        >
          <span className="w-2 h-2 rounded-full bg-red-500 animate-pulse" />
          Gravando — voltar
        </button>
      )}

      {/* Finalizando a transcrição depois do stop */}
      {isDraining && (
        <div className="mb-2 p-2.5 rounded-xl bg-surface-100 dark:bg-surface-800 text-xs text-surface-600 dark:text-surface-400"
             title={`${drainingTotal - drainingPending}/${drainingTotal} trechos`}>
          <div className="flex items-center gap-1.5">
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
            Finalizando transcrição… {drainingTotal - drainingPending}/{drainingTotal}
          </div>
          <div className="h-1 mt-2 rounded-full bg-surface-200 dark:bg-surface-700 overflow-hidden">
            <div className="h-full bg-primary-500 transition-all duration-500" style={{ width: `${Math.round(drainingProgress * 100)}%` }} />
          </div>
        </div>
      )}

      {/* Rodapé: conexão com o JGRC */}
      <button
        onClick={() => onNavigate("settings")}
        className="flex items-center gap-2.5 px-2 pt-3 mt-1 border-t border-surface-200 dark:border-surface-800 text-left"
      >
        <div className="w-[30px] h-[30px] rounded-full flex items-center justify-center bg-surface-100 dark:bg-surface-800">
          {jgrcConnected ? <Check className="w-4 h-4 text-primary-500" /> : <AlertCircle className="w-4 h-4 text-amber-500" />}
        </div>
        <div className="leading-tight text-xs">
          <div className="font-semibold text-surface-800 dark:text-surface-200">JGRC</div>
          <div className={jgrcConnected ? "text-primary-600 dark:text-primary-400" : "text-amber-600 dark:text-amber-400"}>
            {jgrcConnected === null ? "…" : jgrcConnected ? "Conectado" : "Desconectado"}
          </div>
        </div>
      </button>
    </aside>
  );
};
