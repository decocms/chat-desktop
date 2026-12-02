//! Posting as the person (not as an agent): an OAuth token with scope `person`
//! (decocms/chat#656), from a loopback login in the system browser, kept in the
//! a 0600 file in Application Support (`DECO_PERSON_FILE=<path>` picks another: tests and the bench).
//! Posts go over the room WebSocket, like the web app's; reads too, when live (src/live.rs).

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tungstenite::client::IntoClientRequest;


#[derive(Serialize, Deserialize, Clone)]
pub struct Person {
    origin: String,
    client_id: String,
    access_token: String,
    refresh_token: String,
    /// unix seconds
    expires_at: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn random(n: usize) -> String {
    B64.encode(crate::random_bytes(n))
}

/// The app's one HTTP client (a request needing longer sets its own timeout). One, so its connections are kept alive:
/// a fresh client per call paid DNS, TCP and TLS every time. A connect timeout, split across the host's addresses,
/// so an address that never answers costs a couple of seconds, not the OS's SYN timeout (~21 s on Windows): seen on a
/// Brazilian ISP, where one of chat.decocms.com's three Cloudflare addresses drops every SYN.
pub(crate) fn http() -> Result<reqwest::blocking::Client> {
    static CLIENT: std::sync::LazyLock<Result<reqwest::blocking::Client, String>> = std::sync::LazyLock::new(|| {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(6))
            .build()
            .map_err(|e| e.to_string())
    });
    CLIENT.clone().map_err(|e| anyhow!("http: {e}"))
}

/// A TCP connection to `host:port` for a socket: every address the host resolves to is tried at once and the first to
/// answer wins, as browsers do, so one that never answers doesn't hold the live thread (every room) up.
fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
    let (tx, rx) = std::sync::mpsc::channel();
    for addr in (host, port).to_socket_addrs()? {
        let tx = tx.clone();
        // the losers' streams are dropped (closed) when their send finds nobody listening
        std::thread::spawn(move || tx.send(TcpStream::connect_timeout(&addr, Duration::from_secs(10))));
    }
    drop(tx);
    let mut last = None;
    for r in rx {
        match r {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(e),
        }
    }
    Err(last.map_or_else(|| anyhow!("{host}: sem endereço"), |e| anyhow!("{host}: {e}")))
}

/// One session per process, shared by posts, uploads and the other writes, so a refresh never races another.
static SESSION: std::sync::Mutex<Option<Person>> = std::sync::Mutex::new(None);

/// Runs `f` with the person's session for `origin`: the saved one, else a login in the browser (blocks, up to 5 min).
/// A refused refresh forgets it, so the next call logs in again.
pub fn with<T>(origin: &str, f: impl FnOnce(&mut Person) -> Result<T>) -> Result<T> {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if s.as_ref().is_none_or(|p| p.origin != origin) {
        *s = Some(match Person::load(origin) {
            Some(p) => p,
            None => Person::login(origin)?,
        });
    }
    let r = f(s.as_mut().expect("session set above"));
    if r.is_err() && Person::load(origin).is_none() {
        *s = None;
    }
    r
}

/// `with`, with the saved session only: never opens a login (reads that have another way, room apps' files).
pub fn saved<T>(origin: &str, f: impl FnOnce(&mut Person) -> Result<T>) -> Result<T> {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if s.as_ref().is_none_or(|p| p.origin != origin) {
        *s = Some(Person::load(origin).ok_or_else(|| anyhow!("sem sessão da pessoa"))?);
    }
    f(s.as_mut().expect("set above"))
}

/// GET raw bytes (a room icon) as the person, with the saved session only: never opens a login.
pub fn get_bytes(origin: &str, path: &str) -> Result<Vec<u8>> {
    let token = saved(origin, |p| p.token())?;
    let res = http()?.get(format!("{origin}{path}")).bearer_auth(token).send()?.error_for_status()?;
    Ok(res.bytes()?.to_vec())
}

impl Person {
    /// The session file: `DECO_PERSON_FILE`, else `~/Library/Application Support/deco-chat-desktop/person-<host>.json` (0600;
    /// Linux `~/.local/share/…`, Windows `%APPDATA%\…`).
    /// Not the Keychain while the app is ad hoc signed: its signature changes with every build, so the Keychain asked for
    /// the login password on every update. Same protection as the CLI's `~/.vibebook/session.json`.
    // ponytail: back to the Keychain once the app has a stable Developer ID signature.
    fn file(origin: &str) -> Option<std::path::PathBuf> {
        if let Some(f) = std::env::var_os("DECO_PERSON_FILE") {
            return Some(f.into());
        }
        let host: String = origin.split("://").last()?.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
        Some(dirs::data_dir()?.join("deco-chat-desktop").join(format!("person-{host}.json")))
    }

    /// The saved session for this server, if any.
    pub fn load(origin: &str) -> Option<Self> {
        let raw = std::fs::read_to_string(Self::file(origin)?).ok()?;
        serde_json::from_str::<Self>(&raw).ok().filter(|p| p.origin == origin)
    }

    /// 0700 folder, 0600 file on macOS and Linux; on Windows the folder is the user's own %APPDATA% (its ACL).
    fn save(&self) -> Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let raw = serde_json::to_string(self)?;
        let f = Self::file(&self.origin).ok_or_else(|| anyhow!("sem pasta pra sessão"))?;
        if let Some(dir) = f.parent() {
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            b.mode(0o700);
            b.recursive(true).create(dir)?;
        }
        let mut o = std::fs::OpenOptions::new();
        #[cfg(unix)]
        o.mode(0o600);
        let mut out = o.write(true).create(true).truncate(true).open(&f)?;
        out.write_all(raw.as_bytes())?;
        Ok(())
    }

    pub fn forget(origin: &str) {
        if let Some(f) = Self::file(origin) {
            let _ = std::fs::remove_file(f);
        }
    }

    /// Loopback OAuth (PKCE, dynamic registration), like `deco-chat login`, with scope `person`.
    /// Opens the system browser and waits up to 5 minutes for the redirect.
    pub fn login(origin: &str) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let redirect = format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port());
        let http = http()?;
        let reg: Value = http
            .post(format!("{origin}/oauth/register"))
            .json(&json!({"redirect_uris": [redirect], "client_name": "deco.chat desktop",
                          "token_endpoint_auth_method": "none"}))
            .send()?
            .error_for_status()?
            .json()?;
        let client_id = reg["client_id"].as_str().ok_or_else(|| anyhow!("registro sem client_id"))?.to_string();
        let verifier = random(32);
        let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
        let state = random(16);
        let url = reqwest::Url::parse_with_params(
            &format!("{origin}/authorize"),
            &[("response_type", "code"), ("client_id", &client_id), ("redirect_uri", &redirect),
              ("scope", "person offline_access"), ("code_challenge", &challenge),
              ("code_challenge_method", "S256"), ("state", &state)],
        )?;
        if std::env::var_os("DECO_NO_BROWSER").is_some() {
            println!("LOGIN_URL {url}");
        } else {
            crate::open_url(url.as_str()).context("abrir o navegador")?;
        }
        let code = wait_for_code(&listener, &state)?;
        let tok: Value = http
            .post(format!("{origin}/oauth/token"))
            .form(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect),
                    ("client_id", &client_id), ("code_verifier", &verifier)])
            .send()?
            .error_for_status()?
            .json()?;
        let p = Self::from_token(origin, client_id, &tok)?;
        p.save()?;
        Ok(p)
    }

    fn from_token(origin: &str, client_id: String, tok: &Value) -> Result<Self> {
        let scope = tok["scope"].as_str().unwrap_or("");
        if !scope.split(' ').any(|s| s == "person") {
            bail!("o servidor ainda não dá o escopo `person` (decocms/chat#656 sem deploy)");
        }
        Ok(Self {
            origin: origin.to_string(),
            client_id,
            access_token: tok["access_token"].as_str().ok_or_else(|| anyhow!("sem access_token"))?.into(),
            refresh_token: tok["refresh_token"].as_str().unwrap_or("").into(),
            expires_at: now() + tok["expires_in"].as_u64().unwrap_or(3600),
        })
    }

    /// A valid access token, refreshed (and saved) when it is within a minute of expiry.
    pub fn token(&mut self) -> Result<String> {
        if self.expires_at > now() + 60 {
            return Ok(self.access_token.clone());
        }
        if self.refresh_token.is_empty() {
            bail!("sessão expirou: faça login de novo");
        }
        let res = http()?
            .post(format!("{}/oauth/token", self.origin))
            .form(&[("grant_type", "refresh_token"), ("refresh_token", &self.refresh_token),
                    ("client_id", &self.client_id)])
            .send()?;
        if !res.status().is_success() {
            Self::forget(&self.origin);
            bail!("sessão recusada ({}): faça login de novo", res.status());
        }
        let tok: Value = res.json()?;
        let mut next = Self::from_token(&self.origin, self.client_id.clone(), &tok)?;
        if next.refresh_token.is_empty() {
            next.refresh_token = self.refresh_token.clone();
        }
        next.save()?;
        *self = next;
        Ok(self.access_token.clone())
    }

    /// Post as the person: the room socket's `msg`, with the ids of files uploaded first.
    pub fn post(&mut self, room: &str, thread: &str, text: &str, files: &[String]) -> Result<()> {
        self.command(room, thread, json!({"t": "msg", "thread": thread, "text": text, "files": files})).map(|_| ())
    }

    /// One room command as the person (the web's socket commands: `msg`, `pin.add`, `pin.del`, `react`…): open the
    /// room socket on `thread`, send it, wait for its answer, close. Returns the frames that came before the answer.
    // ponytail: one socket per command; keep one open per room when the app moves reads to the socket too.
    pub fn command(&mut self, room: &str, thread: &str, cmd: Value) -> Result<Vec<Value>> {
        let mut sock = self.socket(&format!("/ws/{room}?t={thread}"))?;
        let mut params = cmd;
        let method = params.as_object_mut().and_then(|o| o.remove("t")).and_then(|t| t.as_str().map(String::from)).unwrap_or_default();
        let msg = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        sock.send(tungstenite::Message::text(msg.to_string()))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut frames = vec![];
        while std::time::Instant::now() < deadline {
            let tungstenite::Message::Text(t) = sock.read()? else { continue };
            let v: Value = serde_json::from_str(&t).unwrap_or_default();
            if v["id"] == 1 {
                let _ = sock.close(None);
                if let Some(e) = v.get("error") {
                    bail!("{method} recusado: {}", e["message"].as_str().unwrap_or(&e.to_string()));
                }
                return Ok(frames);
            }
            frames.push(v);
        }
        bail!("{method} sem resposta em 15 s")
    }

    /// A file into the room, as the web uploads it: the raw body, its type and name in headers.
    /// Returns its meta ({id, name, type, size, …}); the id goes with the message.
    pub fn upload(&mut self, room: &str, name: &str, mime: &str, bytes: Vec<u8>) -> Result<Value> {
        let token = self.token()?;
        let res = http()?
            .post(format!("{}/api/books/{room}/files", self.origin))
            .timeout(Duration::from_secs(120))
            .bearer_auth(token)
            .header("content-type", mime)
            .header("x-filename", url_encode(name))
            .body(bytes)
            .send()?;
        api_answer(res)
    }

    /// A JSON POST to the web's API as the person (`/api/books/start`, `/api/friends`, `/api/books/<id>/members`).
    pub fn api_post(&mut self, path: &str, body: Value) -> Result<Value> {
        let token = self.token()?;
        let res = http()?.post(format!("{}{path}", self.origin)).bearer_auth(token).json(&body).send()?;
        api_answer(res)
    }

    pub fn api_delete(&mut self, path: &str) -> Result<Value> {
        let token = self.token()?;
        api_answer(http()?.delete(format!("{}{path}", self.origin)).bearer_auth(token).send()?)
    }
}

/// The API's JSON answer, or its `{error}` as the error.
fn api_answer(res: reqwest::blocking::Response) -> Result<Value> {
    let status = res.status();
    let v: Value = res.json().unwrap_or_default();
    if !status.is_success() {
        bail!("{}", v["error"].as_str().map_or_else(|| status.to_string(), String::from));
    }
    Ok(v)
}

/// encodeURIComponent, for the file name header.
pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

impl Person {
    /// A WebSocket on this server as the person (`/ws/<room>?t=…`, `/ws-me`), the token in the Authorization header.
    pub fn socket(&mut self, path: &str) -> Result<Socket> {
        let token = self.token()?;
        let ws = self.origin.replacen("http", "ws", 1);
        let mut req = format!("{ws}{path}").into_client_request()?;
        req.headers_mut().insert("authorization", format!("Bearer {token}").parse()?);
        let uri = req.uri();
        // an IPv6 literal comes bracketed (`[::1]`), which the resolver doesn't take
        let host = uri.host().ok_or_else(|| anyhow!("{ws}: sem host"))?.trim_start_matches('[').trim_end_matches(']').to_string();
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
        let tcp = connect_tcp(&host, port)?;
        // small frames go out at once (as tungstenite::connect set it): `thread.open` then `doc.get` back to back
        tcp.set_nodelay(true)?;
        // the handshake's own bound (live.rs sets the poll wait once it is up)
        tcp.set_read_timeout(Some(Duration::from_secs(15)))?;
        let (sock, _) = tungstenite::client_tls(req, tcp).map_err(|e| match e {
            tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) => anyhow!("socket recusado: {}", r.status()),
            e => anyhow!("{e}"),
        })?;
        Ok(sock)
    }

    /// GET a JSON route of the app's API (`/api/me`) as the person.
    pub fn get(&mut self, path: &str) -> Result<Value> {
        let token = self.token()?;
        Ok(http()?.get(format!("{}{path}", self.origin)).bearer_auth(token).send()?.error_for_status()?.json()?)
    }
}

pub type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

/// Accept connections on the loopback until the browser brings `?code=…&state=…`.
fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String> {
    listener.set_nonblocking(true)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    while std::time::Instant::now() < deadline {
        let (mut s, _) = match listener.accept() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        s.set_nonblocking(false)?;
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line)?;
        let path = line.split_whitespace().nth(1).unwrap_or("");
        let url = reqwest::Url::parse(&format!("http://127.0.0.1{path}"))?;
        let q = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
        if url.path() != "/callback" {
            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
            continue;
        }
        let (ok, body, out) = match (q("code"), q("state"), q("error")) {
            (Some(c), Some(st), _) if st == state => (true, crate::i18n::tr("Pronto. Pode voltar pro app."), Ok(c)),
            (_, _, Some(e)) => (false, crate::i18n::tr("Login cancelado."), Err(anyhow!("login recusado: {e}"))),
            _ => (false, crate::i18n::tr("Resposta inválida."), Err(anyhow!("callback sem code/state válidos"))),
        };
        let page = done_page(ok, body);
        let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
        return out;
    }
    bail!("login não terminou em 5 minutos")
}

/// The browser tab the login ends on: the app's icon, a check (or a ×), the words, in deco.chat's look (light and dark,
/// brand lime; the web's tokens). No script, nothing loaded from elsewhere: the icon is inline.
fn done_page(ok: bool, body: &str) -> String {
    use base64::Engine;
    let icon = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/icon.png"));
    let (mark, tone) = if ok { ("✓", "#b7e000") } else { ("×", "#e5484d") };
    let sub = if ok { crate::i18n::tr("Pode fechar esta aba.") } else { crate::i18n::tr("Tente de novo pelo app.") };
    let body = body.replace('<', "&lt;");
    format!(
        "<!doctype html><html lang=pt-BR><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<meta name=color-scheme content=\"light dark\"><title>deco.chat</title><style>\
:root{{--bg:#fafaf9;--card:#fff;--fg:#0c0a09;--muted:#78716c;--border:#e7e5e4}}\
@media (prefers-color-scheme:dark){{:root{{--bg:#0c0a09;--card:#1c1917;--fg:#fafaf9;--muted:#a8a29e;--border:#292524}}}}\
html,body{{height:100%;margin:0;background:var(--bg);color:var(--fg);font:16px/1.5 Inter,-apple-system,system-ui,sans-serif}}\
body{{display:grid;place-items:center}}\
.card{{background:var(--card);border:1px solid var(--border);border-radius:24px;padding:40px 48px;text-align:center;\
box-shadow:0 8px 32px rgba(0,0,0,.06);max-width:360px;margin:16px}}\
.icon{{position:relative;width:72px;height:72px;margin:0 auto 20px}}\
.icon img{{width:72px;height:72px;border-radius:18px}}\
.mark{{position:absolute;right:-8px;bottom:-8px;width:28px;height:28px;border-radius:50%;background:{tone};color:#0c0a09;\
display:grid;place-items:center;font-weight:700;font-size:16px;border:3px solid var(--card)}}\
h1{{font-size:20px;font-weight:600;margin:0 0 6px}}p{{margin:0;color:var(--muted);font-size:14px}}\
</style><div class=card><div class=icon><img alt=\"\" src=\"data:image/png;base64,{icon}\"><div class=mark>{mark}</div></div>\
<h1>{body}</h1><p>{sub}</p></div></html>"
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn done_page_is_whole() {
        let p = super::done_page(true, "Pronto. <x>");
        assert!(p.starts_with("<!doctype html>") && p.contains("data:image/png;base64,") && p.contains("&lt;x>") && !p.contains("<x>"));
    }

    #[test]
    fn encodes_like_encode_uri_component() {
        assert_eq!(super::url_encode("print 1.png"), "print%201.png");
        assert_eq!(super::url_encode("ação.txt"), "a%C3%A7%C3%A3o.txt");
    }
}
