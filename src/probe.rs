//! `DECO_PROBE=<check>`: the parity bench's interaction checks (bench/bench.ts). Once the room has loaded,
//! it feeds a scripted input sequence into egui (one batch per frame, through eframe's raw_input_hook),
//! then main.rs judges the app's state and prints `{"probe":…,"pass":…,"detail":…}` and exits.
//! Targets come from `hits`: rects the UI records under stable names while it draws.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, TouchPhase, Vec2, pos2, vec2};
use std::collections::HashMap;

pub type Hits = HashMap<String, Rect>;

pub struct Probe {
    pub name: String,
    frames: Option<std::collections::VecDeque<Step>>,
    /// A file the next frame drops on the window (the composer's drop).
    pub drop: Option<std::path::PathBuf>,
    waited: u32,
    pub left: u32,
    /// A number the verdict compares against (doc width before a drag, scroll offset before a wheel).
    pub before: f32,
    /// What Enter sent: the probe swallows posts, nothing reaches the server.
    pub sent: Option<String>,
    /// A Click/Hover target that never appeared.
    pub missing: Option<&'static str>,
    /// What the check expects to find (the room the switcher should open).
    pub want: Option<String>,
    /// Where the last Hover left the pointer (a Secondary clicks there).
    pointer: Pos2,
    /// The last Hover's target: a Click waiting for what that hover brings up (a message's toolbar) moves the pointer
    /// onto it again, wherever it is now (the list moves when the room is read once more after it loads, and a
    /// message posted just before the app opened comes in a beat later: the pointer was left where the row had been).
    hovered: Option<&'static str>,
    /// A number sampled on each frame of the script (the chat column's width, `doc_toggle_resizes_once`).
    pub seen: Vec<f32>,
}

/// A file the probe drops on the window, as winit would.
#[derive(Debug)]
pub struct PathDrop(pub std::path::PathBuf);

impl egui::DroppedFile for PathDrop {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// One frame's input, or a click on a target that appears only after the steps before it (a dialog's button).
#[derive(Clone)]
pub enum Step {
    Frame(Vec<Event>),
    Click(&'static str),
    /// Moves the pointer onto a target (a message, to bring up its hover toolbar).
    Hover(&'static str),
    /// A right click where the pointer is.
    Secondary,
    /// The primary button pressed where the pointer is, and held (a drag's start; `glide` moves it).
    Press,
    /// The primary button let go where the pointer is (a drag's drop).
    Release,
    /// The pointer moved onto a target in ten frames (button held or not); `<hit>@0.1` aims at 10% of its height.
    Glide(&'static str, f32),
    /// Modifiers held from now on (Ctrl down, then up), as egui-winit reports them: no key event, a ModifiersChanged.
    Mods(Modifiers),
}

pub fn steps(frames: Vec<Vec<Event>>) -> Vec<Step> {
    frames.into_iter().map(Step::Frame).collect()
}

pub fn text(s: &str) -> Vec<Step> {
    vec![Step::Frame(vec![Event::Text(s.into())])]
}

pub fn wait(n: usize) -> Vec<Step> {
    (0..n).map(|_| Step::Frame(vec![])).collect()
}

fn click(at: Pos2) -> Vec<Vec<Event>> {
    let b = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![vec![Event::PointerMoved(at)], vec![b(true)], vec![b(false)]]
}

/// ⌘ on a Mac, Ctrl elsewhere, as egui-winit reports it (`command` and the platform's own bit).
fn command_mods() -> Modifiers {
    (if cfg!(target_os = "macos") { Modifiers::MAC_CMD } else { Modifiers::CTRL }) | Modifiers::COMMAND
}

pub fn key(k: Key, m: Modifiers) -> Vec<Vec<Event>> {
    let e = |pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: m };
    vec![vec![e(true)], vec![e(false)]]
}

fn drag(from: Pos2, dx: f32) -> Vec<Vec<Event>> {
    let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut f = vec![vec![Event::PointerMoved(from)], vec![b(from, true)]];
    for i in 1..=6 {
        f.push(vec![Event::PointerMoved(from + vec2(dx * i as f32 / 6.0, 0.0))]);
    }
    f.push(vec![b(from + vec2(dx, 0.0), false)]);
    f
}

/// Press at `from`, move to `to` in a few steps, hold a moment there, let go (a rail tile's drag).
fn drag_to(from: Pos2, to: Pos2) -> Vec<Vec<Event>> {
    let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut f = vec![vec![Event::PointerMoved(from)], vec![b(from, true)]];
    for i in 1..=10 {
        f.push(vec![Event::PointerMoved(from + (to - from) * i as f32 / 10.0)]);
    }
    f.extend([vec![], vec![], vec![b(to, false)]]);
    f
}

fn wheel(at: Pos2, delta: Vec2) -> Vec<Vec<Event>> {
    let w = |phase, d| Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: d, phase, modifiers: Modifiers::NONE };
    let mut f = vec![vec![Event::PointerMoved(at)], vec![w(TouchPhase::Start, Vec2::ZERO)]];
    for _ in 0..6 {
        f.push(vec![w(TouchPhase::Move, delta / 6.0)]);
    }
    f.push(vec![w(TouchPhase::End, Vec2::ZERO)]);
    f
}

/// A drag from one blank spot of the canvas to the other (canvas.rs `canvas_blank_a`/`_b`).
fn canvas_drag() -> Vec<Step> {
    vec![Step::Glide("canvas_blank_a", 0.5), Step::Press, Step::Glide("canvas_blank_b", 0.5), Step::Release]
}

/// `DECO_PROBE_STEPS`, as steps (target names live as long as the run: leaked once).
fn script_steps(spec: &str) -> Vec<Step> {
    let name = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
    spec.split(',')
        .filter(|s| !s.is_empty())
        .flat_map(|s| {
            let (k, v) = s.split_once(':').unwrap_or((s, ""));
            match k {
                "tap" => vec![Step::Click(name(v))],
                "shift-tap" => vec![Step::Mods(Modifiers::SHIFT), Step::Click(name(v)), Step::Mods(Modifiers::NONE)],
                "hover" => vec![Step::Hover(name(v)), Step::Frame(vec![]), Step::Frame(vec![])],
                "rclick" => vec![Step::Hover(name(v)), Step::Secondary],
                "press" => vec![Step::Press],
                "release" => vec![Step::Release],
                "glide" => {
                    let (target, at) = v.split_once('@').map(|(t, f)| (t, f.parse().unwrap_or(0.5))).unwrap_or((v, 0.5));
                    vec![Step::Glide(name(target), at)]
                }
                "key" => steps(key(Key::from_name(v).unwrap_or(Key::Escape), Modifiers::NONE)),
                "cmd" => steps(key(Key::from_name(v).unwrap_or(Key::Escape), command_mods())),
                "cmd-alt" => steps(key(Key::from_name(v).unwrap_or(Key::Escape), command_mods() | Modifiers::ALT)),
                "cmd-shift" => steps(key(Key::from_name(v).unwrap_or(Key::Escape), command_mods() | Modifiers::SHIFT)),
                "text" => text(v),
                // what a dead key or an input method hands over (´ then e): the accent shown, then the letter
                "ime" => vec![
                    Step::Frame(vec![Event::Ime(egui::ImeEvent::Preedit { text: "´".into(), active_range_chars: None })]),
                    Step::Frame(vec![Event::Ime(egui::ImeEvent::Commit(v.into()))]),
                ],
                "wait" => wait(v.parse().unwrap_or(3)),
                // `scroll:<hit>@<dy>`: the wheel over a target, dy points (positive scrolls up, to older content)
                "scroll" => {
                    let (target, dy) = v.split_once('@').map(|(t, d)| (t, d.parse().unwrap_or(600.0))).unwrap_or((v, 600.0));
                    [vec![Step::Hover(name(target))], steps(wheel(Pos2::ZERO, vec2(0.0, dy)).split_off(1))].concat()
                }
                _ => vec![],
            }
        })
        .collect()
}

impl Probe {
    /// Steps still to feed (or not started): a screenshot waits for the script.
    pub fn running(&self) -> bool {
        self.frames.as_ref().is_none_or(|f| !f.is_empty())
    }

    pub fn from_env() -> Option<Self> {
        let name = std::env::var("DECO_PROBE").ok()?;
        Some(Self { name, frames: None, drop: None, waited: 0, left: 20, before: f32::NAN, sent: None, missing: None, want: None, pointer: Pos2::ZERO, hovered: None, seen: Vec::new() })
    }

    pub fn started(&self) -> bool {
        self.frames.is_some()
    }

    /// Builds the script once the targets are on screen; None while one is missing (keeps waiting).
    pub fn start(&mut self, hits: &Hits) -> bool {
        let at = |k: &str| hits.get(k).map(|r| r.center());
        let messages = at("messages");
        let script: Option<Vec<Vec<Event>>> = match self.name.as_str() {
            "back_cmd_bracket" => Some(key(Key::OpenBracket, Modifiers::COMMAND)),
            "back_mouse_button" => messages.map(|m| {
                let b = |pressed| Event::PointerButton { pos: m, button: PointerButton::Extra1, pressed, modifiers: Modifiers::NONE };
                vec![vec![Event::PointerMoved(m)], vec![b(true)], vec![b(false)]]
            }),
            // natural scrolling: fingers moving right move the content right (positive x)
            "back_swipe" => messages.map(|m| wheel(m, vec2(240.0, 0.0))),
            "doc_drag_resize" => at("doc_handle").map(|h| drag(h, -120.0)),
            "doc_resize_clamp" => at("doc_handle").map(|h| drag(h, 2000.0)),
            "doc_width_persists" => match (at("doc_handle"), at("doc_toggle")) {
                (Some(h), Some(t)) => Some([drag(h, -100.0), click(t), vec![vec![]; 4], click(t)].concat()),
                _ => None,
            },
            "doc_toggle_button" => at("doc_toggle").map(click),
            // the room sidebar (main.rs `sidebar_toggle`): ⌘\ (Ctrl+\) closes it, the top bar's ◧ too
            "sidebar_shortcut" => Some(key(Key::Backslash, command_mods())),
            "sidebar_toggle_button" => at("sidebar_toggle").map(click),
            "thread_back_button" => at("thread_back").map(click),
            "messages_scroll" => messages.map(|m| wheel(m, vec2(0.0, 600.0))),
            // the wheel over the chat's side margins (outside the message column) scrolls it too
            "messages_scroll_left" => hits.get("chat_panel").zip(messages).map(|(r, m)| wheel(pos2(r.left() + 4.0, m.y), vec2(0.0, 600.0))),
            "messages_scroll_right" => hits.get("chat_panel").zip(messages).map(|(r, m)| wheel(pos2(r.right() - 4.0, m.y), vec2(0.0, 600.0))),
            // up past the first loaded message: the live list asks the socket for the page before it
            "older_on_scroll" => messages.map(|m| [wheel(m, vec2(0.0, 30000.0)), vec![vec![]; 4], wheel(m, vec2(0.0, 30000.0))].concat()),
            "composer_enter_sends" => at("composer").map(|c| {
                [click(c), vec![vec![Event::Text("enviado pelo bench".into())]], key(Key::Enter, Modifiers::NONE)].concat()
            }),
            "composer_shift_enter_newline" => at("composer").map(|c| {
                [
                    click(c),
                    vec![vec![Event::Text("a".into())]],
                    key(Key::Enter, Modifiers::SHIFT),
                    vec![vec![Event::Text("b".into())]],
                ]
                .concat()
            }),
            "epic_open_from_sidebar" => at("epic_row").map(click),
            "task_toggle" => at("task_check").map(click),
            "message_hover_toolbar" => at("message").map(|m| vec![vec![Event::PointerMoved(m)], vec![], vec![]]),
            // the app check waits for its target in `flow` (None here keeps the probe waiting)
            "write_app_post" => None,
            // folders.rs: the first room alone on the rail dragged onto the middle of the first folder (joins it)
            "write_rail_folder" => at("rail_loose").zip(at("rail_folder")).map(|(a, b)| drag_to(a, b)),
            _ => Some(vec![]),
        };
        let cmd = |k| steps(key(k, Modifiers::COMMAND));
        let enter = || steps(key(Key::Enter, Modifiers::NONE));
        let tap = |n: &'static str| vec![Step::Click(n)];
        // Composer and navigation checks: steps that click targets as they appear.
        let flow: Option<Vec<Step>> = match self.name.as_str() {
            "composer_attach" => {
                // DECO_PROBE_DROP=<path> drops another file (a .docx: the card of a type the app can't preview)
                self.drop = Some(std::env::var_os("DECO_PROBE_DROP").map_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.png").into(), Into::into));
                Some(wait(3))
            }
            // the list settles first: a tap on the first frames lands where the card was before the list went to its end
            "thread_card_opens" => Some([wait(60), tap("thread_card"), wait(3)].concat()),
            // ✕ shuts the panel (`doc_toggle` while open), ⌥⌘B opens it again (web #1442: no ◫ where the card shows), each
            // given time to settle: the chat's width is sampled on every frame
            "doc_toggle_resizes_once" => Some([wait(10), tap("doc_toggle"), wait(60), steps(key(Key::B, command_mods() | Modifiers::ALT)), wait(60)].concat()),
            // web #1455: in a narrow room the bar's ◫ opens the panel on its list (no menu), with no tabs even when it
            // had some; Enter on ◫ puts the focus on the list's first item, Esc shuts it and gives the focus back to ◫
            // (the run starts with the focus on ◫, as after a keyboard close); one dock width for the Doc and Equipe
            "narrow_panel_list" => Some([wait(30), tap("side_panel_close"), wait(30), tap("doc_toggle"), wait(30)].concat()),
            // web #1433: the Equipe tab's × with the mouse, then Enter on the Doc's (the last tab's) ×
            "last_tab_keys" => Some([wait(90), tap("people_button_close"), wait(20), steps(key(Key::Enter, Modifiers::NONE)), wait(30)].concat()),
            "narrow_panel_keys" => Some([wait(30), steps(key(Key::Enter, Modifiers::NONE)), wait(20), steps(key(Key::Escape, Modifiers::NONE)), wait(20)].concat()),
            "dock_same_width" => Some([wait(30), tap("doc_button"), wait(40), tap("people_button"), wait(40)].concat()),
            // Equipe's "+ Adicionar agent" with the sidebar closed (no foot drawn) opens the dialog
            "team_connect_sidebar_closed" => Some([wait(90), tap("sidebar_toggle"), wait(30), tap("people_button"), wait(60), tap("team_connect"), wait(10)].concat()),
            "composer_emoji_picker" => Some([tap("emoji_button"), wait(3), tap("emoji_first"), wait(3)].concat()),
            // composer states for DECO_SCREENSHOT side by side with the web (no verdict: the picture is the check)
            "shot_composer_focus" => Some([wait(30), tap("composer"), wait(3)].concat()),
            "shot_menu" => Some([wait(30), tap("composer_more"), wait(3), vec![Step::Hover("composer_mention_item")], wait(4)].concat()),
            "shot_emoji" => Some([wait(30), tap("emoji_button"), wait(4)].concat()),
            "shot_emoji_empty" => Some([wait(30), tap("emoji_button"), wait(3), text("zzqqxx"), wait(4)].concat()),
            "shot_mention_list" => Some([wait(30), tap("composer"), text("@"), wait(4)].concat()),
            "shot_mention_pill" => Some([wait(30), tap("composer"), text("@bia "), wait(2), steps(key(Key::Escape, Modifiers::NONE)), wait(3)].concat()),
            "shot_room_list" => Some([wait(30), tap("composer"), text("#"), wait(4)].concat()),
            "shot_edit" => Some([wait(30), tap("composer"), wait(2), steps(key(Key::ArrowUp, Modifiers::NONE)), wait(6)].concat()),
            // links to this app typed in the composer (DECO_PROBE_TEXT): their chips
            "shot_links_composer" => Some([wait(30), tap("composer"), text(&std::env::var("DECO_PROBE_TEXT").unwrap_or_default()), wait(90)].concat()),
            // a poll on screen (seeded on the server): its first option hovered; once voted (on the server), the other hovered
            "shot_poll_hover" => Some([wait(30), vec![Step::Hover("vote_0")], wait(30)].concat()),
            "shot_poll_vote" => Some([wait(30), vec![Step::Hover("vote_1")], wait(30)].concat()),
            // the format hints over a selection, ⌘B on it
            "shot_format_hints" => Some([wait(30), tap("composer"), text("deixa isso em negrito"), wait(2), steps(key(Key::A, command_mods())), wait(4)].concat()),
            // the bar's first button hovered: its tooltip with the shortcut's keys
            "shot_format_tip" => Some([wait(30), tap("composer"), text("deixa isso em negrito"), wait(2), steps(key(Key::A, command_mods())), wait(6), vec![Step::Hover("format_negrito")], wait(10)].concat()),
            // the top bar's ◧ hovered: its tooltip with ⌘\
            "shot_sidebar_tip" => Some([wait(30), vec![Step::Hover("sidebar_toggle")], wait(10)].concat()),
            "shot_format_bold" => Some([wait(30), tap("composer"), text("deixa isso em negrito"), wait(2), steps(key(Key::A, command_mods())), wait(2), steps(key(Key::B, command_mods())), wait(4)].concat()),
            // the markdown shortcuts on a selection (mdkeys.rs), checked on the draft: ⌘B; ⌘⇧X, which egui-winit hands
            // over as a Cut with ⌘⇧ held; a URL pasted over the selection
            "composer_md_bold" => Some([tap("composer"), text("negrito"), wait(2), steps(key(Key::A, command_mods())), wait(2), steps(key(Key::B, command_mods())), wait(4)].concat()),
            "composer_md_strike" => Some(
                [tap("composer"), text("riscado"), wait(2), steps(key(Key::A, command_mods())), wait(2), vec![Step::Mods(command_mods() | Modifiers::SHIFT)], steps(vec![vec![Event::Cut]]), vec![Step::Mods(Modifiers::NONE)], wait(4)].concat(),
            ),
            "composer_format_click" => Some([tap("composer"), text("negrito"), wait(2), steps(key(Key::A, command_mods())), wait(6), tap("format_negrito"), wait(4)].concat()),
            "composer_paste_link" => Some([tap("composer"), text("veja"), wait(2), steps(key(Key::A, command_mods())), wait(2), steps(vec![vec![Event::Paste("https://deco.chat".into())]]), wait(4)].concat()),
            "shot_poll" => Some([wait(30), tap("composer_more"), wait(3), tap("composer_poll"), wait(6)].concat()),
            "composer_mention" => Some([tap("composer"), text("@ro"), wait(3), enter(), wait(2)].concat()),
            "composer_draft_per_thread" => Some(
                [tap("composer"), text("rascunho do bench"), wait(2), tap("epic_row"), wait(4), tap("composer"), text("x"), wait(2), cmd(Key::OpenBracket), wait(4)].concat(),
            ),
            "search_palette" => Some([cmd(Key::K), wait(3), text("paridade"), wait(150), enter(), wait(4)].concat()),
            "room_search" => Some([tap("room_search"), text("aquecendo"), wait(4)].concat()),
            // `DECO_PROBE_STEPS=tap:<hit>,shift-tap:<hit>,hover:<hit>,rclick:<hit>,press,glide:<hit>[@y],release,key:<J|K|E|…>,cmd:<K|1|…> (⌘, Ctrl elsewhere),cmd-alt:<B|…> (⌥⌘),text:<s>,ime:<s>,wait:<frames>`: a state to look
            // at (with DECO_SCREENSHOT: its picture), as the web's side of the same screen
            "steps" | "write_steps" => Some(script_steps(&std::env::var("DECO_PROBE_STEPS").unwrap_or_default())),
            // the cube opens the Inbox room (smart_inbox.rs) once the server names it: the steps after it wait for its tabs
            "home_view" => Some([tap("rail_home"), vec![Step::Hover("smart_tabs")], wait(4)].concat()),
            // a message's files (bench: shots/files.ts's room): read beside, full screen, the system's app, Baixar, play
            "file_beside" => Some([tap("beside_card"), wait(4)].concat()),
            // beside, then its Expandir, then Esc: beside again
            // Esc with the file full screen, or with the image stage up, while the composer has a draft and a reply
            "esc_full_keeps_reply" => Some([tap("beside_card"), wait(20), tap("viewer_full"), wait(4), tap("composer"), wait(2), steps(key(Key::Escape, Modifiers::NONE)), wait(4)].concat()),
            "esc_stage_keeps_reply" => Some([tap("composer"), wait(2), tap("message_image"), wait(20), steps(key(Key::Escape, Modifiers::NONE)), wait(6)].concat()),
            "file_full" => Some([tap("beside_card"), wait(20), tap("viewer_full"), wait(4), steps(key(Key::Escape, Modifiers::NONE)), wait(4)].concat()),
            // a card's ⤢: the large viewer (these wait for the list to settle: a tap on the first frames lands where the
            // card was before the list scrolled to its end)
            "file_dialog" => Some([wait(60), tap("file_expand"), wait(10)].concat()),
            "file_open_other" => Some([wait(60), tap("file_card"), wait(60)].concat()),
            "file_html" => Some([tap("html_card"), wait(60)].concat()),
            "file_unsafe" => Some([tap("unsafe_card"), wait(3)].concat()),
            "audio_leaves" => Some([wait(60), tap("audio_play"), wait(30), tap("rail_home"), wait(10)].concat()),
            "file_download" => Some([wait(60), tap("file_download"), wait(3)].concat()),
            // Baixar for real (a local bench; HOME elsewhere keeps it out of your Downloads): its "Salvo em Downloads"
            "write_file_download" => Some([wait(60), tap("file_download"), wait(10)].concat()),
            "audio_play" => Some([wait(60), tap("audio_play"), wait(60)].concat()),
            "app_card" => Some([tap("app_expand"), wait(10)].concat()),
            // the home is a place back and forward go through (history.rs): the room, the home, ⌘[ back to the room, ⌘] home again
            "home_back" => Some([tap("rail_home"), vec![Step::Hover("smart_tabs")], wait(4), cmd(Key::OpenBracket), wait(4)].concat()),
            // the rail's ⊞ (a company email): the popover with the rooms open to your domain (company.rs)
            "company_open" => Some([tap("rail_company"), wait(30)].concat()),
            // DECO_EPIC: ⌥⌘B closes the thread's doc, then ← to the room's chat, which opens with its doc (main.rs doc_frame)
            "doc_on_thread_open" => Some([wait(30), steps(key(Key::B, command_mods() | Modifiers::ALT)), wait(10), tap("thread_back"), wait(30)].concat()),
            // DECO_SMART=1 opens the Inbox room: its doc "Hoje" beside the chat (main.rs dm_peer: the Inbox is no DM)
            "smart_doc" => Some(wait(90)),
            "home_forward" => Some([tap("rail_home"), vec![Step::Hover("smart_tabs")], wait(4), cmd(Key::OpenBracket), wait(4), cmd(Key::CloseBracket), wait(4)].concat()),
            // the waits bar (waitbar.rs, bench/waitbar.ts): the pill opens the bar, then Esc; Feito then Desfazer, Feito
            // alone, Feito then out of the thread; a task of yours in review with no ask to go to: nothing over the composer
            "waitbar_review_none" => Some(wait(30)),
            "waitbar_esc" => Some([tap("wait_pill"), wait(3), steps(key(Key::Escape, Modifiers::NONE)), wait(3)].concat()),
            "write_waitbar_undo" => Some([tap("wait_pill"), wait(3), tap("wait_action_1"), wait(3), tap("wait_undo"), wait(3)].concat()),
            "write_waitbar_feito" => Some([tap("wait_pill"), wait(3), tap("wait_action_1"), wait(3)].concat()),
            "write_waitbar_leave" => Some([tap("wait_pill"), wait(3), tap("wait_action_1"), wait(3), tap("thread_back"), wait(3)].concat()),
            // an expired session (person.rs Expired): "Entrar de novo" over the composer runs the login (DECO_NO_BROWSER:
            // the test answers the loopback callback) and the room goes live again without a relaunch
            "session_relogin" => Some([tap("session_relogin"), wait(3)].concat()),
            "new_room_dialog" => Some([tap("rail_new"), wait(3), text("Sala criada pelo bench"), wait(1), enter(), wait(3)].concat()),
            "new_dm_dialog" => Some([tap("rail_home"), wait(3), tap("new_dm"), wait(3), text("nova@outra.test"), wait(3), tap("dm_person"), wait(3), text("oi"), tap("dm_send"), wait(3)].concat()),
            "people_panel" => Some([tap("people_button"), wait(4)].concat()),
            // the Canvas tab (canvas.rs) on its sample scene: a box dragged out with the box tool; then ⌘Z takes it back
            "canvas_draw" => Some([tap("canvas_button"), wait(20), tap("canvas_tool_r"), canvas_drag(), wait(6)].concat()),
            "canvas_undo" => Some([tap("canvas_button"), wait(20), tap("canvas_tool_r"), canvas_drag(), wait(6), cmd(Key::Z), wait(6)].concat()),
            // a marquee from the blank corner over the whole scene selects all of it; Delete clears the canvas
            "canvas_delete" => Some([tap("canvas_button"), wait(20), vec![Step::Glide("canvas_blank_a", 0.5), Step::Press, Step::Glide("canvas_far", 0.5), Step::Release], wait(4), steps(key(Key::Delete, Modifiers::NONE)), wait(6)].concat()),
            "people_copy_invite" => Some([tap("people_button"), wait(3), tap("target_copy"), wait(3)].concat()),
            // the rail's search button hovered: its tooltip (ds/tooltip.rs: right, 8, "Buscar (⌘K)")
            // a click on a message holds nothing once the pointer leaves it: no toolbar, no tint (it read as selected)
            "message_click_no_pin" => Some([wait(30), vec![Step::Hover("message")], wait(4), tap("message"), wait(3), vec![Step::Hover("composer")], wait(6)].concat()),
            "rail_search_tooltip" => Some([vec![Step::Hover("rail_search")], wait(4)].concat()),
            // the rail's foot button: names beside the tiles (a narrow window grows to hold them)
            "rail_names" => Some([tap("rail_names"), wait(6)].concat()),
            // the last message's seen faces hovered: "Visto por" (live_ui.rs seen_popover)
            "seen_popover" => Some([vec![Step::Hover("receipt")], wait(6)].concat()),
            "agent_hover_card" => Some([tap("people_button"), wait(3), vec![Step::Hover("agent_presence")], wait(6)].concat()),
            "card_set_state" => Some([tap("card_set"), wait(4)].concat()),
            // jump.rs: a reply's quote goes to the message it answers; a `#m<id>` link (DECO_PROBE_MSG, set at the
            // start) to its message, paging back for it; both end with it highlighted
            "quote_jump" => Some([tap("quote_line"), wait(10)].concat()),
            "message_link_jump" => Some(wait(10)),
            // up to the "Carregando…" line: the page above comes in and what you read stays where it was
            "older_keeps_place" => messages.map(|m| [steps(wheel(m, vec2(0.0, 30000.0))), wait(30)].concat()),
            // the room inbox's states, for screenshots (DECO_PROBE + DECO_SCREENSHOT): Fixados open, the search open,
            // a thread's status menu (with DECO_EPIC)
            "pins_open" => Some([tap("filter_pins"), wait(2)].concat()),
            // the chat's small lines (notices.rs, system_line.rs): the issues open by a click, the system row's popover
            "notices_open" => Some([tap("notice_issue"), wait(3)].concat()),
            "system_open" => Some([tap("system_line"), wait(30)].concat()),
            "inbox_search_open" => Some([tap("room_search"), wait(2)].concat()),
            "status_menu" => Some([tap("status_pill"), wait(2)].concat()),
            // the DS dialog with its description (ds/dialog.rs), left open for the picture
            "new_room_open" => Some([tap("rail_new"), wait(3)].concat()),
            // the sidebar's Fixados: a right click on the first pin, then Desafixar in its menu
            "pins_unpin" => Some([tap("filter_pins"), wait(2), vec![Step::Hover("pin_row"), Step::Secondary], wait(3), tap("pin_unpin"), wait(3)].concat()),
            "pins_panel" => Some([tap("filter_pins"), wait(1), tap("pins_add"), wait(3), tap("pin_url"), text("https://example.com"), wait(2), tap("pin_submit"), wait(3)].concat()),
            // Ctrl held: Tab, Tab, Shift+Tab, release → the room after the current one (switcher.rs)
            "room_switcher" => {
                let ctrl = Modifiers::CTRL;
                let tab = |m| steps(key(Key::Tab, m));
                Some([vec![Step::Mods(ctrl)], tab(ctrl), wait(2), tab(ctrl), wait(2), tab(ctrl | Modifiers::SHIFT), wait(3), vec![Step::Mods(Modifiers::NONE)], wait(4)].concat())
            }
            // the pictures of the room left behind are freed (panels.rs forget_heavy): once its images are on
            // screen, the room switcher's next room
            "room_switch_frees_images" => hits.contains_key("message_image").then(|| {
                let ctrl = Modifiers::CTRL;
                [wait(60), vec![Step::Mods(ctrl)], steps(key(Key::Tab, ctrl)), wait(2), vec![Step::Mods(Modifiers::NONE)], wait(300)].concat()
            }),
            "files_panel" => Some([tap("files_button"), wait(3), tap("file_tile"), wait(3)].concat()),
            // MCP Apps bridge (bridge.rs): once the room app shows the room (it pressed its post button), allow the
            // question; a pinned app's row in the sidebar opens it
            "write_app_post" => hits.contains_key("app_ready").then(|| [tap("app_allow"), wait(30)].concat()),
            // Fixados sits behind the sidebar's pin button
            "app_pin_opens" => Some([tap("filter_pins"), wait(3), tap("pin_app"), wait(30)].concat()),
            // Apps: the top bar's button, then the room app's row once the list has it
            "apps_panel" => Some([tap("apps_button"), wait(3), tap("room_app"), wait(30)].concat()),
            "write_rail_folder" => script.clone().map(|s| [steps(s), wait(10)].concat()),
            // call_ui.rs: the sidebar's "Entrar na call" once the web is in the call; the rest is the call's own driver
            "write_call_audio" => hits.contains_key("call_join").then(|| [tap("call_join"), wait(3)].concat()),
            w if w.starts_with("write_") || w == "message_history" => Some(crate::actions::probe_script(w)),
            // the doc side (doc_edit.rs, board.rs): these write to the bench's local room, as the web's checks do
            "doc_edit_saves" => Some([tap("doc_edit"), wait(5), tap("doc_editor"), text(" Editado pelo desktop"), wait(40), tap("doc_edit"), wait(10)].concat()),
            "doc_versions" => Some([tap("doc_versions"), wait(5), tap("doc_version_1"), wait(10)].concat()),
            // a click on the doc's text selects, it does not edit (deco.chat msg 8757); a drag over it, then the floating
            // "Citar na resposta": the passage is a quote chip in the composer
            "doc_click_selects" => Some([tap("doc_text"), wait(10)].concat()),
            // ✎ then Esc: the editor closes, and what was typed goes as "Pronto" sends it (deco.chat msg 8879)
            "doc_esc_leaves" => Some([tap("doc_edit"), wait(5), tap("doc_editor"), text(" Saiu com Esc"), wait(2), steps(key(Key::Escape, Modifiers::NONE)), wait(20)].concat()),
            "doc_quote" => Some(
                [vec![Step::Glide("doc_text", 0.08), Step::Press, Step::Glide("doc_text", 0.4), Step::Release], wait(3), tap("doc_quote"), wait(5)].concat(),
            ),
            "decisions_panel" => Some([tap("doc_more"), wait(2), tap("doc_decisions"), wait(4), tap("decision_del"), wait(3), tap("decision_confirm"), wait(5)].concat()),
            "reminders_panel" => Some(
                [tap("reminders_button"), wait(4), tap("rem_new"), wait(3), tap("rem_name"), text("lembrete-do-desktop"), wait(1), tap("rem_text"), text("Todo dia às 9h: resumo da sala."), wait(2), tap("rem_save"), wait(5)].concat(),
            ),
            _ => None,
        };
        let script = match (flow, script) {
            (Some(f), _) => Some(f),
            (None, s) => s.map(steps),
        };
        match script {
            Some(s) => {
                self.frames = Some(s.into());
                true
            }
            None => false,
        }
    }

    /// The next frame's events (a Click resolves its target in this frame's `hits`, waiting up to 5 s for it to
    /// appear); None once the script is over.
    pub fn next(&mut self, hits: &Hits) -> Option<Vec<Event>> {
        let frames = self.frames.as_mut()?;
        let step = frames.pop_front()?;
        let name = match step.clone() {
            Step::Frame(e) => return Some(e),
            Step::Mods(m) => return Some(vec![Event::ModifiersChanged(m)]),
            Step::Secondary => {
                let at = self.pointer;
                let b = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
                return Some(vec![b(true), b(false)]);
            }
            Step::Press => {
                return Some(vec![Event::PointerButton { pos: self.pointer, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
            }
            Step::Release => {
                return Some(vec![Event::PointerButton { pos: self.pointer, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
            }
            Step::Glide(name, at) => {
                let Some(r) = hits.get(name).filter(|r| r.is_positive()) else {
                    eprintln!("probe: {name} never appeared");
                    self.missing.get_or_insert(name);
                    return Some(vec![]);
                };
                let (from, to) = (self.pointer, pos2(r.center().x, r.top() + r.height() * at));
                for i in (2..=10).rev() {
                    frames.push_front(Step::Frame(vec![Event::PointerMoved(from + (to - from) * i as f32 / 10.0)]));
                }
                self.pointer = to;
                return Some(vec![Event::PointerMoved(from + (to - from) * 0.1)]);
            }
            Step::Click(name) | Step::Hover(name) => name,
        };
        match hits.get(name).filter(|r| r.is_positive()) {
            Some(r) if matches!(step, Step::Hover(_)) => {
                self.pointer = r.center();
                self.hovered = Some(name);
                frames.push_front(Step::Frame(vec![]));
                frames.push_front(Step::Frame(vec![]));
                Some(vec![Event::PointerMoved(r.center())])
            }
            Some(r) => {
                let mut c = steps(click(r.center()));
                let Step::Frame(first) = c.remove(0) else { unreachable!() };
                for s in c.into_iter().rev() {
                    frames.push_front(s);
                }
                Some(first)
            }
            None if self.waited < 300 => {
                self.waited += 1;
                frames.push_front(step);
                // hover again, every few frames, what the last Hover pointed at (it may have moved since)
                let again = self.hovered.filter(|_| self.waited % 10 == 0).and_then(|h| hits.get(h)).filter(|r| r.is_positive());
                Some(again.map(|r| vec![Event::PointerMoved(r.center())]).unwrap_or_default())
            }
            None => {
                eprintln!("probe: {name} never appeared");
                self.missing.get_or_insert(name); // never appeared: the verdict says what is missing
                Some(vec![])
            }
        }
    }

    pub fn report(&self, pass: bool, detail: &str) -> ! {
        let j = serde_json::json!({"probe": self.name, "pass": pass, "detail": detail});
        println!("{j}");
        std::process::exit(0)
    }
}
