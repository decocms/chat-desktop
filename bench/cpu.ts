// Idle CPU while an agent works: the open thread shows "✻ … está fazendo isso" (the waits bar's turning mark) and the
// rail's ✻, the animations that stay on for as long as an agent works (most of the day for some people).
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> DECO_BIN=<a build> bun bench/cpu.ts [--secs 30] [--keep]
//
// A local chat Worker (as bench/waitbar.ts), one room, one thread with a request, the agent's ack doing on it and a task in doing.
// The app opens on that thread, its doc beside it (a temp HOME, nothing of yours) and is left alone; after 15 s it is sampled for --secs
// with `ps` (CPU time). Prints the app's mean CPU %. Test data only: loopback, no real token.
import { createRequire } from "node:module";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { startRef, seeder, say } from "./ref";
import type * as Playwright from "playwright";

const ROOT = resolve(import.meta.dir, "..");
const arg = (k: string) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : undefined; };
const SECS = Number(arg("--secs") ?? 30);
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8898);
const GIT_REF = process.env.DECO_BENCH_REF ?? "origin/main";
const webDir = join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`);
const ref = await startRef({ port: PORT, dir: webDir, src: process.env.DECO_BENCH_WEB, gitRef: GIT_REF, log: join(ROOT, "bench/out/cpu-worker.log") });
const { base } = ref;
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof Playwright;
const browser = await chromium.launch();
const page = await (await browser.newContext({ locale: "pt-BR" })).newPage();
const { newRoom, commands, agentToken, agent, writeHome } = seeder(base, page);

const THREAD = "c0ffee00";
const room = await newRoom("Sala do agente trabalhando");
await commands(room, [{ t: "epic", id: THREAD, title: "Medir a CPU" }, say(THREAD, "Mede a CPU do app, por favor.")]);
const token = await agentToken("rooms", "CPU bench");
const offNow = async () => (await agent(token, "open_doc", { room_id: room }))?.off === true;
for (let i = 0; i < 50 && (await offNow()); i++) {
  const { agents } = (await (await fetch(`${base}/api/books/${room}/agents`)).json()) as any;
  for (const a of agents.filter((a: any) => a.id && !a.machine && !a.agent && a.delivery === false))
    await fetch(`${base}/api/books/${room}/delivery`, { method: "POST", headers: { origin: base, "content-type": "application/json" }, body: JSON.stringify({ agent: a.id, on: true }) });
  await Bun.sleep(100);
}
await agent(token, "ack", { room_id: room, status: "doing" });
// a task in doing: its row's turning ✻ in the thread's doc and the chat's "… está fazendo isso" block (web doingTask)
await commands(room, [{ t: "task.add", epic: THREAD, title: "Medir a CPU parado" }]);
const tasks = async () => page.evaluate(async ({ room, thread }: { room: string; thread: string }) => {
  const r = await fetch("/api/rpc", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "room.get", params: { room, thread } }) });
  return ((await r.json()) as any).result.epics.find((e: any) => e.id === thread).tasks;
}, { room, thread: THREAD });
await commands(room, [{ t: "task.status", id: (await tasks())[0].id, status: "doing" }]);
const person = await agentToken("person offline_access", "CPU bench");
const home = join(ROOT, "bench/out/cpu-home");
const personFile = writeHome(home, token, person);

console.log(`room ${room} thread ${THREAD}`);
const BIN = process.env.DECO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "release/deco-chat-desktop");
const h = mkdtempSync(join(tmpdir(), "deco-cpu-"));
const p = Bun.spawn([BIN], {
  env: { ...process.env, HOME: h, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", VIBEBOOK_HOME: home, DECO_PERSON_FILE: personFile,
    DECO_ORIGIN: base, DECO_ROOM: room, DECO_EPIC: THREAD, DECO_THEME: "light", DECO_SIZE: "1360x860" },
  stdout: "ignore", stderr: "ignore",
});
const cpuSecs = () => {
  const t = new TextDecoder().decode(Bun.spawnSync(["ps", "-o", "time=", "-p", String(p.pid)]).stdout).trim();
  return t.split(":").reduce((a, x) => a * 60 + Number(x), 0);
};
await Bun.sleep(15000);
const [c0, t0] = [cpuSecs(), performance.now()];
await Bun.sleep(SECS * 1000);
const pct = ((cpuSecs() - c0) / ((performance.now() - t0) / 1000)) * 100;
console.log(`app CPU while an agent works: ${pct.toFixed(1)} % (mean of ${SECS} s)`);
p.kill();
await p.exited;
rmSync(h, { recursive: true, force: true });
await browser.close();
if (!process.argv.includes("--keep")) await ref.stop();
