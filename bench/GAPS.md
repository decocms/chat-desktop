# Gaps: desktop × web (the reference)

Measured with `bench/bench.ts` (how it works: "Parity bench" in `AGENTS.md`). Sources: the bench's side-by-sides
(`bench/out/<label>/<state>.png`), Gui's side-by-side of a real room (web left, desktop right), the web source
(decocms/chat `web/features/*`) and the herdr study (look and speed of a native Rust app Gui likes).
Web parity wins on layout and sizes; herdr's lessons apply where the web says nothing.

Each task is meant for one subagent: do it, run `bun bench/bench.ts --label <task>`, and show that the named
check passes or the named region's score went up, with the side-by-side PNG. Priority = impact ÷ effort.
"Region" means the bench's region of that name (from the web's DOM: `data-app-navigation`, `data-room-sidebar`,
`data-room-header`, `data-room-chat`, `data-room-composer`, `data-room-document`).

## Scores (2026-11-29)

| run | overall | visual | interactions | rail | sidebar | topbar | messages | composer | doc |
|---|---|---|---|---|---|---|---|---|---|
| before (feat/native-apps) | **35** | 46.7 | 22.7 | 32.5 | 33.1 | 42.6 | 52.6 | 16.6 | 49.2 |
| after (this branch) | **69** | 46.5 | 90.9 | 25.7 | 33.2 | 44.7 | 52.6 | 16.6 | 49.2 |
| r1-0 (web in pt-BR, Shift+Enter) | **71** | 46.3 | 95.5 | 25.7 | 32.5 | 44.4 | 52.6 | 15.8 | 48.9 |
| r1-5 (round 1: items 0–5 done) | **82** | 67.9 | 95.7 | 25.7 | 40.8 | 96.9 | 63 | 98.4 | 78.5 |
| r2-final (round 2: items 6–10, 12, 15, 22) | **94** | 87.4 | 100 | 90.4 | 80.3 | 97.4 | 93.9 | 98.4 | 78.5 |
| nav (composer + navigation, 12 new checks, 27 in all) | **94** | 87.3 | 100 | 90.4 | 80.3 | 97.4 | 93.9 | 98.4 | 78.5 |

Composer and navigation (2026-11-30, branch of agent ae5a1166): attachments (+ menu, drop, ⌘V image; upload as the
person, chips, images inline), colour emoji (Twemoji) in the picker, suggestions and reactions, @mentions and `:sho`,
drafts per room/thread, ⌘K, the home (inbox layout of the reference), Nova sala / Nova mensagem, Pessoas, Arquivos +
viewer, Fixados, and item 11 (UI text by `LANG`). The visual states don't show any of it (closed by default), so the
regions stay where round 2 left them; the twelve new checks pass on both sides.
| live (room socket as the person, 21 checks) | **93** | 86.5 | 100 | 76.1 | 79.8 | 97.4 | 93.1 | 98.4 | 78.5 |
| merged (live + composer/navigation, 33 checks; unread_pill inconclusive on the web, as on main) | **93** | 86.5 | 100 | 76.1 | 79.8 | 97.4 | 93.1 | 98.4 | 78.5 |
| doc (doc bar, editing, versions, Decisões, Lembretes; 37 checks) | **95** | 89.6 | 100 | 76.1 | 79.8 | 97.4 | 93.1 | 98.4 | 92.1 |

Doc side (2026-11-30, src/doc_edit.rs, src/board.rs): the doc bar as the web's (title, "Atual (ao vivo) ⌄", ✎, ⤢, ⋯),
headings and lists on the web's metrics (item 13 done: doc 78 → 92). New checks, all passing: `doc_edit_saves` (the
desktop's edit, saved as the person, shows on the web), `doc_versions`, `decisions_panel`, `reminders_panel`.

Round 2 (2026-11-30): messages as the web's (generated faces from boring.ts `beam`, "claude de ana", GMT-3, 24 px
lines, receipts of your own agent, the working banner by the web's 3-minute fallback, reply line, choices, file
chips), the hover toolbar, the sidebar (Mine/Open/Done, thread rows, Fixados, foot card) and the rail (marble tiles).
Narrow (1000 px): the thread bar folds its search to an icon instead of overlapping (topbar 95.7 → 86.2 there: the
web's own bar overlaps at that width). First frame draws the cached inbox/room (1.3 s → 41 ms); UI time per frame
on the real room ~0.24 ms median, so no per-message cache or viewport culling (read_room returns 40 messages).
Live (2026-11-30, src/live.rs, docs/realtime.md since 2026-12-03): with a person session the desktop reads the room over its socket and the
rail over /realtime (then /ws-me) + /api/me. New checks, all passing on the desktop: `live_message` (critical; a message posted after
start arrives without reload), `receipts_drawn`, `acks_drawn`, `presence_drawn`, `older_on_scroll` (60 → 66 messages);
`unread_pill` passes on the desktop but is inconclusive (the web's selector found no badge). The rail lost ~14 points
vs r2-final: the reference now draws waits pills (red "1") and the busy ✻ on tiles from /api/me, which the desktop
doesn't yet (next gap). Before live, not reachable through read_room: other people's and agents' receipts, acks
("is on it", "delivered" lines), presence, real profile pictures, unread state for the rail pills and bold rows.

Round 1 (2026-11-30) did P0 items 0–5 below: the web reference now runs in pt-BR, so text compares like for like.
Item 2 is short of its bar (`epic-light` messages 37.8, wanted 50): what is left there is items 8 and 9.

Per state, visual (before → after): main-light 63.2 → 62.9, main-dark 65.1 → 64.8, epic-light 27.4 → 27.4, epic-dark 29.8 → 29.8, main-nodoc 62.7 → 62.4, epic-narrow 31.9 → 31.9.

The rail lost ~7 points after: it now leaves its top 36 px to the macOS traffic lights, which the browser reference does not have. Expected; not a regression to chase.

## P0: makes it usable (high impact, small or medium effort)

0. **Bug: Shift+Enter sends the message.** `composer()` consumes `Enter` with `Modifiers::NONE`, and egui's
   `consume_key` matches logically (Shift is ignored), so Shift+Enter sends "a" and leaves "b". Consume only when
   `!i.modifiers.shift` (or use `consume_shortcut` with an exact match). Done when: `composer_shift_enter_newline` passes.
1. **Composer as the web's: one line, grows with text.** The web has a rounded single-line field ("Message…",
   min height 56 px, `+` attach on the left, emoji, mic and a round send at the right, `web/features/composer/ComposerForm.svelte`).
   Ours is a 96 px card with 3 rows. Done when: region `composer` ≥ 60 in `main-light`; Enter/Shift+Enter checks stay green.
2. **Thread view: the origin message on top.** The web opens a thread with the message it came from in a card
   ("2 replies · see in the main room ↩"), then a "Today" divider, then the replies. Ours shows the replies only.
   Done when: `epic-light` region `messages` ≥ 50.
3. **Doc pane of a thread: the tasks block.** Web: "Tasks 0/3" header with a progress bar, one row per task with a
   checkbox, title (struck through when done), owner select ("no owner ⌄") and a "new task" field with `+`
   (`web/features/tasks/`). Ours draws no tasks at all in the doc. Read-only first (checkbox drawn, not clickable),
   toggling as a follow-up task. Done when: `epic-light` region `doc` ≥ 60.
4. **Thread header: status, done, doc chip with count.** Web: `← avatar Title  (○ To do ⌄)  ✓ Mark done … [Doc 0/3] [People] ⋮`.
   Ours: ← avatar title. Draw the status chip and "Mark done" (actions can come later), the Doc chip with the
   task count, and People/⋮ as inert buttons. Done when: region `topbar` ≥ 60 in `epic-light`.
5. **Main header: search on the left, Doc/People chips on the right.** Web: "Search in <room>" field with a
   person filter icon at the left; "Doc", "People", "⋮" at the right. Ours: title left, "Buscar" right, an icon
   button. Done when: region `topbar` ≥ 60 in `main-light`.
6. **Sidebar header and tabs.** Web: room icon + name row, then a Mine / Open / Done segmented control, thread
   rows (avatar, title, status circle), "Pinned" section with "Pin a site, repo or app". Ours: room title,
   "Sala principal" row, "Épicos" list with counts. Mine/Open/Done filters can be local (owner = me; archived).
   Done when: region `sidebar` ≥ 60 in `main-light`.
7. **Sidebar footer: you and your agent.** Web: "Your agent · not connected / working" row and the person row
   with presence ("Online"); ours: "Abrir Salas com novidades". Keep ours as a menu item elsewhere.
   Done when: the footer rows match in the side-by-side; `sidebar` score does not go down.
8. **Messages: name line as the web's.** Agents read "ana's claude" in the Claude colour with no "agent" badge;
   times read "22:28 GMT-3"; a "Today" divider opens the day; avatars are the person's (photo or the web's
   generated face, `web/lib/components/avatar*`), not initials circles. Done when: `messages` ≥ 85 in `main-light`.
9. **Working banner and ack lines.** Web shows "<agent> is working on this" as a full-width orange bar above the
   composer, and per message "delivered" / "is on it · now" lines and read faces (Gui's screenshot). Needs the
   fields from `read_room` (`acks`, working state). Done when: drawn in `epic-light` with the seeded agent.
10. **Message hover toolbar.** Web: hovering a message shows a toolbar (react, reply, thread, ⋯;
    `web/features/chat/MessageActions.svelte`). Ours: a tint only. Done when: check `message_hover_toolbar` passes
    (record its rect as hit `msg_toolbar`).

## P1: looks right (medium impact)

11. **Language: follow the web (English here) or the system locale.** Done (nav): `src/i18n.rs`, by `LANG`; dates still pt. Gui's web is in English ("Message…",
    "Mine/Open/Done"); the desktop is hard-coded Portuguese ("Sala principal", "Épicos", "Buscar"). Move strings
    to one table, pick by `LANG`. Done when: the bench's side-by-side shows the same words.
12. **Rail as the web's.** Web: 48 px-wide column of rounded-square room tiles with tint and icon, unread
    pills, and grid/search/+ at the bottom; ours: 68 px with a "d" logo and coloured initials. Keep 68 if the
    macOS traffic lights need it (they sit over the rail now). Done when: region `rail` ≥ 60.
13. **Doc pane header.** Web: "<title>  Current (live) ⌄  ✎ ⤢ ⋯" row; ours: "Doc". Headings in the web are
    larger (H1 ~20 px) with more space. Done when: `doc` ≥ 75 in `main-light`.
14. **Chat and doc as cards on the chrome colour (herdr).** Centre background = sidebar colour; chat and doc
    in frames with radius 10, 1 px border, 8 px margin and gap; drop the full-height strokes. Check that the web
    does the same at desktop width before doing it (the web draws the room as a rounded surface).
15. **Translucent hover and selection, 6–8 px radius (herdr).** `hover` = foreground at ~5% alpha, `selected`
    ~9%, in `theme.rs`, used by `nav_row` and `apply_visuals`.
16. **13 px chrome type (herdr + web).** Sidebar rows, header and buttons at 13 px; messages stay 14; section
    titles 11.5–12 in `muted_fg`; sidebar rows 28 px tall.
17. **Thread card under its message.** Web: "0/3 tasks · 2 replies · now" with the owner's face and `→`; ours
    says "0/3 tarefas · 2 respostas". Matches once 11 lands; check the faces.
18. **Reply cards, choices and cards.** Messages that reply show the quoted message as a card; choice buttons
    from agent questions; cards (`card.ts`) with state. Currently "↩ #44". One task each.
19. **Doc pane open/closed is remembered** (web `vb.docClosed`) and the width too across launches (web keeps
    `vb.docW` per browser; ours keeps it in memory only). eframe `Storage` has both.

## P2: feel and speed

20. **Keyboard: ⌘] forward, ⌘K search palette, ←/→ on the doc edge (±24 px, web).** Back and ⌘K are done (nav); forward is not.
21. **Drag on the doc edge: hover colour like the web's `hover:bg-ring/50`** (ours: a thin line), and a
    double-click to reset to 380.
22. **First frame with data (herdr).** Save the last inbox and room in eframe `Storage`, draw them at once, let
    the network refresh. Measure time to first message with the network off.
23. **Message layout cache + only visible rows (herdr).** Cache the Markdown `LayoutJob` and height per
    (id, width, theme); `ScrollArea::show_viewport` once a room has more than 40 messages.
24. **Icons: Lucide as an embedded font (herdr)** instead of reading Menlo.ttc at start (2 MB per launch).
25. **Traffic lights centred in a 52 px bar.** winit leaves them at the top; an empty `NSToolbar` with
    `.unified` style would centre them (objc2-app-kit is already in the tree via wry). Today they sit over the
    rail's top 36 px.

## Interaction checklist (bench)

| check | critical | web | before | after |
|---|---|---|---|---|
| ⌘[ goes back (thread → main) (`back_cmd_bracket`) | yes | ✓ | fail | pass — view after back: main |
| Mouse back button goes back (`back_mouse_button`) | yes | ✓ | fail | pass — view after back: main |
| Two-finger swipe right goes back (`back_swipe`) | yes | ✓ | fail | pass — view after back: main |
| Dragging the doc pane's left edge resizes it (`doc_drag_resize`) | yes | ✓ | fail | pass — doc 380 → 500 |
| Doc width clamps to [260, room − 272 − 320] (`doc_resize_clamp`) |  | ✓ | fail | pass — doc 380 → 260 (min 260) |
| Doc width survives closing and reopening the pane (`doc_width_persists`) |  | ✓ | fail | pass — doc 380 → 480 after close/reopen (shown: true) |
| Top bar button toggles the doc pane (`doc_toggle_button`) |  | ✓ | pass | pass — doc shown: false |
| The thread's header has a back button to the main thread (`thread_back_button`) |  | ✓ | fail | pass — view: main |
| Wheel scrolls the message list (`messages_scroll`) |  | ✓ | pass | pass — offset 27 → 0 |
| Enter sends the composer (`composer_enter_sends`) |  | ✓ | pass | pass — sent: Some("enviado pelo bench"), draft: "" |
| Shift+Enter breaks the line (`composer_shift_enter_newline`) |  | ✓ | fail | fail — draft: "b", sent: Some("a") |
| Clicking a thread in the sidebar opens it (`epic_open_from_sidebar`) |  | ✓ | pass | pass — view: thread |
| The thread card under its message opens the thread (`thread_card_opens`) |  | ✓ | pass | pass — view: thread |
| Hovering a message shows its action toolbar (`message_hover_toolbar`) |  | ✓ | fail | fail — no hover toolbar drawn |
| A file attached to the composer uploads and shows as a chip (`composer_attach`) |  | ✓ | – | pass (nav) |
| The emoji button opens the picker and a pick goes into the field (`composer_emoji_picker`) |  | ✓ | – | pass (nav) |
| @ro suggests @room; Enter puts it in the field (`composer_mention`) |  | ✓ | – | pass (nav) |
| A draft stays with its thread (`composer_draft_per_thread`) |  | ✓ | – | pass (nav) |
| ⌘K opens the search; a thread found by name opens with Enter (`search_palette`) |  | ✓ | – | pass (nav) |
| Typing in the room's search lists the matching messages (`room_search`) |  | ✓ | – | pass (nav) |
| The rail's home button opens the home (`home_view`) |  | ✓ | – | pass (nav) |
| The rail's + opens Nova sala; Enter creates (`new_room_dialog`) |  | ✓ | – | pass (nav) |
| Nova mensagem to an email outside your rooms sends a request (`new_dm_dialog`) |  | ✓ | – | pass (nav) |
| Pessoas opens the room's people (`people_panel`) |  | ✓ | – | pass (nav) |
| Fixados: + takes a link and pins it (`pins_panel`) |  | ✓ | – | pass (nav) |
| ⋮ → Arquivos lists the files; a click opens the viewer (`files_panel`) |  | ✓ | – | pass (nav) |

Not checked (the web does not do it on desktop): Escape closing the doc pane (phone sheet only, `web/features/room-layout/geometry.ts`).
