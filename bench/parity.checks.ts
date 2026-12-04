// The pixel parity checks (bench/parity.ts): one per region that must look the same on the web and the desktop.
//
// A check names a region. On the web it is a CSS selector's box (the last visible match); on the desktop the rect the
// UI marks with `parity::mark(ui, "<name>", rect)` (src/parity.rs) — or any probe target in `hits`. Both are captured
// at the same window size, theme and data, scaled to the same pixels per point, cropped to the region and compared.
//
// To add one: mark the rect on the desktop where it is drawn, add an entry here with the web's selector, and run
// `bun bench/parity.ts --only <name>`. Mask what differs by nature (times, photos, a caret, live counts, scrollbars).
import type { Page } from "playwright";
import { join } from "node:path";
import { say, type seeder } from "./ref";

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
  /** A room of its own (a key of ROOMS) instead of the shared one: for a surface the shared room doesn't show. */
  room?: string;
};

/** What a room's seed gets: the bench's seeder (bench/ref.ts) on its new room, an agent token, the web export. */
export type RoomSeed = ReturnType<typeof seeder> & { room: string; base: string; token: string; webDir: string };

/** The embed's page presses its own button (decoChat.send): the web asks under the embed. */
async function ask(page: Page) {
  await page.frameLocator("[data-chat-embed] iframe").locator("#ok").click();
  await page.locator("[data-chat-embed] [role=group]").waitFor({ timeout: 10000 });
}

/** Rooms of their own, seeded once each (kept in bench/out/parity-seed.json while the Worker keeps them). */
export const ROOMS: Record<string, { title: string; seed(s: RoomSeed): Promise<void> }> = {
  // an agent's embed (a short page: header, frame, "Abrir em tela cheia ↗") under ana's line
  embeds: {
    title: "Sala de paridade: embeds",
    async seed(s) {
      // an agent posts with html only once it is on (decocms/chat scripts/test-mcp.ts switchOn)
      const { switchOn } = await import(join(s.webDir, "scripts/test-mcp.ts"));
      const http = {
        get: async (p: string) => (await fetch(s.base + p, { headers: { origin: s.base } })).json(),
        post: async (p: string, data: unknown) =>
          void (await fetch(s.base + p, { method: "POST", headers: { origin: s.base, "content-type": "application/json" }, body: JSON.stringify(data) })),
      };
      await switchOn(s.room, () => s.agent(s.token, "open_doc", { room_id: s.room }), http);
      await s.commands(s.room, [say("main", "Manda o relatório da semana?")]);
      const page = `<!doctype html><html><body style="font:14px system-ui;margin:0;padding:16px">
<h3 style="margin:0 0 12px;font-size:16px">Vendas da semana</h3><p style="margin:4px 0">Seg 12 · Ter 18 · Qua 9</p>
<button id="ok" onclick="decoChat.send('Aprovado o relatório da semana')">Aprovar relatório</button></body></html>`;
      await s.agent(s.token, "post", { room_id: s.room, text: "Relatório da semana:", html: page });
    },
  },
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
  // a message's embed (Embed.svelte data-chat-embed), its own room: the header, the frame (the page itself masked:
  // WebKit and Chromium draw it), "Abrir em tela cheia ↗", and the block's height and spacing
  {
    name: "embed", web: "[data-chat-embed]", room: "embeds",
    mask: { web: ["iframe", "header b", "header button", ":scope > a"], desk: ["embed.page", "embed.name", "embed_open", "embed.full"] },
    known: "the block is 15 pt narrower: the chat column, as the composer and message.row",
  },
  // its Abrir (a ghost button, 32 tall) and the name's and link's text
  { name: "embed.open", web: "[data-chat-embed] header button", desk: "embed_open", room: "embeds" },
  // the page asked to post (its button pressed): the card under the link, "Este app quer postar, como você:", the
  // text in quotes, Permitir / Cancelar (desktop: DECO_PROBE=embed_ask presses it and waits for the card)
  ...[
    // its buttons' labels land up to half a pixel apart (a button 83.3 wide on the web, 84 here): text's 1 px shift
    {
      name: "embed.question", web: "[data-chat-embed] [role=group]", mask: { web: ["p", "q"], desk: ["embed.ask", "embed.quote"] }, shift: 1,
      known: "the card is 15 pt narrower: the chat column, as the composer and message.row",
    },
    { name: "embed.ask", web: "[data-chat-embed] [role=group] p", ...TEXT },
    { name: "embed.quote", web: "[data-chat-embed] [role=group] q", ...TEXT },
    { name: "embed.allow", web: "[data-chat-embed] [role=group] button:first-child", desk: "embed_allow", shift: 1 },
    { name: "embed.cancel", web: "[data-chat-embed] [role=group] button:last-child", desk: "embed_cancel", shift: 1 },
  ].map((c) => ({ ...c, room: "embeds", webState: ask, deskEnv: { DECO_PROBE: "embed_ask" } })),
  { name: "embed.name", web: "[data-chat-embed] header b", room: "embeds", ...TEXT },
  { name: "embed.full", web: "[data-chat-embed] > a", room: "embeds", ...TEXT },
];
