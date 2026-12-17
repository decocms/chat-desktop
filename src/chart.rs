//! Charts of the JSON UI spec (docs/card-charts.md): LineChart, AreaChart, BarChart, Stat and Sparkline,
//! drawn with egui's painter. The web draws the same thing in SVG (chat: web/features/chat-interactive/).
//! Look: dataviz rules — 2 px lines, 10% area wash, ≤24 px bars with a 4 px round end and 2 px gaps,
//! hairline grid, round ticks, a crosshair tooltip with every series at x, direct end labels when they fit.

use crate::ds::{radius, text_pos};
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::theme::Palette;
use egui::epaint::{Mesh, PathShape, PathStroke};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use serde_json::Value;

// ---- formats (pt-BR, the same rules as the web's chartFormat.ts) ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fmt {
    Number,
    Compact,
    Percent,
    Currency(&'static str),
    Date,
}

impl Fmt {
    pub fn of(props: &Value) -> Fmt {
        match props["format"].as_str() {
            Some("compact") => Fmt::Compact,
            Some("percent") => Fmt::Percent,
            Some("date") => Fmt::Date,
            Some("currency") => Fmt::Currency(match props["currency"].as_str().unwrap_or("BRL") {
                "USD" => "US$",
                "EUR" => "€",
                "GBP" => "£",
                _ => "R$",
            }),
            _ => Fmt::Number,
        }
    }
}

/// `1234.5` → `1.234,5`: at most `dec` decimals, trailing zeros cut unless `fixed`.
fn decimal(v: f64, dec: usize, fixed: bool) -> String {
    let s = format!("{:.*}", dec, v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let frac = if fixed { frac } else { frac.trim_end_matches('0') };
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push(',');
        out.push_str(frac);
    }
    let zero = out.chars().all(|c| c == '0' || c == ',' || c == '.');
    if v < 0.0 && !zero { format!("−{out}") } else { out }
}

fn compact(v: f64) -> String {
    let a = v.abs();
    let (d, unit) = if a >= 1e9 { (1e9, " bi") } else if a >= 1e6 { (1e6, " mi") } else if a >= 1e3 { (1e3, " mil") } else { (1.0, "") };
    if d == 1.0 { decimal(v, 2, false) } else { format!("{}{unit}", decimal(v / d, if a / d >= 100.0 { 0 } else { 1 }, false)) }
}

pub fn fmt(v: f64, f: Fmt) -> String {
    match f {
        Fmt::Number => decimal(v, 2, false),
        Fmt::Compact => compact(v),
        Fmt::Percent => format!("{}%", decimal(v * 100.0, if (v * 100.0).abs() >= 10.0 { 0 } else { 1 }, false)),
        Fmt::Currency(sym) if v.abs() >= 1e5 => format!("{sym} {}", compact(v)),
        Fmt::Currency(sym) => format!("{sym} {}", decimal(v, 2, true)),
        Fmt::Date => {
            let d = chrono::DateTime::from_timestamp_millis(v as i64).map(|d| d.format("%d/%m").to_string());
            d.unwrap_or_default()
        }
    }
}

/// Axis labels: an axis that reaches 10,000 is compact.
fn fmt_axis(v: f64, f: Fmt, top: f64) -> String {
    match f {
        Fmt::Number if top.abs() >= 1e4 => compact(v),
        Fmt::Currency(sym) if top.abs() >= 1e4 => format!("{sym} {}", compact(v)),
        Fmt::Currency(sym) => format!("{sym} {}", decimal(v, 2, false)),
        _ => fmt(v, f),
    }
}

/// `+18%` / `−27%`.
pub fn fmt_delta(d: f64) -> String {
    let p = d * 100.0;
    let s = decimal(p.abs(), if p.abs() >= 9.5 { 0 } else { 1 }, false);
    if p > 0.0 { format!("+{s}%") } else if p < 0.0 { format!("−{s}%") } else { "0%".into() }
}

/// An ISO date (`2026-11-28…`) → `28/11`; other text as is.
pub fn x_label(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..4].iter().all(u8::is_ascii_digit) {
        return format!("{}/{}", &s[8..10], &s[5..7]);
    }
    s.to_string()
}

/// Round ticks (1, 2, 2.5 or 5 × 10ⁿ) covering lo..hi: (lo, hi, step).
pub fn ticks(lo: f64, hi: f64, target: f64) -> (f64, f64, f64) {
    let (lo, hi) = if hi - lo < 1e-12 { (lo, lo + if lo == 0.0 { 1.0 } else { lo.abs() }) } else { (lo, hi) };
    let raw = (hi - lo) / target;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * mag);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

// ---- the chart model ----

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Line,
    Area,
    Bar,
}

pub struct Series {
    pub label: String,
    pub slot: usize,
    pub values: Vec<Option<f64>>,
}

pub struct Chart {
    pub kind: Kind,
    pub title: String,
    pub xs: Vec<String>,
    pub series: Vec<Series>,
    pub stack: bool,
    pub horizontal: bool,
    pub fmt: Fmt,
    pub domain: (Option<f64>, Option<f64>),
    pub legend: bool,
    pub height: f32,
    /// BarChart `baseline: {field, label}`: a dashed reference mark on each bar (the period before).
    pub baseline: Option<Series>,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

impl Chart {
    /// Props as resolved from the spec; the same limits as shared/card.ts.
    pub fn parse(kind: Kind, p: &Value) -> Result<Chart, String> {
        // a message card as the server stores it (shared/card.ts seriesChart): `labels` + `series[{label, slot, values}]`
        if let Some(labels) = p["labels"].as_array() {
            let series: Vec<Series> = p["series"]
                .as_array()
                .into_iter()
                .flatten()
                .take(8)
                .enumerate()
                .map(|(i, s)| Series {
                    label: crate::native_app::text(&s["label"]),
                    slot: s["slot"].as_u64().map_or(i, |n| n as usize % 8),
                    values: s["values"].as_array().into_iter().flatten().map(num).collect(),
                })
                .collect();
            if series.is_empty() {
                return Err("series precisa de 1 a 8 itens".into());
            }
            let dom = |i: usize| num(&p["yDomain"][i]);
            return Ok(Chart {
                kind,
                title: crate::native_app::text(&p["title"]),
                xs: labels.iter().map(crate::native_app::text).collect(),
                legend: p["legend"].as_bool().unwrap_or(series.len() > 1),
                series,
                stack: p["stack"].as_bool().unwrap_or(false),
                horizontal: kind == Kind::Bar && p["horizontal"].as_bool().unwrap_or(false),
                fmt: Fmt::of(p),
                domain: (dom(0), dom(1)),
                height: p["height"].as_f64().map_or(200.0, |h| h.clamp(120.0, 480.0) as f32),
                baseline: None,
            });
        }
        let data = p["data"].as_array().map(Vec::as_slice).unwrap_or_default();
        let cap = if kind == Kind::Bar { 60 } else { 366 };
        if data.len() > cap {
            return Err(format!("mais de {cap} linhas em data"));
        }
        let x = p["x"].as_str().unwrap_or("");
        let specs = p["series"].as_array().map(Vec::as_slice).unwrap_or_default();
        if specs.is_empty() || specs.len() > 8 {
            return Err("series precisa de 1 a 8 itens".into());
        }
        let series = specs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let f = s["field"].as_str().unwrap_or("");
                Series {
                    label: s["label"].as_str().unwrap_or(f).to_string(),
                    slot: s["color"].as_u64().filter(|c| (1..=8).contains(c)).map_or(i, |c| c as usize - 1),
                    values: data.iter().map(|r| num(&r[f])).collect(),
                }
            })
            .collect::<Vec<_>>();
        let dom = |i: usize| num(&p["yDomain"][i]);
        Ok(Chart {
            kind,
            title: p["title"].as_str().unwrap_or("").to_string(),
            xs: data.iter().map(|r| x_label(&crate::native_app::text(&r[x]))).collect(),
            legend: p["legend"].as_bool().unwrap_or(series.len() > 1),
            series,
            stack: p["stack"].as_bool().unwrap_or(false),
            horizontal: kind == Kind::Bar && p["horizontal"].as_bool().unwrap_or(false),
            fmt: Fmt::of(p),
            domain: (dom(0), dom(1)),
            height: p["height"].as_f64().map_or(200.0, |h| h.clamp(120.0, 480.0) as f32),
            baseline: p["baseline"]["field"].as_str().filter(|_| kind == Kind::Bar).map(|f| Series {
                label: p["baseline"]["label"].as_str().unwrap_or(f).to_string(),
                slot: 0,
                values: data.iter().map(|r| num(&r[f])).collect(),
            }),
        })
    }

    /// (bottom, top) of each series at each x: stacked series sit on the ones before.
    fn spans(&self) -> Vec<Vec<Option<(f64, f64)>>> {
        let mut base = vec![0.0; self.xs.len()];
        self.series
            .iter()
            .map(|s| {
                s.values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let v = (*v)?;
                        if self.stack {
                            let b = base[i];
                            base[i] += v;
                            Some((b, b + v))
                        } else {
                            Some((0.0, v))
                        }
                    })
                    .collect()
            })
            .collect()
    }
}

// ---- drawing ----

const TICK: f32 = 11.0;

fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

fn text_w(ui: &Ui, s: &str, f: FontId) -> f32 {
    ui.fonts_mut(|fo| fo.layout_no_wrap(s.to_string(), f, Color32::WHITE).size().x)
}

/// One x label every how many points, `step` px apart (chartProjection.ts: a label's width estimated at 0.58 em a
/// character, 15 % more, and 16 px of air), so both apps name the same days.
fn label_step(labels: &[String], step: f32) -> usize {
    let longest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    (((longest * TICK * 0.58 * 1.15 + 16.0) / step).ceil() as usize).max(1)
}

/// A rounded bar: 4 px at the data end, square at the baseline.
fn bar(painter: &egui::Painter, r: Rect, color: Color32, end: Side) {
    let k = 4u8.min((r.width().min(r.height()) / 2.0) as u8);
    let c = match end {
        Side::Top => CornerRadius { nw: k, ne: k, sw: 0, se: 0 },
        Side::Right => CornerRadius { nw: 0, ne: k, sw: 0, se: k },
        Side::None => CornerRadius::ZERO,
    };
    painter.rect_filled(r, c, color);
}

#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
    None,
}

fn legend(ui: &mut Ui, c: &Chart, p: &Palette) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 4.0);
        for s in &c.series {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                let col = p.series[s.slot];
                if c.kind == Kind::Bar {
                    ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(10.0, 10.0)), 3.0, col);
                } else {
                    ui.painter().rect_filled(Rect::from_center_size(r.center(), vec2(12.0, 3.0)), 1.5, col);
                }
                ui.label(egui::RichText::new(&s.label).size(12.0).color(p.muted_fg));
            });
        }
        if let Some(b) = &c.baseline {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                let y = r.center().y;
                ui.painter().add(Shape::dashed_line(&[pos2(r.min.x, y), pos2(r.max.x, y)], Stroke::new(2.0, p.muted_fg), 3.0, 2.0));
                ui.label(egui::RichText::new(&b.label).size(12.0).color(p.muted_fg));
            });
        }
    });
}

/// The hover card: a heading and one row per series (key, label, value), on top of everything.
fn tooltip(ui: &Ui, at: Pos2, head: &str, rows: &[(Color32, String, String)], p: &Palette) {
    let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::new("chart_tip")));
    let g = |s: &str, f: FontId, c: Color32| ui.fonts_mut(|fo| fo.layout_no_wrap(s.to_string(), f, c));
    let head = g(head, semibold(12.0), p.foreground);
    let rows: Vec<_> = rows.iter().map(|(c, l, v)| (*c, g(l, font(12.0), p.muted_fg), g(v, semibold(12.0), p.foreground))).collect();
    let lw = rows.iter().map(|r| r.1.size().x).fold(0.0, f32::max);
    let vw = rows.iter().map(|r| r.2.size().x).fold(0.0, f32::max);
    let w = (16.0 + lw + 16.0 + vw).max(head.size().x) + 20.0;
    let h = 10.0 + head.size().y + 6.0 + rows.len() as f32 * 18.0 + 6.0;
    let screen = ui.ctx().content_rect();
    let mut o = at + vec2(14.0, -h / 2.0);
    if o.x + w > screen.max.x - 4.0 {
        o.x = at.x - 14.0 - w;
    }
    o.y = o.y.clamp(screen.min.y + 4.0, (screen.max.y - h - 4.0).max(screen.min.y + 4.0));
    let r = Rect::from_min_size(o, vec2(w, h));
    painter.add(egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(28) }.as_shape(r, 8.0));
    painter.rect(r, radius::MD, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let mut y = r.min.y + 8.0;
    painter.galley(pos2(r.min.x + 10.0, y), head, p.foreground);
    y += 22.0;
    for (c, l, v) in rows {
        painter.rect_filled(Rect::from_center_size(pos2(r.min.x + 15.0, y + 8.0), vec2(8.0, 8.0)), 2.0, c);
        painter.galley(pos2(r.min.x + 26.0, y), l, p.foreground);
        painter.galley(pos2(r.max.x - 10.0 - v.size().x, y), v, p.foreground);
        y += 18.0;
    }
}

pub fn draw(ui: &mut Ui, c: &Chart, p: &Palette) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add_space(8.0);
        if !c.title.is_empty() {
            ui.label(egui::RichText::new(&c.title).font(semibold(13.0)).color(p.foreground));
        }
        if c.legend {
            legend(ui, c, p);
        }
        if c.xs.is_empty() || c.series.iter().all(|s| s.values.iter().all(Option::is_none)) {
            ui.label(egui::RichText::new("Sem dados").size(12.0).color(p.muted_fg));
            return;
        }
        if c.horizontal { hbars(ui, c, p) } else { plot(ui, c, p) }
    });
}

/// Line, area and vertical bars over a value axis.
fn plot(ui: &mut Ui, c: &Chart, p: &Palette) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, c.height), Sense::hover());
    let painter = ui.painter_at(rect.expand(6.0));
    let spans = c.spans();
    let vals = spans.iter().flatten().flatten();
    let (mut lo, mut hi) = vals.fold((0f64, f64::MIN), |(a, b), &(x, y)| (a.min(x.min(y)), b.max(x.max(y))));
    if let Some(b) = &c.baseline {
        hi = b.values.iter().flatten().fold(hi, |a, v| a.max(*v));
    }
    if hi == f64::MIN {
        hi = 1.0;
    }
    if let Some(d) = c.domain.0 {
        lo = d;
    }
    if let Some(d) = c.domain.1 {
        hi = d;
    }
    let target = (c.height / 40.0).clamp(2.0, 6.0) as f64;
    let (lo, hi, step) = match c.domain {
        (Some(a), Some(b)) => { let (_, _, s) = ticks(a, b, target); (a, b, s) }
        _ => ticks(lo, hi, target),
    };
    let labels: Vec<(f64, String)> = (0..=((hi - lo) / step).round() as i64).map(|i| lo + i as f64 * step).map(|v| (v, fmt_axis(v, c.fmt, hi))).collect();
    let left = labels.iter().map(|(_, s)| text_w(ui, s, font(TICK))).fold(0.0, f32::max) + 8.0;
    let n = c.xs.len();
    let bottom = 20.0;
    let top = 6.0;
    let y_of = |v: f64, area: Rect| area.max.y - ((v - lo) / (hi - lo)) as f32 * area.height();
    // Direct end labels (lines and areas, ≤ 4 series): only when they don't collide.
    let mut plot_r = Rect::from_min_max(pos2(rect.min.x + left, rect.min.y + top), pos2(rect.max.x - 8.0, rect.max.y - bottom));
    let mut ends: Vec<(f32, usize)> = vec![];
    if c.kind != Kind::Bar && c.series.len() <= 4 && w > 320.0 {
        for (si, sp) in spans.iter().enumerate() {
            if let Some(Some((_, v))) = sp.last() {
                ends.push((y_of(*v, plot_r), si));
            }
        }
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ok = ends.windows(2).all(|w| w[1].0 - w[0].0 >= 14.0) && !ends.is_empty();
        let lw = ends.iter().map(|(_, si)| text_w(ui, &end_text(c, *si, &spans), font(11.5))).fold(0.0, f32::max);
        if ok && lw < w * 0.3 {
            plot_r.max.x = rect.max.x - lw - 12.0;
        } else {
            ends.clear();
        }
    }
    // grid + y ticks
    for (v, s) in &labels {
        let y = y_of(*v, plot_r).round() + 0.5;
        let col = if *v == 0.0 { p.input } else { p.border };
        painter.hline(plot_r.x_range(), y, Stroke::new(1.0, col));
        painter.text(pos2(plot_r.min.x - 8.0, y), Align2::RIGHT_CENTER, s, font(TICK), p.muted_fg);
    }
    // x positions: points for lines, band centers for bars
    let band = plot_r.width() / n as f32;
    let x_of = |i: usize| match c.kind {
        Kind::Bar => plot_r.min.x + band * (i as f32 + 0.5),
        _ if n == 1 => plot_r.center().x,
        _ => plot_r.min.x + plot_r.width() * i as f32 / (n - 1) as f32,
    };
    // x labels: as many as fit, always the last one
    let every = label_step(&c.xs, if c.kind == Kind::Bar { band } else { plot_r.width() / n.max(2).saturating_sub(1) as f32 });
    for i in (0..n).rev().step_by(every) {
        let x = x_of(i);
        let a = if c.kind != Kind::Bar && i == 0 { Align2::LEFT_TOP } else if c.kind != Kind::Bar && i == n - 1 { Align2::RIGHT_TOP } else { Align2::CENTER_TOP };
        let x = if c.kind != Kind::Bar && n > 1 && i == 0 { x - 2.0 } else if c.kind != Kind::Bar && n > 1 && i == n - 1 { x + 2.0 } else { x };
        painter.text(pos2(x, plot_r.max.y + 6.0), a, &c.xs[i], font(TICK), p.muted_fg);
    }
    let hover = resp.hover_pos().filter(|h| plot_r.expand2(vec2(8.0, 0.0)).contains(*h)).map(|h| match c.kind {
        Kind::Bar => (((h.x - plot_r.min.x) / band).floor().max(0.0) as usize).min(n - 1),
        _ if n == 1 => 0,
        _ => (((h.x - plot_r.min.x) / plot_r.width() * (n - 1) as f32).round().max(0.0) as usize).min(n - 1),
    });
    if c.kind == Kind::Bar {
        if let Some(i) = hover {
            let r = Rect::from_x_y_ranges(x_of(i) - band / 2.0..=x_of(i) + band / 2.0, plot_r.y_range());
            painter.rect_filled(r, 4.0, p.muted.gamma_multiply(0.8));
        }
        let groups = if c.stack { 1 } else { c.series.len() };
        let thick = ((band * 0.72 - 2.0 * (groups - 1) as f32) / groups as f32).clamp(2.0, 24.0);
        let total = thick * groups as f32 + 2.0 * (groups - 1) as f32;
        for (si, sp) in spans.iter().enumerate() {
            for (i, v) in sp.iter().enumerate() {
                let Some((b, t)) = *v else { continue };
                let g = if c.stack { 0 } else { si };
                let x0 = x_of(i) - total / 2.0 + g as f32 * (thick + 2.0);
                let (y0, y1) = (y_of(b, plot_r), y_of(t, plot_r));
                // 2 px of surface between stacked segments; the top one gets the round end
                let gap = if c.stack && b != 0.0 { 2.0 } else { 0.0 };
                let is_top = !c.stack || spans[si + 1..].iter().all(|o| o[i].is_none_or(|(ob, ot)| ot == ob));
                let r = Rect::from_min_max(pos2(x0, y1.min(y0)), pos2(x0 + thick, y0.max(y1) - gap));
                if r.height() > 0.5 {
                    bar(&painter, r, p.series[c.series[si].slot], if is_top { Side::Top } else { Side::None });
                }
            }
        }
        if let Some(b) = &c.baseline {
            let half = (band * 0.4).max(thick / 2.0 + 2.0);
            for (i, v) in b.values.iter().enumerate() {
                let Some(v) = v else { continue };
                let y = y_of(*v, plot_r).round();
                painter.add(Shape::dashed_line(&[pos2(x_of(i) - half, y), pos2(x_of(i) + half, y)], Stroke::new(2.0, p.muted_fg), 3.0, 2.0));
            }
        }
    } else {
        for (si, sp) in spans.iter().enumerate() {
            let col = p.series[c.series[si].slot];
            if c.kind == Kind::Area {
                // a wash under the line (stacked: the band between this series and the one below)
                let mut mesh = Mesh::default();
                let fill = col.gamma_multiply(if c.stack { 0.22 } else { 0.10 });
                for i in 0..n.saturating_sub(1) {
                    let (Some((b0, t0)), Some((b1, t1))) = (sp[i], sp[i + 1]) else { continue };
                    let k = mesh.vertices.len() as u32;
                    for (x, y) in [(x_of(i), t0), (x_of(i + 1), t1), (x_of(i + 1), b1), (x_of(i), b0)] {
                        mesh.colored_vertex(pos2(x, y_of(y, plot_r)), fill);
                    }
                    mesh.add_triangle(k, k + 1, k + 2);
                    mesh.add_triangle(k, k + 2, k + 3);
                }
                painter.add(Shape::mesh(mesh));
            }
            // the line, broken where a value is missing
            let mut run: Vec<Pos2> = vec![];
            let flush = |run: &mut Vec<Pos2>| {
                if run.len() > 1 {
                    painter.add(PathShape::line(std::mem::take(run), PathStroke::new(2.0, col)));
                } else if let Some(pt) = run.pop() {
                    painter.circle_filled(pt, 2.5, col);
                }
                run.clear();
            };
            for (i, v) in sp.iter().enumerate() {
                match v {
                    Some((_, t)) => run.push(pos2(x_of(i), y_of(*t, plot_r))),
                    None => flush(&mut run),
                }
            }
            flush(&mut run);
        }
        for (y, si) in &ends {
            let col = p.series[c.series[*si].slot];
            let x = x_of(n - 1);
            painter.circle(pos2(x, *y), 4.0, col, Stroke::new(2.0, p.card));
            painter.text(pos2(x + 9.0, *y), Align2::LEFT_CENTER, end_text(c, *si, &spans), font(11.5), p.foreground);
        }
        if let Some(i) = hover {
            let x = x_of(i);
            painter.vline(x.round() + 0.5, plot_r.y_range(), Stroke::new(1.0, p.subtle_fg));
            for (si, sp) in spans.iter().enumerate() {
                if let Some((_, t)) = sp[i] {
                    painter.circle(pos2(x, y_of(t, plot_r)), 4.0, p.series[c.series[si].slot], Stroke::new(2.0, p.card));
                }
            }
        }
    }
    if let (Some(i), Some(h)) = (hover, resp.hover_pos()) {
        let rows: Vec<_> = c
            .series
            .iter()
            .chain(&c.baseline)
            .map(|s| {
                let key = if c.baseline.as_ref().is_some_and(|b| std::ptr::eq(b, s)) { p.muted_fg } else { p.series[s.slot] };
                (key, s.label.clone(), s.values[i].map_or("—".into(), |v| fmt(v, c.fmt)))
            })
            .collect();
        tooltip(ui, h, &c.xs[i], &rows, p);
    }
}

/// One series: its last value; several: its name.
fn end_text(c: &Chart, si: usize, spans: &[Vec<Option<(f64, f64)>>]) -> String {
    if c.series.len() == 1 {
        spans[si].last().copied().flatten().map_or(String::new(), |(b, t)| fmt(t - b, c.fmt))
    } else {
        c.series[si].label.clone()
    }
}

/// Horizontal bars: a label column, bars from it, the value at the tip.
fn hbars(ui: &mut Ui, c: &Chart, p: &Palette) {
    let w = ui.available_width();
    let groups = if c.stack { 1 } else { c.series.len() };
    let thick = if groups == 1 { 16.0 } else { 12.0 };
    let row_h = (thick * groups as f32 + 2.0 * (groups - 1) as f32 + 12.0).max(26.0);
    let n = c.xs.len();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, row_h * n as f32), Sense::hover());
    let painter = ui.painter_at(rect);
    let label_w = (c.xs.iter().map(|s| text_w(ui, s, font(12.0))).fold(0.0, f32::max) + 12.0).min(w * 0.38);
    let spans = c.spans();
    let top = spans.iter().flatten().flatten().map(|(_, t)| *t).fold(0.0, f64::max).max(1e-9);
    let value_w = spans
        .iter()
        .flatten()
        .flatten()
        .map(|(b, t)| text_w(ui, &fmt(if c.stack { *t } else { t - b }, c.fmt), font(11.5)))
        .fold(0.0, f32::max)
        + 10.0;
    let x0 = rect.min.x + label_w;
    let span_w = (rect.max.x - value_w - x0).max(20.0);
    let hover = resp.hover_pos().map(|h| (((h.y - rect.min.y) / row_h) as usize).min(n - 1));
    for i in 0..n {
        let row = Rect::from_min_size(pos2(rect.min.x, rect.min.y + row_h * i as f32), vec2(w, row_h));
        if hover == Some(i) {
            painter.rect_filled(row, 4.0, p.muted.gamma_multiply(0.8));
        }
        let label = clip(ui, &c.xs[i], label_w - 12.0);
        painter.text(pos2(row.min.x + 2.0, row.center().y), Align2::LEFT_CENTER, label, font(12.0), p.foreground);
        let y_start = row.center().y - (thick * groups as f32 + 2.0 * (groups - 1) as f32) / 2.0;
        let mut tip = x0;
        for (si, sp) in spans.iter().enumerate() {
            let Some((b, t)) = sp[i] else { continue };
            let g = if c.stack { 0 } else { si };
            let y = y_start + g as f32 * (thick + 2.0);
            let gap = if c.stack && b != 0.0 { 2.0 } else { 0.0 };
            let (xa, xb) = (x0 + (b / top) as f32 * span_w + gap, x0 + (t / top) as f32 * span_w);
            let is_end = !c.stack || spans[si + 1..].iter().all(|o| o[i].is_none_or(|(ob, ot)| ot == ob));
            if xb - xa > 0.5 {
                bar(&painter, Rect::from_min_max(pos2(xa, y), pos2(xb, y + thick)), p.series[c.series[si].slot], if is_end { Side::Right } else { Side::None });
            }
            if !c.stack {
                painter.text(pos2(xb.max(x0) + 6.0, y + thick / 2.0), Align2::LEFT_CENTER, fmt(t - b, c.fmt), font(11.5), p.muted_fg);
            }
            tip = tip.max(xb);
        }
        if c.stack {
            let total = spans.iter().filter_map(|sp| sp[i]).map(|(_, t)| t).fold(0.0, f64::max);
            painter.text(pos2(tip + 6.0, row.center().y), Align2::LEFT_CENTER, fmt(total, c.fmt), font(11.5), p.muted_fg);
        }
    }
    painter.vline(x0.round() + 0.5, rect.y_range(), Stroke::new(1.0, p.input));
    if let (Some(i), Some(h)) = (hover, resp.hover_pos()) {
        let rows: Vec<_> = c.series.iter().map(|s| (p.series[s.slot], s.label.clone(), s.values[i].map_or("—".into(), |v| fmt(v, c.fmt)))).collect();
        tooltip(ui, h, &c.xs[i], &rows, p);
    }
}

/// Text cut with "…" to fit `max` points.
fn clip(ui: &Ui, s: &str, max: f32) -> String {
    if text_w(ui, s, font(12.0)) <= max {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while !t.is_empty() && text_w(ui, &format!("{t}…"), font(12.0)) > max {
        t.pop();
    }
    format!("{t}…")
}

/// A small line without axes; the last point is marked.
pub fn sparkline(ui: &mut Ui, values: &[Option<f64>], h: f32, p: &Palette) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let pts: Vec<(usize, f64)> = values.iter().enumerate().filter_map(|(i, v)| v.map(|v| (i, v))).collect();
    if pts.len() < 2 {
        return;
    }
    let (lo, hi) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), (_, v)| (a.min(*v), b.max(*v)));
    let span = if hi - lo < 1e-12 { 1.0 } else { hi - lo };
    let r = rect.shrink2(vec2(4.0, 4.0));
    let at = |i: usize, v: f64| pos2(r.min.x + r.width() * i as f32 / (values.len() - 1) as f32, r.max.y - ((v - lo) / span) as f32 * r.height());
    let line: Vec<Pos2> = pts.iter().map(|(i, v)| at(*i, *v)).collect();
    let last = *line.last().unwrap();
    ui.painter().add(PathShape::line(line, PathStroke::new(1.5, p.subtle_fg)));
    ui.painter().circle(last, 3.5, p.series[0], Stroke::new(1.5, p.card));
}

pub struct Stat {
    pub label: String,
    pub value: Option<f64>,
    pub fmt: Fmt,
    pub delta: Option<f64>,
    pub delta_label: String,
    pub good_down: bool,
    pub trend: Vec<Option<f64>>,
    /// A muted line under the value ("sem base", "US$ 0,69/dia").
    pub note: String,
    /// `progress: {value, max}`: the tile shows "value / max" over a meter.
    pub progress: Option<(Option<f64>, f64)>,
}

/// Temp data between a Fields grid and its Stat tiles: the row's height in, the tile's own height out.
pub const STAT_MIN: &str = "stat_min";
pub const STAT_H: &str = "stat_h";

impl Stat {
    pub fn parse(p: &Value) -> Stat {
        Stat {
            label: crate::native_app::text(&p["label"]),
            value: num(&p["value"]),
            fmt: Fmt::of(p),
            delta: num(&p["delta"]),
            delta_label: crate::native_app::text(&p["deltaLabel"]),
            good_down: p["good"] == "down",
            trend: p["trend"].as_array().map(|a| a.iter().take(60).map(num).collect()).unwrap_or_default(),
            note: crate::native_app::text(&p["note"]),
            progress: num(&p["progress"]["max"]).filter(|m| *m > 0.0).map(|m| (num(&p["progress"]["value"]).or(num(&p["value"])), m)),
        }
    }
}

pub fn stat(ui: &mut Ui, s: &Stat, p: &Palette) {
    let min_h = ui.data_mut(|d| d.remove_temp::<f32>(STAT_MIN.into())).unwrap_or(0.0);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::XL)
        .inner_margin(egui::Margin { left: 12, right: 12, top: 10, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(egui::Label::new(egui::RichText::new(&s.label).size(12.0).color(p.muted_fg)).truncate());
            let v = s.progress.map_or(s.value, |(v, _)| v);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // `text-[1.375rem] leading-7 font-semibold`
                let g = ui.painter().layout_job(LayoutJob::single_section(
                    v.map_or("—".into(), |v| fmt(v, s.fmt)),
                    TextFormat { font_id: semibold(22.0), color: p.foreground, line_height: Some(28.0), ..Default::default() },
                ));
                let (r, _) = ui.allocate_exact_size(vec2(g.size().x, 28.0), Sense::hover());
                ui.painter().galley(text_pos(r.left(), r.center().y, &g), g, p.foreground);
                if let Some((_, max)) = s.progress {
                    ui.add(egui::Label::new(egui::RichText::new(format!("/ {}", fmt(max, Fmt::Number))).size(12.0).color(p.muted_fg)).truncate());
                }
            });
            if let Some(d) = s.delta {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let up = d > 0.0;
                    let col = if d == 0.0 { p.muted_fg } else if up != s.good_down { p.good } else { p.bad };
                    if d != 0.0 {
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                        let icon = if up { Icon::ArrowUp } else { Icon::ArrowDown };
                        icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(12.0, 12.0)), icon, 12.0, col);
                    }
                    ui.label(egui::RichText::new(fmt_delta(d)).font(semibold(12.0)).color(col));
                });
            }
            if !s.delta_label.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(&s.delta_label).size(11.5).color(p.muted_fg)).truncate());
            }
            if !s.note.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(&s.note).size(11.5).color(p.muted_fg)).truncate());
            }
            if let Some((v, max)) = s.progress {
                // the meter: the track is a light step of the fill's hue
                ui.add_space(4.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, p.series[0].gamma_multiply(0.18));
                let f = (v.unwrap_or(0.0) / max).clamp(0.0, 1.0) as f32;
                if f > 0.0 {
                    let w = (r.width() * f).max(4.0);
                    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(w, r.height())), 2.0, p.series[0]);
                }
            }
            if s.trend.len() > 1 {
                ui.add_space(4.0); // pt-1
                sparkline(ui, &s.trend, 26.0, p);
            }
            let (top, used) = (ui.min_rect().top(), ui.min_rect().height());
            ui.data_mut(|d| d.insert_temp(STAT_H.into(), used));
            // not `set_min_height`: that one counts from the cursor
            ui.expand_to_include_y(top + min_h);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// chartProjection.ts's own arithmetic: eleven days 42.5 px apart are named every other one, as on the web.
    #[test]
    fn x_labels_are_as_dense_as_the_webs() {
        let days: Vec<String> = (1..=11).map(|d| format!("{d:02}/11")).collect();
        assert_eq!(label_step(&days, 42.5), 2);
        assert_eq!(label_step(&days, 53.0), 1);
        assert_eq!(label_step(&days, 10.0), 6);
        assert_eq!(label_step(&[], 40.0), 1);
    }

    /// The number is 22 px (CardStat's `text-[1.375rem]`), the box 10 + 8 px of padding and its border around the
    /// content, and the tiles of a row end level.
    #[test]
    fn a_stat_reads_as_the_webs() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let tile = |min: f32| {
            let s = Stat::parse(&json!({"label": "Últimos 7 dias", "value": 1.57, "delta": 0.83, "deltaLabel": "vs 7 dias antes"}));
            let (mut h, mut used) = (0.0, 0.0);
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.data_mut(|d| d.insert_temp(STAT_MIN.into(), min));
                h = ui.vertical(|ui| stat(ui, &s, &crate::theme::LIGHT)).response.rect.height();
                used = ui.data_mut(|d| d.remove_temp::<f32>(STAT_H.into())).unwrap();
            });
            out.textures_delta.clear();
            let number = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "1,57" => Some(t.galley.job.sections[0].format.font_id.size),
                _ => None,
            });
            (h, used, number)
        };
        let (h, used, number) = tile(0.0);
        assert_eq!(number, Some(22.0));
        assert!((h - used - 20.0).abs() < 0.5, "{h} around {used}");
        let (near, far) = (tile(used + 1.0).0, tile(100.0).0);
        assert!((near - h - 1.0).abs() < 0.1, "a neighbour 1 px taller makes it 1 px taller: {h} around {used}, then {near}");
        assert!((far - 120.0).abs() < 0.5, "{far}");
    }

    #[test]
    fn formats() {
        assert_eq!(fmt(1234.5, Fmt::Number), "1.234,5");
        assert_eq!(fmt(86892.0, Fmt::Number), "86.892");
        assert_eq!(fmt(0.183, Fmt::Number), "0,18");
        assert_eq!(fmt(-1234.0, Fmt::Number), "−1.234");
        assert_eq!(fmt(1234.5, Fmt::Compact), "1,2 mil");
        assert_eq!(fmt(86892.0, Fmt::Compact), "86,9 mil");
        assert_eq!(fmt(123456.0, Fmt::Compact), "123 mil");
        assert_eq!(fmt(2_500_000.0, Fmt::Compact), "2,5 mi");
        assert_eq!(fmt(999.0, Fmt::Compact), "999");
        assert_eq!(fmt(0.183, Fmt::Percent), "18%");
        assert_eq!(fmt(0.009, Fmt::Percent), "0,9%");
        assert_eq!(fmt(1234.5, Fmt::Currency("R$")), "R$ 1.234,50");
        assert_eq!(fmt(3.7724, Fmt::Currency("US$")), "US$ 3,77");
        assert_eq!(fmt_delta(0.1833), "+18%");
        assert_eq!(fmt_delta(-0.2655), "−27%");
        assert_eq!(fmt_delta(0.012), "+1,2%");
        assert_eq!(fmt_axis(20000.0, Fmt::Number, 40000.0), "20 mil");
        assert_eq!(x_label("2026-11-28"), "28/11");
        assert_eq!(x_label("/login"), "/login");
    }

    #[test]
    fn nice_ticks() {
        assert_eq!(ticks(0.0, 234.0, 4.0), (0.0, 300.0, 100.0));
        assert_eq!(ticks(0.0, 1119.0, 4.0), (0.0, 1500.0, 500.0));
        assert_eq!(ticks(0.0, 0.4, 4.0), (0.0, 0.4, 0.1));
        assert_eq!(ticks(0.0, 0.0, 4.0), (0.0, 1.0, 0.25));
        let (_, hi, s) = ticks(0.0, 9361.0, 4.0);
        assert_eq!((hi, s), (10000.0, 2500.0));
    }

    #[test]
    fn parse_and_stack() {
        let p = json!({"data": [{"d": "2026-11-27", "a": 1, "b": 2}, {"d": "2026-11-28", "a": 3, "b": null}],
                       "x": "d", "series": [{"field": "a", "label": "A"}, {"field": "b", "color": 5}], "stack": true});
        let c = Chart::parse(Kind::Bar, &p).unwrap();
        assert_eq!(c.xs, ["27/11", "28/11"]);
        assert_eq!((c.series[0].slot, c.series[1].slot, c.series[1].label.as_str()), (0, 4, "b"));
        assert!(c.legend);
        assert_eq!(c.spans()[1], [Some((1.0, 3.0)), None]);
        assert!(Chart::parse(Kind::Line, &json!({"data": [], "x": "d", "series": []})).is_err());
        let b = Chart::parse(Kind::Bar, &json!({"data": [{"d": 1, "a": 1, "p": 2}], "x": "d", "series": [{"field": "a"}], "baseline": {"field": "p", "label": "antes"}})).unwrap();
        assert_eq!(b.baseline.map(|s| (s.label, s.values)), Some(("antes".into(), vec![Some(2.0)])));
        let st = Stat::parse(&json!({"label": "k", "progress": {"value": 2.25, "max": 250}, "note": "n"}));
        assert_eq!((st.progress, st.note.as_str()), (Some((Some(2.25), 250.0)), "n"));
        let rows: Vec<_> = (0..61).map(|i| json!({"x": i, "v": i})).collect();
        assert!(Chart::parse(Kind::Bar, &json!({"data": rows, "x": "x", "series": [{"field": "v"}]})).is_err());
    }
}
