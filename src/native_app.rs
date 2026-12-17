//! Native apps: a JSON UI spec drawn with egui, no webview. The shape is deco.chat's card
//! (`{ root, elements: { id: { type, props, children } } }`, names from chat/shared/card.ts) plus
//! a few json-render ideas:
//! - `state` (initial JSON); props may be `{"$state":"/ptr"}`, `{"$item":"field"}` (inside a List),
//!   `{"$count":"/ptr","where":…}`; strings may hold `${/ptr}` or `${item.field}` templates.
//! - `visible` on any element: truthy check of a value, `{"eq":[a,b]}`, `{"not":c}`, `{"$cond":c}`.
//! - inputs Select/TextInput/Toggle write to `bind`; List repeats its children per item (`as`).
//! - Table also takes `rows: {"$state"}` + `columns: [{header, field, width?, format?}]` and a
//!   declarative `where: [{field, gt|eq|contains, when?}]` (chosen over List+visible: one element,
//!   and the same `where` serves `$count`).
//! - Button `action`: `{"setState":{ptr: v}}` | `{"callTool":{name,args,into,pick}}` | `{"reply":"…"}`.
//! - `onOpen`: the id of a Button whose action runs once when the app opens.
//! - `state: {"$file": "data/<name>.json", …}`: the initial state comes from that room file (docs/card-charts.md).
//! - Charts: LineChart, AreaChart, BarChart, Stat, Sparkline (src/chart.rs).
//! - `$state` pointers may hold `${/ptr}` templates (a file's precomputed views); Segmented, Card `aside`, Text `warn`,
//!   Table columns with `align`/`sub`/`format` and `children` tree rows (docs/card-charts.md §3).

use crate::chart::{self, Chart, Kind};
use crate::ds::button::{Button as DsButton, Size, Variant};
use crate::ds::input::Input;
use crate::ds::radius;
use crate::icons::Icon;
use crate::md::{CELL_MIN, CELL_WORD_MAX, column_widths, longest_word, semibold};
use crate::theme::Palette;
use crate::ds::tooltip::{DsTooltip, Tip};
use egui::{Align, Color32, Frame, Layout, Margin, RichText, Stroke, Ui, vec2};
use serde_json::{Value, json};

/// ponytail: built-in specs only; specs from rooms need a load path and per-app tool grants.
const BUILTIN: [(&str, &str); 1] = [("rooms-news", include_str!("../apps/rooms-news.json"))];
/// Read-only tools a spec may call.
const TOOLS: [&str; 3] = ["inbox", "read_room", "search"];
/// Same caps as the web's card: 8 levels, 50 table rows.
const MAX_DEPTH: u8 = 8;
const MAX_ROWS: usize = 50;
/// A `$file` state is a JSON object of at most this many bytes.
pub const MAX_FILE: usize = 256 * 1024;

pub struct Call {
    el: String,
    pub name: String,
    pub args: Value,
    into: String,
    pick: String,
}

pub struct NativeApp {
    pub title: String,
    /// This app's own number: two cards with the same spec don't share a field's focus or an open menu.
    uid: u64,
    spec: Value,
    state: Value,
    /// The first callTool or the `$file` came back (the screenshot hook waits for it).
    pub loaded: bool,
    /// `state.$file`: the room file and where its load is.
    file: Option<(String, FileStatus)>,
}

#[derive(Clone, Debug, PartialEq)]
enum FileStatus {
    Loading,
    Failed(String),
    /// The file's own `updated_at`, if it has one.
    Ready(Option<String>),
}

/// A doc's ```card block (web DocumentCard → shared/card.ts cardOf): the `{root, elements}` spec, its root a Card.
/// Also one component given flat, `{"type":"table","title":…,"columns":[…],"rows":[[…]]}`, as a Card with that title
/// around it (the web's cardOf refuses this form and shows the code). None: not a card, draw the code.
pub fn doc_card(src: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(src).ok()?;
    if let (Some(root), true) = (v["root"].as_str(), v["elements"].is_object()) {
        return (v["elements"][root]["type"] == "Card").then_some(v);
    }
    const TYPES: [&str; 19] = [
        "Section", "Text", "Fields", "Field", "Table", "Divider", "Actions", "LinkButton", "Select", "TextInput", "Toggle",
        "Segmented", "List", "Stat", "Sparkline", "LineChart", "AreaChart", "BarChart", "Image",
    ];
    let key = |s: &str| s.replace(['_', '-', ' '], "").to_lowercase();
    let want = key(v["type"].as_str()?);
    let ty = TYPES.iter().find(|t| key(t) == want)?;
    let mut props = v.as_object()?.clone();
    props.remove("type");
    let title = props.remove("title").unwrap_or_default();
    Some(json!({"root": "c", "elements": {
        "c": {"type": "Card", "props": {"title": title}, "children": ["b"]},
        "b": {"type": ty, "props": props, "children": []},
    }}))
}

/// `data/<name>.json`, `<name>` = `[\w.-]{1,60}` (the room app name rule).
pub fn valid_file(f: &str) -> bool {
    f.strip_prefix("data/").and_then(|r| r.strip_suffix(".json")).is_some_and(crate::apps::valid_name)
}

/// "agora", "há 5 min", "há 2 h", "há 3 dias".
fn ago(iso: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(iso).ok()?;
    let s = (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds().max(0);
    Some(match s {
        ..60 => "agora".into(),
        ..3600 => format!("há {} min", s / 60),
        ..86400 => format!("há {} h", s / 3600),
        _ => format!("há {} dias", s / 86400),
    })
}

static UID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Scope<'a> {
    /// The app's `uid`, and its root card's title (a table in full screen is titled with it).
    app: u64,
    title: &'a str,
    state: &'a Value,
    item: Option<(&'a str, &'a Value)>,
    /// Drawn as a message card (web CardView), not as an app.
    card: Option<CardCx<'a>>,
}

/// A message card's answer state: its buttons are your reply while it is `actionable`; `picked` is the answer given.
#[derive(Clone, Copy)]
pub struct CardCx<'a> {
    pub actionable: bool,
    pub picked: Option<&'a str>,
}

#[derive(Default)]
struct Out {
    writes: Vec<(String, Value)>,
    clicks: Vec<(String, Value)>,
    card: CardOut,
}

/// What a message card asks of the room: a reply to post, a place to go (a LinkButton's `#…` url), and where its
/// first answer button is (the bench's probe target).
#[derive(Default)]
pub struct CardOut {
    pub answer: Option<String>,
    pub link: Option<String>,
    pub answer_rect: Option<egui::Rect>,
    /// The last setState button drawn (the bench's `card_set_state` target).
    pub set_rect: Option<egui::Rect>,
    /// The last Select and the last "Abrir em tela cheia" drawn (probe targets).
    pub select_rect: Option<egui::Rect>,
    pub full_rect: Option<egui::Rect>,
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}

pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// `field` of an item: a key, or a JSON pointer when it starts with `/`; "" is the item itself.
fn field(it: &Value, f: &str) -> Value {
    if f.is_empty() {
        return it.clone();
    }
    let v = if f.starts_with('/') { it.pointer(f) } else { it.get(f) };
    v.cloned().unwrap_or(Value::Null)
}

/// Writes `v` at a JSON pointer, creating objects on the way.
/// ponytail: object keys only (no array indexes, no ~0/~1 escapes).
fn set(root: &mut Value, ptr: &str, v: Value) {
    let mut cur = root;
    for k in ptr.split('/').skip(1) {
        if !cur.is_object() {
            *cur = json!({});
        }
        cur = cur.as_object_mut().unwrap().entry(k).or_insert(Value::Null);
    }
    *cur = v;
}

impl Scope<'_> {
    /// The egui id of this app's element `el` (a field's focus, an open menu).
    fn id(&self, el: &str) -> egui::Id {
        egui::Id::new(("native", self.app, el))
    }

    fn template(&self, s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("${") {
            let Some(j) = rest[i..].find('}') else { break };
            out.push_str(&rest[..i]);
            let key = &rest[i + 2..i + j];
            let v = match self.item {
                _ if key.starts_with('/') => self.state.pointer(key).cloned().unwrap_or(Value::Null),
                Some((name, it)) if key == name => it.clone(),
                Some((name, it)) => key.strip_prefix(name).and_then(|k| k.strip_prefix('.')).map_or(Value::Null, |k| field(it, k)),
                None => Value::Null,
            };
            out.push_str(&text(&v));
            rest = &rest[i + j + 1..];
        }
        out + rest
    }

    // ponytail: resolves (and clones) the props every frame; fine for ~100 elements and 50 rows.
    fn resolve(&self, v: &Value) -> Value {
        match v {
            Value::String(s) if s.contains("${") => Value::String(self.template(s)),
            Value::Object(o) => {
                if let Some(p) = o.get("$state").and_then(Value::as_str) {
                    // a pointer may hold templates: {"$state": "/periods/${/period}/daily"}
                    let p = if p.contains("${") { self.template(p) } else { p.to_string() };
                    return self.state.pointer(&p).cloned().unwrap_or(Value::Null);
                }
                if let Some(f) = o.get("$item").and_then(Value::as_str) {
                    return self.item.map_or(Value::Null, |(_, it)| field(it, f));
                }
                if let Some(src) = o.get("$count") {
                    let n = self.list(src).iter().filter(|it| self.matches(o.get("where"), it)).count();
                    return json!(n);
                }
                Value::Object(o.iter().map(|(k, v)| (k.clone(), self.resolve(v))).collect())
            }
            Value::Array(a) => Value::Array(a.iter().map(|v| self.resolve(v)).collect()),
            v => v.clone(),
        }
    }

    /// `"/ptr"` or any binding that resolves to an array.
    fn list(&self, src: &Value) -> Vec<Value> {
        let v = match src.as_str() {
            Some(p) if p.starts_with('/') => self.state.pointer(p).cloned().unwrap_or(Value::Null),
            _ => self.resolve(src),
        };
        v.as_array().cloned().unwrap_or_default()
    }

    fn cond(&self, c: &Value) -> bool {
        if let Some(o) = c.as_object() {
            if let Some(x) = o.get("$cond") {
                return self.cond(x);
            }
            if let Some(x) = o.get("not") {
                return !self.cond(x);
            }
            if let Some([a, b]) = o.get("eq").and_then(Value::as_array).map(Vec::as_slice) {
                return self.resolve(a) == self.resolve(b);
            }
        }
        truthy(&self.resolve(c))
    }

    /// `where`: one rule or a list (all must hold). A rule whose `when` is false is skipped.
    fn matches(&self, rules: Option<&Value>, it: &Value) -> bool {
        let rule = |r: &Value| {
            if r.get("when").is_some_and(|w| !self.cond(w)) {
                return true;
            }
            let v = field(it, r["field"].as_str().unwrap_or(""));
            if let Some(g) = r.get("gt") {
                return v.as_f64().zip(self.resolve(g).as_f64()).is_some_and(|(a, b)| a > b);
            }
            if let Some(e) = r.get("eq") {
                return v == self.resolve(e);
            }
            if let Some(c) = r.get("contains") {
                return text(&v).to_lowercase().contains(&text(&self.resolve(c)).to_lowercase());
            }
            true
        };
        match rules {
            None => true,
            Some(Value::Array(a)) => a.iter().all(rule),
            Some(r) => rule(r),
        }
    }
}

impl NativeApp {
    /// A built-in app by name, plus the tool calls its `onOpen` started.
    pub fn open(name: &str) -> Option<(Self, Vec<Call>)> {
        let (_, src) = BUILTIN.iter().find(|(n, _)| *n == name)?;
        Some(Self::from_spec(name, serde_json::from_str(src).ok()?))
    }

    /// An app from its spec (built in, or a room's `apps/<name>.json`).
    pub fn from_spec(name: &str, spec: Value) -> (Self, Vec<Call>) {
        let mut state = spec.get("state").cloned().filter(Value::is_object).unwrap_or(json!({}));
        let file = state.as_object_mut().and_then(|o| o.remove("$file")).map(|f| {
            let f = text(&f);
            let st = if valid_file(&f) { FileStatus::Loading } else { FileStatus::Failed("o nome precisa ser data/<nome>.json".into()) };
            (f, st)
        });
        let mut app = NativeApp {
            title: spec["title"].as_str().unwrap_or(name).to_string(),
            uid: UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            state,
            spec,
            loaded: false,
            file,
        };
        let calls = match app.spec["onOpen"].as_str().map(String::from) {
            Some(id) => {
                let action = app.scope().resolve(&app.spec["elements"][&id]["props"]["action"]);
                app.run(&id, &action).into_iter().collect()
            }
            None => vec![],
        };
        (app, calls)
    }

    /// A message card as the server stores it: an element's `dyn` (its props as given, with bindings) is what draws,
    /// else its normalized props (shared/card.ts cardOf). No `onOpen`: cards never call tools.
    pub fn from_card(card: &Value) -> Self {
        let mut spec = card.clone();
        spec["onOpen"] = Value::Null;
        for el in spec["elements"].as_object_mut().into_iter().flat_map(|o| o.values_mut()) {
            if let Some(d) = el.get("dyn").filter(|d| d.is_object()).cloned() {
                el["props"] = d;
            }
        }
        Self::from_spec("card", spec).0
    }

    /// This viewer's state (inputs and setState write here).
    pub fn state(&self) -> &Value {
        &self.state
    }

    /// The room file to read for `$file`, while it is not read yet.
    pub fn file_request(&self) -> Option<&str> {
        self.file.as_ref().filter(|(_, s)| *s == FileStatus::Loading).map(|(f, _)| f.as_str())
    }

    /// The `$file` text came back: its keys replace the inline state's (shallow).
    pub fn file_loaded(&mut self, r: Result<String, String>) {
        let parsed = r.and_then(|t| {
            if t.len() > MAX_FILE {
                return Err(format!("maior que {} KB", MAX_FILE / 1024));
            }
            match serde_json::from_str::<Value>(&t) {
                Ok(Value::Object(o)) => Ok(o),
                Ok(_) => Err("não é um objeto JSON".into()),
                Err(e) => Err(format!("JSON inválido ({e})")),
            }
        });
        let status = match parsed {
            Ok(o) => {
                let at = o.get("updated_at").and_then(Value::as_str).map(String::from);
                if let Some(st) = self.state.as_object_mut() {
                    st.extend(o);
                }
                FileStatus::Ready(at)
            }
            Err(e) => FileStatus::Failed(e),
        };
        if let Some(f) = self.file.as_mut() {
            f.1 = status;
        }
        self.loaded = true;
    }

    fn scope(&self) -> Scope<'_> {
        Scope { app: self.uid, title: "", state: &self.state, item: None, card: None }
    }

    fn run(&mut self, el: &str, action: &Value) -> Option<Call> {
        if let Some(m) = action["setState"].as_object() {
            for (k, v) in m {
                set(&mut self.state, k, v.clone());
            }
        }
        if let Some(r) = action["reply"].as_str() {
            eprintln!("native app reply (not sent in this demo): {r}");
        }
        let t = &action["callTool"];
        let name = t["name"].as_str()?;
        if !TOOLS.contains(&name) {
            set(&mut self.state, "/_error", json!(format!("ferramenta não permitida: {name}")));
            return None;
        }
        set(&mut self.state, &format!("/_busy/{el}"), json!(true));
        Some(Call {
            el: el.to_string(),
            name: name.to_string(),
            args: if t["args"].is_object() { t["args"].clone() } else { json!({}) },
            into: t["into"].as_str().unwrap_or("/result").to_string(),
            pick: t["pick"].as_str().unwrap_or("").to_string(),
        })
    }

    pub fn finish(&mut self, c: Call, r: Result<Value, String>) {
        set(&mut self.state, &format!("/_busy/{}", c.el), json!(false));
        match r {
            Ok(v) => {
                set(&mut self.state, &c.into, if c.pick.is_empty() { v } else { field(&v, &c.pick) });
                set(&mut self.state, "/_error", Value::Null);
            }
            Err(e) => set(&mut self.state, "/_error", json!(e)),
        }
        self.loaded = true;
    }

    /// Draws the app; state changes land now and show on the next frame. Returns tool calls to send.
    pub fn ui(&mut self, ui: &mut Ui, p: &Palette) -> Vec<Call> {
        self.show(ui, p, None).0
    }

    /// Draws a message card: setState runs here, in this viewer's copy; reply buttons and `#…` links come back.
    pub fn card_ui(&mut self, ui: &mut Ui, p: &Palette, cx: CardCx) -> CardOut {
        self.show(ui, p, Some(cx)).1
    }

    fn show(&mut self, ui: &mut Ui, p: &Palette, cx: Option<CardCx>) -> (Vec<Call>, CardOut) {
        let mut out = Out::default();
        let root = self.spec["root"].as_str().unwrap_or("");
        let sc = Scope { card: cx, ..self.scope() };
        let title = text(&sc.resolve(&self.spec["elements"][root]["props"]["title"]));
        let sc = Scope { title: &title, ..sc };
        ui.scope(|ui| {
            ui.spacing_mut().button_padding = vec2(12.0, 6.0);
            draw(ui, &self.spec["elements"], root, sc, p, 0, &mut out)
        });
        if let Some((f, st)) = &self.file {
            let line = match st {
                FileStatus::Loading => format!("Carregando {f}…"),
                FileStatus::Failed(e) => format!("Não consegui ler {f}: {e}"),
                FileStatus::Ready(Some(at)) => ago(at).map_or(f.clone(), |a| format!("Atualizado {a} · {f}")),
                FileStatus::Ready(None) => f.clone(),
            };
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(line).size(11.0).color(p.subtle_fg)).truncate());
        }
        let changed = !out.writes.is_empty() || !out.clicks.is_empty();
        for (k, v) in out.writes {
            set(&mut self.state, &k, v);
        }
        // a card runs setState only (web CardView): no tool calls from a message
        let card = cx.is_some();
        let calls = out.clicks.into_iter().filter(|(_, a)| !card || a.get("callTool").is_none()).filter_map(|(el, a)| self.run(&el, &a)).collect();
        if changed {
            ui.ctx().request_repaint();
        }
        (calls, out.card)
    }
}

fn children(ui: &mut Ui, els: &Value, el: &Value, sc: Scope, p: &Palette, depth: u8, out: &mut Out) {
    for k in el["children"].as_array().into_iter().flatten() {
        if let Some(id) = k.as_str() {
            draw(ui, els, id, sc, p, depth + 1, out);
        }
    }
}

fn label(ui: &mut Ui, t: &str, p: &Palette) {
    if !t.is_empty() {
        ui.label(RichText::new(t).size(12.0).color(p.muted_fg));
    }
}

/// A form field (web CardView): its Label (14 px, 500), 6 px, and the control.
fn field_label(ui: &mut Ui, title: &str) {
    if !title.is_empty() {
        crate::ds::input::label_gap(ui, title, 6.0);
    }
}

fn draw(ui: &mut Ui, els: &Value, id: &str, sc: Scope, p: &Palette, depth: u8, out: &mut Out) {
    let el = &els[id];
    if depth > MAX_DEPTH || el.is_null() || el.get("visible").is_some_and(|v| !sc.cond(v)) {
        return;
    }
    let props = sc.resolve(&el["props"]);
    let s = |k: &str| text(&props[k]);
    match el["type"].as_str().unwrap_or("") {
        "Card" => {
            // web CardView: the title, the content, then each Actions in a muted footer band of its own
            let kids: Vec<&str> = el["children"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let (foot, body): (Vec<&str>, Vec<&str>) = kids.iter().partition(|k| els[**k]["type"] == "Actions");
            let has_head = !s("title").is_empty() || !s("subtitle").is_empty() || props["aside"].is_string();
            Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::XL).show(ui, |ui| {
                // a message card is at most 36rem wide (web max-w-[36rem])
                let w = if sc.card.is_some() { ui.available_width().min(574.0) } else { ui.available_width() };
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 0.0;
                if has_head {
                    Frame::new().inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 4 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let head = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if !s("title").is_empty() {
                                ui.add(egui::Label::new(RichText::new(s("title")).font(semibold(15.0))).wrap());
                            }
                            label(ui, &s("subtitle"), p);
                        };
                        // `aside`: an element id drawn at the right of the title (a Segmented, a Button)
                        match props["aside"].as_str() {
                            Some(a) => {
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    draw(ui, els, a, sc, p, depth + 1, out);
                                    ui.with_layout(Layout::top_down(Align::Min), head);
                                });
                            }
                            None => {
                                ui.vertical(head);
                            }
                        }
                    });
                }
                if !body.is_empty() {
                    let top = if has_head { 8 } else { 16 };
                    Frame::new().inner_margin(Margin { left: 16, right: 16, top, bottom: 16 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 12.0;
                        for k in &body {
                            draw(ui, els, k, sc, p, depth + 1, out);
                        }
                    });
                }
                for (i, k) in foot.iter().enumerate() {
                    let round = if i + 1 == foot.len() { 13 } else { 0 };
                    let band = Frame::new()
                        .fill(p.muted.gamma_multiply(0.4))
                        .corner_radius(egui::CornerRadius { nw: 0, ne: 0, sw: round, se: round })
                        .inner_margin(Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            draw(ui, els, k, sc, p, depth + 1, out);
                        })
                        .response
                        .rect;
                    ui.painter().hline(band.x_range(), band.top(), Stroke::new(1.0, p.border));
                }
            });
        }
        "Section" => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if !s("title").is_empty() {
                    ui.add(egui::Label::new(RichText::new(s("title")).font(semibold(14.0))).wrap());
                }
                children(ui, els, el, sc, p, depth, out);
            });
        }
        "Text" => {
            let t = props.get("content").or(props.get("text")).map(text).unwrap_or_default();
            let rt = RichText::new(t);
            ui.add(egui::Label::new(match props["style"].as_str() {
                Some("bold") => rt.font(semibold(14.0)),
                Some("muted") => rt.color(p.muted_fg),
                Some("warn") => rt.size(12.0).color(p.bad),
                Some("code") => rt.monospace().size(12.0),
                _ => rt,
            }).wrap());
        }
        "Fields" => {
            let kids: Vec<&str> = el["children"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if kids.iter().any(|k| els[*k]["type"] == "Stat") {
                // Stat tiles: equal columns, as many as fit at ~150 pt
                let cols = ((ui.available_width() / 150.0) as usize).clamp(1, 4).min(kids.len());
                ui.spacing_mut().item_spacing.y = 8.0;
                // The tiles of a row share one height: last frame's tallest content.
                for (ri, row) in kids.chunks(cols).enumerate() {
                    let key = ui.id().with((id, ri));
                    let h = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
                    let mut tallest = 0f32;
                    ui.columns(cols, |cs| {
                        for (c, k) in cs.iter_mut().zip(row) {
                            c.data_mut(|d| d.insert_temp(chart::STAT_MIN.into(), h));
                            draw(c, els, k, sc, p, depth + 1, out);
                            tallest = tallest.max(c.data_mut(|d| d.remove_temp::<f32>(chart::STAT_H.into())).unwrap_or(0.0));
                        }
                    });
                    ui.data_mut(|d| d.insert_temp(key, tallest));
                    if tallest != h {
                        ui.ctx().request_repaint();
                    }
                }
            } else {
                // web: a grid of two equal columns (one for a single Field), gap 24 × 12; text wraps in its column
                let cols = kids.len().clamp(1, 2);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = vec2(24.0, 12.0);
                    for row in kids.chunks(cols) {
                        ui.columns(cols, |cs| {
                            for (c, k) in cs.iter_mut().zip(row) {
                                draw(c, els, k, sc, p, depth + 1, out);
                            }
                        });
                    }
                });
            }
        }
        "Field" => {
            // web: label (xs, muted) over the value (wraps), a delta badge, the trend under it
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                if !s("label").is_empty() {
                    ui.add(egui::Label::new(RichText::new(s("label")).font(semibold(12.0)).color(p.muted_fg)).wrap());
                }
                let delta = s("delta");
                if delta.is_empty() {
                    ui.add(egui::Label::new(RichText::new(s("value")).size(14.0).line_height(Some(20.0))).wrap());
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::Label::new(RichText::new(s("value")).size(14.0).line_height(Some(20.0))).wrap());
                        let d = delta.trim_start();
                        let col = if d.is_empty() || d.starts_with(['0', '±', '=']) {
                            p.muted_fg
                        } else if d.starts_with(['-', '−', '↓']) == (props["good"] == "down") {
                            p.good
                        } else {
                            p.bad
                        };
                        Frame::new().fill(col.gamma_multiply(0.12)).corner_radius(radius::SM).inner_margin(Margin::symmetric(6, 1)).show(ui, |ui| {
                            ui.label(RichText::new(&delta).font(semibold(12.0)).color(col));
                        });
                    });
                }
                if !s("trend").is_empty() {
                    ui.add(egui::Label::new(RichText::new(s("trend")).size(12.0).color(p.muted_fg)).wrap());
                }
            });
        }
        "Table" => table(ui, &props, sc, p, out),
        "Divider" => {
            ui.separator();
        }
        "Actions" => {
            // web: flex-wrap, gap 8, the message's pills (DsButton::in_message)
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                children(ui, els, el, sc, p, depth, out)
            });
        }
        "Button" if sc.card.is_some() => card_button(ui, id, &props, sc.card.unwrap(), p, out),
        "Button" => {
            let busy = truthy(&sc.state.pointer(&format!("/_busy/{id}")).cloned().unwrap_or_default());
            ui.horizontal(|ui| {
                if ui.add(pill(&s("label"), &props).enabled(!busy)).clicked() {
                    out.clicks.push((id.to_string(), props["action"].clone()));
                }
                if busy {
                    ui.add(egui::Spinner::new().size(16.0).color(p.muted_fg));
                }
            });
        }
        "LinkButton" => {
            // web: the message's pill; http(s) opens the browser (↗), a room place (`#e…`, `#app:room/…`) goes there (→)
            let url = s("url");
            let web = url.starts_with("https://") || url.starts_with("http://");
            let room_place = url.starts_with('#') && sc.card.is_some();
            if web || room_place {
                let b = pill(&s("label"), &props).trailing(if web { Icon::LinkExternal } else { Icon::ArrowRight });
                if ui.add(b).ds_tooltip(&url).clicked() {
                    if web {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                    } else {
                        out.card.link = Some(url);
                    }
                }
            }
        }
        "Select" => {
            let bind = s("bind");
            let cur = sc.state.pointer(&bind).cloned().unwrap_or_default();
            let opts = props["options"].as_array().cloned().unwrap_or_default();
            let shown = opts.iter().find(|o| o["value"] == cur).map_or(text(&cur), |o| text(&o["label"]));
            let labels: Vec<String> = opts.iter().map(|o| text(&o["label"])).collect();
            let at = opts.iter().position(|o| o["value"] == cur);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                field_label(ui, &s("label"));
                let at_rect = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), crate::ds::input::Size::Sm.height()));
                out.card.select_rect = Some(at_rect);
                if let Some(i) = crate::ds::select::select(ui, sc.id(id), &shown, &labels, at) {
                    out.writes.push((bind, opts[i]["value"].clone()));
                }
            });
        }
        "TextInput" => {
            let bind = s("bind");
            let mut v = text(&sc.state.pointer(&bind).cloned().unwrap_or_default());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                field_label(ui, &s("label"));
                let r = Input::new(&mut v).size(crate::ds::input::Size::Sm).id(sc.id(id)).hint(s("placeholder")).show(ui);
                if r.response.changed() {
                    out.writes.push((bind, json!(v)));
                }
            });
        }
        "Toggle" => {
            let bind = s("bind");
            let mut on = truthy(&sc.state.pointer(&bind).cloned().unwrap_or_default());
            if crate::ds::switch::switch(ui, &mut on, &s("label")).changed() {
                out.writes.push((bind, json!(on)));
            }
        }
        "Segmented" => {
            // a row of pills, one per option; the chosen one is filled (the HTML apps' 7d/14d/30d)
            let bind = s("bind");
            let cur = sc.state.pointer(&bind).cloned().unwrap_or_default();
            let mut opts: Vec<&Value> = props["options"].as_array().into_iter().flatten().collect();
            // `horizontal` runs right to left inside a right-to-left parent (a Card's aside)
            if ui.layout().prefer_right_to_left() {
                opts.reverse();
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = vec2(11.0, 3.0);
                for o in opts {
                    let on = o["value"] == cur;
                    let (fill, fg, line) = if on { (p.foreground, p.card, p.foreground) } else { (Color32::TRANSPARENT, p.foreground, p.border) };
                    let b = egui::Button::new(RichText::new(text(&o["label"])).size(12.5).color(fg)).fill(fill).stroke(Stroke::new(1.0, line)).corner_radius(radius::BUTTON);
                    if ui.add(b).clicked() && !on {
                        out.writes.push((bind.clone(), o["value"].clone()));
                    }
                }
            });
        }
        "List" => {
            let items = props["items"].as_array().cloned().unwrap_or_default();
            let name = props["as"].as_str().unwrap_or("item");
            for it in items.iter().take(MAX_ROWS) {
                children(ui, els, el, Scope { item: Some((name, it)), ..sc }, p, depth, out);
            }
        }
        t @ ("LineChart" | "AreaChart" | "BarChart") => {
            let kind = match t { "LineChart" => Kind::Line, "AreaChart" => Kind::Area, _ => Kind::Bar };
            match Chart::parse(kind, &props) {
                Ok(c) => chart::draw(ui, &c, p),
                Err(e) => label(ui, &format!("{t}: {e}"), p),
            }
        }
        "Stat" => chart::stat(ui, &chart::Stat::parse(&props), p),
        "Sparkline" => {
            let f = s("field");
            // `values`: a stored card's normalized numbers; else `data` rows and their `field`
            let src = props["values"].as_array().or(props["data"].as_array());
            let vals: Vec<Option<f64>> = src.into_iter().flatten().take(366).map(|v| field(v, &f).as_f64()).collect();
            chart::sparkline(ui, &vals, props["height"].as_f64().map_or(32.0, |h| h.clamp(24.0, 80.0) as f32), p);
        }
        "Chart" | "Image" => label(ui, &format!("({} ainda não desenhado no app nativo)", el["type"].as_str().unwrap_or("")), p),
        _ => children(ui, els, el, sc, p, depth, out),
    }
}

/// A Button/LinkButton as the message's pill (web chat-interactive/pill.ts): its `style` primary or danger, else the
/// DS outline (secondary).
fn pill(label: &str, props: &Value) -> DsButton {
    DsButton::in_message(label).variant(match props["style"].as_str() {
        Some("primary") => Variant::Default,
        Some("danger") => Variant::Destructive,
        _ => Variant::Outline,
    })
}

/// A message card's Button (web CardView): `setState` runs in this viewer's card; `callTool` is shown but off (the web
/// runs no tools from messages); else its `reply`, `value` or label is your answer while the card waits for one, and
/// once answered the picked one shows ✓.
fn card_button(ui: &mut Ui, id: &str, props: &Value, cx: CardCx, p: &Palette, out: &mut Out) {
    let label = text(&props["label"]);
    let action = &props["action"];
    if action.is_object() && action.get("reply").is_none() {
        let tool = action.get("callTool").is_some();
        let r = ui.add(pill(&label, props).enabled(!tool));
        if tool {
            r.ds_tip(Tip::new(crate::i18n::tr("Ferramentas ainda não rodam no app")).disabled());
        } else {
            out.card.set_rect = Some(r.rect);
            if r.clicked() {
                out.clicks.push((id.to_string(), action.clone()));
            }
        }
        return;
    }
    let value = [text(&action["reply"]), text(&props["value"]), label.clone()].into_iter().find(|v| !v.is_empty()).unwrap_or_default();
    if cx.actionable {
        let r = ui.add(pill(&label, props));
        out.card.answer_rect.get_or_insert(r.rect);
        if r.clicked() {
            out.card.answer = Some(value);
        }
    } else {
        // answered (or not yours to answer): the same pill, no longer a button; the picked one filled with ✓ (the
        // choices' look), the others muted
        ui.add(answered_pill(label, cx.picked == Some(value.as_str()), p));
    }
}

/// A message's pill once its question is answered (web quietPill): the picked one filled with ✓, the others muted.
pub fn answered_pill(label: impl Into<String>, picked: bool, p: &Palette) -> DsButton {
    let b = DsButton::in_message(label).passive(true);
    if picked { b.variant(Variant::Default).leading(Icon::Check) } else { b.color(p.muted_fg) }
}

#[derive(Clone)]
struct Cell {
    text: String,
    sub: String,
    color: Option<Color32>,
    italic: bool,
}

/// One cell of a `columns` table: `format` (datetime, number, compact, percent, currency, delta) applies to numbers;
/// text shows as is (muted and italic in a number column: "sem base"). `delta` is signed and coloured by `good`.
fn cell(r: &Value, c: &Value, p: &Palette) -> Cell {
    let v = field(r, c["field"].as_str().unwrap_or(""));
    let sub = c["sub"].as_str().map(|f| text(&field(r, f))).unwrap_or_default();
    let f = c["format"].as_str().unwrap_or("");
    let (text, color, italic) = match (f, v.as_f64()) {
        ("datetime", _) => (crate::local_time(&text(&v)).map_or(text(&v), |t| t.format("%d/%m %H:%M").to_string()), None, false),
        ("delta", Some(d)) => {
            let good = (d > 0.0) != (c["good"] == "down");
            (chart::fmt_delta(d), (d != 0.0).then_some(if good { p.good } else { p.bad }), false)
        }
        ("number" | "compact" | "percent" | "currency", Some(x)) => (chart::fmt(x, chart::Fmt::of(c)), None, false),
        (_, None) if v.is_null() => (String::new(), None, false),
        ("", _) => (text(&v), None, false),
        _ => (text(&v), Some(p.muted_fg), true),
    };
    Cell { text, sub, color, italic }
}

/// A card's table as it is drawn, kept for "Abrir em tela cheia".
#[derive(Clone)]
struct CardTable {
    title: String,
    heads: Vec<String>,
    rows: Vec<Vec<Cell>>,
}

fn full_table_id() -> egui::Id {
    egui::Id::new("card_table_full")
}

/// A message card's table (web CardTable): "Abrir em tela cheia" 8 px over the table. Returns the button's rect.
fn card_table(ui: &mut Ui, t: CardTable, p: &Palette) -> egui::Rect {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let b = DsButton::new(crate::i18n::tr("Abrir em tela cheia")).variant(Variant::Outline).size(Size::Sm).leading(Icon::Expand);
        let r = ui.add(b);
        if r.clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(full_table_id(), std::sync::Arc::new(t.clone())));
        }
        bordered_table(ui, &t, p);
        r.rect
    })
    .inner
}

/// The table opened with "Abrir em tela cheia": the window less 8 px, titled with its card's title. Drawn with the
/// app's overlays, so a message that scrolls away under it doesn't take it along.
pub fn full_table(ctx: &egui::Context, p: &Palette) {
    let Some(t) = ctx.data(|d| d.get_temp::<std::sync::Arc<CardTable>>(full_table_id())) else { return };
    let title = if t.title.is_empty() { crate::i18n::tr("Tabela").to_string() } else { t.title.clone() };
    let d = crate::ds::dialog::Dialog::new("card_table_dialog").title(title).fill(8.0).show(ctx, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| bordered_table(ui, &t, p));
    });
    if d.close {
        ctx.data_mut(|d| d.remove::<std::sync::Arc<CardTable>>(full_table_id()));
    }
}

/// `border-collapse text-sm`: cells `border px-3 py-2 align-top` on 20 px lines, so a one-line row takes 37 px with its
/// share of the lines; the header row muted and semibold. Columns sized as a browser does (md::column_widths); a table
/// whose words don't fit scrolls sideways.
fn bordered_table(ui: &mut Ui, t: &CardTable, p: &Palette) {
    let n = t.heads.len().max(t.rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let (pad_x, pad_y, lh): (f32, f32, f32) = (12.5, 8.5, 20.0);
    let avail = ui.available_width() - 1.0;
    let job = |text: &str, head: bool, color: Option<Color32>, wrap: f32| {
        let font_id = if head { semibold(14.0) } else { egui::FontId::proportional(14.0) };
        let mut j = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat { font_id, color: color.unwrap_or(p.foreground), line_height: Some(lh), ..Default::default() });
        j.wrap.max_width = wrap;
        j
    };
    let mut rows: Vec<(bool, Vec<(&str, Option<Color32>)>)> = vec![];
    if !t.heads.is_empty() {
        rows.push((true, t.heads.iter().map(|h| (h.as_str(), None)).collect()));
    }
    rows.extend(t.rows.iter().map(|r| (false, r.iter().map(|c| (c.text.as_str(), c.color)).collect())));
    // each column's (longest word, one-line width), its padding included; +1: egui wraps a row a hair over its width
    let (mut mins, mut maxs) = (vec![2.0 * pad_x + 1.0; n], vec![2.0 * pad_x + 1.0; n]);
    for (head, cells) in &rows {
        for (i, (text, _)) in cells.iter().enumerate() {
            let g = ui.painter().layout_job(job(text, *head, None, f32::INFINITY));
            let word = longest_word(g.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| (g.chr, g.pos.x, g.advance_width))));
            let line = g.size().x;
            mins[i] = mins[i].max(word.min(CELL_WORD_MAX).max(line.min(CELL_MIN)) + 2.0 * pad_x + 1.0);
            maxs[i] = maxs[i].max(line + 2.0 * pad_x + 1.0);
        }
    }
    let widths = column_widths(&mins, &maxs, avail);
    let total: f32 = widths.iter().sum();
    let draw = |ui: &mut Ui| {
        let laid: Vec<(bool, f32, Vec<_>)> = rows
            .iter()
            .map(|(head, cells)| {
                let galleys: Vec<_> = cells.iter().zip(&widths).map(|((text, color), w)| ui.painter().layout_job(job(text, *head, *color, w - 2.0 * pad_x))).collect();
                (*head, galleys.iter().map(|g| g.size().y).fold(lh, f32::max) + 2.0 * pad_y, galleys)
            })
            .collect();
        let (rect, _) = ui.allocate_exact_size(vec2(total + 1.0, laid.iter().map(|r| r.1).sum::<f32>() + 1.0), egui::Sense::hover());
        let line = Stroke::new(1.0, p.border);
        let mut y = rect.top() + 0.5;
        for (head, h, galleys) in laid {
            let mut x = rect.left() + 0.5;
            let mut galleys = galleys.into_iter();
            for w in &widths {
                let cell = egui::Rect::from_min_size(egui::pos2(x, y), vec2(*w, h));
                ui.painter().rect(cell, 0.0, if head { p.muted } else { Color32::TRANSPARENT }, line, egui::StrokeKind::Middle);
                if let Some(g) = galleys.next() {
                    let at = egui::pos2(x + pad_x, y + pad_y + crate::ds::half_leading(&g));
                    ui.painter().galley(at, g, p.foreground);
                }
                x += w;
            }
            y += h;
        }
    };
    if total <= avail + 0.5 {
        draw(ui);
    } else {
        egui::ScrollArea::horizontal().id_salt("card_table").show(ui, draw);
    }
}

/// The card's `headers`+`rows` (lists of text), or `columns`+`rows` of objects filtered by `where`.
/// A row with a `children` list is a branch: drawn bold on a muted band, its children under it.
fn table(ui: &mut Ui, props: &Value, sc: Scope, p: &Palette, out: &mut Out) {
    let cols = props["columns"].as_array().cloned().unwrap_or_default();
    let rows = props["rows"].as_array().cloned().unwrap_or_default();
    let plain = |t: String| Cell { text: t, sub: String::new(), color: None, italic: false };
    let (heads, cells): (Vec<String>, Vec<(bool, Vec<Cell>)>) = if cols.iter().any(|c| c.get("field").is_some()) {
        let mut body = vec![];
        for r in rows.iter().filter(|r| sc.matches(props.get("where"), r)) {
            let kids = r["children"].as_array();
            body.push((kids.is_some(), cols.iter().map(|c| cell(r, c, p)).collect()));
            for k in kids.into_iter().flatten().filter(|k| sc.matches(props.get("where"), k)) {
                body.push((false, cols.iter().map(|c| cell(k, c, p)).collect()));
            }
        }
        (cols.iter().map(|c| text(&c["header"])).collect(), body)
    } else {
        let heads = props["headers"].as_array().or(props["columns"].as_array()).into_iter().flatten();
        let body = rows.iter().map(|r| (false, r.as_array().into_iter().flatten().map(|v| plain(text(v))).collect()));
        (heads.map(|h| text(h.get("label").unwrap_or(h))).collect(), body.collect())
    };
    if sc.card.is_some() {
        let rows = cells.into_iter().take(MAX_ROWS).map(|r| r.1).collect();
        out.card.full_rect = Some(card_table(ui, CardTable { title: sc.title.to_string(), heads, rows }, p));
        return;
    }
    let gap = 8.0;
    let total = ui.available_width();
    let n = heads.len().max(cells.first().map_or(0, |c| c.1.len())).max(1);
    let fixed: Vec<Option<f32>> = (0..n).map(|i| cols.get(i).and_then(|c| c["width"].as_f64()).map(|w| w as f32)).collect();
    let free = fixed.iter().filter(|w| w.is_none()).count().max(1) as f32;
    let flex = ((total - fixed.iter().flatten().sum::<f32>() - gap * (n - 1) as f32) / free).max(40.0);
    let widths: Vec<f32> = fixed.iter().map(|w| w.unwrap_or(flex)).collect();
    let right: Vec<bool> = (0..n).map(|i| cols.get(i).is_some_and(|c| c["align"] == "right")).collect();
    let row = |ui: &mut Ui, cells: &[Cell], head: bool, bold: bool| {
        let h = if cells.iter().any(|c| !c.sub.is_empty()) { 40.0 } else { 26.0 };
        if bold {
            let r = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), h));
            ui.painter().rect_filled(r.expand2(vec2(0.0, 1.0)), 0.0, p.muted);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (i, w) in widths.iter().enumerate() {
                let c = cells.get(i);
                let t = c.map(|c| c.text.clone()).unwrap_or_default();
                let mut rt = RichText::new(t);
                rt = if head { rt.size(12.0).color(p.muted_fg) } else if bold { rt.font(semibold(13.0)) } else { rt.size(13.0) };
                if let Some(col) = c.and_then(|c| c.color) {
                    rt = rt.color(col);
                }
                if c.is_some_and(|c| c.italic) {
                    // Inter Italic where the cell is regular; egui's slant only over the medium ones
                    rt = if head || bold { rt.italics() } else { rt.font(crate::ds::italic(13.0)) };
                }
                let align = if right[i] { Align::Max } else { Align::Min };
                ui.allocate_ui_with_layout(vec2(*w, h), Layout::top_down(align), |ui| {
                    ui.set_width(*w);
                    ui.set_min_height(h);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(rt).truncate());
                    if let Some(sub) = c.map(|c| &c.sub).filter(|s| !s.is_empty()) {
                        ui.add(egui::Label::new(RichText::new(sub).size(11.0).color(p.muted_fg)).truncate());
                    }
                });
            }
        });
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        row(ui, &heads.into_iter().map(plain).collect::<Vec<_>>(), true, false);
        for (bold, r) in cells.iter().take(MAX_ROWS) {
            let y = ui.cursor().min.y;
            ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.border));
            ui.add_space(2.0);
            row(ui, r, false, *bold);
        }
        if cells.is_empty() {
            label(ui, "Nada aqui.", p);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings() {
        let state = json!({"q": "ab", "n": 0, "rooms": [{"t": "Abc", "new": 2}, {"t": "xyz", "new": 0}], "f": "novas"});
        let sc = Scope { app: 0, title: "", state: &state, item: None, card: None };
        assert_eq!(sc.resolve(&json!({"$state": "/q"})), json!("ab"));
        assert_eq!(sc.resolve(&json!({"$state": "/missing"})), Value::Null);
        assert_eq!(sc.resolve(&json!({"a": ["${/q}-${/n}", "${/nope}!"]})), json!({"a": ["ab-0", "!"]}));
        assert_eq!(sc.resolve(&json!({"$count": "/rooms"})), json!(2));
        assert_eq!(sc.resolve(&json!({"$count": "/rooms", "where": {"field": "new", "gt": 0}})), json!(1));
        // `when` gates a rule; `contains` is case-insensitive and "" matches all
        let rule = json!([{"field": "new", "gt": 0, "when": {"eq": [{"$state": "/f"}, "todas"]}}, {"field": "t", "contains": {"$state": "/q"}}]);
        assert_eq!(sc.resolve(&json!({"$count": "/rooms", "where": rule})), json!(1));

        let it = json!({"title": "Sala", "n": 3});
        let si = Scope { item: Some(("item", &it)), ..sc };
        assert_eq!(si.resolve(&json!("${item.title} (${item.n}) ${/q}")), json!("Sala (3) ab"));
        assert_eq!(si.resolve(&json!({"$item": "n"})), json!(3));
        assert_eq!(sc.resolve(&json!({"$item": "n"})), Value::Null);

        // a pointer with a template (the period switch of apps/gastos.json)
        let per = json!({"period": "7d", "periods": {"7d": {"sub": "sete"}}});
        assert_eq!(Scope { state: &per, ..sc }.resolve(&json!({"$state": "/periods/${/period}/sub"})), json!("sete"));

        assert!(sc.cond(&json!({"$state": "/q"})));
        assert!(!sc.cond(&json!({"$state": "/n"})));
        assert!(sc.cond(&json!({"$cond": {"eq": [{"$state": "/f"}, "novas"]}})));
        assert!(sc.cond(&json!({"not": {"$state": "/missing"}})));
    }

    #[test]
    fn actions_and_builtin() {
        let (mut app, calls) = NativeApp::open("rooms-news").unwrap();
        assert_eq!(app.title, "Salas com novidades");
        assert_eq!(calls.len(), 1);
        assert_eq!(app.state.pointer("/_busy/refresh"), Some(&json!(true)));
        let c = calls.into_iter().next().unwrap();
        assert_eq!(c.name, "inbox");
        app.finish(c, Ok(json!({"rooms": [{"title": "a", "new_messages": 1}]})));
        assert_eq!(app.state["rooms"][0]["title"], "a");
        assert_eq!(app.state.pointer("/_busy/refresh"), Some(&json!(false)));
        assert!(app.run("x", &json!({"setState": {"/a/b": 1}})).is_none());
        assert_eq!(app.state["a"]["b"], 1);
        assert!(app.run("x", &json!({"callTool": {"name": "post"}})).is_none());
        assert!(app.state["_error"].is_string());
    }

    #[test]
    fn table_cells() {
        let p = crate::theme::LIGHT;
        let r = json!({"usd": 11.61, "d": 0.25, "s": "sem base", "share": 0.275, "name": "D1", "price": "US$ 1,00 / 1M"});
        let c = |col: Value| cell(&r, &col, &p);
        assert_eq!(c(json!({"field": "usd", "format": "currency", "currency": "USD"})).text, "US$ 11,61");
        let d = c(json!({"field": "d", "format": "delta", "good": "down"}));
        assert_eq!((d.text.as_str(), d.color), ("+25%", Some(p.bad)));
        let s = c(json!({"field": "s", "format": "delta"}));
        assert!(s.italic && s.text == "sem base");
        assert_eq!(c(json!({"field": "share", "format": "percent"})).text, "28%");
        assert_eq!(c(json!({"field": "name", "sub": "price"})).sub, "US$ 1,00 / 1M");
        assert_eq!(c(json!({"field": "missing", "format": "currency"})).text, "");
    }

    #[test]
    fn file_state() {
        // sample data only (docs/card-charts.md)
        let spec = json!({"root": "c", "state": {"$file": "data/vendas.json", "range": "7d", "daily": []},
                          "elements": {"c": {"type": "Card", "props": {}, "children": []}}});
        let (mut app, calls) = NativeApp::from_spec("vendas", spec);
        assert!(calls.is_empty());
        assert_eq!(app.file_request(), Some("data/vendas.json"));
        assert!(app.state.get("$file").is_none());
        app.file_loaded(Ok(r#"{"updated_at": "2026-01-02T03:04:05Z", "daily": [{"d": "2026-01-01", "v": 1}]}"#.into()));
        assert_eq!(app.file_request(), None);
        assert_eq!((app.state["range"].as_str(), app.state["daily"][0]["v"].as_i64()), (Some("7d"), Some(1)));
        assert!(app.loaded);
        let (mut bad, _) = NativeApp::from_spec("x", json!({"root": "c", "state": {"$file": "data/x.json"}, "elements": {}}));
        bad.file_loaded(Ok("[1]".into()));
        assert!(matches!(&bad.file, Some((_, FileStatus::Failed(_)))));
        let (named, _) = NativeApp::from_spec("x", json!({"root": "c", "state": {"$file": "../etc/x.json"}, "elements": {}}));
        assert_eq!(named.file_request(), None);
        assert!(valid_file("data/painel-1.json") && !valid_file("data/a/b.json") && !valid_file("apps/x.json"));
    }

    fn ctx() -> egui::Context {
        let c = egui::Context::default();
        crate::install_fonts(&c);
        c
    }

    /// One frame of a message card at 600 pt (a chat column), with these input events; the text drawn (with each
    /// galley's rect) and what the card asks of the room.
    fn frame(ctx: &egui::Context, app: &mut NativeApp, cx: CardCx, events: Vec<egui::Event>) -> (Vec<(String, egui::Rect)>, CardOut) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 1400.0))),
            events,
            ..Default::default()
        };
        let mut got = CardOut::default();
        let mut out = ctx.run_ui(input, |ui| got = app.card_ui(ui, &crate::theme::LIGHT, cx));
        out.textures_delta.clear();
        let texts = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
                _ => None,
            })
            .collect();
        (texts, got)
    }

    /// The cards of bench/cards.json as the server stores them (bench/cards.stored.json, made by the web's cardOf).
    #[test]
    fn message_cards_draw_like_the_web() {
        let stored: Value = serde_json::from_str(include_str!("../bench/cards.stored.json")).unwrap();
        let file = serde_json::from_str::<Value>(include_str!("../bench/cards.json")).unwrap()["file"].to_string();
        let cx = CardCx { actionable: false, picked: None };
        let draw = |name: &str, setup: &dyn Fn(&mut NativeApp)| {
            let ctx = ctx();
            let mut app = NativeApp::from_card(&stored[name]);
            setup(&mut app);
            frame(&ctx, &mut app, cx, vec![]);
            frame(&ctx, &mut app, cx, vec![]).0
        };
        let has = |t: &[(String, egui::Rect)], s: &str| t.iter().any(|(x, _)| x.contains(s));
        let none = |_: &mut NativeApp| {};

        // two long Fields split the card: each column ~half of it, the text wraps inside (it was ~0 wide)
        let t = draw("columns", &none);
        let col = |s: &str| t.iter().find(|(x, _)| x.starts_with(s)).unwrap().1;
        let (a, b) = (col("Clicar numa"), col("Prompts de apps"));
        assert!(b.width() > 200.0 && a.width() > 200.0 && b.left() > a.right(), "{a:?} {b:?}");
        assert!(has(&t, "Epic") && has(&t, "Commit"));

        // charts from the stored (normalized) props
        let t = draw("area", &none);
        assert!(has(&t, "LLMs") && has(&t, "Router") && has(&t, "US$ 3,48") && has(&t, "vs 7 dias antes"), "{t:?}");
        assert!(!t.iter().any(|(x, _)| x.contains("series precisa") || x.contains("ainda não")));
        assert!(has(&draw("bars", &none), "Durable Objects"));

        // the table: $count and `where` (Toggle `gt`, Select `eq` with `when`, search `contains`)
        let t = draw("table", &none);
        assert!(t.iter().any(|(x, _)| x == "8") && has(&t, "títulos (Haiku)"));
        let t = draw("table", &|a| set(&mut a.state, "/caros", json!(true)));
        assert!(t.iter().any(|(x, _)| x == "6") && !has(&t, "títulos (Haiku)"));
        let t = draw("table", &|a| {
            set(&mut a.state, "/ramo", json!("Modelos"));
            set(&mut a.state, "/q", json!("haiku"));
        });
        assert!(t.iter().any(|(x, _)| x == "2") && has(&t, "router (Haiku)") && !has(&t, "D1 ·"));

        // $file: the room file's keys over the inline state, and the "Atualizado …" footer
        let mut app = NativeApp::from_card(&stored["file"]);
        assert_eq!(app.file_request(), Some("data/demo.json"));
        app.file_loaded(Ok(file));
        let t = frame(&ctx(), &mut app, cx, vec![]).0;
        assert!(has(&t, "Total no arquivo: US$ 12.5") && has(&t, "Atualizado") && has(&t, "Cloudflare"), "{t:?}");
    }

    /// A doc's ```card block: the flat form of Gui's report (a table with columns + rows), a full spec, and what isn't one.
    #[test]
    fn doc_card_blocks_draw() {
        let src = r#"{"type":"table","title":"Fontes testadas hoje","columns":["Fonte","Acesso","Resultado"],"rows":[["QuintoAndar (apigw v2 search/list)","fetch comum","200, JSON com custo total"],["ZAP (glue-api)","imitando o Chrome (curl_cffi)","200, mas a lista veio vazia"]]}"#;
        let cx = CardCx { actionable: false, picked: None };
        let draw = |spec: Value| {
            let (ctx, mut app) = (ctx(), NativeApp::from_card(&spec));
            frame(&ctx, &mut app, cx, vec![]);
            frame(&ctx, &mut app, cx, vec![]).0
        };
        let t = draw(doc_card(src).expect("a flat table is a card"));
        for s in ["Fontes testadas hoje", "Fonte", "Resultado", "QuintoAndar (apigw v2 search/list)", "imitando o Chrome (curl_cffi)"] {
            assert!(t.iter().any(|(x, _)| x == s), "{s} not drawn: {t:?}");
        }
        assert!(!t.iter().any(|(x, _)| x.contains("\"type\"")), "raw JSON drawn: {t:?}");
        // the full spec as an agent writes it (bench/cards.json, raw): as the web's cardOf takes it
        let raw: Value = serde_json::from_str(include_str!("../bench/cards.json")).unwrap();
        let bars = raw["cards"].as_array().unwrap().iter().find(|c| c["name"] == "bars").unwrap()["card"].to_string();
        assert!(draw(doc_card(&bars).unwrap()).iter().any(|(x, _)| x.contains("Durable Objects")));
        // in a narrow doc pane the table's columns fit the card (word widths measured, not guessed: it ran 8 pt over)
        let ctx = ctx();
        let mut app = NativeApp::from_card(&doc_card(src).unwrap());
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 1400.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            ui.set_max_width(360.0);
            app.card_ui(ui, &crate::theme::LIGHT, cx);
        });
        out.textures_delta.clear();
        let right = out.shapes.iter().map(|s| s.shape.visual_bounding_rect().max.x).filter(|x| x.is_finite()).fold(0.0, f32::max);
        assert!(right <= 360.5, "card drawn to x = {right}, past the 360 pt column");
        // not a card: the code stays
        for bad in ["{\"type\":", "[1,2]", r#"{"type":"nope"}"#, r#"{"root":"t","elements":{"t":{"type":"Table"}}}"#] {
            assert!(doc_card(bad).is_none(), "{bad}");
        }
    }

    /// The table card's controls are the web's (Select, Input, Switch): the menu chooses, the switch flips, both filter.
    #[test]
    fn a_cards_form_works() {
        let stored: Value = serde_json::from_str(include_str!("../bench/cards.stored.json")).unwrap();
        let ctx = ctx();
        let mut app = NativeApp::from_card(&stored["table"]);
        let cx = CardCx { actionable: false, picked: None };
        let click = |pos: egui::Pos2| {
            let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            vec![egui::Event::PointerMoved(pos), b(true), b(false)]
        };
        let at = |t: &[(String, egui::Rect)], s: &str| t.iter().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s} not drawn")).1;
        frame(&ctx, &mut app, cx, vec![]);
        let (t, out) = frame(&ctx, &mut app, cx, vec![]);
        let field = out.select_rect.unwrap();
        assert_eq!(field.height(), 32.0);
        // a label is the app's 14 px body in the text's color, 6 px over its field
        let label = at(&t, "Ramo");
        assert!((field.top() - label.center().y - 13.0).abs() < 1.0, "{label:?} over {field:?}");
        frame(&ctx, &mut app, cx, click(field.center()));
        frame(&ctx, &mut app, cx, vec![]);
        let (t, _) = frame(&ctx, &mut app, cx, vec![]);
        let option = t.iter().rfind(|(x, _)| x == "Modelos").unwrap().1;
        frame(&ctx, &mut app, cx, click(option.center()));
        assert_eq!(app.state["ramo"], json!("Modelos"));
        let (t, _) = frame(&ctx, &mut app, cx, vec![]);
        let toggle = at(&t, "Só acima de US$ 0,10");
        frame(&ctx, &mut app, cx, click(toggle.left_center() - vec2(20.0, 0.0)));
        assert_eq!(app.state["caros"], json!(true));
        let (t, _) = frame(&ctx, &mut app, cx, vec![]);
        assert!(!t.iter().any(|(x, _)| x == "títulos (Haiku)" || x.starts_with("D1 ·")) && t.iter().any(|(x, _)| x == "router (Haiku)"));
    }

    /// Columns are the browser's: "US$ 5,63" stays on its line (it broke into two), rows 37 px apart. The button opens
    /// the same table over the window, with the card's title, and Esc closes it.
    #[test]
    fn a_cards_table_opens_full_screen() {
        let stored: Value = serde_json::from_str(include_str!("../bench/cards.stored.json")).unwrap();
        let ctx = ctx();
        let mut app = NativeApp::from_card(&stored["table"]);
        let mut draw = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 1400.0))), events, ..Default::default() };
            let mut got = CardOut::default();
            let mut out = ctx.run_ui(input, |ui| {
                got = app.card_ui(ui, &crate::theme::LIGHT, CardCx { actionable: false, picked: None });
                full_table(ui.ctx(), &crate::theme::LIGHT);
            });
            out.textures_delta.clear();
            let cells: Vec<(egui::Rect, usize)> = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("US$ 5") => Some((t.galley.rect.translate(t.pos.to_vec2()), t.galley.rows.len())),
                _ => None,
            }).collect();
            let titles = out.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Todas as folhas de gasto (30 dias)")).count();
            (got, cells, titles)
        };
        draw(vec![]);
        let (out, cells, titles) = draw(vec![]);
        assert_eq!(titles, 1);
        assert!(cells.len() >= 2 && cells.iter().all(|c| c.1 == 1), "broken in two: {cells:?}");
        assert!(cells.windows(2).any(|w| (w[1].0.top() - w[0].0.top() - 37.0).abs() < 0.5), "{cells:?}");
        let pos = out.full_rect.unwrap().center();
        let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        draw(vec![egui::Event::PointerMoved(pos), b(true), b(false)]);
        draw(vec![]);
        let (_, open, titles) = draw(vec![]);
        assert_eq!((open.len(), titles), (2 * cells.len(), 2), "the table again, in the dialog");
        draw(vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        assert_eq!(draw(vec![]).2, 1, "Esc closes it");
    }

    #[test]
    fn card_buttons_switch_tabs_and_reply() {
        let stored: Value = serde_json::from_str(include_str!("../bench/cards.stored.json")).unwrap();
        let ctx = ctx();
        let mut app = NativeApp::from_card(&stored["tabs"]);
        let cx = CardCx { actionable: true, picked: None };
        let click = |r: egui::Rect| {
            let pos = r.center();
            let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            vec![egui::Event::PointerMoved(pos), b(true), b(false)]
        };
        let (t, out) = frame(&ctx, &mut app, cx, vec![]);
        assert!(t.iter().any(|(x, _)| x.contains("Modelos custaram")) && !t.iter().any(|(x, _)| x.contains("O maior custo")));
        // setState: "Cloudflare" switches the tab in this viewer's card
        let tab = t.iter().find(|(x, _)| x == "Cloudflare").unwrap().1;
        frame(&ctx, &mut app, cx, click(tab));
        let (t, _) = frame(&ctx, &mut app, cx, vec![]);
        assert!(t.iter().any(|(x, _)| x.contains("O maior custo")) && !t.iter().any(|(x, _)| x.contains("Modelos custaram")));
        // reply: the action's text is the answer to post
        let (_, got) = frame(&ctx, &mut app, cx, click(out.answer_rect.unwrap()));
        assert_eq!(got.answer.as_deref(), Some("Gostei das demos: quero esses gráficos no app de gastos."));
        // answered: no button, the label stays (the picked one filled with ✓, an icon: answered_pill)
        let done = CardCx { actionable: false, picked: Some("Gostei das demos: quero esses gráficos no app de gastos.") };
        let (t, got) = frame(&ctx, &mut app, done, vec![]);
        assert!(got.answer_rect.is_none() && t.iter().any(|(x, _)| x.starts_with("Gostei")));
    }
}
