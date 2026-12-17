// Parity bench: the web app (reference) × this desktop client, same data, same window size.
// Approach copied from ~/Projects/parity: capture both sides per named state, pixel-diff per region,
// a functional checklist judged on both sides (inconclusive when the reference itself fails),
// score 100·(…) capped at 79 while any critical check fails.
//
//   DECO_BENCH_WEB=<chat checkout with node_modules> bun bench/bench.ts [--label before] [--only a,b] [--no-checks]
//   --web-only: the web's side alone (no build, no desktop): says which states and checks the web no longer does.
//   DECO_BENCH_PORT=8799 (default 8798: another run may hold it), DECO_BENCH_REF=main (default HEAD of the checkout)
//
// The desktop runs live (src/live.rs) with a person token minted here into bench/out/.home/person.json (0600,
// DECO_PERSON_FILE): never the Keychain. DECO_LIVE=0 makes it read over /mcp as before.
//
// Writes bench/out/<label>/{report.json,report.md,<state>.png (web | desktop | diff)}.
// Test data only: a local chat Worker (DEV_EMAIL, loopback) with seeded rooms; no real token, no Keychain.
import { createRequire } from "node:module";
import { existsSync, mkdirSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { $ } from "bun";
import { startRef, seeder, say } from "./ref";

const ROOT = resolve(import.meta.dir, "..");
const args = process.argv.slice(2);
const opt = (n: string) => (args.includes(`--${n}`) ? args[args.indexOf(`--${n}`) + 1] : undefined);
const label = opt("label") ?? "latest";
const only = opt("only")?.split(",");
const WEB_ONLY = args.includes("--web-only");
const OUT = join(ROOT, "bench/out", label);
const PORT = Number(process.env.DECO_BENCH_PORT ?? 8798);
const WEB_REF = process.env.DECO_BENCH_REF ?? "HEAD";
const WEB_SRC = process.env.DECO_BENCH_WEB;
// our own copy of the web at the checkout's HEAD (or DECO_BENCH_REF)
const REF = join(ROOT, WEB_REF === "HEAD" ? "bench/out/web-ref" : `bench/out/web-ref-${WEB_REF.replace(/\W/g, "_")}`);
mkdirSync(OUT, { recursive: true });

// ---------- reference Worker ----------
const ref = await startRef({ port: PORT, dir: REF, src: WEB_SRC, gitRef: WEB_REF, log: join(ROOT, "bench/out/worker.log"), base: process.env.DECO_BENCH_ORIGIN });
const { base, ensureUp } = ref;
const webDir = existsSync(join(REF, "node_modules")) ? REF : WEB_SRC!;
const req = createRequire(join(webDir, "package.json"));
const { chromium } = req("playwright") as typeof import("playwright");
const { switchOn } = (await import(join(webDir, "scripts/test-mcp.ts"))) as {
  switchOn: (room: string, probe: () => Promise<unknown>, http: { get(p: string): Promise<unknown>; post(p: string, b: unknown): Promise<void> }) => Promise<void>;
};

// ---------- seed ----------
// Fake media devices: the web app must never make macOS ask for the microphone or camera.
const browser = await chromium.launch({ args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
// Gui uses deco.chat in Portuguese: the reference runs in pt-BR (the web's own vb_lang choice + browser locale).
const PT = { locale: "pt-BR", timezoneId: Intl.DateTimeFormat().resolvedOptions().timeZone };
const ptCookie = (ctx: any) => ctx.addCookies([{ name: "vb_lang", value: "pt", url: base }]);
const ctx0 = await browser.newContext(PT);
await ptCookie(ctx0);
const page0 = await ctx0.newPage();
const { newRoom, commands, agentToken, agent: agentCall, upload, writeHome } = seeder(base, page0);
const EPIC = "be7c4b3e"; // the room picks 8 hex chars
const other = await newRoom("Outra sala de teste");
const room = await newRoom("Sala de bench");
const token = await agentToken();
// The person's own token (scope person, decocms/chat#656): the desktop reads and posts live as ana with it. A server
// without that scope grants `rooms` instead; on loopback it still acts as DEV_EMAIL on /api and /realtime.
const personTok = (await agentToken("person offline_access").catch(() => null)) ?? { access_token: token, scope: "rooms" };
// A second agent of ana (another @name): its read is a face under the messages (the first one's ack hides its own).
const token2 = await agentToken("rooms", "Parity bench 2");
/** A tool call that must land: a refusal ({ok:false, …}) is an error with its reason, not a message that is never there.
 *  (open_doc answers {off:true} while the agent is off in the room: switchOn reads that.) */
const agent = async (name: string, a: Record<string, unknown>, tok = token) => {
  const res = await agentCall(tok, name, a);
  if (name !== "open_doc" && (res === null || res?.ok === false || res?.off)) throw new Error(`${name} refused: ${JSON.stringify(res).slice(0, 200)}`);
  return res;
};
const http = {
  get: async (p: string) => (await fetch(base + p)).json(),
  post: async (p: string, data: unknown) =>
    void (await fetch(base + p, { method: "POST", headers: { origin: base, "content-type": "application/json" }, body: JSON.stringify(data) })),
};
for (const r of [room, other]) await switchOn(r, () => agent("open_doc", { room_id: r }), http);
await commands(room, [
  { t: "doc", text: "# Plano de teste\n\n**Objetivo:** medir a paridade entre o web e o desktop.\n\n## Contexto\n- Dados de teste, sala local\n- Mesma janela dos dois lados\n\n## Decisões\n- O web é a referência" },
  ...Array.from({ length: 60 }, (_, i) => say("main", `Mensagem de teste ${i + 1}: aquecendo a conversa da sala.`)),
  say("main", "Bom dia! Vamos medir a paridade do desktop hoje."),
  say("main", "Segunda linha, mesma pessoa, logo depois."),
]);
await agent("post", { room_id: room, thread: "main", text: "Feito. Resumo:\n\n- **web** é a referência\n- desktop em `egui`\n- score por região\n\n```\nbun bench/bench.ts\n```" });
const first = (await agent("read_room", { room_id: room, all: true })) as any;
const anchor = first?.messages?.at?.(-2)?.id;
await commands(room, [
  { t: "epic", id: EPIC, title: "Paridade do desktop", ...(anchor ? { from: anchor } : {}) },
  { t: "task.add", epic: EPIC, title: "Capturar web e desktop" },
  { t: "task.add", epic: EPIC, title: "Pontuar por região" },
  { t: "task.add", epic: EPIC, title: "Voltar com ⌘[ e gesto" },
  { t: "doc", epic: EPIC, text: "# Paridade do desktop\n\n**Objetivo:** fechar a distância visual e de interação.\n\n## Contexto\n- bench/bench.ts\n\n## Decisões\n- Back e resize primeiro" },
  say(EPIC, "Abri este épico para acompanhar o bench."),
]);
await agent("post", { room_id: room, thread: EPIC, text: "Vou começar pela captura dos dois lados." });
// The sidebar's thread list (EpicTree): 12 more threads, newer than EPIC, with each status and task progress, so the
// list stops at "Ver mais"; EPIC is pinned (first row, the pin icon) so the checks that click it still find it.
const STATUSES = ["doing", "review", "todo", "review", "doing", "todo", "review", "doing", "todo", "review", "todo", "doing"];
const ROWS = STATUSES.map((status, i) => ({ id: `5e${String(i).padStart(6, "0")}`, status, tasks: i % 3 === 0 ? 0 : i % 3 + 1 }));
await commands(room, [
  { t: "epic.pin", id: EPIC, pinned: true },
  ...ROWS.flatMap((r, i) => [
    { t: "epic", id: r.id, title: `Thread de teste ${i + 1}: ${r.status}` },
    ...(r.status === "todo" ? [] : [{ t: "epic.status", id: r.id, status: r.status }]),
    ...Array.from({ length: r.tasks }, (_, k) => ({ t: "task.add", epic: r.id, title: `Tarefa ${k + 1}` })),
  ]),
]);
const seededEpics = ((await agent("read_room", { room_id: room, all: true })) as any)?.epics ?? [];
// the first task of each thread with 2+ tasks done: a green bar part way, the others a gray track
await commands(room, seededEpics.filter((e: any) => e.id.startsWith("5e") && e.tasks?.length > 1).map((e: any) => ({ t: "task.toggle", id: e.tasks[0].id })));
// The decision log (the Decisões pane): one each for the web's check and the desktop's (each deletes one), one stays.
for (const [text, kind] of [["Aprovado: o web é a referência", "approval"], ["Decidido: back e resize primeiro", "decision"], ["Aprovado: bench local, sem token real", "approval"]])
  await agent("log_decision", { room_id: room, text, kind });
// Files for the files pane, in the other room (the captured room stays as before): an image and a text, uploaded as the
// web does (raw body, type and name in headers; DEV_EMAIL on loopback), then one message carrying both.
const files = [
  await upload(other, "polegar.png", "image/png", readFileSync(join(ROOT, "assets/icon.png"))),
  await upload(other, "notas.txt", "text/plain", "Notas do bench\nlinha dois\n"),
];
await commands(other, [say("main", "Uma sala a mais para o rail."), { ...say("main", "Arquivos do bench"), files }]);
// The other room's icon, set as the web's room settings do (raw PNG body, same origin): the rail draws it on both sides.
const iconRes = await fetch(`${base}/api/books/${other}/icon`, { method: "POST", headers: { origin: base, "content-type": "image/png" }, body: readFileSync(join(ROOT, "assets/icon.png")) });
if (!iconRes.ok) throw new Error(`room icon ${iconRes.status}`);
// ana's profile photo, uploaded as the web's settings do (raw PNG body, same origin): her messages draw it on both sides.
const photoRes = await fetch(`${base}/api/me/avatar`, { method: "POST", headers: { origin: base, "content-type": "image/png" }, body: readFileSync(join(ROOT, "assets/icon.png")) });
if (!photoRes.ok) throw new Error(`profile photo ${photoRes.status}`);
// Writes (the write_* checks) happen in a room of their own, so the captured room and the other checks stay as seeded.
const WEPIC = "a11ce0de";
const wroom = await newRoom("Sala de escrita");
await commands(wroom, [
  say("main", "Sala para os checks de escrita."),
  { t: "epic", id: WEPIC, title: "Escritas do desktop" },
  { t: "task.add", epic: WEPIC, title: "Tarefa de escrita" },
  { t: "task.add", epic: WEPIC, title: "Segunda tarefa" },
]);
await switchOn(wroom, () => agent("open_doc", { room_id: wroom }), http); // ana's agent posts the questions and cards
// A room app that talks to the host (MCP Apps bridge): it reads the room and posts as you (asked first); pinned too.
const appFile = await upload(wroom, "apps/bridge-test.html", "text/html", readFileSync(join(ROOT, "bench/apps/bridge-test.html"), "utf8"));
await commands(wroom, [{ ...say("main", "O app do bench"), files: [appFile] }, { t: "pin.add", kind: "app", ref: "bridge-test", title: "bridge-test" }]);
// The same app inline in a thread's doc (web DocumentApp; desktop: a webview in the doc's scroll), states docapp-*.
const DEPIC = "d0ca9900";
await commands(wroom, [
  { t: "epic", id: DEPIC, title: "Doc com app" },
  { t: "doc", epic: DEPIC, text: "# App no doc\n\nO app do bench, dentro do doc.\n\n[[app:room/bridge-test]]\n\nDepois do app." },
]);
// Message cards (bench/cards.json: the shapes of chat #663/#666's demos and a card with two long Fields, sample data),
// one thread each, posted by ana's agent; the `$file` card reads data/demo.json of the room.
const CARDS = JSON.parse(readFileSync(join(ROOT, "bench/cards.json"), "utf8"));
const cardEpic = (name: string) => `ca4d00${String(CARDS.cards.findIndex((c: any) => c.name === name) + 1).padStart(2, "0")}`;
const croom = await newRoom("Sala de cards");
await commands(croom, [say("main", "Cards com estado e gráficos."), ...CARDS.cards.map((c: any) => ({ t: "epic", id: cardEpic(c.name), title: `Card ${c.name}` }))]);
await switchOn(croom, () => agent("open_doc", { room_id: croom }), http);
// as agents do: upload_file, JSON as text (its message carries the file, which is how the desktop finds it by name)
await agent("upload_file", { room_id: croom, filename: "data/demo.json", content_type: "text/plain", text: JSON.stringify(CARDS.file) });
for (const c of CARDS.cards) await agent("post", { room_id: croom, thread: cardEpic(c.name), text: c.text, card: c.card });
// People (the people-* states, People's checks): other test people act through the local Worker's `dev_as` cookie
// (DEV_EMAIL on loopback picks the identity from it). bia joins the room and her agent touches it (model, repo, context
// and plan limits as the CLI's headers send them): an agent row under a person other than ana, on both sides. davi
// stays invited, carla asks to come in.
const asWho = (email: string) => ({ origin: base, "content-type": "application/json", cookie: `dev_as=${email}` });
const post = (path: string, body: unknown, email?: string) =>
  fetch(`${base}${path}`, { method: "POST", headers: email ? asWho(email) : { origin: base, "content-type": "application/json" }, body: JSON.stringify(body) });
/** Invited by ana and in: an accepted invite. */
async function joins(r: string, email: string) {
  await post(`/api/books/${r}/members`, { email });
  const yes = await post(`/api/books/${r}/invite`, { yes: true }, email);
  if (!yes.ok) throw new Error(`${email} joining ${r}: ${yes.status}`);
}
const BIA = "bia@example.test";
await joins(room, BIA);
const ctxBia = await browser.newContext(PT);
await ctxBia.addCookies([{ name: "dev_as", value: BIA, url: base }]);
const biaToken = await seeder(base, await ctxBia.newPage()).agentToken("rooms", "Bia bench"); // her page: her token
await ctxBia.close();
// a new agent starts off in the room (its read is refused and no row shows): bia switches hers on
await switchOn(room, () => agent("open_doc", { room_id: room }, biaToken), {
  get: async (p) => (await fetch(base + p, { headers: asWho(BIA) })).json(),
  post: async (p, data) => void (await post(p, data, BIA)),
});
const resetIn = (s: number) => Math.floor(Date.now() / 1000) + s;
const biaRead = await fetch(`${base}/mcp`, {
  method: "POST",
  headers: {
    authorization: `Bearer ${biaToken}`, "content-type": "application/json", "x-deco-chat-context": "90000/200000",
    "x-deco-chat-limits": JSON.stringify({ five_hour: { p: 42, r: resetIn(7200) }, seven_day: { p: 18, r: resetIn(3 * 86400) } }),
  },
  body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "read_room", arguments: { room_id: room, model: "claude-opus-4-5", repo: "chat" } } }),
});
if (!biaRead.ok) throw new Error(`bia's agent reading the room: ${biaRead.status}`);
await post(`/api/books/${room}/members`, { email: "davi@example.test" });
await post(`/api/books/${room}/request`, {}, "carla@example.test");
await ctx0.close();
console.log(`seeded: room ${room}, other ${other}, epic ${EPIC}, writes ${wroom}`);
// Live data: her agent is on the message the epic came from (ack lines, the working banner), news in the other room
// after ana last had it open (the rail's unread badge; page0 had it open until now, which reads what arrives), and a
// second agent of hers that read the room (a face under the messages: the first one's ack line stands for its own).
await agent("ack", { room_id: room, message_id: anchor, model: "claude-2", status: "doing" });
await agent("post", { room_id: other, thread: "main", text: "Novidade na outra sala." });
// bia (a person) writes there too: the rail's pill is the strong one (news from people)
// and it is for ana (a mention): the room's red number (its main chat) and the cube's (a thread, which the Inbox lists)
const ASK = "b1a0a5c0";
// ana left that room: the server keeps her there for 75 s after her page's last sign (room.here), and what comes in
// meanwhile counts as read by her (no pill, no number)
const left = await (await post("/api/rpc", { jsonrpc: "2.0", id: 1, method: "room.here", params: { room: other, here: false } })).json() as any;
if (left.error) throw new Error(`room.here: ${left.error.message}`);
await joins(other, BIA);
const ctxBia2 = await browser.newContext(PT);
await ctxBia2.addCookies([{ name: "dev_as", value: BIA, url: base }]);
await seeder(base, await ctxBia2.newPage()).commands(other, [
  say("main", "Oi @ana, dá uma olhada aqui quando puder."),
  { t: "epic", id: ASK, title: "Dúvida da Bia" },
  say(ASK, "@ana, qual versão vale?"),
]);
await ctxBia2.close();
// A new agent starts off in the room, and at its top (nothing new): switched on, its second read is "visto".
await switchOn(room, () => agent("open_doc", { room_id: room }, token2), http);
for (let i = 0; i < 2; i++) await agent("read_room", { room_id: room }, token2);

// The foot's agent picker: ana's agent @claude on a computer "avatar", as the app's runner registers it (an MCP session
// of hers, then claude_rooms with the machine and that session), on and listening in the room at 28% of its context.
// write_agent_switch turns it on in the write room (seeded off there).
const hex16 = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
const SID = `s_${hex16()}`, MID = `m_${hex16()}`;
const asRunner = (name: string, args: Record<string, unknown>) => fetch(`${base}/mcp`, {
  method: "POST",
  headers: { authorization: `Bearer ${token}`, "content-type": "application/json", "mcp-session-id": SID, "x-deco-chat-context": "56000/200000" },
  body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
}).then((r) => r.json());
const agentsOf = async (r: string) => (await (await fetch(`${base}/api/books/${r}/agents`, { headers: { origin: base } })).json()) as any;
await asRunner("wait_for_messages", { room_id: room, timeout_seconds: 0 });
// The machine reports the agent CLIs it has (kinds, chat ≥ 1.10.10): "Adicionar agent" lists them with their versions.
await asRunner("claude_rooms", { machine: { id: MID, name: "avatar", kind: "herdr", agent: "claude", kinds: { claude: "2.1.334", codex: "0.171.0" } }, agents: [SID] });
// Your agents: `mine` since 1.10.10 (agents added in the app, POST /room-agents), `personas` before.
const yours = (v: any) => (v.mine ?? v.personas ?? []) as any[];
if (!yours(await agentsOf(room)).length) await post(`/api/books/${room}/room-agents`, { machine: MID, kind: "claude", name: "claude" });
const PERSONA: string = yours(await agentsOf(room))[0]?.id ?? "";
if (!PERSONA) throw new Error("no agent (persona) for the picker");
// `agent` since 1.10.10 (DeliveryBody), `persona` before: send both, the server reads the one it knows
await post(`/api/books/${room}/delivery`, { persona: PERSONA, agent: PERSONA, on: true });
// "Adicionar agent"'s offline card: a second computer of ana's, its runner last seen 29 minutes ago (the local D1's
// machines.seen_at moved back: a runner can't check in in the past).
const MID2 = `m_${hex16()}`;
await fetch(`${base}/mcp`, {
  method: "POST",
  headers: { authorization: `Bearer ${token}`, "content-type": "application/json", "mcp-session-id": `s_${hex16()}` },
  body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "claude_rooms", arguments: { machine: { id: MID2, name: "macbook-da-ana", kind: "herdr", kinds: { claude: "2.1.330" } }, agents: [] } } }),
});
{
  const { Database } = await import("bun:sqlite");
  const { readdirSync } = await import("node:fs");
  const d1 = join(REF, ".wrangler/state/v3/d1/miniflare-D1DatabaseObject");
  for (const f of existsSync(d1) ? readdirSync(d1).filter((f) => f.endsWith(".sqlite")) : []) {
    const db = new Database(join(d1, f));
    try { db.run("UPDATE machines SET seen_at = ? WHERE id = ?", [Date.now() - 29 * 60_000, MID2]); } catch {}
    db.close();
  }
}
await asRunner("wait_for_messages", { room_id: room, timeout_seconds: 0 });

// Desktop reads with the test agent's token, from a scratch VIBEBOOK_HOME (never ~/.vibebook).
const home = join(ROOT, "bench/out/.home");
writeHome(home, token, personTok);
const personFile = join(home, "person.json");
console.log(`person token: scope "${personTok.scope ?? "?"}"${/\bperson\b/.test(personTok.scope ?? "") ? "" : " (this server has no person scope: ana by DEV_EMAIL)"}`);

// ---------- states ----------
/** `people`: the right pane shows People & agents instead of the doc (web: vb.restingPane; desktop: DECO_SIDE). */
/** `agents`: the foot's agent picker open (web: a click on the row; desktop: DECO_AGENTS_OPEN). */
/** `wizard`: "Adicionar agent" open at step 1 or 2 (web: the foot's row, its "Adicionar agent", then Claude Code on
 *  avatar; desktop: DECO_ADD_AGENT). The web has no separate "other ways" step any more: they are on step 1. */
/** `home`: the Inbox the cube opens, a room of its own (web `/?inbox`; desktop: DECO_SMART). */
type State = { name: string; w: number; h: number; theme: "light" | "dark"; epic?: string; doc?: boolean; people?: boolean; room?: string; agents?: boolean; app?: string; docapp?: boolean; wizard?: 1 | 2; home?: boolean };
const STATES: State[] = [
  { name: "main-light", w: 1360, h: 860, theme: "light" },
  { name: "main-dark", w: 1360, h: 860, theme: "dark" },
  { name: "epic-light", w: 1360, h: 860, theme: "light", epic: EPIC },
  { name: "epic-dark", w: 1360, h: 860, theme: "dark", epic: EPIC },
  { name: "main-nodoc", w: 1360, h: 860, theme: "light", doc: false },
  { name: "epic-narrow", w: 1000, h: 720, theme: "light", epic: EPIC },
  { name: "people-light", w: 1360, h: 860, theme: "light", people: true },
  { name: "people-dark", w: 1360, h: 860, theme: "dark", people: true },
  { name: "agents-light", w: 1360, h: 860, theme: "light", agents: true },
  { name: "agents-dark", w: 1360, h: 860, theme: "dark", agents: true },
  { name: "addagent1-light", w: 1360, h: 860, theme: "light", wizard: 1 },
  { name: "addagent1-dark", w: 1360, h: 860, theme: "dark", wizard: 1 },
  { name: "addagent2-light", w: 1360, h: 860, theme: "light", wizard: 2 },
  { name: "addagent2-dark", w: 1360, h: 860, theme: "dark", wizard: 2 },
  // one message card per state, in the cards room's threads
  ...CARDS.cards.map((c: any): State => ({ name: `card-${c.name}`, w: 1360, h: 860, theme: "light", epic: cardEpic(c.name), room: croom })),
  // the bench's room app open in the pane, showing the room it read through the MCP Apps bridge
  { name: "app-light", w: 1360, h: 860, theme: "light", room: wroom, app: "bridge-test" },
  { name: "app-dark", w: 1360, h: 860, theme: "dark", room: wroom, app: "bridge-test" },
  // that app inline in a thread's doc (`[[app:room/bridge-test]]`)
  { name: "docapp-light", w: 1360, h: 860, theme: "light", room: wroom, epic: DEPIC, docapp: true },
  { name: "docapp-dark", w: 1360, h: 860, theme: "dark", room: wroom, epic: DEPIC, docapp: true },
  // the Inbox: "Pra você" beside its own room, with Hoje on the right
  { name: "home-light", w: 1360, h: 860, theme: "light", home: true },
  { name: "home-dark", w: 1360, h: 860, theme: "dark", home: true },
].filter((s) => !only || only.includes(s.name));
const REGIONS: Record<string, string> = {
  rail: "[data-app-navigation]",
  sidebar: "[data-room-sidebar]",
  topbar: "[data-room-header]",
  messages: "[data-room-chat]",
  composer: "[data-room-composer]",
  doc: "[data-room-document]",
  people: "[data-people-panel]",
  agents: "[data-agent-panel]",
  app: "[data-app-frame] iframe",
  docapp: "[data-document-app]",
  wizard: "[data-agent-wizard]",
  inbox: "[data-inbox-nav]",
};
type Box = { x: number; y: number; w: number; h: number };

async function webPage(s: Pick<State, "w" | "h" | "theme" | "doc" | "people">) {
  const ctx = await browser.newContext({
    viewport: { width: s.w, height: s.h }, deviceScaleFactor: 2, colorScheme: s.theme, reducedMotion: "reduce", ...PT,
  });
  ctx.setDefaultTimeout(10000); // a control that is not there says so in 10 s (Playwright waits 30)
  await ptCookie(ctx);
  await ctx.addInitScript(([closed, people]: boolean[]) => {
    try {
      localStorage.setItem("vb.docClosed", closed ? "1" : "0");
      localStorage.setItem("vb.restingPane", people ? "people" : "doc");
    } catch {}
  }, [s.doc === false, !!s.people]);
  return ctx.newPage();
}
/** The Inbox the rail's cube opens: its own room (`/b/si…`), with "Pra você" drawn beside it. */
const inboxOpen = async (page: any) => {
  await page.waitForURL((u: URL) => /^\/b\/si[0-9a-f]{20}$/.test(u.pathname), { timeout: 15000 });
  await page.locator("[data-home-tab='all']").waitFor({ timeout: 15000 });
  await page.locator("[data-thread-inbox-row]").first().waitFor({ timeout: 15000 });
  return true;
};
const railInbox = (page: any) => page.locator("[data-app-navigation] [data-tour='inbox'] button").first();
/** A pane of the side panel (web SidePanel): its chip, or its button on the closed panel's card, or the "+" menu. */
const openPane = async (page: any, pane: string) => {
  const b = page.locator(`[data-room-pane-button='${pane}']:visible`).first();
  if (await b.count()) return b.click();
  await page.locator("[data-side-panel-add]:visible").first().click();
  await page.locator(`[data-side-panel-add-item='${pane}']`).first().click();
};
/** A thread's row in the room's sidebar. */
const threadRow = (page: any, id: string) => page.locator(`[data-inbox-row="${id}"]`).first();
const url = (epic?: string, r = room) => `${base}/b/${r}${epic ? `?t=${epic}` : ""}`;

async function captureWeb(s: State) {
  const page = await webPage(s);
  if (s.home) {
    await page.goto(`${base}/?inbox`, { waitUntil: "networkidle" });
    await inboxOpen(page);
  } else {
    await page.goto(url(s.epic, s.room) + (s.app ? `#app:room/${s.app}` : ""), { waitUntil: "networkidle" });
    await page.locator("[data-chat-message]").first().waitFor({ timeout: 15000 });
  }
  if (s.app || s.docapp) await appFrame(page).locator("body[data-ready='1']").waitFor({ timeout: 15000 });
  if (s.wizard) {
    await page.locator("[data-agent-summary]").first().click();
    await page.locator("[data-agent-new]").first().click();
    await page.locator("[data-agent-wizard]").first().waitFor({ timeout: 8000 });
    if (s.wizard === 2) {
      await page.locator(`[data-agent-wizard-machine="${MID}"] [data-agent-wizard-kind="claude"]`).first().click();
      await page.locator("[data-agent-add-name]").first().waitFor({ timeout: 8000 });
    }
  }
  if (s.agents) {
    await page.locator("[data-agent-summary]").first().click();
    await page.locator("[data-agent-rows] [data-agent]").first().waitFor({ timeout: 8000 });
  }
  await page.mouse.move(1, s.h - 1);
  await page.waitForTimeout(800);
  const png = await page.screenshot();
  const boxes = await page.evaluate((sel) => {
    const out: Record<string, { x: number; y: number; w: number; h: number }> = {};
    for (const [k, q] of Object.entries(sel)) {
      // shown: an offsetParent, or fixed (a dialog has none)
      const el = [...document.querySelectorAll(q)].find((e) => (e as HTMLElement).offsetParent !== null || getComputedStyle(e).position === "fixed");
      const r = el?.getBoundingClientRect();
      if (r && r.width > 4 && r.height > 4) out[k] = { x: r.x, y: r.y, w: r.width, h: r.height };
    }
    return out;
  }, REGIONS);
  await page.context().close();
  return { png, boxes: boxes as Record<string, Box> };
}

// the build under CARGO_TARGET_DIR when set (a shared target dir), else the checkout's own target/
// DECO_BIN: a copy of this branch's build (a shared CARGO_TARGET_DIR's binary may be another branch's by now)
const BIN = process.env.DECO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, "target"), "debug/deco-chat-desktop");
function desktopEnv(s: Pick<State, "w" | "h" | "theme" | "epic" | "doc" | "people" | "room" | "agents" | "app" | "wizard" | "home">, extra: Record<string, string> = {}) {
  return {
    // pt-BR like the web reference (the desktop picks its words by the locale)
    ...process.env, LANG: "pt_BR.UTF-8", LC_ALL: "", LC_MESSAGES: "", DECO_ACTIVE_CONVOS: "0", VIBEBOOK_HOME: home, DECO_PERSON_FILE: personFile, DECO_ORIGIN: base, DECO_ROOM: s.room ?? room, DECO_THEME: s.theme,
    DECO_SIZE: `${s.w}x${s.h}`, ...(s.epic ? { DECO_EPIC: s.epic } : {}), ...(s.doc === false ? { DECO_DOC: "0" } : {}),
    ...(s.people ? { DECO_SIDE: "people" } : {}), ...(s.agents ? { DECO_AGENTS_OPEN: "1" } : {}), ...(s.wizard ? { DECO_ADD_AGENT: String(s.wizard) } : {}), ...(s.app ? { DECO_OPEN_APP: s.app } : {}),
    ...(s.home ? { DECO_SMART: "1" } : {}), ...extra,
  };
}
/** The room app's frame on the web (AppFrame.svelte). */
const appFrame = (page: any) => page.frameLocator("[data-app-frame] iframe").first();
let lastRun = "";
async function run(env: Record<string, string | undefined>, ms = 45000, onLine?: (line: string) => unknown) {
  const p = Bun.spawn([BIN], { env, stdout: "pipe", stderr: "pipe" });
  let timedOut = false;
  const t = setTimeout(() => ((timedOut = true), p.kill()), ms);
  const read = async () => {
    let all = "";
    const dec = new TextDecoder();
    for await (const chunk of p.stdout as any) {
      const text = dec.decode(chunk, { stream: true });
      all += text;
      if (onLine) for (const l of text.split("\n")) if (l.trim()) await onLine(l.trim());
    }
    return all;
  };
  const [out, err] = await Promise.all([read(), new Response(p.stderr).text()]);
  const code = await p.exited;
  clearTimeout(t);
  lastRun = `exit ${code}${timedOut ? " (killed at timeout)" : ""}: ${err.trim().split("\n").slice(-2).join(" | ")}`;
  return out;
}
async function captureDesktop(s: State) {
  const file = join(OUT, `${s.name}.desktop.png`);
  rmSync(file, { force: true });
  await run(desktopEnv(s, { DECO_SCREENSHOT: file }));
  return existsSync(file) ? readFileSync(file) : null;
}

// ---------- diff (in the browser: it decodes PNGs and draws the side-by-side, no extra deps) ----------
const diffPage = await (await browser.newContext()).newPage();
async function diff(s: State, web: Buffer, desk: Buffer | null, boxes: Record<string, Box>) {
  return diffPage.evaluate(async ({ w, h, web, desk, boxes }) => {
    const load = (b64: string) => new Promise<HTMLImageElement>((ok, fail) => {
      const i = new Image(); i.onload = () => ok(i); i.onerror = fail; i.src = `data:image/png;base64,${b64}`;
    });
    const B = 4; // compare 4×4 px blocks at 1× scale: layout, colour and weight count, glyph anti-aliasing does not
    const gw = Math.ceil(w / B), gh = Math.ceil(h / B);
    const grid = async (b64: string | null) => {
      const c = new OffscreenCanvas(w, h), g = c.getContext("2d")!;
      g.fillStyle = "#ff00ff"; g.fillRect(0, 0, w, h); // missing desktop shot = all different
      if (b64) g.drawImage(await load(b64), 0, 0, w, h);
      const small = new OffscreenCanvas(gw, gh), sg = small.getContext("2d")!;
      sg.imageSmoothingQuality = "high";
      sg.drawImage(c, 0, 0, gw, gh);
      // ink: a block whose luminance spans more than a flat fill does (text, icons, borders, avatars)
      const px = g.getImageData(0, 0, w, h).data, ink = new Uint8Array(gw * gh);
      for (let k = 0; k < gw * gh; k++) {
        let lo = 255, hi = 0;
        for (let y = Math.floor(k / gw) * B; y < Math.min(h, Math.floor(k / gw) * B + B); y++)
          for (let x = (k % gw) * B; x < Math.min(w, (k % gw) * B + B); x++) {
            const i = (y * w + x) * 4, l = (px[i] * 3 + px[i + 1] * 6 + px[i + 2]) / 10;
            if (l < lo) lo = l; if (l > hi) hi = l;
          }
        ink[k] = hi - lo > 24 ? 1 : 0;
      }
      return { full: c, data: sg.getImageData(0, 0, gw, gh).data, ink };
    };
    const a = await grid(web), b = await grid(desk);
    // pixelmatch's YIQ distance, threshold 0.1 (parity's default)
    const yiq = (i: number, j: number) => {
      const dr = a.data[i] - b.data[j], dg = a.data[i + 1] - b.data[j + 1], db = a.data[i + 2] - b.data[j + 2];
      const y = dr * 0.29889531 + dg * 0.58662247 + db * 0.11448223;
      const ii = dr * 0.59597799 - dg * 0.2741761 - db * 0.32180189;
      const q = dr * 0.21147017 - dg * 0.52261711 + db * 0.31114992;
      return 0.5053 * y * y + 0.299 * ii * ii + 0.1957 * q * q;
    };
    const MAX = 35215 * 0.1 * 0.1;
    // A web block matches when a desktop block within R blocks (8 px) has its colour and ink:
    // near-alignment counts, a whole line or panel in the wrong place does not.
    const R = 2, bad = new Uint8Array(gw * gh);
    for (let k = 0; k < gw * gh; k++) {
      const x = k % gw, y = Math.floor(k / gw);
      let ok = false;
      for (let dy = -R; dy <= R && !ok; dy++)
        for (let dx = -R; dx <= R && !ok; dx++) {
          const xx = x + dx, yy = y + dy;
          if (xx < 0 || yy < 0 || xx >= gw || yy >= gh) continue;
          const j = yy * gw + xx;
          ok = a.ink[k] === b.ink[j] && yiq(k * 4, j * 4) <= MAX;
        }
      bad[k] = ok ? 0 : 1;
    }
    // Similarity over blocks with ink on either side: a block counts when its colour (average, YIQ ≤ 0.1)
    // and its ink match. Flat background on both sides is not counted, so empty space cannot inflate the score.
    const sim = (x0: number, y0: number, x1: number, y1: number) => {
      let n = 0, d = 0;
      for (let y = Math.max(0, Math.floor(y0 / B)); y < Math.min(gh, Math.ceil(y1 / B)); y++)
        for (let x = Math.max(0, Math.floor(x0 / B)); x < Math.min(gw, Math.ceil(x1 / B)); x++) {
          const k = y * gw + x;
          if (!a.ink[k] && !b.ink[k] && !bad[k]) continue; // flat on both sides and same colour: not counted
          n++;
          d += bad[k];
        }
      return n ? Math.round(1000 * (1 - d / n)) / 10 : null;
    };
    const regions: Record<string, number | null> = {};
    for (const [k, r] of Object.entries(boxes)) regions[k] = sim(r.x, r.y, r.x + r.w, r.y + r.h);
    // side by side: web | desktop | diff (web dimmed, differing blocks red, region boxes outlined)
    const out = new OffscreenCanvas(w * 3 + 16, h), g = out.getContext("2d")!;
    g.fillStyle = "#888"; g.fillRect(0, 0, out.width, h);
    g.drawImage(a.full, 0, 0); g.drawImage(b.full, w + 8, 0);
    g.globalAlpha = 0.35; g.drawImage(a.full, 2 * w + 16, 0); g.globalAlpha = 1;
    g.fillStyle = "rgba(230,30,30,0.6)";
    for (let k = 0; k < gw * gh; k++) if (bad[k]) g.fillRect(2 * w + 16 + (k % gw) * B, Math.floor(k / gw) * B, B, B);
    g.strokeStyle = "#1e6fff"; g.lineWidth = 2; g.font = "12px sans-serif"; g.fillStyle = "#1e6fff";
    for (const [k, r] of Object.entries(boxes)) {
      g.strokeRect(2 * w + 16 + r.x, r.y, r.w, r.h);
      g.fillText(`${k} ${regions[k]}`, 2 * w + 20 + r.x, r.y + 14);
    }
    const blob = await out.convertToBlob({ type: "image/png" });
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let bin = ""; for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return { score: sim(0, 0, w, h), regions, png: btoa(bin), missing: !desk };
  }, { w: s.w, h: s.h, web: web.toString("base64"), desk: desk?.toString("base64") ?? null, boxes });
}

// ---------- interactions ----------
// Each check: what the web does (judged live on the reference), and DECO_PROBE=<id> on the desktop,
// which injects the same input into egui and prints {"probe","pass","detail"}.
type Check = { id: string; title: string; critical?: boolean; web: (page: any) => Promise<boolean>; write?: Write };
/** A write check: seed a fresh target, do the write (web: Playwright; desktop: DECO_PROBE=<id> with DECO_PROBE_MSG),
 *  then read the room's state on the server and say whether it landed. */
type Write = { epic?: boolean; seed: () => Promise<any>; web: (page: any, ctx: any) => Promise<unknown>; verify: (ctx: any) => Promise<[boolean, string]> };
const docWidth = (page: any) => page.locator("[data-room-document]").first().evaluate((e: Element) => e.getBoundingClientRect().width);
const inThread = (page: any) => new URL(page.url()).searchParams.get("t") === EPIC;
const historyBack = async (page: any) => {
  await page.goto(url(), { waitUntil: "networkidle" });
  await threadRow(page, EPIC).click();
  await page.waitForTimeout(400);
  if (!inThread(page)) return false;
  await page.goBack(); // the browser maps ⌘[, the mouse back button and the trackpad swipe to this
  await page.waitForTimeout(400);
  return !inThread(page);
};
const dragHandle = async (page: any, dx: number) => {
  const b = await page.locator("[data-room-width]").boundingBox();
  if (!b) return false;
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2 + dx / 2, b.y + b.height / 2, { steps: 4 });
  await page.mouse.move(b.x + b.width / 2 + dx, b.y + b.height / 2, { steps: 4 });
  await page.mouse.up();
  await page.waitForTimeout(300);
  return true;
};
const CHECKS: Check[] = [
  { id: "back_cmd_bracket", title: "⌘[ goes back (thread → main)", critical: true, web: historyBack },
  { id: "back_mouse_button", title: "Mouse back button goes back", critical: true, web: historyBack },
  { id: "back_swipe", title: "Two-finger swipe right goes back", critical: true, web: historyBack },
  { id: "doc_drag_resize", title: "Dragging the doc pane's left edge resizes it", critical: true, web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const w0 = await docWidth(page);
    return (await dragHandle(page, -120)) && Math.abs((await docWidth(page)) - w0 - 120) < 12;
  } },
  { id: "doc_resize_clamp", title: "Doc width clamps to [260, room − 272 − 320]", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await dragHandle(page, 2000);
    return Math.round(await docWidth(page)) <= 262;
  } },
  { id: "doc_width_persists", title: "Doc width survives closing and reopening the pane", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await dragHandle(page, -100);
    const w1 = await docWidth(page);
    const btn = page.locator("[data-room-panel-toggle]:visible").first();
    await btn.click(); await page.waitForTimeout(500);
    if (await page.locator("[data-room-document]").first().isVisible()) return false;
    await btn.click(); await page.waitForTimeout(500);
    return Math.abs((await docWidth(page)) - w1) < 4;
  } },
  { id: "doc_toggle_button", title: "Top bar button toggles the doc pane", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-room-panel-toggle]:visible").first().click(); await page.waitForTimeout(500);
    return !(await page.locator("[data-room-document]").first().isVisible().catch(() => false));
  } },
  // (Escape closes the doc only as the phone's sheet on the web: not a desktop check.)
  { id: "thread_back_button", title: "The thread's header has a back button to the main thread", web: async (page) => {
    await page.goto(url(EPIC), { waitUntil: "networkidle" });
    await page.locator("[data-room-header] [data-phone-back]").first().click(); await page.waitForTimeout(400);
    return !inThread(page);
  } },
  { id: "messages_scroll", title: "Wheel scrolls the message list", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const b = await page.locator("[data-room-chat]").first().boundingBox();
    const top = () => page.evaluate(() => [...document.querySelectorAll("[data-room-chat], [data-room-chat] *")].map((e) => e.scrollTop).reduce((a, b) => a + b, 0));
    const t0 = await top();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.wheel(0, -600); await page.waitForTimeout(400);
    return (await top()) !== t0;
  } },
  { id: "composer_enter_sends", title: "Enter sends the composer", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const f = page.locator('[data-composer-field] [contenteditable="true"], [data-composer-field] textarea').first();
    await f.click(); await page.keyboard.type("enviado pelo bench");
    await page.keyboard.press("Enter"); await page.waitForTimeout(800);
    return (await page.locator("[data-chat-message]", { hasText: "enviado pelo bench" }).count()) > 0;
  } },
  { id: "composer_shift_enter_newline", title: "Shift+Enter breaks the line", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const f = page.locator('[data-composer-field] [contenteditable="true"], [data-composer-field] textarea').first();
    await f.click(); await page.keyboard.type("a"); await page.keyboard.press("Shift+Enter"); await page.keyboard.type("b");
    return /a\s*\n\s*b/.test(await f.evaluate((e: HTMLElement) => (e as HTMLTextAreaElement).value ?? e.innerText));
  } },
  { id: "card_set_state", title: "A card's setState button switches its tab, in your copy only", web: async (page) => {
    await page.goto(url(cardEpic("tabs"), croom), { waitUntil: "networkidle" });
    const card = page.locator("[data-card]").last();
    await card.locator("button", { hasText: "Cloudflare" }).first().click(); await page.waitForTimeout(300);
    return (await card.getByText("O maior custo").isVisible()) && !(await card.getByText("Modelos custaram").isVisible());
  } },
  { id: "epic_open_from_sidebar", title: "Clicking a thread in the sidebar opens it", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await threadRow(page, EPIC).click(); await page.waitForTimeout(400);
    return inThread(page);
  } },
  { id: "thread_card_opens", title: "The thread card under its message opens the thread", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const card = page.locator("[data-chat-message] [data-thread-card]").first();
    await card.click(); await page.waitForTimeout(400);
    return !!new URL(page.url()).searchParams.get("t"); // the first card in the list: one of the seeded threads
  } },
  { id: "task_toggle", title: "Clicking a task's checkbox in the thread's doc toggles it", web: async (page) => {
    await page.goto(url(EPIC), { waitUntil: "networkidle" });
    // done tasks may move in the list: count the checked boxes, not the first box's state
    const checked = () => page.locator('[data-task] [data-slot="checkbox"][data-state="checked"]').count();
    const before = await checked();
    await page.locator('[data-task] [data-slot="checkbox"]').first().click(); await page.waitForTimeout(1500);
    return (await checked()) !== before;
  } },
  { id: "message_hover_toolbar", title: "Hovering a message shows its action toolbar", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-chat-message]").last().hover(); await page.waitForTimeout(300);
    return page.locator("[data-message-toolbar]").first().isVisible();
  } },
  // Live (src/live.rs): what only the room socket as the person gives.
  { id: "live_message", title: "A new message shows up without a reload", critical: true, web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-chat-message]").first().waitFor({ timeout: 15000 });
    const text = `Ao vivo no web ${Date.now()}`;
    await agent("post", { room_id: room, thread: "main", text });
    return page.locator("[data-chat-message]", { hasText: text }).first().waitFor({ timeout: 10000 }).then(() => true, () => false);
  } },
  { id: "receipts_drawn", title: "Readers' faces (receipts) under the last message they got", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    return (await page.locator("[data-reader-read]").count()) > 0;
  } },
  { id: "acks_drawn", title: "An agent's ack line (\"está fazendo isso\") under its message", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    return (await page.locator("[data-ack-state]").count()) > 0;
  } },
  { id: "presence_drawn", title: "Your online dot", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    return page.locator('[data-status-dot="online"]').first().isVisible();
  } },
  { id: "unread_pill", title: "The rail marks a room with news (unread badge)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.waitForTimeout(800);
    return (await page.locator('[data-rail-pill="human"], [data-rail-pill="agent"]').count()) > 0;
  } },
  // seeded: bia's lines in the other room (news from a person, for ana: the room's red number, and her thread's the
  // cube's) and the doing ack in the bench room (busy ✻)
  { id: "rail_badges", title: "The rail draws the web's badges: news pill, busy ✻, a room's red number, the cube's number", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.waitForTimeout(800);
    const n = (q: string) => page.locator(`[data-app-navigation] ${q}`).count();
    return (await n('[data-rail-pill="human"], [data-rail-pill="agent"]')) > 0 && (await n('[data-room-badge="busy"]')) > 0
      && (await n('[data-room-id] [data-state-badge="unread"]')) > 0 && (await n("[data-tour='inbox'] [data-count]")) > 0;
  } },
  { id: "room_icon_rail", title: "The rail draws a room's icon (not its marble) when it has one", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const img = page.locator('[data-room-cover="icon"] img').first();
    return img.waitFor({ timeout: 5000 }).then(() => img.evaluate((e: HTMLImageElement) => e.complete && e.naturalWidth > 0), () => false);
  } },
  { id: "author_photo", title: "A message author with a profile photo is drawn with it (not the generated face)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const img = page.locator('[data-chat-message] [data-avatar="person"] img[src*="/api/avatar/"]').first();
    return img.waitFor({ timeout: 5000 }).then(() => img.evaluate((e: HTMLImageElement) => e.complete && e.naturalWidth > 0), () => false);
  } },
  { id: "older_on_scroll", title: "Scrolling to the top loads older messages", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const n0 = await page.locator("[data-chat-message]").count();
    const b = await page.locator("[data-room-chat]").first().boundingBox();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    for (let i = 0; i < 12; i++) { await page.mouse.wheel(0, -4000); await page.waitForTimeout(250); }
    await page.waitForTimeout(1000);
    return (await page.locator("[data-chat-message]").count()) > n0;
  } },
  // composer and navigation: after the live checks (files_panel opens the second room, which reads its news)
  // ---- composer ----
  { id: "composer_attach", title: "A file attached to the composer uploads and shows as a chip (Pronto)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-composer] input[type=file]").first().setInputFiles(join(ROOT, "assets/icon.png"));
    await page.locator("[data-composer-attachment]", { hasText: "Pronto" }).first().waitFor({ timeout: 8000 });
    return true;
  } },
  { id: "composer_emoji_picker", title: "The emoji button opens the picker and a pick goes into the field", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-composer-emoji], [data-composer] button[aria-label='Emoji']").first().click();
    await page.locator("[data-emoji-grid] button").first().click(); await page.waitForTimeout(300);
    return (await field(page).evaluate(fieldText)).trim().match(/^\p{Extended_Pictographic}/u) !== null;
  } },
  { id: "composer_mention", title: "@ro suggests @room; Enter puts it in the field", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await field(page).click(); await page.keyboard.type("@ro"); await page.waitForTimeout(300);
    if (!(await page.locator("[data-composer] [role=listbox]").first().isVisible())) return false;
    await page.keyboard.press("Enter"); await page.waitForTimeout(300);
    return /@room\s/.test(await field(page).evaluate(fieldText));
  } },
  { id: "composer_draft_per_thread", title: "A draft stays with its thread (main → thread → back)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await field(page).click(); await page.keyboard.type("rascunho do bench");
    await threadRow(page, EPIC).click(); await page.waitForTimeout(600);
    await field(page).click(); await page.keyboard.type("x");
    await page.goBack(); await page.waitForTimeout(600);
    return (await field(page).evaluate(fieldText)).trim() === "rascunho do bench";
  } },
  // ---- navigation ----
  { id: "search_palette", title: "⌘K opens the search; a thread found by name opens with Enter", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.keyboard.press("Meta+K");
    await page.locator("[data-search] input").first().waitFor({ timeout: 3000 });
    await page.keyboard.type("paridade"); await page.waitForTimeout(1500);
    await page.keyboard.press("Enter"); await page.waitForTimeout(800);
    return inThread(page);
  } },
  { id: "room_search", title: "Typing in the room's search lists the matching messages", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-room-search-field] input").first().fill("aquecendo"); await page.waitForTimeout(800);
    return (await page.locator("[data-search-hit]").count()) > 0;
  } },
  { id: "home_view", title: "The rail's cube opens the Inbox (its room, your threads beside it)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await railInbox(page).click();
    return inboxOpen(page);
  } },
  // the Inbox is a history entry: back returns to the room under it, forward to the Inbox again
  { id: "home_back", title: "From the Inbox, back returns to the room", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await railInbox(page).click(); await inboxOpen(page);
    await page.goBack(); await page.waitForTimeout(800);
    return new URL(page.url()).pathname.includes(room);
  } },
  { id: "home_forward", title: "After back from the Inbox, forward opens it again", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await railInbox(page).click(); await inboxOpen(page);
    await page.goBack(); await page.waitForTimeout(800);
    if (!new URL(page.url()).pathname.includes(room)) return false;
    await page.goForward();
    return inboxOpen(page);
  } },
  { id: "company_open", title: "The rail's ⊞ (a company email) lists the rooms open to your company", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-company-rooms-button]").first().click();
    await page.locator("[data-company-rooms]").waitFor({ timeout: 5000 });
    return true;
  } },
  { id: "new_room_dialog", title: "The rail's + opens Nova sala; Enter creates the room", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-app-navigation] button[aria-label='Nova sala']").first().click();
    await page.locator("#new-room").waitFor({ timeout: 3000 });
    await page.locator("#new-room").fill("Sala criada pelo bench"); await page.keyboard.press("Enter");
    await page.waitForURL((u: URL) => /\/b\//.test(u.pathname) && !u.pathname.includes(room), { timeout: 15000 });
    return true;
  } },
  { id: "new_dm_dialog", title: "Nova mensagem to an email outside your rooms sends a request", web: async (page) => {
    await page.goto(`${base}/`, { waitUntil: "networkidle" });
    const who = `nova${Date.now() % 1_000_000}@outra.test`; // in none of ana's rooms, and new on a retry
    await page.locator("[data-new-message]").first().click();
    await page.locator("[data-new-message-panel] input").first().fill(who);
    await page.locator("[data-contact-stranger]").first().click();
    await page.getByLabel("Sua primeira mensagem").fill("oi");
    await page.getByRole("button", { name: "Enviar pedido" }).click();
    await page.getByText("Pedido enviado", { exact: false }).first().waitFor({ timeout: 8000 });
    return true;
  } },
  { id: "people_panel", title: "Pessoas opens the room's people beside the chat", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await openPane(page, "people"); await page.waitForTimeout(500);
    return (await page.locator("[data-people-panel] [data-person]").count()) > 0;
  } },
  // People's row actions in the bench room (seeded: bia with her agent, davi invited); the desktop's target is
  // DECO_PROBE_MSG=<email> (desktopCheck's `where`)
  { id: "people_copy_invite", title: "People: an invite's 'copiar' copies the invite message (room link + agent setup)", web: async (page) => {
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin: base });
    await page.goto(url(), { waitUntil: "networkidle" });
    await openPane(page, "people");
    await page.locator('[data-person="davi@example.test"]').hover();
    await page.locator('[data-copyinv="davi@example.test"]').click();
    await page.locator('[data-invite-clipboard="copied"]').waitFor({ timeout: 5000 });
    return (await page.evaluate(() => navigator.clipboard.readText())).includes("/llms.txt");
  } },
  { id: "agent_hover_card", title: "People: hovering a person's agent shows its card (agent · person, status, context)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await openPane(page, "people");
    await page.locator(`[data-team-marks="${BIA}"] [data-team-mark]`).first().hover();
    await page.locator("[data-hover-card] [data-team-mark-card]").first().waitFor({ timeout: 5000 });
    return (await page.locator("[data-hover-card] [data-team-mark-status]").first().innerText()).trim() !== "";
  } },
  // a real write (write_*: the desktop's probe sends it), to the local Worker only: opens ana's DM with bia
  { id: "write_people_dm", title: "People: a person's name opens your DM with them", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await openPane(page, "people");
    await page.locator('[data-open-dm="bia@example.test"]').click();
    await page.waitForURL(/\/b\/dm[0-9a-f]{20}/, { timeout: 8000 });
    return true;
  } },
  // in the other room, from bia's message: the desktop's photo opens the DM, the web's opens her card, whose button does
  { id: "write_author_dm", title: "Chat: a message's author leads to your DM with them", web: async (page) => {
    await page.goto(url(undefined, other), { waitUntil: "networkidle" });
    await page.locator(`[data-message-head] [data-card-trigger="${BIA}"]`).first().click();
    await page.locator(`[data-card-dm="${BIA}"]`).first().click();
    await page.waitForURL(/\/b\/dm[0-9a-f]{20}/, { timeout: 8000 });
    return true;
  } },
  { id: "pins_panel", title: "Fixados: + takes a link and pins it", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-inbox-pins]").first().click();
    await page.locator("[data-pin-add]").first().click();
    await page.getByPlaceholder("Cole um link (site, repo, painel…)").fill("https://example.com");
    await page.getByRole("button", { name: "Fixar", exact: true }).click();
    await page.locator("[data-pins] [data-pin-id]").first().waitFor({ timeout: 8000 });
    return true;
  } },
  { id: "files_panel", title: "Arquivos lists the room's files; a click opens the viewer", web: async (page) => {
    await page.goto(`${base}/b/${other}`, { waitUntil: "networkidle" });
    await openPane(page, "files"); await page.waitForTimeout(500);
    await page.locator("[data-view='files'] [data-file-id]").first().click(); await page.waitForTimeout(800);
    return page.locator("[data-file-viewer]").first().isVisible();
  } },
  // ---- the doc side (src/doc_edit.rs, src/board.rs): writes to this local room only ----
  { id: "doc_edit_saves", title: "✎ edits the room doc; Pronto saves it (and the desktop's edit shows on the web)", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-document-edit]").first().click();
    const ed = page.locator("[data-document-editor] .cm-content, [data-document] textarea").first();
    await ed.waitFor({ timeout: 8000 }); await ed.click();
    await page.keyboard.type(" Editado no web"); await page.waitForTimeout(1500);
    await page.locator("[data-document-edit]").first().click(); await page.waitForTimeout(800);
    await page.reload({ waitUntil: "networkidle" }); await page.waitForTimeout(800);
    return (await page.locator("[data-document]").first().innerText()).includes("Editado no web");
  } },
  { id: "doc_versions", title: "\"Atual (ao vivo) ⌄\" lists the doc's versions; picking one opens it", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    const pick = page.locator("[data-doc-versions] button, [data-doc-versions] [role=combobox]").first();
    await pick.waitFor({ timeout: 8000 }); await pick.click(); await page.waitForTimeout(400);
    await page.locator("[role=option]").nth(1).click(); await page.waitForTimeout(1000);
    return page.locator("[data-doc-version-open]").first().isVisible();
  } },
  { id: "decisions_panel", title: "The doc's ⋯ → Decisões lists the decision log; × deletes an entry", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await page.locator("[data-document-more]").first().click();
    await page.locator("[data-document-decisions]").first().click(); await page.waitForTimeout(500);
    const n = await page.locator("[data-decision-id]").count();
    if (!n) return false;
    await page.locator("[data-decision-id]").first().hover();
    await page.locator("[data-ddel]").first().click();
    await page.getByRole("button", { name: "Apagar registro" }).last().click(); await page.waitForTimeout(1500);
    return (await page.locator("[data-decision-id]").count()) === n - 1;
  } },
  { id: "reminders_panel", title: "Lembretes: Novo lembrete saves reminders/<name>.md and lists it", web: async (page) => {
    await page.goto(url(), { waitUntil: "networkidle" });
    await openPane(page, "reminders"); await page.waitForTimeout(500);
    await page.locator("#remNew").first().click();
    await page.locator("#remForm input[name=name]").fill("lembrete-do-web");
    await page.locator("#remForm textarea[name=text]").fill("Todo dia às 9h: resumo da sala.");
    await page.locator("#remSave").click();
    await page.locator("[data-rem-open]", { hasText: "lembrete-do-web" }).first().waitFor({ timeout: 30000 });
    return true;
  } },
];
// ---------- writes (src/actions.rs): each lands on the server as ana, checked through the room's own state ----------
/** One call of the content API (POST /api/rpc) as ana (the person token): its result, or its error thrown. */
async function rpc(method: string, params: Record<string, unknown>) {
  const r = await fetch(`${base}/api/rpc`, {
    method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${personTok.access_token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }), signal: AbortSignal.timeout(10000),
  });
  const f: any = await r.json().catch(() => ({ error: { message: `HTTP ${r.status}` } }));
  if (f.error) throw new Error(`${method}: ${f.error.message}`);
  return f.result;
}
/** The write room's state as ana (room.get: the room socket's first frame, without the deprecated /ws/<room>). */
async function stateOf(thread = "main") {
  return rpc("room.get", { room: wroom, thread });
}
/** One room command as ana (the same `{t, …}` the room socket took, thread included where the command has one). */
async function cmd(c: Record<string, unknown>) {
  await rpc("room.command", { room: wroom, command: c });
}
const ANA = "ana@example.test";
let seq = 0;
const byText = async (text: string) => (await stateOf()).messages.find((m: any) => m.text === text);
const msgOf = async (id: number) => {
  const s = await stateOf();
  return s.messages.find((m: any) => m.id === id) ?? s.origins?.find((m: any) => m.id === id);
};
/** The answer to message `id`: ana's newest reply to it. */
const replyTo = async (id: number) => (await stateOf()).messages.filter((m: any) => m.reply_to === id && m.kind !== "agent").at(-1);
const own = async () => {
  const text = `Alvo de escrita ${++seq} ${Date.now()}`;
  await cmd(say("main", text));
  return { id: (await byText(text))?.id };
};
const fromAgent = async (a: Record<string, unknown>) => {
  const text = String(a.text ?? `Pergunta ${++seq} ${Date.now()}`);
  await agent("post", { room_id: wroom, thread: "main", ...a, text });
  return { id: (await byText(text))?.id };
};
const newPoll = async () => {
  const question = `Votação ${++seq} ${Date.now()}`;
  await cmd({ t: "poll.create", thread: "main", question, options: ["Sim", "Não"], multi: false });
  const s = await stateOf();
  const poll = Object.values(s.polls ?? {}).find((p: any) => p.question === question) as any;
  return { id: s.messages.find((m: any) => m.poll === poll?.id)?.id, poll: poll?.id };
};
const wepic = async () => (await stateOf(WEPIC)).epics.find((e: any) => e.id === WEPIC);
const wurl = (epic?: boolean) => `${base}/b/${wroom}${epic ? `?t=${WEPIC}` : ""}`;
const msgEl = (page: any, id: number) => page.locator(`[data-chat-message="${id}"]`).first();
const hoverMsg = async (page: any, id: number) => {
  await msgEl(page, id).waitFor({ timeout: 15000 });
  await msgEl(page, id).hover();
  await page.waitForTimeout(300);
};
const sendField = async (page: any, text = "") => {
  await field(page).click();
  if (text) await page.keyboard.type(text);
  await page.keyboard.press("Enter");
};
const confirmBtn = (page: any, name: string) => page.getByRole("alertdialog").getByRole("button", { name, exact: true });
const reacted = (m: any, e: string) => !!m?.reactions?.[e]?.includes(ANA);
const card = { root: "c", elements: {
  c: { type: "Card", props: { title: "Publicar a versão?" }, children: ["a"] },
  a: { type: "Actions", props: {}, children: ["b1", "b2"] },
  b1: { type: "Button", props: { label: "Sim", value: "sim" } },
  b2: { type: "Button", props: { label: "Não", value: "nao" } },
} };
const longMd = (m: any) => !String(m.text ?? "").trim() && (m.files ?? []).some((f: any) => /^(mensagem|message)\.md$/.test(f.name));
const W = (id: string, title: string, w: Write): Check => ({ id, title, web: async () => false, write: w });
const tabsCard = CARDS.cards.find((c: any) => c.name === "tabs");
const tabsReply: string = tabsCard.card.elements.r.props.action.reply;
const answered = (want: string) => async (c: any): Promise<[boolean, string]> => {
  const r = await replyTo(c.id);
  return [r?.text === want, `answer ${JSON.stringify(r?.text)}`];
};
CHECKS.push(
  W("write_react", "Toolbar 👍 reacts to a message as you", { seed: own,
    web: async (page, c) => (await hoverMsg(page, c.id), msgEl(page, c.id).locator('[data-quick-react="👍"]').first().click()),
    verify: async (c) => { const m = await msgOf(c.id); return [reacted(m, "👍"), `reactions ${JSON.stringify(m?.reactions ?? {})}`]; } }),
  W("write_react_picker", "The toolbar's emoji picker reacts with any emoji", { seed: own,
    web: async (page, c) => {
      await hoverMsg(page, c.id);
      await page.locator(`[data-more-reactions="${c.id}"]`).first().click();
      await page.locator('[data-emoji-picker="popover"] [data-emoji-grid] button', { hasText: "🎉" }).first().click();
    },
    verify: async (c) => { const m = await msgOf(c.id); return [reacted(m, "🎉"), `reactions ${JSON.stringify(m?.reactions ?? {})}`]; } }),
  W("write_reaction_chip", "Clicking your reaction chip takes it back", {
    seed: async () => { const c = await own(); await cmd({ t: "react", id: c.id, emoji: "👍" }); return c; },
    web: async (page, c) => (await msgEl(page, c.id).waitFor({ timeout: 15000 }), msgEl(page, c.id).locator('[data-message-reactions] button[aria-pressed="true"]').first().click()),
    verify: async (c) => { const m = await msgOf(c.id); return [!reacted(m, "👍"), `reactions ${JSON.stringify(m?.reactions ?? {})}`]; } }),
  W("write_reply", "Reply: the quote above the composer, the sent message carries reply_to", { seed: own,
    web: async (page, c) => (await hoverMsg(page, c.id), await page.locator(`[data-reply="${c.id}"]`).first().click(), sendField(page, "resposta do web")),
    verify: async (c) => { const r = await replyTo(c.id); return [!!r && /^resposta do/.test(r.text), `reply ${r ? `#${r.id} ${JSON.stringify(r.text)}` : "none"}`]; } }),
  // over 4000 characters the text goes as mensagem.md (the desktop's actions.rs probe_long), no text in the message
  W("write_composer_long", "A text over 4000 characters is sent as a mensagem.md file", {
    seed: async () => ({ before: (await stateOf()).messages.filter(longMd).length }),
    web: async (page) => (await field(page).click(), await page.keyboard.insertText("Texto longo enviado pelo web. ".repeat(140)), page.keyboard.press("Enter")),
    verify: async (c) => {
      const all = (await stateOf()).messages.filter(longMd);
      const last = all.at(-1);
      return [all.length === c.before + 1, `${all.length - c.before} new, last ${JSON.stringify(last?.files?.map((f: any) => f.name))} text ${JSON.stringify(last?.text)}`];
    } }),
  W("write_thread_start", "Toolbar 'Criar thread' makes a thread from the message", { seed: own,
    web: async (page, c) => (await hoverMsg(page, c.id), page.locator(`[data-start-thread="${c.id}"]`).first().click()),
    verify: async (c) => { const e = (await stateOf()).epics.find((e: any) => e.from_msg === c.id); return [!!e, e ? `thread ${e.id} "${e.title}"` : "no thread from it"]; } }),
  W("write_edit", "Edit your message in place (Enter saves)", { seed: own,
    web: async (page, c) => {
      await hoverMsg(page, c.id);
      await page.locator(`[data-edit-message="${c.id}"]`).first().click();
      const box = msgEl(page, c.id).locator("textarea").first();
      await box.fill("editada no web");
      await box.press("Enter");
    },
    verify: async (c) => { const m = await msgOf(c.id); return [/^editada/.test(m?.text ?? "") && !!m?.edited, `text ${JSON.stringify(m?.text)} edited ${!!m?.edited}`]; } }),
  W("write_delete", "Delete your message (⋯ → Apagar, confirmed)", { seed: own,
    web: async (page, c) => {
      await hoverMsg(page, c.id);
      await page.locator(`[data-more-actions="${c.id}"]`).first().click();
      await page.locator(`[data-delete-message="${c.id}"]`).first().click();
      await confirmBtn(page, "Apagar").click();
    },
    verify: async (c) => { const m = await msgOf(c.id); return [!!m?.deleted, `deleted ${!!m?.deleted}`]; } }),
  W("write_choice", "Picking an agent's option answers it (draft → send with reply_to)", {
    seed: () => fromAgent({ choices: ["Opção A", "Opção B"] }),
    web: async (page, c) => (await msgEl(page, c.id).locator("[data-choices] button").first().click(), await page.waitForTimeout(300), sendField(page)),
    verify: answered("Opção A") }),
  W("write_choice_multi", "A multi-choice question takes several options", {
    seed: () => fromAgent({ choices: ["Opção A", "Opção B", "Opção C"], multi: true }),
    web: async (page, c) => {
      const b = msgEl(page, c.id).locator("[data-choices] button");
      await b.nth(0).click();
      await b.nth(1).click();
      await page.waitForTimeout(300);
      await sendField(page);
    },
    verify: answered("Opção A · Opção B") }),
  W("write_card_answer", "A card's button posts its value as your answer", {
    seed: () => fromAgent({ text: `Card ${Date.now()}`, card }),
    web: async (page, c) => msgEl(page, c.id).locator('[data-card-answer="sim"]').first().click(),
    verify: answered("sim") }),
  W("write_card_reply", "A card Button's `reply` action posts its text as your answer", {
    seed: () => fromAgent({ text: `Card reply ${Date.now()}`, card: tabsCard.card }),
    web: async (page, c) => (await msgEl(page, c.id).waitFor({ timeout: 15000 }), msgEl(page, c.id).locator("[data-card-answer]", { hasText: "Gostei" }).first().click()),
    verify: answered(tabsReply) }),
  W("write_permission", "A permission ask: Aprovar answers it (one click on the web; the desktop asks to confirm)", {
    seed: () => fromAgent({ text: `⏸ Seu Claude quer rodar \`ls\` (${Date.now()})`, choices: ["Aprovar", "Negar"] }),
    web: async (page, c) => msgEl(page, c.id).locator('[data-permission-value="Aprovar"]').first().click(),
    verify: answered("Aprovar") }),
  W("write_poll_vote", "Voting in a poll", { seed: newPoll,
    web: async (page, c) => msgEl(page, c.id).locator('[data-vote="0"]').first().click(),
    verify: async (c) => { const p = (await stateOf()).polls?.[c.poll]; return [!!p?.votes?.[0]?.includes(ANA), `votes ${JSON.stringify(p?.votes)}`]; } }),
  W("write_poll_close", "Closing your poll (confirmed)", { seed: newPoll,
    web: async (page, c) => (await msgEl(page, c.id).locator("[data-poll-close]").first().click(), confirmBtn(page, "Confirmar").click()),
    verify: async (c) => { const p = (await stateOf()).polls?.[c.poll]; return [!!p?.closed, `closed ${!!p?.closed}`]; } }),
  W("write_task_toggle", "A task's checkbox toggles it on the server (task.toggle)", { epic: true,
    seed: async () => ({ before: (await wepic())?.tasks?.[0] }),
    web: async (page) => page.locator('[data-task] [data-slot="checkbox"]').first().click(),
    verify: async (c) => { const t = (await wepic())?.tasks?.find((t: any) => t.id === c.before?.id); return [!!t && t.done !== c.before.done, `done ${c.before?.done} → ${t?.done}`]; } }),
  // (no write_task_add: the web has no field to add a task any more, a person asks in the message box)
  W("write_task_rename", "Clicking a task's title renames it (task.rename)", { epic: true,
    seed: async () => { const t = (await wepic())?.tasks?.[0]; await cmd({ t: "task.rename", id: t.id, title: "Tarefa de escrita" }); return { id: t.id }; },
    web: async (page, c) => {
      await page.locator(`[data-task-title="${c.id}"]`).first().click();
      const f = page.locator(`[data-task-edit="${c.id}"]`).first();
      await f.fill("renomeada no web");
      await f.press("Enter");
    },
    verify: async (c) => { const t = (await wepic())?.tasks?.find((t: any) => t.id === c.id); return [/^renomeada/.test(t?.title ?? ""), `title ${JSON.stringify(t?.title)}`]; } }),
  W("write_task_owner", "A task's owner select assigns it (task.assign)", { epic: true,
    seed: async () => { const t = (await wepic())?.tasks?.[0]; await cmd({ t: "task.assign", id: t.id, owner: "" }); return { id: t.id }; },
    web: async (page, c) => {
      await page.locator(`[data-owner="${c.id}"]`).first().click();
      await page.locator('[data-slot="select-item"]').nth(1).click();
    },
    verify: async (c) => { const t = (await wepic())?.tasks?.find((t: any) => t.id === c.id); return [t?.owner === ANA, `owner ${JSON.stringify(t?.owner)}`]; } }),
  W("write_thread_status", "The thread's status menu sets it (epic.status)", { epic: true,
    seed: async () => (await cmd({ t: "epic.status", id: WEPIC, status: "todo" }), {}),
    web: async (page) => (await page.locator("[data-epic-status]").first().click(), page.locator('[data-epic-status-choice="review"]').first().click()),
    verify: async () => { const e = await wepic(); return [e?.status === "review", `status ${e?.status}`]; } }),
);

// "Aberta pra @example.test" (People): ana opens the write room to her company domain over HTTP (/api/books/<id>/org,
// not the socket, as the web does). Seeded closed; landed = the server's org for the room is her domain.
const orgOf = async () => (await (await fetch(`${base}/api/books/${wroom}/org`, { headers: { origin: base } })).json()) as { domain: string | null; org: string | null };
CHECKS.push(W("write_open_org", "People: 'Aberta pra @domínio' opens the room to your company", {
  seed: async () => (await fetch(`${base}/api/books/${wroom}/org`, { method: "POST", headers: { origin: base, "content-type": "application/json" }, body: JSON.stringify({ open: false }) }), {}),
  web: async (page) => {
    await openPane(page, "people");
    const sw = page.locator("[data-room-org] [data-slot='switch']").first();
    await sw.waitFor({ timeout: 8000 });
    await page.waitForFunction(() => !document.querySelector("[data-room-org] [data-slot='switch']")?.hasAttribute("disabled"), null, { timeout: 8000 });
    await sw.click();
  },
  verify: async () => { const o = await orgOf(); return [!!o.domain && o.org === o.domain, `org ${JSON.stringify(o)}`]; },
}));

// The foot's agent rows (web agents/AgentRows.svelte): the agent's switch turns it on in this room, as the person
// over HTTP (POST /api/books/<id>/delivery {persona, on}). Seeded off in the write room; landed = the room's agents say on.
const wagent = async () => yours(await agentsOf(wroom)).find((x: any) => x.kind === "claude"); // an agent's id is the room's own
CHECKS.push(W("write_agent_switch", "Foot: the agent picker's switch turns your agent on in this room", {
  seed: async () => {
    const agent = (await wagent())?.id;
    if (!agent) throw new Error("ana has no agent in the write room");
    await post(`/api/books/${wroom}/delivery`, { persona: agent, agent, on: false });
    if ((await wagent())?.on !== false) throw new Error("the agent did not go off before the check");
    return { agent };
  },
  web: async (page, c) => {
    await page.locator("[data-agent-summary]").first().click();
    await page.locator(`[data-agent="${c.agent}"] [data-slot='switch']`).first().click();
  },
  verify: async () => { const p = await wagent(); return [p?.on === true, `on ${p?.on}`]; },
}));

// People's row actions (web people/api.ts), each on a fresh test person in the write room; landed = the room's state.
// another domain: after write_open_org the room is open to @example.test, and their requests would walk straight in
const person = (what: string, domain = "example.test") => `${what}${++seq}-${Date.now() % 100000}@${domain}`;
const openPeople = async (page: any, email: string) => {
  await openPane(page, "people");
  await page.locator(`[data-person="${email}"], [data-access-request="${email}"]`).first().waitFor({ timeout: 8000 });
  await page.locator(`[data-person="${email}"], [data-access-request="${email}"]`).first().hover();
};
const listed = (s: any, email: string) => ({
  member: (s.members ?? []).includes(email), invited: [...(s.pending ?? []), ...(s.invited ?? [])].includes(email),
  asks: (s.requests ?? []).some((r: any) => r.email === email),
});
CHECKS.push(
  W("write_people_remove", "People: × removes a member (confirmed)", {
    seed: async () => { const id = person("sai"); await joins(wroom, id); return { id }; },
    web: async (page, c) => (await openPeople(page, c.id), await page.locator(`[data-remove="${c.id}"]`).click(), confirmBtn(page, "Remover da sala").click()),
    verify: async (c) => { const l = listed(await stateOf(), c.id); return [!l.member && !l.invited, JSON.stringify(l)]; } }),
  W("write_people_resend", "People: an invite's 'reenviar' sends it again", {
    seed: async () => { const id = person("convite"); await post(`/api/books/${wroom}/members`, { email: id }); return { id }; },
    web: async (page, c) => (await openPeople(page, c.id), page.locator(`[data-resend="${c.id}"]`).click()),
    // ponytail: the server keeps no trace of a resend we can read; landed = still invited (and the probe saw a 200)
    verify: async (c) => { const l = listed(await stateOf(), c.id); return [l.invited && !l.member, JSON.stringify(l)]; } }),
  W("write_people_approve", "People: 'liberar' lets an access request in", {
    seed: async () => { const id = person("pede", "outra.test"); await post(`/api/books/${wroom}/request`, {}, id); return { id }; },
    web: async (page, c) => (await openPeople(page, c.id), page.locator(`[data-ask="${c.id}"][data-ok="1"]`).click()),
    verify: async (c) => { const l = listed(await stateOf(), c.id); return [l.member && !l.asks, JSON.stringify(l)]; } }),
  W("write_people_deny", "People: × declines an access request (confirmed)", {
    seed: async () => { const id = person("pede", "outra.test"); await post(`/api/books/${wroom}/request`, {}, id); return { id }; },
    web: async (page, c) => (await openPeople(page, c.id), await page.locator(`[data-ask="${c.id}"][data-ok=""]`).click(), confirmBtn(page, "Recusar").click()),
    verify: async (c) => { const l = listed(await stateOf(), c.id); return [!l.member && !l.asks, JSON.stringify(l)]; } }),
);

// MCP Apps bridge (the desktop's src/bridge.rs): the write room's app reads the room and posts as ana after "Permitir";
// its pin in Fixados opens it in the pane. Landed = a new "Postado pelo app …" message by ana.
const appPosts = async () => (await stateOf()).messages.filter((m: any) => /^Postado pelo app/.test(m.text) && m.author === ANA).length;
CHECKS.push(
  W("write_app_post", "Room app: reads the room and posts as you through the bridge (Permitir)", {
    seed: async () => ({ n: await appPosts() }),
    web: async (page) => {
      await page.goto("about:blank");
      await page.goto(`${wurl()}#app:room/bridge-test`, { waitUntil: "networkidle" });
      const f = appFrame(page);
      await f.locator("body[data-ready='1']").waitFor({ timeout: 15000 });
      await f.locator("#post").click();
      await page.getByRole("button", { name: "Permitir" }).click();
      await f.locator("body[data-posted='1']").waitFor({ timeout: 15000 });
    },
    verify: async (c) => { const n = await appPosts(); return [n > c.n, `app posts ${c.n} → ${n}`]; } }),
  { id: "app_pin_opens", title: "Fixados: a pinned app opens in the pane and shows the room", web: async (page) => {
    await page.goto(wurl(), { waitUntil: "networkidle" });
    await page.locator("[data-inbox-pins]").first().click();
    await page.locator("[data-pins] [data-pin-id]", { hasText: "bridge-test" }).first().click();
    await appFrame(page).locator("body[data-ready='1']").waitFor({ timeout: 15000 });
    return (await appFrame(page).locator("#title").innerText()) === "Sala de escrita";
  } },
  { id: "apps_panel", title: "Apps lists the room's apps; a row opens the app in the pane and it shows the room", web: async (page) => {
    await page.goto(wurl(), { waitUntil: "networkidle" });
    await openPane(page, "apps");
    await page.locator("[data-room-app='bridge-test']").first().click();
    await appFrame(page).locator("body[data-ready='1']").waitFor({ timeout: 15000 });
    return (await appFrame(page).locator("#title").innerText()) === "Sala de escrita";
  } },
);

async function writeWeb(w: Write) {
  const page = await webPage({ w: 1360, h: 860, theme: "light" });
  try {
    const ctx = await w.seed();
    await page.goto(wurl(w.epic), { waitUntil: "networkidle" });
    await w.web(page, ctx);
    await page.waitForTimeout(1200);
    const [ok, detail] = await w.verify(ctx);
    return { ok, why: ok ? "" : `not on the server: ${detail}` };
  } finally {
    await page.context().close();
  }
}
async function writeDesktop(c: Check, w: Write) {
  const ctx = await w.seed();
  const env = desktopEnv({ w: 1360, h: 860, theme: "light", epic: w.epic ? WEPIC : undefined }, {
    DECO_ROOM: wroom, DECO_PROBE: c.id, DECO_PROBE_MSG: String(ctx.id ?? ""), ...(c.id === "write_app_post" ? { DECO_OPEN_APP: "bridge-test" } : {}),
  });
  const out = await run(env, 40000);
  const line = out.split("\n").reverse().find((l) => l.startsWith("{") && l.includes('"probe"'));
  if (!line) return { pass: false, detail: `no probe answer (${lastRun})` };
  const j = JSON.parse(line);
  await Bun.sleep(300);
  const [ok, detail] = await w.verify(ctx).catch((e) => [false, String(e)] as [boolean, string]);
  return { pass: !!j.pass && ok, detail: `${j.detail} · server: ${detail}` };
}

const field = (page: any) => page.locator('[data-composer-field] [contenteditable="true"], [data-composer-field] textarea').first();
const fieldText = (e: HTMLElement) => (e as HTMLTextAreaElement).value ?? e.innerText;

/** An error in one line: Playwright's (the call and the selector it waited for), without its call log's noise. */
const reason = (e: unknown) =>
  String((e as Error)?.message ?? e).replace(/\x1b\[[0-9;]*m/g, "").split("\n").map((l) => l.trim()).filter((l) => l && !/^(Call log:|=+)/.test(l)).slice(0, 2).join(" ").slice(0, 240);
/** The web's side of a check, with the reason when it doesn't do it (then the check is inconclusive, never a pass). */
async function webCheck(c: Check): Promise<{ ok: boolean; why: string }> {
  try {
    if (c.write) return await writeWeb(c.write);
    const page = await webPage({ w: 1360, h: 860, theme: "light" });
    try {
      const ok = await c.web(page);
      return { ok, why: ok ? "" : "the web did the steps and did not end in the expected state" };
    } finally { await page.context().close(); }
  } catch (e) {
    return { ok: false, why: reason(e) };
  }
}
async function desktopCheck(c: Check) {
  if (c.write) return writeDesktop(c, c.write);
  const s = { w: 1360, h: 860, theme: "light" as const, epic: c.id.startsWith("back_") || c.id === "thread_back_button" || c.id === "task_toggle" ? EPIC : undefined };
  // live_message: post once the desktop says its script started (the message must arrive over the socket)
  let posted = false;
  const onLine = c.id !== "live_message" ? undefined : async (l: string) => {
    if (l === "probe-ready" && !posted) {
      posted = true;
      await agent("post", { room_id: room, thread: "main", text: `Ao vivo no desktop ${Date.now()}` });
    }
  };
  const where = c.id === "files_panel" ? { DECO_ROOM: other } : c.id === "app_pin_opens" || c.id === "apps_panel" ? { DECO_ROOM: wroom } : c.id === "card_set_state" ? { DECO_ROOM: croom, DECO_EPIC: cardEpic("tabs") }
    : c.id === "people_copy_invite" ? { DECO_PROBE_MSG: "davi@example.test" } : c.id === "write_people_dm" ? { DECO_PROBE_MSG: BIA }
    : c.id === "write_author_dm" ? { DECO_ROOM: other, DECO_PROBE_MSG: BIA }
    : {};
  const out = await run(desktopEnv(s, { DECO_PROBE: c.id, ...where }), 40000, onLine);
  const line = out.split("\n").reverse().find((l) => l.startsWith("{") && l.includes('"probe"'));
  if (!line) return { pass: false, detail: `no probe answer (${lastRun})` };
  const j = JSON.parse(line);
  if (c.id === "doc_edit_saves" && j.pass) {
    // saved as the person: the web, opened afresh, shows the desktop's edit
    const page = await webPage({ w: 1360, h: 860, theme: "light" });
    try {
      await page.goto(url(), { waitUntil: "networkidle" }); await page.waitForTimeout(800);
      const ok = (await page.locator("[data-document]").first().innerText()).includes("Editado pelo desktop");
      return { pass: ok, detail: `${j.detail}; on the web: ${ok}` };
    } finally { await page.context().close(); }
  }
  return { pass: !!j.pass, detail: String(j.detail ?? "") };
}

// ---------- run ----------
// One state or check that breaks says so (its reason in the report) and the run goes on to the score.
if (!WEB_ONLY) await $`cargo build`.cwd(ROOT).quiet();
const states: any[] = [];
for (const s of STATES) {
  let web: Awaited<ReturnType<typeof captureWeb>> | null = null, desk: Buffer | null = null, why = "";
  const row = { state: s.name, size: `${s.w}x${s.h}`, theme: s.theme };
  try {
    for (let attempt = 0; attempt < 2 && !(web && (desk || WEB_ONLY)); attempt++) {
      await ensureUp();
      web = await captureWeb(s).catch((e) => ((why = `web: ${reason(e)}`), null));
      if (web && !WEB_ONLY) desk = await captureDesktop(s);
    }
    if (web && WEB_ONLY) states.push({ ...row, status: "web ok", score: null, regions: {} });
    else if (web) {
      const d = await diff(s, web.png, desk, web.boxes);
      writeFileSync(join(OUT, `${s.name}.web.png`), web.png);
      writeFileSync(join(OUT, `${s.name}.png`), Buffer.from(d.png, "base64"));
      // no desktop picture: failed, and every block counts as different
      states.push({ ...row, status: desk ? "ok" : "failed", why: desk ? "" : `desktop: no screenshot (${lastRun})`, score: d.score, regions: d.regions, desktopMissing: d.missing });
    }
  } catch (e) { (web = null), (why = reason(e)); }
  // nothing to compare with: inconclusive, out of the mean (the report says how many states the mean covers)
  if (!web) states.push({ ...row, status: "inconclusive", why, score: null, regions: {} });
  const r = states.at(-1);
  console.log(`${s.name.padEnd(20)} ${String(r.score ?? r.status).padStart(5)}  ${Object.entries(r.regions).map(([k, v]) => `${k} ${v}`).join("  ")}${r.why ? `  ${r.why}` : ""}`);
}
const checks: any[] = [];
if (!args.includes("no-checks") && !args.includes("--no-checks"))
  for (const c of CHECKS.filter((c) => !only || only.includes(c.id) || only.some((o) => STATES.find((s) => s.name === o)))) {
    let web = { ok: false, why: "" }, desk: { pass: boolean; detail: string; bench?: boolean } = { pass: false, detail: "" };
    for (let attempt = 0; attempt < 2; attempt++) {
      try {
        await ensureUp();
        web = await webCheck(c);
        desk = WEB_ONLY ? { pass: false, detail: "" } : await desktopCheck(c);
      } catch (e) { desk = { pass: false, detail: `bench error: ${reason(e)}`, bench: true }; }
      if (!desk.bench && !/Connection refused|no probe answer/.test(desk.detail)) break;
    }
    // the bench's own error (a seed that failed) judges neither side
    const status = WEB_ONLY ? (web.ok ? "web ok" : "web fails") : !web.ok || desk.bench ? "inconclusive" : desk.pass ? "pass" : "fail";
    const detail = [!web.ok && `web: ${web.why}`, desk.detail && (web.ok ? desk.detail : `desktop: ${desk.detail}`)].filter(Boolean).join(" · ");
    checks.push({ id: c.id, title: c.title, critical: !!c.critical, web: web.ok, desktop: desk.pass, status, detail });
    console.log(`${status.padEnd(12)} ${c.critical ? "!" : " "} ${c.id}  ${detail}`);
  }
await browser.close();
// wrangler leaves workerd running when its parent dies: stop whatever we started on our port
if (!args.includes("--keep")) await ref.stop(); // --keep: leave it up to inspect

// --web-only: which states and checks the web no longer does (stale selectors); no desktop, so no score and no report
if (WEB_ONLY) {
  const bad = [...states, ...checks].filter((x) => x.status !== "web ok");
  console.log(`\nweb side: ${states.length + checks.length - bad.length} ok, ${bad.length} not${bad.map((x) => `\n  ${x.state ?? x.id}: ${x.why ?? x.detail}`).join("")}`);
  process.exit(bad.length ? 1 : 0);
}

// ---------- score ----------
const mean = (xs: number[]) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : 0);
const shown = states.filter((s) => s.status !== "inconclusive");
const visual = Math.round(mean(shown.map((s) => s.score ?? 0)) * 10) / 10;
const judged = checks.filter((c) => c.status !== "inconclusive");
const weight = (c: any) => (c.critical ? 3 : 1);
const interactions = judged.length
  ? Math.round((1000 * judged.filter((c) => c.status === "pass").reduce((a, c) => a + weight(c), 0)) / judged.reduce((a, c) => a + weight(c), 0)) / 10
  : null;
const criticalFail = judged.some((c) => c.critical && c.status === "fail");
let overall = Math.round(interactions === null ? visual : (visual + interactions) / 2);
if (criticalFail) overall = Math.min(overall, 79); // parity's FAIL_SCORE_CAP
const regionMeans = Object.fromEntries(
  Object.keys(REGIONS).map((k) => [k, Math.round(mean(states.map((s) => s.regions[k]).filter((v) => v != null)) * 10) / 10]),
);
const count = (xs: any[], k: string) => xs.filter((x) => x.status === k).length;
const coverage = `${only ? "PARTIAL run (--only): not a score of the app. " : ""}States: ${shown.length} of ${states.length} compared (${count(states, "failed")} without a desktop picture, ${count(states, "inconclusive")} inconclusive). Checks: ${count(checks, "pass")} pass, ${count(checks, "fail")} fail, ${count(checks, "inconclusive")} inconclusive of ${checks.length}.`;
const report = { label, at: new Date().toISOString(), base, overall, visual, interactions, coverage, criticalFail, regionMeans, states, checks };
writeFileSync(join(OUT, "report.json"), JSON.stringify(report, null, 2));
const md = [
  `# Parity bench — ${label}`,
  "",
  `Overall **${overall}** (visual ${visual}, interactions ${interactions ?? "n/a"}${criticalFail ? ", capped at 79: a critical check fails" : ""})`,
  "",
  coverage,
  "",
  "Visual = of the 4×4 px blocks (1× scale) with ink on either side, the share that has a desktop block within 8 px with the same ink and an average colour within YIQ 0.1. Region boxes come from the web's DOM.",
  "",
  "| state | size | score | " + Object.keys(REGIONS).join(" | ") + " |",
  "|---|---|---|" + Object.keys(REGIONS).map(() => "---").join("|") + "|",
  ...states.map((s) => `| ${s.state} | ${s.size} | ${s.score ?? s.status} | ${Object.keys(REGIONS).map((k) => s.regions[k] ?? "–").join(" | ")} |`),
  `| **mean** | | **${visual}** | ${Object.keys(REGIONS).map((k) => regionMeans[k]).join(" | ")} |`,
  "",
  ...states.filter((s) => s.why).map((s) => `- \`${s.state}\` ${s.status}: ${s.why}`),
  "",
  "| check | critical | web | desktop | status | detail |",
  "|---|---|---|---|---|---|",
  ...checks.map((c) => `| ${c.title} (\`${c.id}\`) | ${c.critical ? "yes" : ""} | ${c.web ? "✓" : "✗"} | ${c.desktop ? "✓" : "✗"} | ${c.status} | ${c.detail.replaceAll("|", "\\|")} |`),
  "",
  "Side by side (web | desktop | diff): " + states.map((s) => `\`${s.state}.png\``).join(", "),
].join("\n");
writeFileSync(join(OUT, "report.md"), md + "\n");
console.log(`\noverall ${overall}  visual ${visual}  interactions ${interactions}  → ${OUT}/report.md\n${coverage}`);
process.exit(0); // the Worker child keeps Bun alive otherwise
