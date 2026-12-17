// Reads the custom properties (`--x: …`) of the web's tailwind.css: shared by gen-tokens.ts (what the app draws with)
// and web-tokens.ts (what changed on the web since).

export const LIGHT = ":root";
export const DARK = ':root[data-theme="dark"], .dark';
export const THEME = "@theme inline";

/** The declarations of the first top-level block whose selector is exactly `selector` (whitespace-normalized). */
export function block(css: string, selector: string): Map<string, string> {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const want = selector.replace(/\s+/g, " ").trim();
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "{") {
      if (depth === 0) {
        const head = text.slice(start, i).replace(/\s+/g, " ").trim();
        if (head === want) return decls(body(text, i));
      }
      depth++;
    } else if (c === "}") {
      depth--;
      if (depth === 0) start = i + 1;
    } else if (c === ";" && depth === 0) {
      start = i + 1;
    }
  }
  throw new Error(`no block ${selector} in tailwind.css`);
}

/** The text between the `{` at `open` and its matching `}`, nested blocks removed. */
function body(text: string, open: number): string {
  let depth = 0;
  let out = "";
  for (let i = open; i < text.length; i++) {
    const c = text[i];
    if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) return out;
    } else if (depth === 1) out += c;
  }
  throw new Error("unclosed block");
}

function decls(text: string): Map<string, string> {
  const m = new Map<string, string>();
  for (const d of text.split(";")) {
    const i = d.indexOf(":");
    if (i < 0) continue;
    const k = d.slice(0, i).trim();
    if (k.startsWith("--")) m.set(k, d.slice(i + 1).replace(/\s+/g, " ").trim());
  }
  return m;
}
