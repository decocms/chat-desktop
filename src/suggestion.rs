//! A thread the chat suggests, with its proposed tasks (web room-sidebar/SuggestionPreview.svelte, shared/room.ts
//! SuggestionSchema, room-sidebar/session.ts `suggestion`). A room's `suggestions` (its state and `suggestions` events,
//! live.rs) open as the web's `pre:<n>` thread: a link with `?t=pre:<n>` shows the preview in the chat's place, on the
//! room's main. "Pedir pro meu agent" sends `suggestion {i, accept: true, expected}` (the room posts your request in
//! the main chat, your agent checks it and creates the thread); "Descartar" the same with `accept: false`. Both are
//! drawn as answered (the buttons off) until the room drops it, and the preview closes when it is gone.

use crate::App;
use crate::ds::button::{Button, Variant};
use crate::i18n::tr;
use crate::theme::Palette;
use egui::{Frame, Margin, RichText, Ui};
use serde_json::{Value, json};

/// shared/room.ts SuggestionSchema: {title, tasks, why?}.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Suggestion {
    pub title: String,
    pub tasks: Vec<String>,
    pub why: String,
}

impl Suggestion {
    pub fn of(v: &Value) -> Suggestion {
        Suggestion {
            title: v["title"].as_str().unwrap_or("").into(),
            tasks: v["tasks"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(Into::into)).collect()).unwrap_or_default(),
            why: v["why"].as_str().unwrap_or("").into(),
        }
    }
}

/// The web's `pre:<n>` thread: the suggestion's index.
pub fn index_of(thread: &str) -> Option<usize> {
    thread.strip_prefix("pre:").and_then(|n| n.parse().ok())
}

/// The command for an answer (web session.ts `suggestion`): the index and the suggestion as shown, so a list that
/// changed meanwhile refuses it ("suggestion changed").
pub fn answer(i: usize, accept: bool, shown: &Value) -> Value {
    json!({ "t": "suggestion", "i": i, "accept": accept, "expected": shown })
}

/// The preview open: its room, its index and the suggestion when opened (web `suggestionIdentity`); `answered`: sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub room: String,
    pub index: usize,
    pub shown: Option<Value>,
    pub answered: bool,
}

/// What the preview shows now: the suggestion at the index if it is still the one opened (the first frame takes it).
/// None: gone (answered, or the room's list changed): the preview closes.
pub fn current<'a>(open: &mut Open, list: &'a [Value]) -> Option<&'a Value> {
    let at = list.get(open.index)?;
    match &open.shown {
        None => {
            open.shown = Some(at.clone());
            Some(at)
        }
        Some(s) if s == at => Some(at),
        Some(_) => None,
    }
}

impl App {
    /// The preview in the chat's place, when the open room's `pre:<n>` is open; false: not drawn (the chat is).
    pub(crate) fn suggestion_preview(&mut self, ui: &mut Ui, room: &crate::api::Room, p: &Palette) -> bool {
        let Some(open) = self.suggestion.as_mut().filter(|o| o.room == room.room_id) else { return false };
        let list = room.live.as_ref().map(|l| l.suggestions.as_slice()).unwrap_or(&[]);
        if room.live.is_none() {
            return false;
        }
        let Some(v) = current(open, list).cloned() else {
            // gone after it showed (answered, or the list changed): closed; not there yet (the room's state is on its
            // way, or no such suggestion): the chat, as the web's `pre:<n>` past the list
            if open.shown.is_some() {
                self.suggestion = None;
            }
            return false;
        };
        let (index, busy) = (open.index, open.answered);
        let s = Suggestion::of(&v);
        let member = room.live.as_ref().is_some_and(|l| l.members.iter().any(|m| m == &self.me));
        let mut act = None;
        egui::CentralPanel::default().frame(Frame::new().fill(p.background)).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                // mx-auto max-w-2xl p-6 space-y-4, 14 px on 24
                let full = ui.available_width();
                let w = full.min(672.0);
                ui.horizontal_top(|ui| {
                ui.add_space(((full - w) / 2.0).max(0.0));
                Frame::new().inner_margin(Margin::same(24)).show(ui, |ui| {
                    ui.vertical(|ui| {
                    ui.set_width(w - 48.0);
                    ui.spacing_mut().item_spacing.y = 16.0;
                    let sm = crate::ds::text::SM.size;
                    ui.label(RichText::new(format!("✦ {}", tr("O chat sugere uma thread"))).size(crate::ds::text::XS.size).color(p.muted_fg));
                    ui.label(RichText::new(&s.title).font(crate::ds::font(crate::ds::text::BASE.size, crate::ds::weight::SEMIBOLD)).color(p.foreground));
                    let why = if s.why.is_empty() { tr("Ele viu isso na conversa e acha que vale virar uma thread, com as tarefas abaixo.").to_string() } else { s.why.clone() };
                    ui.add(egui::Label::new(RichText::new(why).size(sm).line_height(Some(24.0)).color(p.foreground)).wrap());
                    if !s.tasks.is_empty() {
                        ui.label(RichText::new(tr("Tarefas propostas")).font(crate::ds::font(sm, crate::ds::weight::SEMIBOLD)).color(p.foreground));
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            for t in &s.tasks {
                                ui.horizontal_top(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new("•").size(sm).color(p.foreground));
                                    ui.add_space(4.0);
                                    ui.add(egui::Label::new(RichText::new(t).size(sm).line_height(Some(24.0)).color(p.foreground)).wrap());
                                });
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let ok = ui.add(Button::new(tr("Pedir pro meu agent")).enabled(!busy));
                        self.hits.insert("suggestion_accept".into(), ok.rect);
                        let no = ui.add(Button::new(tr("Descartar")).variant(Variant::Ghost).enabled(!busy));
                        self.hits.insert("suggestion_dismiss".into(), no.rect);
                        if ok.clicked() {
                            act = Some(true);
                        } else if no.clicked() {
                            act = Some(false);
                        }
                    });
                    ui.add(egui::Label::new(RichText::new(tr("Vira um pedido seu na sala: seu agent confere se ainda faz sentido, ajusta o doc e as tarefas e cria a thread.")).size(sm).line_height(Some(24.0)).color(p.muted_fg)).wrap());
                });
                    });
                });
            });
        });
        if let Some(accept) = act.filter(|_| !busy && member) {
            if let Some(o) = self.suggestion.as_mut() {
                o.answered = true;
            }
            self.room_cmd(answer(index, accept, &v));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suggestion_opens_by_its_index_and_closes_when_it_changes() {
        assert_eq!(index_of("pre:2"), Some(2));
        assert_eq!(index_of("main"), None);
        assert_eq!(index_of("pre:x"), None);
        let a = json!({"title": "Corrigir login", "tasks": ["Ver o erro", "Testar"], "why": "Saiu na conversa"});
        let b = json!({"title": "Outra", "tasks": []});
        let mut open = Open { room: "r".into(), index: 0, shown: None, answered: false };
        assert_eq!(current(&mut open, &[a.clone(), b.clone()]), Some(&a));
        // answered: the room drops it, the next one takes its place: the preview closes, it does not show another
        assert_eq!(current(&mut open, std::slice::from_ref(&b)), None);
        assert_eq!(current(&mut open, &[]), None);
        let s = Suggestion::of(&a);
        assert_eq!((s.title.as_str(), s.tasks.len(), s.why.as_str()), ("Corrigir login", 2, "Saiu na conversa"));
        assert_eq!(answer(1, true, &b), json!({"t": "suggestion", "i": 1, "accept": true, "expected": b}));
    }
}
