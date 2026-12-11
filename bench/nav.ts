// Navigation, web × desktop (src/room_menu.rs, src/palette.rs, …): seeds rooms on the reference Worker (one of ana's,
// one bia owns with ana in it and news from bia, a DM), then captures named states on both sides into `shots/`
// (web-<state>-<theme>.png, desk-<state>-<theme>.png and the pair side by side, pair-<state>-<theme>.png).
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/nav.ts [--only menu,edit,…] [--theme light|dark] [--keep] [--web-only]
//
// The web is driven with Playwright to the state; the desktop runs with DECO_NAV=<state> (main.rs holds that state
// open for the screenshot). Test data only: a local chat Worker (DEV_EMAIL ana@example.test, loopback).
import { createRequire } from "node:module";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { startRef, seeder, say } from "./ref";
// types only (erased when run): playwright itself is loaded at runtime from the web checkout, by createRequire below
import type * as Playwright from "playwright";
import type { Page } from "playwright";

const ROOT = resolve(import.meta.dir, "..");
const OUT = join(ROOT, "shots");
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8811);
const GIT_REF = process.env.DECO_BENCH_REF ?? "origin/main";
const arg = (k: string) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : undefined; };
mkdirSync(OUT, { recursive: true });
const webDir = join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`);
const ref = await startRef({ port: PORT, dir: webDir, src: process.env.DECO_BENCH_WEB, gitRef: GIT_REF, log: join(ROOT, "bench/out/nav-worker.log") });
const { base } = ref;
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof Playwright;
const browser = await chromium.launch({ args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
const PT = { locale: "pt-BR", timezoneId: Intl.DateTimeFormat().resolvedOptions().timeZone };
const BIA = "bia@example.test";
const asWho = (email?: string) => ({ origin: base, "content-type": "application/json", ...(email ? { cookie: `dev_as=${email}` } : {}) });
const post = async (p: string, body: unknown, email?: string) => {
  const r = await fetch(base + p, { method: "POST", headers: asWho(email), body: JSON.stringify(body) });
  if (!r.ok) throw new Error(`${p} ${r.status} ${await r.text()}`);
  return r.json().catch(() => ({})) as Promise<any>;
};
const me = async () => (await fetch(`${base}/api/me`)).json() as Promise<any>;

// ---------- seed once per Worker (a --keep'd Worker keeps its rooms) ----------
const seedFile = join(ROOT, "bench/out/nav-seed.json");
let seed: { room: string; loose: string; bias: string; dm: string; home: string; personFile: string; review: string } | null =
  existsSync(seedFile) ? JSON.parse(readFileSync(seedFile, "utf8")) : null;
if (!seed || !seed.review || !(await me()).books?.some((b: any) => b.id === seed!.room)) {
  const ctx0 = await browser.newContext(PT);
  await ctx0.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
  const page0 = await ctx0.newPage();
  const { newRoom, commands, agentToken, writeHome } = seeder(base, page0);
  const room = await newRoom("Sala de bench");
  const loose = await newRoom("Avulsa");
  await commands(room, [say("main", "Uma sala pra testar a navegação."), say("main", "Segunda linha da conversa.")]);
  await commands(loose, [say("main", "Oi.")]);
  // a thread "Em revisão" (stored `review`): its status pill and menu
  const review = "a1b2c3d4";
  await commands(room, [{ t: "epic", id: review, title: "Revisar o plano" }, say(review, "Pronto pra revisão."), { t: "epic.status", id: review, status: "review" }]);
  // a room bia owns, ana in it, news from bia: "Sair da sala" and "Marcar como lido" are on in its menu
  const bias = (await post("/api/books", { title: "Projeto da Bia" }, BIA)).id as string;
  await post(`/api/books/${bias}/members`, { email: "ana@example.test" }, BIA);
  await post(`/api/books/${bias}/invite`, { yes: true });
  const ctxB = await browser.newContext(PT);
  await ctxB.addCookies([{ name: "dev_as", value: BIA, url: base }]);
  await seeder(base, await ctxB.newPage()).commands(bias, [say("main", "Oi Ana, dá uma olhada no plano quando puder.")]);
  // a DM with bia
  const dm = ((await post("/api/friends", { email: BIA })).id ?? "") as string;
  if (dm) await seeder(base, await ctxB.newPage()).commands(dm, [say("main", "Oi! Tudo certo pra amanhã?")]).catch(() => {});
  await ctxB.close();
  const token = await agentToken();
  const person = (await agentToken("person offline_access").catch(() => null)) ?? { access_token: token };
  const home = join(ROOT, "bench/out/nav-home");
  const personFile = writeHome(home, token, person);
  await ctx0.close();
  seed = { room, loose, bias, dm, home, personFile, review };
  writeFileSync(seedFile, JSON.stringify(seed));
}
// deep links: a long room (the linked message is far up the list) with a file
if (!(seed as any).long) {
  const ctxL = await browser.newContext(PT);
  const pageL = await ctxL.newPage();
  const { newRoom, commands, upload } = seeder(base, pageL);
  const long = await newRoom("Conversa longa");
  const file = await upload(long, "notas.txt", "text/plain", "Notas do bench\nlinha dois\n");
  await commands(long, [say("main", "A decisão: lançar na quinta, com o link novo."), { ...say("main", "As notas da reunião"), files: [file] }]);
  await commands(long, Array.from({ length: 36 }, (_, i) => say("main", `Mensagem ${i + 1} depois da decisão.`)));
  await ctxL.close();
  Object.assign(seed!, { long, file });
  writeFileSync(seedFile, JSON.stringify(seed));
}
// Salas da empresa: two rooms bia opened to the company (example.test), ana not in them
if (!(seed as any).org) {
  const org = (await post("/api/books", { title: "Comercial" }, BIA)).id as string;
  await post(`/api/books/${org}/org`, { open: true }, BIA);
  const org2 = (await post("/api/books", { title: "Design da empresa" }, BIA)).id as string;
  await post(`/api/books/${org2}/org`, { open: true }, BIA);
  Object.assign(seed!, { org });
  writeFileSync(seedFile, JSON.stringify(seed));
}
const S = seed! as typeof seed & { long: string; file: string; org: string };
console.log("seed:", JSON.stringify(S));
// the linked message: the long room's first (its id from the web's list)
let MID = 0;
const mid = async (p: Page) => {
  if (!MID) {
    await p.goto(`${base}/b/${S.long}`, { waitUntil: "networkidle" });
    const el = p.locator("[data-chat-message]").first();
    await el.waitFor();
    MID = Number(await el.getAttribute("data-chat-message"));
  }
  return MID;
};

// ---------- the states ----------
const W = 1360, H = 860;
const railRoom = (p: Page, id: string) => p.locator(`[data-rail-item="${id}"] a`).first();
const menu = async (p: Page, id: string) => { await railRoom(p, id).click({ button: "right" }); await p.locator(`[data-room-menu="${id}"]`).waitFor(); };
const item = (p: Page, name: string) => p.getByRole("menuitem", { name }).first();
const palette = async (p: Page, q: string) => {
  await p.locator("[data-rail-item]").first().click({ button: "middle" }).catch(() => {}); // the page has the keyboard
  await p.keyboard.press("Meta+k");
  const box = p.getByRole("combobox");
  await box.waitFor();
  if (q) await box.fill(q);
  await p.waitForTimeout(1500);
};
// `env`: more for the desktop's run (DECO_EPIC, DECO_PROBE=steps with DECO_PROBE_STEPS…)
const STATES: Record<string, { web: (p: Page) => Promise<void>; desk: string; link?: () => string; env?: () => Record<string, string> }> = {
  // the room menu of a room bia owns (with news): every item
  menu: { web: (p) => menu(p, S.bias), desk: `menu:${S.bias}` },
  // your own room's: no "Sair da sala"
  "menu-own": { web: (p) => menu(p, S.loose), desk: `menu:${S.loose}` },
  "menu-move": { web: async (p) => { await menu(p, S.loose); await item(p, "Mover").hover(); await p.waitForTimeout(400); }, desk: `menu-move:${S.loose}` },
  edit: { web: async (p) => { await menu(p, S.room); await item(p, "Editar sala…").click(); await p.getByRole("dialog").waitFor(); }, desk: `edit:${S.room}` },
  archive: { web: async (p) => { await menu(p, S.loose); await item(p, "Arquivar").click(); await p.getByRole("dialog").waitFor(); }, desk: `archive:${S.loose}` },
  leave: { web: async (p) => { await menu(p, S.bias); await item(p, "Sair da sala").click(); await p.getByRole("dialog").waitFor(); }, desk: `leave:${S.bias}` },
  // your own room's "Apagar sala" confirm (needs a reference with decocms/chat#1147: DECO_BENCH_REF=<its branch> until it is on main)
  delete: { web: async (p) => { await menu(p, S.loose); await item(p, "Apagar sala").click(); await p.getByRole("dialog").waitFor(); }, desk: `delete:${S.loose}` },
  copied: { web: async (p) => { await menu(p, S.loose); await item(p, "Copiar link da sala").click(); await p.locator("[data-room-menu-notice]").waitFor(); }, desk: `copied:${S.loose}` },
  search: { web: (p) => palette(p, ""), desk: "search:" },
  // rooms, a DM and what was said: "bia" is a room's title, a DM and a line
  "search-q": { web: (p) => palette(p, "bia"), desk: "search:bia" },
  "search-msg": { web: (p) => palette(p, "navegação"), desk: "search:navegação" },
  "search-none": { web: (p) => palette(p, "zzzz"), desk: "search:zzzz" },
  // the rail's grid: Salas da empresa, the rooms open to your company you're not in
  company: { web: async (p) => { await p.locator("[data-company-rooms-button]").first().click(); await p.locator("[data-company-rooms]").waitFor(); await p.waitForTimeout(600); }, desk: "company:" },
  // the rail's 📖: your "deco.chat docs" room (GET /guide makes it and redirects there)
  guide: { web: async (p) => { await p.getByRole("button", { name: "Guia do deco.chat" }).first().click(); await p.waitForURL((u) => !u.pathname.includes(S.room)); await p.waitForTimeout(2500); }, desk: "guide:" },
  // the rail: the DM bia wrote in (unread) right under Home, her face with the red number (web RailDm)
  // (bia writes again first, so it is unread on both sides even if an earlier run opened it)
  "rail-dm": {
    web: async (p) => {
      const c = await browser.newContext();
      await c.addCookies([{ name: "dev_as", value: BIA, url: base }]);
      await seeder(base, await c.newPage()).commands(S.dm, [say("main", "Mais uma coisa: me avisa quando puder.")]);
      await c.close();
      await p.locator(`[data-rail-dm="${S.dm}"] [data-rail-dm-count]`).waitFor({ timeout: 10000 });
    },
    desk: "",
  },
  // a link to a message far up a long room: the room opens there, the message lit (web: within its 1.8 s)
  "link-msg": { web: async (p) => { await p.goto(`${base}/b/${S.long}#m${MID}`); await p.locator(`[data-chat-message="${MID}"]`).waitFor(); await p.waitForTimeout(700); }, desk: "", link: () => `${base}/b/${S.long}#m${MID}` },
  // a link to a file: the room opens with the file in the viewer
  // a thread "Em revisão": its status pill's menu (the four states)
  status: {
    web: async (p) => { await p.goto(`${base}/b/${S.room}?t=${S.review}`, { waitUntil: "networkidle" }); await p.locator("[data-epic-status]").first().click(); await p.locator("[data-epic-status-choice]").first().waitFor(); await p.waitForTimeout(400); },
    desk: "", env: () => ({ DECO_EPIC: S.review, DECO_PROBE: "steps", DECO_PROBE_STEPS: "wait:30,tap:status_pill,wait:20" }),
  },
  "link-file": { web: async (p) => { await p.goto(`${base}/b/${S.long}#f${S.file}`); await p.waitForTimeout(2500); }, desk: "", link: () => `${base}/b/${S.long}#f${S.file}` },
};

async function web(name: string, theme: string) {
  const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2, colorScheme: theme as any, reducedMotion: "reduce", ...PT });
  await ctx.grantPermissions(["clipboard-read", "clipboard-write"], { origin: base });
  await ctx.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
  const page = await ctx.newPage();
  if (STATES[name].link) await mid(page);
  await page.goto(`${base}/b/${S.room}`, { waitUntil: "networkidle" });
  await page.locator(`[data-rail-item="${S.room}"]`).waitFor({ timeout: 20000 });
  await page.waitForTimeout(600);
  try {
    await STATES[name].web(page);
  } catch (e) {
    console.log(`web ${name}: ${e}`);
  }
  await page.waitForTimeout(500);
  const file = join(OUT, `web-${name}-${theme}.png`);
  await page.screenshot({ path: file });
  await ctx.close();
  return file;
}
// DECO_BIN: a copy of this branch's build (a shared CARGO_TARGET_DIR's binary may be another branch's by now)
const BIN = process.env.DECO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "debug/deco-chat-desktop");
async function desk(name: string, theme: string) {
  const file = join(OUT, `desk-${name}-${theme}.png`);
  rmSync(file, { force: true });
  const p = Bun.spawn([BIN], {
    env: { ...process.env, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", DECO_ACTIVE_CONVOS: "0", VIBEBOOK_HOME: S.home, DECO_PERSON_FILE: S.personFile, DECO_ORIGIN: base, DECO_ROOM: S.room, DECO_SIZE: `${W}x${H}`, DECO_THEME: theme, DECO_SCREENSHOT: file, DECO_NAV: STATES[name].desk, DECO_LINK: STATES[name].link?.() ?? "", ...STATES[name].env?.() },
    stdout: "pipe", stderr: "pipe",
  });
  const t = setTimeout(() => p.kill(), 60000);
  const err = await new Response(p.stderr).text();
  await p.exited;
  clearTimeout(t);
  writeFileSync(join(ROOT, `bench/out/nav-desk-${name}.log`), err);
  if (!existsSync(file)) console.log(`desk ${name}: no shot\n${err.slice(-600)}`);
  return existsSync(file) ? file : null;
}
const pane = await (await browser.newContext()).newPage();
async function pair(name: string, a: string, b: string | null) {
  const png = await pane.evaluate(async ({ a, b }) => {
    const load = (s: string) => new Promise<HTMLImageElement>((ok, no) => { const i = new Image(); i.onload = () => ok(i); i.onerror = no; i.src = `data:image/png;base64,${s}`; });
    const [wa, wb] = [await load(a), b ? await load(b) : null];
    const c = document.createElement("canvas");
    c.width = 1360 * 2; c.height = 860;
    const g = c.getContext("2d")!;
    g.fillStyle = "#f0f"; g.fillRect(0, 0, c.width, c.height);
    g.drawImage(wa, 0, 0, 1360, 860);
    if (wb) g.drawImage(wb, 1360, 0, 1360, 860);
    return c.toDataURL("image/png").split(",")[1];
  }, { a: readFileSync(a).toString("base64"), b: b ? readFileSync(b).toString("base64") : null });
  const file = join(OUT, `pair-${name}.png`);
  writeFileSync(file, Buffer.from(png, "base64"));
  console.log("wrote", file);
}
const only = arg("--only")?.split(",") ?? Object.keys(STATES);
const themes = arg("--theme")?.split(",") ?? ["light"];
for (const name of only)
  for (const theme of themes) {
    if (name === "rail-dm" && !S.dm) { console.log("rail-dm: skipped (no DM with bia was seeded)"); continue; }
    const w = await web(name, theme);
    if (process.argv.includes("--web-only")) { console.log("wrote", w); continue; }
    await pair(`${name}-${theme}`, w, await desk(name, theme));
  }
await browser.close();
if (!process.argv.includes("--keep")) await ref.stop();
process.exit(0);
