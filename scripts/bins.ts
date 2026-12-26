// The programs that the deco.chat app ships beside its executable, into target/bins/ with the target triple in the
// name (ported from decocms/chat's scripts/tray-bins.ts, Dec 2026: the app's release moved here):
// - the deco-chat CLI: decocms/chat's npm package @decocms/chat (one file, cli.mjs: the same build that chat publishes),
//   checked against the npm registry's integrity hash, then compiled with `bun build --compile` for the target. tray.rs
//   runs it as the menu bar core (`watch --menu`); on macOS it is also the person's CLI (~/.local/bin/deco-chat links it);
//   The compiled CLI has Bun in it, so on macOS and Linux it hosts the agents' terminals itself (Bun's PTY) and needs no
//   other program; an `hc` on PATH is the person's option (`DECO_CHAT_TERMINALS=hc`);
// - on Windows only, herdr-core (`hc`) from its release, checked against the SHA-256 below, with its licenses and conpty/.
// .github/workflows/release.yml passes them to scripts/bundle.sh (macOS) or scripts/package.sh (Windows, Linux).
//   bun scripts/bins.ts [<target triple>] [<CLI version>]
// Defaults: this computer's triple (rustc -vV); the CLI version in DECO_CLI_VERSION, else npm's `latest`. The version
// it took goes to target/bins/cli-version (the release notes name it).
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

/** herdr-core (https://herdr.dev, github.com/herdrdev/herdr-core, Apache-2.0): the `hc` terminals that the room
 *  Claudes run in on Windows. The app uses an installed hc first. To update: change the version, then copy the digests from
 *  https://releases.herdr.dev/core/<version>/manifest.json. */
const HC_VERSION = "0.1.22";
const TARGETS = {
  "aarch64-apple-darwin": { bun: "bun-darwin-arm64", hc: null },
  "x86_64-apple-darwin": { bun: "bun-darwin-x64", hc: null },
  "x86_64-unknown-linux-gnu": { bun: "bun-linux-x64", hc: null },
  "x86_64-pc-windows-msvc": {
    bun: "bun-windows-x64",
    // Still here: an update that takes hc away while agents run in it leaves them running, and nothing on Windows can
    // tell which processes they are. A release whose CLI closes them first (native by default there) comes before.
    hc: {
      file: "herdr-core-windows-x86_64.zip",
      sha256: "37cae9d6c522e205efcdb55a42d354285f41b8cbb4c6e60fb505b73b151966c9",
    },
  },
} as const satisfies Record<string, { bun: string; hc: { file: string; sha256: string } | null }>;
type Target = keyof typeof TARGETS;

/** The CLI's npm package (decocms/chat's cli/package.json). */
const CLI_PACKAGE = "@decocms/chat";
const REGISTRY = process.env.DECO_NPM_REGISTRY ?? "https://registry.npmjs.org";
const VERSION = /^\d{1,4}\.\d{1,4}\.\d{1,4}$/;

const root = join(import.meta.dir, "..");
const out = join(root, "target", "bins");

function run(cmd: string[], cwd = root) {
  const r = Bun.spawnSync(cmd, { cwd, stdout: "inherit", stderr: "inherit" });
  if (r.exitCode !== 0) throw new Error(`failed: ${cmd.join(" ")}`);
}

function hostTriple(): string {
  const r = Bun.spawnSync(["rustc", "-vV"]);
  const host = /^host: (\S+)$/m.exec(r.stdout.toString())?.[1];
  if (!host) throw new Error("rustc -vV did not print the host triple. Install Rust, or name the target.");
  return host;
}

async function get(url: string): Promise<Response> {
  const res = await fetch(url, { signal: AbortSignal.timeout(120_000) });
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  return res;
}

/** The first entry with this name under `at`, at any depth (the top level first). */
function find(name: string, at: string): string | undefined {
  const entries = readdirSync(at);
  if (entries.includes(name)) return join(at, name);
  for (const e of entries)
    if (statSync(join(at, e)).isDirectory()) {
      const hit = find(name, join(at, e));
      if (hit) return hit;
    }
  return undefined;
}

/** Unpacks a .tar.gz or .zip into `into` (bsdtar/GNU tar everywhere; PowerShell for a zip on Windows). */
function unpack(archive: string, into: string) {
  mkdirSync(into, { recursive: true });
  if (archive.endsWith(".zip")) {
    if (process.platform === "win32") {
      // PowerShell single quotes: a ' inside is written ''.
      const q = (p: string) => `'${p.replace(/'/g, "''")}'`;
      run(["powershell", "-NoProfile", "-Command", `Expand-Archive -LiteralPath ${q(archive)} -DestinationPath ${q(into)} -Force`]);
    } else run(["unzip", "-q", archive, "-d", into]);
  } else run(["tar", "-xzf", archive, "-C", into]);
}

/** One file of a .tgz (npm's package tarball), read in process: no `tar` program, whose Windows builds differ (Git
 *  Bash's GNU tar takes C:\\… for a remote host). ustar headers; pax and GNU long-name records are skipped. */
export function tgzFile(tgz: Uint8Array, name: string): Uint8Array | undefined {
  const tar = Bun.gunzipSync(tgz);
  const text = (a: number, b: number, at: number) => new TextDecoder().decode(tar.subarray(at + a, at + b)).replace(/\0.*$/s, "");
  for (let at = 0; at + 512 <= tar.length; ) {
    if (tar[at] === 0) break; // the two empty blocks at the end
    const size = parseInt(text(124, 136, at).trim() || "0", 8);
    const prefix = text(345, 500, at);
    const path = (prefix ? `${prefix}/` : "") + text(0, 100, at);
    const type = String.fromCharCode(tar[at + 156] || 48);
    if ((type === "0" || type === "\0") && path === name) return tar.slice(at + 512, at + 512 + size);
    at += 512 + Math.ceil(size / 512) * 512;
  }
  return undefined;
}

/** The CLI version to ship: `wanted` (x.y.z), or npm's `latest` when empty. */
export async function cliVersion(wanted: string): Promise<string> {
  if (wanted) {
    if (!VERSION.test(wanted)) throw new Error(`CLI version '${wanted}' is not x.y.z`);
    return wanted;
  }
  const latest = String(((await (await get(`${REGISTRY}/${CLI_PACKAGE.replace("/", "%2f")}/latest`)).json()) as { version?: unknown }).version ?? "");
  if (!VERSION.test(latest)) throw new Error(`npm's latest ${CLI_PACKAGE} is '${latest}', not x.y.z`);
  return latest;
}

/** Checks bytes against an npm `dist.integrity` (sha512-<base64>, what npm itself checks). */
export function checkIntegrity(bytes: Uint8Array, integrity: string, what: string) {
  const want = /^sha512-([A-Za-z0-9+/=]+)$/.exec(integrity.split(/\s+/).find((s) => s.startsWith("sha512-")) ?? "")?.[1];
  if (!want) throw new Error(`${what}: the registry gave no sha512 integrity`);
  const got = new Bun.CryptoHasher("sha512").update(bytes).digest("base64");
  if (got !== want) throw new Error(`${what}: sha512 ${got}, expected ${want}`);
}

/** Without hc beside it, the CLI must host the terminals itself by default (decocms/chat's cli/terminalHost.ts): with an
 *  older one the core stops at its start on each computer with no hc, and no agent runs. Its help names the option that
 *  came with that default. */
export const hostsTerminals = (mjs: string) => mjs.includes("[--terminals hc]");

async function main() {
  const triple = process.argv[2] || hostTriple();
  if (!Object.hasOwn(TARGETS, triple)) throw new Error(`unknown target ${triple}. Known: ${Object.keys(TARGETS).join(", ")}`);
  const pin = TARGETS[triple as Target];
  const exe = triple.includes("windows") ? ".exe" : "";
  const version = await cliVersion(process.argv[3] || process.env.DECO_CLI_VERSION || "");

  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  const work = mkdtempSync(join(tmpdir(), "deco-bins-"));

  // 1. The CLI: the npm tarball of that version, checked, then compiled for the target. In the bundle it sits next to
  // the app's executable without the triple (tray.rs runs it).
  const meta = (await (await get(`${REGISTRY}/${CLI_PACKAGE.replace("/", "%2f")}/${version}`)).json()) as {
    dist?: { tarball?: string; integrity?: string };
  };
  if (!meta.dist?.tarball || !meta.dist.integrity) throw new Error(`${CLI_PACKAGE}@${version}: no dist on the registry`);
  const tgz = new Uint8Array(await (await get(meta.dist.tarball)).arrayBuffer());
  checkIntegrity(tgz, meta.dist.integrity, `${CLI_PACKAGE}@${version}`);
  const mjs = tgzFile(tgz, "package/cli.mjs");
  if (!mjs) throw new Error(`${CLI_PACKAGE}@${version}: the tarball has no package/cli.mjs`);
  const cli = join(work, "cli.mjs");
  await Bun.write(cli, mjs);
  // The same check as decocms/chat's publish-cli.yml: the built CLI says the version it was published as.
  if (!new TextDecoder().decode(mjs).includes(`VERSION = "${version}"`))
    throw new Error(`${CLI_PACKAGE}@${version}: cli.mjs does not say VERSION = "${version}"`);
  if (!pin.hc && !hostsTerminals(new TextDecoder().decode(mjs)))
    throw new Error(`${CLI_PACKAGE}@${version} needs hc for the agents' terminals, and the app has none for ${triple}: ship a newer CLI`);
  run(["bun", "build", cli, "--compile", `--target=${pin.bun}`, "--outfile", join(out, `deco-chat-${triple}${exe}`)]);
  writeFileSync(join(out, "cli-version"), `${version}\n`);

  // 2. On Windows, herdr-core, from its release, checked before it is used. The archive has the `herdr-core` program (it
  // answers as `hc` by any name), LICENSE and THIRD-PARTY-NOTICES (a folder); the notices go to
  // target/bins/herdr-core-licenses/. herdr-core.exe needs its conpty/ folder beside it (package.sh's APP_CONPTY puts it
  // there).
  if (pin.hc) {
    const bytes = new Uint8Array(await (await get(`https://releases.herdr.dev/core/${HC_VERSION}/${pin.hc.file}`)).arrayBuffer());
    const digest = new Bun.CryptoHasher("sha256").update(bytes).digest("hex");
    if (digest !== pin.hc.sha256) throw new Error(`${pin.hc.file}: SHA-256 ${digest}, expected ${pin.hc.sha256}`);
    const archive = join(work, pin.hc.file);
    await Bun.write(archive, bytes);
    const unpacked = join(work, "hc");
    unpack(archive, unpacked);
    const program = find(`herdr-core${exe}`, unpacked) ?? find(`hc${exe}`, unpacked);
    if (!program || !statSync(program).isFile()) throw new Error(`${pin.hc.file} has no herdr-core${exe}`);
    const hc = join(out, `hc-${triple}${exe}`);
    cpSync(program, hc);
    chmodSync(hc, 0o755);
    const licenses = join(out, "herdr-core-licenses");
    mkdirSync(licenses);
    for (const need of ["LICENSE", "THIRD-PARTY-NOTICES"]) {
      const f = find(need, unpacked);
      if (!f) throw new Error(`${pin.hc.file} has no ${need}`);
      cpSync(f, join(licenses, need), { recursive: true });
    }
    const conpty = find("conpty", unpacked);
    if (!conpty) throw new Error(`${pin.hc.file} has no conpty`);
    cpSync(conpty, join(out, "conpty"), { recursive: true });
  }
  rmSync(work, { recursive: true, force: true });
  console.info(`bins: deco-chat ${version} (${CLI_PACKAGE}) ${pin.hc ? `and hc ${HC_VERSION} ` : ""}for ${triple} in ${out}`);
}

if (import.meta.main) await main();
