//! The inbox-zero reward (web web/features/reward, decocms/chat#1100): when you close the last thread of a room's
//! "Pra você" today, the empty list shows a photo of the day (your city, from the server's `GET /api/day-photo`,
//! Wikimedia Commons) with who you unblocked, how many threads you closed and your days at zero in a row.
//! The server keeps no time of completion, so the app keeps the day's log itself, per person, in
//! `<data>/deco-chat-desktop/reward.json`: a thread that was open for you here and is done now. An already-empty list
//! gets nothing. The streak is the days this app showed you at zero.

use egui::{Color32, ColorImage, Context, FontId, Painter, Rect, TextureHandle, Vec2, pos2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Someone you unblocked: a person (`email`) or an agent (`email` empty, `via` its kind for the tile).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Who {
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub via: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Closed {
    pub key: String,
    pub room: String,
    pub who: Vec<Who>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Log {
    pub day: String,
    pub closed: Vec<Closed>,
    pub zero: Vec<String>,
}

/// The local day (YYYY-MM-DD): "today" is the person's day.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

impl Log {
    /// The log as of `day`: yesterday's threads are gone, the streak's days stay.
    pub fn on(mut self, day: &str) -> Self {
        if self.day != day {
            self.day = day.to_string();
            self.closed.clear();
        }
        self
    }
    /// Adds what was closed, each key once. True when something was new.
    pub fn close(&mut self, items: Vec<Closed>) -> bool {
        let before = self.closed.len();
        for item in items {
            if !self.closed.iter().any(|c| c.key == item.key) {
                self.closed.push(item);
            }
        }
        self.closed.len() > before
    }
    /// Marks `day` as a day at zero. True when it was not yet.
    pub fn zero_on(&mut self, day: &str) -> bool {
        if self.zero.iter().any(|d| d == day) {
            return false;
        }
        self.zero.push(day.to_string());
        let n = self.zero.len();
        if n > 400 {
            self.zero.drain(..n - 400);
        }
        true
    }
    /// The threads closed today in `room`, and who they unblocked (each once).
    pub fn summary(&self, room: &str) -> (usize, Vec<Who>) {
        let items: Vec<&Closed> = self.closed.iter().filter(|c| c.room == room).collect();
        let mut who: Vec<Who> = vec![];
        for w in items.iter().flat_map(|c| &c.who) {
            if !who.iter().any(|o| o.name == w.name && o.email == w.email) {
                who.push(w.clone());
            }
        }
        (items.len(), who)
    }
}

/// Days at zero in a row, up to `today` (0 when today is not one).
pub fn streak(zero: &[String], today: &str) -> usize {
    let days: HashSet<&str> = zero.iter().map(String::as_str).collect();
    let Ok(mut day) = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d") else { return 0 };
    let mut n = 0;
    while days.contains(day.format("%Y-%m-%d").to_string().as_str()) {
        n += 1;
        match day.pred_opt() {
            Some(d) => day = d,
            None => break,
        }
    }
    n
}

/// The room's "Pra você" shows the reward only when it is empty now and you closed one of its threads today.
pub fn shows(open_for_you: usize, closed_today: usize) -> bool {
    open_for_you == 0 && closed_today > 0
}

/// The threads that were open for you before and are done now: (id, done) of each row.
pub fn done_since<'a>(before: &HashSet<String>, rows: impl IntoIterator<Item = (&'a str, bool)>) -> Vec<String> {
    rows.into_iter().filter(|(id, done)| *done && before.contains(*id)).map(|(id, _)| id.to_string()).collect()
}

/// Who a thread unblocked: the people and agents who wrote in it, not you. (author email, name, by agent, agent name
/// or kind) for each line.
pub fn thread_who<'a>(lines: impl IntoIterator<Item = (&'a str, &'a str, bool, &'a str)>, me: &str) -> Vec<Who> {
    let mut who: Vec<Who> = vec![];
    for (email, name, agent, via) in lines {
        let one = if agent {
            let n = if via.is_empty() { "agent" } else { via };
            Who { name: n.to_string(), email: String::new(), via: n.to_string() }
        } else if email == "ai" {
            Who { name: "vibe".into(), email: String::new(), via: "vibe".into() }
        } else if email.is_empty() || email == me {
            continue;
        } else {
            Who { name: name.to_string(), email: email.to_string(), via: String::new() }
        };
        if !who.contains(&one) {
            who.push(one);
        }
    }
    who
}

fn file() -> Option<std::path::PathBuf> {
    if std::env::var_os("DECO_REWARD_FILE").is_some() {
        return std::env::var_os("DECO_REWARD_FILE").map(std::path::PathBuf::from);
    }
    Some(dirs::data_dir()?.join("deco-chat-desktop").join("reward.json"))
}

/// This person's log (none, or a broken file: an empty one), as of `day`.
pub fn load(me: &str, day: &str) -> Log {
    let all: HashMap<String, Log> = file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.get(me).cloned().unwrap_or_default().on(day)
}

/// Writes this person's log (a failed write: the reward lasts this run).
pub fn save(me: &str, log: &Log) {
    let Some(f) = file() else { return };
    let mut all: HashMap<String, Log> = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.insert(me.to_string(), log.clone());
    let _ = f.parent().map(std::fs::create_dir_all);
    if let Ok(b) = serde_json::to_vec(&all) {
        let _ = std::fs::write(f, b);
    }
}

/// The photo of the day, as the server gives it (`GET /api/day-photo`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Photo {
    pub url: String,
    pub page: String,
    pub author: String,
    pub license: String,
    #[serde(default)]
    pub city: Option<String>,
}

enum Slot {
    Fetching,
    Got(Photo, Option<ColorImage>),
    Ready(Photo, Option<TextureHandle>),
    Failed(Instant),
}
static PHOTO: Mutex<Option<Slot>> = Mutex::new(None);

/// Only Wikimedia's image hosts, over https (the server checks it too).
fn wikimedia(url: &str) -> bool {
    ["https://upload.wikimedia.org/", "https://thumb.wikimedia.org/"].iter().any(|h| url.starts_with(h))
}

fn fetch() -> Option<(Photo, Option<ColorImage>)> {
    let bytes = crate::person::get_bytes(&crate::jobs::origin(), "/api/day-photo?size=compact").map_err(|e| eprintln!("day-photo: {e:#}")).ok()?;
    let photo: Photo = serde_json::from_slice(&bytes).ok()?;
    if !wikimedia(&photo.url) {
        return Some((photo, None));
    }
    let img = reqwest::blocking::Client::builder()
        .user_agent("deco.chat/1.0 (https://chat.decocms.com)")
        .timeout(Duration::from_secs(20))
        .build()
        .ok()
        .and_then(|c| c.get(&photo.url).send().ok())
        .filter(|r| r.status().is_success())
        .and_then(|r| r.bytes().ok())
        .and_then(|b| image::load_from_memory(&b).ok())
        .map(|i| i.thumbnail(1200, 1200).to_rgba8())
        .map(|i| ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()));
    Some((photo, img))
}

/// The photo and its texture when they are here; the first call starts one fetch on a thread of its own (a failure
/// waits 5 minutes before the next try).
pub fn photo(ctx: &Context) -> Option<(Photo, Option<TextureHandle>)> {
    if std::env::var_os("DECO_SCREENSHOT").is_some() && std::env::var_os("DECO_PERSON_FILE").is_none() {
        return None;
    }
    let mut g = PHOTO.lock().unwrap_or_else(|e| e.into_inner());
    match g.take() {
        Some(Slot::Ready(p, t)) => {
            *g = Some(Slot::Ready(p.clone(), t.clone()));
            Some((p, t))
        }
        Some(Slot::Got(p, img)) => {
            let t = img.map(|img| ctx.load_texture("day-photo", img, egui::TextureOptions::LINEAR));
            *g = Some(Slot::Ready(p.clone(), t.clone()));
            Some((p, t))
        }
        Some(Slot::Failed(at)) if at.elapsed() < Duration::from_secs(300) => {
            *g = Some(Slot::Failed(at));
            None
        }
        Some(Slot::Fetching) => {
            *g = Some(Slot::Fetching);
            None
        }
        _ => {
            *g = Some(Slot::Fetching);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let slot = fetch().map_or(Slot::Failed(Instant::now()), |(p, i)| Slot::Got(p, i));
                *PHOTO.lock().unwrap_or_else(|e| e.into_inner()) = Some(slot);
                ctx.request_repaint();
            });
            None
        }
    }
}

/// The photo's scrim and text: the same in light and dark (the web's `photo-*` tokens), as the photo does not change.
const SCRIM: Color32 = Color32::from_rgb(22, 24, 30);
const FG: Color32 = Color32::from_rgb(250, 250, 250);
const MUTED: Color32 = Color32::from_rgb(214, 216, 222);

/// "Ana, Bruno e 2 agents": the people by first name (3 at most), the agents counted.
pub fn names(who: &[Who]) -> String {
    let people: Vec<&str> = who.iter().filter(|w| !w.email.is_empty()).map(|w| w.name.split(' ').next().unwrap_or(&w.name)).collect();
    let agents = who.len() - people.len();
    let mut parts: Vec<String> = people.iter().take(3).map(|s| s.to_string()).collect();
    let rest = people.len().saturating_sub(3);
    if rest == 1 {
        parts.push(crate::i18n::tr("mais 1 pessoa").into());
    } else if rest > 1 {
        parts.push(crate::i18n::trf("mais {n} pessoas", &[("n", &rest.to_string())]));
    }
    if agents == 1 {
        parts.push(crate::i18n::tr("1 agent").into());
    } else if agents > 1 {
        parts.push(crate::i18n::trf("{n} agents", &[("n", &agents.to_string())]));
    }
    match parts.len() {
        0 => String::new(),
        1 => parts.remove(0),
        n => format!("{} {} {}", parts[..n - 1].join(", "), crate::i18n::tr("e"), parts[n - 1]),
    }
}

/// The compact reward in `rect` (the room's empty "Pra você"). Returns the photo's page when its credit was clicked.
pub fn paint(ui: &egui::Ui, rect: Rect, threads: usize, who: &[Who], streak: usize) -> Option<String> {
    let painter: Painter = ui.painter().with_clip_rect(rect);
    let radius = 12.0;
    painter.rect_filled(rect, radius, SCRIM);
    let photo = photo(ui.ctx());
    if let Some(t) = photo.as_ref().and_then(|p| p.1.as_ref()) {
        // object-fit: cover
        let (iw, ih) = (t.size()[0] as f32, t.size()[1] as f32);
        let (rw, rh) = (rect.width(), rect.height());
        let s = (rw / iw).max(rh / ih);
        let (u, v) = ((rw / s) / iw, (rh / s) / ih);
        let uv = Rect::from_min_max(pos2((1.0 - u) / 2.0, (1.0 - v) / 2.0), pos2((1.0 + u) / 2.0, (1.0 + v) / 2.0));
        painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(t.id(), uv));
    }
    // the scrim: from 40% at the top to 90% at the bottom, so the text stays legible on any photo
    let mut mesh = egui::Mesh::default();
    let (top, bottom) = (SCRIM.gamma_multiply(0.4), SCRIM.gamma_multiply(0.9));
    for (p, c) in [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)] {
        mesh.colored_vertex(p, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);

    let pad = 14.0;
    let width = rect.width() - 2.0 * pad;
    let mut y = rect.bottom() - pad;
    let mut clicked = None;
    // bottom-up: the credit, the stats, the faces, the title, the label
    if let Some((p, _)) = &photo {
        let credit = crate::i18n::trf("Foto: {author} / Wikimedia Commons, {license}", &[("author", &p.author), ("license", &p.license)]);
        let line = match &p.city {
            Some(c) => format!("{c} · {credit}"),
            None => credit,
        };
        let g = painter.layout(line, FontId::proportional(10.5), MUTED.gamma_multiply(0.85), width);
        let r = Rect::from_min_size(pos2(rect.left() + pad, y - g.size().y), g.size());
        let resp = ui.interact(r, ui.id().with("reward_credit"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            clicked = Some(p.page.clone());
        }
        painter.galley(r.min, g, MUTED);
        y = r.top() - 6.0;
    }
    let mut stats = vec![];
    if threads == 1 {
        stats.push(crate::i18n::tr("1 thread fechada").to_string());
    } else if threads > 1 {
        stats.push(crate::i18n::trf("{n} threads fechadas", &[("n", &threads.to_string())]));
    }
    if streak > 1 {
        stats.push(crate::i18n::trf("{n} dias seguidos", &[("n", &streak.to_string())]));
    }
    if !stats.is_empty() {
        let g = painter.layout(stats.join(" · "), crate::ds::meta(), MUTED, width);
        y -= g.size().y;
        painter.galley(pos2(rect.left() + pad, y), g, MUTED);
        y -= 8.0;
    }
    if !who.is_empty() {
        let size = 24.0;
        y -= size;
        let mut x = rect.left() + pad;
        for w in who.iter().take(5) {
            let r = Rect::from_min_size(pos2(x, y), Vec2::splat(size));
            painter.circle_filled(r.center(), size / 2.0 + 2.0, SCRIM);
            if w.email.is_empty() {
                let (glyph, bg, fg) = if w.via == "vibe" { ("✦", SCRIM, FG) } else { crate::theme::agent_glyph(&w.via) };
                painter.rect_filled(r, 6.0, bg);
                painter.text(r.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(size / 2.0), fg);
            } else {
                crate::avatar::paint(ui.ctx(), &painter, r, &w.email);
            }
            x += size - 6.0;
        }
        if who.len() > 5 {
            let r = Rect::from_min_size(pos2(x, y), Vec2::splat(size));
            painter.circle_filled(r.center(), size / 2.0, FG.gamma_multiply(0.2));
            painter.text(r.center(), egui::Align2::CENTER_CENTER, format!("+{}", who.len() - 5), FontId::proportional(10.5), FG);
        }
        y -= 10.0;
    }
    let n = names(who);
    let title = if n.is_empty() { crate::i18n::tr("Tudo em dia.").to_string() } else { crate::i18n::trf("Você destravou {who}.", &[("who", &n)]) };
    let g = painter.layout(title, crate::ds::font(16.0, crate::ds::weight::MEDIUM), FG, width);
    y -= g.size().y;
    painter.galley(pos2(rect.left() + pad, y), g, FG);
    y -= 8.0;
    let g = painter.layout_no_wrap(crate::i18n::tr("Pra você zerado").to_uppercase(), crate::ds::font(10.5, crate::ds::weight::MEDIUM), MUTED);
    painter.galley(pos2(rect.left() + pad, y - g.size().y), g, MUTED);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_list_you_emptied_today_is_rewarded() {
        assert!(!shows(0, 0), "an already-empty list gets nothing");
        assert!(!shows(1, 3));
        assert!(shows(0, 1));
        let before: HashSet<String> = ["a".to_string(), "c".to_string()].into();
        assert_eq!(done_since(&before, [("a", true), ("b", true), ("c", false)]), vec!["a".to_string()]);
    }

    #[test]
    fn the_log_counts_today_and_the_streak() {
        let mut log = Log::default().on("2026-12-09");
        let who = thread_who([("me@x.test", "Me", false, ""), ("ana@x.test", "Ana Lima", false, ""), ("me@x.test", "Me", true, "claude"), ("ai", "", false, "")], "me@x.test");
        assert_eq!(who.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Ana Lima", "claude", "vibe"]);
        assert!(log.close(vec![Closed { key: "r/t1".into(), room: "r".into(), who: who.clone() }]));
        assert!(!log.close(vec![Closed { key: "r/t1".into(), room: "r".into(), who: vec![] }]));
        assert_eq!(log.summary("r").0, 1);
        assert_eq!(log.summary("s").0, 0);
        assert_eq!(names(&log.summary("r").1), if crate::i18n::english() { "Ana and 2 agents" } else { "Ana e 2 agents" });
        assert_eq!(log.clone().on("2026-12-10").summary("r").0, 0, "a new day starts empty");
        for d in ["2026-11-30", "2026-12-08", "2026-12-09"] {
            log.zero_on(d);
        }
        assert!(!log.zero_on("2026-12-09"));
        assert_eq!(streak(&log.zero, "2026-12-09"), 2);
        assert_eq!(streak(&log.zero, "2026-12-10"), 0);
        assert_eq!(streak(&["2026-12-31".into(), "2027-01-01".into()], "2027-01-01"), 2);
    }

    #[test]
    fn only_wikimedia_photos_load() {
        assert!(wikimedia("https://upload.wikimedia.org/wikipedia/commons/a.jpg"));
        assert!(wikimedia("https://thumb.wikimedia.org/x/1920px-a.jpg"));
        assert!(!wikimedia("http://upload.wikimedia.org/a.jpg"));
        assert!(!wikimedia("https://evil.example/upload.wikimedia.org/a.jpg"));
    }
}
