// The design tokens' tie to the web (decocms/chat, a public repo: no token needed).
//
//   bun scripts/web-tokens.ts pull             copies the two source files from decocms/chat's main into assets/ds/,
//                                              records the commit in assets/ds/source.json and regenerates tokens.rs
//   bun scripts/web-tokens.ts check [<file>]   names every token that differs between assets/ds/ and decocms/chat's
//                                              main (as Markdown, also to <file>). Exits 0 in step, 1 when tokens
//                                              differ, 2 when it could not compare
//
// .github/workflows/design-tokens.yml runs `check` every day and keeps one issue with what it says.

import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { block, DARK, LIGHT, THEME } from "./ds-css";

const ROOT = join(import.meta.dir, "..");
const REPO = "decocms/chat";
export const FILES = { "tailwind.css": "web/styles/tailwind.css", "studio-tokens.json": "scripts/data/studio-tokens.json" } as const;
export type Sources = Record<keyof typeof FILES, string>;

export type Diff = { where: string; name: string; app?: string; web?: string; used: boolean };

/** Every token declared differently in `app` (the vendored copies) and `web`. `tokensRs` says which the app draws with.
 *  Only declarations count: a rule, a comment or an utility that changed in tailwind.css is not a token. */
export function diff(app: Sources, web: Sources, tokensRs: string): Diff[] {
  const colors = new Set([...tokensRs.matchAll(/\/\/\/ `(--vb-[\w-]+)`/g)].map((m) => m[1]));
  const used = (k: string) => colors.has(k) || /^--(radius|text|font-weight)-|^--spacing$/.test(k);
  const out: Diff[] = [];
  const compare = (where: string, a: Map<string, string>, w: Map<string, string>) => {
    for (const k of new Set([...a.keys(), ...w.keys()])) {
      // `--color-x: var(--vb-x)` only names a utility after a token
      if (k.startsWith("--color-") || a.get(k) === w.get(k)) continue;
      out.push({ where, name: k, app: a.get(k), web: w.get(k), used: used(k) });
    }
  };
  for (const [where, selector] of [["light", LIGHT], ["dark", DARK], ["scale", THEME]])
    compare(where, block(app["tailwind.css"], selector), block(web["tailwind.css"], selector));
  // the Studio's own values, when the web's CSS did not already say it
  const studio = (s: Sources, k: "light" | "darkOverrides") => new Map(Object.entries(JSON.parse(s["studio-tokens.json"])[k] as Record<string, string>));
  const said = new Set(out.map((d) => `${d.where} ${d.name}`));
  for (const [where, k] of [["light", "light"], ["dark", "darkOverrides"]] as const) {
    const before = out.length;
    compare(where, studio(app, k), studio(web, k));
    const fresh = out.splice(before).filter((d) => !said.has(`${where} ${d.name.replace(/^--/, "--vb-")}`));
    out.push(...fresh.map((d) => ({ ...d, where: `Studio ${where}` })));
  }
  return out.sort((a, b) => Number(b.used) - Number(a.used));
}

export function markdown(diffs: Diff[], ours: string, theirs: string): string {
  const link = (c: string) => `[${REPO}@${c.slice(0, 8)}](https://github.com/${REPO}/commit/${c})`;
  if (!diffs.length) return `The app's design tokens are the web's (${link(theirs)}).\n`;
  const cell = (v?: string) => (v === undefined ? "–" : `\`${v.replaceAll("|", "\\|").replaceAll("`", "'")}\``);
  return [
    `The web's design tokens changed since the app copied them: ${diffs.length} differ between ${link(ours)} (assets/ds/) and ${link(theirs)} (main).`,
    "",
    "| token | where | app | web | the app draws with it |",
    "|---|---|---|---|---|",
    ...diffs.map((d) => `| \`${d.name}\` | ${d.where} | ${cell(d.app)} | ${cell(d.web)} | ${d.used ? "yes" : "no"} |`),
    "",
    "To bring them in: `bun scripts/web-tokens.ts pull`, then `cargo test ds::` and a look at the screens.",
    "A new token the app should draw with also needs its row in `COLORS` (scripts/gen-tokens.ts).",
    "",
  ].join("\n");
}

const sha256 = (s: string) => createHash("sha256").update(s).digest("hex");
const read = (p: string) => readFileSync(join(ROOT, p), "utf8");

async function webSources(): Promise<{ commit: string; files: Sources }> {
  const ls = Bun.spawnSync(["git", "ls-remote", `https://github.com/${REPO}`, "refs/heads/main"], { timeout: 30_000 });
  const commit = ls.stdout.toString().split(/\s/)[0];
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Error(`no main at ${REPO}: ${ls.stderr}`);
  const files = {} as Sources;
  for (const [name, path] of Object.entries(FILES)) {
    const r = await fetch(`https://raw.githubusercontent.com/${REPO}/${commit}/${path}`, { signal: AbortSignal.timeout(30_000) });
    if (!r.ok) throw new Error(`${path} at ${commit}: HTTP ${r.status}`);
    files[name as keyof Sources] = await r.text();
  }
  return { commit, files };
}

async function pull() {
  const { commit, files } = await webSources();
  for (const [name, text] of Object.entries(files)) writeFileSync(join(ROOT, "assets/ds", name), text);
  const source = {
    repo: REPO,
    commit,
    files: Object.fromEntries(Object.entries(FILES).map(([name, from]) => [name, { from, sha256: sha256(files[name as keyof Sources]) }])),
  };
  writeFileSync(join(ROOT, "assets/ds/source.json"), JSON.stringify(source, null, 2) + "\n");
  console.log(`assets/ds is ${REPO}@${commit}`);
  return Bun.spawnSync(["bun", join(ROOT, "scripts/gen-tokens.ts")], { stdout: "inherit", stderr: "inherit" }).exitCode;
}

async function check(file?: string) {
  const ours = JSON.parse(read("assets/ds/source.json")).commit as string;
  const { commit, files } = await webSources();
  const app = Object.fromEntries(Object.keys(FILES).map((n) => [n, read(`assets/ds/${n}`)])) as Sources;
  const diffs = diff(app, files, read("src/ds/tokens.rs"));
  const text = markdown(diffs, ours, commit);
  console.log(text);
  if (file) writeFileSync(file, text);
  return diffs.length ? 1 : 0;
}

if (import.meta.main) {
  const [cmd, arg] = process.argv.slice(2);
  try {
    if (cmd !== "pull" && cmd !== "check") throw new Error("usage: bun scripts/web-tokens.ts pull | check [<file>]");
    process.exit(cmd === "pull" ? await pull() : await check(arg));
  } catch (e) {
    console.error(String(e));
    process.exit(2);
  }
}
