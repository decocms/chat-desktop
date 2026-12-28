//! Each doc's canvas (decocms/chat-ux `chat.doc-canvas`; Gui, Dec 2026): a minimal whiteboard (box, circle, text and
//! arrows bound to elements) in the panel's Canvas tab, drawn with egui's painter, not a webview, and edited here.
//! The scene is `Y.Map("canvas")` in the same Yjs doc as the doc's markdown (the DocRoom behind
//! `/yjs/<room>[~<epic>]`): one key per element id, the whole element as JSON. This client keeps its own `yrs` doc and
//! speaks y-websocket's sync and awareness messages on its own thread (`Live`), so a change from the web or an agent
//! shows here as it lands, an edit here reaches them, and each side sees the others' cursors.
//! Repaints only when the scene or a cursor changes or the person interacts: no animation, no timer.

use crate::theme::Palette;
use egui::{Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};
use yrs::sync::{Awareness, Message, SyncMessage};
use yrs::types::ToJson;
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Any, Map as _, MapRef, Out, ReadTxn, Transact, UndoManager, Update};

/// The spec's limits.
pub const MAX_ELEMENTS: usize = 300;
const MAX_TEXT: usize = 2000;
const MAX_COORD: f32 = 100_000.0;
/// The Y.Map's name in the doc.
const MAP: &str = "canvas";
const REMOTE: &str = "remote";

// ---------------------------------------------------------------- the scene

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rect,
    Ellipse,
    Text,
    Arrow,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "rect" => Kind::Rect,
            "ellipse" => Kind::Ellipse,
            "text" => Kind::Text,
            "arrow" => Kind::Arrow,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Kind::Rect => "rect",
            Kind::Ellipse => "ellipse",
            Kind::Text => "text",
            Kind::Arrow => "arrow",
        }
    }
}

/// The colour tokens (spec `CanvasColor`): each surface maps them to its light and dark palette.
const COLORS: [&str; 8] = ["fg", "muted", "blue", "violet", "green", "orange", "red", "teal"];
/// Each Claude's colour when it gives none (the web's CLAUDE list; `claude_colors` picks the index).
const CLAUDE: [&str; 6] = ["violet", "blue", "teal", "orange", "green", "red"];

/// One element, the spec's `CanvasElement`: `{id, type, x, y, w, h, text?, size?, from?, to?, color?, z, by, agent?,
/// at}`. An arrow's box is ignored: it goes from the edge of `from` to the edge of `to`. Keys this client does not know
/// are kept as they came (`extra`) and written back untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: String,
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub text: Option<String>,
    pub size: Option<f64>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub color: Option<String>,
    pub z: f64,
    pub by: String,
    pub agent: Option<String>,
    pub at: f64,
    pub extra: Map<String, Value>,
}

const KNOWN: [&str; 15] = ["id", "type", "x", "y", "w", "h", "text", "size", "from", "to", "color", "z", "by", "agent", "at"];

fn valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

impl Element {
    pub fn new(kind: Kind, id: String, by: &str) -> Self {
        Element {
            id,
            kind,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            text: None,
            size: None,
            from: None,
            to: None,
            color: None,
            z: 0.0,
            by: by.to_string(),
            agent: None,
            at: now_ms(),
            extra: Map::new(),
        }
    }

    /// The element a map value holds; None when it does not parse as the spec's (the web drops those too and never
    /// draws them).
    pub fn from_json(v: &Value) -> Option<Element> {
        let o = v.as_object()?;
        let num = |k: &str| o.get(k).and_then(Value::as_f64).filter(|n| n.is_finite());
        // an optional string: absent is None, anything but a string refuses the element
        let opt = |k: &str| match o.get(k) {
            None => Some(None),
            Some(Value::String(s)) => Some(Some(s.clone())),
            Some(_) => None,
        };
        let size = match o.get("size") {
            None => None,
            Some(v) => Some(v.as_f64().filter(|n| n.is_finite())?),
        };
        let color = opt("color")?;
        if color.as_deref().is_some_and(|c| !COLORS.contains(&c)) {
            return None;
        }
        let id = o.get("id")?.as_str()?.to_string();
        if !valid_id(&id) {
            return None;
        }
        Some(Element {
            id,
            kind: Kind::parse(o.get("type")?.as_str()?)?,
            x: num("x")?,
            y: num("y")?,
            w: num("w")?,
            h: num("h")?,
            text: opt("text")?,
            size,
            from: opt("from")?,
            to: opt("to")?,
            color,
            z: num("z")?,
            by: o.get("by")?.as_str()?.to_string(),
            agent: opt("agent")?,
            at: num("at")?,
            extra: o.iter().filter(|(k, _)| !KNOWN.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
        })
    }

    pub fn to_json(&self) -> Value {
        // whole numbers as integers: what the web and the agents write (120, not 120.0)
        let n = |f: f64| if f.fract() == 0.0 && f.abs() < 9e15 { json!(f as i64) } else { json!(f) };
        let mut o = Map::new();
        o.insert("id".into(), json!(self.id));
        o.insert("type".into(), json!(self.kind.name()));
        for (k, v) in [("x", self.x), ("y", self.y), ("w", self.w), ("h", self.h)] {
            o.insert(k.into(), n(v));
        }
        if let Some(t) = &self.text {
            o.insert("text".into(), json!(t));
        }
        if let Some(s) = self.size {
            o.insert("size".into(), n(s));
        }
        for (k, v) in [("from", &self.from), ("to", &self.to), ("color", &self.color)] {
            if let Some(v) = v {
                o.insert(k.into(), json!(v));
            }
        }
        o.insert("z".into(), n(self.z));
        o.insert("by".into(), json!(self.by));
        if let Some(a) = &self.agent {
            o.insert("agent".into(), json!(a));
        }
        o.insert("at".into(), n(self.at));
        o.extend(self.extra.clone());
        Value::Object(o)
    }

    fn rect(&self) -> Rect {
        Rect::from_min_size(pos2(self.x as f32, self.y as f32), vec2(self.w as f32, self.h as f32))
    }

    /// The label's size in world units: the spec's `size`, 12 to 48, 14 when absent.
    fn font_size(&self) -> f32 {
        self.size.map_or(14.0, |s| s.clamp(12.0, 48.0) as f32)
    }

    fn label(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }
}

/// The scene in drawing order: `z`, then id (spec: the higher on top; a tie goes by id).
pub fn ordered(mut els: Vec<Element>) -> Vec<Element> {
    els.sort_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.id.cmp(&b.id)));
    els
}

fn top_z(scene: &[Element]) -> f64 {
    scene.iter().map(|e| e.z).fold(0.0, f64::max)
}

/// The ends of an arrow in world coordinates: from the edge of `from` toward the centre of `to`, to the edge of `to`
/// (shared/canvas.ts edgePoint). None when either end is not an element on the canvas: such an arrow is not drawn.
pub fn arrow_ends(a: &Element, scene: &[Element]) -> Option<(Pos2, Pos2)> {
    let find = |id: &Option<String>| id.as_ref().and_then(|id| scene.iter().find(|e| &e.id == id && e.kind != Kind::Arrow));
    let (from, to) = (find(&a.from)?, find(&a.to)?);
    Some((edge(from, to.rect().center()), edge(to, from.rect().center())))
}

/// Where the line from `e`'s centre toward `p` leaves its box or ellipse.
fn edge(e: &Element, p: Pos2) -> Pos2 {
    let c = e.rect().center();
    let d = p - c;
    if d == Vec2::ZERO {
        return c;
    }
    let (hw, hh) = ((e.w / 2.0) as f32, (e.h / 2.0) as f32);
    let t = if e.kind == Kind::Ellipse {
        let (a, b) = (if hw == 0.0 { 1.0 } else { hw }, if hh == 0.0 { 1.0 } else { hh });
        1.0 / ((d.x * d.x) / (a * a) + (d.y * d.y) / (b * b)).sqrt()
    } else {
        let sx = if d.x != 0.0 { (hw / d.x).abs() } else { f32::INFINITY };
        let sy = if d.y != 0.0 { (hh / d.y).abs() } else { f32::INFINITY };
        sx.min(sy)
    };
    c + d * t
}

/// The topmost element at `p` (world), `tol` world units of slack for lines.
pub fn hit(scene: &[Element], p: Pos2, tol: f32) -> Option<usize> {
    scene.iter().enumerate().rev().find(|(_, e)| hits(e, scene, p, tol)).map(|(i, _)| i)
}

fn hits(e: &Element, scene: &[Element], p: Pos2, tol: f32) -> bool {
    match e.kind {
        Kind::Rect | Kind::Text => e.rect().expand(tol).contains(p),
        Kind::Ellipse => {
            let r = e.rect().expand(tol);
            let (hw, hh) = (r.width() / 2.0, r.height() / 2.0);
            let d = p - r.center();
            hw > 0.0 && hh > 0.0 && (d.x / hw).powi(2) + (d.y / hh).powi(2) <= 1.0
        }
        Kind::Arrow => arrow_ends(e, scene).is_some_and(|(a, b)| seg_dist(p, a, b) <= tol),
    }
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() < 1e-6 { 0.0 } else { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) };
    (a + ab * t - p).length()
}

/// The element's bounds in world coordinates (an arrow's: its two ends; none when it is not drawn).
pub fn bounds(e: &Element, scene: &[Element]) -> Option<Rect> {
    match e.kind {
        Kind::Arrow => arrow_ends(e, scene).map(|(a, b)| Rect::from_two_pos(a, b)),
        _ => Some(e.rect()),
    }
}

/// These ids and the arrows bound to them (spec: deleting an element deletes its arrows).
pub fn with_arrows(scene: &[Element], ids: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ids.to_vec();
    for e in scene {
        let bound = |end: &Option<String>| end.as_ref().is_some_and(|x| ids.contains(x));
        if e.kind == Kind::Arrow && (bound(&e.from) || bound(&e.to)) && !out.contains(&e.id) {
            out.push(e.id.clone());
        }
    }
    out
}

fn claude_key(e: &Element) -> String {
    format!("{}/{}", e.by, e.agent.as_deref().filter(|a| !a.is_empty()).unwrap_or("claude"))
}

/// Each Claude's colour index on a canvas (shared/canvas.ts claudeColors, #607): fixed by its person and @name; when
/// another Claude got there first with that colour, the next free one. "First" is each Claude's oldest element, so
/// every viewer sees the same colours.
pub fn claude_colors(scene: &[Element], colors: usize) -> HashMap<String, usize> {
    let mut first: Vec<(String, f64)> = vec![];
    for e in scene.iter().filter(|e| e.agent.is_some()) {
        let k = claude_key(e);
        match first.iter_mut().find(|(f, _)| *f == k) {
            Some(f) => f.1 = f.1.min(e.at),
            None => first.push((k, e.at)),
        }
    }
    first.sort_by(|a, b| a.1.total_cmp(&b.1)); // stable, as JS's sort
    let (mut out, mut taken) = (HashMap::new(), HashSet::new());
    for (k, _) in first {
        // FNV-1a over UTF-16 units (JS charCodeAt) and a final mix
        let mut h: u32 = 2166136261;
        for u in k.encode_utf16() {
            h = (h ^ u as u32).wrapping_mul(16777619);
        }
        h = (h ^ (h >> 16)).wrapping_mul(0x45d9f3b);
        let mut index = ((h ^ (h >> 16)) as usize) % colors;
        let mut step = 0;
        while step < colors && taken.contains(&index) {
            index = (index + 1) % colors;
            step += 1;
        }
        taken.insert(index);
        if taken.len() >= colors {
            taken.clear();
        }
        out.insert(k, index);
    }
    out
}

/// A colour token in this theme (the web's --foreground, --muted-foreground, --link, --special, --success, --warning,
/// --destructive and the team's teal).
fn token(name: &str, p: &Palette, dark: bool) -> Color32 {
    match name {
        "muted" => p.muted_fg,
        "blue" => p.link,
        "violet" => {
            if dark {
                crate::ds::tokens::DARK.special
            } else {
                crate::ds::tokens::LIGHT.special
            }
        }
        "green" => p.success,
        "orange" => p.warning,
        "red" => p.destructive,
        "teal" => Color32::from_rgb(0x14, 0x85, 0x7a),
        _ => p.foreground,
    }
}

// ---------------------------------------------------------------- the Yjs side

/// What the canvas asks of its doc. Put and Delete are one step of undo each.
#[derive(Debug)]
pub enum Op {
    Put(Vec<Element>),
    Delete(Vec<String>),
    Undo,
    Redo,
    /// The pointer (world) and the selection, for the others' cursors (awareness `canvas`); None = off the canvas.
    Cursor(Option<(f32, f32)>, Vec<String>),
    /// Connect while the pane is open. Keep the doc and undo while the socket is closed.
    Watch(bool),
}

/// Another person on this canvas (awareness): name, colour, pointer, selection.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub name: String,
    pub color: Color32,
    pub at: Option<Pos2>,
    pub sel: Vec<String>,
}

/// The canvas's Yjs doc (inside its awareness), the map, and the person's own undo (yrs's: it undoes only this
/// person's changes, never what came from elsewhere).
pub struct CanvasDoc {
    aw: Awareness,
    map: MapRef,
    undo: UndoManager,
}

impl Default for CanvasDoc {
    fn default() -> Self {
        let aw = Awareness::new(yrs::Doc::new());
        let map = aw.doc().get_or_insert_map(MAP);
        let mut undo = UndoManager::new();
        undo.expand_scope(aw.doc(), &map);
        CanvasDoc { aw, map, undo }
    }
}

impl CanvasDoc {
    /// Applies a local op; the update to send (empty when nothing changed). A cursor goes through `cursor`.
    pub fn apply(&mut self, op: Op) -> Vec<u8> {
        let doc = self.aw.doc().clone();
        let before = doc.transact().state_vector();
        match op {
            Op::Put(els) => {
                let mut txn = doc.transact_mut();
                for e in els {
                    if !valid_id(&e.id) || self.map.len(&txn) as usize >= MAX_ELEMENTS && self.map.get(&txn, &e.id).is_none() {
                        continue;
                    }
                    let Ok(any) = Any::from_json(&e.to_json().to_string()) else { continue };
                    self.map.insert(&mut txn, e.id.as_str(), any);
                }
            }
            Op::Delete(ids) => {
                let mut txn = doc.transact_mut();
                for id in ids {
                    self.map.remove(&mut txn, &id);
                }
            }
            Op::Undo => {
                self.undo.undo_blocking();
            }
            Op::Redo => {
                self.undo.redo_blocking();
            }
            Op::Cursor(..) | Op::Watch(_) => {}
        }
        self.undo.reset(); // each op its own step
        let u = doc.transact().encode_state_as_update_v1(&before);
        // an update with nothing in it is these two bytes (no structs, no deletes)
        if u == [0, 0] { vec![] } else { u }
    }

    /// Sets this person's awareness state (`user` and `canvas`, as the web's editor); the message to send.
    pub fn cursor(&mut self, user: &Value, at: Option<(f32, f32)>, sel: &[String]) -> Option<Vec<u8>> {
        let canvas = match at {
            Some((x, y)) => json!({"x": x, "y": y, "sel": sel}),
            None => json!({"sel": sel}),
        };
        self.aw.set_local_state_raw(json!({"user": user, "canvas": canvas}).to_string());
        self.awareness_msg()
    }

    /// Leaving: no state, so the others drop this cursor at once.
    pub fn leave(&mut self) -> Option<Vec<u8>> {
        self.aw.clean_local_state();
        let me = self.aw.client_id();
        Some(Message::Awareness(self.aw.update_with_clients([me]).ok()?).encode_v1())
    }

    fn awareness_msg(&self) -> Option<Vec<u8>> {
        Some(Message::Awareness(self.aw.update().ok()?).encode_v1())
    }

    /// The opening message: our state vector (SyncStep1).
    pub fn step1(&self) -> Vec<u8> {
        Message::Sync(SyncMessage::SyncStep1(self.aw.doc().transact().state_vector())).encode_v1()
    }

    /// A message from the server: the replies to send, whether the scene changed, whether the cursors may have.
    pub fn receive(&mut self, bytes: &[u8]) -> (Vec<Vec<u8>>, bool, bool) {
        let Ok(msg) = Message::decode_v1(bytes) else { return (vec![], false, false) };
        match msg {
            Message::Sync(SyncMessage::SyncStep1(sv)) => {
                let u = self.aw.doc().transact().encode_state_as_update_v1(&sv);
                (vec![Message::Sync(SyncMessage::SyncStep2(u)).encode_v1()], false, false)
            }
            Message::Sync(SyncMessage::SyncStep2(u) | SyncMessage::Update(u)) => (vec![], self.remote(&u), false),
            Message::Awareness(u) => {
                let ok = self.aw.apply_update_with(u, REMOTE).is_ok();
                (vec![], false, ok)
            }
            Message::AwarenessQuery => (self.awareness_msg().into_iter().collect(), false, false),
            _ => (vec![], false, false),
        }
    }

    /// Applies an update from elsewhere (not undoable here); whether the map changed.
    pub fn remote(&mut self, update: &[u8]) -> bool {
        let Ok(u) = Update::decode_v1(update) else { return false };
        let before = self.scene_json();
        let doc = self.aw.doc().clone();
        let mut txn = doc.transact_mut_with(REMOTE);
        if txn.apply_update(u).is_err() {
            return false;
        }
        drop(txn);
        self.scene_json() != before
    }

    fn scene_json(&self) -> Vec<Value> {
        let txn = self.aw.doc().transact();
        let mut v: Vec<(String, Value)> = self
            .map
            .iter(&txn)
            .map(|(k, out)| {
                let any = match out {
                    Out::Any(a) => a,
                    other => other.to_json(&txn),
                };
                let mut s = String::new();
                any.to_json(&mut s);
                (k.to_string(), serde_json::from_str(&s).unwrap_or(Value::Null))
            })
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v.into_iter().map(|(_, v)| v).collect()
    }

    pub fn scene(&self) -> Vec<Element> {
        ordered(self.scene_json().iter().filter_map(Element::from_json).collect())
    }

    /// The others on this canvas: a `canvas` state updated in the last 30 s (y-protocols' outdatedTimeout).
    pub fn peers(&self) -> Vec<Peer> {
        let me = self.aw.client_id();
        let mut out: Vec<(yrs::block::ClientID, Peer)> = vec![];
        for (id, state) in self.aw.iter() {
            if id == me {
                continue;
            }
            let fresh = self.aw.meta(id).is_some_and(|(_, at)| now_ms() - at as f64 <= 30_000.0);
            let Some(v) = state.data.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()) else { continue };
            let c = &v["canvas"];
            if !fresh || !c.is_object() {
                continue;
            }
            let name: String = v["user"]["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect();
            let color = v["user"]["color"].as_str().and_then(hex).unwrap_or(Color32::from_rgb(0x30, 0xbc, 0xed));
            let at = match (c["x"].as_f64(), c["y"].as_f64()) {
                (Some(x), Some(y)) if (x + y).is_finite() => Some(pos2(x as f32, y as f32)),
                _ => None,
            };
            let sel = c["sel"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).take(MAX_ELEMENTS).collect();
            out.push((id, Peer { name: if name.is_empty() { "Anonymous".into() } else { name }, color, at, sel }));
        }
        out.sort_by_key(|(id, _)| *id);
        out.into_iter().map(|(_, p)| p).collect()
    }
}

fn hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))?;
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Color32::from_rgb(b(0)?, b(2)?, b(4)?))
}

/// The connection's state, for the pane's foot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Live,
    Offline,
    Disconnected,
    Denied,
    /// A sample scene, no server (DECO_CANVAS_DEMO, the probes).
    Local,
}

enum Ev {
    Scene(Vec<Element>),
    Peers(Vec<Peer>),
    Status(Status),
}

/// A canvas's doc and worker. The socket and cursor belong to the time its pane is open.
pub struct Live {
    pub key: (String, String),
    tx: Sender<Op>,
    rx: Receiver<Ev>,
    watching: bool,
}

impl Live {
    /// Opens the canvas of `room`'s doc (`epic` "" = the room's own) as `user` ({name, color}). `seed`: a local sample
    /// scene, no socket.
    pub fn open(ctx: egui::Context, room: String, epic: String, user: Value, seed: Option<Vec<Element>>) -> Live {
        let (tx, ops) = mpsc::channel();
        let (evs, rx) = mpsc::channel();
        let name = if epic.is_empty() { room.clone() } else { format!("{room}~{epic}") };
        let key = (room, epic);
        std::thread::Builder::new().name("canvas".into()).spawn(move || run(ctx, name, user, seed, ops, evs)).ok();
        Live { key, tx, rx, watching: true }
    }

    pub fn send(&self, op: Op) {
        self.tx.send(op).ok();
    }

    fn watch(&mut self, watching: bool) {
        if self.watching != watching {
            self.watching = watching;
            self.send(Op::Watch(watching));
        }
    }
}

const READ_WAIT: Duration = Duration::from_millis(100);
/// A moving cursor goes out at most this often; a still one is renewed this often (the others drop a state after
/// 30 s without one, y-protocols' outdatedTimeout).
const CURSOR_EVERY: Duration = Duration::from_millis(50);
const RENEW_EVERY: Duration = Duration::from_secs(15);

type Sock = Option<crate::person::Socket>;

fn close_status(code: u16) -> Status {
    match code {
        4003 | 4401 | 4403 => Status::Denied,
        4400..=4499 => Status::Disconnected,
        _ => Status::Offline,
    }
}

fn send_on(s: &mut Sock, bytes: Vec<u8>) {
    if let Some(x) = s.as_mut()
        && x.send(tungstenite::Message::Binary(bytes.into())).is_err()
    {
        *s = None; // what it carried stays in the doc: the next sync sends it
    }
}

fn run(ctx: egui::Context, name: String, user: Value, seed: Option<Vec<Element>>, ops: Receiver<Op>, evs: Sender<Ev>) {
    let mut doc = CanvasDoc::default();
    let tell = |ev: Ev| {
        let ok = evs.send(ev).is_ok();
        ctx.request_repaint();
        ok
    };
    let local = seed.is_some();
    if let Some(s) = seed {
        doc.apply(Op::Put(s));
        doc.undo.clear_all();
        tell(Ev::Status(Status::Local));
    } else {
        tell(Ev::Status(Status::Connecting));
    }
    tell(Ev::Scene(doc.scene()));
    let origin = crate::jobs::origin();
    let mut sock: Sock = None;
    let (mut retry_at, mut backoff) = (Instant::now(), Duration::from_secs(1));
    let mut cursor: (Option<(f32, f32)>, Vec<String>) = (None, vec![]);
    let (mut cursor_dirty, mut cursor_sent) = (true, Instant::now());
    let mut peers: Vec<Peer> = vec![];
    let mut watching = true;
    let mut stopped = false;
    loop {
        // A parked pane or a terminal close waits for the person to reopen the pane.
        let first = if local || !watching || stopped {
            ops.recv().map_err(|_| true)
        } else if sock.is_some() || Instant::now() >= retry_at {
            ops.try_recv().map_err(|e| e == TryRecvError::Disconnected)
        } else {
            let wait = retry_at.saturating_duration_since(Instant::now());
            ops.recv_timeout(wait).map_err(|e| e == RecvTimeoutError::Disconnected)
        };
        let mut next = match first {
            Ok(op) => Some(op),
            Err(true) => break,
            Err(false) => None,
        };
        let mut gone = false;
        while let Some(op) = next.take() {
            match op {
                Op::Cursor(at, sel) => {
                    cursor_dirty |= (at, &sel) != (cursor.0, &cursor.1);
                    cursor = (at, sel);
                }
                Op::Watch(show) => {
                    watching = show;
                    if !watching {
                        if let Some(m) = doc.leave() {
                            send_on(&mut sock, m);
                        }
                        sock = None;
                        cursor = (None, vec![]);
                    } else if !local {
                        stopped = false;
                        retry_at = Instant::now();
                        backoff = Duration::from_secs(1);
                        tell(Ev::Status(Status::Connecting));
                    }
                }
                op => {
                    let u = doc.apply(op);
                    if !u.is_empty() {
                        gone |= !tell(Ev::Scene(doc.scene()));
                        send_on(&mut sock, Message::Sync(SyncMessage::Update(u)).encode_v1());
                    }
                }
            }
            next = match ops.try_recv() {
                Ok(op) => Some(op),
                Err(e) => {
                    gone |= e == TryRecvError::Disconnected;
                    None
                }
            };
        }
        if gone {
            break;
        }
        if sock.is_none() && watching && !local && !stopped && Instant::now() >= retry_at {
            match crate::person::saved(&origin, |pe| pe.yjs(&name)) {
                Ok(s) => {
                    let tcp = match s.get_ref() {
                        tungstenite::stream::MaybeTlsStream::Plain(t) => Some(t),
                        tungstenite::stream::MaybeTlsStream::Rustls(t) => Some(t.get_ref()),
                        _ => None,
                    };
                    if let Some(t) = tcp {
                        t.set_read_timeout(Some(READ_WAIT)).ok();
                    }
                    // Live once the server's state is in (its SyncStep2), not at the handshake
                    sock = Some(s);
                    send_on(&mut sock, doc.step1());
                    backoff = Duration::from_secs(1);
                    if sock.is_none() {
                        retry_at = Instant::now() + backoff;
                    }
                    cursor_dirty = true;
                    // A pause can have arrived during the handshake. Process it before publishing awareness.
                    continue;
                }
                Err(e) => {
                    eprintln!("canvas: {name}: {e:#}");
                    if crate::person::is_socket_denied(&e) {
                        stopped = true;
                        tell(Ev::Status(Status::Denied));
                    } else {
                        retry_at = Instant::now() + backoff;
                        backoff = (backoff * 2).min(Duration::from_secs(30));
                        tell(Ev::Status(Status::Offline));
                    }
                }
            }
        }
        if sock.is_some()
            && (cursor_dirty && cursor_sent.elapsed() >= CURSOR_EVERY || cursor_sent.elapsed() >= RENEW_EVERY)
            && let Some(m) = doc.cursor(&user, cursor.0, &cursor.1)
        {
            send_on(&mut sock, m);
            (cursor_dirty, cursor_sent) = (false, Instant::now());
        }
        let Some(s) = sock.as_mut() else { continue };
        let (mut changed, mut closed, mut synced, mut moved) = (false, false, false, false);
        let mut status_on_close = Status::Offline;
        for _ in 0..256 {
            match s.read() {
                Ok(tungstenite::Message::Binary(b)) => {
                    synced |= matches!(b.as_ref(), [0, 1, ..]); // sync, step 2
                    let (replies, c, m) = doc.receive(&b);
                    (changed, moved) = (changed || c, moved || m);
                    for r in replies {
                        closed |= s.send(tungstenite::Message::Binary(r.into())).is_err();
                    }
                }
                Ok(tungstenite::Message::Close(frame)) => {
                    if let Some(frame) = frame {
                        status_on_close = close_status(frame.code.into());
                    }
                    closed = true;
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
                Err(_) => closed = true,
            }
            if closed {
                break;
            }
        }
        if changed && !tell(Ev::Scene(doc.scene())) {
            break;
        }
        if synced {
            tell(Ev::Status(Status::Live));
        }
        // the cursors: on an awareness message, and as old ones run out
        let now_peers = doc.peers();
        if now_peers != peers && (moved || now_peers.len() != peers.len()) {
            peers = now_peers;
            tell(Ev::Peers(peers.clone()));
        }
        if closed {
            sock = None;
            stopped = status_on_close != Status::Offline;
            if stopped {
                if !peers.is_empty() {
                    peers.clear();
                    tell(Ev::Peers(vec![]));
                }
            } else {
                retry_at = Instant::now() + backoff;
            }
            tell(Ev::Status(status_on_close));
        }
    }
    if let Some(m) = doc.leave() {
        send_on(&mut sock, m);
    }
}

// ---------------------------------------------------------------- the pane

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Hand,
    Rect,
    Ellipse,
    Arrow,
    Text,
}

const TOOLS: [(Tool, &str, &str); 6] = [
    (Tool::Hand, "H", "Mover"),
    (Tool::Select, "V", "Selecionar"),
    (Tool::Rect, "R", "Caixa"),
    (Tool::Ellipse, "O", "Círculo"),
    (Tool::Arrow, "A", "Seta"),
    (Tool::Text, "T", "Texto"),
];

enum Drag {
    Pan,
    /// Moving the selection: the offset so far (world).
    Move(Vec2),
    Marquee(Pos2),
    /// Drawing a new box or circle from this world point.
    Create(Pos2),
    /// Drawing an arrow out of this element.
    Arrow(String),
}

/// The text being typed: its element, the text so far, and whether the element is in the doc yet (a new text gets
/// there once it has text).
struct Editing {
    id: String,
    text: String,
    written: bool,
}

/// The canvas pane's state (one per app: the canvas on screen).
pub struct View {
    pub live: Option<Live>,
    pub scene: Vec<Element>,
    pub peers: Vec<Peer>,
    pub status: Status,
    pub tool: Tool,
    pub selected: Vec<String>,
    /// World origin's offset from the pane's top left, in points; and points per world unit.
    pub pan: Vec2,
    pub zoom: f32,
    fitted: bool,
    drag: Option<Drag>,
    editing: Option<Editing>,
    shown: bool,
    /// A local sample scene instead of the server (DECO_CANVAS_DEMO; the probes).
    pub seed: Option<Vec<Element>>,
    /// The cursor last told to the doc (world), so a still pointer sends nothing.
    told: (Option<(f32, f32)>, Vec<String>),
}

impl Default for View {
    fn default() -> Self {
        View {
            live: None,
            scene: vec![],
            peers: vec![],
            status: Status::Connecting,
            tool: Tool::Select,
            selected: vec![],
            pan: Vec2::ZERO,
            zoom: 1.0,
            fitted: false,
            drag: None,
            editing: None,
            shown: false,
            seed: demo_seed(),
            told: (None, vec![]),
        }
    }
}

fn demo_seed() -> Option<Vec<Element>> {
    let probe = std::env::var("DECO_PROBE").is_ok_and(|p| p.starts_with("canvas"));
    (probe || std::env::var("DECO_CANVAS_DEMO").is_ok_and(|v| !v.is_empty())).then(sample)
}

/// The sample scene (assets/canvas-sample.json): the meeting map an agent drew, a person's note and open item.
pub fn sample() -> Vec<Element> {
    let v: Value = serde_json::from_str(include_str!("../assets/canvas-sample.json")).unwrap_or_default();
    v["elements"].as_array().into_iter().flatten().filter_map(Element::from_json).collect()
}

fn new_id() -> String {
    let mut b = [0u8; 5];
    getrandom::fill(&mut b).ok();
    format!("d{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// On the spec's 8 px grid, within its coordinates.
fn snap(v: f32) -> f64 {
    ((v / 8.0).round() * 8.0).clamp(-MAX_COORD, MAX_COORD) as f64
}

const SELECT: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);

/// This person's cursor colour: one of y-protocols' usual cursor colours, fixed by their email.
fn me_color(me: &str) -> &'static str {
    const C: [&str; 6] = ["#30bced", "#6eeb83", "#ffbc42", "#ee6352", "#9ac2c9", "#8acb88"];
    let mut h: u32 = 2166136261;
    for b in me.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    C[h as usize % C.len()]
}

impl View {
    /// A pane that the layout did not draw this pass has no live cursor.
    pub fn finish_pass(&mut self) {
        if !std::mem::take(&mut self.shown) {
            self.park();
        }
    }

    pub fn park(&mut self) {
        if let Some(live) = &mut self.live {
            live.watch(false);
        }
        self.drag = None;
        self.told = (None, vec![]);
    }

    fn to_screen(&self, origin: Pos2, p: Pos2) -> Pos2 {
        origin + self.pan + p.to_vec2() * self.zoom
    }
    fn to_world(&self, origin: Pos2, p: Pos2) -> Pos2 {
        ((p - origin - self.pan) / self.zoom).to_pos2()
    }
    fn screen_rect(&self, origin: Pos2, r: Rect) -> Rect {
        Rect::from_two_pos(self.to_screen(origin, r.min), self.to_screen(origin, r.max))
    }

    /// Opens (or keeps) the canvas of this doc, and takes in what its thread sent.
    fn sync(&mut self, ctx: &egui::Context, room: &str, epic: &str, me: &str, name: &str) {
        let key = (room.to_string(), epic.to_string());
        if self.live.as_ref().is_none_or(|l| l.key != key) {
            let user = json!({"name": name, "color": me_color(me)});
            self.live = Some(Live::open(ctx.clone(), key.0, key.1, user, self.seed.clone()));
            (self.scene, self.peers, self.selected, self.fitted, self.drag, self.editing) = (vec![], vec![], vec![], false, None, None);
            self.status = Status::Connecting;
        }
        let Some(live) = &mut self.live else { return };
        live.watch(true);
        while let Ok(ev) = live.rx.try_recv() {
            match ev {
                Ev::Scene(s) => {
                    self.selected.retain(|id| s.iter().any(|e| &e.id == id));
                    // a new text being typed is not in the doc yet: it stays on screen
                    let typing = self.editing.as_ref().filter(|e| !e.written).and_then(|e| self.scene.iter().find(|x| x.id == e.id).cloned());
                    self.scene = s;
                    self.scene.extend(typing);
                }
                Ev::Peers(p) => self.peers = p,
                Ev::Status(s) => self.status = s,
            }
        }
    }

    fn send(&self, op: Op) {
        if let Some(l) = &self.live {
            l.send(op);
        }
    }

    /// Writes these elements as this person (spec: `by` is who changed it last, `at` when; the rest is kept, as the
    /// web's put).
    fn put(&self, els: Vec<Element>, me: &str) {
        let at = now_ms();
        self.send(Op::Put(els.into_iter().map(|e| Element { by: me.to_string(), at, ..e }).collect()));
    }

    /// Everything in view: the scene's bounds fit the pane (zoom ≤ 1), centred between the tool bar (72 pt) and the
    /// zoom bar (60 pt), 40 pt from the sides.
    pub fn fit(&mut self, size: Vec2) {
        let (top, bottom, side) = (72.0, 60.0, 40.0);
        let room = vec2(size.x - 2.0 * side, size.y - top - bottom).max(vec2(40.0, 40.0));
        let Some(b) = self.scene.iter().filter_map(|e| bounds(e, &self.scene)).reduce(|a, b| a.union(b)) else {
            (self.pan, self.zoom) = (vec2(side, top), 1.0);
            return;
        };
        self.zoom = (room.x / b.width().max(1.0)).min(room.y / b.height().max(1.0)).clamp(0.1, 1.0);
        self.pan = vec2(size.x / 2.0, top + room.y / 2.0) - b.center().to_vec2() * self.zoom;
    }

    fn zoom_at(&mut self, origin: Pos2, at: Pos2, factor: f32) {
        let w = self.to_world(origin, at);
        self.zoom = (self.zoom * factor).clamp(0.1, 4.0);
        self.pan = at - origin - w.to_vec2() * self.zoom;
    }

    fn toggle(&mut self, id: &str) {
        if let Some(i) = self.selected.iter().position(|s| s == id) {
            self.selected.remove(i);
        } else {
            self.selected.push(id.to_string());
        }
    }

    fn element(&self, id: &str) -> Option<&Element> {
        self.scene.iter().find(|e| e.id == id)
    }

    /// The pane: `room`/`epic` say whose doc; `me` (email) signs what this person draws, `name` labels their cursor.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, full: Rect, p: &Palette, room: &str, epic: &str, me: &str, name: &str, hits: &mut crate::probe::Hits) {
        self.shown = true;
        let ctx = ui.ctx().clone();
        self.sync(&ctx, room, epic, me, name);
        if !self.fitted && self.status != Status::Connecting {
            self.fitted = true;
            self.fit(full.size());
        }
        let origin = full.min;
        let resp = ui.interact(full, ui.id().with("canvas"), Sense::click_and_drag());
        hits.insert("canvas".into(), full);
        // two spots over a fitted scene's top margin (`fit`), left of and under the tool bar: the probes drag between
        // them; and one near the far corner
        hits.insert("canvas_blank_a".into(), Rect::from_min_size(full.min + vec2(24.0, 20.0), vec2(4.0, 4.0)));
        hits.insert("canvas_blank_b".into(), Rect::from_min_size(full.min + vec2(164.0, 62.0), vec2(4.0, 4.0)));
        hits.insert("canvas_far".into(), Rect::from_min_size(full.max - vec2(30.0, 60.0), vec2(4.0, 4.0)));
        let painter = ui.painter_at(full);
        let dark = ui.visuals().dark_mode;
        painter.rect_filled(full, 0.0, p.background);
        self.grid(&painter, full, p);

        let typing = self.editing.is_some();
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        let focused = resp.has_focus() || resp.hovered() && ui.memory(|m| m.focused().is_none());
        let (space, shift) = ui.input(|i| (i.key_down(Key::Space), i.modifiers.shift));
        if focused && !typing {
            self.keys(ui);
        }

        // wheel: pan; ⌘/Ctrl + wheel and pinch: zoom at the pointer
        if resp.hovered() {
            let (scroll, zoom, pointer) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom != 1.0
                && let Some(at) = pointer
            {
                self.zoom_at(origin, at, zoom);
            } else if scroll != Vec2::ZERO {
                self.pan += scroll;
            }
        }

        let tol = 6.0 / self.zoom;
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let world = pointer.map(|p| self.to_world(origin, p));
        let middle = ui.input(|i| i.pointer.middle_down());

        if resp.drag_started() && !typing {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_else(|| pointer.unwrap_or(origin));
            let w = self.to_world(origin, start);
            let under = hit(&self.scene, w, tol).map(|i| self.scene[i].clone());
            self.drag = Some(if middle || space || self.tool == Tool::Hand {
                Drag::Pan
            } else {
                match self.tool {
                    Tool::Select => match under {
                        Some(e) => {
                            if shift {
                                self.toggle(&e.id);
                            } else if !self.selected.contains(&e.id) {
                                self.selected = vec![e.id.clone()];
                            }
                            Drag::Move(Vec2::ZERO)
                        }
                        None => {
                            if !shift {
                                self.selected.clear();
                            }
                            Drag::Marquee(w)
                        }
                    },
                    // an arrow starts on an element (spec: arrows are bound to ids); elsewhere the drag pans
                    Tool::Arrow => under.filter(|e| e.kind != Kind::Arrow).map_or(Drag::Pan, |e| Drag::Arrow(e.id)),
                    _ => Drag::Create(w),
                }
            });
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            match &mut self.drag {
                Some(Drag::Pan) => self.pan += d,
                Some(Drag::Move(off)) => *off += d / self.zoom,
                _ => {}
            }
        }
        if resp.drag_stopped()
            && let Some(drag) = self.drag.take()
        {
            self.finish(drag, world, tol, me);
        }
        if resp.clicked() && !typing {
            self.click(world, tol, me, shift);
        }
        if resp.double_clicked()
            && let Some(w) = world
        {
            match hit(&self.scene, w, tol).map(|i| self.scene[i].clone()) {
                Some(e) if e.kind != Kind::Arrow => {
                    self.selected = vec![e.id.clone()];
                    self.editing = Some(Editing { id: e.id.clone(), text: e.label().to_string(), written: true });
                }
                None if self.tool == Tool::Select => self.new_text(w, me),
                _ => {}
            }
        }

        // the cursor the others see: where the pointer is over the canvas, and the selection
        let here = resp.hover_pos().map(|p| self.to_world(origin, p)).map(|w| (w.x.round(), w.y.round()));
        if (here, &self.selected) != (self.told.0, &self.told.1) {
            self.told = (here, self.selected.clone());
            self.send(Op::Cursor(here, self.selected.clone()));
        }

        self.paint(&painter, origin, p, dark, world);
        for e in &self.scene {
            if let Some(b) = bounds(e, &self.scene) {
                hits.insert(format!("canvas_el_{}", e.id), self.screen_rect(origin, b));
            }
        }
        self.edit_label(ui, origin, p, me);
        self.chrome(ui, full, p, hits);
        if self.drag.is_some() || resp.hovered() && self.tool != Tool::Select {
            ui.ctx().set_cursor_icon(match (&self.drag, self.tool) {
                (Some(Drag::Pan), _) => egui::CursorIcon::Grabbing,
                (_, Tool::Hand) => egui::CursorIcon::Grab,
                (_, Tool::Text) => egui::CursorIcon::Text,
                _ => egui::CursorIcon::Crosshair,
            });
        }
    }

    /// The canvas's keys, with the modifiers each key came with (what egui-winit and the probes both send).
    fn keys(&mut self, ui: &egui::Ui) {
        let keys: Vec<(Key, egui::Modifiers)> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        for (key, m) in keys {
            match key {
                Key::Z if m.command => self.send(if m.shift { Op::Redo } else { Op::Undo }),
                Key::Y if m.command => self.send(Op::Redo),
                Key::A if m.command => self.selected = self.scene.iter().map(|e| e.id.clone()).collect(),
                Key::Delete | Key::Backspace if !m.command && !self.selected.is_empty() => {
                    let ids = with_arrows(&self.scene, &std::mem::take(&mut self.selected));
                    self.send(Op::Delete(ids));
                }
                Key::Escape => {
                    self.selected.clear();
                    self.tool = Tool::Select;
                }
                _ if !m.command => {
                    for (tool, k) in [(Tool::Hand, Key::H), (Tool::Select, Key::V), (Tool::Rect, Key::R), (Tool::Ellipse, Key::O), (Tool::Arrow, Key::A), (Tool::Text, Key::T)] {
                        if key == k {
                            self.tool = tool;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn click(&mut self, world: Option<Pos2>, tol: f32, me: &str, shift: bool) {
        let Some(w) = world else { return };
        match self.tool {
            Tool::Select => match hit(&self.scene, w, tol) {
                Some(i) => {
                    let id = self.scene[i].id.clone();
                    if shift {
                        self.toggle(&id);
                    } else {
                        self.selected = vec![id];
                    }
                }
                None if !shift => self.selected.clear(),
                None => {}
            },
            Tool::Hand | Tool::Arrow => {}
            Tool::Text => self.new_text(w, me),
            // a click with a shape tool: one of the spec's default size, centred there
            Tool::Rect => self.create(Kind::Rect, Rect::from_center_size(w, vec2(160.0, 64.0)), me),
            Tool::Ellipse => self.create(Kind::Ellipse, Rect::from_center_size(w, vec2(144.0, 96.0)), me),
        }
    }

    /// A text where `w` is: typed in place, written once it has text.
    fn new_text(&mut self, w: Pos2, me: &str) {
        if self.scene.len() >= MAX_ELEMENTS {
            return;
        }
        let mut e = Element::new(Kind::Text, new_id(), me);
        (e.x, e.y, e.w, e.h, e.z, e.text) = (snap(w.x), snap(w.y - 10.0), 200.0, 32.0, top_z(&self.scene) + 1.0, Some(String::new()));
        self.selected = vec![e.id.clone()];
        self.editing = Some(Editing { id: e.id.clone(), text: String::new(), written: false });
        self.scene.push(e);
        self.tool = Tool::Select;
    }

    fn create(&mut self, kind: Kind, r: Rect, me: &str) {
        if self.scene.len() >= MAX_ELEMENTS {
            return;
        }
        let mut e = Element::new(kind, new_id(), me);
        (e.x, e.y) = (snap(r.min.x), snap(r.min.y));
        (e.w, e.h) = (snap(r.width()).clamp(8.0, 4000.0), snap(r.height()).clamp(8.0, 4000.0));
        e.z = top_z(&self.scene) + 1.0;
        self.selected = vec![e.id.clone()];
        self.put(vec![e], me);
        self.tool = Tool::Select;
    }

    fn finish(&mut self, drag: Drag, world: Option<Pos2>, tol: f32, me: &str) {
        let Some(end) = world else { return };
        match drag {
            Drag::Pan => {}
            Drag::Move(off) => {
                if off.length() < 0.5 {
                    return;
                }
                let moved: Vec<Element> = self
                    .scene
                    .iter()
                    .filter(|e| self.selected.contains(&e.id) && e.kind != Kind::Arrow)
                    .map(|e| Element { x: snap(e.x as f32 + off.x), y: snap(e.y as f32 + off.y), ..e.clone() })
                    .collect();
                // moved here too, so the frame before the echo doesn't jump back
                for m in &moved {
                    if let Some(e) = self.scene.iter_mut().find(|e| e.id == m.id) {
                        *e = m.clone();
                    }
                }
                self.put(moved, me);
            }
            Drag::Marquee(start) => {
                let r = Rect::from_two_pos(start, end);
                for e in self.scene.clone() {
                    if bounds(&e, &self.scene).is_some_and(|b| r.contains_rect(b)) && !self.selected.contains(&e.id) {
                        self.selected.push(e.id);
                    }
                }
            }
            Drag::Create(start) => {
                let kind = match self.tool {
                    Tool::Rect => Kind::Rect,
                    Tool::Ellipse => Kind::Ellipse,
                    Tool::Text => return self.new_text(start, me),
                    _ => return,
                };
                let r = Rect::from_two_pos(start, end);
                if r.width() < 4.0 && r.height() < 4.0 {
                    self.click(Some(start), tol, me, false);
                } else {
                    self.create(kind, r, me);
                }
            }
            Drag::Arrow(from) => {
                let to = hit(&self.scene, end, tol).map(|i| &self.scene[i]).filter(|e| e.kind != Kind::Arrow && e.id != from).map(|e| e.id.clone());
                if let Some(to) = to
                    && self.scene.len() < MAX_ELEMENTS
                {
                    let mut e = Element::new(Kind::Arrow, new_id(), me);
                    (e.from, e.to, e.z) = (Some(from), Some(to), top_z(&self.scene) + 1.0);
                    self.selected = vec![e.id.clone()];
                    self.put(vec![e], me);
                    self.tool = Tool::Select;
                }
            }
        }
    }

    fn grid(&self, painter: &egui::Painter, full: Rect, p: &Palette) {
        let step = 24.0 * self.zoom;
        if step < 8.0 {
            return;
        }
        let o = full.min + self.pan;
        let x0 = o.x + ((full.min.x - o.x) / step).ceil() * step;
        let y0 = o.y + ((full.min.y - o.y) / step).ceil() * step;
        let mut shapes = vec![];
        let mut y = y0;
        while y < full.max.y {
            let mut x = x0;
            while x < full.max.x {
                shapes.push(Shape::rect_filled(Rect::from_center_size(pos2(x, y), vec2(1.5, 1.5)), 0.0, p.border));
                x += step;
            }
            y += step;
        }
        painter.extend(shapes);
    }

    fn paint(&self, painter: &egui::Painter, origin: Pos2, p: &Palette, dark: bool, world: Option<Pos2>) {
        let z = self.zoom;
        let offset = match &self.drag {
            Some(Drag::Move(off)) => *off,
            _ => Vec2::ZERO,
        };
        // the scene as it will be once the drag lands: moved elements and the arrows bound to them follow
        let shown: Vec<Element> = self
            .scene
            .iter()
            .map(|e| {
                let mut e = e.clone();
                if offset != Vec2::ZERO && self.selected.contains(&e.id) && e.kind != Kind::Arrow {
                    e.x += offset.x as f64;
                    e.y += offset.y as f64;
                }
                e
            })
            .collect();
        let palette = claude_colors(&shown, CLAUDE.len());
        // its colour, else its Claude's, else the text colour (spec)
        let color_of = |e: &Element| match (&e.color, &e.agent) {
            (Some(c), _) => token(c, p, dark),
            (None, Some(_)) => token(CLAUDE[palette.get(&claude_key(e)).copied().unwrap_or(0) % CLAUDE.len()], p, dark),
            _ => p.foreground,
        };
        for e in &shown {
            let color = color_of(e);
            let stroke = Stroke::new((1.8 * z).max(1.0), color);
            let r = self.screen_rect(origin, e.rect());
            match e.kind {
                Kind::Rect => {
                    painter.rect(r, CornerRadius::same((12.0 * z).min(255.0) as u8), p.card, stroke, egui::StrokeKind::Middle);
                }
                Kind::Ellipse => {
                    painter.add(Shape::ellipse_filled(r.center(), r.size() / 2.0, p.card));
                    painter.add(Shape::ellipse_stroke(r.center(), r.size() / 2.0, stroke));
                }
                Kind::Arrow => {
                    if let Some((a, b)) = arrow_ends(e, &shown) {
                        let w = if self.selected.contains(&e.id) { 2.6 } else { 1.8 };
                        arrow(painter, self.to_screen(origin, a), self.to_screen(origin, b), Stroke::new((w * z).max(1.0), color), 10.0 * z);
                    }
                    continue;
                }
                Kind::Text => {}
            }
            let editing = self.editing.as_ref().is_some_and(|ed| ed.id == e.id);
            if !e.label().is_empty() && !editing {
                // a shape's label is centred in it, a text's starts at its corner; the text colour unless a text has its own
                let ink = if e.kind == Kind::Text && e.color.is_some() { color } else { p.foreground };
                let boxed = e.kind != Kind::Text;
                let wrap = if boxed { (r.width() - 16.0 * z).max(8.0) } else { f32::INFINITY };
                let mut job = egui::text::LayoutJob::simple(e.label().to_string(), FontId::proportional(e.font_size() * z), ink, wrap);
                job.halign = if boxed { egui::Align::Center } else { egui::Align::LEFT };
                let galley = painter.layout_job(job);
                let at = if boxed { pos2(r.center().x, r.center().y - galley.size().y / 2.0) } else { r.min };
                painter.galley(at, galley, ink);
            }
        }
        // the selection: a dashed outline on each, and one box around several
        let chosen: Vec<Rect> = shown
            .iter()
            .filter(|e| self.selected.contains(&e.id) && e.kind != Kind::Arrow)
            .map(|e| self.screen_rect(origin, e.rect()).expand(4.0))
            .collect();
        for r in &chosen {
            let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            painter.extend(Shape::dashed_line(&c, Stroke::new(1.2, SELECT), 4.0, 3.0));
        }
        if chosen.len() > 1
            && let Some(all) = chosen.iter().copied().reduce(|a, b| a.union(b))
        {
            painter.rect(all.expand(6.0), 0.0, SELECT.gamma_multiply(0.05), Stroke::new(1.2, SELECT), egui::StrokeKind::Middle);
        }
        // the others: an outline on what they picked, their pointer with their name
        for peer in &self.peers {
            for id in &peer.sel {
                if let Some(e) = shown.iter().find(|e| &e.id == id && e.kind != Kind::Arrow) {
                    painter.rect_stroke(self.screen_rect(origin, e.rect()).expand(6.0), 4.0, Stroke::new(1.5, peer.color), egui::StrokeKind::Middle);
                }
            }
            if let Some(at) = peer.at {
                let s = self.to_screen(origin, at);
                painter.add(Shape::convex_polygon(vec![s, s + vec2(0.0, 16.0), s + vec2(4.5, 12.0), s + vec2(11.0, 12.0)], peer.color, Stroke::new(1.0, Color32::WHITE)));
                let g = painter.layout_no_wrap(peer.name.clone(), FontId::proportional(11.0), Color32::WHITE);
                let tag = Rect::from_min_size(s + vec2(10.0, 16.0), g.size() + vec2(12.0, 6.0));
                painter.rect_filled(tag, 8.0, peer.color);
                painter.galley(tag.min + vec2(6.0, 3.0), g, Color32::WHITE);
            }
        }
        // what the drag is drawing
        if let (Some(w), Some(drag)) = (world, &self.drag) {
            let ghost = Stroke::new(1.0, SELECT);
            let to = self.to_screen(origin, w);
            match drag {
                Drag::Marquee(s) => {
                    painter.rect(Rect::from_two_pos(self.to_screen(origin, *s), to), 0.0, SELECT.gamma_multiply(0.08), ghost, egui::StrokeKind::Middle);
                }
                Drag::Create(s) => {
                    let r = Rect::from_two_pos(self.to_screen(origin, *s), to);
                    if self.tool == Tool::Ellipse {
                        painter.add(Shape::ellipse_stroke(r.center(), r.size() / 2.0, ghost));
                    } else {
                        painter.rect_stroke(r, 12.0 * z, ghost, egui::StrokeKind::Middle);
                    }
                }
                Drag::Arrow(from) => {
                    if let Some(e) = self.element(from) {
                        arrow(painter, self.to_screen(origin, edge(e, w)), to, ghost, 10.0);
                    }
                }
                _ => {}
            }
        }
    }

    /// The label being typed: a field over its element; Esc, ⌘Enter or a click elsewhere keeps it.
    fn edit_label(&mut self, ui: &mut egui::Ui, origin: Pos2, p: &Palette, me: &str) {
        let Some(Editing { id, mut text, written }) = self.editing.take() else { return };
        let Some(e) = self.element(&id).cloned() else { return };
        let r = self.screen_rect(origin, e.rect());
        let r = if e.kind == Kind::Text { Rect::from_min_size(r.min, r.size().max(vec2(200.0, 32.0) * self.zoom)) } else { r.shrink(8.0 * self.zoom) };
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                egui::TextEdit::multiline(&mut text)
                    .id(ui.id().with(("canvas_label", &id)))
                    .font(FontId::proportional(e.font_size() * self.zoom))
                    .text_color(p.foreground)
                    .frame(egui::Frame::NONE)
                    .char_limit(MAX_TEXT)
                    .horizontal_align(if e.kind == Kind::Text { egui::Align::LEFT } else { egui::Align::Center })
                    .desired_width(r.width())
                    .show(ui)
            })
            .inner;
        let resp = out.response;
        if !resp.has_focus() && !resp.lost_focus() {
            resp.request_focus();
        }
        let done = resp.lost_focus() || ui.input(|i| i.key_pressed(Key::Escape) || i.modifiers.command && i.key_pressed(Key::Enter));
        if !done {
            self.editing = Some(Editing { id, text, written });
            return;
        }
        let text = text.trim_end().to_string();
        if e.kind == Kind::Text && text.is_empty() {
            // an empty text is no element (one never written is just dropped)
            self.scene.retain(|x| x.id != id);
            if written {
                self.send(Op::Delete(with_arrows(&self.scene, &[id])));
            }
            return;
        }
        if text != e.label() || !written {
            let mut e = Element { text: Some(text.clone()), ..e };
            if e.kind == Kind::Text {
                let g = ui.painter().layout_no_wrap(text, FontId::proportional(e.font_size()), p.foreground);
                (e.w, e.h) = ((g.size().x.ceil() + 8.0).max(8.0) as f64, (g.size().y.ceil() + 8.0).max(8.0) as f64);
            }
            self.put(vec![e], me);
        }
    }

    /// The tool bar on top, zoom at the foot, the connection when it is not live.
    fn chrome(&mut self, ui: &mut egui::Ui, full: Rect, p: &Palette, hits: &mut crate::probe::Hits) {
        use crate::icons::Icon;
        let (bw, gap) = (32.0, 4.0);
        let bar_w = TOOLS.len() as f32 * (bw + gap) + gap;
        let bar = Rect::from_min_size(pos2(full.center().x - bar_w / 2.0, full.min.y + 12.0), vec2(bar_w, bw + 2.0 * gap));
        let painter = ui.painter_at(full);
        painter.rect(bar, 10.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        for (i, (tool, key, label)) in TOOLS.iter().enumerate() {
            let r = Rect::from_min_size(pos2(bar.min.x + gap + i as f32 * (bw + gap), bar.min.y + gap), vec2(bw, bw));
            let resp = ui.interact(r, ui.id().with(("canvas_tool", i)), Sense::click()).on_hover_text(format!("{} · {key}", crate::i18n::tr(label)));
            hits.insert(format!("canvas_tool_{}", key.to_lowercase()), r);
            let on = self.tool == *tool;
            if on {
                painter.rect_filled(r, 7.0, p.primary);
            } else if resp.hovered() {
                painter.rect_filled(r, 7.0, p.muted);
            }
            glyph(&painter, r, *tool, if on { p.primary_fg } else { p.foreground });
            if resp.clicked() {
                self.tool = *tool;
            }
        }
        // − 100% + ver tudo
        let foot = Rect::from_min_size(pos2(full.min.x + 12.0, full.max.y - 12.0 - 32.0), vec2(3.0 * 32.0 + 56.0, 32.0));
        painter.rect(foot, 10.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let mut x = foot.min.x;
        for (i, w) in [32.0, 56.0, 32.0, 32.0].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, foot.min.y), vec2(w, 32.0));
            x += w;
            let resp = ui.interact(r, ui.id().with(("canvas_zoom", i)), Sense::click());
            hits.insert(["canvas_zoom_out", "canvas_zoom_reset", "canvas_zoom_in", "canvas_fit"][i].into(), r);
            if resp.hovered() {
                painter.rect_filled(r.shrink(3.0), 6.0, p.muted);
            }
            if i == 1 {
                painter.text(r.center(), Align2::CENTER_CENTER, format!("{:.0}%", self.zoom * 100.0), FontId::proportional(13.0), p.foreground);
            } else {
                crate::icons::paint(&painter, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), [Icon::Minus, Icon::Minus, Icon::Plus, Icon::Expand][i], 16.0, p.foreground);
            }
            if resp.clicked() {
                let c = full.center();
                match i {
                    0 => self.zoom_at(full.min, c, 1.0 / 1.25),
                    1 => self.zoom_at(full.min, c, 1.0 / self.zoom),
                    2 => self.zoom_at(full.min, c, 1.25),
                    _ => self.fit(full.size()),
                }
            }
        }
        let status = match self.status {
            Status::Live | Status::Local => None,
            Status::Connecting => Some("Conectando…"),
            Status::Offline => Some("Sem conexão · as mudanças vão quando voltar"),
            Status::Disconnected => Some("Sem conexão"),
            Status::Denied => Some("Sem acesso ao canvas desta sala."),
        };
        if let Some(s) = status {
            painter.text(pos2(full.max.x - 12.0, full.max.y - 28.0), Align2::RIGHT_CENTER, crate::i18n::tr(s), FontId::proportional(12.0), p.muted_fg);
        }
        if self.scene.is_empty() && self.status != Status::Connecting {
            painter.text(full.center(), Align2::CENTER_CENTER, crate::i18n::tr("Desenhe aqui: caixa, círculo, seta ou texto"), FontId::proportional(14.0), p.muted_fg);
        }
    }
}

fn arrow(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, head: f32) {
    painter.line_segment([a, b], stroke);
    let d = b - a;
    if d.length() < 2.0 {
        return;
    }
    let dir = d.normalized();
    let n = vec2(-dir.y, dir.x);
    let head = head.min(d.length() / 2.0);
    painter.line_segment([b, b - dir * head + n * head * 0.5], stroke);
    painter.line_segment([b, b - dir * head - n * head * 0.5], stroke);
}

/// The tool bar's glyphs, drawn (Untitled UI has no hand or cursor in the app's set).
fn glyph(painter: &egui::Painter, r: Rect, tool: Tool, c: Color32) {
    let s = Stroke::new(1.5, c);
    let g = r.shrink(9.0);
    match tool {
        Tool::Select => {
            let o = g.left_top() + vec2(2.0, 0.0);
            let pts = vec![o, o + vec2(0.0, 13.0), o + vec2(3.5, 9.5), o + vec2(6.5, 14.0), o + vec2(8.5, 13.0), o + vec2(5.5, 8.5), o + vec2(10.0, 8.5)];
            painter.add(Shape::closed_line(pts, s));
        }
        Tool::Hand => {
            // four arrows out of the centre: move the view
            let c0 = g.center();
            for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                arrow(painter, c0, c0 + d * 7.0, s, 3.0);
            }
        }
        Tool::Rect => {
            painter.rect_stroke(g.shrink2(vec2(0.0, 2.0)), 2.0, s, egui::StrokeKind::Middle);
        }
        Tool::Ellipse => {
            painter.circle_stroke(g.center(), g.width() / 2.0, s);
        }
        Tool::Arrow => arrow(painter, g.left_bottom(), g.right_top(), s, 5.0),
        Tool::Text => {
            painter.text(g.center(), Align2::CENTER_CENTER, "T", FontId::proportional(16.0), c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_close_distinguishes_denied_terminal_and_retryable_codes() {
        for code in [4003, 4401, 4403] {
            assert_eq!(close_status(code), Status::Denied);
        }
        for code in [4400, 4402, 4499] {
            assert_eq!(close_status(code), Status::Disconnected);
        }
        for code in [1000, 1001, 1006, 1011, 1012, 4004, 4500] {
            assert_eq!(close_status(code), Status::Offline);
        }
    }

    fn el(v: Value) -> Element {
        Element::from_json(&v).unwrap()
    }

    fn rect(id: &str, x: f64, y: f64, w: f64, h: f64, z: f64) -> Element {
        el(json!({"id": id, "type": "rect", "x": x, "y": y, "w": w, "h": h, "z": z, "by": "a@x.com", "at": 1}))
    }

    #[test]
    fn spec_json_round_trips() {
        let all: Value = serde_json::from_str(include_str!("../assets/canvas-sample.json")).unwrap();
        let list = all["elements"].as_array().unwrap();
        assert_eq!(sample().len(), list.len(), "every sample element parses");
        for e in list {
            assert_eq!(&el(e.clone()).to_json(), e, "round trip of {}", e["id"]);
        }
    }

    #[test]
    fn what_the_spec_refuses_is_not_drawn() {
        let ok = json!({"id": "a", "type": "rect", "x": 1.5, "y": 2, "w": 10, "h": 10, "z": 1, "by": "a@x.com", "at": 5});
        assert!(Element::from_json(&ok).is_some());
        // unknown keys survive a write
        let mut extra = ok.clone();
        extra["future"] = json!({"k": 1});
        assert_eq!(el(extra.clone()).to_json(), extra);
        let without = |k: &str| {
            let mut v = ok.clone();
            v.as_object_mut().unwrap().remove(k);
            v
        };
        let with = |k: &str, x: Value| {
            let mut v = ok.clone();
            v[k] = x;
            v
        };
        for bad in [
            without("z"),
            without("by"),
            without("at"),
            without("w"),
            with("type", json!("freedraw")),
            with("id", json!("no spaces")),
            with("color", json!("#ff0000")),
            with("text", json!(3)),
        ] {
            assert!(Element::from_json(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn hit_testing() {
        let r = rect("r", 0.0, 0.0, 100.0, 50.0, 1.0);
        let e = el(json!({"id": "e", "type": "ellipse", "x": 200, "y": 0, "w": 100, "h": 100, "z": 2, "by": "x", "at": 1}));
        let a = el(json!({"id": "a", "type": "arrow", "x": 0, "y": 0, "w": 0, "h": 0, "from": "r", "to": "e", "z": 3, "by": "x", "at": 1}));
        let s = ordered(vec![a, e, r]);
        let id = |p: Pos2| hit(&s, p, 4.0).map(|i| s[i].id.as_str());
        assert_eq!(id(pos2(50.0, 25.0)), Some("r"));
        assert_eq!(id(pos2(250.0, 50.0)), Some("e"));
        assert_eq!(id(pos2(205.0, 5.0)), None, "the ellipse's box corner is outside it");
        assert_eq!(id(pos2(150.0, 37.0)), Some("a"), "on the arrow between them");
        assert_eq!(id(pos2(150.0, 90.0)), None);
        // z decides who is on top: the higher, whatever the id
        let s = ordered(vec![rect("zz", 0.0, 0.0, 100.0, 50.0, 1.0), rect("aa", 0.0, 0.0, 100.0, 50.0, 2.0)]);
        assert_eq!(s[hit(&s, pos2(10.0, 10.0), 0.0).unwrap()].id, "aa");
    }

    #[test]
    fn arrows_are_bound_and_follow() {
        let r = rect("r", 0.0, 0.0, 100.0, 100.0, 1.0);
        let t = el(json!({"id": "t", "type": "ellipse", "x": 300, "y": 0, "w": 100, "h": 100, "z": 1, "by": "x", "at": 1}));
        let a = el(json!({"id": "a", "type": "arrow", "x": 0, "y": 0, "w": 0, "h": 0, "from": "r", "to": "t", "z": 2, "by": "x", "at": 1}));
        let scene = vec![r.clone(), t.clone(), a.clone()];
        assert_eq!(arrow_ends(&a, &scene), Some((pos2(100.0, 50.0), pos2(300.0, 50.0))), "edge to edge");
        let moved = Element { y: 200.0, ..t };
        let (p0, p1) = arrow_ends(&a, &[r.clone(), moved, a.clone()]).unwrap();
        assert!(p1.y > 200.0 && p0.y > 50.0, "both ends follow: {p0:?} {p1:?}");
        // an end gone: not drawn; deleting an element takes its arrows along
        assert_eq!(arrow_ends(&a, &[r]), None);
        assert_eq!(with_arrows(&scene, &["t".into()]), vec!["t".to_string(), "a".to_string()]);
    }

    #[test]
    fn claude_colours_match_the_web() {
        // decocms/chat shared/canvas.ts claudeColors on these three Claudes gives [1, 2, 4] (bun, 25/12)
        let c = |id: &str, by: &str, agent: &str, at: i64| el(json!({"id": id, "type": "rect", "x": 0, "y": 0, "w": 8, "h": 8, "z": 1, "by": by, "agent": agent, "at": at}));
        let m = claude_colors(&[c("a", "gui@deco.cx", "claude", 1), c("b", "valls@deco.cx", "claude", 2), c("c", "ana@x.com", "dex", 3)], 6);
        assert_eq!((m["gui@deco.cx/claude"], m["valls@deco.cx/claude"], m["ana@x.com/dex"]), (1, 2, 4));
    }

    #[test]
    fn two_docs_converge_and_undo_is_local() {
        let (mut a, mut b) = (CanvasDoc::default(), CanvasDoc::default());
        let els = sample();
        let u = a.apply(Op::Put(els.clone()));
        assert!(b.remote(&u));
        assert_eq!(b.scene(), ordered(els.clone()));
        // b moves one; a gets it
        let m = Element { x: els[0].x + 40.0, ..els[0].clone() };
        let u = b.apply(Op::Put(vec![m.clone()]));
        assert!(a.remote(&u));
        assert_eq!(a.scene().iter().find(|e| e.id == m.id).unwrap().x, m.x);
        // a's undo takes back a's own put only: b's move of one element is b's, and stays
        let u = a.apply(Op::Undo);
        assert!(b.remote(&u));
        assert_eq!(b.scene(), vec![m.clone()], "only b's change is left");
        let u = a.apply(Op::Redo);
        assert!(b.remote(&u));
        assert_eq!(b.scene().len(), els.len());
        // b deletes; the sync handshake (step1 → step2) brings a fresh doc to the same scene
        let u = b.apply(Op::Delete(vec![els[1].id.clone()]));
        a.remote(&u);
        let mut c = CanvasDoc::default();
        let (replies, _, _) = a.receive(&c.step1());
        let (_, changed, _) = c.receive(&replies[0]);
        assert!(changed);
        assert_eq!(c.scene(), a.scene());
        assert_eq!(c.scene().len(), els.len() - 1);
    }

    #[test]
    fn cursors_go_both_ways() {
        let (mut a, mut b) = (CanvasDoc::default(), CanvasDoc::default());
        let msg = a.cursor(&json!({"name": "Ana", "color": "#ee6352"}), Some((10.0, 20.0)), &["x".into()]).unwrap();
        let (_, _, moved) = b.receive(&msg);
        assert!(moved);
        assert_eq!(b.peers(), vec![Peer { name: "Ana".into(), color: Color32::from_rgb(0xee, 0x63, 0x52), at: Some(pos2(10.0, 20.0)), sel: vec!["x".into()] }]);
        b.receive(&a.leave().unwrap());
        assert!(b.peers().is_empty(), "a cursor that left is gone");
    }

    #[test]
    fn undrawn_canvas_parks_and_reopens_the_same_doc() {
        let (tx, ops) = mpsc::channel();
        let (_evs, rx) = mpsc::channel();
        let live = Live { key: ("room".into(), "epic".into()), tx, rx, watching: true };
        let mut view = View { live: Some(live), shown: true, status: Status::Offline, ..Default::default() };
        view.finish_pass();
        assert!(matches!(ops.try_recv(), Err(TryRecvError::Empty)));

        view.send(Op::Put(vec![rect("offline", 0.0, 0.0, 40.0, 40.0, 0.0)]));
        view.finish_pass();
        view.finish_pass();
        assert!(matches!(ops.try_recv(), Ok(Op::Put(els)) if els[0].id == "offline"));
        assert!(matches!(ops.try_recv(), Ok(Op::Watch(false))));
        assert!(matches!(ops.try_recv(), Err(TryRecvError::Empty)));

        view.sync(&egui::Context::default(), "room", "epic", "ana@example.com", "Ana");
        assert!(matches!(ops.try_recv(), Ok(Op::Watch(true))));
    }

    #[test]
    fn an_empty_op_sends_nothing() {
        let mut d = CanvasDoc::default();
        assert!(d.apply(Op::Undo).is_empty());
        assert!(d.apply(Op::Delete(vec!["nope".into()])).is_empty());
    }
}
