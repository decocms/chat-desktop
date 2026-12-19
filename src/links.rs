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

    const SERVER: &str = "https://chat.example.com";

    fn room(room: &str, thread: &str) -> Target {
        Target { room: room.into(), thread: Some(thread.into()), ..Default::default() }
    }

    #[test]
    fn pasted_reads_room_thread_message_file_doc_and_app_links() {
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6", SERVER), Some(room("e557920a4fe6", "main")));
        assert_eq!(pasted("  https://chat.decocms.com/b/e557920a4fe6/  ", SERVER), Some(room("e557920a4fe6", "main")));
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6?t=abc-1", SERVER), Some(room("e557920a4fe6", "abc-1")));
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6#eabc", SERVER), Some(room("e557920a4fe6", "abc")));
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6?t=abc#m42", SERVER), Some(Target { message: Some(42), ..room("e557920a4fe6", "abc") }));
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6#f9z", SERVER), Some(Target { file: Some("9z".into()), ..room("e557920a4fe6", "main") }));
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6#doc", SERVER), Some(Target { doc: true, ..room("e557920a4fe6", "main") }));
        assert_eq!(pasted("https://chat.decocms.com/b/e557920a4fe6#doc:abc", SERVER), Some(Target { doc: true, ..room("e557920a4fe6", "abc") }));
        assert_eq!(
            pasted("https://chat.decocms.com/b/e557920a4fe6#app:room/board", SERVER),
            Some(Target { app: Some(("room".into(), Some("board".into()))), ..room("e557920a4fe6", "main") })
        );
    }

    #[test]
    fn pasted_without_scheme_and_on_the_persons_server() {
        // with or without the scheme (web linkTarget: the page's scheme, then https)
        assert_eq!(pasted("chat.decocms.com/b/e557920a4fe6?t=abc", SERVER), Some(room("e557920a4fe6", "abc")));
        assert_eq!(pasted("HTTPS://chat.decocms.com/b/e557920a4fe6", SERVER), Some(room("e557920a4fe6", "main")));
        // the person's own server is the app's too, also over http (local development)
        assert_eq!(pasted("https://chat.example.com/b/e557920a4fe6", SERVER), Some(room("e557920a4fe6", "main")));
        assert_eq!(pasted("localhost:8787/b/e557920a4fe6#m7", "http://localhost:8787"), Some(Target { message: Some(7), ..room("e557920a4fe6", "main") }));
    }

    #[test]
    fn pasted_other_text_is_a_search() {
        for text in [
            "",
            "   ",
            "e557920a4fe6",
            "reunião de hoje",
            "https://chat.decocms.com/b/e557920a4fe6 olha",
            "https://chat.decocms.com/",
            "https://chat.decocms.com/?inbox",
            "https://chat.decocms.com/settings",
            "https://chat.decocms.com/b/AB",
            "https://evil.example.org/b/e557920a4fe6",
            "evil.example.org/b/e557920a4fe6",
            "https://chat.decocms.com.evil.org/b/e557920a4fe6",
        ] {
            assert_eq!(pasted(text, SERVER), None, "{text:?}");
        }
    }

    #[test]
    fn href_is_the_targets_path() {
        assert_eq!(href(&room("e557920a4fe6", "main")), "/b/e557920a4fe6");
        assert_eq!(href(&Target { message: Some(42), ..room("e557920a4fe6", "abc") }), "/b/e557920a4fe6?t=abc#m42");
        assert_eq!(href(&Target { doc: true, ..room("e557920a4fe6", "main") }), "/b/e557920a4fe6#doc");
    }
}
