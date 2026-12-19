//! system.unconfirmed: what a write's answer means for what is already drawn (web features/optimistic/index.ts
//! `classify`). An answer is `ok` (done), `refused` (surely not done: roll back at once) or `lost` (maybe done: a
//! timeout, a dropped connection, a server error; what is drawn stays until the room's copy confirms it, with
//! CONFIRM as the backstop). Reactions (web chat/optimisticReactions.ts) and pins (web pins/session.ts) use it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long an answered (or lost) change stays drawn without the room's copy confirming it (web shared/sendMetrics.ts
/// CONFIRM_MS).
pub const CONFIRM: Duration = Duration::from_secs(10);
/// How long a refused chip shakes (web optimisticReactions.ts REACTION_SHAKE_MS) and the shake itself (tailwind.css
/// `reaction-shake 360ms ease-out`).
pub const SHAKE: Duration = Duration::from_millis(600);
const SHAKE_ANIM: f32 = 0.36;

/// Errors that say the answer was lost, not that the change was refused: it may have run (web `LOST`).
const LOST: [&str; 6] = ["timeout", "disconnected", "server error", "unconfirmed", "network", "failed"];
/// HTTP statuses that surely changed nothing (web `REFUSED_STATUS`).
const REFUSED_STATUS: [u16; 4] = [400, 401, 403, 429];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Refused,
    Lost,
}

/// The web's `classify` for an error: `status` an HTTP status the call got, `error` the room's own refusal (a command
/// outcome's `error`, an RPC error's message) or "offline" (it never left). Neither: a network failure, lost.
pub fn classify(status: Option<u16>, error: Option<&str>) -> Outcome {
    match (status, error) {
        (_, Some("offline")) => Outcome::Refused,
        (Some(s), _) if REFUSED_STATUS.contains(&s) => Outcome::Refused,
        (Some(_), _) => Outcome::Lost,
        (None, Some(e)) if LOST.contains(&e) => Outcome::Lost,
        (None, Some(_)) => Outcome::Refused,
        (None, None) => Outcome::Lost,
    }
}

/// A room command's error (person.rs `command`), classified: the session over is "offline" (refused); a JSON-RPC
/// error is the room's answer; `/api/rpc: <status>` an HTTP status; anything else the network (lost).
pub fn of(e: &anyhow::Error) -> Outcome {
    if crate::person::is_expired(e) {
        return classify(None, Some("offline"));
    }
    if let Some(r) = crate::person::rpc_error(e) {
        return classify(None, Some(&r.message));
    }
    let status = e.chain().find_map(|c| c.to_string().strip_prefix("/api/rpc: ").and_then(|s| s.trim().parse().ok()));
    classify(status, None)
}

// ---- pins (web pins/session.ts `queue`, PinnedItems.svelte) ----

/// A pin write's error, as the web's PinIssue kind: "offline" (the session is over), "unconfirmed" (lost) or
/// "rejected". The job's error carries this (`pin_error`) and the UI says `pin_text`.
pub fn pin_kind(e: &anyhow::Error) -> &'static str {
    match of(e) {
        _ if crate::person::is_expired(e) => "offline",
        Outcome::Lost => "unconfirmed",
        _ => "rejected",
    }
}

/// For a pin write's job: its error becomes its kind.
pub fn pin_error(e: anyhow::Error) -> anyhow::Error {
    anyhow::anyhow!(pin_kind(&e))
}

/// What the Fixados say for a pin write that didn't go (PinnedItems.svelte); any other error as it came.
pub fn pin_text(kind: &str) -> String {
    let t = |s: &'static str| crate::i18n::tr(s).to_string();
    match kind {
        "offline" => t("Sem conexão. Seu rascunho foi mantido."),
        "unconfirmed" => t("Ainda não recebi confirmação. Confira os fixados antes de tentar de novo."),
        "rejected" => t("Não deu pra atualizar os fixados. Tente de novo."),
        e => e.to_string(),
    }
}

// ---- reactions (web chat/optimisticReactions.ts) ----

/// A chip: (room, message, emoji).
pub type Key = (String, i64, String);

/// One chip's toggles: the room's state when they began (`base`), the one in flight and what you clicked last.
struct Line {
    base: bool,
    inflight: Option<u64>,
    want: bool,
}

/// A toggle drawn over the room's copy: since its answer (`acked`), it waits for the copy to agree (or CONFIRM).
struct Drawn {
    want: bool,
    seq: u64,
    acked: Option<Instant>,
}

/// Your reactions drawn before the room has them. The room's `react` is a toggle, so clicks on one chip coalesce: one
/// toggle in flight at a time; when it is answered ok another goes only if you changed your mind meanwhile (the last
/// click wins). A refused one goes at once and its chip shakes.
#[derive(Default)]
pub struct Reactions {
    lines: HashMap<Key, Line>,
    drawn: HashMap<Key, Vec<Drawn>>,
    /// The last toggle answered ok of each chip.
    answered: HashMap<Key, u64>,
    shakes: HashMap<Key, Instant>,
    seq: u64,
}

impl Reactions {
    /// A click on `key`, yours there as drawn now (`has`, with this overlay). True: send `react` now; false: the
    /// toggle in flight now stands for this click.
    pub fn toggle(&mut self, key: Key, has: bool) -> bool {
        let want = !has;
        if let Some(line) = self.lines.get_mut(&key).filter(|l| l.inflight.is_some()) {
            line.want = want;
            let seq = line.inflight;
            if let Some(d) = self.drawn.get_mut(&key).and_then(|v| v.iter_mut().find(|d| Some(d.seq) == seq)) {
                d.want = want;
            }
            return false;
        }
        self.lines.insert(key.clone(), Line { base: !want, inflight: None, want });
        self.send(&key);
        true
    }

    fn send(&mut self, key: &Key) {
        self.seq += 1;
        let Some(line) = self.lines.get_mut(key) else { return };
        line.inflight = Some(self.seq);
        self.drawn.entry(key.clone()).or_default().push(Drawn { want: line.want, seq: self.seq, acked: None });
    }

    /// The answer to `key`'s toggle in flight. True: send `react` once more (you changed your mind while it went).
    pub fn answered(&mut self, key: &Key, outcome: Outcome, now: Instant) -> bool {
        let Some(seq) = self.lines.get(key).and_then(|l| l.inflight) else { return false };
        let mut again = false;
        if let Some(line) = self.lines.get_mut(key) {
            line.inflight = None;
            if outcome == Outcome::Ok {
                self.answered.insert(key.clone(), seq);
                line.base = !line.base;
                again = line.want != line.base;
            }
        }
        if again {
            self.send(key);
        } else {
            self.lines.remove(key);
        }
        if let Some(v) = self.drawn.get_mut(key) {
            match outcome {
                Outcome::Refused => v.retain(|d| d.seq != seq),
                _ => v.iter_mut().filter(|d| d.seq == seq).for_each(|d| d.acked = Some(now)),
            }
        }
        if outcome == Outcome::Refused {
            self.shakes.insert(key.clone(), now);
        }
        again
    }

    /// Whether you are on `key`'s chip as drawn: the newest toggle over `room_has` (the room's copy). Answered ones the
    /// copy agrees with (or a later ok answer passed, or CONFIRM after their answer) go.
    pub fn drawn(&mut self, key: &Key, room_has: bool, now: Instant) -> bool {
        let Some(v) = self.drawn.get_mut(key) else { return room_has };
        let after = self.answered.get(key).copied().unwrap_or(0);
        v.retain(|d| d.acked.is_none_or(|at| !(room_has == d.want || after > d.seq || now.duration_since(at) >= CONFIRM)));
        match v.last() {
            Some(d) => d.want,
            None => {
                self.drawn.remove(key);
                room_has
            }
        }
    }

    /// The chips of message `id` in `room` with a toggle drawn over the room's copy.
    pub fn over(&self, room: &str, id: i64) -> Vec<String> {
        self.drawn.keys().filter(|(r, m, _)| r == room && *m == id).map(|(_, _, e)| e.clone()).collect()
    }

    /// Since when `key`'s chip shakes (refused), within SHAKE.
    pub fn shaking(&mut self, key: &Key, now: Instant) -> Option<Instant> {
        self.shakes.retain(|_, at| now.duration_since(*at) < SHAKE);
        self.shakes.get(key).copied()
    }

    /// Something still to draw or wait for (the UI repaints until it settles).
    pub fn busy(&self) -> bool {
        !self.drawn.is_empty() || !self.shakes.is_empty()
    }
}

/// The shake's offset `t` seconds in (tailwind.css `reaction-shake`: -3, +3, -3, +3 px at 20/40/60/80%, ease-out).
pub fn shake_dx(t: f32) -> f32 {
    if !(0.0..SHAKE_ANIM).contains(&t) {
        return 0.0;
    }
    let p = t / SHAKE_ANIM;
    let k = (p * 5.0).floor() as usize;
    let at = [0.0, -3.0, 3.0, -3.0, 3.0, 0.0];
    let f = p * 5.0 - k as f32;
    at[k] + (at[k + 1] - at[k]) * (1.0 - (1.0 - f) * (1.0 - f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_as_the_web() {
        assert_eq!(classify(None, Some("offline")), Outcome::Refused);
        for s in [400, 401, 403, 429] {
            assert_eq!(classify(Some(s), None), Outcome::Refused);
        }
        for s in [500, 502, 503, 404] {
            assert_eq!(classify(Some(s), None), Outcome::Lost);
        }
        for e in ["timeout", "disconnected", "server error", "network"] {
            assert_eq!(classify(None, Some(e)), Outcome::Lost);
        }
        assert_eq!(classify(None, Some("forbidden")), Outcome::Refused);
        assert_eq!(classify(None, Some("error")), Outcome::Refused);
        assert_eq!(classify(None, None), Outcome::Lost);
    }

    #[test]
    fn of_reads_the_error() {
        let rpc = |m: &str| anyhow::Error::from(crate::person::RpcError { code: -32001, message: m.into() });
        assert_eq!(of(&rpc("forbidden")), Outcome::Refused);
        assert_eq!(of(&rpc("timeout")), Outcome::Lost);
        assert_eq!(of(&anyhow::anyhow!("/api/rpc: 403")), Outcome::Refused);
        assert_eq!(of(&anyhow::anyhow!("/api/rpc: 502")), Outcome::Lost);
        assert_eq!(of(&anyhow::anyhow!("error sending request")), Outcome::Lost);
        assert_eq!(pin_kind(&rpc("bad pin")), "rejected");
        assert_eq!(pin_kind(&anyhow::anyhow!("/api/rpc: 500")), "unconfirmed");
        assert_eq!(pin_text("weird"), "weird");
    }

    fn key() -> Key {
        ("r".into(), 7, "👍".into())
    }

    #[test]
    fn refused_rolls_back_and_shakes() {
        let (mut r, now) = (Reactions::default(), Instant::now());
        assert!(r.toggle(key(), false));
        assert!(r.drawn(&key(), false, now));
        assert!(!r.answered(&key(), Outcome::Refused, now));
        assert!(!r.drawn(&key(), false, now));
        assert!(r.shaking(&key(), now + Duration::from_millis(500)).is_some());
        assert!(r.shaking(&key(), now + SHAKE).is_none());
        assert!(!r.busy());
    }

    #[test]
    fn lost_stays_until_the_copy_or_confirm() {
        let (mut r, now) = (Reactions::default(), Instant::now());
        r.toggle(key(), false);
        r.answered(&key(), Outcome::Lost, now);
        assert!(r.drawn(&key(), false, now + Duration::from_secs(9)));
        assert!(!r.drawn(&key(), false, now + CONFIRM));
        // the copy agreeing takes it at once
        r.toggle(key(), false);
        r.answered(&key(), Outcome::Lost, now);
        assert!(r.drawn(&key(), true, now));
        assert!(r.over("r", 7).is_empty());
    }

    #[test]
    fn pending_never_times_out() {
        let (mut r, now) = (Reactions::default(), Instant::now());
        r.toggle(key(), false);
        assert!(r.drawn(&key(), false, now + Duration::from_secs(60)));
    }

    #[test]
    fn one_in_flight_last_click_wins() {
        let (mut r, now) = (Reactions::default(), Instant::now());
        assert!(r.toggle(key(), false)); // add: sent
        assert!(!r.toggle(key(), true)); // remove while it goes: coalesced
        assert!(!r.drawn(&key(), false, now));
        assert!(r.toggle(key(), false) == false); // add again: still the one in flight
        assert!(r.drawn(&key(), false, now));
        // ok, and you ended where it went: nothing more
        assert!(!r.answered(&key(), Outcome::Ok, now));
        // changed your mind: one more toggle goes when the first is answered ok
        r.toggle(("r".into(), 8, "🔥".into()), false);
        let k = ("r".into(), 8, "🔥".into());
        r.toggle(k.clone(), true);
        assert!(r.answered(&k, Outcome::Ok, now));
        assert!(!r.drawn(&k, true, now)); // drawn off while the room still has it
        assert!(!r.answered(&k, Outcome::Ok, now));
        assert!(!r.drawn(&k, false, now));
    }

    #[test]
    fn shake_moves_then_rests() {
        assert_eq!(shake_dx(0.0), 0.0);
        assert!((shake_dx(0.072) + 3.0).abs() < 0.01);
        assert!((shake_dx(0.144) - 3.0).abs() < 0.01);
        assert_eq!(shake_dx(0.5), 0.0);
    }
}
