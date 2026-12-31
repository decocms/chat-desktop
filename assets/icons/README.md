# Icons

The official Untitled UI icons the app draws (`src/icons.rs`), one `<name>.svg` per icon, with the markup the web draws:
the path data of decocms/chat `web/lib/studio/icons.ts` (copied there from `@untitledui/icons` 0.0.23, MIT, the set
deco Studio uses) inside the attributes of its `web/lib/studio/Icon.svelte`:

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="…"/></svg>
```

Taken from decocms/chat `fd601303` (`feather`, `heart`, `lightbulb-02`, `plane`, `shopping-cart-01` and `trophy-01`,
the emoji picker's categories, from `aa58c69e`). `code-01`, `code-square-01` and `strikethrough-01` (the composer's
formatting bar) are not in the web's set: they come from the same package, `@untitledui/icons@0.0.23`
`dist/<PascalName>.mjs`.
`mail-01` (the welcome's end, landing.rs) is from decocms/chat `53f7f3dc`. `image-01` ("Ícone da sala", room_icon.rs) is
from decocms/chat `12f69e12`. `eye-off` (the Inbox summary's "N dispensadas · ver", brief.rs) is from decocms/chat `b9997464`.
`message-dots-square` and `video-recorder` (the rail's ? menu and a feedback's video, feedback.rs) are from decocms/chat `5024382d`.
`app-laptop` is the web's own (icons.ts `appIcons`). Untitled UI has no double tick, quote or pause: `Icon::CheckCheck`,
`TextQuote` and `Pause` are still drawn in `src/icons.rs`.

The app tints them: `currentColor` becomes the colour the caller passes, and a filled icon (`Icon::StarFilled`,
`Icon::Play`) sets the `<svg>`'s `fill` to it, as the web's `<Icon fill="currentColor">`.

## Add one

1. Take the icon from the web's `web/lib/studio/icons.ts` (or, when the web doesn't have it, from
   `npm pack @untitledui/icons@0.0.23` → `package/dist/<PascalName>.mjs`, its `d` attributes). Never draw a path by hand.
2. Save it here as `<untitled-ui-name>.svg` in the one-line form above (`<path d="…"/>` per path).
3. Add the variant to `icons! { … }` in `src/icons.rs` and its line in `Icon::source` (`svg!("<name>")`, or
   `filled!("<name>")` for a filled one). `cargo build` checks the file exists (it is embedded).
4. `DECO_DS_GALLERY=icons DECO_SCREENSHOT=/tmp/icons.png cargo run` shows every icon at 12 to 24 pt.
