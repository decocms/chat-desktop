// The call bench: the web and this app in the same room's call, each hearing the other (AGENTS.md "Calls").
//
//   DECO_BENCH_WEB=<chat checkout with node_modules> DECO_BENCH_SFU_APP_ID=<id> DECO_BENCH_SFU_TOKEN=<secret> \
//     bun bench/call.ts [--label x]
//
// Needs a Cloudflare Realtime SFU app (the reference Worker's REALTIME_SFU_APP_ID / REALTIME_SFU_APP_SECRET): without
// those two variables it prints SKIP and exits 0. The SFU is the only thing that leaves the machine (media and its
// API, with that app's secret, from the local Worker); everything else is loopback test data.
//
// - The reference Worker (bench/ref.ts) on 127.0.0.1:8820 (DECO_CALL_PORT) with the SFU's two variables and
//   NATIVE_CALLS=on (decocms/chat#959), one room of ana with bia in it.
// - ana on the web (headless Chromium, fake devices: her microphone is the chat checkout's
//   scripts/fixtures/call-noise.wav) clicks "Iniciar chamada".
// - bia on this app (built with --features calls; DECO_CALLS=1, DECO_CALL_AUDIO = a 440 Hz tone, libwebrtc's synthetic
//   device: no microphone, no speaker) runs DECO_PROBE=write_call_audio: "Entrar na call" from the sidebar row; ana's
//   voice must arrive (bytes, level); mute → call.get says muted; Sair → call.get no longer lists bia.
// - Meanwhile the web must receive bia's voice (inbound-rtp audio: bytes and level), read from the page's own
//   RTCPeerConnection.
// Writes bench/out/call/<label>/report.json; exit 1 when a side fails.
import { existsSync, mkdirSync, writeFileSync, mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { $ } from "bun";
import { startRef, seeder } from "./ref";

const SFU_ID = process.env.DECO_BENCH_SFU_APP_ID, SFU_TOKEN = process.env.DECO_BENCH_SFU_TOKEN;
if (!SFU_ID || !SFU_TOKEN) {
  console.log("SKIP call bench: set DECO_BENCH_SFU_APP_ID and DECO_BENCH_SFU_TOKEN (a Cloudflare Realtime SFU app) to run it.");
  process.exit(0);
}
const WEB_SRC = process.env.DECO_BENCH_WEB;
if (!WEB_SRC) throw new Error("set DECO_BENCH_WEB to a decocms/chat checkout with node_modules");
const ROOT = resolve(import.meta.dir, "..");
const args = process.argv.slice(2);
const label = args.includes("--label") ? args[args.indexOf("--label") + 1]! : "latest";
const OUT = join(ROOT, "bench/out/call", label);
mkdirSync(OUT, { recursive: true });
const PORT = Number(process.env.DECO_CALL_PORT ?? 8820);
const REF = join(ROOT, "bench/out/web-ref-call");
const ANA = "ana@example.test", BIA = "bia@example.test";

// The app with the call engine: the pinned libwebrtc (scripts/webrtc.sh) unless LK_CUSTOM_WEBRTC is set.
const target = process.arch === "arm64" ? "aarch64-apple-darwin" : process.platform === "darwin" ? "x86_64-apple-darwin" : process.platform === "win32" ? "x86_64-pc-windows-msvc" : "x86_64-unknown-linux-gnu";
const lk = process.env.LK_CUSTOM_WEBRTC ?? (await $`scripts/webrtc.sh ${target}`.cwd(ROOT).text()).trim();
await $`cargo build --features calls`.cwd(ROOT).env({ ...process.env, LK_CUSTOM_WEBRTC: lk });
const BIN = join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "debug/deco-chat-desktop");

// bia's voice: 6 s of 440 Hz, 48 kHz mono 16-bit, looped by the app
const tone = join(OUT, "tone.wav");
{
  const rate = 48000, n = rate * 6, data = Buffer.alloc(n * 2);
  for (let i = 0; i < n; i++) data.writeInt16LE(Math.round(9000 * Math.sin((2 * Math.PI * 440 * i) / rate)), i * 2);
  const h = Buffer.alloc(44);
  h.write("RIFF", 0); h.writeUInt32LE(36 + data.length, 4); h.write("WAVEfmt ", 8); h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20);
  h.writeUInt16LE(1, 22); h.writeUInt32LE(rate, 24); h.writeUInt32LE(rate * 2, 28); h.writeUInt16LE(2, 32); h.writeUInt16LE(16, 34);
  h.write("data", 36); h.writeUInt32LE(data.length, 40);
  writeFileSync(tone, Buffer.concat([h, data]));
}

const ref = await startRef({
  port: PORT, dir: REF, src: WEB_SRC, log: join(OUT, "worker.log"),
  vars: { REALTIME_SFU_APP_ID: SFU_ID, REALTIME_SFU_APP_SECRET: SFU_TOKEN, NATIVE_CALLS: "on" },
});
const { base } = ref;
const webDir = existsSync(join(REF, "node_modules")) ? REF : WEB_SRC;
const { chromium } = createRequire(join(webDir, "package.json"))("playwright") as typeof import("playwright");
const noise = join(WEB_SRC, "scripts/fixtures/call-noise.wav");
const browser = await chromium.launch({ args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", `--use-file-for-fake-audio-capture=${noise}`] });
const home = mkdtempSync(join(tmpdir(), "deco-call-bench-"));
const report: Record<string, unknown> = { label, base };
let desktop: ReturnType<typeof Bun.spawn> | null = null;
let failed = false;
try {
  async function person(email: string) {
    const ctx = await browser.newContext({ locale: "pt-BR", viewport: { width: 1360, height: 860 }, permissions: ["microphone"] });
    await ctx.addCookies([{ name: "dev_as", value: email, url: base }, { name: "vb_lang", value: "pt", url: base }]);
    await ctx.addInitScript(() => {
      // every connection the page makes, for its stats
      const w = window as unknown as { pcs: RTCPeerConnection[] }, proto = RTCPeerConnection.prototype as any, original = proto.setLocalDescription;
      w.pcs = [];
      proto.setLocalDescription = function (d?: RTCLocalSessionDescriptionInit) {
        if (!w.pcs.includes(this)) w.pcs.push(this);
        return original.call(this, d);
      };
    });
    return ctx.newPage();
  }
  const post = (page: any, path: string, body: unknown) =>
    page.evaluate(async ([to, json]: [string, unknown]) => {
      const r = await fetch(to, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(json) });
      return { status: r.status, text: await r.text() };
    }, [path, body]);
  const ana = await person(ANA), bia = await person(BIA);
  await ana.goto(`${base}/api/me`);
  await bia.goto(`${base}/api/me`);
  const made = await post(ana, "/api/books", { title: "Sala da call" });
  const room = JSON.parse(made.text).id as string;
  await post(ana, `/api/books/${room}/members`, { email: BIA });
  const yes = await post(bia, `/api/books/${room}/invite`, { yes: true });
  if (yes.status >= 300) throw new Error(`bia joining: ${yes.status}`);
  report.room = room;
  // bia's sessions for the app (person token: the call routes; an agent token: the CLI's session file)
  const s = seeder(base, bia);
  const personTok = await s.agentToken("person offline_access", "Call bench (bia)");
  const agentTok = await s.agentToken("rooms", "Call bench (bia)");
  const personFile = s.writeHome(home, agentTok, personTok);

  // ana starts the call on the web
  await ana.goto(`${base}/b/${room}`, { waitUntil: "networkidle" });
  if (await ana.getByRole("dialog").count()) await ana.keyboard.press("Escape");
  await ana.locator("[data-room-call-button]").first().click({ timeout: 30_000 });
  await ana.locator("[data-call-panel-mic]").first().waitFor({ timeout: 30_000 });
  await ana.waitForFunction(() => (window as any).pcs.length > 0, null, { timeout: 30_000 });
  console.log(`web: ana in the call of ${room}`);

  // bia joins from the app
  const env = {
    ...process.env, HOME: home, VIBEBOOK_HOME: home, DECO_PERSON_FILE: personFile, DECO_ORIGIN: base, DECO_ROOM: room,
    DECO_PROBE: "write_call_audio", DECO_CALLS: "1", DECO_CALL_AUDIO: tone, LANG: "pt_BR.UTF-8", DECO_THEME: "light",
  };
  desktop = Bun.spawn([BIN], { env, stdout: "pipe", stderr: "pipe" });
  const pid = desktop.pid;
  const kill = setTimeout(() => {
    console.log(`TIMEOUT: the app ran 180 s; stopping pid ${pid}`);
    desktop?.kill();
  }, 180_000);
  const errText = new Response(desktop.stderr).text();
  // the web hears bia: poll the page's inbound audio while the app runs
  let heard: any = null;
  const listen = (async () => {
    const end = Date.now() + 170_000;
    while (!heard && Date.now() < end && desktop?.exitCode === null) {
      heard = await ana.evaluate(async () => {
        for (const pc of (window as any).pcs as RTCPeerConnection[]) {
          const stats = await pc.getStats();
          for (const st of stats.values()) {
            if (st.type === "inbound-rtp" && st.kind === "audio" && st.bytesReceived > 2000 && (st.audioLevel ?? 0) > 0.01) {
              return { bytes: st.bytesReceived, packets: st.packetsReceived, level: st.audioLevel, mid: st.mid };
            }
          }
        }
        return null;
      }).catch(() => null);
      if (!heard) await Bun.sleep(500);
    }
  })();
  const out = await new Response(desktop.stdout).text();
  await desktop.exited;
  clearTimeout(kill);
  await listen;
  const err = await errText;
  writeFileSync(join(OUT, "desktop.log"), `${out}\n--- stderr ---\n${err}`);
  const line = out.split("\n").reverse().find((l) => l.startsWith("{") && l.includes('"probe"'));
  const probe = line ? JSON.parse(line) : { pass: false, detail: `no probe answer (exit ${desktop.exitCode}); see desktop.log` };
  report.desktop = probe;
  report.web = heard ? { pass: true, detail: `ana heard bia: ${JSON.stringify(heard)}` } : { pass: false, detail: "TIMEOUT: no audio from the app reached the web" };
  failed = !probe.pass || !heard;
  console.log(`desktop (bia): ${probe.pass ? "pass" : "FAIL"}: ${probe.detail}`);
  console.log(`web (ana): ${heard ? "pass" : "FAIL"}: ${(report.web as any).detail}`);
} catch (e) {
  failed = true;
  report.error = String(e);
  console.log(`FAIL: ${e}`);
} finally {
  if (desktop && desktop.exitCode === null) desktop.kill();
  writeFileSync(join(OUT, "report.json"), JSON.stringify(report, null, 2));
  await browser.close();
  await ref.stop();
  rmSync(home, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
