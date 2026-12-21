//! What a Pra você thread row waits on you for (web application/threadInbox.ts `waitAsk`/`inboxAsk` and
//! ThreadInbox.svelte `askView`): the most urgent of the thread's waits, said as a reason in the row's preview place
//! ("Ana pede algo a você", "Seu agent pergunta", "Pronta pra fechar"…), with what is asked and the next action in
//! its tooltip. No priority pill (decocms/chat#1355): the priority only picks which wait the row tells.

use crate::api::Wait;
use crate::i18n::{tr_in, trf_in};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskKind {
    /// b<msg>: your agent is stopped in the terminal.
    Blocked,
    /// a<msg>: your agent asks.
    Question,
    /// m<msg>: a message asks you.
    Ask,
    /// t<task>: your task is in review.
    Review,
    /// c<task>: a broadcast to do or acknowledge.
    Broadcast,
    /// e<thread>: your open thread stood still for 3 days.
    Stale,
    /// e<thread>: your open thread has all its tasks done.
    Close,
}

impl AskKind {
    /// web PRIORITY_RANK: high 0 (blocked, question), medium 1 (ask, review, broadcast), low 2 (close, stale).
    fn rank(self) -> u8 {
        match self {
            AskKind::Blocked | AskKind::Question => 0,
            AskKind::Ask | AskKind::Review | AskKind::Broadcast => 1,
            AskKind::Stale | AskKind::Close => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask<'a> {
    pub kind: AskKind,
    pub wait: &'a Wait,
    /// The request's words (empty for a thread or broadcast wait: the reason says it).
    pub text: String,
    /// The message that asks (m/a/b<id>): opening the row goes there.
    pub message: Option<i64>,
    /// How many other asks the thread has.
    pub more: usize,
}

/// web waitAsk's kind: by the ref's letter; an e<thread> wait only when it is urgent (ready to close, or stale); u
/// (unread only) and a quiet open thread ask nothing.
pub fn kind(w: &Wait) -> Option<AskKind> {
    Some(match w.r#ref.as_bytes().first()? {
        b'b' => AskKind::Blocked,
        b'a' => AskKind::Question,
        b'm' => AskKind::Ask,
        b't' => AskKind::Review,
        b'c' => AskKind::Broadcast,
        _ => {
            let t = crate::inbox::thread_wait(w)?;
            if t.stale {
                AskKind::Stale
            } else if t.ready {
                AskKind::Close
            } else {
                return None;
            }
        }
    })
}

/// An agent's opener before its question ("⏸ Seu agent espera você no terminal: …"): the reason says it already.
fn strip_agent_opener(text: &str) -> &str {
    let body = text.strip_prefix("Seu ").or_else(|| text.strip_prefix("Your "));
    let Some(body) = body.and_then(|b| b.strip_prefix("agent").or_else(|| b.strip_prefix("Claude"))) else { return text };
    match body.char_indices().take(61).find(|(_, c)| *c == ':') {
        Some((i, _)) => body[i + 1..].trim_start(),
        None => text,
    }
}

/// web inboxAsk: the most urgent ask among the thread's waits (then the newest), with how many more there are.
pub fn inbox_ask<'a>(waits: impl IntoIterator<Item = &'a Wait>) -> Option<Ask<'a>> {
    let mut asks: Vec<(AskKind, &Wait)> = waits.into_iter().filter_map(|w| kind(w).map(|k| (k, w))).collect();
    asks.sort_by(|a, b| a.0.rank().cmp(&b.0.rank()).then(b.1.ts.cmp(&a.1.ts)));
    let more = asks.len().saturating_sub(1);
    let (kind, wait) = asks.into_iter().next()?;
    let text = match kind {
        AskKind::Close | AskKind::Stale | AskKind::Broadcast => String::new(),
        _ => strip_agent_opener(&crate::inbox::preview(&wait.text).split_whitespace().collect::<Vec<_>>().join(" ")).to_string(),
    };
    let message = match kind {
        AskKind::Blocked | AskKind::Question | AskKind::Ask => wait.r#ref[1..].parse::<i64>().ok().filter(|id| *id > 0),
        _ => None,
    };
    Some(Ask { kind, wait, text, message, more })
}

/// Who asks, by name (web `asker`): an ask's or a broadcast's author, never the agent.
fn asker(a: &Ask) -> Option<String> {
    if !matches!(a.kind, AskKind::Ask | AskKind::Broadcast) || a.wait.author.is_empty() || a.wait.author == "ai" {
        return None;
    }
    Some(a.wait.author_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| a.wait.author.split('@').next().unwrap_or("").to_string()))
}

/// web askView: (reason, next action with "e mais N").
pub fn view(a: &Ask, en: bool) -> (String, String) {
    let who = asker(a);
    let (reason, next) = match a.kind {
        AskKind::Blocked => (tr_in(en, "Seu agent está parado no terminal").to_string(), tr_in(en, "Responder ao agent no terminal").to_string()),
        AskKind::Question => (tr_in(en, "Seu agent pergunta").to_string(), tr_in(en, "Responder ao agent").to_string()),
        AskKind::Ask => match &who {
            Some(n) => (trf_in(en, "{name} pede algo a você", &[("name", n)]), trf_in(en, "Responder a {name}", &[("name", n)])),
            None => (tr_in(en, "Pedem algo a você").to_string(), tr_in(en, "Responder").to_string()),
        },
        AskKind::Review => (tr_in(en, "Sua tarefa está em revisão").to_string(), tr_in(en, "Revisar a tarefa").to_string()),
        AskKind::Broadcast => {
            let reason = crate::broadcast::wait_label(a.wait, en).unwrap_or_default();
            let ack = crate::broadcast::wait(a.wait).is_some_and(|(m, _)| m == crate::broadcast::Mode::Ack);
            (reason, tr_in(en, if ack { "Marcar como ciente" } else { "Marcar como feito" }).to_string())
        }
        AskKind::Stale => (tr_in(en, "Parada há 3 dias").to_string(), tr_in(en, "Decidir o próximo passo").to_string()),
        AskKind::Close => (tr_in(en, "Pronta pra fechar").to_string(), tr_in(en, "Marcar como feita").to_string()),
    };
    let next = if a.more > 0 { format!("{next} · {}", trf_in(en, "e mais {n}", &[("n", &a.more.to_string())])) } else { next };
    (reason, next)
}

/// web ThreadInbox `tip`: the title, the reason, “the request”, "Próxima ação: …", one per line.
pub fn tip(title: &str, a: &Ask, en: bool) -> String {
    let (reason, next) = view(a, en);
    let mut lines = vec![title.to_string(), reason];
    if !a.text.is_empty() {
        lines.push(format!("“{}”", a.text));
    }
    lines.push(format!("{}: {next}", tr_in(en, "Próxima ação")));
    lines.join("\n")
}

/// web inboxDismissSeenId: the asking message, else (no draft) the last message, else 0.
pub fn dismiss_seen(ask: Option<&Ask>, draft: bool, last: Option<i64>) -> i64 {
    match ask {
        Some(a) => a.message.unwrap_or(0),
        None if draft => 0,
        None => last.unwrap_or(0),
    }
}

