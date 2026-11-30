// Memory/CPU of the same room in three clients, rerunnable over time:
//   - desktop: this app (release, from scripts/bundle.sh's deco.chat.app)
//   - webview: a Tauri-equivalent shell (examples/webview.rs: wry's WKWebView, as Tauri uses on macOS)
//   - chrome:  a tab of the installed Google Chrome, headless (own temp profile, fake media devices; never the user's profile)
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/mem.ts [--runs 3] [--label x] [--only desktop,webview,chrome]
//   bun bench/mem.ts --render <label>     # re-render bench/out/mem/<label>/report.html from its report.json
//
// Scenario (fixed): a local chat Worker (bench/ref.ts, port DECO_MEM_PORT=8815, fresh state) with one room: a doc,
// 60 text messages, a thread with tasks, and 4 PNGs of 2880×1800 (drawn here, deterministic) in the last message,
// visible at the bottom of the viewport. Window 1360×860 pt. Each client: launch, LOAD+SETTLE s, then IDLE s sampled
// every SAMPLE s with `footprint` (phys_footprint) and `ps` (CPU time, threads). Clients run one after the other; each is
// stopped and its processes waited out before the next. Only processes this script started are stopped. No client ever
// takes the keyboard: the desktop (scripted runs) and the webview are accessory apps opening unfocused, Chrome is headless.
//
// Output: bench/out/mem/<label>/{report.html,report.json}; one line per run appended to bench/mem-history.jsonl (committed).
import { createRequire } from "node:module";
import { deflateSync } from "node:zlib";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync, appendFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { $ } from "bun";
import { dlopen, FFIType } from "bun:ffi";
import { startRef, seeder, say } from "./ref";

const ROOT = resolve(import.meta.dir, "..");
const args = process.argv.slice(2);
const opt = (n: string, d?: string) => (args.includes(`--${n}`) ? args[args.indexOf(`--${n}`) + 1] : d);
const HISTORY = join(ROOT, "bench/mem-history.jsonl");
const CLIENTS = ["desktop", "webview", "chrome"] as const;
type Client = (typeof CLIENTS)[number];
const NAMES: Record<Client, string> = { desktop: "Desktop (egui, native)", webview: "Tauri-equivalent (WKWebView)", chrome: "Chrome tab" };
const [W, H] = [1360, 860];
const [LOAD, SETTLE, IDLE, SAMPLE] = [10, 30, 30, 3]; // seconds

// ---------- numbers ----------
const MB = (b: number) => b / 1048576;
const median = (xs: number[]) => { const s = [...xs].sort((a, b) => a - b), m = s.length >> 1; return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
const r0 = (x: number) => Math.round(x);
const r1 = (x: number) => Math.round(x * 10) / 10;

type Run = {
  footprint: number; renderer: number | null; peak: number; cpu: number; threads: number; procs: number; // MB, MB, MB, %, n, n
  roles: Record<string, number>; categories?: Record<string, number>; focus: number; samples: number;
};
type Stat = { median: number; min: number; max: number };
type Summary = {
  footprint: Stat; renderer: Stat | null; peak: Stat; cpu: Stat; threads: Stat; procs: Stat;
  roles: Record<string, number>; categories?: Record<string, number>;
};
type Report = {
  label: string; date: string; commit: string; webCommit: string; runs: number;
  env: Record<string, string>; scenario: string; disk: { app: number; webview: number };
  clients: Partial<Record<Client, { runs: Run[]; summary: Summary }>>;
};

const stat = (xs: number[], round = r0): Stat => ({ median: round(median(xs)), min: round(Math.min(...xs)), max: round(Math.max(...xs)) });
function summarize(runs: Run[]): Summary {
  const keys = (k: "roles" | "categories") => [...new Set(runs.flatMap((r) => Object.keys(r[k] ?? {})))];
  const med = (k: "roles" | "categories") => Object.fromEntries(keys(k).map((n) => [n, r0(median(runs.map((r) => r[k]?.[n] ?? 0)))]));
  return {
    footprint: stat(runs.map((r) => r.footprint)), peak: stat(runs.map((r) => r.peak)), cpu: stat(runs.map((r) => r.cpu), r1),
    renderer: runs[0].renderer == null ? null : stat(runs.map((r) => r.renderer!)),
    threads: stat(runs.map((r) => r.threads)), procs: stat(runs.map((r) => r.procs)),
    roles: med("roles"), ...(runs[0].categories ? { categories: med("categories") } : {}),
  };
}

if (args.includes("--render")) {
  const dir = join(ROOT, "bench/out/mem", opt("render")!);
  writeFileSync(join(dir, "report.html"), html(JSON.parse(readFileSync(join(dir, "report.json"), "utf8"))));
  console.log(join(dir, "report.html"));
  process.exit(0);
}

// ---------- processes ----------
// Synchronous: with WebKit and Chrome children around, Bun's async `$` sometimes never saw a short command exit and
// the run hung for good; the sampling is sequential anyway.
const run = (cmd: string[]) => new TextDecoder().decode(Bun.spawnSync(cmd, { stdout: "pipe", stderr: "ignore" }).stdout);
type Proc = { pid: number; ppid: number; cpu: number; cmd: string };
const cpuSecs = (t: string) => t.split(":").reduce((a, x) => a * 60 + Number(x), 0);
async function procs(): Promise<Proc[]> {
  const out = run(["ps", "-axo", "pid=,ppid=,time=,command="]);
  return out.trim().split("\n").map((l) => {
    const [pid, ppid, time, ...cmd] = l.trim().split(/\s+/);
    return { pid: +pid, ppid: +ppid, cpu: cpuSecs(time), cmd: cmd.join(" ") };
  });
}
const tree = (all: Proc[], root: number): Proc[] => {
  const out = all.filter((p) => p.pid === root);
  for (let i = 0; i < out.length; i++) out.push(...all.filter((p) => p.ppid === out[i].pid));
  return out;
};
/** phys_footprint and its categories (dirty bytes; footprint's own total is their sum) per pid. */
async function footprints(pids: number[]) {
  const f = join(tmpdir(), `mem-fp-${process.pid}.json`);
  run(["footprint", "-j", f, ...pids.flatMap((p) => ["-p", String(p)])]);
  const j = existsSync(f) ? JSON.parse(readFileSync(f, "utf8")) : { processes: [] };
  rmSync(f, { force: true });
  return new Map<number, { total: number; cats: Record<string, number> }>(j.processes.map((p: any) => [p.pid, {
    total: p.footprint, cats: Object.fromEntries(Object.entries(p.categories ?? {}).map(([k, v]: [string, any]) => [k, v.dirty])),
  }]));
}
async function threads(pid: number) {
  return run(["ps", "-M", "-p", String(pid)]).trim().split("\n").length - 1;
}
/** The desktop's footprint categories in the groups that explain it: heap, window surfaces, GPU. */
function groupCats(cats: Record<string, number>) {
  const g: Record<string, number> = { MALLOC: 0, IOSurface: 0, IOAccelerator: 0, "other GPU": 0, other: 0 };
  for (const [k, v] of Object.entries(cats))
    g[k.startsWith("MALLOC") ? "MALLOC" : k === "IOSurface" ? "IOSurface" : k.startsWith("IOAccelerator") ? "IOAccelerator" : /graphics|GPU/.test(k) ? "other GPU" : "other"] += v;
  return Object.fromEntries(Object.entries(g).map(([k, v]) => [k, MB(v)]));
}
const webkit = (p: Proc) => /com\.apple\.WebKit\.(WebContent|Networking|GPU)/.test(p.cmd);
// The pid macOS holds responsible for a process (TCC's attribution): WebKit's helpers point at the app that uses them.
const libsys = dlopen("/usr/lib/libSystem.B.dylib", { responsibility_get_pid_responsible_for_pid: { args: [FFIType.i32], returns: FFIType.i32 } });
const responsible = (pid: number) => libsys.symbols.responsibility_get_pid_responsible_for_pid(pid);
const chromeRole = (p: Proc, main: number) =>
  p.pid === main ? "browser" : `${p.cmd.match(/--type=([\w-]+)/)?.[1] ?? "?"}${p.cmd.match(/--utility-sub-type=([\w.]+)/)?.[1]?.replace(/^.*\./, ":") ?? ""}`;
/** The pid of the frontmost app: no client may ever be it (they must not take the keyboard from the person at the Mac). */
const frontmost = async () =>
  Number(run(["osascript", "-e", 'tell application "System Events" to get unix id of first process whose frontmost is true']).trim());
const alive = async (pids: number[]) => { const all = new Set((await procs()).map((p) => p.pid)); return pids.filter((p) => all.has(p)); };

type Launched = { pids(): Promise<Proc[]>; role(p: Proc): string; renderer?: string; stop(): Promise<void>; mine: (p: Proc) => boolean };

/** A client that never showed a process (it died at launch) is tried once more. */
async function measure(c: Client, launch: () => Promise<Launched>): Promise<Run> {
  try {
    return await measureOnce(c, launch);
  } catch (e) {
    console.log(`  ${c}: ${(e as Error).message}; once more`);
    return measureOnce(c, launch);
  }
}

/** Launch at t0, sample until LOAD+SETTLE+IDLE, stop, wait until every process seen is gone. */
async function measureOnce(c: Client, launch: () => Promise<Launched>): Promise<Run> {
  const t0 = performance.now();
  const l = await launch();
  const at = () => (performance.now() - t0) / 1000;
  const seen = new Set<number>();
  let focus = 0, samples = 0, peak = 0, start: Proc[] | null = null, tStart = 0;
  const idle: { total: number; renderer: number; roles: Record<string, number> }[] = [];
  let last: { ps: Proc[]; fp: Awaited<ReturnType<typeof footprints>> } | null = null;
  while (at() < LOAD + SETTLE + IDLE) {
    const tick = at();
    const ps = await l.pids();
    const front = await frontmost();
    if (!ps.length && tick >= LOAD) break; // it died (a crash at launch): no use waiting the full window
    ps.forEach((p) => seen.add(p.pid));
    if (ps.length) {
      const fp = await footprints(ps.map((p) => p.pid));
      samples++;
      if (ps.some((p) => p.pid === front)) focus++;
      const total = MB(ps.reduce((s, p) => s + (fp.get(p.pid)?.total ?? 0), 0));
      peak = Math.max(peak, total);
      if (tick >= LOAD + SETTLE) {
        if (!start) [start, tStart] = [ps, tick];
        const roles: Record<string, number> = {};
        for (const p of ps) roles[l.role(p)] = (roles[l.role(p)] ?? 0) + MB(fp.get(p.pid)?.total ?? 0);
        idle.push({ total, renderer: l.renderer ? roles[l.renderer] ?? 0 : 0, roles });
      }
      last = { ps, fp };
    }
    await Bun.sleep(Math.max(0, (tick + SAMPLE - at()) * 1000));
  }
  const end = await l.pids();
  if (!start || !last || !idle.length) {
    await l.stop();
    throw new Error("no processes found");
  }
  const secs = at() - tStart;
  const cpu = end.reduce((s, p) => { const b = start!.find((x) => x.pid === p.pid); return s + (b ? p.cpu - b.cpu : 0); }, 0);
  const roles = Object.fromEntries([...new Set(idle.flatMap((x) => Object.keys(x.roles)))].map((k) => [k, median(idle.map((x) => x.roles[k] ?? 0))]));
  let nThreads = 0;
  for (const p of end) nThreads += await threads(p.pid);
  const run: Run = {
    footprint: median(idle.map((x) => x.total)), renderer: l.renderer ? median(idle.map((x) => x.renderer)) : null, peak,
    cpu: (100 * cpu) / secs, threads: nThreads, procs: end.length, roles, focus, samples,
    ...(c === "desktop" ? { categories: groupCats(last.fp.get(last.ps[0].pid)?.cats ?? {}) } : {}),
  };
  await l.stop();
  // wait out every process of this client (WebKit's helpers exit after their host) before the next one starts
  for (let i = 0; i < 40 && (await alive([...seen])).length; i++) await Bun.sleep(500);
  const left = await alive([...seen]);
  if (left.length) {
    const all = await procs();
    const ours = left.filter((pid) => { const p = all.find((x) => x.pid === pid); return p && l.mine(p); });
    if (ours.length) run(["kill", "-KILL", ...ours.map(String)]);
    if (left.length > ours.length) console.log(`  ${c}: ${left.length - ours.length} helper process(es) still up after 20 s (not ours to kill)`);
  }
  console.log(`  ${c}: ${r0(run.footprint)} MB (peak ${r0(peak)}), CPU ${r1(run.cpu)}%, ${run.threads} threads, ${run.procs} procs, frontmost in ${focus}/${samples} samples`);
  await Bun.sleep(5000); // let the machine settle between clients
  return run;
}

// ---------- the clients ----------
const APP = join(ROOT, "target/deco.chat.app");
const WEBVIEW = join(ROOT, "target/release/examples/webview");

function desktop(base: string, room: string, home: string): () => Promise<Launched> {
  return async () => {
    // its own HOME: eframe's storage and the image cache start empty every run and never touch the user's app state
    const h = mkdtempSync(join(tmpdir(), "mem-desktop-"));
    const p = Bun.spawn([join(APP, "Contents/MacOS/deco-chat-desktop")], {
      env: { ...process.env, HOME: h, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", VIBEBOOK_HOME: home, DECO_PERSON_FILE: join(home, "person.json"),
        DECO_ORIGIN: base, DECO_ROOM: room, DECO_THEME: "light", DECO_SIZE: `${W}x${H}` },
      stdout: "ignore", stderr: "ignore",
    });
    return {
      pids: async () => tree(await procs(), p.pid), role: () => "app", mine: () => true,
      stop: async () => { p.kill(); await Promise.race([p.exited, Bun.sleep(10000)]); rmSync(h, { recursive: true, force: true }); },
    };
  };
}

function webview(url: string): () => Promise<Launched> {
  return async () => {
    // examples/webview.rs runs the shell as a child that is its own responsible process; the first process only waits
    // (left out). WebKit's XPC helpers (children of launchd) are the ones whose responsible pid is that child.
    const p = Bun.spawn([WEBVIEW, url, String(W), String(H)], { stdout: "ignore", stderr: "inherit" });
    let stopping = false;
    p.exited.then((code) => !stopping && console.log(`  webview exited early: ${code} ${p.signalCode ?? ""}`));
    const role = (x: Proc) => x.cmd.match(/com\.apple\.WebKit\.(\w+)/)?.[1] ?? "host";
    return {
      pids: async () => {
        const all = await procs(), hosts = tree(all, p.pid).slice(1), ids = new Set(hosts.map((h) => h.pid));
        return [...hosts, ...all.filter((x) => webkit(x) && ids.has(responsible(x.pid)))];
      },
      role, renderer: "WebContent", mine: (x) => !webkit(x),
      stop: async () => { stopping = true; p.kill(); await Promise.race([p.exited, Bun.sleep(10000)]); },
    };
  };
}

/** `shot`: a PNG of the tab's page (only the page, never the screen) as it was measured. */
function chrome(chromium: any, url: string, base: string, shot: string): () => Promise<Launched> {
  return async () => {
    const dir = mkdtempSync(join(tmpdir(), "mem-chrome-"));
    // the installed Google Chrome with its own temp profile (never the user's), fake media devices (no OS prompts);
    // headless: the full Chrome engine without a window (Chrome 132+ `--headless` is the new headless; the old one is a separate
    // binary), so it never takes the keyboard; the page at the window size, scale 2 as on Retina
    const ctx = await chromium.launchPersistentContext(dir, {
      channel: "chrome", headless: true, viewport: { width: W, height: H }, deviceScaleFactor: 2, colorScheme: "light", locale: "pt-BR",
      args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"],
    });
    await ctx.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
    const page = ctx.pages()[0] ?? (await ctx.newPage());
    await page.goto(url, { waitUntil: "networkidle" });
    const main = (await procs()).find((x) => x.cmd.includes(`--user-data-dir=${dir}`) && !x.cmd.includes("--type="))!;
    return {
      pids: async () => tree(await procs(), main.pid), role: (x) => chromeRole(x, main.pid), renderer: "renderer",
      mine: () => true, // every pid seen is a descendant of this Chrome
      stop: async () => { await page.screenshot({ path: shot }).catch(() => {}); await ctx.close(); rmSync(dir, { recursive: true, force: true }); },
    };
  };
}

// ---------- the scenario's images ----------
/** A 2880×1800 RGB PNG: a gradient with a tile pattern, its hue from `n`. Same bytes every run. */
function png(n: number, w = 2880, h = 1800) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0, o = 0; y < h; y++) {
    raw[o++] = 0;
    for (let x = 0; x < w; x++) {
      const tile = ((x >> 6) ^ (y >> 6)) & 1 ? 40 : 0;
      raw[o++] = ((x * 255) / w + n * 64 + tile) & 255;
      raw[o++] = ((y * 255) / h + tile) & 255;
      raw[o++] = (((x + y) * 128) / (w + h) + n * 32) & 255;
    }
  }
  const chunk = (type: string, data: Buffer) => {
    const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4); crc.writeUInt32BE(Bun.hash.crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2; // 8-bit RGB
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw, { level: 6 })), chunk("IEND", Buffer.alloc(0))]));
}

// ---------- run ----------
const runs = Number(opt("runs", "3"));
const commit = (await $`git -C ${ROOT} rev-parse --short HEAD`.text()).trim() + ((await $`git -C ${ROOT} status --porcelain --untracked-files=no`.text()).trim() ? "+dirty" : "");
const label = opt("label", `${new Date().toISOString().slice(0, 10)}-${commit}`)!;
const only = (opt("only")?.split(",") as Client[] | undefined) ?? [...CLIENTS];
const OUT = join(ROOT, "bench/out/mem", label);
mkdirSync(OUT, { recursive: true });
const WEB_SRC = process.env.DECO_BENCH_WEB;
if (!WEB_SRC) throw new Error("set DECO_BENCH_WEB to a decocms/chat checkout with node_modules");

console.log("building (release: the .app and the webview example)…");
await $`cargo build --release --example webview`.cwd(ROOT).quiet();
await $`scripts/bundle.sh`.cwd(ROOT).quiet();

const port = Number(process.env.DECO_MEM_PORT ?? 8815);
const REF = join(ROOT, "bench/out/web-ref-mem"); // its own export: bench.ts may wipe bench/out/web-ref's state mid-run
const ref = await startRef({ port, dir: REF, src: WEB_SRC, log: join(ROOT, "bench/out/mem/worker.log") });
const base = ref.base;
const { chromium } = createRequire(join(REF, "package.json"))("playwright") as typeof import("playwright");
try {
  // seed as ana (DEV_EMAIL on loopback), headless
  const browser = await chromium.launch({ args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
  const page0 = await (await browser.newContext({ locale: "pt-BR" })).newPage();
  const s = seeder(base, page0);
  const room = await s.newRoom("Sala de memória");
  const token = await s.agentToken("rooms", "Mem bench");
  const person = (await s.agentToken("person offline_access", "Mem bench").catch(() => null)) ?? { access_token: token };
  const EPIC = "3e3b0001";
  const words = "o bench mede memória e CPU do desktop do webview e do Chrome na mesma sala com os mesmos dados".split(" ");
  await s.commands(room, [
    { t: "doc", text: "# Bench de memória\n\n**Objetivo:** medir memória e CPU dos três clientes na mesma sala.\n\n## Cenário\n- 60 mensagens, uma thread\n- 4 imagens 2880×1800" },
    ...Array.from({ length: 60 }, (_, i) => say("main", `Mensagem ${i + 1}: ${words.slice(0, 4 + (i * 7) % 16).join(" ")}.`)),
    { t: "epic", id: EPIC, title: "Medir memória" },
    { t: "task.add", epic: EPIC, title: "Rodar os três clientes" },
    { t: "task.add", epic: EPIC, title: "Publicar o relatório" },
    ...Array.from({ length: 4 }, (_, i) => say(EPIC, `Na thread ${i + 1}.`)),
  ]);
  const files = [];
  for (let i = 0; i < 4; i++) files.push(await s.upload(room, `imagem-${i + 1}.png`, "image/png", png(i)));
  await s.commands(room, [{ ...say("main", "Quatro imagens grandes:"), files }]);
  await browser.close();
  const home = join(ROOT, "bench/out/mem/.home");
  s.writeHome(home, token, person);
  const url = `${base}/b/${room}`;
  console.log(`seeded room ${room} on ${base}`);

  const results: Partial<Record<Client, Run[]>> = {};
  const launchers: Record<Client, () => () => Promise<Launched>> = {
    desktop: () => desktop(base, room, home), webview: () => webview(url), chrome: () => chrome(chromium, url, base, join(OUT, "chrome.png")),
  };
  for (let r = 1; r <= runs; r++) {
    console.log(`run ${r}/${runs}`);
    for (const c of CLIENTS.filter((c) => only.includes(c))) {
      await ref.ensureUp();
      (results[c] ??= []).push(await measure(c, launchers[c]()));
    }
  }

  // ---------- report ----------
  const sh = async (cmd: string) => (await $`sh -c ${cmd}`.nothrow().quiet().text()).trim();
  const report: Report = {
    label, date: new Date().toISOString(), commit, runs,
    webCommit: (await $`git -C ${WEB_SRC} rev-parse --short HEAD`.text()).trim(),
    env: {
      machine: await sh("sysctl -n hw.model"), chip: await sh("sysctl -n machdep.cpu.brand_string"),
      memory: `${Math.round(Number(await sh("sysctl -n hw.memsize")) / 2 ** 30)} GB`,
      macOS: `${await sh("sw_vers -productVersion")} (${await sh("sw_vers -buildVersion")})`,
      chrome: await sh(`defaults read "/Applications/Google Chrome.app/Contents/Info" CFBundleShortVersionString`),
      bun: Bun.version,
    },
    scenario: `1 room: doc, 60 text messages, a thread with 2 tasks, 4 PNGs 2880×1800 in the last message (visible). Window ${W}×${H} pt. ` +
      `Launch, ${LOAD + SETTLE} s to load and settle, then ${IDLE} s idle sampled every ${SAMPLE} s. ${runs} run(s) per client, in the order desktop, webview, Chrome. ` +
      `No client takes focus: the desktop and the webview open as accessory apps (no Dock icon, never frontmost, window not key); ` +
      `Chrome runs headless (the new headless: full engine, no window), page ${W}×${H} at device scale 2.`,
    disk: { app: r1(Number(await sh(`du -sk "${APP}" | cut -f1`)) / 1024), webview: r1(MB(statSync(WEBVIEW).size)) },
    clients: Object.fromEntries(Object.entries(results).map(([c, rs]) => [c, { runs: rs!, summary: summarize(rs!) }])),
  };
  writeFileSync(join(OUT, "report.json"), JSON.stringify(report, null, 2));
  const med = (c: Client) => { const s = report.clients[c]?.summary; return s && { footprint: s.footprint.median, renderer: s.renderer?.median ?? null, peak: s.peak.median, cpu: s.cpu.median }; };
  appendFileSync(HISTORY, JSON.stringify({ date: report.date, commit, label, runs, ...Object.fromEntries(CLIENTS.map((c) => [c, med(c)])) }) + "\n");
  writeFileSync(join(OUT, "report.html"), html(report));
  console.log(`\n${join(OUT, "report.html")}`);
  console.table(Object.fromEntries(Object.entries(report.clients).map(([c, v]) => [c, {
    "footprint MB": v.summary.footprint.median, "renderer MB": v.summary.renderer?.median ?? "", "peak MB": v.summary.peak.median,
    "idle CPU %": v.summary.cpu.median, threads: v.summary.threads.median, procs: v.summary.procs.median,
  }])));
} finally {
  await ref.stop();
}

// ---------- HTML ----------
function html(r: Report): string {
  const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
  const cs = CLIENTS.filter((c) => r.clients[c]);
  const S = (c: Client) => r.clients[c]!.summary;
  const range = (s: Stat, unit = "") => `${s.median}${unit} <small>${s.min}–${s.max}</small>`;
  const rows = cs.map((c) => `<tr><th>${NAMES[c]}</th><td>${range(S(c).footprint)}</td><td>${S(c).renderer ? range(S(c).renderer!) : "—"}</td>` +
    `<td>${range(S(c).peak)}</td><td>${range(S(c).cpu)}</td><td>${S(c).threads.median}</td><td>${S(c).procs.median}</td>` +
    `<td>${c === "desktop" ? `${r.disk.app} MB .app` : c === "webview" ? `${r.disk.webview} MB binary` : "—"}</td></tr>`).join("");
  // bars: total footprint, the renderer's share darker
  const max = Math.max(...cs.map((c) => S(c).peak.median), 1);
  const bw = 560, bh = 26, lw = 220;
  const bars = `<svg viewBox="0 0 ${lw + bw + 90} ${cs.length * (bh + 14) * 2}" role="img" aria-label="footprint per client">${cs.map((c, i) => {
    const y = i * (bh + 14) * 2, x = (v: number) => (v / max) * bw, s = S(c);
    return `<text x="0" y="${y + bh * 0.7}" class="lbl">${NAMES[c]}</text>` +
      `<rect x="${lw}" y="${y}" width="${x(s.footprint.median)}" height="${bh}" class="b${i}" rx="3"/>` +
      (s.renderer ? `<rect x="${lw}" y="${y}" width="${x(s.renderer.median)}" height="${bh}" class="r" rx="3"/>` : "") +
      `<text x="${lw + x(s.footprint.median) + 6}" y="${y + bh * 0.7}" class="val">${s.footprint.median} MB</text>` +
      `<rect x="${lw}" y="${y + bh + 4}" width="${x(s.peak.median)}" height="${bh / 2}" class="b${i} p" rx="2"/>` +
      `<text x="${lw + x(s.peak.median) + 6}" y="${y + bh + 4 + bh * 0.45}" class="val small">peak ${s.peak.median} MB</text>`;
  }).join("")}</svg>`;
  // the desktop's categories: one stacked bar and its numbers
  const cats = r.clients.desktop?.summary.categories;
  let catHtml = "<p>No desktop run.</p>";
  if (cats) {
    const names = Object.keys(cats), tot = names.reduce((s, k) => s + cats[k], 0) || 1;
    let x = 0;
    catHtml = `<svg viewBox="0 0 800 34" role="img" aria-label="desktop footprint categories">${names.map((k, i) => {
      const w = (cats[k] / tot) * 800, el = `<rect x="${x}" y="0" width="${w}" height="34" class="c${i}"><title>${k} ${cats[k]} MB</title></rect>`;
      x += w; return el;
    }).join("")}</svg><table class="cats">${names.map((k, i) => `<tr><th><i class="c${i}"></i>${k}</th><td>${cats[k]} MB</td></tr>`).join("")}</table>`;
  }
  const procTables = cs.map((c) => `<div><h3>${NAMES[c]}</h3><table>${Object.entries(S(c).roles).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([k, v]) => `<tr><th>${esc(k)}</th><td>${v} MB</td></tr>`).join("")}</table></div>`).join("");
  // history: median footprint per client per run of the bench (the last 30)
  const hist = (existsSync(HISTORY) ? readFileSync(HISTORY, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l)) : []).slice(-30);
  let histHtml = "<p>No history yet.</p>";
  if (hist.length) {
    const hw = 800, hh = 220, pad = 40, ymax = Math.max(...hist.flatMap((h) => CLIENTS.map((c) => h[c]?.footprint ?? 0)), 1) * 1.1;
    const X = (i: number) => pad + (hist.length === 1 ? (hw - pad * 2) / 2 : (i * (hw - pad * 2)) / (hist.length - 1)), Y = (v: number) => hh - pad + 10 - (v / ymax) * (hh - pad - 10);
    const grid = [0, 0.25, 0.5, 0.75, 1].map((f) => `<line x1="${pad}" x2="${hw - pad}" y1="${Y(ymax * f)}" y2="${Y(ymax * f)}" class="grid"/><text x="${pad - 6}" y="${Y(ymax * f) + 4}" class="axis" text-anchor="end">${r0(ymax * f)}</text>`).join("");
    const lines = CLIENTS.map((c, ci) => {
      const pts = hist.map((h, i) => (h[c] ? [X(i), Y(h[c].footprint)] : null)).filter(Boolean) as number[][];
      return `<polyline points="${pts.map((p) => p.join(",")).join(" ")}" class="l${ci}"/>` + pts.map((p, i) => `<circle cx="${p[0]}" cy="${p[1]}" r="3.5" class="b${ci}"><title>${NAMES[c]}: ${hist[i][c]?.footprint} MB</title></circle>`).join("");
    }).join("");
    const xl = hist.map((h, i) => (hist.length <= 8 || i % Math.ceil(hist.length / 8) === 0 ? `<text x="${X(i)}" y="${hh - 8}" class="axis" text-anchor="middle">${esc(h.commit)} ${h.date.slice(5, 10)}</text>` : "")).join("");
    histHtml = `<svg viewBox="0 0 ${hw} ${hh}" role="img" aria-label="footprint history">${grid}${lines}${xl}</svg>`;
  }
  const legend = CLIENTS.map((c, i) => `<span><i class="b${i}"></i>${NAMES[c]}</span>`).join("");
  const env = Object.entries({ date: r.date.slice(0, 16).replace("T", " ") + " UTC", commit: r.commit, "chat (web) commit": r.webCommit, ...r.env })
    .map(([k, v]) => `<tr><th>${k}</th><td>${esc(String(v))}</td></tr>`).join("");
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Memory bench ${esc(r.label)}</title><style>
:root{--bg:#fff;--fg:#1c1c1e;--mut:#6e6e73;--line:#e5e5ea;--card:#f7f7f8;--c0:#2563eb;--c1:#d97706;--c2:#059669;--r:rgba(0,0,0,.28);
--k0:#2563eb;--k1:#7c3aed;--k2:#db2777;--k3:#d97706;--k4:#9ca3af;color-scheme:light}
@media (prefers-color-scheme:dark){:root{--bg:#161618;--fg:#f2f2f7;--mut:#98989f;--line:#2c2c30;--card:#1f1f22;--c0:#60a5fa;--c1:#fbbf24;--c2:#34d399;--r:rgba(0,0,0,.4);
--k0:#60a5fa;--k1:#a78bfa;--k2:#f472b6;--k3:#fbbf24;--k4:#6b7280;color-scheme:dark}}
html,body{background:var(--bg);color:var(--fg)}body{font:14px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;margin:0 auto;max-width:960px;padding:24px 16px}
h1{font-size:22px;margin:0 0 4px}h2{font-size:16px;margin:32px 0 10px}h3{font-size:13px;margin:0 0 6px;color:var(--mut)}p{color:var(--mut);margin:4px 0}
table{border-collapse:collapse;width:100%}th,td{padding:6px 8px;border-bottom:1px solid var(--line);text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}
th{text-align:left;font-weight:500}thead th{color:var(--mut);font-weight:500;font-size:12px;text-align:right}thead th:first-child{text-align:left}small{color:var(--mut)}
.wrap{overflow-x:auto}svg{width:100%;height:auto;display:block}.lbl,.val,.axis{fill:var(--fg);font-size:13px}.small,.axis{font-size:11px;fill:var(--mut)}
.b0{fill:var(--c0)}.b1{fill:var(--c1)}.b2{fill:var(--c2)}.p{opacity:.45}.r{fill:var(--r)}.grid{stroke:var(--line)}
.l0,.l1,.l2{fill:none;stroke-width:2}.l0{stroke:var(--c0)}.l1{stroke:var(--c1)}.l2{stroke:var(--c2)}
.c0{fill:var(--k0);background:var(--k0)}.c1{fill:var(--k1);background:var(--k1)}.c2{fill:var(--k2);background:var(--k2)}.c3{fill:var(--k3);background:var(--k3)}.c4{fill:var(--k4);background:var(--k4)}
i{display:inline-block;width:10px;height:10px;border-radius:2px;margin-right:6px;vertical-align:-1px}span i.b0{background:var(--c0)}span i.b1{background:var(--c1)}span i.b2{background:var(--c2)}
.legend{display:flex;gap:16px;flex-wrap:wrap;color:var(--mut);font-size:12px;margin:6px 0}.grid3{display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:16px}
.env{max-width:520px}.env td{text-align:left;white-space:normal}.cats{max-width:360px;margin-top:8px}
</style></head><body>
<h1>Memory &amp; CPU: desktop vs webview vs Chrome</h1><p>${esc(r.label)} · ${esc(r.scenario)}</p>
<h2>Comparison</h2><p>Medians over ${r.runs} run(s), min–max in grey. Footprint = phys_footprint summed over the client's processes, median of the idle samples.</p>
<div class="wrap"><table><thead><tr><th>Client</th><th>Footprint MB</th><th>Renderer MB</th><th>Peak MB</th><th>Idle CPU %</th><th>Threads</th><th>Processes</th><th>Disk</th></tr></thead><tbody>${rows}</tbody></table></div>
<p>Focus: a client's process was the frontmost app in ${cs.map((c) => `${r.clients[c]!.runs.reduce((s, x) => s + (x.focus ?? 0), 0)}`).join(" / ")} of ${cs.map((c) => `${r.clients[c]!.runs.reduce((s, x) => s + (x.samples ?? 0), 0)}`).join(" / ")} samples (${cs.map((c) => NAMES[c]).join(" / ")}); it must be 0.</p>
<h2>Footprint</h2><p>Bar: idle footprint (darker part: the renderer process alone). Thin bar: peak from launch on.</p>${bars}
<h2>Desktop footprint by category</h2><p>MALLOC: the heap (decoded images, text layout). IOSurface: window surfaces. IOAccelerator: GPU textures.</p>${catHtml}
<h2>Processes</h2><p>Footprint per process role: median of the idle samples, then of the runs (roles need not add up to the total median).</p><div class="grid3">${procTables}</div>
<h2>History</h2><p>Median idle footprint per bench run (bench/mem-history.jsonl).</p><div class="legend">${legend}</div>${histHtml}
<h2>Environment</h2><table class="env">${env}</table>
</body></html>
`;
}
