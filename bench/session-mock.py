"""A loopback stand-in for the deco.chat server's auth, for the expired-session checks. Fake tokens only.

mode refuse : every refresh is 400 invalid_grant (the refresh token is dead); everything else 401.
mode down   : the token endpoint is 503 (a server error, not an expired session); everything else 401.
mode relogin: like refuse, plus a working login (register, authorization_code) whose token opens /api/me, /realtime and
              the content API (POST /api/rpc: room.get, room.here, room.command).
mode rail   : the person's token (fake-new-access) is already good: /api/me lists rooms with news, waits on you (`u`
              waits and their `counts`), a busy agent, a call and a closed folder, for a picture of the rail's badges;
              more rooms than fit at a short DECO_SIZE, the last one busy with a red 1 (DECO_RAIL_END=1: the list's end).
mode inbox  : the person's token is good too: /api/me (three starred rooms), /api/inbox and /api/inbox/threads (open and done) carry the Pra você of 8/12 (your Claude's posts as
              `u` waits beside threads ready to close and tasks in review, an ask, a question); POST /api/waits/resolve
              and resolve-many answer ok, log their items and drop them; POST /api/smart-inbox answers the Inbox room
              (SMART_ID, room.get answers it as in mode smart), for scripts/screenshots.sh `pins*` (Pra você and Todas).
mode inbox-dismissed: mode inbox where Ana dismissed the thread e4's notifications: its waits stay in /api/me with
              `thread_dismissed: 1` and /api/inbox/threads leaves it out (decocms/chat src/rooms.ts, src/forYou.ts), for
              scripts/screenshots.sh `inbox-dismissed` (the thread is not in Pra você).
mode groups : the person's token is good: /api/me has rooms, DMs and two private group conversations (decocms/chat#1094:
              `group: 1`, `dm: 0`) mixed by their newest line, and `archived_dms`; room.get answers each with its own
              members; POST /api/groups logs its emails and answers {id, invited} (400 under two people), and the new
              group joins /api/me, for bench/groups.sh. GET /api/books/<id>/search answers a conversation's search
              (older lines than room.get loads, three a page) and logs it, for bench/dm-search.sh and bench/room-search.sh;
              the room Produto has a member who never wrote (QUIET: her search finds nothing, scripts/screenshots.sh);
              room.get of r-fechada is refused (-32001, not a member). GET /api/books/<id>/org answers the domain
              example.test (closed) and POST /api/books/<id>/members logs the invite and answers ok; Produto has an invite
              that waits (davi), for scripts/screenshots.sh `invite*` (the invite dialog).

mode pills  : the person's token is good: room.get answers a room where Ana's Claude posts a card with its links (a place in
              the room →, a site ↗), a card with buttons that Ana answered, and a question with choices, for
              bench/pills.sh (every button in a message is the same DS pill).
mode agents : the person's token is good: room.get answers a room where one agent of each kind posts (Claude, Codex, Gemini,
              Cursor, Copilot, OpenCode), one of them with a code block, for scripts/screenshots.sh `agents`.
mode app-share / app-share-public: a room with a chat-authored app attachment and a private/public share state;
              files.get lists the app and GET serves it, so the app opens in the panel (app-share-open*).
mode app-card : room r-apps: the card of an app (src/app_card.rs) from an upload and from app_open (a room app, as stored now
              and as the raw spec of an old message; a connection's app), an agent's own card with a button to an app, and
              thread e1 with long titles. files.get lists the room apps, uploaded by Bia; app_open is Ana's agent's.
mode doc-apps: the person's token is good: room r-docapps's doc embeds two room apps (apps/alto.html at its top,
              apps/baixo.html below the fold), for bench/doc-apps.sh (an embed first laid out off screen still opens).
mode chat-channel: one official receive-only channel with an attached room app and a normal DM in the sidebar.
mode smart  : the person's token is good: the new Inbox (src/smart_inbox.rs). POST /api/smart-inbox logs and answers the
              Inbox room's id (SMART_ID; SMART_SLOW=1 after 30 s, SMART_FAIL=1 a 500, SMART_DOWN=1 drops the connection);
              room.get of it answers the daily review in its chat and the doc "Hoje";
              /api/me has rooms, DMs and waits (Precisa de você), /api/inbox/threads the threads for Conversas, and
              /api/books/<id>/agents your agents with their plans' week (Claude on pace, Codex running out) and a
              computer with an agent that never joined (Ligar como), for scripts/screenshots.sh `smart*`.
              Its chat ends with chat's summary of the day (author ai, its card's state `inbox_brief`: 7 need you (6 in
              the card, one back after a dismissal), 3 look done, 3 stuck, 3 offered to "Dispensar N paradas…"), for
              scripts/screenshots.sh `brief*`; POST /api/smart-inbox/snooze, /api/smart-inbox/keep
              and /api/books/<id>/threads/<epic>/done log and answer ok; the triage's POST /api/smart-inbox/triage answers
              each row's Agora paragraph and POST /api/smart-inbox/triage/thread a thread of two days with more before it
              (triage_thread(): markdown, a list, an agent's reply), for `brief-triage*`. The Inbox is the conversation "chat"
              (decocms/chat#1379, src/inbox_chat.rs): an official notice copied from the chat channel (client_id
              chat-notice-…) comes after the summary, and /api/me has the chat channel (CHANNEL_ID) with
              that notice unread, for scripts/screenshots.sh `chat*`; POST /api/books/<id>/read logs and answers ok.
mode team   : mode groups, and the room Produto has six people (four online), GET /api/books/r-produto/agents answers
              everyone's agents (Ana's five, her Claude listening with its plan's usage and her Codex off, Bia's Claude,
              Caio's four, Edu's Claude seen hours ago) and the room's acks say Caio's Claude is doing a line, for
              scripts/screenshots.sh `team*` (Equipe's one row per person with their agents' chip, a chip's "Agents de
              <Nome>" card, the remove icon on a row's hover, and the "Adicionar agent" dialog).
mode status : mode groups, and GET /api/books/r-produto/agents answers Ana's agents on two computers, one per status
              of "Seus agents" (decocms/chat#1616): listening, reconnecting on its own (retries), couldn't reconnect
              (retries past RELAUNCH_MAX), Claude Code not installed (fail_reason missing, fail_detail win32), asleep.
mode smart-off: mode smart with none of your agents on (the sidebar foot's "Seu agent" without one).
mode foryou : the person's token is good: room.get of r-foryou-<n> answers a room with n open threads (n = 0, 1 or 3)
              where colleagues and Caio's Claude wrote and nothing is for Ana, and one done thread of hers, for
              scripts/screenshots.sh `for-you-*` (the room opens on its empty Pra você and the open-threads pill).
mode big    : the person's token is good: room.get answers a code review room the PR feed filled (the decentralized code
              review room, Dec 2026): BIG_THREADS threads (default 1400; 44% in review, 34% todo, 22% done), each with a short
              doc and the hook's line in main, the open ones with three lines each (as a room open sends them), for bench/big-room.sh (DECO_FRAMES).
              BIG_LONG=1 makes each thread line a ~800-character review; BIG_MAIN=<n> keeps n lines in main (60).
              BIG_ACKS=1 adds the reviewers' acks, as the real room has: one on each PR line in main and one on each
              thread line (an agent at work on every 7th), for live_ui `works`/`footers`.
mode heavy  : the person's token is good: a large account as Gui's (bench/cpu.ts --heavy): /api/me lists HEAVY_ROOMS rooms
              (default 40, a third with an agent at work), and room.get of any room answers 30 threads, the open one
              (h-open) with 200 markdown messages and a task in doing by Claude, 250 lines in main.
mode threads: like groups (the same /api/me), and room.get of r-produto answers a room with threads: two of Ana's, one
              of Bia's and one whose `can_kill` lets Ana and Caio delete it, the first open with two lines; room.command
              answers ok (THREADS_REFUSE=kill|rename refuses those, as a room without the right would; dismiss answers
              "thread changed"), a thread.dismiss with its `threadFollow`, for scripts/screenshots.sh `thread-*`
              (Deletar thread, Renomear thread, Dispensar notificações).
mode threads-paused: mode threads where Ana dismissed e1's notifications on another device: room.get's state has
              `dismissedThreads: ["e1"]`, for scripts/screenshots.sh `for-you-paused`.
mode threads-doing: mode threads where Ana's Claude is on e1's second task ("Fazendo agora", thread 99c40a62): the task
              in doing with its `doing` {at, by, name, kind} and a fresh ack `doing` on e1's line, for scripts/screenshots.sh
              `task-doing` (the task's row and the chat's "está fazendo: <task> · 2 de 3").
mode menus  : like rail, some rooms with a colour (neighbours of one colour, one alone), one starred, the folder with a
              colour; every POST /api/… is logged with its body and taken (MENUS_REFUSE=1: 403 forbidden), for
              scripts/screenshots.sh `room-menu`, `folder-menu`, `new-room` and `folder-settings`.
mode menus-new: mode menus where Ana made room-expiry an hour ago (/api/me `created_at`), with no icon, and her agent
              is on there (`agent_on`), for scripts/screenshots.sh `room-icon*` ("Dê uma cara pra esta sala", "Ícone da sala").
mode asks   : the person's token is good: room.get of r-ask-<what> answers a room where Ana's Claude waits on her (bash:
              one command; site: a URL, with "Aprovar sempre"; many: three at once; question: several picks; card: a ⏸ message
              that is not the hooks'; done: answered and closed ones, and her rules), and /api/me counts them in the foot, /api/inbox has the first.
              Each room.command is logged as "command <json>"; r-ask-norule is `site` in a room that refuses approveRule.add,
              and r-ask-nomsg `bash` in one that refuses msg.
              For bench/asks.sh and scripts/screenshots.sh `ask-*`.
mode review : mode asks where Ana's tasks are in review (t waits, "Pedido de ok", decocms/chat#1660): in the thread e1
              of r-pedido-um her Claude asks for the ok (message 4, the wait's `about.msg`), r-pedido-dois has two asks
              (4 and 6), r-pedido-semmsg a review with no ask (no `about`: no chip); chat goes on after them, so a jump
              scrolls. /api/inbox/threads has r-pedido-um's thread and POST /api/smart-inbox names SMART_ID (the Inbox
              opens: DECO_SMART=1). For scripts/screenshots.sh `review-*`.
mode busca  : the person's token is good: /api/me has four rooms and two DMs with ids a link accepts, room.get answers each
              (aurora000001 with the thread "Preparar a demo de sexta"; atalhos00001 with twelve threads, for ⌘1 to ⌘8) and
              refuses any other room (-32001, not a member); GET /api/search logs the words and finds nothing; POST
              /api/books/<id>/favorite logs and keeps the star, for scripts/screenshots.sh `palette-*` and `digits-hover`.
mode forward: like threads, with a conversation in r-produto to pick from: Ana's and Bia's lines, one with a picture and
              a PDF, a reminder and a deleted line (not to be picked). GET .../files/<id> serves the files
              (FORWARD_FAIL=<file id> fails that one; mode forward-fail fails the PDF), POST .../files takes an upload, POST .../forwarded the counts
              event, GET /api/search two threads of other rooms; all of them and each room.command are logged, for
              bench/forward.sh and scripts/screenshots.sh `forward-*`.
mode quote  : the person's token is good: room.get answers a long room whose newest line answers the twelfth (its quote
              bar goes up to it), with a Markdown file and a picture in the middle; GET /api/books/<room>/files/<id> serves
              them, for bench/quote-esc.sh (a quote's jump lands in the middle; Esc closes an expanded file).
mode boards : the person's token is good: room.get answers a room with a decision log, reminders (one running, one off, one
              whose schedule could not be read), a doc and one old version of it; r-vazia has none. room.command
              decision.del, reminder.enable, reminder.delete, doc.versions, doc.version and doc act and tell the room on
              the socket; mode boards-refuse answers them with an error, boards-silent says yes and tells nobody. POST
              /api/books/<room>/files reads a reminder (a text with no hour in it is refused, as the server does). For
              scripts/screenshots.sh `reminders*`, `decisions*` and `doc-*`.
mode linhas : the person's token is good: room.get answers a room with each kind of row the chat draws: a deploy and who
              joined (system lines, folded), a thread's card, a reply to an agent, a mention of Ana and a question that
              waits on her (/api/me `waits`), and a thread with two versions of a file and three pictures, for
              scripts/screenshots.sh `rows*` and `thread-files`.
mode files  : the person's token is good: room.get answers a room with the newest files only (`filesN` says there are
              more), room.command `files.get` the whole list (folders, a reminder's file with two versions; FILES_LIST=
              never = no list ever comes), pin.add / pin.del keep their pins, POST /api/books/<room>/files takes an
              upload and tells it on the socket (`fileAdd`), GET serves each file. r-vazia has no file. For
              scripts/screenshots.sh `files*` (Arquivos).
mode firstrun: the person's token is good: a brand-new account (onboarding paper cuts, scripts/onboarding-shots.sh).
              /api/me has no room (FR_ROOMS=n: n of them, 4 at most), /api/org/rooms FR_ORG company rooms (0 to 8), POST /api/me and
              /api/me/handle echo, POST /api/smart-inbox answers SMART_ID, and GET /api/books/<id>/agents one computer
              ("MacBook da Ana", or FR_MACHINE) with FR_KINDS: none (no agent), claude, both, nomachine (no computer
              yet), or late (Claude shows FR_LATE s after start). POST /api/books/<id>/room-agents logs and adds the
              agent as yours; it is online FR_ONLINE_AFTER s later (default 4; never: never online). FR_MINE=claude[,codex]:
              yours already (online, on, not listening: the foot's "Abrindo o Claude Code…").
mode broadcast: the person's token is good: Ana got two broadcasts ("Comunicados", decocms/chat#1380/#1381), each a
              thread in her DM with its sender, with one task she owns and no thread owner: Bia's (Feito, due in two
              days) is open, with its `c` wait in /api/me and /api/inbox; Caio's (Ciente, no due day) is done. For
              scripts/screenshots.sh `broadcast*`.
mode acoes  : the person's token is good: room.get of r-reacoes answers a conversation with reactions (in the order they
              were given), an agent's Markdown to answer and an edited message; r-votacao three polls (one to vote in,
              one of Ana's, one closed); r-escolhas a question of Bia's Claude; r-escolhas-seguidas three questions of Bia's
              Claude in a row, one with a reaction, then a card, each followed by its next line. room.command `react` and `vote` answer
              the room's event, `msg.edit` and `msg.delete` are refused (the box and the dialog stay), the rest is
              logged. For scripts/screenshots.sh `actions-*`.
mode midia  : the person's token is good: room.get of r-texto answers rich text (an agent's and a person's, read by Bia and
              Caio's Claude; no `seen`, as an older server), of r-lido-agentes and r-lido-pessoa a message read by
              Caio's Claude, and by Bia in another thread only or in main too (`seen`), of r-imagens pictures of three shapes and files (GET .../files/<id> serves them), of
              r-tabela and r-numeros the cards `table` and `area` of bench/cards.stored.json, for scripts/screenshots.sh
              `rich-text`, `receipts`, `media`, `card-*`. r-pedir: Ana's requests that agents took and went quiet on
              ("Pedir de novo": Caio's claude, her own claude switched off here, Caio's codex after two tries), for
              `resume`.

Usage (bench/session-expiry.sh runs it): python3 -I bench/session-mock.py <port-file> <log-file> <mode>
"""
import base64, hashlib, json, os, re, struct, sys, threading, time, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote

port_file, log_file, mode = sys.argv[1], sys.argv[2], sys.argv[3]
FORWARD_FAIL = "f-plano" if mode == "forward-fail" else os.environ.get("FORWARD_FAIL")
if mode == "forward-fail":
    mode = "forward"
# mode app-share-room-private: mode app-share where r-share is a Sala privada (/api/me `private: 1`, decocms/chat#1735)
SHARE_PRIVATE = mode == "app-share-room-private"
if SHARE_PRIVATE:
    mode = "app-share"
# mode inbox-dismissed: mode inbox where Ana dismissed the thread e4 ("Dispensar notificações", decocms/chat #1363)
DISMISSED = "e4" if mode == "inbox-dismissed" else None
if DISMISSED:
    mode = "inbox"
# mode threads-paused: mode threads where Ana already dismissed e1 elsewhere (the web): the room's state says it
THREADS_PAUSED = mode == "threads-paused"
if THREADS_PAUSED:
    mode = "threads"
# mode threads-doing: mode threads where Ana's Claude is doing e1's second task (its row and the chat's working block)
THREADS_DOING = mode == "threads-doing"
if THREADS_DOING:
    mode = "threads"
# mode smart-track: mode smart where Ana sent a broadcast: its tracking card in her Inbox (src/broadcast_track.rs)
TRACK = mode == "smart-track"
if TRACK:
    mode = "smart"
AGENTS_OFF = mode == "smart-off"
if AGENTS_OFF:
    mode = "smart"
BOARDS_SAY = mode.removeprefix("boards-") if mode.startswith("boards-") else ""
if BOARDS_SAY:
    mode = "boards"
# mode review: mode asks where Ana's tasks wait in review ("Pedido de ok", decocms/chat shared/reviewAsk.ts): t waits
# whose `about` says which agent asks, what it delivered and its link (a PR, a preview, none: an old row), one room two
REVIEW = mode == "review"
if REVIEW:
    mode = "asks"
# mode menus-new: mode menus where Ana made "Sala de teste" (room-expiry) an hour ago, with no icon, and her agent is on
# there: "Dê uma cara pra esta sala" over its chat and "Ícone da sala" with "Pedir opções" (src/room_icon.rs)
NEW_ROOM = mode == "menus-new"
# mode menus-icons: mode menus where room-expiry has a grey icon (no colour) and r-vendas a red one whose colour the
# server kept (`icon_tint`), and two archived rooms have one, for scripts/screenshots.sh `place-grey`, `place-icon` and
# `archived`
ICONS = mode == "menus-icons"
if ICONS:
    mode = "menus"
if NEW_ROOM:
    mode = "menus"
TEAM = mode == "team"
STATUS = mode == "status"
if TEAM or STATUS:
    mode = "groups"
NEW = "fake-new-access"
CHAT_CHANNEL_ID = "ch0123456789abcdef0123"
CHANNEL_HTML = b"<!doctype html><title>Retrospectiva</title><h1>Retrospectiva</h1>"
CHANNEL_FILE = {"id": "f-channel-app", "name": "apps/retrospectiva.html", "type": "text/html", "author": "ai", "size": len(CHANNEL_HTML)}
# mode firstrun: the agents added (POST room-agents), this computer's name and when the mock started
FIRSTRUN = {"mine": [{"id": "a0", "name": k, "kind": k, "machine": "m1", "machine_name": "MacBook da Ana", "on": True, "at": 0}
                    for k in filter(None, os.environ.get("FR_MINE", "").split(","))]}
FR_MACHINE = os.environ.get("FR_MACHINE", "MacBook da Ana")
STARTED = time.time()
lock = threading.Lock()


def log(line):
    with lock, open(log_file, "a") as f:
        f.write(line + "\n")


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def who(self):
        a = self.headers.get("authorization", "")
        return "new" if a == f"Bearer {NEW}" else ("old" if a else "none")

    def send(self, status, body):
        raw = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(raw)))
        self.send_header("connection", "close")
        self.end_headers()
        self.wfile.write(raw)
        self.close_connection = True

    def firstrun_post(self, body):
        """mode firstrun's writes; True when answered."""
        try:
            sent = json.loads(body or "{}")
        except ValueError:
            sent = {}
        if self.path == "/api/smart-inbox":
            log("POST /api/smart-inbox")
            self.send(200, {"id": SMART_ID})
        elif self.path.startswith("/api/books/") and self.path.endswith("/room-agents"):
            log(f"POST {self.path} {json.dumps(sent, sort_keys=True)}")
            with lock:
                FIRSTRUN["mine"].append({"id": f"a{len(FIRSTRUN['mine']) + 1}", "name": sent.get("name", "claude"),
                                         "kind": sent.get("kind", "claude"), "machine": sent.get("machine"),
                                         "machine_name": FR_MACHINE, "on": True, "at": time.time()})
            self.send(200, {"ok": True})
        elif self.path == "/api/me":
            self.send(200, {"name": sent.get("name", "Ana Teste")})
        elif self.path == "/api/me/handle":
            self.send(200, {"handle": sent.get("handle", "ana")})
        elif self.path == "/api/books/start":
            log(f"POST /api/books/start {sent.get('text', '')}")
            self.send(200, {"id": "r-nova"})
        elif self.path.startswith("/api/books/") and self.path.endswith("/request"):
            self.send(200, {"ok": True})
        else:
            return False
        return True

    def firstrun_get(self):
        """mode firstrun's reads; True when answered."""
        env = __import__("os").environ
        now = time.time()
        if self.path.startswith("/api/me") and not self.path.startswith("/api/me/"):
            titles = ["Sala de teste", "Lançamento do site", "Suporte", "Financeiro"]
            books = [{"id": "r-teste" if i == 0 else f"r-{i}", "title": t, "updated_at": int(now * 1000) - i} for i, t in enumerate(titles[:int(env.get("FR_ROOMS", "0") or 0)])]
            self.send(200, {"email": "ana@example.test", "name": "Ana Teste", "books": books, "waits": []})
        elif self.path.startswith("/api/org/rooms"):
            n = int(env.get("FR_ORG", "0"))
            rooms = [("Produto", 12), ("Marketing", 8), ("Vendas", 5), ("Suporte", 9), ("Eng", 20), ("Design", 4), ("Ops", 3), ("Financeiro", 2)][:n]
            self.send(200, {"rooms": [{"id": f"o{i}", "title": t, "people": p, "opened_by_name": "Bia"} for i, (t, p) in enumerate(rooms)]})
        elif self.path.startswith("/api/books/") and self.path.endswith("/agents"):
            k = env.get("FR_KINDS", "claude")
            if k == "late":
                k = "claude" if now - STARTED >= float(env.get("FR_LATE", "8")) else "none"
            kinds = {"none": {}, "claude": {"claude": "2.1.0"}}.get(k, {"claude": "2.1.0", "codex": "0.50.0"})
            machines = [] if k == "nomachine" else [{"id": "m1", "name": FR_MACHINE, "kind": "herdr-app", "online": True, "kinds": kinds}]
            after = env.get("FR_ONLINE_AFTER", "4")
            with lock:
                mine = [{**a, "online": after != "never" and now - a["at"] >= float(after)} for a in FIRSTRUN["mine"]]
            callable_ = [{"id": a["id"], "name": a["name"], "email": "ana@example.test", "source": "agent", "kind": a["kind"],
                          "on": True, "listening": a["online"] and not a["id"].startswith("a0")} for a in mine]
            self.send(200, {"mine": mine, "callable": callable_, "machines": machines, "roster": [], "claude_on": False})
        elif self.path.startswith("/auth/profile/"):
            self.send(200, {"handle": "ana", "name": "Ana Teste", "avatar": None, "public": True, "self": True})
        else:
            return False
        return True

    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(n)
        # the rail's ? menu (feedback.rs), in every mode: a print or a video, then the feedback, logged with its body
        # (FEEDBACK_REFUSE=<status>: the send is refused with it)
        if self.path in ("/api/feedback", "/api/feedback/files"):
            if self.who() != "new":
                log(f"POST {self.path} {self.who()}")
                return self.send(401, {"error": "unauthenticated"})
            if self.path.endswith("/files"):
                log(f"POST {self.path} new {unquote(self.headers.get('x-filename') or '')} {self.headers.get('content-type')} {n}")
                return self.send(200, {"ok": True, "id": "00112233445566aa"})
            log(f"POST {self.path} new {raw.decode()}")
            if os.environ.get("FEEDBACK_REFUSE"):
                return self.send(int(os.environ["FEEDBACK_REFUSE"]), {"error": "refused"})
            return self.send(200, {"ok": True, "inbox": SMART_ID})
        # mode review: the cube's Inbox (DECO_SMART=1) is SMART_ID, its room the asks' generic one
        if REVIEW and self.path == "/api/smart-inbox":
            return self.send(200, {"id": SMART_ID})
        # the runner's POST /folder: a path outside the home is refused as the runner does
        if TEAM and self.path.startswith("/folder?"):
            log(f"POST {self.path} {raw.decode()}")
            change = json.loads(raw or b"{}")
            for field in ("path", "profile"):
                if change.get(field) and not change[field].startswith("~/"):
                    return self.send(400, {"error": "outside", "field": field})
            folder = {"folder": "/Users/ana" + change["path"][1:]} if change.get("path") else {}
            return self.send(200, {**folder, "running": True})
        if mode == "midia" and self.path.startswith("/api/books/") and self.path.endswith("/bots"):
            # Adicionar bot: the token and the signing secret come once; "deploy" is a person's, so the bot is @deploy-bot
            log(f"POST {self.path} {raw.decode()}")
            body = json.loads(raw or b"{}")
            name = body.get("name", "")
            made = {"id": "fedcba9876543210", "name": name + "-bot" if name == "deploy" else name, "url": body.get("url", ""),
                    "created_by": "ana@example.test", "created_at": int(time.time() * 1000), "status": "active", "avatar_url": None,
                    "token": "dct_3f9a1c7e5b2d4086a1e9c3b7d5f2a804", "signing_secret": "whsec_7c2e9b4a1f6d3058e2c7a9b1d4f6e830"}
            if name == "deploy":
                made["asked"] = "deploy"
            return self.send(200, made)
        if mode == "boards" and self.path.startswith("/api/books/") and self.path.endswith("/files"):
            name = unquote(self.headers.get("x-filename") or "")
            log(f"POST {self.path} {self.who()} {name} {self.headers.get('content-type')} {raw.decode()}")
            return self.send(200, boards_upload(self.path.split("/")[3], name, raw.decode()))
        if mode == "files" and self.path.startswith("/api/books/") and self.path.endswith("/files"):
            name, ctype = unquote(self.headers.get("x-filename") or ""), self.headers.get("content-type") or ""
            log(f"POST {self.path} {self.who()} {name} {ctype} {n}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            meta = room_file(f"f-novo{len(ROOM_FILES)}", name, ctype, raw, "ana@example.test", 0)
            with lock:
                ROOM_FILES.insert(0, meta)
                PUSH.append({"book": self.path.split("/")[3], "event": {"t": "fileAdd", "file": meta}})
            return self.send(200, meta)
        if mode == "forward" and self.path.startswith("/api/books/") and self.path.endswith("/files"):
            name, ctype = unquote(self.headers.get("x-filename", "")), self.headers.get("content-type", "")
            log(f"UPLOAD {self.path} {self.who()} {name} {ctype} {n} {hashlib.sha1(raw).hexdigest()[:8]}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            return self.send(200, {"id": f"up-{name}", "name": name, "type": ctype, "size": n})
        body = raw.decode()
        if mode == "forward" and self.path.startswith("/api/books/") and self.path.endswith("/forwarded"):
            log(f"FORWARDED {self.path} {self.who()} {body}")
            return self.send(200, {"ok": True}) if self.who() == "new" else self.send(401, {"error": "unauthenticated"})
        if self.path == "/oauth/register":
            log("POST /oauth/register")
            return self.send(201, {"client_id": "fake-client-2"})
        if self.path == "/oauth/token":
            grant = parse_qs(body).get("grant_type", [""])[0]
            log(f"POST /oauth/token {grant}")
            if grant == "authorization_code" and mode == "relogin":
                return self.send(200, {"access_token": NEW, "refresh_token": "fake-new-refresh", "expires_in": 3600,
                                       "scope": "person offline_access", "token_type": "bearer"})
            if mode == "down":
                return self.send(503, {"error": "temporarily_unavailable"})
            return self.send(400, {"error": "invalid_grant", "error_description": "Invalid refresh token"})
        if mode == "firstrun" and self.who() == "new" and self.firstrun_post(body):
            return
        if mode == "inbox" and self.path in ("/api/waits/resolve", "/api/waits/resolve-many"):
            try:
                sent = json.loads(body)
            except ValueError:
                sent = {}
            items = sent.get("items", [sent]) if isinstance(sent, dict) else []
            log(f"POST {self.path} {self.who()} " + ",".join(f"{i.get('book_id')}/{i.get('ref')}" + (f"@{i['thread']}" if i.get("thread") else "") for i in items))
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            gone = {(i.get("book_id"), i.get("ref")) for i in items}
            with lock:
                INBOX["waits"] = [w for w in INBOX["waits"] if (w["book_id"], w["ref"]) not in gone]
            return self.send(200, {"ok": True})
        if mode == "rail" and (self.path == "/api/rail" or self.path.startswith("/api/rail/folders/")):
            # your rail's folders (the server's src/railFolders.ts): the whole rail, or one folder's name and colour
            try:
                sent = json.loads(body)
            except ValueError:
                sent = {}
            log(f"POST {self.path} {self.who()} {body}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            with lock:
                folders = {f["id"]: f for f in RAIL_ME["folders"]}
                if self.path == "/api/rail":
                    books = {b["id"]: b for b in RAIL_ME["books"]}
                    kept, pos = [], 0
                    for item in sent.get("items", []):
                        rooms = item.get("rooms") or [item.get("room")]
                        if item.get("folder"):
                            f = folders.get(item["folder"]) or {"id": item["folder"], "name": None, "tint": None}
                            f["position"] = pos + 1
                            kept.append(f)
                        for r in rooms:
                            pos += 1
                            if r in books:
                                books[r]["position"], books[r]["rail_folder"] = pos, item.get("folder")
                    RAIL_ME["folders"] = kept
                    return self.send(200, {"ok": True})
                f = folders.get(self.path.rsplit("/", 1)[1])
                if not f:
                    return self.send(404, {"error": "no folder"})
                f["name"], f["tint"] = sent.get("name"), sent.get("tint")
            return self.send(200, {"ok": True})
        if mode == "groups" and self.path == "/api/groups":
            try:
                emails = json.loads(body).get("emails", [])
            except (ValueError, AttributeError):
                emails = []
            log(f"POST /api/groups {self.who()} " + ",".join(emails))
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            if len(emails) < 2:
                return self.send(400, {"error": "A group needs two other people or more."})
            with lock:
                GROUPS_ME["books"].append(group_book("g-new000000", "", ["ana@example.test", *emails], 0))
            return self.send(200, {"id": "g-new000000", "invited": []})
        if mode == "groups" and self.path.startswith("/api/books/") and self.path.endswith("/members"):
            try:
                email = json.loads(body).get("email", "")
            except (ValueError, AttributeError):
                email = ""
            log(f"POST {self.path} {self.who()} {email}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            return self.send(200, {"ok": True})
        if mode == "smart" and (self.path in ("/api/smart-inbox/snooze", "/api/smart-inbox/keep") or (self.path.startswith("/api/books/") and self.path.endswith(("/done", "/read")))):
            # the summary's Adiar, Concluir and Não fechar (src/brief.rs), the chat channel read (src/inbox_chat.rs):
            # logged, answered ok
            log(f"POST {self.path} {self.who()} {body}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            return self.send(200, {"ok": True})
        if mode == "smart" and self.path == "/api/smart-inbox/triage":
            # the triage's Agora paragraphs (src/triage_thread.rs)
            log(f"POST {self.path} {self.who()} {body}")
            items = (json.loads(body or "{}").get("items") or [])
            return self.send(200, {"items": [triage_peek(i.get("book_id", ""), i.get("thread", "")) for i in items]})
        if mode == "smart" and self.path == "/api/smart-inbox/triage/thread":
            # the triage's thread preview (src/triage_thread.rs): the room's rows, their names, more before them
            log(f"POST {self.path} {self.who()} {body}")
            req = json.loads(body or "{}")
            return self.send(200, triage_thread(req.get("book_id", ""), req.get("thread", "")))
        if mode == "smart" and self.path == "/api/broadcasts/preview":
            # "Novo comunicado"'s live list (src/broadcast_compose.rs): the picks resolved, one left out of reach
            log(f"POST {self.path} {self.who()} {body}")
            return self.send(200, compose_preview(body))
        if mode == "smart" and self.path == "/api/broadcasts":
            log(f"POST {self.path} {self.who()} {body}")
            return self.send(200, {"id": "bc-new", "total": 3, "repeat": False})
        if mode == "smart" and self.path.startswith("/api/broadcasts/"):
            # the tracking card's Lembrar, Encerrar and Dispensar (src/broadcast_track.rs): logged, answered ok
            log(f"POST {self.path} {self.who()} {body}")
            if self.path.endswith("/nudge"):
                return self.send(200, {"nudged": 3, "next_at": int(time.time() * 1000) + 86400000})
            return self.send(200, {"ok": True})
        if mode == "smart" and self.path == "/api/smart-inbox":
            log(f"POST /api/smart-inbox {self.who()}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            # the Inbox's landing states: the answer late (SMART_SLOW: "Abrindo o Inbox…"), failed (SMART_FAIL) or
            # never (SMART_DOWN: the connection dropped, as offline)
            if os.environ.get("SMART_SLOW"):
                time.sleep(30)
            if os.environ.get("SMART_FAIL"):
                return self.send(500, {"error": "internal"})
            if os.environ.get("SMART_DOWN"):
                self.close_connection = True
                return
            return self.send(200, {"id": SMART_ID})
        if mode == "inbox" and self.path == "/api/smart-inbox":
            # the Inbox room for the Inbox's own shots in this mode (`pins*`): room.get of it answers smart_room()
            log(f"POST /api/smart-inbox {self.who()}")
            return self.send(200, {"id": SMART_ID})
        if mode == "menus" and self.path.startswith("/api/") and self.path != "/api/rpc":
            # what the room menu, the folder menu and the dialogs save: logged with its body, taken (MENUS_REFUSE: 403)
            log(f"POST {self.path} {self.who()} {body}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            if os.environ.get("MENUS_REFUSE"):
                return self.send(403, {"error": "forbidden"})
            if self.path.endswith("/favorite"):
                with lock:
                    for b in MENUS_ME["books"]:
                        if b["id"] == self.path.split("/")[3]:
                            b["favorite_at"] = int(time.time() * 1000) if json.loads(body).get("favorite") else None
            if self.path.startswith("/api/me/"):
                return self.send(200, json.loads(body))
            if self.path.endswith("/archive") and not os.environ.get("ARCHIVE_STUCK"):
                with lock:
                    MENUS_RESTORED[self.path.split("/")[3]] = 2
            return self.send(200, {"ok": True})
        if self.path == "/api/rpc":
            # the content API (docs/content-rpc.md): only the calls the app makes, with a room of its own
            try:
                call = json.loads(body)
            except ValueError:
                call = {}
            method = call.get("method", "") if isinstance(call, dict) else ""
            log(f"POST /api/rpc {method} {self.who()}")
            if self.who() != "new":
                return self.send(401, {"error": "unauthenticated"})
            if method == "room.get" and mode == "groups" and (call.get("params") or {}).get("room") == "r-fechada":
                # a room you are not in (bench/room-search.sh: the access page)
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32001, "message": "not a member"}})
            if method == "room.get" and mode == "busca":
                state = busca_room((call.get("params") or {}).get("room", ""))
                answer = {"result": state} if state else {"error": {"code": -32001, "message": "not a member"}}
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), **answer})
            if method == "room.get" and mode == "threads" and (call.get("params") or {}).get("room") == "r-produto":
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": threads_room()})
            if method == "room.get" and mode == "forward" and (call.get("params") or {}).get("room") == "r-produto":
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": forward_room()})
            if method == "room.command" and mode in ("threads", "forward"):
                cmd = ((call.get("params") or {}).get("command") or {})
                log(f"command {json.dumps(cmd, ensure_ascii=False, sort_keys=True)}")
                refuse = {"epic.kill": "kill", "epic.restore": "kill", "epic.rename": "rename"}.get(cmd.get("t", ""))
                if refuse and refuse in os.environ.get("THREADS_REFUSE", "").split(","):
                    return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32000, "message": "unknown epic"}})
                if cmd.get("t") == "thread.dismiss":
                    if "dismiss" in os.environ.get("THREADS_REFUSE", "").split(","):
                        return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32000, "message": "thread changed"}})
                    with lock:
                        THREADS_DISMISSED.add(cmd.get("id"))
                        dismissed = sorted(THREADS_DISMISSED)
                    return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": {"events": [{"t": "threadFollow", "dismissed": dismissed}]}})
            if method == "room.command" and mode == "boards":
                p = call.get("params") or {}
                cmd = p.get("command") or {}
                log(f"command {json.dumps(cmd, ensure_ascii=False, sort_keys=True)}")
                if BOARDS_SAY == "refuse" and cmd.get("t") in ("decision.del", "reminder.enable", "reminder.delete"):
                    return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32000, "message": "só quem criou pode mudar"}})
                boards_command(p.get("room"), cmd)
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": {"events": []}})
            if method == "room.command" and mode == "files":
                p = call.get("params") or {}
                cmd = p.get("command") or {}
                log(f"command {json.dumps(cmd, ensure_ascii=False, sort_keys=True)}")
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": {"events": files_command(p.get("room"), cmd)}})
            if method == "room.get" and mode in ("groups", "threads", "forward"):
                room = (call.get("params") or {}).get("room", "")
                with lock:
                    book = next((b for b in GROUPS_ME["books"] if b["id"] == room), None)
                now = int(time.time() * 1000)
                members = book["members"].split(",") if book else ["ana@example.test"]
                speakers = [m for m in members if m != QUIET]
                said = [(m, line) for m, line in zip(speakers[1:] + speakers[:1], ["Oi, gente! Bora alinhar a entrega?", "Eu topo, amanhã às 10?", "Fechado."])]
                result = {"t": "state", "me": "ana@example.test", "book": {"title": book["title"] if book else room, "owner": members[0]},
                          "messages": [{"id": 21 + i, "thread": "main", "author": who, "ts": now - (3 - i) * 60000, "text": text}
                                       for i, (who, text) in enumerate(said)],
                          "epics": [], "members": members, "names": {**NAMES, QUIET: "Fabi Rocha", "davi@example.test": "Davi Souza"}, "online": ["ana@example.test"], "doc": ""}
                if room == "r-produto":
                    # an invite that waits (the invite dialog's Convites pendentes)
                    result["pending"] = result["invited"] = ["davi@example.test"]
                if TEAM and room == "r-produto":
                    result.update(team_room(now))
            elif method == "room.get" and mode in ("smart", "inbox") and (call.get("params") or {}).get("room") == SMART_ID:
                result = smart_room()
            elif method == "room.get" and mode == "chat-channel" and (call.get("params") or {}).get("room") == CHAT_CHANNEL_ID:
                result = channel_room()
            elif method == "room.get" and mode == "pills":
                result = pills_room()
            elif method == "room.get" and mode == "agents":
                result = agents_room()
            elif method == "room.get" and mode == "boards":
                result = boards_room((call.get("params") or {}).get("room", ""))
            elif method == "room.get" and mode == "files":
                result = files_room((call.get("params") or {}).get("room", ""))
            elif method == "room.get" and mode == "acoes":
                result = actions_room((call.get("params") or {}).get("room", ""))
            elif method == "room.command" and mode == "acoes":
                cmd = (call.get("params") or {}).get("command") or {}
                log("command " + json.dumps(cmd, ensure_ascii=False, sort_keys=True))
                if cmd.get("t") in ("msg.edit", "msg.delete"):
                    return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32000, "message": "refused"}})
                result = {"events": actions_command(call["params"].get("room", ""), cmd)}
            elif method == "room.get" and mode == "midia":
                result = midia_room((call.get("params") or {}).get("room", ""))
            elif method == "room.get" and mode == "asks":
                result = asks_room((call.get("params") or {}).get("room", ""))
            elif method == "room.get" and mode in ("app-share", "app-share-public"):
                result = share_room()
            elif method == "room.get" and mode == "app-card":
                result = appcard_room()
            elif method == "room.get" and mode == "doc-apps":
                result = docapps_room()
            elif method == "room.get" and mode == "quote":
                result = quote_room()
            elif method == "room.get" and mode == "linhas":
                room = (call.get("params") or {}).get("room")
                result = notices_room() if room == "r-avisos" else news_room() if room == "r-novas" else rows_room()
            elif method == "room.get" and mode == "broadcast":
                result = broadcast_room((call.get("params") or {}).get("room", ""))
            elif method == "room.get" and mode == "heavy":
                result = heavy_room()
            elif method == "room.get" and mode == "big":
                result = big_room()
            elif method == "room.get" and mode == "foryou":
                result = foryou_room((call.get("params") or {}).get("room", ""))
            elif method == "room.get":
                # the room the script cached, as the server would send it
                now = int(time.time() * 1000)
                said = [("bia", "Bom dia! Subi a versão nova do app."), ("ana", "Valeu, vou testar agora."),
                        ("bia", "Me conta se o login segura depois de uma hora.")]
                result = {"t": "state", "me": "ana@example.test", "book": {"title": "Sala de teste", "owner": "ana@example.test"},
                          "messages": [{"id": i + 1, "thread": "main", "author": f"{who}@example.test", "ts": now, "text": text}
                                       for i, (who, text) in enumerate(said)],
                          "epics": [], "members": ["ana@example.test", "bia@example.test"],
                          "names": {"ana@example.test": "Ana Teste", "bia@example.test": "Bia Teste"},
                          "online": ["ana@example.test"], "doc": "# Sala de teste\n\nDe volta, ao vivo."}
                # mode smart: the room's Pra você threads (SMART_THREADS) are its threads, each with its line, so one
                # opened beside the Inbox is a thread (⌘⇧E, bench/inbox-done.sh)
                if mode == "smart":
                    mine = [t for t in SMART_THREADS if t["book_id"] == (call.get("params") or {}).get("room")]
                    result["epics"] = [{"id": t["thread"], "title": t["title"], "owner": t["creator"], "status": "doing",
                                        "created": t["ts"], "last": t["ts"], "from_msg": 1, "tasks": []} for t in mine]
                    result["messages"] += [{"id": 10 + i, "thread": t["thread"], "author": t["last"]["author"], "ts": t["ts"],
                                            "text": t["last"]["text"]} for i, t in enumerate(mine)]
                # a room archived for everyone (shared/roomArchive.ts): the banner and the read-only composer
                if (call.get("params") or {}).get("room") == "room-archived":
                    result["book"]["archived"] = {"at": now - 2 * 86400000, "by": "bia@example.test"}
            elif method == "room.here":
                result = {"online": TEAM_ONLINE if TEAM and (call.get("params") or {}).get("room") == "r-produto" else ["ana@example.test"]}
            elif method == "room.command":
                cmd = (call.get("params") or {}).get("command") or {}
                if mode == "asks" and not str(cmd.get("t", "")).startswith(("thread.", "typing.", "seen", "presence", "doc.versions", "older")):
                    log("command " + json.dumps(cmd, ensure_ascii=False, sort_keys=True))
                    if (call["params"].get("room"), cmd.get("t")) in (("r-ask-norule", "approveRule.add"), ("r-ask-nomsg", "msg")):
                        return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32000, "message": "refused"}})
                if mode == "doc-apps" and cmd.get("t") == "files.get":
                    result = {"events": [{"t": "files", "files": DOCAPPS_FILES}]}
                elif mode == "app-card" and cmd.get("t") == "files.get":
                    result = {"events": [{"t": "files", "files": APPCARD_FILES}]}
                elif mode in ("app-share", "app-share-public") and cmd.get("t") == "files.get":
                    result = {"events": [{"t": "files", "files": share_room()["files"]}]}
                elif mode == "chat-channel" and (call.get("params") or {}).get("room") == CHAT_CHANNEL_ID and cmd.get("t") == "files.get":
                    result = {"events": [{"t": "files", "files": [CHANNEL_FILE]}]}
                else:
                    result = {"events": []}
            else:
                return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "error": {"code": -32601, "message": "method not found"}})
            return self.send(200, {"jsonrpc": "2.0", "id": call.get("id"), "result": result})
        if mode == "busca" and self.path.startswith("/api/books/") and self.path.endswith("/favorite") and self.who() == "new":
            on = bool(json.loads(body or "{}").get("favorite"))
            log(f"POST {self.path} {on}")
            with lock:
                for b in BUSCA_ME["books"]:
                    if b["id"] == self.path.split("/")[3]:
                        b["favorite_at"] = int(time.time() * 1000) if on else None
            return self.send(200, {"ok": True})
        log(f"POST {self.path} {self.who()}")
        self.send(401, {"error": "unauthenticated"})

    def do_GET(self):
        who = self.who()
        log(f"GET {self.path} {who}")
        # "Novidades" (feedback.rs): the newest release's notes, bench/update-notes.json's
        if self.path == "/api/tray/latest":
            with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "update-notes.json"), encoding="utf-8") as f:
                notes = json.loads(f.read().replace("{next}", "1.12.0").replace("{app}", "1.11.0"))
            return self.send(200, {"version": "1.12.0", "tag": "v1.12.0", "assets": {}, "notes": notes})
        # the runner's /where (no session: it is local) (DECO_RUNNER=origin): this computer is m1, the room's folder the empty one it made
        if TEAM and self.path.startswith("/where?"):
            return self.send(200, {"folder": "/Users/ana/deco-chat/produto", "home": "/Users/ana", "how": "slug", "machine": "m1", "profile": "",
                                   "suggestions": ["/Users/ana/Projects/site", "/Users/ana/Projects/app-produto", "/Users/ana/work/api"]})
        # X's pictures come without the session (tweets.rs asks them as the web's <img>)
        if mode == "midia" and self.path.startswith("/tweet-pic/"):
            raw = png(64, 64) if self.path.endswith("avatar") else png(480, 270)
            self.send_response(200)
            self.send_header("content-type", "image/png")
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            self.close_connection = True
            return
        if ICONS and re.fullmatch(r"/api/books/[a-z-]*/icon(\?.*)?", self.path):
            raw = flat_png((226, 88, 34) if "vendas" in self.path else (150, 150, 150))
            self.send_response(200)
            self.send_header("content-type", "image/png")
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            self.close_connection = True
            return
        # an agent's own picture (agents.picture): the room's `agent-avatar/<id>`; in `agents` its roster gives Ana's
        # claude one, in TEAM her first agent has one
        if (mode == "agents" or TEAM) and "/agent-avatar/" in self.path:
            raw = png(64, 64)
            self.send_response(200)
            self.send_header("content-type", "image/png")
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            self.close_connection = True
            return
        if mode == "agents" and self.path.startswith("/api/books/") and self.path.endswith("/agents"):
            return self.send(200, {"mine": [], "callable": [], "machines": [], "claude_on": True,
                                   "roster": [{"agent_id": "a_pic", "email": "ana@example.test", "name": "claude", "kind": "claude", "avatar": 3}]})
        if who != "new":
            return self.send(401, {"error": "unauthenticated"})
        if self.headers.get("upgrade", "").lower() == "websocket":
            key = self.headers["sec-websocket-key"]
            accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            self.wfile.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                              f"Sec-WebSocket-Accept: {accept}\r\n\r\n").encode())
            self.wfile.flush()
            self.connection.settimeout(1)
            end = time.time() + 120  # held open (never longer than the test)
            while time.time() < end:
                queue = BOARDS_PUSH if mode == "boards" else PUSH
                while mode in ("boards", "files") and queue:
                    event = json.dumps({"method": "live", "params": queue.pop(0)}).encode()
                    self.wfile.write(b"\x81" + (bytes([len(event)]) if len(event) < 126 else b"\x7e" + struct.pack(">H", len(event))) + event)
                    self.wfile.flush()
                try:
                    if not self.connection.recv(4096):
                        break
                except TimeoutError:
                    continue
                except OSError:
                    break
            self.close_connection = True
            return
        if mode == "firstrun" and self.firstrun_get():
            return
        if mode == "app-card" and self.path.startswith("/api/share?book=r-apps&fid="):
            return self.send(200, {"link": None})
        if mode in ("app-share", "app-share-public") and self.path == "/api/share?book=r-share&fid=f-report":
            token = "a" * 43
            link = {"url": f"http://{self.headers['host']}/s/{token}", "token": token}
            return self.send(200, {"link": link if mode == "app-share-public" else None})
        if mode in ("app-share", "app-share-public") and self.path == "/api/books/r-share/files/f-report":
            raw = b"<!doctype html><title>Retrospectiva</title><h1>Retrospectiva</h1>"
            self.send_response(200)
            self.send_header("content-type", "text/html; charset=utf-8")
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            return
        if mode == "doc-apps" and self.path.startswith("/api/books/r-docapps/files/"):
            html = DOCAPPS_HTML.get(self.path.rsplit("/", 1)[1])
            if html is None:
                return self.send(404, {"error": "not found"})
            raw = html.encode()
            self.send_response(200)
            self.send_header("content-type", "text/html; charset=utf-8")
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            return
        if mode == "chat-channel" and self.path == f"/api/books/{CHAT_CHANNEL_ID}/files/{CHANNEL_FILE['id']}":
            self.send_response(200)
            self.send_header("content-type", "text/html")
            self.send_header("content-length", str(len(CHANNEL_HTML)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(CHANNEL_HTML)
            self.close_connection = True
            return
        if mode == "forward" and self.path.startswith("/api/search"):
            return self.send(200, forward_search(self.path))
        if mode == "midia" and self.path.startswith("/api/tweets/"):
            # a post on X (tweets.rs, web TweetCard): its pictures from this mock too
            base = f"http://127.0.0.1:{self.server.server_port}"
            return self.send(200, {"id": "1869", "url": "https://x.com/deco_cx/status/1869", "ts": int(time.time() * 1000),
                                   "text": "O deco.chat agora mostra posts do X direto na conversa.",
                                   "author": {"name": "deco.cx", "handle": "deco_cx", "avatar": f"{base}/tweet-pic/avatar"},
                                   "media": [{"kind": "photo", "url": f"{base}/tweet-pic/a", "width": 960, "height": 540},
                                             {"kind": "photo", "url": f"{base}/tweet-pic/b", "width": 960, "height": 540}]})
        if mode == "midia" and self.path == "/api/books/r-pedir/agents":
            # "Ligar claude": Ana's claude is off in r-pedir (live_ui resume, agents.rs own_row)
            ana = "ana@example.test"
            claude = {"id": "a_ana_claude", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana",
                      "managed": True, "online": True, "on": False, "listening": False}
            return self.send(200, {"mine": [claude], "machines": [{"id": "m1", "name": "MacBook da Ana", "online": True, "kinds": {"claude": "2.1.0"}}],
                                   "callable": [{"id": claude["id"], "email": ana, "source": "agent", "name": "claude", "kind": "claude", "on": False, "listening": False}],
                                   "roster": [{"agent_id": "a_ana_claude", "email": ana, "name": "claude", "kind": "claude"},
                                              {"agent_id": "a_caio_claude", "email": "caio@example.test", "name": "claude", "kind": "claude"},
                                              {"agent_id": "a_caio_codex", "email": "caio@example.test", "name": "codex", "kind": "codex"}],
                                   "claude_on": False})
        if mode == "midia" and self.path.startswith("/api/books/") and self.path.endswith("/bots"):
            return self.send(200, {"bots": [{"id": "0123456789abcdef", "name": "deploys", "created_by_name": "Ana Teste", "created_at": int(time.time() * 1000) - 30 * 86_400_000}]})
        if mode == "midia" and self.path.startswith("/api/books/") and "/files/" in self.path:
            size = {"f-larga": (960, 540), "f-alta": (300, 600), "f-pequena": (120, 80)}.get(self.path.rsplit("/", 1)[-1])
            raw, ctype = (png(*size), "image/png") if size else (b"nota de teste", "text/plain")
            if self.path.endswith("/f-avif"):
                raw, ctype = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "picture.avif"), "rb").read(), "image/avif"
            if self.path.endswith("/f-video"):
                raw, ctype = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "video.mp4"), "rb").read(), "video/mp4"
            self.send_response(200)
            self.send_header("content-type", ctype)
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            self.close_connection = True
            return
        if mode in ("quote", "linhas", "forward", "files") and self.path.startswith("/api/books/") and "/files/" in self.path:
            fid = self.path.rsplit("/", 1)[-1].split("?")[0]
            if mode == "forward" and fid == FORWARD_FAIL:
                return self.send(500, {"error": "storage"})
            if mode == "files":
                raw, ctype = FILE_BYTES.get(fid, b""), next((f["type"] for f in ROOM_FILES + EMBED_FILES if f["id"] == fid), "text/plain")
            else:
                raw, ctype = (FORWARD_PNG if mode == "forward" else QUOTE_PNG, "image/png") if fid.startswith("f-print") else (b"%PDF-1.4 plano de teste", "application/pdf") if fid == "f-plano" else (QUOTE_MD.encode(), "text/markdown")
            self.send_response(200)
            self.send_header("content-type", ctype)
            self.send_header("content-length", str(len(raw)))
            self.send_header("connection", "close")
            self.end_headers()
            self.wfile.write(raw)
            self.close_connection = True
            return
        if mode == "asks" and self.path.startswith("/api/books/") and self.path.endswith("/agents"):
            return self.send(200, asks_agents())
        if mode == "asks" and self.path.startswith("/api/inbox/threads"):
            return self.send(200, {"threads": [review_thread() if REVIEW else asks_thread()], "next": None})
        if mode == "asks" and self.path.startswith("/api/inbox"):
            return self.send(200, {"waits": asks_me()["waits"][:1], "mentions": [], "tasks": [], "threads": []})
        if mode == "asks" and self.path.startswith("/api/me") and self.path != "/api/me/logins":
            return self.send(200, asks_me())
        if mode == "smart" and self.path.startswith("/api/broadcasts/domains"):
            log(f"GET {self.path} {self.who()}")
            return self.send(200, {"domains": ["example.test"]})
        if mode == "smart" and self.path.startswith("/api/broadcasts/people"):
            log(f"GET {self.path} {self.who()}")
            return self.send(200, {"people": [{"email": "duda@example.test", "name": "Duda Lima", "avatar": None}]})
        if mode == "smart" and self.path.startswith("/api/broadcasts/"):
            log(f"GET {self.path} {self.who()}")
            return self.send(200, track_detail())
        if mode == "smart" and self.path.startswith("/api/inbox/threads"):
            return self.send(200, {"threads": SMART_THREADS, "next": None})
        if mode == "smart" and self.path.startswith(f"/api/books/{SMART_ID}/search"):
            # "demora" never comes back in time (the skeleton), "falhou" fails (the error with Tentar de novo)
            if "q=demora" in self.path:
                log(f"SEARCH {SMART_ID} q=demora (held)")
                time.sleep(90)
            if "q=falhou" in self.path:
                log(f"SEARCH {SMART_ID} q=falhou -> 500")
                return self.send(500, {"error": "search failed"})
            return self.send(200, smart_search(self.path))
        if mode == "smart" and self.path.startswith("/api/me"):
            return self.send(200, SMART_ME)
        if mode == "smart" and self.path.startswith("/api/books/") and self.path.endswith("/agents"):
            return self.send(200, smart_agents())
        if mode == "smart" and self.path.startswith("/api/books/") and self.path.endswith("/org"):
            return self.send(200, {})
        if mode == "busca" and self.path.startswith("/api/search"):
            return self.send(200, {"rooms": 4, "epics": [], "messages": [], "failed": 0})
        if mode == "busca" and self.path.startswith("/api/me"):
            with lock:
                return self.send(200, BUSCA_ME)
        if TEAM and self.path == "/api/books/r-produto/agents":
            return self.send(200, team_agents())
        if STATUS and self.path == "/api/books/r-produto/agents":
            return self.send(200, status_agents())
        if mode == "threads" and self.path.startswith("/api/books/") and self.path.endswith("/agents"):
            return self.send(200, threads_agents())
        if mode == "groups" and self.path.startswith("/api/books/") and self.path.endswith("/org"):
            return self.send(200, {"domain": "example.test", "org": None})
        if mode in ("groups", "threads", "busca", "forward") and self.path.startswith("/api/inbox"):
            return self.send(200, {"waits": [], "mentions": [], "tasks": [], "threads": []})
        if mode == "groups" and self.path.startswith("/api/books/") and "/search" in self.path:
            return self.send(200, conversation_search(self.path))
        if mode in ("groups", "threads", "forward") and self.path.startswith("/api/me"):
            with lock:
                return self.send(200, GROUPS_ME)
        if mode == "broadcast" and self.path.startswith("/api/inbox/threads"):
            return self.send(200, {"threads": [], "next": None})
        if mode == "broadcast" and self.path.startswith("/api/inbox"):
            return self.send(200, {"waits": BROADCAST_ME["waits"], "mentions": [], "tasks": [], "threads": []})
        if mode == "broadcast" and self.path.startswith("/api/me") and self.path != "/api/me/logins":
            return self.send(200, BROADCAST_ME)
        if mode == "inbox" and self.path.startswith("/api/inbox/threads"):
            # ?limit=: a page of the open ones; without it the done ones follow (decocms/chat src/rooms.ts inboxThreads)
            return self.send(200, {"threads": INBOX_THREADS[0], "next": None} if "limit=" in self.path else {"threads": INBOX_THREADS[0] + INBOX_THREADS[1]})
        if mode == "inbox" and self.path.startswith("/api/inbox"):
            return self.send(200, INBOX)
        # Configurações (src/settings.rs, scripts/screenshots.sh `settings`): your sign-ins, agents and profile
        day = 86_400_000
        now = int(time.time() * 1000)
        if self.path == "/api/me/logins":
            return self.send(200, {"logins": [{"method": "studio", "last": now - day, "n": 41},
                                              {"method": "github", "last": now - 12 * day, "n": 3}]})
        if self.path == "/api/agents":
            return self.send(200, {"last_used": now - 3600_000, "agents": [
                {"id": "g1", "client": "Claude Code", "connected_at": now - 30 * day, "used_at": now - 3600_000},
                {"id": "g2", "client": "Claude Code", "connected_at": now - 60 * day, "used_at": now - 20 * day},
                {"id": "g3", "client": "Codex", "connected_at": now - 2 * day, "used_at": None}]})
        if self.path == "/api/archived" and mode == "menus":
            with lock:
                return self.send(200, menus_archived())
        if mode == "boards" and self.path.startswith("/api/books/") and self.path.endswith(("/org", "/agents")):
            return self.send(200, {} if self.path.endswith("/org") else {"agents": []})
        if self.path.startswith("/api/books/") and "/connections/" in self.path and "/ui?" in self.path:
            # apps.signin: the app's server wants you signed in there (ConnectionError `sign_in`), not the session's 401
            return self.send(401, {"error": "entre no rituals.example.com", "sign_in": True})
        if self.path.startswith("/api/books/") and self.path.endswith("/connections"):
            return self.send(200, {"connections": [
                {"id": "a1b2c3d4e5f6", "title": "Rituals", "host": "rituals.example.com", "scope": "room", "owner": "ana@example.com",
                 "mine": True, "signed_in": True, "tools": [{"name": "board"}, {"name": "list"}],
                 "apps": [{"tool": "board", "title": "Quadro", "description": "O quadro de rituais da semana", "screen": True}]}]})
        if self.path.startswith("/api/books/") and self.path.endswith("/sandboxes"):
            return self.send(200, {"connected": True, "claude": False, "sandboxes": [
                {"id": "sb1", "name": "api", "vm_id": "vm1", "ready": True, "state": "running", "created_at": now - day, "rate": 0.13, "cost": 2.47},
                {"id": "sb2", "name": None, "vm_id": "vm2", "ready": False, "state": "paused", "created_at": now - 2 * day, "rate": 0.0, "cost": 0.0,
                 "cost_unknown": True, "error": "setup: npm install falhou", "log": "$ npm install\nnpm ERR! network"}]})
        if self.path.startswith("/auth/agent/"):
            # AgentResult (the /a/<id> page); `a_none`: not found
            if self.path.endswith("/a_none"):
                return self.send(404, {"error": "not found"})
            return self.send(200, {"id": self.path.rsplit("/", 1)[-1], "name": "claude", "full": "ana-claude", "kind": "claude", "owner": "ana@example.test"})
        if self.path.startswith("/auth/profile/"):
            return self.send(200, {"handle": "ana", "name": "Ana Teste", "avatar": None, "public": True, "self": True,
                                   "since": now - 90 * day,
                                   "totals": {"tokens": 48_000_000, "messages": 1200, "deploys": 30, "limits": 4},
                                   "days": [{"day": time.strftime("%Y-%m-%d", time.gmtime((now - (29 - i) * day) / 1000)),
                                             "tokens": [0, 2, 5, 1, 0, 8, 3][i % 7] * 300_000} for i in range(30)],
                                   "limits": {"five_hour": {"p": 42, "r": int(now / 1000) + 7200}, "seven_day": {"p": 86, "r": int(now / 1000) + 3 * 86400}},
                                   "hits": [{"kind": "five_hour", "at": now - 5 * day}]})
        if self.path.startswith("/api/me"):
            if SHARE_PRIVATE:
                return self.send(200, {"email": "ana@example.test", "name": "Ana Teste", "waits": [], "books": [
                    {"id": "r-share", "title": "Produto", "owner": "ana@example.test", "private": 1, "updated_at": now}]})
            if mode == "chat-channel":
                return self.send(200, channel_me())
            if mode == "inbox":
                return self.send(200, {**INBOX_ME, "waits": INBOX["waits"]})
            if mode == "menus":
                with lock:
                    return self.send(200, MENUS_ME)
            if mode == "linhas":
                # r-novas (thread-card-news): read up to 9, before the threads' news
                return self.send(200, {"email": "ana@example.test", "name": "Ana Teste", "books": [
                    {"id": "r-novas", "title": "Cartões", "position": 1, "created_at": 1, "updated_at": now, "last_human_id": 16,
                     "last_agent_id": 0, "read_id": 9, "owner": "ana@example.test"}], "waits": [
                    {"book_id": "r-linhas", "room": "Sala de teste", "ref": "m14", "thread": "main", "author": "bia@example.test",
                     "author_name": "Bia Teste", "text": "Posso fechar com o fornecedor hoje?", "ts": now}]})
            if mode == "heavy":
                return self.send(200, heavy_me())
            return self.send(200, RAIL_ME if mode == "rail" else {"email": "ana@example.test", "name": "Ana Teste", "books": [], "waits": []})
        self.send(404, {"error": "not found"})


DOCAPPS_HTML = {
    f"f-{n}": f"<!doctype html><meta name=color-scheme content='light dark'><style>body{{margin:0;font:600 28px system-ui;"
              f"display:grid;place-items:center;height:100vh;background:{bg};color:#fff}}</style><body>{n}: carregou"
    for n, bg in (("alto", "#257de0"), ("baixo", "#00a888"))
}
DOCAPPS_FILES = [{"id": f"f-{n}", "name": f"apps/{n}.html", "type": "text/html", "author": "ai", "size": len(DOCAPPS_HTML[f"f-{n}"])}
                 for n in ("baixo", "alto")]


def docapps_room():
    ana = "ana@example.test"
    filler = "\n\n".join(f"Parágrafo {i} do doc, para empurrar o segundo app para baixo da dobra." for i in range(1, 31))
    return {"t": "state", "me": ana, "book": {"title": "Benchmarks", "owner": ana}, "members": [ana],
            "names": {ana: "Ana Teste"}, "online": [ana], "files": DOCAPPS_FILES, "epics": [],
            "messages": [{"id": 1, "thread": "main", "author": ana, "ts": int(time.time() * 1000), "text": "Os dois apps estão no doc."}],
            "doc": f"# Benchmarks\n\n[[app:room/alto]]\n\n```card\n{json.dumps(DOCAPPS_CARD)}\n```\n\n{filler}\n\n[[app:room/baixo]]\n\nFim."}


# a doc card's "Abrir ao lado" LinkButton: `#app:room/<name>` opens that room app beside the doc (probe tap card_link)
DOCAPPS_CARD = {"root": "c", "elements": {
    "c": {"type": "Card", "props": {"title": "Abrir ao lado"}, "children": ["a"]},
    "a": {"type": "Actions", "props": {}, "children": ["l"]},
    "l": {"type": "LinkButton", "props": {"label": "Baixo", "url": "#app:room/baixo"}, "children": []}}}


def share_room():
    ana = "ana@example.test"
    now = int(time.time() * 1000)
    file = {"id": "f-report", "name": "apps/retrospectiva.html", "type": "text/html", "author": "ai", "size": 140}
    return {"t": "state", "me": ana, "book": {"title": "Produto", "owner": ana}, "members": [ana],
            "names": {ana: "Ana Teste"}, "files": [file], "epics": [],
            "messages": [{"id": 1, "thread": "main", "author": "ai", "ts": now - 60000,
                          "text": "A retrospectiva já está pronta.", "files": [file]},
                         {"id": 2, "thread": "main", "author": ana, "ts": now,
                          "text": "Obrigado, @vibe!"}]}


APPCARD_LONG = "acompanhamento-semanal-das-entregas-do-time-de-produto-2026"
APPCARD_FILES = [{"id": fid, "name": f"apps/{name}.html", "type": "text/html", "author": "bia@example.test", "size": 140, "ts": ts}
                 for fid, name, ts in (("f-painel", "painel", 2000), ("f-longo", APPCARD_LONG, 1000))]


def app_open_card(title, meta, ref, stored=True):
    """The card app_open posts (decocms/chat shared/appCard.ts appOpenCard): `stored` as cardOf normalizes it, else the raw spec."""
    text = {"content": meta, "style": "muted"} if stored else {"text": meta, "style": "muted"}
    return json.dumps({"root": "c", "elements": {
        "c": {"type": "Card", "props": {"title": title}, "children": ["t", "a"]},
        "t": {"type": "Text", "props": text, **({"children": []} if stored else {})},
        "a": {"type": "Actions", "children": ["b"], **({"props": {}} if stored else {})},
        "b": {"type": "LinkButton", "props": {"label": f"Abrir {title}", "url": f"#app:{ref}"}, **({"children": []} if stored else {})}}})


def appcard_room():
    now, ana, bia = int(time.time() * 1000), "ana@example.test", "bia@example.test"
    own = json.dumps({"root": "c", "elements": {
        "c": {"type": "Card", "props": {"title": "Painel atualizado"}, "children": ["t", "a"]},
        "t": {"type": "Text", "props": {"content": "3 entregas, 1 bloqueio. Veja no painel.", "style": "muted"}, "children": []},
        "a": {"type": "Actions", "props": {}, "children": ["b"]},
        "b": {"type": "LinkButton", "props": {"label": "Ver painel", "url": "#app:room/painel"}, "children": []}}})
    room_app = lambda name, stored=True: app_open_card(name, f"apps/{name}.html · app da sala", f"room/{name}", stored)
    long = "Acompanhamento semanal das entregas do time de produto e dos pedidos em aberto"
    agent = {"author": ana, "kind": "agent", "agent_name": "claude"}
    lines = [("main", {"author": bia, "kind": "agent", "agent_name": "claude", "text": "Subi o painel.", "files": [APPCARD_FILES[0]]}),
             ("main", {**agent, "text": "Abri o painel (app da sala).", "card": room_app("painel")}),
             ("main", {**agent, "text": "Abri o painel (mensagem antiga).", "card": room_app("painel", False)}),
             ("main", {**agent, "text": "Abri o quadro (app de uma conexão).", "card": app_open_card("Quadro", "Rituals · app de ana", "a1b2c3d4e5f6/board?semana=1")}),
             ("main", {**agent, "text": "Um card meu.", "card": own}),
             ("e1", {"author": bia, "text": "O app da semana.", "files": [APPCARD_FILES[1]]}),
             ("e1", {**agent, "text": "Abri o app.", "card": room_app(APPCARD_LONG)}),
             ("e1", {**agent, "text": "E o da conexão.", "card": app_open_card(long, "Rituals · app da sala", "a1b2c3d4e5f6/board")})]
    return {"t": "state", "me": ana, "book": {"title": "Produto", "owner": ana}, "members": [ana, bia],
            "names": {ana: "Ana Teste", bia: "Bia Teste"}, "files": APPCARD_FILES[:1], "filesN": 2,
            "epics": [{"id": "e1", "title": "App da semana", "owner": ana, "status": "doing", "created": now - 600000, "last": now, "tasks": []}],
            "messages": [{"id": i + 1, "thread": t, "ts": now - (len(lines) - i) * 60000, "text": "", **m} for i, (t, m) in enumerate(lines)]}


def channel_me():
    ana = "ana@example.test"
    bia = "bia@example.test"
    now = int(time.time() * 1000)
    return {"email": ana, "name": "Ana Teste", "waits": [], "books": [
        {"id": CHAT_CHANNEL_ID, "title": "chat", "owner": ana, "members": ana,
         "updated_at": now, "last_human_id": 2, "last_by": "ai", "last_text": "Sua retrospectiva está pronta."},
        {"id": "dm0123456789abcdef0123", "dm": 1, "owner": ana, "members": f"{ana},{bia}",
         "peer_name": "Bia Teste", "updated_at": now - 60000, "last_by": bia, "last_text": "Até amanhã."},
    ]}


def channel_room():
    ana = "ana@example.test"
    now = int(time.time() * 1000)
    return {"t": "state", "me": ana, "book": {"title": "chat", "owner": ana}, "members": [ana],
            "names": {ana: "Ana Teste"}, "files": [CHANNEL_FILE], "epics": [],
            "messages": [
                {"id": 1, "thread": "main", "author": "ai", "ts": now - 60000,
                 "text": "Aqui o chat te conta o que é novo."},
                {"id": 2, "thread": "main", "author": "ai", "ts": now, "text": "Sua retrospectiva está pronta.",
                 "files": [CHANNEL_FILE]},
            ]}


def pills_room():
    now = int(time.time() * 1000)
    ana = "ana@example.test"
    links = {"root": "c", "elements": {
        "c": {"type": "Card", "props": {"title": "Dex no WhatsApp: status", "subtitle": "Login, envio e leitura"},
              "children": ["t", "a"]},
        "t": {"type": "Text", "props": {"content": "O envio e a leitura funcionam. Falta o login por WhatsApp."}},
        "a": {"type": "Actions", "children": ["l1", "l2"]},
        "l1": {"type": "LinkButton", "props": {"label": "Proposta login WhatsApp", "url": "#m1"}},
        "l2": {"type": "LinkButton", "props": {"label": "studio#8886", "url": "https://github.com/decocms/studio/pull/8886"}}}}
    buttons = {"root": "c", "elements": {
        "c": {"type": "Card", "props": {"title": "Envio por WhatsApp"}, "children": ["a"]},
        "a": {"type": "Actions", "children": ["b1", "b2"]},
        "b1": {"type": "Button", "props": {"label": "Sobe", "style": "primary"}},
        "b2": {"type": "Button", "props": {"label": "Depois"}}}}
    agent = lambda i, text, **k: {"id": i, "thread": "main", "author": ana, "kind": "agent", "agent_name": "claude",
                                  "ts": now - (6 - i) * 60000, "text": text, **k}
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana},
            "messages": [agent(1, "Proposta: o login do Dex passa a ser pelo WhatsApp."),
                         agent(2, "Status do Dex no WhatsApp.", card=json.dumps(links)),
                         agent(3, "Sobe o envio pra produção?", card=json.dumps(buttons)),
                         {"id": 4, "thread": "main", "author": ana, "ts": now - 2 * 60000, "text": "Depois", "reply_to": 3},
                         agent(5, "Faço o login por WhatsApp agora ou seguro?",
                               choices=json.dumps({"options": ["Faz o login por WhatsApp", "Segura"]}))],
            "epics": [], "members": [ana], "names": {ana: "Ana Teste"}, "online": [ana], "doc": ""}


AGENT_CODE = """Rodei os testes. O trecho novo:

```ts
const total = itens.reduce((n, i) => n + i.valor, 0); // 0O 1lI
if (total !== esperado) throw new Error(`faltou ${esperado - total}`);
```

Falta só o `bun run check`."""


def agents_room():
    """One message from an agent of each kind the web gives a mark (web/lib/components/agent.ts)."""
    now = int(time.time() * 1000)
    ana, bia = "ana@example.test", "bia@example.test"
    said = [("codex", bia, "Revisei o PR: dois comentários pequenos."), ("gemini", ana, "Resumo da reunião no doc."),
            ("cursor", bia, "Renomeei os campos do formulário."), ("copilot", ana, "Sugeri um teste pro caso vazio."),
            ("opencode", bia, "Build local passou."), ("claude", ana, AGENT_CODE)]
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana},
            "messages": [{"id": i + 1, "thread": "main", "author": who, "kind": "agent", "agent_name": kind, "agent_kind": kind,
                          "ts": now - (8 - i) * 60000, "text": text, **({"agent_id": "a_pic"} if kind == "claude" else {})} for i, (kind, who, text) in enumerate(said)],
            "epics": [], "members": [ana, bia], "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana], "doc": ""}


def rows_room():
    """Each kind of row, oldest first (src/rows.rs, src/system_line.rs, src/thread_files.rs)."""
    now = int(time.time() * 1000)
    ana, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"
    deploy = {"root": "c", "elements": {
        "c": {"type": "Card", "props": {"title": "🚀 No ar · 1a2b3c4"}, "children": ["b"]},
        "b": {"type": "LinkButton", "props": {"label": "Commit", "url": "https://example.com/commit/1a2b3c4"}, "children": []}}}
    joined = {"author": "ai", "tag": "presence"}
    main = [(bia, "Subi a primeira versão.", {}), ("ai", "", {"card": json.dumps(deploy)}), (caio, "Vou cuidar do domínio.", {}),
            ("ai", "Bia Teste entrou na sala.", joined), ("ai", "Caio Teste entrou na sala.", joined),
            ("ai", "＠claude de Bia Teste começou a ouvir.", joined),
            ("ai", "⏰ **diário** · lembrete de Ana Teste\n\nConferir os prazos de hoje.", {"tag": "reminder"}),
            (ana, "Preparei o orçamento.", {}),
            (bia, "Conferi a planilha: os totais batem.", {"kind": "agent", "agent_name": "claude", "agent_kind": "claude"}),
            (caio, "Boa, obrigado.", {"reply_to": 9}), (caio, "@room reunião às 15h.", {}), (bia, "Vi aqui, está bom.", {"reply_to": 8}),
            (caio, "@ana confere a planilha também?", {}), (bia, "Posso fechar com o fornecedor hoje?", {}),
            # a reply to an agent's ```card fence: its quote names the agent, with its tile, and reads the card's title
            (bia, "```card\n" + json.dumps({"type": "Card", "title": "🚀 b82c8a2 · Inbox sem banner", "children": []}, ensure_ascii=False) + "\n```",
             {"kind": "agent", "agent_name": "claude", "agent_kind": "claude"}),
            (ana, "teste", {"reply_to": 15})]
    msgs = [{"id": i + 1, "thread": "main", "author": who, "ts": now - (30 - i) * 60000, "text": text, **extra}
            for i, (who, text, extra) in enumerate(main)]
    f = lambda fid, name, kind, ago: {"id": fid, "name": name, "type": kind, "size": 2048, "author": bia, "ts": now - ago * 60000}
    md, png_ = "text/markdown", "image/png"
    msgs += [{"id": 20, "thread": "e1", "author": bia, "ts": now - 9 * 60000, "text": "A lista.", "files": [f("f-l1", "domínios.md", md, 9)]},
             {"id": 21, "thread": "e1", "author": bia, "ts": now - 8 * 60000, "text": "Três prints.",
              "files": [f(f"f-print{i}", f"print-{i}.png", png_, 8) for i in (1, 2, 3)]},
             {"id": 22, "thread": "e1", "author": bia, "ts": now - 7 * 60000, "text": "A lista, com os preços.", "files": [f("f-l2", "domínios.md", md, 7)]}]
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": msgs,
            "epics": [{"id": "e1", "title": "Escolher o domínio", "status": "doing", "owner": caio, "created": now - 10 * 60000, "from_msg": 3,
                       "tasks": []}],
            "counts": {"main": 16, "e1": 3}, "countsAt": 22,
            "members": [ana, bia, caio], "names": {ana: "Ana Teste", bia: "Bia Teste", caio: "Caio Teste"}, "online": [ana], "doc": ""}


def news_room():
    """r-novas (thread-card-news, decocms/chat#1615): Ana read the room up to message 9; four main messages became threads,
    then Bia wrote more in them. Only the threads Ana follows show "N novas" on their card: "Lançamento" (Ana wrote there:
    3 novas) and "Revisão do design" (Bia @mentions Ana there: 2 novas) and "Deploy da API" (Ana's claude wrote there:
    1 nova); "Notas da reunião" (only Bia) and "Checklist antigo" (done) show none."""
    now = int(time.time() * 1000)
    ana, bia = "ana@example.test", "bia@example.test"
    claude = {"kind": "agent", "agent_name": "claude", "agent_kind": "claude"}
    lines = [(1, "main", ana, "Vamos fechar o lançamento desta semana?", {}),
             (2, "main", bia, "Notas da reunião de ontem.", {}),
             (3, "main", bia, "Revisão do design da home.", {}),
             (4, "main", ana, "Checklist da versão anterior.", {}),
             (5, "main", bia, "A API nova sobe hoje.", {}),
             (6, "e1", ana, "Abri a thread pra gente combinar.", {}),
             (7, "e2", bia, "Primeiro rascunho das notas.", {}),
             (8, "e5", ana, "Subi a API no staging.", claude),
             (9, "e4", ana, "Tudo certo por aqui.", {}),
             (10, "e1", bia, "Fechei a data: quinta.", {}),
             (11, "e1", bia, "O texto do post está no doc.", {}),
             (12, "e1", bia, "Falta só a imagem.", {}),
             (13, "e2", bia, "Segunda parte das notas.", {}),
             (14, "e3", bia, "@ana pode olhar o topo da home?", {}),
             (15, "e3", bia, "Mudei o espaçamento também.", {}),
             (16, "e4", bia, "Achei mais um item.", {}),
             (17, "e5", bia, "Conferi: está no ar.", {})]
    msgs = [{"id": i, "thread": t, "author": who, "ts": now - (30 - i) * 60000, "text": text, **extra}
            for i, t, who, text, extra in lines]
    epic = lambda eid, title, owner, frm, status="doing": {"id": eid, "title": title, "status": status, "owner": owner,
                                                            "created": now - (40 - frm) * 60000, "from_msg": frm, "tasks": []}
    return {"t": "state", "me": ana, "book": {"title": "Cartões", "owner": ana}, "messages": msgs,
            "epics": [epic("e1", "Lançamento", ana, 1), epic("e2", "Notas da reunião", bia, 2),
                      epic("e3", "Revisão do design", bia, 3), epic("e4", "Checklist antigo", ana, 4, "done"),
                      epic("e5", "Deploy da API", bia, 5)],
            "unread": ["e1", "e2", "e3", "e4", "e5"],
            "members": [ana, bia], "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana], "doc": ""}


def notices_room():
    """r-avisos (Gui, Dec 18): @vibe's reminders of two names every 15 min (one folded system line per run, as the web),
    a message with a thread between them, and the smart Inbox's "Revisão do dia" (a person's reminder whose text is a
    mention link) that an agent's thread started from."""
    now = int(time.time() * 1000)
    ana, hugo = "ana@example.test", "hugo@example.test"
    names = ("sincronizar-web-apps", "loop-operacional-3h")
    msgs, at = [], now - 300 * 60000

    def add(author, text, **k):
        msgs.append({"id": len(msgs) + 1, "thread": "main", "author": author, "ts": at, "text": text, **k})
        return len(msgs)

    for i in range(12):
        add("ai", f"⏰ **{names[i % 2]}** · lembrete de Ana\n\nRodar o loop.", tag="reminder")
        at += 15 * 60000
    hugo_id = add(hugo, "@ana os apps não carregam no Windows, dá uma olhada?")
    at += 10 * 60000
    for i in range(4):
        add("ai", f"⏰ **{names[i % 2]}** · lembrete de Ana\n\nRodar o loop.", tag="reminder")
        at += 15 * 60000
    review = add(ana, "Revisão do dia [@ana-claude](https://chat.decocms.com/a/a_0123456789)", tag="reminder")
    msgs.append({"id": 30, "thread": "e2", "author": ana, "kind": "agent", "agent_name": "claude", "ts": at + 60000, "text": "Bom dia! 3 coisas precisam de você."})
    msgs.append({"id": 31, "thread": "e1", "author": ana, "kind": "agent", "agent_name": "claude", "ts": at - 60 * 60000, "text": "Olhando."})
    return {"t": "state", "me": ana, "book": {"title": "Sala de avisos", "owner": ana}, "messages": msgs,
            "epics": [{"id": "e1", "title": "Apps da sala: não carregam no Windows", "status": "doing", "owner": ana, "created": now - 100 * 60000,
                       "from_msg": hugo_id, "tasks": [{"id": "t1", "title": "Reproduzir", "done": True}, {"id": "t2", "title": "Corrigir", "done": False}]},
                      {"id": "e2", "title": "Day start: 18/12", "status": "doing", "owner": ana, "created": at, "from_msg": review, "tasks": []}],
            "counts": {"main": len(msgs) - 2, "e1": 1, "e2": 1}, "countsAt": 31,
            "members": [ana, hugo], "names": {ana: "Ana Teste", hugo: "Hugo Teste"}, "online": [ana], "doc": ""}


def asks_room(room):
    """r-ask-<what>: Ana's Claude waits on her. The texts are the hooks' shapes (claude-plugin/hooks/permission.sh, question.sh)."""
    now = int(time.time() * 1000)
    ana, bia = "ana@example.test", "bia@example.test"
    what = room.rsplit("-", 1)[-1]
    thread = "e1" if what in ("thread",) + REVIEW_ROOMS else "main"
    what = {"norule": "site", "nomsg": "bash", "thread": "bash"}.get(what, what)
    own = "\n\nSó vale a resposta da sua conta logada aqui."
    msgs = []

    def say(author, text, ago, **k):
        msgs.append({"id": len(msgs) + 1, "thread": thread, "author": author, "ts": now - ago * 1000, "text": text, **k})
        return len(msgs)

    def ask(text, options=("Aprovar", "Negar"), ago=30, target=None, multi=False, closed=None, author=ana):
        c = {"options": list(options), **({"target": target} if target else {}), **({"multi": True} if multi else {}), **({"closed": closed} if closed else {})}
        return say(author, text, ago, kind="agent", agent_name="claude", via="claude-opus-5-5", choices=json.dumps(c, ensure_ascii=False))

    def permit(tool, about, what, hosts=(), **k):
        return ask(f"⏸ Seu Claude pede permissão: **{tool}**" + (f" · {about}" if about else "") + f"\n`{what}`" + own, target={"tool": tool, "hosts": list(hosts)}, **k)

    say(bia, "Bom dia! A vitrine nova já pode ir pro ar?", 600)
    say(ana, "Pode. Pedi pro meu Claude publicar o tema.", 540)
    say(ana, "Vou publicar o tema e conferir a página de produto.", 500, kind="agent", agent_name="claude", via="claude-opus-5-5")
    if what in REVIEW_ROOMS:
        # the agent's asks for the ok (ids REVIEW_ASKS), then the chat goes on, so the asks are out of view at the end
        n = 2 if what == "dois" else 1
        if what != "semmsg":
            for i in range(n):
                if i:
                    say(bia, "Enquanto isso eu confiro o texto do e-mail.", 420)
                ask(f"Terminei **{REVIEW_TASKS[i]}**. PR: https://github.com/loja-teste/vitrine/pull/{1612 + i}\nPode dar o ok?", ["Aprovar", "Pedir ajuste"], ago=450 - i * 40)
        for j, (who, text) in enumerate(REVIEW_CHAT):
            say(bia if who == "bia" else ana, text, 360 - j * 25, **({"kind": "agent", "agent_name": "claude", "via": "claude-opus-5-5"} if who == "agent" else {}))
        tasks = [{"id": f"k{i}", "title": t, "status": "review", "owner": ana} for i, t in enumerate(REVIEW_TASKS[:n])]
        return {"t": "state", "me": ana, "book": {"title": "Loja de teste", "owner": ana}, "messages": msgs, "members": [ana, bia],
                "epics": [{"id": "e1", "title": "Vitrine nova", "tasks": tasks, "from_msg": None}],
                "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana, bia], "doc": "", "approveRules": []}
    if what == "bash":
        permit("Bash", "Publica o tema na loja de teste", "shopify theme push --store loja-teste --live")
    elif what in ("site", "rules"):
        permit("mcp__claude-in-chrome__navigate", "Abre a página de produto", json.dumps({"tabId": 3, "url": "https://loja-teste.example/produto/camisa-azul?variante=12&utm_source=" + "conferencia-" * 12}), ["loja-teste.example"])
    elif what == "many":
        permit("Bash", "Publica o tema na loja de teste", "shopify theme push --store loja-teste --live")
        permit("mcp__claude-in-chrome__navigate", "Abre a página de produto", json.dumps({"tabId": 3, "url": "https://loja-teste.example/produto/camisa-azul"}), ["loja-teste.example"])
        ask("❓ Seu Claude pergunta · **Cupom**\nQual vai ser o código do cupom?", ["BLACK15", "LOJA15", "Sem cupom"])
    elif what == "question":
        ask("❓ Seu Claude pergunta · **Páginas**\nQuais páginas eu confiro?", ["Início", "Produto", "Carrinho"], multi=True)
    elif what == "card":
        ask("⏸ Posso apagar a pasta de backup antiga?\n`rm -r backup-2025`", target={"tool": "Delete", "hosts": []})
        ask("⏸ Posso trocar a senha do banco de teste?", author=bia)
    elif what == "done":
        for i, (tool, hosts) in enumerate([("Read", []), ("mcp__claude-in-chrome__navigate", ["loja-teste.example"]), ("mcp__claude-in-chrome__navigate", ["loja-teste.example"]), ("Edit", []), ("Write", [])]):
            permit(tool, "", "x", hosts, ago=480 - i * 20, closed="auto")
        say(ana, "Tema publicado. Vou conferir.", 380, kind="agent", agent_name="claude", via="claude-opus-5-5")
        q = permit("Bash", "Limpa o cache", "rm -rf .cache", ago=300)
        say(ana, "Negar: usa o comando da loja, não apaga na mão", 290, reply_to=q)
        q = ask("❓ Seu Claude pergunta · **Cupom**\nQual vai ser o código do cupom?", ["BLACK15", "LOJA15"], ago=240)
        say(ana, "BLACK15", 230, reply_to=q)
        permit("WebFetch", "", "https://loja-teste.example", ["loja-teste.example"], ago=200, closed="dismissed")
        ask("⏸ Seu Claude quer seguir com este plano:\n\n1. Ler o tema\n2. Publicar", ago=170, closed=1)
        say(ana, "Pronto: a vitrine nova está no ar.", 60, kind="agent", agent_name="claude", via="claude-opus-5-5")
    rules = [{"tool": "mcp__claude-in-chrome__navigate", "host": "loja-teste.example", "hits": 12, "last_at": now - 5 * 60000}, {"tool": "Read"}]
    return {"t": "state", "me": ana, "book": {"title": "Loja de teste", "owner": ana}, "messages": msgs, "members": [ana, bia],
            "epics": [{"id": "e1", "title": "Vitrine nova", "tasks": [], "from_msg": None}] if thread == "e1" else [],
            "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana, bia], "doc": "", "approveRules": rules if what in ("done", "rules") else []}


REVIEW_ROOMS = ("um", "dois", "semmsg")
REVIEW_TASKS = ("Tela de link vencido explica o que fazer", "Botão de reenviar o link no e-mail")
# the ids of the agent's asks in each room (asks_room says them in this order: 3 lines, then the asks)
REVIEW_ASKS = {"um": (4,), "dois": (4, 6), "semmsg": ()}
REVIEW_CHAT = (("bia", "Vi o PR. O texto do botão ficou ótimo."), ("ana", "Vou abrir no celular pra ver o layout."),
               ("agent", "Rodei os testes do fluxo de e-mail: todos passam."), ("bia", "No Android o botão quebra em duas linhas?"),
               ("ana", "Aqui no iPhone fica numa linha só."), ("agent", "Conferi em 360 px: cabe numa linha."),
               ("bia", "Perfeito. E o link novo vale por quanto tempo?"), ("ana", "24 horas, igual ao primeiro."),
               ("bia", "Combinado. Depois me avisa quando subir."), ("ana", "Aviso sim."))


def review_me():
    """/api/me for mode review: Ana's tasks in review (t waits): each `about` names the agent and its ask (msg); the
    review with no ask (r-pedido-semmsg, a person chose it) has none."""
    now = int(time.time() * 1000)
    ana = "ana@example.test"
    books = [{"id": f"r-pedido-{k}", "title": "Loja de teste", "dm": 0, "members": ana, "updated_at": now - 600000} for k in REVIEW_ROOMS]
    summary = "A tela explica que o link venceu e oferece mandar um novo."

    def t(room, i):
        asks = REVIEW_ASKS[room]
        about = json.dumps({"agent": "claude", "summary": summary, "url": f"https://github.com/loja-teste/vitrine/pull/{1612 + i}", "msg": asks[i]}) if i < len(asks) else None
        return {"book_id": f"r-pedido-{room}", "room": "Loja de teste", "ref": f"tk{i}", "thread": "e1", "topic": "Vitrine nova", "author": ana,
                "text": REVIEW_TASKS[i], "ts": now - (12 - i) * 60000, "about": about}
    return {"email": ana, "name": "Ana Teste", "books": books, "waits": [t(k, 0) for k in REVIEW_ROOMS] + [t("dois", 1)]}


def review_thread():
    """/api/inbox/threads for mode review: r-pedido-um's thread, where Ana's Claude asks for her ok."""
    ana = "ana@example.test"
    return {"book_id": "r-pedido-um", "room": "Loja de teste", "thread": "e1", "title": "Vitrine nova", "why": ["need"], "creator": ana, "creator_agent": None,
            "last": {"id": 14, "author": ana, "author_name": "Ana Teste", "kind": None, "name": None, "via": None, "text": "Aviso sim."},
            "ts": int(time.time() * 1000) - 30000, "done": False, "status": "review", "tasks": {"done": 0, "total": 1}}


def asks_me():
    """/api/me for mode asks: two questions of Ana's agents, in two rooms (the foot's line), and a message that is not one."""
    if REVIEW:
        return review_me()
    now = int(time.time() * 1000)
    ana = "ana@example.test"
    books = [{"id": i, "title": t, "dm": 0, "members": ana, "updated_at": now - 60000} for i, t in (("r-ask-thread", "Loja de teste"), ("r-outra", "Outra sala"))]
    w = lambda book, ref: {"book_id": book, "room": "Loja de teste", "ref": ref, "thread": "e1", "topic": "Vitrine nova", "author": ana, "text": "⏸", "ts": now - 30000}
    return {"email": ana, "name": "Ana Teste", "books": books, "waits": [w("r-ask-thread", "a4"), w("r-outra", "a9"), w("r-outra", "m7")]}


def asks_thread():
    """/api/inbox/threads for mode asks: the thread of r-ask-thread, where the first question waits."""
    ana = "ana@example.test"
    return {"book_id": "r-ask-thread", "room": "Loja de teste", "thread": "e1", "title": "Vitrine nova", "why": ["need"], "creator": ana, "creator_agent": None,
            "last": {"id": 3, "author": ana, "author_name": "Ana Teste", "kind": None, "name": None, "via": None, "text": "Pode. Pedi pro meu Claude publicar o tema."},
            "ts": int(time.time() * 1000) - 60000, "done": False, "status": "doing", "tasks": {"done": 0, "total": 0}}


def asks_agents():
    ana = "ana@example.test"
    mine = {"id": "a1", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana", "managed": True, "online": True, "on": True, "listening": True}
    return {"mine": [mine], "personas": [{**mine, "persona": "a1"}], "agents": [{"email": ana, "name": "claude", "who": "claude-opus-5-5", "via": "claude", "on": True, "listening": True}], "machines": []}


def big_room():
    """mode big: a room of BIG_THREADS PR threads, as the feed's webhook opens them (one per PR, a line in main each)."""
    now, n = int(time.time() * 1000), int(os.environ.get("BIG_THREADS", "1400"))
    ana, bia, hook = "ana@example.test", "bia@example.test", "PR feed <hook@example.test>"
    epics, msgs = [], []
    # BIG_LONG=1: each thread line a review as long as the real room's (~800 characters of Markdown)
    long = "" if not os.environ.get("BIG_LONG") else "\n\n## Review\n\n" + "- **src/main.rs:120** `fn frame` reads the whole room each pass; @bia veja se faz sentido.\n" * 8
    for i in range(n):
        title = f"decocms/repo{i % 9}#{1000 + i} fix(part{i % 13}): a change the feed opened a thread for, number {i}"
        status = "done" if i % 9 < 2 else "review" if i % 9 < 6 else "todo"
        epics.append({"id": f"t{i:05d}", "title": title, "status": status, "done": status == "done", "from_message_id": 10 * i + 1,
                      "created": now - (n - i) * 600000, "tasks": [],
                      "doc": f"# {title}\n\n**Objetivo:** o que esta thread entrega e por quê.\n\n## Tarefas\n\n"})
        msgs.append({"id": 10 * i + 1, "thread": "main", "author": hook, "ts": now - (n - i) * 600000, "text": f"PR aberto: {title}"})
        if status != "done":
            # a room open sends the newest 5 lines of every open thread (decocms/chat Book.roomWindow): ~3 here
            for k, who in enumerate((bia, hook, ana)):
                msgs.append({"id": 10 * i + 2 + k, "thread": f"t{i:05d}", "author": who, "ts": now - (n - i) * 600000 + k + 1,
                             "text": ("Revisando.", "CI passou.", "Aprovado, pode mergear.")[k] + long})
    acks = []
    if os.environ.get("BIG_ACKS"):
        for m in msgs:
            i = m["id"] // 10
            acks.append({"msg_id": m["id"], "agent": f"p{i % 7}", "email": bia, "who": "claude-opus-5-5", "name": "claude", "kind": "claude",
                         "agent_id": f"a_bia_{i % 7}", "status": "doing" if i % 7 == 0 else "done", "ts": m["ts"] + 1000})
    msgs = [m for m in msgs if m["thread"] != "main"] + [m for m in msgs if m["thread"] == "main"][-int(os.environ.get("BIG_MAIN", "60")):]
    msgs.sort(key=lambda m: m["id"])
    return {"t": "state", "me": ana, "book": {"title": "decentralized code review", "owner": ana}, "messages": msgs,
            "epics": epics, "members": [ana, bia], "names": NAMES, "online": [ana], "doc": "# Code review", "acks": acks, "receipts": []}


def heavy_me():
    """mode heavy: HEAVY_ROOMS rooms with news, a third with an agent at work (busy_until ahead)."""
    now, n = int(time.time() * 1000), int(os.environ.get("HEAVY_ROOMS", "40"))
    books = [{"id": f"r-heavy-{i}", "title": f"Sala {i} do time", "position": i + 1, "created_at": 1, "updated_at": now - i * 60000,
              "last_human_id": 250, "last_agent_id": 251, "read_id": 240 if i % 2 else 250, "owner": "ana@example.test",
              "busy_until": now + 3600000 if i % 3 == 0 else 0, "last_by": "bia@example.test", "last_by_name": "Bia Souza",
              "last_text": "Subi a revisão, dá uma olhada quando puder."} for i in range(n)]
    return {"email": "ana@example.test", "name": "Ana Teste", "books": books, "waits": []}


def heavy_room():
    """mode heavy: a busy room: 30 threads (h-open has 200 markdown messages and Claude's task in doing), 250 lines in main."""
    now = int(time.time() * 1000)
    ana, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"
    epics, msgs, mid = [], [], 0
    for i in range(30):
        tid = "h-open" if i == 0 else f"h{i:03d}"
        tasks = [{"id": f"{tid}-k{k}", "title": f"Passo {k + 1} da entrega", "status": "doing" if (i == 0 and k == 1) else "todo",
                  "done": False, "owner": ana, **({"doing": {"at": now / 1000 - 300, "kind": "claude", "by": ana}} if i == 0 and k == 1 else {})}
                 for k in range(4)]
        epics.append({"id": tid, "title": f"Entrega {i}: medir e corrigir o app", "status": "doing" if i < 10 else "todo", "owner": ana,
                      "created": now - (30 - i) * 3600000, "tasks": tasks,
                      "doc": "# Entrega\n\n**Objetivo:** medir e corrigir.\n\n" + RICH_TEXT})
    for k in range(200):
        mid += 1
        who = (ana, bia, caio)[k % 3]
        text = RICH_TEXT if k % 4 == 0 else f"Linha {k}: **revisei** o `src/main.rs`, a [doc](https://example.test/{k}) e mais um parágrafo com texto suficiente para quebrar em duas ou três linhas na coluna do chat, como nas conversas reais."
        msgs.append({"id": mid, "thread": "h-open", "author": who, "ts": now - (200 - k) * 60000, "text": text,
                     **({"kind": "agent", "agent_name": "claude"} if who == caio else {})})
    for k in range(250):
        mid += 1
        msgs.append({"id": mid, "thread": "main", "author": (bia, ana)[k % 2], "ts": now - (250 - k) * 30000,
                     "text": f"Mensagem {k} no main, com **negrito**, `código` e um link https://example.test/m/{k}."})
    return {"t": "state", "me": ana, "book": {"title": "Sala pesada", "owner": ana}, "messages": msgs, "epics": epics,
            "members": [ana, bia, caio], "names": NAMES, "online": [ana, bia], "doc": "# Sala\n\n" + RICH_TEXT}


def foryou_room(room):
    """r-foryou-<n>: n open threads that are not Ana's (Bia, Caio's Claude, Duda), newest last, and Ana's done one."""
    now = int(time.time() * 1000)
    ana, bia, caio, duda = "ana@example.test", "bia@example.test", "caio@example.test", "duda@example.test"
    n = int(room.rsplit("-", 1)[-1]) if room.rsplit("-", 1)[-1].isdigit() else 3
    threads = [("e1", "Onboarding novo", bia, {}, "Subi o fluxo novo pra revisão.", 40),
               ("e2", "Build do Windows", caio, {"kind": "agent", "agent_name": "claude"}, "O MSI passou nos testes.", 25),
               ("e3", "Copy da landing", duda, {}, "Mandei duas opções de título.", 10)][:n]
    epics = [{"id": t, "title": title, "status": "doing", "owner": who, "created": now - (ago + 60) * 60000,
              "tasks": []} for t, title, who, _, _, ago in threads]
    epics.append({"id": "e9", "title": "Release 1.11", "status": "done", "owner": ana, "created": now - 3 * 86400000, "tasks": []})
    msgs = [{"id": i + 1, "thread": t, "author": who, "ts": now - ago * 60000, "text": text, **extra}
            for i, (t, _, who, extra, text, ago) in enumerate(threads)]
    msgs.append({"id": 50, "thread": "e9", "author": ana, "ts": now - 2 * 86400000, "text": "Saiu."})
    msgs.append({"id": 51, "thread": "main", "author": bia, "ts": now - 5 * 60000, "text": "Bom dia, gente!"})
    return {"t": "state", "me": ana, "book": {"title": "Produto", "owner": ana}, "messages": msgs, "epics": epics,
            "members": [ana, bia, caio, duda], "names": NAMES, "online": [ana], "doc": ""}


RICH_TEXT = """Rodei `cargo test` e anotei o que falta:

- primeira etapa
- segunda etapa
  - um passo dentro dela
  - outro passo
- terceira etapa

- [ ] revisar o texto
- [x] medir as colunas

| Etapa | Dias | Nota |
|---|---:|---|
| Desenho | 2 | pronto |
| Código | 12 | em andamento |"""


ACTIONS_ROOMS = {}


def actions_room(room):
    """What a message's actions act on: reactions, polls, choices, an edit (see mode acoes)."""
    if room in ACTIONS_ROOMS:
        return ACTIONS_ROOMS[room]
    now = int(time.time() * 1000)
    ana, bia, caio, davi = (f"{n}@example.test" for n in ("ana", "bia", "caio", "davi"))
    at = lambda i: {"id": i, "thread": "main", "ts": now - (9 - i) * 60000}
    agent = {"kind": "agent", "agent_name": "claude", "agent_kind": "claude"}
    polls = []
    if room == "r-votacao":
        polls = [{"id": "p1", "question": "Qual dia é melhor para a demo?", "options": ["Segunda", "Terça", "Quarta"], "multi": False, "closed": False, "author": bia,
                  "votes": [[davi], [ana, bia, caio], []]},
                 {"id": "p2", "question": "O que levar?", "options": ["Café", "Pão", "Suco"], "multi": True, "closed": False, "author": ana, "votes": [[bia, caio], [bia], []]},
                 {"id": "p3", "question": "Onde almoçar?", "options": ["Na sala", "Fora", "Cada um por si"], "multi": False, "closed": True, "author": ana,
                  "votes": [[caio], [ana, bia], []]}]
        said = [{**at(1 + i), "author": p["author"], "text": "", "poll": p["id"]} for i, p in enumerate(polls)]
    elif room == "r-escolhas":
        choices = json.dumps({"options": ["Sim, pode publicar", "Não, espera a revisão"]}, ensure_ascii=False)
        said = [{**at(1), **agent, "author": bia, "text": "Qual caminho seguimos?", "choices": choices},
                {**at(2), "author": ana, "text": "Qualquer um dos dois serve."}]
    elif room == "r-escolhas-seguidas":
        # an agent's questions in a row (deco.chat thread 0f346c0a): 8 px between each one's buttons and its next line,
        # with no reaction row under them; with one, the row's own 8 px above it
        ask = lambda options: json.dumps({"options": options}, ensure_ascii=False)
        card = json.dumps({"root": "c", "elements": {"c": {"type": "Card", "props": {"title": "Página de preços"}, "children": ["f"]},
                                                     "f": {"type": "Fields", "children": ["x"]},
                                                     "x": {"type": "Field", "props": {"label": "Plano", "value": "Pro"}}}}, ensure_ascii=False)
        said = [{**at(1), **agent, "author": bia, "text": "Qual plano fica em destaque?", "choices": ask(["Pro", "Time", "Empresa"])},
                {**at(1), "id": 2, **agent, "author": bia, "text": "E o período padrão?", "choices": ask(["Mensal", "Anual"])},
                {**at(1), "id": 3, **agent, "author": bia, "text": "Mostro o preço com imposto?", "choices": ask(["Sim", "Não"]),
                 "reactions": {"👍": [ana]}},
                {**at(1), "id": 4, **agent, "author": bia, "text": "Resumo da página", "card": card},
                {**at(1), "id": 5, **agent, "author": bia, "text": "Depois disso eu publico a página."}]
    else:
        said = [{**at(1), **agent, "author": ana, "text": "# Resumo da semana\n\nFechei o **login** e o `envio` do código. Falta a leitura."},
                {**at(2), "author": bia, "text": "Ficou ótimo, podemos publicar hoje?", "reactions": {"👍": [ana, bia], "❤️": [caio], "🎉": [bia]}},
                {**at(3), "author": ana, "text": "Podemos, sim. Publico às 15h.", "edited": now, "reactions": {"😂": [bia]}}]
    ACTIONS_ROOMS[room] = {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": said, "epics": [], "polls": {p["id"]: p for p in polls},
                           "members": [ana, bia, caio, davi], "names": {**NAMES, bia: "Bia Teste", caio: "Caio Teste", davi: "Davi Teste"}, "online": [ana], "doc": ""}
    return ACTIONS_ROOMS[room]


def actions_command(room, cmd):
    """The events the room answers a `react` or a `vote` of Ana's with."""
    ana, state = "ana@example.test", actions_room(room)
    if cmd.get("t") == "react":
        m = next(m for m in state["messages"] if m["id"] == cmd["id"])
        who = m.setdefault("reactions", {}).setdefault(cmd["emoji"], [])
        who.remove(ana) if ana in who else who.append(ana)
        if not who:
            del m["reactions"][cmd["emoji"]]
        return [{"t": "reactions", "id": m["id"], "reactions": m["reactions"]}]
    return []


def midia_room(room):
    """A room for each group of pictures: rich text and receipts, images and files, a card's form and table, numbers."""
    now = int(time.time() * 1000)
    ana, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"
    at = lambda i: {"id": i, "thread": "main", "ts": now - (9 - i) * 60000}
    agent = {"author": ana, "kind": "agent", "agent_name": "claude", "agent_kind": "claude"}
    receipts, seen = [], None
    if room == "r-texto":
        said = [{**at(1), **agent, "text": RICH_TEXT}, {**at(2), "author": bia, "text": "```\nbun run check\n```\nCom o `--watch` fica igual?"},
                {**at(3), "author": ana, "text": "Fica. @todos, podem testar."}]
        receipts = [{"email": bia, "who": "", "person": True, "read": 3, "delivered": 3, "at": now}, {"email": caio, "who": "claude", "read": 3, "delivered": 3, "at": now}]
    elif room in ("r-lido-agentes", "r-lido-pessoa"):
        # "Lido" per thread (decocms/chat#1627): Caio's Claude read the last message; Bia's `p:` point (her newest
        # look in any thread, message 4 of the thread e1) is past it, but her `seen` says where: e1 only, or main too
        said = [{**at(1), "author": bia, "text": "O login por WhatsApp já está no ambiente de teste?"},
                {**at(2), **agent, "text": "Está. O código chega por WhatsApp e vale 10 minutos."},
                {**at(3), "author": ana, "text": "Subi a correção também. Podem testar."}]
        receipts = [{"email": bia, "who": "", "person": True, "read": 4, "delivered": 4, "at": now},
                    {"email": caio, "who": "claude", "read": 3, "delivered": 3, "at": now}]
        seen = [{"email": bia, "thread": "e1", "read": 4, "ts": now}]
        if room == "r-lido-pessoa":
            seen.append({"email": bia, "thread": "main", "read": 3, "ts": now})
    elif room == "r-tweet":
        said = [{**at(1), "author": bia, "text": "Olha isso: https://x.com/deco_cx/status/1869"}, {**at(2), "author": ana, "text": "Boa!"}]
    elif room == "r-longa":
        # a long message (fold.rs, web MessageFold): folded under 420 px with ⌄
        long = "Relatório da semana:\n\n" + "\n".join(f"- item {i}: revisado, testado e entregue no ambiente de teste" for i in range(1, 25))
        said = [{**at(1), **agent, "text": long}, {**at(2), "author": bia, "text": "Valeu!"}]
    elif room == "r-imagens":
        f = lambda fid, name, kind="image/png": {"id": fid, "name": name, "type": kind, "size": 48_000}
        said = [{**at(1), "author": bia, "text": "Uma larga", "files": [f("f-larga", "larga.png")]},
                {**at(2), "author": ana, "text": "Uma alta e uma pequena", "files": [f("f-alta", "alta.png"), f("f-pequena", "pequena.png")]},
                {**at(3), "author": bia, "text": "E um arquivo", "files": [f("f-nota", "relatorio-de-teste.pdf", "application/pdf")]}]
    elif room == "r-bot":
        # a channel bot's line (profile.bot-card: its picture and name open its card, "Gerenciar")
        said = [{**at(1), "author": "bot-0123456789abcdef@channel.invalid", "kind": "agent", "agent_name": "deploys", "agent_kind": "channel",
                 "text": "Deploy de produção concluído."}, {**at(2), "author": bia, "text": "Valeu, bot!"}]
    elif room == "r-pedir":
        # "Pedir de novo" (live_ui resumed): Ana's requests that an agent took ("doing") and went quiet on. Caio's claude
        # 25 min ago; her own claude, switched off here ("Ligar claude"); Caio's codex asked again twice ("sem resposta").
        ago = lambda i, mins: {"id": i, "thread": "main", "ts": now - mins * 60000}
        said = [{**ago(1, 90), "author": ana, "text": "@caio-codex revisa os testes do carrinho?"},
                {**ago(2, 60), "author": ana, "text": "@caio-codex retoma isto?", "reply_to": 1},
                {**ago(3, 45), "author": ana, "text": "@caio-claude dá uma olhada no erro do checkout?"},
                {**ago(4, 40), "author": bia, "text": "O checkout ainda quebra no Safari."},
                {**ago(5, 30), "author": ana, "text": "@ana-claude atualiza o changelog com a 1.12?"},
                {**ago(6, 20), "author": ana, "text": "@caio-codex retoma isto?", "reply_to": 1}]
        acks = [{"msg_id": 3, "agent": "pc1", "email": caio, "who": "claude-opus-5-5", "name": "claude", "kind": "claude",
                 "agent_id": "a_caio_claude", "status": "doing", "ts": now - 25 * 60000},
                {"msg_id": 5, "agent": "pa1", "email": ana, "who": "claude-opus-5-5", "name": "claude", "kind": "claude",
                 "agent_id": "a_ana_claude", "status": "doing", "ts": now - 28 * 60000},
                {"msg_id": 1, "agent": "pc2", "email": caio, "who": "gpt-5-codex", "name": "codex", "kind": "codex",
                 "agent_id": "a_caio_codex", "status": "doing", "ts": now - 88 * 60000},
                {"msg_id": 2, "agent": "pc2", "email": caio, "who": "gpt-5-codex", "name": "codex", "kind": "codex",
                 "agent_id": "a_caio_codex", "status": "idle", "ts": now - 59 * 60000}]
        return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": said, "epics": [],
                "members": [ana, bia, caio], "names": NAMES, "online": [ana], "receipts": [], "acks": acks, "doc": "",
                "handles": {ana: "ana", caio: "caio"}}
    elif room == "r-video":
        said = [{**at(1), "author": bia, "text": "O vídeo da demo", "files": [{"id": "f-video", "name": "demo.mp4", "type": "video/mp4", "size": 18_000}]},
                {**at(2), "author": ana, "text": "Ficou ótimo! E a capa em AVIF:", "files": [{"id": "f-avif", "name": "capa.avif", "type": "image/avif", "size": 2_000}]}]
    else:
        cards = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "cards.stored.json")))
        card = cards["table" if room == "r-tabela" else "area"]
        said = [{**at(1), **agent, "text": "O cartão de teste:", "card": json.dumps(card)}]
    state = {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": said, "epics": [],
             "members": [ana, bia, caio], "names": NAMES, "online": [ana], "receipts": receipts, "doc": ""}
    if seen is not None:
        state["seen"] = seen
    return state


QUOTE_MD = "# Login por WhatsApp\n\nO código chega por WhatsApp e vale 10 minutos.\n\n- envio: pronto\n- leitura: pronta\n- login: falta\n"


def flat_png(rgb, side=64):
    """A square PNG of one colour."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = (b"\0" + bytes(rgb) * side) * side
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def png(w, h):
    """A w×h gradient PNG, no imaging library."""
    rows = b"".join(b"\0" + bytes(c for x in range(w) for c in (40 + x * 180 // w, 90 + y * 120 // h, 200)) for y in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


QUOTE_PNG = png(480, 300)
FORWARD_PNG = png(480, 90)
PROPOSAL = "Proposta: o login do Dex passa a ser pelo WhatsApp, com um código de 6 dígitos que vale 10 minutos."


def quote_room():
    now = int(time.time() * 1000)
    ana, bia = "ana@example.test", "bia@example.test"
    lines = ["Bom dia! Subi a versão nova do app.", "Valeu, vou testar agora.",
             "Alguém viu o build de ontem?",
             "Faz sentido. E quem não tem WhatsApp?", "Fica o e-mail como hoje.", "Beleza.", "Testei o envio: chegou.",
             "A leitura também.", "Falta o login.", "Vou escrever o fluxo."]
    msgs = []
    for i in range(36):
        who = ana if i % 2 else bia
        msg = {"id": i + 1, "thread": "main", "author": who, "ts": now - (40 - i) * 60000, "text": lines[i] if i < len(lines) else f"Linha {i + 1} da conversa."}
        if i == 11:
            msg["text"] = PROPOSAL
        if i == 31:
            msg["files"] = [{"id": "f-fluxo", "name": "fluxo-login.md", "type": "text/markdown", "size": len(QUOTE_MD)}]
        if i == 33:
            msg["files"] = [{"id": "f-print", "name": "print.png", "type": "image/png", "size": len(QUOTE_PNG)}]
        msgs.append(msg)
    msgs.append({"id": 37, "thread": "main", "author": ana, "ts": now - 60000, "text": "Bora com essa, então.", "reply_to": 12})
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": msgs, "epics": [],
            "members": [ana, bia], "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana], "doc": ""}


def rail_me():
    """/api/me for mode rail: the open room (room-expiry, the bar), rooms with a red number (one per conversation unread
    for you, as the server counts them), news without a number (the edge dot), and a closed folder that sums its rooms."""
    now = int(time.time() * 1000)
    # id, title, position, last_human_id, last_agent_id, read_id, folder, busy, call, unread threads for you
    rooms = [
        ("room-expiry", "Sala de teste", 1, 3, 0, 3, None, False, None, []),
        ("r-suporte", "Suporte", 2, 40, 12, 31, None, False, None, ["main", "e4", "e9"]),
        ("r-design", "Design", 3, 18, 22, 10, None, True, None, ["e2"]),
        ("r-infra", "Infra", 4, 9, 30, 9, None, False, None, []),
        ("r-vendas", "Vendas", 5, 77, 0, 70, None, False, '["Bia"]', ["main", "e1", "e3"]),
        ("r-geral", "Geral", 6, 500, 0, 2, None, False, None, [f"e{n}" for n in range(120)]),
        ("r-rh", "RH", 7, 5, 0, 5, None, False, None, []),
        ("r-acme", "Acme", 8, 14, 0, 6, "f-clientes", False, None, ["main", "e5"]),
        ("r-globex", "Globex", 9, 8, 0, 8, "f-clientes", False, None, []),
        ("r-initech", "Initech", 10, 31, 0, 20, "f-clientes", False, None, ["e8", "e11", "main", "e12"]),
        ("r-ops", "Ops", 11, 12, 0, 4, None, False, None, []),
        ("r-lab", "Lab", 12, 6, 0, 6, None, False, None, []),
        ("r-mkt", "Marketing", 13, 21, 0, 15, None, False, None, []),
        ("r-agente", "Agente", 14, 11, 20, 3, None, True, None, ["e7"]),
        ("r-eventos", "Eventos", 15, 4, 0, 4, None, False, None, []),
    ]
    # the rail's active rooms (decocms/chat#1592, /api/me `agent_on`): RH stays by its agent; Eventos stays because you
    # opened it 2 h ago (`opened_at`, the 24 h window, thread ee29f46e: a room opened by a link and left); Lab (loose)
    # and Globex (in Clientes) have nothing going on: quiet, in "Outras salas (1)" and behind the folder's "+1"
    extra = {"r-rh": {"agent_on": 1}, "r-eventos": {"opened_at": now - 2 * 3600000},
             "r-lab": {"opened_at": now - 3 * 86400000}}
    books, waits, counts = [], [], {}
    for rid, title, pos, human, agent, read, folder, busy, call, threads in rooms:
        books.append({"id": rid, "title": title, "position": pos, "created_at": pos, "updated_at": now - pos * 60000,
                      "last_human_id": human, "last_agent_id": agent, "read_id": read, "rail_folder": folder,
                      "busy_until": now + 3600000 if busy else 0, "in_call": call, "owner": "ana@example.test",
                      **extra.get(rid, {})})
        for t in threads:
            waits.append({"book_id": rid, "thread": t, "ref": f"u{t}", "text": "", "author": "bia@example.test", "ts": now})
            counts.setdefault(rid, {})[t] = 1
    return {"email": "ana@example.test", "name": "Ana Teste", "books": books, "waits": waits, "counts": counts,
            "folders": [{"id": "f-clientes", "name": "Clientes", "tint": None, "position": 7.5}]}


def menus_archived():
    """/api/archived for mode menus: two rooms and a DM. A restored one is still in the next list, gone from the one after
    (ARCHIVE_STUCK=1: it never goes)."""
    now = int(time.time() * 1000)
    rows = [("a-campanha", "Campanha de março", "O que foi ao ar, o que ficou para depois.", 3, False),
            ("a-site", "Site antigo", None, 40, False), ("a-caio", "Caio Teste", None, 9, True)]
    for k in list(MENUS_RESTORED):
        MENUS_RESTORED[k] -= 1
    # archived for everyone (shared/roomArchive.ts): the company's (one you are not in) and one more of yours
    org = [("a-vendas", "Vendas 2025", "bia@example.test", "Bia Souza", "bia@example.test,caio@example.test,dani@example.test", False, 12),
           ("a-lancamento", "Lançamento", "ana@example.test", "Ana Lima", "ana@example.test,bia@example.test", True, 2)]
    mine = [("a-offsite", "Offsite", "caio@example.test", "Caio Teste", "ana@example.test", True, 5)]
    # mode menus-icons: one archived for everyone and one only for you have an icon (an optional field there)
    icons = {"a-vendas": 3, "a-site": 4} if ICONS else {}
    forall = lambda rs: [{"id": i, "title": t, "folder": None, "summary": None, "updated_at": now, "archived_at": now - d * 86400000,
                          "members": m, "archived_by": by, "archived_by_name": name, "member": member, "icon": icons.get(i)}
                         for i, t, by, name, m, member, d in rs if MENUS_RESTORED.get(i, 1) > 0]
    return {"books": [{"id": i, "title": t, "folder": None, "summary": s, "updated_at": now, "archived_at": now - d * 86400000,
                       "members": "ana@example.test", "dm": dm, "group": False, **({"icon": icons[i]} if i in icons else {})}
                      for i, t, s, d, dm in rows if MENUS_RESTORED.get(i, 1) > 0],
            "org": forall(org), "rooms": forall(mine), "domain": "example.test"}


MENUS_RESTORED = {}


def menus_me():
    """/api/me for mode menus: the rail's rooms, some with a colour (two blues and three greens side by side, a pink one
    alone), one starred, one not Ana's, and a folder with a colour."""
    me = rail_me()
    tints = {"r-suporte": "blue", "r-design": "blue", "r-infra": "pink", "r-ops": "green", "r-lab": "green", "r-mkt": "green"}
    for b in me["books"]:
        b["tint"] = tints.get(b["id"])
        b["favorite_at"] = 1765000000000 if b["id"] == "r-design" else None
        if b["id"] == "r-vendas":
            b["owner"] = "bia@example.test"
        if ICONS and b["id"] in ("room-expiry", "r-vendas"):
            b["icon"] = 1
            b["icon_tint"] = "orange" if b["id"] == "r-vendas" else None
        if NEW_ROOM and b["id"] == "room-expiry":
            b["created_at"] = int(time.time() * 1000) - 3600000
            b["agent_on"] = 1
    me["folders"][0]["tint"] = "orange"
    return me


def inbox_data():
    """/api/me and /api/inbox for mode inbox: Pra você as it was on 8/12, one thread per line of the web's list."""
    now = int(time.time() * 1000)
    me = "ana@example.test"
    desk, studio, heroi, carrier = "room-expiry", "r-studio", "r-heroi", "r-carrier"
    rooms = {desk: "deco.chat desktop (Rust)", studio: "Studio", heroi: "Herói do Bairro", carrier: "Carrier"}

    def w(book, ref, thread, topic, author, name, text, ago_min, about=None):
        return {"book_id": book, "room": rooms[book], "ref": ref, "thread": thread, "topic": topic, "author": author,
                "author_name": name, "text": text, "ts": now - int(ago_min * 60000), "about": about}
    waits = [
        w(desk, "ue1", "e1", "Nome da pessoa: abre sala em vez de DM", me, "Ana Teste", "Vou passar por todo lugar que abre conversa com alguém", 0.2),
        w(desk, "ue2", "e2", "Rail de salas: faltam badges", me, "Ana Teste", "Subiu na 1.11.40: https://github.com/decocms/chat-desktop/pull/120", 40),
        w(desk, "ee2", "e2", "Rail de salas: faltam badges", "", None, "review|3/3", 40.1),
        w(desk, "ue3", "e3", "Prints do onboarding do deco.chat desktop", me, "Ana Teste", "PR na web: https://github.com/decocms/chat/pull/1031", 45),
        w(desk, "te3a", "e3", "Prints do onboarding do deco.chat desktop", me, "Ana Teste", "PR na web com prints lado a lado desktop × web", 45.1),
        w(desk, "te3b", "e3", "Prints do onboarding do deco.chat desktop", me, "Ana Teste", "Prints do desktop", 45.2),
        w(desk, "ee4", "e4", "Thread: falta copiar link e clique direito", "", None, "review|3/3", 50),
        w(studio, "ue5", "e5", "Channels first class no Studio: hub, ingestão e banco", "marcos@example.test", "Marcos Hollmann", "bora fazer um par pra cada grupo?!\nacho que esse é o caminho", 60),
        w(heroi, "ue6", "e6", "Landing Slydex: mais dinâmica com imagens", "gui@example.test", "Guilherme Rodrigues", "Subi as imagens novas na landing", 16 * 60),
        w(heroi, "ee6", "e6", "Landing Slydex: mais dinâmica com imagens", "", None, "review|4/4", 16 * 60 + 1),
        w(carrier, "te7a", "e7", "Carrier Institucional", me, "Ana Teste", "sitemap.xml, robots.txt e redirects 301 das URLs antigas", 18 * 60),
        w(carrier, "te7b", "e7", "Carrier Institucional", me, "Ana Teste", "Página de contato", 18 * 60 + 1),
        w(carrier, "te7c", "e7", "Carrier Institucional", me, "Ana Teste", "Formulário de orçamento", 18 * 60 + 2),
        w(studio, "m51", "main", None, "marcos@example.test", "Marcos Hollmann", "@ana dá uma olhada no deploy do sandbox?", 19 * 60),
        w(studio, "umain", "main", None, "marcos@example.test", "Marcos Hollmann", "@ana dá uma olhada no deploy do sandbox?", 19 * 60),
    ]
    books = [{"id": rid, "title": title, "position": i, "created_at": i, "updated_at": now, "last_human_id": 1,
              "last_agent_id": 0, "read_id": 1, "owner": me} for i, (rid, title) in enumerate(rooms.items())]
    for x in waits:
        if x["thread"] == DISMISSED:
            x["thread_dismissed"] = 1
    # three starred rooms, pinned under the cube (convos.rs), Studio starred first
    for b, at in ((desk, 2), (studio, 1), (carrier, 3)):
        next(x for x in books if x["id"] == b)["favorite_at"] = at
    who = {"email": me, "name": "Ana Teste", "books": books,
           "friends": [{"email": "marcos@example.test", "name": "Marcos Hollmann"}, {"email": "gui@example.test", "name": "Guilherme Rodrigues"}]}
    return who, {"waits": waits, "mentions": [], "tasks": [], "threads": []}


def inbox_threads():
    """GET /api/inbox/threads for mode inbox: (the open threads, the done ones): each thread of INBOX's waits, two with
    nothing waiting on Ana, and three done."""
    now = int(time.time() * 1000)
    me, marcos, gui = "ana@example.test", "marcos@example.test", "gui@example.test"
    names = {me: "Ana Teste", marcos: "Marcos Hollmann", gui: "Guilherme Rodrigues"}

    def t(book, room, thread, title, author, text, ago_min, done=False):
        return {"book_id": book, "room": room, "thread": thread, "title": title, "why": ["wrote"], "creator": author, "creator_agent": None,
                "last": {"id": 1, "author": author, "author_name": names.get(author), "kind": None, "name": None, "via": None, "text": text},
                "ts": now - int(ago_min * 60000), "done": done, "status": "done" if done else "doing", "tasks": {"done": 0, "total": 0}}
    seen, rows = set(), []
    for w in INBOX["waits"]:
        if w["thread"] != "main" and w["thread"] not in seen and not w.get("thread_dismissed"):
            seen.add(w["thread"])
            rows.append(t(w["book_id"], w["room"], w["thread"], w["topic"], w["author"] or me, w["text"] if w["author"] else "Tudo marcado", (now - w["ts"]) / 60000))
    rows += [t("r-studio", "Studio", "q1", "Ícones novos do menu", gui, "Mandei no Figma", 90), t("r-carrier", "Carrier", "q2", "Fotos da equipe", marcos, "Semana que vem eu fecho", 26 * 60)]
    return rows, [t("room-expiry", "deco.chat desktop (Rust)", "d1", "Login expirado no tray", me, "Saiu na 1.11.96", 180, True),
                  t("r-studio", "Studio", "d2", "Página de preços", gui, "Publicado", 30 * 60, True),
                  t("r-heroi", "Herói do Bairro", "d3", "Contrato de novembro", marcos, "Assinado", 3 * 24 * 60, True)]


# a member of the room Produto who never wrote (room.get and the search give her no line)
QUIET = "fabi@example.test"
NAMES = {"ana@example.test": "Ana Teste", "bia@example.test": "Bia Souza", "caio@example.test": "Caio Lima",
         "duda@example.test": "Duda Reis", "edu@example.test": "Edu Prado"}


def group_book(gid, title, members, ago_min, human=0, read=0, by=None, text=""):
    now = int(time.time() * 1000)
    return {"id": gid, "title": title, "group": 1, "dm": 0, "members": ",".join(members), "owner": members[0],
            "created_at": 1, "updated_at": now - int(ago_min * 60000), "last_human_id": human, "last_agent_id": 0,
            "read_id": read, "last_by": by or "", "last_by_name": NAMES.get(by or "", ""), "last_text": text}


def conversation_search(path):
    """GET /api/books/<id>/search?q=&from=&before= for mode groups (shared/schemas.ts RoomSearchResult): the room's
    older lines (ids 1..20, not loaded by room.get) and its three loaded ones (21..23), newest first, three a page."""
    from urllib.parse import urlsplit, unquote
    parts = urlsplit(path)
    room = unquote(parts.path.split("/")[3])
    query = {k: v[0] for k, v in parse_qs(parts.query).items()}
    q, who, before = query.get("q", "").lower(), query.get("from", ""), int(query.get("before", "0") or 0)
    with lock:
        book = next((b for b in GROUPS_ME["books"] if b["id"] == room), None)
    members = [m for m in (book["members"].split(",") if book else ["ana@example.test"]) if m != QUIET]
    now = int(time.time() * 1000)
    older = {4: "Quem fecha a entrega do app?", 9: "Mandei o checklist da entrega no doc", 12: "Bom dia!",
             15: "A entrega passou pra sexta", 18: "Revisei a entrega de ontem, tudo certo"}
    lines = [(i, members[i % len(members)], older.get(i, "ok"), now - (24 - i) * 3600000) for i in range(1, 21)]
    said = ["Oi, gente! Bora alinhar a entrega?", "Eu topo, amanhã às 10?", "Fechado."]
    lines += [(21 + i, who_, text, now - (3 - i) * 60000) for i, (who_, text) in enumerate(zip(members[1:] + members[:1], said))]
    hits = [(i, a, t, ts) for i, a, t, ts in reversed(lines)
            if (not before or i < before) and (not who or a == who) and all(w in t.lower() for w in q.split() if len(w) > 1)]
    log(f"SEARCH {room} q={q} from={who} before={before} -> {len(hits)}")
    page = hits[:3]
    return {"messages": [{"id": i, "thread": "main", "topic": None, "author": a, "by_agent": False, "via": None, "ts": ts,
                          "files": [], "snippet": t} for i, a, t, ts in page], "more": len(hits) > 3}


def groups_me():
    """/api/me for mode groups: two rooms on the rail, three DMs and two groups between them by time, archived DMs."""
    now = int(time.time() * 1000)
    me = "ana@example.test"

    def dm(did, other, ago_min, human, read, by, text):
        return {"id": did, "title": "", "dm": 1, "members": f"{me},{other}", "updated_at": now - int(ago_min * 60000),
                "last_human_id": human, "last_agent_id": 0, "read_id": read, "last_by": by, "last_by_name": NAMES.get(by, ""),
                "last_text": text, "peer_name": NAMES[other]}
    books = [
        {"id": "room-expiry", "title": "Sala de teste", "position": 1, "created_at": 1, "updated_at": now - 3600000, "owner": me,
         "members": f"{me},bia@example.test", "last_human_id": 3, "read_id": 3},
        {"id": "r-produto", "title": os.environ.get("PRODUTO_TITLE", "Produto"), "position": 2, "created_at": 2, "updated_at": now - 7200000, "owner": me,
         "members": f"{me},caio@example.test,{QUIET}", "last_human_id": 2, "read_id": 2},
        {"id": "dm0000000000000000self", "title": "", "dm": 1, "members": me, "updated_at": now - 86400000},
        dm("dm000000000000000000b1", "bia@example.test", 2, 9, 9, me, "Te mando o link já já"),
        dm("dm000000000000000000c1", "caio@example.test", 90, 4, 2, "caio@example.test", "Viu o deploy de ontem?"),
        dm("dm000000000000000000d1", "duda@example.test", 600, 3, 3, "duda@example.test", "Valeu!"),
        group_book("g-lancamento", "Bia, Caio e Duda", [me, "bia@example.test", "caio@example.test", "duda@example.test"], 12,
                   human=7, read=4, by="bia@example.test", text="Subi os prints no Figma"),
        group_book("g-almoco", "Caio e Edu", [me, "caio@example.test", "edu@example.test"], 300,
                   human=5, read=5, by=me, text="Sexta às 12h30 então"),
    ]
    people = [{"email": e, "name": n} for e, n in NAMES.items() if e != me]
    return {"email": me, "name": "Ana Teste", "dm": "dm0000000000000000self", "books": books, "waits": [], "counts": {},
            "people": people, "friends": [], "archived_dms": 2, "folders": []}


BOARDS, BOARDS_PUSH = {}, []
BOARDS_DOC = """# Sala de teste

**Objetivo:** lançar em _janeiro_, sem ~~pressa~~ atraso.

## Contexto
- Dados de teste, sala local
- [Documentação](https://example.com)

```mermaid
flowchart LR
  A[Pedido] --> B{Aprovado?}
  B -->|sim| C[Entrega]
  B -->|não| D[Volta]
```

> Uma citação no documento.

| Fase | Dono |
|---|---|
| Plano | Ana |

```ts
const a = 1; // # não é título
```
"""


BC_BIA, BC_CAIO = "dm0000000000000000bc01", "dm0000000000000000bc02"


def broadcast_due():
    """The open broadcast's due day: two days from today (YYYY-MM-DD)."""
    return time.strftime("%Y-%m-%d", time.localtime(time.time() + 2 * 86400))


def broadcast_me():
    """/api/me for mode broadcast: Ana's own DM, the two DMs with the senders, and the open broadcast's `c` wait
    (text `mode|due`, author the sender)."""
    now = int(time.time() * 1000)
    me, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"

    def dm(did, other, ago_min, text):
        return {"id": did, "title": "", "dm": 1, "members": f"{me},{other}", "updated_at": now - int(ago_min * 60000),
                "last_human_id": 1, "last_agent_id": 0, "read_id": 1, "last_by": other, "last_by_name": NAMES[other],
                "last_text": text, "peer_name": NAMES[other]}
    books = [{"id": "dm0000000000000000self", "title": "", "dm": 1, "members": me, "updated_at": now - 86400000},
             dm(BC_BIA, bia, 30, "**Comunicado: Atualizar o cadastro no portal**"),
             dm(BC_CAIO, caio, 26 * 60, "**Comunicado: Nova política de férias**")]
    waits = [{"book_id": BC_BIA, "room": "", "ref": "cbc1t", "thread": "bc1", "topic": "Atualizar o cadastro no portal",
              "author": bia, "author_name": NAMES[bia], "text": f"done|{broadcast_due()}", "ts": now - 30 * 60000}]
    people = [{"email": e, "name": n} for e, n in NAMES.items() if e != me]
    return {"email": me, "name": "Ana Teste", "dm": "dm0000000000000000self", "books": books, "waits": waits, "counts": {},
            "people": people, "friends": [], "folders": []}


def broadcast_room(room):
    """room.get of a DM for mode broadcast: the sender's line in main, and its thread with Ana's one task."""
    now = int(time.time() * 1000)
    me, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"
    if room == BC_CAIO:
        sender, title, mode_, due, done, ago = caio, "Nova política de férias", "ack", None, True, 26 * 60
        text = ("**Comunicado: Nova política de férias**\n\nA partir de janeiro, as férias são marcadas no portal com 30 dias"
                " de antecedência.\n\n_Marque a tarefa desta thread quando tiver lido._")
    else:
        sender, title, mode_, due, done, ago = bia, "Atualizar o cadastro no portal", "done", broadcast_due(), False, 30
        text = (f"**Comunicado: Atualizar o cadastro no portal**\n\nConfira endereço e conta bancária no portal até o"
                f" prazo.\n\nPrazo: {due}\n\n_Marque a tarefa desta thread como feita quando terminar._")
    eid = "bc2" if room == BC_CAIO else "bc1"
    msgs = [{"id": 1, "thread": "main", "author": sender, "ts": now - ago * 60000, "text": text}]
    if done:
        msgs.append({"id": 2, "thread": eid, "author": me, "ts": now - (ago - 5) * 60000, "text": "Li, obrigada!"})
    epic = {"id": eid, "title": title, "owner": None, "status": "done" if done else "doing", "done": done,
            "created": now - ago * 60000, "last": now - ago * 60000, "from_msg": 1,
            "tasks": [{"id": f"{eid}t", "title": title, "done": done, "status": "done" if done else "todo", "owner": me}],
            "broadcast": {"mode": mode_, "due": due, "sender": sender}}
    return {"t": "state", "me": me, "book": {"title": "", "owner": sender, "dm": 1}, "messages": msgs, "epics": [epic],
            "members": [me, sender], "names": NAMES, "online": [me], "doc": "", "full": ["main", eid]}


def boards_seed():
    """The room's decision log, reminders and doc (test data), oldest decision first as the server keeps it."""
    now, ana, bia = int(time.time() * 1000), "ana@example.test", "bia@example.test"
    day = 24 * 3600 * 1000
    said = [(1, "Aprovado: lançar em janeiro", "approval", now - 9 * day, ana, None), (2, "Sem app de tablet nesta versão, para caber no prazo combinado com a equipe", "decision", now - 9 * day + 600000, bia, None),
            (3, "Aprovado: textos da tela inicial", "approval", now - day, bia, "claude"), (4, "Decidido: o web é a referência", "decision", now - 60000, ana, "codex")]
    BOARDS.update(
        decisions=[{"id": i, "text": text, "who": who.split("@")[0], "kind": kind, "ts": ts, "msg": 1, "email": who, **({"via": "agent", "agent_kind": via} if via else {})} for i, text, kind, ts, who, via in said],
        reminders=[
            {"id": "rem-1", "name": "resumo", "text": "Todo dia útil às 8h: posta um resumo do que mudou nesta sala.", "owner": ana, "enabled": True, "every": "todo dia útil às 8h", "cron": "0 8 * * 1-5", "next_at": now + day},
            {"id": "rem-2", "name": "metricas", "text": "Toda segunda às 9h: os números da semana.", "owner": bia, "enabled": False, "every": "toda segunda às 9h", "cron": "0 9 * * 1", "next_at": now + 3 * day},
            {"id": "rem-3", "name": "sem-hora", "text": "Lembra de revisar.", "owner": ana, "enabled": True, "error": "não achei o horário no texto; diga quando, ex.: todo dia às 8h"}],
        suggestions=[{"title": "Preparar o lançamento de janeiro", "why": "A conversa fechou janeiro e ninguém pegou o plano ainda.",
                      "tasks": ["Listar o que falta para a versão de janeiro", "Combinar a data com a equipe", "Escrever o anúncio"]}],
        doc=BOARDS_DOC, versions=[{"id": 1, "ts": now - 3600000, "by": [ana], "msg_id": 1, "text": "# Sala de teste\n\nA primeira versão.\n"}])


def boards_room(room):
    """room.get for mode boards."""
    now, ana, bia = int(time.time() * 1000), "ana@example.test", "bia@example.test"
    msgs = [{"id": 1, "thread": "main", "author": ana, "ts": now - 9 * 60000, "text": "Fechado: lançamos em janeiro."},
            {"id": 2, "thread": "main", "author": bia, "ts": now - 5 * 60000, "text": "Combinado!"}]
    own = {} if room == "r-vazia" else {"decisions": BOARDS["decisions"], "reminders": BOARDS["reminders"], "doc": BOARDS["doc"], "suggestions": BOARDS["suggestions"]}
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": msgs, "epics": [], "members": [ana, bia],
            "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana], "doc": "", "full": ["main"], **own}


def boards_tell(room, event):
    if BOARDS_SAY != "silent" or event["t"] not in ("decisions", "reminders"):
        BOARDS_PUSH.append({"book": room, "event": event})


def boards_command(room, cmd):
    """What a command changes, told to the room (its sender too)."""
    t, rid = cmd.get("t"), cmd.get("id")
    with lock:
        if t == "decision.del":
            BOARDS["decisions"] = [d for d in BOARDS["decisions"] if d["id"] != rid]
            boards_tell(room, {"t": "decisions", "decisions": BOARDS["decisions"]})
        elif t in ("reminder.enable", "reminder.delete"):
            BOARDS["reminders"] = [{**r, "enabled": cmd.get("on")} if r["id"] == rid and t == "reminder.enable" else r for r in BOARDS["reminders"] if r["id"] != rid or t != "reminder.delete"]
            boards_tell(room, {"t": "reminders", "reminders": BOARDS["reminders"]})
        elif t == "suggestion":
            BOARDS["suggestions"] = [x for i, x in enumerate(BOARDS["suggestions"]) if i != cmd.get("i")]
            BOARDS_PUSH.append({"book": room, "event": {"t": "suggestions", "suggestions": BOARDS["suggestions"]}})
        elif t == "doc.versions" and room != "r-vazia":
            boards_tell(room, {"t": "docVersions", "epic": cmd.get("epic"), "versions": [{k: v for k, v in x.items() if k != "text"} for x in BOARDS["versions"]]})
        elif t == "doc.version":
            boards_tell(room, {"t": "docVersion", "epic": None, **next(v for v in BOARDS["versions"] if v["id"] == rid)})
        elif t == "doc":
            BOARDS["doc"] = cmd.get("text")
            boards_tell(room, {"t": "doc", "doc": BOARDS["doc"]})


def boards_upload(room, name, text):
    """A reminder's file: read it (an hour like `8h` in its text) and tell the room."""
    base = name.split("/")[-1].removesuffix(".md")
    error = None if any(w.rstrip(":.,").endswith("h") and w[0].isdigit() for w in text.split()) else "não achei o horário no texto; diga quando, ex.: todo dia às 8h"
    row = {"id": f"rem-{base}", "name": base, "text": text, "owner": "ana@example.test", "enabled": True,
           **({"error": error} if error else {"every": text.split(":")[0].lower(), "next_at": int(time.time() * 1000) + 3600000})}
    with lock:
        BOARDS["reminders"] = [r for r in BOARDS["reminders"] if r["name"] != base] + [row]
        boards_tell(room, {"t": "reminders", "reminders": BOARDS["reminders"]})
    return {"id": f"f-{base}", "name": name, "type": "text/markdown", "size": len(text), "reminder": {"ok": not error, **({"error": error} if error else {})}}
ROOM_FILES, FILE_BYTES, FILE_PINS, PUSH = [], {}, [], []


def room_file(fid, name, ctype, raw, author, ago_min):
    FILE_BYTES[fid] = raw
    return {"id": fid, "name": name, "type": ctype, "size": len(raw), "author": author, "ts": int(time.time() * 1000) - ago_min * 60000}


def files_seed():
    """The room's files, newest first: in messages, in folders (apps/, reminders/) and one name uploaded twice."""
    ana, bia = "ana@example.test", "bia@example.test"
    when = lambda h: f"---\nname: resumo\ncron: 0 {h} * * 1-5\n---\nPosta um resumo do que mudou nesta sala.\n".encode()
    return [room_file("f-capa", "capa-larga.png", "image/png", png(640, 200), bia, 12),
            room_file("f-notas", "notas-da-reuniao.md", "text/markdown", QUOTE_MD.encode(), ana, 45),
            room_file("f-resumo2", "reminders/resumo.md", "text/markdown", when(8), ana, 90),
            room_file("f-tela", "tela-celular.png", "image/png", png(240, 480), ana, 60 * 5),
            room_file("f-vendas", "vendas.csv", "text/csv", b"dia,total\n1,10\n2,14\n", bia, 60 * 26),
            room_file("f-painel", "apps/painel.html", "text/html", b"<h1>Painel</h1>", bia, 60 * 30),
            room_file("f-resumo1", "reminders/resumo.md", "text/markdown", when(9), ana, 60 * 50),
            room_file("f-contrato", "contrato.pdf", "application/pdf", b"%PDF-1.4\n%%EOF\n", bia, 60 * 74)]


def embed_app(title, body):
    css = "body{font:14px -apple-system,system-ui,sans-serif;margin:0;padding:16px;background:#f4f7ff;color:#1a2240}" \
          "@media(prefers-color-scheme:dark){body{background:#1b2133;color:#e6ebff}}b{font-size:28px;display:block}"
    return f"<!doctype html><style>{css}</style><h3>{title}</h3>{body}".encode()


EMBED_FILES = [room_file("f-grafico", "apps/grafico.html", "text/html", embed_app("Vendas da semana", "<b>R$ 48,2 mil</b>+12% sobre a anterior"), "bia@example.test", 5),
               room_file("f-painel2", "apps/painel.html", "text/html", embed_app("Painel", "<b>3 deploys</b>hoje, nenhum com erro"), "bia@example.test", 8)]


def embed_room():
    """r-embed: app markers alone on a line in messages (thread c8755d21): two room apps live, a connection's app (its
    "Abrir" button) and the oldest past the newest three ("Carregar app")."""
    now, ana, bia = int(time.time() * 1000), "ana@example.test", "bia@example.test"
    msgs = [{"id": 1, "thread": "main", "author": bia, "ts": now - 30 * 60000, "text": "O painel de ontem:\n[[app:room/painel|p]]"},
            {"id": 2, "thread": "main", "author": ana, "ts": now - 20 * 60000, "text": "As vendas no app da loja:\n[[app:0123456789ab/vendas?mes=12|m]]"},
            {"id": 3, "thread": "main", "author": bia, "ts": now - 10 * 60000, "text": "Olha o gráfico:\n[[app:room/grafico|p]]\nO que acham?"},
            {"id": 4, "thread": "main", "author": ana, "ts": now - 5 * 60000, "text": "[[app:room/painel|p]]"}]
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": msgs, "epics": [],
            "members": [ana, bia], "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana], "doc": "", "full": ["main"],
            "files": EMBED_FILES, "filesN": len(EMBED_FILES), "pins": []}


def files_room(room):
    """room.get for mode files: as the server, only the newest files, and how many there are."""
    if room == "r-embed":
        return embed_room()
    now, ana, bia = int(time.time() * 1000), "ana@example.test", "bia@example.test"
    files = [] if room == "r-vazia" else ROOM_FILES
    msgs = [{"id": 1, "thread": "main", "author": bia, "ts": now - 12 * 60000, "text": "Subi a capa nova.", "files": files[:1]},
            {"id": 2, "thread": "main", "author": ana, "ts": now - 10 * 60000, "text": "Ficou boa!"}]
    return {"t": "state", "me": ana, "book": {"title": "Sala de teste", "owner": ana}, "messages": msgs, "epics": [],
            "members": [ana, bia], "names": {ana: "Ana Teste", bia: "Bia Teste"}, "online": [ana], "doc": "", "full": ["main"],
            "files": files[:2], "filesN": len(files), "pins": FILE_PINS}


def files_command(room, cmd):
    """The events a room command answers with (files.get, pin.add, pin.del)."""
    t = cmd.get("t")
    if t == "files.get":
        return [] if os.environ.get("FILES_LIST") == "never" else [{"t": "files", "files": [] if room == "r-vazia" else EMBED_FILES if room == "r-embed" else ROOM_FILES}]
    with lock:
        if t == "pin.add":
            FILE_PINS.append({"id": f"p{len(FILE_PINS) + 1}", "kind": cmd.get("kind"), "ref": cmd.get("ref"), "by": "ana@example.test"})
        elif t == "pin.del":
            FILE_PINS[:] = [p for p in FILE_PINS if p["id"] != cmd.get("id")]
        else:
            return []
        PUSH.append({"book": room, "event": {"t": "pins", "pins": FILE_PINS[:]}})  # everyone in the room hears it, the sender too
    return []


# the threads Ana dismissed in r-produto (thread.dismiss), kept so a room.get read again still says them
THREADS_DISMISSED = {"e1"} if THREADS_PAUSED else set()


def threads_room():
    """room.get of r-produto for mode threads: four threads (test data), the first with its two lines."""
    now = int(time.time() * 1000)
    ana, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"

    def epic(eid, title, owner, ago_min, status="doing", tasks=0, done=0, **more):
        return {"id": eid, "title": title, "owner": owner, "status": status, "created": now - ago_min * 60000,
                "last": now - ago_min * 60000, "from_msg": 1,
                "tasks": [{"id": f"{eid}t{i}", "title": f"Passo {i + 1}", "done": i < done, "status": "done" if i < done else "todo",
                           "owner": owner} for i in range(tasks)], **more}
    msgs = [{"id": 1, "thread": "main", "author": ana, "ts": now - 40 * 60000, "text": "Bom dia! Vamos priorizar o login."},
            {"id": 2, "thread": "e1", "author": ana, "ts": now - 30 * 60000, "text": "O login cai quando troca de rede."},
            {"id": 3, "thread": "e1", "author": ana, "kind": "agent", "via": "claude-2", "ts": now - 29 * 60000,
             "text": "Reproduzi. Vou abrir um PR."},
            {"id": 4, "thread": "e2", "author": bia, "kind": "agent", "via": "claude-3", "ts": now - 20 * 60000,
             "text": "Ajustei os textos do passo 2."}]
    e1 = epic("e1", os.environ.get("E1_TITLE", "Corrigir login no Android"), ana, 5, status=os.environ.get("E1_STATUS", "doing"), tasks=3, done=1)
    acks = []
    if THREADS_DOING:
        e1["tasks"][1].update(title="Reproduzir a queda ao trocar de rede", status="doing",
                              doing={"at": now - 12 * 60000, "by": ana, "name": "claude", "kind": "claude"})
        acks = [{"msg_id": 2, "agent": "pc1", "email": ana, "who": "claude-opus-5-5", "name": "claude", "kind": "claude",
                 "status": "doing", "ts": now - 60000}]
    # PRODUTO_TITLE / E1_TITLE / E1_STATUS: another room name, thread title and status (the bar's header-* prints)
    return {"t": "state", "me": ana, "book": {"title": os.environ.get("PRODUTO_TITLE", "Produto"), "owner": ana}, "messages": msgs, "acks": acks,
            "epics": [e1,
                      epic("e2", "Ajustar onboarding do app", bia, 20, status="todo"),
                      epic("e3", "Relatório de uso semanal", ana, 60),
                      epic("e4", "Revisar contrato de API", caio, 90, status="todo", can_kill=[ana, caio])],
            "members": [ana, bia, caio], "names": NAMES, "online": [ana], "doc": "", "full": ["e1", "main"],
            # only an agent wrote there: a bold title, no mark; THREADS_UNREAD=e2,e3,e4 for more (bench/thread-stays.sh)
            "unread": os.environ.get("THREADS_UNREAD", "e2").split(","),
            # THREADS_PINS=1: two links and a live page pinned (bench/pins-top.sh: the Fixados block over the threads)
            "pins": [{"id": "p1", "kind": "link", "ref": "https://example.com/briefing", "title": "Briefing", "author": ana},
                     {"id": "p2", "kind": "link", "ref": "https://github.com/example/site", "title": "Repositório do site", "author": ana},
                     {"id": "p3", "kind": "live", "ref": "https://example.com/llms.txt", "title": "Página de teste", "author": ana}]
                    if os.environ.get("THREADS_PINS") else [],
            "dismissedThreads": sorted(THREADS_DISMISSED)}  # as the room's state says them (Book.dismissedThreads)


def busca_me():
    """/api/me for mode busca: rooms and DMs whose ids a link accepts (/b/<6 to 40 of a-z0-9>)."""
    now = int(time.time() * 1000)
    ana = "ana@example.test"

    def room(rid, title, pos):
        return {"id": rid, "title": title, "position": pos, "created_at": pos, "updated_at": now - pos * 3600000, "owner": ana,
                "members": f"{ana},bia@example.test", "last_human_id": 1, "read_id": 1}

    def dm(did, other):
        return {"id": did, "title": "", "dm": 1, "members": f"{ana},{other}", "updated_at": now - 600000, "last_human_id": 3,
                "last_agent_id": 0, "read_id": 3, "last_by": other, "last_by_name": NAMES[other], "last_text": "Valeu!", "peer_name": NAMES[other]}
    books = [room("testes000001", "Sala de teste", 1), room("aurora000001", "Projeto Aurora", 2), room("apoio0000001", "Sala de apoio", 3),
             room("atalhos00001", "Sala com atalhos", 4),
             {"id": "dm0000000000000000self", "title": "", "dm": 1, "members": ana, "updated_at": now - 86400000},
             dm("dm000000000000000000b1", "bia@example.test"), dm("dm000000000000000000c1", "caio@example.test")]
    return {"email": ana, "name": "Ana Teste", "dm": "dm0000000000000000self", "books": books, "waits": [], "counts": {},
            "people": [{"email": e, "name": n} for e, n in NAMES.items() if e != ana], "friends": [], "archived_dms": 0, "folders": []}


DIGIT_TITLES = ["Revisar o fluxo de cadastro", "Atualizar a página de preços", "Preparar a demo de sexta", "Escrever o guia de onboarding",
                "Configurar o domínio de teste", "Trocar o ícone do app", "Medir o tempo de carga", "Corrigir o link do rodapé",
                "Planejar a pesquisa com clientes", "Organizar a pasta de arquivos", "Fechar o relatório do mês", "Testar o convite por e-mail"]


def busca_room(rid):
    """room.get for mode busca; None: a room Ana is not in. atalhos00001 is the web's own test room (decocms/chat
    scripts/screens.ts --digits): a colleague's threads and done ones among hers, so each chip draws another list."""
    book = next((b for b in BUSCA_ME["books"] if b["id"] == rid), None)
    if not book:
        return None
    now = int(time.time() * 1000)
    ana, bia = "ana@example.test", "bia@example.test"
    threads = [("e0000002", "Preparar a demo de sexta", ana, False)] if rid == "aurora000001" else []
    if rid == "atalhos00001":
        threads = [(f"d00000{i + 1:02d}", t, bia if i % 4 == 1 else ana, i % 6 == 3) for i, t in enumerate(DIGIT_TITLES)]
    msgs = [{"id": 1, "thread": "main", "author": ana, "ts": now - 90 * 60000, "text": "Bom dia!"}]
    epics = []
    for i, (eid, title, owner, done) in enumerate(threads):
        at = now - (80 - i) * 60000
        epics.append({"id": eid, "title": title, "owner": owner, "status": "done" if done else "todo", "created": at, "last": at,
                      "from_msg": 1, "tasks": []})
        msgs.append({"id": 2 + i, "thread": eid, "author": owner, "ts": at, "text": "Eu vejo isto hoje."})
    return {"t": "state", "me": ana, "book": {"title": book["title"], "owner": ana}, "messages": msgs, "epics": epics,
            "members": book["members"].split(","), "names": NAMES, "online": [ana], "doc": "", "full": ["main", *[t[0] for t in threads]]}
def forward_room():
    """room.get of r-produto for mode forward: a conversation to pick from, short enough to fit a screen whole (a probe
    clicks what is drawn), and threads_room's threads."""
    now = int(time.time() * 1000)
    ana, bia, caio = "ana@example.test", "bia@example.test", "caio@example.test"

    def line(i, who, ago, text, **more):
        return {"id": i, "thread": "main", "author": who, "ts": now - ago * 60000, "text": text, **more}
    files = [{"id": "f-print", "name": "plano-do-evento.png", "type": "image/png", "size": len(FORWARD_PNG), "author": ana, "ts": now},
             {"id": "f-plano", "name": "plano.pdf", "type": "application/pdf", "size": 23, "author": ana, "ts": now}]
    msgs = [line(31, bia, 70, "Oi Ana, conseguiu ver o espaço do evento?"),
            line(32, ana, 60, "Consegui! Fechei o orçamento com o salão.\n\nFicou em duas parcelas."),
            line(34, bia, 40, "Boa! A primeira é em dezembro?"),
            line(35, "ai", 35, "Lembrete: confirmar o buffet", tag="reminder"),
            line(36, ana, 30, "Segue o plano com as datas.", files=files),
            line(37, bia, 20, "", deleted=now - 19 * 60000),
            line(38, bia, 10, "Perfeito, vou mandar pro financeiro hoje.")]
    return {**threads_room(), "messages": msgs, "full": ["main"], "members": [ana, bia, caio]}


def forward_search(path):
    """GET /api/search for mode forward (shared/schemas.ts SearchResult): threads whose title has the query."""
    q = parse_qs(path.partition("?")[2]).get("q", [""])[0].lower()
    threads = [{"id": "x1", "title": "Pagamento do evento", "room_id": "room-expiry", "room": "Sala de teste", "done": False, "ts": 1},
               {"id": "x2", "title": "Pagamento antigo", "room_id": "room-expiry", "room": "Sala de teste", "done": True, "ts": 1},
               {"id": "e1", "title": "Corrigir login no Android", "room_id": "r-produto", "room": "Produto", "done": False, "ts": 1}]
    return {"rooms": 2, "epics": [t for t in threads if q in t["title"].lower()], "messages": []}


SMART_ID = "si0123456789abcdef0123"
# Ana's chat channel (decocms/chat src/chatChannel.ts): its notices are copied into the Inbox
CHANNEL_ID = "ch0123456789abcdef0123"
NOTICE = "Novidade: o Inbox agora mora no chat. Avisos, novidades e o seu resumo do dia num lugar só."


def smart_room():
    """room.get of the Inbox room: Ana's daily review asked of her agent, its answer, and the doc "Hoje"."""
    now = int(time.time() * 1000)
    ana = "ana@example.test"
    review = ("Bom dia! Revisei suas salas: **3 coisas** precisam de você.\n\n"
              "1. **Produto** · Bia pergunta se o onboarding novo sobe hoje. Próximo passo: responder sim ou não.\n"
              "2. **Design** · a task \"Ícones do menu\" está em revisão. Próximo passo: aprovar ou pedir ajuste.\n"
              "3. **Vendas** · a thread \"Proposta Acme\" está pronta pra fechar.\n\n"
              "No ritmo atual o Codex acaba quinta: deixei as tarefas longas no Claude.")
    msgs = [{"id": 1, "thread": "main", "author": ana, "ts": now - 20 * 60000, "text": "Revisão do dia @ana-claude", "tag": "reminder"},
            {"id": 2, "thread": "main", "author": ana, "kind": "agent", "agent_name": "claude", "ts": now - 19 * 60000, "text": review},
            {"id": 3, "thread": "main", "author": "ai", "ts": now - 60000, "text": brief_text(), "card": json.dumps(brief_card(now))},
            # an official notice of the chat channel, copied in just after the summary (its own header and pill)
            {"id": 4, "thread": "main", "author": "ai", "ts": now - 30000, "text": NOTICE, "client_id": "chat-notice-41"}]
    if TRACK:
        msgs.append({"id": 5, "thread": "main", "author": "ai", "ts": now - 20000,
                     "text": "**Comunicado: Atualizar o cadastro no portal**\n\nEnviado para 6 pessoas.", "card": json.dumps(track_card(now))})
    doc = ("# Hoje\n\n## Andando sem você\n\n- **deco.chat desktop**: o Claude da Bia está no PR do Inbox novo.\n"
           "- **Infra**: deploy de ontem estável, nada a fazer.\n\n## O que eu li\n\n- 14 mensagens em 5 salas desde ontem.\n")
    return {"t": "state", "me": ana, "book": {"title": "Inbox inteligente", "owner": ana}, "messages": msgs, "epics": [],
            "members": [ana], "names": {ana: "Ana Teste"}, "online": [ana], "doc": doc}


def smart_search(path):
    """GET /api/books/<Inbox>/search?q= for mode smart (scripts/screenshots.sh `smart-search`): the Inbox room's lines
    (smart_room) whose words all match, newest first, one page."""
    from urllib.parse import urlsplit
    q = parse_qs(urlsplit(path).query).get("q", [""])[0].lower()
    msgs = smart_room()["messages"]
    hits = [m for m in msgs if all(w in m["text"].lower() for w in q.split() if len(w) > 1)]
    log(f"SEARCH {SMART_ID} q={q} -> {len(hits)}")
    return {"messages": [{"id": m["id"], "thread": m["thread"], "topic": None, "author": m["author"], "by_agent": m.get("kind") == "agent",
                          "agent_name": m.get("agent_name"), "via": None, "ts": m["ts"], "files": [], "snippet": m["text"][:160]}
                         for m in sorted(hits, key=lambda m: -m["id"])], "more": False}


def track_card(now):
    """A broadcast's tracking card (decocms/chat shared/broadcast.ts BroadcastTrack), as the server keeps it on its line
    in the sender's Inbox: a plain card for other clients, the tracking in its state (`broadcast_track`)."""
    track = {"v": 1, "id": "bc0001", "title": "Atualizar o cadastro no portal", "mode": "done", "due": time.strftime("%Y-%m-%d", time.localtime(time.time() + 2 * 86400)),
             "total": 6, "created_at": now - 3 * 3600000, "sent_at": now - 3 * 3600000, "closed_at": None, "nudged_at": None,
             "counts": {"queued": 0, "failed": 0, "pending": 3, "done": 2, "read": 4, "replied": 1, "dismissed": 1},
             "pending": [{"email": "bia@example.test", "name": "Bia Souza", "avatar": None},
                         {"email": "caio@example.test", "name": "Caio Lima", "avatar": None},
                         {"email": "davi@example.test", "name": "Davi Souza", "avatar": None}], "rev": 3}
    elements = {"card": {"type": "Card", "props": {"title": "Comunicado: Atualizar o cadastro no portal"}, "children": []}}
    return {"root": "card", "elements": elements, "state": {"broadcast_track": track}}


def compose_preview(body):
    """POST /api/broadcasts/preview for mode smart: the picked people (manual), three of each picked room's people,
    one out of reach, you left out (src/broadcast_compose.rs)."""
    try:
        audience = json.loads(body).get("audience") or {}
    except (ValueError, AttributeError):
        audience = {}
    exclude = set(audience.get("exclude") or [])
    people = [{"email": e, "name": NAMES.get(e), "avatar": None, "via": ["manual"]} for e in audience.get("people") or []]
    for room in audience.get("rooms") or []:
        for e, n in (("bia@example.test", "Bia Souza"), ("caio@example.test", "Caio Reis"), ("davi@example.test", "Davi Melo")):
            if not any(p["email"] == e for p in people):
                people.append({"email": e, "name": n, "avatar": None, "via": [f"room:{room}"]})
    for d in audience.get("domains") or []:
        people.append({"email": f"eva@{d}", "name": "Eva Prado", "avatar": None, "via": [f"domain:{d}"]})
    removed = [p for p in people if p["email"] in exclude]
    people = [p for p in people if p["email"] not in exclude]
    excluded = [{"email": "ana@example.test", "name": "Ana", "reason": "self"},
                {"email": "fora@outra.test", "name": "Fábio", "reason": "out_of_reach"}]
    excluded += [{"email": p["email"], "name": p["name"], "reason": "removed"} for p in removed]
    counts = {"self": 1, "out_of_reach": 1}
    if removed:
        counts["removed"] = len(removed)
    return {"count": len(people), "max": 200, "over": False, "recipients": people, "excluded": excluded,
            "excluded_count": counts}


def track_detail():
    """GET /api/broadcasts/<id> of the tracking card's broadcast: its people (the web's "Ver todos")."""
    now = int(time.time() * 1000)
    def r(email, name, status, read=None, replied=None, reply=None, done=None, book=True):
        return {"email": email, "name": name, "avatar": None, "status": status, "error": None,
                "book_id": "dm00000000000000000" + email[:3] if book else None, "thread": "e1" if book else None,
                "read_at": read, "replied_at": replied, "last_reply": reply, "done_at": done, "nudged_at": None}
    people = [r("bia@example.test", "Bia Souza", "pending", read=now - 2 * 3600000),
              r("caio@example.test", "Caio Lima", "pending"),
              r("davi@example.test", "Davi Souza", "pending", read=now - 3600000),
              r("fabi@example.test", "Fabi Rocha", "done", read=now - 2 * 3600000, replied=now - 90 * 60000, reply="Feito, mandei o comprovante.", done=now - 80 * 60000),
              r("gui@example.test", "Gui Alves", "done", read=now - 100 * 60000, done=now - 95 * 60000),
              r("helo@example.test", "Helo Dias", "dismissed")]
    return {"broadcast": {"id": "bc0001", "title": "Atualizar o cadastro no portal", "closed_at": None, "total": 6},
            "body": "Atualizem o cadastro no portal até sexta.", "recipients": people}


def triage_peek(book, thread):
    """POST /api/smart-inbox/triage's item (decocms/chat shared/schemas.ts TriagePeekItem): the thread doc's Agora,
    a pull request and a file."""
    agora = {"e3": "A Bia reescreveu o texto da busca vazia e quer o seu OK antes de subir; falta decidir o tom do botão.",
             "e1": "O plano do Q1 está fechado, menos a meta nova: o agent espera você escolher entre 12% e 15%."}
    now = int(time.time() * 1000)
    return {"book_id": book, "thread": thread, "summary": agora.get(thread), "summary_at": now - 3600000, "last_ts": now - 60000,
            "stale": False,
            # its "Arquivos" (the focus mode's chips): the pull requests the thread names, its files
            "prs": [{"url": "https://github.com/decocms/chat/pull/1643", "repo": "decocms/chat", "n": 1643}],
            "files": [{"id": "f-" + thread, "name": "busca-vazia-v2.pdf", "type": "application/pdf"}]}


def triage_thread(book, thread):
    """POST /api/smart-inbox/triage/thread (decocms/chat Book.triageThread): the thread's newest rows as the room sends
    them, oldest first, two days of them, with older ones left in the thread (`more`)."""
    now = int(time.time() * 1000)
    me, bia = "ana@example.test", "bia@example.test"
    day = 86400000
    agent = {"author": me, "kind": "agent", "agent_name": "claude", "agent_kind": "claude"}
    lines = [
        (bia, 26 * 60, "Subi o rascunho do texto da busca vazia no doc. Ficou assim:\n\n> Não achamos nada com esse nome. Tente outra palavra ou veja as categorias.", {}),
        (me, 25 * 60, "Gostei. Só tiraria o \"esse nome\", fica frio.", {}),
        (bia, 24 * 60 + 50, "Faz sentido. Vou pedir pro agent comparar as versões.", {}),
        (me, 3 * 60, "Comparei as duas versões:\n\n- **A**: mais curta, 9 palavras\n- **B**: sugere as categorias, 14 palavras\n\nA B converteu melhor no teste de ontem.", agent),
        (bia, 15, "Fico com a B. @ana pode revisar o tom do botão? Está \"Ver categorias\".", {}),
        (bia, 14, "Se estiver ok, subo hoje.", {}),
    ]
    rows = []
    for i, (who, ago, text, extra) in enumerate(lines):
        row = {"id": 400 + i, "thread": thread, "author": who, "ts": now - ago * 60000, "text": text}
        row.update(extra)
        rows.append(row)
    return {"messages": rows, "names": {bia: "Bia Souza", me: "Ana"}, "me": me, "more": True}


def brief_text():
    return "Bom dia, Ana. **4 precisam de você**, 2 parecem concluídas e 1 está parada."


def brief_card(now):
    """chat's summary of the day (decocms/chat shared/inboxBrief.ts), as the server posts it in the Inbox: a plain card
    for other clients, the summary in its state (`inbox_brief`), drawn by src/brief.rs. The web's screens' rows (mock
    v5: six that need you, one back after a dismissal, three that look done, three stuck, three offered to "Dispensar N
    paradas…"), two dismissed today ("N dispensadas · ver")."""
    def need(book, room, thread, title, verb, ago, who, line, refs, back=None):
        row = {"key": f"{book}/{thread}", "book": book, "room": room, "thread": thread, "title": title, "since": now - ago * 60000,
               "verb": verb, "who": who, "line": line, "refs": refs, "msg": 31}
        if back:
            row["back"] = back
        return row
    needs = [need("r-produto", "Produto", "e1", "Plano do Q1", "decide", 2 * 1440, "chat", "Seu agent pergunta: fecho o plano do Q1 com a meta nova?", ["a40"]),
             need("r-design", "Design", "e2", "Frete grátis acima de R$ 199", "approve", 300, "chat", "Seu Claude pede permissão: Bash", ["b41"], back="agent"),
             need("r-vendas", "Vendas", "e3", "Loja", "review", 180, "Bia", "Revisar o texto da busca vazia", ["t9"], back="mention"),
             need("r-produto", "Produto", "e4", "Preço do plano anual", "reply", 12, "Bia", "@ana o anual sai com 20% mesmo?", ["m31"]),
             need("r-design", "Design", "e9", "Copy do onboarding", "reply", 5 * 1440, "Caio", "Fecha a copy do passo 2?", ["m32"]),
             need("r-vendas", "Vendas", "e10", "Proposta da Acme", "reply", 3 * 1440, "Duda", "Viu a proposta?", ["m33"])]
    done = [{"key": "r-produto/e5", "book": "r-produto", "room": "Produto", "thread": "e5", "title": "Review #1308", "since": now - 5 * 3600000, "proof": "delivered"},
            {"key": "r-produto/e6", "book": "r-produto", "room": "Produto", "thread": "e6", "title": "Paridade do layout", "since": now - 20 * 3600000,
             "proof": "said", "quote": "Os dois lados batem, pronto pra fechar."},
            {"key": "r-infra/e11", "book": "r-infra", "room": "Infra", "thread": "e11", "title": "Migrar o DNS", "since": now - 26 * 3600000, "proof": "tasks"}]
    def stuck_row(book, room, thread, title, days, email, name, handle, line):
        return {"key": f"{book}/{thread}", "book": book, "room": room, "thread": thread, "title": title, "since": now - days * 86400000,
                "who": {"email": email, "name": name, "handle": handle}, "line": line}
    stuck = [stuck_row("r-produto", "Produto", "e7", "Webhook do PR feed", 3, "bia@example.test", "Bia", "bia-souza", "Bia, é por sala. Consegue trocar o do Produto até sexta?"),
             stuck_row("r-vendas", "Vendas", "e12", "Contrato da Aurora", 4, "bruno@example.test", "Bruno", "bruno", "Bruno, saiu a assinatura?"),
             stuck_row("r-design", "Design", "e13", "Orçamento do coffee", 3, "carla@example.test", "Carla", "carla", "Carla, fechou o valor?")]
    def sweep_row(n, why):
        return {"key": n["key"], "book": n["book"], "room": n["room"], "thread": n["thread"], "title": n["title"], "since": n["since"],
                "verb": n["verb"], "why": why, "refs": []}
    sweep = [sweep_row(needs[4], "moved"), sweep_row(needs[5], "read"),
             {"key": "r-infra/e14", "book": "r-infra", "room": "Infra", "thread": "e14", "title": "Atualizar a documentação do deploy antigo da Infra",
              "since": now - 6 * 86400000, "verb": "reply", "why": "resolved", "refs": []}]
    # "N dispensadas · ver" (decocms/chat#1763): what Ana dismissed privately today, newest first
    dismissed = [{"key": "r-vendas/e15", "book": "r-vendas", "room": "Vendas", "thread": "e15", "title": "Planilha de metas do Q4", "since": now - 40 * 60000},
                 {"key": "r-infra/e16", "book": "r-infra", "room": "Infra", "thread": "e16", "title": "Alerta de disco no staging", "since": now - 3 * 3600000}]
    brief = {"v": 1, "day": time.strftime("%Y-%m-%d"), "at": now, "name": "Ana", "needs": needs, "done": done, "stuck": stuck,
             "total": {"needs": 7, "done": 3, "stuck": 3}, "sweep": sweep, "dismissed": dismissed}
    links = {"n": {"type": "Section", "props": {"title": "Precisa de você"}, "children": ["n0"]},
             "n0": {"type": "LinkButton", "props": {"label": "Plano do Q1 · decidir", "url": "/b/r-produto?t=e1"}, "children": []},
             "card": {"type": "Card", "props": {"title": "Resumo do dia"}, "children": ["n"]}}
    return {"root": "card", "elements": links, "state": {"inbox_brief": brief}}


def smart_me():
    """/api/me for mode smart: rooms with their newest line, two DMs, and waits of each kind (Precisa de você)."""
    now = int(time.time() * 1000)
    me = "ana@example.test"
    rooms = [("r-produto", "Produto", 12, "bia@example.test", "Bia Souza", "Sobe hoje o onboarding novo?", 1),
             ("r-design", "Design", 50, "caio@example.test", "Caio Lima", "Subi os ícones novos no Figma", 0),
             ("room-expiry", "deco.chat desktop", 95, me, "Ana Teste", "Bora testar a versão nova", 0),
             ("r-vendas", "Vendas", 300, "duda@example.test", "Duda Reis", "Proposta enviada pra Acme", 0),
             ("r-infra", "Infra", 1500, "edu@example.test", "Edu Prado", "Deploy estável", 0)]
    books = [{"id": rid, "title": t, "position": i + 1, "created_at": i, "updated_at": now - ago * 60000, "owner": me,
              "last_human_id": 5, "read_id": 5 - unread, "last_by": by, "last_by_name": name, "last_text": text}
             for i, (rid, t, ago, by, name, text, unread) in enumerate(rooms)]
    # unread and only an agent wrote: the title is bold, with no mark at the row's end (as the web)
    agent = {"last_agent_id": 8, "last_agent": 1, "last_agent_name": "claude"}
    books[-1].update(agent, last_text="Deploy estável, nada a fazer")

    def dm(did, other, ago, by, text, read=3, **more):
        return {"id": did, "title": "", "dm": 1, "members": f"{me},{other}", "updated_at": now - ago * 60000,
                "last_human_id": 3, "read_id": read, "last_by": by, "last_by_name": NAMES.get(by, ""), "last_text": text,
                "peer_name": NAMES[other], **more}
    # the Inbox's own row (decocms/chat#1460: a DM with chat once it has a line; not a DM row in the Inbox's lists):
    # its newest notice, not read yet
    books.append({"id": SMART_ID, "title": "chat", "dm": 1, "owner": me, "members": f"{me},ai", "peer_name": "chat", "updated_at": now - 30000,
                  "last_human_id": 0, "last_agent_id": 41, "read_id": 40, "last_by": "ai", "last_text": NOTICE})
    books += [{"id": "dm0000000000000000self", "title": "", "dm": 1, "members": me, "updated_at": now - 60000,
               "last_human_id": 1, "read_id": 1, "last_by": me, "last_text": "Notas para amanhã"},
              dm("dm000000000000000000b1", "bia@example.test", 8, "bia@example.test", "Te mando o link já já", read=2),
              dm("dm000000000000000000d1", "duda@example.test", 30, "duda@example.test", "Resumo da call pronto", **agent),
              dm("dm000000000000000000c1", "caio@example.test", 240, me, "Fechado, valeu!")]

    def w(book, room, ref, thread, topic, author, text, ago):
        return {"book_id": book, "room": room, "ref": ref, "thread": thread, "topic": topic, "author": author,
                "author_name": NAMES.get(author), "text": text, "ts": now - ago * 60000}
    waits = [w("r-produto", "Produto", "m31", "e1", "Onboarding novo", "bia@example.test", "@ana sobe hoje?", 12),
             w("r-design", "Design", "t9", "e2", "Ícones do menu", "caio@example.test", "Ícones do menu", 50),
             w("room-expiry", "deco.chat desktop", "a40", "main", None, me, "Posso subir a 1.12?", 95),
             w("r-vendas", "Vendas", "ee3", "e3", "Proposta Acme", "", "review|4/4", 26 * 60),
             w("r-produto", "Produto", "ue1", "e1", "Onboarding novo", "bia@example.test", "", 12)]
    people = [{"email": e, "name": n} for e, n in NAMES.items() if e != me]
    return {"email": me, "name": "Ana Teste", "dm": "dm0000000000000000self", "books": books, "waits": waits,
            "counts": {"r-produto": {"e1": 2}, "r-design": {"e2": 1}}, "people": people, "friends": [], "folders": []}


def smart_threads():
    now = int(time.time() * 1000)
    me = "ana@example.test"

    def t(book, room, thread, title, creator, author, text, ago):
        return {"book_id": book, "room": room, "thread": thread, "title": title, "why": ["wrote"], "creator": creator,
                "creator_agent": None, "last": {"id": 1, "author": author, "author_name": NAMES.get(author), "kind": None,
                                                "name": None, "via": None, "text": text},
                "ts": now - ago * 60000, "done": False, "status": "doing", "tasks": {"done": 0, "total": 0}}
    return [t("r-produto", "Produto", "e1", "Onboarding novo", "bia@example.test", "bia@example.test", "@ana sobe hoje?", 12),
            t("r-design", "Design", "e2", "Ícones do menu", "caio@example.test", "caio@example.test", "Subi os ícones novos no Figma", 50),
            t("r-vendas", "Vendas", "e3", "Proposta Acme", me, "duda@example.test", "Proposta enviada pra Acme", 300)] + (
        # SMART_MORE=1: a fourth, so three dones in a row leave one (bench/inbox-done.sh)
        [t("r-design", "Design", "e4", "Paleta do site", "caio@example.test", "caio@example.test", "Paleta nova no ar", 600)]
        if os.environ.get("SMART_MORE") else [])


def smart_agents():
    """GET /api/books/<id>/agents for mode smart: Claude on (41% of the week, on pace), Codex off (62%: it runs out
    before the reset), and a Mac mini whose Claude never joined (Ligar como @claude-2)."""
    now = time.time()
    day = 86400
    ana = "ana@example.test"
    claude = {"id": "a1", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana",
              "managed": True, "online": True, "on": not AGENTS_OFF, "listening": not AGENTS_OFF,
              "usage": {"seven_day": {"pct": 41, "resets_at": int(now + 3 * day)},
                        "five_hour": {"pct": 18, "resets_at": int(now + 7200)}, "at": int(now * 1000)}}
    codex = {"id": "a2", "name": "codex", "kind": "codex", "machine": "m1", "machine_name": "MacBook da Ana",
             "managed": True, "online": True, "on": False, "listening": False,
             "usage": {"seven_day": {"pct": 62, "resets_at": int(now + 3 * day)}, "at": int(now * 1000)}}
    return {"mine": [claude, codex],
            "callable": [{"id": a["id"], "email": ana, "source": "agent", "name": a["name"], "kind": a["kind"],
                          "on": a["on"], "listening": a["listening"]} for a in (claude, codex)],
            "machines": [{"id": "m1", "name": "MacBook da Ana", "online": True, "kinds": {"claude": "2.1.0", "codex": "0.50.0"}},
                         {"id": "m2", "name": "Mac mini", "online": True, "kinds": {"claude": "2.1.0"}}],
            "roster": [], "claude_on": not AGENTS_OFF}


TEAM_MEMBERS = ["ana@example.test", "bia@example.test", "caio@example.test", "duda@example.test", "edu@example.test", QUIET]
TEAM_ONLINE = TEAM_MEMBERS[:4]


def team_room(now):
    """room.get of Produto in mode team: six people, four online, and Caio's Claude doing his newest line (an ack)."""
    said = [("bia@example.test", "Subi o onboarding novo no staging."), ("caio@example.test", "@claude revisa o PR do checkout?"),
            ("ana@example.test", "Boa, olho depois do almoço.")]
    return {"members": TEAM_MEMBERS, "online": TEAM_ONLINE,
            "messages": [{"id": 31 + i, "thread": "main", "author": who, "ts": now - (3 - i) * 60000, "text": text}
                         for i, (who, text) in enumerate(said)],
            "acks": [{"msg_id": 32, "agent": "pc1", "email": "caio@example.test", "who": "claude-opus-5-5", "name": "claude",
                      "status": "doing", "ts": now - 60000}]}


def team_agents():
    """GET /api/books/r-produto/agents in mode team: Ana's five agents (Claude listening on her MacBook with its plan's
    5h and week, Codex off, claude-api in the cloud, codex-ci and claude-docs off) and the processes the room sees of
    the others (Caio has four: his Claude working on a line, the chip's "+3")."""
    now = int(time.time() * 1000)
    hour = 3600_000
    ana = "ana@example.test"
    ctx = lambda pct: {"tokens": pct * 2000, "window": 200000, "at": now, "limits": {}}
    # shared/subscriptionUsage.ts UsageEntry: 5h resets in 2 h (3 h gone), the week in 3 days (4 gone)
    usage = lambda five, week, plan=None: {"five_hour": {"pct": five, "resets_at": (now + 2 * hour) // 1000},
                                           "seven_day": {"pct": week, "resets_at": (now + 72 * hour) // 1000}, "at": now,
                                           "account": {"email": ana, **({"plan": plan} if plan else {})}}
    persona = lambda id, name, kind, machine, on, listening, process=None, u=None: {
        "id": id, "name": name, "kind": kind, "machine": "m1", "machine_name": machine, "managed": True, "online": True,
        "on": on, "listening": listening, **({"process": process} if process else {}), **({"usage": u} if u else {})}
    mine = [{**persona("a1", "claude", "claude", "MacBook da Ana", True, True, "p1", usage(64, 38, "Max")), "avatar": 3},
            persona("a2", "codex", "codex", "MacBook da Ana", False, False, None, usage(22, 31)),
            persona("a3", "claude-api", "claude", "nuvem", True, True, "p2", usage(8, 12, "Max")),
            persona("a4", "codex-ci", "codex", "servidor CI", False, False, "p3"),
            persona("a5", "claude-docs", "claude", "Linux", False, False, None, usage(0, 54, "Pro"))]
    other = lambda email, who, repo, name, listening=True, seen=now, pct=None: {
        "email": email, "who": who, "repo": repo, "listening": listening, "all_rooms": False, "seen_at": seen,
        "name": name, "context": ctx(pct) if pct else None}
    agents = [{"id": "p1", "email": ana, "who": "claude-opus-5-5", "repo": "chat", "listening": True, "all_rooms": False,
               "seen_at": now, "name": "claude", "context": ctx(31), "machine": "m1"},
              {"id": "p2", "email": ana, "who": "claude-opus-5-5", "repo": "api", "listening": True, "all_rooms": False,
               "seen_at": now, "name": "claude-api", "context": ctx(9), "machine": "m1"},
              {"id": "p3", "email": ana, "who": "codex", "repo": "ci", "listening": False, "all_rooms": False,
               "seen_at": now - 3 * hour, "name": "codex-ci", "context": None, "machine": "m1"},
              other("bia@example.test", "claude-opus-5-5", "site", "claude", pct=18),
              other("caio@example.test", "claude-sonnet-5-0", "checkout", "claude", pct=64),
              other("caio@example.test", "codex", "checkout", "codex"),
              other("caio@example.test", "claude-opus-5-5", "api", "claude-api", pct=12),
              other("caio@example.test", "codex", "docs", "codex-docs"),
              other("edu@example.test", "claude-opus-5-5", "api", "claude", listening=False, seen=now - 3 * hour)]
    return {"mine": mine, "agents": agents,
            "callable": [{"id": a["id"], "email": ana, "source": "agent", "name": a["name"], "kind": a["kind"], "machine": "m1",
                          "process": a.get("process"), "on": a["on"], "listening": a["listening"],
                          "context": ctx(31 if a["name"] == "claude" else 9) if a["listening"] else None} for a in mine],
            "machines": [{"id": "m1", "name": "MacBook da Ana", "kind": "herdr", "online": True, "on": True,
                          "kinds": {"claude": "2.1.0", "codex": "0.50.0"}},
                         {"id": "m2", "name": "Mac mini", "kind": "herdr", "online": False, "seen_at": now - 86400_000,
                          "kinds": {"claude": "2.1.0"}}],
            "roster": [], "claude_on": True}


def status_agents():
    """GET /api/books/r-produto/agents in mode status: Ana's agents on her MacBook and her PC (two computers: each line
    names its computer), one per status of "Seus agents" (decocms/chat#1616, shared/agentStatus.ts): claude listening,
    claude-2 reconnecting on its own (2 relaunches, the next one in a minute), codex couldn't reconnect (9 relaunches,
    past RELAUNCH_MAX: "Tentar de novo"), claude-pc not installed on the PC (fail_reason missing, its platform win32:
    "Instalar"), and claude-mini on a Mac mini that sleeps. Every switch is on: a failure is a line, never a switch off."""
    ana = "ana@example.test"
    now = int(time.time() * 1000)
    base = {"managed": True, "on": True, "listening": False, "server_now": now, "switched_at": now - 3600_000}
    mine = [{**base, "id": "a1", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana",
             "online": True, "listening": True},
            {**base, "id": "a2", "name": "claude-2", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana",
             "online": True, "switched_at": now + 60_000, "retries": 2, "fail_reason": "ended"},
            {**base, "id": "a3", "name": "codex", "kind": "codex", "machine": "m1", "machine_name": "MacBook da Ana",
             "online": True, "retries": 9, "fail_reason": "bind"},
            {**base, "id": "a4", "name": "claude-pc", "kind": "claude", "machine": "m2", "machine_name": "PC da Ana",
             "online": True, "retries": 1, "fail_reason": "missing", "fail_detail": "win32"},
            {**base, "id": "a5", "name": "claude-mini", "kind": "claude", "machine": "m3", "machine_name": "Mac mini",
             "online": False}]
    return {"mine": mine, "agents": [{"id": "p1", "email": ana, "name": "claude", "who": "claude-opus-5-5", "listening": True,
                                      "seen_at": now - 60_000, "machine": "m1"}],
            "callable": [{"id": a["id"], "email": ana, "source": "agent", "name": a["name"], "kind": a["kind"],
                          "machine": a["machine"], "on": True, "listening": a["listening"],
                          **({"process": "p1"} if a["listening"] else {})} for a in mine],
            "machines": [{"id": "m1", "name": "MacBook da Ana", "kind": "app", "online": True, "on": True,
                          "kinds": {"claude": "2.1.0", "codex": "0.50.0"}},
                         {"id": "m2", "name": "PC da Ana", "kind": "app", "online": True, "on": True, "kinds": {}},
                         {"id": "m3", "name": "Mac mini", "kind": "app", "online": False, "on": True,
                          "kinds": {"claude": "2.1.0"}}],
            "roster": [], "claude_on": True}


BROADCAST_ME = broadcast_me() if mode == "broadcast" else None
def threads_agents():
    """GET /api/books/<id>/agents for mode threads: Ana's claude-2 runs on her MacBook (a process listening, its
    context, her Claude Max account's 5 hours and week), for the agent's card (scripts/screenshots.sh `card-agent*`)."""
    now = time.time()
    ana = "ana@example.test"
    usage = {"five_hour": {"pct": 18, "resets_at": int(now + 3 * 3600)}, "seven_day": {"pct": 41, "resets_at": int(now + 3 * 86400)},
             "at": int(now * 1000), "account": {"email": ana, "plan": "max"}}
    return {"callable": [{"id": "a1", "email": ana, "source": "agent", "name": "claude-2", "kind": "claude", "on": True,
                          "listening": True, "process": "p1", "machine": "m1", "context": {"tokens": 84000, "window": 200000}}],
            "agents": [{"id": "p1", "email": ana, "name": "claude-2", "who": "claude-opus-4-5", "listening": True,
                        "seen_at": int(now * 1000) - 120000, "machine": "m1"}],
            "mine": [{"id": "a1", "name": "claude-2", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana",
                      "on": True, "listening": True, "working": False, "usage": usage}],
            "machines": [{"id": "m1", "name": "MacBook da Ana", "online": True}],
            "roster": [], "claude_on": True}


SMART_ME = smart_me() if mode == "smart" else None
SMART_THREADS = smart_threads() if mode == "smart" else None
BUSCA_ME = busca_me() if mode == "busca" else None
GROUPS_ME = groups_me() if mode in ("groups", "threads", "forward") else None
RAIL_ME = rail_me() if mode == "rail" else None
MENUS_ME = menus_me() if mode == "menus" else None
INBOX_ME, INBOX = inbox_data() if mode == "inbox" else (None, None)
INBOX_THREADS = inbox_threads() if mode == "inbox" else None
if mode == "boards":
    boards_seed()
if mode == "files":
    ROOM_FILES[:] = files_seed()
srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
srv.daemon_threads = True
with open(port_file, "w") as f:
    f.write(str(srv.server_address[1]))
srv.serve_forever()
