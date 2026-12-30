//! The snackbar: connection and background errors in the catalogue's words (chat-ux `guia-texto-de-erro.md`, the
//! warnings standard: web = desktop). One at a time (the newest replaces the one on screen), at most one button.
//!
//! - The connection down (the live socket, or /api/me failing for a while): after `CONN_DELAY` it says "Sem conexão.
//!   Reconectando…" with "Tentar de novo" (reconnect now) and stays until it is back; then "Conectado." for `BACK`.
//! - A card's or a permission's answer that did not go: "Resposta não enviada." for `ACTION`, "Tentar de novo" sends
//!   that same answer again (the same client_id: never twice in the room).
//! - Too many calls (429): "Muitas tentativas. Aguarde um pouco." for `RATE`, no button.
//! - A refusal the room gives for a known reason (`REFUSALS`: "Você só pode apagar…"): its own sentence for `ACTION`,
//!   with no button (the room would refuse it again).
//! - Anything else that failed in the background: the action that failed, "Não deu para <ação>." (`App::warn`'s
//!   `action`, a key below in `ACTIONS` or the caller's own), for `ACTION`, with "Tentar de novo" when it can go again.
//!
//! This file is the app's one error translator (chat-ux warnings pass 2, rule 3): `failure_text` turns a raw error
//! into the catalogue's words (the 429's line, a known refusal's sentence, else the action that failed). The server's
//! or the exception's own words never reach the screen (`sala: …`, `429`, `os error 2`): they go to the log
//! (`App::warn`, `log`). The look is the web's call toast (web/features/call/CallStage.svelte `data-call-toast`): 40 high, at
//! most 420 wide, padding 6 / 6 / 6 / 14, gap 10, rounded-xl (12), bg foreground, text background, shadow-lg, a 16 px
//! icon (wifi-off for the connection, info-circle for the rest), 14 px / 500 on one line, the button rounded-full
//! bg muted text foreground 13 px / 500, then the ✕ (28). It sits 16 px over the composer, centred on it, over the
//! conversation (the window's foot when there is no composer).
//!
//! It is also the one place for the app's other notices (chat-ux warnings pass 2: one notice at a time): a line of
//! our own (`Kind::Note`: "Copiado", a file too big, "Aguarde os anexos.", 4 s, no button; what the room menu's pill
//! and the red line under the composer said before) and an undo (`Kind::Undo`: "Thread deletada", "Pasta excluída",
//! with "Desfazer", for thread_actions.rs `UNDO`).

use std::time::{Duration, Instant};

use egui::{Color32, Context, Id, Order, Rect, Sense, Vec2, pos2, vec2};

use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;

/// How long the connection is down before the chip says "Reconectando…".
pub const CONN_DELAY: Duration = Duration::from_secs(2);
/// How long it is down before the chip says "Sem conexão · Tentar de novo".
pub const OFFLINE_AFTER: Duration = Duration::from_secs(15);
/// "Conectado" after the connection came back (only after "Sem conexão").
pub const BACK: Duration = Duration::from_secs(2);
/// An answer or a background action that failed.
pub const ACTION: Duration = Duration::from_secs(8);
/// Too many calls.
pub const RATE: Duration = Duration::from_secs(4);

/// The snackbar's catalogue lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// "Resposta não enviada." (a card's answer says it inline now, main.rs `answer_line`; kept for the reason map)
    Answer,
    /// "Muitas tentativas. Aguarde um pouco."
    Rate,
    /// "Não deu para <ação>.": the action is the snack's `text`.
    Generic,
    /// A line of our own (`Snack::note`), no button.
    Note,
    /// A done thing that can be undone (`Snack::note`), with "Desfazer".
    Undo,
}

impl Kind {
    /// Its words (pt / en through i18n.rs).
    pub fn text(self) -> &'static str {
        self.text_in(crate::i18n::english())
    }

    /// `text` in a language picked by the caller (tests).
    pub fn text_in(self, en: bool) -> &'static str {
        let t = |pt| crate::i18n::tr_in(en, pt);
        match self {
            Kind::Answer => t("Resposta não enviada."),
            Kind::Rate => t("Muitas tentativas. Aguarde um pouco."),
            // the caller names the action (`Snack::text`); this is only the line with none
            Kind::Generic => t("Não deu para concluir a ação."),
            Kind::Note | Kind::Undo => "",
        }
    }

    /// How long it stays.
    pub fn life(self) -> Option<Duration> {
        match self {
            Kind::Answer | Kind::Generic => Some(ACTION),
            Kind::Rate | Kind::Note => Some(RATE),
            Kind::Undo => Some(crate::thread_actions::UNDO),
        }
    }
}

/// Why something failed, read from its raw error (never shown).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// It never left, or the network failed under it.
    Offline,
    /// The server said too many calls (429).
    Rate,
    /// Anything else (a refusal, a server error, an app that did not open).
    Other,
}

/// The raw error's reason: "offline" (live.rs, outbox codes), reqwest's and the socket's network failures, the 429.
pub fn reason(raw: &str) -> Reason {
    const NET: &[&str] = &[
        "error sending request",
        "timed out",
        "dns error",
        "failed to lookup address",
        "connection refused",
        "connection reset",
        "tcp connect error",
        "network is unreachable",
        "io error",
    ];
    let low = raw.trim().to_lowercase();
    if low.contains("429") || low.contains("too many") || low.contains("rate limit") || raw.contains(crate::person::RATE_LIMITED) {
        Reason::Rate
    } else if matches!(low.as_str(), "offline" | "disconnected" | "network") || low.starts_with("offline:") || NET.iter().any(|n| low.contains(n)) {
        Reason::Offline
    } else {
        Reason::Other
    }
}

/// What a failure shows: an answer's (a card, a permission) is "Resposta não enviada." unless it was the 429; anything
/// else is the action that failed ("Não deu para <ação>."), or nothing when the connection is down now (`conn_down`):
/// the status chip says that already.
pub fn kind_of(raw: &str, answer: bool, conn_down: bool) -> Option<Kind> {
    match (reason(raw), answer) {
        (Reason::Rate, _) => Some(Kind::Rate),
        (_, true) => Some(Kind::Answer),
        (Reason::Offline, false) if conn_down => None,
        _ => Some(Kind::Generic),
    }
}

/// The connection's status chip (ds.aviso): a quiet pill over the composer, never on the snackbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// Down for `CONN_DELAY`: "Reconectando…", the icon pulsing.
    Reconnecting,
    /// Down for `OFFLINE_AFTER`: "Sem conexão · Tentar de novo".
    Offline,
    /// Back after "Sem conexão": "Conectado" for `BACK`.
    Connected,
}

impl Chip {
    /// Its label (a state: no period), translated.
    pub fn text(self) -> &'static str {
        tr(match self {
            Chip::Reconnecting => "Reconectando…",
            Chip::Offline => "Sem conexão",
            Chip::Connected => "Conectado",
        })
    }
}

/// The room's known refusals, each in the person's words (chat-ux `guia-texto-de-erro.md` "Recusas do servidor", the
/// web's `features/snackbar/refusals.ts`): the server's text as a lower-case prefix (it may add detail after it), and
/// one short sentence (an i18n.rs key). The server's text itself is never shown. A reason not here says the action that
/// failed ("Não deu para <ação>.").
/// From decocms/chat: `Refused` in src/book.ts, `changeMessage`, `react`, `pinAdd`, shared/dm.ts, shared/roomArchive.ts
/// and the content API's FORBIDDEN.
pub const REFUSALS: &[(&str, &str)] = &[
    ("this room is archived", "Esta sala está arquivada."),
    ("this conversation is receive-only", "Esta conversa só recebe mensagens."),
    ("not a member of this room", "Você não tem acesso a esta sala."),
    ("forbidden", "Você não tem acesso a esta sala."),
    ("unknown thread", "Esta thread não existe mais."),
    ("unknown epic", "Esta thread não existe mais."),
    ("thread_killed", "Esta thread não existe mais."),
    ("empty message: to remove it", "Para tirar o texto, apague a mensagem."),
    ("empty message", "A mensagem está vazia."),
    ("blocked:", "Segredos não entram na sala."),
    ("you can delete only", "Você só pode apagar suas mensagens e as dos seus agents."),
    ("only its author can edit", "Você só pode editar suas próprias mensagens."),
    ("no such message", "Essa mensagem não existe mais."),
    ("this message was deleted", "Essa mensagem não existe mais."),
    ("unknown message", "Essa mensagem não existe mais."),
    ("a thread started from this message", "Apague antes a thread desta mensagem."),
    ("this message already has a thread", "Esta mensagem já tem uma thread."),
    ("other people wrote in this thread", "Só dá para apagar uma thread só com mensagens suas."),
    ("only the person who started this thread (or whose message or agent did) can kill", "Só quem abriu a thread pode matá-la."),
    ("only the person who started this thread (or whose message or agent did) can bring", "Só quem abriu a thread pode trazê-la de volta."),
    ("a dm keeps its name", "Uma DM não muda de nome."),
    ("a dm has no epics", "Uma DM não tem threads."),
    ("too many different reactions", "Esta mensagem já tem reações demais."),
    ("20 pins max", "Já são 20 fixados, o máximo."),
    ("not a valid url", "Use um link http ou https válido."),
    ("only http(s) links", "Use um link http ou https válido."),
    ("not your open question", "Essa pergunta já foi fechada."),
    ("only the room owner sees a message's history", "Só o dono da sala vê o histórico."),
    ("suggestion changed", "A sugestão mudou."),
    // a reminder's schedule (src/book.ts `nextFire`)
    ("runs too often", "O lembrete pode rodar no máximo a cada 30 minutos."),
    ("that schedule never runs", "Esse horário nunca acontece."),
    ("unknown timezone", "Fuso horário desconhecido."),
];

/// The known refusal's sentence (pt, an i18n.rs key: `tr` it), or None. A "sala: " or "room read: " the app put in
/// front of the server's text is looked past.
pub fn refusal_text(raw: &str) -> Option<&'static str> {
    let low = raw.trim().to_lowercase();
    let low = ["sala: ", "room read: ", "app: "].iter().find_map(|p| low.strip_prefix(p)).unwrap_or(&low);
    REFUSALS.iter().find(|(server, _)| low.starts_with(server)).map(|(_, copy)| *copy)
}

/// The error translator: a raw error (the server's, the network's, an exception's) in the catalogue's words, for any
/// place on screen (the snackbar, a dialog, the sidebar, the edit box): "Muitas tentativas.", a known refusal's
/// sentence, else `fallback`, the action that failed ("Não deu para <ação>.", an i18n.rs key). Never the raw text
/// (that goes to the log: `log`). Translated.
pub fn failure_text(raw: &str, fallback: &'static str) -> &'static str {
    if reason(raw) == Reason::Rate {
        return Kind::Rate.text();
    }
    tr(refusal_text(raw).unwrap_or(fallback))
}

/// `failure_text`, the raw words to the log first (`what`: where it failed). For a failure that comes once (not a
/// status drawn every frame).
pub fn log_text(what: &str, raw: &str, fallback: &'static str) -> &'static str {
    eprintln!("{what}: {raw}");
    failure_text(raw, fallback)
}

/// "Não deu para <ação>." for a room command that failed, by its method (`t`). Unknown methods: saving the change.
pub fn action_of(method: &str) -> &'static str {
    match method {
        "msg" => "Não deu para enviar a mensagem.",
        "msg.edit" => "Não deu para salvar a edição.",
        "msg.delete" => "Não deu para apagar a mensagem.",
        "react" => "Não deu para reagir.",
        "pin.add" => "Não deu para fixar a mensagem.",
        "pin.del" => "Não deu para desafixar.",
        "epic" => "Não deu para criar a thread.",
        "epic.del" => "Não deu para apagar a thread.",
        "epic.kill" => "Não deu para deletar a thread.",
        "epic.restore" => "Não deu para desfazer.",
        "epic.rename" => "Não deu para renomear a thread.",
        "epic.status" | "epic.done" => "Não deu para mudar o status da thread.",
        "task.toggle" | "task.status" => "Não deu para marcar a tarefa.",
        "task.add" => "Não deu para criar a tarefa.",
        "task.rename" => "Não deu para renomear a tarefa.",
        "task.assign" => "Não deu para atribuir a tarefa.",
        "task.del" => "Não deu para apagar a tarefa.",
        "vote" => "Não deu para votar.",
        "poll.close" => "Não deu para encerrar a votação.",
        "poll.create" => "Não deu para criar a votação.",
        "doc" | "doc.version" => "Não deu para salvar o doc.",
        "doc.get" | "doc.versions" | "files.get" | "older" | "thread.open" | "msg.history" | "read" => "Não deu para carregar.",
        "ask.dismiss" => "Não deu para fechar a pergunta.",
        "suggestion" => "Não deu para responder à sugestão.",
        "title" => "Não deu para renomear a sala.",
        "reminder.enable" | "reminder.delete" => "Não deu para salvar o lembrete.",
        "decision.del" => "Não deu para apagar a decisão.",
        "call.transcript" | "call.consent" => "Não deu para salvar a call.",
        _ => "Não deu para salvar a mudança.",
    }
}

/// "Não deu para <ação>." for a write as the person (panels.rs `person_write`'s kind).
pub fn write_action(kind: &str) -> &'static str {
    match kind {
        "agent_avatar" => "Não deu para trocar a imagem.",
        "agent_remove" => "Não deu para remover o agent.",
        "agent_rename" => "Não deu para renomear o agent.",
        "persona" | "claude" | "delivery" => "Não deu para salvar o agent.",
        "approve_rule" => "Não deu para criar a regra.",
        "dm" => "Não deu para abrir a conversa.",
        "group" => "Não deu para criar o grupo.",
        "guide" => "Não deu para abrir o guia.",
        "inbox_thread_done" => "Não deu para marcar como feita.",
        "invite_answer" => "Não deu para responder ao convite.",
        "invite" | "land_invite" => "Não deu para enviar o convite.",
        "pin" => "Não deu para fixar.",
        "unpin" => "Não deu para desafixar.",
        "rail" | "rail_folder" => "Não deu para salvar a pasta.",
        "rail_read" | "room_read" | "thread_read" => "Não deu para marcar como lida.",
        "room_unread" | "thread_unread" => "Não deu para marcar como não lida.",
        "room" => "Não deu para criar a sala.",
        "room_icon" | "room_icon_off" => "Não deu para trocar o ícone.",
        "room_icon_ask" => "Não deu para mandar o pedido ao seu agent.",
        "room_made_icon" => "A sala foi criada sem ícone. Escolha um em Editar sala.",
        "room_tint" => "Não deu para trocar a cor.",
        "room_favorite" => "Não deu para favoritar a sala.",
        "room_agent_on" => "Não deu para ligar o agent.",
        "room_title" => "Não deu para renomear a sala.",
        "room_restore" => "Não deu para restaurar a sala.",
        "room_archive" => "Não deu para arquivar a sala.",
        "room_leave" => "Não deu para sair da sala.",
        "room_delete" => "Não deu para apagar a sala.",
        _ => "Não deu para salvar a mudança.",
    }
}

/// What "Tentar de novo" does.
#[derive(Clone, Debug, PartialEq)]
pub enum Retry {
    /// Connect again now (the socket and /api/me).
    Reconnect,
    /// Send this room command again (an answer: the same client_id).
    Command { room: String, cmd: serde_json::Value },
    /// "Desfazer": the folder just deleted comes back (`rail_ui.gone`), else the thread just killed.
    Undo,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snack {
    pub kind: Kind,
    /// A known refusal's sentence (`REFUSALS`, pt) in place of the kind's line.
    pub text: Option<&'static str>,
    /// A note's or an undo's words, translated already.
    pub note: Option<String>,
    pub icon: Icon,
    pub retry: Option<Retry>,
    pub at: Instant,
}

/// The one snackbar and the connection's timing (its chip).
#[derive(Default)]
pub struct Snackbar {
    pub shown: Option<Snack>,
    /// The connection is down since.
    down_since: Option<Instant>,
    /// "Sem conexão" showed in this outage: its return says "Conectado".
    offline_said: bool,
    /// The connection came back after "Sem conexão" (the chip's "Conectado" from then, for `BACK`).
    back_at: Option<Instant>,
}

impl Snackbar {
    /// Shows `kind` now, over whatever was there. A rate line never has a button.
    pub fn show(&mut self, kind: Kind, icon: Icon, retry: Option<Retry>, now: Instant) {
        let retry = if kind == Kind::Rate { None } else { retry };
        self.shown = Some(Snack { kind, text: None, note: None, icon, retry, at: now });
    }

    /// A line of our own (`Kind::Note`), or with "Desfazer" (`Kind::Undo`), over whatever was there.
    pub fn note(&mut self, text: String, undo: bool, now: Instant) {
        let kind = if undo { Kind::Undo } else { Kind::Note };
        self.shown = Some(Snack { kind, text: None, note: Some(text), icon: Icon::InfoCircle, retry: undo.then_some(Retry::Undo), at: now });
    }

    /// A failure's line (`kind_of`), always with info-circle; `action` ("Não deu para <ação>.") is the line of a
    /// background failure (not an answer's, not a known refusal's). Offline while the chip says so: nothing more.
    pub fn failure(&mut self, raw: &str, action: Option<&'static str>, answer: bool, retry: Option<Retry>, now: Instant) {
        let Some(kind) = kind_of(raw, answer, self.down_since.is_some()) else { return };
        // a known refusal says why, and has no "Tentar de novo": the room would refuse it again
        let known = (kind != Kind::Rate).then(|| refusal_text(raw)).flatten();
        self.show(kind, Icon::InfoCircle, if known.is_some() { None } else { retry }, now);
        if let Some(s) = self.shown.as_mut() {
            s.text = known.or(if kind == Kind::Generic { action } else { None });
        }
    }

    /// The connection's state this frame (the chip reads it: `chip`).
    pub fn connection(&mut self, down: bool, now: Instant) {
        if down {
            let since = *self.down_since.get_or_insert(now);
            self.back_at = None;
            if now.duration_since(since) >= OFFLINE_AFTER {
                self.offline_said = true;
            }
            return;
        }
        if self.down_since.take().is_some() && std::mem::take(&mut self.offline_said) {
            self.back_at = Some(now);
        }
    }

    /// The chip now: none for a blip under `CONN_DELAY`, nor after "Conectado"'s `BACK`.
    pub fn chip(&self, now: Instant) -> Option<Chip> {
        match (self.down_since, self.back_at) {
            (Some(since), _) => {
                let d = now.duration_since(since);
                if d >= OFFLINE_AFTER || self.offline_said {
                    Some(Chip::Offline)
                } else if d >= CONN_DELAY {
                    Some(Chip::Reconnecting)
                } else {
                    None
                }
            }
            (None, Some(at)) if now.duration_since(at) < BACK => Some(Chip::Connected),
            _ => None,
        }
    }

    /// Until the chip changes by itself (a repaint then).
    pub fn chip_left(&self, now: Instant) -> Option<Duration> {
        match (self.down_since, self.back_at) {
            (Some(since), _) => {
                let d = now.duration_since(since);
                [CONN_DELAY, OFFLINE_AFTER].into_iter().find(|t| *t > d).map(|t| t - d)
            }
            (None, Some(at)) => BACK.checked_sub(now.duration_since(at)),
            _ => None,
        }
    }

    /// The chip's "Tentar de novo": "Reconectando…" again from now, "Sem conexão" again only if this try fails too.
    pub fn reconnect(&mut self, now: Instant) {
        if self.down_since.is_some() {
            (self.down_since, self.offline_said) = (Some(now - CONN_DELAY), false);
        }
    }

    /// The line on screen now (a timed one that ran out goes); `hold` (a screenshot) keeps it.
    pub fn current(&mut self, now: Instant, hold: bool) -> Option<&Snack> {
        let over = self.shown.as_ref().is_some_and(|s| s.kind.life().is_some_and(|l| now.duration_since(s.at) >= l));
        if over && !hold {
            self.shown = None;
        }
        self.shown.as_ref()
    }

    /// Until the line on screen changes by itself (a repaint then).
    pub fn left(&self, now: Instant) -> Option<Duration> {
        let s = self.shown.as_ref()?;
        Some(s.kind.life()?.saturating_sub(now.duration_since(s.at)))
    }

    /// The ✕: it goes (the chip, if any, is back under it).
    pub fn close(&mut self) {
        self.shown = None;
    }

    /// "Tentar de novo" / "Desfazer": the line goes, and its retry.
    pub fn take_retry(&mut self) -> Option<Retry> {
        self.shown.take()?.retry
    }

    /// `DECO_SNACK_DEMO=conn|offline|back|rate|generic|undo`: that line or chip state, for screenshots.
    pub fn demo(&mut self, now: Instant) {
        let Ok(d) = std::env::var("DECO_SNACK_DEMO") else {
            return;
        };
        match d.as_str() {
            "conn" if self.down_since.is_none() => self.down_since = Some(now - CONN_DELAY),
            "offline" if self.down_since.is_none() => (self.down_since, self.offline_said) = (Some(now - OFFLINE_AFTER), true),
            "back" if self.back_at.is_none() => self.back_at = Some(now),
            "rate" if self.shown.is_none() => self.show(Kind::Rate, Icon::InfoCircle, None, now),
            "generic" if self.shown.is_none() => {
                self.show(Kind::Generic, Icon::InfoCircle, Some(Retry::Reconnect), now);
                if let Some(s) = self.shown.as_mut() {
                    s.text = Some("Não deu para mover a sala.");
                }
            }
            "undo" if self.shown.is_none() => self.note(tr("Thread deletada").into(), true, now),
            _ => {}
        }
    }
}

/// The geometry of the web's toast (CallStage.svelte, the standard's table).
pub const HEIGHT: f32 = 40.0;
pub const MAX_W: f32 = 420.0;
const PAD_L: f32 = 14.0;
const PAD_R: f32 = 6.0;
const GAP: f32 = 10.0;
const ICON: f32 = 16.0;
const CLOSE: f32 = 28.0;
const BUTTON_H: f32 = 28.0;
const BUTTON_PX: f32 = 12.0;
/// rounded-xl: 14 in the chat (ds.aviso, Raios).
const RADIUS: f32 = 14.0;
/// Over the composer's top.
const ABOVE: f32 = 16.0;

/// What the person did on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Retry,
    Close,
}

/// Where it sits: centred on the composer, `ABOVE` over its top; with no composer, 16 over the window's foot.
pub fn place(width: f32, composer: Option<Rect>, screen: Rect) -> Rect {
    let (cx, bottom) = match composer {
        Some(c) => (c.center().x, c.top() - ABOVE),
        None => (screen.center().x, screen.bottom() - ABOVE),
    };
    let rect = Rect::from_center_size(pos2(cx, bottom - HEIGHT / 2.0), vec2(width, HEIGHT));
    // inside the window, 16 from either side
    let dx = (screen.left() + 16.0 - rect.left()).max(0.0) - (rect.right() - (screen.right() - 16.0)).max(0.0);
    rect.translate(vec2(dx, 0.0))
}

/// Paints `s` and answers a click: (its rect, the retry button's, the click).
pub fn paint(ctx: &Context, s: &Snack, composer: Option<Rect>, p: &Palette) -> (Rect, Option<Rect>, Option<Click>) {
    let text_font = crate::ds::font(14.0, crate::ds::weight::MEDIUM);
    // Button sm secondary: text-sm medium (14, not a loose 13), secondary bg / hover / text
    let c = crate::ds::colors(ctx);
    let button_font = crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM);
    let word = if matches!(s.retry, Some(Retry::Undo)) { tr("Desfazer") } else { tr("Tentar de novo") };
    let label = s.retry.as_ref().map(|_| ctx.fonts_mut(|f| f.layout_no_wrap(word.into(), button_font.clone(), c.secondary_foreground)));
    let button_w = label.as_ref().map_or(0.0, |g| g.size().x + 2.0 * BUTTON_PX);
    // everything but the text, then the text in what is left of MAX_W (one line, cut with …)
    let fixed = PAD_L + ICON + GAP + if label.is_some() { GAP + button_w } else { 0.0 } + GAP + CLOSE + PAD_R;
    let screen = ctx.content_rect();
    let room = (MAX_W.min(screen.width() - 32.0) - fixed).max(40.0);
    let words = s.note.clone().unwrap_or_else(|| s.text.map_or_else(|| s.kind.text(), tr).to_string());
    let mut job = egui::text::LayoutJob::simple_singleline(words, text_font, p.background);
    job.wrap = egui::text::TextWrapping { max_width: room, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let text = ctx.fonts_mut(|f| f.layout_job(job));
    let rect = place(fixed + text.size().x, composer, screen);
    let mut x = rect.left() + PAD_L;
    let cy = rect.center().y;
    let retry_rect = label
        .as_ref()
        .map(|_| Rect::from_min_size(pos2(rect.right() - PAD_R - CLOSE - GAP - button_w, cy - BUTTON_H / 2.0), vec2(button_w, BUTTON_H)));
    let close_rect = Rect::from_center_size(pos2(rect.right() - PAD_R - CLOSE / 2.0, cy), Vec2::splat(CLOSE));
    let click = egui::Area::new(Id::new("snackbar"))
        .order(Order::Tooltip)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.allocate_exact_size(rect.size(), Sense::hover());
            let painter = ui.painter();
            painter.extend(crate::ds::elevation::outer(rect, RADIUS, &crate::ds::elevation::SHADOW_LG));
            painter.rect_filled(rect, RADIUS, p.foreground);
            icons::paint(painter, Rect::from_center_size(pos2(x + ICON / 2.0, cy), Vec2::splat(ICON)), s.icon, ICON, p.background);
            x += ICON + GAP;
            painter.galley(pos2(x, cy - text.size().y / 2.0), text.clone(), p.background);
            let mut click = None;
            if let (Some(b), Some(g)) = (retry_rect, label.clone()) {
                let r = ui.interact(b, Id::new("snackbar_retry"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                // variant secondary: bg secondary, hover secondary-hover
                let fill = if r.hovered() { c.secondary_hover } else { c.secondary };
                ui.painter().rect_filled(b, b.height() / 2.0, fill);
                ui.painter().galley(b.center() - g.size() / 2.0, g, c.secondary_foreground);
                if r.clicked() {
                    click = Some(Click::Retry);
                }
            }
            let c = ui.interact(close_rect, Id::new("snackbar_close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if c.hovered() {
                ui.painter().rect_filled(close_rect, CLOSE / 2.0, p.background.gamma_multiply(0.15));
            }
            // IconButton icon-sm: the x at 16 (size-4)
            icons::paint(ui.painter(), close_rect, Icon::X, ICON, p.background);
            let c = c.on_hover_text(tr("Fechar"));
            if c.clicked() {
                click = Some(Click::Close);
            }
            click
        })
        .inner;
    (rect, retry_rect, click)
}

/// The chip's geometry (Badge muted `default`): 22 high, padding 8, gap 6, a 12 px icon, text-xs medium; 8 over the
/// composer.
const CHIP_H: f32 = 22.0;
const CHIP_PAD: f32 = 8.0;
const CHIP_GAP: f32 = 6.0;
const CHIP_ICON: f32 = 12.0;
const CHIP_ABOVE: f32 = 8.0;

/// Paints the connection's chip, centred over the composer (the window's foot without one): its rect, and whether its
/// "Tentar de novo" was clicked. Light pill (card, shadow-edge), muted text and icon; "Reconectando…" pulses its icon
/// (pulse-brightness 1 → 1.15, 1.8 s, none with reduced motion); it fades in over 150 ms. `text`: other words for the
/// state (the Inbox's "Sem conexão · atualizado às HH:MM", smart_inbox.rs `stale_label`).
pub fn paint_chip(ctx: &Context, chip: Chip, text: Option<&str>, composer: Option<Rect>) -> (Rect, Option<Rect>, bool) {
    let c = crate::ds::colors(ctx);
    let font = crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM);
    let label = ctx.fonts_mut(|f| f.layout_no_wrap(text.unwrap_or(chip.text()).into(), font.clone(), c.muted_foreground));
    let retry = (chip == Chip::Offline).then(|| {
        let dot = ctx.fonts_mut(|f| f.layout_no_wrap(" · ".into(), font.clone(), c.muted_foreground));
        let word = ctx.fonts_mut(|f| f.layout_no_wrap(tr("Tentar de novo").into(), font.clone(), c.foreground));
        (dot, word)
    });
    let extra = retry.as_ref().map_or(0.0, |(d, w)| d.size().x + w.size().x);
    let w = CHIP_PAD * 2.0 + CHIP_ICON + CHIP_GAP + label.size().x + extra;
    let screen = ctx.content_rect();
    let (cx, bottom) = match composer {
        Some(r) => (r.center().x, r.top() - CHIP_ABOVE),
        None => (screen.center().x, screen.bottom() - ABOVE),
    };
    let rect = Rect::from_center_size(pos2(cx, bottom - CHIP_H / 2.0), vec2(w, CHIP_H));
    let reduce = crate::ds::motion::reduce_motion();
    let shown = ctx.animate_bool_with_time(Id::new(("conn_chip", chip as u8)), true, if reduce { 0.14 } else { 0.15 });
    let time = ctx.input(|i| i.time);
    let mut clicked = false;
    let mut retry_rect = None;
    egui::Area::new(Id::new("conn_chip")).order(Order::Tooltip).fixed_pos(rect.min).show(ctx, |ui| {
        ui.set_opacity(shown);
        ui.allocate_exact_size(rect.size(), Sense::hover());
        let painter = ui.painter();
        let dark = crate::ds::is_dark(ctx);
        for sh in crate::ds::elevation::surface(rect, CHIP_H / 2.0, c.card, None, &crate::ds::elevation::edge(dark, c)) {
            painter.add(sh);
        }
        let mut x = rect.left() + CHIP_PAD;
        let icon = if chip == Chip::Connected { Icon::Check } else { Icon::CloudOff };
        let mut ink = c.muted_foreground;
        if chip == Chip::Reconnecting && !reduce {
            // pulse-brightness: 1 → 1.15 → 1 over 1.8 s, ease-in-out
            let phase = ((time % 1.8) / 1.8) as f32;
            let k = 1.0 + 0.15 * (0.5 - 0.5 * (phase * std::f32::consts::TAU).cos());
            let b = |v: u8| (v as f32 * k).min(255.0) as u8;
            ink = Color32::from_rgb(b(ink.r()), b(ink.g()), b(ink.b()));
            ctx.request_repaint();
        }
        icons::paint(painter, Rect::from_center_size(pos2(x + CHIP_ICON / 2.0, rect.center().y), Vec2::splat(CHIP_ICON)), icon, CHIP_ICON, ink);
        x += CHIP_ICON + CHIP_GAP;
        painter.galley(pos2(x, rect.center().y - label.size().y / 2.0), label.clone(), c.muted_foreground);
        x += label.size().x;
        if let Some((dot, word)) = retry {
            painter.galley(pos2(x, rect.center().y - dot.size().y / 2.0), dot.clone(), c.muted_foreground);
            x += dot.size().x;
            let wr = Rect::from_min_size(pos2(x, rect.center().y - word.size().y / 2.0), word.size());
            // the touch area: at least 24 × 24 (WCAG 2.5.8), the pill does not grow
            let hit = wr.expand2(vec2(2.0, ((24.0 - wr.height()) / 2.0).max(0.0)));
            let r = ui.interact(hit, Id::new("conn_chip_retry"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().galley(wr.min, word.clone(), c.foreground);
            if r.hovered() {
                ui.painter().hline(wr.x_range(), wr.bottom() - 1.0, egui::Stroke::new(1.0, c.foreground));
            }
            clicked = r.clicked();
            retry_rect = Some(hit);
        }
    });
    if shown < 1.0 {
        ctx.request_repaint();
    }
    (rect, retry_rect, clicked)
}

/// The inline line under a card's or a permission's buttons (ds.aviso: the message's "Não enviada" line, without
/// "Apagar"): "Enviando…" while it goes; after a failure `what` (a state: "Não enviada") · "Tentar de novo", `hint` (a
/// known refusal's sentence) on hover. 12 px, `destructive_text`. Whether "Tentar de novo" was clicked, and its rect.
pub fn inline_line(ui: &mut egui::Ui, id: Id, busy: bool, failed: Option<(&str, Option<&str>)>, p: &Palette) -> (bool, Option<Rect>) {
    if busy {
        ui.label(egui::RichText::new(tr("Enviando…")).font(crate::ds::meta()).color(p.muted_fg));
        return (false, None);
    }
    let Some((what, hint)) = failed else {
        return (false, None);
    };
    let font = crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let w = ui.label(egui::RichText::new(what).font(font.clone()).color(p.destructive_text));
        if let Some(h) = hint {
            w.on_hover_text(h);
        }
        ui.label(egui::RichText::new(" · ").font(font.clone()).color(p.muted_fg));
        let g = ui.painter().layout_no_wrap(tr("Tentar de novo").into(), font.clone(), p.foreground);
        // the touch area: at least 24 high (WCAG 2.5.8), the line does not grow
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        let hit = r.expand2(vec2(2.0, ((24.0 - r.height()) / 2.0).max(0.0)));
        let b = ui.interact(hit, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        crate::ds::name(&b, tr("Tentar de novo"));
        if b.hovered() {
            ui.painter().hline(r.x_range(), r.bottom() - 1.0, egui::Stroke::new(1.0, p.foreground));
        }
        ui.painter().galley(r.min, g, p.foreground);
        (b.clicked(), Some(hit))
    })
    .inner
}

impl crate::App {
    /// A background failure: its raw words to the log (and `error`, the bench's), the catalogue's on the snackbar:
    /// `action` ("Não deu para <ação>.", an i18n.rs key) unless the 429 or a known refusal says better.
    pub(crate) fn warn(&mut self, action: &'static str, raw: String) {
        eprintln!("warn: {raw}");
        self.snack.failure(&raw, Some(action), false, None, Instant::now());
        self.error = Some(raw);
    }

    /// The composer's card this frame: the snackbar sits over it.
    pub(crate) fn snack_over(&mut self, ctx: &Context, card: Rect) {
        self.snack_anchor = Some((card, ctx.cumulative_pass_nr()));
    }

    /// Each frame, over everything: the connection's state, then the line on screen (or else the connection's chip)
    /// and its clicks. One at a time: a snackbar takes the chip's place; the chip is back when it goes.
    pub(crate) fn snackbar(&mut self, ctx: &Context, p: &Palette) {
        let now = Instant::now();
        // the live socket down, or /api/me failing for a while
        self.snack.connection(self.offline || self.unreachable, now);
        self.snack.demo(now);
        let hold = self.screenshot.is_some();
        let pass = ctx.cumulative_pass_nr();
        // the composer drawn this frame or the one before (the overlays run after the panels)
        let anchor = self.snack_anchor.filter(|(_, at)| pass.saturating_sub(*at) <= 1).map(|(r, _)| r);
        let Some(s) = self.snack.current(now, hold).cloned() else {
            if let Some(left) = self.snack.chip_left(now) {
                ctx.request_repaint_after(left.max(Duration::from_millis(16)));
            }
            // the Inbox kept from before (or empty) while the server can't be read: the same chip, with when it was
            // read last; its Tentar de novo asks for the Inbox again too (Pamela m7440)
            let notice = self.smart_notice();
            let chip = match (self.snack.chip(now), &notice) {
                (Some(Chip::Reconnecting | Chip::Connected), _) | (None, None) => self.snack.chip(now),
                (_, Some(_)) => Some(Chip::Offline),
                (Some(Chip::Offline), None) => Some(Chip::Offline),
            };
            if let Some(chip) = chip {
                let text = notice.as_deref().filter(|_| chip == Chip::Offline);
                let (rect, retry, clicked) = paint_chip(ctx, chip, text, anchor);
                self.hits.insert("conn_chip".into(), rect);
                if text.is_some() {
                    self.hits.insert("smart_notice".into(), rect);
                }
                if let Some(b) = retry {
                    self.hits.insert("conn_chip_retry".into(), b);
                }
                if clicked && text.is_some() {
                    self.landing_retry();
                } else if clicked {
                    self.snack.reconnect(now);
                    self.tx.send(crate::Cmd::Reconnect).ok();
                    self.tx.send(crate::Cmd::Me).ok();
                }
            }
            return;
        };
        if let Some(left) = self.snack.left(now) {
            ctx.request_repaint_after(left.max(Duration::from_millis(16)));
        }
        let (rect, retry, click) = paint(ctx, &s, anchor, p);
        self.hits.insert("snackbar".into(), rect);
        if let Some(b) = retry {
            self.hits.insert("snackbar_retry".into(), b);
        }
        match click {
            Some(Click::Close) => self.snack.close(),
            Some(Click::Retry) => match self.snack.take_retry() {
                Some(Retry::Reconnect) => {
                    self.tx.send(crate::Cmd::Reconnect).ok();
                    self.tx.send(crate::Cmd::Me).ok();
                }
                Some(Retry::Command { room, cmd }) => {
                    if let Some(c) = cmd["client_id"].as_str() {
                        self.answers.insert(c.to_string(), (room.clone(), cmd.clone()));
                    }
                    self.tx.send(crate::Cmd::RoomCmd { room, cmd }).ok();
                }
                Some(Retry::Undo) => match self.rail_ui.gone.take() {
                    Some(g) => self.undo_folder_delete(g),
                    None => self.thread_undo(),
                },
                None => {}
            },
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_from_raw_errors() {
        assert_eq!(reason("offline"), Reason::Offline);
        assert_eq!(reason("network"), Reason::Offline);
        assert_eq!(reason("offline: connection closed"), Reason::Offline);
        assert_eq!(reason("error sending request for url (https://x/api/rpc): operation timed out"), Reason::Offline);
        assert_eq!(reason(crate::person::RATE_LIMITED), Reason::Rate);
        assert_eq!(reason("/api/rpc: 429"), Reason::Rate);
        assert_eq!(reason("internal error"), Reason::Other);
        assert_eq!(reason("Invalid room command"), Reason::Other);
    }

    #[test]
    fn raw_errors_map_to_the_catalogue() {
        // an answer: "Resposta não enviada." whatever the reason, but the 429
        assert_eq!(kind_of("offline", true, false), Some(Kind::Answer));
        assert_eq!(kind_of("internal error", true, true), Some(Kind::Answer));
        assert_eq!(kind_of(crate::person::RATE_LIMITED, true, false), Some(Kind::Rate));
        // a background action: the rate, nothing when the connection is down (the chip says it), else the action
        assert_eq!(kind_of("/api/rpc: 429", false, false), Some(Kind::Rate));
        assert_eq!(kind_of("offline", false, true), None);
        assert_eq!(kind_of("offline", false, false), Some(Kind::Generic));
        assert_eq!(kind_of("app: WebView2 not found", false, false), Some(Kind::Generic));
    }

    #[test]
    fn known_refusals_have_their_own_short_translated_sentence() {
        for (server, copy) in REFUSALS {
            assert_eq!(refusal_text(server), Some(*copy), "{server}");
            // one short sentence: a capital first, a period last, no colon
            for words in [*copy, crate::i18n::tr_in(true, copy)] {
                assert!(words.chars().next().is_some_and(char::is_uppercase) && words.ends_with('.') && !words.contains(':'), "{words}");
                assert!(words.split(' ').count() <= 11, "{words}");
            }
            assert_ne!(crate::i18n::tr_in(true, copy), *copy, "no English for {copy}");
        }
    }

    #[test]
    fn the_room_words_with_their_detail_map_to_the_sentence() {
        assert_eq!(
            refusal_text("you can delete only your own messages and the ones of your own agents"),
            Some("Você só pode apagar suas mensagens e as dos seus agents.")
        );
        assert_eq!(refusal_text("only its author can edit a message"), Some("Você só pode editar suas próprias mensagens."));
        assert_eq!(refusal_text("unknown thread t9; use \"main\""), Some("Esta thread não existe mais."));
        assert_eq!(refusal_text("sala: this room is archived: restore it to write"), Some("Esta sala está arquivada."));
        assert_eq!(refusal_text("empty message: to remove it, delete it"), Some("Para tirar o texto, apague a mensagem."));
        assert_eq!(refusal_text("empty message"), Some("A mensagem está vazia."));
        // an unknown reason: none, the action that failed where it shows; the 429 is the rate's line
        for raw in ["internal error", "server error", "x: unknown thread", ""] {
            assert_eq!(refusal_text(raw), None, "{raw}");
        }
        assert_eq!(failure_text("internal error", "Não deu para mover a sala."), crate::i18n::tr("Não deu para mover a sala."));
        assert_eq!(failure_text(crate::person::RATE_LIMITED, "Não deu para mover a sala."), Kind::Rate.text());
    }

    #[test]
    fn a_known_refusal_on_the_snackbar_says_why_with_no_retry() {
        let now = Instant::now();
        let mut s = Snackbar::default();
        let retry = Some(Retry::Command { room: "r".into(), cmd: serde_json::json!({"t": "msg"}) });
        s.failure("no such message in this room", None, true, retry.clone(), now);
        let shown = s.current(now, false).unwrap();
        assert_eq!((shown.kind, shown.text, shown.retry.clone()), (Kind::Answer, Some("Essa mensagem não existe mais."), None));
        // an unknown one keeps the kind's line and its button
        s.failure("internal error", None, true, retry.clone(), now);
        let shown = s.current(now, false).unwrap();
        assert_eq!((shown.kind, shown.text, shown.retry.clone()), (Kind::Answer, None, retry));
    }

    #[test]
    fn catalogue_words_and_times() {
        for (en, words) in [
            (false, ["Resposta não enviada.", "Muitas tentativas. Aguarde um pouco.", "Não deu para concluir a ação."]),
            (true, ["Answer not sent.", "Too many tries. Wait a moment.", "Couldn't finish the action."]),
        ] {
            let got = [Kind::Answer, Kind::Rate, Kind::Generic].map(|k| k.text_in(en));
            assert_eq!(got, words);
        }
        let en = |pt| crate::i18n::tr_in(true, pt);
        assert_eq!(["Tentar de novo", "Fechar", "Não enviada", "Apagar"].map(en), ["Try again", "Close", "Not sent", "Delete"]);
        assert_eq!(["Reconectando…", "Sem conexão", "Conectado"].map(en), ["Reconnecting…", "No connection", "Connected"]);
        assert_eq!(Kind::Answer.life(), Some(Duration::from_secs(8)));
        assert_eq!(Kind::Generic.life(), Some(Duration::from_secs(8)));
        assert_eq!(Kind::Rate.life(), Some(Duration::from_secs(4)));
    }

    #[test]
    fn connection_chip_reconnecting_then_offline_then_connected() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        s.connection(true, t0);
        assert_eq!(s.chip(t0 + Duration::from_millis(1900)), None, "a blip says nothing");
        s.connection(true, t0 + CONN_DELAY);
        assert_eq!(s.chip(t0 + CONN_DELAY), Some(Chip::Reconnecting));
        s.connection(true, t0 + OFFLINE_AFTER);
        assert_eq!(s.chip(t0 + OFFLINE_AFTER), Some(Chip::Offline));
        // never on the snackbar: an offline failure meanwhile says nothing more
        s.failure("offline", Some("Não deu para mover a sala."), false, None, t0 + OFFLINE_AFTER);
        assert!(s.current(t0 + OFFLINE_AFTER, false).is_none());
        // back after "Sem conexão": "Conectado" for 2 s
        let t60 = t0 + Duration::from_secs(60);
        s.connection(false, t60);
        assert_eq!(s.chip(t60), Some(Chip::Connected));
        assert_eq!(s.chip(t60 + BACK), None);
    }

    #[test]
    fn a_reconnect_only_outage_never_says_connected() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        s.connection(true, t0);
        s.connection(true, t0 + Duration::from_secs(5));
        s.connection(false, t0 + Duration::from_secs(6));
        assert_eq!(s.chip(t0 + Duration::from_secs(6)), None);
    }

    #[test]
    fn newest_replaces_and_timed_lines_run_out() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        let retry = Retry::Command { room: "r".into(), cmd: serde_json::json!({"t": "msg", "client_id": "c1"}) };
        s.failure("network", None, true, Some(retry.clone()), t0);
        let a = s.current(t0, false).cloned().unwrap();
        assert_eq!((a.kind, a.icon, a.retry), (Kind::Answer, Icon::InfoCircle, Some(retry)));
        // the 429 over it: no button, 4 s
        s.failure(crate::person::RATE_LIMITED, None, true, Some(Retry::Reconnect), t0 + Duration::from_secs(1));
        let r = s.current(t0 + Duration::from_secs(1), false).cloned().unwrap();
        assert_eq!((r.kind, r.retry), (Kind::Rate, None));
        assert!(s.current(t0 + Duration::from_millis(4900), false).is_some());
        assert!(s.current(t0 + Duration::from_secs(5), false).is_none());
        // a background failure: 8 s
        s.failure("sala: internal error", Some("Não deu para mover a sala."), false, None, t0);
        assert_eq!(s.current(t0 + Duration::from_millis(7900), false).map(|c| c.kind), Some(Kind::Generic));
        assert!(s.current(t0 + ACTION, false).is_none());
        // a screenshot holds it
        s.failure("x", None, false, None, t0);
        assert!(s.current(t0 + Duration::from_secs(60), true).is_some());
    }

    #[test]
    fn placed_over_the_composer() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0));
        let composer = Rect::from_min_max(pos2(400.0, 680.0), pos2(1000.0, 780.0));
        let r = place(300.0, Some(composer), screen);
        assert_eq!((r.center().x, r.bottom(), r.height()), (700.0, 664.0, HEIGHT));
        let r = place(300.0, None, screen);
        assert_eq!((r.center().x, r.bottom()), (600.0, 784.0));
    }
}
