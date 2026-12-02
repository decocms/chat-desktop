// deco: the deco.chat rail for Herdr. Each space is a room tile (the room's icon, else its initial on a coloured
// tile), as the desktop app's rail (main.rs `rail`, folders.rs `rail_room`, live_ui.rs `rail_badges`): 68 px, 36 px
// tiles rounded 11 with a hairline, 10 apart, a bar on the shown one, 32 px buttons 36 apart at the foot. Everything is
// multiplied by the deco.chat app's own zoom (⌘+ there; egui's zoom_factor in its storage), so the two rails have the
// same size on screen. Per space, what its agent is doing:
//   green dot     listening: a `deco-chat listen` runs for that room (Herdr says "working" while it waits, so the
//                 process is the source; Herdr's own state can't tell listening from working)
//   green ring    idle: the agent is at its prompt, not listening
//   turning ✻     working (Herdr's agent state, not listening)
//   red !         blocked (asks for permission) or done (finished while you weren't looking)
//   grey dot      no agent in the space
// A space is a room when its folder has `.deco-chat` (or the old `.vibebook`) with `room_id=<id>`. Room icons come
// from the deco.chat desktop app's image cache (~/Library/Caches/deco-chat-desktop/images), copied to
// mods/deco/.rooms/ (hidden: no mod reload) because Herdr's image() only reads under its own folder. The copy is cut
// square and resized to the pixels it is drawn at (Herdr scales a big picture down without smoothing: a 512 px icon
// drawn at 72 px came out jagged).
// The foot's sun/moon switches Herdr between light and dark (settings.json `appearance`; the layout's theme has a
// deco-light and a deco-dark half).

import { View, div, svg, image } from "gpui-kit";
import { v_flex } from "gpui-base";
import { spaces, run, theme, settings, exec, home, appHome, checking, readTextFile, writeTextFile, openOverlay, window, nextCommand } from "herdr";

const CACHE = "/Library/Caches/deco-chat-desktop/images";
// eframe's storage of the deco.chat app (its app id), where egui keeps the zoom
const DECO_STORAGE = "/Library/Application Support/deco.chat/app.ron";
const ROOMS = "mods/deco/.rooms";
// The web's chart series (theme.rs `series`), for a room without an icon.
const TILES = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"];
// avatar.rs paint_room's hairline, so a white logo keeps its edge
const HAIRLINE = { light: "#0a0a090f", dark: "#ffffff1a" };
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

// egui's zoom_factor in the deco.chat app's storage (0.5..3), else 1.
export function decoZoom(ron) {
  const z = Number(ron?.match(/zoom_factor:([\d.]+)/)?.[1]);
  return z >= 0.5 && z <= 3 ? z : 1;
}

export default class Deco extends View {
  init(_props, cx) {
    this.room = {}; // folder → room id (null: not a room)
    this.icon = {}; // room id → image path
    this.rooms = new Set(); // rooms with a listener
    this.cwds = new Set(); // folders of listeners without --room
    this.k = 1; // the deco.chat app's zoom
    this.width = 0; // the rail block's px last set
    if (checking()) return;
    this.poll(cx);
    this.sync(cx);
    cx.timer.every(4000, (cx) => window()?.visible !== false && this.poll(cx));
    cx.timer.every(60000, (cx) => this.sync(cx));
    // `deco.theme` (a key in keys.json, or `herdr-app do deco.theme`): the foot's sun/moon
    cx.spawn(async (cx) => {
      for (;;) if ((await nextCommand()) === "theme") this.toggleTheme(cx);
    });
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

  // The deco.chat app's zoom (the rail's width follows it), which folders are rooms, and each room's newest icon
  // from the desktop app's cache at the pixels it's drawn at.
  sync(cx) {
    cx.spawn(async (cx) => {
      this.k = decoZoom(await readTextFile(home() + DECO_STORAGE).catch(() => null));
      const width = Math.round(68 * this.k);
      if (width !== this.width) {
        this.width = width;
        run("layout.resize", { id: "sidebar", px: width });
      }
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
      // device pixels: 36 px × both zooms × 2 (Retina; a 1× screen halves it, which stays smooth)
      const px = Math.round(Math.round(36 * this.k) * (Number(settings().zoom) || 1) * 2);
      const have = new Set(await ls(`${appHome()}/${ROOMS}`));
      const wanted = new Set(Object.values(this.room).filter(Boolean));
      for (const id of wanted) {
        const v = newest[id];
        if (!v) continue;
        const file = `${id}-${v}-${px}px.png`;
        if (!have.has(file) && !(await this.fit(`${home()}${CACHE}/api_books_${id}_icon-${v}`, `${appHome()}/${ROOMS}/${file}`, px))) continue;
        this.icon[id] = `${ROOMS}/${file}`;
      }
      cx.notify();
    });
  }

  // The picture cut to a centred square (object-fit: cover, as the app draws it) and resized to px × px, as PNG.
  async fit(src, dest, px) {
    try {
      const g = (await exec("sips", ["-g", "pixelWidth", "-g", "pixelHeight", src])).stdout;
      const side = Math.min(+g.match(/pixelWidth: (\d+)/)?.[1], +g.match(/pixelHeight: (\d+)/)?.[1]);
      if (!side) return false;
      await exec("mkdir", ["-p", `${appHome()}/${ROOMS}`]);
      const tmp = `${dest}.part`;
      const ok =
        !(await exec("sips", ["-s", "format", "png", "-c", `${side}`, `${side}`, src, "--out", tmp])).code &&
        !(await exec("sips", ["-z", `${px}`, `${px}`, tmp])).code &&
        !(await exec("mv", [tmp, dest])).code;
      if (!ok) await exec("rm", ["-f", tmp]);
      return ok;
    } catch (e) {
      console.log(`deco: icon: ${e}`);
      return false;
    }
  }

  // light ↔ dark: settings.json `appearance`, which Herdr applies at once and keeps
  toggleTheme(cx) {
    const dark = !!settings().dark;
    cx.spawn(async () => {
      const path = `${appHome()}/settings.json`;
      try {
        const text = await readTextFile(path);
        const s = text ? JSON.parse(text) : {};
        s.appearance = dark ? "light" : "dark";
        await writeTextFile(path, JSON.stringify(s, null, 2) + "\n", text);
      } catch (e) {
        console.log(`deco: theme: ${e}`);
      }
    });
  }

  state(s) {
    const id = this.room[s.folder];
    const listening = id ? this.rooms.has(id) : this.cwds.has(s.folder);
    if (s.status === "blocked") return "blocked";
    if (listening) return "listening";
    return s.status ?? "none";
  }

  tile(t, s, z, dark) {
    const id = this.room[s.folder];
    const state = this.state(s);
    const T = z(36), R = z(11);
    // a mark at a tile corner, ringed 2 px in the rail's colour (the web's ring-2)
    const mark = (size) => div().absolute().size(z(size) + 4).rounded(z(size) / 2 + 2).border(2).border_color(t.chrome);
    const icon = id && this.icon[id];
    return div()
      .id(`room-${s.id}`)
      .relative()
      .w_full()
      .h(T)
      .flex_none()
      .flex()
      .justify_center()
      .cursor_pointer()
      .tooltip(`${s.name}\n${STATUS[state]}`)
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(() => run("space.select", { id: s.id }))
      .on_mouse_down("right", (_e, cx) => {
        cx.stop_propagation();
        openOverlay({ mod: "menu", kind: "popup", width: 200, height: 260, props: { tab: "space", target: { id: s.id } } });
      })
      // the shown space: a 3 × 24 bar at the rail's edge, the hovered one a 4 × 8 pill (muted)
      .when(s.active, (el) => el.child(div().absolute().left(0).top((T - z(24)) / 2).w(z(3)).h(z(24)).rounded_r(z(2)).bg(t.foreground)))
      .when(!s.active && this.hover === s.id, (el) => el.child(div().absolute().left(0).top((T - z(8)) / 2).w(z(4)).h(z(8)).rounded_r(z(2)).bg(t.muted)))
      .on_hover((on, cx) => {
        this.hover = on ? s.id : this.hover === s.id ? null : this.hover;
        cx.notify();
      })
      .child(
        div()
          .relative()
          .size(T)
          .rounded(R)
          .child(
            icon
              ? div().size(T).rounded(R).overflow_hidden().child(image(icon).size(T).rounded(R))
              : div()
                  .size(T)
                  .rounded(R)
                  .flex()
                  .items_center()
                  .justify_center()
                  .bg(TILES[hash(s.name) % TILES.length])
                  .text_color("#ffffff")
                  .text_size(z(15))
                  .font_semibold()
                  .child(initial(s.name)),
          )
          // the hairline over the picture, so its rounded edge stays smooth on the light rail
          .when(!!icon, (el) => el.child(div().absolute().top(0).left(0).size(T).rounded(R).border(1).border_color(dark ? HAIRLINE.dark : HAIRLINE.light)))
          // ✻: a 16 px disc on the rail's colour centred 2 px in from the bottom left corner (rail_badges' busy)
          .when(state === "working", (el) =>
            el.child(
              div()
                .absolute()
                .left(z(2) - z(8))
                .bottom(z(2) - z(8))
                .size(z(16))
                .rounded(z(8))
                .bg(t.chrome)
                .flex()
                .items_center()
                .justify_center()
                .child(svg("mods/deco/star.svg").size(z(11)).text_color(t.working).spin(1000)),
            ),
          )
          // !: the red count's place, 16 px at the bottom right corner + 2
          .when(state === "blocked" || state === "done", (el) =>
            el.child(
              mark(16)
                .right(-z(2) - 2)
                .bottom(-z(2) - 2)
                .bg(t.blocked)
                .flex()
                .items_center()
                .justify_center()
                .text_color("#ffffff")
                .text_size(z(11))
                .font_semibold()
                .child("!"),
            ),
          )
          .when(state === "listening", (el) => el.child(mark(12).right(-z(2) - 2).bottom(-z(2) - 2).bg(t.idle)))
          .when(state === "idle", (el) =>
            el.child(
              mark(12)
                .right(-z(2) - 2)
                .bottom(-z(2) - 2)
                .bg(t.chrome)
                .child(div().size_full().rounded(z(6)).border(2).border_color(t.idle)),
            ),
          )
          .when(state === "none", (el) => el.child(mark(10).right(-z(1) - 2).bottom(-z(1) - 2).bg(t.unknown))),
      );
  }

  button(t, z, id, icon, tip, action) {
    return div()
      .id(id)
      .size(z(32))
      .flex_none()
      .rounded(z(8))
      .flex()
      .items_center()
      .justify_center()
      .cursor_pointer()
      .text_color(t.muted)
      .hover((st) => st.bg(t.selected).text_color(t.foreground))
      .tooltip(tip)
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(action)
      .child(svg(icon).size(z(18)));
  }

  render() {
    const t = theme();
    const dark = !!settings().dark;
    const z = (n) => Math.round(n * this.k);
    return v_flex()
      .size_full()
      .bg(t.chrome)
      .items_center()
      // the app's cube sits here (its centre 42 down); in Herdr the window buttons do. Its line at 62.
      .pt(z(62))
      .pb(z(12))
      .child(div().w(z(24)).h(1).flex_none().bg(t.border))
      .child(
        v_flex()
          .id("rooms")
          .w_full()
          .flex_1()
          .min_h(0)
          .pt(z(11))
          .pb(z(10))
          .gap(z(10))
          .overflow_y_scroll()
          .children(spaces().map((s) => this.tile(t, s, z, dark))),
      )
      // the foot as the app's (32 px buttons, 36 apart), the theme switch last
      .child(
        v_flex()
          .flex_none()
          .items_center()
          .gap(z(4))
          .child(this.button(t, z, "palette", "mods/deco/search.svg", "Buscar", () => run("app.palette")))
          .child(this.button(t, z, "new-space", "mods/deco/plus.svg", "Novo espaço", () => run("space.new")))
          .child(
            this.button(t, z, "theme", dark ? "mods/deco/sun.svg" : "mods/deco/moon.svg", dark ? "Tema claro" : "Tema escuro", (_e, cx) =>
              this.toggleTheme(cx),
            ),
          ),
      );
  }
}
