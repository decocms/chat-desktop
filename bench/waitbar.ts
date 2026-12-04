// The waits bar's interactions (src/waitbar.rs), clicked through by the desktop and checked on the server.
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> DECO_BIN=<a copy of this branch's debug build> \
//     DECO_BENCH_PORT=8897 bun bench/waitbar.ts [--only a,b] [--keep]
//
// A local chat Worker (as bench/parity.ts) gets a room with two threads: ana's task in review (a t<task> wait for her)
// and ana's request her agent is blocked on (MCP `ack` status blocked: a b<msg> wait). Each check runs the app with
// DECO_PROBE=<check> on one of them (probe.rs clicks, waitbar.rs wait_verdict judges what the bar did) and then reads
// the server: the task's status (room.get) and ana's waits (/api/me). The wait is put back before each check.
// Test data only: DEV_EMAIL ana@example.test on loopback, no real token.
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { startRef, seeder, say } from "./ref";
import type * as Playwright from "playwright";

const ROOT = resolve(import.meta.dir, "..");
const arg = (k: string) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : undefined; };
const only = arg("--only")?.split(",");
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8897);
const GIT_REF = process.env.DECO_BENCH_REF ?? "origin/main";
const webDir = join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`);
const ref = await startRef({ port: PORT, dir: webDir, src: process.env.DECO_BENCH_WEB, gitRef: GIT_REF, log: join(ROOT, "bench/out/waitbar-worker.log") });
const { base } = ref;
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof Playwright;
const browser = await chromium.launch();
const ctx = await browser.newContext({ locale: "pt-BR" });
await ctx.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
const page = await ctx.newPage();
const { newRoom, commands, agentToken, agent, writeHome } = seeder(base, page);

// ---------- seed ----------
const T_THREAD = "5a175e00", B_THREAD = "b10c4ed0";
const me = (await (await fetch(`${base}/api/me`)).json()) as any;
const room = await newRoom("Sala da espera (interação)");
await commands(room, [
  { t: "epic", id: T_THREAD, title: "Resumo pro time" },
  { t: "task.add", epic: T_THREAD, title: "Revisar o resumo antes de enviar pro time" },
  { t: "epic", id: B_THREAD, title: "Deploy da revisão" },
  say(B_THREAD, "Roda os testes e sobe a revisão, por favor."),
]);
async function roomGet(thread: string) {
  return page.evaluate(async ({ room, thread }) => {
    const r = await fetch("/api/rpc", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "room.get", params: { room, thread } }) });
    return ((await r.json()) as any).result;
  }, { room, thread });
}
const task = async () => (await roomGet(T_THREAD)).epics.find((e: any) => e.id === T_THREAD).tasks[0];
const taskId: string = (await task()).id;
const asked = ((await roomGet(B_THREAD)).messages as any[]).filter((m) => m.thread === B_THREAD).at(-1).id as number;
await commands(room, [{ t: "task.assign", id: taskId, owner: me.email }]);

// ana's agent, switched on in the room (agents start off in a new room: decocms/chat scripts/test-mcp.ts switchOn)
const token = await agentToken("rooms", "Waits bench");
const offNow = async () => (await agent(token, "open_doc", { room_id: room }))?.off === true;
for (let i = 0; i < 50 && (await offNow()); i++) {
  const { agents } = (await (await fetch(`${base}/api/books/${room}/agents`)).json()) as any;
  for (const a of agents.filter((a: any) => a.id && !a.machine && !a.agent && a.delivery === false))
    await fetch(`${base}/api/books/${room}/delivery`, { method: "POST", headers: { origin: base, "content-type": "application/json" }, body: JSON.stringify({ agent: a.id, on: true }) });
  await Bun.sleep(100);
}
const person = await agentToken("person offline_access", "Waits bench");
const home = join(ROOT, "bench/out/waitbar-home");
const personFile = writeHome(home, token, person);

const waits = async () => (((await (await fetch(`${base}/api/me`)).json()) as any).waits ?? []).filter((w: any) => w.book_id === room).map((w: any) => w.ref as string);
const listed = async (r: string, want: boolean) => {
  for (let i = 0; i < 40; i++) if ((await waits()).includes(r) === want) return true; else await Bun.sleep(250);
  return false;
};
const T = `t${taskId}`, B = `b${asked}`;
/** The t wait back: the task in review again (src/book.ts epicsChanged). */
async function review() {
  if ((await task()).status !== "review") await commands(room, [{ t: "task.status", id: taskId, status: "review" }]);
  if (!(await listed(T, true))) throw new Error(`no ${T} after review: ${await waits()}`);
}
/** The b wait back: the agent says again it is stuck in its terminal on ana's request. */
async function blocked() {
  if (!(await waits()).includes(B)) await agent(token, "ack", { room_id: room, message_id: asked, status: "blocked", note: "Permitir rodar bun test?" });
  if (!(await listed(B, true))) throw new Error(`no ${B} after ack blocked: ${await waits()}`);
}

// ---------- checks ----------
type Check = { name: string; thread: string; setup: () => Promise<void>; server: () => Promise<[boolean, string]> };
const status = (want: string) => async (): Promise<[boolean, string]> => { const s = (await task()).status; return [s === want, `task ${s}`]; };
const wait = (r: string, want: boolean) => async (): Promise<[boolean, string]> => [await listed(r, want), `${r} ${want ? "still" : "no longer"} in /api/me: ${(await waits()).join(",") || "none"}`];
const both = (a: () => Promise<[boolean, string]>, b: () => Promise<[boolean, string]>) => async (): Promise<[boolean, string]> => {
  const [x, y] = [await a(), await b()];
  return [x[0] && y[0], `${x[1]}; ${y[1]}`];
};
const CHECKS: Check[] = [
  { name: "write_waitbar_approve", thread: T_THREAD, setup: review, server: both(status("done"), wait(T, false)) },
  { name: "write_waitbar_return", thread: T_THREAD, setup: review, server: both(status("doing"), wait(T, false)) },
  { name: "waitbar_other", thread: T_THREAD, setup: review, server: both(status("review"), wait(T, true)) },
  { name: "waitbar_esc", thread: T_THREAD, setup: review, server: both(status("review"), wait(T, true)) },
  { name: "write_waitbar_undo", thread: B_THREAD, setup: blocked, server: wait(B, true) },
  { name: "write_waitbar_feito", thread: B_THREAD, setup: blocked, server: wait(B, false) },
  { name: "write_waitbar_leave", thread: B_THREAD, setup: blocked, server: wait(B, false) },
].filter((c) => !only || only.includes(c.name));

const BIN = process.env.DECO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "debug/deco-chat-desktop");
const rows: string[] = [];
let failed = 0;
for (const c of CHECKS) {
  await c.setup();
  const p = Bun.spawn([BIN], {
    env: {
      ...process.env, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", VIBEBOOK_HOME: home, DECO_PERSON_FILE: personFile, DECO_ORIGIN: base,
      DECO_ROOM: room, DECO_EPIC: c.thread, DECO_SIZE: "1360x860", DECO_DOC: "0", DECO_PROBE: c.name,
    },
    stdout: "pipe", stderr: "pipe",
  });
  const t = setTimeout(() => p.kill(9), 60000); // a hung run: killed at 60 s
  const [out, err] = [await new Response(p.stdout).text(), await new Response(p.stderr).text()];
  await p.exited;
  clearTimeout(t);
  const v = out.split("\n").flatMap((l) => { try { const j = JSON.parse(l); return j?.probe ? [j] : []; } catch { return []; } }).at(-1) ?? { pass: false, detail: `no verdict (exit ${p.exitCode}): ${err.split("\n").filter((l) => /error|panic/i.test(l)).slice(-3).join(" | ")}` };
  const [ok, srv] = await c.server();
  const pass = v.pass && ok;
  failed += pass ? 0 : 1;
  rows.push(`| \`${c.name}\` | ${pass ? "✅" : "❌"} | ${String(v.detail).replace(/\|/g, "\\|")} | ${srv} |`);
  console.log(`${pass ? "ok  " : "FAIL"} ${c.name}: app ${v.pass}, server ${ok}: ${v.detail} / ${srv}`);
}
console.log(["", "| check | | app (wait_verdict) | server |", "|---|---|---|---|", ...rows].join("\n"));
await browser.close();
if (!process.argv.includes("--keep")) await ref.stop();
process.exit(failed ? 1 : 0);
