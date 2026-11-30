# The room socket (what `src/live.rs` speaks)

Read from decocms/chat `main` (the bench's reference export, `bench/out/web-ref`; an older checkout lacks `msgEdit`,
`agent_name`, person receipts and `unread`): `src/index.ts` (routes), `src/book.ts` (the room's Durable Object: `fetch` sends the state,
`webSocketMessage`/`runCommand` take commands, `broadcast` pushes events), `shared/jsonRpc.ts`, `shared/events.ts`,
`shared/room.ts`, `shared/person.ts`, and the web's `web/app/roomStore.ts` (how it applies each event),
`web/features/chat/model.ts` (footers, workers), `web/features/home/model.ts` (unread).

## Auth

The person's OAuth token (scope `person`, decocms/chat#656) as `Authorization: Bearer …` on the upgrade and on `/api/*`:
`identify()` takes it like the session cookie. An agent token (scope `rooms`) is never the person there. On a local
Worker with `DEV_EMAIL` (loopback only) a request with no person identity is `DEV_EMAIL`. A WebSocket upgrade with an
`Origin` of another site is refused (403); the desktop sends none.

## Framing

JSON-RPC 2.0 text frames. A command is `{"jsonrpc":"2.0","method":<t>,"params":{…}}`, with an `id` when it wants an
answer (`{"id","result":null}` or `{"id","error":{"code","message"}}`, -32000 = refused). Every event the server pushes
is a notification: `method` = the event's `t`, `params` = its fields.

## `GET /ws/<room>?t=<thread>[&rc=<code>]`

`t`: the thread the app opens on (`main` or an epic id); it gets its 60 newest messages, every other open thread its 5
newest. `rc`: the close code of the socket this one replaces (the server logs reconnects by it). Not a member: 403.
Opening marks the room read for you (`members.opened_at`, read cursor = newest id).

First frame: `state` (shared/room.ts `RoomSnapshotSchema`). Fields used here:

| field | what |
|---|---|
| `me` | who the socket is |
| `book.title` | room title |
| `messages` | `{id, thread, author, ts (ms), text, kind ("agent"), via (the agent's exact name: "claude-2", "Claude Opus 5.5"), tag ("done" = delivered, "fire", "reminder"…), reply_to, choices (JSON string), card (JSON string), files, reactions {emoji: [emails]}}` |
| `origins` | messages epics came from, your open requests, ones with a live ack (text cut at a limit); not part of paging |
| `epics` | `{id, title, tasks [{id, title, done, status, owner}], archived, owner, from_msg}` |
| `doc`, `docs` | the room's doc; the open epic's doc (`docs[epic]`) |
| `members`, `names`, `avatars`, `pending`, `invited`, `declined` | emails (invites: People's Convidados); email → name; email → picture version (photo at `/api/avatar/<email>?v=<version>`, PNG/JPEG/WebP) |
| `online` | emails with the room open now |
| `receipts` | agents' read cursors: `{agent, email, who, read, delivered, ts}` (14 days, ≤20) |
| `acks` | agents on messages: `{msg_id, agent, email, who, status: doing/done/idle/blocked/dismissed, ts, note}` |
| `counts`, `full` | real message count per thread; threads sent whole |
| `reminders`, `decisions` | the Lembretes and Decisões panes (src/board.rs) |
| `pins`, `files`, `polls`, `suggestions`, `briefs`, `requests` | (not drawn by the desktop yet) |

Events (shared/events.ts) and what the desktop does with them:

| event | params | applied as |
|---|---|---|
| `msg` | `m` (a message) | appended (dedup by id) |
| `moved` | `id, thread` | message moved to a thread |
| `msgCard` | `id, card` | card replaced |
| `closed` | `id, choices` | choices closed |
| `delta` | `id, text` | text replaced (not sent by the server today) |
| `msgEdit` | `id, text, edited?, deleted?` | edited ("(editada)") or deleted ("Mensagem apagada", no text/files/card) |
| `reactions` | `id, reactions` | the message's whole map |
| `epics` / `epicsPatch` | `epics` / `changed, order` | epics replaced / patched in that order |
| `doc` | `text, epic?` or `epic, stale: true` | doc set; stale → `doc.get {epic}` |
| `meta` | `title?, folder?, summary?` | title |
| `members` | `members, names?, avatars?, …` | names, avatars |
| `online` | `online` | presence |
| `receipts` | `receipts` | replaced (pushed ≤ every 2 s) |
| `acks` / `ackRows` | `acks` | replaced / merged by (msg_id, agent) |
| `older` | `thread, messages, more` | page merged; `more: false` → thread complete |
| `pins` | `pins` | replaced |
| `decisions` / `reminders` | `decisions` / `reminders` | replaced (the Decisões and Lembretes panes) |
| `docVersions` / `docVersion` | `epic, versions` / `id, epic, text, by, ts` | kept (the doc bar's versions; an old one) |
| `typing`, `files`, `fileAdd`, `openSide`, `openApp`, `openDoc`, `poll`, `suggestions`, `requests`, `briefs`, `docNotes`, `conns`, `error`, `blocked` | | ignored for now |

Commands used: `thread.open {thread}`, `older {thread, before?}` (100 messages of a thread before an id; none = its newest; answers with
`ackRows` for that page and `older`), `doc.get {epic}`, and the writes (`Live::send`, each with an id `c-<n>`; the
answer is `Out::Done` or an error, the change comes back as events). The doc side (src/doc_edit.rs, board.rs):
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
(its mark); receipts and acks carry `name`/`kind`, and person receipts (`person: true`, agent `p:<email>`) are people's
read points (a face with no agent mark; your own is not drawn). State `unread` = threads with a line you haven't seen
(bold rows); a new `msg` not by you (not quiet, not for someone else) adds its thread; `thread.open {thread}` tells the
server which thread is on screen (it reads it for you) — the desktop sends it, plus `doc.get` for an epic's doc,
whenever the view changes and after every reconnect.

## `GET /ws-me` (the person's channel)

Notifications only (shared/person.ts): `me {book?, msg?}` = something in `/api/me` changed, refetch it once (the
desktop: at most every 300 ms); `presence {people: [{email, online}], all?}` = which DM contacts have the app open;
`alert {book}` (chime), `agents {book}` (that room's agents changed, "*" = all: People refetches `GET /api/books/<id>/agents`),
`focus`, `launch`. On (re)connect the desktop refetches `/api/me`.

## `GET /api/me` (the rail)

`books: [{id, title, position, created_at, updated_at, dm, last_human_id, last_agent_id, read_id, …}]`. Rail order:
`position`, then `created_at`, DMs left out. Unread as the web's `unread()`: `last_human_id > max(read_id, seen)` →
"human" (a red pill with about `max(last_human_id, last_agent_id) − max(read_id, seen)`), else `last_agent_id > …` →
"agent" (a red dot). `seen` = the newest id the app saw while the room was open.

## Reconnect

Each socket on its own: backoff 1 s doubling to 30 s, reset by any frame; `rc` = the last close code (1006 when the
socket just died). The UI says "ao vivo: … (tentando de novo)" once, on the 3rd failure in a row; the foot's dot turns
grey while the room socket is down. A ping every 25 s.
