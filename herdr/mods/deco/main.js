// deco: the deco.chat rail for Herdr. Each space is a room tile (the room's icon, else its initial on a coloured
// tile), as the web's rail: 68 px, 36 px tiles rounded 11, a bar on the shown one. Per space, what its agent is doing:
//   green dot     listening: a `deco-chat listen` runs for that room (Herdr says "working" while it waits, so the
//                 process is the source; Herdr's own state can't tell listening from working)
//   green ring    idle: the agent is at its prompt, not listening
//   turning ✻     working (Herdr's agent state, not listening)
//   red !         blocked (asks for permission) or done (finished while you weren't looking)
//   grey dot      no agent in the space
// A space is a room when its folder has `.deco-chat` (or the old `.vibebook`) with `room_id=<id>`. Room icons come
// from the deco.chat desktop app's image cache (~/Library/Caches/deco-chat-desktop/images), copied to
// mods/deco/.rooms/ (hidden: no mod reload) because Herdr's image() only reads under its own folder.

import { View, div, svg, image } from "gpui-kit";
import { v_flex } from "gpui-base";
import { spaces, run, theme, exec, home, appHome, checking, readTextFile, openOverlay, window } from "herdr";

const CACHE = "/Library/Caches/deco-chat-desktop/images";
const ROOMS = "mods/deco/.rooms";
// The web's chart series (theme.rs `series`), for a room without an icon.
const TILES = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"];
const STATUS = {
  listening: "ouvindo",
  idle: "parado, não está ouvindo",
  working: "trabalhando",
  blocked: "esperando você",
  done: "terminou, esperando você",
  none: "sem agent",
};

const hash = (s) => [...s].reduce((h, c) => (h * 31 + c.codePointAt(0)) >>> 0, 7);
const initial = (name) => ([...(name.replace(/^[^\p{L}\p{N}]+/u, "") || name)][0] ?? "?").toUpperCase();

// `deco-chat listen … --room <id>` lines of `ps`; those without --room by their pid (their cwd says the room).
export function listeners(ps) {
  const rooms = new Set(), pids = [];
  for (const line of ps.split("\n")) {
    const m = line.trim().match(/^(\d+)\s+(?:\S*\/)?(?:deco-chat|vibebook) listen\b(.*)$/);
    if (!m) continue;
    const room = m[2].match(/--room[ =](\w+)/)?.[1];
    if (room) rooms.add(room);
    else pids.push(m[1]);
  }
  return { rooms, pids };
}

export default class Deco extends View {
  init(_props, cx) {
    this.room = {}; // folder → room id (null: not a room)
    this.icon = {}; // room id → image path
    this.rooms = new Set(); // rooms with a listener
    this.cwds = new Set(); // folders of listeners without --room
    if (checking()) return;
    this.poll(cx);
    this.sync(cx);
    cx.timer.every(4000, (cx) => window()?.visible !== false && this.poll(cx));
    cx.timer.every(60000, (cx) => this.sync(cx));
  }

  poll(cx) {
    cx.spawn(async (cx) => {
      try {
        const { rooms, pids } = listeners((await exec("ps", ["-axo", "pid=,command="])).stdout);
        const cwds = new Set();
        if (pids.length) {
          const out = (await exec("lsof", ["-a", "-p", pids.join(","), "-d", "cwd", "-Fn"])).stdout;
          for (const l of out.split("\n")) if (l.startsWith("n")) cwds.add(l.slice(1));
        }
        const key = (s) => [...s].sort().join();
        if (key(rooms) !== key(this.rooms) || key(cwds) !== key(this.cwds)) {
          this.rooms = rooms;
          this.cwds = cwds;
          cx.notify();
        }
      } catch (e) {
        console.log(`deco: ps: ${e}`);
      }
    });
  }

  // Which folders are rooms, and each room's newest icon from the desktop app's cache.
  sync(cx) {
    cx.spawn(async (cx) => {
      for (const s of spaces()) {
        if (s.machine || !s.folder) continue;
        let id = null;
        for (const f of [".deco-chat", ".vibebook"]) {
          const text = await readTextFile(`${s.folder}/${f}`).catch(() => null);
          id = text?.match(/room_id=(\w+)/)?.[1] ?? null;
          if (id) break;
        }
        this.room[s.folder] = id;
      }
      const ls = (dir) => exec("ls", [dir]).then((r) => (r.code ? [] : r.stdout.split("\n")), () => []);
      const newest = {};
      for (const name of await ls(home() + CACHE)) {
        const m = name.match(/^api_books_(\w+)_icon-(\d+)$/);
        if (m && (!newest[m[1]] || +m[2] > +newest[m[1]])) newest[m[1]] = m[2];
      }
      const have = new Set(await ls(`${appHome()}/${ROOMS}`));
      const wanted = new Set(Object.values(this.room).filter(Boolean));
      for (const id of wanted) {
        const v = newest[id];
        if (!v) continue;
        const file = `${id}-${v}.png`;
        if (!have.has(file)) {
          await exec("mkdir", ["-p", `${appHome()}/${ROOMS}`]);
          const r = await exec("cp", [`${home()}${CACHE}/api_books_${id}_icon-${v}`, `${appHome()}/${ROOMS}/${file}`]);
          if (r.code) continue;
        }
        this.icon[id] = `${ROOMS}/${file}`;
      }
      cx.notify();
    });
  }

  state(s) {
    const id = this.room[s.folder];
    const listening = id ? this.rooms.has(id) : this.cwds.has(s.folder);
    if (s.status === "blocked") return "blocked";
    if (listening) return "listening";
    return s.status ?? "none";
  }

  tile(t, s) {
    const id = this.room[s.folder];
    const state = this.state(s);
    const ring = (el) => el.absolute().border(2).border_color(t.chrome);
    const icon = id && this.icon[id];
    return div()
      .id(`room-${s.id}`)
      .relative()
      .w(68)
      .h(36)
      .flex_none()
      .flex()
      .justify_center()
      .tooltip(`${s.name}\n${STATUS[state]}`)
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(() => run("space.select", { id: s.id }))
      .on_mouse_down("right", (_e, cx) => {
        cx.stop_propagation();
        openOverlay({ mod: "menu", kind: "popup", width: 200, height: 260, props: { tab: "space", target: { id: s.id } } });
      })
      // the shown space: a bar at the rail's edge
      .when(s.active, (el) => el.child(div().absolute().left(0).top(6).w(3).h(24).rounded(2).bg(t.foreground)))
      .child(
        div()
          .relative()
          .size(36)
          .rounded(11)
          .hover((st) => st.opacity(0.85))
          .child(
            icon
              ? div().size(36).rounded(11).overflow_hidden().border(1).border_color(t.border).child(image(icon).size(36).rounded(11))
              : div()
                  .size(36)
                  .rounded(11)
                  .flex()
                  .items_center()
                  .justify_center()
                  .bg(TILES[hash(s.name) % TILES.length])
                  .text_color("#ffffff")
                  .text_size(15)
                  .font_semibold()
                  .child(initial(s.name)),
          )
          .when(state === "working", (el) =>
            el.child(
              ring(div())
                .left(-6)
                .bottom(-6)
                .size(18)
                .rounded(9)
                .bg(t.chrome)
                .flex()
                .items_center()
                .justify_center()
                .child(svg("mods/deco/star.svg").size(12).text_color(t.working).spin(1000)),
            ),
          )
          .when(state === "blocked" || state === "done", (el) =>
            el.child(
              ring(div())
                .right(-5)
                .bottom(-5)
                .size(18)
                .rounded(9)
                .bg(t.blocked)
                .flex()
                .items_center()
                .justify_center()
                .text_color("#ffffff")
                .text_size(10)
                .font_semibold()
                .child("!"),
            ),
          )
          .when(state === "listening", (el) => el.child(ring(div()).right(-4).bottom(-4).size(14).rounded(7).bg(t.idle)))
          .when(state === "idle", (el) =>
            el.child(ring(div()).right(-4).bottom(-4).size(14).rounded(7).bg(t.chrome).child(div().size_full().rounded(5).border(2).border_color(t.idle))),
          )
          .when(state === "none", (el) => el.child(ring(div()).right(-3).bottom(-3).size(12).rounded(6).bg(t.unknown))),
      );
  }

  button(t, id, icon, tip, action) {
    return div()
      .id(id)
      .size(32)
      .flex_none()
      .rounded(8)
      .flex()
      .items_center()
      .justify_center()
      .text_color(t.muted)
      .hover((st) => st.bg(t.hover).text_color(t.foreground))
      .tooltip(tip)
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(action)
      .child(svg(icon).size(18));
  }

  render() {
    const t = theme();
    return v_flex()
      .size_full()
      .bg(t.chrome)
      .items_center()
      .pt(44) // the macOS window buttons sit above
      .pb(10)
      .child(div().w(24).h(1).flex_none().bg(t.border))
      .child(
        v_flex()
          .id("rooms")
          .w_full()
          .flex_1()
          .min_h(0)
          .pt(10)
          .pb(10)
          .gap(10)
          .overflow_y_scroll()
          .children(spaces().map((s) => this.tile(t, s))),
      )
      .child(this.button(t, "palette", "mods/workspace-chrome/search.svg", "Buscar", () => run("app.palette")))
      .child(this.button(t, "new-space", "mods/deco/plus.svg", "Novo espaço", () => run("space.new")));
  }
}
