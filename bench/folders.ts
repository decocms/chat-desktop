// Rail folders, web × desktop (src/rail.rs, src/folders.rs): seeds a rail with a folder through the reference Worker's
// own routes (POST /api/rail, POST /api/rail/folders/:id), captures the rail on both sides (light/dark × folder
// closed/open) side by side, then runs the desktop's drag-into-folder probe (DECO_PROBE=write_rail_folder) and reads
// the server's /api/me to check the room landed in the folder.
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/folders.ts [--keep]
//
// Test data only: a local chat Worker (DEV_EMAIL ana@example.test, loopback); no real token, no Keychain.
import { createRequire } from "node:module";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { startRef, seeder, say } from "./ref";

const ROOT = resolve(import.meta.dir, "..");
const OUT = join(ROOT, "bench/out/folders");
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8806);
const GIT_REF = process.env.DECO_BENCH_REF ?? "origin/main"; // folders landed on the web after the bench's usual HEAD
mkdirSync(OUT, { recursive: true });
const ref = await startRef({
  port: PORT, dir: join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`), src: process.env.DECO_BENCH_WEB, gitRef: GIT_REF, log: join(OUT, "worker.log"),
});
const { base } = ref;
const webDir = join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`);
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof import("playwright");
const browser = await chromium.launch({ args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
const PT = { locale: "pt-BR", timezoneId: Intl.DateTimeFormat().resolvedOptions().timeZone };
const ctx0 = await browser.newContext(PT);
await ctx0.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
const page0 = ctx0.pages()[0] ?? (await ctx0.newPage());
const { newRoom, commands, agentToken, agent, writeHome } = seeder(base, page0);
const post = async (p: string, body: unknown) => {
  const r = await fetch(base + p, { method: "POST", headers: { origin: base, "content-type": "application/json" }, body: JSON.stringify(body) });
  if (!r.ok) throw new Error(`${p} ${r.status} ${await r.text()}`);
};
const me = async () => (await fetch(`${base}/api/me`)).json() as Promise<any>;

// ---------- seed: an open room, one alone, a folder "Clientes" (blue) with three ----------
const room = await newRoom("Sala de bench");
const loose = await newRoom("Avulsa");
const inFolder = [await newRoom("Cliente Um"), await newRoom("Cliente Dois"), await newRoom("Cliente Três")];
await commands(room, [say("main", "Uma sala com a pasta no rail.")]);
for (const r of [loose, ...inFolder]) await commands(r, [say("main", "Oi.")]);
const FOLDER = "fbench00001";
await post("/api/rail", { items: [{ room }, { room: loose }, { folder: FOLDER, rooms: inFolder }] });
await post(`/api/rail/folders/${FOLDER}`, { name: "Clientes", tint: "blue" });
const token = await agentToken();
// an agent line in the folder's first room: the folder's muted news pill
await agent(token, "post", { room_id: inFolder[0], thread: "main", text: "Feito." }).catch(() => {});
// a person's line in the second one (bia, through the local Worker's dev_as cookie): news from people, the strong pill.
// Open, each room inside shows its own pill on the rail's edge (the folder's head then shows none, as on the web).
const BIA = "bia@example.test";
await post(`/api/books/${inFolder[1]}/members`, { email: BIA });
const asBia = { origin: base, "content-type": "application/json", cookie: `dev_as=${BIA}` };
const yes = await fetch(`${base}/api/books/${inFolder[1]}/invite`, { method: "POST", headers: asBia, body: JSON.stringify({ yes: true }) });
if (!yes.ok) throw new Error(`${BIA} joining: ${yes.status}`);
// ana leaves the room first (her seeding page had it open, room.here lasts 75 s): a line is read for everyone with the
// room open (Book.readOnPost)
await page0.goto("about:blank");
await fetch(`${base}/api/rpc`, { method: "POST", headers: { origin: base, "content-type": "application/json" },
  body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "room.here", params: { room: inFolder[1], here: false } }) });
const ctxBia = await browser.newContext(PT);
await ctxBia.addCookies([{ name: "dev_as", value: BIA, url: base }]);
await seeder(base, await ctxBia.newPage()).commands(inFolder[1], [say("main", "Oi Ana, olha aqui.")]);
await ctxBia.close();
const person = (await agentToken("person offline_access").catch(() => null)) ?? { access_token: token };
const home = join(OUT, ".home");
const personFile = writeHome(home, token, person);
const seeded = await me();
console.log("folders:", JSON.stringify(seeded.folders), "rooms:", seeded.books.map((b: any) => [b.title, b.position, b.rail_folder ?? null]));

// ---------- capture: the rail on both sides ----------
const W = 1360, H = 860, BIN = join(ROOT, "target/debug/deco-chat-desktop");
async function web(theme: "light" | "dark", open: boolean) {
  const ctx = await browser.newContext({ viewport: { width: W, height: H }, deviceScaleFactor: 2, colorScheme: theme, reducedMotion: "reduce", ...PT });
  await ctx.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
  await ctx.addInitScript((ids: string[]) => localStorage.setItem("vb_rail_open:ana@example.test", JSON.stringify(ids)), open ? [FOLDER] : []);
  const page = await ctx.newPage();
  await page.goto(`${base}/b/${room}`, { waitUntil: "networkidle" });
  await page.locator(`[data-rail-folder="${FOLDER}"]`).waitFor({ timeout: 15000 });
  await page.mouse.move(W - 1, H - 1);
  await page.waitForTimeout(800);
  const png = await page.screenshot();
  await ctx.close();
  return png;
}
async function run(env: Record<string, string>, ms = 60000) {
  const p = Bun.spawn([BIN], {
    env: { ...process.env, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", DECO_ACTIVE_CONVOS: "0", VIBEBOOK_HOME: home, DECO_PERSON_FILE: personFile, DECO_ORIGIN: base, DECO_ROOM: room, DECO_SIZE: `${W}x${H}`, ...env },
    stdout: "pipe", stderr: "pipe",
  });
  const t = setTimeout(() => p.kill(), ms);
  const out = await new Response(p.stdout).text();
  await p.exited;
  clearTimeout(t);
  return out;
}
async function desktop(theme: string, open: boolean) {
  const file = join(OUT, `desk-${theme}-${open ? "open" : "closed"}.png`);
  rmSync(file, { force: true });
  await run({ DECO_THEME: theme, DECO_SCREENSHOT: file, ...(open ? { DECO_RAIL_OPEN: "all" } : {}) });
  return existsSync(file) ? readFileSync(file) : null;
}
// side by side: the left 120 pt of each (the rail and a bit of the sidebar), web | desktop
const pane = await (await browser.newContext()).newPage();
async function pair(name: string, a: Buffer, b: Buffer | null) {
  const png = await pane.evaluate(async ({ a, b }) => {
    const load = (s: string) => new Promise<HTMLImageElement>((ok, no) => { const i = new Image(); i.onload = () => ok(i); i.onerror = no; i.src = `data:image/png;base64,${s}`; });
    const [wa, wb] = [await load(a), b ? await load(b) : null];
    const cw = 120, ch = 560, c = document.createElement("canvas");
    c.width = cw * 2 * 2 + 20; c.height = ch * 2;
    const g = c.getContext("2d")!;
    g.fillStyle = "#f0f"; g.fillRect(0, 0, c.width, c.height);
    const sa = wa.width / 1360; g.drawImage(wa, 0, 0, cw * sa, ch * sa, 0, 0, cw * 2, ch * 2);
    if (wb) { const sb = wb.width / 1360; g.drawImage(wb, 0, 0, cw * sb, ch * sb, cw * 2 + 20, 0, cw * 2, ch * 2); }
    return c.toDataURL("image/png").split(",")[1];
  }, { a: a.toString("base64"), b: b?.toString("base64") ?? null });
  const file = join(OUT, `${name}.png`);
  writeFileSync(file, Buffer.from(png, "base64"));
  console.log("wrote", file, b ? "" : "(desktop shot missing)");
}
if (!process.argv.includes("--probe-only"))
  for (const theme of ["light", "dark"] as const)
    for (const open of [false, true]) await pair(`rail-${theme}-${open ? "open" : "closed"}`, await web(theme, open), await desktop(theme, open));

// ---------- the probe: drag "Avulsa" onto the folder, then the server says where it is ----------
const out = await run({ DECO_THEME: "light", DECO_PROBE: "write_rail_folder" }, 90000);
const verdict = out.split("\n").find((l) => l.startsWith("{") && l.includes('"probe"'));
const after = await me();
const landed = after.books.find((b: any) => b.id === loose)?.rail_folder === FOLDER;
console.log("probe:", verdict ?? `(no verdict) ${out.slice(-400)}`);
console.log("server /api/me: Avulsa in Clientes =", landed, JSON.stringify(after.books.map((b: any) => [b.title, b.position, b.rail_folder ?? null])));
await browser.close();
if (!process.argv.includes("--keep")) await ref.stop();
process.exit(landed && verdict?.includes('"pass":true') ? 0 : 1);
