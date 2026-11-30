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
use crate::md::semibold;
use crate::theme::Palette;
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

#[derive(Clone, Copy)]
struct Scope<'a> {
    state: &'a Value,
    item: Option<(&'a str, &'a Value)>,
}

#[derive(Default)]
struct Out {
    writes: Vec<(String, Value)>,
    clicks: Vec<(String, Value)>,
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
        Scope { state: &self.state, item: None }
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
        let mut out = Out::default();
        let root = self.spec["root"].as_str().unwrap_or("");
        draw(ui, &self.spec["elements"], root, self.scope(), p, 0, &mut out);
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
        let calls = out.clicks.into_iter().filter_map(|(el, a)| self.run(&el, &a)).collect();
        if changed {
            ui.ctx().request_repaint();
        }
        calls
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

/// A label over a muted, rounded input box (the top bar's search look).
fn field_box(ui: &mut Ui, title: &str, p: &Palette, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        label(ui, title, p);
        Frame::new().fill(p.muted).corner_radius(10.0).inner_margin(Margin::symmetric(10, 4)).show(ui, |ui| {
            ui.set_min_height(24.0);
            add(ui)
        });
    });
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
            Frame::new()
                .fill(p.card)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(14.0)
                .inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 16 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 12.0;
                    let head = |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if !s("title").is_empty() {
                            ui.label(RichText::new(s("title")).font(semibold(15.0)));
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
                    children(ui, els, el, sc, p, depth, out);
                });
        }
        "Section" => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if !s("title").is_empty() {
                    ui.label(RichText::new(s("title")).font(semibold(13.0)));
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
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    children(ui, els, el, sc, p, depth, out);
                });
            }
        }
        "Field" => {
            Frame::new().fill(p.muted).corner_radius(10.0).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_min_width(96.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    label(ui, &s("label"), p);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(s("value")).font(semibold(18.0)));
                        label(ui, &[s("delta"), s("trend")].join(" "), p);
                    });
                });
            });
        }
        "Table" => table(ui, &props, sc, p),
        "Divider" => {
            ui.separator();
        }
        "Actions" => {
            ui.horizontal(|ui| children(ui, els, el, sc, p, depth, out));
        }
        "Button" => {
            let busy = truthy(&sc.state.pointer(&format!("/_busy/{id}")).cloned().unwrap_or_default());
            let (fill, fg) = match props["style"].as_str() {
                Some("primary") => (p.primary, p.primary_fg),
                Some("danger") => (Color32::from_rgb(0xdf, 0x22, 0x25), Color32::WHITE),
                _ => (p.muted, p.foreground),
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = vec2(14.0, 6.0);
                let b = egui::Button::new(RichText::new(s("label")).font(semibold(13.0)).color(fg))
                    .fill(fill)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(10.0)
                    .min_size(vec2(0.0, 32.0));
                if ui.add_enabled(!busy, b).clicked() {
                    out.clicks.push((id.to_string(), props["action"].clone()));
                }
                if busy {
                    ui.add(egui::Spinner::new().size(16.0).color(p.muted_fg));
                }
            });
        }
        "LinkButton" => {
            // ponytail: http(s) links only; the room's `#m…`/`#app:` places are not wired here.
            if s("url").starts_with("http") {
                ui.hyperlink_to(s("label"), s("url"));
            }
        }
        "Select" => {
            let bind = s("bind");
            let cur = sc.state.pointer(&bind).cloned().unwrap_or_default();
            let opts = props["options"].as_array().cloned().unwrap_or_default();
            let shown = opts.iter().find(|o| o["value"] == cur).map_or(text(&cur), |o| text(&o["label"]));
            field_box(ui, &s("label"), p, |ui| {
                egui::ComboBox::from_id_salt(("native", id))
                    .selected_text(shown)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for o in &opts {
                            if ui.selectable_label(o["value"] == cur, text(&o["label"])).clicked() {
                                out.writes.push((bind.clone(), o["value"].clone()));
                            }
                        }
                    });
            });
        }
        "TextInput" => {
            let bind = s("bind");
            let mut v = text(&sc.state.pointer(&bind).cloned().unwrap_or_default());
            field_box(ui, &s("label"), p, |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut v)
                        .id(egui::Id::new(("native", id)))
                        .hint_text(s("placeholder"))
                        .frame(Frame::NONE)
                        .desired_width(f32::INFINITY),
                );
                if r.changed() {
                    out.writes.push((bind.clone(), json!(v)));
                }
            });
        }
        "Toggle" => {
            let bind = s("bind");
            let mut on = truthy(&sc.state.pointer(&bind).cloned().unwrap_or_default());
            if ui.checkbox(&mut on, s("label")).changed() {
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
                    let b = egui::Button::new(RichText::new(text(&o["label"])).size(12.5).color(fg)).fill(fill).stroke(Stroke::new(1.0, line)).corner_radius(99.0);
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
                children(ui, els, el, Scope { state: sc.state, item: Some((name, it)) }, p, depth, out);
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
            let vals: Vec<Option<f64>> = props["data"].as_array().into_iter().flatten().take(366).map(|v| field(v, &f).as_f64()).collect();
            chart::sparkline(ui, &vals, props["height"].as_f64().map_or(32.0, |h| h.clamp(24.0, 80.0) as f32), p);
        }
        "Chart" | "Image" => label(ui, &format!("({} ainda não desenhado no app nativo)", el["type"].as_str().unwrap_or("")), p),
        _ => children(ui, els, el, sc, p, depth, out),
    }
}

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

/// The card's `headers`+`rows` (lists of text), or `columns`+`rows` of objects filtered by `where`.
/// A row with a `children` list is a branch: drawn bold on a muted band, its children under it.
fn table(ui: &mut Ui, props: &Value, sc: Scope, p: &Palette) {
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
                    rt = rt.italics();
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
        let sc = Scope { state: &state, item: None };
        assert_eq!(sc.resolve(&json!({"$state": "/q"})), json!("ab"));
        assert_eq!(sc.resolve(&json!({"$state": "/missing"})), Value::Null);
        assert_eq!(sc.resolve(&json!({"a": ["${/q}-${/n}", "${/nope}!"]})), json!({"a": ["ab-0", "!"]}));
        assert_eq!(sc.resolve(&json!({"$count": "/rooms"})), json!(2));
        assert_eq!(sc.resolve(&json!({"$count": "/rooms", "where": {"field": "new", "gt": 0}})), json!(1));
        // `when` gates a rule; `contains` is case-insensitive and "" matches all
        let rule = json!([{"field": "new", "gt": 0, "when": {"eq": [{"$state": "/f"}, "todas"]}}, {"field": "t", "contains": {"$state": "/q"}}]);
        assert_eq!(sc.resolve(&json!({"$count": "/rooms", "where": rule})), json!(1));

        let it = json!({"title": "Sala", "n": 3});
        let si = Scope { state: &state, item: Some(("item", &it)) };
        assert_eq!(si.resolve(&json!("${item.title} (${item.n}) ${/q}")), json!("Sala (3) ab"));
        assert_eq!(si.resolve(&json!({"$item": "n"})), json!(3));
        assert_eq!(sc.resolve(&json!({"$item": "n"})), Value::Null);

        // a pointer with a template (the period switch of apps/gastos.json)
        let per = json!({"period": "7d", "periods": {"7d": {"sub": "sete"}}});
        assert_eq!(Scope { state: &per, item: None }.resolve(&json!({"$state": "/periods/${/period}/sub"})), json!("sete"));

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
}
