//! ⌘1 to ⌘8 open the first rows of the room's list as it is drawn now: the open chip's rows, in their order (web
//! room-sidebar/inbox.ts `digitRow`, InboxList.svelte `openDigit`). Ctrl+1 to Ctrl+8 on Windows and Linux; on a Mac ⌃1
//! to ⌃8 work too, as on the web (macOS keeps them when "Switch to Desktop n" is on in its settings). They work while
//! you type, and type nothing; not in the list's search, under a dialog or while the list is not drawn.

use crate::ds::{self, radius};
use crate::i18n::trf;
use crate::theme::Palette;
use egui::{Event, Key, Modifiers, Rect, Stroke, pos2, vec2};

/// How many rows a digit opens.
pub const ROWS: usize = 8;
const MAC: bool = cfg!(target_os = "macos");

/// The row (0 to 7) a key press opens, or None. The physical key counts, so a layout that needs Shift for its digits
/// still works.
// ponytail: egui gives the number pad's digits the same physical key, so they open a row too (the web's don't)
fn digit_row(key: Key, physical: Option<Key>, m: Modifiers, mac: bool) -> Option<usize> {
    if m.alt || m.shift || (if mac { m.mac_cmd == m.ctrl } else { !m.ctrl || m.mac_cmd }) {
        return None;
    }
    [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8].iter().position(|k| *k == physical.unwrap_or(key))
}

/// The row asked for this frame, out of `rows` drawn. Its key press leaves the input; a held key's repeats don't count,
/// and a digit past the last row is nobody's.
pub fn take(i: &mut egui::InputState, rows: usize) -> Option<usize> {
    let mut asked = None;
    i.events.retain(|e| {
        let Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } = e else { return true };
        match digit_row(*key, *physical_key, *modifiers, MAC).filter(|n| *n < rows) {
            Some(n) => {
                asked = Some(n);
                false
            }
            None => true,
        }
    });
    asked
}

/// The keys of row `n` as this computer writes them: "⌘3", "Ctrl+3".
fn hint_text(n: usize, mac: bool) -> String {
    if mac { format!("⌘{}", n + 1) } else { format!("Ctrl+{}", n + 1) }
}

/// The line the row's tooltip gains: "Atalho: ⌘3, ⌃3".
pub fn tip(n: usize) -> String {
    tip_text(n, MAC)
}

fn tip_text(n: usize, mac: bool) -> String {
    let keys = if mac { format!("⌘{0}, ⌃{0}", n + 1) } else { hint_text(n, mac) };
    trf("Atalho: {keys}", &[("keys", &keys)])
}

/// The hint on the corner of a hovered row's face (InboxRow.svelte's kbd: -top-1.5 -left-2 h-4 px-1, 10 px medium, a
/// border on the background): over the row, which doesn't move. Its rect.
pub fn paint_hint(painter: &egui::Painter, face: Rect, n: usize, p: &Palette) -> Rect {
    let g = painter.layout_no_wrap(hint_text(n, MAC), ds::font(10.0, ds::weight::MEDIUM), p.muted_fg);
    let r = Rect::from_min_size(pos2(face.left() - 8.0, face.top() - 6.0), vec2(g.size().x + 10.0, 16.0));
    painter.rect(r, radius::SM, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    painter.galley(r.center() - g.size() / 2.0, g, p.muted_fg);
    r
}
