// Generates src/ds/tokens.rs from the vendored design-system sources:
//   assets/ds/studio-tokens.json  decocms/chat scripts/data/studio-tokens.json (the Studio CSS, captured with its sha256)
//   assets/ds/tailwind.css        decocms/chat web/styles/tailwind.css (the web's own tokens on top of the Studio's,
//                                 and the scales it redefines: radius, type, weights, spacing)
//
//   bun scripts/gen-tokens.ts           writes src/ds/tokens.rs
//   bun scripts/gen-tokens.ts --check   exits 1 when src/ds/tokens.rs is not what it would write
//
// Refresh: fetch both files again (assets/ds/README.md), run this, `cargo test` (src/ds/mod.rs checks the digests).
// Colors come from the web's CSS (what the browser paints); every one the Studio JSON also has must agree with it,
// or this stops: a web-only override is listed in WEB_OVERRIDES with the reason.

import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const JSON_PATH = "assets/ds/studio-tokens.json";
const CSS_PATH = "assets/ds/tailwind.css";
const SELF_PATH = "scripts/gen-tokens.ts";
const OUT_PATH = "src/ds/tokens.rs";

const read = (p: string) => readFileSync(join(ROOT, p));
const sha256 = (b: Buffer | string) => createHash("sha256").update(b).digest("hex");

// ---- the colors the app uses: [rust name, web variable without --vb-, what it is] --------------------------------
const COLORS: [string, string, string][] = [
  ["background", "background", "the room surface"],
  ["foreground", "foreground", "body text"],
  ["card", "card", "cards, menus drawn as cards"],
  ["card_foreground", "card-foreground", ""],
  ["popover", "popover", "menus, popovers"],
  ["popover_foreground", "popover-foreground", ""],
  ["muted", "muted", "quiet fills"],
  ["muted_foreground", "muted-foreground", "secondary text"],
  ["subtle_foreground", "subtle-foreground", "tertiary text"],
  ["accent", "accent", "hover fills"],
  ["accent_foreground", "accent-foreground", ""],
  ["border", "border", ""],
  ["hairline", "hairline", "translucent 1 px line"],
  ["input", "input", "field fills and strokes"],
  ["ring", "ring", "focus ring"],
  ["primary", "primary", ""],
  ["primary_foreground", "primary-foreground", ""],
  ["primary_hover", "primary-hover", ""],
  ["secondary", "secondary", ""],
  ["secondary_foreground", "secondary-foreground", ""],
  ["secondary_hover", "secondary-hover", ""],
  ["destructive", "destructive", ""],
  ["destructive_foreground", "destructive-foreground", ""],
  ["success", "success", ""],
  ["success_foreground", "success-foreground", ""],
  ["warning", "warning", ""],
  ["warning_foreground", "warning-foreground", ""],
  ["special", "special", ""],
  ["special_foreground", "special-foreground", ""],
  ["notice", "notice", ""],
  ["link", "link", ""],
  ["highlight", "highlight", ""],
  ["sidebar", "sidebar", "the chrome (rail, sidebar)"],
  ["sidebar_foreground", "sidebar-foreground", ""],
  ["sidebar_accent", "sidebar-accent", "sidebar hover/selected"],
  ["sidebar_accent_foreground", "sidebar-accent-foreground", ""],
  ["sidebar_border", "sidebar-border", ""],
  ["sidebar_ring", "sidebar-ring", ""],
  ["sidebar_primary", "sidebar-primary", ""],
  ["sidebar_primary_foreground", "sidebar-primary-foreground", ""],
  ["scrim", "scrim", "behind dialogs"],
  ["brand", "brand", "the lime"],
  ["brand_foreground", "brand-foreground", ""],
  ["brand_purple", "brand-purple-light", ""],
  ["brand_purple_text", "brand-purple-text", "purple as text"],
  ["brand_yellow", "brand-yellow-light", ""],
  ["chart_1", "chart-1", ""],
  ["chart_2", "chart-2", ""],
  ["chart_3", "chart-3", ""],
  ["chart_4", "chart-4", ""],
  ["chart_5", "chart-5", ""],
  ["series_1", "series-1", "card chart slot 1"],
  ["series_2", "series-2", ""],
  ["series_3", "series-3", ""],
  ["series_4", "series-4", ""],
  ["series_5", "series-5", ""],
  ["series_6", "series-6", ""],
  ["series_7", "series-7", ""],
  ["series_8", "series-8", ""],
  ["agent_claude", "agent-claude", ""],
  ["agent_claude_text", "agent-claude-text", ""],
  ["agent_codex", "agent-codex", ""],
  ["agent_gemini", "agent-gemini", ""],
  ["agent_gemini_text", "agent-gemini-text", ""],
  ["agent_cursor", "agent-cursor", ""],
  ["agent_copilot", "agent-copilot", ""],
  ["agent_copilot_text", "agent-copilot-text", ""],
];

// Web variables whose value differs from the Studio JSON on purpose (none today).
const WEB_OVERRIDES: Record<string, string> = {};

// ---- CSS parsing ---------------------------------------------------------------------------------------------------
const cssText = read(CSS_PATH).toString("utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** The declarations of the first top-level block whose selector is exactly `selector` (whitespace-normalized). */
function block(selector: string): Map<string, string> {
  const want = selector.replace(/\s+/g, " ").trim();
  let depth = 0;
  let start = 0;
  for (let i = 0; i < cssText.length; i++) {
    const c = cssText[i];
    if (c === "{") {
      if (depth === 0) {
        const head = cssText.slice(start, i).replace(/\s+/g, " ").trim();
        if (head === want) return decls(body(i));
      }
      depth++;
    } else if (c === "}") {
      depth--;
      if (depth === 0) start = i + 1;
    } else if (c === ";" && depth === 0) {
      start = i + 1;
    }
  }
  throw new Error(`no block ${selector} in ${CSS_PATH}`);
}

/** The text between the `{` at `open` and its matching `}`, nested blocks removed. */
function body(open: number): string {
  let depth = 0;
  let out = "";
  for (let i = open; i < cssText.length; i++) {
    const c = cssText[i];
    if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) return out;
    } else if (depth === 1) out += c;
  }
  throw new Error("unclosed block");
}

function decls(text: string): Map<string, string> {
  const m = new Map<string, string>();
  for (const d of text.split(";")) {
    const i = d.indexOf(":");
    if (i < 0) continue;
    const k = d.slice(0, i).trim();
    if (k.startsWith("--")) m.set(k, d.slice(i + 1).replace(/\s+/g, " ").trim());
  }
  return m;
}

const light = block(":root");
const dark = block(':root[data-theme="dark"], .dark');
const theme = block("@theme inline");

/** `v` with every var(--x[, fallback]) replaced from `scopes` (first that has it). */
function resolve(v: string, scopes: Map<string, string>[]): string {
  for (let n = 0; n < 20 && v.includes("var("); n++) {
    v = v.replace(/var\((--[\w-]+)(?:,\s*([^()]*))?\)/g, (_, name: string, fb?: string) => {
      for (const s of scopes) if (s.has(name)) return s.get(name)!;
      if (fb !== undefined) return fb.trim();
      throw new Error(`undefined ${name}`);
    });
  }
  return v;
}

// ---- colors --------------------------------------------------------------------------------------------------------
type Rgba = [number, number, number, number]; // 0-255, alpha 0-255

function srgbGamma(x: number): number {
  return x <= 0.0031308 ? 12.92 * x : 1.055 * Math.pow(x, 1 / 2.4) - 0.055;
}
const byte = (x: number) => Math.round(Math.min(1, Math.max(0, x)) * 255);

function oklch(L: number, C: number, H: number): [number, number, number] {
  const a = C * Math.cos((H * Math.PI) / 180);
  const b = C * Math.sin((H * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
  const g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
  const bb = -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s;
  return [byte(srgbGamma(r)), byte(srgbGamma(g)), byte(srgbGamma(bb))];
}

const num = (s: string) => (s.endsWith("%") ? parseFloat(s) / 100 : parseFloat(s));

function color(v: string): Rgba {
  v = v.trim();
  let m = v.match(/^#([0-9a-f]{3,8})$/i);
  if (m) {
    let h = m[1];
    if (h.length <= 4) h = [...h].map((c) => c + c).join("");
    const n = (i: number) => parseInt(h.slice(i, i + 2), 16);
    return [n(0), n(2), n(4), h.length === 8 ? n(6) : 255];
  }
  m = v.match(/^oklch\(\s*([\d.]+%?)\s+([\d.]+)\s+([\d.]+)\s*(?:\/\s*([\d.]+%?))?\s*\)$/i);
  if (m) {
    const [r, g, b] = oklch(num(m[1]), parseFloat(m[2]), parseFloat(m[3]));
    return [r, g, b, m[4] ? byte(num(m[4])) : 255];
  }
  m = v.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)\s*(?:[/,]\s*([\d.]+%?))?\s*\)$/i);
  if (m) return [+m[1], +m[2], +m[3], m[4] ? byte(num(m[4])) : 255];
  throw new Error(`unsupported color ${v}`);
}

const hex = (c: Rgba) =>
  "#" + c.map((x, i) => (i === 3 && x === 255 ? "" : x.toString(16).padStart(2, "0"))).join("");

const studio = JSON.parse(read(JSON_PATH).toString("utf8")) as {
  url: string;
  capturedAt: string;
  sha256: string;
  light: Record<string, string>;
  darkOverrides: Record<string, string>;
};
const studioScopes = (mode: "light" | "dark") => {
  const l = new Map(Object.entries(studio.light));
  return mode === "light" ? [l] : [new Map(Object.entries(studio.darkOverrides)), l];
};

// the digest sits in a comment, so it is read from the raw file (cssText has comments stripped)
const cssDigest = read(CSS_PATH).toString("utf8").match(/Studio source digest: ([0-9a-f]{64})/)?.[1];
if (cssDigest !== studio.sha256) {
  throw new Error(`${CSS_PATH} was built from Studio ${cssDigest}, ${JSON_PATH} is ${studio.sha256}: fetch both again`);
}

const problems: string[] = [];
const rows = COLORS.map(([rust, web, doc]) => {
  const v = `--vb-${web}`;
  const pick = (mode: "light" | "dark") => {
    const scopes = mode === "light" ? [light] : [dark, light];
    const raw = scopes.find((s) => s.has(v))?.get(v);
    if (raw === undefined) throw new Error(`${v} is not in ${CSS_PATH}`);
    const c = color(resolve(raw, scopes));
    const sk = `--${web}`;
    if (sk in studio.light && !(web in WEB_OVERRIDES)) {
      const ss = studioScopes(mode);
      const sraw = ss.find((s) => s.has(sk))!.get(sk)!;
      const sc = color(resolve(sraw, ss));
      if (hex(sc) !== hex(c)) problems.push(`${mode} ${web}: web ${hex(c)} ≠ Studio ${hex(sc)}`);
    }
    return c;
  };
  return { rust, web, doc, light: pick("light"), dark: pick("dark") };
});
if (problems.length) throw new Error("web and Studio disagree (add to WEB_OVERRIDES with a reason):\n" + problems.join("\n"));

// ---- scales --------------------------------------------------------------------------------------------------------
const themeScopes = [theme, light];
/** px from rem/px/em-less numbers (1rem = 16 px). */
function px(v: string): number {
  v = resolve(v, themeScopes).trim();
  if (v.endsWith("rem")) return parseFloat(v) * 16;
  if (v.endsWith("px")) return parseFloat(v);
  if (/^[\d.]+$/.test(v)) return parseFloat(v);
  throw new Error(`not a length: ${v}`);
}

const RADII: [string, string][] = [
  ["NONE", "none"], ["XS", "xs"], ["SM", "sm"], ["MD", "md"], ["LG", "lg"], ["XL", "xl"], ["XL2", "2xl"],
  ["XL3", "3xl"], ["XL4", "4xl"], ["FULL", "full"], ["CONTROL", "control"], ["SURFACE", "surface"], ["BUTTON", "button"],
];
const radii = RADII.map(([rust, k]) => {
  const v = theme.get(`--radius-${k}`);
  if (v === undefined) throw new Error(`--radius-${k} missing`);
  return { rust, k, px: px(v) };
});

const TEXTS: [string, string][] = [
  ["XS2", "2xs"], ["XS", "xs"], ["SM", "sm"], ["BASE", "base"], ["LG", "lg"], ["XL", "xl"], ["XL2", "2xl"],
  ["XL3", "3xl"], ["XL4", "4xl"], ["XL5", "5xl"],
];
const texts = TEXTS.map(([rust, k]) => {
  const size = theme.get(`--text-${k}`);
  const lh = theme.get(`--text-${k}--line-height`);
  const ls = theme.get(`--text-${k}--letter-spacing`) ?? "0em";
  if (size === undefined || lh === undefined) throw new Error(`--text-${k} incomplete`);
  const s = px(size);
  const lhv = resolve(lh, themeScopes).trim();
  const line = /^[\d.]+$/.test(lhv) ? s * parseFloat(lhv) : px(lhv);
  const lsv = resolve(ls, themeScopes).trim();
  if (!lsv.endsWith("em")) throw new Error(`letter-spacing ${lsv}`);
  return { rust, k, size: s, line, tracking: parseFloat(lsv) };
});

const WEIGHTS: [string, string][] = [
  ["LIGHT", "light"], ["REGULAR", "normal"], ["MEDIUM", "medium"], ["SEMIBOLD", "semibold"], ["BOLD", "bold"],
];
const weights = WEIGHTS.map(([rust, k]) => {
  const v = theme.get(`--font-weight-${k}`);
  if (v === undefined) throw new Error(`--font-weight-${k} missing`);
  return { rust, k, w: parseInt(v, 10) };
});
const spacing = px(theme.get("--spacing")!);

// ---- output --------------------------------------------------------------------------------------------------------
const f = (n: number) => (Number.isInteger(n) ? `${n}.0` : `${+n.toFixed(4)}`);
const rgba = (c: Rgba) =>
  c[3] === 255
    ? `Color32::from_rgb(0x${c[0].toString(16).padStart(2, "0")}, 0x${c[1].toString(16).padStart(2, "0")}, 0x${c[2].toString(16).padStart(2, "0")})`
    : `Color32::from_rgba_unmultiplied_const(0x${c[0].toString(16).padStart(2, "0")}, 0x${c[1].toString(16).padStart(2, "0")}, 0x${c[2].toString(16).padStart(2, "0")}, 0x${c[3].toString(16).padStart(2, "0")})`;

const sources: [string, string][] = [JSON_PATH, CSS_PATH, SELF_PATH].map((p) => [p, sha256(read(p))]);

const L: string[] = [];
L.push("// @generated by scripts/gen-tokens.ts — do not edit by hand.");
L.push("// Regenerate: `bun scripts/gen-tokens.ts` (sources and how to refresh them: assets/ds/README.md).");
L.push(`// Studio CSS: ${studio.url} (captured ${studio.capturedAt}, sha256 ${studio.sha256}).`);
L.push("// `cargo test` (src/ds/mod.rs) fails when this file, its sources or the generator drift apart.");
L.push("");
L.push("#![allow(dead_code)] // a token table: the app does not use every token (yet)");
L.push("");
L.push("use egui::Color32;");
L.push("");
L.push("/// sha256 of the Studio CSS the tokens were captured from (studio-tokens.json `sha256`, tailwind.css's digest).");
L.push(`pub const STUDIO_SHA256: &str = "${studio.sha256}";`);
L.push("");
L.push("/// sha256 of each input this file was generated from (path from the repo root).");
L.push(`pub const SOURCES: [(&str, &str); ${sources.length}] = [`);
for (const [p, h] of sources) L.push(`    ("${p}", "${h}"),`);
L.push("];");
L.push("");
L.push("/// Every color token of one theme, named as the web's CSS variable (`--vb-<name>`, `_` for `-`).");
L.push("#[derive(Clone, Copy, Debug, PartialEq)]");
L.push("pub struct Colors {");
for (const r of rows) {
  L.push(`    /// \`--vb-${r.web}\`${r.doc ? `: ${r.doc}` : ""}.`);
  L.push(`    pub ${r.rust}: Color32,`);
}
L.push("}");
L.push("");
for (const mode of ["light", "dark"] as const) {
  L.push(`/// ${mode === "light" ? "Light (`:root`)" : "Dark (`:root[data-theme=dark]`)"}.`);
  L.push(`pub const ${mode.toUpperCase()}: Colors = Colors {`);
  for (const r of rows) L.push(`    ${r.rust}: ${rgba(r[mode])}, // ${hex(r[mode])}`);
  L.push("};");
  L.push("");
}
L.push(`/// Each token's web name, in declaration order (the gallery's swatches).`);
L.push(`pub const COLOR_NAMES: [&str; ${rows.length}] = [`);
for (const r of rows) L.push(`    "${r.web}",`);
L.push("];");
L.push("");
L.push("impl Colors {");
L.push("    /// (web name, color) for every token, in `COLOR_NAMES` order.");
L.push(`    pub fn all(&self) -> [(&'static str, Color32); ${rows.length}] {`);
L.push("        [");
for (const r of rows) L.push(`            ("${r.web}", self.${r.rust}),`);
L.push("        ]");
L.push("    }");
L.push("}");
L.push("");
L.push("/// Corner radius in px (the web's `rounded-*`; button = pill, egui clamps it to half the height).");
L.push("pub mod radius {");
for (const r of radii) L.push(`    /// \`rounded-${r.k}\`\n    pub const ${r.rust}: f32 = ${f(r.px)};`);
L.push(`    pub const SCALE: [(&str, f32); ${radii.length}] = [`);
for (const r of radii) L.push(`        ("${r.k}", ${r.rust}),`);
L.push("    ];");
L.push("}");
L.push("");
L.push("/// A step of the type scale: size and line height in px, tracking in em.");
L.push("#[derive(Clone, Copy, Debug, PartialEq)]");
L.push("pub struct Text {");
L.push("    pub size: f32,");
L.push("    pub line_height: f32,");
L.push("    pub tracking_em: f32,");
L.push("}");
L.push("");
L.push("/// The web's `text-*` (its own scale: 2xs 11/16, base 15/23…).");
L.push("pub mod text {");
L.push("    use super::Text;");
for (const t of texts)
  L.push(`    /// \`text-${t.k}\`\n    pub const ${t.rust}: Text = Text { size: ${f(t.size)}, line_height: ${f(t.line)}, tracking_em: ${f(t.tracking)} };`);
L.push(`    pub const SCALE: [(&str, Text); ${texts.length}] = [`);
for (const t of texts) L.push(`        ("${t.k}", ${t.rust}),`);
L.push("    ];");
L.push("}");
L.push("");
L.push("/// Font weights (the web's: `font-semibold` is 500, `font-bold` 600).");
L.push("pub mod weight {");
for (const w of weights) L.push(`    /// \`font-${w.k}\`\n    pub const ${w.rust}: u16 = ${w.w};`);
L.push(`    pub const SCALE: [(&str, u16); ${weights.length}] = [`);
for (const w of weights) L.push(`        ("${w.k}", ${w.rust}),`);
L.push("    ];");
L.push("}");
L.push("");
L.push("/// Tailwind's spacing unit in px (`p-1` = 1 × this).");
L.push(`pub const SPACING: f32 = ${f(spacing)};`);

const bodyText = L.join("\n") + "\n";
const out = bodyText + `// body-sha256: ${sha256(bodyText)}\n`;

if (process.argv.includes("--check")) {
  const now = read(OUT_PATH).toString("utf8");
  if (now !== out) {
    console.error(`${OUT_PATH} is out of date: run bun ${SELF_PATH}`);
    process.exit(1);
  }
  console.log(`${OUT_PATH} is up to date`);
} else {
  writeFileSync(join(ROOT, OUT_PATH), out);
  console.log(`wrote ${OUT_PATH}: ${rows.length} colors, ${radii.length} radii, ${texts.length} text steps, ${weights.length} weights`);
}
