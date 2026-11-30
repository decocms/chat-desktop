//! Posting as the person (not as an agent): an OAuth token with scope `person`
//! (decocms/chat#656), from a loopback login in the system browser, kept in the
//! macOS Keychain (or, with `DECO_PERSON_FILE=<path>`, a 0600 JSON file: tests and the bench never touch the
//! Keychain). Posts go over the room WebSocket, like the web app's; reads too, when live (src/live.rs).

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tungstenite::client::IntoClientRequest;

const SERVICE: &str = "deco-chat-desktop";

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

fn random(n: usize) -> Result<String> {
    let mut b = vec![0u8; n];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(B64.encode(b))
}

fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().timeout(Duration::from_secs(30)).build()?)
}

impl Person {
    fn entry(origin: &str) -> Result<keyring::Entry> {
        Ok(keyring::Entry::new(SERVICE, origin)?)
    }

    /// `DECO_PERSON_FILE`: the session lives in this file instead of the Keychain.
    fn file() -> Option<std::path::PathBuf> {
        std::env::var_os("DECO_PERSON_FILE").map(Into::into)
    }

    /// The saved session for this server, if any.
    pub fn load(origin: &str) -> Option<Self> {
        let raw = match Self::file() {
            Some(f) => std::fs::read_to_string(f).ok()?,
            None => Self::entry(origin).ok()?.get_password().ok()?,
        };
        serde_json::from_str::<Self>(&raw).ok().filter(|p| p.origin == origin)
    }

    fn save(&self) -> Result<()> {
        let raw = serde_json::to_string(self)?;
        match Self::file() {
            Some(f) => {
                use std::os::unix::fs::OpenOptionsExt;
                let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(f)?;
                out.write_all(raw.as_bytes())?;
            }
            None => Self::entry(&self.origin)?.set_password(&raw)?,
        }
        Ok(())
    }

    pub fn forget(origin: &str) {
        match Self::file() {
            Some(f) => {
                let _ = std::fs::remove_file(f);
            }
            None => {
                if let Ok(e) = Self::entry(origin) {
                    let _ = e.delete_credential();
                }
            }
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
        let verifier = random(32)?;
        let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
        let state = random(16)?;
        let url = reqwest::Url::parse_with_params(
            &format!("{origin}/authorize"),
            &[("response_type", "code"), ("client_id", &client_id), ("redirect_uri", &redirect),
              ("scope", "person offline_access"), ("code_challenge", &challenge),
              ("code_challenge_method", "S256"), ("state", &state)],
        )?;
        if std::env::var_os("DECO_NO_BROWSER").is_some() {
            println!("LOGIN_URL {url}");
        } else {
            std::process::Command::new("open").arg(url.as_str()).status().context("abrir o navegador")?;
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

    /// Post as the person: open the room socket, send `msg`, wait for its answer, close.
    pub fn post(&mut self, room: &str, thread: &str, text: &str) -> Result<()> {
        self.command(room, "msg", json!({"thread": thread, "text": text}))
    }

    /// One room command as the person on a socket of its own (no live session): open, send, wait for its answer, close.
    // ponytail: one socket per write; the live room socket (src/live.rs) carries them when the app is live.
    pub fn command(&mut self, room: &str, method: &str, params: Value) -> Result<()> {
        let thread = params["thread"].as_str().unwrap_or("main").to_string();
        let mut sock = self.socket(&format!("/ws/{room}?t={thread}"))?;
        let msg = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        sock.send(tungstenite::Message::text(msg.to_string()))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            let tungstenite::Message::Text(t) = sock.read()? else { continue };
            let v: Value = serde_json::from_str(&t).unwrap_or_default();
            if v["id"] == 1 {
                let _ = sock.close(None);
                if let Some(e) = v.get("error") {
                    bail!("{method} recusado: {}", e["message"].as_str().unwrap_or(&e.to_string()));
                }
                return Ok(());
            }
        }
        bail!("{method} sem resposta em 15 s")
    }
}

impl Person {
    /// A WebSocket on this server as the person (`/ws/<room>?t=…`, `/ws-me`), the token in the Authorization header.
    pub fn socket(&mut self, path: &str) -> Result<Socket> {
        let token = self.token()?;
        let ws = self.origin.replacen("http", "ws", 1);
        let mut req = format!("{ws}{path}").into_client_request()?;
        req.headers_mut().insert("authorization", format!("Bearer {token}").parse()?);
        let (sock, _) = tungstenite::connect(req).map_err(|e| match e {
            tungstenite::Error::Http(r) => anyhow!("socket recusado: {}", r.status()),
            e => anyhow!(e),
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
        let (body, out) = match (q("code"), q("state"), q("error")) {
            (Some(c), Some(st), _) if st == state => ("Pronto. Pode voltar pro app.", Ok(c)),
            (_, _, Some(e)) => ("Login cancelado.", Err(anyhow!("login recusado: {e}"))),
            _ => ("Resposta inválida.", Err(anyhow!("callback sem code/state válidos"))),
        };
        let page = format!("<!doctype html><meta charset=utf-8><title>deco.chat</title><p style=\"font:16px system-ui;margin:40px\">{body}</p>");
        let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
        return out;
    }
    bail!("login não terminou em 5 minutos")
}
