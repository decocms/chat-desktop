// The decocms/chat reference the benches run on (bench.ts, mem.ts): an export of a chat checkout served by a local
// Worker on loopback (DEV_EMAIL test identity, fresh state each start), and the helpers that seed it.
// Test data only: no real token, no Keychain, nothing leaves 127.0.0.1.
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { $ } from "bun";

export type Ref = { base: string; started: boolean; ensureUp(): Promise<void>; stop(): Promise<void> };

/** Exports `src` at `gitRef` into `dir` once (node_modules linked), then runs it on `port` unless something answers there.
 *  `vars`: more of the Worker's .dev.vars for this run (bench/call.ts: the SFU app's), never kept for the next. */
export async function startRef(o: { port: number; dir: string; src?: string; gitRef?: string; log: string; base?: string; vars?: Record<string, string> }): Promise<Ref> {
  const { port, dir, log } = o;
  const base = o.base ?? `http://127.0.0.1:${port}`;
  const up = () => fetch(`${base}/api/me`).then((r) => r.ok, () => false);
  let worker: ReturnType<typeof Bun.spawn> | null = null;
  const lines = async (cmd: ReturnType<typeof $>) => (await cmd.nothrow().quiet().text()).trim().split("\n").filter(Boolean);
  const cwdOf = async (pid: string) => (await lines($`lsof -a -p ${pid} -d cwd -Fn`)).find((l) => l.startsWith("n"))?.slice(1);
  /** wrangler leaves workerd behind when its parent dies: free our two ports before (re)starting. Only what runs from
   *  this export (its cwd) is stopped, wrangler first (it restarts its workerd): another program on the port is an error,
   *  never killed (the machine may be shared). */
  async function freePorts() {
    const mine = existsSync(dir) ? realpathSync(dir) : dir;
    for (let i = 0; i < 40; i++) {
      const held = [...new Set((await Promise.all([port, port + 1000].map((p) => lines($`lsof -nP -tiTCP:${p} -sTCP:LISTEN`)))).flat())];
      if (!held.length) return;
      for (const pid of held) {
        if ((await cwdOf(pid)) !== mine) throw new Error(`port ${port} or ${port + 1000} is held by pid ${pid}, not this reference: set DECO_BENCH_PORT to a free one`);
        const tree = [pid];
        for (let up = pid; (up = (await lines($`ps -o ppid= -p ${up}`))[0]?.trim() ?? "1") !== "1" && up !== String(process.pid) && (await cwdOf(up)) === mine; ) tree.unshift(up);
        await $`kill ${i < 6 ? "-TERM" : "-KILL"} ${tree}`.nothrow().quiet(); // workerd may ignore TERM
      }
      await Bun.sleep(500);
    }
  }
  // A stand-in for Jev's yes/no decisions, on loopback: room apps (`apps/*.html`) pass checkEmbed's review only when
  // it answers, so it says "no" to its three deception questions; anything else fails as the real API does without a
  // key (decide() → null), so the rest of the Worker behaves as before.
  const judge = Bun.serve({
    hostname: "127.0.0.1", port: port + 2000,
    async fetch(req) {
      const q = Object.keys(((await req.json().catch(() => ({}))) as any).questions ?? {}).sort().join(",");
      if (q !== "credentials,impersonation,manipulation") return new Response("no fixture", { status: 500 });
      return Response.json({ answers: { credentials: { noul: 0 }, impersonation: { noul: 0 }, manipulation: { noul: 0 } }, usage: { cost: 0 } });
    },
  });
  judge.unref();
  async function startWorker() {
    writeFileSync(log, "");
    worker?.kill();
    await freePorts();
    const vars = join(dir, ".dev.vars");
    const keep = readFileSync(vars, "utf8").split("\n").filter((l) => /^(DEV_EMAIL|SESSION_SECRET)=/.test(l));
    const extra = Object.entries(o.vars ?? {}).map(([k, v]) => `${k}=${v}`);
    writeFileSync(vars, [...keep, "MODEL_JUDGE=fixture/embed-review", `DECISION_API=http://127.0.0.1:${port + 2000}/api/alpha/decisions`, ...extra, ""].join("\n"), { mode: 0o600 });
    // the export's dev host must be this port (OAuth and the socket check it)
    const wr = join(dir, "wrangler.jsonc");
    writeFileSync(wr, readFileSync(wr, "utf8").replace(/("port": )\d+/, `$1${port}`).replace(/127\.0\.0\.1:\d+/g, `127.0.0.1:${port}`));
    await $`bun run build:mcp`.cwd(dir).quiet();
    // wrangler itself (no sh in between), so a kill reaches it and it stops its workerd; own inspector port: another
    // wrangler dev (the chat checkout's own) may hold the default 9229
    worker = Bun.spawn([join(dir, "node_modules/.bin/wrangler"), "dev", "--local", "--ip", "127.0.0.1", "--port", String(port), "--inspector-port", String(port + 1000)], {
      cwd: dir, stdin: "ignore", stdout: Bun.file(log), stderr: Bun.file(log),
    });
    for (let i = 0; i < 600 && !(await up()); i++) await Bun.sleep(500); // a cold start builds the UI: minutes
    if (!(await up())) throw new Error(`reference Worker did not start: see ${log}`);
  }
  let started = false;
  if (!(await up())) {
    started = true;
    if (!o.src && !existsSync(join(dir, "package.json"))) throw new Error(`nothing at ${base}: set DECO_BENCH_WEB to a decocms/chat checkout with node_modules`);
    if (!existsSync(join(dir, "package.json"))) {
      mkdirSync(dir, { recursive: true });
      await $`git -C ${o.src} archive ${o.gitRef ?? "HEAD"} | tar -x -C ${dir}`;
      await $`ln -s ${join(o.src!, "node_modules")} ${join(dir, "node_modules")}`;
      // Test identity only; the secret is a throwaway for this local Worker.
      writeFileSync(join(dir, ".dev.vars"), `DEV_EMAIL=ana@example.test\nSESSION_SECRET=${crypto.randomUUID()}\n`);
    }
    rmSync(join(dir, ".wrangler/state"), { recursive: true, force: true }); // fresh rooms every run
    await startWorker();
  }
  return {
    base, started,
    /** Something else on the machine may kill our workerd mid-run: start it again on the same state (seeded rooms stay). */
    async ensureUp() {
      if (!worker) return;
      for (let i = 0; i < 30; i++) if (await up()) return; else await Bun.sleep(1000); // a reload comes back by itself
      console.log("reference Worker went away: restarting it");
      await startWorker();
    },
    async stop() {
      if (started) (worker?.kill(), await freePorts());
    },
  };
}

/** Seeding as ana (DEV_EMAIL on loopback) through `page`, a Playwright page of a context on `base`. */
export function seeder(base: string, page: any) {
  async function newRoom(title: string) {
    const r = await fetch(`${base}/api/books`, {
      method: "POST", headers: { "content-type": "application/json", origin: base }, body: JSON.stringify({ title }),
    });
    if (!r.ok) throw new Error(`create room ${r.status}`);
    return ((await r.json()) as { id: string }).id;
  }
  /** Room commands as the person, one `room.command` each over POST /api/rpc (the content API: the room socket
   *  /ws/<room> is deprecated, decocms/chat#794), in order. */
  async function commands(room: string, list: object[]) {
    await page.goto(`${base}/b/${room}`, { waitUntil: "networkidle" });
    await page.evaluate(async ({ room, list }: { room: string; list: object[] }) => {
      for (const [id, command] of list.entries()) {
        const r = await fetch("/api/rpc", {
          method: "POST", headers: { "content-type": "application/json" },
          body: JSON.stringify({ jsonrpc: "2.0", id, method: "room.command", params: { room, command } }),
        });
        const f = await r.json().catch(() => ({ error: { message: `HTTP ${r.status}` } }));
        if (f.error) throw new Error(`${(command as { t: string }).t}: ${f.error.message}`);
      }
    }, { room, list });
  }
  /** A loopback OAuth/PKCE agent token (scope rooms), the flow of decocms/chat scripts/test-mcp.ts testAgent. */
  async function agentToken(scope = "rooms", client = "Parity bench"): Promise<any> {
    // plain fetch: Playwright's APIRequest breaks on redirects under Bun
    const redirect = `${base}/verification-callback`;
    const reg = await fetch(`${base}/oauth/register`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({
      client_name: scope === "rooms" ? client : `${client} (person)`, redirect_uris: [redirect], grant_types: ["authorization_code", "refresh_token"],
      response_types: ["code"], token_endpoint_auth_method: "none",
    }) });
    const { client_id } = await reg.json();
    const b64 = (u: Uint8Array) => Buffer.from(u).toString("base64url");
    const verifier = b64(crypto.getRandomValues(new Uint8Array(32)));
    const challenge = b64(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier))));
    const params = new URLSearchParams({ response_type: "code", client_id, redirect_uri: redirect, scope,
      code_challenge: challenge, code_challenge_method: "S256", state: "bench" });
    await page.goto(`${base}/authorize?${params}`);
    const handle = await page.locator('input[name="handle"]').getAttribute("value");
    const cookie = (await page.context().cookies(base)).map((c: any) => `${c.name}=${c.value}`).join("; ");
    const consent = await fetch(`${base}/authorize`, {
      method: "POST", redirect: "manual", headers: { origin: base, cookie },
      body: new URLSearchParams({ handle: handle ?? "", decision: "approve" }),
    });
    const code = new URL(consent.headers.get("location") ?? "", base).searchParams.get("code") ?? "";
    const t = await fetch(`${base}/oauth/token`, { method: "POST", body: new URLSearchParams({
      grant_type: "authorization_code", code, redirect_uri: redirect, client_id, code_verifier: verifier,
    }) });
    const tok = (await t.json()) as { access_token: string; refresh_token?: string; expires_in?: number; scope?: string };
    return scope === "rooms" ? tok.access_token : { client_id, ...tok };
  }
  /** An /mcp tool call with an agent token. */
  async function agent(tok: string, name: string, a: Record<string, unknown>) {
    const r = await fetch(`${base}/mcp`, {
      method: "POST", headers: { authorization: `Bearer ${tok}`, "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: a } }),
    });
    const j = (await r.json().catch(() => null)) as any;
    if (!j?.result) throw new Error(`${name}: HTTP ${r.status} ${JSON.stringify(j?.error ?? j)}`.slice(0, 200));
    return j.result?.structuredContent ?? JSON.parse(j.result?.content?.[0]?.text ?? "null");
  }
  /** A file uploaded as the web does (raw body, type and name in headers); its id goes in a message's `files`. */
  async function upload(room: string, name: string, type: string, body: Uint8Array | string) {
    const res = await fetch(`${base}/api/books/${room}/files`, { method: "POST", headers: { origin: base, "content-type": type, "x-filename": encodeURIComponent(name) }, body });
    if (!res.ok) throw new Error(`upload ${name} ${res.status}`);
    return ((await res.json()) as { id: string }).id;
  }
  /** The desktop's session files under `home`: the agent token (VIBEBOOK_HOME) and the person's (DECO_PERSON_FILE, 0600). */
  function writeHome(home: string, token: string, person: any) {
    mkdirSync(home, { recursive: true });
    writeFileSync(join(home, "session.json"), JSON.stringify({ origin: base, access_token: token, expires_at: Date.now() + 86_400_000 }));
    const personFile = join(home, "person.json");
    rmSync(personFile, { force: true });
    writeFileSync(personFile, JSON.stringify({
      origin: base, client_id: person.client_id, access_token: person.access_token, refresh_token: person.refresh_token ?? "",
      expires_at: Math.floor(Date.now() / 1000) + (person.expires_in ?? 3600),
    }), { mode: 0o600 });
    return personFile;
  }
  return { newRoom, commands, agentToken, agent, upload, writeHome };
}

export const say = (thread: string, text: string) => ({ t: "msg", thread, text, client_id: crypto.randomUUID() });
