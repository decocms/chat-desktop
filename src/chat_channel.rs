//! The server-provisioned, receive-only conversation (web shared/dm.ts).
use egui::{Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions};

pub const NAME: &str = "chat";
pub const NOTICE: &str = "Esta conversa é só para receber.";

pub fn is_id(id: &str) -> bool {
    id.strip_prefix("ch").is_some_and(|hex| hex.len() == 20 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn allows_command(room: &str, method: &str) -> bool {
    !is_id(room) || matches!(method, "react" | "thread.open" | "older" | "files.get" | "doc.get" | "doc.versions" | "doc.version" | "needs.summary" | "brief.dismiss")
}

/// The same mark as the desktop's window and Dock, with the icon's transparent outer margin clipped.
pub fn paint(ctx: &Context, painter: &Painter, rect: Rect) {
    let id = egui::Id::new("official-channel-icon");
    let texture = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let png = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("the embedded deco.chat icon").into_rgba8();
        let pixels = ColorImage::from_rgba_unmultiplied([png.width() as usize, png.height() as usize], png.as_raw());
        let texture = ctx.load_texture("official-channel-icon", pixels, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let uv = Rect::from_min_max(egui::pos2(0.09, 0.09), egui::pos2(0.91, 0.91));
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

impl crate::App {
    pub(crate) fn chat_channel_open(&self) -> bool {
        self.room_id.as_deref().is_some_and(is_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_ids_and_commands_match_the_wire_contract() {
        let channel = "ch0123456789abcdef0123";
        assert!(is_id(channel));
        for id in ["ch0123456789ABCDEF0123", "ch0123456789abcdef012", "ch0123456789abcdef01234", "dm0123456789abcdef0123"] {
            assert!(!is_id(id));
        }
        for command in ["react", "older", "thread.open", "files.get", "doc.get"] {
            assert!(allows_command(channel, command));
        }
        for command in ["msg", "msg.edit", "msg.del", "epic.add", "pin.add", "typing", "task.add", ""] {
            assert!(!allows_command(channel, command));
            assert!(allows_command("0123456789ab", command));
        }
    }
}
