# deco for Herdr

A Herdr desktop app (herdr-app) layout that looks like deco.chat: a 68 px rail of room tiles on the left (each
space is its room's icon, rounded like the web's rail), Herdr's own tab bar on top, and panes as deco cards. It uses
deco's colours, light and dark (`src/theme.rs`), and Inter.

```sh
herdr/install.sh                              # copies into ~/.config/herdr-app (or $HERDR_APP_HOME), runs herdr-app check
herdr-app do layout.switch --name deco        # or Settings → Look, or ctrl-shift-l to cycle; back: layout.switch --name win98
```

The app installs it by itself: `scripts/bundle.sh` puts `herdr/` in the bundle's `Contents/Resources/herdr`, and at launch
(`tray.rs` `install_herdr_look`) the app runs its `install.sh` when `~/.config/herdr-app` exists and the copy there is of
another app version (`mods/deco/.installed`). It never switches the shown layout or theme: pick deco yourself.

## The rail

- One tile per Herdr space, in Herdr's order. Click: show it. Right-click: Herdr's space menu (rename, close…).
  The search button is the palette, + is a new space. The shown space has a bar on the rail's edge. A tooltip gives
  the space's name and what its agent is doing.
- Icon: a space is a room when its folder has `.deco-chat` (or `.vibebook`) with `room_id=<id>`, as the runner leaves
  it. The picture is the deco.chat desktop app's cached room icon (`~/Library/Caches/deco-chat-desktop/images`), copied
  once into `mods/deco/.rooms/<id>-<version>.png` (Herdr's `image()` reads only under its own folder). Without one,
  the name's first letter on a coloured tile.
- Status, bottom corners of the tile:

  | mark | meaning | source |
  |---|---|---|
  | green dot | listening | a `deco-chat listen … --room <id>` process for that room (`ps` every 4 s; without `--room`, its cwd) |
  | green ring | idle: at its prompt, not listening | Herdr's agent state |
  | turning ✻ | working | Herdr's agent state |
  | red ! | blocked (a permission ask) or done (finished while you weren't looking) | Herdr's agent state |
  | grey dot | no agent | Herdr's agent state |

  Herdr alone can't tell listening: Claude Code reports `working` while its `deco-chat listen` runs in the
  background. So the listen process wins over `working`; `blocked` wins over everything.

## Files

`layouts/deco.json` (+ `deco.svg`, the settings preview), `themes/deco-light.json`, `themes/deco-dark.json`,
`mods/deco/` (the rail). The tab bar (`tabs`), pane headers (`pane`), Files/Changes and menus are Herdr's shipped mods.

## Limits

- Icons only for rooms the desktop app has shown (its rail fetches every room it lists); others get the letter tile.
  Old copies in `.rooms/` stay when a room's icon changes.
- Spaces on other machines: no icon or listening dot (their folder and processes are there).
- No drag to reorder on the rail (the spaces mod's sidebar does it), no unread pill or wait count (those are
  deco.chat's, not Herdr's).
