// components/ExternalSourcesSettings.tsx
// Configurações › Gravações de fora do app: pasta vigiada (celular via OneDrive) e Plaud.

import React, { useCallback, useEffect, useState } from "react";
import clsx from "clsx";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { FolderOpen, Smartphone, RefreshCw, Link2, Unlink, Check, AlertCircle, Mic } from "lucide-react";
import type { AppSettings } from "@/types";

interface PlaudStatus {
  connected: boolean;
  account: string | null;
  last_sync: string | null;
  last_error: string | null;
  imported: number;
}

interface Props {
  settings: Partial<AppSettings>;
  updateSetting: <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => void;
}

function when(iso: string | null): string {
  if (!iso) return "nunca";
  return new Date(iso).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
}

export const ExternalSourcesSettings: React.FC<Props> = ({ settings, updateSetting }) => {
  // ── Pasta vigiada ──
  const [folderMsg, setFolderMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const folder = settings.inbox_folder ?? "";
  const enabled = settings.inbox_enabled ?? false;

  const useOneDrive = async () => {
    try {
      const path = await invoke<string>("inbox_default_folder");
      updateSetting("inbox_folder", path);
      updateSetting("inbox_enabled", true);
      setFolderMsg({ ok: true, text: "Pasta criada no OneDrive e vigiada. No celular, compartilhe os áudios para ela." });
    } catch (e) {
      setFolderMsg({ ok: false, text: String(e) });
    }
  };
  const pickFolder = async () => {
    const path = await invoke<string | null>("pick_folder").catch(() => null);
    if (path) updateSetting("inbox_folder", path);
  };
  const scanNow = async () => {
    try {
      const n = await invoke<number>("inbox_scan_now");
      setFolderMsg({ ok: true, text: n > 0 ? `${n} áudio(s) importado(s) — veja no Histórico.` : "Nenhum áudio novo na pasta." });
    } catch (e) {
      setFolderMsg({ ok: false, text: String(e) });
    }
  };

  // ── Plaud ──
  const [plaud, setPlaud] = useState<PlaudStatus | null>(null);
  const [plaudBusy, setPlaudBusy] = useState<"connect" | "sync" | null>(null);
  const [plaudMsg, setPlaudMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const loadPlaud = useCallback(() => {
    invoke<PlaudStatus>("plaud_status").then(setPlaud).catch(() => setPlaud(null));
  }, []);
  useEffect(() => {
    loadPlaud();
    const subs = [listen("plaud-sync-done", loadPlaud), listen("plaud-synced", loadPlaud)];
    return () => { subs.forEach((p) => p.then((fn) => fn()).catch(() => {})); };
  }, [loadPlaud]);

  const connect = async () => {
    setPlaudBusy("connect");
    setPlaudMsg({ ok: true, text: "Autorize o “JGP Meeting” na janela do navegador que abriu…" });
    try {
      const account = await invoke<string>("plaud_connect");
      setPlaudMsg({ ok: true, text: `Conectado (${account}). Buscando as gravações dos últimos 7 dias…` });
    } catch (e) {
      setPlaudMsg({ ok: false, text: String(e) });
    } finally {
      setPlaudBusy(null);
      loadPlaud();
    }
  };
  const syncNow = async () => {
    setPlaudBusy("sync");
    setPlaudMsg(null);
    try {
      const n = await invoke<number>("plaud_sync_now");
      setPlaudMsg({ ok: true, text: n > 0 ? `${n} gravação(ões) nova(s) — veja no Histórico.` : "Nada novo no Plaud." });
    } catch (e) {
      setPlaudMsg({ ok: false, text: String(e) });
    } finally {
      setPlaudBusy(null);
      loadPlaud();
    }
  };
  const disconnect = async () => {
    await invoke("plaud_disconnect").catch(() => {});
    setPlaudMsg(null);
    loadPlaud();
  };

  const Msg = ({ m }: { m: { ok: boolean; text: string } | null }) =>
    m ? (
      <p className={clsx("flex items-start gap-1.5 text-xs", m.ok ? "text-surface-500" : "text-red-500")}>
        {m.ok ? <Check className="w-3.5 h-3.5 mt-px flex-shrink-0" /> : <AlertCircle className="w-3.5 h-3.5 mt-px flex-shrink-0" />}
        {m.text}
      </p>
    ) : null;

  return (
    <div className="flex flex-col gap-5">
      {/* Pasta vigiada */}
      <div className="flex flex-col gap-2.5">
        <div className="flex items-center gap-2 text-sm font-semibold text-surface-800 dark:text-surface-200">
          <Smartphone className="w-4 h-4" /> Gravar pelo celular (pasta vigiada)
        </div>
        <p className="text-xs text-surface-500 leading-relaxed">
          Grave no celular (gravador do iPhone/Android, áudio do WhatsApp) e use <b>Compartilhar → OneDrive → esta pasta</b>.
          O app importa sozinho a cada minuto: transcreve separando quem falou, vincula à reunião da agenda do mesmo horário,
          resume e manda o rascunho ao JGRC. Depois move o arquivo para a subpasta “Importados”. Precisa do app aberto (pode estar na bandeja)
          e da chave do ElevenLabs.
        </p>
        <label className="flex items-center gap-2 text-sm text-surface-700 dark:text-surface-300 cursor-pointer select-none">
          <input type="checkbox" className="accent-primary-500" checked={enabled}
                 onChange={(e) => updateSetting("inbox_enabled", e.target.checked)} />
          Vigiar a pasta
        </label>
        <div className="flex gap-2">
          <input className="input-base flex-1 !text-xs font-mono" value={folder} placeholder="Nenhuma pasta escolhida"
                 onChange={(e) => updateSetting("inbox_folder", e.target.value)} />
          <button className="btn btn-sm" onClick={pickFolder}><FolderOpen className="w-3.5 h-3.5" />Escolher</button>
        </div>
        <div className="flex flex-wrap gap-2">
          <button className="btn btn-sm btn-accent" onClick={useOneDrive}>Usar pasta no OneDrive</button>
          {folder && (
            <button className="btn btn-sm" onClick={() => invoke("inbox_open_folder", { path: folder }).catch((e) => setFolderMsg({ ok: false, text: String(e) }))}>
              Abrir pasta
            </button>
          )}
          {enabled && folder && <button className="btn btn-sm btn-ghost" onClick={scanNow}><RefreshCw className="w-3.5 h-3.5" />Verificar agora</button>}
        </div>
        <Msg m={folderMsg} />
      </div>

      {/* Plaud */}
      <div className="flex flex-col gap-2.5 pt-4 border-t border-surface-200 dark:border-surface-800">
        <div className="flex items-center gap-2 text-sm font-semibold text-surface-800 dark:text-surface-200">
          <Mic className="w-4 h-4" /> Plaud
          {plaud?.connected && <span className="tag tag-green !py-0">conectado{plaud.account ? ` · ${plaud.account}` : ""}</span>}
        </div>
        <p className="text-xs text-surface-500 leading-relaxed">
          Gravações do Plaud entram sozinhas no Histórico (a cada 10 min, com o app aberto), com a transcrição e os falantes do Plaud,
          vinculadas à reunião da agenda do mesmo horário, resumidas e com rascunho no JGRC. Conexão oficial do Plaud (a mesma do Claude/ChatGPT);
          exige conta com aparelho Plaud vinculado.
        </p>
        {plaud?.connected ? (
          <>
            <p className="text-xs text-surface-500">
              Última sincronização: {when(plaud.last_sync)} · {plaud.imported} gravação(ões) trazida(s)
            </p>
            <div className="flex gap-2">
              <button className="btn btn-sm" onClick={syncNow} disabled={!!plaudBusy}>
                <RefreshCw className={clsx("w-3.5 h-3.5", plaudBusy === "sync" && "animate-spin")} />
                {plaudBusy === "sync" ? "Sincronizando…" : "Sincronizar agora"}
              </button>
              <button className="btn btn-sm btn-ghost" onClick={disconnect} disabled={!!plaudBusy}>
                <Unlink className="w-3.5 h-3.5" />Desconectar
              </button>
            </div>
          </>
        ) : (
          <div>
            <button className="btn btn-sm btn-accent" onClick={connect} disabled={!!plaudBusy}>
              <Link2 className="w-3.5 h-3.5" />{plaudBusy === "connect" ? "Aguardando o navegador…" : "Conectar Plaud"}
            </button>
          </div>
        )}
        {plaud?.last_error && !plaudMsg && <Msg m={{ ok: false, text: plaud.last_error }} />}
        <Msg m={plaudMsg} />
      </div>
    </div>
  );
};
