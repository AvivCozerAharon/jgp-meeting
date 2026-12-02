// components/PhotoStrip.tsx
// Fotos da reunião (slide, quadro, documento): miniaturas + anexar por arquivo ou Ctrl+V.
// Durante a gravação `meetingId = null` (vão para a gravação em andamento).
// As fotos entram no resumo (o modelo lê o conteúdo delas).

import React, { useEffect, useRef, useState } from "react";
import clsx from "clsx";
import { ImagePlus, Trash2, X } from "lucide-react";
import type { Attachment } from "@/types";
import { addAttachment, deleteAttachment, fmtOffset, getAttachment } from "@/services/meetingExtrasService";

interface Props {
  /** null = gravação em andamento */
  meetingId: string | null;
  /** Reunião salva (para carregar as miniaturas) — na gravação, as fotos vêm do próprio estado */
  attachments: Attachment[];
  onChange: (attachments: Attachment[]) => void;
  /** Aceita Ctrl+V com imagem na janela */
  pasteEnabled?: boolean;
  compact?: boolean;
}

export const PhotoStrip: React.FC<Props> = ({ meetingId, attachments, onChange, pasteEnabled, compact }) => {
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  // Na gravação as miniaturas vêm do arquivo local (ainda não há reunião salva para ler)
  const localThumbs = useRef<Record<string, string>>({});

  useEffect(() => {
    if (!meetingId) return;
    attachments.forEach((a) => {
      if (thumbs[a.id]) return;
      getAttachment(meetingId, a.id)
        .then((url) => setThumbs((t) => ({ ...t, [a.id]: url })))
        .catch(console.error);
    });
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [meetingId, attachments]);

  const add = async (files: Blob[], names: string[]) => {
    setBusy(true);
    setError(null);
    try {
      const added: Attachment[] = [];
      for (let i = 0; i < files.length; i++) {
        const att = await addAttachment(meetingId, files[i], names[i]);
        localThumbs.current[att.id] = URL.createObjectURL(files[i]);
        added.push(att);
      }
      onChange([...attachments, ...added]);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  // Ctrl+V com imagem (print de slide, foto copiada do celular)
  useEffect(() => {
    if (!pasteEnabled) return;
    const onPaste = (e: ClipboardEvent) => {
      const items = Array.from(e.clipboardData?.items ?? []).filter((it) => it.type.startsWith("image/"));
      if (items.length === 0) return;
      e.preventDefault();
      const files = items.map((it) => it.getAsFile()).filter((f): f is File => !!f);
      add(files, files.map((_, i) => `colada-${Date.now()}-${i}.jpg`));
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pasteEnabled, attachments, meetingId]);

  const remove = async (id: string) => {
    if (!meetingId) return;
    try {
      const m = await deleteAttachment(meetingId, id);
      onChange(m.attachments ?? []);
    } catch (e) {
      setError(String(e));
    }
  };

  const src = (a: Attachment) => thumbs[a.id] ?? localThumbs.current[a.id];

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap gap-2">
        {attachments.map((a) => (
          <div key={a.id} className={clsx("relative group rounded-lg overflow-hidden border border-surface-200 dark:border-surface-700 bg-surface-100 dark:bg-surface-850",
                                          compact ? "w-14 h-14" : "w-[72px] h-[72px]")}>
            {src(a) ? (
              <img src={src(a)} alt={a.file_name} className="w-full h-full object-cover cursor-zoom-in" onClick={() => setPreview(src(a)!)} />
            ) : <div className="w-full h-full animate-pulse" />}
            {a.offset_ms != null && (
              <span className="absolute bottom-0 left-0 right-0 text-[9px] font-mono text-white bg-black/50 text-center">{fmtOffset(a.offset_ms)}</span>
            )}
            {meetingId && (
              <button onClick={() => remove(a.id)} title="Remover"
                      className="absolute top-0.5 right-0.5 p-0.5 rounded bg-black/60 text-white opacity-0 group-hover:opacity-100">
                <Trash2 className="w-3 h-3" />
              </button>
            )}
          </div>
        ))}
        <button onClick={() => inputRef.current?.click()} disabled={busy} title="Anexar foto (ou Ctrl+V)"
                className={clsx("rounded-lg border border-dashed border-surface-300 dark:border-surface-600 flex flex-col items-center justify-center gap-0.5 text-surface-500 hover:text-primary-500 hover:border-primary-500 transition-colors",
                                compact ? "w-14 h-14" : "w-[72px] h-[72px]")}>
          <ImagePlus className="w-4 h-4" />
          <span className="text-[10px]">{busy ? "Salvando…" : "Foto"}</span>
        </button>
        <input ref={inputRef} type="file" accept="image/*" multiple className="hidden"
               onChange={(e) => {
                 const files = Array.from(e.target.files ?? []);
                 if (files.length) add(files, files.map((f) => f.name));
                 e.target.value = "";
               }} />
      </div>
      {error && <span className="text-xs text-red-500">{error}</span>}

      {preview && (
        <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-8" onClick={() => setPreview(null)}>
          <img src={preview} className="max-w-full max-h-full rounded-lg shadow-2xl" />
          <button className="absolute top-4 right-4 text-white/80 hover:text-white"><X className="w-6 h-6" /></button>
        </div>
      )}
    </div>
  );
};
