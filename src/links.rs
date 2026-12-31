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
    /// `/archived`: the Archive (archived.rs, web ArchivedPanel).
    Archived,
    /// `/settings`: a page the desktop doesn't draw (it opens in the browser).
    Web(String),
    /// `/u/<who>`: a person's profile (profile.rs, web ProfilePage).
    Profile(String),
    /// `/a/<id>`: an agent's page (profile.rs, web AgentPage).
    Agent(String),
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
pub(crate) fn app_of(hash: &str) -> Option<(String, Option<String>)> {
    let rest = hash.strip_prefix("#app:")?;
    let (conn, tool) = match rest.split_once('/') {
        Some((c, t)) => (c, Some(t)),
        None => (rest, None),
    };
    let name = |s: &str| !s.is_empty() && s.len() <= 120 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) && s != "." && s != "..";
    // the tool may carry its default arguments, `#app:<connection>/<tool>?a=b` (kept on it: bridge.rs splits them)
    let tool_ok = |t: &str| {
        let (bare, args) = crate::apps::split_ref(t);
        name(bare) && args.is_some()
    };
    (name(conn) && tool.is_none_or(tool_ok)).then(|| (conn.to_string(), tool.map(String::from)))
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
        "/archived" => Some(Route::Archived),
        "/settings" => Some(Route::Web(url.to_string())),
        _ if path.starts_with("/a/") => match crate::mention::entity_of(url.as_str(), origin) {
            Some(crate::mention::Entity::Agent(id)) => Some(Route::Agent(id)),
            _ => None,
        },
        _ if path.starts_with("/u/") => Some(path[3..].trim_end_matches('/')).filter(|w| !w.is_empty() && !w.contains('/')).map(|w| Route::Profile(w.to_string())),
        _ => {
            let room = room_of(path)?;
            let mut t = target(room, param("t"), &hash);
            t.thread.get_or_insert_with(|| "main".into());
            Some(Route::Room(t))
        }
    }
}

/// The app a target opens beside the chat (main.rs `follow` → `open_app_in`): (None, name) the room's own
/// `apps/<name>.html`, (Some(conn), tool) a connection's. A connection without a tool opens nothing.
// ponytail: the web opens a connection's pane for `#app:<conn>`; the desktop has no such pane yet
pub fn app_to_open(t: &Target) -> Option<(Option<String>, String)> {
    let (conn, tool) = t.app.as_ref()?;
    Some(((conn != "room").then(|| conn.clone()), tool.clone()?))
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

/// A file of the open room the file chips know: (id, name, upload time in ms).
pub type RoomFile = (String, String, i64);

/// A link to a file of the open room, as its chip (web rich-text/links.ts `fileTarget`): where a click goes (the room
/// with the file open, `/b/<room>#f<id>`, which `route` opens in the viewer), the file's name and its version among the
/// room's files of that name (the newest is the highest; None when the name is the only one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub href: String,
    pub name: String,
    pub version: Option<usize>,
}

/// `href` (with its words `label`) as a link to a file of `room`, the open room: the file's address
/// (`/api/books/<room>/files/<id>`) or the room's address with the file open (`/b/<room>#f<id>`, a bare `#f<id>` being
/// the open room's), on this server (`server`) or the app's. Its name is the file's when `files` has it, else the
/// link's words when they are not a URL, else "arquivo" (web Message.svelte `fileLabel`). None: not such a link.
pub fn file_ref(href: &str, label: &str, room: &str, files: &[RoomFile], server: &str) -> Option<FileRef> {
    let hex = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let href = href.trim();
    let url = if href.starts_with('#') {
        Url::parse(&format!("https://here/b/{room}{href}")).ok()?
    } else {
        let base = Url::parse(&format!("{}/", server.trim_end_matches('/'))).ok()?;
        let url = if href.starts_with('/') && !href.starts_with("//") { base.join(href).ok()? } else { Url::parse(href).ok()? };
        let ours = std::iter::once(base).chain(crate::applinks::APP_ORIGINS.iter().filter_map(|o| Url::parse(o).ok())).any(|o| o.origin() == url.origin());
        if !ours {
            return None;
        }
        url
    };
    let path = url.path();
    let api = path.strip_prefix("/api/books/").and_then(|r| r.split_once("/files/")).filter(|(r, f)| hex(r) && hex(f));
    let page = path.strip_prefix("/b/").map(|r| r.strip_suffix('/').unwrap_or(r)).filter(|r| hex(r));
    let open = url.fragment().and_then(|f| f.strip_prefix('f')).filter(|f| hex(f));
    let (at, id) = match (api, page, open) {
        (Some((r, f)), ..) => (r, f),
        (None, Some(r), Some(f)) => (r, f),
        _ => return None,
    };
    if at != room {
        return None;
    }
    let file = files.iter().find(|f| f.0 == id);
    let name = match file {
        Some(f) if !f.1.is_empty() => f.1.clone(),
        _ if !label.is_empty() && !label.starts_with("http://") && !label.starts_with("https://") => label.to_string(),
        _ => crate::i18n::tr("arquivo").to_string(),
    };
    // the newest of the files of its name first: v1 is the oldest
    let version = file.and_then(|f| {
        let mut same: Vec<&RoomFile> = files.iter().filter(|o| o.1 == f.1).collect();
        same.sort_by_key(|o| std::cmp::Reverse(o.2));
        (same.len() > 1).then(|| same.len() - same.iter().position(|o| o.0 == id).unwrap_or(0))
    });
    Some(FileRef { href: format!("/b/{room}#f{id}"), name, version })
}

/// The file id a file chip's href (`/b/<room>#f<id>`, `file_ref`'s) names, when `files` does not have it: a chip the
/// room's list does not know yet (web rich-text/fileIndex.ts `hasMissingFileReference`, a file link without its
/// attachment).
pub fn missing_file<'a>(href: &'a str, files: &[RoomFile]) -> Option<&'a str> {
    let id = href.rsplit_once("#f")?.1;
    (!id.is_empty() && !files.iter().any(|f| f.0 == id)).then_some(id)
}

/// One `files.get` per partial read of the open room, shared by its file chips and a `#f<id>` link waiting for its
/// file (web rich-text/fileIndex.ts `createFileChipIndex`): never once the list is whole (`filesAll`, which also keeps
/// an id the whole list lacks from asking again), at most once per read (`room.get`, Wire::state_no) whatever the
/// answer, so a failure is not retried on every frame; a new read (a reconnect, a resync) or another room asks again.
#[derive(Debug, Default)]
pub struct FileIndex {
    asked: Option<(String, u32)>,
}

impl FileIndex {
    /// True = send `files.get` now: a file reference of `room` is missing from its list, read `read`, whole or not (`all`).
    pub fn wants(&mut self, room: &str, read: u32, all: bool) -> bool {
        if all || self.asked.as_ref().is_some_and(|(r, n)| r == room && *n == read) {
            return false;
        }
        self.asked = Some((room.to_string(), read));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<RoomFile> {
        vec![("a1".into(), "plano.pdf".into(), 100), ("b2".into(), "plano.pdf".into(), 300), ("c3".into(), "foto.png".into(), 200), ("d4".into(), "".into(), 50)]
    }

    #[test]
    fn file_ref_reads_the_files_address_and_the_room_with_the_file_open() {
        let (room, fs) = ("e557920a4fe6", files());
        let want = |name: &str, id: &str, version| Some(FileRef { href: format!("/b/{room}#f{id}"), name: name.into(), version });
        // the file's address, on this server or the app's, absolute or not
        assert_eq!(file_ref("https://chat.example.com/api/books/e557920a4fe6/files/c3", "", room, &fs, SERVER), want("foto.png", "c3", None));
        assert_eq!(file_ref("https://chat.decocms.com/api/books/e557920a4fe6/files/c3", "", room, &fs, SERVER), want("foto.png", "c3", None));
        assert_eq!(file_ref("/api/books/e557920a4fe6/files/c3", "", room, &fs, SERVER), want("foto.png", "c3", None));
        // the room with the file open, and a bare #f of the open room
        assert_eq!(file_ref("https://chat.example.com/b/e557920a4fe6/#fc3", "", room, &fs, SERVER), want("foto.png", "c3", None));
        assert_eq!(file_ref("#fc3", "", room, &fs, SERVER), want("foto.png", "c3", None));
        // versions: among the files of the same name, the newest is the highest
        assert_eq!(file_ref("#fb2", "", room, &fs, SERVER), want("plano.pdf", "b2", Some(2)));
        assert_eq!(file_ref("#fa1", "", room, &fs, SERVER), want("plano.pdf", "a1", Some(1)));
    }

    #[test]
    fn file_ref_names_an_unknown_file_by_its_words_else_arquivo() {
        let (room, fs) = ("e557920a4fe6", files());
        let name = |href: &str, label: &str| file_ref(href, label, room, &fs, SERVER).map(|f| f.name);
        assert_eq!(name("#f99", "o contrato"), Some("o contrato".into()));
        assert_eq!(name("https://chat.example.com/b/e557920a4fe6#f99", "https://chat.example.com/b/e557920a4fe6#f99"), Some(crate::i18n::tr("arquivo").into()));
        assert_eq!(name("#f99", ""), Some(crate::i18n::tr("arquivo").into()));
        // a known file without a name is named as an unknown one
        assert_eq!(name("#fd4", "nota"), Some("nota".into()));
    }

    #[test]
    fn missing_file_names_only_ids_the_list_lacks() {
        let fs = files();
        assert_eq!(missing_file("/b/e557920a4fe6#fc3", &fs), None);
        assert_eq!(missing_file("/b/e557920a4fe6#fd4", &fs), None); // known, even without a name
        assert_eq!(missing_file("/b/e557920a4fe6#f99", &fs), Some("99"));
        assert_eq!(missing_file("/b/e557920a4fe6#f99", &[]), Some("99"));
        assert_eq!(missing_file("/b/e557920a4fe6", &fs), None);
    }

    #[test]
    fn file_index_asks_once_per_partial_read() {
        let mut ix = FileIndex::default();
        assert!(ix.wants("r1", 1, false));
        assert!(!ix.wants("r1", 1, false), "one read, one ask, answered or not");
        assert!(ix.wants("r1", 2, false), "a new read asks again");
        assert!(!ix.wants("r1", 2, true));
        assert!(!ix.wants("r1", 3, true), "a whole list never asks (a miss stays a miss)");
        assert!(ix.wants("r2", 3, false), "another room asks");
    }

    #[test]
    fn file_ref_leaves_other_links_alone() {
        let (room, fs) = ("e557920a4fe6", files());
        let none = |href: &str| assert_eq!(file_ref(href, "", room, &fs, SERVER), None, "{href}");
        none("https://elsewhere.com/api/books/e557920a4fe6/files/c3"); // another site
        none("https://chat.example.com/api/books/aaaaaaaaaaaa/files/c3"); // another room's file
        none("https://chat.example.com/b/e557920a4fe6"); // the room, no file
        none("https://chat.example.com/b/e557920a4fe6#m12"); // a message
        none("https://chat.example.com/b/e557920a4fe6#fZZ"); // not an id
        none("https://chat.example.com/api/books/e557920a4fe6/files/c3/x");
        none("#e12");
    }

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
    fn archived_opens_in_the_app() {
        assert_eq!(route("/archived", SERVER, None), Some(Route::Archived));
        assert_eq!(route("/u/ana", SERVER, None), Some(Route::Profile("ana".into())));
        assert_eq!(route("/u/", SERVER, None), None);
        assert_eq!(route("/a/a_01abc", SERVER, None), Some(Route::Agent("a_01abc".into())));
        assert_eq!(route("https://chat.example.com/a/a_01abc/", SERVER, None), Some(Route::Agent("a_01abc".into())));
        assert_eq!(route("/a/", SERVER, None), None);
        assert_eq!(route("/a/x/y", SERVER, None), None);
        assert_eq!(route("https://chat.example.com/archived", SERVER, None), Some(Route::Archived));
        assert_eq!(route("/settings", SERVER, None), Some(Route::Web("https://chat.example.com/settings".into())));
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

#[cfg(test)]
mod app_tests {
    use super::*;

    /// A card's (or a doc card's) LinkButton `#app:room/<name>` opens that room app beside the doc, as the web's CardView.
    #[test]
    fn app_room_link_opens_the_room_app() {
        let Some(Route::Room(t)) = route("#app:room/startups", "https://chat.decocms.com", Some("abc123")) else { panic!("not a room route") };
        assert_eq!((t.room.as_str(), t.thread.as_deref()), ("abc123", None), "the open room, its thread kept");
        assert_eq!(app_to_open(&t), Some((None, "startups".into())));
        let Some(Route::Room(t)) = route("#app:conn1/dash", "https://chat.decocms.com", Some("abc123")) else { panic!() };
        assert_eq!(app_to_open(&t), Some((Some("conn1".into()), "dash".into())));
        let Some(Route::Room(t)) = route("#app:conn1", "https://chat.decocms.com", Some("abc123")) else { panic!() };
        assert_eq!(app_to_open(&t), None);
    }
}
