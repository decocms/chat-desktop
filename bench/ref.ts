// The decocms/chat reference the benches run on (bench.ts, mem.ts): an export of a chat checkout served by a local
// Worker on loopback (DEV_EMAIL test identity, fresh state each start), and the helpers that seed it.
// Test data only: no real token, no Keychain, nothing leaves 127.0.0.1.
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { $ } from "bun";

/** A bench's default port, its own per checkout and tool (9100…9890, step 10: the inspector takes +1000, the judge
 *  +2000), so benches in other worktrees run their own reference. `DECO_BENCH_PORT` overrides it (a port number; empty
 *  means unset). */
export function benchPort(root: string, tool: string): number {
  const set = process.env.DECO_BENCH_PORT?.trim();
  if (!set) return 9100 + 10 * Number(Bun.hash(`${resolve(root)}\0${tool}`) % 80n);
  const port = Number(set);
  if (!Number.isInteger(port) || port < 1024 || port > 65535 - 2000) throw new Error(`DECO_BENCH_PORT=${set}: a port in 1024…63535 (the bench also takes +1000 and +2000)`);
  return port;
}

/** A tool's own export of the chat checkout at `gitRef` (`bench/out/web-ref-<tool>-<ref>`): tools never share one, so
 *  one's run never rewrites another's wrangler.jsonc or .dev.vars, wipes its state, or takes its Worker for its own. */
export function refDir(root: string, tool: string, gitRef: string): string {
  return join(resolve(root), `bench/out/web-ref-${tool}-${gitRef.replace(/\W/g, "_")}`);
}

/** The listeners on `port`: pid, command and working directory. */
async function listeners(port: number) {
  const pids = (await $`lsof -tiTCP:${port} -sTCP:LISTEN`.nothrow().quiet().text()).split(/\s+/).filter(Boolean);
  return Promise.all(pids.map(async (pid) => ({ pid, port, cmd: (await $`ps -o command= -p ${pid}`.nothrow().quiet().text()).trim(), cwd: await cwdOf(pid) })));
}
async function cwdOf(pid: string) {
  return (await $`lsof -a -p ${pid} -d cwd -Fn`.nothrow().quiet().text()).split("\n").find((l) => l.startsWith("n"))?.slice(1) ?? "";
}
const inside = (path: string, dir: string) => path === dir || path.startsWith(`${dir}/`);

export type Ref = {
  base: string;
  started: boolean;
  ensureUp(): Promise<void>;
  /** Stops the Worker this run started or reused. */
  stop(): Promise<void>;
  /** Leaves it running for this tool's next run to reuse (`--keep`): only then is the owner file written. */
  keep(): Promise<void>;
};

/** Exports `src` at `gitRef` into `dir` once (node_modules linked), then runs it on `port`.
 *
 *  It never uses a Worker it did not start: a port (`port`, +1000, +2000) held by anything but this checkout's own
 *  export (`dir`, by the process's working directory) fails the run, loudly. Its own Worker is reused only when this
 *  same tool kept it on purpose (`keep()`, `--keep`: the owner file `dir/.bench-owner-<port>` names this tool's log,
 *  and a reuse consumes it); a Worker left by a run that crashed or was killed has no owner file, so it is stopped and
 *  started fresh (state wiped). One run per export at a time: `dir/.bench-lock` holds the running bench's pid. */
export async function startRef(o: { port: number; dir: string; src?: string; gitRef?: string; log: string; base?: string }): Promise<Ref> {
  const { port, log } = o;
  const dir = resolve(o.dir);
  const base = o.base ?? `http://127.0.0.1:${port}`;
  const up = () => fetch(`${base}/api/me`).then((r) => r.ok, () => false);
  const owner = join(dir, `.bench-owner-${port}`);
  let worker: ReturnType<typeof Bun.spawn> | null = null;
  // one run per export: another live run of this tool in this checkout would share its Worker, state and ports
  const lock = join(dir, ".bench-lock");
  const holder = existsSync(lock) ? Number(readFileSync(lock, "utf8")) : 0;
  const alive = (pid: number) => { try { return process.kill(pid, 0); } catch { return false; } };
  if (holder && holder !== process.pid && alive(holder)) throw new Error(`${dir} is in use by another bench run (pid ${holder}): wait for it, or stop it`);
  mkdirSync(dir, { recursive: true });
  writeFileSync(lock, String(process.pid));
  const unlock = () => { try { if (readFileSync(lock, "utf8") === String(process.pid)) rmSync(lock, { force: true }); } catch {} };
  process.on("exit", unlock);
  /** wrangler leaves workerd behind when its parent dies: stop ours (this export's, by working directory) before
   *  (re)starting. Nothing outside `dir` is touched. */
  async function freePorts() {
    // an orphaned wrangler from an earlier run restarts its workerd as soon as it is killed: stop wrangler first
    const wr = (await $`pgrep -f ${`wrangler dev --local --ip 127.0.0.1 --port ${port} `}`.nothrow().quiet().text()).split(/\s+/).filter(Boolean);
    for (const pid of wr) if (inside(await cwdOf(pid), dir)) await $`kill ${pid}`.nothrow().quiet();
    for (let i = 0; i < 40; i++) {
      const held = [...(await listeners(port)), ...(await listeners(port + 1000))];
      if (!held.length) return;
      const foreign = held.filter((l) => !inside(l.cwd, dir));
      if (foreign.length) throw taken(foreign);
      await $`kill ${i < 6 ? "-TERM" : "-KILL"} ${held.map((l) => l.pid)}`.nothrow().quiet(); // workerd may ignore TERM
      await Bun.sleep(500);
    }
  }
  const taken = (ls: Awaited<ReturnType<typeof listeners>>) =>
    new Error(
      `port ${ls.map((l) => l.port).join(", ")} is taken by something this bench did not start:\n` +
        ls.map((l) => `  pid ${l.pid} (${l.cmd.slice(0, 120)}) in ${l.cwd || "?"}`).join("\n") +
        `\nIt is not reused (another checkout's Worker would get this run's rooms). Set DECO_BENCH_PORT to a free port.`,
    );
  // Before anything listens: whose are the ports? (o.base: an origin given by hand, used as it is)
  let reuse = false;
  if (!o.base) {
    const held = [...(await listeners(port)), ...(await listeners(port + 1000)), ...(await listeners(port + 2000))];
    const foreign = held.filter((l) => !inside(l.cwd, dir));
    if (foreign.length) throw taken(foreign);
    reuse = held.some((l) => l.port === port) && existsSync(owner) && readFileSync(owner, "utf8") === log && (await up());
    rmSync(owner, { force: true }); // consumed: if this run dies, its Worker is a leftover, not a kept one
    if (!reuse) await freePorts();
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
    writeFileSync(vars, [...keep, "MODEL_JUDGE=fixture/embed-review", `DECISION_API=http://127.0.0.1:${port + 2000}/api/alpha/decisions`, ""].join("\n"));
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
    // the one answering must be ours: something may have taken the port between the check and wrangler's start
    const foreign = (await listeners(port)).filter((l) => !inside(l.cwd, dir));
    if (foreign.length) (worker?.kill(), await freePorts().catch(() => {}));
    if (foreign.length) throw taken(foreign);
  }
  let started = false;
  if (!reuse && !(o.base && (await up()))) {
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
      if (!started && !reuse) return; // an origin given by hand (o.base): not ours to restart
      for (let i = 0; i < 30; i++) if (await up()) return; else await Bun.sleep(1000); // a reload comes back by itself
      console.log("reference Worker went away: restarting it");
      await startWorker();
    },
    async stop() {
      if (started || reuse) (worker?.kill(), await freePorts(), rmSync(owner, { force: true }));
      unlock();
    },
    async keep() {
      if (started || reuse) writeFileSync(owner, log);
      unlock();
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
    const j = (await r.json()) as any;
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

/** The desktop binary a bench captures with: `DECO_BIN` when set, else this checkout's build, copied to
 *  `<out>/deco-chat-desktop` (a per-run path no other build overwrites mid-run).
 *
 *  A shared CARGO_TARGET_DIR keeps one fresh build per checkout, but `debug/deco-chat-desktop` is linked to the last
 *  one compiled: `cargo build` here reports "up to date" and leaves another worktree's binary in place. The binary
 *  carries the checkout it was built from (`BUILD_TREE`, src/main.rs); when it is not this one, src/main.rs is
 *  touched (its mtime only) so cargo compiles this checkout's and links it, and the copy is checked again. */
export async function desktopBin(root: string, out: string): Promise<string> {
  const tree = resolve(root);
  const builtFrom = (bin: string) => /deco-build-tree=([^;\0]*);/.exec(readFileSync(bin).toString("latin1"))?.[1];
  if (process.env.DECO_BIN) {
    const from = builtFrom(process.env.DECO_BIN);
    if (from !== tree) console.log(`DECO_BIN ${process.env.DECO_BIN} was built from ${from ?? "an unknown checkout"}, not ${tree}: using it as asked`);
    return process.env.DECO_BIN;
  }
  const built = join(process.env.CARGO_TARGET_DIR ?? join(tree, "target"), "debug/deco-chat-desktop");
  const copy = join(out, "deco-chat-desktop");
  mkdirSync(out, { recursive: true });
  for (let i = 0; i < 3; i++) {
    await $`cargo build`.cwd(tree).quiet();
    // at once (another worktree's build may replace `built` any moment), to a new file renamed into place: a binary
    // overwritten in place keeps macOS's cached code signature of the old one, and Apple Silicon kills it at launch
    const tmp = `${copy}.${process.pid}.tmp`;
    copyFileSync(built, tmp);
    renameSync(tmp, copy);
    const from = builtFrom(copy);
    if (from === tree) return copy;
    console.log(`${built} is ${from ?? "an unknown checkout"}'s build, not this checkout's: compiling this one`);
    await $`touch ${join(tree, "src/main.rs")}`;
  }
  throw new Error(`${built} is not this checkout's build (${tree}) after 3 tries: set DECO_BIN to a copy of it`);
}
