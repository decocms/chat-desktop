//! Decisões (inside the Doc pane, from the doc bar's ⋯) and the right pane's Lembretes, as the web's
//! (web/features/decisions/DecisionsPanel.svelte, reminders/RemindersPanel.svelte), from the room state's `decisions`
//! and `reminders`. Writes go as the person: `decision.del`, `reminder.enable`, `reminder.delete` by `room.command`;
//! a new or edited reminder is the room file `reminders/<name>.md` (uploaded as the web does), which the server reads
//! its schedule from.
//! (The web has no separate board any more: a thread's tasks and status are the board, written elsewhere.)

use crate::App;
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::md::semibold;
use crate::panels::{button, field, pane_header};
use crate::theme::Palette;
use crate::ds::tooltip::DsTooltip;
use egui::{Frame, Margin, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Board {
    /// The decision whose delete is being confirmed, and the one deleted (the bench's verdict).
    confirm: Option<i64>,
    deleted: Option<i64>,
    /// The reminder form: (name, text, the name is fixed because it edits an existing one).
    draft: Option<(String, String, bool)>,
    saving: bool,
    issue: Option<String>,
    /// Reminders whose text is unfolded, and the one whose delete is being confirmed.
    opened: Vec<String>,
    confirm_rem: Option<String>,
    /// The last reminder saved (the bench's verdict).
    saved: Option<String>,
}

fn decisions(app: &App) -> Vec<Value> {
    app.room
        .as_ref()
        .and_then(|r| r.live.as_ref())
        .map(|l| l.decisions.clone())
        .unwrap_or_default()
}

fn reminders(app: &App) -> Vec<Value> {
    app.room
        .as_ref()
        .and_then(|r| r.live.as_ref())
        .map(|l| l.reminders.clone())
        .unwrap_or_default()
}

/// The web's reminderFileName: no `.md`, no slashes.
pub fn file_name(name: &str) -> String {
    let n = name.trim();
    let n = n.strip_suffix(".md").or(n.strip_suffix(".MD")).unwrap_or(n);
    n.replace(['/', '\\'], "-")
}

pub(crate) fn empty(ui: &mut egui::Ui, title: &str, text: &str, p: &Palette) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(title)
                .font(semibold(15.0))
                .color(p.foreground),
        );
        ui.add_space(4.0);
        ui.label(RichText::new(text).size(13.0).color(p.muted_fg));
    });
    ui.add_space(12.0);
}

fn name_of(app: &App, email: &str) -> String {
    app.room.as_ref().and_then(|r| r.live.as_ref()).map_or_else(
        || email.split('@').next().unwrap_or(email).to_string(),
        |l| l.name(email),
    )
}

impl App {
    /// Decisões: one timeline, newest first, grouped by day; × deletes after a confirm.
    pub(crate) fn decisions_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let list = decisions(self);
        pane_header(ui, tr("Decisões"), Some(list.len()), p);
        if list.is_empty() {
            return empty(
                ui,
                tr("Nenhuma decisão ainda"),
                tr(
                    "O que a sala decide e cada aprovação, com quem decidiu e quando, pra ninguém precisar caçar no chat.",
                ),
                p,
            );
        }
        let today = chrono::Local::now().date_naive();
        let mut day = None;
        let mut del = None;
        for d in list.iter().rev() {
            let Some(at) =
                chrono::DateTime::from_timestamp_millis(d["ts"].as_f64().unwrap_or(0.0) as i64)
                    .map(|t| t.with_timezone(&chrono::Local))
            else {
                continue;
            };
            if day != Some(at.date_naive()) {
                day = Some(at.date_naive());
                let label = match (today - at.date_naive()).num_days() {
                    0 => tr("Hoje").to_string(),
                    1 => tr("Ontem").to_string(),
                    _ => at.format("%d/%m/%Y").to_string(),
                };
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.painter()
                        .circle_filled(ui.cursor().min + vec2(-12.0, 10.0), 4.0, p.border);
                    ui.label(RichText::new(label).font(semibold(14.0)).color(p.muted_fg));
                });
                ui.add_space(4.0);
            }
            let id = d["id"].as_i64().unwrap_or(-1);
            let approval = d["kind"].as_str() == Some("approval");
            let who = match d["email"].as_str() {
                Some(e) => format!(
                    "{}{}",
                    name_of(self, e),
                    if d["via"].is_string() {
                        format!(" · {}", tr("via agent"))
                    } else {
                        String::new()
                    }
                ),
                None => d["who"].as_str().unwrap_or("").to_string(),
            };
            let meta = format!(
                "{} · {who} · {}",
                tr(if approval { "aprovado" } else { "decidido" }),
                at.format("%H:%M")
            );
            let w = ui.available_width();
            let row = Frame::new()
                .inner_margin(Margin {
                    left: 40,
                    right: 36,
                    top: 10,
                    bottom: 10,
                })
                .show(ui, |ui| {
                    ui.set_width(w - 76.0);
                    ui.label(
                        RichText::new(d["text"].as_str().unwrap_or(""))
                            .size(14.0)
                            .color(p.foreground),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(meta).size(12.0).color(p.muted_fg));
                });
            let r = row.response.rect;
            let hover = ui.rect_contains_pointer(r);
            if hover {
                ui.painter()
                    .rect_filled(r, radius::MD, p.muted.gamma_multiply(0.6));
            }
            let dot = pos2(r.left() + 20.0, r.top() + 22.0);
            let (tone, icon) = if approval {
                (p.success, Icon::Check)
            } else {
                (p.series[4], Icon::Flag)
            };
            ui.painter()
                .circle(dot, 12.0, p.background, Stroke::new(1.0, p.border));
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(dot, Vec2::splat(13.0)),
                icon,
                13.0,
                tone,
            );
            self.hits.insert("decision_row".into(), r);
            let x = egui::Rect::from_center_size(
                pos2(r.right() - 18.0, r.top() + 22.0),
                Vec2::splat(28.0),
            );
            let xr = ui.interact(x, egui::Id::new(("ddel", id)), Sense::click());
            self.hits.insert("decision_del".into(), x);
            if hover || xr.hovered() || self.board.confirm == Some(id) {
                icons::paint(
                    ui.painter(),
                    x,
                    Icon::X,
                    16.0,
                    if xr.hovered() {
                        p.foreground
                    } else {
                        p.muted_fg
                    },
                );
            }
            if xr.ds_tooltip(tr("Apagar registro")).clicked() {
                self.board.confirm = Some(id);
            }
            if self.board.confirm == Some(id) {
                Frame::new()
                    .fill(p.muted)
                    .corner_radius(radius::CONTROL)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(tr("Apagar esse registro?")).font(semibold(14.0)));
                        ui.horizontal(|ui| {
                            if button(ui, tr("Cancelar"), false, p).clicked() {
                                self.board.confirm = None;
                            }
                            let ok = button(ui, tr("Apagar registro"), true, p);
                            self.hits.insert("decision_confirm".into(), ok.rect);
                            if ok.clicked() {
                                del = Some(id);
                            }
                        });
                    });
            }
        }
        if let Some(id) = del {
            self.board.confirm = None;
            self.board.deleted = Some(id);
            self.room_cmd(json!({"t": "decision.del", "id": id}));
        }
    }

    /// Lembretes: the room's reminders as cards (name.md, schedule, owner, on/off, edit, delete) and the form
    /// that saves `reminders/<name>.md`.
    pub(crate) fn reminders_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let list = reminders(self);
        let head = pane_header(ui, tr("Lembretes"), Some(list.len()), p);
        if self.board.draft.is_none() {
            let g = ui.painter().layout_no_wrap(
                tr("Novo lembrete").into(),
                semibold(13.0),
                p.primary_fg,
            );
            let r = egui::Rect::from_min_size(
                pos2(head.right() - g.size().x - 40.0, head.center().y - 16.0),
                vec2(g.size().x + 40.0, 32.0),
            );
            let resp = ui
                .interact(r, egui::Id::new("rem_new"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(r, radius::MD, p.primary);
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(
                    pos2(r.left() + 16.0, r.center().y),
                    Vec2::splat(16.0),
                ),
                Icon::Plus,
                14.0,
                p.primary_fg,
            );
            ui.painter().galley(
                pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0),
                g,
                p.primary_fg,
            );
            self.hits.insert("rem_new".into(), r);
            if resp.clicked() {
                self.board.draft = Some((String::new(), String::new(), false));
                self.board.issue = None;
            }
        }
        if !list.is_empty() {
            ui.label(
                RichText::new(tr(
                    "Quando o lembrete roda, o @vibe publica o texto aqui para seu agent.",
                ))
                .size(13.0)
                .color(p.muted_fg),
            );
            ui.add_space(8.0);
        }
        if self.board.draft.is_some() {
            self.reminder_form(ui, p);
        } else if list.is_empty() {
            return empty(
                ui,
                tr("Nenhum lembrete ainda"),
                tr(
                    "Algo que roda num horário. Na hora, o @vibe posta o texto na sala e seu Claude faz.",
                ),
                p,
            );
        }
        let (mut cmd, mut edit) = (None, None);
        for r in &list {
            let id = r["id"].as_str().unwrap_or("").to_string();
            let name = r["name"].as_str().filter(|n| !n.is_empty());
            let text = r["text"].as_str().unwrap_or("");
            let on = r["enabled"].as_bool().unwrap_or(false);
            let error = r["error"].as_str().filter(|e| !e.is_empty());
            let open = self.board.opened.contains(&id);
            let mut meta = String::new();
            if error.is_none() {
                meta.push_str(r["every"].as_str().or(r["cron"].as_str()).unwrap_or(""));
                if let (true, Some(next)) = (on, r["next_at"].as_f64()) {
                    if let Some(t) = chrono::DateTime::from_timestamp_millis(next as i64) {
                        meta.push_str(&format!(
                            " · {}",
                            trf(
                                "próximo {when}",
                                &[(
                                    "when",
                                    &t.with_timezone(&chrono::Local)
                                        .format("%a %d/%m %H:%M")
                                        .to_string()
                                )]
                            )
                        ));
                    }
                }
                meta.push_str(" · ");
            }
            meta.push_str(&trf(
                "de {who}",
                &[("who", &name_of(self, r["owner"].as_str().unwrap_or("")))],
            ));
            let card = Frame::new()
                .fill(p.card)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(12.0)
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let title = name.map_or_else(|| text.to_string(), |n| format!("{n}.md"));
                    let t = ui.add(
                        egui::Label::new(
                            RichText::new(format!("{}  {title}", if open { "▾" } else { "▸" }))
                                .font(semibold(14.0))
                                .color(p.foreground),
                        )
                        .sense(Sense::click()),
                    );
                    if t.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        if open {
                            self.board.opened.retain(|o| o != &id);
                        } else {
                            self.board.opened.push(id.clone());
                        }
                    }
                    ui.label(RichText::new(meta).size(12.0).color(p.muted_fg));
                    if let Some(e) = error {
                        ui.label(RichText::new(e).size(13.0).color(p.bad));
                    }
                    if open {
                        Frame::new()
                            .fill(p.muted)
                            .corner_radius(radius::MD)
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(text)
                                        .monospace()
                                        .size(12.0)
                                        .color(p.foreground),
                                );
                            });
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        // the web's Switch: a 32×18 track, the knob at the right when on
                        let (sw, resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
                        let usable = error.is_none();
                        ui.painter()
                            .rect_filled(sw, 9.0, if on { p.primary } else { p.border });
                        ui.painter().circle_filled(
                            pos2(
                                if on {
                                    sw.right() - 9.0
                                } else {
                                    sw.left() + 9.0
                                },
                                sw.center().y,
                            ),
                            7.0,
                            if on { p.primary_fg } else { p.background },
                        );
                        self.hits.insert("rem_on".into(), sw);
                        if usable
                            && resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            cmd = Some(json!({"t": "reminder.enable", "id": id, "on": !on}));
                        }
                        ui.label(RichText::new(tr("Ligado")).size(14.0).color(if usable {
                            p.foreground
                        } else {
                            p.muted_fg
                        }));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if button(ui, tr("Apagar lembrete"), false, p).clicked() {
                                self.board.confirm_rem = Some(id.clone());
                            }
                            if let Some(n) = name {
                                if button(ui, tr("Editar"), false, p).clicked() {
                                    edit = Some((n.to_string(), text.to_string()));
                                }
                            }
                        });
                    });
                    if self.board.confirm_rem.as_deref() == Some(&id) {
                        ui.add_space(8.0);
                        ui.label(RichText::new(tr("Apagar este lembrete?")).font(semibold(14.0)));
                        ui.horizontal(|ui| {
                            if button(ui, tr("Cancelar"), false, p).clicked() {
                                self.board.confirm_rem = None;
                            }
                            if button(ui, tr("Apagar lembrete"), true, p).clicked() {
                                cmd = Some(json!({"t": "reminder.delete", "id": id}));
                                self.board.confirm_rem = None;
                            }
                        });
                    }
                });
            if name == self.board.saved.as_deref() {
                self.hits.insert("rem_saved".into(), card.response.rect);
            }
            ui.add_space(12.0);
        }
        if let Some(c) = cmd {
            self.room_cmd(c);
        }
        if let Some((n, t)) = edit {
            self.board.draft = Some((n, t, true));
        }
    }

    fn reminder_form(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (mut save, mut cancel) = (false, false);
        Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(12.0).inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some((name, text, fixed)) = self.board.draft.as_mut() else { return };
            ui.label(RichText::new(tr("Nome")).font(semibold(14.0)));
            ui.add_enabled_ui(!*fixed, |ui| {
                let r = field(ui, name, tr("nome, ex.: relatorio-diario"), "rem_name", 1);
                self.hits.insert("rem_name".into(), r.rect);
            });
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Texto do lembrete")).font(semibold(14.0)));
            let r = field(ui, text, tr("Diga quando e o quê. Ex.: Todo dia às 8h: puxe os números de ontem e poste aqui o que mudou."), "rem_text", 4);
            self.hits.insert("rem_text".into(), r.rect);
            if let Some(e) = &self.board.issue {
                ui.label(RichText::new(e).size(13.0).color(p.bad));
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let s = button(ui, tr("Salvar"), true, p);
                self.hits.insert("rem_save".into(), s.rect);
                save = s.clicked() && !self.board.saving;
                cancel = button(ui, tr("Cancelar"), false, p).clicked();
            });
        });
        ui.add_space(12.0);
        if cancel {
            (self.board.draft, self.board.issue) = (None, None);
        }
        let (Some((name, text, _)), Some(room), true) =
            (self.board.draft.clone(), self.room_id.clone(), save)
        else {
            return;
        };
        let name = file_name(&name);
        if name.is_empty() || text.trim().is_empty() {
            return;
        }
        self.board.saving = true;
        self.board.issue = None;
        self.nav
            .jobs
            .write(Job::Write("reminder"), jobs::origin(), move |pe| {
                let r = pe.upload(
                    &room,
                    &format!("reminders/{name}.md"),
                    "text/markdown",
                    text.into_bytes(),
                )?;
                Ok(json!({"name": name, "answer": r}))
            });
    }

    /// The reminder upload's answer (from panels' job drain): the form closes; a server that could not read the
    /// schedule keeps it with the reason (the card shows it too).
    pub(crate) fn reminder_saved(&mut self, r: Result<Value, String>) {
        self.board.saving = false;
        match r {
            Ok(v) => {
                self.board.saved = v["name"].as_str().map(String::from);
                self.board.draft = None;
            }
            Err(e) => self.board.issue = Some(e),
        }
    }
}

/// The bench's decisions and reminders checks (DECO_PROBE): None = not there yet.
pub fn verdict(app: &App, name: &str, waited: bool) -> Option<(bool, String)> {
    let out = |ok: bool, d: String| if ok || waited { Some((ok, d)) } else { None };
    match name {
        "decisions_panel" => {
            let ids: Vec<i64> = decisions(app)
                .iter()
                .filter_map(|d| d["id"].as_i64())
                .collect();
            // deleted from the log inside the Doc pane (doc bar ⋯ → Decisões), not a pane of its own
            let gone = app.doc.decisions && app.show_doc && app.board.deleted.is_some_and(|d| !ids.contains(&d));
            out(
                gone,
                format!("in doc: {}, deleted {:?}, left {ids:?}", app.doc.decisions, app.board.deleted),
            )
        }
        "reminders_panel" => {
            let names: Vec<String> = reminders(app)
                .iter()
                .filter_map(|r| r["name"].as_str().map(String::from))
                .collect();
            let ok = app.board.draft.is_none()
                && names.iter().any(|n| n == "lembrete-do-desktop")
                && app.hits.contains_key("rem_saved");
            out(
                ok,
                format!(
                    "reminders: {names:?}, form open: {}",
                    app.board.draft.is_some()
                ),
            )
        }
        _ => Some((false, format!("unknown probe {name}"))),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reminder_file_names_as_the_web() {
        assert_eq!(super::file_name(" relatorio.md "), "relatorio");
        assert_eq!(super::file_name("a/b\\c"), "a-b-c");
    }
}
