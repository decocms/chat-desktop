//! The card that `app_open` posts, read back from a message (decocms/chat shared/appCard.ts `appOpenCardOf`): the chat
//! draws it as the app's own card, the same as an uploaded `apps/<name>.html` (panels.rs `app_card`), old messages too.
//! Any other card, also an agent's own with one button to an app, stays the card it is: its text must not go.

use crate::api::Room;
use serde_json::Value;

/// The app an `app_open` card opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOpen {
    pub title: String,
    /// The connection it comes from; None: the room's own `apps/<tool>.html`.
    pub conn: Option<String>,
    /// With its default arguments (`<tool>?a=b`), as `open_app_in` takes it.
    pub tool: String,
    /// The muted line's first part: the connection's title.
    pub source: String,
}

/// `… · app da sala` or `… · app de <who>`, the end of the muted line app_open writes.
fn is_meta(meta: &str) -> bool {
    meta.match_indices(" · app ").any(|(i, sep)| {
        let rest = &meta[i + sep.len()..];
        rest == "da sala" || rest.strip_prefix("de ").is_some_and(|who| who.starts_with(|c: char| !c.is_whitespace()) && !who.contains('\n'))
    })
}

/// The app of `card` when it is exactly what app_open writes: Card(title) → a muted Text and Actions with one
/// LinkButton "Abrir <title>" to `#app:…`. The raw spec (`text`) and the stored one (`content`) both read.
pub fn of(card: &Value) -> Option<AppOpen> {
    let el = |id: &Value| card["elements"].get(id.as_str()?);
    let kids = |e: &Value| e["children"].as_array().cloned().unwrap_or_default();
    let root = el(&card["root"]).filter(|e| e["type"] == "Card")?;
    let [text, actions] = <[Value; 2]>::try_from(kids(root)).ok()?;
    let (text, actions) = (el(&text).filter(|e| e["type"] == "Text")?, el(&actions).filter(|e| e["type"] == "Actions")?);
    let [link] = <[Value; 1]>::try_from(kids(actions)).ok()?;
    let link = el(&link).filter(|e| e["type"] == "LinkButton")?;
    let title = root["props"]["title"].as_str().filter(|t| !t.is_empty())?;
    let props = &text["props"];
    let meta = props["text"].as_str().or(props["content"].as_str())?;
    if props["style"] != "muted" || !is_meta(meta) || link["props"]["label"].as_str()?.strip_prefix("Abrir ") != Some(title) {
        return None;
    }
    let (conn, tool) = crate::links::app_of(link["props"]["url"].as_str()?)?;
    Some(AppOpen {
        title: title.into(),
        conn: (conn != "room").then_some(conn),
        tool: tool?,
        source: meta.split(" · ").next().unwrap_or_default().into(),
    })
}

/// The newest `apps/<tool>.html` of the room: its list, and until that is whole its messages' files too.
pub fn room_file<'a>(room: &'a Room, tool: &str) -> Option<&'a Value> {
    let name = format!("apps/{}.html", crate::apps::split_ref(tool).0);
    let ts = |f: &Value| f["ts"].as_f64().unwrap_or(0.0);
    let whole = room.live.as_ref().is_some_and(|l| l.files_all);
    let listed = room.live.iter().flat_map(|l| &l.files);
    let said = room.messages.iter().rev().filter(|_| !whole).flat_map(|m| &m.files);
    listed.chain(said).filter(|f| f["name"] == name.as_str()).fold(None, |best: Option<&Value>, f| match best {
        Some(b) if ts(b) >= ts(f) => best,
        _ => Some(f),
    })
}

/// The name "App · <who>" says for the person (or @vibe) who uploaded a room app.
pub fn uploader(room: &Room, author: &str) -> String {
    if matches!(author, "ai" | "@vibe") {
        return crate::api::CHAT_NAME.into();
    }
    let known = room.live.as_ref().and_then(|l| l.names.get(author)).filter(|n| !n.is_empty()).cloned();
    known.or_else(|| crate::panels::names(room).remove(author)).unwrap_or_else(|| author.split('@').next().unwrap_or(author).to_string())
}

/// Who an app_open card names: the room app's uploader as on the upload's card (`author`, who called app_open, only
/// while its file is not known), or the connection.
pub fn who(room: &Room, app: &AppOpen, file: Option<&Value>, author: &str) -> String {
    match app.conn {
        Some(_) => app.source.clone(),
        None => uploader(room, file.and_then(|f| f["author"].as_str()).unwrap_or(author)),
    }
}

/// A quiet icon's width on the card.
pub const ICON: f32 = 32.0;
/// The room a long name keeps; a shorter one needs only its own width.
const NAME_MIN: f32 = 96.0;

/// Which icons an app's card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actions {
    pub share: bool,
    pub beside: bool,
    pub expand: bool,
}

/// The icons that leave the name its room, `room` being the card's width for its text and icons, `text` what the name
/// and its line need and `share` the share button's width (None: nothing to share). The name wins: what a click on the
/// card does anyway goes first ("Abrir ao lado", then "Expandir"), Compartilhar last. A wide card has them all.
pub fn actions(room: f32, text: f32, share: Option<f32>) -> Actions {
    let has = share.is_some();
    let steps = [(has, true, true), (has, false, true), (has, false, false)];
    let fits = |(s, b, e): (bool, bool, bool)| {
        let icons = share.filter(|_| s).unwrap_or(0.0) + ICON * (b as u8 + e as u8) as f32;
        room - icons >= text.min(NAME_MIN)
    };
    let (share, beside, expand) = steps.into_iter().find(|s| fits(*s)).unwrap_or((false, false, false));
    Actions { share, beside, expand }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_share::Target;
    use serde_json::json;

    /// What app_open posts (shared/appCard.ts `appOpenCard`).
    fn raw(title: &str, meta: &str, r: &str) -> Value {
        json!({"root": "c", "elements": {
            "c": {"type": "Card", "props": {"title": title}, "children": ["t", "a"]},
            "t": {"type": "Text", "props": {"text": meta, "style": "muted"}},
            "a": {"type": "Actions", "children": ["b"]},
            "b": {"type": "LinkButton", "props": {"label": format!("Abrir {title}"), "url": format!("#app:{r}")}}}})
    }

    /// The same card as the server stores it (shared/card.ts `cardOf`).
    fn stored(title: &str, meta: &str, r: &str) -> Value {
        let mut c = raw(title, meta, r);
        c["elements"]["t"] = json!({"type": "Text", "props": {"content": meta, "style": "muted"}, "children": []});
        c
    }

    fn painel() -> Value {
        stored("painel", "apps/painel.html · app da sala", "room/painel")
    }

    #[test]
    fn app_open_cards_are_read_raw_and_stored() {
        let want = AppOpen { title: "painel".into(), conn: None, tool: "painel".into(), source: "apps/painel.html".into() };
        assert_eq!(of(&painel()), Some(want.clone()));
        assert_eq!(of(&raw("painel", "apps/painel.html · app da sala", "room/painel")), Some(want));
        let app = of(&stored("Vendas", "Rituals · app de ana", "0123456789ab/vendas?org=acme")).unwrap();
        assert_eq!((app.conn.as_deref(), app.tool.as_str(), app.source.as_str()), (Some("0123456789ab"), "vendas?org=acme", "Rituals"));
    }

    #[test]
    fn any_other_card_stays_the_card_it_is() {
        // an agent's own card with one button to an app
        let mut own = stored("Painel atualizado", "3 entregas, 1 bloqueio", "room/painel");
        own["elements"]["b"]["props"]["label"] = json!("Ver painel");
        assert_eq!(of(&own), None);
        // one thing off at a time
        let with = |path: &str, v: Value| {
            let mut c = painel();
            *c.pointer_mut(path).unwrap() = v;
            of(&c)
        };
        assert!(with("/elements/c/props/title", json!("painel")).is_some(), "the control");
        for (path, v) in [
            ("/elements/b/props/label", json!("Ver painel")),
            ("/elements/b/props/label", json!("Abrir outro")),
            ("/elements/b/props/url", json!("#e12345")),
            ("/elements/b/props/url", json!("https://example.com")),
            ("/elements/b/props/url", json!("#app:room")),
            ("/elements/b/type", json!("Button")),
            ("/elements/t/props/style", json!("plain")),
            ("/elements/t/props/content", json!("Veja no painel")),
            ("/elements/t/props/content", json!("painel · app da sala, atualizado")),
            ("/elements/t/props/content", json!("painel · app de ")),
            ("/elements/a/children", json!(["b", "b"])),
            ("/elements/c/children", json!(["t", "a", "t"])),
            ("/elements/c/type", json!("Section")),
            ("/root", json!("x")),
        ] {
            assert_eq!(with(path, v.clone()), None, "{path} = {v}");
        }
        assert_eq!(of(&json!({"type": "table"})), None);
        assert_eq!(of(&Value::Null), None);
    }

    fn room(files: Value) -> Room {
        let messages = json!([{"id": 1, "thread": "main", "author": "ana@x.test", "ts": 1, "text": "oi", "files": files}]);
        crate::live::preview_room("r1", "Sala", "main", "ana@x.test", &messages, &json!({"ana@x.test": "Ana", "bia@x.test": "Bia"})).unwrap()
    }

    // The upload's card and app_open's are one card for one app: the same person and the same file to share.
    #[test]
    fn a_room_app_names_who_uploaded_it_and_shares_its_newest_file() {
        let f = |id: &str, by: &str, ts: i64| json!({"id": id, "name": "apps/painel.html", "type": "text/html", "author": by, "ts": ts});
        let room = room(json!([f("f1", "ana@x.test", 1), f("f2", "bia@x.test", 2)]));
        let app = of(&painel()).unwrap();
        let file = room_file(&room, &app.tool).unwrap();
        assert_eq!(file["id"], "f2");
        assert_eq!(crate::files::kind(file), crate::files::Kind::App("painel".into()));
        // Ana's agent called app_open: the card still says Bia, as the upload's
        assert_eq!(who(&room, &app, Some(file), "ana@x.test"), "Bia");
        assert_eq!(who(&room, &app, Some(file), "ana@x.test"), uploader(&room, "bia@x.test"));
        assert!(Target::for_file("r1", "ana@x.test", file).is_some());
        // its file not known (yet): who called it, and nothing to share
        assert_eq!(room_file(&room, "outro"), None);
        assert_eq!(who(&room, &app, None, "ana@x.test"), "Ana");
        assert_eq!(uploader(&room, "caio@x.test"), "caio");
        assert_eq!(uploader(&room, "ai"), crate::api::CHAT_NAME);
    }

    fn shown(room: f32, text: f32, share: Option<f32>) -> (bool, bool, bool) {
        let a = actions(room, text, share);
        (a.share, a.beside, a.expand)
    }

    #[test]
    fn a_narrow_card_drops_icons_before_its_name() {
        // a long name: beside goes first, then expand, share last
        assert_eq!(shown(192.0, 300.0, Some(32.0)), (true, true, true));
        assert_eq!(shown(191.0, 300.0, Some(32.0)), (true, false, true));
        assert_eq!(shown(159.0, 300.0, Some(32.0)), (true, false, false));
        assert_eq!(shown(127.0, 300.0, Some(32.0)), (false, false, false));
        // a connection's app has nothing to share
        assert_eq!(shown(160.0, 300.0, None), (false, true, true));
        assert_eq!(shown(159.0, 300.0, None), (false, false, true));
        assert_eq!(shown(127.0, 300.0, None), (false, false, false));
        // a short name needs only its own width
        assert_eq!(shown(100.0, 40.0, None), (false, false, true));
        // "Público" is wider than the icon
        assert_eq!(shown(191.0, 300.0, Some(90.0)), (true, false, false));
    }

    // At any width no icon is over the text: they show only where the name has its room.
    #[test]
    fn no_icon_is_ever_over_the_name() {
        for room in 0..=360 {
            for text in [10.0, 60.0, 96.0, 400.0] {
                for share in [None, Some(32.0), Some(90.0)] {
                    let a = actions(room as f32, text, share);
                    let icons = share.filter(|_| a.share).unwrap_or(0.0) + ICON * (a.beside as u8 + a.expand as u8) as f32;
                    assert!(icons == 0.0 || room as f32 - icons >= text.min(NAME_MIN), "{room} {text} {share:?} {a:?}");
                }
            }
        }
        // the normal column (358 wide, 88 of it fixed) and the widest card show every icon
        for room in [270.0, 360.0] {
            assert_eq!(shown(room, 400.0, Some(90.0)), (true, true, true));
        }
    }

    #[test]
    fn a_connection_app_names_its_connection() {
        let app = of(&stored("Quadro", "Rituals · app de ana", "0123456789ab/board")).unwrap();
        assert_eq!(who(&room(json!([])), &app, None, "ana@x.test"), "Rituals");
    }
}
