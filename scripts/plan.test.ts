// scripts/plan.ts: what a release run builds and publishes, by version (Cargo.toml) or for a new CLI on npm.
import { expect, test } from "bun:test";
import { decide, type Facts, newer, nextPatch } from "./plan";

const base: Facts = {
  event: "push",
  mode: "version",
  dryRun: true,
  onMain: true,
  cargo: "1.11.0",
  tags: new Set(["v0.4.1"]),
  latest: null,
  npmCli: "1.10.45",
  cliInput: "",
  served: "1.10.44",
  recentFailure: false,
};
const f = (o: Partial<Facts>): Facts => ({ ...base, ...o });
// The schedule, after 1.11.0 went out with CLI 1.10.45.
const released: Partial<Facts> = {
  event: "schedule",
  mode: "cli-patch",
  dryRun: false,
  tags: new Set(["v0.4.1", "v1.11.0"]),
  latest: { version: "1.11.0", cli: "1.10.45" },
  served: "1.11.0",
};

test("versions", () => {
  expect(newer("1.10.10", "1.10.9")).toBe(true);
  expect(newer("1.10.9", "1.10.9")).toBe(false);
  expect(newer("1.9.99", "1.10.0")).toBe(false);
  expect(nextPatch("1.11.0")).toBe("1.11.1");
});

test("a push with a new Cargo.toml version publishes it, with npm's latest CLI", () => {
  const p = decide(f({}));
  expect(p).toMatchObject({ version: "1.11.0", cli: "1.10.45", build: true, publish: true, bump: false });
  expect(p.error).toBeUndefined();
});

test("a push of a released version builds nothing", () => {
  expect(decide(f({ tags: new Set(["v1.11.0"]) }))).toMatchObject({ build: false, publish: false });
});

test("a version not above the served one fails a publish, and only warns on a dry run", () => {
  expect(decide(f({ served: "1.11.0" })).error).toContain("not above");
  const pr = decide(f({ event: "pull_request", served: "1.11.0" }));
  expect(pr).toMatchObject({ build: true, publish: false });
  expect(pr.warning).toContain("not above");
});

test("workflow_dispatch publishes only from main, a new version, without dry_run", () => {
  expect(decide(f({ event: "workflow_dispatch" }))).toMatchObject({ build: true, publish: false });
  expect(decide(f({ event: "workflow_dispatch", dryRun: false, onMain: false })).error).toContain("main");
  expect(decide(f({ event: "workflow_dispatch", dryRun: false, tags: new Set(["v1.11.0"]) })).error).toContain("exists");
  expect(decide(f({ event: "workflow_dispatch", dryRun: false, cliInput: "1.10.44" }))).toMatchObject({ publish: true, cli: "1.10.44" });
});

test("cli-patch: a newer CLI on npm releases the next patch with it, and commits the version", () => {
  const p = decide(f({ ...released, npmCli: "1.10.46" }));
  expect(p).toMatchObject({ version: "1.11.1", cli: "1.10.46", build: true, publish: true, bump: true });
  expect(decide(f({ ...released, event: "repository_dispatch", npmCli: "1.10.46" }))).toMatchObject({ version: "1.11.1", publish: true });
});

test("cli-patch: the same CLI, or an older one, does nothing (no release loop)", () => {
  expect(decide(f({ ...released, npmCli: "1.10.45" }))).toMatchObject({ build: false, publish: false });
  expect(decide(f({ ...released, npmCli: "1.10.44" }))).toMatchObject({ build: false, publish: false });
  // After the patch: its release.json has the new CLI, so the next check is quiet.
  const after = { ...released, cargo: "1.11.1", tags: new Set(["v1.11.0", "v1.11.1"]), latest: { version: "1.11.1", cli: "1.10.46" } };
  expect(decide(f({ ...after, npmCli: "1.10.46" })).build).toBe(false);
});

test("cli-patch: a next number already tagged (a race) does nothing", () => {
  expect(decide(f({ ...released, npmCli: "1.10.46", tags: new Set(["v1.11.0", "v1.11.1"]) }))).toMatchObject({ build: false });
});

test("cli-patch: a version raised by hand and not released yet wins", () => {
  const p = decide(f({ ...released, cargo: "1.12.0", npmCli: "1.10.46" }));
  expect(p).toMatchObject({ build: false, publish: false });
  expect(p.why).toContain("1.12.0");
  expect(p.error).toBeUndefined();
});

test("cli-patch by hand releases an unreleased Cargo.toml version as it is (the bot's commit whose release failed)", () => {
  const stuck = { ...released, cargo: "1.11.1", npmCli: "1.10.46" };
  expect(decide(f(stuck)).build).toBe(false);
  expect(decide(f({ ...stuck, event: "workflow_dispatch", dryRun: false }))).toMatchObject({
    version: "1.11.1",
    cli: "1.10.46",
    build: true,
    publish: true,
    bump: false,
  });
  expect(decide(f({ ...stuck, event: "workflow_dispatch", dryRun: true }))).toMatchObject({ version: "1.11.1", publish: false });
});

test("cli-patch: nothing before the first release with a release.json", () => {
  expect(decide(f({ ...released, latest: null, npmCli: "1.10.46" })).build).toBe(false);
  expect(decide(f({ ...released, latest: { version: "0.4.1", cli: "" }, npmCli: "1.10.46" })).build).toBe(false);
});

test("cli-patch: after an automatic failure it waits for a person; by hand it still runs", () => {
  const p = decide(f({ ...released, npmCli: "1.10.46", recentFailure: true }));
  expect(p.build).toBe(false);
  expect(p.warning).toBeTruthy();
  expect(decide(f({ ...released, event: "workflow_dispatch", dryRun: false, npmCli: "1.10.46", recentFailure: true }))).toMatchObject({
    publish: true,
    bump: true,
  });
});

test("cli-patch: a blip (npm or the site) skips without failing the run", () => {
  for (const o of [{ npmCli: "" }, { npmCli: "1.10.46", served: "" }]) {
    const p = decide(f({ ...released, ...o }));
    expect(p.build).toBe(false);
    expect(p.error).toBeUndefined();
  }
});

test("cli-patch by hand: a dry run builds the patch and publishes nothing; publishing only from main", () => {
  const by = { ...released, event: "workflow_dispatch", npmCli: "1.10.46" };
  expect(decide(f({ ...by, dryRun: true }))).toMatchObject({ version: "1.11.1", build: true, publish: false, bump: false });
  expect(decide(f({ ...by, dryRun: false, onMain: false })).error).toContain("main");
});

test("bad input fails", () => {
  expect(decide(f({ cargo: "1.11" })).error).toBeTruthy();
  expect(decide(f({ cliInput: "latest" })).error).toBeTruthy();
});
