// components/SummaryTemplatesEditor.tsx
// Configurações → Modelos de resumo: modelos próprios (nome + instruções) que aparecem
// como chips na tela Gravar e no Histórico, e a identificação de quem falou.

import React, { useState } from "react";
import clsx from "clsx";
import { Plus, Sparkles, Trash2, Users } from "lucide-react";
import type { SummaryTemplate } from "@/types";

interface Props {
  templates: SummaryTemplate[];
  onChange: (templates: SummaryTemplate[]) => void;
  identifySpeakers: boolean;
  onIdentifySpeakers: (value: boolean) => void;
}

const EXAMPLE = "Ex.: Organize em seções: Perfil do investidor; Fundos discutidos; Interesse (valores e prazos); Objeções; Próximos passos com responsáveis.";

export const SummaryTemplatesEditor: React.FC<Props> = ({ templates, onChange, identifySpeakers, onIdentifySpeakers }) => {
  const [openId, setOpenId] = useState<string | null>(null);

  const update = (id: string, patch: Partial<SummaryTemplate>) =>
    onChange(templates.map((t) => (t.id === id ? { ...t, ...patch } : t)));

  const add = () => {
    const t: SummaryTemplate = { id: `tpl_${Date.now().toString(36)}`, name: "Novo modelo", instructions: "" };
    onChange([...templates, t]);
    setOpenId(t.id);
  };

  return (
    <div className="flex flex-col gap-4">
      <div className="card p-5 flex flex-col gap-3">
        <div className="flex items-center gap-2">
          <Sparkles className="w-4 h-4 text-primary-500" />
          <span className="text-sm font-semibold text-surface-900 dark:text-surface-100">Modelos de resumo</span>
          <span className="flex-1" />
          <button className="btn btn-sm" onClick={add}><Plus className="w-3.5 h-3.5" /> Novo modelo</button>
        </div>
        <p className="text-xs text-surface-500 leading-relaxed">
          Diga o que o resumo deve cobrir e em que formato. O modelo aparece como opção na tela Gravar
          (antes de começar) e no Histórico (para refazer o resumo). Sem modelo, vale o tipo de reunião.
        </p>

        {templates.length === 0 && <p className="text-xs text-surface-400">Nenhum modelo ainda.</p>}

        {templates.map((t) => {
          const open = openId === t.id;
          return (
            <div key={t.id} className={clsx("rounded-xl border transition-colors",
                                            open ? "border-primary-500" : "border-surface-200 dark:border-surface-700")}>
              <button className="w-full flex items-center gap-2 px-3.5 py-2.5 text-left" onClick={() => setOpenId(open ? null : t.id)}>
                <span className="flex-1 min-w-0">
                  <span className="block text-[13.5px] font-medium truncate text-surface-900 dark:text-surface-100">{t.name || "Sem nome"}</span>
                  {!open && <span className="block text-xs text-surface-500 truncate">{t.instructions || "Sem instruções"}</span>}
                </span>
                <span className="text-xs text-surface-400">{open ? "fechar" : "editar"}</span>
              </button>
              {open && (
                <div className="px-3.5 pb-3.5 flex flex-col gap-2.5">
                  <input className="input-base" value={t.name} placeholder="Nome (ex.: Reunião com alocador)"
                         onChange={(e) => update(t.id, { name: e.target.value })} />
                  <textarea className="input-base min-h-[120px] leading-relaxed" value={t.instructions} placeholder={EXAMPLE}
                            onChange={(e) => update(t.id, { instructions: e.target.value })} />
                  <div className="flex">
                    <span className="flex-1 text-[11px] text-surface-400">Salvo automaticamente.</span>
                    <button className="btn btn-sm btn-ghost !text-red-500"
                            onClick={() => { onChange(templates.filter((x) => x.id !== t.id)); setOpenId(null); }}>
                      <Trash2 className="w-3.5 h-3.5" /> Excluir
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })}
      </div>

      <div className="card p-5 flex items-start gap-3">
        <Users className="w-4 h-4 mt-0.5 text-surface-500" />
        <div className="flex-1">
          <div className="text-sm font-semibold text-surface-900 dark:text-surface-100">Identificar quem falou</div>
          <p className="text-xs text-surface-500 leading-relaxed mt-1">
            Ao fim da gravação, a IA separa as falas do áudio da chamada por pessoa, usando os participantes do
            convite do Outlook quando a gravação está vinculada. O resumo e as ações passam a citar quem disse o quê.
            Faz uma chamada extra à IA por gravação.
          </p>
        </div>
        <label className="flex items-center gap-2 cursor-pointer">
          <input type="checkbox" className="w-4 h-4 accent-primary-500" checked={identifySpeakers}
                 onChange={(e) => onIdentifySpeakers(e.target.checked)} />
        </label>
      </div>
    </div>
  );
};
