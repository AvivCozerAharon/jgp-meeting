import { useState, useCallback, useEffect } from "react";
import { Navigation } from "@/components/Navigation";
import { MainPage } from "@/pages/MainPage";
import { HistoryPage } from "@/pages/HistoryPage";
import { CalendarPage } from "@/pages/CalendarPage";
import { SettingsPage } from "@/pages/SettingsPage";
import { AskPage } from "@/pages/AskPage";
import { MemoryPage } from "@/pages/MemoryPage";
import { SetupWizard } from "@/components/SetupWizard";
import { UpdateBanner } from "@/components/UpdateBanner";
import { RecoveryBanner } from "@/components/RecoveryBanner";
import type { AppPage, CalendarLink } from "@/types";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { useDraining } from "@/hooks/useDraining";
import { ThemeContext, useThemeProvider } from "@/hooks/useTheme";
import { getSettings } from "@/services/storageService";
import { useCalendarMeetings } from "@/hooks/useCalendarMeetings";

interface UpdateInfo {
  version: string;
  notes: string;
}

function App() {
  const [currentPage, setCurrentPage] = useState<AppPage>("main");
  const drainingState = useDraining();
  const themeValue = useThemeProvider();
  const [isRecording, setIsRecording] = useState(false);
  const [showWizard, setShowWizard] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [installing, setInstalling] = useState(false);
  // Agenda do Outlook (via JGRC): avisa na hora da reunião e alimenta "Agenda de hoje"
  const calendar = useCalendarMeetings(isRecording);

  useEffect(() => {
    getSettings()
      .then((s) => { if (!s.setup_done) setShowWizard(true); })
      .catch(() => {});
  }, []);

  // Atualização: o backend procura, baixa em segundo plano e avisa quando está pronta
  // (logo depois de abrir ele já instala sozinho — ver src-tauri/src/updater.rs).
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    invoke<UpdateInfo | null>("get_pending_update")
      .then((u) => { if (!cancelled && u) setUpdateInfo(u); })
      .catch(() => {});
    listen<UpdateInfo>("update-ready", (e) => setUpdateInfo(e.payload))
      .then((fn) => { if (cancelled) fn(); else unlisten = fn; })
      .catch(console.error);
    return () => { cancelled = true; unlisten?.(); };
  }, []);

  const handleInstall = useCallback(async () => {
    setInstalling(true);
    try {
      await invoke("install_update_now"); // o instalador fecha e reabre o app
    } catch (err) {
      setInstalling(false);
      alert(String(err));
    }
  }, []);

  const handleDismissUpdate = useCallback(() => {
    setUpdateInfo(null);
  }, []);

  const handleNavigate = useCallback((page: AppPage) => {
    setCurrentPage(page);
  }, []);

  // "Abrir no histórico" (tela inicial / Finalizando) → Histórico com a reunião selecionada
  const [historyFocus, setHistoryFocus] = useState<{ id: string; ts: number | null; nonce: number } | null>(null);
  const handleOpenMeeting = useCallback((meetingId: string, timestampMs?: number | null) => {
    setHistoryFocus({ id: meetingId, ts: timestampMs ?? null, nonce: Date.now() });
    setCurrentPage("history");
  }, []);

  // Memória sugerida depois do resumo: avisa no menu
  const [memoryBadge, setMemoryBadge] = useState(0);
  useEffect(() => {
    const p = listen<number>("memory-suggested", (e) => setMemoryBadge((n) => n + e.payload));
    return () => { p.then((fn) => fn()).catch(() => {}); };
  }, []);
  useEffect(() => {
    if (currentPage === "memory") setMemoryBadge(0);
  }, [currentPage]);

  // "Gravar agora" na Agenda: volta para Gravar e inicia já vinculado (mesmo caminho do aviso)
  const handleRecordLink = useCallback((link: CalendarLink) => {
    setCurrentPage("main");
    emit("start-linked-recording", link).catch(console.error);
  }, []);

  const handleMeetingSaved = useCallback((meetingId: string) => {
    console.log("Reunião salva:", meetingId);
  }, []);

  return (
    <ThemeContext.Provider value={themeValue}>
      {showWizard && <SetupWizard onComplete={() => setShowWizard(false)} />}
      <div className="flex h-screen w-screen overflow-hidden bg-surface-50 dark:bg-surface-950">
        <Navigation
          currentPage={currentPage}
          onNavigate={handleNavigate}
          memoryBadge={memoryBadge}
          isRecording={isRecording}
          isDraining={drainingState.isDraining}
          drainingProgress={drainingState.progress}
          drainingPending={drainingState.pending}
          drainingTotal={drainingState.total}
        />

        <main className="flex-1 flex flex-col overflow-hidden">
          {updateInfo && (
            <UpdateBanner
              version={updateInfo.version}
              notes={updateInfo.notes}
              onInstall={handleInstall}
              onDismiss={handleDismissUpdate}
              installing={installing}
              progress={null}
            />
          )}

          <RecoveryBanner onOpenMeeting={handleOpenMeeting} />

          <div
            className="flex-1 flex flex-col overflow-hidden"
            style={{ display: currentPage === "main" ? "flex" : "none" }}
          >
            <MainPage
              onMeetingSaved={handleMeetingSaved}
              onRecordingChange={setIsRecording}
              calendar={calendar}
              onOpenMeeting={handleOpenMeeting}
              onOpenCalendar={() => setCurrentPage("calendar")}
            />
          </div>

          {currentPage === "calendar" && (
            <CalendarPage isRecording={isRecording} onRecord={handleRecordLink} onOpenMeeting={handleOpenMeeting} />
          )}

          {currentPage === "history" && (
            <HistoryPage focusMeetingId={historyFocus?.id ?? null} focusTimestamp={historyFocus?.ts ?? null} focusNonce={historyFocus?.nonce} />
          )}
          {currentPage === "ask" && <AskPage onOpenMeeting={handleOpenMeeting} />}
          {currentPage === "memory" && <MemoryPage onOpenMeeting={handleOpenMeeting} />}
          {currentPage === "settings" && <SettingsPage />}
        </main>
      </div>
    </ThemeContext.Provider>
  );
}

export default App;
