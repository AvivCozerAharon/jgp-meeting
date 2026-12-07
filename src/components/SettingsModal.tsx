// components/SettingsModal.tsx
// Modal/painel de configurações do aplicativo.
// Permite configurar a chave da API OpenAI, idioma e outros parâmetros.

import React, { useState, useEffect, useRef, useCallback } from "react";
import clsx from "clsx";
import {
  Key,
  Globe,
  Cpu,
  Clock,
  Eye,
  EyeOff,
  CheckCircle2,
  AlertCircle,
  Mic,
  Volume2,
  LayoutGrid,
  Keyboard,
  Sparkles,
  MessageSquare,
  Link,
  Sun,
  Moon,
  Monitor,
  LogIn,
  Unplug,
  BookOpen,
  SlidersHorizontal,
  Loader2,
  Zap,
  Minimize2,
  Smartphone,
} from "lucide-react";
import { ExternalSourcesSettings } from "./ExternalSourcesSettings";
import { invoke } from "@tauri-apps/api/core";
import type { AppSettings, AudioDevice, MeetingType, CalibrationSnapshot } from "@/types";
import { useTheme } from "@/hooks/useTheme";
import type { Theme } from "@/hooks/useTheme";
import { MEETING_TYPE_LABELS, MEETING_TYPE_ICONS } from "@/types";
import { getSettings, saveSettings } from "@/services/storageService";
import { Spinner } from "./LoadingSpinner";
import { TagManager } from "./TagManager";
import { MicCalibrationWizard } from "./MicCalibrationWizard";
import { SummaryTemplatesEditor } from "./SummaryTemplatesEditor";

const ALL_MEETING_TYPES: MeetingType[] = [
  'general', 'standup', 'one_on_one', 'retrospective', 'commercial', 'interview',
];

const SUPPORTED_MODELS = [
  { value: "gpt-4o-mini", label: "GPT-4o Mini (Recomendado)" },
  { value: "gpt-4o", label: "GPT-4o (Mais preciso)" },
  { value: "gpt-4-turbo", label: "GPT-4 Turbo" },
  { value: "gpt-3.5-turbo", label: "GPT-3.5 Turbo (Mais rápido)" },
];

const TRANSCRIPTION_PROVIDERS = [
  { value: "openai", label: "OpenAI" },
  { value: "groq",   label: "Groq (rápido)" },
];

const SUMMARY_PROVIDERS = [
  { value: "openai",     label: "OpenAI" },
  { value: "openrouter", label: "OpenRouter" },
];

const OPENROUTER_MODEL_SUGGESTIONS = [
  "openai/gpt-4o-mini",
  "openai/gpt-4o",
  "anthropic/claude-haiku-4-5",
  "anthropic/claude-sonnet-4-5",
  "meta-llama/llama-3.1-8b-instruct:free",
  "google/gemini-flash-1.5",
];

const Tooltip: React.FC<{ content: string }> = ({ content }) => {
  const [visible, setVisible] = useState(false);
  return (
    <span className="relative inline-flex items-center">
      <button
        type="button"
        onMouseEnter={() => setVisible(true)}
        onMouseLeave={() => setVisible(false)}
        onClick={() => setVisible(v => !v)}
        className="w-4 h-4 rounded-full bg-surface-200 dark:bg-surface-700 text-surface-500 dark:text-surface-400 text-[10px] font-bold flex items-center justify-center hover:bg-surface-300 dark:hover:bg-surface-600 transition-colors flex-shrink-0"
        aria-label="Mais informações"
      >
        i
      </button>
      {visible && (
        <span className="absolute left-6 top-0 z-50 w-64 p-2.5 text-xs text-surface-600 dark:text-surface-300 bg-white dark:bg-surface-800 border border-surface-200 dark:border-surface-700 rounded-xl shadow-lg leading-relaxed">
          {content}
        </span>
      )}
    </span>
  );
};

const SUPPORTED_LANGUAGES = [
  { value: "pt", label: "Português (pt)" },
  { value: "en", label: "English (en)" },
  { value: "es", label: "Español (es)" },
  { value: "", label: "Automático — reuniões em português e inglês (o resumo sai em português)" },
];

const CHUNK_DURATIONS = [
  { value: 5, label: "5 segundos (mais rápido, mais caro)" },
  { value: 10, label: "10 segundos (Recomendado)" },
  { value: 15, label: "15 segundos" },
  { value: 30, label: "30 segundos (mais econômico)" },
];

type SettingsTab = "config" | "modelos" | "templates" | "shortcuts" | "jgrc";

interface SettingsPanelProps {
  className?: string;
  activeTab?: SettingsTab;
}

const THEME_OPTIONS: { value: Theme; label: string; icon: React.ElementType }[] = [
  { value: "light", label: "Claro", icon: Sun },
  { value: "dark", label: "Escuro", icon: Moon },
  { value: "system", label: "Sistema", icon: Monitor },
];

export const SettingsPanel: React.FC<SettingsPanelProps> = ({ className, activeTab = "config" }) => {
  const themeCtx = useTheme();
  const [settings, setSettings] = useState<AppSettings>({
    openai_api_key: "",
    transcription_language: "pt",
    summary_model: "gpt-4o-mini",
    chunk_duration_secs: 10,
    transcription_provider: "openai",
    groq_api_key: "",
    openrouter_api_key: "",
    summary_provider: "openai",
    silence_threshold: 0.005,
    capture_microphone: true,
    default_meeting_type: "general",
    global_hotkey: "ctrl+shift+r",
    mute_mic_hotkey: "ctrl+shift+m",
    pause_hotkey: "ctrl+shift+p",
    auto_summary: false,
    selected_microphone: "",
    mic_auto_gain: true,
    mic_gain_max: 4,
    mic_silence_threshold: 0.003,
    mic_noise_gate_ratio: 3,
    mic_noise_gate_hold_secs: 0.4,
    system_auto_gain: true,
    system_gain_max: 3,
    whisper_prompt: "",
    whisper_glossary: "",
    transcript_corrections: "",
    jgrc_url: "",
    jgrc_token: "",
    jgrc_event_type_id: "",
    jgrc_responsible_id: "",
    jgrc_session_cookie: "",
    theme: "dark",
    setup_done: false,
    calibration_snapshots: [],
    highlight_hotkey: "ctrl+shift+h",
    summary_templates: [],
    identify_speakers: true,
    openai_transcription_model: "gpt-4o-transcribe",
    final_pass_provider: "",
    elevenlabs_api_key: "",
    elevenlabs_zero_retention: false,
  });
  const [isLoading, setIsLoading] = useState(true);
  const [saveStatus, setSaveStatus] = useState<"idle" | "success" | "error">("idle");
  const [showKey, setShowKey] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [showTagManager, setShowTagManager] = useState(false);
  const [showMicTuner, setShowMicTuner] = useState(false);
  const [quickRecalibrating, setQuickRecalibrating] = useState(false);
  const [quickRecalError, setQuickRecalError] = useState<string | null>(null);
  const autoSaveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const isFirstLoad = useRef(true);

  // Lista de microfones disponíveis no sistema
  const [microphones, setMicrophones] = useState<AudioDevice[]>([]);
  const [loadingMics, setLoadingMics] = useState(false);

  // Carrega as configurações ao montar
  useEffect(() => {
    getSettings()
      .then((s) => { setSettings(s); isFirstLoad.current = false; })
      .catch(console.error)
      .finally(() => setIsLoading(false));
  }, []);

  // Carrega a lista de microfones ao montar
  useEffect(() => {
    setLoadingMics(true);
    invoke<AudioDevice[]>("list_microphones")
      .then(setMicrophones)
      .catch(console.error)
      .finally(() => setLoadingMics(false));
  }, []);

  const doSave = useCallback(async (s: AppSettings) => {
    try {
      await saveSettings(s);
      setSaveStatus("success");
      setTimeout(() => setSaveStatus("idle"), 2000);
    } catch (err) {
      setSaveError(String(err));
      setSaveStatus("error");
    }
  }, []);

  // Auto-save com debounce de 800ms após qualquer alteração
  useEffect(() => {
    if (isFirstLoad.current) return;
    setSaveStatus("idle");
    if (autoSaveTimer.current) clearTimeout(autoSaveTimer.current);
    autoSaveTimer.current = setTimeout(() => doSave(settings), 800);
    return () => { if (autoSaveTimer.current) clearTimeout(autoSaveTimer.current); };
  }, [settings]);

  const updateSetting = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => {
    setSettings((prev) => ({ ...prev, [key]: value }));
  };

  const handleSaveSnapshot = useCallback((snapshot: CalibrationSnapshot) => {
    const existing = settings.calibration_snapshots ?? [];
    const updated = [...existing, snapshot].slice(-3);
    updateSetting("calibration_snapshots", updated);
  }, [updateSetting]);

  const handleRestoreSnapshot = useCallback((snap: CalibrationSnapshot) => {
    updateSetting("mic_auto_gain", snap.mic_auto_gain);
    updateSetting("mic_gain_max", snap.mic_gain_max);
    updateSetting("mic_silence_threshold", snap.mic_silence_threshold);
    updateSetting("mic_noise_gate_ratio", snap.mic_noise_gate_ratio);
    updateSetting("mic_noise_gate_hold_secs", snap.mic_noise_gate_hold_secs);
  }, [updateSetting]);

  const handleQuickRecal = useCallback(async () => {
    setQuickRecalibrating(true);
    setQuickRecalError(null);
    try {
      const result = await invoke<{ avg_rms: number }>("measure_ambient_noise");
      const newThreshold = Math.min(0.025, Math.max(0.001, result.avg_rms * 2.5));
      updateSetting("mic_silence_threshold", Math.round(newThreshold * 10000) / 10000);
    } catch (e) {
      setQuickRecalError("Não foi possível medir o ambiente. Tente novamente.");
      console.error("Quick recal failed:", e);
    } finally {
      setQuickRecalibrating(false);
    }
  }, [updateSetting]);

  if (isLoading) {
    return (
      <div className="flex items-center justify-center h-40">
        <Spinner size="lg" />
      </div>
    );
  }

  return (
    <div className={clsx("max-w-xl space-y-6", className)}>
      {activeTab === "config" && (<>
      {/* Aparência / Tema */}
      <SettingSection
        icon={<Sun className="w-4 h-4 text-surface-500 dark:text-surface-400" />}
        title="Aparência"
        description="Escolha o tema visual do aplicativo."
      >
        <div className="flex gap-2">
          {THEME_OPTIONS.map(({ value, label, icon: Icon }) => (
            <button
              key={value}
              onClick={() => themeCtx.setTheme(value)}
              className={clsx(
                "flex-1 flex items-center justify-center gap-2 px-3 py-2.5 rounded-xl text-sm font-medium",
                "border transition-all duration-150",
                themeCtx.theme === value
                  ? "bg-primary-500 border-primary-500 text-white shadow-sm"
                  : "bg-surface-50 dark:bg-surface-800/60 border-surface-200 dark:border-surface-700 text-surface-600 dark:text-surface-300 hover:border-primary-400 dark:hover:border-primary-400"
              )}
            >
              <Icon className="w-4 h-4" />
              {label}
            </button>
          ))}
        </div>
      </SettingSection>

      {/* Feature 1: Threshold de silêncio */}
      <SettingSection
        icon={<Volume2 className="w-4 h-4 text-surface-500" />}
        title="Sensibilidade ao Silêncio"
        description={`Chunks com volume abaixo desse valor são descartados (não enviados ao Whisper). Valor atual: ${settings.silence_threshold?.toFixed(3) ?? '0.005'}`}
      >
        <input
          type="range"
          min={0.001}
          max={0.05}
          step={0.001}
          value={settings.silence_threshold ?? 0.005}
          onChange={(e) => updateSetting("silence_threshold", parseFloat(e.target.value))}
          className="w-full accent-primary-500"
        />
        <div className="flex justify-between text-[10px] text-surface-400 dark:text-surface-500 mt-1">
          <span>Mais sensível</span>
          <span>Menos sensível</span>
        </div>
      </SettingSection>

      {/* Feature 5: Captura de microfone */}
      <SettingSection
        icon={<Mic className="w-4 h-4 text-surface-500" />}
        title="Capturar Microfone"
        description="Mistura o áudio do microfone com o áudio do sistema na transcrição."
      >
        <label className="flex items-center gap-3 cursor-pointer">
          <div
            onClick={() => updateSetting("capture_microphone", !settings.capture_microphone)}
            className={clsx(
              "relative w-10 h-5 rounded-full transition-colors duration-200 cursor-pointer",
              settings.capture_microphone ? "bg-primary-500" : "bg-surface-200 dark:bg-surface-600"
            )}
          >
            <span
              className={clsx(
                "absolute top-0.5 left-0.5 w-4 h-4 bg-white rounded-full shadow transition-transform duration-200",
                settings.capture_microphone ? "translate-x-5" : "translate-x-0"
              )}
            />
          </div>
          <span className="text-sm text-surface-700 dark:text-surface-300">
            {settings.capture_microphone ? "Ativado" : "Desativado"}
          </span>
        </label>

        {/* Seletor de microfone — aparece sempre para facilitar a seleção */}
        <div className="mt-3">
          <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
            <Mic className="w-3.5 h-3.5" />
            Dispositivo de entrada
            {loadingMics && <span className="text-surface-400 font-normal">(carregando…)</span>}
          </label>

          {microphones.length === 0 && !loadingMics ? (
            <p className="text-xs text-surface-400 dark:text-surface-500 italic">Nenhum microfone detectado.</p>
          ) : (
            <select
              value={settings.selected_microphone ?? ""}
              onChange={(e) => updateSetting("selected_microphone", e.target.value)}
              disabled={loadingMics}
              className={clsx(
                "w-full px-3 py-2 text-sm rounded-xl border",
                "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                loadingMics && "opacity-50 cursor-not-allowed"
              )}
            >
              {microphones.map((mic) => (
                <option key={mic.id} value={mic.id}>
                  {mic.name}
                </option>
              ))}
            </select>
          )}

          {settings.selected_microphone && (
            <button
              type="button"
              onClick={() => updateSetting("selected_microphone", "")}
              className="mt-1 text-xs text-surface-400 hover:text-surface-600 dark:text-surface-500 dark:hover:text-surface-300 underline"
            >
              Usar microfone padrao do sistema
            </button>
          )}

          {settings.capture_microphone && (
            <div className="mt-3 space-y-2">
              {(settings.calibration_snapshots ?? []).length > 0 && (
                <div className="space-y-1.5">
                  {(settings.calibration_snapshots ?? []).map((snap) => (
                    <div
                      key={`${snap.created_at}-${snap.name}`}
                      className="flex items-center justify-between px-3 py-2 rounded-xl bg-surface-50 dark:bg-surface-800/50 border border-surface-100 dark:border-surface-700/50"
                    >
                      <div>
                        <p className="text-xs font-semibold text-surface-700 dark:text-surface-200">
                          {snap.name}
                        </p>
                        <p className="text-[10px] text-surface-400">
                          {new Date(snap.created_at).toLocaleDateString("pt-BR")}
                        </p>
                      </div>
                      <button
                        type="button"
                        onClick={() => handleRestoreSnapshot(snap)}
                        className="text-xs font-semibold text-primary-500 hover:text-primary-600 transition-colors"
                      >
                        Restaurar
                      </button>
                    </div>
                  ))}
                </div>
              )}
              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setShowMicTuner(true)}
                  className={clsx(
                    "flex-1 flex items-center justify-center gap-2 px-3 py-2 rounded-xl text-xs font-semibold transition-all",
                    "bg-emerald-50 dark:bg-emerald-500/10 text-emerald-600 dark:text-emerald-400",
                    "border border-emerald-200 dark:border-emerald-500/20 hover:bg-emerald-100 dark:hover:bg-emerald-500/20",
                    "active:scale-[0.98]"
                  )}
                >
                  <SlidersHorizontal className="w-3.5 h-3.5" />
                  Calibrar microfone
                </button>
                <button
                  type="button"
                  onClick={handleQuickRecal}
                  disabled={quickRecalibrating}
                  className={clsx(
                    "flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl text-xs font-semibold transition-all",
                    "bg-surface-50 dark:bg-surface-800 text-surface-600 dark:text-surface-300",
                    "border border-surface-200 dark:border-surface-700 hover:bg-surface-100 dark:hover:bg-surface-700",
                    "active:scale-[0.98] disabled:opacity-50 disabled:cursor-not-allowed"
                  )}
                >
                  {quickRecalibrating ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <Zap className="w-3.5 h-3.5" />
                  )}
                  {quickRecalibrating ? "Medindo..." : "Ajuste rápido"}
                </button>
              </div>
              {quickRecalError && (
                <p className="text-xs text-red-500 dark:text-red-400 mt-1">{quickRecalError}</p>
              )}
            </div>
          )}
        </div>

        {/* ── Configurações avançadas do microfone ── */}
        {settings.capture_microphone && (
          <div className="mt-4 space-y-3 pl-3 border-l-2 border-emerald-200 dark:border-emerald-500/30">
            <p className="text-[10px] uppercase tracking-wider font-semibold text-surface-400 dark:text-surface-500">
              Qualidade do microfone
            </p>

            {/* AGC toggle */}
            <div className="flex items-center justify-between">
              <div>
                <p className="text-xs font-medium text-surface-700 dark:text-surface-300">Amplificação automática</p>
                <p className="text-[10px] text-surface-400 dark:text-surface-500">Normaliza o volume do microfone automaticamente</p>
              </div>
              <div
                onClick={() => updateSetting("mic_auto_gain", !settings.mic_auto_gain)}
                className={clsx(
                  "relative w-9 h-[18px] rounded-full transition-colors duration-200 cursor-pointer flex-shrink-0",
                  settings.mic_auto_gain ? "bg-emerald-500" : "bg-surface-200 dark:bg-surface-600"
                )}
              >
                <span
                  className={clsx(
                    "absolute top-[2px] left-[2px] w-3.5 h-3.5 bg-white rounded-full shadow transition-transform duration-200",
                    settings.mic_auto_gain ? "translate-x-[18px]" : "translate-x-0"
                  )}
                />
              </div>
            </div>

            {/* Ganho máximo (só quando AGC ativo) */}
            {settings.mic_auto_gain && (
              <div>
                <p className="text-xs font-medium text-surface-700 dark:text-surface-300 mb-1">
                  Nível máximo de amplificação: {settings.mic_gain_max?.toFixed(1) ?? '4.0'}x
                </p>
                <input
                  type="range"
                  min={1.5}
                  max={10}
                  step={0.5}
                  value={settings.mic_gain_max ?? 4}
                  onChange={(e) => updateSetting("mic_gain_max", parseFloat(e.target.value))}
                  className="w-full accent-emerald-500"
                />
                <div className="flex justify-between text-[10px] text-surface-400 dark:text-surface-500 mt-0.5">
                  <span>1.5x (sutil)</span>
                  <span>10x (máximo)</span>
                </div>
              </div>
            )}

            {/* Sensibilidade ao silêncio do mic */}
            <div>
              <p className="text-xs font-medium text-surface-700 dark:text-surface-300 mb-1">
                Cortar silêncios curtos: {settings.mic_silence_threshold?.toFixed(3) ?? '0.003'}
              </p>
              <input
                type="range"
                min={0.001}
                max={0.03}
                step={0.001}
                value={settings.mic_silence_threshold ?? 0.003}
                onChange={(e) => updateSetting("mic_silence_threshold", parseFloat(e.target.value))}
                className="w-full accent-emerald-500"
              />
              <div className="flex justify-between text-[10px] text-surface-400 dark:text-surface-500 mt-0.5">
                <span>Mais sensível</span>
                <span>Menos sensível</span>
              </div>
            </div>

            {/* Noise gate adaptativo */}
            <div>
              <div className="flex items-center justify-between mb-2">
                <p className="text-xs font-medium text-surface-700 dark:text-surface-300">
                  Filtrar ruído de fundo
                </p>
                <div className="flex gap-1">
                  {[
                    { label: "Ambiente silencioso", ratio: 0, hold: 0.3 },
                    { label: "Escritório", ratio: 3, hold: 0.4 },
                    { label: "Sala barulhenta", ratio: 6, hold: 0.6 },
                  ].map((preset) => (
                    <button
                      key={preset.label}
                      type="button"
                      onClick={() => {
                        updateSetting("mic_noise_gate_ratio", preset.ratio);
                        updateSetting("mic_noise_gate_hold_secs", preset.hold);
                      }}
                      className={clsx(
                        "px-2 py-0.5 rounded text-[10px] font-medium border transition-colors",
                        settings.mic_noise_gate_ratio === preset.ratio
                          ? "bg-emerald-500 text-white border-emerald-500"
                          : "border-surface-200 dark:border-surface-600 text-surface-500 dark:text-surface-400 hover:border-emerald-400 dark:hover:border-emerald-500"
                      )}
                    >
                      {preset.label}
                    </button>
                  ))}
                </div>
              </div>
              <p className="text-[10px] text-surface-400 dark:text-surface-500 mb-2">
                {settings.mic_noise_gate_ratio === 0
                  ? "Desativado — captura todo o som acima do threshold base"
                  : `Filtro: ${settings.mic_noise_gate_ratio?.toFixed(1)}× baseline · hold ${settings.mic_noise_gate_hold_secs?.toFixed(1)}s`}
              </p>
              {(settings.mic_noise_gate_ratio ?? 0) > 0 && (
                <>
                  <p className="text-[10px] text-surface-500 dark:text-surface-400 mb-1">Intensidade do filtro</p>
                  <input
                    type="range"
                    min={1.5}
                    max={10}
                    step={0.5}
                    value={settings.mic_noise_gate_ratio ?? 3}
                    onChange={(e) => updateSetting("mic_noise_gate_ratio", parseFloat(e.target.value))}
                    className="w-full accent-emerald-500"
                  />
                  <div className="flex justify-between text-[10px] text-surface-400 dark:text-surface-500 mt-0.5 mb-2">
                    <span>Sutil (1.5×)</span>
                    <span>Agressivo (10×)</span>
                  </div>
                  <p className="text-[10px] text-surface-500 dark:text-surface-400 mb-1">Hold time após fala</p>
                  <input
                    type="range"
                    min={0.1}
                    max={1.5}
                    step={0.1}
                    value={settings.mic_noise_gate_hold_secs ?? 0.4}
                    onChange={(e) => updateSetting("mic_noise_gate_hold_secs", parseFloat(e.target.value))}
                    className="w-full accent-emerald-500"
                  />
                  <div className="flex justify-between text-[10px] text-surface-400 dark:text-surface-500 mt-0.5">
                    <span>0.1s (corte rápido)</span>
                    <span>1.5s (suave)</span>
                  </div>
                </>
              )}
            </div>

          </div>
        )}
      </SettingSection>

      {/* Prompt de contexto Whisper */}
      <SettingSection
        icon={<MessageSquare className="w-4 h-4 text-surface-500" />}
        title="Prompt de Contexto (Whisper)"
        description="Instruções contextuais livres enviadas ao Whisper. Use para descrever o contexto da reunião, participantes ou estilo esperado. Ex: 'Reunião interna da JGP. Participantes: André e Marcelo.'"
      >
        <textarea
          value={settings.whisper_prompt ?? ""}
          onChange={(e) => updateSetting("whisper_prompt", e.target.value)}
          rows={2}
          placeholder="Ex: Reunião de investimentos da JGP. Participantes: André, Marcelo, Guilherme. Termos: CDI, FIC FIM, cota, benchmark."
          className={clsx(
            "w-full px-3 py-2 text-sm rounded-xl border resize-none",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-400 dark:placeholder:text-surface-600",
            "transition-all"
          )}
        />
      </SettingSection>

      {/* Glossário de Termos */}
      <SettingSection
        icon={<BookOpen className="w-4 h-4 text-surface-500" />}
        title={
          <div className="flex items-center gap-1.5">
            <span>Glossário de Termos</span>
            <Tooltip content="Lista de palavras isoladas (nomes, siglas, jargões) separadas por vírgula. O Whisper usa para grafar corretamente. Diferente do Prompt, não carrega contexto narrativo — só vocabulário. Ex: JGP, Vorcaro, CDI, FIC FIM." />
          </div>
        }
        description=""
      >
        <textarea
          value={settings.whisper_glossary ?? ""}
          onChange={(e) => updateSetting("whisper_glossary", e.target.value)}
          rows={2}
          placeholder="Ex: JGP, Vorcaro, CDI, gestora de fundos, benchmark"
          className={clsx(
            "w-full px-3 py-2 text-sm rounded-xl border resize-none",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-400 dark:placeholder:text-surface-600",
            "transition-all"
          )}
        />
      </SettingSection>

      {/* Correções automáticas */}
      <SettingSection
        icon={<BookOpen className="w-4 h-4 text-surface-500" />}
        title={
          <div className="flex items-center gap-1.5">
            <span>Correções Automáticas</span>
            <Tooltip content="Uma por linha, no formato 'errado -> certo'. Troca a palavra inteira, sem diferenciar maiúsculas, em toda transcrição nova (ao vivo e final). Também dá para criar pela busca da transcrição, em 'Substituir'." />
          </div>
        }
        description=""
      >
        <textarea
          value={settings.transcript_corrections ?? ""}
          onChange={(e) => updateSetting("transcript_corrections", e.target.value)}
          rows={3}
          placeholder={"fidique -> FIDC\nregia -> Régia"}
          className={clsx(
            "w-full px-3 py-2 text-sm font-mono rounded-xl border resize-y",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-400 dark:placeholder:text-surface-600",
            "transition-all"
          )}
        />
      </SettingSection>

      {/* Feature 8: Tipo de reunião padrão */}
      <SettingSection
        icon={<LayoutGrid className="w-4 h-4 text-surface-500" />}
        title="Tipo de Reunião Padrão"
        description="Tipo pré-selecionado ao iniciar uma nova gravação."
      >
        <div className="flex flex-wrap gap-1.5">
          {ALL_MEETING_TYPES.map((type) => {
            const isActive = (settings.default_meeting_type ?? 'general') === type;
            return (
              <button
                key={type}
                onClick={() => updateSetting("default_meeting_type", type)}
                className={clsx(
                  "flex items-center gap-1 px-2.5 py-1 rounded-full text-xs font-medium",
                  "border transition-all duration-150",
                  isActive
                    ? "bg-primary-500 border-primary-500 text-white shadow-sm"
                    : "bg-surface-50 dark:bg-surface-800/60 border-surface-200 dark:border-surface-700 text-surface-600 dark:text-surface-300 hover:border-primary-400 dark:hover:border-primary-400 hover:text-primary-600 dark:hover:text-primary-400"
                )}
              >
                <span>{MEETING_TYPE_ICONS[type]}</span>
                <span>{MEETING_TYPE_LABELS[type]}</span>
              </button>
            );
          })}
        </div>
      </SettingSection>

      {/* Feature 15: Auto-resumo */}
      <SettingSection
        icon={<Sparkles className="w-4 h-4 text-surface-500" />}
        title="Auto-Resumo"
        description="Gera o resumo automaticamente assim que a gravação for parada (requer chave da API configurada)."
      >
        <label className="flex items-center gap-3 cursor-pointer">
          <div
            onClick={() => updateSetting("auto_summary", !settings.auto_summary)}
            className={clsx(
              "relative w-10 h-5 rounded-full transition-colors duration-200 cursor-pointer",
              settings.auto_summary ? "bg-primary-500" : "bg-surface-200 dark:bg-surface-600"
            )}
          >
            <span
              className={clsx(
                "absolute top-0.5 left-0.5 w-4 h-4 bg-white rounded-full shadow transition-transform duration-200",
                settings.auto_summary ? "translate-x-5" : "translate-x-0"
              )}
            />
          </div>
          <span className="text-sm text-surface-700 dark:text-surface-300">
            {settings.auto_summary ? "Ativado" : "Desativado"}
          </span>
        </label>
      </SettingSection>

      {/* Gravações de fora do app: celular (pasta vigiada) e Plaud */}
      <SettingSection
        icon={<Smartphone className="w-4 h-4 text-surface-500" />}
        title="Gravações de fora do app"
        description="Reuniões presenciais gravadas no celular ou no Plaud entram sozinhas no Histórico."
      >
        <ExternalSourcesSettings settings={settings} updateSetting={updateSetting} />
      </SettingSection>

      {/* Fim da reunião automático */}
      <SettingSection
        icon={<Clock className="w-4 h-4 text-surface-500" />}
        title="Detectar o fim da reunião"
        description="Durante a gravação, se ninguém falar (nem na chamada, nem no microfone) pelo tempo escolhido, o app pergunta se a reunião acabou — notificação do Windows, aviso na tela e no controle flutuante. Gravação vinculada à agenda também avisa quando passa 5 min do horário de fim. Fora do registro não conta como silêncio."
      >
        <div className="flex flex-col gap-3">
          <label className="flex items-center gap-3 cursor-pointer">
            <div
              onClick={() => updateSetting("auto_end_detection", !(settings.auto_end_detection ?? true))}
              className={clsx(
                "relative w-10 h-5 rounded-full transition-colors duration-200 cursor-pointer",
                (settings.auto_end_detection ?? true) ? "bg-primary-500" : "bg-surface-200 dark:bg-surface-600"
              )}
            >
              <span className={clsx(
                "absolute top-0.5 left-0.5 w-4 h-4 bg-white rounded-full shadow transition-transform duration-200",
                (settings.auto_end_detection ?? true) ? "translate-x-5" : "translate-x-0"
              )} />
            </div>
            <span className="text-sm text-surface-700 dark:text-surface-300">
              {(settings.auto_end_detection ?? true) ? "Ativado" : "Desativado"}
            </span>
          </label>
          {(settings.auto_end_detection ?? true) && (
            <>
              <div className="flex items-center gap-2 text-sm text-surface-700 dark:text-surface-300">
                Perguntar depois de
                <select
                  className="input-base !w-auto !py-1 !text-sm"
                  value={settings.end_silence_minutes ?? 3}
                  onChange={(e) => updateSetting("end_silence_minutes", Number(e.target.value))}
                >
                  {[2, 3, 5, 10, 15].map((m) => <option key={m} value={m}>{m} min</option>)}
                </select>
                sem fala
              </div>
              <label className="flex items-center gap-2 text-sm text-surface-700 dark:text-surface-300 cursor-pointer select-none">
                <input
                  type="checkbox"
                  className="accent-primary-500"
                  checked={settings.auto_stop_on_silence ?? true}
                  onChange={(e) => updateSetting("auto_stop_on_silence", e.target.checked)}
                />
                Se ninguém responder em 2 min, parar e finalizar sozinho
              </label>
            </>
          )}
        </div>
      </SettingSection>

      {/* Bandeja do Windows */}
      <SettingSection
        icon={<Minimize2 className="w-4 h-4 text-surface-500" />}
        title="Continuar na bandeja ao fechar"
        description="Fechar a janela (X) deixa o JGP Meeting rodando na bandeja do Windows (setinha ^ perto do relógio), inclusive gravando. Clique no ícone para abrir; o menu do ícone para, entra em fora do registro e marca momento. Para sair de vez: menu do ícone → Sair."
      >
        <label className="flex items-center gap-3 cursor-pointer">
          <div
            onClick={() => updateSetting("close_to_tray", !(settings.close_to_tray ?? true))}
            className={clsx(
              "relative w-10 h-5 rounded-full transition-colors duration-200 cursor-pointer",
              (settings.close_to_tray ?? true) ? "bg-primary-500" : "bg-surface-200 dark:bg-surface-600"
            )}
          >
            <span
              className={clsx(
                "absolute top-0.5 left-0.5 w-4 h-4 bg-white rounded-full shadow transition-transform duration-200",
                (settings.close_to_tray ?? true) ? "translate-x-5" : "translate-x-0"
              )}
            />
          </div>
          <span className="text-sm text-surface-700 dark:text-surface-300">
            {(settings.close_to_tray ?? true) ? "Ativado" : "Desativado (fechar encerra o app)"}
          </span>
        </label>
      </SettingSection>

      {/* Tags */}
      <SettingSection
        icon={<LayoutGrid className="w-4 h-4 text-surface-500 dark:text-surface-400" />}
        title="Tags"
        description="Crie e gerencie tags coloridas para organizar suas reuniões."
      >
        <button
          onClick={() => setShowTagManager(true)}
          className="px-4 py-2 text-sm font-medium rounded-xl bg-primary-600 hover:bg-primary-700 text-white transition-colors"
        >
          Gerenciar Tags
        </button>
      </SettingSection>

      </>)}

      {activeTab === "modelos" && (<>

      {/* ── Bloco 1: Transcrição ── */}
      <SettingSection
        icon={<Cpu className="w-4 h-4 text-surface-500" />}
        title="Transcrição"
        description="Serviço usado para transcrever o áudio das reuniões."
      >
        {/* Selector visual de provider */}
        <div className="flex gap-2">
          {TRANSCRIPTION_PROVIDERS.map(({ value, label }) => (
            <button
              key={value}
              onClick={() => updateSetting("transcription_provider", value)}
              className={clsx(
                "flex-1 px-3 py-2.5 rounded-xl text-sm font-medium border transition-all duration-150",
                (settings.transcription_provider ?? "openai") === value
                  ? "bg-primary-500 border-primary-500 text-white shadow-sm"
                  : "bg-surface-50 dark:bg-surface-800/60 border-surface-200 dark:border-surface-700 text-surface-600 dark:text-surface-300 hover:border-primary-400 dark:hover:border-primary-400"
              )}
            >
              {label}
            </button>
          ))}
        </div>

        {/* API Key por provider */}
        <div className="mt-4 space-y-3">
          {(settings.transcription_provider ?? "openai") === "openai" && (
            <div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
                <Key className="w-3.5 h-3.5" />
                Chave da API OpenAI
              </label>
              <div className="relative">
                <input
                  type={showKey ? "text" : "password"}
                  value={settings.openai_api_key}
                  onChange={(e) => updateSetting("openai_api_key", e.target.value)}
                  placeholder="sk-..."
                  className={clsx(
                    "w-full px-3 pr-10 py-2.5 text-sm font-mono rounded-xl border",
                    "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                    "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                    "placeholder:text-surface-300 dark:placeholder:text-surface-600 transition-all"
                  )}
                />
                <button onClick={() => setShowKey((v) => !v)} className="absolute right-3 top-1/2 -translate-y-1/2 text-surface-400 hover:text-surface-600 dark:hover:text-surface-300 transition-colors">
                  {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mt-3 mb-1.5 block">Modelo de transcrição</label>
              <div className="flex gap-2">
                {[
                  { value: "gpt-4o-transcribe", label: "GPT-4o Transcribe", hint: "Mais preciso · mesmo preço" },
                  { value: "whisper-1", label: "Whisper", hint: "Modelo antigo" },
                ].map((o) => (
                  <button key={o.value} onClick={() => updateSetting("openai_transcription_model", o.value)}
                          className={clsx("flex-1 text-left px-3 py-2 rounded-xl border text-sm transition-all",
                                          (settings.openai_transcription_model || "gpt-4o-transcribe") === o.value
                                            ? "border-primary-500 bg-primary-500/10 text-surface-900 dark:text-surface-100"
                                            : "border-surface-200 dark:border-surface-700 text-surface-600 dark:text-surface-400 hover:border-surface-300")}>
                    <span className="block font-medium">{o.label}</span>
                    <span className="block text-[11px] text-surface-500">{o.hint}</span>
                  </button>
                ))}
              </div>
            </div>
          )}

          {(settings.transcription_provider ?? "openai") === "groq" && (
            <div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
                <Key className="w-3.5 h-3.5" />
                Chave da API Groq
              </label>
              <div className="relative">
                <input
                  type={showKey ? "text" : "password"}
                  value={settings.groq_api_key ?? ""}
                  onChange={(e) => updateSetting("groq_api_key", e.target.value)}
                  placeholder="gsk_..."
                  className={clsx(
                    "w-full px-3 pr-10 py-2.5 text-sm font-mono rounded-xl border",
                    "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                    "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                    "placeholder:text-surface-300 dark:placeholder:text-surface-600 transition-all"
                  )}
                />
                <button onClick={() => setShowKey((v) => !v)} className="absolute right-3 top-1/2 -translate-y-1/2 text-surface-400 hover:text-surface-600 dark:hover:text-surface-300 transition-colors">
                  {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
                Crie uma conta gratuita em console.groq.com.
              </p>
            </div>
          )}

        </div>

        {/* Idioma + Chunk duration */}
        <div className="mt-4 grid grid-cols-2 gap-3">
          <div>
            <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
              <Globe className="w-3.5 h-3.5" />
              Idioma
            </label>
            <select
              value={settings.transcription_language}
              onChange={(e) => updateSetting("transcription_language", e.target.value)}
              className={clsx(
                "w-full px-3 py-2 text-sm rounded-xl border",
                "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                "transition-all appearance-none cursor-pointer"
              )}
            >
              {SUPPORTED_LANGUAGES.map((lang) => (
                <option key={lang.value} value={lang.value}>{lang.label}</option>
              ))}
            </select>
          </div>
          <div>
            <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
              <Clock className="w-3.5 h-3.5" />
              Intervalo
            </label>
            <select
              value={settings.chunk_duration_secs}
              onChange={(e) => updateSetting("chunk_duration_secs", Number(e.target.value))}
              className={clsx(
                "w-full px-3 py-2 text-sm rounded-xl border",
                "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                "transition-all appearance-none cursor-pointer"
              )}
            >
              {CHUNK_DURATIONS.map((d) => (
                <option key={d.value} value={d.value}>{d.label}</option>
              ))}
            </select>
          </div>
        </div>
      </SettingSection>

      {/* ── Bloco 1b: Transcrição final (ElevenLabs Scribe v2) ── */}
      <SettingSection
        icon={<Sparkles className="w-4 h-4 text-surface-500" />}
        title="Transcrição final (opcional)"
        description="Ao parar a gravação, o áudio da chamada inteiro é transcrito de novo pelo ElevenLabs Scribe v2: mais preciso, separa as pessoas pela voz e usa o vocabulário acima como termos fixos. A transcrição ao vivo continua igual. Custa ~US$ 0,20 por hora de áudio."
      >
        <label className="flex items-center gap-2.5 cursor-pointer">
          <input type="checkbox" className="w-4 h-4 accent-primary-500"
                 checked={settings.final_pass_provider === "elevenlabs"}
                 onChange={(e) => updateSetting("final_pass_provider", e.target.checked ? "elevenlabs" : "")} />
          <span className="text-sm text-surface-800 dark:text-surface-200">Usar ElevenLabs Scribe v2 ao final de cada gravação</span>
        </label>
        {settings.final_pass_provider === "elevenlabs" && (
          <div className="flex flex-col gap-3 mt-2">
            <div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
                <Key className="w-3.5 h-3.5" /> Chave da API ElevenLabs
              </label>
              <input
                type={showKey ? "text" : "password"}
                value={settings.elevenlabs_api_key ?? ""}
                onChange={(e) => updateSetting("elevenlabs_api_key", e.target.value)}
                placeholder="sk_..."
                className="w-full px-3 py-2.5 text-sm font-mono rounded-xl border border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200 focus:outline-none focus:ring-2 focus:ring-primary-500"
              />
            </div>
            <label className="flex items-start gap-2.5 cursor-pointer">
              <input type="checkbox" className="w-4 h-4 mt-0.5 accent-primary-500"
                     checked={!!settings.elevenlabs_zero_retention}
                     onChange={(e) => updateSetting("elevenlabs_zero_retention", e.target.checked)} />
              <span className="text-xs text-surface-600 dark:text-surface-400 leading-relaxed">
                <b className="text-surface-800 dark:text-surface-200">Retenção zero</b> — pede ao ElevenLabs para apagar áudio e texto logo depois de processar.
                Só funciona no plano Enterprise; em outros planos a API recusa o pedido.
              </span>
            </label>
            <p className="text-xs text-amber-600 dark:text-amber-400 leading-relaxed">
              Fora do Enterprise com retenção zero, o ElevenLabs guarda o áudio e o texto. Use com reuniões de cliente só depois da aprovação do compliance.
            </p>
          </div>
        )}
      </SettingSection>

      {/* ── Bloco 2: Resumos com IA ── */}
      <SettingSection
        icon={<Sparkles className="w-4 h-4 text-surface-500" />}
        title="Resumos com IA"
        description="Provider e modelo usados para gerar resumos das reuniões."
      >
        {/* Selector visual de provider */}
        <div className="flex gap-2">
          {SUMMARY_PROVIDERS.map(({ value, label }) => (
            <button
              key={value}
              onClick={() => updateSetting("summary_provider", value)}
              className={clsx(
                "flex-1 px-3 py-2.5 rounded-xl text-sm font-medium border transition-all duration-150",
                (settings.summary_provider ?? "openai") === value
                  ? "bg-primary-500 border-primary-500 text-white shadow-sm"
                  : "bg-surface-50 dark:bg-surface-800/60 border-surface-200 dark:border-surface-700 text-surface-600 dark:text-surface-300 hover:border-primary-400 dark:hover:border-primary-400"
              )}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="mt-4 space-y-3">
          {(settings.summary_provider ?? "openai") === "openai" && (<>
            {(settings.transcription_provider ?? "openai") === "openai" ? (
              <p className="text-xs text-surface-400 dark:text-surface-500 flex items-center gap-1.5">
                <Key className="w-3.5 h-3.5" />
                Usando a mesma chave OpenAI configurada na Transcrição.
              </p>
            ) : (
              <div>
                <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
                  <Key className="w-3.5 h-3.5" />
                  Chave da API OpenAI (resumos)
                </label>
                <div className="relative">
                  <input
                    type={showKey ? "text" : "password"}
                    value={settings.openai_api_key}
                    onChange={(e) => updateSetting("openai_api_key", e.target.value)}
                    placeholder="sk-..."
                    className={clsx(
                      "w-full px-3 pr-10 py-2.5 text-sm font-mono rounded-xl border",
                      "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                      "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                      "placeholder:text-surface-300 dark:placeholder:text-surface-600 transition-all"
                    )}
                  />
                  <button onClick={() => setShowKey((v) => !v)} className="absolute right-3 top-1/2 -translate-y-1/2 text-surface-400 hover:text-surface-600 dark:hover:text-surface-300 transition-colors">
                    {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
              </div>
            )}
            <div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 block">
                Modelo
              </label>
              <select
                value={settings.summary_model}
                onChange={(e) => updateSetting("summary_model", e.target.value)}
                className={clsx(
                  "w-full px-3 py-2.5 text-sm rounded-xl border",
                  "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                  "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                  "transition-all appearance-none cursor-pointer"
                )}
              >
                {SUPPORTED_MODELS.map((model) => (
                  <option key={model.value} value={model.value}>{model.label}</option>
                ))}
              </select>
            </div>
          </>)}

          {(settings.summary_provider ?? "openai") === "openrouter" && (<>
            <div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 flex items-center gap-1.5">
                <Key className="w-3.5 h-3.5" />
                Chave da API OpenRouter
              </label>
              <div className="relative">
                <input
                  type={showKey ? "text" : "password"}
                  value={settings.openrouter_api_key ?? ""}
                  onChange={(e) => updateSetting("openrouter_api_key", e.target.value)}
                  placeholder="sk-or-..."
                  className={clsx(
                    "w-full px-3 pr-10 py-2.5 text-sm font-mono rounded-xl border",
                    "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                    "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                    "placeholder:text-surface-300 dark:placeholder:text-surface-600 transition-all"
                  )}
                />
                <button onClick={() => setShowKey((v) => !v)} className="absolute right-3 top-1/2 -translate-y-1/2 text-surface-400 hover:text-surface-600 dark:hover:text-surface-300 transition-colors">
                  {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
                Obtenha em openrouter.ai/keys — acesso a centenas de modelos.
              </p>
            </div>
            <div>
              <label className="text-xs font-medium text-surface-600 dark:text-surface-400 mb-1.5 block">
                Modelo
              </label>
              <input
                type="text"
                list="openrouter-models"
                value={settings.summary_model}
                onChange={(e) => updateSetting("summary_model", e.target.value)}
                placeholder="openai/gpt-4o-mini"
                className={clsx(
                  "w-full px-3 py-2.5 text-sm font-mono rounded-xl border",
                  "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
                  "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
                  "placeholder:text-surface-300 dark:placeholder:text-surface-600 transition-all"
                )}
              />
              <datalist id="openrouter-models">
                {OPENROUTER_MODEL_SUGGESTIONS.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
              <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
                Digite qualquer model ID do OpenRouter ou escolha uma sugestão.
              </p>
            </div>
          </>)}
        </div>
      </SettingSection>

      </>)}

      {activeTab === "jgrc" && (<>
      {/* Integração JGRC */}
      <JgrcConnectionSection
        jgrcSessionCookie={settings.jgrc_session_cookie ?? ""}
        onSessionCookie={(cookie) => updateSetting("jgrc_session_cookie", cookie)}
      />
      </>)}

      {activeTab === "shortcuts" && (<>
      {/* Feature 13: Atalho global */}
      <SettingSection
        icon={<Keyboard className="w-4 h-4 text-surface-500" />}
        title="Atalho Global"
        description="Atalho de teclado global para iniciar/parar a gravação mesmo com o app em segundo plano. Salve e reinicie o app para aplicar."
      >
        <input
          type="text"
          value={settings.global_hotkey ?? "ctrl+shift+r"}
          onChange={(e) => updateSetting("global_hotkey", e.target.value)}
          placeholder="ctrl+shift+r"
          className={clsx(
            "w-full px-3 py-2.5 text-sm rounded-xl border font-mono",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-300 dark:placeholder:text-surface-600"
          )}
        />
        <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
          Exemplos: ctrl+shift+r · alt+shift+m · ctrl+alt+r
        </p>
      </SettingSection>

      {/* Atalho Mutar/Desmutar Microfone */}
      <SettingSection
        icon={<Mic className="w-4 h-4 text-surface-500" />}
        title="Mutar/Desmutar Microfone"
        description="Atalho global para mutar ou desmutar o microfone durante a gravação."
      >
        <input
          type="text"
          value={settings.mute_mic_hotkey ?? "ctrl+shift+m"}
          onChange={(e) => updateSetting("mute_mic_hotkey", e.target.value)}
          placeholder="ctrl+shift+m"
          className={clsx(
            "w-full px-3 py-2.5 text-sm rounded-xl border font-mono",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-300 dark:placeholder:text-surface-600"
          )}
        />
        <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
          Exemplos: ctrl+shift+m · alt+m · ctrl+alt+m
        </p>
      </SettingSection>

      {/* Atalho Pausar/Retomar Transcrição */}
      <SettingSection
        icon={<Keyboard className="w-4 h-4 text-surface-500" />}
        title="Pausar/Retomar Transcrição"
        description="Atalho global para pausar ou retomar a transcrição sem parar a gravação. Salve e reinicie o app para aplicar."
      >
        <input
          type="text"
          value={settings.pause_hotkey ?? "ctrl+shift+p"}
          onChange={(e) => updateSetting("pause_hotkey", e.target.value)}
          placeholder="ctrl+shift+p"
          className={clsx(
            "w-full px-3 py-2.5 text-sm rounded-xl border font-mono",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-300 dark:placeholder:text-surface-600"
          )}
        />
        <p className="text-xs text-surface-400 dark:text-surface-500 mt-1">
          Exemplos: ctrl+shift+p · alt+p · ctrl+alt+p
        </p>
      </SettingSection>

      {/* Atalho Marcar momento */}
      <SettingSection
        icon={<Keyboard className="w-4 h-4 text-surface-500" />}
        title="Marcar momento importante"
        description="Atalho global para marcar o trecho atual da gravação. O resumo dá destaque aos momentos marcados. Salve e reinicie o app para aplicar."
      >
        <input
          type="text"
          value={settings.highlight_hotkey ?? "ctrl+shift+h"}
          onChange={(e) => updateSetting("highlight_hotkey", e.target.value)}
          placeholder="ctrl+shift+h"
          className={clsx(
            "w-full px-3 py-2.5 text-sm rounded-xl border font-mono",
            "border-surface-200 dark:border-surface-700 bg-surface-50 dark:bg-surface-800/60 text-surface-800 dark:text-surface-200",
            "focus:outline-none focus:ring-2 focus:ring-primary-500 focus:border-transparent",
            "placeholder:text-surface-300 dark:placeholder:text-surface-600"
          )}
        />
      </SettingSection>
      </>)}

      {activeTab === "templates" && (
        <SummaryTemplatesEditor
          templates={settings.summary_templates ?? []}
          onChange={(list) => updateSetting("summary_templates", list)}
          identifySpeakers={settings.identify_speakers ?? true}
          onIdentifySpeakers={(v) => updateSetting("identify_speakers", v)}
        />
      )}

      {/* Toast de auto-save */}
      <div className={clsx(
        "flex items-center justify-end pt-1 transition-opacity duration-300",
        saveStatus === "idle" ? "opacity-0 pointer-events-none" : "opacity-100"
      )}>
        {saveStatus === "success" && (
          <span className="flex items-center gap-1.5 text-xs text-primary-600 dark:text-primary-400">
            <CheckCircle2 className="w-3.5 h-3.5" />
            Salvo
          </span>
        )}
        {saveStatus === "error" && saveError && (
          <span className="flex items-center gap-1.5 text-xs text-red-600 dark:text-red-400">
            <AlertCircle className="w-3.5 h-3.5" />
            {saveError}
          </span>
        )}
      </div>

      <TagManager isOpen={showTagManager} onClose={() => setShowTagManager(false)} />
      {showMicTuner && (
        <MicCalibrationWizard
          settings={settings}
          onApply={(patch) => {
            (Object.keys(patch) as Array<keyof AppSettings>).forEach((key) => {
              updateSetting(key, patch[key] as AppSettings[typeof key]);
            });
          }}
          onSaveSnapshot={handleSaveSnapshot}
          onClose={() => setShowMicTuner(false)}
        />
      )}
    </div>
  );
};

// ─── Sub-componentes ──────────────────────────────────────────────────────────

interface SettingSectionProps {
  icon: React.ReactNode;
  title: string | React.ReactNode;
  description?: string;
  children: React.ReactNode;
}

const SettingSection: React.FC<SettingSectionProps> = ({
  icon,
  title,
  description,
  children,
}) => (
  <div className="card space-y-2 p-5">
    <div className="flex items-center gap-2">
      {icon}
      <label className="text-sm font-semibold text-surface-900 dark:text-surface-100">{title}</label>
    </div>
    {description && (
      <p className="text-xs text-surface-500 dark:text-surface-400 leading-relaxed">{description}</p>
    )}
    {children}
  </div>
);

// ─── Componente de conexão JGRC ───────────────────────────────────────────────

const JGRC_URL = "https://jgrc.jgp.com.br";

interface JgrcConnectionSectionProps {
  jgrcSessionCookie: string;
  onSessionCookie: (cookie: string) => void;
}

const JgrcConnectionSection: React.FC<JgrcConnectionSectionProps> = ({
  jgrcSessionCookie,
  onSessionCookie,
}) => {
  const [checkingSession, setCheckingSession] = useState(false);
  const [sessionValid, setSessionValid] = useState<boolean | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const isConnected = !!jgrcSessionCookie;

  // Verifica se a sessão ainda é válida
  const checkSession = async () => {
    if (!jgrcSessionCookie) return;
    setCheckingSession(true);
    try {
      const valid = await invoke<boolean>("jgrc_check_session", {
        url: JGRC_URL,
        cookie: jgrcSessionCookie,
      });
      setSessionValid(valid);
    } catch {
      console.log("Erro ao verificar sessão JGRC, assumindo inválida");
      setSessionValid(false);
    } finally {
      setCheckingSession(false);
    }
  };

  useEffect(() => {
    if (isConnected) {
      checkSession();
    }
  }, [jgrcSessionCookie]);

  const handleDisconnect = () => {
    onSessionCookie("");
    setSessionValid(null);
    setError(null);
  };

  // Abre janela Tauri para login no JGRC
  const handleConnect = async () => {
    setConnecting(true);
    setError(null);
    try {
      const cookie = await invoke<string>("jgrc_open_login", { url: JGRC_URL });
      if (cookie) {
        onSessionCookie(cookie);
      }
    } catch (err) {
      console.error("Erro ao abrir login JGRC:", err);
      setError(String(err));
    } finally {
      setConnecting(false);
    }
  };

  return (
    <SettingSection
      icon={<Link className="w-4 h-4 text-surface-500" />}
      title="Integração JGRC"
      description="Conecte-se ao JGRC para exportar reuniões como eventos."
    >
      <div className="space-y-3">
        {/* Status da conexão */}
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <div
              className={clsx(
                "w-2.5 h-2.5 rounded-full",
                isConnected && sessionValid !== false
                  ? "bg-emerald-500 animate-pulse"
                  : "bg-surface-300 dark:bg-surface-600"
              )}
            />
            <span className="text-xs font-medium text-surface-600 dark:text-surface-400">
              {checkingSession
                ? "Verificando..."
                : isConnected && sessionValid !== false
                ? "Conectado ao JGRC"
                : isConnected && sessionValid === false
                ? "Sessão expirada"
                : "Desconectado"}
            </span>
          </div>

          <div className="flex gap-2">
            {isConnected && (
              <button
                onClick={handleDisconnect}
                className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-medium text-red-600 dark:text-red-400 hover:bg-red-50 dark:hover:bg-red-500/10 transition-colors"
              >
                <Unplug className="w-3.5 h-3.5" />
                Desconectar
              </button>
            )}
            <button
              onClick={handleConnect}
              disabled={connecting}
              className={clsx(
                "flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold transition-all",
                "bg-primary-500 text-white hover:bg-primary-600 shadow-sm",
                "disabled:opacity-60 disabled:cursor-not-allowed"
              )}
            >
              {connecting ? (
                <Spinner size="xs" color="white" />
              ) : (
                <LogIn className="w-3.5 h-3.5" />
              )}
              {connecting ? "Conectando..." : isConnected ? "Reconectar" : "Conectar JGRC"}
            </button>
          </div>
        </div>

        {error && (
          <div className="flex items-start gap-1.5 p-2 bg-red-50 dark:bg-red-500/10 border border-red-200 dark:border-red-500/20 rounded-lg">
            <AlertCircle className="w-3.5 h-3.5 text-red-500 mt-0.5 flex-shrink-0" />
            <p className="text-xs text-red-700 dark:text-red-400">{error}</p>
          </div>
        )}
      </div>
    </SettingSection>
  );
};

