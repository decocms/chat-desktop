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
//! and the red line under the composer said before) and an undo (`Kind::Undo`: "Thread morta", "Pasta excluída",
//! with "Desfazer", for thread_actions.rs `UNDO`).

use std::time::{Duration, Instant};

use egui::{Color32, Context, Id, Order, Rect, Sense, Vec2, pos2, vec2};

use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;

/// How long the connection is down before the snackbar says so.
pub const CONN_DELAY: Duration = Duration::from_secs(2);
/// "Conectado." after the connection came back.
pub const BACK: Duration = Duration::from_secs(2);
/// An answer or a background action that failed.
pub const ACTION: Duration = Duration::from_secs(8);
/// Too many calls.
pub const RATE: Duration = Duration::from_secs(4);

/// The snackbar's catalogue lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// "Sem conexão. Reconectando…": until the connection is back.
    Conn,
    /// "Conectado."
    Back,
    /// "Resposta não enviada."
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
            Kind::Conn => t("Sem conexão. Reconectando…"),
            Kind::Back => t("Conectado."),
            Kind::Answer => t("Resposta não enviada."),
            Kind::Rate => t("Muitas tentativas. Aguarde um pouco."),
            // the caller names the action (`Snack::text`); this is only the line with none
            Kind::Generic => t("Não deu para concluir a ação."),
            Kind::Note | Kind::Undo => "",
        }
    }

    /// How long it stays; None: until the connection is back.
    pub fn life(self) -> Option<Duration> {
        match self {
            Kind::Conn => None,
            Kind::Back => Some(BACK),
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
/// else is the action that failed ("Não deu para <ação>."), or the connection's own line when the connection is down now (`conn_down`).
pub fn kind_of(raw: &str, answer: bool, conn_down: bool) -> Kind {
    match (reason(raw), answer) {
        (Reason::Rate, _) => Kind::Rate,
        (_, true) => Kind::Answer,
        (Reason::Offline, false) if conn_down => Kind::Conn,
        _ => Kind::Generic,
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
        "epic.kill" => "Não deu para matar a thread.",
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
        "rail_read" | "room_read" => "Não deu para marcar como lida.",
        "room" => "Não deu para criar a sala.",
        "room_icon" => "Não deu para trocar o ícone.",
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

/// The one snackbar and the connection's timing.
#[derive(Default)]
pub struct Snackbar {
    pub shown: Option<Snack>,
    /// The connection is down since.
    down_since: Option<Instant>,
    /// "Sem conexão" was said for this outage: its return says "Conectado.".
    announced: bool,
    /// Its ✕ was clicked: not again until the next outage.
    closed: bool,
}

impl Snackbar {
    /// Shows `kind` now, over whatever was there. A rate line never has a button.
    pub fn show(&mut self, kind: Kind, icon: Icon, retry: Option<Retry>, now: Instant) {
        let retry = if kind == Kind::Rate || kind == Kind::Back { None } else { retry };
        if kind == Kind::Conn {
            self.announced = true;
        }
        self.shown = Some(Snack { kind, text: None, note: None, icon, retry, at: now });
    }

    /// A line of our own (`Kind::Note`), or with "Desfazer" (`Kind::Undo`), over whatever was there.
    pub fn note(&mut self, text: String, undo: bool, now: Instant) {
        let kind = if undo { Kind::Undo } else { Kind::Note };
        self.shown = Some(Snack { kind, text: None, note: Some(text), icon: Icon::InfoCircle, retry: undo.then_some(Retry::Undo), at: now });
    }

    /// A failure's line (`kind_of`), with the icon for its reason; `action` ("Não deu para <ação>.") is the line of a
    /// background failure (not an answer's, not a known refusal's).
    pub fn failure(&mut self, raw: &str, action: Option<&'static str>, answer: bool, retry: Option<Retry>, now: Instant) {
        let kind = kind_of(raw, answer, self.down_since.is_some());
        let icon = if kind == Kind::Conn || (kind == Kind::Answer && reason(raw) == Reason::Offline) { Icon::WifiOff } else { Icon::InfoCircle };
        let retry = if kind == Kind::Conn { Some(Retry::Reconnect) } else { retry };
        // a known refusal says why, and has no "Tentar de novo": the room would refuse it again
        let known = (kind != Kind::Rate && kind != Kind::Conn).then(|| refusal_text(raw)).flatten();
        self.show(kind, icon, if known.is_some() { None } else { retry }, now);
        if let Some(s) = self.shown.as_mut() {
            s.text = known.or(if kind == Kind::Generic { action } else { None });
        }
    }

    /// The connection's state this frame: down for `CONN_DELAY` shows "Sem conexão. Reconectando…" (until it is back);
    /// back after that, "Conectado.".
    pub fn connection(&mut self, down: bool, now: Instant) {
        if down {
            let since = *self.down_since.get_or_insert(now);
            if !self.announced && !self.closed && now.duration_since(since) >= CONN_DELAY {
                self.show(Kind::Conn, Icon::WifiOff, Some(Retry::Reconnect), now);
            }
            return;
        }
        self.down_since = None;
        self.closed = false;
        if std::mem::take(&mut self.announced) {
            self.show(Kind::Back, Icon::InfoCircle, None, now);
        }
    }

    /// The line on screen now (a timed one that ran out goes); `hold` (a screenshot) keeps it.
    pub fn current(&mut self, now: Instant, hold: bool) -> Option<&Snack> {
        let over = self.shown.as_ref().is_some_and(|s| s.kind.life().is_some_and(|l| now.duration_since(s.at) >= l));
        if over && !hold {
            self.shown = None;
        }
        // the connection's line outlives a newer one that ran out: down still, it comes back
        if self.shown.is_none() && self.announced && !self.closed && self.down_since.is_some() {
            self.shown = Some(Snack { kind: Kind::Conn, text: None, note: None, icon: Icon::WifiOff, retry: Some(Retry::Reconnect), at: now });
        }
        self.shown.as_ref()
    }

    /// Until the line on screen changes by itself (a repaint then).
    pub fn left(&self, now: Instant) -> Option<Duration> {
        let s = self.shown.as_ref()?;
        Some(s.kind.life()?.saturating_sub(now.duration_since(s.at)))
    }

    /// The ✕: it goes; the connection's line stays away for this outage.
    pub fn close(&mut self) {
        if self.shown.as_ref().is_some_and(|s| s.kind == Kind::Conn) {
            self.closed = true;
        }
        self.shown = None;
    }

    /// "Tentar de novo": the line goes (the connection's comes back by itself while still down) and its retry.
    pub fn take_retry(&mut self) -> Option<Retry> {
        let r = self.shown.take()?.retry;
        if r == Some(Retry::Reconnect) {
            // reconnecting: say it again only if this new try fails for CONN_DELAY too
            self.announced = false;
            self.down_since = self.down_since.map(|_| Instant::now());
        }
        r
    }

    /// `DECO_SNACK_DEMO=conn|back|answer|rate|generic`: that line, for screenshots.
    pub fn demo(&mut self, now: Instant) {
        let Ok(d) = std::env::var("DECO_SNACK_DEMO") else {
            return;
        };
        let (kind, icon, retry) = match d.as_str() {
            "conn" => (Kind::Conn, Icon::WifiOff, Some(Retry::Reconnect)),
            "back" => (Kind::Back, Icon::InfoCircle, None),
            "answer" => (Kind::Answer, Icon::WifiOff, Some(Retry::Reconnect)),
            "rate" => (Kind::Rate, Icon::InfoCircle, None),
            "generic" => (Kind::Generic, Icon::InfoCircle, Some(Retry::Reconnect)),
            _ => return,
        };
        if self.shown.is_none() {
            self.show(kind, icon, retry, now);
            if let Some(s) = self.shown.as_mut().filter(|s| s.kind == Kind::Generic) {
                s.text = Some("Não deu para mover a sala.");
            }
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
const RADIUS: f32 = 12.0;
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
    let button_font = crate::ds::font(13.0, crate::ds::weight::MEDIUM);
    let word = if s.retry == Some(Retry::Undo) { tr("Desfazer") } else { tr("Tentar de novo") };
    let label = s.retry.as_ref().map(|_| ctx.fonts_mut(|f| f.layout_no_wrap(word.into(), button_font.clone(), p.foreground)));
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
                // variant secondary: bg muted, hover a step darker
                let fill = if r.hovered() { mix(p.muted, p.foreground, 0.08) } else { p.muted };
                ui.painter().rect_filled(b, b.height() / 2.0, fill);
                ui.painter().galley(b.center() - g.size() / 2.0, g, p.foreground);
                if r.clicked() {
                    click = Some(Click::Retry);
                }
            }
            let c = ui.interact(close_rect, Id::new("snackbar_close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if c.hovered() {
                ui.painter().rect_filled(close_rect, CLOSE / 2.0, p.background.gamma_multiply(0.15));
            }
            icons::paint(ui.painter(), close_rect, Icon::X, 14.0, p.background);
            let c = c.on_hover_text(tr("Fechar"));
            if c.clicked() {
                click = Some(Click::Close);
            }
            click
        })
        .inner;
    (rect, retry_rect, click)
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

    /// Each frame, over everything: the connection's state, then the line on screen and its clicks.
    pub(crate) fn snackbar(&mut self, ctx: &Context, p: &Palette) {
        let now = Instant::now();
        // the live socket down (the foot's "Offline"), or /api/me failing for a while
        self.snack.connection(self.offline || self.unreachable, now);
        self.snack.demo(now);
        let hold = self.screenshot.is_some();
        let Some(s) = self.snack.current(now, hold).cloned() else {
            return;
        };
        if let Some(left) = self.snack.left(now) {
            ctx.request_repaint_after(left.max(Duration::from_millis(16)));
        }
        let pass = ctx.cumulative_pass_nr();
        // the composer drawn this frame or the one before (the overlays run after the panels)
        let anchor = self.snack_anchor.filter(|(_, at)| pass.saturating_sub(*at) <= 1).map(|(r, _)| r);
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

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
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
        assert_eq!(kind_of("offline", true, false), Kind::Answer);
        assert_eq!(kind_of("internal error", true, true), Kind::Answer);
        assert_eq!(kind_of(crate::person::RATE_LIMITED, true, false), Kind::Rate);
        // a background action: the rate, the connection's line when it is down, else the action that failed
        assert_eq!(kind_of("/api/rpc: 429", false, false), Kind::Rate);
        assert_eq!(kind_of("offline", false, true), Kind::Conn);
        assert_eq!(kind_of("offline", false, false), Kind::Generic);
        assert_eq!(kind_of("app: WebView2 not found", false, false), Kind::Generic);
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
            (false, ["Sem conexão. Reconectando…", "Conectado.", "Resposta não enviada.", "Muitas tentativas. Aguarde um pouco.", "Não deu para concluir a ação."]),
            (true, ["No connection. Reconnecting…", "Connected.", "Answer not sent.", "Too many tries. Wait a moment.", "Couldn't finish the action."]),
        ] {
            let got = [Kind::Conn, Kind::Back, Kind::Answer, Kind::Rate, Kind::Generic].map(|k| k.text_in(en));
            assert_eq!(got, words);
        }
        let en = |pt| crate::i18n::tr_in(true, pt);
        assert_eq!(["Tentar de novo", "Fechar", "Não enviada", "Apagar"].map(en), ["Try again", "Close", "Not sent", "Delete"]);
        assert_eq!(Kind::Conn.life(), None);
        assert_eq!(Kind::Back.life(), Some(Duration::from_secs(2)));
        assert_eq!(Kind::Answer.life(), Some(Duration::from_secs(8)));
        assert_eq!(Kind::Generic.life(), Some(Duration::from_secs(8)));
        assert_eq!(Kind::Rate.life(), Some(Duration::from_secs(4)));
    }

    #[test]
    fn connection_after_two_seconds_until_back_then_connected() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        s.connection(true, t0);
        assert!(s.current(t0, false).is_none(), "a blip says nothing");
        s.connection(true, t0 + Duration::from_millis(1900));
        assert!(s.current(t0 + Duration::from_millis(1900), false).is_none());
        let t2 = t0 + CONN_DELAY;
        s.connection(true, t2);
        let c = s.current(t2, false).cloned().unwrap();
        assert_eq!((c.kind, c.icon, c.retry), (Kind::Conn, Icon::WifiOff, Some(Retry::Reconnect)));
        // it stays as long as it is down
        let t60 = t0 + Duration::from_secs(60);
        s.connection(true, t60);
        assert_eq!(s.current(t60, false).map(|c| c.kind), Some(Kind::Conn));
        assert_eq!(s.left(t60), None);
        // back: "Conectado." for 2 s, no button, then nothing
        s.connection(false, t60);
        let b = s.current(t60, false).cloned().unwrap();
        assert_eq!((b.kind, b.retry), (Kind::Back, None));
        assert_eq!(s.left(t60), Some(BACK));
        s.connection(false, t60 + BACK);
        assert!(s.current(t60 + BACK, false).is_none());
    }

    #[test]
    fn a_short_outage_never_says_connected() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        s.connection(true, t0);
        s.connection(false, t0 + Duration::from_secs(1));
        assert!(s.current(t0 + Duration::from_secs(1), false).is_none());
    }

    #[test]
    fn newest_replaces_and_timed_lines_run_out() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        let retry = Retry::Command { room: "r".into(), cmd: serde_json::json!({"t": "msg", "client_id": "c1"}) };
        s.failure("network", None, true, Some(retry.clone()), t0);
        let a = s.current(t0, false).cloned().unwrap();
        assert_eq!((a.kind, a.icon, a.retry), (Kind::Answer, Icon::WifiOff, Some(retry)));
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
    fn connection_line_comes_back_after_a_newer_one_and_close_holds_it_away() {
        let t0 = Instant::now();
        let mut s = Snackbar::default();
        s.connection(true, t0);
        s.connection(true, t0 + CONN_DELAY);
        // a 429 while down: its 4 s, then the connection's line again
        let t3 = t0 + Duration::from_secs(3);
        s.failure("429", None, false, None, t3);
        assert_eq!(s.current(t3, false).map(|c| c.kind), Some(Kind::Rate));
        assert_eq!(s.current(t3 + RATE, false).map(|c| c.kind), Some(Kind::Conn));
        // ✕: away for this outage
        s.close();
        s.connection(true, t0 + Duration::from_secs(30));
        assert!(s.current(t0 + Duration::from_secs(30), false).is_none());
        // the next outage says it again
        s.connection(false, t0 + Duration::from_secs(31));
        s.current(t0 + Duration::from_secs(40), false);
        s.connection(true, t0 + Duration::from_secs(40));
        s.connection(true, t0 + Duration::from_secs(42));
        assert_eq!(s.current(t0 + Duration::from_secs(42), false).map(|c| c.kind), Some(Kind::Conn));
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
