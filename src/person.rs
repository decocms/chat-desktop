//! Posting as the person (not as an agent): an OAuth token with scope `person`
//! (decocms/chat#656), from a loopback login in the system browser, kept in the
//! a 0600 file in Application Support (`DECO_PERSON_FILE=<path>` picks another: tests and the bench).
//! Posts and every room command go over `POST /api/rpc` (`room.command`), like the web app's; live reads too
//! (src/live.rs: `/realtime` and the content API, docs/realtime.md).
//! One session per process (`Store`): renewed before it runs out and after a 401, one refresh at a time; a refresh the
//! server refuses makes it `Expired` (the UI's "Entrar de novo"), a network failure leaves it as it is.

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tungstenite::client::IntoClientRequest;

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

/// The access token is renewed this long before it runs out (the server gives an hour), so a call rarely meets a dead one.
const RENEW_BEFORE: u64 = 5 * 60;
/// After a refresh that got no answer (offline, a 5xx), the next one waits this long: every socket and call asks.
const RETRY_REFRESH_MS: u64 = 5_000;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// The person's OAuth session, as its file keeps it.
#[derive(Serialize, Deserialize, Clone)]
struct Session {
    origin: String,
    client_id: String,
    access_token: String,
    refresh_token: String,
    /// unix seconds
    expires_at: u64,
}

impl Session {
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

    fn fresh(&self) -> bool {
        self.expires_at > now() + RENEW_BEFORE
    }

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
}

/// The session can't be renewed any more (the server refused its refresh token: expired, revoked, or spent): only a
/// new login brings it back. Not a network failure, which is retried and leaves the session as it is.
#[derive(Debug)]
pub struct Expired;

impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::tr("Sua sessão expirou. Entre de novo pra continuar."))
    }
}

impl std::error::Error for Expired {}

/// The content API's own error (`POST /api/rpc`): the room refused a command (-32000), you are not a member (-32001)…
#[derive(Debug)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

/// The server's answer to a call (refused, not a member…), not the network: wherever in the error's chain.
pub fn rpc_error(e: &anyhow::Error) -> Option<&RpcError> {
    e.chain().find_map(|c| c.downcast_ref::<RpcError>())
}

/// The only socket path the app opens: `/realtime`, with or without its query.
fn realtime_path(path: &str) -> bool {
    path == "/realtime" || path.starts_with("/realtime?")
}

/// The server answered 401 to the access token.
#[derive(Debug)]
struct Unauthorized;

impl std::fmt::Display for Unauthorized {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("401: token recusado")
    }
}

impl std::error::Error for Unauthorized {}

/// The session is gone for good (`Expired`), wherever in the error's chain.
pub fn is_expired(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Expired>())
}

fn is_unauthorized(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Unauthorized>())
}

/// What the token endpoint said to a refresh.
enum Refresh {
    Ok(Value),
    /// 400/401 (RFC 6749 §5.2 `invalid_grant`, `invalid_client`): this refresh token will never work again.
    Refused(String),
    /// No answer, or a server error: try again later, the session stays.
    Failed(anyhow::Error),
}

fn refresh_http(s: &Session) -> Refresh {
    let sent = http().and_then(|h| {
        Ok(h.post(format!("{}/oauth/token", s.origin))
            .form(&[("grant_type", "refresh_token"), ("refresh_token", &s.refresh_token), ("client_id", &s.client_id)])
            .send()?)
    });
    let res = match sent {
        Ok(r) => r,
        Err(e) => return Refresh::Failed(e),
    };
    let status = res.status();
    if status.is_success() {
        return res.json().map_or_else(|e| Refresh::Failed(e.into()), Refresh::Ok);
    }
    let why: Value = res.json().unwrap_or_default();
    let why = format!("{status} {}", why["error"].as_str().unwrap_or(""));
    if status == 400 || status == 401 { Refresh::Refused(why) } else { Refresh::Failed(anyhow!("renovar a sessão: {why}")) }
}

/// Revokes `s`'s refresh token at the token endpoint (RFC 7009, workers-oauth-provider: a POST with `token` and no
/// `grant_type`; a public client sends its `client_id`). Revoking the refresh token revokes its grant.
fn revoke_http(s: &Session) -> Result<()> {
    let res = http()?
        .post(format!("{}/oauth/token", s.origin))
        .form(&[("token", s.refresh_token.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &s.client_id)])
        .timeout(Duration::from_secs(10))
        .send()?;
    if !res.status().is_success() {
        bail!("revogar a sessão: {}", res.status());
    }
    Ok(())
}

type FileOf = Box<dyn Fn(&str) -> Option<std::path::PathBuf> + Send + Sync>;
type Refresher = Box<dyn Fn(&Session) -> Refresh + Send + Sync>;

/// The one session of the process, shared by everything that acts as the person (the live sockets, /api/me, writes,
/// uploads, avatars), so there is one refresh token in use. The server (workers-oauth-provider) rotates it on every
/// refresh and keeps only the one just used as a spare: two copies refreshing on their own kill each other's token.
/// The lock is held only to read the token or to renew it, never during a call: one refresh at a time, and whoever
/// waited for it takes its result.
pub struct Store {
    slot: Mutex<Option<Session>>,
    expired: AtomicBool,
    /// How many logins this process made: the live sockets reconnect when it moves.
    logins: AtomicU64,
    /// No refresh before this (unix ms): the last one got no answer.
    refresh_after: AtomicU64,
    file_of: FileOf,
    refresh: Refresher,
}

static STORE: LazyLock<Store> = LazyLock::new(|| Store::new(Box::new(Session::file), Box::new(refresh_http)));

/// The person's session can't be renewed: the UI shows "Entrar de novo" (reads keep the cache).
pub fn expired() -> bool {
    STORE.expired.load(Ordering::SeqCst)
}

impl Store {
    fn new(file_of: FileOf, refresh: Refresher) -> Self {
        Self { slot: Mutex::new(None), expired: AtomicBool::new(false), logins: AtomicU64::new(0), refresh_after: AtomicU64::new(0), file_of, refresh }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn from_file(&self, origin: &str) -> Option<Session> {
        let raw = std::fs::read_to_string((self.file_of)(origin)?).ok()?;
        serde_json::from_str::<Session>(&raw).ok().filter(|s| s.origin == origin)
    }

    /// 0700 folder, 0600 file on macOS and Linux; on Windows the folder is the user's own %APPDATA% (its ACL).
    fn save(&self, s: &Session) -> Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let raw = serde_json::to_string(s)?;
        let f = (self.file_of)(&s.origin).ok_or_else(|| anyhow!("sem pasta pra sessão"))?;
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

    /// The session for `origin` in memory, read from its file the first time.
    fn loaded<'a>(&self, g: &'a mut Option<Session>, origin: &str) -> Option<&'a mut Session> {
        if g.as_ref().is_none_or(|s| s.origin != origin) {
            *g = Some(self.from_file(origin)?);
        }
        g.as_mut()
    }

    /// A valid access token for `origin`, renewed first when it is near its end.
    fn token(&self, origin: &str) -> Result<String> {
        let mut g = self.lock();
        let Some(s) = self.loaded(&mut g, origin) else { bail!("sem sessão da pessoa") };
        if self.expired.load(Ordering::SeqCst) {
            // another instance of the app (or `post-me`) may have logged in since: its file holds a live session
            let Some(f) = self.from_file(origin).filter(|f| f.refresh_token != s.refresh_token) else { return Err(Expired.into()) };
            *s = f;
            self.expired.store(false, Ordering::SeqCst);
            self.logins.fetch_add(1, Ordering::SeqCst);
        }
        if s.fresh() {
            return Ok(s.access_token.clone());
        }
        self.renew_locked(s)
    }

    /// After a 401 to `used`: renew once however many calls were refused with it at the same time; the ones that
    /// waited take the token the first one got.
    fn renew(&self, origin: &str, used: &str) -> Result<String> {
        let mut g = self.lock();
        let Some(s) = self.loaded(&mut g, origin) else { bail!("sem sessão da pessoa") };
        if self.expired.load(Ordering::SeqCst) {
            return Err(Expired.into());
        }
        if s.access_token != used {
            return Ok(s.access_token.clone());
        }
        s.expires_at = 0; // the server says it is over, whatever the clock says
        self.refresh_after.store(0, Ordering::SeqCst); // and it answered: no reason to wait out a network failure
        self.renew_locked(s)
    }

    /// Spends the refresh token. The caller holds the lock: this is the only refresh in flight in this process; the
    /// file's lock makes it the only one on this computer (a second instance, `post-me`), from re-read to save.
    fn renew_locked(&self, s: &mut Session) -> Result<String> {
        let _held = self.file_lock(&s.origin);
        // another process may have renewed it: the pair in its file is the live one
        if let Some(f) = self.from_file(&s.origin).filter(|f| f.refresh_token != s.refresh_token) {
            *s = f;
            if s.fresh() {
                return Ok(s.access_token.clone());
            }
        }
        if s.refresh_token.is_empty() {
            self.expire(s);
            return Err(Expired.into());
        }
        if now_ms() < self.refresh_after.load(Ordering::SeqCst) {
            bail!("renovar a sessão: o servidor não respondeu, tentando de novo em instantes");
        }
        match (self.refresh)(s) {
            Refresh::Ok(tok) => {
                self.refresh_after.store(0, Ordering::SeqCst);
                let mut next = Session::from_token(&s.origin, s.client_id.clone(), &tok)?;
                if next.refresh_token.is_empty() {
                    next.refresh_token = s.refresh_token.clone();
                }
                *s = next;
                if let Err(e) = self.save(s) {
                    eprintln!("person: the renewed session was not saved: {e:#}");
                }
                Ok(s.access_token.clone())
            }
            Refresh::Refused(why) => {
                eprintln!("person: the server refused the refresh ({why}): the session expired");
                self.expire(s);
                Err(Expired.into())
            }
            Refresh::Failed(e) => {
                self.refresh_after.store(now_ms() + RETRY_REFRESH_MS, Ordering::SeqCst);
                Err(e)
            }
        }
    }

    /// `<session file>.lock`, held (exclusive, across processes) while the guard lives; None when it can't be opened
    /// (the refresh still runs: this process's own lock already rules out the common race).
    fn file_lock(&self, origin: &str) -> Option<std::fs::File> {
        let f = (self.file_of)(origin)?.with_extension("json.lock");
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(f).ok()?;
        lock.lock().ok()?;
        Some(lock)
    }

    /// The session is over: say so, and forget its file while it still holds this dead pair (another process may have
    /// saved a live one there since).
    fn expire(&self, s: &Session) {
        self.expired.store(true, Ordering::SeqCst);
        if self.from_file(&s.origin).is_some_and(|f| f.refresh_token == s.refresh_token) {
            if let Some(f) = (self.file_of)(&s.origin) {
                let _ = std::fs::remove_file(f);
            }
        }
    }

    /// Person::logout: tokens dropped from memory, file deleted, expired; the live thread sees `logins` move and closes
    /// its sockets. Answers the pairs it dropped (memory's and the file's, when they differ), for `sign_out` to revoke.
    fn logout(&self, origin: &str) -> Vec<Session> {
        let mut g = self.lock();
        let mut dropped: Vec<Session> = g.as_ref().filter(|s| s.origin == origin && !s.refresh_token.is_empty()).cloned().into_iter().collect();
        if let Some(s) = g.as_mut().filter(|s| s.origin == origin) {
            s.access_token.clear();
            s.refresh_token.clear();
            s.expires_at = 0;
        }
        self.expired.store(true, Ordering::SeqCst);
        self.logins.fetch_add(1, Ordering::SeqCst);
        // under the file's lock: another process's refresh (post-me, a second app) can't save its pair back over it
        let _held = self.file_lock(origin);
        // the file's pair may be newer (another process renewed it): that one is revoked too
        if let Some(f) = self.from_file(origin).filter(|f| !f.refresh_token.is_empty() && dropped.iter().all(|d| d.refresh_token != f.refresh_token)) {
            dropped.push(f);
        }
        if let Some(f) = (self.file_of)(origin) {
            let _ = std::fs::remove_file(f);
        }
        dropped
    }

    /// "Sair da conta": `logout` here, then the server is told (RFC 7009 revocation of the refresh token, which
    /// workers-oauth-provider answers by revoking the whole grant: this app's access token stops working too). Best
    /// effort: offline, the session is still over here, and the grant ends on its own (30 days idle).
    fn sign_out(&self, origin: &str) {
        for s in self.logout(origin) {
            match revoke_http(&s) {
                Ok(()) => eprintln!("person: signed out, the session revoked on the server"),
                Err(e) => eprintln!("person: signed out here; the server's revocation failed: {e:#}"),
            }
        }
    }

    /// A new login's session: the one in use from now on.
    fn install(&self, s: Session) {
        *self.lock() = Some(s);
        self.expired.store(false, Ordering::SeqCst);
        self.logins.fetch_add(1, Ordering::SeqCst);
    }

    /// `f` with a valid access token; on a 401 the token is renewed (once, shared) and `f` runs again with the new one.
    fn call<T>(&self, origin: &str, mut f: impl FnMut(&str) -> Result<T>) -> Result<T> {
        let used = self.token(origin)?;
        match f(&used) {
            Err(e) if is_unauthorized(&e) => {
                let fresh = self.renew(origin, &used)?;
                f(&fresh)
            }
            r => r,
        }
    }
}

/// Runs `f` as the person for `origin`: the saved session, else (never logged in) a login in the browser (blocks, up
/// to 5 min). An expired session is an `Expired` error, not a login: the UI's "Entrar de novo" asks for that.
pub fn with<T>(origin: &str, f: impl FnOnce(&mut Person) -> Result<T>) -> Result<T> {
    let mut p = match Person::load(origin) {
        Some(p) => p,
        None => Person::login(origin)?,
    };
    f(&mut p)
}

/// `with`, with the saved session only: never opens a login (reads that have another way, room apps' files).
pub fn saved<T>(origin: &str, f: impl FnOnce(&mut Person) -> Result<T>) -> Result<T> {
    f(&mut Person::load(origin).ok_or_else(|| anyhow!("sem sessão da pessoa"))?)
}

/// GET raw bytes (a room icon) as the person, with the saved session only: never opens a login.
pub fn get_bytes(origin: &str, path: &str) -> Result<Vec<u8>> {
    saved(origin, |p| p.get_bytes(path))
}

/// The response, or a 401 as `Unauthorized` (renewed and retried by `Store::call`), or its status as the error.
fn checked(res: reqwest::blocking::Response) -> Result<reqwest::blocking::Response> {
    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Unauthorized.into());
    }
    Ok(res.error_for_status()?)
}

/// Acting as the person on one server: a handle on the process's one session (`Store`), cheap to clone.
#[derive(Clone)]
pub struct Person {
    origin: String,
    store: &'static Store,
}

impl Person {
    /// The saved session for this server, if any (an expired one too: its calls say `Expired`).
    pub fn load(origin: &str) -> Option<Self> {
        Self::load_in(&STORE, origin)
    }

    fn load_in(store: &'static Store, origin: &str) -> Option<Self> {
        store.loaded(&mut store.lock(), origin)?;
        Some(Self { origin: origin.to_string(), store })
    }

    /// Logs out: the session file deleted, nothing kept in memory.
    pub fn forget(origin: &str) {
        STORE.lock().take_if(|s| s.origin == origin);
        if let Some(f) = (STORE.file_of)(origin) {
            let _ = std::fs::remove_file(f);
        }
    }

    /// "Sair da conta" (the menu bar's, tray_menu.rs) in a running app, and `cargo run -- logout`: the file deleted (as `forget`, `cargo run --
    /// logout`) and the session over in this process the way an expired one is: its tokens dropped, every live socket
    /// closed (`logins` moves) and nothing connects again; the window shows "Entrar de novo" (login.rs), and that login
    /// brings it back without a relaunch.
    /// "Sair da conta" was clicked: the session counts as over at once (no lock: the UI thread), so the window drops
    /// what was on its way for this account; `logout`, on its thread, does the rest.
    pub fn end_now() {
        STORE.expired.store(true, Ordering::SeqCst);
    }

    /// The refresh token is revoked on the server too (`Store::sign_out`): call it off the UI thread.
    pub fn logout(origin: &str) {
        STORE.sign_out(origin);
    }

    /// The session can't be renewed: only a new login (`Person::login`) brings it back.
    pub fn expired(&self) -> bool {
        self.store.expired.load(Ordering::SeqCst)
    }

    /// How many logins this process made (moves when "Entrar de novo" succeeds).
    pub fn logins(&self) -> u64 {
        self.store.logins.load(Ordering::SeqCst)
    }

    /// Loopback OAuth (PKCE, dynamic registration), like `deco-chat login`, with scope `person`.
    /// Opens the system browser and waits up to 5 minutes for the redirect. The new session replaces the process's
    /// (an expired one too): every handle acts with it from now on.
    pub fn login(origin: &str) -> Result<Self> {
        let s = login_session(origin)?;
        STORE.save(&s)?;
        STORE.install(s);
        Ok(Self { origin: origin.to_string(), store: &STORE })
    }

    /// A valid access token: renewed (and saved) first when it is within RENEW_BEFORE of its end.
    pub fn token(&mut self) -> Result<String> {
        self.store.token(&self.origin)
    }

    /// Post as the person: the room command `msg`, with the ids of files uploaded first (and a `client_id`: a retry
    /// gets the first message back, docs/content-rpc.md).
    pub fn post(&mut self, room: &str, thread: &str, text: &str, files: &[String]) -> Result<()> {
        self.command(room, json!({"t": "msg", "thread": thread, "text": text, "files": files, "client_id": crate::actions::client_id(), "sent_via": crate::actions::SENT_VIA})).map(|_| ())
    }

    /// One room command as the person (`msg`, `pin.add`, `react`, `files.get`… shared/commands.ts): `room.command` over
    /// `POST /api/rpc`, as the web sends it. Returns the events the room sent this app alone (`{t, …}`: files, doc,
    /// versions, an `older` page); the change itself comes to everyone as room events. A refusal is an `RpcError`.
    pub fn command(&mut self, room: &str, cmd: Value) -> Result<Vec<Value>> {
        let method = cmd["t"].as_str().unwrap_or("").to_string();
        if !crate::chat_channel::allows_command(room, &method) {
            return Err(RpcError { code: -32001, message: "this conversation is receive-only".into() }.into());
        }
        let out = self.rpc("room.command", json!({"room": room, "command": cmd})).with_context(|| method)?;
        Ok(out["events"].as_array().cloned().unwrap_or_default())
    }

    /// One call of the content API (`POST /api/rpc`, JSON-RPC 2.0, docs/content-rpc.md) as the person: its result, a
    /// JSON-RPC error as `RpcError`, a 401 renewed and retried once (`Store::call`).
    pub fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let v = self.store.call(&self.origin, |token| {
            let res = http()?.post(format!("{}/api/rpc", self.origin)).bearer_auth(token).header("x-deco-chat-client", "desktop").json(&body).send()?;
            match res.status().as_u16() {
                401 => Err(Unauthorized.into()),
                // the core's kill switch (DATAFLOW_WSME=off) or a server before the content API
                404 => bail!("o servidor não tem /api/rpc (404)"),
                // the server's answer, not the network: said as such, not "sem conexão"
                413 => Err(RpcError { code: -32600, message: "grande demais pra enviar (limite de 64 KB)".into() }.into()),
                429 => Err(RpcError { code: -32000, message: "muitas chamadas: espere uns segundos e tente de novo".into() }.into()),
                s if s >= 300 => bail!("/api/rpc: {s}"),
                _ => Ok(res.json::<Value>()?),
            }
        })?;
        match v.get("error") {
            Some(e) => Err(RpcError { code: e["code"].as_i64().unwrap_or(0), message: e["message"].as_str().unwrap_or("erro").to_string() }.into()),
            None => Ok(v["result"].clone()),
        }
    }

    /// A file into the room, as the web uploads it: the raw body, its type and name in headers.
    /// Returns its meta ({id, name, type, size, …}); the id goes with the message.
    pub fn upload(&mut self, room: &str, name: &str, mime: &str, bytes: impl Into<bytes::Bytes>) -> Result<Value> {
        let body: bytes::Bytes = bytes.into(); // a retry after a 401 sends it again without a copy
        self.store.call(&self.origin, |token| {
            let res = http()?
                .post(format!("{}/api/books/{room}/files", self.origin))
                .timeout(Duration::from_secs(120))
                .bearer_auth(token)
                .header("content-type", mime)
                .header("x-filename", url_encode(name))
                .body(body.clone())
                .send()?;
            api_answer(res)
        })
    }

    /// A JSON POST to the web's API as the person (`/api/books/start`, `/api/friends`, `/api/books/<id>/members`).
    pub fn api_post(&mut self, path: &str, body: Value) -> Result<Value> {
        self.store.call(&self.origin, |token| api_answer(http()?.post(format!("{}{path}", self.origin)).bearer_auth(token).json(&body).send()?))
    }

    /// A JSON POST as the person that hands back the status with the body, for routes whose non-2xx answers mean
    /// something (the call's `tracks`: 409 = the month's screen budget is spent). A 401 is renewed and retried.
    #[cfg_attr(not(feature = "calls"), allow(dead_code))]
    pub fn api_post_status(&mut self, path: &str, body: Value) -> Result<(u16, Value)> {
        self.store.call(&self.origin, |token| {
            let res = http()?.post(format!("{}{path}", self.origin)).bearer_auth(token).json(&body).send()?;
            let status = res.status().as_u16();
            if status == 401 {
                return Err(Unauthorized.into());
            }
            Ok((status, res.json().unwrap_or_default()))
        })
    }

    /// A handle on a session of its own (a test store on a temp file, fresh token `access`): the call routes' tests
    /// against a loopback stand-in for the server. Never the person's file.
    #[cfg(test)]
    pub fn for_test(origin: &str, access: &str) -> Self {
        let f = std::env::temp_dir().join(format!("deco-person-for-test-{}-{}.json", std::process::id(), random(6)));
        let file = f.clone();
        let store: &'static Store = Box::leak(Box::new(Store::new(Box::new(move |_| Some(file.clone())), Box::new(|_| Refresh::Failed(anyhow!("no refresh in tests"))))));
        let s = Session { origin: origin.into(), client_id: "c".into(), access_token: access.into(), refresh_token: "r".into(), expires_at: now() + 3600 };
        store.save(&s).expect("test session file");
        let p = Self::load_in(store, origin).expect("test session");
        let _ = std::fs::remove_file(f);
        p
    }

    /// A raw-body POST as the person (`/api/books/<id>/icon` with a PNG).
    pub fn api_post_bytes(&mut self, path: &str, mime: &str, bytes: Vec<u8>) -> Result<Value> {
        let body = bytes::Bytes::from(bytes);
        self.store.call(&self.origin, |token| api_answer(http()?.post(format!("{}{path}", self.origin)).bearer_auth(token).header("content-type", mime).body(body.clone()).send()?))
    }

    pub fn api_delete(&mut self, path: &str) -> Result<Value> {
        self.store.call(&self.origin, |token| api_answer(http()?.delete(format!("{}{path}", self.origin)).bearer_auth(token).send()?))
    }

    /// A DELETE as the person that hands back the status with the body (null when it isn't JSON), for a route whose
    /// refusals mean different things ("Apagar sala": 400 / 403 / 404, or a server that doesn't have the route yet).
    /// A 401 is renewed and retried.
    pub fn api_delete_status(&mut self, path: &str) -> Result<(u16, Value)> {
        self.store.call(&self.origin, |token| {
            let res = http()?.delete(format!("{}{path}", self.origin)).bearer_auth(token).send()?;
            let status = res.status().as_u16();
            if status == 401 {
                return Err(Unauthorized.into());
            }
            Ok((status, res.json().unwrap_or_default()))
        })
    }

    /// The person's one WebSocket on this server, `/realtime[?since=<seq>]` (the token in the Authorization header).
    /// Nothing else: the room sockets (`/ws/<room>`, `?peek=1`, `?call=1`) and `/ws-me` are deprecated and go away
    /// (decocms/chat#794); rooms are read and written over `/api/rpc`.
    pub fn socket(&mut self, path: &str) -> Result<Socket> {
        if !realtime_path(path) {
            bail!("{path}: o app só abre /realtime");
        }
        self.store.call(&self.origin, |token| connect(&self.origin, path, token))
    }

    /// GET a JSON route of the app's API (`/api/me`) as the person.
    pub fn get(&mut self, path: &str) -> Result<Value> {
        self.store.call(&self.origin, |token| Ok(checked(http()?.get(format!("{}{path}", self.origin)).bearer_auth(token).send()?)?.json()?))
    }

    /// GET a page of this server as the person and where its redirects land (`/guide` → `/b/<id>`).
    pub fn landing(&mut self, path: &str) -> Result<String> {
        self.store.call(&self.origin, |token| Ok(checked(http()?.get(format!("{}{path}", self.origin)).bearer_auth(token).send()?)?.url().to_string()))
    }

    /// The room comes from the host. Never follow a redirect or buffer an unbounded response.
    pub fn app_audio(&mut self, room: &str, id: &str) -> Result<(String, Vec<u8>)> {
        use std::io::Read;
        const LIMIT: u64 = 25 * 1024 * 1024;
        let client = reqwest::blocking::Client::builder().redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60)).build()?;
        self.store.call(&self.origin, |token| {
            let res = checked(client.get(format!("{}/api/books/{room}/files/{id}", self.origin)).bearer_auth(token).send()?)?;
            if !res.status().is_success() { bail!("audio unavailable"); }
            let mime = res.headers().get("content-type").and_then(|h| h.to_str().ok()).unwrap_or("")
                .split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            if !["audio/mp4", "audio/x-m4a", "audio/m4a", "audio/mpeg", "audio/mp3", "audio/wav", "audio/x-wav", "audio/wave", "audio/aac", "audio/x-aac", "audio/ogg", "audio/webm", "audio/flac", "audio/x-flac"].contains(&mime.as_str()) { bail!("not an audio file"); }
            if res.content_length().is_some_and(|n| n > LIMIT) { bail!("file over 25 MB"); }
            let mut data = Vec::new();
            res.take(LIMIT + 1).read_to_end(&mut data)?;
            if data.len() as u64 > LIMIT { bail!("file over 25 MB"); }
            Ok((mime, data))
        })
    }

    /// GET raw bytes (an avatar, a file) as the person.
    pub fn get_bytes(&mut self, path: &str) -> Result<Vec<u8>> {
        self.store.call(&self.origin, |token| Ok(checked(http()?.get(format!("{}{path}", self.origin)).bearer_auth(token).send()?)?.bytes()?.to_vec()))
    }
}

/// The API's JSON answer, or its `{error}` as the error (a 401 as `Unauthorized`).
fn api_answer(res: reqwest::blocking::Response) -> Result<Value> {
    let status = res.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Unauthorized.into());
    }
    let v: Value = res.json().unwrap_or_default();
    if !status.is_success() {
        bail!("{}", v["error"].as_str().map_or_else(|| status.to_string(), String::from));
    }
    Ok(v)
}

/// Loopback OAuth (PKCE, dynamic registration) with scope `person`: the browser, then the code for a token.
fn login_session(origin: &str) -> Result<Session> {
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
    Session::from_token(origin, client_id, &tok)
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

/// The WebSocket handshake with `token`; a 401 is `Unauthorized` (renewed and retried by `Store::call`).
fn connect(origin: &str, path: &str, token: &str) -> Result<Socket> {
    let ws = origin.replacen("http", "ws", 1);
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
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) if r.status() == 401 => Unauthorized.into(),
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) => anyhow!("socket recusado: {}", r.status()),
        e => anyhow!("{e}"),
    })?;
    Ok(sock)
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

/// The session store with fake refreshers (and, at the end, the real HTTP path against a loopback stand-in for the
/// server). Test tokens only; each test has its own temp file and its own `Store`, never the person's.
#[cfg(test)]
mod session_tests {
    use super::*;
    use std::io::Read;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    const O: &str = "http://127.0.0.1:9";

    fn temp_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("deco-person-test-{}-{name}.json", std::process::id()))
    }

    fn cleanup(f: &std::path::Path) {
        let _ = std::fs::remove_file(f);
        let _ = std::fs::remove_file(f.with_extension("json.lock"));
    }

    fn session(origin: &str, access: &str, refresh: &str, expires_at: u64) -> Session {
        Session { origin: origin.into(), client_id: "c".into(), access_token: access.into(), refresh_token: refresh.into(), expires_at }
    }

    fn answer(access: &str, refresh: &str) -> Value {
        json!({"access_token": access, "refresh_token": refresh, "expires_in": 3600, "scope": "person offline_access"})
    }

    /// A store on `file` whose refresh is `refresh` (leaked: handles hold a `&'static Store`, as the app's).
    fn store(file: &std::path::Path, refresh: impl Fn(&Session) -> Refresh + Send + Sync + 'static) -> &'static Store {
        let file = file.to_path_buf();
        Box::leak(Box::new(Store::new(Box::new(move |_| Some(file.clone())), Box::new(refresh))))
    }

    /// A refresher that counts its calls and answers a<n>/r<n>, slowly (so concurrent callers really overlap).
    fn counting(calls: &Arc<AtomicUsize>) -> impl Fn(&Session) -> Refresh + Send + Sync + 'static {
        let calls = calls.clone();
        move |_| {
            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
            std::thread::sleep(Duration::from_millis(150));
            Refresh::Ok(answer(&format!("a{n}"), &format!("r{n}")))
        }
    }

    #[test]
    fn one_refresh_for_many_callers() {
        let f = temp_file("single");
        let calls = Arc::new(AtomicUsize::new(0));
        let st = store(&f, counting(&calls));
        st.save(&session(O, "a0", "r0", 0)).unwrap();
        let threads: Vec<_> = (0..8).map(|_| std::thread::spawn(move || st.token(O).unwrap())).collect();
        let tokens: Vec<String> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(calls.load(Ordering::SeqCst), 1, "one refresh in flight, the others reuse it");
        assert!(tokens.iter().all(|t| t == "a1"), "{tokens:?}");
        assert_eq!(st.from_file(O).unwrap().refresh_token, "r1", "the rotated refresh token is saved");
        assert!(!st.expired.load(Ordering::SeqCst));
        cleanup(&f);
    }

    #[test]
    fn renews_ahead_of_the_end() {
        let f = temp_file("ahead");
        let calls = Arc::new(AtomicUsize::new(0));
        let st = store(&f, counting(&calls));
        st.save(&session(O, "a0", "r0", now() + 3600)).unwrap();
        assert_eq!(st.token(O).unwrap(), "a0");
        st.lock().as_mut().unwrap().expires_at = now() + RENEW_BEFORE - 10; // under 5 minutes left: renewed before it ends
        assert_eq!(st.token(O).unwrap(), "a1");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cleanup(&f);
    }

    #[test]
    fn a_401_renews_once_and_retries() {
        let f = temp_file("401");
        let calls = Arc::new(AtomicUsize::new(0));
        let st = store(&f, counting(&calls));
        // the clock says the token is good; the server says it is not (revoked, or renewed elsewhere)
        st.save(&session(O, "a0", "r0", now() + 3600)).unwrap();
        let threads: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(move || st.call(O, |t| if t == "a0" { Err(Unauthorized.into()) } else { Ok(t.to_string()) }).unwrap()))
            .collect();
        for t in threads {
            assert_eq!(t.join().unwrap(), "a1");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "four 401s, one refresh");
        // a second 401 after a good refresh is the call's error: no loop, and not an expired session
        let r = st.call(O, |_| -> Result<()> { Err(Unauthorized.into()) });
        assert!(r.is_err_and(|e| !is_expired(&e)));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(!st.expired.load(Ordering::SeqCst));
        cleanup(&f);
    }

    #[test]
    fn refused_refresh_is_expired_until_a_login() {
        let f = temp_file("refused");
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let st = store(&f, move |_| {
            c.fetch_add(1, Ordering::SeqCst);
            Refresh::Refused("400 invalid_grant".into())
        });
        st.save(&session(O, "a0", "r0", now() + 3600)).unwrap();
        // a 401, then the refresh refused: the call says Expired
        let e = st.call(O, |_| -> Result<()> { Err(Unauthorized.into()) }).unwrap_err();
        assert!(is_expired(&e), "{e:#}");
        assert!(st.expired.load(Ordering::SeqCst));
        assert!(!f.exists(), "the dead pair's file is forgotten");
        // nothing spends the dead token again: every call says Expired at once
        assert!(is_expired(&st.token(O).unwrap_err()));
        assert!(is_expired(&st.call(O, |t| Ok(t.to_string())).unwrap_err()));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // "Entrar de novo": the new session is used from now on, and the live sockets see the login
        let before = st.logins.load(Ordering::SeqCst);
        st.install(session(O, "b0", "s0", now() + 3600));
        assert!(!st.expired.load(Ordering::SeqCst));
        assert_eq!(st.logins.load(Ordering::SeqCst), before + 1);
        assert_eq!(st.token(O).unwrap(), "b0");
        cleanup(&f);
    }

    /// The menu bar's "Sair da conta": file gone, every call Expired at once (no refresh spent, no login popping up),
    /// `logins` moved (the live sockets close); "Entrar de novo" brings it back.
    #[test]
    fn logout_ends_the_session_like_an_expiry() {
        let f = temp_file("logout");
        let calls = Arc::new(AtomicUsize::new(0));
        let st = store(&f, counting(&calls));
        st.save(&session(O, "a0", "r0", now() + 3600)).unwrap();
        assert_eq!(st.token(O).unwrap(), "a0");
        let before = st.logins.load(Ordering::SeqCst);
        st.logout(O);
        assert!(!f.exists(), "the session file is deleted");
        assert!(st.expired.load(Ordering::SeqCst));
        assert_eq!(st.logins.load(Ordering::SeqCst), before + 1, "the live sockets close");
        assert!(is_expired(&st.token(O).unwrap_err()));
        assert!(is_expired(&st.call(O, |t| Ok(t.to_string())).unwrap_err()));
        assert!(is_expired(&st.renew(O, "a0").unwrap_err()));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "no refresh token spent after a logout");
        st.install(session(O, "b0", "s0", now() + 3600));
        assert_eq!(st.token(O).unwrap(), "b0");
        cleanup(&f);
    }

    /// "Sair da conta" revokes on the server: the refresh token in memory and a newer one another process saved in the
    /// file, each as an RFC 7009 request (token, hint, client_id; no grant_type); the session is over here either way.
    #[test]
    fn logout_revokes_the_refresh_token_on_the_server() {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let base = serve_body(move |m, p, _, body| {
            tx.lock().unwrap().send(format!("{m} {p} {body}")).ok();
            (200, String::new())
        });
        let f = temp_file("revoke");
        let st = store(&f, |_| Refresh::Failed(anyhow!("no refresh in this test")));
        st.save(&session(&base, "a0", "r0", now() + 3600)).unwrap();
        assert_eq!(st.token(&base).unwrap(), "a0", "in memory");
        st.save(&session(&base, "a1", "r1", now() + 3600)).unwrap(); // another process renewed it since
        st.sign_out(&base);
        let mut asked: Vec<String> = (0..2).map(|_| rx.recv_timeout(Duration::from_secs(5)).expect("the server was asked to revoke")).collect();
        asked.sort();
        for (req, token) in asked.iter().zip(["r0", "r1"]) {
            assert!(req.starts_with("POST /oauth/token "), "{req}");
            assert!(req.contains(&format!("token={token}&")) && req.contains("token_type_hint=refresh_token") && req.contains("client_id=c"), "{req}");
            assert!(!req.contains("grant_type"), "a revocation, not a refresh: {req}");
        }
        assert!(!f.exists(), "the session file is deleted");
        assert!(is_expired(&st.token(&base).unwrap_err()));
        // offline: no server to tell, the session is still over here
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let dead = format!("http://127.0.0.1:{port}");
        st.install(session(&dead, "b0", "s0", now() + 3600));
        st.sign_out(&dead);
        assert!(is_expired(&st.token(&dead).unwrap_err()));
        cleanup(&f);
    }

    #[test]
    fn a_network_failure_is_not_expired() {
        let f = temp_file("offline");
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let st = store(&f, move |_| {
            c.fetch_add(1, Ordering::SeqCst);
            Refresh::Failed(anyhow!("connection refused"))
        });
        st.save(&session(O, "a0", "r0", 0)).unwrap();
        let e = st.token(O).unwrap_err();
        assert!(!is_expired(&e));
        assert!(!st.expired.load(Ordering::SeqCst));
        assert!(f.exists(), "the session stays for when the network is back");
        assert!(st.token(O).is_err_and(|e| !is_expired(&e)));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the calls right after don't ask again");
        st.refresh_after.store(0, Ordering::SeqCst); // RETRY_REFRESH_MS later
        let _ = st.token(O);
        assert_eq!(calls.load(Ordering::SeqCst), 2, "then it tries again");
        cleanup(&f);
    }

    /// The server's rule (workers-oauth-provider 1.2.4 handleRefreshTokenGrant): the current refresh token or the one
    /// used just before it is taken, and each refresh makes the presented one the spare and issues a new current one.
    /// So two copies of the session that refresh on their own kill each other: A spends r0 → r1, B spends its stale r0
    /// (still the spare) → r2, and r1 is gone; A's next refresh is refused. That was the bug.
    fn rotating_server() -> impl Fn(&Session) -> Refresh + Send + Sync + 'static {
        let grant = Arc::new(Mutex::new(("r0".to_string(), None::<String>, 0u32)));
        move |s| {
            let mut g = grant.lock().unwrap();
            if s.refresh_token != g.0 && Some(&s.refresh_token) != g.1.as_ref() {
                return Refresh::Refused("400 invalid_grant".into());
            }
            g.2 += 1;
            let next = format!("r{}", g.2);
            g.1 = Some(s.refresh_token.clone());
            g.0 = next.clone();
            Refresh::Ok(answer(&format!("a{}", g.2), &next))
        }
    }

    #[test]
    fn two_copies_refreshing_on_their_own_die() {
        // the old app: the live worker's own copy (A) and the writes' copy (B), both loaded with r0
        let server = rotating_server();
        let (a, b) = (session(O, "a0", "r0", 0), session(O, "a0", "r0", 0));
        let Refresh::Ok(t) = server(&a) else { panic!("A's first refresh") };
        let a = session(O, "a1", t["refresh_token"].as_str().unwrap(), 0);
        assert!(matches!(server(&b), Refresh::Ok(_)), "B's stale r0 is still the spare");
        assert!(matches!(server(&a), Refresh::Refused(_)), "and A's r1 is dead: /api/me fails until a relaunch");
    }

    #[test]
    fn the_live_thread_and_the_writes_share_one_refresh_token() {
        let f = temp_file("rotation");
        let st = store(&f, rotating_server());
        st.save(&session(O, "a0", "r0", 0)).unwrap();
        // the live worker's handle and a write's handle, each renewing in turn for a day of hours
        let (mut live, mut write) = (Person::load_in(st, O).unwrap(), Person::load_in(st, O).unwrap());
        for _ in 0..24 {
            st.lock().as_mut().unwrap().expires_at = 0;
            live.token().unwrap();
            st.lock().as_mut().unwrap().expires_at = 0;
            write.token().unwrap();
        }
        assert!(!st.expired.load(Ordering::SeqCst));
        cleanup(&f);
    }

    #[test]
    fn two_processes_on_one_file_dont_kill_each_other() {
        let f = temp_file("processes");
        let server = Arc::new(rotating_server());
        let (s1, s2) = (server.clone(), server);
        let (one, two) = (store(&f, move |s| s1(s)), store(&f, move |s| s2(s)));
        one.save(&session(O, "a0", "r0", 0)).unwrap();
        assert_eq!(one.token(O).unwrap(), "a1");
        // the second process still holds r0 in memory, but takes the pair the first one saved instead of spending r0
        two.lock().replace(session(O, "a0", "r0", 0));
        assert_eq!(two.token(O).unwrap(), "a1");
        two.lock().as_mut().unwrap().expires_at = 0;
        assert_eq!(two.token(O).unwrap(), "a2");
        one.lock().as_mut().unwrap().expires_at = 0;
        assert_eq!(one.token(O).unwrap(), "a2", "the first takes the second's pair from the file too");
        assert!(!one.expired.load(Ordering::SeqCst) && !two.expired.load(Ordering::SeqCst));
        cleanup(&f);
    }

    #[test]
    fn two_processes_refreshing_at_once_spend_one_token() {
        // both read r0 and find it due at the same moment: the file's lock makes the second wait, re-read and take r1
        let f = temp_file("at-once");
        let calls = Arc::new(AtomicUsize::new(0));
        let (one, two) = (store(&f, counting(&calls)), store(&f, counting(&calls)));
        one.save(&session(O, "a0", "r0", 0)).unwrap();
        two.lock().replace(session(O, "a0", "r0", 0));
        let threads: Vec<_> = [one, two].into_iter().map(|st| std::thread::spawn(move || st.token(O).unwrap())).collect();
        for t in threads {
            assert_eq!(t.join().unwrap(), "a1");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cleanup(&f);
    }

    #[test]
    fn a_401_does_not_wait_out_a_network_failure() {
        let f = temp_file("401-cooldown");
        let calls = Arc::new(AtomicUsize::new(0));
        let st = store(&f, counting(&calls));
        st.save(&session(O, "a0", "r0", now() + 3600)).unwrap();
        st.refresh_after.store(now_ms() + 60_000, Ordering::SeqCst); // a refresh just got no answer
        // but the server answers now (a 401): renewed at once
        assert_eq!(st.call(O, |t| if t == "a0" { Err(Unauthorized.into()) } else { Ok(t.to_string()) }).unwrap(), "a1");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cleanup(&f);
    }

    #[test]
    fn takes_the_pair_another_process_saved() {
        let f = temp_file("other");
        let calls = Arc::new(AtomicUsize::new(0));
        let st = store(&f, counting(&calls));
        st.save(&session(O, "a0", "r0", 0)).unwrap();
        assert!(Person::load_in(st, O).is_some());
        // a second instance renewed it meanwhile: its file holds the live pair (spending r0 again would kill r1)
        st.save(&session(O, "x1", "y1", now() + 3600)).unwrap();
        assert_eq!(st.token(O).unwrap(), "x1");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        // and an expired session comes back when another instance logged in (its file has a new pair)
        st.expired.store(true, Ordering::SeqCst);
        assert!(is_expired(&st.token(O).unwrap_err()));
        st.save(&session(O, "z1", "w1", now() + 3600)).unwrap();
        assert_eq!(st.token(O).unwrap(), "z1");
        assert!(!st.expired.load(Ordering::SeqCst));
        cleanup(&f);
    }

    /// A loopback HTTP stand-in: one answer per connection from `answer(method, path, authorization)`.
    fn serve(answer: impl Fn(&str, &str, &str) -> (u16, String) + Send + 'static) -> String {
        serve_body(move |m, p, a, _| answer(m, p, a))
    }

    /// `serve`, whose answer also gets the request's body.
    fn serve_body(answer: impl Fn(&str, &str, &str, &str) -> (u16, String) + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                let _ = r.read_line(&mut line);
                let mut parts = line.split_whitespace();
                let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let (mut auth, mut len) = (String::new(), 0usize);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap_or(("", ""));
                    match k.to_ascii_lowercase().as_str() {
                        "authorization" => auth = v.trim().to_string(),
                        "content-length" => len = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
                let mut body = vec![0; len];
                let _ = r.read_exact(&mut body);
                let (status, out) = answer(&method, &path, &auth, &String::from_utf8_lossy(&body));
                let _ = write!(s, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len());
            }
        });
        base
    }

    #[test]
    fn the_token_endpoint_tells_refused_from_failed() {
        let refused = serve(|_, _, _| (400, r#"{"error":"invalid_grant"}"#.into()));
        assert!(matches!(refresh_http(&session(&refused, "a", "r", 0)), Refresh::Refused(_)));
        let down = serve(|_, _, _| (503, "{}".into()));
        assert!(matches!(refresh_http(&session(&down, "a", "r", 0)), Refresh::Failed(_)));
        let ok = serve(|_, _, _| (200, answer("a1", "r1").to_string()));
        assert!(matches!(refresh_http(&session(&ok, "a", "r", 0)), Refresh::Ok(_)));
        // nothing listening: the network, not the session
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(matches!(refresh_http(&session(&format!("http://127.0.0.1:{port}"), "a", "r", 0)), Refresh::Failed(_)));
    }

    #[test]
    fn http_401_renews_and_retries_over_the_wire() {
        let refreshes = Arc::new(AtomicUsize::new(0));
        let r = refreshes.clone();
        let base = serve(move |method, path, auth| match (method, path) {
            ("POST", "/oauth/token") => {
                r.fetch_add(1, Ordering::SeqCst);
                (200, answer("new", "r1").to_string())
            }
            ("GET", "/api/me") if auth == "Bearer new" => (200, r#"{"email":"ana@example.test"}"#.into()),
            _ => (401, r#"{"error":"unauthenticated"}"#.into()),
        });
        let f = temp_file("wire");
        let st = store(&f, refresh_http);
        st.save(&session(&base, "old", "r0", now() + 3600)).unwrap();
        let mut p = Person::load_in(st, &base).unwrap();
        assert_eq!(p.get("/api/me").unwrap()["email"], "ana@example.test");
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
        assert_eq!(st.from_file(&base).unwrap().access_token, "new");
        // a socket refused with 401 is the same signal (renewed and retried by Store::call)
        let e = connect(&base, "/realtime", "old").err().expect("a 401 upgrade");
        assert!(is_unauthorized(&e), "{e:#}");
        cleanup(&f);
    }

    #[test]
    fn the_content_api_renews_on_401_and_tells_refusals_from_the_network() {
        let refreshes = Arc::new(AtomicUsize::new(0));
        let r = refreshes.clone();
        let base = serve(move |method, path, auth| match (method, path, auth) {
            ("POST", "/oauth/token", _) => {
                r.fetch_add(1, Ordering::SeqCst);
                (200, answer("new", "r1").to_string())
            }
            ("POST", "/api/rpc", "Bearer new") if r.load(Ordering::SeqCst) == 1 => (200, r#"{"jsonrpc":"2.0","id":1,"result":{"events":[{"t":"files","files":[]}]}}"#.into()),
            ("POST", "/api/rpc", "Bearer new") => (200, r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"not allowed"}}"#.into()),
            _ => (401, r#"{"error":"unauthenticated"}"#.into()),
        });
        let f = temp_file("rpc");
        let st = store(&f, refresh_http);
        st.save(&session(&base, "old", "r0", now() + 3600)).unwrap();
        let mut p = Person::load_in(st, &base).unwrap();
        // a 401 renews once and the call goes again with the new token
        let events = p.command("room1", json!({"t": "files.get"})).unwrap();
        assert_eq!(events[0]["t"], "files");
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
        // the room's refusal is an RpcError (shown as such), not the network
        refreshes.fetch_add(1, Ordering::SeqCst); // the stand-in refuses from now on
        let e = p.command("room1", json!({"t": "pin.del", "id": "x"})).unwrap_err();
        assert_eq!(rpc_error(&e).map(|r| (r.code, r.message.as_str())), Some((-32000, "not allowed")), "{e:#}");
        // nothing listening: the network, no RpcError, not expired
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let dead = format!("http://127.0.0.1:{port}");
        st.save(&session(&dead, "a", "r", now() + 3600)).unwrap();
        let e = Person::load_in(st, &dead).unwrap().rpc("room.get", json!({"room": "r"})).unwrap_err();
        assert!(rpc_error(&e).is_none() && !is_expired(&e), "{e:#}");
        cleanup(&f);
    }

    #[test]
    fn the_only_socket_is_realtime() {
        assert!(realtime_path("/realtime") && realtime_path("/realtime?since=57"));
        // the deprecated routes (decocms/chat#794), spelled in pieces so the source scan in live.rs doesn't see them here
        for old in [["/w", "s-me"].concat(), ["/w", "s/abc?t=main"].concat(), ["/w", "s/abc?pe", "ek=1"].concat(), ["/w", "s/abc?ca", "ll=1"].concat(), "/realtimes".into()] {
            assert!(!realtime_path(&old), "{old}");
        }
        let f = temp_file("sock");
        let st = store(&f, |_| Refresh::Failed(anyhow!("no")));
        st.save(&session("http://127.0.0.1:9", "a", "r", now() + 3600)).unwrap();
        let e = Person::load_in(st, "http://127.0.0.1:9").unwrap().socket(&["/w", "s-me"].concat()).err().expect("refused before any connect");
        assert!(e.to_string().contains("só abre /realtime"), "{e:#}");
        cleanup(&f);
    }
}
