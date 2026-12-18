//! Just enough Markdown for chat and docs: headings, lists, task boxes, code fences,
//! **bold**, `code`, [links](url). Raw HTML is shown as text, never interpreted.
// ponytail: line-based, no tables or nesting; swap for pulldown-cmark when docs need tables.

use crate::applinks::{self, Mark as LinkMark, Tone};
use crate::ds::{self, radius, weight};
use crate::mention::{self, Entity, Who};
use crate::theme::Palette;
use crate::ds::tooltip::DsTooltip;
use crate::github;
use egui::text::{LayoutJob, TextFormat};
use egui::text_selection::LabelSelectionState;
use egui::{Color32, FontId, PointerButton, RichText, Ui};
use serde_json::Value;
use std::collections::HashMap;

/// The web's `font-semibold` (and `font-medium`): Inter 500, as the web redefines it (src/ds).
pub fn semibold(size: f32) -> FontId {
    ds::font(size, weight::SEMIBOLD)
}

/// The web's `font-bold`: Inter 600 (`**strong**`, the receipts' ✓ pill).
pub fn bold(size: f32) -> FontId {
    ds::font(size, weight::BOLD)
}

thread_local! {
    /// Who an @tag in the open room names (the web's mentionWho), and you: set by main.rs before it draws messages.
    static KNOWN: std::cell::RefCell<People> = Default::default();
    /// The message being drawn's author (email, name): an @claude in it is their agent (rich-text agentMentionTarget).
    static AUTHOR: std::cell::RefCell<Option<(String, String)>> = Default::default();
    /// The open room's threads (id → title): `#e<id>` in a message links to them (rich-text/project.ts references).
    static EPICS: std::cell::RefCell<HashMap<String, String>> = Default::default();
    /// The room those threads are in: a `#e<id>` chip names `/b/<room>?t=<id>`.
    static EPICS_ROOM: std::cell::RefCell<String> = Default::default();
    /// Links laid out in the job being built: (byte range in its text, href), taken by `label`.
    static LINKS: std::cell::RefCell<Vec<(std::ops::Range<usize>, String)>> = Default::default();
    /// Inline chips laid out in the job being built (`code`, @mentions): (byte range, fill), painted by `label`
    /// behind the text (egui's own text background is square and as tall as the line): the web's `rounded-sm` box as
    /// tall as the font (an inline span's content area); an app link's the 24 px `rounded-lg` one.
    static CHIPS: std::cell::RefCell<Vec<(std::ops::Range<usize>, Color32)>> = Default::default();
    /// The @mention chips laid out in the job being built: (the chip's byte range, who its card is for), taken by
    /// `label`, which opens the card on a click (mention.rs).
    static MENTIONS: std::cell::RefCell<Vec<(std::ops::Range<usize>, Who)>> = Default::default();
    /// A DM can be opened from here (live, as the person): the mention card's button.
    static DM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The mention chips drawn this frame (whose, its first box): the probes' `mention:<email>` targets.
    static DRAWN: std::cell::RefCell<Vec<(String, egui::Rect)>> = Default::default();
    /// App link chips laid out in the job being built: (the chip's byte range, its mark's range, the mark, private),
    /// taken by `label`, which draws the mark and the hover fill.
    static MARKS: std::cell::RefCell<Vec<AppChip>> = Default::default();
    /// A person's `__underline__` spans in the job being built (byte range, colour), painted by `label`: egui puts a
    /// text underline at the foot of the 24 px line, the web's is `underline-offset-2`.
    static UNDERLINES: std::cell::RefCell<Vec<(std::ops::Range<usize>, Color32)>> = Default::default();
    /// GitHub chips laid out in the job being built, taken by `label`, which draws their pill, mark and underline.
    static GITHUB: std::cell::RefCell<Vec<GhChip>> = Default::default();
    /// A link clicked this frame (`#e<id>`, a URL): main.rs takes it (`take_click`) and goes there.
    static CLICKED: std::cell::RefCell<Option<String>> = Default::default();
}

/// An app link's chip in a job: its byte range, its mark's slot, the mark, and whether it is "Sala privada".
#[derive(Clone)]
pub struct AppChip {
    range: std::ops::Range<usize>,
    slot: std::ops::Range<usize>,
    mark: LinkMark,
    private: bool,
}

/// A GitHub link's chip in a job: its byte range, its mark's slot, its words' range (underlined), and its colours.
#[derive(Clone)]
pub struct GhChip {
    range: std::ops::Range<usize>,
    slot: std::ops::Range<usize>,
    words: std::ops::Range<usize>,
    fill: Color32,
    border: Color32,
    ink: Color32,
}

/// The web's `bg-brand-purple` (#a595ff in both themes).
const BRAND_PURPLE: Color32 = Color32::from_rgb(0xa5, 0x95, 0xff);

/// A mention card's "Mandar mensagem": the href main.rs reads as "your DM with <email>".
pub const DM_HREF: &str = "\u{1}dm:";

/// The open room (`room`) and its threads, for `#e<id>` links.
pub fn set_epics(room: &str, epics: impl Iterator<Item = (String, String)>) {
    EPICS_ROOM.with(|r| *r.borrow_mut() = room.to_string());
    EPICS.with(|e| *e.borrow_mut() = epics.collect());
}

/// The open room's id (set_epics): where a bot's picture is asked (its card, the @ list).
pub fn open_room() -> String {
    EPICS_ROOM.with(|r| r.borrow().clone())
}

/// A link clicked elsewhere (a card's button): taken like a message's (`take_click`).
pub fn click(href: String) {
    CLICKED.with(|c| *c.borrow_mut() = Some(href));
}

/// The link clicked in a message since the last call.
pub fn take_click() -> Option<String> {
    CLICKED.with(|c| c.borrow_mut().take())
}

/// A plain click (not a drag, not a double or triple click, no Shift) clears the text selected in labels, as a click
/// does in any desktop app. Called at the start of each pass. Without it egui keeps a caret where the click landed, and
/// ⌘C then copies that whole message as if the click had selected it; a click that lands in the few points over a
/// line, or whose label stops holding the pointer during the click (the hover toolbar coming up over it), selected the
/// text from its start to the click.
pub fn clear_on_click(ctx: &egui::Context) {
    let plain = ctx.input(|i| {
        let p = &i.pointer;
        p.button_clicked(PointerButton::Primary) && !p.button_double_clicked(PointerButton::Primary) && !p.button_triple_clicked(PointerButton::Primary) && !i.modifiers.shift
    });
    if plain {
        ctx.plugin::<LabelSelectionState>().lock().clear_selection();
    }
}

/// `job` as a wrapped, selectable label whose links (`#e<id>`, URLs) take a click: the link under the pointer is found
/// by laying the job out again at the label's width (the label keeps its own galley) and testing the link's own glyphs,
/// so the empty end of a wrapped link's row is not the link. A URL under the pointer gets the web's hover underline
/// (rich-text/RichNodes.svelte: `no-underline decoration-dashed decoration-1 underline-offset-4 hover:underline`) on
/// every row it wraps over; egui has no dashed underline, so it is a dashed line 4 px under the baseline.
pub fn label(ui: &mut Ui, job: LayoutJob) -> egui::Response {
    let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let chips = CHIPS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let marks = MARKS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let underlines = UNDERLINES.with(|u| std::mem::take(&mut *u.borrow_mut()));
    let mentions = MENTIONS.with(|m| std::mem::take(&mut *m.borrow_mut()));
    let github = GITHUB.with(|g| std::mem::take(&mut *g.borrow_mut()));
    if links.is_empty() && chips.is_empty() && underlines.is_empty() && github.is_empty() {
        return ui.add(egui::Label::new(job).wrap());
    }
    // the chips go under the text: a slot taken before the label draws, filled once its galley is known
    let slot = (!chips.is_empty() || !github.is_empty()).then(|| ui.painter().add(egui::Shape::Noop));
    let mut again = job.clone();
    let sense = if links.is_empty() && mentions.is_empty() { egui::Sense::hover() } else { egui::Sense::click() };
    let r = ui.add(egui::Label::new(job).wrap().sense(sense));
    again.wrap.max_width = r.rect.width() + 0.5;
    let galley = ui.fonts_mut(|f| f.layout_job(again));
    let hit = r.hover_pos().and_then(|at| {
        links.iter().find_map(|(range, href)| {
            let runs = link_runs(&galley, range.clone(), r.rect.min);
            runs.iter().any(|(rect, _)| rect.contains(at)).then_some((range, href, runs))
        })
    });
    if let Some(slot) = slot {
        let mut shapes = vec![];
        for (range, fill) in &chips {
            let app = marks.iter().find(|m| m.range == *range);
            // an app link's chip: rounded-lg, the line's 24 px box; hover:bg-brand-purple/25. Code and @mentions:
            // rounded-sm, the font's box.
            let (fill, round) = match app {
                Some(m) if !m.private && hit.as_ref().is_some_and(|(h, ..)| *h == range) => (BRAND_PURPLE.gamma_multiply(0.25), radius::LG),
                Some(_) => (*fill, radius::LG),
                None => (*fill, radius::SM),
            };
            for rect in chip_rects(&galley, range.clone(), r.rect.min) {
                let rect = if app.is_some() { egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), 24.0)) } else { rect };
                shapes.push(egui::Shape::rect_filled(rect, round, fill));
            }
        }
        // a GitHub chip: rounded-full, border, bg-muted; 22 px tall (text-xs's 16 px line, py-0.5, the border)
        for gh in &github {
            for rect in chip_rects(&galley, gh.range.clone(), r.rect.min) {
                let rect = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), 22.0));
                shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(rect, 11.0, gh.fill, egui::Stroke::new(1.0, gh.border), egui::StrokeKind::Inside)));
            }
        }
        ui.painter().set(slot, egui::Shape::Vec(shapes));
    }
    // @mentions (RichNodes `hover:underline`, profile/CardPopover #966): the pointer on one underlines it; a click
    // opens its card (whose "Mandar mensagem" opens your DM with them)
    let dm = DM.with(|d| d.get());
    for (i, (range, who)) in mentions.iter().enumerate() {
        let boxes = chip_rects(&galley, range.clone(), r.rect.min);
        let Some(&anchor) = boxes.first() else { continue };
        DRAWN.with(|d| d.borrow_mut().push((who.email().to_string(), anchor)));
        let hovered = r.hover_pos().is_some_and(|at| boxes.iter().any(|b| b.contains(at)));
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            // under the text, not its padding (a no-break space each side)
            let text = range.start + '\u{a0}'.len_utf8()..range.end - '\u{a0}'.len_utf8();
            let color = galley.job.sections.iter().find(|s| (s.byte_range.start.0..s.byte_range.end.0).contains(&text.start)).map_or(Color32::PLACEHOLDER, |s| s.format.color);
            for (rect, baseline) in link_runs(&galley, text, r.rect.min) {
                let y = ui.painter().round_to_pixel_center(baseline + 2.0);
                ui.painter().hline(rect.x_range(), y, egui::Stroke::new(1.0, color));
            }
        }
        let clicked = hovered && r.clicked();
        if let Some(href) = mention::card_on_click(ui, r.id.with(("mention", i)), anchor, clicked, who, dm) {
            CLICKED.with(|c| *c.borrow_mut() = Some(href));
        }
    }
    // underline decoration-1 underline-offset-2, in the text's colour
    for (range, color) in &underlines {
        for (rect, baseline) in link_runs(&galley, range.clone(), r.rect.min) {
            let y = ui.painter().round_to_pixel_center(baseline + 3.0);
            ui.painter().hline(rect.x_range(), y, egui::Stroke::new(1.0, *color));
        }
    }
    for m in &marks {
        if let Some(rect) = chip_rects(&galley, m.slot.clone(), r.rect.min).first() {
            let color = if m.private { ui.visuals().weak_text_color() } else { Color32::PLACEHOLDER };
            paint_mark(ui, rect.center(), &m.mark, color);
        }
    }
    // a GitHub chip: its mark, and its words underlined (decoration-current/35, the whole colour under the pointer)
    for gh in &github {
        if let Some(rect) = chip_rects(&galley, gh.slot.clone(), r.rect.min).first() {
            github::paint_mark(ui.ctx(), ui.painter(), egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0)), gh.ink);
        }
        let hovered = hit.as_ref().is_some_and(|(h, ..)| **h == gh.range);
        let ink = if hovered { gh.ink } else { gh.ink.gamma_multiply(0.35) };
        for (rect, baseline) in link_runs(&galley, gh.words.clone(), r.rect.min) {
            let y = ui.painter().round_to_pixel_center(baseline + 3.0);
            ui.painter().hline(rect.x_range(), y, egui::Stroke::new(1.0, ink));
        }
    }
    let Some((range, href, runs)) = hit else { return r };
    let app = href.starts_with(applinks::HREF);
    let private = href.starts_with(PRIVATE_HREF);
    let chip = chips.iter().any(|(r, _)| r == range);
    let gh = github.iter().any(|g| g.range == *range);
    if !href.starts_with('#') && !app && !private && !chip && !gh {
        let color = galley.job.sections.iter().find(|s| (s.byte_range.start.0..s.byte_range.end.0).contains(&range.start)).map_or(Color32::PLACEHOLDER, |s| s.format.color);
        for (rect, baseline) in &runs {
            let y = ui.painter().round_to_pixel_center(baseline + 4.5);
            ui.painter().extend(egui::Shape::dashed_line(&[egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1.0, color), 3.0, 3.0));
        }
    }
    // a thread's title, or where a URL really goes (`[deco.cx](https://elsewhere)` shows elsewhere)
    let title = EPICS.with(|e| href.strip_prefix("#e").and_then(|id| e.borrow().get(id).cloned())).filter(|t| !t.is_empty());
    let shown = href.strip_prefix(applinks::HREF).or_else(|| href.strip_prefix(PRIVATE_HREF)).unwrap_or(href);
    let title = title.or_else(|| (!href.starts_with('#')).then(|| shown.to_string()));
    if private {
        // the web's private chip is a span: its link as the title, nothing to open
        return r.ds_tooltip(shown);
    }
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = match title {
        Some(t) => r.ds_tooltip(t),
        None => r,
    };
    if r.clicked() {
        CLICKED.with(|c| *c.borrow_mut() = Some(href.clone()));
    }
    r
}

/// The screen rects of a link's text (`range`, bytes of the job's text), one per row it wraps over (the row's full
/// height, as an inline <a>'s line box), each with its baseline's y: the galley drawn at `origin`.
fn link_runs(galley: &egui::Galley, range: std::ops::Range<usize>, origin: egui::Pos2) -> Vec<(egui::Rect, f32)> {
    let mut runs = Vec::new();
    let mut chars = galley.job.text.char_indices().map(|(b, _)| b);
    for row in &galley.rows {
        let mut run: Option<(egui::Rect, f32)> = None;
        for g in &row.row.glyphs {
            let Some(byte) = chars.next() else { break };
            if !range.contains(&byte) {
                continue;
            }
            let min = origin + row.pos.to_vec2() + egui::vec2(g.pos.x, 0.0);
            let rect = egui::Rect::from_min_size(min, egui::vec2(g.advance_width, row.row.size.y));
            let baseline = origin.y + row.pos.y + g.pos.y;
            run = Some(run.map_or((rect, baseline), |(r, b)| (r.union(rect), b)));
        }
        if row.ends_with_newline {
            chars.next();
        }
        runs.extend(run);
    }
    runs
}

/// The boxes of an inline chip (`range`, its padding included), one per row it wraps over: as wide as its glyphs and as
/// tall as its font's face (an inline box's content area), not the 24 px line.
fn chip_rects(galley: &egui::Galley, range: std::ops::Range<usize>, origin: egui::Pos2) -> Vec<egui::Rect> {
    let mut out = Vec::new();
    let mut chars = galley.job.text.char_indices().map(|(b, _)| b);
    for row in &galley.rows {
        let mut run: Option<egui::Rect> = None;
        for g in &row.row.glyphs {
            let Some(byte) = chars.next() else { break };
            if !range.contains(&byte) {
                continue;
            }
            let base = origin.y + row.pos.y + g.pos.y;
            let top = base - g.font_face_ascent;
            let x = origin.x + row.pos.x + g.pos.x;
            let rect = egui::Rect::from_min_max(egui::pos2(x, top), egui::pos2(x + g.advance_width, top + g.font_face_height));
            run = Some(run.map_or(rect, |r| r.union(rect)));
        }
        if row.ends_with_newline {
            chars.next();
        }
        out.extend(run);
    }
    out
}

/// `text` as an inline chip: a no-break space each side (the web's `px-1`, ~4 px at 14 px) and a rounded `fill` behind.
fn chip(job: &mut LayoutJob, text: &str, fmt: &TextFormat, pad: &TextFormat, fill: Color32) {
    let start = job.text.len();
    job.append("\u{a0}", 0.0, pad.clone());
    job.append(text, 0.0, fmt.clone());
    job.append("\u{a0}", 0.0, pad.clone());
    CHIPS.with(|c| c.borrow_mut().push((start..job.text.len(), fill)));
}

/// Inter's and CommitMono's ascents (hhea), in em.
const INTER_ASCENT: f32 = 0.96875;
const MONO_ASCENT: f32 = 0.9;

/// Mono text of `size` inside a line of `fmt`, on the line's baseline as in a browser. egui hangs each font's ascent
/// from the top of its own line height, so the shorter mono sat up to 3 px high; a line height shorter by the
/// difference moves it down by as much (a section shorter than its row goes to the row's bottom).
fn mono_in(fmt: &TextFormat, size: f32) -> TextFormat {
    let drop = (fmt.font_id.size * INTER_ASCENT - size * MONO_ASCENT).max(0.0);
    TextFormat { font_id: FontId::monospace(size), line_height: fmt.line_height.map(|h| h - drop), ..fmt.clone() }
}

/// An @mention as the web's chip (rich-text/RichNodes.svelte): `rounded-sm bg-brand-purple/12 px-1 font-medium
/// text-brand-purple-text`, yours `bg-brand-purple/25 font-semibold`; with `who`, the card a resting pointer opens.
fn mention_chip(job: &mut LayoutJob, shown: &str, mine: bool, who: Option<Who>, fmt: &TextFormat, p: &Palette) {
    let mut f = fmt.clone();
    f.color = p.purple_text;
    f.font_id = semibold(fmt.font_id.size);
    let start = job.text.len();
    chip(job, &shown.replace(' ', "\u{a0}"), &f, fmt, BRAND_PURPLE.gamma_multiply(if mine { 0.25 } else { 0.12 }));
    if let Some(who) = who {
        MENTIONS.with(|m| m.borrow_mut().push((start..job.text.len(), who)));
    }
}

/// A link to a person or an agent (`…/u/<uid>`, `…/a/<id>`, shared/inline/urls.ts entityOf; the composer writes
/// `[@label](…)`) whose text is a name (`mention_label`): it draws the @mention chip, what it reads, yours, whose
/// card (None: no one here knows it; its chip opens the link, the agent's or person's page). Any other link: None.
/// A person by their uid, shown as their @handle today, else as the label (mention.ts: "the label is only a fallback
/// for a reader that does not know the id"). An agent by its id in the room's roster, under its full form
/// `@<handle>-<agent>` today, else by the full form its label names.
fn mention_link(label: &str, href: &str) -> Option<(String, bool, Option<Who>)> {
    let entity = mention::entity_of(href, mention::origin())?;
    let tag = mention_label(label)?;
    // a bot's old internal label (`@bot-<id>-dex`) reads as its own @name even when the room's agents are not read yet
    let fallback = format!("@{}", crate::mention::bot_label(&tag).unwrap_or(&tag));
    Some(match entity {
        Entity::Person(uid) => {
            let known = KNOWN.with(|k| {
                let k = k.borrow();
                let email = k.uids.get(&uid)?.clone();
                let shown = k.handles.get(&email).map_or_else(|| fallback.clone(), |h| format!("@{h}"));
                Some((shown, email == k.me, Some(Who::Person(email))))
            });
            known.or_else(|| match tag_of(&tag)? {
                Tag::Person { shown, mine, email } => Some((shown, mine, Some(Who::Person(email)))),
                Tag::Room | Tag::Ai | Tag::Agent { .. } => None,
            })
            .unwrap_or((fallback, false, None))
        }
        Entity::Agent(id) => {
            let known = KNOWN.with(|k| {
                let k = k.borrow();
                let (owner, name) = k.agents.get(&id)?.clone();
                Some((format!("@{}", crate::composer::agent_tag(&name, &owner, &k.handles)), Who::Agent { owner, name }))
            });
            match known.or_else(|| agent_full(&tag).map(|(owner, name)| (fallback.clone(), Who::Agent { owner, name }))) {
                Some((shown, who)) => (shown, false, Some(who)),
                None => (fallback, false, None),
            }
        }
    })
}

/// `text` with each mention link (`[@label](…/a/<id>)`, `(…/u/<uid>)`) as the @name its chip shows (`mention_link`):
/// a quote's one line, which draws no chips (the web's quote snippet reads flatText, never the markdown).
pub fn plain_mentions(text: &str) -> String {
    let links = crate::composer::mention_links(text);
    if links.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut at) = (String::new(), 0);
    for (start, end, label) in links {
        let whole: String = chars[start..end].iter().collect();
        let href = whole.rsplit_once("](").map_or("", |(_, h)| h.trim_end_matches(')'));
        let shown = mention_link(&label, href).map_or_else(|| format!("@{}", label.trim_start_matches('@')), |(shown, _, _)| shown);
        out.extend(&chars[at..start]);
        out.push_str(&shown);
        at = end;
    }
    out.extend(&chars[at..]);
    out
}

/// A link's text when it is a name, as the tag it names (`@` dropped, `\]` unescaped): one word of 1-64 characters,
/// with or without its `@` (`[@franca-vedita](…)`, `[dex](…)`). A sentence (`[o agent da Ana](…)`) is no name.
fn mention_label(label: &str) -> Option<String> {
    let label = label.trim();
    let tag = label.strip_prefix('@').unwrap_or(label).replace("\\]", "]").replace("\\[", "[").replace("\\\\", "\\");
    (!tag.is_empty() && tag.chars().count() <= 64 && !tag.contains(|c: char| c.is_whitespace() || c == '@')).then_some(tag)
}

/// `[label](href)` as its @mention chip (`mention_link`) when it is one: true, else nothing is drawn. A chip no one here
/// knows opens its link (the web's /a/<id> or /u/<uid> page).
fn mention_link_chip(job: &mut LayoutJob, label: &str, href: &str, fmt: &TextFormat, p: &Palette) -> bool {
    let Some((shown, mine, who)) = mention_link(label, href) else { return false };
    let start = job.text.len();
    let open = who.is_none();
    mention_chip(job, &shown, mine, who, fmt, p);
    if open && let Some(url) = mention::absolute(href, mention::origin()) {
        LINKS.with(|l| l.borrow_mut().push((start..job.text.len(), url.to_string())));
    }
    true
}

/// An agent's full form, `<handle>-<agent>` (shared/refs/format.ts agentFullName): its person (a member here) and
/// its name, whatever it is called; a bare generic agent name (claude, codex…) is the message author's.
fn agent_full(tag: &str) -> Option<(String, String)> {
    let h = tag.to_lowercase();
    // a generic name first (`joao-silva-claude` is joao-silva's claude), then any name (an agent called vedita)
    for generic in [true, false] {
        for (i, _) in h.match_indices('-') {
            let (person, agent) = (&h[..i], &h[i + 1..]);
            if !agent.is_empty()
                && agent_name(agent) == generic
                && let Some(email) = KNOWN.with(|k| k.borrow().who(person).map(String::from))
            {
                return Some((email, agent.to_string()));
            }
        }
    }
    agent_name(&h).then(|| AUTHOR.with(|a| a.borrow().as_ref().map(|(email, _)| (email.clone(), h.clone())))).flatten()
}

/// A private chip's href: its link as the tooltip, no click.
const PRIVATE_HREF: &str = "\u{1}private:";

/// The mark of an app link's chip, 16 px (the lock 14) centred at `c`. `color` PLACEHOLDER: the chip's purple.
pub fn paint_mark(ui: &Ui, c: egui::Pos2, mark: &LinkMark, color: Color32) {
    let purple = ds::colors(ui.ctx()).brand_purple_text;
    let color = if color == Color32::PLACEHOLDER { purple } else { color };
    let r16 = egui::Rect::from_center_size(c, egui::Vec2::splat(16.0));
    match mark {
        LinkMark::Room { id, title, icon } => {
            crate::avatar::paint_room(ui.ctx(), ui.painter(), r16, title, 4.0, icon.map(|v| (id.as_str(), v)));
        }
        LinkMark::Person(email) => {
            crate::avatar::paint(ui.ctx(), ui.painter(), r16, email);
        }
        LinkMark::Thread => crate::icons::paint(ui.painter(), r16, crate::icons::Icon::MessageCircle, 16.0, color.gamma_multiply(0.7)),
        LinkMark::Lock => crate::icons::paint(ui.painter(), r16, crate::icons::Icon::Lock, 14.0, color),
        LinkMark::Mention => {}
    }
}

/// A link to this app as the web's AppLinkChip, once its answer is known (else None: the plain link). The words never
/// wrap (no-break spaces); the mark's slot is two spaced-out no-break spaces, filled by `label`.
fn app_chip(job: &mut LayoutJob, url: &str, fmt: &TextFormat, p: &Palette) -> bool {
    let Some(res) = applinks::parse(url).and_then(|l| applinks::read(&l)) else { return false };
    let chip = applinks::chip(&res);
    let size = fmt.font_id.size;
    let (fg, fill) = if chip.private { (p.muted_fg, p.secondary) } else { (p.purple_text, BRAND_PURPLE.gamma_multiply(0.15)) };
    let start = job.text.len();
    // px-1.5: a no-break space and 2 px more
    let pad = TextFormat { extra_letter_spacing: 2.0, ..fmt.clone() };
    job.append("\u{a0}", 0.0, pad.clone());
    let slot = job.text.len();
    // egui breaks a row at any space but U+00A0 (a figure space let the mark wrap away from its words): two no-break
    // spaces, spaced out to the mark's 16 px
    job.append("\u{a0}\u{a0}", 0.0, TextFormat { extra_letter_spacing: 4.5, ..fmt.clone() });
    let slot = slot..job.text.len();
    // gap-1.5
    job.append("\u{a0}", 0.0, TextFormat { extra_letter_spacing: 2.0, ..fmt.clone() });
    for (words, tone) in &chip.parts {
        let mut f = fmt.clone();
        f.color = match tone {
            Tone::Muted if !chip.private => fg.gamma_multiply(0.7),
            _ => fg,
        };
        if *tone == Tone::Strong {
            f.font_id = semibold(size);
        }
        job.append(&words.replace(' ', "\u{a0}"), 0.0, f);
    }
    job.append("\u{a0}", 0.0, pad);
    let range = start..job.text.len();
    CHIPS.with(|c| c.borrow_mut().push((range.clone(), fill)));
    MARKS.with(|m| m.borrow_mut().push(AppChip { range: range.clone(), slot, mark: chip.mark.clone(), private: chip.private }));
    let href = if chip.private { format!("{PRIVATE_HREF}{url}") } else { format!("{}{url}", applinks::HREF) };
    LINKS.with(|l| l.borrow_mut().push((range, href)));
    true
}

/// `#e<id>` of a thread of the open room as the thread's chip (`app_chip` of `/b/<room>?t=<id>`: its bubble, its title
/// and owner, purple; a click opens it). The chat's `#` picker writes the URL; an agent writes `#e<id>` or
/// `[title](#e<id>)` (start_thread's `link`): Rafael wants both to read the same. A thread this room doesn't have: false.
fn thread_chip(job: &mut LayoutJob, id: &str, fmt: &TextFormat, p: &Palette) -> bool {
    epic_url(id).is_some_and(|url| app_chip(job, &url, fmt, p))
}

/// The URL of thread `id` of the open room, if the room has it.
fn epic_url(id: &str) -> Option<String> {
    let room = EPICS_ROOM.with(|r| r.borrow().clone());
    (!room.is_empty() && EPICS.with(|e| e.borrow().contains_key(id))).then(|| applinks::thread_url(&room, id))
}

/// Whether `[label](href)` draws as a chip, and which URL it names: a thread (`#e<id>` of this room, or a link to a
/// thread on this app) always, under its real title; a room or a message only when the label is the link itself
/// (rich-text/links.ts `chip: !label || label === href`), as the web keeps `[the buttons above](#m1)` a link.
fn chip_url(label: &str, href: &str) -> Option<String> {
    if let Some(id) = href.strip_prefix("#e") {
        return epic_url(id);
    }
    let link = applinks::parse(href)?;
    let thread = link.thread.is_some() && link.message.is_none();
    (thread || label.trim().is_empty() || label.trim() == href).then(|| href.to_string())
}

/// `[label](href)`: its chip when it names one (`chip_url`) and the answer is known, a GitHub link's chip, else the
/// link.
fn labeled_link(job: &mut LayoutJob, label: &str, href: &str, fmt: &TextFormat, p: &Palette) {
    if chip_url(label, href).is_some_and(|url| app_chip(job, &url, fmt, p)) || github_chip(job, label, href, fmt, p) {
        return;
    }
    link(job, label, href, fmt, p);
}

/// A GitHub repo, pull request, issue or commit link as the web's chip (rich-text/RichNodes.svelte, links.ts kind
/// `github`): `inline-flex items-center gap-1 rounded-full border border-border bg-muted px-2 py-0.5 text-xs
/// font-medium text-foreground underline decoration-current/35`, GitHub's 16 px mark before `owner/repo #42` (or the
/// link's own words). Not a GitHub link: false. A click opens it in the browser; the pointer on it shows the URL.
fn github_chip(job: &mut LayoutJob, label: &str, href: &str, fmt: &TextFormat, p: &Palette) -> bool {
    let Some(gh) = github::parse(href) else { return false };
    let text = github::chip_text(&gh, label, href);
    // text-xs font-medium, centred on the line (align-middle)
    let words = TextFormat { font_id: semibold(12.0), color: p.foreground, valign: egui::Align::Center, ..fmt.clone() };
    let space = |spacing: f32| TextFormat { extra_letter_spacing: spacing, ..words.clone() };
    let start = job.text.len();
    // px-2: a no-break space and 5 px more
    job.append("\u{a0}", 0.0, space(5.0));
    // the mark's 16 px: two spaced-out no-break spaces, filled by `label` (as app_chip's)
    let slot = job.text.len();
    job.append("\u{a0}\u{a0}", 0.0, space(5.0));
    let slot = slot..job.text.len();
    // gap-1
    job.append("\u{a0}", 0.0, space(1.0));
    let from = job.text.len();
    job.append(&text.replace(' ', "\u{a0}"), 0.0, words.clone());
    let to = job.text.len();
    job.append("\u{a0}", 0.0, space(5.0));
    let range = start..job.text.len();
    GITHUB.with(|g| g.borrow_mut().push(GhChip { range: range.clone(), slot, words: from..to, fill: p.muted, border: p.border, ink: p.foreground }));
    LINKS.with(|l| l.borrow_mut().push((range, href.to_string())));
    true
}

/// Who an @tag names in the open room (shared/mention.ts): the members by tier, their @handles, and you.
#[derive(Default)]
pub struct People {
    /// Strongest first: the @handle, the email before the @, then the first name or the email's first token; each
    /// folded tag → the members it reaches at that tier.
    tiers: [HashMap<String, Vec<String>>; 3],
    handles: HashMap<String, String>,
    /// users.uid → email (the room's `uids`): whom a mention link `/u/<uid>` names.
    uids: HashMap<String, String>,
    /// agent id → (its person's email, its @name in the room): whom a mention link `/a/<id>` names.
    agents: HashMap<String, (String, String)>,
    me: String,
}

impl People {
    /// The member `tag` names: the first tier that has it, if only one person there (two Rafaels reach no one).
    fn who(&self, tag: &str) -> Option<&str> {
        let key = crate::composer::fold(tag);
        self.tiers.iter().find_map(|t| t.get(&key)).filter(|hit| hit.len() == 1).map(|hit| hit[0].as_str())
    }
}

/// The room's members (`"email @handle"`, read_room's), their names (email → full name) and your email: who an
/// @tag in the messages names (the web's mentionWho).
pub fn set_mentions(members: &[String], names: &HashMap<String, String>, me: &str) {
    let mut people = People { me: me.to_lowercase(), ..Default::default() };
    let local = |e: &str| e.split('@').next().unwrap_or("").to_string();
    for m in members {
        let (email, handle) = m.split_once(' ').unwrap_or((m.as_str(), ""));
        let email = email.to_lowercase();
        let handle = crate::composer::fold(handle.trim().trim_start_matches('@'));
        let first = names.get(&email).and_then(|n| n.split_whitespace().next()).unwrap_or("").to_string();
        let token = local(&email).split(['.', '_', '+', '-']).next().unwrap_or("").to_string();
        for (tier, tags) in [vec![handle.clone()], vec![local(&email)], vec![first, token]].into_iter().enumerate() {
            let mut tags: Vec<String> = tags.iter().map(|t| crate::composer::fold(t)).filter(|t| !t.is_empty()).collect();
            tags.dedup();
            for t in tags {
                people.tiers[tier].entry(t).or_default().push(email.clone());
            }
        }
        if !handle.is_empty() {
            people.handles.insert(email, handle);
        }
    }
    KNOWN.with(|k| {
        let mut k = k.borrow_mut();
        people.uids = std::mem::take(&mut k.uids);
        people.agents = std::mem::take(&mut k.agents);
        *k = people;
    });
}

/// The room's `uids` (email → users.uid: whom a mention link names) and whether a DM can be opened from here (live,
/// as the person): set by main.rs with `set_mentions`, before it draws messages.
pub fn set_ids(uids: &HashMap<String, String>, dm: bool) {
    KNOWN.with(|k| k.borrow_mut().uids = uids.iter().map(|(email, uid)| (uid.to_lowercase(), email.to_lowercase())).collect());
    DM.with(|d| d.set(dm));
}

/// The room's agents by id (`GET /api/books/<id>/agents`: its roster, the removed ones too, and the callable rows that
/// are agents; chat/model.ts agentsByIdOf): whom a mention link `/a/<id>` names. Set by main.rs before it draws messages.
pub fn set_agents(data: Option<&Value>) {
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut agents = HashMap::new();
    if let Some(v) = data {
        let callable = v["callable"].as_array().into_iter().flatten().filter(|r| r["source"] == "agent").map(|r| (s(&r["id"]), r));
        let roster = ["roster_removed", "roster"].into_iter().flat_map(|k| v[k].as_array().into_iter().flatten()).map(|r| (s(&r["agent_id"]), r));
        for (id, r) in callable.chain(roster) {
            let (email, name) = (s(&r["email"]).to_lowercase(), s(&r["name"]));
            if !id.is_empty() && !email.is_empty() && !name.trim().is_empty() {
                agents.insert(id, (email, name));
            }
        }
    }
    KNOWN.with(|k| k.borrow_mut().agents = agents);
}

/// The mention chips drawn since the last call, as probe targets (`mention:<email>`, the first one of each).
pub fn take_drawn() -> Vec<(String, egui::Rect)> {
    DRAWN.with(|d| std::mem::take(&mut *d.borrow_mut()))
}

/// A member's @handle in the open room, if known.
pub fn handle_of(email: &str) -> Option<String> {
    KNOWN.with(|k| k.borrow().handles.get(&email.to_lowercase()).cloned())
}

/// The author of the message about to be drawn (email, name): whose agent an @claude in it is.
pub fn set_author(email: &str, name: &str) {
    AUTHOR.with(|a| *a.borrow_mut() = Some((email.to_lowercase(), name.to_string())));
}

/// What an @tag in a message is (rich-text/project.ts mentions): the room, the app's AI, an agent, a person.
#[derive(Debug, PartialEq)]
enum Tag {
    /// @room / @sala / @todos: everyone here (the composer's @room).
    Room,
    /// @chat, its old @vibe alias, or @ai.
    Ai,
    /// The author's agent: what its pill reads ("@claude" to its owner, "claude de Ana" to everyone else), its
    /// person (the author, when known) and its name.
    Agent { label: String, owner: Option<String>, name: String },
    /// A member: the pill reads their @handle today; yours is bolder.
    Person { shown: String, mine: bool, email: String },
}

fn tag_of(raw: &str) -> Option<Tag> {
    let h = raw.to_lowercase();
    if ["room", "sala", "todos"].contains(&h.as_str()) {
        return Some(Tag::Room);
    }
    let chat = h == crate::api::CHAT_NAME;
    if h == "vibe" || h == "ai" || (chat && KNOWN.with(|k| k.borrow().who(&h).is_none())) {
        return Some(Tag::Ai);
    }
    // an agent's name is never a person's: it wins over a member called Claude (agentMentionTarget's `generic`)
    if agent_name(&h) {
        let label = AUTHOR.with(|a| match &*a.borrow() {
            Some((email, name)) if KNOWN.with(|k| *email != k.borrow().me) && !name.is_empty() => {
                crate::mention::agent_of_person(&h, email, name)
            }
            _ => format!("@{raw}"),
        });
        let owner = AUTHOR.with(|a| a.borrow().as_ref().map(|(email, _)| email.clone()));
        return Some(Tag::Agent { label, owner, name: h });
    }
    KNOWN.with(|k| {
        let k = k.borrow();
        let who = k.who(&h)?;
        let shown = k.handles.get(who).map_or_else(|| format!("@{raw}"), |handle| format!("@{handle}"));
        Some(Tag::Person { shown, mine: who == k.me, email: who.to_string() })
    })
}

/// An agent's name (rich-text/project.ts agentMentionTarget's generic ones: claude, claude-2, codex…, and @vibe).
fn agent_name(h: &str) -> bool {
    let base = h.rsplit_once('-').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(h, |(b, _)| b);
    ["claude", "codex", "agy", "opencode", "gemini", "vibe", "ai"].contains(&base)
}

/// An in-room href a message may link to: `#e<8 hex>` (a thread), `#m<id>` (a message: links.ts, the agent rules'
/// `[the buttons above](#m<id>)`), `#doc`, `#doc:<8 hex>` or `#app:…`; any other `#…` (`[x](#example)`) is not a
/// place and stays text.
fn room_ref(href: &str) -> bool {
    let id = |s: &str| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let message = |s: &str| (1..=15).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    href == "#doc"
        || href.strip_prefix("#e").is_some_and(id)
        || href.strip_prefix("#m").is_some_and(message)
        || href.strip_prefix("#doc:").is_some_and(id)
        || href.starts_with("#app:")
}

/// `shown` in the link colour and clickable to `href` (`label` takes it). A URL has no underline until hovered (the
/// web's `text-link no-underline`, `label` draws the hover's); a `#e<id>` thread ref keeps its underline.
fn link(job: &mut LayoutJob, shown: &str, href: &str, fmt: &TextFormat, p: &Palette) {
    let mut f = fmt.clone();
    f.color = p.link;
    if href.starts_with('#') {
        f.underline = egui::Stroke::new(1.0, p.link);
    }
    let start = job.text.len();
    job.append(shown, 0.0, f);
    LINKS.with(|l| l.borrow_mut().push((start..job.text.len(), href.to_string())));
}

/// The length of the bare URL `s` starts with: up to a space, without the sentence's closing punctuation or a `)` it
/// did not open (`(ver https://x.test/a).` links `https://x.test/a`).
fn url_len(s: &str) -> usize {
    let mut u = &s[..s.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(s.len())];
    // `(` minus `)`, counted once: linear even on a URL followed by thousands of `)`
    let mut open = u.matches('(').count() as isize - u.matches(')').count() as isize;
    loop {
        let t = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
        let t = match t.strip_suffix(')') {
            Some(x) if open < 0 => {
                open += 1;
                x
            }
            _ => t,
        };
        if t.len() == u.len() {
            return u.len();
        }
        u = t;
    }
}

/// An http(s) URL starts at byte `i` of `s` (at a word's start: `nohttps://x` is not one).
fn url_at(s: &str, i: usize) -> bool {
    (i == 0 || !s.as_bytes()[i - 1].is_ascii_alphanumeric()) && (s[i..].starts_with("https://") || s[i..].starts_with("http://"))
}

/// A GFM `www.` autolink starts at byte `i` of `s` (marked, `gfm: true`, an agent's Markdown): `www.` and a domain
/// character, at a word's start.
fn www_at(s: &str, i: usize) -> bool {
    s[i..].starts_with("www.")
        && s[i + 4..].starts_with(|c: char| c.is_ascii_alphanumeric())
        && !s[..i].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '/' | '@' | '-' | '_'))
}

/// The first bare link in `s`: an http(s) URL, or with `www` a GFM `www.` one.
fn link_start(s: &str, www: bool) -> Option<usize> {
    s.match_indices(['h', 'w']).map(|(u, _)| u).find(|&u| url_at(s, u) || (www && www_at(s, u)))
}

/// The byte index of the `)` that closes `s`'s link target (`(`…`)` inside it nest: Wikipedia's `A_(b)`).
fn close_paren(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `text` with its @mentions as the web's chips (rich-text/RichNodes.svelte: purple on a light purple, yours bolder):
/// `@handle` after the start, a space or `(`, when the handle is a member of the room or an agent's name. Bare
/// http(s) URLs and `#e<id>` thread refs are links; with `www` (an agent's Markdown) GFM's `www.` ones too, whose
/// href gets `http://` as marked gives it.
fn plain(job: &mut LayoutJob, text: &str, fmt: &TextFormat, p: &Palette, www: bool) {
    let mut at = 0;
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'h' && url_at(text, i) {
            let end = i + url_len(&text[i..]);
            if !text[i..end].trim_end_matches('/').ends_with(':') {
                job.append(&text[at..i], 0.0, fmt.clone());
                if !app_chip(job, &text[i..end], fmt, p) && !github_chip(job, "", &text[i..end], fmt, p) {
                    link(job, &text[i..end], &text[i..end], fmt, p);
                }
                at = end;
                i = end;
                continue;
            }
        }
        if www && b[i] == b'w' && www_at(text, i) {
            let end = i + url_len(&text[i..]);
            job.append(&text[at..i], 0.0, fmt.clone());
            link(job, &text[i..end], &format!("http://{}", &text[i..end]), fmt, p);
            at = end;
            i = end;
            continue;
        }
        // `#e<8 hex>` of a thread of this room: a link (the web's epicReference: not after a word char, # & or /)
        if b[i] == b'#' && i + 10 <= b.len() && b[i + 1] == b'e' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'_' | b'#' | b'&' | b'/')))
            && b[i + 2..i + 10].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
            && !(i + 10 < b.len() && (b[i + 10].is_ascii_alphanumeric() || matches!(b[i + 10], b'_' | b'-')))
            && EPICS.with(|e| e.borrow().contains_key(&text[i + 2..i + 10]))
        {
            job.append(&text[at..i], 0.0, fmt.clone());
            if !thread_chip(job, &text[i + 2..i + 10], fmt, p) {
                link(job, &text[i..i + 10], &text[i..i + 10], fmt, p);
            }
            at = i + 10;
            i = at;
            continue;
        }
        if b[i] == b'@' && (i == 0 || matches!(b[i - 1], b' ' | b'\n' | b'\t' | b'(')) {
            let end = text[i + 1..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))).map_or(text.len(), |e| i + 1 + e);
            // a trailing dot ends the sentence, not the handle
            let end = text[..end].trim_end_matches('.').len().max(i + 1);
            if let Some(tag) = (end > i + 1).then(|| tag_of(&text[i + 1..end])).flatten() {
                job.append(&text[at..i], 0.0, fmt.clone());
                let (shown, mine, who) = match tag {
                    Tag::Ai if !text[i..end].eq_ignore_ascii_case("@ai") => (crate::api::CHAT_NAME.into(), false, None),
                    Tag::Room | Tag::Ai => (text[i..end].to_string(), false, None),
                    Tag::Agent { label, owner, name } => (label, false, owner.map(|owner| Who::Agent { owner, name })),
                    Tag::Person { shown, mine, email } => (shown, mine, Some(Who::Person(email))),
                };
                mention_chip(job, &shown, mine, who, fmt, p);
                at = end;
                i = end;
                continue;
            }
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    job.append(&text[at..], 0.0, fmt.clone());
}

/// A person's message (plain text, as the web's rich-text/project.ts `human`): 14 pt on 24 pt lines, mentions as
/// chips, http(s) URLs and `[label](https://…)` as links. A ``` block and a `code` span are never linked (their text as
/// typed).
pub fn person_text(text: &str, p: &Palette) -> LayoutJob {
    if let Some(job) = jumbo(text, p) {
        return job;
    }
    let mut job = LayoutJob::default();
    let fmt = TextFormat { font_id: FontId::proportional(14.0), color: p.foreground, line_height: Some(24.0), ..Default::default() };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut n = 0;
    while n < lines.len() {
        // a ``` line opens a block up to the next ``` line; with no closing line the text stays as written
        let close = lines[n].starts_with("```").then(|| (n + 1..lines.len()).find(|&k| lines[k].trim_end().strip_prefix("```").is_some_and(|r| r.trim().is_empty()))).flatten();
        match close {
            Some(close) => {
                job.append(&lines[n..=close].concat(), 0.0, fmt.clone());
                n = close + 1;
            }
            None => {
                person_line(&mut job, lines[n], &fmt, p);
                n += 1;
            }
        }
    }
    job
}

/// A mark of a person's line that the web renders (shared/inlineMarks.ts INLINE_MARK).
enum Mark<'a> {
    /// `` `code` ``: monospace on muted, as typed, never linked.
    Code(&'a str),
    /// `[label](https://…)`.
    Link { label: &'a str, href: &'a str },
    /// `**bold**`, `__underline__`, `~~strikethrough~~`, `_italic_` / `*italic*`: its text, marks inside it too.
    Wrap(Style, &'a str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Strong,
    Underline,
    Strike,
    Em,
}

/// A word char for the marks' edges (`[\p{L}\p{N}_]`, `*` too for `*italic*`).
fn wordish(c: Option<char>, star: bool) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_' || (star && c == '*'))
}

/// `open`…`close` at byte `i` of `line` (INLINE_MARK's lazy `(?=X)[^\n]*?X`): the content's first and last chars
/// pass `edge`, no newline, and with `bound` no word char just outside (`snake_case` and `2*3*4` stay text).
fn wrapped<'a>(line: &'a str, i: usize, mark: &str, edge: impl Fn(char) -> bool, bound: Option<bool>) -> Option<(usize, &'a str)> {
    if !line[i..].starts_with(mark) || bound.is_some_and(|star| wordish(line[..i].chars().next_back(), star)) {
        return None;
    }
    let cs = i + mark.len();
    let first = line[cs..].chars().next().filter(|c| *c != '\n' && edge(*c))?;
    let mut j = cs + first.len_utf8();
    loop {
        let last = line[..j].chars().next_back()?;
        if line[j..].starts_with(mark) && edge(last) && !bound.is_some_and(|star| wordish(line[j + mark.len()..].chars().next(), star)) {
            return Some((j + mark.len(), &line[cs..j]));
        }
        let c = line[j..].chars().next()?;
        if c == '\n' {
            return None;
        }
        j += c.len_utf8();
    }
}

/// The first mark in `line`: the leftmost, and at one place INLINE_MARK's order (code, link, bold, underline,
/// strikethrough, `_`, `*`).
fn person_mark(line: &str) -> Option<(std::ops::Range<usize>, Mark<'_>)> {
    let solid = |c: char| !c.is_whitespace();
    for (i, c) in line.char_indices() {
        let rest = &line[i + c.len_utf8()..];
        match c {
            '`' => {
                if let Some(j) = rest.find(['`', '\n']).filter(|&j| j > 0 && rest[j..].starts_with('`')) {
                    return Some((i..i + j + 2, Mark::Code(&rest[..j])));
                }
            }
            '[' => {
                let Some(close) = rest.find([']', '\n']).filter(|&j| j > 0 && rest[j..].starts_with("](")) else { continue };
                let after = &rest[close + 2..];
                let end = after.find(|c: char| c.is_whitespace() || c == '(' || c == ')').unwrap_or(after.len());
                let href = &after[..end];
                let scheme = ["https://", "http://"].iter().find(|s| href.starts_with(**s)).map_or(0, |s| s.len());
                if scheme > 0 && href.len() > scheme && after[end..].starts_with(')') {
                    return Some((i..i + 1 + close + 2 + end + 1, Mark::Link { label: &rest[..close], href }));
                }
            }
            '*' | '_' | '~' => {
                // (mark, style, word bound and whether `*` counts as a word char there, a one-char mark)
                let tries: &[(&str, Style, Option<bool>, bool)] = match c {
                    '*' => &[("**", Style::Strong, None, false), ("*", Style::Em, Some(true), true)],
                    '_' => &[("__", Style::Underline, Some(false), false), ("_", Style::Em, Some(false), true)],
                    _ => &[("~~", Style::Strike, None, false)],
                };
                for &(mark, style, bound, single) in tries {
                    let edge = |ch: char| solid(ch) && !(single && ch == c);
                    if let Some((end, inner)) = wrapped(line, i, mark, edge, bound) {
                        return Some((i..end, Mark::Wrap(style, inner)));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// A person's line with its marks (project.ts humanText): what is between them as `plain`.
fn person_line(job: &mut LayoutJob, line: &str, fmt: &TextFormat, p: &Palette) {
    let mut rest = line;
    while let Some((range, mark)) = person_mark(rest) {
        plain(job, &rest[..range.start], fmt, p, false);
        match mark {
            // rounded-sm bg-muted px-1 font-mono, at the app's 14 px (the web's text-xs)
            Mark::Code(code) => {
                let mono = mono_in(fmt, 14.0);
                chip(job, code, &mono, fmt, p.muted);
            }
            Mark::Link { label, href } => {
                if !mention_link_chip(job, label, href, fmt, p) {
                    labeled_link(job, label, href, fmt, p);
                }
            }
            Mark::Wrap(style, inner) => {
                let mut f = fmt.clone();
                match style {
                    Style::Strong => f.font_id = self::bold(fmt.font_id.size),
                    Style::Em => f.font_id = ds::italic(fmt.font_id.size),
                    // underline decoration-1 (painted by `label`), line-through: the text's colour
                    Style::Underline => {}
                    Style::Strike => f.strikethrough = egui::Stroke::new(1.0, fmt.color),
                }
                let start = job.text.len();
                person_line(job, inner, &f, p);
                if style == Style::Underline {
                    UNDERLINES.with(|u| u.borrow_mut().push((start..job.text.len(), fmt.color)));
                }
            }
        }
        rest = &rest[range.end..];
    }
    plain(job, rest, fmt, p, false);
}

/// How the composer's field shows a piece of its text while you write (the marks as `**…**` muted, the text they
/// hold styled): `md::field_marks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldMark {
    /// The typed marks themselves (`**`, `_`, `` ` ``, `[`, `](url)`, `> `, a ``` line): muted.
    Marker,
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Link,
    /// A quote's text (`> `): muted, as the message shows it.
    Quote,
}

/// The pieces of the composer's text to style (byte ranges), read as a sent message reads them (person_mark, the
/// quote and ``` blocks of `person`), so what the field shows is what goes.
pub fn field_marks(text: &str) -> Vec<(std::ops::Range<usize>, FieldMark)> {
    let mut out = vec![];
    let mut at = 0;
    let mut fence = false;
    for line in text.split('\n') {
        let end = at + line.len();
        if line.starts_with("```") {
            out.push((at..end, FieldMark::Marker));
            fence = !fence;
        } else if fence {
            out.push((at..end, FieldMark::Code));
        } else if let Some(rest) = line.strip_prefix("> ").or_else(|| (line == ">").then_some("")) {
            let m = line.len() - rest.len();
            out.push((at..at + m, FieldMark::Marker));
            out.push((at + m..end, FieldMark::Quote));
            field_line(rest, at + m, &mut out);
        } else {
            field_line(line, at, &mut out);
        }
        at = end + 1;
    }
    out
}

fn field_line(line: &str, base: usize, out: &mut Vec<(std::ops::Range<usize>, FieldMark)>) {
    let offset = |inner: &str| inner.as_ptr() as usize - line.as_ptr() as usize;
    let mut from = 0;
    while let Some((range, mark)) = person_mark(&line[from..]) {
        let (a, b) = (base + from + range.start, base + from + range.end);
        match mark {
            Mark::Code(_) => {
                out.push((a..a + 1, FieldMark::Marker));
                out.push((a + 1..b - 1, FieldMark::Code));
                out.push((b - 1..b, FieldMark::Marker));
            }
            Mark::Link { label, .. } => {
                let (l0, l1) = (base + offset(label), base + offset(label) + label.len());
                out.push((a..l0, FieldMark::Marker));
                out.push((l0..l1, FieldMark::Link));
                out.push((l1..b, FieldMark::Marker));
            }
            Mark::Wrap(style, inner) => {
                let (i0, i1) = (base + offset(inner), base + offset(inner) + inner.len());
                let kind = match style {
                    Style::Strong => FieldMark::Bold,
                    Style::Em => FieldMark::Italic,
                    Style::Underline => FieldMark::Underline,
                    Style::Strike => FieldMark::Strike,
                };
                out.push((a..i0, FieldMark::Marker));
                out.push((i0..i1, kind));
                out.push((i1..b, FieldMark::Marker));
                field_line(inner, i0, out);
            }
        }
        from += range.end;
    }
}

/// A person's message as the web's `human` blocks: its text (person_text), a ``` block up to a ``` line
/// (`rounded-control bg-muted p-3 font-mono leading-5`, at the app's 14 px), and lines that start with `> ` as a quote
/// (`my-3 border-l-2 border-border pl-3 text-muted-foreground`). Blank lines around a block are dropped. A ``` block
/// that starts the message keeps its 12 px from the name.
/// Returns where it drew (the text's own box, as wide as its longest line).
pub fn person(ui: &mut Ui, text: &str, p: &Palette) -> egui::Rect {
    // its blocks touch (the gaps are added here); the caller's spacing stays as it was
    ui.scope(|ui| person_blocks(ui, text, p)).response.rect
}

fn person_blocks(ui: &mut Ui, text: &str, p: &Palette) {
    let lines: Vec<&str> = text.split('\n').collect();
    let quote = |l: &str| l.strip_prefix('>').is_some_and(|r| r.is_empty() || r.starts_with(' '));
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut plain_lines: Vec<&str> = vec![];
    let mut gap = 0.0;
    let mut started = false;
    let flush = |ui: &mut Ui, plain_lines: &mut Vec<&str>, gap: &mut f32, started: &mut bool| {
        if plain_lines.iter().any(|l| !l.trim().is_empty()) {
            if *started {
                ui.add_space(*gap);
            }
            label(ui, person_text(&plain_lines.join("\n"), p));
            *started = true;
            *gap = 0.0;
        }
        plain_lines.clear();
    };
    let mut at = 0;
    while at < lines.len() {
        let close = lines[at].starts_with("```").then(|| (at + 1..lines.len()).find(|&k| lines[k].strip_prefix("```").is_some_and(|r| r.trim().is_empty()))).flatten();
        let block = close.is_some() || quote(lines[at]);
        if !block {
            plain_lines.push(lines[at]);
            at += 1;
            continue;
        }
        while plain_lines.last().is_some_and(|l| l.trim().is_empty()) {
            plain_lines.pop();
        }
        flush(ui, &mut plain_lines, &mut gap, &mut started);
        if started || close.is_some() {
            ui.add_space(gap.max(12.0));
        }
        if let Some(close) = close {
            let code = lines[at + 1..close].join("\n");
            egui::Frame::new().fill(p.muted).corner_radius(radius::CONTROL).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::horizontal().id_salt(ui.next_auto_id()).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&code).monospace().size(14.0).line_height(Some(20.0)).color(p.foreground)).extend());
                });
            });
            at = close + 1;
        } else {
            let mut quoted = vec![];
            while at < lines.len() && quote(lines[at]) {
                let l = &lines[at][1..];
                quoted.push(l.strip_prefix(' ').unwrap_or(l));
                at += 1;
            }
            let mut job = person_text(&quoted.join("\n"), p);
            // text-muted-foreground: the strokes too (line-through, the underline label paints)
            for s in &mut job.sections {
                if s.format.color == p.foreground {
                    s.format.color = p.muted_fg;
                }
                if s.format.strikethrough.color == p.foreground {
                    s.format.strikethrough.color = p.muted_fg;
                }
            }
            UNDERLINES.with(|u| u.borrow_mut().iter_mut().filter(|(_, c)| *c == p.foreground).for_each(|(_, c)| *c = p.muted_fg));
            let r = ui.horizontal(|ui| {
                ui.add_space(14.0);
                label(ui, job);
            });
            let bar = r.response.rect;
            ui.painter().vline(bar.left() + 1.0, bar.y_range(), egui::Stroke::new(2.0, p.border));
        }
        started = true;
        gap = 12.0;
        while at < lines.len() && lines[at].trim().is_empty() {
            at += 1;
        }
    }
    flush(ui, &mut plain_lines, &mut gap, &mut started);
}

/// An inline mark of an agent's Markdown (marked's, as the web renders it).
#[derive(Debug, PartialEq)]
enum Span {
    Bold,
    Italic,
    Strike,
    Code,
    /// `[label](href)`; `href` a `#…` that is no place in the room drops the link and keeps the label.
    Link,
}

/// The first complete mark in `s`: (where it starts, its inner text's range, where it ends, which). An unclosed `**`,
/// `` ` `` or `[` is text, so the words around it stay one run (an @mention or a URL is not cut there).
fn next_span(s: &str) -> Option<(usize, std::ops::Range<usize>, usize, Span)> {
    // a mark whose closer is nowhere in the rest of the line never closes later either: stop looking for it, so a line
    // of thousands of `[` or `*` stays linear
    let (mut dead_pair, mut dead_tick, mut dead_paren) = (Vec::<&str>::new(), false, false);
    // a `[` before this byte finds the same `]`, already known not to be followed by `(`
    let mut bracket_skip = 0;
    for (i, c) in s.char_indices() {
        let rest = &s[i..];
        let mut pair = |m: &'static str, kind: Span| {
            if dead_pair.contains(&m) {
                return None;
            }
            let after = rest.strip_prefix(m)?;
            let Some(j) = after.find(m) else {
                dead_pair.push(m);
                return None;
            };
            (j > 0 && !after.starts_with(' ')).then(|| (i, i + m.len()..i + m.len() + j, i + 2 * m.len() + j, kind))
        };
        let found = match c {
            '*' if rest.starts_with("**") => pair("**", Span::Bold),
            '*' => pair("*", Span::Italic).filter(|(_, r, _, _)| !s[r.clone()].ends_with(' ')),
            '~' if rest.starts_with("~~") => pair("~~", Span::Strike),
            // `_x_` only at a word's edges: snake_case stays as typed
            '_' if !s[..i].chars().next_back().is_some_and(char::is_alphanumeric) => pair("_", Span::Italic)
                .filter(|(_, _, end, _)| !s[*end..].starts_with(|c: char| c.is_alphanumeric() || c == '_')),
            '`' if !dead_tick => match rest[1..].find('`') {
                None => {
                    dead_tick = true;
                    None
                }
                Some(j) => (j > 0).then(|| (i, i + 1..i + 1 + j, i + 2 + j, Span::Code)),
            },
            // the text ends at its first `]`: `[A] costs (x), see [docs](url)` links only `docs`
            '[' if !dead_paren && i >= bracket_skip => {
                let after = &rest[1..];
                match after.find(']') {
                    None => {
                        dead_paren = true;
                        None
                    }
                    Some(a) if !after[a..].starts_with("](") => {
                        bracket_skip = i + 1 + a;
                        None
                    }
                    Some(a) => match close_paren(&after[a + 2..]) {
                        None => {
                            dead_paren = true;
                            None
                        }
                        Some(j) => Some((i, i + 1..i + 1 + a, i + 1 + a + 2 + j + 1, Span::Link)),
                    },
                }
            }
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn inline(job: &mut LayoutJob, line: &str, size: f32, bold: bool, lh: Option<f32>, p: &Palette) {
    let font = if bold { semibold(size) } else { FontId::proportional(size) };
    spans(job, line, &TextFormat { font_id: font, color: p.foreground, line_height: lh, ..Default::default() }, p);
}

/// `line`'s marks in `fmt`: what a `**`, `*`/`_` or `~~` holds is marks too (marked's inline tokens), so a link or an
/// @mention link in bold is one (`**[@franca-vedita](…/a/<id>): status.**`).
fn spans(job: &mut LayoutJob, line: &str, fmt: &TextFormat, p: &Palette) {
    let mut rest = line;
    while !rest.is_empty() {
        let next = next_span(rest);
        // a bare URL before the next mark is one link, whatever `[`, `` ` `` or `**` it holds (`?q[0]=1`)
        let url = link_start(rest, true);
        if let Some(u) = url.filter(|&u| next.as_ref().is_none_or(|(i, ..)| u < *i)) {
            let end = u + url_len(&rest[u..]);
            plain(job, &rest[..end], fmt, p, true);
            rest = &rest[end..];
            continue;
        }
        let Some((i, inner, end, kind)) = next else {
            plain(job, rest, fmt, p, true);
            break;
        };
        plain(job, &rest[..i], fmt, p, true);
        let body = &rest[inner.clone()];
        let mut f = fmt.clone();
        match kind {
            Span::Bold => {
                f.font_id = self::bold(fmt.font_id.size);
                spans(job, body, &f, p);
            }
            Span::Italic => {
                f.italics = true;
                spans(job, body, &f, p);
            }
            Span::Strike => {
                f.strikethrough = egui::Stroke::new(1.0, fmt.color);
                spans(job, body, &f, p);
            }
            // the web's `rounded-sm bg-muted px-1 py-0.5 font-mono text-xs`: 12 px mono in a muted chip
            Span::Code => {
                let mono = TextFormat { font_id: FontId::monospace(12.0), color: fmt.color, line_height: mono_in(fmt, 12.0).line_height, ..Default::default() };
                chip(job, body, &mono, fmt, p.muted);
            }
            Span::Link => {
                let href = &rest[inner.end + 2..end - 1];
                if mention_link_chip(job, body, href, fmt, p) {
                    // drawn
                } else if href.starts_with('#') && !room_ref(href) {
                    job.append(body, 0.0, fmt.clone());
                } else {
                    labeled_link(job, body, href, fmt, p);
                }
            }
        }
        rest = &rest[end..];
    }
}

/// A doc's Markdown (web DocumentPreview → RichNodes): the chat's metrics, headings as the web's h1/h2/h3
/// (20/18/16 px on 28/24/24 px lines, 12 px above and below).
pub fn doc(ui: &mut Ui, text: &str, p: &Palette) {
    render_with(ui, text, p, true, true);
}

/// A chat message's Markdown with the web's metrics (rich-text/RichNodes.svelte): 24 px lines, paragraphs 8 px
/// apart, list items 4 px apart, code blocks 12 px on 20 px lines in a muted box with 12 px padding. Only 1–3 emoji is
/// drawn big (chat/Message.svelte `jumbo`).
pub fn chat(ui: &mut Ui, text: &str, p: &Palette) {
    if let Some(job) = jumbo(text, p) {
        ui.add(egui::Label::new(job).wrap());
        return;
    }
    render_with(ui, text, p, true, false);
}

/// A message that is only 1 to 3 emoji (web chat/jumboEmoji.ts): one at `text-2xl`, two or three at `text-xl`.
pub fn jumbo(text: &str, p: &Palette) -> Option<LayoutJob> {
    let n = crate::emoji::jumbo_count(text);
    let t = match n {
        0 => return None,
        1 => ds::text::XL2,
        _ => ds::text::XL,
    };
    Some(LayoutJob::single_section(text.trim().to_string(), TextFormat { font_id: FontId::proportional(t.size), color: p.foreground, line_height: Some(t.line_height), ..Default::default() }))
}

/// A table row's cells (`| a | b |`, the outer pipes optional; `\|` is a pipe in a cell).
fn table_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').filter(|r| !r.ends_with('\\')).unwrap_or(t);
    let mut cells = vec![String::new()];
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => cells.last_mut().unwrap().push(chars.next().unwrap()),
            '|' => cells.push(String::new()),
            _ => cells.last_mut().unwrap().push(c),
        }
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

/// GFM's delimiter row (`|:--|--:|`): each column's alignment, or None when `line` is not one.
fn table_aligns(line: &str) -> Option<Vec<egui::Align>> {
    if !line.contains('-') || !line.contains('|') {
        return None;
    }
    table_cells(line)
        .iter()
        .map(|c| {
            let dashes = c.trim_start_matches(':').trim_end_matches(':');
            (!dashes.is_empty() && dashes.bytes().all(|b| b == b'-')).then(|| match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => egui::Align::Center,
                (false, true) => egui::Align::RIGHT,
                _ => egui::Align::LEFT,
            })
        })
        .collect()
}

/// A thematic break: three or more of the same `-`, `*` or `_`, spaces between allowed.
fn is_rule(t: &str) -> bool {
    let s: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    s.len() >= 3 && ["-", "*", "_"].iter().any(|m| s.chars().all(|c| c.to_string() == *m))
}

/// `12. x` / `3) x`: the number as written and the item's text.
fn ordered(t: &str) -> Option<(&str, &str)> {
    let n = t.find(|c: char| !c.is_ascii_digit())?;
    (n > 0 && n <= 9).then_some(())?;
    let rest = &t[n..];
    let body = rest.strip_prefix(". ").or(rest.strip_prefix(") "))?;
    Some((&t[..n + 1], body))
}

/// The widest run of `glyphs` (char, x, advance width) that egui never breaks inside: the text between whitespace (a
/// no-break space joins, as a chip's padding does), with the space after it (egui wraps a row its trailing space does
/// not fit in, at the last punctuation: `"` alone above `Indústrias`). A cell narrower than that cuts its word.
pub(crate) fn longest_word(glyphs: impl IntoIterator<Item = (char, f32, f32)>) -> f32 {
    let mut longest: f32 = 0.0;
    let mut word: Option<(f32, f32)> = None;
    for (c, x, w) in glyphs {
        if c.is_whitespace() && c != '\u{a0}' {
            if let Some((a, _)) = word.take() {
                longest = longest.max(x + w - a);
            }
        } else {
            word = Some(word.map_or((x, x + w), |(a, _)| (a, x + w)));
        }
    }
    word.map_or(longest, |(a, b)| longest.max(b - a))
}

/// A table's column widths, as a browser lays out `table-layout: auto; width: 100%` (the web's table): each column
/// between its `mins` (its longest word) and `maxs` (its text on one line). Everything on one line fits: the columns
/// at their one-line width, the rest of `avail` shared in proportion to it. Else, above their minimums, the room left
/// goes to each column in proportion to what it still wants. When even the minimums do not fit, the table is wider
/// than `avail` and scrolls sideways (never a word cut in letters); then each column is as wide as its text up to
/// `CELL_READ` (a long text reads in lines of a few words, not one per line), or its minimum when that is more.
pub(crate) fn column_widths(mins: &[f32], maxs: &[f32], avail: f32) -> Vec<f32> {
    let maxs: Vec<f32> = maxs.iter().zip(mins).map(|(m, n)| m.max(*n)).collect();
    let (sum_min, sum_max): (f32, f32) = (mins.iter().sum(), maxs.iter().sum());
    if sum_max <= avail {
        return maxs.iter().map(|m| if sum_max > 0.0 { m * avail / sum_max } else { avail / maxs.len().max(1) as f32 }).collect();
    }
    if sum_min >= avail {
        return mins.iter().zip(&maxs).map(|(n, m)| n.max(m.min(CELL_READ))).collect();
    }
    let want = sum_max - sum_min;
    mins.iter().zip(&maxs).map(|(n, m)| n + (m - n) * (avail - sum_min) / want).collect()
}

/// A column's width (padding included) in a table that scrolls sideways, when its text is longer.
const CELL_READ: f32 = 200.0;
/// A cell's text never makes its column wider than this to keep a word whole (a long URL wraps inside it instead).
pub(crate) const CELL_WORD_MAX: f32 = 280.0;
/// A column with more than a word or two is at least this wide (its text), so it never shrinks to a sliver of
/// one-letter-wide words while another column takes the room.
pub(crate) const CELL_MIN: f32 = 48.0;

/// The web's table (RichNodes: `my-3 w-full border-collapse text-sm`, cells `border px-3 py-2 align-top`, `th`
/// font-semibold): full width, columns sized as the browser's auto layout does (`column_widths`), text wrapped
/// between words in its cell, top-aligned; a table whose words do not fit scrolls sideways, as the web's doc does.
fn table(ui: &mut Ui, id: egui::Id, rows: &[Vec<String>], aligns: &[egui::Align], p: &Palette) {
    let cols = aligns.len();
    // border-collapse: neighbours share a 1 px line, half of it inside each cell, so a one-line row takes 37 px
    let (pad_x, pad_y, lh) = (12.5, 8.5, 20.0);
    let avail = ui.available_width() - 1.0;
    // each cell's job, with the links and chips it laid out (handed back to `label` when it is drawn)
    type Cell = (LayoutJob, Vec<(std::ops::Range<usize>, String)>, Vec<(std::ops::Range<usize>, Color32)>, Vec<AppChip>, Vec<(std::ops::Range<usize>, Who)>);
    let cells: Vec<Vec<Cell>> = rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            (0..cols)
                .map(|c| {
                    let mut job = LayoutJob::default();
                    inline(&mut job, row.get(c).map_or("", String::as_str), 14.0, r == 0, Some(lh), p);
                    (
                        job,
                        LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())),
                        CHIPS.with(|l| std::mem::take(&mut *l.borrow_mut())),
                        MARKS.with(|l| std::mem::take(&mut *l.borrow_mut())),
                        MENTIONS.with(|l| std::mem::take(&mut *l.borrow_mut())),
                    )
                })
                .collect()
        })
        .collect();
    // each column's (longest word, one-line width), its padding included
    let (mut mins, mut maxs) = (vec![0.0_f32; cols], vec![0.0_f32; cols]);
    for row in &cells {
        for (c, (job, ..)) in row.iter().enumerate() {
            let mut j = job.clone();
            j.wrap.max_width = f32::INFINITY;
            let g = ui.fonts_mut(|f| f.layout_job(j));
            let word = longest_word(g.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| (g.chr, g.pos.x, g.advance_width))));
            let line = g.size().x;
            // +1: egui wraps a row that is a hair over its width
            mins[c] = mins[c].max(word.min(CELL_WORD_MAX).max(line.min(CELL_MIN)) + 2.0 * pad_x + 1.0);
            maxs[c] = maxs[c].max(line + 2.0 * pad_x + 1.0);
        }
    }
    let widths = column_widths(&mins, &maxs, avail);
    let total: f32 = widths.iter().sum();
    let heights: Vec<f32> = cells
        .iter()
        .map(|row| {
            row.iter()
                .zip(&widths)
                .map(|((job, ..), w)| {
                    let mut j = job.clone();
                    j.wrap.max_width = w - 2.0 * pad_x;
                    ui.fonts_mut(|f| f.layout_job(j)).size().y
                })
                .fold(lh, f32::max)
                + 2.0 * pad_y
        })
        .collect();
    let draw = |ui: &mut Ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(total + 1.0, heights.iter().sum::<f32>() + 1.0), egui::Sense::hover());
        let stroke = egui::Stroke::new(1.0, p.border);
        let mut y = rect.top() + 0.5;
        for (row, h) in cells.into_iter().zip(&heights) {
            let mut x = rect.left() + 0.5;
            for (((mut job, links, chips, marks, mentions), w), align) in row.into_iter().zip(&widths).zip(aligns) {
                let cell = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(*w, *h));
                ui.painter().rect_stroke(cell, 0.0, stroke, egui::StrokeKind::Middle);
                job.wrap.max_width = w - 2.0 * pad_x;
                LINKS.with(|l| *l.borrow_mut() = links);
                CHIPS.with(|l| *l.borrow_mut() = chips);
                MARKS.with(|l| *l.borrow_mut() = marks);
                MENTIONS.with(|l| *l.borrow_mut() = mentions);
                let inner = cell.shrink2(egui::vec2(pad_x, pad_y));
                // laid out from the left (where `label` puts its chips and link hits), the box moved for center/right
                let gw = ui.fonts_mut(|f| f.layout_job(job.clone())).size().x;
                let dx = match *align {
                    egui::Align::Center => (inner.width() - gw) / 2.0,
                    egui::Align::Max => inner.width() - gw,
                    egui::Align::Min => 0.0,
                }
                .max(0.0);
                let at = egui::Rect::from_min_max(inner.min + egui::vec2(dx, 0.0), inner.max);
                // a child: drawing a cell never moves the parent's cursor (it stays below the table)
                label(&mut ui.new_child(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::top_down(egui::Align::LEFT))), job);
                x += w;
            }
            y += h;
        }
    };
    if total <= avail + 0.5 {
        draw(ui);
    } else {
        // a cut column is not a lost one: the bar stays (faint until hovered) and the cut edge fades out
        let out = ui
            .scope(|ui| {
                ui.spacing_mut().scroll.dormant_handle_opacity = 0.5;
                egui::ScrollArea::horizontal()
                    .id_salt(id)
                    .auto_shrink([false, true])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .show(ui, draw)
            })
            .inner;
        let view = out.inner_rect;
        let fade = |rect: egui::Rect, right: bool| {
            let clear = p.background.gamma_multiply(0.0);
            let (l, r) = if right { (clear, p.background) } else { (p.background, clear) };
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rect.left_top(), l);
            mesh.colored_vertex(rect.right_top(), r);
            mesh.colored_vertex(rect.right_bottom(), r);
            mesh.colored_vertex(rect.left_bottom(), l);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(mesh);
        };
        if out.content_size.x - out.state.offset.x - view.width() > 1.0 {
            fade(egui::Rect::from_min_max(egui::pos2(view.right() - TABLE_FADE, view.top()), view.right_bottom()), true);
        }
        if out.state.offset.x > 1.0 {
            fade(egui::Rect::from_min_max(view.left_top(), egui::pos2(view.left() + TABLE_FADE, view.bottom())), false);
        }
    }
}

/// How wide the fade is at a sideways-scrolling table's cut edge.
const TABLE_FADE: f32 = 32.0;

/// A fenced block (RichNodes `pre` + CodeBlock.svelte): `rounded-control bg-muted p-3 pr-11`, 12 px mono on 20 px
/// lines, long lines scroll sideways (`whitespace-pre overflow-x-auto`), and a copy button at the top right that fades
/// in while the block is hovered and shows a check for 2 s after a copy.
/// `id` is the block's own (its place in the message), so its scroll and "Copiado" survive what is drawn before it.
/// A doc's block is the chat's (DocumentPreview draws RichNodes' CodeBlock too). A non-chat text's block keeps its
/// own look (`plain`): radius 8, 8 px padding, wrapped, no copy button.
fn code_block(ui: &mut Ui, id: egui::Id, code: &str, lang: &str, p: &Palette, plain: bool) {
    if plain {
        egui::Frame::new().fill(p.muted).corner_radius(radius::MD).inner_margin(8.0).show(ui, |ui| {
            if lang == "mermaid" {
                ui.label(RichText::new(crate::i18n::tr("Diagrama")).size(12.0).color(p.muted_fg));
            }
            ui.label(RichText::new(code.trim_end()).monospace().size(12.0).color(p.foreground));
        });
        return;
    }
    let frame = egui::Frame::new()
        .fill(p.muted)
        .corner_radius(radius::CONTROL)
        .inner_margin(egui::Margin { left: 12, right: 44, top: 12, bottom: 12 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // ponytail: Mermaid is drawn as its source under a label; render it when docs lean on diagrams
            if lang == "mermaid" {
                ui.label(RichText::new(crate::i18n::tr("Diagrama")).size(12.0).color(p.muted_fg));
            }
            egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(code.trim_end()).monospace().size(12.0).line_height(Some(20.0)).color(p.foreground)).extend());
            });
        });
    let rect = frame.response.rect;
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let until = ctx.data(|d| d.get_temp::<f64>(id.with("copied"))).unwrap_or(0.0);
    let copied = now < until;
    if copied {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
    }
    let shown = copied || ui.rect_contains_pointer(rect);
    let reduce = ds::motion::reduce_motion();
    let t = ctx.animate_bool_with_time_and_easing(id.with("shown"), shown, if reduce { 0.0 } else { ds::motion::COLOR_SECS }, ds::motion::ease_out_cubic);
    if t <= 0.0 {
        return;
    }
    let at = egui::Rect::from_min_size(egui::pos2(rect.right() - 6.0 - 28.0, rect.top() + 6.0), egui::Vec2::splat(28.0));
    let label = crate::i18n::tr(if copied { "Copiado" } else { "Copiar código" });
    // a child over the block: the parent's cursor stays below it
    let mut over = ui.new_child(egui::UiBuilder::new().id_salt(id.with("copy")).max_rect(at));
    over.multiply_opacity(t);
    let r = ds::button::Button::icon(if copied { crate::icons::Icon::Check } else { crate::icons::Icon::Copy }, label)
        .variant(ds::button::Variant::Ghost)
        .size(ds::button::Size::IconSm)
        .color(p.muted_fg)
        .hover(p.input, p.foreground)
        .show(&mut over);
    if r.clicked() {
        ctx.copy_text(code.trim_end().to_string());
        ctx.data_mut(|d| d.insert_temp(id.with("copied"), now + 2.0));
    }
}

fn render_with(ui: &mut Ui, text: &str, p: &Palette, chat: bool, doc: bool) {
    ui.spacing_mut().item_spacing.y = if chat { 0.0 } else { 4.0 };
    let lh = chat.then_some(24.0);
    let mut prev_item = false;
    // chat: margins collapse as CSS block margins do (the larger one wins); nothing before the first block
    let mut gap: f32 = 0.0;
    let mut started = false;
    // a block with `my-*` margins (code, quote, table, rule) starts: the larger margin above it, and its own after
    let block = |ui: &mut Ui, gap: &mut f32, started: &mut bool, margin: f32| {
        if chat {
            if *started {
                ui.add_space(gap.max(margin));
            }
            *started = true;
            *gap = margin;
        }
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut n = 0;
    let mut codes = 0usize;
    let mut tables = 0usize;
    // the indents of the open lists, outermost first
    let mut lists: Vec<usize> = vec![];
    let mut prev_depth = 0;
    while n < lines.len() {
        let line = lines[n];
        n += 1;
        let t = line.trim_start();
        if let Some(fence) = t.strip_prefix("```") {
            let lang = fence.trim().to_lowercase();
            let close = (n..lines.len()).find(|&k| lines[k].trim_start().starts_with("```")).unwrap_or(lines.len());
            let code = lines[n..close].iter().map(|l| format!("{l}\n")).collect::<String>();
            n = close + 1;
            block(ui, &mut gap, &mut started, 12.0);
            codes += 1;
            let plain = !chat;
            code_block(ui, ui.id().with(("md_code", codes)), &code, &lang, p, plain);
            prev_item = false;
            continue;
        }
        // > quote (RichNodes: `my-3 border-l-2 border-border pl-3 text-muted-foreground`), its lines up to the
        // first that is not one, drawn as Markdown of its own
        if t.starts_with('>') {
            let mut quote = String::new();
            let mut k = n - 1;
            while k < lines.len() {
                let Some(q) = lines[k].trim_start().strip_prefix('>') else { break };
                quote.push_str(q.strip_prefix(' ').unwrap_or(q));
                quote.push('\n');
                k += 1;
            }
            n = k;
            block(ui, &mut gap, &mut started, 12.0);
            let muted = Palette { foreground: p.muted_fg, ..*p };
            let r = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(14.0);
                ui.vertical(|ui| render_with(ui, &quote, &muted, chat, doc));
            });
            let x = r.response.rect.left() + 1.0;
            ui.painter().vline(x, r.response.rect.y_range(), egui::Stroke::new(2.0, p.border));
            prev_item = false;
            continue;
        }
        // a GFM table: a row of cells, then the delimiter row
        if t.contains('|') && n < lines.len() {
            if let Some(aligns) = table_aligns(lines[n]).filter(|a| a.len() == table_cells(line).len()) {
                let mut rows = vec![table_cells(line)];
                let mut k = n + 1;
                while k < lines.len() && lines[k].contains('|') && !lines[k].trim().is_empty() {
                    rows.push(table_cells(lines[k]));
                    k += 1;
                }
                n = k;
                block(ui, &mut gap, &mut started, 12.0);
                tables += 1;
                table(ui, ui.id().with(("md_table", tables, &rows[0])), &rows, &aligns, p);
                prev_item = false;
                continue;
            }
        }
        // --- (RichNodes `hr`: my-4 border-border)
        if is_rule(t) {
            block(ui, &mut gap, &mut started, 16.0);
            if !chat {
                ui.add_space(4.0);
            }
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(1.0, p.border));
            prev_item = false;
            continue;
        }
        let heading = if doc { [16.0, 18.0, 20.0] } else { [15.0, 17.0, 20.0] };
        let number = ordered(t);
        let (size, bold, body, prefix) = if let Some(h) = t.strip_prefix("#### ").or(t.strip_prefix("##### ")).or(t.strip_prefix("###### ")) {
            // h4–h6: the web's h3 size (RichNodes `text-base leading-6`)
            (heading[0], true, h, "")
        } else if let Some(h) = t.strip_prefix("### ") {
            (heading[0], true, h, "")
        } else if let Some(h) = t.strip_prefix("## ") {
            (heading[1], true, h, "")
        } else if let Some(h) = t.strip_prefix("# ") {
            (heading[2], true, h, "")
        } else if let Some(b) = ["- [ ] ", "* [ ] ", "+ [ ] "].iter().find_map(|m| t.strip_prefix(m)) {
            (14.0, false, b, "☐  ")
        } else if let Some(b) = ["- [x] ", "* [x] ", "+ [x] ", "- [X] ", "* [X] ", "+ [X] "].iter().find_map(|m| t.strip_prefix(m)) {
            (14.0, false, b, "☑  ")
        } else if let Some(b) = t.strip_prefix("- ").or(t.strip_prefix("* ")).or(t.strip_prefix("+ ")) {
            (14.0, false, b, "•  ")
        } else if let Some((num, b)) = number {
            (14.0, false, b, num)
        } else {
            (14.0, false, line, "")
        };
        if body.trim().is_empty() {
            if chat {
                gap = gap.max(8.0);
            } else {
                ui.add_space(4.0);
            }
            prev_item = false;
            continue;
        }
        let item = !prefix.is_empty();
        // a heading (web RichNodes: my-3, Inter 500): a doc's and, since the web draws them there too, a chat's
        let head = (doc || chat) && size > 14.0;
        let lead = leading_width(line);
        // the list an item sits in: one level deeper for each indent past its parent's (a line at the margin that is
        // no item ends the list)
        let depth = if item {
            while lists.last().is_some_and(|&w| w > lead) {
                lists.pop();
            }
            if lists.last() != Some(&lead) {
                lists.push(lead);
            }
            lists.len() - 1
        } else {
            if lead == 0 {
                lists.clear();
            }
            0
        };
        if chat {
            if head {
                gap = gap.max(ds::sp(3.0));
            } else if started && (item != prev_item || (item && depth != prev_depth)) {
                gap = gap.max(ds::sp(2.0)); // a list's my-2 against a paragraph's, or against the item it is nested in
            }
            if started {
                ui.add_space(if item && prev_item && gap == 0.0 { 4.0 } else { gap });
            }
            started = true;
            gap = if head { 12.0 } else { 0.0 };
        }
        // a doc's list items sit on 20 px lines (the web's prose there), headings on 28/24
        let lh = if head { Some(if size >= 20.0 { 28.0 } else { 24.0 }) } else if doc && item { Some(20.0) } else { lh };
        (prev_item, prev_depth) = (item, depth);
        let f = TextFormat { font_id: FontId::proportional(size), color: p.foreground, line_height: lh, ..Default::default() };
        if chat && item {
            // the web's list-disc / list-decimal with pl-5, nested lists pl-5 more: the marker in a 20 px gutter (a
            // bullet 3 px in, a number and its space ending at 20), the text after it and its wrapped rows under it
            // (not under the marker); a task item's box starts the text, in mono (`mr-1 font-mono`)
            let mut job = LayoutJob::default();
            if let Some(task) = prefix.chars().next().filter(|c| *c != '•' && number.is_none()) {
                let mono = TextFormat { font_id: FontId::monospace(size), ..f.clone() };
                job.append(&task.to_string(), 0.0, mono);
                job.append(" ", 0.0, f.clone());
            }
            inline(&mut job, body, size, bold, lh, p);
            let marker = if number.is_some() { format!("{prefix} ") } else { "•".to_string() };
            let row = lh.unwrap_or(20.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(depth as f32 * LIST_INDENT);
                let (gutter, _) = ui.allocate_exact_size(egui::vec2(LIST_INDENT, row), egui::Sense::hover());
                let g = ui.fonts_mut(|fo| fo.layout_job(LayoutJob::single_section(marker, f.clone())));
                let x = if number.is_some() { gutter.right() - g.size().x } else { gutter.left() + 3.0 };
                ui.painter().galley(egui::pos2(x, gutter.top()), g, p.foreground);
                label(ui, job);
            });
            continue;
        }
        let indent = (line.len() - t.len()) as f32 * 4.0 + if prefix.is_empty() || number.is_some() { 0.0 } else { 4.0 };
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width() - indent;
        if number.is_some() {
            job.append(&format!("{prefix}  "), 0.0, TextFormat { color: p.muted_fg, ..f });
        } else if !prefix.is_empty() {
            job.append(prefix, 0.0, TextFormat { color: p.muted_fg, ..f });
        }
        // headings are the web's font-semibold (Inter 500), a doc's too
        inline(&mut job, body, size, bold, lh, p);
        ui.horizontal(|ui| {
            ui.add_space(indent);
            label(ui, job);
        });
    }
}

/// A list's indent (the web's `pl-5`): the marker's gutter, and how far a nested list sits in from its parent.
const LIST_INDENT: f32 = 20.0;

/// How far `line` is indented, in columns (a tab is 4).
fn leading_width(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

#[cfg(test)]
mod mention_tests {
    use super::*;

    #[test]
    fn mentions_light_up() {
        set_mentions(&["gui@x @gui".into(), "g@x @gimenes".into()], &HashMap::new(), "gui@x");
        let p = crate::theme::LIGHT;
        let job = person_text("oi @gimenes, e o @claude-2 (@gui). mail a@b e @ninguem", &p);
        let lit: Vec<&str> = job.sections.iter().filter(|s| s.format.color == p.purple_text).map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0]).collect();
        assert_eq!(lit, vec!["@gimenes", "@claude-2", "@gui"]);
    }
}

#[cfg(test)]
mod url_tests {
    use super::*;

    fn links(job: &LayoutJob) -> Vec<(String, String)> {
        LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())).into_iter().map(|(r, h)| (job.text[r].to_string(), h)).collect()
    }

    #[test]
    fn bare_urls_link() {
        set_mentions(&["h@x @hugo".into()], &HashMap::new(), "h@x");
        let p = crate::theme::LIGHT;
        let job = person_text("https://a.test/plp.html @hugo a ux, (ver http://b.test/x_(y)). nohttps://c.test e https://", &p);
        assert_eq!(links(&job), vec![("https://a.test/plp.html".into(), "https://a.test/plp.html".into()), ("http://b.test/x_(y)".into(), "http://b.test/x_(y)".into())]);
        assert!(job.sections.iter().any(|s| s.format.color == p.purple_text && &job.text[s.byte_range.start.0..s.byte_range.end.0] == "@hugo"));
    }

    #[test]
    fn markdown_links_carry_their_url() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "o [doc](https://d.test/1) e [A](https://w.test/A_(b)), [B] (x) [c](https://c.test)", 14.0, false, None, &p);
        assert_eq!(links(&job), vec![("doc".into(), "https://d.test/1".into()), ("A".into(), "https://w.test/A_(b)".into()), ("c".into(), "https://c.test".into())]);
    }

    #[test]
    fn bare_urls_keep_markdown_markers() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "veja https://x.test/?q[0]=1&a=`b` e **ok**", 14.0, false, None, &p);
        assert_eq!(links(&job), vec![("https://x.test/?q[0]=1&a=".into(), "https://x.test/?q[0]=1&a=".into())]);
        assert!(job.sections.iter().any(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == "ok"));
    }

    #[test]
    fn trailing_parens_trim_in_one_pass() {
        let s = format!("https://a.b/{}", ")".repeat(50_000));
        assert_eq!(url_len(&s), "https://a.b/".len());
        assert_eq!(url_len("https://a.b/(c))."), "https://a.b/(c)".len());
    }
}

#[cfg(test)]
mod epic_ref_tests {
    use super::*;

    #[test]
    fn thread_refs_link_when_the_room_has_them() {
        set_epics("", [("86f0a8a7".to_string(), "Domínios".to_string())].into_iter());
        let p = crate::theme::LIGHT;
        let job = person_text("é esta: #e86f0a8a7 (ok), não #eabcdef12 nem a#e86f0a8a7", &p);
        let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        assert_eq!(links.iter().map(|(r, h)| (&job.text[r.clone()], h.as_str())).collect::<Vec<_>>(), vec![("#e86f0a8a7", "#e86f0a8a7")]);
    }
}

#[cfg(test)]
mod link_style_tests {
    use super::*;

    fn links(job: &LayoutJob) -> Vec<(String, String)> {
        LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())).into_iter().map(|(r, h)| (job.text[r].to_string(), h)).collect()
    }

    fn pair(text: &str, href: &str) -> (String, String) {
        (text.to_string(), href.to_string())
    }

    #[test]
    fn urls_have_no_underline_until_hovered() {
        set_epics("", [("86f0a8a7".to_string(), "Domínios".to_string())].into_iter());
        let p = crate::theme::LIGHT;
        let job = person_text("veja https://a.test/x e #e86f0a8a7", &p);
        let _ = links(&job);
        let style = |t: &str| job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == t).map(|s| (s.format.color, s.format.underline));
        assert_eq!(style("https://a.test/x"), Some((p.link, egui::Stroke::NONE)), "the web's text-link no-underline");
        assert_eq!(style("#e86f0a8a7"), Some((p.link, egui::Stroke::new(1.0, p.link))), "a thread ref keeps its underline");
    }

    #[test]
    fn gfm_www_links_in_an_agents_markdown_only() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "docs em www.deco.chat/b/1, não awww.x.test nem `www.code.test`", 14.0, false, None, &p);
        assert_eq!(links(&job), vec![pair("www.deco.chat/b/1", "http://www.deco.chat/b/1")]);
        assert!(crate::bridge::safe_link("http://www.deco.chat/b/1").is_some(), "the click goes through safe_link");
        // a person's text links only http(s) (rich-text/project.ts sourceLink)
        let job = person_text("www.deco.chat", &p);
        assert!(links(&job).is_empty());
    }

    #[test]
    fn an_agents_hash_link_must_name_a_room_place() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "[x](#example) [t](#e86f0a8a7) [d](#doc) [dd](#doc:86f0a8a7) [a](#app:room/poll)", 14.0, false, None, &p);
        assert_eq!(
            links(&job),
            vec![pair("t", "#e86f0a8a7"), pair("d", "#doc"), pair("dd", "#doc:86f0a8a7"), pair("a", "#app:room/poll")]
        );
        assert!(job.text.starts_with("x "), "an unknown #… keeps its label as text");
    }

    #[test]
    fn person_markdown_links_and_code_spans() {
        set_mentions(&["g@x @gimenes".into()], &HashMap::new(), "");
        let p = crate::theme::LIGHT;
        CHIPS.with(|c| c.borrow_mut().clear());
        let job = person_text("olhá [o site](https://deco.chat/a) é `https://code.test/y` @gimenes https://x.test/b", &p);
        let chips = CHIPS.with(|c| std::mem::take(&mut *c.borrow_mut()));
        assert_eq!(links(&job), vec![pair("o site", "https://deco.chat/a"), pair("https://x.test/b", "https://x.test/b")]);
        // inline code is the web's <code>: its text in mono on a muted chip, the backticks gone
        assert!(job.text.contains("\u{a0}https://code.test/y\u{a0}") && !job.text.contains('`') && !job.text.contains("[o site]"));
        assert!(chips.iter().any(|(r, fill)| *fill == p.muted && job.text[r.clone()].contains("https://code.test/y")));
        assert!(job.sections.iter().any(|s| s.format.color == p.purple_text && &job.text[s.byte_range.start.0..s.byte_range.end.0] == "@gimenes"));
        // not a web link: the text as typed
        let job = person_text("[x](javascript:alert(1))", &p);
        assert!(links(&job).is_empty());
    }

    #[test]
    fn the_field_shows_the_marks_muted_and_their_text_styled() {
        let shown = |t: &str| field_marks(t).into_iter().map(|(r, m)| (t[r].to_string(), m)).collect::<Vec<_>>();
        use FieldMark::*;
        assert_eq!(shown("a **b** c"), vec![("**".into(), Marker), ("b".into(), Bold), ("**".into(), Marker)]);
        assert_eq!(shown("[teste](https://x.test)"), vec![("[".into(), Marker), ("teste".into(), Link), ("](https://x.test)".into(), Marker)]);
        assert_eq!(shown("`x` ~~y~~"), vec![("`".into(), Marker), ("x".into(), Code), ("`".into(), Marker), ("~~".into(), Marker), ("y".into(), Strike), ("~~".into(), Marker)]);
        assert_eq!(shown("**a _b_**")[3..], [("_".to_string(), Marker), ("b".to_string(), Italic), ("_".to_string(), Marker)]);
        assert_eq!(shown("> oi\n```\nx\n```"), vec![("> ".into(), Marker), ("oi".into(), Quote), ("```".into(), Marker), ("x".into(), Code), ("```".into(), Marker)]);
        assert!(shown("**solto").is_empty(), "an unclosed mark is text");
    }

    #[test]
    fn person_marks_as_the_web() {
        let p = crate::theme::LIGHT;
        let style = |job: &LayoutJob, t: &str| job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == t).map(|s| s.format.clone());
        UNDERLINES.with(|u| u.borrow_mut().clear());
        let job = person_text("a **b** __c__ ~~d~~ _e_ *f* **g _h_**", &p);
        let under = UNDERLINES.with(|u| std::mem::take(&mut *u.borrow_mut()));
        assert_eq!(job.text, "a b c d e f g h");
        assert_eq!(style(&job, "b").unwrap().font_id, bold(14.0));
        assert!(under.iter().any(|(r, c)| *c == p.foreground && &job.text[r.clone()] == "c"), "underline-offset-2, painted by label");
        assert_eq!(style(&job, "d").unwrap().strikethrough, egui::Stroke::new(1.0, p.foreground));
        assert_eq!(style(&job, "e").unwrap().font_id, ds::italic(14.0));
        assert_eq!(style(&job, "f").unwrap().font_id, ds::italic(14.0));
        assert_eq!(style(&job, "h").unwrap().font_id, ds::italic(14.0), "marks inside marks");
        // only between words: snake_case, 2*3*4, a lone ** and marks over a space stay text
        for t in ["snake_case_name", "2*3*4", "a ** b", "_ x_", "**x\ny**"] {
            assert_eq!(person_text(t, &p).text, t, "{t}");
        }
        assert_eq!(person_text("__init__", &p).text, "init", "underline is Discord's");
    }

    #[test]
    fn person_code_blocks_are_not_linked() {
        let p = crate::theme::LIGHT;
        let job = person_text("antes https://a.test/1\n```\ncurl https://a.test/2\n```\ndepois https://a.test/3", &p);
        assert_eq!(links(&job).into_iter().map(|(_, h)| h).collect::<Vec<_>>(), vec!["https://a.test/1", "https://a.test/3"]);
        // an unclosed ``` is text: its URL is a link
        let job = person_text("```\nhttps://a.test/4", &p);
        assert_eq!(links(&job).len(), 1);
    }

    /// `text` laid out with the app's fonts at `width`, and the link runs of its first URL (to the next space).
    fn runs_of(text: &str, width: f32) -> (Vec<(egui::Rect, f32)>, Vec<egui::Rect>) {
        let p = crate::theme::LIGHT;
        let mut job = person_text(text, &p);
        let _ = links(&job);
        job.wrap.max_width = width;
        let start = job.text.find("https").unwrap();
        let end = job.text[start..].find(' ').map_or(job.text.len(), |e| start + e);
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut out = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let g = ui.fonts_mut(|f| f.layout_job(job.clone()));
            out = Some((link_runs(&g, start..end, egui::Pos2::ZERO), g.rows.iter().map(|r| r.rect()).collect()));
        });
        frame.textures_delta.clear();
        out.unwrap()
    }

    #[test]
    fn a_wrapped_link_has_one_rect_per_row() {
        // `ab ` stays alone on the first row, the URL wraps over the next ones
        let (runs, rows) = runs_of("ab https://example.test/a/very/long/path/that/wraps/over/rows fim", 160.0);
        assert!(rows.len() >= 3 && runs.len() >= 2, "{} rows, {} runs", rows.len(), runs.len());
        assert!(runs[0].0.top() >= rows[0].bottom(), "nothing of the first row is the link");
        assert!(runs.windows(2).all(|w| w[0].0.top() < w[1].0.top()), "one per row, in order");
        assert!(runs.iter().all(|(r, b)| r.right() <= 160.5 && r.top() < *b && *b < r.bottom()), "inside the wrap, baseline in its row");
    }

    #[test]
    fn a_link_rect_covers_only_its_glyphs() {
        let (runs, rows) = runs_of("ab https://x.test/a fim", 600.0);
        assert_eq!((rows.len(), runs.len()), (1, 1));
        let (r, _) = runs[0];
        assert!(r.left() > 10.0, "`ab ` is not the link: {r:?}");
        assert!(r.right() < rows[0].right() - 10.0, "` fim` is not the link: {r:?} in {:?}", rows[0]);
    }

    /// The height `chat` gives `text` (the app's fonts, a wide column).
    fn chat_height(text: &str) -> f32 {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut h = 0.0;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            h = ui.vertical(|ui| chat(ui, text, &crate::theme::LIGHT)).response.rect.height();
        });
        frame.textures_delta.clear();
        h
    }

    #[test]
    fn chat_headings_and_lists_keep_the_webs_margins() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        // h1 on a 28 px line, my-3 to the paragraph (RichNodes h1 `text-xl leading-7 my-3`)
        let h1 = chat_height("# Título\npara");
        assert!(near(h1, 28.0 + 12.0 + 24.0), "{h1}");
        let h3 = chat_height("### Título\npara");
        assert!(near(h3, 24.0 + 12.0 + 24.0), "{h3}");
        // a list's my-2 against a paragraph, items 4 apart (space-y-1)
        let list = chat_height("para\n- a\n- b\nfim");
        assert!(near(list, 24.0 + 8.0 + 24.0 + 4.0 + 24.0 + 8.0 + 24.0), "{list}");
    }

    #[test]
    fn h4_to_h6_are_headings_and_nested_items_are_items() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        let h3 = chat_height("### Título\npara");
        for h in ["#### Título\npara", "##### Título\npara", "###### Título\npara"] {
            assert!(near(chat_height(h), h3), "{h}");
        }
        // a nested list is a list of its own: 8 px (my-2) into it and out of it, 4 between its items (space-y-1)
        let flat = |n: f32| n * 24.0 + (n - 1.0) * 4.0;
        assert!(near(chat_height("- a\n- b\n- c"), flat(3.0)));
        assert!(near(chat_height("- a\n  - b\n    - c"), flat(3.0) + 2.0 * 4.0));
        let out = chat_height("- a\n  - b\n  - c\n- d\n- e");
        assert!(near(out, flat(5.0) + 2.0 * 4.0), "{out}");
        assert!(near(chat_height("+ a\n+ b"), chat_height("- a\n- b")));
    }

    #[test]
    fn task_boxes_have_a_mono_glyph() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        // not `has_glyph`: it says no for any glyph of the font that also has the replacement character (◻)
        let mut drawn = vec![];
        ctx.run_ui(Default::default(), |ui| {
            let g = ui.fonts_mut(|f| f.layout_no_wrap("☐☑\u{10fffd}".into(), FontId::monospace(14.0), Color32::BLACK));
            drawn = g.rows[0].row.glyphs.iter().map(|g| g.uv_rect.min).collect();
        })
        .textures_delta
        .clear();
        assert!(drawn[0] != drawn[2] && drawn[1] != drawn[2] && drawn[0] != drawn[1], "a task box is the missing-glyph box: {drawn:?}");
    }
}

#[cfg(test)]
mod rich_tests {
    use super::*;
    use crate::emoji::jumbo_count;

    fn take_chips() -> Vec<(std::ops::Range<usize>, Color32)> {
        CHIPS.with(|c| std::mem::take(&mut *c.borrow_mut()))
    }

    fn styled<'a>(job: &'a LayoutJob, text: &str) -> Option<&'a TextFormat> {
        job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == text).map(|s| &s.format)
    }

    #[test]
    fn inline_code_is_a_padded_12px_mono_chip() {
        let p = crate::theme::LIGHT;
        let _ = take_chips();
        let mut job = LayoutJob::default();
        inline(&mut job, "rode `cargo test` agora", 14.0, false, Some(24.0), &p);
        let chips = take_chips();
        assert_eq!(chips.len(), 1);
        assert_eq!(&job.text[chips[0].0.clone()], "\u{a0}cargo test\u{a0}", "px-1 each side");
        assert_eq!(chips[0].1, p.muted);
        let f = styled(&job, "cargo test").unwrap();
        assert_eq!((f.font_id.size, f.background), (12.0, Color32::TRANSPARENT), "text-xs, the box is painted rounded by `label`");
    }

    #[test]
    fn mentions_are_chips() {
        set_mentions(&["g@x @gimenes".into()], &HashMap::new(), "me@x");
        let p = crate::theme::LIGHT;
        let _ = take_chips();
        let job = person_text("oi @gimenes", &p);
        let chips = take_chips();
        assert_eq!(chips.iter().map(|(r, ..)| &job.text[r.clone()]).collect::<Vec<_>>(), vec!["\u{a0}@gimenes\u{a0}"]);
        assert_eq!(chips[0].1, BRAND_PURPLE.gamma_multiply(0.12), "RichNodes: rounded-sm bg-brand-purple/12 px-1");
        assert_eq!(take_mentions(), vec![Who::Person("g@x".into())], "its card is gimenes's");
        assert_eq!(styled(&job, "@gimenes").unwrap().color, p.purple_text);
    }

    fn take_mentions() -> Vec<Who> {
        MENTIONS.with(|m| std::mem::take(&mut *m.borrow_mut())).into_iter().map(|(_, w)| w).collect()
    }

    #[test]
    fn mention_links_are_chips() {
        // the screenshot's message: `[@dex](https://chat.decocms.com/u/<uid>)` drew as a link to the profile URL
        let names: HashMap<String, String> = [("dex@x".to_string(), "Dex".to_string())].into();
        set_mentions(&["dex@x @dex".into(), "me@x @eu".into()], &names, "me@x");
        set_ids(&[("dex@x".to_string(), "910d12049636899e7f29cd0131".to_string()), ("me@x".to_string(), "00000000000000000000000001".to_string())].into(), true);
        set_author("me@x", "Eu");
        let p = crate::theme::LIGHT;
        let pills = |text: &str| {
            let _ = take_chips();
            let _ = take_mentions();
            LINKS.with(|l| l.borrow_mut().clear());
            let job = person_text(text, &p);
            let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())).len();
            let chips: Vec<(String, Color32)> = take_chips().into_iter().map(|(r, fill)| (job.text[r].trim_matches('\u{a0}').to_string(), fill)).collect();
            (chips, take_mentions(), links)
        };
        let (chips, who, links) = pills("[@dex](https://chat.decocms.com/u/910d12049636899e7f29cd0131) eu tenho conta");
        assert_eq!((chips, who, links), (vec![("@dex".to_string(), BRAND_PURPLE.gamma_multiply(0.12))], vec![Who::Person("dex@x".into())], 0));
        // yours is bolder; a uid the room doesn't know falls back to the label; one nobody here answers to stays a link
        assert_eq!(pills("[@eu](https://chat.decocms.com/u/00000000000000000000000001)").0[0].1, BRAND_PURPLE.gamma_multiply(0.25));
        assert_eq!(pills("[@dex](https://chat.decocms.com/u/ffffffffffffffffffffffffff)").1, vec![Who::Person("dex@x".into())]);
        // one no one here answers to: its chip under the label, which opens the link (no card)
        let (chips, who, links) = pills("[@ninguem](https://chat.decocms.com/u/ffffffffffffffffffffffffff)");
        assert_eq!((chips.len(), chips[0].0.as_str(), who.len(), links), (1, "@ninguem", 0, 1));
        // an agent link by its full form: its person's card; a plain profile link (by handle) is no mention
        let (chips, who, _) = pills("[@dex-claude](https://chat.decocms.com/a/a_1f2e)");
        assert_eq!((chips[0].0.as_str(), who), ("@dex-claude", vec![Who::Agent { owner: "dex@x".into(), name: "claude".into() }]));
        assert_eq!(pills("[@dex](https://chat.decocms.com/u/dex)").2, 1);
        // an agent's Markdown too
        let _ = take_mentions();
        let mut job = LayoutJob::default();
        inline(&mut job, "oi [@dex](https://chat.decocms.com/u/910d12049636899e7f29cd0131)", 14.0, false, None, &p);
        assert_eq!(take_mentions(), vec![Who::Person("dex@x".into())]);
        assert!(job.text.contains("\u{a0}@dex\u{a0}"));
        set_ids(&HashMap::new(), false);
    }

    #[test]
    fn agent_links_are_chips() {
        // Rafael's screenshot: an agent's `**[@franca-vedita](…/a/<id>): status.**` drew `[@franca-vedita]` and its URL
        let names: HashMap<String, String> = [("pedro@x".to_string(), "Pedro França".to_string())].into();
        set_mentions(&["pedro@x @franca".into(), "me@x @eu".into()], &names, "me@x");
        set_ids(&HashMap::new(), true);
        set_author("pedro@x", "Pedro França");
        let p = crate::theme::LIGHT;
        let id = "a_21583e7cf50b6c28b8d5c08e786a67df";
        let agent = |text: &str| {
            let _ = take_chips();
            let _ = take_mentions();
            LINKS.with(|l| l.borrow_mut().clear());
            let mut job = LayoutJob::default();
            inline(&mut job, text, 14.0, false, None, &p);
            let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut())).into_iter().map(|(_, h)| h).collect::<Vec<_>>();
            let chips: Vec<String> = take_chips().into_iter().map(|(r, _)| job.text[r].trim_matches('\u{a0}').to_string()).collect();
            (job.text.replace('\u{a0}', ""), chips, take_mentions(), links)
        };
        let vedita = || vec![Who::Agent { owner: "pedro@x".into(), name: "vedita".into() }];
        // in bold, by its full form (the roster not read yet): the chip, its card; never the brackets or the URL
        let (text, chips, who, links) = agent(&format!("**[@franca-vedita](https://chat.decocms.com/a/{id}): status.**"));
        assert_eq!((text.as_str(), chips, who, links), ("@franca-vedita: status.", vec!["@franca-vedita".to_string()], vedita(), vec![]));
        // by its id in the roster: its full form today, whatever the label says
        set_agents(Some(&serde_json::json!({"roster": [{"email": "pedro@x", "name": "vedita", "agent_id": id, "kind": "claude"}]})));
        let (_, chips, who, _) = agent(&format!("[@old-name](https://chat.decocms.com/a/{id})"));
        assert_eq!((chips, who), (vec!["@franca-vedita".to_string()], vedita()));
        // a relative link, a label without its @, in italics and struck through too
        for text in [format!("[@franca-vedita](/a/{id})"), format!("[franca-vedita](https://chat.decocms.com/a/{id})"), format!("_[@x](/a/{id})_"), format!("~~[@x](/a/{id})~~")] {
            assert_eq!(agent(&text).2, vedita(), "{text}");
        }
        // an agent no one here knows: its chip under the label, a click opens its page
        let (_, chips, who, links) = agent("[@ninguem-bot](/a/a_ffff)");
        assert_eq!((chips, who, links), (vec!["@ninguem-bot".to_string()], vec![], vec!["https://chat.decocms.com/a/a_ffff".to_string()]));
        // a sentence is no name: a link; a link elsewhere or to a room is no mention
        let (text, chips, _, links) = agent(&format!("[o agent do França](https://chat.decocms.com/a/{id})"));
        assert_eq!((text.as_str(), chips.len(), links.len()), ("o agent do França", 0, 1));
        assert!(agent(&format!("[@franca-vedita](https://evil.test/a/{id})")).1.is_empty());
        // a person's message: the same chip (a person's links are http(s) only, as the web's INLINE_MARK)
        let _ = take_mentions();
        let _ = person_text(&format!("**[@franca-vedita](https://chat.decocms.com/a/{id})** fez"), &p);
        assert_eq!(take_mentions(), vedita());
        set_agents(None);
        set_ids(&HashMap::new(), false);
    }

    #[test]
    fn a_channel_bots_mention_reads_its_own_name() {
        // Gimenes (deco.chat thread 0865958b): `@bot-<id>-dex` in a message and a raw `[@bot-…-dex](…/a/…)` in a quote
        set_mentions(&["me@x @eu".into()], &HashMap::new(), "me@x");
        set_ids(&HashMap::new(), true);
        let p = crate::theme::LIGHT;
        let bot = "bot-b139a2252ca7c314@channel.invalid";
        let stored = "Responde aqui [@bot-b139a2252ca7c314-dex](https://chat.decocms.com/a/a_6dex) , o pagode";
        let chips = |text: &str| {
            let _ = take_chips();
            let job = person_text(text, &p);
            take_chips().into_iter().map(|(r, _)| job.text[r].trim_matches('\u{a0}').to_string()).collect::<Vec<_>>()
        };
        // the roster not read yet: the old internal label still reads as the bot's own name
        assert_eq!(chips(stored), vec!["@dex".to_string()]);
        assert_eq!(plain_mentions(stored), "Responde aqui @dex , o pagode");
        // by its id in the roster: its own @name, whatever the label
        set_agents(Some(&serde_json::json!({"roster": [{"email": bot, "name": "dex", "agent_id": "a_6dex", "kind": "channel"}]})));
        assert_eq!(chips("oi [@x](https://chat.decocms.com/a/a_6dex)"), vec!["@dex".to_string()]);
        assert_eq!(plain_mentions(stored), "Responde aqui @dex , o pagode");
        // a person's agent keeps its full form; text with no link is as it was
        set_mentions(&["me@x @eu".into(), "ana@x @ana".into()], &HashMap::new(), "me@x");
        set_agents(Some(&serde_json::json!({"roster": [{"email": "ana@x", "name": "claude", "agent_id": "a_1", "kind": "claude"}]})));
        assert_eq!(plain_mentions("vê [@old](https://chat.decocms.com/a/a_1) aí"), "vê @ana-claude aí");
        assert_eq!(plain_mentions("sem link"), "sem link");
        set_agents(None);
        set_ids(&HashMap::new(), false);
    }

    #[test]
    fn every_kind_of_mention_is_a_pill() {
        let names: HashMap<String, String> = [("ana.souza@x".to_string(), "Ana Souza".to_string())].into();
        set_mentions(&["ana.souza@x @aninha".into(), "me@x @eu".into(), "rafa.a@x".into(), "rafa.b@x".into()], &names, "me@x");
        let p = crate::theme::LIGHT;
        let pills = |text: &str| {
            let _ = take_chips();
            let job = person_text(text, &p);
            take_chips().into_iter().map(|(r, fill)| (job.text[r].trim_matches('\u{a0}').replace('\u{a0}', " "), fill)).collect::<Vec<_>>()
        };
        let other = BRAND_PURPLE.gamma_multiply(0.12);
        // @room (and @sala, @todos), the app's AI, a person by first name (shown as their @handle), you (bolder)
        assert_eq!(
            pills("@room @sala @vibe @chat @ana @eu"),
            vec![("@room".into(), other), ("@sala".into(), other), ("chat".into(), other), ("chat".into(), other), ("@aninha".into(), other), ("@eu".into(), BRAND_PURPLE.gamma_multiply(0.25))]
        );
        // two people at the same strength reach no one; a stranger stays text
        assert!(pills("@rafa @ninguem").is_empty());
        // an @claude is the author's agent: "@claude" to its owner, "claude de Ana" to everyone else
        set_author("ana.souza@x", "Ana");
        assert_eq!(pills("vê isso @claude")[0].0, crate::i18n::trf("{via} de {who}", &[("via", "claude"), ("who", "Ana")]));
        set_author("me@x", "você");
        assert_eq!(pills("vê isso @claude-2")[0].0, "@claude-2");
    }

    #[test]
    fn emphasis_strike_and_unclosed_marks() {
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "a *it* e _it2_ e ~~del~~ e **b** e snake_case_name e 2 * 3 e **aberto", 14.0, false, None, &p);
        assert!(styled(&job, "it").unwrap().italics && styled(&job, "it2").unwrap().italics);
        assert_ne!(styled(&job, "del").unwrap().strikethrough, egui::Stroke::NONE);
        assert_eq!(styled(&job, "b").unwrap().font_id, bold(14.0));
        assert!(job.text.contains("snake_case_name") && job.text.contains("2 * 3") && job.text.contains("**aberto"));
    }

    #[test]
    fn tables_rules_and_ordered_items_parse() {
        assert_eq!(table_cells("| a | b \\| c |"), vec!["a", "b | c"]);
        assert_eq!(table_aligns("|:--|:-:|--:|"), Some(vec![egui::Align::LEFT, egui::Align::Center, egui::Align::RIGHT]));
        assert_eq!(table_aligns("| a | b |"), None);
        assert!(is_rule("---") && is_rule("* * *") && !is_rule("--") && !is_rule("- a"));
        assert_eq!(ordered("12. doze"), Some(("12.", "doze")));
        assert_eq!(ordered("3) três"), Some(("3)", "três")));
        assert_eq!(ordered("2026 foi"), None);
    }

    #[test]
    fn jumbo_only_for_one_to_three_emoji() {
        assert_eq!(jumbo_count("👍"), 1);
        assert_eq!(jumbo_count(" 🎉 🎉 "), 2);
        assert_eq!(jumbo_count("🇧🇷👍🏽❤️"), 3);
        assert_eq!(jumbo_count("👍👍👍👍"), 0);
        assert_eq!(jumbo_count("ok 👍"), 0);
        assert_eq!(jumbo_count("©"), 0);
        let p = crate::theme::LIGHT;
        assert_eq!(person_text("👍", &p).sections[0].format.font_id.size, ds::text::XL2.size);
        assert_eq!(person_text("👍👍", &p).sections[0].format.font_id.size, ds::text::XL.size);
    }

    fn height(text: &str) -> f32 {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut h = 0.0;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            h = ui.vertical(|ui| chat(ui, text, &crate::theme::LIGHT)).response.rect.height();
        });
        frame.textures_delta.clear();
        h
    }

    #[test]
    fn blocks_keep_the_webs_margins() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        // blockquote my-3 between paragraphs
        let q = height("a\n> citação\nb");
        assert!(near(q, 24.0 + 12.0 + 24.0 + 12.0 + 24.0), "{q}");
        // hr my-4, 1 px
        let r = height("a\n\n---\n\nb");
        assert!(near(r, 24.0 + 16.0 + 1.0 + 16.0 + 24.0), "{r}");
        // a code block: p-3 around 20 px lines
        let c = height("```\nx\ny\n```");
        assert!(near(c, 12.0 + 40.0 + 12.0), "{c}");
        // a table: two 20 px rows with py-2 and the 1 px lines between and around them (border-collapse)
        let t = height("| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(near(t, 2.0 * (20.0 + 16.0) + 3.0), "{t}");
    }

    /// Inline code sits on the line's baseline, an agent's (12 px) and a person's (14 px), and keeps the 24 px line.
    #[test]
    fn inline_code_shares_the_texts_baseline() {
        let p = crate::theme::LIGHT;
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut agent = LayoutJob::default();
        inline(&mut agent, "rode `test` agora", 14.0, false, Some(24.0), &p);
        for (who, job) in [("agent", agent), ("person", person_text("rode `test` agora", &p))] {
            let _ = take_chips();
            let mut at = None;
            let mut frame = ctx.run_ui(Default::default(), |ui| {
                let g = ui.fonts_mut(|f| f.layout_job(job.clone()));
                let y = |c: char| g.rows[0].row.glyphs.iter().find(|g| g.chr == c).unwrap().pos.y;
                at = Some((y('r'), y('s'), g.size().y));
            });
            frame.textures_delta.clear();
            let (text, code, h) = at.unwrap();
            assert!((text - code).abs() <= 1.0, "{who}: text at {text}, code at {code}");
            assert_eq!(h, 24.0, "{who}");
        }
    }

    /// A person's ``` block keeps 12 px from the name when it starts the message, and from the text around it.
    #[test]
    fn a_persons_block_keeps_its_margins() {
        let tall = |text: &str| {
            let ctx = egui::Context::default();
            crate::install_fonts(&ctx);
            let mut h = 0.0;
            let mut frame = ctx.run_ui(Default::default(), |ui| h = person(ui, text, &crate::theme::LIGHT).height());
            frame.textures_delta.clear();
            h
        };
        let block = 12.0 + 20.0 + 12.0;
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        let (first, middle) = (tall("```\nx\n```"), tall("a\n```\nx\n```\nb"));
        assert!(near(first, 12.0 + block), "{first}");
        assert!(near(middle, 24.0 + 12.0 + block + 12.0 + 24.0), "{middle}");
        assert!(near(tall("> x"), 24.0), "a quote at the start has none");
    }

    /// The ☐ comes from the system's symbols font, as a browser falls back: half as wide as the emoji font's.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_task_box_is_a_mono_glyph_wide() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut w = 0.0;
        let mut frame = ctx.run_ui(Default::default(), |ui| w = ui.fonts_mut(|f| f.glyph_width(&FontId::monospace(14.0), '☐')));
        frame.textures_delta.clear();
        assert!((w - 8.4).abs() < 0.2, "{w}");
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;

    /// The bottom of everything `text` draws, and where the parent's cursor ends (they must agree: nothing after a
    /// block draws inside it).
    fn bottoms(text: &str, hover: Option<egui::Pos2>) -> (f32, f32) {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut out = (0.0, 0.0);
        for _ in 0..3 {
            let mut input = egui::RawInput::default();
            if let Some(at) = hover {
                input.events.push(egui::Event::PointerMoved(at));
            }
            let mut frame = ctx.run_ui(input, |ui| {
                let r = ui.vertical(|ui| {
                    chat(ui, text, &crate::theme::LIGHT);
                    ui.min_rect().bottom()
                });
                out = (r.inner, r.response.rect.bottom());
            });
            frame.textures_delta.clear();
        }
        out
    }

    #[test]
    fn a_hovered_code_block_and_a_table_keep_the_cursor_below() {
        let text = "```\nx\ny\n```\n| a | b |\n|:-:|--:|\n| 1 | 2 |\nfim";
        let (_, still) = bottoms(text, None);
        let (_, hovered) = bottoms(text, Some(egui::pos2(20.0, 20.0)));
        assert!((still - hovered).abs() < 0.5, "hovering the code block moved what follows: {still} vs {hovered}");
        // code 64 + my-3 12 + table 2×37 + 1 + 12 + a 24 px line
        assert!((still - (64.0 + 12.0 + 75.0 + 12.0 + 24.0)).abs() < 0.5, "{still}");
    }

    #[test]
    fn a_pipeless_rule_is_no_delimiter_row() {
        assert_eq!(table_aligns("---"), None);
        assert!(table_aligns("--- | ---").is_some());
    }

    #[test]
    fn unclosed_marks_stay_linear() {
        let line = "[".repeat(40_000) + &"*".repeat(40_000) + &"_ ".repeat(20_000) + &"`".repeat(1) + &"~~".repeat(20_000);
        let t = std::time::Instant::now();
        let mut job = LayoutJob::default();
        inline(&mut job, &line, 14.0, false, None, &crate::theme::LIGHT);
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn a_word_runs_to_the_space_after_it() {
        // `ab cde f`: each glyph 10 wide; `cde ` (with its space) is the widest
        let glyphs = "ab cde f".chars().enumerate().map(|(i, c)| (c, i as f32 * 10.0, 10.0));
        assert_eq!(longest_word(glyphs), 40.0);
        // a no-break space (a chip's padding) joins
        let glyphs = "a\u{a0}bc d".chars().enumerate().map(|(i, c)| (c, i as f32 * 10.0, 10.0));
        assert_eq!(longest_word(glyphs), 50.0);
        assert_eq!(longest_word(std::iter::empty()), 0.0);
    }

    #[test]
    fn columns_fit_take_the_rest_in_proportion() {
        let w = column_widths(&[40.0, 60.0], &[100.0, 300.0], 800.0);
        assert_eq!(w, vec![200.0, 600.0]);
    }

    #[test]
    fn columns_between_min_and_max_share_by_what_they_still_want() {
        // 100 of room over the minimums; the first wants 60 more, the second 340
        let w = column_widths(&[40.0, 60.0], &[100.0, 400.0], 200.0);
        assert!((w[0] - 55.0).abs() < 0.01 && (w[1] - 145.0).abs() < 0.01, "{w:?}");
        assert!((w.iter().sum::<f32>() - 200.0).abs() < 0.01);
    }

    #[test]
    fn columns_that_do_not_fit_keep_their_words_and_scroll() {
        // the doc's six columns in a 430 px pane: never below a column's longest word
        let mins = [44.0, 120.0, 110.0, 180.0, 110.0, 180.0];
        let maxs = [44.0, 300.0, 160.0, 190.0, 600.0, 900.0];
        let w = column_widths(&mins, &maxs, 430.0);
        assert!(w.iter().zip(&mins).all(|(w, m)| w >= m), "{w:?}");
        assert!(w.iter().sum::<f32>() > 430.0, "wider than the pane: it scrolls");
        assert_eq!(w[0], 44.0, "a short column stays as wide as its text");
        assert_eq!((w[1], w[4]), (CELL_READ, CELL_READ), "a long text reads in lines of a few words");
        assert_eq!(w[3], 190.0, "a column that fits on one line in CELL_READ stays on one line");
    }

    /// `text` in a table cell as wide as its longest word: the rows egui wraps it into.
    fn cell_rows(text: &str) -> Vec<String> {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let p = crate::theme::LIGHT;
        let mut rows = vec![];
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let mut job = LayoutJob::default();
            inline(&mut job, text, 14.0, false, Some(20.0), &p);
            let mut one = job.clone();
            one.wrap.max_width = f32::INFINITY;
            let g = ui.fonts_mut(|f| f.layout_job(one));
            let word = longest_word(g.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| (g.chr, g.pos.x, g.advance_width))));
            job.wrap.max_width = word + 1.0;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            rows = g.rows.iter().map(|r| r.row.glyphs.iter().map(|g| g.chr).collect::<String>().trim_end().to_string()).collect();
        });
        frame.textures_delta.clear();
        rows
    }

    #[test]
    fn a_cell_at_its_minimum_breaks_only_between_words() {
        // the bug: `"` alone on a row above `Indústrias`, and `/setor/fabricas` cut in letters
        let rows = cell_rows("Word \"Indústrias / Setores — Fábricas\"");
        assert!(rows.contains(&"\"Indústrias".to_string()), "{rows:?}");
        let rows = cell_rows("URL `/setor/fabricas` no padrão");
        assert!(rows.iter().any(|r| r.contains("/setor/fabricas")), "{rows:?}");
    }

    #[test]
    fn leading_width_counts_a_tab_as_four() {
        assert_eq!((leading_width("- a"), leading_width("  - a"), leading_width("\t- a")), (0, 2, 4));
    }
}

#[cfg(test)]
mod thread_chip_tests {
    use super::*;

    const ROOM: &str = "room123";
    const ID: &str = "86f0a8a7";

    /// The open room `room123` with its thread `86f0a8a7`, "Construção do Dex", owned by Ana Souza.
    fn room() {
        set_epics(ROOM, [(ID.to_string(), "Construção do Dex".to_string())].into_iter());
        applinks::set_local(
            &egui::Context::default(),
            [(ROOM.to_string(), "Deco".to_string(), None)].into_iter(),
            [(ROOM.to_string(), ID.to_string(), "Construção do Dex".to_string(), Some("Ana Souza".to_string()))].into_iter(),
        );
        LINKS.with(|l| l.borrow_mut().clear());
        MARKS.with(|m| m.borrow_mut().clear());
    }

    /// The links laid out (their text, with no-break spaces as spaces, and href) and how many were chips.
    fn drawn(job: &LayoutJob) -> (Vec<(String, String)>, usize) {
        let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        let chips = MARKS.with(|m| std::mem::take(&mut *m.borrow_mut())).len();
        (links.into_iter().map(|(r, h)| (job.text[r].replace(['\u{a0}', '\u{2007}', '\u{202f}'], " ").trim().to_string(), h)).collect(), chips)
    }

    fn chip_href() -> String {
        format!("{}{}", applinks::HREF, applinks::thread_url(ROOM, ID))
    }

    #[test]
    fn an_in_room_thread_ref_is_its_chip() {
        room();
        let p = crate::theme::LIGHT;
        let job = person_text("Está aqui: #e86f0a8a7, e #eabcdef12 não", &p);
        let (links, chips) = drawn(&job);
        assert_eq!(links, vec![("Construção do Dex · Ana".to_string(), chip_href())]);
        assert_eq!(chips, 1);
        assert!(job.sections.iter().any(|s| s.format.color == p.purple_text), "the chip's purple");
        assert!(job.text.contains("#eabcdef12"), "a thread this room doesn't have stays text");
    }

    #[test]
    fn a_labeled_thread_ref_reads_the_threads_title() {
        room();
        let p = crate::theme::LIGHT;
        let mut job = LayoutJob::default();
        inline(&mut job, "Está aqui: [Construção](#e86f0a8a7) e [velho](#eabcdef12)", 14.0, false, None, &p);
        let (links, chips) = drawn(&job);
        assert_eq!(links, vec![("Construção do Dex · Ana".to_string(), chip_href()), ("velho".to_string(), "#eabcdef12".to_string())]);
        assert_eq!(chips, 1);
    }

    #[test]
    fn a_thread_url_chips_with_or_without_a_label() {
        room();
        let p = crate::theme::LIGHT;
        let url = "https://chat.decocms.com/b/room123?t=86f0a8a7";
        for text in [url.to_string(), format!("[Dex]({url})"), format!("[{url}]({url})")] {
            let mut job = LayoutJob::default();
            inline(&mut job, &text, 14.0, false, None, &p);
            let (links, chips) = drawn(&job);
            assert_eq!(links, vec![("Construção do Dex · Ana".to_string(), format!("{}{url}", applinks::HREF))], "{text}");
            assert_eq!(chips, 1);
            // a person's message too
            let job = person_text(&text, &p);
            assert_eq!(drawn(&job).1, 1, "{text}");
        }
    }

    #[test]
    fn rooms_and_messages_chip_only_as_the_bare_link() {
        room();
        let p = crate::theme::LIGHT;
        let room_url = "https://chat.decocms.com/b/room123";
        let mut job = LayoutJob::default();
        inline(&mut job, &format!("[a sala]({room_url}) [{room_url}]({room_url}) [os botões](#m12)"), 14.0, false, None, &p);
        let (links, chips) = drawn(&job);
        assert_eq!(
            links,
            vec![
                ("a sala".to_string(), room_url.to_string()),
                ("Deco".to_string(), format!("{}{room_url}", applinks::HREF)),
                ("os botões".to_string(), "#m12".to_string()),
            ]
        );
        assert_eq!(chips, 1);
    }

    #[test]
    fn which_links_chip() {
        room();
        let thread = applinks::thread_url(ROOM, ID);
        assert_eq!(chip_url("x", "#e86f0a8a7"), Some(thread));
        assert_eq!(chip_url("x", "#eabcdef12"), None);
        assert_eq!(chip_url("x", "https://chat.decocms.com/b/other1?t=abc"), Some("https://chat.decocms.com/b/other1?t=abc".into()));
        assert_eq!(chip_url("x", "https://chat.decocms.com/b/other1#ebe7c4b3e"), Some("https://chat.decocms.com/b/other1#ebe7c4b3e".into()));
        assert_eq!(chip_url("x", "https://chat.decocms.com/b/other1?t=abc#m4"), None, "a message keeps its label");
        assert_eq!(chip_url("x", "https://chat.decocms.com/b/other1"), None);
        assert_eq!(chip_url("x", "https://example.com/b/other1?t=abc"), None);
        assert!(room_ref("#m12") && !room_ref("#m") && !room_ref("#mx"));
    }
}

#[cfg(test)]
mod github_chip_tests {
    use super::*;

    const PR: &str = "https://github.com/decocms/studio/pull/8871";

    /// The links laid out (their text, with no-break spaces as spaces, and href) and the GitHub chips among them.
    fn drawn(job: &LayoutJob) -> (Vec<(String, String)>, usize) {
        let links = LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        let chips = GITHUB.with(|g| std::mem::take(&mut *g.borrow_mut())).len();
        (links.into_iter().map(|(r, h)| (job.text[r].replace('\u{a0}', " ").trim().to_string(), h)).collect(), chips)
    }

    #[test]
    fn a_bare_github_url_is_its_chip() {
        let p = crate::theme::LIGHT;
        let text = format!("A hero ainda depende do {PR} (Studio lê o image_path), em revisão.");
        // a person's message and an agent's Markdown
        for person in [true, false] {
            let job = if person {
                person_text(&text, &p)
            } else {
                let mut job = LayoutJob::default();
                inline(&mut job, &text, 14.0, false, None, &p);
                job
            };
            let (links, chips) = drawn(&job);
            assert_eq!(links, vec![("decocms/studio #8871".to_string(), PR.to_string())]);
            assert_eq!(chips, 1);
            assert!(job.text.contains(" (Studio"), "the words after it stay");
        }
    }

    #[test]
    fn a_labeled_github_link_keeps_its_words_unless_they_are_a_url() {
        let p = crate::theme::LIGHT;
        let commit = "https://github.com/decocms/chat/commit/1a2b3c4d5e6f";
        let mut job = LayoutJob::default();
        inline(&mut job, &format!("[o PR do França]({PR}) e [{commit}]({commit}) e [x](https://github.com/settings/profile)"), 14.0, false, None, &p);
        let (links, chips) = drawn(&job);
        assert_eq!(
            links,
            vec![
                ("o PR do França".to_string(), PR.to_string()),
                ("decocms/chat@1a2b3c4".to_string(), commit.to_string()),
                ("x".to_string(), "https://github.com/settings/profile".to_string()),
            ]
        );
        assert_eq!(chips, 2, "GitHub's own pages stay links");
    }

    #[test]
    fn other_links_are_not_github_chips() {
        let p = crate::theme::LIGHT;
        let job = person_text("veja https://github.com/decocms/studio/pull/8871/files e https://example.com/a/b/pull/1", &p);
        let (links, chips) = drawn(&job);
        assert_eq!(links.len(), 2);
        assert_eq!(chips, 0);
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};

    const TEXT: &str = "Me conta se o login segura depois de uma hora.";

    /// A message as the chat draws it (its name, then its text in md::label, in a scroll area), one pass at `t`, with
    /// `clear_on_click` first as App::ui calls it. The text's rect and what a ⌘C in `events` copied.
    fn pass(ctx: &egui::Context, t: f64, events: Vec<Event>) -> (Rect, Option<String>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))), time: Some(t), events, ..Default::default() };
        let mut text = Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            clear_on_click(ui.ctx());
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.add(egui::Label::new(RichText::new("Bia Teste").size(14.0)));
                text = label(ui, person_text(TEXT, &crate::theme::LIGHT)).rect;
                ui.add_space(300.0);
            });
        });
        out.textures_delta.clear();
        let copied = out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(s) => Some(s.clone()),
            _ => None,
        });
        (text, copied)
    }

    fn button(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    /// Presses at `from`, moves to `to` (the same point: a click) and lets go; then ⌘C. What it copied.
    fn press_and_copy(ctx: &egui::Context, t: &mut f64, from: Pos2, to: Pos2) -> Option<String> {
        let mut step = |events| {
            *t += 0.05;
            pass(ctx, *t, events).1
        };
        step(vec![Event::PointerMoved(from)]);
        step(vec![button(from, true)]);
        step(vec![Event::PointerMoved(to)]);
        step(vec![button(to, false)]);
        step(vec![]);
        step(vec![Event::Copy])
    }

    #[test]
    fn a_click_on_a_message_leaves_nothing_selected() {
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let (text, _) = pass(&ctx, t, vec![]);
        let row = text.top() + text.height() / 2.0;
        // a drag selects (and ⌘C copies) what it went over
        let dragged = press_and_copy(&ctx, &mut t, pos2(text.left() + 1.0, row), pos2(text.left() + 60.0, row));
        assert!(dragged.as_deref().is_some_and(|s| !s.is_empty() && TEXT.starts_with(s) && s.len() < TEXT.len()), "{dragged:?}");
        // a click on the message clears it: nothing left to copy (egui alone kept a caret there, and ⌘C copied the
        // whole message, as if the click had selected it)
        t += 1.0;
        let at = pos2(text.left() + 120.0, row);
        assert_eq!(press_and_copy(&ctx, &mut t, at, at), None);
        // a click just over its first line (the gap under the name) selects nothing either
        t += 1.0;
        let at = pos2(text.left() + 120.0, text.top() - 2.0);
        assert_eq!(press_and_copy(&ctx, &mut t, at, at), None);
        // a click in the empty area clears a selection too
        t += 1.0;
        press_and_copy(&ctx, &mut t, pos2(text.left() + 1.0, row), pos2(text.left() + 60.0, row));
        t += 1.0;
        let empty = pos2(text.left() + 120.0, text.bottom() + 80.0);
        assert_eq!(press_and_copy(&ctx, &mut t, empty, empty), None);
    }

    #[test]
    fn a_double_click_still_selects_a_word() {
        let ctx = egui::Context::default();
        let (text, _) = pass(&ctx, 0.0, vec![]);
        let at = pos2(text.left() + 4.0, text.top() + text.height() / 2.0);
        let mut t = 1.0;
        let mut step = |events| {
            t += 0.05;
            pass(&ctx, t, events).1
        };
        step(vec![Event::PointerMoved(at)]);
        for _ in 0..2 {
            step(vec![button(at, true)]);
            step(vec![button(at, false)]);
        }
        step(vec![]);
        assert_eq!(step(vec![Event::Copy]).as_deref(), Some("Me"));
    }
}
