// The pixel parity checks (bench/parity.ts): one per region that must look the same on the web and the desktop.
//
// A check names a region. On the web it is a CSS selector's box (the last visible match); on the desktop the rect the
// UI marks with `parity::mark(ui, "<name>", rect)` (src/parity.rs) — or any probe target in `hits`. Both are captured
// at the same window size, theme and data, scaled to the same pixels per point, cropped to the region and compared.
//
// To add one: mark the rect on the desktop where it is drawn, add an entry here with the web's selector, and run
// `bun bench/parity.ts --only <name>`. Mask what differs by nature (times, photos, a caret, live counts, scrollbars).
import type { Page } from "playwright";

export type ParityCheck = {
  /** The region's name: the desktop's mark, and the folder of its pictures. */
  name: string;
  /** The web's region: a CSS selector, the last visible match. */
  web: string;
  /** "box" (default): the element's box; "text": the box of its text (its lines), for text whose block is wider. */
  webBox?: "box" | "text";
  /** The desktop's region: a `parity::mark` name or a probe hit (defaults to `name`). */
  desk?: string;
  /** Painted out on both pictures, with the same colour, before the compare: web selectors (every match inside the
   *  region) and desktop marks. Each side's boxes go on both pictures. */
  mask?: { web?: string[]; desk?: string[] };
  /** Width and height may differ by this many points (default 2). */
  sizeTol?: number;
  /** The share of differing pixels that still passes, in % (default 3). */
  maxMismatch?: number;
  /** pixelmatch's colour threshold, 0..1 (default 0.1). */
  threshold?: number;
  /** A pixel also matches a pixel this many px away (default 0; 1 for text, whose glyphs land a subpixel apart in egui
   *  and Chromium). */
  shift?: number;
  /** Trim both crops to their ink (what differs from the background) and size-check that: for text, whose box each
   *  renderer draws differently (line height, the text's box), while its glyphs are what you see. */
  ink?: boolean;
  /** A Gaussian blur (px) on both pictures before the compare (default 1: egui and Chromium raster the same glyph
   *  differently, hinting and weight at 1×; a 1 px blur leaves a moved edge, a wrong colour or a missing element). */
  blur?: number;
  /** A gap already known and written down: reported (⚠️) but not failing the run. Drop it once the check passes. */
  known?: string;
  /** Brings the web page to the state (after it loaded the room); the desktop's env for the same state. */
  webState?: (page: Page) => Promise<void>;
  /** The seeded room it is in: the parity room (default), or "waits" (a thread with ana's task in review: a t wait). */
  room?: "waits";
  deskEnv?: Record<string, string>;
};

// Text: each renderer rasters and advances glyphs its own way (egui lays a line ~1 % longer than Chromium), so a
// text-bearing surface masks its text and a text atom checks it (ink box, 1 px shift, up to 5 %).
const TEXT = { ink: true, shift: 1, maxMismatch: 5 } as const;

export const CHECKS: ParityCheck[] = [
  // ---- atoms: sized by their content, so the window's layout around them does not move them ----
  // the newest message's author name (14 px semibold) and its text (14 px), each its ink
  { name: "message.author", web: "article[data-chat-message] [data-message-author]", ...TEXT },
  {
    name: "message.text", web: "article[data-chat-message] [data-rich-content]", ...TEXT,
    known: "the desktop's line is 3–4 pt (~1 %) longer than Chromium's for the same 52 characters at 14 px: egui's glyph advances",
  },
  // the composer's round send button, off while the field is empty (a probe target: `hits`)
  { name: "composer.send", web: "[data-composer-send]", desk: "composer_send" },
  // the composer's + (the menu: attach, mention, poll) and its emoji button
  { name: "composer.plus", web: "[data-composer-more]", desk: "composer_more" },
  { name: "composer.emoji", web: "[data-composer-emoji]", desk: "emoji_button" },
  // ---- surfaces ----
  // the sidebar's filter chips (InboxList.svelte role=tablist) next to 🔍
  {
    name: "sidebar.chips", web: "[data-sidebar-inbox] [role=tablist]",
    known: "the desktop's chip labels are 13 px (Rafael's call, #70) against the web's 11 px: chips 30 tall and wider",
  },
  // a thread's row in the sidebar (InboxRow), the last one listed (the oldest: the seed's thread with no messages): its
  // box, padding, the face's place and the progress bar; the face, the time and both lines' text masked (the text atom)
  {
    name: "sidebar.row", web: "[data-inbox-row]",
    mask: {
      web: [":scope > span:first-child", "[data-inbox-title-line]", "[data-inbox-preview-line]"],
      desk: ["sidebar.row.face", "sidebar.row.title", "sidebar.row.time", "sidebar.row.preview"],
    },
    known: "rows are 14 px text (Rafael's rule, the web's 13/12 read small): 70 pt tall against the web's 68, so the progress bar (the only ink left unmasked) sits 2 pt lower",
  },
  // its title (13 px medium on the web), the ink
  {
    name: "sidebar.row.title", web: "[data-inbox-row] [data-inbox-title-line] > span:first-child", webBox: "text", ...TEXT,
    known: "14 px against the web's 13 px (Rafael's rule)",
  },
  // the composer's field at rest (ChatField data-composer-field): +, placeholder, emoji, mic, send
  {
    name: "composer", web: "[data-composer-field]",
    known: "the field is 11 pt narrower (the chat column starts 4 pt right of the web's and ends 7 pt before it) and 1 pt taller",
  },
  // the newest message, a person's with its header: the photo, the time (data) and the text (the text atoms) masked
  {
    name: "message.row",
    web: "article[data-chat-message]",
    mask: { web: ["time", "[data-avatar]", "[data-rich-content]"], desk: ["message.time", "message.avatar", "message.text"] },
    known: "the row is 15 pt narrower (the chat column, as the composer) and 4 pt taller, its top 4 pt higher",
  },
  // the side panel's card beside the chat, the panel closed (web SidePanelCard; desktop `side_card`, a probe hit): its
  // width, padding, radius, border, 40 pt rows and their 28 pt tinted tiles with 16 pt icons (Valls, msg 3124)
  { name: "side.card", web: "[data-side-panel-card]", desk: "side_card", shift: 1 },
  // ---- the waits bar over the composer (web Composer.svelte data-ask-pill, ComposerAsk; desktop waitbar.rs) ----
  // folded: the pill (icon, title, "Responder"); its text masked, the title its own atom
  {
    name: "waits.pill", web: "[data-ask-pill]", room: "waits",
    // the 12 px icon is the only ink left: it lands half a pixel apart (the web's pill sits on a fractional y)
    shift: 1,
    mask: { web: ["span"], desk: ["waits.pill.title", "waits.pill.more"] },
  },
  { name: "waits.pill.title", web: "[data-ask-pill] > span.truncate", room: "waits", ...TEXT },
  // open: the bar in the composer's place (COMPOSER_BOX): icon box, title, the wait's text, Aprovar / Devolver /
  // Outra coisa…, the keys' hint; its text masked, the title its own atom
  {
    name: "waits.bar", web: "[data-composer-ask] > div", room: "waits",
    known: "11 pt narrower: the chat column, as the composer's (see composer)",
    webState: async (page) => { await page.locator("[data-ask-pill]").click(); await page.locator("[data-ask-wait]").waitFor(); },
    deskEnv: { DECO_WAITBAR: "open" },
    mask: {
      web: ["p", "[data-ask-option] > span", "small"],
      desk: ["waits.bar.title", "waits.bar.text", "waits.bar.hint", "waits.bar.label0", "waits.bar.label1", "waits.bar.label2", "waits.bar.num0", "waits.bar.num1", "waits.bar.num2"],
    },
  },
  {
    name: "waits.bar.title", web: "[data-ask-wait] p[id]", room: "waits", ...TEXT,
    webState: async (page) => { await page.locator("[data-ask-pill]").click(); await page.locator("[data-ask-wait]").waitFor(); },
    deskEnv: { DECO_WAITBAR: "open" },
  },
];
