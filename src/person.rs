//! Posting as the person (not as an agent): an OAuth token with scope `person`
//! (decocms/chat#656), from a loopback login in the system browser, kept in the
//! a 0600 file in Application Support (`DECO_PERSON_FILE=<path>` picks another: tests and the bench).
//! Posts and every room command go over `POST /api/rpc` (`room.command`), like the web app's; live reads too
//! (src/live.rs: `/realtime` and the content API, docs/realtime.md).
//! One session per process (`Store`): renewed before it runs out and after a 401, one refresh at a time; a refresh the
//! server refuses makes it `Expired` (the UI's "Entrar de novo"), a network failure leaves it as it is.
//! Every 401 goes through one gate (`Gate`, web/features/application/signedOut.ts `checkSession`, decocms/chat#1495):
//! one refresh at most every 30 s, and when the refreshed token is refused too, `/api/me` decides: only its 401 ends
//! the session. A single transient 401 or a network failure never does.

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

/// web/features/application/signedOut.ts `SESSION_CHECK_GAP_MS`: a 401 spends the refresh token, or reads `/api/me`,
/// at most once in this long; the 401s between them only fail their own call.
const SESSION_CHECK_GAP_MS: u64 = 30_000;

/// What a 401 does next (`Gate::on_401`).
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Spend the refresh token (none spent for a 401 in the last 30 s).
    Refresh,
    /// A refresh was just spent and a token is refused again: ask `/api/me` (web's `checkSession`).
    Check,
    /// Both were done in the last 30 s: this call fails alone; the session stays.
    Wait,
}

/// The 401 gate, pure (the clock is passed in): web's `checkSession` throttle, plus the native refresh before it.
#[derive(Default)]
struct Gate {
    /// The last refresh a 401 spent (unix ms).
    refreshed_at: Option<u64>,
    /// The last `/api/me` check (unix ms).
    checked_at: Option<u64>,
}

impl Gate {
    fn on_401(&mut self, now: u64) -> Step {
        if self.refreshed_at.is_none_or(|t| now >= t + SESSION_CHECK_GAP_MS) {
            self.refreshed_at = Some(now);
            return Step::Refresh;
        }
        self.check(now)
    }

    /// A refreshed token was refused too (or the socket closed with 4401): `/api/me`, unless it was read just now.
    fn check(&mut self, now: u64) -> Step {
        if self.checked_at.is_none_or(|t| now >= t + SESSION_CHECK_GAP_MS) {
            self.checked_at = Some(now);
            return Step::Check;
        }
        Step::Wait
    }
}

/// What `/api/me` said to a token.
#[derive(Debug, PartialEq, Eq)]
enum Me {
    /// 401: the session is over (web's `denySession`).
    Ended,
    /// Anything else (an answer, a 5xx, no network): the session stays.
    Unknown,
}

fn me_http(origin: &str, token: &str) -> Me {
    match http().and_then(|h| Ok(h.get(format!("{origin}/api/me")).bearer_auth(token).timeout(Duration::from_secs(15)).send()?)) {
        Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED => Me::Ended,
        _ => Me::Unknown,
    }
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
        f.write_str(crate::i18n::tr("Sua sessão terminou. Entre de novo."))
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

/// The 429 of `/api/rpc` as an `RpcError` message: a code for the log and snackbar.rs `reason` (the snackbar says
/// "Muitas tentativas. Aguarde um pouco."), never shown as it is.
pub const RATE_LIMITED: &str = "rate limited (429)";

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

/// A connection's server wants this person to sign in there first: a 401 whose body says `sign_in: true` (shared
/// ConnectionError, web apps/api.ts `AppsFailure.signIn`). Not the session's 401: nothing is refreshed or checked, and
/// the app shows "Entre pra abrir este app" (main.rs app_pane), never "Sua sessão expirou".
#[derive(Debug)]
pub struct SignIn(pub String);

impl std::fmt::Display for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SignIn {}

/// The app's server asks this person to sign in (`SignIn`), wherever in the error's chain.
pub fn is_sign_in(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<SignIn>())
}

/// A 401's body read: the app's server asking for its own sign-in (`sign_in: true`), else the session's token refused
/// (`Unauthorized`: renewed and retried by `Store::call`). web `AppsFailure.sessionDenied` vs `signIn`.
fn refused_401(body: &Value) -> anyhow::Error {
    if body["sign_in"] == true {
        SignIn(body["error"].as_str().unwrap_or("sign in").to_string()).into()
    } else {
        Unauthorized.into()
    }
}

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
type MeCheck = Box<dyn Fn(&str, &str) -> Me + Send + Sync>;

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
    /// Every 401 passes here (`Gate`): one refresh, then `/api/me`, each at most once in 30 s.
    gate: Mutex<Gate>,
    me: MeCheck,
}

static STORE: LazyLock<Store> = LazyLock::new(|| Store::new(Box::new(Session::file), Box::new(refresh_http), Box::new(me_http)));

/// The person's session can't be renewed: the UI shows "Entrar de novo" (reads keep the cache).
pub fn expired() -> bool {
    STORE.expired.load(Ordering::SeqCst)
}

impl Store {
    fn new(file_of: FileOf, refresh: Refresher, me: MeCheck) -> Self {
        Self {
            slot: Mutex::new(None),
            expired: AtomicBool::new(false),
            logins: AtomicU64::new(0),
            refresh_after: AtomicU64::new(0),
            file_of,
            refresh,
            gate: Mutex::new(Gate::default()),
            me,
        }
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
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
    /// waited take the token the first one got. A 401 within 30 s of the last refresh one spent asks `/api/me` instead
    /// (`Gate`): its 401 ends the session, anything else fails this call alone (`Unauthorized`).
    fn renew(&self, origin: &str, used: &str) -> Result<String> {
        let mut g = self.lock();
        let Some(s) = self.loaded(&mut g, origin) else { bail!("sem sessão da pessoa") };
        if self.expired.load(Ordering::SeqCst) {
            return Err(Expired.into());
        }
        if s.access_token != used {
            return Ok(s.access_token.clone());
        }
        let step = self.gate().on_401(now_ms());
        if step != Step::Refresh {
            drop(g);
            if step == Step::Check {
                self.ask_me(origin, used)?;
            }
            return Err(Unauthorized.into());
        }
        s.expires_at = 0; // the server says it is over, whatever the clock says
        self.refresh_after.store(0, Ordering::SeqCst); // and it answered: no reason to wait out a network failure
        self.renew_locked(s)
    }

    /// `used` was refused again right after a refresh (or the socket closed with 4401): `/api/me` decides, at most
    /// once in 30 s (web's `checkSession`).
    fn confirm(&self, origin: &str, used: &str) -> Result<()> {
        if self.gate().check(now_ms()) != Step::Check {
            return Ok(());
        }
        self.ask_me(origin, used)
    }

    /// `/api/me` with `used` (the gate said `Check`): only its 401 ends the session (the existing `Expired` path, the
    /// UI's "Sua sessão expirou" + "Entrar de novo"); its 200, a 5xx or no network change nothing.
    fn ask_me(&self, origin: &str, used: &str) -> Result<()> {
        if (self.me)(origin, used) != Me::Ended {
            return Ok(());
        }
        let mut g = self.lock();
        let Some(s) = self.loaded(&mut g, origin) else { return Ok(()) };
        // a refresh or a login since the check: that token wasn't asked about
        if s.access_token != used || self.expired.load(Ordering::SeqCst) {
            return Ok(());
        }
        eprintln!("person: /api/me answered 401 to a refreshed token: the session ended");
        self.expire(s);
        Err(Expired.into())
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
    /// Refused again, `/api/me` decides whether the session is over (`confirm`).
    fn call<T>(&self, origin: &str, mut f: impl FnMut(&str) -> Result<T>) -> Result<T> {
        let used = self.token(origin)?;
        match f(&used) {
            Err(e) if is_unauthorized(&e) => {
                let fresh = self.renew(origin, &used)?;
                match f(&fresh) {
                    Err(e) if is_unauthorized(&e) => {
                        self.confirm(origin, &fresh)?;
                        Err(e)
                    }
                    r => r,
                }
            }
            r => r,
        }
    }

    /// The server closed `/realtime` with 4401 (shared/sessionEnd.ts `SESSION_ENDED`): a 401 to the token in use.
    fn session_ended(&self, origin: &str) {
        let Ok(used) = self.token(origin) else { return };
        match self.renew(origin, &used) {
            Err(e) if is_expired(&e) => {}
            Err(e) if !is_unauthorized(&e) => eprintln!("person: after a 4401: {e:#}"),
            _ => {}
        }
    }
}

/// Runs `f` as the person for `origin`: the saved session, else (never logged in) a login in the browser (blocks, up
/// to 5 min). An expired session is an `Expired` error, not a login: the UI's "Entrar de novo" asks for that.
pub fn with<T>(origin: &str, f: impl FnOnce(&mut Person) -> Result<T>) -> Result<T> {
    let mut p = match Person::load(origin) {
        Some(p) => p,
        None => Person::login(origin, login_begin())?,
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
        return Err(refused_401(&res.json().unwrap_or_default()));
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

    /// `/realtime` closed with 4401: the 401 gate runs (a refresh, then `/api/me`); blocks on the network, so off
    /// the live loop.
    pub fn session_ended(&self) {
        self.store.session_ended(&self.origin);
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
    /// (an expired one too): every handle acts with it from now on. `attempt` is `login_begin`'s number: once the
    /// app cancels it or starts another, it ends with `Superseded` and installs nothing.
    pub fn login(origin: &str, attempt: u64) -> Result<Self> {
        let s = login_session(origin, attempt)?;
        // held until it is installed: a "Cancelar" now either comes first (nothing installed) or after (signed in)
        let a = ATTEMPT.lock().unwrap_or_else(|e| e.into_inner());
        if a.n != attempt {
            return Err(Superseded.into());
        }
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
        self.command_revision(room, cmd).map(|(events, _)| events)
    }

    /// `command`, with the `dismiss_revision` a `thread.dismiss` answers (shared/commands.ts; None for the others).
    pub fn command_revision(&mut self, room: &str, cmd: Value) -> Result<(Vec<Value>, Option<i64>)> {
        let method = cmd["t"].as_str().unwrap_or("").to_string();
        if !crate::chat_channel::allows_command(room, &method) {
            return Err(RpcError { code: -32001, message: "this conversation is receive-only".into() }.into());
        }
        let out = self.rpc("room.command", json!({"room": room, "command": cmd})).with_context(|| method)?;
        Ok((out["events"].as_array().cloned().unwrap_or_default(), out["dismiss_revision"].as_i64()))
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
                429 => Err(RpcError { code: -32000, message: RATE_LIMITED.into() }.into()),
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

    /// A file for a route that takes one outside a room (`/api/feedback/files`), as `upload` sends it: the status with
    /// the body (413: too big). A 401 is renewed and retried.
    pub fn api_upload_status(&mut self, path: &str, name: &str, mime: &str, bytes: impl Into<bytes::Bytes>) -> Result<(u16, Value)> {
        let body: bytes::Bytes = bytes.into();
        self.store.call(&self.origin, |token| {
            let res = http()?
                .post(format!("{}{path}", self.origin))
                .timeout(Duration::from_secs(120))
                .bearer_auth(token)
                .header("content-type", mime)
                .header("x-filename", url_encode(name))
                .body(body.clone())
                .send()?;
            let status = res.status().as_u16();
            if status == 401 {
                return Err(Unauthorized.into());
            }
            Ok((status, res.json().unwrap_or_default()))
        })
    }

    /// A JSON POST to the web's API as the person (`/api/books/start`, `/api/friends`, `/api/books/<id>/members`).
    pub fn api_post(&mut self, path: &str, body: Value) -> Result<Value> {
        self.store.call(&self.origin, |token| api_answer(http()?.post(format!("{}{path}", self.origin)).bearer_auth(token).json(&body).send()?))
    }

    /// A JSON PATCH to the web's API as the person (rename one of your agents: `/api/books/<id>/room-agents/<aid>`).
    pub fn api_patch(&mut self, path: &str, body: Value) -> Result<Value> {
        self.store.call(&self.origin, |token| api_answer(http()?.patch(format!("{}{path}", self.origin)).bearer_auth(token).json(&body).send()?))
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

    /// A raw-body POST as the person (`/api/books/<id>/icon` with a PNG).
    pub fn api_post_bytes(&mut self, path: &str, mime: &str, bytes: Vec<u8>) -> Result<Value> {
        let body = bytes::Bytes::from(bytes);
        self.store.call(&self.origin, |token| api_answer(http()?.post(format!("{}{path}", self.origin)).bearer_auth(token).header("content-type", mime).body(body.clone()).send()?))
    }

    /// A room's icon as the person (`/api/books/<id>/icon`, a PNG), with its room colour in `x-icon-tint` for the server to
    /// keep (room_tint.rs; a server without it ignores the header).
    pub fn api_post_icon(&mut self, room: &str, png: Vec<u8>) -> Result<Value> {
        let tint = crate::room_tint::of_bytes(&png);
        let body = bytes::Bytes::from(png);
        self.store.call(&self.origin, |token| {
            let mut req = http()?.post(format!("{}/api/books/{room}/icon", self.origin)).bearer_auth(token).header("content-type", "image/png");
            if let Some(t) = tint {
                req = req.header("x-icon-tint", t);
            }
            api_answer(req.body(body.clone()).send()?)
        })
    }

    /// A PUT of raw bytes as the person (an agent's picture: `room-agents/<id>/avatar`).
    pub fn api_put_bytes(&mut self, path: &str, mime: &str, bytes: Vec<u8>) -> Result<Value> {
        let body = bytes::Bytes::from(bytes);
        self.store.call(&self.origin, |token| api_answer(http()?.put(format!("{}{path}", self.origin)).bearer_auth(token).header("content-type", mime).body(body.clone()).send()?))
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
    let v: Value = res.json().unwrap_or_default();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(refused_401(&v));
    }
    if !status.is_success() {
        bail!("{}", v["error"].as_str().map_or_else(|| status.to_string(), String::from));
    }
    Ok(v)
}

/// How long the browser login waits for its redirect (from the last time the browser was opened).
const LOGIN_WAIT: Duration = Duration::from_secs(300);

/// The browser login in progress (one at a time): its number (moves on cancel and on a new one), its authorize URL
/// once registered, and when it stops waiting.
struct Attempt {
    n: u64,
    url: Option<String>,
    until: std::time::Instant,
}

static ATTEMPT: LazyLock<Mutex<Attempt>> = LazyLock::new(|| Mutex::new(Attempt { n: 0, url: None, until: std::time::Instant::now() }));

/// A login the app cancelled or replaced with a newer one: not an error to show.
#[derive(Debug)]
pub struct Superseded;

impl std::fmt::Display for Superseded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("login substituído")
    }
}

impl std::error::Error for Superseded {}

/// A new browser login: its number for `Person::login`. Any earlier one ends (`Superseded`), so a late redirect of an
/// old browser tab finds its port closed and only the latest attempt can sign in.
pub fn login_begin() -> u64 {
    let mut a = ATTEMPT.lock().unwrap_or_else(|e| e.into_inner());
    a.n += 1;
    a.url = None;
    a.until = std::time::Instant::now() + LOGIN_WAIT;
    a.n
}

/// "Cancelar": the login in progress ends without a word.
pub fn login_cancel() {
    let mut a = ATTEMPT.lock().unwrap_or_else(|e| e.into_inner());
    a.n += 1;
    a.url = None;
}

/// "Abrir o navegador de novo": the same authorize URL in the browser again, and the wait starts over.
/// False while there is no URL yet (still registering): the caller starts a new login instead.
pub fn login_reopen() -> bool {
    let url = {
        let mut a = ATTEMPT.lock().unwrap_or_else(|e| e.into_inner());
        let Some(url) = a.url.clone() else { return false };
        a.until = std::time::Instant::now() + LOGIN_WAIT;
        url
    };
    if let Err(e) = crate::open_url(&url) {
        eprintln!("login: reopen: {e}");
    }
    true
}

/// `attempt` is still the latest login.
fn current(attempt: u64) -> Result<()> {
    if ATTEMPT.lock().unwrap_or_else(|e| e.into_inner()).n == attempt { Ok(()) } else { Err(Superseded.into()) }
}

/// Loopback OAuth (PKCE, dynamic registration) with scope `person`: the browser, then the code for a token.
fn login_session(origin: &str, attempt: u64) -> Result<Session> {
    current(attempt)?;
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
    {
        let mut a = ATTEMPT.lock().unwrap_or_else(|e| e.into_inner());
        if a.n != attempt {
            return Err(Superseded.into());
        }
        a.url = Some(url.to_string());
        a.until = std::time::Instant::now() + LOGIN_WAIT;
    }
    if std::env::var_os("DECO_NO_BROWSER").is_some() {
        println!("LOGIN_URL {url}");
    } else {
        crate::open_url(url.as_str()).context("abrir o navegador")?;
    }
    let code = wait_for_code(&listener, &state, attempt)?;
    current(attempt)?;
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

/// Accept connections on the loopback until the browser brings `?code=…&state=…` (this login's `state`; a stray or
/// stale request is answered and the wait goes on), the wait runs out, or the app cancels or replaces `attempt`.
fn wait_for_code(listener: &TcpListener, state: &str, attempt: u64) -> Result<String> {
    listener.set_nonblocking(true)?;
    loop {
        {
            let a = ATTEMPT.lock().unwrap_or_else(|e| e.into_inner());
            if a.n != attempt {
                return Err(Superseded.into());
            }
            if std::time::Instant::now() >= a.until {
                break;
            }
        }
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
        let ours = q("state").is_some_and(|st| st == state);
        let (ok, body, out) = match (q("code"), q("error")) {
            (Some(c), _) if ours => (true, crate::i18n::tr("Pronto. Pode voltar pro app."), Some(Ok(c))),
            (_, Some(e)) if ours => (false, crate::i18n::tr("Login cancelado."), Some(Err(anyhow!("login recusado: {e}")))),
            // another login's tab (or a broken redirect): this one keeps waiting
            _ => (false, crate::i18n::tr("Não deu para entrar."), None),
        };
        let page = done_page(ok, body);
        let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
        if let Some(out) = out {
            return out;
        }
    }
    bail!("login não terminou em 5 minutos")
}

/// The browser tab the login ends on: the app's icon, a check (or a ×), the words, in deco.chat's look (light and dark,
/// brand lime; the web's tokens). No script, nothing loaded from elsewhere: the icon is inline.
fn done_page(ok: bool, body: &str) -> String {
    use base64::Engine;
    let icon = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../assets/icon.png"));
    let (mark, tone) = if ok { ("✓", "#b7e000") } else { ("×", "#e5484d") };
    let sub = if ok { crate::i18n::tr("Pode fechar esta aba.") } else { crate::i18n::tr("Volte ao app para entrar de novo.") };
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
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    const O: &str = "https://chat.test";

    #[test]
    fn gate_refreshes_then_checks_then_waits_for_30s() {
        let mut g = Gate::default();
        assert_eq!(g.on_401(1_000), Step::Refresh);
        assert_eq!(g.on_401(2_000), Step::Check);
        assert_eq!(g.on_401(3_000), Step::Wait);
        assert_eq!(g.check(4_000), Step::Wait);
        assert_eq!(g.on_401(1_000 + SESSION_CHECK_GAP_MS), Step::Refresh);
        assert_eq!(g.check(2_000 + SESSION_CHECK_GAP_MS), Step::Check);
    }

    /// A Store over a temp session file (access "t1"), with a fake token endpoint and a fake /api/me.
    fn store(name: &str, refresh: impl Fn(u32) -> Refresh + Send + Sync + 'static, me: Me) -> (Store, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let dir = std::env::temp_dir().join(format!("deco-person-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("person.json");
        let s = Session { origin: O.into(), client_id: "c".into(), access_token: "t1".into(), refresh_token: "r1".into(), expires_at: now() + 3600 };
        std::fs::write(&file, serde_json::to_string(&s).unwrap()).unwrap();
        let (refreshes, checks) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (r, c) = (refreshes.clone(), checks.clone());
        let me = Arc::new(me);
        let store = Store::new(
            Box::new(move |_| Some(file.clone())),
            Box::new(move |_| refresh(r.fetch_add(1, Ordering::SeqCst) as u32 + 2)),
            Box::new(move |_, _| {
                c.fetch_add(1, Ordering::SeqCst);
                if *me == Me::Ended { Me::Ended } else { Me::Unknown }
            }),
        );
        (store, refreshes, checks)
    }

    fn renewed(n: u32) -> Refresh {
        Refresh::Ok(json!({"access_token": format!("t{n}"), "refresh_token": format!("r{n}"), "expires_in": 3600, "scope": "person"}))
    }

    fn refused(_: &str) -> Result<()> {
        Err(Unauthorized.into())
    }

    #[test]
    fn a_single_transient_401_renews_and_retries() {
        let (st, refreshes, checks) = store("transient", renewed, Me::Unknown);
        let out = st.call(O, |t| if t == "t1" { Err(Unauthorized.into()) } else { Ok(t.to_string()) });
        assert_eq!(out.unwrap(), "t2");
        assert!(!st.expired.load(Ordering::SeqCst));
        assert_eq!((refreshes.load(Ordering::SeqCst), checks.load(Ordering::SeqCst)), (1, 0));
    }

    #[test]
    fn a_per_resource_401_with_api_me_200_does_not_sign_out() {
        let (st, refreshes, checks) = store("resource", renewed, Me::Unknown);
        for _ in 0..5 {
            let e = st.call(O, refused).unwrap_err();
            assert!(!is_expired(&e));
        }
        assert!(!st.expired.load(Ordering::SeqCst));
        // one refresh and one /api/me for the burst, not one per call
        assert_eq!((refreshes.load(Ordering::SeqCst), checks.load(Ordering::SeqCst)), (1, 1));
    }

    #[test]
    fn api_me_401_after_a_refresh_signs_out() {
        let (st, _, checks) = store("me401", renewed, Me::Ended);
        assert!(is_expired(&st.call(O, refused).unwrap_err()));
        assert!(st.expired.load(Ordering::SeqCst));
        assert_eq!(checks.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_refused_refresh_signs_out() {
        let (st, _, checks) = store("refused", |_| Refresh::Refused("400 invalid_grant".into()), Me::Unknown);
        assert!(is_expired(&st.call(O, refused).unwrap_err()));
        assert_eq!(checks.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_refresh_without_network_keeps_the_session() {
        let (st, _, _) = store("offline", |_| Refresh::Failed(anyhow!("offline")), Me::Ended);
        assert!(!is_expired(&st.call(O, refused).unwrap_err()));
        assert!(!st.expired.load(Ordering::SeqCst));
    }

    #[test]
    fn an_apps_401_with_sign_in_is_not_the_sessions() {
        // the app's server wants its own sign-in: no refresh, no /api/me, the session stays, the error says SignIn
        let e = refused_401(&json!({"error": "entre no servidor", "sign_in": true}));
        assert!(is_sign_in(&e) && !is_unauthorized(&e));
        let (st, refreshes, checks) = store("signin", renewed, Me::Ended);
        let e = st.call(O, |_| -> Result<()> { Err(refused_401(&json!({"error": "entre", "sign_in": true}))) }).unwrap_err();
        assert!(is_sign_in(&e) && !is_expired(&e));
        assert!(!st.expired.load(Ordering::SeqCst));
        assert_eq!((refreshes.load(Ordering::SeqCst), checks.load(Ordering::SeqCst)), (0, 0));
    }

    #[test]
    fn a_plain_401_is_still_the_sessions() {
        // no sign_in (or not `true`): the session's 401, the gate runs (a refresh; then /api/me decides)
        for body in [json!({"error": "unauthenticated"}), json!({"error": "x", "sign_in": false}), Value::Null] {
            let e = refused_401(&body);
            assert!(is_unauthorized(&e) && !is_sign_in(&e));
        }
        let (st, refreshes, _) = store("plain401", renewed, Me::Ended);
        let e = st.call(O, |_| -> Result<()> { Err(refused_401(&json!({"error": "unauthenticated"}))) }).unwrap_err();
        assert!(is_expired(&e) && !is_sign_in(&e));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_4401_close_runs_the_same_gate() {
        let (st, refreshes, _) = store("4401", renewed, Me::Unknown);
        st.session_ended(O);
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
        assert!(!st.expired.load(Ordering::SeqCst));
        let (st, _, _) = store("4401-refused", |_| Refresh::Refused("401".into()), Me::Unknown);
        st.session_ended(O);
        assert!(st.expired.load(Ordering::SeqCst));
    }
}
