// What a run of .github/workflows/release.yml builds and publishes (its `plan` job). Two kinds of release:
// - "version": Cargo.toml's version, when it has no tag v<version> yet (a merge that raises it is the release).
// - "cli-patch" (Dex, Dec 2026, "B"): a new deco-chat CLI on npm (@decocms/chat) gets out to the app's users only inside
//   an app release, so when npm's latest is newer than the CLI in this repo's newest release (its release.json), the
//   workflow releases the next patch (1.11.0 -> 1.11.1) with that CLI, and commits the version to main. A schedule
//   (and a repository_dispatch from decocms/chat's publish, when it has a token for it) checks it.
// What is new (Gui, Dec 2026: "every update should have like 1-3 bullet points, short, describing new features"): a release
// by version needs release-notes/<version>.json, {"pt": [1-3 lines], "en": [the same in English]}, each line at most
// NOTE_MAX characters, and may add "pt_desc"/"en_desc" (one sentence per line, DESC_MAX characters at most; the "O que há
// de novo" dialog shows it under its line); a pull request that bumps the version fails without it, so the merge can't. The release.json of
// every release carries the notes of the newest NOTES_HISTORY versions up to it (`notes`, newest first): decocms/chat's
// /api/tray/latest passes them on, and the app's update card shows those of every version above the installed one
// (src/updater.rs `notes_between`). A CLI patch (automatic) writes no notes: it carries the earlier ones.
// `decide` is pure; `main` reads the facts (git tags, gh, npm, /api/tray/latest, release-notes/) and
// writes the outputs for the workflow.
//   bun scripts/plan.ts            (in the workflow: env EVENT, MODE, DRY_RUN, CLI_INPUT, REPO, GITHUB_REF, GH_TOKEN)

import { appendFileSync, readdirSync, readFileSync } from "node:fs";

export type Mode = "version" | "cli-patch";
export type Facts = {
  event: string; // push | pull_request | workflow_dispatch | schedule | repository_dispatch
  mode: Mode;
  dryRun: boolean;
  onMain: boolean;
  cargo: string; // Cargo.toml's version
  tags: ReadonlySet<string>; // this repo's tags
  latest: { version: string; cli: string } | null; // the newest release here; cli "" when it has no release.json
  npmCli: string; // npm's latest @decocms/chat ("" when it could not be read)
  cliInput: string; // workflow_dispatch's cli_version
  served: string; // chat.decocms.com/api/tray/latest's version ("" when it could not be read)
  recentFailure: boolean; // an automatic (cli-patch) run failed in the last hours
  notes: Record<string, string>; // release-notes/<version>.json's text, by version
};
export type Plan = {
  version: string;
  cli: string;
  build: boolean;
  publish: boolean;
  /** Commit `version` to Cargo.toml/Cargo.lock on main before the release (cli-patch only). */
  bump: boolean;
  /** What is new up to `version` (release.json's `notes`), newest first. */
  notes: Note[];
  /** Why, one line (the run's summary). */
  why: string;
  /** Set: the run fails with it (something a person must fix). */
  error?: string;
  warning?: string;
};

const SEMVER = /^\d+\.\d+\.\d+$/;
const parts = (v: string) => v.split(".").map(Number);
/** a > b, for x.y.z. */
export function newer(a: string, b: string): boolean {
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i]! > y[i]!;
  return false;
}
export const nextPatch = (v: string) => {
  const [a, b, c] = parts(v);
  return `${a}.${b}.${c! + 1}`;
};
/** Automatic runs: the schedule, or decocms/chat saying it published a CLI. */
export const automatic = (event: string) => event === "schedule" || event === "repository_dispatch";

const nothing = (why: string, extra: Partial<Plan> = {}): Plan => ({ version: "", cli: "", build: false, publish: false, bump: false, notes: [], why, ...extra });

/** One release's bullets: why to update, short, for people (not a changelog). */
export type Note = { version: string; pt: string[]; en: string[]; pt_desc?: string[]; en_desc?: string[]; phone?: boolean[] };
/** Characters in a bullet at most (two lines of the app's update card). */
export const NOTE_MAX = 56;
/** Characters in a line's sentence at most ("O que há de novo" lists the line and one sentence under it). */
export const DESC_MAX = 110;
/** The versions whose notes a release.json carries (someone many versions behind sees the newest ones). */
export const NOTES_HISTORY = 20;
/** A pull request that bumps the version to this one or above must say `phone` (the versions queued when the rule came
 *  in, Dec 31 2026, are below it and are not asked). */
export const PHONE_FROM = "1.11.250";

/** release-notes/<version>.json read: the note, or what is wrong with it. */
export function checkNote(version: string, raw: string | undefined): Note | { error: string } {
  const file = `release-notes/${version}.json`;
  if (raw === undefined)
    return { error: `${file} is missing: write 1-3 short lines on what is new for people, {"pt": ["..."], "en": ["..."]} (Portuguese; English the same lines).` };
  let j: unknown;
  try {
    j = JSON.parse(raw);
  } catch {
    return { error: `${file} is not JSON.` };
  }
  const o = (j ?? {}) as { pt?: unknown; en?: unknown };
  const lines = (v: unknown, lang: string): string[] | string => {
    if (!Array.isArray(v) || v.some((l) => typeof l !== "string")) return `${file}: "${lang}" must be a list of lines.`;
    const out = (v as string[]).map((l) => l.trim());
    if (out.length < 1 || out.length > 3) return `${file}: "${lang}" has ${out.length} lines; write 1 to 3.`;
    const bad = out.find((l) => !l || /[\n\r]/.test(l) || [...l].length > NOTE_MAX);
    if (bad !== undefined) return `${file}: "${bad}" is empty or longer than ${NOTE_MAX} characters (the card shows two short lines).`;
    return out;
  };
  const pt = lines(o.pt, "pt");
  if (typeof pt === "string") return { error: pt };
  const en = o.en === undefined ? [] : lines(o.en, "en");
  if (typeof en === "string") return { error: en };
  if (en.length && en.length !== pt.length) return { error: `${file}: "en" must have the same lines as "pt" (${pt.length}).` };
  // Optional (Pam, decocms/chat thread 1497d9bb): one sentence per line, by position, for the "O que há de novo" dialog.
  const o2 = o as { pt_desc?: unknown; en_desc?: unknown };
  const descs = (v: unknown, key: string, count: number): string[] | string | undefined => {
    if (v === undefined) return undefined;
    if (!Array.isArray(v) || v.some((l) => typeof l !== "string")) return `${file}: "${key}" must be a list of sentences.`;
    const out = (v as string[]).map((l) => l.trim());
    if (out.length !== count) return `${file}: "${key}" has ${out.length} sentences; write one per line (${count}).`;
    const bad = out.find((l) => /[\n\r]/.test(l) || [...l].length > DESC_MAX);
    if (bad !== undefined) return `${file}: "${bad}" is longer than ${DESC_MAX} characters or has a line break.`;
    return out;
  };
  const ptDesc = descs(o2.pt_desc, "pt_desc", pt.length);
  if (typeof ptDesc === "string") return { error: ptDesc };
  const enDesc = descs(o2.en_desc, "en_desc", en.length);
  if (typeof enDesc === "string") return { error: enDesc };
  // Optional here, asked of a version bump (`asksPhone`): which lines are also new in the iOS and Android apps, by
  // position. Their "O que há de novo" lists only the lines marked true; the web and the desktop ignore it.
  const phone = (o as { phone?: unknown }).phone;
  if (phone !== undefined && (!Array.isArray(phone) || phone.length !== pt.length || phone.some((p) => typeof p !== "boolean")))
    return { error: `${file}: "phone" must have one true or false per line of "pt" (${pt.length}).` };
  return { version, pt, en, ...(ptDesc ? { pt_desc: ptDesc } : {}), ...(enDesc ? { en_desc: enDesc } : {}), ...(phone ? { phone: phone as boolean[] } : {}) };
}

/** What to say when a bump's note does not say which lines apply to phones; "" when it does, or is not asked. */
export function asksPhone(note: Note): string {
  if (note.phone || newer(PHONE_FROM, note.version)) return "";
  return `release-notes/${note.version}.json: add "phone", one true or false per line (${note.pt.length}): true when the line is also new in the iOS and Android apps, which list only those lines. None is: ${JSON.stringify(note.pt.map(() => false))}.`;
}

/** The notes up to `version`, newest first, at most NOTES_HISTORY versions; a file that does not read is left out. */
export function history(notes: Record<string, string>, version: string): Note[] {
  return Object.keys(notes)
    .filter((v) => SEMVER.test(v) && !newer(v, version))
    .sort((a, b) => (newer(a, b) ? -1 : newer(b, a) ? 1 : 0))
    .map((v) => checkNote(v, notes[v]))
    .filter((n): n is Note => !("error" in n))
    .slice(0, NOTES_HISTORY);
}

export function decide(f: Facts): Plan {
  if (!SEMVER.test(f.cargo)) return nothing("", { error: `Cargo.toml version '${f.cargo}' is not x.y.z` });
  if (f.cliInput && !SEMVER.test(f.cliInput)) return nothing("", { error: `CLI version '${f.cliInput}' is not x.y.z` });
  return f.mode === "cli-patch" ? cliPatch(f) : byVersion(f);
}

function byVersion(f: Facts): Plan {
  const v = f.cargo;
  const tagged = f.tags.has(`v${v}`);
  let publish = false;
  if (f.event === "push") {
    // Only main gets here (on.push.branches). A version that is already released: nothing to do.
    if (tagged) return nothing(`v${v} is released: nothing to build.`);
    publish = true;
  } else if (f.event === "workflow_dispatch" && !f.dryRun) {
    if (!f.onMain) return nothing("", { error: "Publish only from main." });
    if (tagged) return nothing("", { error: `v${v} exists. Raise Cargo.toml's version, or delete the release and its tag first.` });
    publish = true;
  }
  // What is new: required to publish, and on a pull request whose version is not released yet (one that bumps the
  // version would otherwise merge without it and fail here after the merge; a version already out, e.g. a CLI patch's,
  // asks nothing). A dry run by hand only warns.
  const note = checkNote(v, f.notes[v]);
  if ("error" in note && (publish || (f.event === "pull_request" && !tagged))) return nothing("", { error: note.error });
  // Only the pull request fails on a missing `phone`: a release never stops for it.
  const phone = "error" in note || tagged ? "" : asksPhone(note);
  if (phone && f.event === "pull_request") return nothing("", { error: phone });
  const cli = f.cliInput || f.npmCli;
  if (!SEMVER.test(cli)) return nothing("", { error: "Couldn't read npm's latest @decocms/chat." });
  const plan: Plan = { version: v, cli, build: true, publish, bump: false, notes: history(f.notes, v), why: publish ? `Cargo.toml's ${v} has no release yet.` : "Dry run." };
  return served(f, "error" in note ? { ...plan, warning: note.error } : phone ? { ...plan, warning: phone } : plan);
}

/** The installed apps update only to a version above the newest one (decocms/chat's /api/tray/latest, which reads this
 *  repo's releases and decocms/chat's old tray-v ones). A lower one would publish to nobody. */
function served(f: Facts, plan: Plan): Plan {
  if (!f.served) {
    const msg = "Couldn't read the newest deco.chat version (https://chat.decocms.com/api/tray/latest).";
    return plan.publish ? { ...nothing(""), error: msg } : { ...plan, warning: msg };
  }
  if (!newer(plan.version, f.served)) {
    const msg = `${plan.version} is not above the newest deco.chat, ${f.served}: installed apps would not update to it.`;
    return plan.publish ? { ...nothing(""), error: msg } : { ...plan, warning: msg };
  }
  return plan;
}

function cliPatch(f: Facts): Plan {
  if (!f.latest) return nothing("No release here yet: the first one comes from Cargo.toml.");
  if (!SEMVER.test(f.latest.cli))
    return nothing(`v${f.latest.version} has no release.json (released before the automatic patches): nothing to compare.`);
  const cli = f.cliInput || f.npmCli;
  if (!SEMVER.test(cli)) return nothing("Couldn't read npm's latest @decocms/chat: trying again next time.", { warning: "npm did not answer." });
  if (!newer(cli, f.latest.cli)) return nothing(`v${f.latest.version} has CLI ${f.latest.cli}, npm has ${cli}: up to date.`);
  // A version raised by hand and not released yet (its push run is building it, or failed): that release takes npm's
  // latest CLI too. Two releases at once would race for the next number.
  if (!f.tags.has(`v${f.cargo}`) && newer(f.cargo, f.latest.version)) {
    // By hand, it is how a person recovers one: e.g. this workflow's own commit reached main and its release then
    // failed (that commit started no run). It is released as it is, with the newest CLI, and nothing is committed. Its
    // notes are not required here: a bump by hand had them checked on its pull request, the bot's commit has none.
    if (f.event === "workflow_dispatch") {
      const publish = !f.dryRun;
      if (publish && !f.onMain) return nothing("", { error: "Publish only from main." });
      return served(f, { version: f.cargo, cli, build: true, publish, bump: false, notes: history(f.notes, f.cargo), why: `Cargo.toml's ${f.cargo} is not released yet: releasing it with CLI ${cli}.` });
    }
    return nothing(`Cargo.toml's ${f.cargo} is not released yet: its release takes CLI ${cli} (run cli-patch by hand if its run failed).`, {
      warning: `Cargo.toml's ${f.cargo} has no release yet.`,
    });
  }
  const version = nextPatch(f.latest.version);
  if (f.tags.has(`v${version}`)) return nothing(`v${version} exists (another run made it): nothing to do.`);
  // A failure (npm's CLI does not build, a runner broke) would otherwise build four targets every 15 minutes: after
  // one, the schedule tries again only once the failed run is 6 hours old (or a person runs cli-patch by hand).
  if (automatic(f.event) && f.recentFailure)
    return nothing(`CLI ${cli} is out, but an automatic release failed in the last hours: fix it, then run "cli-patch" by hand.`, {
      warning: "An automatic release failed recently: not trying again on its own.",
    });
  const publish = automatic(f.event) || (f.event === "workflow_dispatch" && !f.dryRun);
  if (publish && !f.onMain) return nothing("", { error: "Publish only from main." });
  // A blip (the site, npm) must not count as a failed run: that would stop the automatic releases for hours.
  if (automatic(f.event) && !f.served)
    return nothing("Couldn't read https://chat.decocms.com/api/tray/latest: trying again next time.", { warning: "/api/tray/latest did not answer." });
  const plan: Plan = {
    version,
    cli,
    build: true,
    publish,
    bump: publish,
    notes: history(f.notes, version),
    why: `CLI ${cli} is on npm; v${f.latest.version} has ${f.latest.cli}: deco.chat ${version} with it.`,
  };
  return served(f, plan);
}

// ---- the facts, in the workflow ----

async function sh(cmd: string[]): Promise<string> {
  const p = Bun.spawn(cmd, { stdout: "pipe", stderr: "pipe" });
  const [out, code] = await Promise.all([new Response(p.stdout).text(), p.exited]);
  return code === 0 ? out.trim() : "";
}

async function main() {
  const env = process.env;
  const repo = env.REPO ?? "decocms/chat-desktop";
  const mode: Mode = env.MODE === "cli-patch" || automatic(env.EVENT ?? "") ? "cli-patch" : "version";
  const cargo = (await Bun.file("Cargo.toml").text()).match(/^version = "(.*)"$/m)?.[1] ?? "";
  const tags = new Set(
    (await sh(["gh", "api", "--paginate", `repos/${repo}/git/matching-refs/tags/v`, "--jq", ".[].ref"]))
      .split("\n")
      .map((r) => r.replace(/^refs\/tags\//, ""))
      .filter(Boolean),
  );
  const tag = await sh(["gh", "release", "view", "--repo", repo, "--json", "tagName", "--jq", ".tagName"]);
  let latest: Facts["latest"] = null;
  if (/^v\d+\.\d+\.\d+$/.test(tag)) {
    const manifest = await sh(["gh", "release", "download", tag, "--repo", repo, "--pattern", "release.json", "--output", "-"]);
    let cli = "";
    try {
      cli = String((JSON.parse(manifest) as { cli?: unknown }).cli ?? "");
    } catch {}
    latest = { version: tag.slice(1), cli };
  }
  const npmCli = await sh(["npm", "view", "@decocms/chat@latest", "version"]);
  const cliInput = env.CLI_INPUT ?? "";
  if (/^\d+\.\d+\.\d+$/.test(cliInput) && (await sh(["npm", "view", `@decocms/chat@${cliInput}`, "version"])) !== cliInput) {
    console.log(`::error::@decocms/chat@${cliInput} is not on npm`);
    process.exit(1);
  }
  const served = await fetch("https://chat.decocms.com/api/tray/latest", { signal: AbortSignal.timeout(20_000) })
    .then((r) => (r.ok ? r.json() : null))
    .then((j) => String((j as { version?: unknown } | null)?.version ?? ""))
    .catch(() => "");
  const since = Date.now() - 6 * 3600_000;
  const runs = await sh(["gh", "run", "list", "--repo", repo, "--workflow", "release.yml", "--limit", "60", "--json", "event,conclusion,createdAt"]);
  let recentFailure = false;
  try {
    recentFailure = (JSON.parse(runs || "[]") as { event: string; conclusion: string; createdAt: string }[]).some(
      (r) => automatic(r.event) && r.conclusion === "failure" && Date.parse(r.createdAt) > since,
    );
  } catch {}
  // no folder (an older branch): no notes; byVersion still refuses a release that needs one
  const notes: Record<string, string> = {};
  let files: string[] = [];
  try {
    files = readdirSync("release-notes");
  } catch {}
  for (const name of files) {
    const v = name.match(/^(\d+\.\d+\.\d+)\.json$/)?.[1];
    if (v) notes[v] = readFileSync(`release-notes/${name}`, "utf8");
  }
  const facts: Facts = {
    event: env.EVENT ?? "",
    mode,
    dryRun: env.DRY_RUN !== "false",
    onMain: env.GITHUB_REF === "refs/heads/main",
    cargo,
    tags,
    latest,
    npmCli,
    cliInput,
    served,
    recentFailure,
    notes,
  };
  const plan = decide(facts);
  const line = `${mode}: ${plan.why || plan.error} (deco.chat ${plan.version || "-"} · CLI ${plan.cli || "-"} · build=${plan.build} publish=${plan.publish} bump=${plan.bump})`;
  console.log(line);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${line}\n`);
  if (plan.warning) console.log(`::warning::${plan.warning}`);
  if (env.GITHUB_OUTPUT) {
    const out = ["version", "cli", "build", "publish", "bump"].map((k) => `${k}=${plan[k as keyof Plan] ?? ""}`).join("\n");
    appendFileSync(env.GITHUB_OUTPUT, `${out}\nnotes=${JSON.stringify(plan.notes)}\n`);
  }
  // A pull request also shows what the schedule would do now (nothing is built or published for it).
  if (env.EVENT === "pull_request" && mode === "version") {
    const auto = decide({ ...facts, event: "schedule", mode: "cli-patch", dryRun: true, onMain: true, cliInput: "" });
    console.log(`cli-patch (what the schedule would do now): ${auto.why || auto.error}`);
  }
  if (plan.error) {
    console.log(`::error::${plan.error}`);
    process.exit(1);
  }
}

if (import.meta.main) await main();
