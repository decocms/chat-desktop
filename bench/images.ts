// The pictures of a room you left are freed (panels.rs forget_heavy): footprint and image textures before and after
// a room switch.
//
//   DECO_BENCH_WEB=<decocms/chat checkout with node_modules> DECO_BIN=<a release build> bun bench/images.ts
//
// A local chat Worker (as bench/cpu.ts): room A with 6 PNGs of 2880×1800 in its last message (decoded to 1600 px:
// ~6 MB of texture each), room B with one line. The app opens on A (temp HOME) with DECO_PROBE=room_switch_frees_images:
// once A's images are on screen it opens B (Ctrl+Tab) and reports the image textures it holds before and after.
// `footprint` samples the app every second: its peak on A and its last sample on B. Test data only: loopback.
import { createRequire } from "node:module";
import { deflateSync } from "node:zlib";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { startRef, seeder, say } from "./ref";
import type * as Playwright from "playwright";

const ROOT = resolve(import.meta.dir, "..");
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8898);
const GIT_REF = process.env.DECO_BENCH_REF ?? "origin/main";
const webDir = join(ROOT, `bench/out/web-ref-${GIT_REF.replace(/\W/g, "_")}`);
const ref = await startRef({ port: PORT, dir: webDir, src: process.env.DECO_BENCH_WEB, gitRef: GIT_REF, log: join(ROOT, "bench/out/images-worker.log") });
const { base } = ref;
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof Playwright;
const browser = await chromium.launch();
const page = await (await browser.newContext({ locale: "pt-BR" })).newPage();
const { newRoom, commands, agentToken, agent, upload, writeHome } = seeder(base, page);

/** A w×h RGB PNG, its hue from `n` (mem.ts's drawing). Same bytes every run. */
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
  ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw, { level: 6 })), chunk("IEND", Buffer.alloc(0))]));
}

const b = await newRoom("Sala sem imagens");
await commands(b, [say("main", "Nada para ver aqui.")]);
const a = await newRoom("Sala das imagens");
const files = [];
for (let i = 0; i < 6; i++) files.push(await upload(a, `imagem-${i + 1}.png`, "image/png", png(i)));
await commands(a, [{ ...say("main", "Seis imagens grandes:"), files }]);
const token = await agentToken("rooms", "Images bench");
// the agent switched on in both rooms (agents start off in a new room: as bench/waitbar.ts)
for (const room of [a, b]) {
  const offNow = async () => (await agent(token, "open_doc", { room_id: room }))?.off === true;
  for (let i = 0; i < 50 && (await offNow()); i++) {
    const { agents } = (await (await fetch(`${base}/api/books/${room}/agents`)).json()) as any;
    for (const x of agents.filter((x: any) => x.id && !x.machine && !x.agent && x.delivery === false))
      await fetch(`${base}/api/books/${room}/delivery`, { method: "POST", headers: { origin: base, "content-type": "application/json" }, body: JSON.stringify({ agent: x.id, on: true }) });
    await Bun.sleep(100);
  }
}
const person = await agentToken("person offline_access", "Images bench");
const home = join(ROOT, "bench/out/images-home");
const personFile = writeHome(home, token, person);
await browser.close();

const BIN = process.env.DECO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "release/deco-chat-desktop");
const h = mkdtempSync(join(tmpdir(), "deco-images-"));
const p = Bun.spawn([BIN], {
  env: { ...process.env, HOME: h, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", VIBEBOOK_HOME: home, DECO_PERSON_FILE: personFile,
    DECO_ORIGIN: base, DECO_ROOM: a, DECO_DOC: "0", DECO_THEME: "light", DECO_SIZE: "1360x860", DECO_PROBE: "room_switch_frees_images" },
  stdout: "pipe", stderr: "ignore",
});
const samples: number[] = [];
let sampling = true;
(async () => {
  while (sampling) {
    const f = Bun.spawn(["footprint", "-p", String(p.pid)], { stdout: "pipe", stderr: "ignore" });
    const m = (await new Response(f.stdout).text()).match(/Footprint: ([\d.]+) (KB|MB|GB)/);
    if (m && sampling) samples.push(Number(m[1]) * ({ KB: 1 / 1024, MB: 1, GB: 1024 } as Record<string, number>)[m[2]]);
    await Bun.sleep(250);
  }
})();
const kill = setTimeout(() => p.kill(9), 90000);
const out = await new Response(p.stdout).text();
await p.exited;
sampling = false;
clearTimeout(kill);
rmSync(h, { recursive: true, force: true });
const v = out.split("\n").flatMap((l) => { try { const j = JSON.parse(l); return j?.probe ? [j] : []; } catch { return []; } }).at(-1);
console.log(`${v?.pass ? "ok  " : "FAIL"} ${v?.detail ?? `no verdict (exit ${p.exitCode})`}`);
console.log(`footprint: peak ${Math.round(Math.max(...samples))} MB, last ${Math.round(samples.at(-1) ?? 0)} MB (${samples.map(Math.round).join(" ")})`);
if (!process.argv.includes("--keep")) await ref.stop();
process.exit(v?.pass ? 0 : 1);
