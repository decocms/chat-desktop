# Card charts and `$file` state

This is the contract for two parts of the card spec (the JSON UI spec of `post` cards and native apps).
The web (`decocms/chat`, `shared/card.ts`) and the desktop app (`deco-chat-desktop`, `src/native_app.rs`) implement it.
This file is the same in both repositories. If you change it, change both.

## 1. `$file`: the state comes from a room file

A spec can take its initial state from a JSON file of the room:

```json
{ "root": "c", "state": { "$file": "data/vendas.json", "range": "7d" }, "elements": { … } }
```

- `$file` is the name of a room file: `data/<name>.json`, where `<name>` matches `[\w.-]{1,60}`.
- The other keys of `state` are defaults. The keys of the file replace them (a shallow merge).
- The client reads the newest file of the room with that exact name. Until the server keeps the folder in the name, it also accepts `data_<name>.json`.
- Web: the file comes from the room's file list (`room.files`) and `GET /api/books/<room>/files/<id>`.
- Desktop: the file comes from the MCP tools `search` (by file name) and `get_file`, as for room apps.
- The file must be a JSON object of 256 KB or less. Else the client shows an error and keeps the inline state.
- The client draws one status line under the root Card:
  - while it loads: "Carregando data/vendas.json…";
  - if it fails: "Não consegui ler data/vendas.json: <reason>";
  - when it is loaded: "Atualizado há 2 h · data/vendas.json". The time is the top-level `updated_at` (ISO 8601) of the file. If the file has no `updated_at`, the line shows only the name.
- Inputs and buttons still change only the local state of the viewer. The client never writes the file.
- A file can hold several precomputed views (for example `periods: {"7d": …, "30d": …}`) and the spec picks one with a
  pointer template: `{"$state": "/periods/${/period}/daily"}`. A `$state` pointer may hold `${/ptr}` templates; they
  resolve first. A binding may also stand for a whole `props` object: `"props": {"$state": "/periods/${/period}/stats/0"}`.
- Who writes the file: an agent or a scheduled job, with `upload_file` (`text/plain`) or `upload_link`. The server keeps `data/<name>.json` and `apps/<name>.json` as names (it replaces `/` with `_` in other names).

## 2. Charts

Five components. All of them accept bindings (`{"$state": "/daily"}`) like the other components.

### Shared props of `LineChart`, `AreaChart` and `BarChart`

| Prop | Type | Default | Meaning |
| --- | --- | --- | --- |
| `title` | text | none | Shown above the plot. |
| `data` | list of objects | required | One object for each point or category. |
| `x` | field name | required | The field of the x value (a date or a category). |
| `series` | list of `{field, label?, color?}` | required, 1 to 8 | One line, area or bar for each item. `color` is a palette slot from 1 to 8. |
| `format` | `number` \| `compact` \| `percent` \| `currency` \| `date` | `number` | The format of the values (axis, tooltip and labels). |
| `currency` | ISO 4217 code | `BRL` | Only for `format: "currency"`. |
| `yDomain` | `[min, max]`, each a number or `null` | `[0, auto]` | The y range. `null` means automatic. |
| `legend` | boolean | `true` if there are 2 or more series | Shows a legend above the plot. |
| `height` | number, 120 to 480 | 200 | The height of the plot in pixels. |

- `AreaChart` also takes `stack` (boolean). Stacked areas add up.
- `BarChart` also takes `stack` (boolean) and `horizontal` (boolean). Without `stack`, the bars are grouped.
- `BarChart` (vertical) also takes `baseline: {field, label?}`: a reference value per row (for example the same day of the
  period before), drawn as a 2 px dashed line in the muted text color across each bar's band, with its own legend entry
  (a short dashed line) and a tooltip row. It is not a series: no palette slot, and the y range includes it.
- Limits: 366 rows for `LineChart` and `AreaChart`, 60 rows for `BarChart`, 8 series.
- A value that is not a number is a gap (no point).
- If an x value is an ISO date (`2026-11-28…`), the axis shows `28/11`.

### `Stat`

A number with a delta and an optional sparkline. It can be a child of `Fields`, which puts the tiles in a grid.

| Prop | Type | Meaning |
| --- | --- | --- |
| `label` | text | The name of the number. |
| `value` | number | The number. |
| `format`, `currency` | as above | The format of `value`. |
| `delta` | number | The change as a fraction: `0.18` is "+18%". |
| `deltaLabel` | text | What the delta compares with, for example "vs média 7 dias". |
| `good` | `up` \| `down` | `up` (default): a rise is green. `down`: a fall is green (errors, cost). |
| `trend` | list of numbers, 60 or fewer | A sparkline under the number. |
| `note` | text | A muted line under the number ("sem base", "US$ 0,69/dia"). |
| `progress` | `{value, max}` | A quota: the tile shows `value / max` (the max in `number` format, muted) over a 4 px meter in slot 1, on a track of the same hue. `value` defaults to the tile's `value`; `null` shows "—" and an empty track. |

The `Stat` tiles of one `Fields` row have the same height.

### `Sparkline`

A small line without axes: `data` (a list of numbers, or of objects with `field`), `field`, `format` and `height` (24 to 80, default 32).

### Formats (Brazilian Portuguese)

| `format` | 1234.5 | 0.183 | Note |
| --- | --- | --- | --- |
| `number` | `1.234,5` | `0,18` | Two decimals or fewer. |
| `compact` | `1,2 mil` | `0,18` | `mil`, `mi`, `bi`. An axis that reaches 10,000 uses it. |
| `percent` | `123.450%` | `18,3%` | The value is a fraction. |
| `currency` | `R$ 1.234,50` | `R$ 0,18` | `US$` for `USD`. |
| `date` | — | — | An ISO date or epoch milliseconds becomes `28/11`. |

### How the charts look

The two clients draw the same chart:

- The categorical palette is the validated 8-slot palette, with a light and a dark step for each slot. Text never uses a series color.
- Axis ticks are round numbers (1, 2, 2.5 or 5 × 10ⁿ), on 1 px gridlines in the border color.
- Lines are 2 px. Areas are the series color at 10% under a 2 px line. Bars are 24 px or thinner, with a 4 px round end and a 2 px gap.
- On hover, a crosshair and a tooltip show all the series at that x.
- A line with room at its end gets a direct label (4 series or fewer). A horizontal bar shows its value at its end.

## 3. Other pieces the charts use

### `Segmented`

A row of pill buttons, one per option, bound to the state: `{"type": "Segmented", "props": {"bind": "/period", "options": [{"label": "7d", "value": "7d"}, …]}}`.
The chosen pill is filled with the text color; the others have a 1 px border. A click writes `value` to `bind`.

### `Card.aside`

`aside` is the id of another element (a `Segmented`, a `Button`) drawn at the right of the card's title and subtitle.

### `Table` with typed columns and tree rows

With `columns: [{header, field, …}]` and `rows` of objects, a column also takes:

| Prop | Meaning |
| --- | --- |
| `align` | `right` for numbers (the header too). |
| `sub` | A field drawn as a second, smaller muted line under the value (a unit price, a note). |
| `format` | `number`, `compact`, `percent`, `currency` (with `currency`), `delta`, or `datetime`. It applies to numbers; a text value in a formatted column shows muted and in italics ("sem base"), and `null` is empty. |
| `good` | For `delta`: `up` (default) or `down`. `delta` is a fraction shown with its sign (`+25%`, `−8%`), green when good and red when bad. |

A row with a `children` list is a branch: it is bold on a muted band, and its children follow it as plain rows. `where`
applies to the branches and to their children. The 50-row cap counts every drawn row.

### `Text` style `warn`

`style: "warn"` draws the text in the bad (red) text color, for a "data is missing" line. A footnote is `style: "muted"`.
