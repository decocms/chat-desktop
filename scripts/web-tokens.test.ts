// scripts/web-tokens.ts: which tokens the web changed since the app copied them.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { diff, markdown, type Sources } from "./web-tokens";

const at = (p: string) => readFileSync(join(import.meta.dir, "..", p), "utf8");
const app: Sources = { "tailwind.css": at("assets/ds/tailwind.css"), "studio-tokens.json": at("assets/ds/studio-tokens.json") };
const rs = at("src/ds/tokens.rs");
const web = (edit: (css: string) => string): Sources => {
  const css = edit(app["tailwind.css"]);
  expect(css).not.toBe(app["tailwind.css"]);
  return { ...app, "tailwind.css": css };
};

test("the same files: nothing differs", () => {
  expect(diff(app, app, rs)).toEqual([]);
});

test("a colour the web changed in light is named, with both values", () => {
  const d = diff(app, web((c) => c.replace("--vb-agent-claude: #d97757;", "--vb-agent-claude: #123456;")), rs);
  expect(d).toEqual([{ where: "light", name: "--vb-agent-claude", app: "#d97757", web: "#123456", used: true }]);
  expect(markdown(d, "a".repeat(40), "b".repeat(40))).toContain("| `--vb-agent-claude` | light | `#d97757` | `#123456` | yes |");
});

test("a new token and a removed one are named; one the app does not draw with says so", () => {
  const d = diff(app, web((c) => c.replace("--vb-agent-codex: #111;", "--vb-agent-new: #abc;")), rs);
  expect(d.map((x) => [x.name, x.app, x.web, x.used])).toEqual([
    ["--vb-agent-codex", "#111", undefined, true],
    ["--vb-agent-new", undefined, "#abc", false],
  ]);
});

test("the radius and type scales count", () => {
  const d = diff(app, web((c) => c.replace(/--radius-control: [^;]+;/, "--radius-control: 3px;")), rs);
  expect(d.map((x) => [x.where, x.name, x.web, x.used])).toEqual([["scale", "--radius-control", "3px", true]]);
});

test("a rule, a comment or a utility name that changed is not a token", () => {
  expect(diff(app, web((c) => `${c}\n/* a note */\n.new-rule { color: red; }\n`), rs)).toEqual([]);
  expect(diff(app, web((c) => c.replace("@theme inline {", "@theme inline {\n  --color-x: var(--vb-card);")), rs)).toEqual([]);
});

test("a Studio value the web's CSS does not carry is named once", () => {
  const studio = JSON.parse(app["studio-tokens.json"]);
  studio.light["--only-in-studio"] = "#fff";
  const d = diff(app, { ...app, "studio-tokens.json": JSON.stringify(studio) }, rs);
  expect(d).toEqual([{ where: "Studio light", name: "--only-in-studio", app: undefined, web: "#fff", used: false }]);
});
