// The home's Inbox, as the web computes it: runs a decocms/chat checkout's own homeInboxLists / homeInboxWho /
// homeInboxSaid (web/features/application/homeInboxLists.ts) on each case of bench/inbox.json (synthetic data, no
// account) and writes what it gives back into the case's `web`. src/inbox.rs's tests compare the port against it.
//
//   DECO_BENCH_WEB=<decocms/chat checkout> bun bench/inbox-ref.ts      (no node_modules needed)
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const WEB = process.env.DECO_BENCH_WEB ?? join(process.env.HOME ?? "", "Projects/chat");
const lib = await import(join(WEB, "web/features/application/homeInboxLists.ts"));
// The web dropped inboxCount (its Inbox row now reads needsYou); the desktop's tray still counts as it did (src/inbox.rs
// inbox_count): one per thread for m/r/t/e, one per wait for the rest, kept here when the checkout no longer has it.
const waitsModel = await import(join(WEB, "web/features/waits/model.ts"));
const inboxCount: (waits: any[]) => number =
  waitsModel.inboxCount ??
  ((waits) => new Set(waits.map((w) => (/^[mrte]/.test(w.ref) ? `${w.book_id}/${w.thread}` : `${w.book_id}/${w.ref}`))).size);
const { inboxAsks, roomInboxModel } = await import(join(WEB, "web/features/application/roomInboxModel.ts"));
const { createApplicationCopy } = await import(join(WEB, "web/features/application/copy.ts"));
const t = createApplicationCopy("pt");
const file = join(ROOT, "bench/inbox.json");
const fixture = JSON.parse(readFileSync(file, "utf8"));
for (const c of fixture.cases) {
  const lists = lib.homeInboxLists({ data: c.inbox, hidden: c.hidden ?? [], me: c.me, lang: "pt", t });
  const row = (card: any) => ({
    key: card.key, kind: card.kind, room: card.room, where: card.where, author: card.author, text: card.text, about: card.about,
    ts: card.ts, who: lib.homeInboxWho(card, c.me, t), said: lib.homeInboxSaid(card), choices: card.choices?.options ?? null,
    count: card.count ?? 1, folded: (card.folded ?? []).map((f: any) => f.key),
    cleared: (() => { const c = lib.homeInboxCleared([card]); return [...c.waits.map((w: any) => `${w.book_id}/${w.ref}`), ...c.mentions.map((m: any) => `${m.book_id}/d${m.msg_id}`)]; })(),
  });
  const asks = inboxAsks(roomInboxModel(c.inbox, "", true, c.hidden ?? []).messages, c.hidden ?? []).map((w: any) => `${w.book_id}/${w.ref}`);
  c.web = { foryou: lists.foryou.map(row), mentions: lists.mentions.map(row), tasks: lists.tasks.map(row), count: inboxCount(c.inbox.waits ?? []), asks };
  console.log(`${c.name}: Pra você ${lists.foryou.length}, Menções ${lists.mentions.length}, Tarefas ${lists.tasks.length}`);
}
writeFileSync(file, JSON.stringify(fixture, null, 1) + "\n");
