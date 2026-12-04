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
  },
  // the composer's round send button, off while the field is empty (a probe target: `hits`)
  { name: "composer.send", web: "[data-composer-send]", desk: "composer_send" },
  // the placeholder "Mensagem…", its ink (the field: the web's textarea, the desktop's TextEdit, a probe hit)
  {
    name: "composer.placeholder", web: "[data-composer-field] textarea", desk: "composer", ...TEXT,
    known: "the field's text is 14 px on the desktop (Rafael's rule, composer.rs) against the web's 15",
  },
  // the composer's + (the menu: attach, mention, poll) and its emoji button
  { name: "composer.plus", web: "[data-composer-more]", desk: "composer_more" },
  { name: "composer.emoji", web: "[data-composer-emoji]", desk: "emoji_button" },
  // the main thread's quiet title in the room's bar (RoomBarTitle, 14/500 muted)
  { name: "thread.title", web: "[data-thread-title]", ...TEXT },
  // the room's bar, right: Doc, Pessoas, ⋮
  { name: "header.doc", web: "[data-room-pane-button=doc]", desk: "doc_toggle" },
  { name: "header.people", web: "[data-room-pane-button=people]", desk: "people_button" },
  { name: "header.more", web: "[data-desktop-more]", desk: "more" },
  // the rail: the open room's tile, then the bottom four (company rooms, search, guide, new room)
  { name: "rail.room", web: "[data-rail-item]", desk: "rail_room_Sala de paridade" },
  { name: "rail.company", web: "[data-company-rooms-button]", desk: "rail_company" },
  { name: "rail.search", web: "[data-app-navigation] [aria-label=Buscar]", desk: "rail_search" },
  { name: "rail.guide", web: "[data-app-navigation] [aria-label='Guia do deco.chat']", desk: "rail_guide" },
  { name: "rail.new", web: "[data-app-navigation] [aria-label='Nova sala']", desk: "rail_new" },
  // the room's name in the sidebar's head (14/500) and your email at its foot (14/500), each its ink
  { name: "sidebar.title", web: "[data-room-home] h2", webBox: "text", ...TEXT },
  { name: "account.name", web: "[data-account-row] span.truncate.font-medium", webBox: "text", ...TEXT },
  // ---- surfaces ----
  // the sidebar's head: the room's marble, its name, share (data-room-home)
  // the desktop's share (copies the room's link, 52e34cd) has no web twin: masked
  { name: "sidebar.home", web: "[data-room-home]", mask: { web: ["h2"], desk: ["sidebar.share", "sidebar.title"] } },
  // you, at the sidebar's foot: photo, email, status
  {
    name: "account.row", web: "[data-account-row]", desk: "account_row",
    mask: { web: ["span.truncate.font-medium"], desk: ["account.name"] },
  },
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
  // its text is masked: the field's text is 14 px on the desktop (Rafael's rule) against the web's 15, composer.placeholder
  { name: "composer", web: "[data-composer-field]", desk: "composer.field", mask: { web: ["textarea"], desk: ["composer"] } },
  // the newest message, a person's with its header: the photo, the time (data) and the text (the text atoms) masked
  {
    name: "message.row",
    web: "article[data-chat-message]",
    mask: { web: ["time", "[data-avatar]", "[data-rich-content]"], desk: ["message.time", "message.avatar", "message.text"] },
  },
];
