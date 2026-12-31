# `/realtime` and the content API (what `src/live.rs` speaks)

Read from decocms/chat `main` (Dec 3, 2026): `docs/content-rpc.md` (the spec), `shared/contentRpc.ts` (methods and
params), `shared/person.ts` (the `/realtime` events), `src/contentRpc.ts` and `src/book.ts` (`roomState`, `roomHere`,
`httpCommand`, `dataflowBroadcast`), and the web's client: `web/features/ws-me-dataflow/dataflow.ts`
(`createHttpRoomConnection`, `createDataflowHub`), `shared/replica/sync.ts` (`readByIds`, `messageEvents`),
`web/features/home/connection.ts`. The room socket (`/ws/<room>`, `?peek=1`, `?call=1`) and `/ws-me` are deprecated
(chat #764, #799) and go away (chat #794): the desktop opens neither (a test in live.rs fails if code builds one, and
person.rs `socket` refuses any path but `/realtime`).

## Auth

The person's OAuth token (scope `person`, decocms/chat#656) as `Authorization: Bearer …` on `/realtime`'s upgrade and
on every `POST /api/rpc` / `/api/*` call: `identify()` takes it like the session cookie. A 401 renews the token once
(person.rs `Store`) and the call goes again. Calls carry `x-deco-chat-client: desktop`. On a local Worker with
`DEV_EMAIL` (loopback only) a request with no person identity is `DEV_EMAIL`. A WebSocket upgrade with an `Origin` of
another site is refused (403); the desktop sends none.

## `GET /realtime[?since=<seq>]` (the person's one socket)

JSON-RPC 2.0 notifications only (`method` = the event's `t`, `params` = its fields; shared/person.ts):

| event | params | the desktop |
|---|---|---|
| `room` | `book, ids, kind (new/edit/delete/state), what?, seq?` | for the open room or a warm one: `new`/`edit`/`delete` → `messages.getMany {room, ids}` once per room for each batch of frames (a replay after `?since=` is one read, not one per notice; ≤100 ids a call), each message applied as it is now (`Wire::upsert`: every field replaced; one not here is added only for `new`), its `acks` as `ackRows`; `state` → nothing when a live event of kind `what` came first (`View::pending`), else `room.get` again 500 ms later (once for a burst). Other rooms: ignored (the rail comes from `me`). |
| `live` | `book, event` | the room event as the room socket sent it (typing, `delta`, `online`, `receipts`, `acks`, threads, doc, members…), applied to that room. Only while the room is `here` (open or peek). Not logged, no seq. |
| `seq` | `seq` | first event of a socket opened without `since`: where the log is (kept unless ours is older) |
| `resync` | `seq` | the log no longer has our gap: every shown room is read again |
| `me` | `book?, msg?` | refetch `/api/me` (at most every 300 ms) |
| `agents` | `book` | People refetches `GET /api/books/<id>/agents` ("*" = all) |
| `alert` | `book, thread?, msg?` | notify.rs (banner or chime) |
| `presence` | `people [{email, online}], all?: 1` | the DM rows' dots (`live::presence`, emails lowercased); `all` replaces what was known |
| `ring` | `book, from?, until?, name?, avatar?` | a DM's call ringing you (call/mod.rs `ring_notice`; no `from` = that room stopped ringing): call_ui.rs's card, chime and banner, gated on `flags.calls` |
| `focus`, `wake`, `desired` | | ignored |

A notice whose `seq` is not newer than ours is a repeat and dropped. The socket reconnects with `?since=<seq>` (the
Person replays its log, newest 200, before anything else). Live events are not logged, so every (re)connect also reads
the shown rooms again, and `/api/me`.

## `POST /api/rpc` (the content API)

One JSON-RPC call per request (`{"jsonrpc":"2.0","id":1,"method","params"}`), params by name. Errors: `-32000` the room
refused a command (shown as "sala: <reason>"), `-32001` not a member (said at once), others as the spec's table;
HTTP 413 (body over 64 KB) and 429 (rate limit) are said as the server's answer, not as "sem conexão". HTTP
404 = no content API (the core's kill switch `DATAFLOW_WSME=off`, or an older server): the room is not read and is
retried with backoff (no fallback to the old routes). Body ≤ 64 KB (HTTP 413): a doc longer than that can't be saved
from the desktop (as on the web's plain-text path). 600 calls a minute per person (429).

| method | when | params |
|---|---|---|
| `room.get` | a room opened (a warm one too: its copy draws meanwhile), a `state` notice with no live event, a resync, a reconnect, a failed read (backoff 1 s doubling to 30 s) | `room, thread` (the thread on screen; no `resume`: the whole state) |
| `room.here` | every 30 s per shown room while online (`here: true`, + `peek: true` for a warm room); `here: false` when the room is left (then it turns into a peek) or a warm room is dropped; at once for every shown room when the window is seen again or stops being seen (focused and not minimized: `Live::visible`) | `room, thread, here, peek?, reads?, visible?` (only `false`, while the window is not seen) |
| `room.command` | every command (`Live::send`, `thread.open`, `older`, `doc.get`; person.rs `command`: pins, posts and writes without the live thread, the room apps' bridge, `files.get`) | `room, command` |
| `messages.getMany` | a `room` notice with ids for a shown room | `room, ids` |

Not used: `messages.get`, `messages.list` (paging is the `older` command, as the web's), `events.since` (the socket's
`?since=` covers a drop; the web also asks it when a tab comes back), `call.get` (the desktop has no calls; the rail's
call badge is `/api/me` `in_call`).

`room.here` is per person and room on the server, across apps: the open room counts you online, reads what arrives in
its thread for you, and its first beat marks it read (`members.opened_at`, read cursor = newest id). A peek gets the
live events and is not online, reads nothing, and never replaces a non-peek here (yours in a browser tab). Taking a
warm room sends `here: false, peek: true` first, so the open that follows is an open (it marks the room read).
With `visible: false` (the window unfocused or minimized; decocms/chat#1502, Gimenes df22340d msg 3748) you stay online
but the room reads nothing for you (no read point, no thread read, the `u` wait comes); the beat with the window seen
again counts as an open (the room is read then), and the unread line (unread.rs `visibility`) shows what came meanwhile.
`room.get` on your DM the first time makes it (`openDm`).

## The room state

`room.get`'s result: the room's `state` event (shared/room.ts `RoomSnapshotSchema`, `{t: "state", …}`). Fields used here:

| field | what |
|---|---|
| `me` | who you are |
| `book.title` | room title |
| `messages` | `{id, thread, author, ts (ms), text, kind ("agent"), via (the agent's exact name: "claude-2", "Claude Opus 5.5"), tag ("done" = delivered, "fire", "reminder"…), reply_to, choices (JSON string), card (JSON string), files, reactions {emoji: [emails]}}` |
| `origins` | messages epics came from, your open requests, ones with a live ack (text cut at a limit); not part of paging |
| `epics` | `{id, title, tasks [{id, title, done, status, owner}], archived, owner, from_msg}` |
| `doc`, `docs` | the room's doc; the open epic's doc (`docs[epic]`) |
| `members`, `names`, `avatars`, `pending`, `invited`, `declined` | emails (invites: People's Convidados); email → name; email → picture version (photo at `/api/avatar/<email>?v=<version>`, PNG/JPEG/WebP) |
| `online` | emails with the room open now |
| `receipts` | agents' read cursors: `{agent, email, who, read, delivered, ts}` (14 days, ≤20), and people's room-wide point (`person: true`, agent `p:<email>`, for apps that do not read `seen`) |
| `seen` | optional (decocms/chat#1627): what each person looked at, per thread: `{email, thread, read, ts?}` (`thread` is `"main"` for the main; 14 days, ≤50 per thread). Absent (an older server): the `p:` rows are used |
| `acks` | agents on messages: `{msg_id, agent, email, who, status: doing/done/idle/blocked/dismissed, ts, note}` |
| `counts`, `full` | real message count per thread; threads sent whole |
| `reminders`, `decisions` | the Lembretes and Decisões panes (src/board.rs) |
| `pins`, `files`, `polls`, `suggestions`, `briefs`, `requests` | (not drawn by the desktop yet) |

Room events (shared/events.ts, each `{t, …fields}`: a `live` event's `event`, a command's answer, or built from a
message read by id) and what the desktop does with them:

| event | params | applied as |
|---|---|---|
| `msg`, `msgEdit`, `reactions`, `moved`, `closed`, `msgCard` | | never live: a message comes by id (`room` notice → `messages.getMany`) and lands whole (`Wire::upsert`); the server's other copies of these (a command's answer) are applied as below |
| `moved` | `id, thread` | message moved to a thread |
| `msgCard` | `id, card` | card replaced |
| `closed` | `id, choices` | choices closed |
| `delta` | `id, text` | text replaced (a streaming line, live) |
| `msgEdit` | `id, text, edited?, deleted?` | edited ("(editada)") or deleted ("Mensagem apagada", no text/files/card) |
| `reactions` | `id, reactions` | the message's whole map |
| `epics` / `epicsPatch` | `epics` / `changed, order` | epics replaced / patched in that order |
| `doc` | `text, epic?` or `epic, stale: true` | doc set; stale → `doc.get {epic}` |
| `meta` | `title?, folder?, summary?` | title |
| `members` | `members, names?, avatars?, …` | names, avatars |
| `online` | `online` | presence |
| `receipts` | `receipts, seen?` | `receipts` replaced (pushed ≤ every 2 s); `seen` replaced when the event has it, else the room's is kept (as the web's `reduce.ts`) |
| `acks` / `ackRows` | `acks` | replaced / merged by (msg_id, agent) |
| `older` | `thread, messages, more` | page merged; `more: false` → thread complete |
| `pins` | `pins` | replaced |
| `decisions` / `reminders` | `decisions` / `reminders` | replaced (the Decisões and Lembretes panes) |
| `docVersions` / `docVersion` | `epic, versions` / `id, epic, text, by, ts` | kept (the doc bar's versions; an old one) |
| `typing`, `files`, `fileAdd`, `openSide`, `openApp`, `openDoc`, `poll`, `suggestions`, `requests`, `briefs`, `docNotes`, `conns`, `error`, `blocked` | | ignored for now |

Commands (`room.command {room, command: {t, …}}`): `thread.open {thread}` (the server makes it `room.here` on that
thread: read for you), `older {thread, before?}` (100 messages of a thread before an id; none = its newest; its answer's
events are `ackRows` for that page and `older`), `doc.get {epic}`, and the writes (`Live::send`: the answer is
`Out::Done` or an error, `-32000` = refused with the room's reason; the change comes back as room events). The doc side (src/doc_edit.rs, board.rs):
`doc {text, epic}` (the server does not echo it to the sender: `doc.get` after it reads back what it kept),
`doc.versions {epic}`, `doc.version {id}`, `decision.del {id}`, `reminder.enable {id, on}`, `reminder.delete {id}`.
The room writes (src/actions.rs): `msg {thread, text, files?, reply_to?, client_id}`,
`react {id, emoji}` (toggles yours), `msg.edit {id, text}`, `msg.delete {id}`, `epic {title, from, id}` (a thread from a
message, its 8-hex id picked here), `task.toggle {id}`, `task.add {epic, title}`, `task.rename {id, title}`,
`task.assign {id, owner}`, `epic.status {id, status}`, `vote {id, opt}`, `poll.close {id}`. An answer to a choice, card
button or permission ask is a `msg` with `reply_to` the question. State `polls` and the `poll` event feed the poll cards.
Others the server takes: `ack.dismiss`, `epic.*` (rename, del, order, pin), `title`, `pin.*`, `poll.create`,
`files.get`, `brief.*`, `suggestion`, `msg.history`.

Messages also carry `agent_name` (the agent's @name here, "claude-2"; shown as "claude-2 de Ana") and `agent_kind`
(its mark); receipts and acks carry `name`/`kind`. The faces under a thread's messages (src/live_ui.rs
`footer_receipts`, as the web's `footerReceipts`) are every agent's receipt plus each person's `seen` for the thread on
screen (a face with no agent mark; your own is not drawn). Only on a server without `seen` do the person receipts
(`person: true`, agent `p:<email>`, one point for the whole room) stand for people. ✓✓ needs a person who read the
message (`Footer::person_read`); an agent alone gives ✓ and is still listed in "Visto por" (Agents). State `unread` = threads with a line you haven't seen
(bold rows); a new `msg` not by you (not quiet, not for someone else) adds its thread; `thread.open {thread}` tells the
server which thread is on screen (it reads it for you) — the desktop sends it, plus `doc.get` for an epic's doc,
whenever the view changes; `room.here`'s beat and `room.get` carry the thread from then on.

## `GET /api/me` (the rail)

`books: [{id, title, position, created_at, updated_at, dm, last_human_id, last_agent_id, read_id, …}]`. Rail order:
`position`, then `created_at`, DMs left out. Unread as the web's `unread()`: `last_human_id > max(read_id, seen)` →
"human" (a red pill with about `max(last_human_id, last_agent_id) − max(read_id, seen)`), else `last_agent_id > …` →
"agent" (a red dot). `seen` = the newest id the app saw while the room was open.

## Threads and reconnect

One live thread reads `/realtime` (30 ms read timeout, a ping every 25 s) and does the reads in order (`room.get`,
`messages.getMany`, `/api/me`, `/api/inbox`): a read that started later lands later, and a room's notices wait for its
first read. Two more threads send, each in order (the web's chain): `room.command` (its answer's events go into its room; only
a command the UI sent says it failed) and `room.here` (a slow beat never holds up a post, nor a slow post the beats). `/realtime` reconnects with backoff 1 s doubling to 30 s, reset by any frame; failing,
the foot says "Offline" (no error banner) and the app runs on its cache; the room's `connected` (the foot's dot) =
read and `/realtime` up. A room read failing 3 times in a row says "ao vivo: … (tentando de novo)" once (not while
offline). An expired session stops every connect, read and beat until a login (`Person::logins` moves: everything
connects and reads again at once).

## Warm rooms

The rooms you left last (and at launch the switcher's most recent), 3 at most: read with `room.get` after the open
room's first state (at most 3 s later), kept current by `room.here {peek: true}` (their live events) and their `room`
notices. Leaving a room keeps its state as a warm room (no read); opening a warm room draws it at once and reads it again
(what only came live while it was warm: acks, receipts, who is online).
