// types/index.ts — JGP Meeting
// Espelham as structs Rust do backend Tauri.

// ─── Feature 8: Tipo de reunião ───────────────────────────────────────────────

export type MeetingType =
  | 'general'
  | 'standup'
  | 'one_on_one'
  | 'retrospective'
  | 'commercial'
  | 'interview';

export const MEETING_TYPE_LABELS: Record<MeetingType, string> = {
  general:       'Reunião Geral',
  standup:       'Daily Standup',
  one_on_one:    '1:1',
  retrospective: 'Retrospectiva',
  commercial:    'Comercial',
  interview:     'Entrevista',
};

export const MEETING_TYPE_ICONS: Record<MeetingType, string> = {
  general:       '🏢',
  standup:       '⚡',
  one_on_one:    '👥',
  retrospective: '🔄',
  commercial:    '💼',
  interview:     '🎯',
};

// ─── Tags ─────────────────────────────────────────────────────────────────────

export interface Tag {
  id: string;
  name: string;
  color: string;
}

export const TAG_COLORS = [
  "#ef4444", // Vermelho
  "#f97316", // Laranja
  "#eab308", // Amarelo
  "#22c55e", // Verde
  "#14b8a6", // Turquesa
  "#3b82f6", // Azul
  "#6366f1", // Índigo
  "#a855f7", // Roxo
  "#ec4899", // Rosa
  "#6b7280", // Cinza
] as const;

// ─── TranscriptSegment ────────────────────────────────────────────────────────

export interface TranscriptSegment {
  source: "mic" | "system"
  timestamp_ms: number
  text: string
  /** Quem falou (áudio do sistema), identificado pela IA ao fim da gravação */
  speaker?: string | null
}

/** Foto anexada à reunião (slide, quadro, documento) */
export interface Attachment {
  id: string;
  file_name: string;
  /** ms desde o início da gravação, quando anexada durante */
  offset_ms?: number | null;
  added_at: string;
}

/** Modelo de resumo criado pelo usuário */
export interface SummaryTemplate {
  id: string;
  name: string;
  instructions: string;
}

// ─── Resumo ───────────────────────────────────────────────────────────────────

export interface MeetingSummary {
  summary: string;
  /** Feature 9: rascunho de e-mail de follow-up */
  followup_email?: string | null;
  /** Versão em inglês do resumo */
  summary_en?: string | null;
}

/** Tema da reunião a partir de um instante (linha do tempo) */
export interface Chapter {
  start_ms: number;
  title: string;
}

// ─── Reunião ──────────────────────────────────────────────────────────────────

export interface Meeting {
  id: string;
  title: string;
  started_at: string;
  ended_at: string | null;
  duration_secs: number;
  transcript: string;
  summary: MeetingSummary | null;
  /** Feature 8 */
  meeting_type?: MeetingType | null;
  /** Segmentos de fala com fonte e timestamp */
  segments?: TranscriptSegment[] | null;
  /** ID do evento no JGRC após exportação */
  jgrc_event_id?: string | null;
  /** URL completa do evento no JGRC */
  jgrc_event_url?: string | null;
  /** Tags associadas à reunião (IDs) */
  tags?: string[];
  /** Reunião da agenda do Outlook (calendar_meetings no JGRC) a que a gravação foi vinculada */
  calendar_meeting_id?: number | null;
  /** Cliente identificado na reunião da agenda */
  client_name?: string | null;
  /** Link do rascunho no JGRC (Reuniões do Outlook → Registrar) */
  jgrc_draft_url?: string | null;
  /** Próximos passos extraídos pela IA */
  actions?: ActionItem[] | null;
  /** Momentos marcados como importantes (ms desde o início) */
  highlights?: number[];
  /** Participantes do convite */
  participants?: string[];
  /** Modelo de resumo do usuário (SummaryTemplate.id) */
  template_id?: string | null;
  attachments?: Attachment[];
  /** Transcrição final aplicada (ex.: "elevenlabs:scribe_v2") */
  final_pass?: string | null;
  /** Termos da reunião usados na transcrição (fundos, cliente, contatos, participantes) */
  vocabulary?: string[];
  /** Temas ao longo do tempo */
  chapters?: Chapter[];
  /** Mapa da reunião (one-pager visual) — formato em services/knowledgeService MeetingVisual */
  visual?: import("@/services/knowledgeService").MeetingVisual | null;
}

export interface ActionItem {
  title: string;
  owner?: string | null;
  /** AAAA-MM-DD */
  due?: string | null;
}

// ─── Agenda do Outlook (via JGRC) ─────────────────────────────────────────────

/** Reunião da agenda do usuário, como devolvida por GET /api/my_meetings do JGRC */
export interface CalendarMeeting {
  id: number;
  ical_uid: string;
  subject: string | null;
  starts_at: string;
  ends_at: string | null;
  status: "pending" | "draft" | "registered" | "ignored";
  online: boolean;
  client: { id: number; name: string } | null;
  attendees: { name: string | null; email: string }[];
  meeting_uuid: string | null;
  /** Participantes da JGP/Régia (os de `attendees` são só os externos) */
  internal_count?: number;
  /** Todos os participantes (externos e JGP/Régia) */
  participants?: CalendarParticipant[];
  /** Link do Teams/Zoom/Meet */
  join_url?: string | null;
  location?: string | null;
  /** Caminho no JGRC do evento registrado / do formulário de registro (relativos) */
  event_path?: string | null;
  register_path?: string | null;
}

export interface CalendarParticipant {
  name: string | null;
  email: string;
  internal: boolean;
  organizer: boolean;
  optional: boolean;
  /** accepted | declined | tentativelyAccepted | none | notResponded | organizer */
  response: string | null;
}

/** Vínculo enviado ao start_capture para a gravação nascer ligada à reunião da agenda */
export interface CalendarLink {
  id: number;
  subject: string | null;
  client_name: string | null;
  /** Nomes dos participantes do convite (ajudam a identificar quem falou) */
  participants?: string[];
  /** Fim marcado na agenda (ISO) — avisa se a gravação passar muito disso */
  ends_at?: string | null;
}

// ─── Calibração ───────────────────────────────────────────────────────────────

export interface CalibrationSnapshot {
  name: string;
  created_at: string;
  mic_auto_gain: boolean;
  mic_gain_max: number;
  mic_silence_threshold: number;
  mic_noise_gate_ratio: number;
  mic_noise_gate_hold_secs: number;
}

// ─── Configurações ────────────────────────────────────────────────────────────

export interface AppSettings {
  openai_api_key: string;
  transcription_language: string;
  summary_model: string;
  chunk_duration_secs: number;
  /** Provider de transcrição: "openai", "groq", "google_cloud", "local" */
  transcription_provider: string;
  /** API key do Groq */
  groq_api_key: string;
  /** API key do OpenRouter (resumos com qualquer modelo) */
  openrouter_api_key: string;
  /** Provider de resumos: "openai" | "openrouter" */
  summary_provider: string;
  /** Feature 1: threshold de silêncio */
  silence_threshold: number;
  /** Feature 5: captura microfone */
  capture_microphone: boolean;
  /** Feature 8: tipo padrão */
  default_meeting_type: MeetingType;
  /** Feature 13: atalho global (ex: "ctrl+shift+r") */
  global_hotkey: string;
  /** Atalho global para mutar/desmutar mic (ex: "ctrl+shift+m") */
  mute_mic_hotkey: string;
  /** Atalho global para pausar/retomar transcrição (ex: "ctrl+shift+p") */
  pause_hotkey: string;
  /** Feature 15: gerar resumo automaticamente ao parar */
  auto_summary: boolean;
  /** Microfone selecionado (ID WASAPI). Vazio = padrão do sistema */
  selected_microphone: string;
  /** AGC: normalização automática de volume do mic */
  mic_auto_gain: boolean;
  /** Fator de ganho máximo do mic quando AGC ativo (ex: 4.0) */
  mic_gain_max: number;
  /** Threshold de silêncio separado para o microfone */
  mic_silence_threshold: number;
  /** Noise gate adaptativo: múltiplo do baseline RMS (0 = desativado) */
  mic_noise_gate_ratio: number;
  /** Hold time do noise gate em segundos (evita corte no final das palavras) */
  mic_noise_gate_hold_secs: number;
  /** AGC: normalização automática de volume do áudio do sistema (loopback) */
  system_auto_gain: boolean;
  /** Fator de ganho máximo do sistema quando AGC ativo (ex: 3.0) */
  system_gain_max: number;
  /** Prompt de contexto para o Whisper (melhora transcrição) */
  whisper_prompt: string;
  whisper_glossary: string;
  /** Correções automáticas, uma por linha: "errado -> certo" */
  transcript_corrections: string;
  /** Depois do resumo, a IA sugere fatos para a Memória */
  memory_suggestions?: boolean;
  /** Fechar a janela deixa o app na bandeja do Windows */
  close_to_tray?: boolean;
  /** Pasta vigiada: áudios que chegam nela viram reuniões */
  inbox_enabled?: boolean;
  inbox_folder?: string;
  /** Detecta o fim da reunião (silêncio / horário da agenda) e avisa */
  auto_end_detection?: boolean;
  /** Minutos sem fala para considerar que a reunião acabou */
  end_silence_minutes?: number;
  /** Depois do aviso de silêncio, para sozinho se ninguém responder */
  auto_stop_on_silence?: boolean;
  /** Tema da interface: "dark", "light" ou "system" */
  theme: 'dark' | 'light' | 'system';
  // ─── Integração JGRC ──────────────────────────────────────────────────────
  jgrc_url: string;
  jgrc_token: string;
  jgrc_event_type_id: string;
  jgrc_responsible_id: string;
  /** Cookie de sessão do JGRC capturado via WebView */
  jgrc_session_cookie: string;
  /** Wizard de configuração inicial foi concluído */
  setup_done: boolean;
  /** Perfis de calibração salvos (max 3) */
  calibration_snapshots: CalibrationSnapshot[];
  /** Atalho global para marcar um momento importante (ex: "ctrl+shift+h") */
  highlight_hotkey: string;
  /** Modelos de resumo do usuário */
  summary_templates: SummaryTemplate[];
  /** Identificar quem falou ao fim da gravação */
  identify_speakers: boolean;
  /** Modelo de transcrição da OpenAI: "gpt-4o-transcribe" (padrão) ou "whisper-1" */
  openai_transcription_model: string;
  /** Transcrição final ao parar: "" (desligada) ou "elevenlabs" */
  final_pass_provider: string;
  elevenlabs_api_key: string;
  /** Pedir para não guardar dados (só plano Enterprise do ElevenLabs) */
  elevenlabs_zero_retention: boolean;
}

/** Dispositivo de áudio de entrada disponível no sistema */
export interface AudioDevice {
  id: string;
  name: string;
}

// ─── Status ───────────────────────────────────────────────────────────────────

export interface CaptureStatus {
  is_capturing: boolean;
  audio_level: number;
  mic_level: number;
  mic_muted: boolean;
  is_paused: boolean;
  transcript_length: number;
  duration_secs: number;
}

/** Feature 12: app de reunião detectado */
export interface DetectedApp {
  name: string;
  process: string;
}

export type AppPage = 'main' | 'calendar' | 'history' | 'ask' | 'memory' | 'settings';
export type TranscriptionStatus = 'idle' | 'capturing' | 'processing' | 'error';
export type SummaryStatus = 'idle' | 'loading' | 'done' | 'error';

// Eventos Tauri
export type TranscriptionUpdatePayload = string;
export type AudioLevelPayload = number;
export type TranscriptionProcessingPayload = {
  active: boolean;
  source: "mic" | "system" | null;
};
export type TranscriptionErrorPayload = string;

/** Progresso do draining de chunks pendentes após parar gravação */
export interface TranscriptionDrainingPayload {
  pending: number;
  total: number;
  /** ID da reunião sendo drenada. `null` quando o drain terminou. */
  meeting_id?: string | null;
}
