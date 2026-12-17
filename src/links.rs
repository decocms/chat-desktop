//! deco.chat links, read like the web's router (web/features/app-navigation/router.ts `applicationRoute`): a link to
//! this server opens in the app (a room at a message `#m<id>`, a thread `?t=` / `#e<id>`, the doc `#doc[:thread]`, a
//! file `#f<id>`, an app `#app:<connection>[/<tool>]`; the home, `/?inbox`), anything else stays the browser's. A bare
//! hash (`#m12` in a message) is the open room's, like the browser keeps the page's path and `?t=` for it.

use reqwest::Url;

/// Where a link goes in the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// `/` (`/?inbox`: the home's Inbox).
    Home { inbox: bool },
    /// `/archived` and `/settings`: pages the desktop doesn't draw (they open in the browser).
    Web(String),
    Room(Target),
}

/// The web's RoomTarget.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Target {
    pub room: String,
    /// The thread ("main" for the room's chat); None: the one already open (a bare hash link).
    pub thread: Option<String>,
    pub message: Option<i64>,
    pub file: Option<String>,
    pub doc: bool,
    /// An app: (connection, tool); connection "room" is the room's own `apps/<tool>.html`.
    pub app: Option<(String, Option<String>)>,
}

/// The web's roomIdFromPath: `/b/<6–40 of a-z0-9>[/]`.
fn room_of(path: &str) -> Option<String> {
    let id = path.strip_prefix("/b/")?;
    let id = id.strip_suffix('/').unwrap_or(id);
    ((6..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())).then(|| id.to_string())
}

/// The web's appRouteTarget: `#app:<connection>[/<tool>]`, each a plain name.
fn app_of(hash: &str) -> Option<(String, Option<String>)> {
    let rest = hash.strip_prefix("#app:")?;
    let (conn, tool) = match rest.split_once('/') {
        Some((c, t)) => (c, Some(t)),
        None => (rest, None),
    };
    let name = |s: &str| !s.is_empty() && s.len() <= 120 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) && s != "." && s != "..";
    (name(conn) && tool.is_none_or(name)).then(|| (conn.to_string(), tool.map(String::from)))
}

/// The link to an app of `room` (`conn` None: the room's own `apps/<tool>.html`), as the web's appRouteHash writes it
/// and `route` reads it back: `<origin>/b/<room>#app:<connection>/<tool>`. None: a name the web's router refuses. No
/// arguments (`?a=b`): the desktop opens apps without them.
pub fn app_link(origin: &str, room: &str, conn: Option<&str>, tool: &str) -> Option<String> {
    let app = format!("{}/{tool}", conn.unwrap_or("room"));
    crate::apps::pin_app(&app)?; // the web's appConnection and appTool rules
    Some(format!("{}/b/{}#app:{app}", origin.trim_end_matches('/'), crate::person::url_encode(room)))
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The room target of a hash (and the `?t=` thread, if any) for `room`.
fn target(room: String, thread: Option<String>, hash: &str) -> Target {
    let num = |s: &str| s.parse::<i64>().ok().filter(|n| *n > 0);
    let message = hash.strip_prefix("#m").filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).and_then(num);
    let file = hash.strip_prefix("#f").filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())).map(String::from);
    let epic = hash.strip_prefix("#e").filter(|s| word(s)).map(String::from);
    let (doc, doc_thread) = match hash.strip_prefix("#doc") {
        Some("") => (true, None),
        Some(t) => match t.strip_prefix(':').filter(|t| word(t)) {
            Some(t) => (true, Some(t.to_string())),
            None => (false, None),
        },
        None => (false, None),
    };
    Target { room, thread: thread.or(epic).or(doc_thread), message, file, doc, app: app_of(hash) }
}

/// Where `href` goes, clicked with `origin` the person's server and `here` the open room. None: not this server's (the
/// browser's, if it is a web link).
pub fn route(href: &str, origin: &str, here: Option<&str>) -> Option<Route> {
    let href = href.trim();
    if href.starts_with('#') {
        // the open room's: its thread stays unless the hash names one
        return Some(Route::Room(target(here?.to_string(), None, href)));
    }
    let base = Url::parse(&format!("{}/", origin.trim_end_matches('/'))).ok()?;
    let url = if href.starts_with('/') && !href.starts_with("//") { base.join(href).ok()? } else { Url::parse(href).ok()? };
    if url.origin() != base.origin() {
        return None;
    }
    let path = url.path();
    let param = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    let hash = url.fragment().map(|f| format!("#{f}")).unwrap_or_default();
    match path {
        "/" => Some(Route::Home { inbox: url.query_pairs().any(|(k, _)| k == "inbox") }),
        "/archived" | "/settings" => Some(Route::Web(url.to_string())),
        _ => {
            let room = room_of(path)?;
            let mut t = target(room, param("t"), &hash);
            t.thread.get_or_insert_with(|| "main".into());
            Some(Route::Room(t))
        }
    }
}

/// A link pasted in ⌘K (web app-navigation/search.ts `linkTarget`): the whole text is a link to a room of this app, on
/// chat.decocms.com or on `origin` (the person's server), with or without the scheme (the server's, then https). None
/// for other text, an invite or another page: that is a search.
pub fn pasted(text: &str, origin: &str) -> Option<Target> {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    let own = Url::parse(origin).ok();
    let has_scheme = ["http://", "https://"].iter().any(|s| text.get(..s.len()).is_some_and(|t| t.eq_ignore_ascii_case(s)));
    let tries = if has_scheme { vec![text.to_string()] } else { vec![format!("{}://{text}", own.as_ref().map_or("https", |o| o.scheme())), format!("https://{text}")] };
    tries.iter().find_map(|href| {
        let on = Url::parse(href).ok()?.origin();
        let ours = own.as_ref().is_some_and(|o| o.origin() == on) || crate::applinks::APP_ORIGINS.contains(&on.ascii_serialization().as_str());
        match route(href, &on.ascii_serialization(), None).filter(|_| ours) {
            Some(Route::Room(t)) => Some(t),
            _ => None,
        }
    })
}

/// A target's path in the app (web home/model.ts `targetHref`): what ⌘K shows of a link to a room you don't have.
pub fn href(t: &Target) -> String {
    let thread = t.thread.as_deref().filter(|th| *th != "main").map(|th| format!("?t={}", crate::person::url_encode(th))).unwrap_or_default();
    let hash = match t {
        Target { file: Some(f), .. } => format!("#f{f}"),
        Target { message: Some(m), .. } => format!("#m{m}"),
        Target { doc: true, .. } => "#doc".into(),
        Target { app: Some((conn, tool)), .. } => format!("#app:{conn}{}", tool.as_ref().map(|t| format!("/{t}")).unwrap_or_default()),
        _ => String::new(),
    };
    format!("/b/{}{thread}{hash}", t.room)
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: &str = "https://chat.decocms.com";

    fn room(href: &str) -> Target {
        match route(href, O, Some("here12")) {
            Some(Route::Room(t)) => t,
            other => panic!("{href}: {other:?}"),
        }
    }

    #[test]
    fn a_link_to_a_message_opens_its_room_and_thread() {
        let t = room("https://chat.decocms.com/b/abc123?t=e9f0a1b2#m42");
        assert_eq!(t, Target { room: "abc123".into(), thread: Some("e9f0a1b2".into()), message: Some(42), ..Default::default() });
        // a room alone is its main chat; a path of this server works too
        assert_eq!(room("/b/abc123/").thread.as_deref(), Some("main"));
        assert_eq!(room("/b/abc123#f9x0").file.as_deref(), Some("9x0"));
    }

    #[test]
    fn the_doc_the_thread_hash_and_apps() {
        let t = room("/b/abc123#doc:e1");
        assert!(t.doc);
        assert_eq!(t.thread.as_deref(), Some("e1"));
        assert!(room("/b/abc123?t=e2#doc").doc);
        assert_eq!(room("/b/abc123#ee3").thread.as_deref(), Some("e3"));
        assert_eq!(room("/b/abc123#app:room/topbar").app, Some(("room".into(), Some("topbar".into()))));
        assert_eq!(room("/b/abc123#app:c1").app, Some(("c1".into(), None)));
        assert_eq!(room("/b/abc123#app:room/../x").app, None);
    }

    #[test]
    fn a_copied_app_link_opens_the_same_app() {
        let link = app_link("https://chat.decocms.com/", "e557920a4fe6", None, "sales_board-2.0").unwrap();
        assert_eq!(link, "https://chat.decocms.com/b/e557920a4fe6#app:room/sales_board-2.0");
        let app = |c: &str, t: &str| Target { room: "e557920a4fe6".into(), thread: Some("main".into()), app: Some((c.into(), Some(t.into()))), ..Default::default() };
        assert_eq!(room(&link), app("room", "sales_board-2.0"));
        // a click asks applinks.rs first: it must leave this link to `route`, or only the room would open
        assert_eq!(crate::applinks::parse_at(&link, O), None);
        // a connection's app, by its id
        assert_eq!(room(&app_link(O, "e557920a4fe6", Some("0a1b2c3d4e5f"), "list").unwrap()), app("0a1b2c3d4e5f", "list"));
        // what the web's router refuses is not a link
        for (conn, tool) in [(None, ""), (None, "a b"), (None, "a/b"), (Some("other"), "list")] {
            assert_eq!(app_link(O, "e557920a4fe6", conn, tool), None, "{conn:?} {tool}");
        }
    }

    #[test]
    fn a_bare_hash_is_the_open_rooms_and_keeps_its_thread() {
        let t = room("#m7");
        assert_eq!((t.room.as_str(), t.thread, t.message), ("here12", None, Some(7)));
        assert_eq!(route("#m7", O, None), None);
        assert_eq!(room("#m0").message, None);
    }

    #[test]
    fn other_servers_and_pages_are_the_browsers() {
        assert_eq!(route("https://example.com/b/abc123", O, None), None);
        assert_eq!(route("http://chat.decocms.com/b/abc123", O, None), None);
        assert_eq!(route("//example.com/b/abc123", O, None), None);
        assert_eq!(route("/b/AB", O, None), None);
        assert_eq!(route("/?inbox", O, None), Some(Route::Home { inbox: true }));
        assert_eq!(route("https://chat.decocms.com/", O, None), Some(Route::Home { inbox: false }));
        assert_eq!(route("/settings#cloud", O, None), Some(Route::Web("https://chat.decocms.com/settings#cloud".into())));
    }

    #[test]
    fn a_pasted_link_is_the_webs_link_target() {
        let at = |text: &str| pasted(text, O).map(|t| href(&t));
        // each kind of link, as the web's router reads it and its targetHref writes it
        for (text, want) in [
            ("https://chat.decocms.com/b/abc123", "/b/abc123"),
            ("  https://chat.decocms.com/b/abc123/  ", "/b/abc123"),
            ("chat.decocms.com/b/abc123", "/b/abc123"),
            ("HTTPS://chat.decocms.com/b/abc123", "/b/abc123"),
            ("https://chat.decocms.com/b/abc123?t=main", "/b/abc123"),
            ("https://chat.decocms.com/b/abc123?t=e1", "/b/abc123?t=e1"),
            ("https://chat.decocms.com/b/abc123#ee1", "/b/abc123?t=e1"),
            ("https://chat.decocms.com/b/abc123?t=e1#m42", "/b/abc123?t=e1#m42"),
            ("chat.decocms.com/b/abc123#m7", "/b/abc123#m7"),
            ("https://chat.decocms.com/b/abc123#doc", "/b/abc123#doc"),
            ("https://chat.decocms.com/b/abc123#doc:e1", "/b/abc123?t=e1#doc"),
            ("https://chat.decocms.com/b/abc123#f9x0", "/b/abc123#f9x0"),
            ("https://chat.decocms.com/b/abc123#app:room/topbar", "/b/abc123#app:room/topbar"),
        ] {
            assert_eq!(at(text).as_deref(), Some(want), "{text}");
        }
        // a room's link alone is its main chat, not the thread it was left on
        assert_eq!(pasted("chat.decocms.com/b/abc123", O).unwrap().thread.as_deref(), Some("main"));
        // a search: words around it, another site, http on production, an invite and the other pages, a name
        for text in [
            "",
            "   ",
            "veja https://chat.decocms.com/b/abc123",
            "https://example.com/b/abc123",
            "http://chat.decocms.com/b/abc123",
            "https://chat.decocms.com.example.com/b/abc123",
            "https://chat.decocms.com/auth/invite?t=abc",
            "https://chat.decocms.com/a/a_1",
            "https://chat.decocms.com/u/ana",
            "https://chat.decocms.com/settings",
            "https://chat.decocms.com/",
            "https://chat.decocms.com/b/AB",
            "deco.chat",
            "/b/abc123",
            "#m7",
            "Ação",
        ] {
            assert_eq!(at(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_pasted_link_on_your_own_server_counts_and_so_does_production() {
        let local = "http://127.0.0.1:8797";
        let at = |text: &str| pasted(text, local).map(|t| t.room);
        assert_eq!(at("http://127.0.0.1:8797/b/abc123?t=e1").as_deref(), Some("abc123"));
        assert_eq!(at("127.0.0.1:8797/b/abc123").as_deref(), Some("abc123"), "without the scheme: the server's");
        assert_eq!(at("chat.decocms.com/b/abc123").as_deref(), Some("abc123"), "then https");
        assert_eq!(at("http://127.0.0.1:8798/b/abc123"), None, "another port is another server");
        assert_eq!(pasted("http://127.0.0.1:8797/b/abc123", O), None);
    }
}
