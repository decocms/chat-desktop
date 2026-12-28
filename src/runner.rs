//! This computer's runner (the CLI's `deco-chat watch`, decocms/chat cli/deco-chat.ts on 127.0.0.1:47321), as the
//! web's agents/runner.ts reads it for the repo folder of the room's agent: `GET /where` (the folder, the home, how the
//! folder came to be, the suggestions, the machine) and `POST /folder` (save it, and reopen a running agent there). The
//! same two calls carry the room's Claude Code profile (`CLAUDE_CONFIG_DIR`: another claude.ai account).

use reqwest::header::{HeaderMap, HeaderValue, ORIGIN};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The web's LOCAL_RUNNER_ORIGIN (`DECO_RUNNER=origin`: the mock server answers as the runner).
fn origin() -> String {
    match std::env::var("DECO_RUNNER").ok().as_deref() {
        Some("origin") => crate::jobs::origin(),
        _ => "http://127.0.0.1:47321".into(),
    }
}

/// The web's RUNNER_TTL.
const TTL: Duration = Duration::from_secs(20);

/// `/where`'s answer (runner.ts `Where`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Where {
    pub folder: Option<String>,
    pub home: Option<String>,
    pub how: Option<String>,
    pub suggestions: Vec<String>,
    pub machine: Option<String>,
    /// The room's Claude Code profile ("": ~/.claude). None: this runner has no profiles (Windows, or an older CLI).
    pub profile: Option<String>,
}

pub fn parse_where(v: &Value) -> Where {
    let s = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
    let suggestions = v["suggestions"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    Where { folder: s("folder"), home: s("home"), how: s("how"), suggestions, machine: s("machine"), profile: v["profile"].as_str().map(String::from) }
}

/// runner.ts `runnerPath`: `folder` (the current one when None) with the home as `~`.
pub fn path(w: &Where, folder: Option<&str>) -> String {
    let Some(f) = folder.or(w.folder.as_deref()) else { return String::new() };
    match w.home.as_deref() {
        Some(h) if f.starts_with(&format!("{h}/")) => format!("~{}", &f[h.len()..]),
        _ => f.to_string(),
    }
}

/// `emptyFolder`: the folder has no repo for the agent to read (the runner made it, or will).
pub fn empty(w: &Where) -> bool {
    matches!(w.how.as_deref(), Some("new" | "slug"))
}

/// `folderSuggestions`: at most 5.
pub fn suggestions(w: &Where) -> &[String] {
    &w.suggestions[..w.suggestions.len().min(5)]
}

/// `folderPrefill`: the current folder when it holds work, else the first suggestion.
pub fn prefill(w: &Where) -> String {
    match suggestions(w).first() {
        Some(first) if empty(w) => path(w, Some(first)),
        _ => path(w, None),
    }
}

/// `personMachineId`: the id the server gives a machine id another person registered first (sha256 of
/// "<id>|<email>", 32 hex, after "m_").
pub fn person_machine_id(machine: &str, email: &str) -> String {
    let d = Sha256::digest(format!("{machine}|{email}").as_bytes());
    format!("m_{}", d.iter().map(|b| format!("{b:02x}")).collect::<String>().get(..32).unwrap_or_default())
}

/// `onThisComputer`: the agent's `machine` is the computer whose runner answered.
pub fn on_this_computer(w: &Where, machine: &str, email: &str) -> bool {
    let Some(here) = w.machine.as_deref() else { return false };
    !machine.is_empty() && (machine == here || (!email.is_empty() && machine == person_machine_id(here, email)))
}

/// The runner's refusals (FOLDER_ERRORS) and their words (roomCopy FOLDER_ERROR_TEXT); anything else is "failed".
pub fn error_text(code: &str) -> &'static str {
    use crate::i18n::tr;
    match code {
        "absolute" => tr("Use o caminho completo, como ~/Projects/meu-repo."),
        "missing" => tr("Essa pasta não existe neste computador."),
        "notDir" => tr("Esse caminho é um arquivo, não uma pasta."),
        "outside" => tr("Escolha uma pasta dentro da sua pasta pessoal."),
        "home" => tr("Escolha a pasta do repo, não a sua pasta pessoal inteira."),
        "otherRoom" => tr("Essa pasta já está ligada a outra sala (arquivo .deco-chat)."),
        _ => tr("Não deu para salvar a pasta."),
    }
}

/// The same for a Claude Code profile (roomCopy PROFILE_ERROR_TEXT), where the folder's words name the repo.
pub fn profile_error_text(code: &str) -> &'static str {
    match code {
        "absolute" | "home" => crate::i18n::tr("Use o caminho completo do perfil, como ~/.claude-pessoal."),
        "unsafe" => crate::i18n::tr("Essa pasta precisa ser sua, e só você pode gravar nela (chmod go-w)."),
        _ => error_text(code),
    }
}

enum Slot {
    Fetching,
    Ready(Option<Where>, Instant),
}

static WHERE: Mutex<Option<HashMap<String, Slot>>> = Mutex::new(None);

fn client(timeout: Duration) -> Option<reqwest::blocking::Client> {
    let site = reqwest::Url::parse(&crate::jobs::origin()).ok()?;
    if !matches!(site.scheme(), "http" | "https") {
        return None;
    }
    let origin = HeaderValue::from_str(&site.origin().ascii_serialization()).ok()?;
    let mut headers = HeaderMap::new();
    headers.insert(ORIGIN, origin);
    reqwest::blocking::Client::builder()
        .default_headers(headers)
        .timeout(timeout)
        .no_proxy()
        .build()
        .ok()
}

/// `/where` for `room` (read at most every 20 s, in the background; None until it answers, or when no runner does).
pub fn where_for(ctx: &egui::Context, room: &str, title: &str) -> Option<Where> {
    let mut g = WHERE.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    let stale = match map.get(room) {
        Some(Slot::Ready(w, at)) if at.elapsed() < TTL => return w.clone(),
        Some(Slot::Fetching) => return None,
        Some(Slot::Ready(w, _)) => w.clone(),
        None => None,
    };
    map.insert(room.to_string(), Slot::Fetching);
    let (room, title, ctx) = (room.to_string(), title.to_string(), ctx.clone());
    std::thread::spawn(move || {
        let enc = crate::person::url_encode;
        let url = format!("{}/where?room={}&title={}", origin(), enc(&room), enc(&title));
        let got = client(Duration::from_secs(10)).and_then(|c| c.get(url).send().ok()).filter(|r| r.status().is_success()).and_then(|r| r.json::<Value>().ok()).map(|v| parse_where(&v));
        WHERE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(room, Slot::Ready(got, Instant::now()));
        ctx.request_repaint();
    });
    stale
}

/// Read `/where` again on the next ask (a folder was saved).
pub fn forget(room: &str) {
    if let Some(m) = WHERE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(room);
    }
}

/// What `POST /folder` saves: only what changed (runner.ts `FolderChange`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub path: Option<String>,
    pub profile: Option<String>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.path.is_none() && self.profile.is_none()
    }

    fn body(&self, restart: bool) -> Value {
        let mut v = json!({ "restart": restart });
        for (k, x) in [("path", &self.path), ("profile", &self.profile)] {
            if let Some(x) = x {
                v[k] = json!(x);
            }
        }
        v
    }
}

/// What `POST /folder` answered.
#[derive(Debug, PartialEq)]
pub enum Saved {
    /// The folder it saved (when one was sent), and whether the room's agent runs with another folder or profile.
    Ok { folder: Option<String>, running: bool },
    /// A FOLDER_ERRORS code, and whether it is the profile's.
    Refused { code: String, profile: bool },
}

impl Saved {
    fn failed() -> Self {
        Saved::Refused { code: "failed".into(), profile: false }
    }
}

fn parse_saved(ok: bool, v: &Value) -> Saved {
    match (ok, v["error"].as_str()) {
        (true, _) if v["running"].is_boolean() => Saved::Ok { folder: v["folder"].as_str().map(String::from), running: v["running"] == true },
        (false, Some(e)) => Saved::Refused { code: e.to_string(), profile: v["field"] == "profile" },
        _ => Saved::failed(),
    }
}

/// `saveFolder` (blocking: call it off the UI thread): `restart` reopens a running agent of the room with them.
pub fn save_folder(room: &str, change: &Change, restart: bool) -> Saved {
    let url = format!("{}/folder?room={}", origin(), crate::person::url_encode(room));
    let Some(r) = client(Duration::from_secs(10)).and_then(|c| c.post(url).json(&change.body(restart)).send().ok()) else {
        return Saved::failed();
    };
    let ok = r.status().is_success();
    let v = r.json::<Value>().unwrap_or(Value::Null);
    parse_saved(ok, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_requests_send_the_configured_site_origin() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader = BufReader::new(socket);
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut origin = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("origin")
                    {
                        origin = Some(value.trim().to_owned());
                    }
                }
                reader.get_mut().write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
                requests.push((request_line, origin));
            }
            requests
        });
        let client = client(Duration::from_secs(3)).unwrap();
        client.get(format!("http://{address}/where")).send().unwrap();
        client.post(format!("http://{address}/folder")).send().unwrap();

        let requests = server.join().unwrap();
        let origin = reqwest::Url::parse(&crate::jobs::origin()).unwrap().origin().ascii_serialization();
        assert_eq!(
            requests,
            vec![
                ("GET /where HTTP/1.1\r\n".into(), Some(origin.clone())),
                ("POST /folder HTTP/1.1\r\n".into(), Some(origin)),
            ]
        );
    }

    #[test]
    fn the_folder_reads_as_the_webs_runner() {
        let w = parse_where(&json!({"folder": "/Users/ana/deco-chat/produto", "home": "/Users/ana", "how": "slug", "suggestions": ["/Users/ana/Projects/a", "/Users/ana/Projects/b", "/opt/c", "/d", "/e", "/f"], "machine": "m1"}));
        assert_eq!(path(&w, None), "~/deco-chat/produto");
        assert_eq!(path(&w, Some("/opt/c")), "/opt/c");
        assert!(empty(&w));
        assert_eq!(suggestions(&w).len(), 5);
        // an empty folder offers the first suggestion; one with work, itself
        assert_eq!(prefill(&w), "~/Projects/a");
        assert_eq!(prefill(&Where { how: Some("set".into()), ..w.clone() }), "~/deco-chat/produto");
        assert!(on_this_computer(&w, "m1", "ana@example.test"));
        assert!(on_this_computer(&w, &person_machine_id("m1", "ana@example.test"), "ana@example.test"));
        assert!(!on_this_computer(&w, "m2", "ana@example.test"));
        assert!(!on_this_computer(&Where::default(), "m1", ""));
        assert_eq!(person_machine_id("m1", "a@b").len(), 34);
        assert!(error_text("otherRoom").contains(".deco-chat"));
        assert_eq!(error_text("weird"), error_text("failed"));
    }

    #[test]
    fn a_profile_shows_only_when_the_runner_has_profiles() {
        assert_eq!(parse_where(&json!({"folder": "/h/r"})).profile, None);
        assert_eq!(parse_where(&json!({"folder": "/h/r", "profile": ""})).profile.as_deref(), Some(""));
        let w = parse_where(&json!({"home": "/h", "profile": "/h/.claude-personal"}));
        assert_eq!(path(&w, w.profile.as_deref()), "~/.claude-personal");
    }

    #[test]
    fn a_save_sends_only_what_changed() {
        let folder = Change { path: Some("~/r".into()), profile: None };
        assert_eq!(folder.body(false), json!({"path": "~/r", "restart": false}));
        let none = Change { path: None, profile: Some(String::new()) };
        assert_eq!(none.body(true), json!({"profile": "", "restart": true}));
        assert!(!none.is_empty() && Change::default().is_empty());
        assert_eq!(parse_saved(true, &json!({"folder": "/h/r", "running": false})), Saved::Ok { folder: Some("/h/r".into()), running: false });
        assert_eq!(parse_saved(true, &json!({"profile": "/h/.p", "running": true})), Saved::Ok { folder: None, running: true });
        assert_eq!(parse_saved(false, &json!({"error": "missing", "field": "profile"})), Saved::Refused { code: "missing".into(), profile: true });
        assert_eq!(parse_saved(true, &json!(null)), Saved::failed());
        assert_ne!(profile_error_text("home"), error_text("home"));
        assert!(profile_error_text("unsafe").contains("chmod go-w"));
        assert_eq!(profile_error_text("missing"), error_text("missing"));
    }
}
