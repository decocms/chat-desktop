// Memory/CPU of the same room in three clients: this desktop app (release), a Tauri-equivalent shell
// (examples/webview.rs: wry's WKWebView) and a Chromium tab (Playwright, headed). Same data: a parity-bench reference
// left up with `--keep` (DEV_EMAIL on loopback, seeded rooms, the tokens in bench/out/.home).
//
//   cargo build --release --example webview && cargo build --release
//   DECO_BENCH_WEB=<chat checkout> bun bench/mem.ts --origin http://127.0.0.1:8813 --room <id> [--settle 30] [--only desktop,webview,chromium]
//
// Per client: wait for load (15 s) and --settle s, then footprint (phys_footprint), RSS, threads per process, and CPU
// over the next --settle s idle. WebKit's XPC processes have launchd as parent: the ones new since launch are counted.
// Run one client per invocation (--only): after the desktop, the webview found no processes in the same run.
// GPU processes (Chrome's, WebKit's) vary a lot run to run (21–269 MB): take several samples. --categories prints
// footprint's top categories per process. Chromium is the installed Google Chrome (channel "chrome", own temp profile).
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { $ } from "bun";

const ROOT = resolve(import.meta.dir, "..");
const args = process.argv.slice(2);
const opt = (n: string, d?: string) => (args.includes(`--${n}`) ? args[args.indexOf(`--${n}`) + 1] : d);
const origin = opt("origin", "http://127.0.0.1:8813")!;
const room = opt("room")!;
const settle = Number(opt("settle", "30")) * 1000;
const only = opt("only")?.split(",");
const [W, H] = [1360, 860];
const url = `${origin}/b/${room}`;
const home = join(ROOT, "bench/out/.home");

type Proc = { pid: number; ppid: number; cpu: number; rss: number; cmd: string };
const cpuSecs = (t: string) => t.split(":").reduce((a, x) => a * 60 + Number(x), 0);
async function procs(): Promise<Proc[]> {
  const out = await $`ps -axo pid=,ppid=,time=,rss=,command=`.quiet().text();
  return out.trim().split("\n").map((l) => {
    const [pid, ppid, time, rss, ...cmd] = l.trim().split(/\s+/);
    return { pid: +pid, ppid: +ppid, cpu: cpuSecs(time), rss: +rss * 1024, cmd: cmd.join(" ") };
  });
}
const tree = (all: Proc[], root: number): Proc[] => {
  const out = all.filter((p) => p.pid === root);
  for (let i = 0; i < out.length; i++) out.push(...all.filter((p) => p.ppid === out[i].pid));
  return out;
};
async function footprint(pid: number) {
  const t = await $`footprint -p ${pid} -f bytes --noCategories`.nothrow().quiet().text();
  return Number(t.match(/Footprint: (\d+) B/)?.[1] ?? NaN);
}
async function threads(pid: number) {
  return (await $`ps -M -p ${pid}`.nothrow().quiet().text()).trim().split("\n").length - 1;
}
const webkit = (p: Proc) => /com\.apple\.WebKit\.(WebContent|Networking|GPU)/.test(p.cmd);
const MB = (b: number) => Math.round(b / 1048576);

/** pids → per-process numbers, CPU % over `settle` ms. */
async function measure(name: string, pids: () => Promise<Proc[]>, label: (p: Proc) => string) {
  await Bun.sleep(15000 + settle);
  const a = await pids();
  const t0 = performance.now();
  await Bun.sleep(settle);
  const b = await pids();
  const secs = (performance.now() - t0) / 1000;
  const rows = [];
  for (const p of b) {
    const before = a.find((x) => x.pid === p.pid);
    rows.push({ proc: label(p), pid: p.pid, footprintMB: MB(await footprint(p.pid)), rssMB: MB(p.rss), threads: await threads(p.pid),
      cpuPct: before ? Math.round((1000 * (p.cpu - before.cpu)) / secs) / 10 : null });
  }
  const sum = (k: "footprintMB" | "rssMB" | "threads") => rows.reduce((s, r) => s + r[k], 0);
  console.log(`\n## ${name}`);
  console.table(rows);
  if (args.includes("--categories")) for (const r of rows) console.log((await $`footprint -p ${r.pid}`.nothrow().quiet().text()).split("\n").slice(0, 14).join("\n"));
  console.log(`total: footprint ${sum("footprintMB")} MB, RSS ${sum("rssMB")} MB, threads ${sum("threads")}, CPU ${Math.round(rows.reduce((s, r) => s + (r.cpuPct ?? 0), 0) * 10) / 10}%`);
  return rows;
}

if (!only || only.includes("desktop")) {
  const p = Bun.spawn([join(ROOT, "target/release/deco-chat-desktop")], {
    env: { ...process.env, LANG: "pt_BR.UTF-8", VIBEBOOK_HOME: home, DECO_PERSON_FILE: join(home, "person.json"), DECO_ORIGIN: origin,
      DECO_ROOM: room, DECO_THEME: "light", DECO_SIZE: `${W}x${H}` },
    stdout: "ignore", stderr: "ignore",
  });
  await measure("desktop (release)", async () => tree(await procs(), p.pid), () => "deco-chat-desktop");
  p.kill();
  await p.exited;
}

if (!only || only.includes("webview")) {
  const before = new Set((await procs()).filter(webkit).map((p) => p.pid));
  const p = Bun.spawn([join(ROOT, "target/release/examples/webview"), url, String(W), String(H)], { stdout: "ignore", stderr: "inherit" });
  await measure("Tauri-equivalent (wry WKWebView)", async () => {
    const all = await procs();
    return [...tree(all, p.pid), ...all.filter((x) => webkit(x) && !before.has(x.pid))];
  }, (x) => (x.pid === p.pid ? "host (webview)" : x.cmd.match(/com\.apple\.WebKit\.\w+/)![0]));
  p.kill();
  await p.exited;
}

if (!only || only.includes("chromium")) {
  const req = createRequire(join(process.env.DECO_BENCH_WEB!, "package.json"));
  const { chromium } = req("playwright") as typeof import("playwright");
  const dir = (await $`mktemp -d`.text()).trim();
  // Fake media devices: the page must never make macOS ask for the microphone or camera.
  const ctx = await chromium.launchPersistentContext(dir, {
    // a real Chrome build (the headless shell has no window); its own profile dir: never the user's browser profile
    channel: process.env.DECO_MEM_CHANNEL ?? "chrome", headless: false, viewport: null, colorScheme: "light", locale: "pt-BR",
    args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", `--window-size=${W},${H}`],
  });
  const page = ctx.pages()[0] ?? (await ctx.newPage());
  await page.goto(url, { waitUntil: "networkidle" });
  const all = await procs();
  const main = all.find((x) => x.cmd.includes(`--user-data-dir=${dir}`) && !x.cmd.includes("--type="))!;
  await measure("Chromium tab (headed)", async () => tree(await procs(), main.pid),
    (x) => (x.pid === main.pid ? "browser" : `${x.cmd.match(/--type=([\w-]+)/)?.[1] ?? "?"}${x.cmd.match(/--utility-sub-type=([\w.]+)/)?.[1]?.replace(/^.*\./, ":") ?? ""}`));
  await ctx.close();
  await $`rm -rf ${dir}`.quiet();
}
