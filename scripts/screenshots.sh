#!/bin/bash
# Prints of the app's main screens with fixed sample data, for a PR (CI runs it on Linux under Xvfb and posts them on
# the PR). The data comes from bench/session-mock.py on loopback (fake tokens, temp homes): never a real account or
# server. Each state is drawn light and dark at DECO_SIZE; the app saves its own frame (DECO_SCREENSHOT) and exits.
#   scripts/screenshots.sh [out dir] [state,…]     (default bench/out/screenshots; every state; the build in target/debug, or DECO_APP)
#   Linux without a display: xvfb-run -a -s "-screen 0 1600x1000x24" scripts/screenshots.sh
# States: room (a room: rail with badges, chat, doc), place-room, place-plain, place-icon, place-grey, place-folder and place-thread (the top bar's pill
# and the rail's open mark, place.rs: a pink room; a room with no icon, in its marble's colour; one in the colour kept with its icon; one with a grey icon: the muted fill, no ring; a room in an open folder; a thread in a room), snack-conn, snack-offline, snack-back (that room with the connection chip: "Reconectando…", "Sem conexão · Tentar de novo", "Conectado"), snack-rate, snack-generic and snack-undo (with the snackbar: "Muitas tentativas…", "Não deu para mover a sala.", "Thread deletada · Desfazer"; snackbar.rs), agents (a room where an agent of each kind posts, with a code block; Ana's claude has its own picture), agents-search (its search for "testes": the claude's hit with that picture), cards (agent cards, links, buttons and choices), app-card* (the one card of an app: uploaded, or posted by app_open), inbox (the home's
# Inbox, on Pendentes), inbox-dismissed (the same Inbox after "Dispensar notificações" on the thread e4: not in Pra você), inbox-filter (its filter open), inbox-done (on Concluídas), pins (the star under the cube, its folder open with the starred rooms, the first one's hover list open), pins-closed (the folder closed: only the star), group (a group conversation), dm-sent (Nova mensagem with a request of yours under Enviados: "esperando resposta", Cancelar), notifications (a room's Notificações menu), folder-menu, folder-color, folder-rename, folder-move, folder-move-none, folder-new, folder-drag-combine, folder-drag-into, folder-drag-out, folder-deleted (the rail's folders: the folder's menu, its Cor submenu, its name field, a room's "Mover para pasta", the same with no folder yet, a folder a drop just made, the drag labels, Excluir's notice),
# wide-rail-<w>, wide-pins-<w>, icons-rail-<w> and icons-pins-<w>, <w> 1440 or 1280, asked by name only (the rail with names, ⌘⇧D, and with
# only icons: the folders and "Outras salas", then the starred rooms' block; the names' foot as one row with ◧, thread ed209af5),
# inbox-closed, threads-toggle, threads-closed, threads-peek, rail-me and cube-tip (the cube's tooltip, "Inbox", m7359), asked by name only (decocms/chat#1632/#1645, thread 1cc52090: the room's sidebar
# closed with ◧; closed with the pointer on ◧, the sidebar over the chat; your face at the rail's foot with its tooltip),
# rail-more, rail-more-open and rail-others (the rail's active rooms, decocms/chat#1592: the quiet rooms behind an open folder's "+N" and in "Outras salas (N)"; the folder's open with the chevron-up; "Outras salas (N)" open in ⌘K with "Ligar agent"), panel (the menu bar panel), update-ready (the foot's "Pronto" · "Reiniciar" with
# "O que há de novo": bench/update-notes.json), update-ready-en (the same in English), update-offer ("Nova versão" · "Atualizar" with it), update-ready-plain and update-offer-plain (no notes: the version, or the title alone), update-downloading ("Baixando · 38%" and the bar), update-whats-new and update-whats-new-ready (the dialog open, DECO_WHATS_NEW=1),
# settings (Configurações, your row's page), settings-home (its Início clicked: the Inbox room, not the old Caixa de
# entrada; Pamela m7168), settings-home-back (then ⌘[: back where you were, not the old Caixa de entrada), smart (the new Inbox the cube opens: Pra você, the doc Hoje), smart-dms (its
# DMs tab), smart-dms-search (that tab with "bia" in the search: only Bia's DM, found by name), home-inbox (the home's Caixa de entrada with rooms: the Inbox room), home-landing and home-landing-failed (the same "Abrindo o Inbox…", and "Não foi possível abrir o Inbox." with Tentar de novo), brief, brief-hover (the hover actions of a row that needs you, Dispensar's tooltip; on the row at the top of the window), brief-hover-done (Não fechar's), brief-gap (the summary with nothing stuck), brief-sweep, brief-remind, brief-triage, brief-triage-top, brief-triage-done, brief-triage-back, brief-triage-dismiss, brief-triage-snooze, brief-triage-reply, brief-end, brief-end-all and brief-end-line, brief-undo and brief-undo-fail (the 5 s "Desfazer" after Concluir, and its "Não deu para desfazer."), brief-triage-undo (over the triage), brief-triage-answered ("voltou: nova resposta"), brief-dismissed ("Dispensadas hoje") (chat's summary of the day in the
# Inbox, v5, with no agent of yours on: "Triar agora" on top and its boxes of 3/2/2 rows with "+N mais", a row's
# Concluir/Adiar/Dispensar on hover with its key's tooltip, "Dispensar N paradas…"'s list, Lembrar's confirm, the triage's
# focus mode on its third item, two handled (its Resumo, Arquivos and the thread at the right; triage-top: the thread
# scrolled up to "Mensagens anteriores estão na thread"), on a row that looks done (M), back on a handled one (its stamp;
# another action can take its place; after D only E), Adiar's menu, the reply with its answers, and the summary after it:
# "X de Y · faltam N" with Continuar, "Tudo em dia" with Dex, and that end as one line once seen), chat
# and chat-dms (the Inbox as the conversation "chat", no agent on: chat pinned on top, the notice's "Aviso oficial", the
# summary's "só você vê", the bar "Ligue seu agent" in the composer's place; its DMs tab), smart-agents and smart-usage ("Seus agents" on Agents / Uso e ritmo), smart-search (the Inbox's 🔍 with "proposta": the matching
# thread and the Inbox room's message in the sidebar, in place of the list, web #1429), smart-search-loading and smart-search-error (the same search before the server answers: three skeleton rows; and when it fails: Tentar de novo), search-empty (a room's search that
# finds nothing: "Nada encontrado para “boleto”"), search-empty-person (the same words and a person), search-empty-only-person
# (a person alone: "Nada encontrado nesta sala"), search-empty-long (a long term with %s {q} <b>: two lines, then …),
# for-you-landing (a room with 3 open threads and nothing for you: it opens on Pra você, its empty state), for-you-3, for-you-1 and for-you-0
# (its empty Pra você: "Nada esperando você" and the open-threads pill, or the phrase alone) and for-you-hover (the pill
# under the pointer), team (a room's Equipe: one row per person, Online then Offline, each with one chip of their
# agents: the lead's mark, its status dot and "+N"; "Adicionar agent" under your row), team-hover (Bia's chip: "Agents
# de Bia" with one agent), team-chip (Caio's chip: his working Claude leads, then three compact rows), team-chip-mine
# (your chip: your five agents with "Uso", the pace tick and projection, and the 5h / Semana mini bars), team-remove
# (Bia's row on hover: the remove icon and its tooltip "Remover da sala") and team-wizard (the
# "Adicionar agent" dialog: on your computer with the onboarding's prompt line, in the cloud), team-edit (its "Editar agent": the name), agent-queue ("Fila e status" open at the wizard's foot), message-fold (a long message folded under 420 px with its ⌄), message-embed (`[[app:…]]` lines in messages: room apps at their P/M/G height, a connection's "Abrir", the 4th newest's "Carregar app"; Linux: buttons), tweet-card (a post on X under the message that links it), chat-card (chat's official profile card from its avatar), bot-manage (a bot card's Gerenciar: People with its Bots), bot-add (Adicionar bot: the token and the secret shown once), room-start (your new room's "Começando a sala" card), landing, landing-email and landing-skipped (the welcome's end, "Sua sala está pronta", over the room: your Claude called, with the e-mail row open, and after Pular), welcome and welcome-connect (the "Bem-vindo ao deco.chat" dialog, steps 1 and 4), agents-status ("Seus agents nesta sala"
# open with one agent per status: one line under each name, at most one button, the foot's counts),
# task-doing (the thread "Corrigir login no Android" while Ana's Claude is on its second task: the task's row and the chat's "está fazendo: … · 2 de 3"),
# thread-link, room-link and inbox-thread-link (the bar's 🔗 under the pointer, the last on a thread the Inbox opened: no ☆; "Copiar link da thread" in a thread, "Copiar link da sala" in main),
# inbox-room-beside, inbox-room-picked and inbox-room-picked-again (a thread Pra você opened beside the Inbox's list; its room
# then picked on the rail, and picked again: the room's own sidebar each time, not the Inbox's), inbox-room-crumb (the same
# thread, then the room's name clicked in the top bar: the room's main with its own threads, not the Inbox's),
# focus-ring (Tab onto a hand-drawn row: the DS ring), thread-card-menu (the menu of a thread's card under its message), thread-menu (a thread row's menu with "Deletar thread"), thread-title-hover (the open thread's title under the pointer:
# accent and the pencil), thread-rename (the title as a field, all selected) and thread-deleted ("Thread deletada · Desfazer" after deleting a row; nothing is sent: a probe's steps), invite (its access card's "Convidar pessoas":
# card-person, card-agent and card-agent-owner (a message author's card: a person's, an agent's own with what the room knows, its person's over it),
# the invite dialog, empty, with an invite that waits), invite-chips (an email as a chip, "d" typed: the suggestions)
# and invite-sent (that invite sent: the dialog closed, the pill "Convite enviado para …"),
# ask-permission (your Claude's permission in the composer's place, the foot's "2 precisam de você"), ask-always (one with
# a URL: "Aprovar sempre para <host>" and the input as fields), ask-many and ask-review (three at once: the tabs, Revisar),
# ask-other ("Outra coisa…": the composer, its pill and that the text counts as Negar), ask-refused (the rule refused:
# nothing approved), ask-card (a ⏸ message's own buttons, and someone else's), ask-done (how answered ones read),
# review-chip, review-chip-two, review-jump and review-inbox (a task of yours in review, "Pedido de ok": the chip over the
# composer for one ask, "2 esperando você" for two, after a click on it (the oldest ask in the middle, lit; "Próximo"),
# and its Pra você row opened at the agent's ask, lit),
# ask-rules (your "Aprovar sempre" rules in Equipe's "Seus agents"), ask-inbox (the same request, opened from the home's Inbox),
# palette-recents (⌘K with nothing typed: Recentes, then Salas), palette-link and palette-link-other-room (a link pasted
# there: a thread of a room of Ana's, a message of a room she isn't in) and digits-hover (a room's row under the pointer:
# ⌘5 on its face and in its tooltip),
# rich-text (an agent's list, task boxes, inline code and table, and a person's code block), receipts (that room's "Visto
# por" open), receipts-agents and receipts-agents-list (a message read by an agent only: ✓, and its "Visto por"),
# receipts-person and receipts-person-list (the same message seen by a person in this thread: ✓✓, and its "Visto por"), resume ("Pedir de novo" under your requests an agent went quiet on: "– claude de Caio parou · 25 min", "Ligar
# claude" for yours that is off here, "sem resposta" after two tries), media (a wide, a tall and a small picture, and a file), card-form (a card's field, switch and table),
# card-select (its Select open), card-table-full (the table in full screen) and card-numbers (Stat tiles and a chart),
# forward-hover (Encaminhar in a message's bar), forward-one and forward-range (picking messages: checkboxes, and the bar
# in the composer's place), forward-picker and forward-search (Encaminhar para…, then a query with a thread of another
# room), forward-error (a file that could not be copied), forward-composer (the package and its files waiting in the
# destination's composer), forward-copied ("Copiado" after Copiar) and forward-over-ask (picking while your Claude asks),
# thread-dismissed ("Notificações
# dispensadas" after the row's menu; the mock takes it), for-you-dismiss and for-you-dismissed (the room on Pra você with
# Ana's thread e1 and its menu on "Dispensar notificações"; then after the click: e1 has left Pra você, as on the web),
# for-you-paused (the same room opened with e1 already dismissed on another device: not in Pra você), room-menu (a right click on a hovered room of the rail: its menu
# and no tooltip over it; rooms with a colour on their blocks), new-room (the simple dialog, its buttons at the left, its
# "Escolher ícone · opcional" row), new-room-icon and new-room-icon-picked ("Ícone da sala" from Nova sala; an idea used), room-icon,
# room-icon-picked, room-icon-hint and room-icon-edit ("Ícone da sala" of a room Ana made an hour ago, an idea picked as a
# preview, its banner "Dê uma cara pra esta sala", "Editar sala…"'s icon row), room-title-menu (a right click on the room's
# name in the top bar: the rail's room menu), settings-account (Configurações at its end: Conta), settings-cloud (Agents na nuvem: the credentials and a room's sandboxes), doc-mermaid (a doc's ```mermaid block drawn as its diagram), profile (a person's profile page, the web's /u/<who>), agent-page and agent-page-missing (an agent's /a/<id> page: its card in large; not found), suggestion and suggestion-asked (as a `?t=pre:0` link opens it: the chat's suggested thread, then after Pedir pro meu agent: back on the chat), archived (the
# Archive: two rooms and a DM) and archived-restored (one restored: it leaves with the list that no longer has it).
# notices (r-avisos: @vibe's reminders folded, the smart Inbox's daily review with its thread card) and notices-open
# (a click on that review: its thread opens),
# rows (each kind of row in the chat: system lines, a thread's card, an agent's quote, a mention of you and a question that
# waits on you), rows-system (the folded system row open: each line with its time), thread-files (a thread's files under its header),
# thread-card-news ("N novas" on the cards of the threads you follow, r-novas), thread-card-news-open (the first card's
# thread opened at its "3 mensagens não lidas") and thread-card-news-read (back in main: that card without its pill).
# and invite-sent (that invite sent: the dialog closed, the pill "Convite enviado para …").
# actions-reactions (a hovered message: its bar, its chips in the order given and the 🙂 beside them), actions-chip-picker
# (that 🙂's emojis), actions-menu and actions-menu-agent (the ⋯ of someone else's message and of your agent's),
# actions-reply (the preview of an agent's Markdown over the composer), actions-poll (one to vote in, one of yours, one
# closed with its trophy), actions-poll-voters (who voted, over the faces), actions-choices (a question of someone else's
# agent), actions-choices-run (that agent's questions in a row, then a card: 8 px under each one's buttons), actions-edit and actions-edit-failed (the box; the room refused it: the text and why), actions-delete-failed
# (the dialog, the same) and actions-keyboard (Tab from the last message's 🙂 into its bar).
# composer-lines (four lines typed: the buttons on the last one), composer-mention and composer-rooms (the @ and #
# lists; # with the groups), composer-emoji (the picker with its categories), composer-emoji-recent (opened again
# after a search and Enter: Recentes first) and composer-attach (a file's card after a failed upload).
# files (a room's Arquivos: kinds, folders, tiles), files-folder (inside reminders/: one name with two versions),
# files-versions (that file open, its versions' menu) and files-empty (a room with no file yet).
# reminders (a room's Lembretes: running, off, one whose schedule could not be read), reminders-form, reminders-refused
# (a switch the room refused), reminders-delete, reminders-empty, decisions (the doc's ⋯ → Decisões), decisions-empty,
# doc-versions (the doc bar's versions menu), doc-version (an old one open), doc-edit (the editor's Markdown), doc-hover (the
# pointer on the doc's text and the bar's copy button), doc-click (a click on the text: nothing opens, it only selects), doc-esc (✎ then Esc: back to the preview)
# doc-quote (a drag selects a passage: "Citar na resposta" floats over it) and doc-quoted (pressed: the passage is a
# quote chip in the composer).
# Out: <out>/<state>-<theme>.png, and <out>/screenshots.png (all of them on one sheet) when ImageMagick is installed.
# The side panel (web #1370): panel-card (closed: the card), panel-tabs (open on its tabs), panel-launcher (⌥⌘B with no
# tab: the colored launcher), panel-closed (✕ clicked: the card is back, no ◫ in the bar, no tooltip), panel-closed-narrow
# (the same in a narrow window: no card, ◫ at the bar's end under the still pointer, no tooltip; web #1442), panel-narrow-list
# (◫ clicked in that window: the panel opens on its list, no menu; web #1455), panel-narrow-doc (the list's Doc picked),
# panel-people-width (Equipe on screen: the Doc's width, one width for every pane), panel-last-tab (the last tab closed: the panel closes, the card is back), panel-crowded (every pane a tab);
# dm and dm-files (a DM's card, and its panel).
# Broadcasts ("Comunicados", src/broadcast.rs): broadcast-dm (the sender's line in a DM with its thread's card:
# "Comunicado · prazo … · marque quando terminar"), broadcast-thread (that thread: "Para você" and "Marcar como feito"),
# broadcast-done (a Ciente one done: "Ciente" and "✓ Ana Teste está ciente") and broadcast-inbox (the home's Inbox:
# "Comunicado de Bia Souza · prazo …" with the verb "Marcar como feito").
# Every state light first, then every state dark, each pass with mocks of its own. SHOTS_BUDGET (seconds; 780 on GitHub
# Actions, whose step stops the script at 900; none by default) skips the prints left once it is spent, so the dark
# pass is cut short rather than the whole run timing out (main's Linux build did, Dec 18, at ~190 prints).
# Exits 1 when a state gave no PNG or a blank one.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP=${DECO_APP:-$ROOT/target/debug/deco-chat-desktop}
OUT=$(mkdir -p "${1:-$ROOT/bench/out/screenshots}" && cd "${1:-$ROOT/bench/out/screenshots}" && pwd)
<<<<<<< HEAD
ONLY=${2:-room,place-room,place-folder,place-plain,place-icon,place-grey,place-thread,thread-card-news,thread-card-news-open,thread-card-news-read,snack-conn,snack-offline,snack-back,snack-rate,snack-generic,snack-undo,room-archived,agents,agents-search,cards,app-card,app-card-min,app-card-thread,app-card-thread-min,app-card-open,app-card-expand,for-you-dismiss,for-you-dismissed,for-you-paused,pins,pins-closed,group,dm-sent,notifications,panel,update-ready,settings,settings-home,settings-home-back,smart,focus-ring,smart-dms,smart-dms-search,inbox-opening,inbox-failed,inbox-offline,inbox-offline-cache,chat,chat-dms,brief,brief-gap,brief-remind,brief-triage,brief-triage-top,brief-triage-done,brief-triage-back,brief-triage-snooze,brief-triage-reply,brief-triage-dismiss,brief-end,brief-end-all,brief-end-line,brief-sweep,brief-undo,brief-undo-fail,brief-triage-undo,brief-triage-answered,brief-dismissed,brief-hover,brief-hover-done,brief-triage-reply-mention,brief-triage-reply-sending,brief-triage-reply-sent,brief-triage-reply-failed,smart-agents,smart-usage,smart-search,smart-search-loading,smart-search-error,search-empty,search-empty-person,search-empty-only-person,search-empty-long,for-you-landing,for-you-3,for-you-1,for-you-0,for-you-hover,team,card-person,card-agent,card-agent-owner,team-hover,team-chip,team-chip-mine,team-remove,team-you-hover,team-mine,team-wizard,wiz-codex,wiz-list,wiz-off,wiz-sheet,wiz-cloud,wiz-bringing,wiz-failed,wiz-arrived,agent-queue,team-edit,team-folder,team-folder-refused,team-folder-running,room-start,landing,landing-email,landing-skipped,welcome,welcome-connect,agents-status,thread-menu,thread-title-hover,thread-link,task-doing,room-link,inbox-thread-link,inbox-room-picked,inbox-room-crumb,thread-rename,thread-deleted,invite,invite-chips,invite-sent,ask-permission,ask-always,ask-many,ask-review,ask-other,ask-refused,ask-card,wait-open,wait-done,review-chip,review-chip-two,review-jump,review-inbox,review-chip-min,review-chip-min-en,review-jump-min-en,review-inbox-min-en,ask-done,ask-rules,palette-recents,palette-link,palette-link-other-room,digits-hover,forward-hover,forward-one,forward-range,forward-picker,forward-search,forward-error,forward-composer,forward-copied,forward-over-ask,thread-dismissed,room-menu,folder-menu,folder-color,folder-rename,folder-move,folder-move-none,folder-new,folder-drag-combine,folder-drag-into,folder-drag-out,folder-deleted,rail-more,rail-more-open,rail-others,new-room,new-room-icon,new-room-icon-picked,room-icon,room-icon-picked,room-icon-hint,room-icon-edit,room-title-menu,settings-account,settings-cloud,archived,archived-restored,actions-reactions,actions-chip-picker,actions-menu,actions-menu-agent,actions-reply,actions-poll,actions-poll-voters,actions-choices,actions-choices-run,actions-edit,actions-edit-failed,actions-delete-failed,actions-keyboard,rows,notices,notices-open,rows-system,thread-files,thread-card-menu,composer-lines,composer-mention,composer-rooms,composer-emoji,composer-emoji-recent,composer-attach,files,files-folder,files-versions,files-empty,reminders,reminders-form,reminders-refused,reminders-delete,reminders-empty,decisions,doc-mermaid,profile,agent-page,agent-page-missing,suggestion,suggestion-asked,decisions-empty,doc-versions,doc-version,doc-edit,doc-hover,doc-click,doc-esc,doc-quote,doc-quoted,chat-card,app-share-private,app-share-public,app-share-open,app-share-open-public,app-share-room-private,app-share-open-room-private,chat-channel,chat-channel-reactions,rich-text,message-fold,message-embed,tweet-card,receipts,resume,media,bot-card,bot-manage,bot-add,media-video,media-video-play,card-form,card-select,card-table-full,card-numbers,broadcast-dm,broadcast-thread,broadcast-done,broadcast-new,broadcast-new-write}
=======
ONLY=${2:-room,place-room,place-folder,place-plain,place-icon,place-grey,place-thread,thread-card-news,thread-card-news-open,thread-card-news-read,snack-conn,snack-offline,snack-back,snack-rate,snack-generic,snack-undo,room-archived,agents,agents-search,cards,for-you-dismiss,for-you-dismissed,for-you-paused,pins,pins-closed,group,dm-sent,notifications,panel,update-ready,settings,settings-home,settings-home-back,smart,focus-ring,smart-dms,smart-dms-search,inbox-opening,inbox-failed,inbox-offline,inbox-offline-cache,chat,chat-dms,brief,brief-gap,brief-remind,brief-triage,brief-triage-top,brief-triage-done,brief-triage-back,brief-triage-snooze,brief-triage-reply,brief-triage-dismiss,brief-end,brief-end-all,brief-end-line,brief-sweep,brief-undo,brief-undo-fail,brief-triage-undo,brief-triage-answered,brief-dismissed,brief-hover,brief-hover-done,brief-triage-reply-mention,brief-triage-reply-sending,brief-triage-reply-sent,brief-triage-reply-failed,smart-agents,smart-usage,smart-search,smart-search-loading,smart-search-error,search-empty,search-empty-person,search-empty-only-person,search-empty-long,for-you-landing,for-you-3,for-you-1,for-you-0,for-you-hover,team,card-person,card-agent,card-agent-owner,team-hover,team-chip,team-chip-mine,team-remove,team-you-hover,team-mine,team-wizard,wiz-codex,wiz-list,wiz-off,wiz-sheet,wiz-cloud,wiz-bringing,wiz-failed,wiz-arrived,agent-queue,team-edit,team-folder,team-folder-refused,team-folder-running,room-start,landing,landing-email,landing-skipped,welcome,welcome-connect,agents-status,thread-menu,thread-title-hover,thread-link,task-doing,room-link,inbox-thread-link,inbox-room-picked,inbox-room-crumb,thread-rename,thread-deleted,invite,invite-chips,invite-sent,ask-permission,ask-always,ask-many,ask-review,ask-other,ask-refused,ask-card,wait-open,wait-done,review-chip,review-chip-two,review-jump,review-inbox,review-chip-min,review-chip-min-en,review-jump-min-en,review-inbox-min-en,ask-done,ask-rules,palette-recents,palette-link,palette-link-other-room,digits-hover,forward-hover,forward-one,forward-range,forward-picker,forward-search,forward-error,forward-composer,forward-copied,forward-over-ask,thread-dismissed,room-menu,folder-menu,folder-color,folder-rename,folder-move,folder-move-none,folder-new,folder-drag-combine,folder-drag-into,folder-drag-out,folder-deleted,rail-more,rail-more-open,rail-others,new-room,new-room-icon,new-room-icon-picked,room-icon,room-icon-picked,room-icon-hint,room-icon-edit,room-title-menu,settings-account,settings-cloud,archived,archived-restored,actions-reactions,actions-chip-picker,actions-menu,actions-menu-agent,actions-reply,actions-poll,actions-poll-voters,actions-choices,actions-choices-run,actions-edit,actions-edit-failed,actions-delete-failed,actions-keyboard,rows,notices,notices-open,rows-system,thread-files,thread-card-menu,composer-lines,composer-mention,composer-rooms,composer-emoji,composer-emoji-recent,composer-attach,files,files-folder,files-versions,files-empty,reminders,reminders-form,reminders-refused,reminders-delete,reminders-empty,decisions,doc-mermaid,profile,agent-page,agent-page-missing,suggestion,suggestion-asked,decisions-empty,doc-versions,doc-version,doc-edit,doc-hover,doc-click,doc-esc,doc-quote,doc-quoted,chat-card,app-share-private,app-share-public,app-share-open,app-share-open-public,app-share-room-private,app-share-open-room-private,chat-channel,chat-channel-reactions,rich-text,message-fold,message-embed,tweet-card,receipts,receipts-agents,receipts-agents-list,receipts-person,receipts-person-list,resume,media,bot-card,bot-manage,bot-add,media-video,media-video-play,card-form,card-select,card-table-full,card-numbers,broadcast-dm,broadcast-thread,broadcast-done,broadcast-new,broadcast-new-write}
>>>>>>> origin/main
SIZE=${DECO_SIZE:-1360x860}
THEMES=${THEMES:-light dark}
BUDGET=${SHOTS_BUDGET:-$([ "${GITHUB_ACTIONS:-}" = true ] && echo 780 || echo 0)}
skipped=0
[ -x "$APP" ] || { echo "no app at $APP (cargo build, or DECO_APP=<binary>)" >&2; exit 2; }
WORK=$(mktemp -d)
MOCKS=()
trap 'for p in "${MOCKS[@]}"; do kill "$p" 2>/dev/null; done; rm -rf "$WORK"' EXIT

# One mock per mode, started on first use (in this shell, not a $(…): its stdout would hold that open); sets ORIGIN.
mock() {
  local mode=$1 dir=$WORK/mock-$1-${PASS:-}
  if [ ! -s "$dir/port" ]; then
    mkdir -p "$dir"
    python3 -I "$ROOT/bench/session-mock.py" "$dir/port" "$dir/mock.log" "$mode" > "$dir/mock.out" 2>&1 &
    MOCKS+=($!)
    local end=$((SECONDS+10))
    until [ -s "$dir/port" ]; do [ $SECONDS -ge $end ] && { echo "TIMEOUT: no mock $mode" >&2; return 1; }; sleep 0.2; done
  fi
  ORIGIN="http://127.0.0.1:$(cat "$dir/port")"
}

fail=0
made=()
# shot <state> <theme> <mock mode or -> [VAR=value …]
shot() {
  local state=$1 theme=$2 mode=$3; shift 3
  local name=$state-$theme d=$WORK/$state-$theme png=$OUT/$state-$theme.png
  if [ "$BUDGET" -gt 0 ] && [ $SECONDS -ge "$BUDGET" ]; then
    echo "skip $name: the ${BUDGET}s budget is spent"; skipped=$((skipped + 1)); return
  fi
  mkdir -p "$d/home" "$d/vb"; rm -f "$png"
  local origin=http://127.0.0.1:9
  if [ "$mode" != - ]; then
    mock "$mode" || { fail=1; return; }
    origin=$ORIGIN
    printf '{"origin":"%s","client_id":"fake-client","access_token":"fake-new-access","refresh_token":"fake-new-refresh","expires_at":%s}' \
      "$origin" "$(( $(date +%s) + 3600 ))" > "$d/person.json"
    chmod 600 "$d/person.json"
    set -- DECO_PERSON_FILE="$d/person.json" "$@"
  fi
  # SCROLL=<dy>: the room's messages scrolled up dy points first (a tall card, e.g. the summary, seen from its top),
  # for the states with no probe of their own
  if [ -n "${SCROLL:-}" ] && [[ " $* " != *" DECO_PROBE="* ]]; then
    set -- "$@" DECO_PROBE=steps DECO_PROBE_STEPS="wait:90,scroll:messages@$SCROLL,hover:agent_foot,wait:40"
  fi
  env HOME="$d/home" VIBEBOOK_HOME="$d/vb" DECO_ORIGIN="$origin" DECO_THEME="$theme" DECO_NO_BROWSER=1 \
    DECO_ACTIVE_CONVOS=0 DECO_SIZE="$SIZE" LANG=pt_BR.UTF-8 DECO_SCREENSHOT="$png" "$@" "$APP" > "$d/app.out" 2> "$d/app.err" &
  local pid=$! end=$((SECONDS+60))
  echo "drawing $name"
  while kill -0 "$pid" 2>/dev/null; do
    [ $SECONDS -ge $end ] && { echo "TIMEOUT: $name"; kill "$pid"; break; }
    sleep 0.2
  done
  wait "$pid" 2>/dev/null
  if [ ! -s "$png" ]; then
    echo "FAIL $name: no PNG; the app's stderr:"; tail -20 "$d/app.err"; fail=1; return
  fi
  # a picture of one colour (a window that never drew) is no print
  if command -v magick > /dev/null || command -v identify > /dev/null; then
    local id; id=$(command -v magick > /dev/null && echo "magick identify" || echo identify)
    local sd; sd=$($id -format '%[fx:standard_deviation]' "$png" 2>/dev/null || echo 1)
    if awk "BEGIN{exit !($sd < 0.01)}"; then echo "FAIL $name: blank ($png)"; fail=1; return; fi
  fi
  echo "ok $name ($png)"
  made+=("$png")
}

for theme in $THEMES; do
  PASS=$theme
  for state in ${ONLY//,/ }; do
    case $state in
      room) shot room "$theme" rail DECO_ROOM=room-expiry ;;
      place-room) shot place-room "$theme" menus DECO_ROOM=r-infra ;;
      place-plain) shot place-plain "$theme" menus DECO_ROOM=room-expiry ;;
      place-icon) shot place-icon "$theme" menus-icons DECO_ROOM=r-vendas ;;
      place-grey) shot place-grey "$theme" menus-icons DECO_ROOM=room-expiry ;;
      place-folder) shot place-folder "$theme" rail DECO_ROOM=r-acme DECO_RAIL_OPEN=all ;;
      place-thread) shot place-thread "$theme" threads-doing DECO_ROOM=r-produto DECO_EPIC=e1 ;;
      wide-rail-1440) shot wide-rail-1440 "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_RAIL_END=1 DECO_SIZE=1440x900 DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:rail_names,wait:30,hover:rail_names,wait:40 ;;
      wide-pins-1440) shot wide-pins-1440 "$theme" inbox DECO_SMART=1 DECO_PINS=open DECO_ACTIVE_CONVOS=1 DECO_SIZE=1440x900 DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:rail_names,wait:30,hover:rail_names,wait:40 ;;
      icons-pins-1440) shot icons-pins-1440 "$theme" inbox DECO_SMART=1 DECO_PINS=open DECO_ACTIVE_CONVOS=1 DECO_SIZE=1440x900 ;;
      icons-rail-1440) shot icons-rail-1440 "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_RAIL_END=1 DECO_SIZE=1440x900 ;;
      wide-rail-1280) shot wide-rail-1280 "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_RAIL_END=1 DECO_SIZE=1280x860 DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:rail_names,wait:30,hover:rail_names,wait:40 ;;
      wide-pins-1280) shot wide-pins-1280 "$theme" inbox DECO_SMART=1 DECO_PINS=open DECO_ACTIVE_CONVOS=1 DECO_SIZE=1280x860 DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:rail_names,wait:30,hover:rail_names,wait:40 ;;
      icons-pins-1280) shot icons-pins-1280 "$theme" inbox DECO_SMART=1 DECO_PINS=open DECO_ACTIVE_CONVOS=1 DECO_SIZE=1280x860 ;;
      threads-closed) shot threads-closed "$theme" rail DECO_ROOM=room-expiry DECO_SIDEBAR=closed ;;
      threads-peek) shot threads-peek "$theme" rail DECO_ROOM=room-expiry DECO_SIDEBAR=closed DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,hover:sidebar_toggle,wait:90 ;;
      # the Inbox's box closed: the same ◧ and the same saved state as a room's, no peek
      inbox-closed) shot inbox-closed "$theme" smart DECO_SMART=1 DECO_SIDEBAR=closed DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,hover:sidebar_toggle,wait:60 ;;
      # a click on the box's own ◧ closes it
      threads-toggle) shot threads-toggle "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:sidebar_toggle,wait:30,hover:composer,wait:60 ;;
      rail-me) shot rail-me "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,hover:rail_me,wait:40 ;;
      cube-tip) shot cube-tip "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,hover:rail_home,wait:40 ;;
      icons-rail-1280) shot icons-rail-1280 "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_RAIL_END=1 DECO_SIZE=1280x860 ;;
      snack-conn) shot snack-conn "$theme" rail DECO_ROOM=room-expiry DECO_SNACK_DEMO=conn ;;
      snack-offline) shot snack-offline "$theme" rail DECO_ROOM=room-expiry DECO_SNACK_DEMO=offline ;;
      snack-back) shot snack-back "$theme" rail DECO_ROOM=room-expiry DECO_SNACK_DEMO=back ;;
      snack-generic) shot snack-generic "$theme" rail DECO_ROOM=room-expiry DECO_SNACK_DEMO=generic ;;
      snack-undo) shot snack-undo "$theme" rail DECO_ROOM=room-expiry DECO_SNACK_DEMO=undo ;;
      snack-rate) shot snack-rate "$theme" rail DECO_ROOM=room-expiry DECO_SNACK_DEMO=rate ;;
      room-archived) shot room-archived "$theme" rail DECO_ROOM=room-archived ;;
      # the room's call (DECO_CALL_DEMO, call_ui.rs): the top bar's Call while the call is empty, its menu where the room
      # records ("Call sem gravar"), the panel while in it, and a DM's ring
      call-start) shot call-start "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=start ;;
      call-menu) shot call-menu "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=start-menu DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_start,wait:30 ;;
      call-in) shot call-in "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in ;;
      # the call panel's Mais opções open: Microfone with its level, the microphones and the outputs (demo devices)
      call-devices) shot call-devices "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_more,wait:30 ;;
      # a right-click on Bia's face in the call panel: "Silenciar pra mim"; and Bia silenced for me (the volume-x mark)
      call-silence) shot call-silence "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,rclick:call_face_bia@example.test,wait:30 ;;
      call-silenced) shot call-silenced "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=silenced ;;
      # the stage (the right pane, opened from the call panel): the grid of people, Ana speaking; Bia on the stage
      call-stage) shot call-stage "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_panel_open,wait:30 ;;
      call-stage-focus) shot call-stage-focus "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_panel_open,wait:20,tap:call_tile_bia@example.test,wait:30 ;;
      # the stage with its chat hidden ("Ocultar o chat"): the stage takes the room's width
      call-stage-only) shot call-stage-only "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_panel_open,wait:20,tap:call_chat,wait:30 ;;
      # the recording on the stage: Gravando (the recorder in the call); a DM's question (Gravar / Não gravar); a
      # recorded room's call without its recorder after the grace (the warning)
      call-recording) shot call-recording "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_CALL_REC=recording DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_panel_open,wait:30 ;;
      call-consent) shot call-consent "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_CALL_REC=ask DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_panel_open,wait:30 ;;
      call-unrecorded) shot call-unrecorded "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_CALL_REC=unrecorded DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_panel_open,wait:30 ;;
      # Mais opções in a recorded room's call: "Transcrição ao vivo nesta sala", on
      call-transcript) shot call-transcript "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=in DECO_CALL_REC=recording DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:call_more,wait:30 ;;
      call-ring) shot call-ring "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=ring ;;
      call-screen) shot call-screen "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=screen ;;
      call-sharing) shot call-sharing "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=sharing ;;
      call-limit) shot call-limit "$theme" rail DECO_ROOM=room-expiry DECO_CALL_DEMO=limit ;;
      agents) shot agents "$theme" agents DECO_ROOM=r-agents ;;
      agents-search) shot agents-search "$theme" agents DECO_ROOM=r-agents DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:room_search,wait:5,text:testes,wait:120 ;;
      room-start) shot room-start "$theme" agents DECO_ROOM=r-agents ;;
      landing) shot landing "$theme" agents DECO_ROOM=r-agents DECO_LANDING=called ;;
      landing-email) shot landing-email "$theme" agents DECO_ROOM=r-agents DECO_LANDING=called,email ;;
      landing-skipped) shot landing-skipped "$theme" agents DECO_ROOM=r-agents DECO_LANDING=skipped ;;
      welcome) shot welcome "$theme" agents DECO_ROOM=r-agents DECO_WELCOME=1 ;;
      welcome-connect) shot welcome-connect "$theme" agents DECO_ROOM=r-agents DECO_WELCOME=4 ;;
      cards) shot cards "$theme" pills DECO_ROOM=r-pills ;;
      chat-card) shot chat-card "$theme" app-share DECO_ROOM=r-share DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:chat_avatar,wait:30 ;;
      # the card of an app (src/app_card.rs): the upload's and app_open's (a room app, an old message, a connection's app)
      # over an agent's own card with a button to an app, which stays; -thread: long titles beside the open panel
      app-card) shot app-card "$theme" app-card DECO_ROOM=r-apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      app-card-min) shot app-card-min "$theme" app-card DECO_ROOM=r-apps DECO_SIZE=900x560 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      app-card-thread) shot app-card-thread "$theme" app-card DECO_ROOM=r-apps DECO_EPIC=e1 DECO_SIDE=people DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      app-card-thread-min) shot app-card-thread-min "$theme" app-card DECO_ROOM=r-apps DECO_EPIC=e1 DECO_SIDE=people DECO_SIZE=900x560 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      # clicks on the connection's card: its body opens the app beside the chat, "Expandir" in the room
      app-card-open) shot app-card-open "$theme" app-card DECO_ROOM=r-apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:card:Quadro,wait:60 ;;
      app-card-expand) shot app-card-expand "$theme" app-card DECO_ROOM=r-apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:app_expand:Quadro,wait:60 ;;
      app-share-private) shot app-share-private "$theme" app-share DECO_ROOM=r-share DECO_PROBE=steps \
        'DECO_PROBE_STEPS=wait:90,tap:composer,text:@chat @vibe,wait:8,tap:app_share,wait:35' ;;
      app-share-public) shot app-share-public "$theme" app-share-public DECO_ROOM=r-share DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:app_share,wait:35 ;;
      # the open app's top bar: "Compartilhar" and its popover (the two links over "Quem vê este app")
      app-share-open) shot app-share-open "$theme" app-share DECO_ROOM=r-share DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:card:retrospectiva,wait:40,tap:app_share_bar,wait:35 ;;
      app-share-open-public) shot app-share-open-public "$theme" app-share-public DECO_ROOM=r-share DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:card:retrospectiva,wait:40,tap:app_share_bar,wait:35 ;;
      # a Sala privada's app (/api/me private: 1): no "Privado / Público", one muted line; the card's and the bar's
      app-share-room-private) shot app-share-room-private "$theme" app-share-room-private DECO_ROOM=r-share DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:app_share,wait:35 ;;
      app-share-open-room-private) shot app-share-open-room-private "$theme" app-share-room-private DECO_ROOM=r-share DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:card:retrospectiva,wait:40,tap:app_share_bar,wait:35 ;;
      chat-channel) shot chat-channel "$theme" chat-channel DECO_ROOM=ch0123456789abcdef0123 ;;
      chat-channel-reactions) shot chat-channel-reactions "$theme" chat-channel DECO_ROOM=ch0123456789abcdef0123 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,hover:message,wait:25 ;;
      pins) shot pins "$theme" inbox DECO_SMART=1 DECO_PINS=open DECO_ACTIVE_CONVOS=hover ;;
      pins-closed) shot pins-closed "$theme" inbox DECO_SMART=1 DECO_PINS=closed DECO_ACTIVE_CONVOS=1 ;;
      group) shot group "$theme" groups DECO_ROOM=g-lancamento ;;
      dm-sent) shot dm-sent "$theme" groups DECO_ROOM=g-lancamento DECO_INVITES_DEMO=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:new_dm,wait:40 ;;
      panel-card) shot panel-card "$theme" rail DECO_ROOM=room-expiry DECO_DOC=0 ;;
      panel-tabs) shot panel-tabs "$theme" rail DECO_ROOM=room-expiry ;;
      panel-launcher) shot panel-launcher "$theme" rail DECO_ROOM=room-expiry DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,cmd-alt:B,wait:60 ;;
      panel-closed) shot panel-closed "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:side_panel_close,wait:60 ;;
      panel-closed-narrow) shot panel-closed-narrow "$theme" rail DECO_SIZE=820x860 DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:side_panel_close,wait:60 ;;
      panel-narrow-list) shot panel-narrow-list "$theme" rail DECO_SIZE=820x860 DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:side_panel_close,wait:40,tap:doc_toggle,wait:60 ;;
      panel-narrow-doc) shot panel-narrow-doc "$theme" rail DECO_SIZE=820x860 DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:side_panel_close,wait:40,tap:doc_toggle,wait:40,tap:launcher_doc_button,wait:60 ;;
      panel-people-width) shot panel-people-width "$theme" rail DECO_ROOM=room-expiry DECO_SIDE=people ;;
      panel-last-tab) shot panel-last-tab "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:people_button_close,wait:20,tap:doc_button_close,wait:60 ;;
      live-frame) shot live-frame "$theme" rail DECO_ROOM=room-expiry DECO_LIVE=about:blank DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      device-lock) shot device-lock "$theme" rail DECO_ROOM=room-expiry DECO_LOCK=1 ;;
      author-card) shot author-card "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:author_avatar,wait:40 ;;
      agent-card) shot agent-card "$theme" agents DECO_ROOM=r-agents DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:agent_avatar,wait:40 ;;
      apps-list) shot apps-list "$theme" boards DECO_ROOM=r-quadros DECO_SIDE=apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      apps-connect) shot apps-connect "$theme" rail DECO_ROOM=room-expiry DECO_SIDE=apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:apps_connect,wait:40 ;;
      apps-signin) shot apps-signin "$theme" boards DECO_ROOM=r-quadros DECO_SIDE=apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:130,tap:connection_app,wait:60 ;;
      apps-remove) shot apps-remove "$theme" boards DECO_ROOM=r-quadros DECO_SIDE=apps DECO_PROBE=steps DECO_PROBE_STEPS=wait:130,tap:apps_remove,wait:40 ;;
      panel-crowded) shot panel-crowded "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:panel_add,wait:20,tap:add_files_button,wait:20,tap:panel_add,wait:20,tap:add_apps_button,wait:20,tap:panel_add,wait:20,tap:add_reminders_button,wait:60 ;;
      dm) shot dm "$theme" groups DECO_ROOM=dm000000000000000000b1 ;;
      broadcast-dm) shot broadcast-dm "$theme" broadcast DECO_ROOM=dm0000000000000000bc01 ;;
      broadcast-thread) shot broadcast-thread "$theme" broadcast DECO_ROOM=dm0000000000000000bc01 DECO_EPIC=bc1 ;;
      broadcast-done) shot broadcast-done "$theme" broadcast DECO_ROOM=dm0000000000000000bc02 DECO_EPIC=bc2 ;;
      dm-files) shot dm-files "$theme" groups DECO_ROOM=dm000000000000000000b1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,cmd-alt:B,wait:60 ;;
      notifications) shot notifications "$theme" rail DECO_ROOM=room-expiry DECO_NAV=menu-notify:r-suporte ;;
      # rail folders (Pamela's mocks "pastas" and "pastas-descoberta"): Clientes = Acme, Globex, Initech
      folder-menu) shot folder-menu "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,rclick:rail_folder_Clientes,wait:30 ;;
      folder-color) shot folder-color "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,rclick:rail_folder_Clientes,wait:20,hover:folder_menu_colors,wait:30 ;;
      folder-rename) shot folder-rename "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:rail_folder_Clientes,key:F2,wait:30 ;;
      folder-move) shot folder-move "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_NAV=menu-move:r-acme ;;
      folder-move-none) shot folder-move-none "$theme" groups DECO_ROOM=r-produto DECO_NAV=menu-move:room-expiry ;;
      folder-new) shot folder-new "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:rail_room_Suporte,press,glide:rail_room_Design,wait:10,release,wait:40 ;;
      folder-drag-combine) shot folder-drag-combine "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:rail_room_Suporte,press,glide:rail_room_Design,wait:20 ;;
      folder-drag-into) shot folder-drag-into "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:rail_room_Suporte,press,glide:rail_folder_Clientes,wait:20 ;;
      folder-drag-out) shot folder-drag-out "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:rail_room_Acme,press,glide:rail_room_Ops@0.1,wait:20 ;;
      # the rail's active rooms (rail.rs is_active_room): Eventos (opened 2 h ago) on the rail, Lab in "Outras salas (1)", Globex behind Clientes' "+1"
      rail-more) shot rail-more "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_SIZE=1000x860 DECO_RAIL_END=1 ;;
      rail-more-open) shot rail-more-open "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_SIZE=1000x860 DECO_RAIL_END=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:rail_more_Clientes,wait:20,hover:rail_more_Clientes,wait:30 ;;
      rail-others) shot rail-others "$theme" rail DECO_ROOM=room-expiry DECO_RAIL_OPEN=all DECO_SIZE=1000x860 DECO_RAIL_END=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:rail_more,wait:40 ;;
      folder-deleted) shot folder-deleted "$theme" rail DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,rclick:rail_folder_Clientes,wait:20,tap:folder_menu_delete,wait:30 ;;
      panel) shot panel "$theme" - DECO_ROOM=x DECO_SKELETON=1 DECO_TRAY_PANEL=demo ;;
      update-offer) shot update-offer "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=offer DECO_UPDATE_NOTES="$ROOT/bench/update-notes.json" ;;
      update-ready) shot update-ready "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=ready DECO_UPDATE_NOTES="$ROOT/bench/update-notes.json" ;;
      update-ready-en) shot update-ready-en "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=ready DECO_UPDATE_NOTES="$ROOT/bench/update-notes.json" LC_ALL=en_US.UTF-8 ;;
      update-ready-plain) shot update-ready-plain "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=ready ;;
      update-downloading) shot update-downloading "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=downloading:0.38 DECO_UPDATE_NOTES="$ROOT/bench/update-notes.json" ;;
      update-offer-plain) shot update-offer-plain "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=offer ;;
      update-whats-new) shot update-whats-new "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=offer DECO_UPDATE_NOTES="$ROOT/bench/update-notes.json" DECO_WHATS_NEW=1 ;;
      update-whats-new-ready) shot update-whats-new-ready "$theme" rail DECO_ROOM=room-expiry DECO_CHAT_TRAY_CORE="sh $ROOT/bench/fake-core.sh" FAKE_CORE_UPDATE=0 DECO_UPDATE_DEMO=ready DECO_UPDATE_NOTES="$ROOT/bench/update-notes.json" DECO_WHATS_NEW=1 ;;
      settings) shot settings "$theme" inbox DECO_HOME=1 DECO_SETTINGS=1 ;;
      settings-home) shot settings-home "$theme" smart DECO_SETTINGS=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:settings_nav_Início,wait:90 ;;
      settings-home-back) shot settings-home-back "$theme" smart DECO_SETTINGS=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:settings_nav_Início,wait:90,cmd:[,wait:60 ;;
      smart) shot smart "$theme" smart DECO_SMART=1 ;;
      # the Inbox reached with the keyboard: Tab onto a hand-drawn row shows the DS focus ring (web focus-visible outline)
      focus-ring) shot focus-ring "$theme" smart DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,key:Tab,wait:5,key:Tab,wait:20 ;;
      smart-dms) shot smart-dms "$theme" smart DECO_SMART=dms ;;
      smart-dms-search) shot smart-dms-search "$theme" smart DECO_SMART=dms DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:smart_search,wait:5,text:bia,wait:30 ;;
      # the Inbox not open yet (smart_inbox.rs `Landing`, Pamela m7440): opening, the server failed with nothing kept
      # (500), no connection on first use (the empty Inbox under "Sem conexão"), and the Inbox kept from an earlier run
      # while the server can't be reached ("Sem conexão · atualizado às HH:MM")
      inbox-opening) PASS=$theme-slow SMART_SLOW=1 shot inbox-opening "$theme" smart DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      inbox-failed) PASS=$theme-fail SMART_FAIL=1 shot inbox-failed "$theme" smart DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      inbox-offline) PASS=$theme-down SMART_DOWN=1 shot inbox-offline "$theme" smart DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      inbox-offline-cache) PASS=$theme-down SMART_DOWN=1 shot inbox-offline-cache "$theme" smart DECO_SMART=1 DECO_SMART_ID=si0123456789abcdef0123 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      # chat's summary of the day in the Inbox (src/brief.rs), and its states (DECO_BRIEF)
      brief) shot brief "$theme" smart-off DECO_SMART=1 ;;
      brief-gap|brief-remind|brief-triage|brief-triage-top|brief-triage-done|brief-triage-back|brief-triage-snooze|brief-triage-reply|brief-triage-dismiss|brief-end|brief-end-all|brief-end-line|brief-sweep|brief-undo|brief-undo-fail|brief-triage-undo|brief-triage-answered|brief-dismissed) shot "$state" "$theme" smart-off DECO_SMART=1 DECO_BRIEF=${state#brief-} ;;
      # the summary v5: hover on the second row of "Precisa de você" shows Concluir (E), Adiar (S), Dispensar (D) and the
      # tooltip of the one under the pointer (SCROLL=600 at 900x560 brings it in view); brief-hover-done: ✓ and Não fechar on a done row
      brief-hover) shot brief-hover "$theme" smart-off DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,scroll:messages@${SCROLL:-0},hover:agent_foot,wait:30,hover:brief_need_1,wait:20,hover:brief_need_dismiss_1,wait:60 ;;
      brief-hover-done) shot brief-hover-done "$theme" smart-off DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,scroll:messages@${SCROLL:-0},hover:agent_foot,wait:30,hover:brief_done_1,wait:20,hover:brief_done_keep_1,wait:60 ;;
      # the triage's reply is the room's composer (decocms/chat#1677): its @ list, then a reply on its way ("enviando…",
      # the item's actions waiting), the room's yes with the thread's copy ("respondida"), and its no ("Não enviada")
      brief-triage-reply-mention) shot brief-triage-reply-mention "$theme" smart-off DECO_SMART=1 DECO_BRIEF=triage DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,key:R,wait:20,text:@b,wait:40 ;;
      brief-triage-reply-sending) shot brief-triage-reply-sending "$theme" smart-off DECO_SMART=1 DECO_BRIEF=triage DECO_PROBE=steps DECO_PROBE_STEPS="wait:120,key:R,wait:20,text:Fico com a B.,wait:10,key:Enter,wait:30" ;;
      brief-triage-reply-sent) DECO_REPLY_DEMO=sent shot brief-triage-reply-sent "$theme" smart-off DECO_SMART=1 DECO_BRIEF=triage DECO_PROBE=steps DECO_PROBE_STEPS="wait:120,key:R,wait:20,text:Fico com a B.,wait:10,key:Enter,wait:30" ;;
      brief-triage-reply-failed) DECO_REPLY_DEMO=failed shot brief-triage-reply-failed "$theme" smart-off DECO_SMART=1 DECO_BRIEF=triage DECO_PROBE=steps DECO_PROBE_STEPS="wait:120,key:R,wait:20,text:Fico com a B.,wait:10,key:Enter,wait:30" ;;
      # the Inbox as the conversation "chat" (src/inbox_chat.rs), no agent of yours on
      chat) shot chat "$theme" smart-off DECO_SMART=1 ;;
      chat-dms) shot chat-dms "$theme" smart-off DECO_SMART=dms ;;
      # a broadcast's tracking card in the sender's Inbox (src/broadcast_track.rs), "Ver todos", Dispensar, Encerrar
      track) shot track "$theme" smart-track DECO_SMART=1 ;;
      # "Novo comunicado" (src/broadcast_compose.rs): Para with a room and a person and the server's list; Mensagem; the 5 s Desfazer
      broadcast-new) shot "$state" "$theme" smart DECO_SMART=1 DECO_BROADCAST=pick ;;
      broadcast-new-write|broadcast-new-undo) shot "$state" "$theme" smart DECO_SMART=1 DECO_BROADCAST=${state#broadcast-new-} ;;
      track-panel|track-dismissed|track-close) shot "$state" "$theme" smart-track DECO_SMART=1 DECO_TRACK=${state#track-} ;;
      smart-agents) shot smart-agents "$theme" smart DECO_SMART=agents ;;
      smart-usage) shot smart-usage "$theme" smart DECO_SMART=usage ;;
      smart-search) shot smart-search "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:smart_search,wait:5,text:proposta,wait:120 ;;
      # the same search while the server has not answered (three skeleton rows), and when it fails (Tentar de novo)
      smart-search-loading) shot smart-search-loading "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:smart_search,wait:5,text:demora,wait:60 ;;
      smart-search-error) shot smart-search-error "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:smart_search,wait:5,text:falhou,wait:120 ;;
      # the room Produto's search (its sidebar field, the Search pane beside the chat); Fabi never wrote there
      search-empty) shot search-empty "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:room_search,wait:5,text:boleto,wait:120 ;;
      search-empty-person) shot search-empty-person "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:room_search,wait:5,text:boleto,wait:60,tap:room_search_people,wait:10,tap:room_search_option_caio@example.test,wait:120 ;;
      search-empty-only-person) shot search-empty-only-person "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:room_search,wait:5,text:zz,wait:60,tap:room_search_people,wait:10,tap:room_search_option_fabi@example.test,wait:10,tap:room_search,wait:5,key:Backspace,key:Backspace,wait:120 ;;
      search-empty-long) shot search-empty-long "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,tap:room_search,wait:5,text:%s {q} <b>negrito</b> e um termo bem comprido que não cabe em duas linhas do painel de busca da sala de jeito nenhum mesmo,wait:120" ;;
      # the room inbox's chips (Pra você · Todas, always): a room opens on Pra você, also with nothing for you (its
      # empty state, whose pill opens Todas)
      for-you-landing) shot for-you-landing "$theme" foryou DECO_ROOM=r-foryou-3 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      for-you-3|for-you-1|for-you-0) shot "$state" "$theme" foryou DECO_ROOM=r-foryou-${state#for-you-} DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_you,wait:30 ;;
      for-you-hover) shot for-you-hover "$theme" foryou DECO_ROOM=r-foryou-3 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_you,wait:30,hover:for_you_open_threads,wait:30 ;;
      team) shot team "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60 ;;
      team-hover) shot team-hover "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,hover:team_mark_bia@example.test_0,wait:30 ;;
      team-chip) shot team-chip "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,hover:team_chip_caio@example.test,wait:30 ;;
      team-chip-mine) shot team-chip-mine "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,hover:team_chip_ana@example.test,wait:30 ;;
      team-remove) shot team-remove "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,hover:team_chip_bia@example.test,wait:10,hover:team_remove_bia@example.test,wait:60 ;;
      team-you-hover) shot team-you-hover "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,hover:team_you,wait:30 ;;
      team-mine) shot team-mine "$theme" team DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:team_you,wait:30 ;;
      agent-queue) shot agent-queue "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:agent_queue_toggle,wait:30 ;;
      team-wizard) shot team-wizard "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60 ;;
      # "Adicionar agent" as 1B (deco.chat thread 0d4fa0f9): Usar o Codex, Outro computador (the off ones folded and
      # open), the prompt sheet, Na nuvem, Trazendo, the failed Trazer and "@claude-2 está chegando" with where it runs
      wiz-codex) shot wiz-codex "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:add_agent_swap,wait:20 ;;
      wiz-list|wiz-off|wiz-sheet|wiz-cloud|wiz-bringing|wiz-failed) shot "$state" "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT="${state#wiz-}" \
        DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60 ;;
      wiz-arrived) shot wiz-arrived "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=arrived DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:add_agent_where,wait:20 ;;
      # the repo folder on this computer (the runner's /where from the mock): "Editar agent" with the field and its
      # chips, and with a refused path (1B has no name step: the pencil sets the folder)
      team-folder) shot team-folder "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=edit DECO_RUNNER=origin DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:90 ;;
      team-folder-refused) shot team-folder-refused "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=edit DECO_RUNNER=origin DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:90,tap:agent_folder,cmd:A,text:/opt/repo,tap:edit_agent_save,wait:60 ;;
      team-folder-running) shot team-folder-running "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=edit DECO_RUNNER=origin DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:90,tap:folder_chip_0,tap:edit_agent_save,wait:60 ;;
      # "Editar agent" (the pencil of one of your agents: its name, Salvar)
      team-edit) shot team-edit "$theme" team DECO_ROOM=r-produto DECO_ADD_AGENT=edit DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60 ;;
      # Seus agents nesta sala with one agent per status (session-mock.py `status`, decocms/chat#1616): one line under
      # each name (the computer named: two computers), "Tentar de novo" and "Instalar"; the foot's counts
      agents-status) shot agents-status "$theme" status DECO_ROOM=r-produto DECO_AGENTS_OPEN=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120 ;;
      # the room Produto with threads (session-mock.py `threads`), the thread "Corrigir login no Android" open; the
      # menu on "Revisar contrato de API", which Ana may delete (its can_kill)
      thread-menu) shot thread-menu "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,rclick:epic_row_e4,wait:30 ;;
      # the open thread's top bar beside Equipe (not in the default list; run it at a DECO_SIZE with PRODUTO_TITLE,
      # E1_TITLE and E1_STATUS of the mock: a long room name at a narrow width, deco.chat 56a6e498)
      header) shot header "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_SIDE=people DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120 ;;
      thread-link) shot thread-link "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,hover:room_share,wait:40 ;;
      # the same thread with Ana's Claude on its second task (session-mock.py `threads-doing`, thread 99c40a62): the task's
      # row with the turning ✻, its wash and "claude de Ana Teste fazendo agora · há 12 min"; the chat's block "está
      # fazendo: <task> · 2 de 3"
      task-doing) shot task-doing "$theme" threads-doing DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90 ;;
      # a thread opened from the Inbox's Pra você (the Inbox's list beside it), then its room picked on the rail, then
      # picked again: the room's own sidebar (its threads, its name on top) both times, never the Inbox's
      inbox-room-beside) shot inbox-room-beside "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:smart_row_2,wait:90 ;;
      inbox-room-picked) shot inbox-room-picked "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:smart_row_2,wait:90,tap:rail_room_Produto,wait:90 ;;
      inbox-room-picked-again) shot inbox-room-picked-again "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:smart_row_2,wait:90,tap:rail_room_Produto,wait:40,tap:rail_room_Produto,wait:90 ;;
      inbox-room-crumb) shot inbox-room-crumb "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:smart_row_2,wait:90,tap:room_home,wait:90 ;;
      inbox-thread-link) shot inbox-thread-link "$theme" smart DECO_SMART=1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:smart_row_1,wait:90,hover:room_share,wait:40 ;;
      room-link) shot room-link "$theme" threads DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,hover:room_share,wait:40 ;;
      # a message's author card (web CardPopover): Ana's line in the thread e1 (a person's card), claude-2's (the
      # agent's own card: Max account, 5 h and week, context, machine), and its person's card over it
      card-person) shot card-person "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,tap:author_avatar:person,wait:60 ;;
      card-agent) shot card-agent "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,tap:author_avatar:agent,wait:60 ;;
      card-agent-owner) shot card-agent-owner "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,tap:author_avatar:agent,wait:30,tap:agent_card_owner,wait:60 ;;
      thread-title-hover) shot thread-title-hover "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,hover:thread_title,wait:10 ;;
      thread-rename) shot thread-rename "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,tap:thread_title,wait:30 ;;
      thread-deleted) shot thread-deleted "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,rclick:epic_row_e4,wait:20,tap:thread_menu_kill,wait:30 ;;
      invite) shot invite "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:invite_toggle,wait:40 ;;
      invite-chips) shot invite-chips "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:invite_toggle,wait:30,text:gabi@example.test;,wait:10,text:d,wait:40" ;;
      # write_steps: the invite really goes out, to the loopback mock only (actions.rs probe_writes)
      invite-sent) shot invite-sent "$theme" groups DECO_ROOM=r-produto DECO_PROBE=write_steps \
        "DECO_PROBE_STEPS=wait:90,tap:people_button,wait:60,tap:invite_toggle,wait:30,text:gabi@example.test;,wait:10,key:Enter,wait:90" ;;
      # a message's actions (session-mock.py `acoes`); the write ones go to the mock, which refuses an edit and a delete
      actions-*)
        room=r-reacoes msg=2 probe=steps hover=wait:90,hover:target,wait:20
        case $state in
          actions-reactions) steps=$hover ;;
          actions-chip-picker) steps=$hover,tap:reaction_add_2,wait:60 ;;
          actions-menu) steps=$hover,tap:tb_more,wait:20 ;;
          actions-menu-agent) msg=1 steps=$hover,tap:tb_more,wait:20 ;;
          actions-reply) msg=1 steps=$hover,tap:tb_reply,wait:20 ;;
          actions-poll) room=r-votacao steps=wait:120 ;;
          actions-poll-voters) room=r-votacao steps=wait:90,hover:poll_faces_1,wait:60 ;;
          actions-choices) room=r-escolhas steps=wait:90 ;;
          actions-choices-run) room=r-escolhas-seguidas steps=wait:90 ;;
          actions-edit) msg=3 steps=$hover,tap:tb_edit,wait:20 ;;
          actions-edit-failed) msg=3 probe=write_steps steps="$hover,tap:tb_edit,wait:10,text: Combinado,wait:5,key:Enter,wait:90" ;;
          actions-delete-failed) msg=3 probe=write_steps steps=$hover,tap:tb_more,wait:10,tap:menu_delete,wait:20,tap:confirm_ok,wait:90 ;;
          actions-keyboard) msg=3 steps=$hover,tap:reaction_add_3,wait:20,key:Escape,wait:10,hover:composer,wait:10,key:Tab,wait:10,key:Tab,wait:20 ;;
          *) echo "unknown state: $state" >&2; exit 2 ;;
        esac
        shot "$state" "$theme" acoes DECO_ROOM=$room DECO_DOC=0 DECO_PROBE=$probe DECO_PROBE_MSG=$msg DECO_PROBE_STEPS="$steps" ;;
      # each kind of row in the chat (session-mock.py `linhas`), the system row's popover, and a thread's files
      rows) shot rows "$theme" linhas DECO_ROOM=r-linhas ;;
      # Gui, Dec 18: @vibe's reminders folded, and a person's reminder that started a thread (its card, its mention)
      notices) shot notices "$theme" linhas DECO_ROOM=r-avisos ;;
      notices-open) shot notices-open "$theme" linhas DECO_ROOM=r-avisos DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:notice_reminder,wait:60 ;;
      rows-system) shot rows-system "$theme" linhas DECO_ROOM=r-linhas DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:system_line,wait:40 ;;
      # the card of the thread "Escolher o domínio" under Caio's message, its menu open (web ThreadCards → ThreadMenu)
      thread-card-menu) shot thread-card-menu "$theme" linhas DECO_ROOM=r-linhas DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,rclick:thread_card,wait:30 ;;
      # a thread card's "N novas" (decocms/chat#1615): only on the threads Ana follows; the first card opens its thread at
      # "3 mensagens não lidas"; back in main, that card has no pill
      thread-card-news) shot thread-card-news "$theme" linhas DECO_ROOM=r-novas ;;
      thread-card-news-open) shot thread-card-news-open "$theme" linhas DECO_ROOM=r-novas DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:thread_card,wait:60 ;;
      thread-card-news-read) shot thread-card-news-read "$theme" linhas DECO_ROOM=r-novas DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:thread_card,wait:60,cmd:OpenBracket,wait:60 ;;
      thread-files) shot thread-files "$theme" linhas DECO_ROOM=r-linhas DECO_EPIC=e1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      # the room's files (session-mock.py `files`), the pane at its own side (DECO_SIDE)
      files) shot files "$theme" files DECO_ROOM=r-arquivos DECO_SIDE=files DECO_PROBE=steps DECO_PROBE_STEPS=wait:150 ;;
      files-folder) shot files-folder "$theme" files DECO_ROOM=r-arquivos DECO_SIDE=files DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:file_dir_reminders,wait:40 ;;
      files-versions) shot files-versions "$theme" files DECO_ROOM=r-arquivos DECO_SIDE=files DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:file_dir_reminders,wait:40,tap:file_tile,wait:60,tap:file_version,wait:40 ;;
      files-empty) shot files-empty "$theme" files DECO_ROOM=r-vazia DECO_SIDE=files DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      # your Claude's requests (src/askbar.rs). Each takes no click in its first 400 ms: the waits are past it
      ask-permission) shot ask-permission "$theme" asks DECO_ROOM=r-ask-bash DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      ask-always) shot ask-always "$theme" asks DECO_ROOM=r-ask-site DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      ask-many) shot ask-many "$theme" asks DECO_ROOM=r-ask-many DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:ask_option_0,wait:60 ;;
      ask-review) shot ask-review "$theme" asks DECO_ROOM=r-ask-many DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:120,tap:ask_option_0,wait:20,tap:ask_option_0,wait:20,tap:ask_tab_review,wait:60 ;;
      ask-other) shot ask-other "$theme" asks DECO_ROOM=r-ask-bash DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:120,tap:ask_option_2,wait:30,text:ok mas espera a Bia,wait:60" ;;
      ask-refused) shot ask-refused "$theme" asks DECO_ROOM=r-ask-norule DECO_PROBE=write_steps \
        DECO_PROBE_STEPS=wait:120,tap:ask_always,wait:120 ;;
      ask-card) shot ask-card "$theme" asks DECO_ROOM=r-ask-card DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      wait-open|wait-done) shot "$state" "$theme" asks DECO_ROOM=r-outra DECO_EPIC=e1 DECO_WAITBAR=open DECO_PROBE=steps DECO_PROBE_STEPS=wait:120$([ $state = wait-done ] && echo ,tap:wait_action_1,wait:30) ;;
      # a task of yours in review ("Pedido de ok", waitbar.rs review_chip, decocms/chat#1660): the chip over the
      # composer for one ask, for two ("2 esperando você"), a click on it (the oldest ask in the middle, lit, and
      # "Próximo"), and the Inbox's Pra você row of that thread opened at the ask (inbox_ask.rs open_at)
      review-chip) shot review-chip "$theme" review DECO_ROOM=r-pedido-um DECO_EPIC=e1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      review-chip-two) shot review-chip-two "$theme" review DECO_ROOM=r-pedido-dois DECO_EPIC=e1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      review-jump) shot review-jump "$theme" review DECO_ROOM=r-pedido-dois DECO_EPIC=e1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:review_chip,wait:30 ;;
      review-inbox) shot review-inbox "$theme" review DECO_SMART=1 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:smart_row_0,wait:60 ;;
      # the same at the window's least size (900x560, main.rs with_min_inner_size), in Portuguese and in English: the
      # chip's words cut with … and never spill
      review-chip-min) shot review-chip-min "$theme" review DECO_ROOM=r-pedido-um DECO_EPIC=e1 DECO_SIZE=900x560 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      review-chip-min-en) shot review-chip-min-en "$theme" review DECO_ROOM=r-pedido-um DECO_EPIC=e1 DECO_SIZE=900x560 LANG=en_US.UTF-8 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      review-jump-min-en) shot review-jump-min-en "$theme" review DECO_ROOM=r-pedido-dois DECO_EPIC=e1 DECO_SIZE=900x560 LANG=en_US.UTF-8 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:review_chip,wait:30 ;;
      review-inbox-min-en) shot review-inbox-min-en "$theme" review DECO_SMART=1 DECO_SIZE=900x560 LANG=en_US.UTF-8 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:smart_row_0,wait:60 ;;
      ask-done) shot ask-done "$theme" asks DECO_ROOM=r-ask-done DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      ask-rules) shot ask-rules "$theme" asks DECO_ROOM=r-ask-rules DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:people_button,wait:90,tap:team_you,wait:30 ;;
      # ⌘K with nothing typed after three places (a room, its thread, another room), and with a link pasted: to a thread
      # of a room of Ana's, to a message of a room she isn't in
      palette-recents) shot palette-recents "$theme" busca DECO_ROOM=aurora000001 DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,tap:epic_row_e0000002,wait:30,tap:rail_room_Sala de apoio,wait:60,cmd:K,wait:30" ;;
      palette-link) shot palette-link "$theme" busca DECO_ROOM=apoio0000001 DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,cmd:K,wait:5,text:https://chat.decocms.com/b/aurora000001?t=e0000002,wait:40" ;;
      palette-link-other-room) shot palette-link-other-room "$theme" busca DECO_ROOM=apoio0000001 DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,cmd:K,wait:5,text:chat.decocms.com/b/abc123def456#m7,wait:40" ;;
      # the room's list: the pointer on a row shows the row's keys on its face, and its tooltip names them
      digits-hover) shot digits-hover "$theme" busca DECO_ROOM=atalhos00001 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,hover:epic_row_d0000007,wait:60 ;;
      # what a message holds (session-mock.py `midia`), the doc closed for the chat's full width
      tweet-card) shot tweet-card "$theme" midia DECO_ROOM=r-tweet DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      message-fold) shot message-fold "$theme" midia DECO_ROOM=r-longa DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      message-embed) shot message-embed "$theme" files DECO_ROOM=r-embed DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:400 ;;
      rich-text) shot rich-text "$theme" midia DECO_ROOM=r-texto DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      receipts) shot receipts "$theme" midia DECO_ROOM=r-texto DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:receipt,wait:40 ;;
      # "Lido" per thread (decocms/chat#1627): a message read by an agent only (Bia saw another thread): ✓ and the
      # agent's face; "Visto por" there (Agents only); the same message seen by Bia in this thread: ✓✓
      receipts-agents) shot receipts-agents "$theme" midia DECO_ROOM=r-lido-agentes DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      receipts-agents-list) shot receipts-agents-list "$theme" midia DECO_ROOM=r-lido-agentes DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:receipt,wait:40 ;;
      receipts-person) shot receipts-person "$theme" midia DECO_ROOM=r-lido-pessoa DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      receipts-person-list) shot receipts-person-list "$theme" midia DECO_ROOM=r-lido-pessoa DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:receipt,wait:40 ;;
      resume) shot resume "$theme" midia DECO_ROOM=r-pedir DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      media) shot media "$theme" midia DECO_ROOM=r-imagens DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:150 ;;
      bot-card) shot bot-card "$theme" midia DECO_ROOM=r-bot DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:bot_avatar,wait:60 ;;
      bot-manage) shot bot-manage "$theme" midia DECO_ROOM=r-bot DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:bot_avatar,wait:60,tap:bot_manage,wait:90 ;;
      bot-add) shot bot-add "$theme" midia DECO_ROOM=r-bot DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:bot_avatar,wait:60,tap:bot_manage,wait:90,tap:bots_add,wait:30,tap:bot_name,text:deploy,tap:bot_url,text:https://exemplo.com/deco,wait:5,tap:bot_submit,wait:90 ;;
      media-video) shot media-video "$theme" midia DECO_ROOM=r-video DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      media-video-play) shot media-video-play "$theme" midia DECO_ROOM=r-video DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:120,tap:message_video,wait:200 ;;
      card-form) shot card-form "$theme" midia DECO_ROOM=r-tabela DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      card-select) shot card-select "$theme" midia DECO_ROOM=r-tabela DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:card_select,wait:40 ;;
      card-table-full) shot card-table-full "$theme" midia DECO_ROOM=r-tabela DECO_DOC=0 DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:card_full_table,wait:60 ;;
      card-numbers) shot card-numbers "$theme" midia DECO_ROOM=r-numeros DECO_DOC=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:90 ;;
      # a request of your Claude waits: picking messages takes its place (src/composer.rs), as on the web
      forward-over-ask) shot forward-over-ask "$theme" asks DECO_ROOM=r-ask-bash DECO_PROBE=steps DECO_PROBE_MSG=1 \
        DECO_PROBE_STEPS=wait:120,hover:target,wait:10,tap:tb_forward,wait:40 ;;
      # the room Produto with a conversation to pick from (session-mock.py `forward`): from Ana's line 32
      forward-*)
        pick=wait:90,hover:target,wait:10 go=tap:tb_forward,wait:15 mock=forward
        range=shift-tap:forward_pick_36,wait:10,hover:forward_bar,wait:5
        case $state in
          forward-hover) steps=$pick ;;
          forward-one) steps=$pick,$go,hover:forward_bar,wait:5 ;;
          forward-range) steps=$pick,$go,$range ;;
          forward-picker) steps=$pick,$go,$range,tap:forward_open,wait:20 ;;
          forward-search) steps=$pick,$go,$range,tap:forward_open,wait:20,text:evento,wait:90 ;;
          forward-error) steps=$pick,$go,$range,tap:forward_open,wait:20,text:bia,wait:60,tap:forward_to_dm000000000000000000b1:main,wait:60 mock=forward-fail ;;
          forward-composer) steps=$pick,$go,$range,tap:forward_open,wait:20,tap:forward_to_room-expiry:main,wait:150 ;;
          forward-copied) steps=$pick,$go,tap:forward_copy,wait:20 ;;
          *) echo "unknown state: $state" >&2; fail=1; continue ;;
        esac
        shot "$state" "$theme" "$mock" DECO_ROOM=r-produto DECO_PROBE=steps DECO_PROBE_MSG=32 DECO_PROBE_STEPS="$steps" ;;
      thread-dismissed) shot thread-dismissed "$theme" threads DECO_ROOM=r-produto DECO_EPIC=e1 DECO_PROBE=write_steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_all,wait:10,rclick:epic_row_e4,wait:20,tap:thread_menu_dismiss,wait:40 ;;
      for-you-dismiss) shot for-you-dismiss "$theme" threads DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_you,wait:10,rclick:epic_row_e1,wait:20,hover:thread_menu_dismiss,wait:10 ;;
      for-you-dismissed) shot for-you-dismissed "$theme" threads DECO_ROOM=r-produto DECO_PROBE=write_steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_you,wait:10,rclick:epic_row_e1,wait:20,tap:thread_menu_dismiss,wait:40 ;;
      for-you-paused) shot for-you-paused "$theme" threads-paused DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:filter_you,wait:30 ;;
      room-menu) shot room-menu "$theme" menus DECO_ROOM=room-expiry DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,hover:rail_room_Suporte,wait:10,rclick:rail_room_Suporte,wait:30 ;;
      new-room) shot new-room "$theme" menus DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:rail_new,wait:30 ;;
      # "Ícone da sala" (src/room_icon.rs, decocms/chat#1759): Nova sala's "Escolher ícone · opcional" open (no agent row),
      # then an idea used (the row shows it); the room's dialog with "Pedir opções"; an idea picked (a preview until
      # Salvar); the banner of a room Ana made an hour ago; "Editar sala…" with its icon row; a right click on the room's
      # name in the top bar (the rail's room menu)
      new-room-icon) shot new-room-icon "$theme" menus DECO_ROOM=room-expiry DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,tap:rail_new,wait:20,text:Lançamento do site,wait:10,tap:new_room_icon,wait:30" ;;
      new-room-icon-picked) shot new-room-icon-picked "$theme" menus DECO_ROOM=room-expiry DECO_PROBE=steps \
        "DECO_PROBE_STEPS=wait:90,tap:rail_new,wait:20,text:Lançamento do site,wait:10,tap:new_room_icon,wait:30,tap:room_icon_idea_0,wait:10,tap:room_icon_save,wait:30" ;;
      room-icon) shot room-icon "$theme" menus-new DECO_ROOM=room-expiry DECO_NAV=icon:room-expiry ;;
      room-icon-picked) shot room-icon-picked "$theme" menus-new DECO_ROOM=room-expiry DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:room_icon_hint_open,wait:30,tap:room_icon_idea_1,wait:30 ;;
      room-icon-hint) shot room-icon-hint "$theme" menus-new DECO_ROOM=room-expiry DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      room-icon-edit) shot room-icon-edit "$theme" menus-new DECO_ROOM=room-expiry DECO_NAV=edit:room-expiry ;;
      room-title-menu) shot room-title-menu "$theme" menus DECO_ROOM=room-expiry DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,rclick:room_heading,wait:30 ;;
      settings-cloud) shot settings-cloud "$theme" inbox DECO_HOME=1 DECO_SETTINGS=cloud DECO_PROBE=steps DECO_PROBE_STEPS=wait:120 ;;
      settings-account) shot settings-account "$theme" inbox DECO_HOME=1 DECO_SETTINGS=account ;;
      archived) shot archived "$theme" menus-icons DECO_HOME=1 DECO_SETTINGS=archived ;;
      archived-restored) shot archived-restored "$theme" menus DECO_HOME=1 DECO_SETTINGS=archived DECO_PROBE=write_steps \
        "DECO_PROBE_STEPS=wait:60,tap:archived_restore_Site antigo,wait:160" ;;
      # the composer of the room Produto
      composer-lines) shot composer-lines "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=$'wait:90,tap:composer,text:Pauta de hoje:\n- revisar o contrato\n- fechar o orçamento\n- marcar a reunião,wait:20' ;;
      composer-mention) shot composer-mention "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:composer,text:@,wait:30 ;;
      # Nova thread (⌘N) in the middle of the window, its @ list above the dialog (decocms/chat#1580); on a window
      # under 720 px tall the list goes under the field, in the dialog
      new-thread-mention) shot new-thread-mention "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,cmd:N,wait:40,text:@,wait:40 ;;
      new-thread-mention-short) shot new-thread-mention-short "$theme" groups DECO_SIZE=1200x660 DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,cmd:N,wait:40,text:@,wait:40 ;;
      composer-rooms) shot composer-rooms "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:composer,text:#,wait:30 ;;
      composer-emoji) shot composer-emoji "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:emoji_button,wait:40 ;;
      composer-emoji-recent) shot composer-emoji-recent "$theme" groups DECO_ROOM=r-produto DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:emoji_button,wait:20,text:tada,wait:5,key:Enter,wait:20,tap:emoji_button,wait:40 ;;
      composer-attach) shot composer-attach "$theme" groups DECO_ROOM=r-produto DECO_COMPOSER_DEMO=attach-failed ;;
      # the boards and the doc (session-mock.py `boards`)
      reminders) shot reminders "$theme" boards DECO_ROOM=r-quadros DECO_SIDE=reminders DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      reminders-form) shot reminders-form "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:reminders_button,wait:40,tap:rem_new,wait:30 ;;
      reminders-refused) shot reminders-refused "$theme" boards-refuse DECO_ROOM=r-quadros DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:reminders_button,wait:40,tap:rem_open,wait:5,tap:rem_del,wait:30,tap:rem_confirm,wait:60 ;;
      reminders-delete) shot reminders-delete "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps \
        DECO_PROBE_STEPS=wait:90,tap:reminders_button,wait:40,tap:rem_del,wait:40 ;;
      reminders-empty) shot reminders-empty "$theme" boards DECO_ROOM=r-vazia DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:reminders_button,wait:40 ;;
      doc-mermaid) shot doc-mermaid "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      suggestion) shot suggestion "$theme" boards DECO_ROOM=r-quadros DECO_SUGGESTION=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      suggestion-asked) shot suggestion-asked "$theme" boards DECO_ROOM=r-quadros DECO_SUGGESTION=0 DECO_PROBE=steps DECO_PROBE_STEPS=wait:110,tap:suggestion_accept,wait:40 ;;
      profile) shot profile "$theme" boards DECO_ROOM=r-quadros DECO_PROFILE=ana DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      agent-page) shot agent-page "$theme" boards DECO_ROOM=r-quadros DECO_AGENT_PAGE=a_01 DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      agent-page-missing) shot agent-page-missing "$theme" boards DECO_ROOM=r-quadros DECO_AGENT_PAGE=a_none DECO_PROBE=steps DECO_PROBE_STEPS=wait:130 ;;
      decisions) shot decisions "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_more,wait:10,tap:doc_decisions,wait:40 ;;
      decisions-empty) shot decisions-empty "$theme" boards DECO_ROOM=r-vazia DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_more,wait:10,tap:doc_decisions,wait:40 ;;
      doc-versions) shot doc-versions "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_versions,wait:40 ;;
      doc-version) shot doc-version "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_versions,wait:20,tap:doc_version_1,wait:150 ;;
      doc-edit) shot doc-edit "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_edit,wait:40 ;;
      doc-hover) shot doc-hover "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,hover:doc_text,wait:40 ;;
      doc-click) shot doc-click "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_text,wait:40 ;;
      doc-esc) shot doc-esc "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,tap:doc_edit,wait:20,tap:doc_editor,wait:5,key:Escape,wait:40 ;;
      doc-quote) shot doc-quote "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,glide:doc_text@0.08,press,glide:doc_text@0.4,release,wait:40 ;;
      doc-quoted) shot doc-quoted "$theme" boards DECO_ROOM=r-quadros DECO_PROBE=steps DECO_PROBE_STEPS=wait:90,glide:doc_text@0.08,press,glide:doc_text@0.4,release,wait:5,tap:doc_quote,wait:10,hover:composer_quote,wait:40 ;;
      *) echo "unknown state: $state" >&2; fail=1 ;;
    esac
  done
done

[ $skipped -gt 0 ] && echo "$skipped prints skipped (SHOTS_BUDGET=$BUDGET s; run the rest locally)"

# one sheet with every print, labelled (the PR comment links it)
if [ ${#made[@]} -gt 0 ] && { command -v montage > /dev/null || command -v magick > /dev/null; }; then
  m=$(command -v magick > /dev/null && echo "magick montage" || echo montage)
  font=(); f=$(fc-match -f '%{file}' sans 2>/dev/null) && [ -f "$f" ] && font=(-font "$f")
  # ImageMagick's policy caps a picture at 16K pixels a side (Ubuntu's: "width or height exceeds limit"): two columns of
  # 800 while they fit, else smaller prints in a roughly square sheet
  n=${#made[@]} geo=800x506 cols=2 pts=18
  if [ $(( (n + 1) / 2 * 560 )) -gt 15000 ]; then
    geo=400x253 pts=12 cols=2
    while [ $(( (n + cols - 1) / cols * 290 )) -gt $(( cols * 424 )) ]; do cols=$((cols + 1)); done
  fi
  # each print shrunk on its own first: montage holds every input in memory, and the policy's cache is small
  # ("cache resources exhausted" with ~140 full-size prints)
  conv=$(command -v magick > /dev/null && echo magick || echo convert)
  thumbs=()
  mkdir -p "$WORK/thumbs"
  for f in "${made[@]}"; do
    t=$WORK/thumbs/$(basename "$f")
    $conv "$f" -resize "$geo" -depth 8 "$t" && thumbs+=("$t")
  done
  $m "${thumbs[@]}" -set label '%t' "${font[@]}" -pointsize $pts -depth 8 -geometry $geo+12+12 -tile ${cols}x -background '#e5e5e5' "$OUT/screenshots.png" \
    && echo "sheet $OUT/screenshots.png ($n prints, $cols columns)"
fi
exit $fail
