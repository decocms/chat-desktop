// The release notes' `phone` marks (deco.chat thread 1497d9bb): which lines the iOS and Android apps list.
//   bun test scripts/plan.test.ts
import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { asksPhone, checkNote, decide, type Facts, history, type Note, PHONE_FROM } from "./plan";

const two = { pt: ["Um", "Dois"], en: ["One", "Two"] };
const text = (o: object) => JSON.stringify(o);
const facts = (event: string, version: string, note: object): Facts => ({
  event,
  mode: "version",
  dryRun: true,
  onMain: event === "push",
  cargo: version,
  tags: new Set(),
  latest: null,
  npmCli: "1.0.0",
  cliInput: "",
  served: "1.11.0",
  recentFailure: false,
  notes: { [version]: text(note) },
});

describe("phone in a note", () => {
  test("a note without it reads as before", () => {
    expect(checkNote("1.11.2", text(two))).toEqual({ version: "1.11.2", ...two });
  });
  test("is kept, and reaches release.json's notes", () => {
    const note = { ...two, phone: [true, false] };
    expect(history({ "1.11.2": text(note), "1.11.1": text(two) }, "1.11.3")).toEqual([
      { version: "1.11.2", ...note },
      { version: "1.11.1", ...two },
    ]);
  });
  test("must be one true or false per line", () => {
    for (const phone of [[true], [true, false, true], ["true", false], true, null])
      expect(checkNote("1.11.2", text({ ...two, phone }))).toHaveProperty("error");
  });
});

describe("a version bump", () => {
  test("its pull request fails without phone, and says what to write", () => {
    expect(decide(facts("pull_request", PHONE_FROM, two)).error).toContain("[false,false]");
    expect(decide(facts("pull_request", PHONE_FROM, { ...two, phone: [false, false] })).error).toBeUndefined();
  });
  test("a version queued before the rule is not asked", () => {
    expect(decide(facts("pull_request", "1.11.246", two)).error).toBeUndefined();
  });
  test("a release never stops for it: only a warning", () => {
    const plan = decide(facts("push", PHONE_FROM, two));
    expect(plan.error).toBeUndefined();
    expect(plan.publish).toBe(true);
    expect(plan.warning).toContain("phone");
  });
});

test("every file in release-notes/ reads", () => {
  for (const name of readdirSync("release-notes")) {
    const note = checkNote(name.replace(/\.json$/, ""), readFileSync(`release-notes/${name}`, "utf8"));
    expect(note).not.toHaveProperty("error");
    expect(asksPhone(note as Note)).toBe("");
  }
});
