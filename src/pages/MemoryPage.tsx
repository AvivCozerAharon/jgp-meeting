// pages/MemoryPage.tsx
// Memória (fatos duradouros que entram nos resumos, e-mails e perguntas) e Receitas
// (perguntas salvas, usadas como /comando nos chats).

import React, { useCallback, useEffect, useMemo, useState } from "react";
import clsx from "clsx";
import { Brain, Wand2, Check, X, Plus, Trash2, Pencil, Save, Sparkles, RotateCcw } from "lucide-react";
import {
  getMemory, saveMemoryFact, deleteMemoryFact, getRecipes, saveRecipes,
  type MemoryFact, type Recipe,
} from "@/services/knowledgeService";
import { getSettings, saveSettings } from "@/services/storageService";

type Tab = "memory" | "recipes";

interface MemoryPageProps {
  onOpenMeeting: (meetingId: string) => void;
}

// ─── Memória ──────────────────────────────────────────────────────────────────

const FactRow: React.FC<{
  fact: MemoryFact;
  onChanged: () => void;
  onOpenMeeting: (id: string) => void;
}> = ({ fact, onChanged, onOpenMeeting }) => {
  const [editing, setEditing] = useState(false);
  const [subject, setSubject] = useState(fact.subject);
  const [text, setText] = useState(fact.text);
  const suggested = fact.status === "suggested";

  const save = async (status?: string) => {
    await saveMemoryFact({ id: fact.id, subject, text, status });
    setEditing(false);
    onChanged();
  };
  const remove = async () => {
    await deleteMemoryFact(fact.id);
    onChanged();
  };

  if (editing) {
    return (
      <div className="flex flex-col gap-2 p-3 rounded-xl border border-primary-500/50 bg-white dark:bg-surface-900">
        <input className="input-base !text-xs" value={subject} onChange={(e) => setSubject(e.target.value)} placeholder="Assunto (cliente, pessoa, fundo) — vazio = geral" />
        <textarea className="input-base !text-sm resize-y" rows={2} value={text} onChange={(e) => setText(e.target.value)} />
        <div className="flex gap-2">
          <button className="btn btn-sm btn-accent" onClick={() => save(suggested ? "active" : undefined)}><Save className="w-3.5 h-3.5" />{suggested ? "Salvar e aprovar" : "Salvar"}</button>
          <button className="btn btn-sm btn-ghost" onClick={() => { setEditing(false); setSubject(fact.subject); setText(fact.text); }}>Cancelar</button>
        </div>
      </div>
    );
  }

  return (
    <div className={clsx(
      "group flex items-start gap-3 px-3 py-2.5 rounded-xl border",
      suggested ? "border-amber-400/50 bg-amber-500/5" : "border-surface-200 dark:border-surface-800 bg-white dark:bg-surface-900",
    )}>
      <div className="flex-1 min-w-0">
        <div className="text-sm text-surface-800 dark:text-surface-200 select-text">{fact.text}</div>
        <div className="flex items-center gap-2 mt-0.5 text-[11px] text-surface-400">
          {fact.subject ? <span className="tag !py-0">{fact.subject}</span> : <span>geral</span>}
          <span>{new Date(fact.created_at).toLocaleDateString("pt-BR")}</span>
          {fact.source_meeting_id && (
            <button className="hover:underline text-primary-600" onClick={() => onOpenMeeting(fact.source_meeting_id!)}>da reunião</button>
          )}
        </div>
      </div>
      {suggested ? (
        <div className="flex gap-1 flex-shrink-0">
          <button className="btn btn-sm btn-accent" onClick={() => save("active")} title="Aprovar"><Check className="w-3.5 h-3.5" /></button>
          <button className="btn btn-sm" onClick={() => setEditing(true)} title="Editar antes de aprovar"><Pencil className="w-3.5 h-3.5" /></button>
          <button className="btn btn-sm btn-ghost" onClick={remove} title="Descartar"><X className="w-3.5 h-3.5" /></button>
        </div>
      ) : (
        <div className="flex gap-1 flex-shrink-0 opacity-0 group-hover:opacity-100 transition-opacity">
          <button className="p-1.5 rounded-lg text-surface-400 hover:text-surface-700 hover:bg-surface-100 dark:hover:bg-surface-800" onClick={() => setEditing(true)} title="Editar"><Pencil className="w-3.5 h-3.5" /></button>
          <button className="p-1.5 rounded-lg text-surface-400 hover:text-red-500 hover:bg-surface-100 dark:hover:bg-surface-800" onClick={remove} title="Apagar"><Trash2 className="w-3.5 h-3.5" /></button>
        </div>
      )}
    </div>
  );
};

const MemoryTab: React.FC<{ onOpenMeeting: (id: string) => void }> = ({ onOpenMeeting }) => {
  const [facts, setFacts] = useState<MemoryFact[]>([]);
  const [subject, setSubject] = useState("");
  const [text, setText] = useState("");
  const [filter, setFilter] = useState("");
  const [autoSuggest, setAutoSuggest] = useState<boolean | null>(null);

  const load = useCallback(() => {
    getMemory().then(setFacts).catch(console.error);
  }, []);
  useEffect(() => {
    load();
    getSettings().then((s) => setAutoSuggest(s.memory_suggestions ?? true)).catch(() => {});
  }, [load]);

  const toggleAuto = async () => {
    const s = await getSettings();
    const next = !(s.memory_suggestions ?? true);
    await saveSettings({ ...s, memory_suggestions: next });
    setAutoSuggest(next);
  };

  const add = async () => {
    if (!text.trim()) return;
    await saveMemoryFact({ subject, text });
    setText("");
    load();
  };

  const suggested = facts.filter((f) => f.status === "suggested");
  const active = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = facts.filter((f) => f.status === "active" && (!q || `${f.subject} ${f.text}`.toLowerCase().includes(q)));
    const groups = new Map<string, MemoryFact[]>();
    for (const f of list) {
      const k = f.subject.trim() || "Geral";
      groups.set(k, [...(groups.get(k) ?? []), f]);
    }
    return [...groups.entries()].sort(([a], [b]) => (a === "Geral" ? -1 : b === "Geral" ? 1 : a.localeCompare(b, "pt-BR")));
  }, [facts, filter]);

  return (
    <div className="flex flex-col gap-5">
      <p className="text-[13px] text-surface-500 leading-relaxed">
        Fatos que continuam valendo de uma reunião para outra: quem decide, restrições, preferências, histórico.
        Entram no resumo, no e-mail de follow-up e nas perguntas — os <b>gerais</b> sempre, os de um <b>assunto</b> só
        quando a reunião fala dele.
      </p>

      <div className="card p-4 flex flex-col gap-2">
        <div className="text-[13px] font-semibold text-surface-800 dark:text-surface-200">Adicionar fato</div>
        <div className="flex gap-2">
          <input className="input-base !w-56 !text-sm" value={subject} onChange={(e) => setSubject(e.target.value)} placeholder="Assunto (opcional)" />
          <input className="input-base flex-1 !text-sm" value={text} onChange={(e) => setText(e.target.value)}
                 onKeyDown={(e) => e.key === "Enter" && add()}
                 placeholder="Ex.: Na Fundação X quem decide é o CIO, com aprovação do conselho trimestral" />
          <button className="btn btn-accent" onClick={add} disabled={!text.trim()}><Plus className="w-4 h-4" />Adicionar</button>
        </div>
      </div>

      {suggested.length > 0 && (
        <div className="flex flex-col gap-2">
          <div className="flex items-center gap-2 text-[13px] font-semibold text-amber-600 dark:text-amber-400">
            <Sparkles className="w-4 h-4" /> Sugestões da IA ({suggested.length}) — aprove o que vale guardar
          </div>
          {suggested.map((f) => <FactRow key={f.id} fact={f} onChanged={load} onOpenMeeting={onOpenMeeting} />)}
        </div>
      )}

      <div className="flex flex-col gap-2">
        <div className="flex items-center gap-3">
          <div className="text-[13px] font-semibold text-surface-800 dark:text-surface-200">Memória ({facts.length - suggested.length})</div>
          <input className="input-base !w-60 !py-1 !text-xs" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filtrar…" />
          <div className="flex-1" />
          {autoSuggest !== null && (
            <label className="flex items-center gap-1.5 text-xs text-surface-500 cursor-pointer select-none">
              <input type="checkbox" checked={autoSuggest} onChange={toggleAuto} className="accent-primary-500" />
              Sugerir fatos depois de cada resumo
            </label>
          )}
        </div>
        {active.length === 0 ? (
          <p className="text-[13px] text-surface-400 py-4">Nada guardado ainda.</p>
        ) : active.map(([group, list]) => (
          <div key={group} className="flex flex-col gap-1.5">
            <div className="text-[11px] font-semibold uppercase tracking-wider text-surface-400 mt-2">{group}</div>
            {list.map((f) => <FactRow key={f.id} fact={f} onChanged={load} onOpenMeeting={onOpenMeeting} />)}
          </div>
        ))}
      </div>
    </div>
  );
};

// ─── Receitas ────────────────────────────────────────────────────────────────

const RecipesTab: React.FC = () => {
  const [recipes, setRecipes] = useState<Recipe[]>([]);
  const [dirty, setDirty] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  useEffect(() => {
    getRecipes().then(setRecipes).catch(console.error);
  }, []);

  const update = (i: number, patch: Partial<Recipe>) => {
    setRecipes((rs) => rs.map((r, k) => (k === i ? { ...r, ...patch } : r)));
    setDirty(true);
    setMsg(null);
  };
  const add = () => {
    setRecipes((rs) => [...rs, { id: crypto.randomUUID(), command: "", name: "", prompt: "" }]);
    setDirty(true);
  };
  const save = async () => {
    try {
      await saveRecipes(recipes);
      setRecipes(await getRecipes());
      setDirty(false);
      setMsg("Receitas salvas.");
    } catch (e) {
      setMsg(String(e));
    }
  };

  return (
    <div className="flex flex-col gap-4">
      <p className="text-[13px] text-surface-500 leading-relaxed">
        Perguntas prontas. Digite <span className="font-mono text-primary-600">/comando</span> em qualquer chat (Perguntar,
        aba Perguntas da reunião, pergunta ao vivo) ou clique no chip. Dá para completar: <span className="font-mono">/objecoes só do Equinox</span>.
      </p>
      {recipes.map((r, i) => (
        <div key={r.id} className="card p-3 flex flex-col gap-2">
          <div className="flex gap-2 items-center">
            <span className="text-primary-600 font-mono">/</span>
            <input className="input-base !w-40 !text-sm font-mono" value={r.command} onChange={(e) => update(i, { command: e.target.value })} placeholder="comando" />
            <input className="input-base flex-1 !text-sm" value={r.name} onChange={(e) => update(i, { name: e.target.value })} placeholder="Nome" />
            <button className="p-1.5 rounded-lg text-surface-400 hover:text-red-500" title="Remover"
                    onClick={() => { setRecipes((rs) => rs.filter((_, k) => k !== i)); setDirty(true); }}>
              <Trash2 className="w-4 h-4" />
            </button>
          </div>
          <textarea className="input-base !text-sm resize-y" rows={2} value={r.prompt} onChange={(e) => update(i, { prompt: e.target.value })}
                    placeholder="O que a IA deve fazer/responder" />
        </div>
      ))}
      <div className="flex items-center gap-2">
        <button className="btn" onClick={add}><Plus className="w-4 h-4" />Nova receita</button>
        <button className="btn btn-accent" onClick={save} disabled={!dirty}><Save className="w-4 h-4" />Salvar</button>
        {dirty && (
          <button className="btn btn-ghost" onClick={() => getRecipes().then((r) => { setRecipes(r); setDirty(false); })}>
            <RotateCcw className="w-4 h-4" />Descartar
          </button>
        )}
        {msg && <span className="text-xs text-surface-500">{msg}</span>}
      </div>
    </div>
  );
};

export const MemoryPage: React.FC<MemoryPageProps> = ({ onOpenMeeting }) => {
  const [tab, setTab] = useState<Tab>("memory");
  return (
    <div className="flex flex-col h-full bg-surface-100 dark:bg-surface-950">
      <div className="page-header">
        <div>
          <div className="page-title">Memória</div>
          <div className="page-sub">O que o app lembra entre reuniões e as suas perguntas prontas</div>
        </div>
      </div>
      <div className="flex gap-1 px-6 border-b border-surface-200 dark:border-surface-800">
        {([["memory", "Memória", Brain], ["recipes", "Receitas", Wand2]] as const).map(([id, label, Icon]) => (
          <button key={id} onClick={() => setTab(id)}
                  className={clsx(
                    "flex items-center gap-1.5 px-3 py-2 -mb-px text-[13px] font-medium border-b-2 transition-colors",
                    tab === id ? "border-primary-500 text-surface-950 dark:text-surface-100" : "border-transparent text-surface-500 hover:text-surface-800 dark:hover:text-surface-200",
                  )}>
            <Icon className="w-4 h-4" />{label}
          </button>
        ))}
      </div>
      <div className="flex-1 overflow-y-auto">
        <div className="max-w-4xl mx-auto px-6 py-5">
          {tab === "memory" ? <MemoryTab onOpenMeeting={onOpenMeeting} /> : <RecipesTab />}
        </div>
      </div>
    </div>
  );
};
