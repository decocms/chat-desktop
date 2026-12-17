//! "Convidar pessoas" as the web's modal (decocms/chat web/features/people/InviteDialog.svelte): Equipe's access card
//! opens it. Many emails as chips (typed, pasted as a list, or picked from the people you share rooms with: /api/me's
//! people and friends, `App::contacts`), "Ou mande o link da sala" with Copiar link and "Aberta pra @domínio", the
//! invites that wait (copiar / reenviar / cancelar, confirmed in the row), then "N pessoas selecionadas", Cancelar and
//! Enviar convites. Each email is one `POST /api/books/<id>/members`, as the web's; a waiting invite goes again the
//! same way (resend). All sent: the dialog closes and the web's neutral pill says "Convite enviado para {name}" /
//! "{n} convites enviados"; the ones that failed stay as chips, with why, in a red box over the field.

use crate::App;
use crate::ds::button::{Button, Size as ButtonSize, Variant};
use crate::ds::dialog::Dialog as DsDialog;
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs;
use crate::theme::Palette;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// What the dialog holds while it is open (closing forgets it; the pending invites are the room's).
#[derive(Default, Debug)]
pub struct Invite {
    pub picked: Vec<String>,
    pub query: String,
    /// The highlighted suggestion.
    pub active: usize,
    pub list_open: bool,
    pub sending: bool,
    /// The last send's refusals: (email, why).
    pub failures: Vec<(String, String)>,
    /// A pending invite whose × asks "Cancelar convite" / "Manter".
    pub confirming: Option<String>,
    pub link_copied: Option<Instant>,
    /// "copiado!" on a pending invite's copiar.
    pub copied: Option<(String, Instant)>,
}

/// The room as the dialog reads it (web PeopleRoom): `invited` is People's Convidados (waiting or declined),
/// `declined` the ones who said no; `friends` the people you share rooms with, as (email, name).
pub struct Room<'a> {
    pub members: &'a [String],
    pub invited: &'a [String],
    pub declined: &'a [String],
    pub friends: &'a [(String, String)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    Invalid,
    Member,
}

/// Where a suggested person stands (web suggestionState).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Member,
    Invited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opt {
    pub email: String,
    pub state: Option<State>,
    /// The typed email itself: "Convidar {email} por email".
    pub typed: bool,
}

/// web model.ts isEmail: `^[^\s@]+@[^\s@]+\.[^\s@]+$`.
pub fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    let clean = |t: &str| !t.is_empty() && !t.contains('@') && !t.chars().any(char::is_whitespace);
    clean(local) && clean(domain) && domain.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len())
}

/// web model.ts splitEmails: a pasted list ("a@x.com, b@y.com; <c@z.com>") as normalized emails, each once.
pub fn split_emails(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for part in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let e = part.trim_start_matches('<').trim_end_matches('>').trim().to_lowercase();
        if !e.is_empty() && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

impl Room<'_> {
    fn is_invited(&self, email: &str) -> bool {
        self.invited.iter().any(|e| e == email)
    }
    fn is_member(&self, email: &str) -> bool {
        self.members.iter().any(|e| e == email) && !self.is_invited(email)
    }
    /// web inviteIssue: not an email, or already in the room (a waiting invite can: it goes again).
    pub fn issue(&self, email: &str) -> Option<Issue> {
        if !is_email(email) {
            Some(Issue::Invalid)
        } else if self.is_member(email) {
            Some(Issue::Member)
        } else {
            None
        }
    }
    /// web suggestionState.
    pub fn state(&self, email: &str) -> Option<State> {
        if self.is_invited(email) && !self.declined.iter().any(|e| e == email) {
            Some(State::Invited)
        } else if self.is_member(email) {
            Some(State::Member)
        } else {
            None
        }
    }
    fn friend(&self, email: &str) -> Option<&str> {
        self.friends.iter().find(|(e, _)| e == email).map(|(_, n)| n.as_str())
    }
}

pub fn issue_label(i: Issue) -> &'static str {
    match i {
        Issue::Invalid => tr("Email inválido"),
        Issue::Member => tr("Já está na sala"),
    }
}

/// web issueText: the server's reason for a refused invite, in words.
pub fn issue_text(e: &str) -> String {
    if e.contains("invalid-email") {
        tr("Email inválido.").into()
    } else if e.contains("already-member") {
        tr("Esta pessoa já está na sala.").into()
    } else if e.contains("unconfirmed") {
        tr("Ainda não recebi a confirmação. Confira antes de tentar de novo.").into()
    } else if e.trim().is_empty() {
        tr("Não consegui enviar.").into()
    } else {
        e.to_string()
    }
}

/// The web's notice after a send (InviteDialog `send`): one name, or how many.
pub fn sent_notice(sent: &[String], name: impl Fn(&str) -> String) -> Option<String> {
    match sent {
        [] => None,
        [one] => Some(trf("Convite enviado para {name}", &[("name", &name(one))])),
        many => Some(trf("{n} convites enviados", &[("n", &many.len().to_string())])),
    }
}

pub fn selected_label(n: usize) -> String {
    match n {
        0 => tr("Nenhuma pessoa selecionada").into(),
        1 => tr("1 pessoa selecionada").into(),
        n => trf("{n} pessoas selecionadas", &[("n", &n.to_string())]),
    }
}

impl Invite {
    fn typed(&self) -> String {
        self.query.trim().to_lowercase()
    }

    pub fn bad(&self, r: &Room) -> Vec<String> {
        self.picked.iter().filter(|e| r.issue(e).is_some()).cloned().collect()
    }

    pub fn ready(&self, r: &Room) -> Vec<String> {
        self.picked.iter().filter(|e| r.issue(e).is_none()).cloned().collect()
    }

    pub fn can_send(&self, r: &Room) -> bool {
        !self.sending && !self.ready(r).is_empty() && self.bad(r).is_empty()
    }

    /// The suggestions under the field (web `options`): people you share rooms with whose name or email has the
    /// typed text (at most 5, the picked ones left out), then the typed email itself when it is one.
    pub fn options(&self, r: &Room) -> Vec<Opt> {
        let q = self.typed();
        if q.is_empty() {
            return vec![];
        }
        let mut out: Vec<Opt> = r
            .friends
            .iter()
            .filter(|(e, n)| !self.picked.contains(e) && (e.contains(&q) || n.to_lowercase().contains(&q)))
            .take(5)
            .map(|(e, _)| Opt { email: e.clone(), state: r.state(e), typed: false })
            .collect();
        if is_email(&q) && r.friend(&q).is_none() && !self.picked.contains(&q) {
            out.push(Opt { email: q, state: None, typed: true });
        }
        out
    }

    pub fn add(&mut self, emails: Vec<String>) {
        for e in emails {
            if !self.picked.contains(&e) {
                self.failures.retain(|(f, _)| *f != e);
                self.picked.push(e);
            }
        }
        self.query.clear();
        self.list_open = false;
        self.active = 0;
    }

    pub fn remove(&mut self, email: &str) {
        self.picked.retain(|e| e != email);
        self.failures.retain(|(f, _)| f != email);
    }

    /// After the field changed (web `oninput`): a separator after an email, or a pasted list, makes chips at once.
    pub fn changed(&mut self) {
        if self.query.contains(|c: char| c.is_whitespace() || c == ',' || c == ';') && self.query.contains('@') {
            let list = split_emails(&self.query);
            self.add(list);
            return;
        }
        self.active = 0;
        self.list_open = !self.typed().is_empty();
    }

    /// Enter in the field (web `onkeydown`): the highlighted suggestion, else what was typed as chips, else send.
    /// True: send now.
    pub fn enter(&mut self, r: &Room) -> bool {
        let option = if self.list_open { self.options(r).into_iter().nth(self.active) } else { None };
        match option {
            Some(o) if o.state.is_none() => self.add(vec![o.email]),
            _ if !self.typed().is_empty() => {
                let list = split_emails(&self.query);
                self.add(list);
            }
            _ => return self.can_send(r),
        }
        false
    }

    pub fn step(&mut self, r: &Room, down: bool) {
        let n = self.options(r).len();
        if self.list_open && n > 0 {
            self.active = if down { (self.active + 1).min(n - 1) } else { self.active.saturating_sub(1) };
        }
    }

    /// The line under the field (web `hint`): what is wrong in red, else what happens to newcomers, else the tip.
    pub fn hint(&self, r: &Room) -> (bool, String) {
        let bad = self.bad(r);
        match bad.as_slice() {
            [one] => {
                let issue = r.issue(one).map(issue_label).unwrap_or_default().to_lowercase();
                (true, trf("{email}: {issue}. Corrija ou remova para enviar.", &[("email", one), ("issue", &issue)]))
            }
            [_, _, ..] => (true, trf("{n} itens com problema (em vermelho). Corrija ou remova para enviar.", &[("n", &bad.len().to_string())])),
            [] if self.picked.iter().any(|e| r.friend(e).is_none()) => {
                (false, tr("Quem ainda não usa o deco.chat recebe o convite por email e cria a conta ao entrar.").into())
            }
            [] if !r.friends.is_empty() => (false, tr("Sugestões: pessoas com quem você já divide salas. Cole uma lista de emails de uma vez.").into()),
            [] => (false, tr("Cole uma lista de emails de uma vez.").into()),
        }
    }

    /// The main button (web `data-invite-send`).
    pub fn send_label(&self, r: &Room) -> String {
        let n = self.ready(r).len();
        if self.sending {
            tr("Enviando…").into()
        } else if !self.failures.is_empty() {
            tr("Tentar de novo").into()
        } else if n > 1 {
            trf("Enviar {n} convites", &[("n", &n.to_string())])
        } else {
            tr("Enviar convites").into()
        }
    }

    /// A send answered (`sent`, and `failed` with why): the failed stay as chips, with the reasons over the field.
    /// True: everything went, the dialog closes.
    pub fn answered(&mut self, failed: Vec<(String, String)>) -> bool {
        self.sending = false;
        self.picked.retain(|e| failed.iter().any(|(f, _)| f == e));
        self.failures = failed.into_iter().map(|(e, why)| (e, issue_text(&why))).collect();
        self.failures.is_empty()
    }
}

/// What the send job answers: {sent: [email], failed: [[email, why]]}.
fn parse_answer(v: &Value) -> (Vec<String>, Vec<(String, String)>) {
    let sent = v["sent"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect();
    let failed = v["failed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| Some((f[0].as_str()?.to_string(), f[1].as_str().unwrap_or("").to_string())))
        .collect();
    (sent, failed)
}

fn caption(ui: &mut egui::Ui, text: &str, icon: Option<Icon>, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let mut x = r.left();
    if let Some(i) = icon {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, r.center().y), Vec2::splat(14.0)), i, 14.0, p.muted_fg);
        x += 20.0;
    }
    ui.painter().text(pos2(x, r.center().y), Align2::LEFT_CENTER, text, ds::font(12.0, ds::weight::SEMIBOLD), p.muted_fg);
    ui.add_space(6.0);
}

fn separator(ui: &mut egui::Ui, p: &Palette) {
    ui.add_space(16.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, p.border));
    ui.add_space(16.0);
}

fn wrapped(ui: &mut egui::Ui, text: &str, size: f32, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), FontId::proportional(size), color, width);
    job.wrap.max_width = width;
    ui.fonts_mut(|f| f.layout_job(job))
}

fn truncated(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

impl App {
    /// The access card's "Convidar pessoas": the dialog, empty.
    pub(crate) fn open_invite(&mut self) {
        self.nav.status = None;
        self.nav.invite = Some(Invite::default());
    }

    /// The invite send answered (panels.rs nav_frame): close on all sent, the web's pill for what went.
    pub(crate) fn invite_sent(&mut self, r: Result<Value, String>) {
        let (sent, failed) = match &r {
            Ok(v) => parse_answer(v),
            Err(e) => (vec![], self.nav.invite.as_ref().map(|d| d.picked.iter().map(|p| (p.clone(), e.clone())).collect()).unwrap_or_default()),
        };
        let live = self.room.as_ref().and_then(|r| r.live.clone());
        let name = |e: &str| live.as_ref().map(|l| l.name(e)).unwrap_or_else(|| e.split('@').next().unwrap_or(e).to_string());
        if let Some(text) = sent_notice(&sent, name) {
            self.say(text);
        }
        if let Some(d) = self.nav.invite.as_mut()
            && d.answered(failed)
        {
            self.nav.invite = None;
        }
        if !sent.is_empty()
            && let Some(room) = self.room_id.clone()
        {
            self.tx.send(crate::Cmd::Room(room)).ok();
        }
    }

    /// Once a frame while it is open: the modal over the window.
    pub(crate) fn invite_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut d) = self.nav.invite.take() else { return };
        let (Some(room), Some(id)) = (self.room.clone(), self.room_id.clone()) else { return };
        let live = room.live.clone().unwrap_or_default();
        let members: Vec<String> = if room.live.is_some() { live.members.clone() } else { room.members.iter().map(|m| m.split(' ').next().unwrap_or(m).to_string()).collect() };
        let contacts = self.contacts.clone();
        let r = Room { members: &members, invited: &live.invited, declined: &live.declined, friends: &contacts };
        let name_of = |e: &str| if room.live.is_some() { live.name(e) } else { e.split('@').next().unwrap_or(e).to_string() };
        let label = |e: &str| r.friend(e).map(String::from).unwrap_or_else(|| name_of(e));
        let busy = self.nav.busy;
        let org = self.nav.org.as_ref().filter(|(x, _)| *x == id).map(|(_, v)| v.clone());
        let domain = org.as_ref().and_then(|o| o["domain"].as_str().filter(|s| !s.is_empty()).map(String::from)).filter(|_| !id.starts_with("dm"));
        let link = format!("{}/b/{id}", jobs::origin());
        let mut close = false;
        let mut send = false;
        let mut org_click = false;
        let mut act: Option<(&'static str, String)> = None;
        let title = trf("Convidar para #{room}", &[("room", &room.title)]);
        let modal = DsDialog::new("invite_dialog")
            .title(title)
            .description(tr("Quem você convidar recebe um email e entra na sala com um clique."))
            .close_label(tr("Fechar"))
            .width(520.0)
            .busy(d.sending)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                let w = ui.available_width();

                // ---- what failed last time (web data-invite-failures) ----
                if !d.failures.is_empty() {
                    let head = if d.failures.len() == 1 { tr("Não consegui enviar 1 convite.").to_string() } else { trf("Não consegui enviar {n} convites.", &[("n", &d.failures.len().to_string())]) };
                    let mut lines = vec![(head, true)];
                    lines.extend(d.failures.iter().map(|(e, why)| (format!("{e}: {why}"), false)));
                    let gs: Vec<_> = lines.iter().map(|(t, _)| wrapped(ui, t, 14.0, p.bad, w - 46.0)).collect();
                    let h = gs.iter().map(|g| g.size().y).sum::<f32>() + 20.0;
                    let (b, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    ui.painter().rect_filled(b, radius::MD, p.bad.gamma_multiply(0.1));
                    icons::paint(ui.painter(), Rect::from_min_size(pos2(b.left() + 12.0, b.top() + 12.0), Vec2::splat(16.0)), Icon::CircleAlert, 16.0, p.bad);
                    let mut y = b.top() + 10.0;
                    for g in gs {
                        let gh = g.size().y;
                        ui.painter().galley(pos2(b.left() + 38.0, y), g, p.bad);
                        y += gh;
                    }
                    self.hits.insert("invite_failures".into(), b);
                    ui.add_space(16.0);
                }

                // ---- Pessoas: the chips and the field ----
                caption(ui, tr("Pessoas"), None, p);
                let bad = d.bad(&r);
                let font = FontId::proportional(13.0);
                let chip_label = |e: &str| if r.friend(e).is_some() { label(e) } else { e.to_string() };
                let chips: Vec<(String, std::sync::Arc<egui::Galley>)> = d.picked.iter().map(|e| (e.clone(), truncated(ui, &chip_label(e), font.clone(), p.foreground, w - 80.0))).collect();
                // flow: 28 high chips, 6 apart, the input (at least 144 wide) after them
                let (pad, gap, row_h) = (8.0, 6.0, 28.0);
                let inner = w - 2.0 * pad;
                let mut places = vec![];
                let (mut x, mut y) = (0.0f32, 0.0f32);
                for (_, g) in &chips {
                    let cw = 2.0 + 22.0 + 6.0 + g.size().x + 4.0 + 20.0 + 4.0;
                    if x > 0.0 && x + cw > inner {
                        x = 0.0;
                        y += row_h + gap;
                    }
                    places.push(Rect::from_min_size(pos2(x, y), vec2(cw, row_h)));
                    x += cw + gap;
                }
                if x > 0.0 && x + 144.0 > inner {
                    x = 0.0;
                    y += row_h + gap;
                }
                let input_at = Rect::from_min_max(pos2(x, y), pos2(inner, y + row_h));
                let h = (y + row_h + 2.0 * pad).max(44.0);
                let (field, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let origin = field.min + vec2(pad, (h - (y + row_h)) / 2.0);
                let focused = ui.memory(|m| m.has_focus(egui::Id::new("invite_query")));
                let stroke = if !bad.is_empty() { p.bad } else if focused { p.foreground } else { p.border };
                ui.painter().rect(field, radius::MD, p.card, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
                if focused {
                    let ring = if bad.is_empty() { p.foreground.gamma_multiply(0.1) } else { p.bad.gamma_multiply(0.15) };
                    ui.painter().rect_stroke(field.expand(1.5), radius::MD + 1.5, Stroke::new(3.0, ring), egui::StrokeKind::Outside);
                }
                self.hits.insert("invite_field".into(), field);
                let mut unpick = None;
                for ((email, g), at) in chips.into_iter().zip(places) {
                    let c = at.translate(origin.to_vec2());
                    let issue = r.issue(&email).is_some();
                    let (fill, ink) = if issue { (p.bad.gamma_multiply(0.1), p.bad) } else { (p.muted, p.foreground) };
                    ui.painter().rect_filled(c, 14.0, fill);
                    crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(pos2(c.left() + 13.0, c.center().y), Vec2::splat(22.0)), &email);
                    ui.painter().galley(pos2(c.left() + 30.0, c.center().y - g.size().y / 2.0), g, ink);
                    let xb = Rect::from_center_size(pos2(c.right() - 14.0, c.center().y), Vec2::splat(20.0));
                    let xr = ui.interact(xb, egui::Id::new(("invite_chip_x", &email)), if d.sending { Sense::hover() } else { Sense::click() });
                    let xr = xr.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(trf("Remover {email}", &[("email", &email)]));
                    if xr.hovered() {
                        ui.painter().circle_filled(xb.center(), 10.0, p.border);
                    }
                    icons::paint(ui.painter(), xb.shrink(4.0), Icon::X, 12.0, if xr.hovered() { p.foreground } else { p.muted_fg });
                    self.hits.insert(format!("invite_chip:{email}"), c);
                    if xr.clicked() {
                        unpick = Some(email);
                    }
                }
                if let Some(e) = unpick {
                    d.remove(&e);
                    ui.memory_mut(|m| m.request_focus(egui::Id::new("invite_query")));
                }
                // keys the field must not see: Enter (it would lose focus), ↑ ↓ (the suggestions), Esc on an open list
                let (mut enter, mut up, mut down, mut esc) = (false, false, false, false);
                if focused {
                    ui.input_mut(|i| {
                        i.events.retain(|e| match e {
                            egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none() => {
                                enter = true;
                                false
                            }
                            egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. } if d.list_open => {
                                up = true;
                                false
                            }
                            egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. } if d.list_open => {
                                down = true;
                                false
                            }
                            egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } if d.list_open => {
                                esc = true;
                                false
                            }
                            _ => true,
                        })
                    });
                }
                let was_empty = d.query.is_empty();
                let backspace = focused && was_empty && ui.input(|i| i.key_pressed(egui::Key::Backspace));
                let hint = if d.picked.is_empty() { tr("Nome ou email — separe vários com vírgula") } else { "" };
                let input_rect = input_at.translate(origin.to_vec2());
                let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(input_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
                let before = d.query.clone();
                let te = egui::TextEdit::singleline(&mut d.query)
                    .id(egui::Id::new("invite_query"))
                    .hint_text(egui::RichText::new(hint).color(p.subtle_fg))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(4, 0))
                    .desired_width(f32::INFINITY)
                    .font(ds::body(ds::weight::REGULAR));
                let resp = fui.add_enabled(!d.sending, te);
                if !resp.has_focus() && !d.sending && !ui.memory(|m| m.focused().is_some()) {
                    resp.request_focus();
                }
                if d.query != before {
                    d.changed();
                }
                if backspace && let Some(last) = d.picked.last().cloned() {
                    d.remove(&last);
                }
                if esc {
                    d.list_open = false;
                }
                if up || down {
                    d.step(&r, down);
                }
                if enter && d.enter(&r) {
                    send = true;
                }

                // ---- the suggestions (web data-invite-suggestions) ----
                if d.list_open {
                    let options = d.options(&r);
                    ui.add_space(4.0);
                    let rows = options.len().max(1);
                    let lh = if options.is_empty() { 52.0 } else { 44.0 * rows as f32 };
                    let (list, _) = ui.allocate_exact_size(vec2(w, lh + 8.0), Sense::hover());
                    ui.painter().rect(list, radius::MD, p.popover, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    self.hits.insert("invite_suggestions".into(), list);
                    if options.is_empty() {
                        let q = d.query.trim().to_string();
                        ui.painter().text(pos2(list.left() + 12.0, list.top() + 18.0), Align2::LEFT_CENTER, trf("Ninguém com “{q}”.", &[("q", &q)]), FontId::proportional(14.0), p.muted_fg);
                        let g = truncated(ui, tr("Digite o email completo para convidar quem ainda não usa o deco.chat."), FontId::proportional(12.0), p.muted_fg, w - 24.0);
                        ui.painter().galley(pos2(list.left() + 12.0, list.top() + 30.0), g, p.muted_fg);
                    }
                    let mut chose = None;
                    for (i, o) in options.iter().enumerate() {
                        let row = Rect::from_min_size(pos2(list.left() + 4.0, list.top() + 4.0 + 44.0 * i as f32), vec2(w - 8.0, 44.0));
                        let resp = ui.interact(row, egui::Id::new(("invite_option", &o.email)), if o.state.is_some() { Sense::hover() } else { Sense::click() });
                        if resp.hovered() && o.state.is_none() {
                            d.active = i;
                        }
                        if i == d.active && o.state.is_none() {
                            ui.painter().rect_filled(row, radius::SM, p.accent);
                        }
                        let fade = |c: Color32| if o.state.is_some() { c.gamma_multiply(0.45) } else { c };
                        let right = match o.state {
                            Some(State::Member) => tr("já está na sala"),
                            Some(State::Invited) => tr("já convidado"),
                            None if i == d.active => tr("Enter"),
                            None => "",
                        };
                        let rg = ui.painter().layout_no_wrap(right.to_string(), FontId::proportional(12.0), p.subtle_fg);
                        let text_w = row.width() - 44.0 - rg.size().x - 16.0;
                        if o.typed {
                            ui.painter().circle_filled(pos2(row.left() + 20.0, row.center().y), 12.0, p.muted);
                            icons::paint(ui.painter(), Rect::from_center_size(pos2(row.left() + 20.0, row.center().y), Vec2::splat(14.0)), Icon::AtSign, 14.0, p.muted_fg);
                            let g = truncated(ui, &trf("Convidar {email} por email", &[("email", &o.email)]), FontId::proportional(14.0), p.foreground, text_w);
                            ui.painter().galley(pos2(row.left() + 40.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                        } else {
                            crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(pos2(row.left() + 20.0, row.center().y), Vec2::splat(24.0)), &o.email);
                            let n = label(&o.email);
                            let g = truncated(ui, &n, FontId::proportional(14.0), fade(p.foreground), text_w);
                            if n != o.email {
                                let e = truncated(ui, &o.email, FontId::proportional(12.0), fade(p.muted_fg), text_w);
                                let top = row.center().y - (g.size().y + e.size().y) / 2.0;
                                let gh = g.size().y;
                                ui.painter().galley(pos2(row.left() + 40.0, top), g, fade(p.foreground));
                                ui.painter().galley(pos2(row.left() + 40.0, top + gh), e, fade(p.muted_fg));
                            } else {
                                ui.painter().galley(pos2(row.left() + 40.0, row.center().y - g.size().y / 2.0), g, fade(p.foreground));
                            }
                        }
                        ui.painter().galley(pos2(row.right() - 8.0 - rg.size().x, row.center().y - rg.size().y / 2.0), rg, p.subtle_fg);
                        self.hits.insert(format!("invite_option:{}", o.email), row);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && o.state.is_none() {
                            chose = Some(o.email.clone());
                        }
                    }
                    if let Some(e) = chose {
                        d.add(vec![e]);
                        ui.memory_mut(|m| m.request_focus(egui::Id::new("invite_query")));
                    }
                }
                ui.add_space(6.0);
                let (err, text) = d.hint(&r);
                let g = wrapped(ui, &text, 12.0, if err { p.bad } else { p.muted_fg }, w);
                let (hr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(hr.min, g, if err { p.bad } else { p.muted_fg });
                self.hits.insert("invite_hint".into(), hr);

                separator(ui, p);

                // ---- the room's link and "Aberta pra @domínio" ----
                caption(ui, tr("Ou mande o link da sala"), Some(Icon::Link), p);
                let (lr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                ui.painter().rect(lr, radius::MD, p.muted, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let copied = d.link_copied.is_some_and(|t| t.elapsed() < Duration::from_millis(1600));
                if copied {
                    ui.ctx().request_repaint_after(Duration::from_millis(200));
                }
                let b = Button::new(if copied { tr("Copiado!") } else { tr("Copiar link") }).variant(Variant::Secondary).size(ButtonSize::Xs).leading(if copied { Icon::Check } else { Icon::Copy });
                let bw = b.measure(ui).x;
                let brect = Rect::from_min_size(pos2(lr.right() - 4.0 - bw, lr.center().y - 12.0), vec2(bw, 24.0));
                let g = truncated(ui, &link, FontId::monospace(12.0), p.muted_fg, brect.left() - lr.left() - 20.0);
                ui.painter().galley(pos2(lr.left() + 12.0, lr.center().y - g.size().y / 2.0), g, p.muted_fg);
                if ui.put(brect, b).clicked() {
                    ui.ctx().copy_text(link.clone());
                    d.link_copied = Some(Instant::now());
                }
                self.hits.insert("invite_copy_link".into(), brect);
                if let Some(dom) = &domain {
                    let open = org.as_ref().is_some_and(|o| o["org"].is_string());
                    ui.add_space(8.0);
                    let explain = if open {
                        trf("Quem tem email @{domain} entra direto pelo link. Outros pedem pra entrar e alguém da sala libera.", &[("domain", dom)])
                    } else {
                        tr("Quem abrir o link pede pra entrar e alguém da sala libera.").into()
                    };
                    let eg = wrapped(ui, &explain, 12.0, p.muted_fg, w - 72.0);
                    let h = (20.0 + eg.size().y + 4.0).max(40.0);
                    let (orow, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(orow.left() + 10.0, orow.center().y), Vec2::splat(16.0)), Icon::Users, 16.0, p.muted_fg);
                    let top = orow.center().y - (20.0 + eg.size().y) / 2.0;
                    ui.painter().text(pos2(orow.left() + 28.0, top + 10.0), Align2::LEFT_CENTER, trf("Aberta pra @{domain}", &[("domain", dom)]), ds::body(ds::weight::REGULAR), p.foreground);
                    ui.painter().galley(pos2(orow.left() + 28.0, top + 20.0), eg, p.muted_fg);
                    let sw = Rect::from_min_size(pos2(orow.right() - 34.0, orow.center().y - 9.0), vec2(32.0, 18.0));
                    crate::people::switch(ui.painter(), sw, open, !busy, p);
                    self.hits.insert("invite_org_switch".into(), sw);
                    if !busy && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        org_click = true;
                    }
                }

                separator(ui, p);

                // ---- Convites pendentes ----
                caption(ui, &trf("Convites pendentes · {n}", &[("n", &live.invited.len().to_string())]), None, p);
                if live.invited.is_empty() {
                    let g = wrapped(ui, tr("Nenhum convite pendente. Quem você convidar aparece aqui até aceitar."), 14.0, p.muted_fg, w - 48.0);
                    let (b, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
                    ui.painter().rect_stroke(b, radius::MD, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(b.left() + 20.0, b.center().y), Vec2::splat(16.0)), Icon::AtSign, 16.0, p.muted_fg);
                    ui.painter().galley(pos2(b.left() + 38.0, b.center().y - g.size().y / 2.0), g, p.muted_fg);
                    self.hits.insert("invite_pending_empty".into(), b);
                }
                for email in &live.invited {
                    let declined = live.declined.contains(email);
                    let (row, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                    let hot = resp.hovered() || ui.rect_contains_pointer(row);
                    if hot {
                        ui.painter().rect_filled(row, radius::MD, p.accent);
                    }
                    crate::avatar::paint(ui.ctx(), ui.painter(), Rect::from_center_size(pos2(row.left() + 14.0, row.center().y), Vec2::splat(24.0)), email);
                    let mut x = row.right() - 4.0;
                    let small = |ui: &mut egui::Ui, x: f32, text: &str, v: Variant, key: &str| {
                        let b = Button::new(text).variant(v).size(ButtonSize::Xs).enabled(!busy);
                        let bw = b.measure(ui).x;
                        let rect = Rect::from_min_size(pos2(x - bw, row.center().y - 12.0), vec2(bw, 24.0));
                        let clicked = ui.put(rect, b.id(egui::Id::new((key, email)))).clicked();
                        (rect, clicked)
                    };
                    if d.confirming.as_deref() == Some(email.as_str()) {
                        let (keep, k) = small(ui, x, tr("Manter"), Variant::Ghost, "invite_keep");
                        let (cancel, c) = small(ui, keep.left() - 4.0, tr("Cancelar convite"), Variant::Destructive, "invite_cancel_confirm");
                        self.hits.insert("invite_cancel_confirm".into(), cancel);
                        if k {
                            d.confirming = None;
                        }
                        if c {
                            act = Some(("remove", email.clone()));
                            d.confirming = None;
                        }
                        x = cancel.left() - 4.0;
                    } else {
                        if hot && self.live {
                            let xb = Rect::from_center_size(pos2(x - 12.0, row.center().y), Vec2::splat(24.0));
                            let xr = ui.interact(xb, egui::Id::new(("invite_cancel", email)), Sense::click()).ds_tooltip(trf("Cancelar convite de {email}", &[("email", email)]));
                            if xr.hovered() {
                                ui.painter().rect_filled(xb, radius::SM, p.bad.gamma_multiply(0.1));
                            }
                            icons::paint(ui.painter(), xb.shrink(5.0), Icon::X, 14.0, if xr.hovered() { p.bad } else { p.muted_fg });
                            if !busy && xr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                d.confirming = Some(email.clone());
                            }
                            x = xb.left() - 2.0;
                            if !declined {
                                let (rs, rc) = small(ui, x, tr("reenviar"), Variant::Ghost, "invite_resend");
                                if rc {
                                    act = Some(("resend", email.clone()));
                                }
                                let was = d.copied.as_ref().is_some_and(|(e, t)| e == email && t.elapsed() < Duration::from_millis(1600));
                                let (cp, cc) = small(ui, rs.left() - 2.0, if was { tr("copiado!") } else { tr("copiar") }, Variant::Ghost, "invite_copy");
                                if cc {
                                    ui.ctx().copy_text(crate::people::invite_message(&room.title, &id, email, &jobs::origin()));
                                    d.copied = Some((email.clone(), Instant::now()));
                                }
                                x = cp.left() - 4.0;
                            }
                        }
                        let t = if declined { tr("recusou") } else { tr("aguardando") };
                        let g = ui.painter().layout_no_wrap(t.into(), FontId::proportional(12.0), if declined { p.bad } else { p.muted_fg });
                        let b = Rect::from_min_size(pos2(x - g.size().x - 16.0, row.center().y - 11.0), vec2(g.size().x + 16.0, 22.0));
                        ui.painter().rect(b, 11.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                        ui.painter().galley(b.center() - g.size() / 2.0, g, if declined { p.bad } else { p.muted_fg });
                        x = b.left() - 8.0;
                    }
                    let n = name_of(email);
                    let tw = x - row.left() - 34.0;
                    let g = truncated(ui, &n, FontId::proportional(14.0), p.foreground, tw);
                    if n != *email {
                        let e = truncated(ui, email, FontId::proportional(12.0), p.muted_fg, tw);
                        let top = row.center().y - (g.size().y + e.size().y) / 2.0;
                        let gh = g.size().y;
                        ui.painter().galley(pos2(row.left() + 34.0, top), g, p.foreground);
                        ui.painter().galley(pos2(row.left() + 34.0, top + gh), e, p.muted_fg);
                    } else {
                        ui.painter().galley(pos2(row.left() + 34.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                    }
                    self.hits.insert(format!("invite_row:{email}"), row);
                }
                // a resend or cancel that failed says why (red only for a failure)
                if let Some(n) = &self.nav.notice
                    && crate::people::notice_tone(self.nav.wrote.as_ref()) == crate::people::Tone::Bad
                    && matches!(self.nav.wrote, Some(("resend" | "remove", _)))
                {
                    ui.add_space(4.0);
                    let g = wrapped(ui, n, 12.0, p.bad, w);
                    let (rr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(rr.min, g, p.bad);
                }

                // ---- the foot: how many, Cancelar, Enviar ----
                ui.add_space(16.0);
                let (foot, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
                ui.painter().hline((foot.left() - ds::dialog::PAD)..=(foot.right() + ds::dialog::PAD), foot.top(), Stroke::new(1.0, p.border));
                ui.add_space(14.0);
                let ready = d.ready(&r).len();
                let can = d.can_send(&r) && !busy;
                ui.allocate_ui_with_layout(vec2(w, 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let sb = ui.add(Button::new(d.send_label(&r)).enabled(can));
                    self.hits.insert("invite_send".into(), sb.rect);
                    if sb.clicked() {
                        send = true;
                    }
                    if ui.add(Button::new(tr("Cancelar")).variant(Variant::Ghost).enabled(!d.sending)).clicked() {
                        close = true;
                    }
                    let left = ui.available_rect_before_wrap();
                    let g = truncated(ui, &selected_label(ready), FontId::proportional(12.0), p.muted_fg, left.width());
                    ui.painter().galley(pos2(left.left(), left.center().y - g.size().y / 2.0), g, p.muted_fg);
                });
            });
        self.hits.insert("invite_dialog".into(), modal.rect);
        if modal.close {
            close = true;
        }
        if org_click {
            let open = org.as_ref().is_some_and(|o| o["org"].is_string());
            let room = id.clone();
            self.person_write("org", format!("{room} {}", !open), move |pe| pe.api_post(&format!("/api/books/{room}/org"), json!({"open": !open})));
        }
        if let Some((action, email)) = act {
            self.people_write(action, &email);
        }
        if send && d.can_send(&r) && !busy {
            let emails = d.ready(&r);
            d.sending = true;
            d.failures.clear();
            let rid = id.clone();
            let sent = self.person_write("invite", emails.join(","), move |pe| {
                let (mut sent, mut failed) = (vec![], vec![]);
                for e in emails {
                    match pe.api_post(&format!("/api/books/{rid}/members"), json!({"email": e})) {
                        Ok(_) => sent.push(e),
                        Err(err) => failed.push(json!([e, err.to_string()])),
                    }
                }
                Ok(json!({"sent": sent, "failed": failed}))
            });
            if !sent {
                d.sending = false; // a probe that doesn't write swallowed it
            }
        }
        if !close {
            self.nav.invite = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::trf_in;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn chips_from_a_pasted_list() {
        assert_eq!(split_emails(" A@x.com, b@y.com;<c@z.io>\n a@x.com "), s(&["a@x.com", "b@y.com", "c@z.io"]));
        assert!(is_email("ana@example.test"));
        for bad in ["ana", "ana@", "@x.com", "ana@x", "ana@x.", "ana@.x", "a b@x.com", "a@b@x.com"] {
            assert!(!is_email(bad), "{bad}");
        }
        let mut d = Invite { query: "gabi@example.test,".into(), ..Default::default() };
        d.changed();
        assert_eq!((d.picked.clone(), d.query.as_str(), d.list_open), (s(&["gabi@example.test"]), "", false), "a separator after an email makes a chip");
        d.query = "bi".into();
        d.changed();
        assert!(d.list_open && d.picked.len() == 1, "typing opens the suggestions");
    }

    #[test]
    fn modal_state_as_the_web() {
        let members = s(&["ana@x.com", "bia@x.com", "davi@x.com"]);
        let invited = s(&["davi@x.com", "eva@x.com"]);
        let declined = s(&["eva@x.com"]);
        let friends = vec![("bia@x.com".to_string(), "Bia".to_string()), ("davi@x.com".to_string(), "Davi".to_string()), ("caio@x.com".to_string(), "Caio".to_string())];
        let r = Room { members: &members, invited: &invited, declined: &declined, friends: &friends };
        assert_eq!(r.issue("bia@x.com"), Some(Issue::Member));
        assert_eq!(r.issue("davi@x.com"), None, "a waiting invite goes again");
        assert_eq!(r.issue("nope"), Some(Issue::Invalid));
        assert_eq!((r.state("bia@x.com"), r.state("davi@x.com"), r.state("eva@x.com"), r.state("caio@x.com")), (Some(State::Member), Some(State::Invited), None, None));

        let mut d = Invite::default();
        assert!(!d.can_send(&r));
        assert_eq!(d.hint(&r), (false, tr("Sugestões: pessoas com quem você já divide salas. Cole uma lista de emails de uma vez.").to_string()));
        // suggestions: by name or email, then the typed email
        d.query = "ca".into();
        d.changed();
        assert_eq!(d.options(&r), vec![Opt { email: "caio@x.com".into(), state: None, typed: false }]);
        assert!(!d.enter(&r), "Enter picks the highlighted suggestion");
        assert_eq!(d.picked, s(&["caio@x.com"]));
        d.query = "new@y.com".into();
        d.changed();
        assert_eq!(d.options(&r), vec![Opt { email: "new@y.com".into(), state: None, typed: true }]);
        d.enter(&r);
        assert_eq!(d.picked, s(&["caio@x.com", "new@y.com"]));
        assert_eq!(d.hint(&r).0, false);
        assert_eq!(d.ready(&r).len(), 2);
        assert!(d.enter(&r), "Enter on an empty field sends");
        // a bad chip blocks the send and says why in red
        d.add(vec!["bia@x.com".into()]);
        assert!(!d.can_send(&r));
        assert!(d.hint(&r).0);
        d.remove("bia@x.com");
        // the answer: the failed stay as chips with the server's reason in words
        d.sending = true;
        assert!(!d.answered(vec![("new@y.com".into(), "already-member".into())]));
        assert_eq!((d.picked.clone(), d.sending), (s(&["new@y.com"]), false));
        assert_eq!(d.failures, vec![("new@y.com".to_string(), tr("Esta pessoa já está na sala.").to_string())]);
        assert_eq!(d.send_label(&r), tr("Tentar de novo"));
        assert!(d.answered(vec![]), "all sent: it closes");
        assert!(d.picked.is_empty());
    }

    #[test]
    fn success_copy_as_the_web() {
        let name = |e: &str| e.split('@').next().unwrap().to_string();
        assert_eq!(sent_notice(&[], name), None);
        assert_eq!(sent_notice(&s(&["gabi@x.com"]), name), Some(trf("Convite enviado para {name}", &[("name", "gabi")])));
        assert_eq!(sent_notice(&s(&["a@x.com", "b@x.com"]), name), Some(trf("{n} convites enviados", &[("n", "2")])));
        assert_eq!(trf_in(false, "Convite enviado para {name}", &[("name", "gabi")]), "Convite enviado para gabi");
        assert_eq!(trf_in(true, "Convite enviado para {name}", &[("name", "gabi")]), "Invite sent to gabi");
        assert_eq!(trf_in(true, "{n} convites enviados", &[("n", "3")]), "3 invites sent");
        assert_eq!(selected_label(0), tr("Nenhuma pessoa selecionada"));
        assert_eq!(selected_label(3), trf("{n} pessoas selecionadas", &[("n", "3")]));
        let (sent, failed) = parse_answer(&json!({"sent": ["a@x.com"], "failed": [["b@x.com", "nope"]]}));
        assert_eq!((sent, failed), (s(&["a@x.com"]), vec![("b@x.com".to_string(), "nope".to_string())]));
    }
}
