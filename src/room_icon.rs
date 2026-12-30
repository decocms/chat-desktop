//! "Ícone da sala", as the web's (decocms/chat #1759: web/features/rooms/RoomIconDialog.svelte, RoomIconHint.svelte,
//! IconIdeaTile.svelte, iconIdeas.ts, images.ts; chat-ux navigation.room-icon-picker, room-shell.icon-hint,
//! home.new-room-icon). Pamela's mock 4 (deco.chat room b1e9be13fb69, thread 13af137f).
//!
//! - The dialog, from top to bottom: the icon now (or the one picked) with the room's name; "Criar com o seu agent"
//!   (the room only: a message of yours in its main thread that @mentions your own agent and asks for 3 options; with
//!   your agent off, "Ligar agent"); three ideas the app draws itself (an emoji or the initials on a room colour) and
//!   "Gerar outras"; "Enviar imagem" and "Tirar ícone". A pick is a preview until "Salvar". "Editar sala…" opens it from
//!   its icon row, the banner from "Ver opções", "Nova sala" from "Escolher ícone · opcional" (no room yet: no agent
//!   row, and "Usar este ícone" only keeps the picked image; it uploads once the room is made).
//! - The banner "Dê uma cara pra esta sala": over the main conversation of a room you made less than 7 days ago with no
//!   icon (not a DM or a group); its ✕ hides it for you in that room on this computer (eframe storage, the web's
//!   localStorage `vb.roomIconHint`, the newest 200).
//!
//! The ideas are the web's, word for word (`icon_ideas`: the same emoji, initials and colours for the same name), so a
//! room shows the same three on every surface. A picked idea is a 256 px PNG of its tile (`idea_png`, the web's
//! `ideaPng`), sent as any picked image: `POST /api/books/<id>/icon`. Text on a tile is dark on every room colour but
//! purple (`tint_ink`, the web's `tintInk`, decocms/chat #1769: white is under AA on the light ones).

use crate::App;
use crate::api::RoomRef;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::tooltip::DsTooltip;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Color32, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Vec2, pos2, vec2};
use serde_json::{Value, json};

/// The room colours, in the web's order (shared/schemas.ts TINTS).
const TINTS: [&str; 6] = crate::rail::TINTS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Emoji,
    Initials,
}

/// One idea: an emoji or the room's initials on one of the room colours (iconIdeas.ts IconIdea).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idea {
    pub kind: Kind,
    pub text: String,
    pub tint: &'static str,
}

/// Words of a room's name (folded: no accents, lower case) and the emoji each one suggests (iconIdeas.ts WORDS).
const WORDS: &[(&[&str], &str)] = &[
    (&["lancamento", "launch", "release", "estreia"], "🚀"),
    (&["design", "ui", "ux", "marca", "brand", "identidade"], "🎨"),
    (&["financeiro", "financas", "finance", "pagamento", "billing", "orcamento"], "💰"),
    (&["suporte", "support", "atendimento", "help", "ajuda", "sac"], "🛟"),
    (&["marketing", "campanha", "campaign", "growth", "midia"], "📣"),
    (&["produto", "produtos", "product", "roadmap"], "📦"),
    (&["vendas", "sales", "comercial", "deals", "crm"], "📈"),
    (&["loja", "store", "shop", "ecommerce", "site"], "🛍️"),
    (&["dev", "engenharia", "engineering", "codigo", "code", "api", "app"], "💻"),
    (&["dados", "data", "analytics", "metricas", "relatorio", "report"], "📊"),
    (&["casa", "home", "familia", "family"], "🏠"),
    (&["viagem", "trip", "travel", "ferias"], "✈️"),
    (&["musica", "music", "podcast"], "🎵"),
    (&["comida", "food", "receita", "recipe", "jantar"], "🍳"),
    (&["pessoas", "rh", "hr", "time", "team", "people", "contratacao"], "🤝"),
    (&["juridico", "legal", "contrato", "contratos"], "⚖️"),
    (&["evento", "eventos", "event", "festa", "party"], "🎉"),
    (&["escola", "estudo", "aula", "curso", "study", "school"], "📚"),
    (&["saude", "health", "treino"], "🩺"),
    (&["bug", "bugs", "incidente", "incident", "qa"], "🐞"),
    (&["ideias", "ideas", "brainstorm", "pesquisa", "research"], "💡"),
    (&["mobile", "ios", "android", "celular"], "📱"),
    (&["video", "videos", "filme", "youtube"], "🎬"),
    (&["foto", "fotos", "photo", "photos"], "📷"),
];

/// Emoji for any room, after the ones its name suggests (iconIdeas.ts ANY).
const ANY: [&str; 12] = ["✨", "🌱", "🧭", "🎯", "🪐", "🌊", "🔥", "⭐", "🍀", "🧩", "🌈", "🦊"];

/// Small words that are not the room's subject: no initial and no emoji from them (iconIdeas.ts SMALL).
const SMALL: [&str; 22] = ["a", "o", "as", "os", "e", "de", "da", "do", "das", "dos", "em", "na", "no", "pra", "para", "com", "the", "of", "and", "for", "to", "in"];

/// The web's `fold`: NFD, the combining marks U+0300–U+036F out, lower case.
fn fold(text: &str) -> String {
    let bare: String = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(text).chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect();
    bare.to_lowercase()
}

/// The words of a name as written (runs of letters and digits, `/[\p{L}\p{N}]+/gu`), without the small ones.
fn words(title: &str) -> Vec<&str> {
    title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !SMALL.contains(&fold(w).as_str())).collect()
}

/// A number from the name, the same each time (the web's FNV-1a over code points): the order of the colours and of the
/// other emoji.
fn hash(text: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for c in text.chars() {
        h ^= c as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

/// The room's initials: the first letters of its first two words ("Aurora Casa · lançamento" → "AC"), or the first two
/// letters of a name with one word ("Financeiro" → "Fi"); "#" with no word at all.
pub fn room_initials(title: &str) -> String {
    let list = words(title);
    let Some(first) = list.first() else { return "#".into() };
    let initial = |w: &str| w.chars().next().map(String::from).unwrap_or_default();
    if let Some(second) = list.get(1) {
        return (initial(first) + &initial(second)).to_uppercase();
    }
    let mut letters = first.chars();
    let a = letters.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    let b = letters.next().map(|c| c.to_lowercase().collect::<String>()).unwrap_or_default();
    a + &b
}

/// The emoji for a room: the ones its name suggests first, then the others in an order its name decides, no repeats.
pub fn room_emojis(title: &str) -> Vec<&'static str> {
    let folded: Vec<String> = words(title).into_iter().map(fold).collect();
    let named = WORDS.iter().filter(|(keys, _)| keys.iter().any(|k| folded.iter().any(|w| w == k))).map(|(_, e)| *e);
    let start = hash(&fold(title)) as usize % ANY.len();
    let rest = ANY[start..].iter().chain(ANY[..start].iter()).copied();
    let mut out: Vec<&'static str> = vec![];
    for e in named.chain(rest) {
        if !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

/// The three ideas of round `round` ("Gerar outras" adds one): an emoji, the initials, another emoji, each on another
/// colour; the initials of round 0 on the room's own colour when it has one.
pub fn icon_ideas(title: &str, tint: Option<&str>, round: usize) -> [Idea; 3] {
    let emojis = room_emojis(title);
    let base = tint.and_then(|t| TINTS.iter().position(|x| *x == t)).unwrap_or(hash(&fold(title)) as usize % TINTS.len());
    let color = |step: usize| TINTS[(base + round * 3 + step) % TINTS.len()];
    let emoji = |at: usize| emojis[at % emojis.len()].to_string();
    [
        Idea { kind: Kind::Emoji, text: emoji(round * 2), tint: color(1) },
        Idea { kind: Kind::Initials, text: room_initials(title), tint: color(0) },
        Idea { kind: Kind::Emoji, text: emoji(round * 2 + 1), tint: color(2) },
    ]
}

/// A room colour as drawn (the tokens are the same in both themes).
pub fn tint_fill(tint: &str) -> Color32 {
    crate::rail::tint_color(Some(tint)).unwrap_or(crate::ds::tokens::LIGHT.room_tint_blue)
}

/// The web's `--vb-room-tint-foreground` (oklch(0.99 0 0)) and `--vb-room-tint-ink` (oklch(0.16 0 0), decocms/chat
/// #1769). Not in src/ds/tokens.rs yet: the vendored tailwind.css predates them (`bun scripts/web-tokens.ts pull`
/// brings them once #1769 is on decocms/chat's main).
const TINT_FOREGROUND: Color32 = Color32::from_rgb(0xfc, 0xfc, 0xfc);
const TINT_INK: Color32 = Color32::from_rgb(0x0d, 0x0d, 0x0d);

/// The text on a room colour (web tints.ts `tintInk`, for AA contrast): white only on purple, dark on the others.
pub fn tint_ink(tint: &str) -> Color32 {
    if tint == "purple" { TINT_FOREGROUND } else { TINT_INK }
}

/// The banner shows for this long after the room was made (iconIdeas.ts ICON_HINT_MS).
pub const HINT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// eframe storage: the banners closed on this computer ("<email> <room>", the newest `HINT_KEEP`).
pub const HINT_KEY: &str = "room_icon_hint";
const HINT_KEEP: usize = 200;

/// The banner over a room's conversation (iconIdeas.ts showsIconHint): only for who made the room, a room (the rail's
/// rooms: never a DM or a group) with no icon, in its first 7 days, until its ✕ (`hidden`).
pub fn shows_hint(room: &RoomRef, me: &str, now: i64, hidden: bool) -> bool {
    let age = room.created_at.map(|t| now - t);
    !me.is_empty() && !hidden && room.owner == me && !room.group && room.icon.is_none() && age.is_some_and(|a| (0..HINT_MS).contains(&a))
}

fn hint_id(email: &str, room: &str) -> String {
    format!("{email} {room}")
}

/// The ✕ hid the banner for this person in this room, on this computer.
pub fn hint_hidden(list: &[String], email: &str, room: &str) -> bool {
    list.contains(&hint_id(email, room))
}

/// Hides the banner for good for this person in this room, on this computer (the newest 200 kept).
pub fn hide_hint(list: &mut Vec<String>, email: &str, room: &str) {
    let id = hint_id(email, room);
    list.retain(|x| *x != id);
    list.push(id);
    let extra = list.len().saturating_sub(HINT_KEEP);
    list.drain(..extra);
}

/// The tag (`ana-claude`, no `@`) of your agent that gets the request (iconIdeas.ts requestAgentTag), from `GET
/// /api/books/<id>/agents`: one of yours switched on here, a listening one first; the roster's `handle`, else its full
/// form from your email. None when no agent of yours is on in the room.
pub fn request_agent_tag(data: &Value, me: &str) -> Option<String> {
    let mut mine: Vec<&Value> = data["callable"].as_array()?.iter().filter(|r| r["email"] == me && r["on"] == true).collect();
    mine.sort_by_key(|r| r["listening"] != true);
    let row = mine.first()?;
    let id = row["id"].as_str().unwrap_or("");
    let listed = data["roster"].as_array().into_iter().flatten().find(|a| a["agent_id"] == id && a["removed"] != true);
    let handle = listed.and_then(|a| a["handle"].as_str()).filter(|h| !h.is_empty());
    Some(handle.map(String::from).unwrap_or_else(|| crate::composer::agent_tag(row["name"].as_str().unwrap_or(""), row["email"].as_str().unwrap_or(""), &Default::default())))
}

/// The message you send your own agent (iconIdeas.ts iconRequestText): three square options drawn on your machine,
/// posted as a choice, then `set_room_icon` with the one picked.
pub fn request_text(en: bool, tag: &str, title: &str) -> String {
    let name = match title.trim() {
        "" if en => "this room",
        "" => "esta sala",
        t => t,
    };
    if en {
        format!("@{tag} make 3 icon options for this room (\"{name}\"): square, 256 px PNG, at most 256 KB each, drawn on my machine. Upload the 3 here and ask me to pick one; when I pick, set it with set_room_icon (file_id).")
    } else {
        format!("@{tag} cria 3 opções de ícone pra esta sala (\"{name}\"): quadradas, PNG de 256 px, até 256 KB cada, desenhadas aí na minha máquina. Envia as 3 aqui e me pede pra escolher; quando eu escolher, aplica com set_room_icon (file_id).")
    }
}

/// What "Criar com o seu agent" did (the worker's answer, `{"id", "sent"}`).
pub fn asked(v: &Value) -> bool {
    v["sent"] == true
}

/// "Criar com o seu agent" as the person: the room's agents read, then the message in its main thread. `sent: false`
/// when no agent of yours is on there.
pub fn ask_agent(pe: &mut crate::person::Person, room: &str, me: &str, title: &str, en: bool) -> anyhow::Result<Value> {
    let data = pe.get(&format!("/api/books/{room}/agents"))?;
    let Some(tag) = request_agent_tag(&data, me) else { return Ok(json!({ "id": room, "sent": false })) };
    pe.post(room, "main", &request_text(en, &tag, title), &[])?;
    Ok(json!({ "id": room, "sent": true }))
}

/// An emoji as a picture `px` wide: Apple's on macOS, else Twemoji's.
fn emoji_image(text: &str, px: usize) -> Option<egui::ColorImage> {
    #[cfg(target_os = "macos")]
    if let Some(img) = crate::emoji_apple::raster(text, px) {
        return Some(img);
    }
    let _ = px;
    crate::emoji::png(text).and_then(crate::emoji::decode)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// An idea as a 256 px PNG (images.ts ideaPng): its emoji or initials on its room colour, as its tile draws it.
pub fn idea_png(idea: &Idea) -> anyhow::Result<Vec<u8>> {
    const SIZE: f32 = 256.0;
    let fill = tint_fill(idea.tint);
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    // the initials: Inter at 600, 42 % of the side for two letters (52 % for one), centred on 54 % of its height
    let text = if idea.kind == Kind::Initials {
        let fs = SIZE * if idea.text.chars().count() > 1 { 0.42 } else { 0.52 };
        // the baseline that puts Inter's capitals' middle (0.364 em above it) on the centre line
        let y = SIZE * 0.54 + fs * 0.364;
        format!(r#"<text x="128" y="{y:.1}" text-anchor="middle" font-family="Inter" font-weight="600" font-size="{fs:.1}" fill="{}">{}</text>"#, hex(tint_ink(idea.tint)), escape(&idea.text))
    } else {
        String::new()
    };
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256"><rect width="256" height="256" fill="{}"/>{text}</svg>"#, hex(fill));
    let opts = resvg::usvg::Options { font_family: "Inter".into(), ..Default::default() };
    let resolvers = resvg::usvg::Resolvers { font: crate::mermaid::fonts(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(&svg, &opts, &resolvers)?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(256, 256).ok_or_else(|| anyhow::anyhow!("image unavailable"))?;
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    if idea.kind == Kind::Emoji {
        // the emoji at 56 % of the side (its glyph's box), centred on 54 % of the height
        let side = (SIZE * 0.5) as usize;
        let img = emoji_image(&idea.text, side).ok_or_else(|| anyhow::anyhow!("no emoji image for {}", idea.text))?;
        let [w, h] = img.size;
        let data: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
        let size = resvg::tiny_skia::IntSize::from_wh(w as u32, h as u32).ok_or_else(|| anyhow::anyhow!("image unavailable"))?;
        let glyph = resvg::tiny_skia::Pixmap::from_vec(data, size).ok_or_else(|| anyhow::anyhow!("image unavailable"))?;
        let s = side as f32 / w.max(h) as f32;
        let (x, y) = (SIZE / 2.0 - w as f32 * s / 2.0, SIZE * 0.54 - h as f32 * s / 2.0);
        let paint = resvg::tiny_skia::PixmapPaint { quality: resvg::tiny_skia::FilterQuality::Bicubic, ..Default::default() };
        pixmap.draw_pixmap(0, 0, glyph.as_ref(), &paint, resvg::tiny_skia::Transform::from_row(s, 0.0, 0.0, s, x, y), None);
    }
    pixmap.encode_png().map_err(|e| anyhow::anyhow!("{e}"))
}

/// An idea's tile (IconIdeaTile.svelte): the room avatar's square of that side, its colour, its emoji or initials.
/// `emoji` and `initials` are the text sizes (`text-2xl` and the avatar's for a 48 tile).
pub fn paint_idea(ui: &egui::Ui, rect: Rect, idea: &Idea, radius: f32, emoji: f32, initials: f32) {
    ui.painter().rect_filled(rect, radius, tint_fill(idea.tint));
    match idea.kind {
        Kind::Emoji => crate::emoji::paint(ui, Rect::from_center_size(rect.center(), Vec2::splat(emoji)), &idea.text),
        Kind::Initials => {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, &idea.text, crate::ds::font(initials, crate::ds::weight::SEMIBOLD), tint_ink(idea.tint));
        }
    }
}

/// A picked image (an idea's PNG or a file fitted by room_menu.rs `icon_png`), with its texture for the preview.
#[derive(Clone)]
pub struct Pick {
    /// Which tile it came from (`round:at`), or "file".
    pub key: String,
    pub png: Vec<u8>,
    pub tex: TextureHandle,
}

impl PartialEq for Pick {
    fn eq(&self, o: &Pick) -> bool {
        self.key == o.key && self.png == o.png
    }
}

impl std::fmt::Debug for Pick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pick({}, {} bytes)", self.key, self.png.len())
    }
}

impl Pick {
    pub fn new(ctx: &egui::Context, key: String, png: Vec<u8>) -> Option<Pick> {
        let img = crate::emoji::decode(&png)?;
        let tex = ctx.load_texture(format!("room-icon-pick-{key}"), img, egui::TextureOptions::LINEAR);
        Some(Pick { key, png, tex })
    }

    /// The picture in `rect`, cover-fitted and rounded, with the avatar's hairline.
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, radius: f32) {
        painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(self.tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        crate::ds::avatar::hairline(painter, rect, radius);
    }
}

/// "Ícone da sala" open: for a room, or for "Nova sala" (`room` None: no room yet).
pub struct IconDialog {
    pub room: Option<String>,
    /// "Nova sala": what the person wrote (its first line is the room's name).
    pub draft_title: String,
    pub round: usize,
    pub picked: Option<Pick>,
    /// A failure under the buttons, in the person's language.
    pub issue: Option<String>,
    pub saving: bool,
    pub removing: bool,
    /// "Pedir opções" or "Ligar agent" on its way.
    pub agent_busy: bool,
    /// "Ligar agent" found no agent of yours to turn on.
    pub agent_missing: bool,
}

impl IconDialog {
    pub fn room(id: &str) -> IconDialog {
        IconDialog { room: Some(id.into()), draft_title: String::new(), round: 0, picked: None, issue: None, saving: false, removing: false, agent_busy: false, agent_missing: false }
    }

    pub fn draft(title: &str) -> IconDialog {
        IconDialog { room: None, draft_title: title.into(), ..IconDialog::room("") }
    }

    fn busy(&self) -> bool {
        self.saving || self.removing
    }
}

/// "Nova sala"'s name, from what was written (the web's `create.trim().split("\n")[0].slice(0, 120)`).
pub fn draft_name(text: &str) -> String {
    text.trim().split('\n').next().unwrap_or("").chars().take(120).collect()
}

/// A file picked from "Enviar imagem" (or a click on the icon): fitted as the web's roomIconPng.
fn pick_file(ctx: &egui::Context) -> Option<Result<Pick, String>> {
    let path = crate::pick::files().into_iter().next()?;
    Some(std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| crate::room_menu::icon_png(&b)).and_then(|png| Pick::new(ctx, "file".into(), png).ok_or_else(|| "image unavailable".into())))
}

impl App {
    /// "Ícone da sala" for a room (from "Editar sala…", the banner, DECO_NAV `icon:<room>`).
    pub(crate) fn open_room_icon(&mut self, id: &str) {
        self.room_menu.icon = Some(IconDialog::room(id));
    }

    /// The room the dialog is about, as the rail lists it.
    fn icon_room(&self, id: &str) -> Option<RoomRef> {
        self.rooms.iter().chain(self.groups.iter().map(|g| &g.room)).find(|r| r.room_id == id).cloned()
    }

    /// A room-menu write of this dialog answered (room_menu.rs `room_wrote`): true when it was one of its own.
    pub(crate) fn room_icon_wrote(&mut self, kind: &str, r: &Result<Value, String>) -> bool {
        let written = crate::room_menu::written_room(r);
        let Some(d) = self.room_menu.icon.as_mut().filter(|d| d.room.is_some() && (written.is_none() || d.room == written)) else {
            return false;
        };
        let err = r.as_ref().err();
        match kind {
            "room_icon" => {
                d.saving = false;
                match err {
                    None => self.room_menu.icon = None,
                    Some(e) => d.issue = Some(crate::room_menu::issue(e, "Não deu para trocar o ícone.")),
                }
            }
            "room_icon_off" => {
                d.removing = false;
                d.issue = err.map(|e| crate::room_menu::issue(e, "Não deu para trocar o ícone."));
            }
            "room_icon_ask" => {
                d.agent_busy = false;
                match r {
                    Ok(v) if asked(v) => {
                        self.room_menu.icon = None;
                        self.say(tr("Pedido enviado ao seu agent"));
                    }
                    Ok(_) => d.issue = Some(tr("Seu agent não está ligado nesta sala. Ligue e tente de novo.").into()),
                    Err(_) => d.issue = Some(tr("Não deu para mandar o pedido ao seu agent.").into()),
                }
            }
            "room_agent_on" => {
                d.agent_busy = false;
                d.agent_missing = err.is_some();
            }
            _ => return false,
        }
        true
    }

    /// Once a frame, over everything (room_menu.rs `room_overlays`).
    pub(crate) fn room_icon_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut d) = self.room_menu.icon.take() else { return };
        let room = match d.room.as_deref() {
            Some(id) => match self.icon_room(id) {
                Some(r) => Some(r),
                // not listed (yet): kept for the next frame
                None => {
                    self.room_menu.icon = Some(d);
                    return;
                }
            },
            None => None,
        };
        let draft = room.is_none();
        let title = room.as_ref().map(|r| r.title.clone()).unwrap_or_else(|| draft_name(&d.draft_title));
        let tint = room.as_ref().and_then(|r| r.tint.clone());
        let icon = room.as_ref().and_then(|r| r.icon.map(|v| (r.room_id.clone(), v)));
        // Nova sala's image picked already: shown as the icon now
        let draft_icon = if draft { self.new_room_icon_tex() } else { None };
        let ideas = icon_ideas(&title, tint.as_deref(), d.round);
        let mut close = false;
        let mut save = false;
        let mut file = false;
        let mut idea_at: Option<usize> = None;
        let busy = d.busy();
        let shown = Dialog::new("room_icon").title(tr("Ícone da sala")).width(448.0).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // the icon (or the one picked) with the room's name; a click picks an image, as the web's ImagePicker
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (cell, resp) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::click());
                let resp = resp.ds_tooltip(tr("Enviar imagem")).on_hover_cursor(egui::CursorIcon::PointingHand);
                let r = crate::ds::avatar::radius(crate::ds::avatar::Shape::Square, crate::ds::avatar::Size::Xl);
                match (&d.picked, &draft_icon) {
                    (Some(pick), _) => pick.paint(ui.painter(), cell, r),
                    (None, Some(tex)) => {
                        ui.painter().add(egui::epaint::RectShape::filled(cell, r, Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                    }
                    _ => {
                        crate::avatar::paint_room(ui.ctx(), ui.painter(), cell, &title, r, icon.as_ref().map(|(id, v)| (id.as_str(), *v)));
                    }
                }
                // the camera badge (ImagePicker): size-5 off the corner, background, border
                let badge = Rect::from_center_size(cell.right_bottom() - vec2(6.0, 6.0), Vec2::splat(if resp.hovered() { 22.0 } else { 20.0 }));
                ui.painter().circle_filled(badge.center(), badge.width() / 2.0, p.background);
                ui.painter().circle_stroke(badge.center(), badge.width() / 2.0 - 0.5, Stroke::new(1.0, p.border));
                icons::paint(ui.painter(), badge, Icon::Camera, 11.0, p.foreground);
                self.hits.insert("room_icon_preview".into(), cell);
                file |= resp.clicked() && !busy;
                ui.vertical(|ui| {
                    ui.add_space(14.0);
                    let name = if title.trim().is_empty() { tr("Nova sala").to_string() } else { title.clone() };
                    ui.add(egui::Label::new(RichText::new(name).font(crate::ds::font(crate::ds::text::BASE.size, crate::ds::weight::SEMIBOLD)).color(p.foreground)).truncate());
                    let sub = if d.picked.is_some() {
                        "Prévia · salve para usar"
                    } else if icon.is_some() || draft_icon.is_some() {
                        "Todos da sala veem este ícone"
                    } else {
                        "Sem ícone por enquanto"
                    };
                    ui.label(RichText::new(tr(sub)).size(crate::ds::text::XS.size).color(p.muted_fg));
                });
            });
            // "Criar com o seu agent": a row like the other offers (AppOffer), first, so it stays the main way
            if let Some(r) = room.as_ref() {
                ui.add_space(16.0);
                let on = r.agent_on;
                let row = Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(crate::ds::radius::LG).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (g, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                        ui.painter().rect_filled(g, crate::ds::radius::LG, p.muted);
                        icons::paint(ui.painter(), Rect::from_center_size(g.center(), Vec2::splat(16.0)), Icon::Stars, 16.0, p.foreground);
                        let button = if on { Button::new(tr("Pedir opções")) } else { Button::new(tr("Ligar agent")).variant(Variant::Outline) };
                        let button = button.size(Size::Sm).enabled(!d.agent_busy && !busy);
                        let bw = button.measure(ui).x;
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - bw - 12.0).max(80.0));
                            ui.label(RichText::new(tr("Criar com o seu agent")).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
                            let line = if on {
                                "Ele desenha 3 opções na sua máquina e posta aqui."
                            } else if d.agent_missing {
                                "Nenhum agent seu está conectado. Conecte em Seus agents."
                            } else {
                                "Seu agent está desligado nesta sala."
                            };
                            ui.add(egui::Label::new(RichText::new(tr(line)).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let b = ui.add(button);
                            self.hits.insert(if on { "room_icon_agent_ask" } else { "room_icon_agent_on" }.into(), b.rect);
                            if b.clicked() {
                                d.agent_busy = true;
                                d.issue = None;
                                let id = r.room_id.clone();
                                if on {
                                    let (title, en, me) = (r.title.clone(), crate::i18n::english(), self.me_email());
                                    self.person_write("room_icon_ask", id.clone(), move |pe| ask_agent(pe, &id, &me, &title, en));
                                } else {
                                    d.agent_missing = false;
                                    self.agent_on(&id);
                                }
                            }
                        });
                    });
                });
                self.hits.insert("room_icon_agent".into(), row.response.rect);
            }
            // the ideas and "Gerar outras"
            ui.add_space(16.0);
            ui.label(RichText::new(tr("Ideias pra esta sala")).font(crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM)).color(p.muted_fg));
            ui.add_space(8.0);
            let gap = 8.0;
            let cell_w = (ui.available_width() - 3.0 * gap) / 4.0;
            let (grid, _) = ui.allocate_exact_size(vec2(ui.available_width(), 86.0), Sense::hover());
            let tile_r = crate::ds::avatar::radius(crate::ds::avatar::Shape::Square, crate::ds::avatar::Size::Lg);
            for at in 0..4 {
                let cell = Rect::from_min_size(pos2(grid.left() + at as f32 * (cell_w + gap), grid.top()), vec2(cell_w, grid.height()));
                let resp = ui.interact(cell, egui::Id::new(("room_icon_idea", at)), Sense::click());
                let resp = if busy { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
                let key = format!("{}:{at}", d.round);
                let on = at < 3 && d.picked.as_ref().is_some_and(|x| x.key == key);
                let fill = if on || (resp.hovered() && !busy) { p.accent } else if at == 3 { p.card } else { p.muted };
                ui.painter().rect_filled(cell, crate::ds::radius::LG, fill);
                if on {
                    ui.painter().rect_stroke(cell, crate::ds::radius::LG, Stroke::new(1.0, p.foreground), StrokeKind::Inside);
                } else if at == 3 {
                    ui.painter().rect_stroke(cell, crate::ds::radius::LG, Stroke::new(1.0, p.border), StrokeKind::Inside);
                }
                let tile = Rect::from_center_size(pos2(cell.center().x, cell.top() + 8.0 + 24.0), Vec2::splat(48.0));
                let label = if at == 3 {
                    icons::paint(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(20.0)), Icon::Refresh, 20.0, p.muted_fg);
                    tr("Gerar outras")
                } else {
                    paint_idea(ui, tile, &ideas[at], tile_r, 24.0, crate::ds::avatar::Size::Lg.metrics().2);
                    tr(if ideas[at].kind == Kind::Emoji { "Emoji" } else { "Iniciais" })
                };
                ui.painter().text(pos2(cell.center().x, tile.bottom() + 6.0 + 8.0), egui::Align2::CENTER_CENTER, label, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                self.hits.insert(if at == 3 { "room_icon_more".into() } else { format!("room_icon_idea_{at}") }, cell);
                if resp.clicked() && !busy {
                    if at == 3 {
                        d.round += 1;
                        if d.picked.as_ref().is_some_and(|x| x.key != "file") {
                            d.picked = None;
                        }
                    } else {
                        idea_at = Some(at);
                    }
                }
            }
            // "Enviar imagem" and "Tirar ícone"
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let up = ui.add(Button::new(tr("Enviar imagem")).leading(Icon::Image).variant(Variant::Outline).size(Size::Sm).enabled(!busy));
                self.hits.insert("room_icon_upload".into(), up.rect);
                file |= up.clicked();
                if let (Some(r), Some(_)) = (room.as_ref(), icon.as_ref()) {
                    let off = ui.add(Button::new(tr("Tirar ícone")).leading(Icon::Trash).variant(Variant::GhostDestructive).size(Size::Sm).enabled(!busy));
                    self.hits.insert("room_icon_remove".into(), off.rect);
                    if off.clicked() {
                        (d.removing, d.issue) = (true, None);
                        let id = r.room_id.clone();
                        self.person_write("room_icon_off", id.clone(), move |pe| pe.api_post(&format!("/api/books/{id}/icon"), json!({})).map(|v| json!({ "id": id, "icon": v["icon"] })));
                    }
                }
            });
            if let Some(e) = &d.issue {
                ui.add_space(12.0);
                ui.add(egui::Label::new(RichText::new(e.as_str()).size(crate::ds::text::SM.size).color(p.destructive_text)).wrap());
            }
            dialog::footer(ui, |ui| {
                let label = if draft { tr("Usar este ícone") } else { tr("Salvar") };
                let b = ui.add(Button::new(label).enabled(d.picked.is_some() && !busy));
                self.hits.insert("room_icon_save".into(), b.rect);
                save = b.clicked();
                if ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline)).clicked() {
                    close = true;
                }
            });
        });
        close |= shown.close;
        self.hits.insert("room_icon_dialog".into(), shown.rect);
        if let Some(at) = idea_at {
            match idea_png(&ideas[at]).ok().and_then(|png| Pick::new(ctx, format!("{}:{at}", d.round), png)) {
                Some(pick) => (d.picked, d.issue) = (Some(pick), None),
                None => d.issue = Some(tr("Não deu para usar essa imagem.").into()),
            }
        }
        if file {
            match pick_file(ctx) {
                Some(Ok(pick)) => (d.picked, d.issue) = (Some(pick), None),
                Some(Err(e)) => {
                    eprintln!("room icon: {e}");
                    d.issue = Some(tr("Não deu para usar essa imagem.").into());
                }
                None => {}
            }
        }
        if save && let Some(pick) = d.picked.as_ref() {
            match room.as_ref() {
                // the room: the same upload as a picked image; the dialog closes once it is saved
                Some(r) => {
                    (d.saving, d.issue) = (true, None);
                    let (id, png) = (r.room_id.clone(), pick.png.clone());
                    self.person_write("room_icon", id.clone(), move |pe| pe.api_post_bytes(&format!("/api/books/{id}/icon"), "image/png", png).map(|v| json!({ "id": id, "icon": v["icon"] })));
                }
                // Nova sala: kept until the room is made
                None => {
                    self.set_new_room_icon(d.picked.take());
                    close = true;
                }
            }
        }
        if !close && self.room_menu.icon.is_none() {
            self.room_menu.icon = Some(d);
        }
    }

    /// "Dê uma cara pra esta sala" over the main conversation (RoomIconHint.svelte): three of the room's ideas, "Ver
    /// opções" and ✕.
    pub(crate) fn room_icon_hint(&mut self, ui: &mut egui::Ui, room_id: &str, main: bool, p: &Palette) {
        let me = self.me_email();
        let beside = self.smart.beside.as_deref() == Some(room_id);
        let Some(r) = self.rooms.iter().find(|r| r.room_id == room_id) else { return };
        if !main || beside || self.room_archived().is_some() || crate::smart_inbox::is_id(room_id) {
            return;
        }
        if !shows_hint(r, &me, crate::live_ui::now_ms(), hint_hidden(&self.icon_hints, &me, room_id)) {
            return;
        }
        let ideas = icon_ideas(&r.title, r.tint.as_deref(), 0);
        let (mut open, mut close) = (false, false);
        let outer = Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 8 });
        egui::Panel::top("room_icon_hint").frame(outer).show_separator_line(false).resizable(false).show(ui, |ui| {
            let card = Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(crate::ds::radius::LG).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    // three tiles, each 8 over the one before, ringed in the card's colour
                    let (strip, _) = ui.allocate_exact_size(vec2(32.0 * 3.0 - 16.0, 32.0), Sense::hover());
                    let r = crate::ds::avatar::radius(crate::ds::avatar::Shape::Square, crate::ds::avatar::Size::Sm);
                    for (i, idea) in ideas.iter().enumerate() {
                        let tile = Rect::from_min_size(pos2(strip.left() + i as f32 * 24.0, strip.top()), Vec2::splat(32.0));
                        ui.painter().rect_filled(tile.expand(2.0), r + 2.0, p.card);
                        paint_idea(ui, tile, idea, r, 16.0, crate::ds::avatar::Size::Sm.metrics().2);
                    }
                    let open_b = Button::new(tr("Ver opções")).size(Size::Sm);
                    let right = open_b.measure(ui).x + 4.0 + 28.0;
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - right - 12.0).max(80.0));
                        ui.label(RichText::new(tr("Dê uma cara pra esta sala")).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
                        ui.add(egui::Label::new(RichText::new(tr("Escolha um ícone. Todos da sala veem.")).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let x = ui.add(Button::icon(Icon::X, tr("Fechar")).variant(Variant::Ghost).size(Size::IconSm).color(p.muted_fg));
                        self.hits.insert("room_icon_hint_close".into(), x.rect);
                        close = x.clicked();
                        let b = ui.add(open_b);
                        self.hits.insert("room_icon_hint_open".into(), b.rect);
                        open = b.clicked();
                    });
                });
            });
            self.hits.insert("room_icon_hint".into(), card.response.rect);
        });
        if close {
            hide_hint(&mut self.icon_hints, &me, room_id);
        }
        if open {
            self.open_room_icon(room_id);
        }
    }

    /// "Nova sala"'s picked image, as its row and the dialog show it.
    fn new_room_icon_tex(&self) -> Option<TextureHandle> {
        match &self.nav.dialog {
            Some(crate::panels::Dialog::NewRoom { icon: Some(pick), .. }) => Some(pick.tex.clone()),
            _ => None,
        }
    }

    fn set_new_room_icon(&mut self, pick: Option<Pick>) {
        if let Some(crate::panels::Dialog::NewRoom { icon, .. }) = self.nav.dialog.as_mut() {
            *icon = pick;
        }
    }

    /// "Escolher ícone · opcional" in "Nova sala" (one low row; no agent there: the room doesn't exist yet). True when
    /// clicked.
    pub(crate) fn new_room_icon_row(&mut self, ui: &mut egui::Ui, pick: Option<&Pick>, p: &Palette) -> bool {
        let disabled = self.nav.busy;
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
        let resp = if disabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
        if resp.hovered() && !disabled {
            ui.painter().rect_filled(row, crate::ds::radius::LG, p.accent);
        }
        let tile = Rect::from_min_size(pos2(row.left() + 4.0, row.center().y - 16.0), Vec2::splat(32.0));
        let r = crate::ds::avatar::radius(crate::ds::avatar::Shape::Square, crate::ds::avatar::Size::Sm);
        match pick {
            Some(pick) => pick.paint(ui.painter(), tile, r),
            None => {
                crate::agents::dashed_round(ui.painter(), tile, r, Stroke::new(1.0, p.muted_fg));
                icons::paint(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(16.0)), Icon::Image, 16.0, p.muted_fg);
            }
        }
        let font = crate::ds::body(crate::ds::weight::REGULAR);
        let mut job = egui::text::LayoutJob::default();
        let fmt = |c: Color32| egui::TextFormat { font_id: font.clone(), color: c, ..Default::default() };
        if pick.is_some() {
            job.append(tr("Trocar ícone"), 0.0, fmt(p.foreground));
        } else {
            job.append(tr("Escolher ícone"), 0.0, fmt(p.foreground));
            job.append(&format!(" · {}", tr("opcional")), 0.0, fmt(p.muted_fg));
        }
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(tile.right() + 10.0, row.center().y - g.size().y / 2.0), g, p.foreground);
        self.hits.insert("new_room_icon".into(), row);
        resp.clicked() && !disabled
    }

    /// "Nova sala" made the room: its picked icon goes up (the same upload as the dialog's), and the room's banner
    /// does not show here. A failure leaves the room without icon and says so.
    pub(crate) fn upload_new_room_icon(&mut self, id: &str, pick: Pick) {
        let me = self.me_email();
        hide_hint(&mut self.icon_hints, &me, id);
        let (id, png) = (id.to_string(), pick.png);
        self.person_write("room_made_icon", id.clone(), move |pe| pe.api_post_bytes(&format!("/api/books/{id}/icon"), "image/png", png).map(|v| json!({ "id": id, "icon": v["icon"] })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "ana@example.test";

    #[test]
    fn initials_as_the_web() {
        assert_eq!(room_initials("Aurora Casa · lançamento"), "AC");
        assert_eq!(room_initials("Financeiro"), "Fi");
        assert_eq!(room_initials("Plano de marketing"), "PM");
        assert_eq!(room_initials("ética e compliance"), "ÉC");
        assert_eq!(room_initials("  ·  "), "#");
    }

    #[test]
    fn emoji_from_the_name_first_then_the_others() {
        assert_eq!(&room_emojis("Lançamento da loja")[..2], ["🚀", "🛍️"]);
        assert_eq!(room_emojis("Design review")[0], "🎨");
        assert_eq!(room_emojis("Suporte")[0], "🛟");
        let list = room_emojis("Sala de teste");
        assert!(list.len() >= 12);
        assert_eq!(list.iter().collect::<std::collections::HashSet<_>>().len(), list.len());
    }

    /// The same three ideas as the web, round after round: `room_icon_ideas.json` is what decocms/chat 12f69e12's
    /// web/features/rooms/iconIdeas.ts `iconIdeas` answered for these names (run with bun), "kind:text:tint" each.
    #[test]
    fn the_ideas_are_the_webs() {
        let cases: Vec<(String, Option<String>, usize, String)> = serde_json::from_str(include_str!("fixtures/room_icon_ideas.json")).unwrap();
        assert!(cases.len() > 100);
        for (title, tint, round, want) in cases {
            let got = icon_ideas(&title, tint.as_deref(), round).iter().map(|i| format!("{}:{}:{}", if i.kind == Kind::Emoji { "emoji" } else { "initials" }, i.text, i.tint)).collect::<Vec<_>>().join("|");
            assert_eq!(got, want, "{title:?} {tint:?} round {round}");
        }
    }

    #[test]
    fn more_ideas_change_the_emoji_and_colours_not_the_initials() {
        let (a, b) = (icon_ideas("Produto", Some("blue"), 0), icon_ideas("Produto", Some("blue"), 1));
        assert_ne!(a[0].text, b[0].text);
        assert_ne!(a[2].text, b[2].text);
        assert_ne!(a[1].tint, b[1].tint);
        assert_eq!(a[1].text, b[1].text);
        assert_eq!(icon_ideas("Aurora Casa · lançamento", Some("pink"), 0)[1], Idea { kind: Kind::Initials, text: "AC".into(), tint: "pink" });
    }

    #[test]
    fn dark_ink_on_every_room_colour_but_purple() {
        for t in TINTS {
            assert_eq!(tint_ink(t), if t == "purple" { TINT_FOREGROUND } else { TINT_INK }, "{t}");
        }
    }

    fn room() -> RoomRef {
        RoomRef { room_id: "r1".into(), owner: ME.into(), created_at: Some(1_800_000_000_000 - 60_000), ..Default::default() }
    }

    #[test]
    fn the_banner_is_for_who_made_a_new_room_with_no_icon() {
        let now = 1_800_000_000_000;
        assert!(shows_hint(&room(), ME, now, false));
        assert!(!shows_hint(&room(), "bia@example.test", now, false));
        assert!(!shows_hint(&RoomRef { icon: Some(3), ..room() }, ME, now, false));
        assert!(!shows_hint(&RoomRef { group: true, ..room() }, ME, now, false));
        assert!(!shows_hint(&RoomRef { owner: String::new(), ..room() }, ME, now, false));
        assert!(!shows_hint(&RoomRef { created_at: Some(now - HINT_MS), ..room() }, ME, now, false));
        assert!(!shows_hint(&RoomRef { created_at: None, ..room() }, ME, now, false));
        assert!(!shows_hint(&room(), ME, now, true));
        assert!(!shows_hint(&room(), "", now, false));
    }

    #[test]
    fn its_x_hides_it_for_that_person_in_that_room_only() {
        let mut list = vec![];
        assert!(!hint_hidden(&list, ME, "r1"));
        hide_hint(&mut list, ME, "r1");
        hide_hint(&mut list, ME, "r1");
        assert_eq!(list, [format!("{ME} r1")]);
        assert!(hint_hidden(&list, ME, "r1"));
        assert!(!hint_hidden(&list, ME, "r2"));
        assert!(!hint_hidden(&list, "bia@example.test", "r1"));
        for i in 0..250 {
            hide_hint(&mut list, ME, &format!("x{i}"));
        }
        assert_eq!(list.len(), HINT_KEEP);
        assert!(hint_hidden(&list, ME, "x249") && !hint_hidden(&list, ME, "r1"));
    }

    fn row(id: &str, name: &str, email: &str, on: bool, listening: bool) -> Value {
        json!({"id": id, "name": name, "email": email, "source": "agent", "kind": "claude", "on": on, "listening": listening})
    }

    #[test]
    fn the_request_goes_to_your_agent_that_is_on_a_listening_one_first() {
        let data = json!({
            "callable": [row("a_off", "claude-3", ME, false, false), row("a_1", "claude", ME, true, false), row("a_2", "claude-2", ME, true, true), row("a_bia", "claude", "bia@example.test", true, true)],
            "roster": [{"email": ME, "name": "claude", "agent_id": "a_1", "handle": "ana-claude"}, {"email": ME, "name": "claude-2", "agent_id": "a_2", "handle": "aninha-claude-2"}],
        });
        assert_eq!(request_agent_tag(&data, ME).as_deref(), Some("aninha-claude-2"));
        let no_roster = json!({"callable": data["callable"], "roster": []});
        assert_eq!(request_agent_tag(&no_roster, ME).as_deref(), Some("ana-claude-2"));
        let off = json!({"callable": [row("a_1", "claude", ME, false, false), row("a_bia", "claude", "bia@example.test", true, true)]});
        assert_eq!(request_agent_tag(&off, ME), None);
    }

    #[test]
    fn the_request_names_the_agent_the_room_and_set_room_icon() {
        let pt = request_text(false, "ana-claude", "Aurora Casa");
        assert!(pt.starts_with("@ana-claude ") && pt.contains("\"Aurora Casa\"") && pt.contains("3 opções") && pt.contains("set_room_icon"));
        let en = request_text(true, "ana-claude", " ");
        assert!(en.contains("\"this room\"") && en.contains("256 KB") && en.contains("set_room_icon (file_id)"));
        assert!(request_text(false, "x", "").contains("\"esta sala\""));
    }

    #[test]
    fn an_idea_is_a_256_px_png_of_its_tile() {
        for idea in [Idea { kind: Kind::Initials, text: "AC".into(), tint: "yellow" }, Idea { kind: Kind::Emoji, text: "🚀".into(), tint: "purple" }] {
            let png = idea_png(&idea).unwrap();
            let img = image::load_from_memory(&png).unwrap().to_rgba8();
            assert_eq!(img.dimensions(), (256, 256));
            let fill = tint_fill(idea.tint);
            assert_eq!(img.get_pixel(2, 2).0, [fill.r(), fill.g(), fill.b(), 255], "{idea:?}: the corner is the room colour");
            // something is drawn in the middle (the letters or the emoji)
            let drawn = (100..156).flat_map(|x| (100..156).map(move |y| (x, y))).filter(|&(x, y)| img.get_pixel(x, y).0 != [fill.r(), fill.g(), fill.b(), 255]).count();
            assert!(drawn > 200, "{idea:?}: {drawn} pixels drawn");
        }
    }

    #[test]
    fn nova_salas_name_is_the_first_line() {
        assert_eq!(draft_name("  Lançamento do site\ncom a bia "), "Lançamento do site");
        assert_eq!(draft_name(&"a".repeat(200)).chars().count(), 120);
    }
}
