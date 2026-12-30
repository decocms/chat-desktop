// Pixel parity, web × desktop, region by region (checks in bench/parity.checks.ts).
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/parity.ts [--only a,b] [--theme light,dark]
//       [--run <name>] [--scale 1|2] [--keep]
//
// Each check, in each theme: the web (Playwright, reduced motion, pt-BR) and the desktop (DECO_SCREENSHOT with
// DECO_PARITY=1, which also writes the rects it marked) show the same seeded room at the same window size. Both
// pictures are scaled to `--scale` px per point (default 1), cropped to the region (or its ink, `ink`), masked, and
// compared:
//   - size: the region's width and height in points within ±sizeTol (default 2);
//   - pixels: both blurred by `blur` px (default 1: egui and Chromium raster glyphs differently at 1×), aligned
//     top-left, pixelmatch's YIQ colour distance (threshold 0.1) with its anti-aliasing test; with `shift` (default 0,
//     text 1) a pixel that matches that many px away is a match. Mismatch % = differing pixels / compared pixels, the
//     compared ones being those with ink on either side or differing (matching flat background and masks left out, so
//     a moved icon in an empty box is not diluted). Passes at ≤ maxMismatch (default 3 %).
// Writes shots/parity/<run>/<check>-<theme>/{web,desk,diff,side}.png and shots/parity/<run>/report.md. Exits 1 when a
// check fails, unless the check carries `known` (a gap written down, reported as ⚠️).
// Test data only: a local chat Worker (DEV_EMAIL ana@example.test, loopback), no real token.
import { createRequire } from "node:module";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { $ } from "bun";
import { startRef, seeder, say } from "./ref";
import { CHECKS, type ParityCheck } from "./parity.checks";
import { compareInPage, type Compared } from "./parity.compare";
// types only (erased when run): playwright itself comes from the web checkout, by createRequire below
import type * as Playwright from "playwright";
import type { Page } from "playwright";

const ROOT = resolve(import.meta.dir, "..");
const arg = (k: string) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : undefined; };
const RUN = arg("--run") ?? new Date().toISOString().replace(/[-:]/g, "").replace("T", "-").slice(0, 15);
const OUT = join(ROOT, "shots/parity", RUN);
const SCALE = Number(arg("--scale") ?? 1);
// the compare's defaults (a check may set its own): see the header
const SHIFT = 0, BLUR = 1;
const THEMES = (arg("--theme") ?? "light,dark").split(",") as ("light" | "dark")[];
const only = arg("--only")?.split(",");
const checks = CHECKS.filter((c) => !only || only.includes(c.name));
if (!checks.length) throw new Error(`no check named ${only}: ${CHECKS.map((c) => c.name).join(", ")}`);
const W = 1360, H = 860;
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8876);
const GIT_REF = process.env.DECO_BENCH_REF ?? "origin/main";
mkdirSync(OUT, { recursive: true });

// ---------- reference Worker and its seed ----------
const webDir = join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`);
const ref = await startRef({ port: PORT, dir: webDir, src: process.env.DECO_BENCH_WEB, gitRef: GIT_REF, log: join(ROOT, "bench/out/parity-worker.log") });
const { base } = ref;
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof Playwright;

const browser = await chromium.launch({ args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
const PT = { locale: "pt-BR", timezoneId: Intl.DateTimeFormat().resolvedOptions().timeZone };

// a room of its own: an agent's message, then ana's (the newest row: a person's, with its header); a --keep'd Worker
// keeps it between runs
const seedFile = join(ROOT, "bench/out/parity-seed.json");
/** The waits room's thread (a fixed id, as the bench's epics). */
const WAITS_THREAD = "5a175e00";
let seed: { room: string; waits?: string; home: string; personFile: string; threads?: string[] } | null = existsSync(seedFile) ? JSON.parse(readFileSync(seedFile, "utf8")) : null;
const rooms = async () => ((await (await fetch(`${base}/api/me`)).json()) as any).books ?? [];
// reseeded when a room it names is gone (a fresh Worker), the waits room included
const seeded = async () => { const ids = new Set((await rooms()).map((b: any) => b.id)); return !!seed?.waits && !!seed.threads && ids.has(seed.room) && ids.has(seed.waits); };
if (!(await seeded())) {
  const ctx0 = await browser.newContext(PT);
  await ctx0.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
  const page0 = await ctx0.newPage();
  const { newRoom, commands, agentToken, agent, writeHome } = seeder(base, page0);
  const room = await newRoom("Sala de paridade");
  const token = await agentToken();
  await agent(token, "post", { room_id: room, thread: "main", text: "Bom dia! A revisão está pronta." });
  // the sidebar's rows (inbox): three threads, each newer than the one before — one only made, one where ana wrote,
  // one made last — so both sides list them by the latest interaction, newest first (#961): Plano, Revisão, Ideias
  const threads = ["c0ffee01", "c0ffee02", "c0ffee03"];
  await commands(room, [{ t: "epic", id: threads[0], title: "Ideias soltas" }]);
  await commands(room, [{ t: "epic", id: threads[1], title: "Revisão do layout" }, say(threads[1], "Subi os ajustes do espaçamento.")]);
  await commands(room, [{ t: "epic", id: threads[2], title: "Plano da semana" }]);
  await commands(room, [say("main", "Tudo certo por aqui. Mando o resumo da paridade agora.")]);
  // the waits bar's room (waits.*): a thread with ana's task in review, a t<task> wait for her (src/book.ts
  // epicsChanged, src/reviewWaits.ts), made by the room itself (a mention's m needs the LLM pass the local Worker has not)
  const waits = await newRoom("Sala da espera");
  await commands(waits, [{ t: "epic", id: WAITS_THREAD, title: "Resumo pro time" }, { t: "task.add", epic: WAITS_THREAD, title: "Revisar o resumo antes de enviar pro time" }]);
  const me = (await (await fetch(`${base}/api/me`)).json()) as any;
  // the task just added, by room.get (retried a moment: the room's answer may come before its epics show it)
  let task: string | undefined;
  for (let i = 0; i < 20 && !task; i++) {
    const got = await page0.evaluate(async ({ room, thread }) => {
      const r = await fetch("/api/rpc", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "room.get", params: { room, thread } }) });
      return ((await r.json()) as any).result;
    }, { room: waits, thread: WAITS_THREAD });
    task = got?.epics?.find((e: any) => e.id === WAITS_THREAD)?.tasks?.[0]?.id;
    if (!task) await Bun.sleep(250);
  }
  if (!task) throw new Error(`seed: no task in the waits room's thread ${WAITS_THREAD} after task.add (room.get, 5 s)`);
  await commands(waits, [{ t: "task.assign", id: task, owner: me.email }, { t: "task.status", id: task, status: "review" }]);
  const person = (await agentToken("person offline_access").catch(() => null)) ?? { access_token: token };
  const home = join(ROOT, "bench/out/parity-home");
  const personFile = writeHome(home, token, person);
  await ctx0.close();
  seed = { room, waits, home, personFile, threads };
  writeFileSync(seedFile, JSON.stringify(seed));
}
const S = seed!;

// ---------- capture ----------
type Box = { x: number; y: number; w: number; h: number };
type Shot = { png: Buffer; ppp: number; region: Box | null; masks: Box[] };

async function webShot(c: ParityCheck, theme: string): Promise<Shot> {
  const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2, colorScheme: theme as any, reducedMotion: "reduce", ...PT });
  await ctx.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
  // the doc pane closed on both sides (desktop: DECO_DOC=0)
  await ctx.addInitScript(() => { try { localStorage.setItem("vb.docClosed", "1"); } catch {} });
  const page = await ctx.newPage();
  await page.goto(c.room === "waits" ? `${base}/b/${S.waits}?t=${WAITS_THREAD}` : `${base}/b/${S.room}`, { waitUntil: "networkidle" });
  // the waits room's thread has no message: its pill says it loaded
  await page.locator(c.room === "waits" ? "[data-ask-pill]" : "[data-chat-message]").first().waitFor({ timeout: 20000 });
  await c.webState?.(page);
  // at rest: nothing hovered, nothing focused (no caret, no focus ring), fonts loaded
  await page.mouse.move(1, H - 1);
  await page.evaluate(async () => { (document.activeElement as HTMLElement | null)?.blur?.(); await document.fonts.ready; });
  await page.waitForTimeout(800);
  const png = await page.screenshot();
  const { region, masks } = await page.evaluate(({ sel, masks, text }) => {
    const shown = (e: Element) => (e as HTMLElement).offsetParent !== null || getComputedStyle(e).position === "fixed";
    const rect = (r: DOMRect) => ({ x: r.x, y: r.y, w: r.width, h: r.height });
    const box = (e: Element) => rect(e.getBoundingClientRect());
    const el = [...document.querySelectorAll(sel)].filter(shown).at(-1);
    if (!el) return { region: null, masks: [] };
    // "text": the box of the element's text itself (its lines), not the block it sits in
    const range = document.createRange();
    range.selectNodeContents(el);
    return { region: text ? rect(range.getBoundingClientRect()) : box(el), masks: masks.flatMap((m) => [...el.querySelectorAll(m)].filter(shown).map(box)) };
  }, { sel: c.web, masks: c.mask?.web ?? [], text: c.webBox === "text" });
  await ctx.close();
  return { png, ppp: 2, region, masks };
}

// DECO_BIN: a copy of this branch's build (a shared CARGO_TARGET_DIR's binary may be another branch's by now)
const BIN = process.env.DECO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "debug/deco-chat-desktop");
async function deskShot(c: ParityCheck, theme: string, dir: string): Promise<Shot | null> {
  const file = join(dir, "desk-full.png");
  rmSync(file, { force: true });
  rmSync(`${file}.rects.json`, { force: true });
  const p = Bun.spawn([BIN], {
    env: {
      ...process.env, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", DECO_ACTIVE_CONVOS: "0", VIBEBOOK_HOME: S.home, DECO_PERSON_FILE: S.personFile, DECO_ORIGIN: base,
      DECO_ROOM: c.room === "waits" ? S.waits! : S.room, ...(c.room === "waits" ? { DECO_EPIC: WAITS_THREAD } : {}), DECO_SIZE: `${W}x${H}`, DECO_THEME: theme, DECO_DOC: "0", DECO_SCREENSHOT: file, DECO_PARITY: "1", ...c.deskEnv,
    },
    stdout: "pipe", stderr: "pipe",
  });
  const t = setTimeout(() => p.kill(9), 60000); // a hung run: killed at 60 s
  const err = await new Response(p.stderr).text();
  await p.exited;
  clearTimeout(t);
  if (!existsSync(file) || !existsSync(`${file}.rects.json`)) {
    console.log(`desktop ${c.name} ${theme}: no shot\n${err.slice(-600)}`);
    return null;
  }
  const j = JSON.parse(readFileSync(`${file}.rects.json`, "utf8")) as { ppp: number; rects: Record<string, [number, number, number, number]> };
  const box = (k: string) => { const r = j.rects[k]; return r ? { x: r[0], y: r[1], w: r[2], h: r[3] } : null; };
  const png = readFileSync(file);
  rmSync(file, { force: true });
  rmSync(`${file}.rects.json`, { force: true });
  return { png, ppp: j.ppp, region: box(c.desk ?? c.name), masks: (c.mask?.desk ?? []).map(box).filter((b): b is Box => !!b) };
}

// ---------- compare (in the browser: it decodes and scales PNGs, no extra deps) ----------
const cmpPage = await (await browser.newContext()).newPage();
async function compare(c: ParityCheck, web: Shot, desk: Shot | null): Promise<Compared> {
  const opt = { scale: SCALE, threshold: c.threshold ?? 0.1, shift: c.shift ?? SHIFT, blur: c.blur ?? BLUR, ink: !!c.ink };
  return cmpPage.evaluate(compareInPage, {
    web: { png: web.png.toString("base64"), ppp: web.ppp, region: web.region!, masks: web.masks },
    desk: desk && desk.region ? { png: desk.png.toString("base64"), ppp: desk.ppp, region: desk.region, masks: desk.masks } : null,
    opt,
  });
}

// ---------- run ----------
if (!process.env.DECO_BIN) await $`cargo build`.cwd(ROOT).quiet();
type Row = { check: string; theme: string; web: string; desk: string; dSize: string; at: string; mismatch: string; pass: boolean; why: string; known?: string };
const rows: Row[] = [];
const fmt = (s: [number, number] | null) => (s ? `${+s[0].toFixed(1)}×${+s[1].toFixed(1)}` : "–");
for (const c of checks)
  for (const theme of THEMES) {
    const dir = join(OUT, `${c.name}-${theme}`);
    mkdirSync(dir, { recursive: true });
    await ref.ensureUp();
    const web = await webShot(c, theme);
    if (!web.region) {
      rows.push({ check: c.name, theme, web: "–", desk: "–", dSize: "–", at: "–", mismatch: "–", pass: false, why: `web: nothing matches ${c.web}`, known: c.known });
      continue;
    }
    const desk = await deskShot(c, theme, dir);
    const r = await compare(c, web, desk);
    for (const [f, b64] of Object.entries(r.files)) writeFileSync(join(dir, f), Buffer.from(b64, "base64"));
    const tol = c.sizeTol ?? 2, max = c.maxMismatch ?? 3;
    const dw = r.deskSize ? r.deskSize[0] - r.webSize[0] : NaN, dh = r.deskSize ? r.deskSize[1] - r.webSize[1] : NaN;
    const sizeOk = Math.abs(dw) <= tol && Math.abs(dh) <= tol;
    const why = !desk ? "desktop: no screenshot" : !desk.region ? `desktop: no mark "${c.desk ?? c.name}"`
      : [!sizeOk && `size off by more than ±${tol}`, r.mismatch > max && `mismatch over ${max} %`].filter(Boolean).join("; ");
    const row = {
      check: c.name, theme, web: fmt(r.webSize), desk: fmt(r.deskSize), dSize: r.deskSize ? `${+dw.toFixed(1)}, ${+dh.toFixed(1)}` : "–",
      // where each side has it (points from the window's top-left): a size gap and its cause side by side
      at: desk?.region ? `${+web.region.x.toFixed(1)},${+web.region.y.toFixed(1)} → ${+desk.region.x.toFixed(1)},${+desk.region.y.toFixed(1)}` : "–",
      mismatch: `${r.mismatch} % (≤ ${max})`, pass: !why, why, known: c.known,
    };
    rows.push(row);
    console.log(`${row.pass ? "pass" : row.known ? "known" : "FAIL"}  ${c.name} ${theme}  web ${row.web}  desk ${row.desk}  Δ ${row.dSize}  at ${row.at}  ${row.mismatch}  ${why}`);
  }
await browser.close();
if (!process.argv.includes("--keep")) await ref.stop();

const failed = rows.filter((r) => !r.pass && !r.known).length;
const known = rows.filter((r) => !r.pass && r.known).length;
const result = (r: Row) =>
  r.pass ? (r.known ? "✅ pass — the known gap is closed: drop `known`" : "✅ pass") : r.known ? `⚠️ known: ${r.why} — ${r.known}` : `❌ ${r.why}`;
const md = [
  `# Pixel parity — ${RUN}`,
  "",
  `${rows.length - failed - known} of ${rows.length} pass, ${known} known gaps, ${failed} failing · ${W}×${H} window · ${SCALE}× px per point · web ${GIT_REF} on ${base}`,
  "",
  "| region | theme | size web | size desk | Δsize (w, h) | at web → desk | mismatch | result |",
  "|---|---|---|---|---|---|---|---|",
  ...rows.map((r) => `| ${r.check} | ${r.theme} | ${r.web} | ${r.desk} | ${r.dSize} | ${r.at} | ${r.mismatch} | ${result(r)} |`),
  "",
  "Per check: `<region>-<theme>/web.png`, `desk.png`, `diff.png` (red: different; yellow: anti-aliasing or within the",
  "check's shift, not counted; grey: masked) and `side.png` (web | desktop | diff). Mismatch is over the pixels with ink",
  "on either side (or differing); size is the region's (the ink's for text) in points.",
].join("\n");
writeFileSync(join(OUT, "report.md"), md + "\n");
console.log(`\n${rows.length - failed - known} pass, ${known} known, ${failed} failing → ${join(OUT, "report.md")}`);
process.exit(failed ? 1 : 0);
