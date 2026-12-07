/// ai/mod.rs
/// Serviços de IA: geração de resumo, e-mail de follow-up e diarização de falantes.
/// Todos os modelos GPT são acessados via API OpenAI ou OpenRouter (chat completions).
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::storage::{MeetingType, TranscriptSegment};

pub const OPENAI_ENDPOINT: &str = "https://api.openai.com/v1/chat/completions";
pub const OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";

// ─── Tipos públicos ───────────────────────────────────────────────────────────

/// Resumo gerado pela IA a partir da transcrição — texto corrido em prosa.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MeetingSummary {
    pub summary: String,
    /// Feature 9: rascunho de e-mail de follow-up (gerado separadamente)
    pub followup_email: Option<String>,
    /// Versão em inglês do resumo (gerada sob demanda, para cliente estrangeiro)
    #[serde(default)]
    pub summary_en: Option<String>,
}

impl Default for MeetingSummary {
    fn default() -> Self {
        Self {
            summary: String::new(),
            followup_email: None,
            summary_en: None,
        }
    }
}

/// Tema da reunião a partir de um instante (linha do tempo do Histórico).
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Chapter {
    /// ms desde o início da gravação
    pub start_ms: u64,
    pub title: String,
}

/// Feature 10: segmento de fala identificado por diarização via IA.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SpeakerSegment {
    /// Nome inferido ou "Participante A", "Participante B" etc.
    pub speaker: String,
    /// Trecho de fala atribuído a este participante
    pub text: String,
    /// Índice sequencial do turno (0, 1, 2, …)
    pub index: usize,
}

// ─── Prompts de sistema ───────────────────────────────────────────────────────

/// Retorna o system prompt adequado ao tipo de reunião (Feature 8).
fn summary_system_prompt(meeting_type: &MeetingType) -> String {
    let template_focus = match meeting_type {
        MeetingType::General => {
            "Aborde: contexto e objetivo da reunião, decisões estratégicas tomadas \
             (com responsáveis quando mencionados), próximas ações acordadas e pontos relevantes."
        }
        MeetingType::Standup => {
            "Aborde: o que cada pessoa concluiu desde o último standup, o que cada pessoa \
             fará até o próximo, e bloqueios ou impedimentos relatados. Mencione nomes."
        }
        MeetingType::OneOnOne => {
            "Aborde: feedbacks dados e recebidos, metas e desenvolvimento pessoal discutidos, \
             próximos passos acordados entre os participantes."
        }
        MeetingType::Retrospective => {
            "Aborde: o que funcionou bem e deve continuar (keep), o que deve melhorar (improve), \
             o que deve parar (stop) e as ações de melhoria concretas definidas."
        }
        MeetingType::Commercial => {
            "Aborde: perfil e dores do cliente, proposta de valor apresentada, objeções levantadas \
             e como foram tratadas, próxima ação de vendas acordada e timeline esperado."
        }
        MeetingType::Interview => {
            "Aborde: competências técnicas demonstradas, soft skills observadas, pontos fortes \
             do candidato, pontos de atenção e recomendação final sobre o perfil."
        }
    };

    format!(
        r#"Você é um assistente especializado em análise de reuniões de trabalho.
Tipo desta reunião: {} — {}

Analise a transcrição e gere um resumo em JSON com EXATAMENTE este formato:
{{
  "summary": "texto completo em prosa aqui",
  "followup_email": null
}}

O campo "summary" deve ser um texto corrido em português do Brasil, profissional e detalhado.
Escreva em parágrafos fluidos, sem bullet points, sem marcadores, sem cabeçalhos.
O texto deve cobrir: contexto e objetivo da reunião, principais temas discutidos, decisões tomadas
(com responsáveis quando mencionados), próximos passos acordados e pontos de atenção relevantes.
Seja suficientemente detalhado para que o texto possa ser publicado diretamente em um sistema
de gestão sem necessidade de edição.

Regras:
- Responda SEMPRE em português do Brasil
- Texto corrido sem listas ou marcadores
- Se a transcrição for muito curta ou sem conteúdo relevante, indique isso no summary"#,
        meeting_type.icon(),
        template_focus
    )
}

/// System prompt de um modelo de resumo criado pelo usuário.
fn custom_template_prompt(name: &str, instructions: &str) -> String {
    format!(
        r#"Você é um assistente especializado em análise de reuniões de trabalho de uma gestora de investimentos.
Modelo de resumo escolhido pelo usuário: {name}

Instruções do modelo (siga a estrutura e os temas pedidos):
{instructions}

Responda em JSON com EXATAMENTE este formato:
{{
  "summary": "texto do resumo aqui",
  "followup_email": null
}}

Regras:
- Responda SEMPRE em português do Brasil.
- No campo "summary", use quebras de linha entre seções; títulos de seção curtos terminados em ":" e itens com "- " são permitidos quando o modelo pedir seções ou listas.
- Não invente: se um tema pedido não apareceu na reunião, escreva "não discutido".
- Se a transcrição for muito curta ou sem conteúdo relevante, indique isso no summary."#
    )
}

// ─── Identificação de falantes ──────────────────────────────────────────────

/// Identifica quem falou em cada trecho do áudio do sistema (o microfone é sempre o usuário).
/// Devolve, para cada índice de `segments`, o nome do falante — só para os de fonte "system".
/// `participants`: nomes da reunião da agenda (vazio = usa "Participante 1", "Participante 2"…).
/// Processa em lotes para caber no contexto, levando os nomes já usados de um lote para o outro.
pub async fn identify_speakers(
    segments: &[TranscriptSegment],
    participants: &[String],
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<std::collections::HashMap<usize, String>> {
    const BATCH: usize = 120;
    let mut result = std::collections::HashMap::new();
    let mut known: Vec<String> = Vec::new();

    for start in (0..segments.len()).step_by(BATCH) {
        let end = (start + BATCH).min(segments.len());
        let batch = &segments[start..end];
        if !batch.iter().any(|s| s.source == "system") {
            continue;
        }
        let lines: Vec<String> = batch
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let tag = if s.source == "mic" { "Eu" } else { "Outros" };
                format!("#{} [{tag}] {}", start + i, s.text.trim())
            })
            .collect();

        let names = if participants.is_empty() {
            "Lista de participantes desconhecida — use \"Participante 1\", \"Participante 2\" etc., \
             ou o nome da pessoa se ela se apresentar ou for chamada pelo nome."
                .to_string()
        } else {
            format!("Participantes da reunião (convite): {}", participants.join(", "))
        };
        let carried = if known.is_empty() {
            String::new()
        } else {
            format!("\nNomes já atribuídos em trechos anteriores (mantenha a consistência): {}", known.join(", "))
        };
        let system = format!(
            r#"Você identifica quem está falando numa transcrição de reunião online.
[Eu] é sempre o usuário do app (microfone). [Outros] é o áudio da chamada, que pode ter várias pessoas.
{names}{carried}

Para cada trecho [Outros], diga quem falou, usando pistas: apresentações ("aqui é o João"),
alguém chamando pelo nome, perguntas e respostas, cargo/empresa citados, mudança de assunto ou de estilo.
Se não der para saber, use o falante mais provável pelo contexto; se for impossível, "Participante".
Responda em JSON: {{"speakers": {{"<número do trecho>": "Nome"}}}} — só para os trechos [Outros]."#
        );
        let user = lines.join("\n");
        let content = call_gpt(&system, &user, api_key, model, 2500, endpoint).await?;

        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            speakers: std::collections::HashMap<String, String>,
        }
        let resp: Resp = serde_json::from_str(&content).context(format!("Falha ao parsear falantes: {content}"))?;
        for (k, name) in resp.speakers {
            let Ok(idx) = k.trim_start_matches('#').parse::<usize>() else { continue };
            let name = name.trim().to_string();
            if idx < start || idx >= end || name.is_empty() || segments[idx].source != "system" {
                continue;
            }
            if !known.contains(&name) {
                known.push(name.clone());
            }
            result.insert(idx, name);
        }
    }
    Ok(result)
}

/// Divide a reunião em temas ao longo do tempo (3 a 12, conforme a duração).
pub async fn generate_chapters(
    segments: &[TranscriptSegment],
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<Vec<Chapter>> {
    if segments.len() < 6 {
        return Ok(Vec::new());
    }
    // Uma linha por fala, com o minuto — limitado para caber no contexto
    let mut lines: Vec<String> = Vec::new();
    let mut size = 0usize;
    for s in segments {
        let line = format!("[{}] {} {}", s.timestamp_ms / 1000, speaker_label(s), s.text.trim());
        size += line.len();
        if size > 60_000 {
            break;
        }
        lines.push(line);
    }
    let system = r#"Você divide a transcrição de uma reunião de trabalho em temas, na ordem em que aparecem.
Cada linha começa com [segundos desde o início].
Responda em JSON: {"chapters": [{"start": <segundos>, "title": "título curto em português, até 6 palavras"}]}
Regras: de 3 a 12 temas conforme a duração; o primeiro começa no início; títulos concretos ("Rentabilidade do Equinox em 2026", não "Discussão")."#;
    let content = call_gpt(system, &lines.join("\n"), api_key, model, 800, endpoint).await?;

    #[derive(Deserialize)]
    struct Item {
        start: f64,
        title: String,
    }
    #[derive(Deserialize)]
    struct Resp {
        #[serde(default)]
        chapters: Vec<Item>,
    }
    let resp: Resp = serde_json::from_str(&content).context(format!("Falha ao parsear temas: {content}"))?;
    let mut out: Vec<Chapter> = resp
        .chapters
        .into_iter()
        .filter(|c| !c.title.trim().is_empty() && c.start >= 0.0)
        .map(|c| Chapter { start_ms: (c.start * 1000.0) as u64, title: c.title.trim().to_string() })
        .collect();
    out.sort_by_key(|c| c.start_ms);
    out.dedup_by_key(|c| c.start_ms);
    Ok(out)
}

/// Traduz para inglês (resumo ou e-mail), mantendo formato, nomes, números e siglas.
pub async fn translate_to_english(text: &str, api_key: &str, model: &str, endpoint: &str) -> Result<String> {
    let system = "Translate the text below from Portuguese into clear, professional business English \
        for a client of an asset management firm. Keep the structure (paragraphs, section titles, lists), \
        names, fund names, numbers, dates and acronyms. Return only the translation.";
    let out = call_gpt_text(system, text, api_key, model, 3000, endpoint).await?;
    Ok(out.trim().to_string())
}

/// Transcrição final já separada por voz ("speaker_0"...): descobre o nome de cada um.
/// `turns`: (rótulo, fala). Devolve rótulo → nome; rótulos sem pista ficam de fora.
pub async fn name_speaker_ids(
    turns: &[(String, String)],
    participants: &[String],
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<std::collections::HashMap<String, String>> {
    let names = if participants.is_empty() {
        "Lista de participantes desconhecida.".to_string()
    } else {
        format!("Participantes da reunião (convite): {}", participants.join(", "))
    };
    let system = format!(
        r#"Numa reunião online, a transcrição do áudio da chamada já foi separada por voz em rótulos speaker_0, speaker_1...
{names}
Descubra o nome de cada rótulo usando pistas: apresentações ("aqui é o João"), alguém chamando pelo nome, cargo/empresa citados.
Use nomes da lista de participantes quando possível. Se não houver pista para um rótulo, não o inclua.
Responda em JSON: {{"names": {{"speaker_0": "Nome"}}}}"#
    );
    let user: String = turns
        .iter()
        .map(|(who, text)| format!("[{who}] {}", text.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let content = call_gpt(&system, &user, api_key, model, 600, endpoint).await?;

    #[derive(Deserialize)]
    struct Resp {
        #[serde(default)]
        names: std::collections::HashMap<String, String>,
    }
    let resp: Resp = serde_json::from_str(&content).context(format!("Falha ao parsear nomes: {content}"))?;
    Ok(resp.names.into_iter().filter(|(_, n)| !n.trim().is_empty()).collect())
}

// ─── Resposta da API ──────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Debug, Deserialize)]
struct Message {
    content: String,
}

async fn call_gpt(
    system: &str,
    user: &str,
    api_key: &str,
    model: &str,
    max_tokens: u32,
    endpoint: &str,
) -> Result<String> {
    call_gpt_inner(system, user, api_key, model, max_tokens, true, endpoint, &[]).await
}

/// Variante sem response_format json_object — para respostas de texto livre.
async fn call_gpt_text(
    system: &str,
    user: &str,
    api_key: &str,
    model: &str,
    max_tokens: u32,
    endpoint: &str,
) -> Result<String> {
    call_gpt_inner(system, user, api_key, model, max_tokens, false, endpoint, &[]).await
}

/// `images`: data URLs (data:image/jpeg;base64,...) enviadas junto com o texto (modelo com visão).
#[allow(clippy::too_many_arguments)]
async fn call_gpt_inner(
    system: &str,
    user: &str,
    api_key: &str,
    model: &str,
    max_tokens: u32,
    json_mode: bool,
    endpoint: &str,
    images: &[String],
) -> Result<String> {
    use crate::http_client;

    let client = http_client::get_long_client();

    let user_content = if images.is_empty() {
        json!(user)
    } else {
        let mut parts = vec![json!({ "type": "text", "text": user })];
        parts.extend(images.iter().map(|url| json!({ "type": "image_url", "image_url": { "url": url } })));
        json!(parts)
    };
    let mut body = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user",   "content": user_content }
        ],
        "temperature": 0.3,
        "max_tokens": max_tokens
    });
    if json_mode {
        body["response_format"] = json!({ "type": "json_object" });
    }

    let mut req = client
        .post(endpoint)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Content-Type", "application/json");

    if endpoint.contains("openrouter.ai") {
        req = req
            .header("HTTP-Referer", "https://jgp-meeting.app")
            .header("X-Title", "JGP Meeting");
    }

    let resp = req
        .json(&body)
        .send()
        .await
        .context("Falha ao chamar API")?;

    let status = resp.status();
    if !status.is_success() {
        let err = resp.text().await.unwrap_or_default();
        return Err(anyhow::anyhow!("GPT erro ({}): {}", status, err));
    }

    let chat: ChatResponse = resp.json().await.context("Falha ao parsear resposta GPT")?;
    Ok(chat
        .choices
        .first()
        .map(|c| c.message.content.clone())
        .unwrap_or_default())
}

// ─── Feature 8: Resumo com template ──────────────────────────────────────────

/// Rótulo de um segmento: `[Eu]` (microfone), o nome identificado de quem falou ou `[Outros]`.
fn speaker_label(seg: &TranscriptSegment) -> String {
    match seg.source.as_str() {
        "mic" => "[Eu]".to_string(),
        "system" => match seg.speaker.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => format!("[{name}]"),
            None => "[Outros]".to_string(),
        },
        _ => "[?]".to_string(),
    }
}

/// Renderiza a transcrição com rótulos de falante a partir dos segments.
/// `[Eu]` = áudio do microfone (usuário). No áudio do sistema, o nome de quem falou
/// (quando identificado) ou `[Outros]`.
/// Agrupa segments consecutivos do mesmo falante numa linha só para reduzir ruído visual.
fn render_with_speakers(segments: &[TranscriptSegment]) -> String {
    if segments.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut current_label: Option<String> = None;
    let mut current_buf = String::new();

    let flush = |out: &mut String, label: &Option<String>, buf: &str| {
        let Some(label) = label else { return };
        if buf.is_empty() {
            return;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(label);
        out.push(' ');
        out.push_str(buf.trim());
    };

    for seg in segments {
        let label = speaker_label(seg);
        if current_label.is_some() && current_label.as_deref() != Some(label.as_str()) {
            flush(&mut out, &current_label, &current_buf);
            current_buf.clear();
        }
        current_label = Some(label);
        if !current_buf.is_empty() {
            current_buf.push(' ');
        }
        current_buf.push_str(seg.text.trim());
    }
    flush(&mut out, &current_label, &current_buf);
    out
}

/// Extras do resumo de uma reunião salva (montados em commands::summary_extras).
#[derive(Default)]
pub struct SummaryExtras {
    /// Modelo de resumo do usuário: (nome, instruções) — substitui o foco do tipo de reunião
    pub template: Option<(String, String)>,
    /// Trechos em volta dos momentos marcados, já formatados ("[mm:ss] ...")
    pub highlights: Vec<String>,
    /// Fotos anexadas, como data URLs
    pub images: Vec<String>,
    /// Termos da reunião (fundos, cliente, contatos) para grafar certo no resumo
    pub vocabulary: Vec<String>,
    /// Bloco de memória (memory::prompt_block) — fatos confirmados pelo usuário
    pub memory: String,
}

/// Gera um resumo estruturado da reunião usando o template adequado ao tipo.
///
/// Parâmetros opcionais (vazios = não usados):
/// - `segments`: quando presente, monta a transcrição com rótulos `[Eu]`/`[Outros]`
///   para que o modelo atribua corretamente decisões e ações a cada lado. Quando
///   `None`, cai para o transcript flat (reuniões antigas sem `segments`).
/// - `extra_context`: texto livre sobre a reunião/projeto (antes era `whisper_prompt`).
/// - `vocabulary`: termos próprios/siglas que o transcritor pode ter grafado errado
///   (antes era `whisper_glossary`). O LLM usa a grafia correta no resumo.
/// - `focus`: tópico/parte específica para enfatizar — outros assuntos ficam sucintos.
#[allow(clippy::too_many_arguments)]
pub async fn generate_summary(
    transcript: &str,
    segments: Option<&[TranscriptSegment]>,
    api_key: &str,
    model: &str,
    meeting_type: &MeetingType,
    endpoint: &str,
    extra_context: &str,
    vocabulary: &str,
    focus: &str,
) -> Result<MeetingSummary> {
    generate_summary_ex(
        transcript, segments, api_key, model, meeting_type, endpoint, extra_context, vocabulary, focus,
        &SummaryExtras::default(),
    )
    .await
}

/// Como `generate_summary`, com modelo de resumo do usuário, momentos marcados e fotos.
#[allow(clippy::too_many_arguments)]
pub async fn generate_summary_ex(
    transcript: &str,
    segments: Option<&[TranscriptSegment]>,
    api_key: &str,
    model: &str,
    meeting_type: &MeetingType,
    endpoint: &str,
    extra_context: &str,
    vocabulary: &str,
    focus: &str,
    extras: &SummaryExtras,
) -> Result<MeetingSummary> {
    if transcript.trim().len() < 50 {
        return Ok(MeetingSummary {
            summary: "Transcrição muito curta para gerar um resumo significativo.".to_string(),
            ..Default::default()
        });
    }

    let mut system = match &extras.template {
        Some((name, instructions)) => custom_template_prompt(name, instructions),
        None => summary_system_prompt(meeting_type),
    };

    // Explica os rótulos só quando vamos usá-los, pra não confundir o modelo
    // quando o transcript não tem marcação.
    let rendered = segments
        .filter(|s| !s.is_empty())
        .map(render_with_speakers)
        .filter(|s| !s.is_empty());
    let transcript_for_prompt: String = match &rendered {
        Some(s) => {
            system.push_str(
                "\n\nA transcrição abaixo está marcada com rótulos de falante:\n\
                - `[Eu]` = quem está usando o app (áudio do microfone)\n\
                - `[Nome]` = participante identificado; `[Outros]` = demais participantes não identificados\n\
                Use os rótulos para atribuir decisões, perguntas e ações à pessoa certa."
            );
            s.clone()
        }
        None => transcript.to_string(),
    };

    let ctx = extra_context.trim();
    if !ctx.is_empty() {
        system.push_str("\n\nContexto adicional fornecido pelo usuário (use para enquadrar o resumo):\n");
        system.push_str(ctx);
    }
    let combined_vocab = if extras.vocabulary.is_empty() {
        vocabulary.trim().to_string()
    } else {
        format!("{}, {}", extras.vocabulary.join(", "), vocabulary.trim())
    };
    let vocab = combined_vocab.trim().trim_end_matches(',');
    if !vocab.is_empty() {
        system.push_str("\n\nVocabulário (termos próprios, siglas e nomes que o transcritor pode ter grafado errado — use a grafia correta no resumo):\n");
        system.push_str(vocab);
    }
    let focus_trimmed = focus.trim();
    if !focus_trimmed.is_empty() {
        system.push_str(
            "\n\nPRIORIDADE DO USUÁRIO: dê ênfase substancial e detalhada ao seguinte \
            tópico/parte da reunião — esta é a parte que o usuário mais quer ver no resumo:\n"
        );
        system.push_str(focus_trimmed);
        system.push_str(
            "\n\nOs demais assuntos da reunião devem ser tratados de forma sucinta \
            (uma a duas frases cada), mas não omita decisões ou ações importantes."
        );
    }

    if !extras.highlights.is_empty() {
        system.push_str(
            "\n\nMOMENTOS MARCADOS: durante a reunião o usuário marcou os trechos abaixo como importantes. \
            Dê a eles destaque e detalhe no resumo:\n",
        );
        system.push_str(&extras.highlights.join("\n"));
    }
    system.push_str(&extras.memory);
    if !extras.images.is_empty() {
        system.push_str(
            "\n\nFOTOS: junto da transcrição vêm fotos tiradas na reunião (slides, quadro, documentos). \
            Use o conteúdo delas (números, nomes, tabelas) para completar o resumo.",
        );
    }

    let user = format!(
        "Analise a transcrição abaixo e gere o resumo JSON:\n\n---\n{transcript_for_prompt}\n---"
    );

    let content = call_gpt_inner(&system, &user, api_key, model, 3000, true, endpoint, &extras.images).await?;

    let mut summary: MeetingSummary =
        serde_json::from_str(&content)
            .context(format!("Falha ao parsear resumo JSON: {content}"))?;

    // followup_email é gerado separadamente (Feature 9)
    summary.followup_email = None;

    Ok(summary)
}

// ─── Ações / próximos passos (rascunho para o JGRC) ─────────────────────────

/// Próximo passo combinado na reunião. Vira tarefa no rascunho do JGRC.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ActionItem {
    pub title: String,
    #[serde(default)]
    pub owner: Option<String>,
    /// AAAA-MM-DD, só quando um prazo foi dito
    #[serde(default)]
    pub due: Option<String>,
}

/// Extrai os próximos passos combinados (quem faz o quê, até quando).
pub async fn extract_actions(
    transcript: &str,
    segments: Option<&[TranscriptSegment]>,
    summary: &str,
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<Vec<ActionItem>> {
    if transcript.trim().len() < 50 {
        return Ok(Vec::new());
    }

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let system = format!(
        r#"Você extrai os próximos passos combinados numa reunião de trabalho de uma gestora de investimentos.
Data de hoje: {today}.

Responda em JSON com EXATAMENTE este formato:
{{"actions": [{{"title": "...", "owner": "nome ou null", "due": "AAAA-MM-DD ou null"}}]}}

Regras:
- Só ações concretas combinadas (enviar material, agendar reunião, responder DDQ, mandar proposta...), não temas discutidos.
- "title": curto, no infinitivo, em português do Brasil (ex: "Enviar histórico de rentabilidade do fundo").
- "owner": quem ficou responsável, se foi dito. Na transcrição, [Eu] é o usuário do app e [Outros] são os demais participantes. Se não foi dito, null.
- "due": só se um prazo foi mencionado; converta para data a partir de hoje (ex: "sexta" → próxima sexta). Senão, null.
- No máximo 10 ações. Se não houver nenhuma, responda {{"actions": []}}."#
    );

    let body = segments
        .filter(|s| !s.is_empty())
        .map(render_with_speakers)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| transcript.to_string());
    let user = format!("Resumo da reunião:\n{summary}\n\nTranscrição:\n---\n{body}\n---");

    let content = call_gpt(&system, &user, api_key, model, 1200, endpoint).await?;

    #[derive(Deserialize)]
    struct ActionsResp {
        #[serde(default)]
        actions: Vec<ActionItem>,
    }
    let resp: ActionsResp =
        serde_json::from_str(&content).context(format!("Falha ao parsear ações JSON: {content}"))?;
    Ok(resp.actions.into_iter().filter(|a| !a.title.trim().is_empty()).take(10).collect())
}

// ─── Feature 9: E-mail de follow-up ──────────────────────────────────────────

/// Gera um rascunho de e-mail de follow-up baseado no resumo da reunião.
pub async fn generate_followup_email(
    transcript: &str,
    summary: &MeetingSummary,
    api_key: &str,
    model: &str,
    endpoint: &str,
    memory: &str,
) -> Result<String> {
    let system = format!("{}{memory}", r#"Você é um assistente especializado em comunicação profissional.
Gere um e-mail de follow-up em português do Brasil, profissional e conciso.

Responda em JSON com este formato:
{
  "email": "texto completo do e-mail incluindo Assunto, saudação, corpo e assinatura"
}

O e-mail deve:
- Ter um assunto claro na primeira linha (ex: "Assunto: Reunião – Próximos Passos")
- Ser profissional e amigável
- Listar as decisões tomadas de forma clara
- Listar as tarefas com responsáveis
- Terminar com próximos passos ou call-to-action"#);

    let user = format!(
        "Resumo da reunião:\n{}\n\nGere o e-mail de follow-up.",
        summary.summary
    );

    let content = call_gpt(&system, &user, api_key, model, 1000, endpoint).await?;

    #[derive(Deserialize)]
    struct EmailResp {
        email: String,
    }

    let resp: EmailResp =
        serde_json::from_str(&content)
            .context(format!("Falha ao parsear e-mail JSON: {content}"))?;

    Ok(resp.email)
}

// ─── Feature 10: Diarização via IA ───────────────────────────────────────────

/// Analisa a transcrição e identifica os turnos de fala dos participantes.
/// Usa GPT para inferir mudanças de falante com base no contexto textual
/// (sem análise de áudio — pseudo-diarização por linguagem natural).
pub async fn diarize_transcript(
    transcript: &str,
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<Vec<SpeakerSegment>> {
    if transcript.trim().len() < 30 {
        return Ok(Vec::new());
    }

    let system = r#"Você é um especialista em análise de conversas.
Analise a transcrição e identifique os diferentes falantes, dividindo o texto em turnos de fala.

Use nomes reais se mencionados na transcrição. Caso contrário, use "Participante A", "Participante B", etc.

Responda em JSON com este formato:
{
  "segments": [
    { "speaker": "Nome ou Participante A", "text": "trecho de fala", "index": 0 },
    { "speaker": "Nome ou Participante B", "text": "trecho de fala", "index": 1 }
  ]
}

Regras:
- Agrupe falas consecutivas do mesmo participante
- Identifique mudanças de interlocutor por marcadores contextuais (perguntas, respostas, mudanças de tema)
- Máximo de 6 participantes diferentes
- Responda SEMPRE em português do Brasil"#;

    let user = format!(
        "Identifique os falantes nesta transcrição:\n\n---\n{transcript}\n---"
    );

    let content = call_gpt(system, &user, api_key, model, 3000, endpoint).await?;

    #[derive(Deserialize)]
    struct DiarizationResp {
        segments: Vec<SpeakerSegment>,
    }

    let resp: DiarizationResp =
        serde_json::from_str(&content)
            .context(format!("Falha ao parsear diarização JSON: {content}"))?;

    Ok(resp.segments)
}

// ─── Feature 29: Perguntas à transcrição ─────────────────────────────────────
// (ask_meeting / answer_across_meetings / search_terms, acima)

/// Transcrição com hora e falante, uma linha por fala ("[mm:ss] Nome: texto"), juntando
/// trechos seguidos do mesmo falante.
pub fn render_timed(segments: &[TranscriptSegment]) -> String {
    let mut out = String::new();
    let mut last_label = String::new();
    for s in segments {
        let text = s.text.trim();
        if text.is_empty() {
            continue;
        }
        let label = speaker_label(s);
        if label == last_label {
            out.push(' ');
            out.push_str(text);
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            let secs = s.timestamp_ms / 1000;
            out.push_str(&format!("[{:02}:{:02}] {}: {}", secs / 60, secs % 60, label.trim_matches(['[', ']']), text));
            last_label = label;
        }
    }
    out
}

/// Pergunta sobre uma reunião (salva ou ao vivo), com falantes, horários e memória.
pub async fn ask_meeting(
    question: &str,
    transcript: &str,
    memory: &str,
    live: bool,
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<String> {
    let when = if live {
        "A reunião ESTÁ ACONTECENDO agora; a transcrição vai até este momento. Respostas curtas (o usuário \
        está em call): 1 a 4 linhas, direto ao ponto."
    } else {
        "A reunião já terminou."
    };
    let system = format!(
        "Você responde perguntas sobre a transcrição de uma reunião de uma gestora de fundos (JGP).\n\
        {when}\n\
        Cada linha da transcrição começa com [mm:ss] e o falante ('Eu' = o usuário do app).\n\
        Baseie-se só na transcrição. Cite o horário entre colchetes, como [12:34], quando apontar o que \
        alguém disse. Se não estiver na transcrição, diga claramente. Responda em português do Brasil.{memory}"
    );
    let user = format!("Transcrição:\n---\n{transcript}\n---\n\nPergunta: {question}");
    call_gpt_text(&system, &user, api_key, model, if live { 400 } else { 1200 }, endpoint).await
}

/// Termos de busca (com sinônimos e variações) para achar reuniões sobre a pergunta.
pub async fn search_terms(question: &str, api_key: &str, model: &str, endpoint: &str) -> Result<Vec<String>> {
    let system = "Extraia termos de busca para localizar, em transcrições de reuniões em português, os trechos \
        que respondem à pergunta. Inclua nomes próprios (clientes, pessoas, fundos, gestoras), variações e \
        sinônimos prováveis (ex.: 'resgate' → 'resgatar', 'sair do fundo'). Palavras ou expressões curtas, \
        sem palavras genéricas como 'reunião' ou 'cliente'. Responda em JSON: {\"terms\": [\"...\"]} (até 12).";
    let content = call_gpt(system, question, api_key, model, 200, endpoint).await?;
    #[derive(Deserialize)]
    struct Terms {
        #[serde(default)]
        terms: Vec<String>,
    }
    let parsed: Terms = serde_json::from_str(&content).unwrap_or(Terms { terms: Vec::new() });
    Ok(parsed.terms.into_iter().map(|t| t.trim().to_string()).filter(|t| t.chars().count() >= 2).collect())
}

/// Responde com base em trechos de várias reuniões, citando as fontes como [n].
pub async fn answer_across_meetings(
    question: &str,
    sources_block: &str,
    memory: &str,
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<String> {
    let system = format!(
        "Você responde perguntas sobre o histórico de reuniões de um profissional de Relações com \
        Investidores de uma gestora de fundos (JGP). Abaixo vêm trechos numerados [1], [2]... de várias \
        reuniões, com título, data e o que foi dito ('Eu' = o usuário).\n\
        Regras:\n\
        - Use só os trechos. Se não bastarem, diga o que falta.\n\
        - Cite a fonte de cada afirmação com o número entre colchetes, ex.: [3] ou [1][4].\n\
        - Seja objetivo; use lista quando houver vários itens. Datas no formato dd/mm/aaaa.\n\
        - Responda em português do Brasil.{memory}"
    );
    let user = format!("Trechos:\n{sources_block}\n\nPergunta: {question}");
    call_gpt_text(&system, &user, api_key, model, 1500, endpoint).await
}

/// Fatos duradouros sugeridos a partir do resumo de uma reunião: (assunto, fato).
pub async fn extract_memory_facts(
    title: &str,
    client: &str,
    summary: &str,
    known: &[String],
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<Vec<(String, String)>> {
    let system = "Você mantém a memória de longo prazo de um profissional de Relações com Investidores de uma \
        gestora (JGP). Do resumo da reunião, extraia só FATOS DURADOUROS que continuarão úteis em reuniões \
        futuras: quem decide e como é o processo de decisão do cliente, restrições e preferências de \
        investimento, mandato, perfil de risco, preferências de comunicação, relações entre pessoas, \
        fundos que o cliente tem ou recusou e por quê. NÃO inclua eventos pontuais, próximos passos, \
        datas de reunião ou o que já está na lista de fatos conhecidos. Cada fato: uma frase curta e \
        autossuficiente. 'subject' = cliente/pessoa/fundo a que se refere (vazio se for geral). \
        Responda em JSON: {\"facts\": [{\"subject\": \"...\", \"text\": \"...\"}]} — no máximo 5; lista vazia \
        se não houver nada duradouro.";
    let user = format!(
        "Reunião: {title}\nCliente: {client}\n\nFatos já conhecidos:\n{}\n\nResumo:\n{summary}",
        if known.is_empty() { "(nenhum)".to_string() } else { known.join("\n") }
    );
    let content = call_gpt(system, &user, api_key, model, 600, endpoint).await?;
    #[derive(Deserialize)]
    struct Fact {
        #[serde(default)]
        subject: String,
        #[serde(default)]
        text: String,
    }
    #[derive(Deserialize)]
    struct Facts {
        #[serde(default)]
        facts: Vec<Fact>,
    }
    let parsed: Facts = serde_json::from_str(&content).context(format!("Memória: JSON inválido: {content}"))?;
    Ok(parsed.facts.into_iter().map(|f| (f.subject, f.text)).collect())
}

/// One-pager visual da reunião (mapa): JSON livre, renderizado pelo front.
pub async fn generate_visual(
    title: &str,
    transcript: &str,
    summary: &str,
    memory: &str,
    api_key: &str,
    model: &str,
    endpoint: &str,
) -> Result<serde_json::Value> {
    let system = format!(
        "Monte um one-pager visual de uma reunião de uma gestora de fundos (JGP), para o gestor bater o olho. \
        Responda em JSON exatamente neste formato:\n\
        {{\"headline\": \"uma frase com o essencial\",\n\
          \"client\": \"cliente/empresa (ou vazio)\",\n\
          \"interest\": 1-5 (interesse do cliente em investir/avançar; 0 se não se aplica),\n\
          \"interest_label\": \"por que essa nota, em poucas palavras\",\n\
          \"topics\": [{{\"title\": \"tema\", \"points\": [\"ponto curto\", ...]}}],  (3 a 6 temas, até 4 pontos cada)\n\
          \"numbers\": [{{\"label\": \"o quê\", \"value\": \"valor citado\"}}],  (valores, prazos, % citados; pode ser vazio)\n\
          \"objections\": [\"objeção curta\"],\n\
          \"next_steps\": [{{\"who\": \"quem\", \"what\": \"o quê\", \"when\": \"prazo ou vazio\"}}]}}\n\
        Frases curtas, sem enrolação, em português do Brasil.{memory}"
    );
    let user = format!("Reunião: {title}\n\nResumo:\n{summary}\n\nTranscrição:\n---\n{transcript}\n---");
    let content = call_gpt(&system, &user, api_key, model, 1500, endpoint).await?;
    serde_json::from_str(&content).context(format!("Mapa: JSON inválido: {content}"))
}

// ─── Utilitários ──────────────────────────────────────────────────────────────

pub fn default_model() -> &'static str {
    "gpt-4o-mini"
}
