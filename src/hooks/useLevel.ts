// hooks/useLevel.ts
// Nível de áudio ao vivo ("audio-level" ou "mic-level") para os medidores.
//
// Fica isolado em componentes pequenos de propósito: o backend emite ~10x/s e,
// se o nível morasse no estado da página, toda a MainPage (inclusive a lista da
// transcrição) re-renderizaria a cada atualização.

import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";

export function useLevel(event: "audio-level" | "mic-level", enabled: boolean): number {
  const [level, setLevel] = useState(0);

  useEffect(() => {
    if (!enabled) {
      setLevel(0);
      return;
    }
    // `listen` resolve de forma assíncrona: se o efeito for desmontado antes,
    // desregistra assim que a promessa resolver (evita listener vazado/duplicado).
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    listen<number>(event, (e) => setLevel(e.payload))
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(console.error);
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [event, enabled]);

  return level;
}
