//! Background work for the composer, the palette and the panels (uploads, search, file reads, writes as the
//! person): one short thread per job, results drained once a frame. Kept apart from main.rs's worker so none of
//! it waits behind a room read (or a login in the browser).
// ponytail: a thread per job; every job is one user action (a click, a debounced search), so there are few at once.

use crate::api::Client;
use anyhow::Result;
use serde_json::Value;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// The composer's attachment with this local id.
    Upload(u64),
    /// The palette's search for this query.
    Search(String),
    /// A conversation's search (convo_search.rs): which ask, and whether it is an older page.
    RoomSearch { generation: u64, page: bool },
    /// A room file's content (get_file) for the viewer or a thumbnail, by file id.
    File(String),
    /// A message file's local copy (to play it, or open it in the system's app), by file id: `{path}`.
    Local(String),
    /// A message file saved into Downloads ("Baixar"), by file id: `{path}`.
    Save(String),
    /// A write as the person: create a room, write to someone, invite, pin.
    Write(&'static str),
    /// A read as the person, live only (People's "org" and "agents"): `{room, v}`.
    Read(&'static str),
    /// An app's call through the MCP Apps bridge (bridge.rs), for the app opened as this generation: the answer to
    /// send to its page.
    App(u64),
    AppShare(crate::app_share::Target, crate::app_share::Request),
    /// The home's ✓ once its Undo window closed: these waits / held mentions, `POST /api/waits/resolve(-many)`.
    Resolve(Vec<crate::inbox::Clear>),
    /// An item's room command from the home (Aprovar, Reprovar, a choice, Concluir).
    Command(crate::inbox::Command),
    /// A forward's work (forward_ui.rs): its files' copies, the threads of other rooms, the counts event.
    Forward(crate::forward::Step),
    /// What the person chose on a question of their Claude (askbar.rs `Plan`), by its `room:thread`.
    Ask(String),
}

pub struct Jobs {
    tx: Sender<(Job, Result<Value, String>)>,
    rx: Receiver<(Job, Result<Value, String>)>,
    ctx: egui::Context,
    client: Arc<Mutex<Option<Arc<Client>>>>,
}

impl Jobs {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, ctx, client: Arc::new(Mutex::new(None)) }
    }

    /// Runs `f` on its own thread; its answer comes back from `drain` under `job`.
    pub fn run(&self, job: Job, f: impl FnOnce() -> Result<Value> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send((job, f().map_err(|e| format!("{e:#}"))));
            ctx.request_repaint();
        });
    }

    /// Like `run`, with the CLI session's /mcp client (reads: search, get_file).
    pub fn read(&self, job: Job, f: impl FnOnce(&Client) -> Result<Value> + Send + 'static) {
        let cell = self.client.clone();
        self.run(job, move || {
            let c = {
                let mut c = cell.lock().unwrap_or_else(|e| e.into_inner());
                if c.is_none() {
                    *c = Some(Arc::new(Client::from_cli_session()?));
                }
                c.clone().expect("set above")
            };
            f(&c)
        });
    }

    /// A write as the person (person::with: the saved session, else a login in the browser).
    pub fn write(&self, job: Job, origin: String, f: impl FnOnce(&mut crate::person::Person) -> Result<Value> + Send + 'static) {
        self.run(job, move || crate::person::with(&origin, f));
    }

    /// A frame after `d` (a debounced read that must go even if nothing else repaints).
    pub fn repaint_after(&self, d: std::time::Duration) {
        self.ctx.request_repaint_after(d);
    }

    pub fn drain(&self) -> Vec<(Job, Result<Value, String>)> {
        self.rx.try_iter().collect()
    }
}

/// The person token's server: `DECO_ORIGIN` (local dev, the bench) or the CLI session's.
pub fn origin() -> String {
    let cli = std::fs::read_to_string(
        std::env::var_os("VIBEBOOK_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".vibebook")).join("session.json"),
    )
    .ok()
    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    .and_then(|v| v["origin"].as_str().map(String::from))
    .unwrap_or_else(|| "https://chat.decocms.com".into());
    crate::person_origin(&cli)
}
