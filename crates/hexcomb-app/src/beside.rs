//! Hexcomb beside a coding agent: opening it on what the agent changed, and telling the agent's program what the user wants.
//!
//! Nothing here knows any agent. A plugin for one asks with `hexcomb --status` and passes the comments on. docs/beside-your-agent.md has the rest.
use crate::{
    App, Dialog, Left, Mode, Pane, Then,
    connect::{self, Found, GUIDE, Host},
    jobs::{Bench, Job, Work},
    keys::{Keymap, Terminal},
    tasks::Doing,
};
use hexcomb_git::Repo;
use hexcomb_review::agents::{self, Agent, State};
use hexcomb_text::clean;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Nobody has pressed a key for this long when a question may come by itself.
const QUIET: Duration = Duration::from_secs(2);

/// What to open by itself once it is known who changed what. After that, only the user moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opens {
    /// Nothing, but the user hears if agents have work waiting.
    Waiting,
    /// The first change of this folder to review. Hexcomb was opened for that.
    FirstChange,
    Nothing,
}

/// What waits for the user and for the agent in one folder. Other programs read this, so nothing in it may change its meaning.
#[derive(Debug, Serialize)]
pub struct Status {
    /// Goes up when something here changes.
    pub version: u32,
    pub folder: PathBuf,
    pub branch: String,
    /// Files with changes, and how many places changed in them.
    pub files: usize,
    pub changes: usize,
    /// Changes that nobody has marked as reviewed.
    pub to_review: usize,
    /// Different whenever a change comes, goes or becomes another one.
    pub print: String,
    /// Where the marks and comments are kept. This file changes with every one of them.
    pub notes: Option<PathBuf>,
    /// Comments that the agent hasn't seen, as one text for it. The text is empty if there are none.
    pub comments: Vec<u64>,
    pub text: String,
}

fn open(folder: &Path, state: Option<PathBuf>) -> Result<(App, Bench, Repo), String> {
    let repo = Repo::open(folder).map_err(|e| format!("This is not a Git project: {e}"))?;
    let app = App::new(repo.root().into(), Some(repo.clone()), state, Terminal::default(), Keymap::default());
    let bench = Bench::new(repo.root().into(), Some(repo.clone()), app.grammars.clone(), app.toolbox.clone());
    Ok((app, bench, repo))
}
/// What waits in a folder. This only reads.
pub fn status(folder: &Path, state: Option<PathBuf>) -> Result<Status, String> {
    let (app, mut bench, repo) = open(folder, state)?;
    let w = bench.work_here(&repo)?;
    if let Some(p) = w.problem {
        return Err(p);
    }
    let (changes, to_review) = app.work_todo(&w);
    let print = w.files.iter().flat_map(|f| &f.1).fold(0u64, |n, p| n.rotate_left(7) ^ p.short());
    let (comments, text) = app.notes.for_agent(&w.branch, true).unwrap_or_default();
    Ok(Status {
        version: 1,
        folder: repo.root().into(),
        files: w.files.len(),
        branch: w.branch,
        changes,
        to_review,
        print: format!("{print:016x}"),
        notes: app.notes.file().map(Path::to_path_buf),
        comments,
        text,
    })
}
/// Remembers that the agent has these comments now.
pub fn sent(folder: &Path, state: Option<PathBuf>, ids: &[u64]) -> Result<(), String> {
    let (mut app, ..) = open(folder, state)?;
    app.notes.sent(ids).map_err(|e| format!("That could not be saved: {e}"))
}

/// What an agent's program tells its hooks, in the words that Codex and Claude Code share.
#[derive(Deserialize)]
struct Heard {
    hook_event_name: String,
    #[serde(default)]
    session_id: String,
    cwd: Option<PathBuf>,
    #[serde(default)]
    prompt: String,
}
/// How the user asks for the comments in a prompt. It is the name of the skill that comes with the plugin.
const ASK: &str = "$hexcomb";

/// Whether a prompt asks for the comments. Picked from a list, the name may be part of a link or have the plugin's name in it.
fn asks(prompt: &str) -> bool {
    prompt.match_indices(ASK).any(|(i, _)| !prompt[i + ASK.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_'))
}

/// Acts on one event of an agent's program, and returns the answer for it, as JSON.
pub fn hear(place: Option<PathBuf>, who: &str, event: &str) -> Result<Option<String>, String> {
    let e: Heard = serde_json::from_str(event).map_err(|e| format!("This is no event that Hexcomb knows: {e}"))?;
    let folder = e.cwd.unwrap_or_else(|| ".".into());
    let say = |state, why: &str| note(&folder, place.clone(), (who, &e.session_id), state, why, None, None);
    match e.hook_event_name.as_str() {
        "UserPromptSubmit" => {
            say(Some(State::Working), "")?;
            let asked = asks(&e.prompt);
            let first = place.as_ref().is_some_and(|p| agents::last(p, &root(&folder), &e.session_id).is_none_or(|a| a.print.is_none()));
            if !asked && !first {
                return Ok(None);
            }
            let s = status(&folder, place.clone())?;
            if first {
                note(&folder, place.clone(), (who, &e.session_id), Some(State::Working), "", None, Some(s.print))?
            }
            if !asked {
                return Ok(None);
            }
            let text = if s.text.is_empty() { "There are no new review comments in Hexcomb.".into() } else { s.text };
            sent(&folder, place, &s.comments)?;
            Ok(Some(json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": text}}).to_string()))
        }
        "PermissionRequest" => say(Some(State::Waiting), "it asks for permission").map(|()| None),
        "PreToolUse" | "PostToolUse" => say(Some(State::Working), "").map(|()| None),
        "Interrupt" => say(Some(State::Done), "").map(|()| None),
        "SessionEnd" => say(None, "").map(|()| None),
        "Stop" => {
            let was = place.as_ref().and_then(|p| agents::last(p, &root(&folder), &e.session_id)).and_then(|a| a.print);
            let s = status(&folder, place.clone())?;
            note(&folder, place, (who, &e.session_id), Some(State::Done), "", None, Some(s.print.clone()))?;
            let mut news = vec![];
            if s.to_review > 0 && was.is_some_and(|w| w != s.print) {
                news.push(format!(
                    "{} to review in {}: hexcomb --review",
                    crate::count(s.to_review, "change"),
                    crate::count(s.files, "file")
                ))
            }
            if !s.comments.is_empty() {
                news.push(format!("{} from your review: type {ASK} to send them", crate::count(s.comments.len(), "comment")))
            }
            // An answer has to be there, even if there is nothing to say.
            Ok(Some(if news.is_empty() { json!({}) } else { json!({"systemMessage": news.join(". ")}) }.to_string()))
        }
        _ => Ok(None),
    }
}
fn root(folder: &Path) -> PathBuf {
    Repo::open(folder).map_or_else(|_| folder.to_path_buf(), |r| r.root().into())
}

/// Notes what an agent's session in a folder does now. Without a state, the session is over. `minutes` is how long that is believed.
pub fn tell(
    folder: &Path,
    place: Option<PathBuf>,
    who: (&str, &str),
    state: Option<State>,
    why: &str,
    minutes: Option<i64>,
) -> Result<(), String> {
    note(folder, place, who, state, why, minutes, None)
}
fn note(
    folder: &Path,
    place: Option<PathBuf>,
    (who, session): (&str, &str),
    state: Option<State>,
    why: &str,
    minutes: Option<i64>,
    print: Option<String>,
) -> Result<(), String> {
    let place = place.ok_or("There is no folder for Hexcomb's own files")?;
    let repo = Repo::open(folder).map_err(|e| format!("This is not a Git project: {e}"))?;
    let now = chrono::Utc::now().timestamp();
    let agent = state.map(|state| {
        let until = now + minutes.unwrap_or(state.minutes()).clamp(1, 7 * 24 * 60) * 60;
        Agent { folder: repo.root().into(), who: who.into(), state, why: why.into(), since: now, until, print }
    });
    agents::tell(&place, repo.root(), session, now, agent).map_err(|e| format!("That could not be saved: {e}"))
}

/// How long something has lasted, once there is something to say.
fn lasted(seconds: i64) -> String {
    match seconds / 60 {
        ..=0 => String::new(),
        m @ 1..=59 => format!(" for {}", crate::count(m as usize, "minute")),
        m => format!(" for {}", crate::count(m as usize / 60, "hour")),
    }
}

impl App {
    /// The agent in a worktree. If there are several, the one that needs the user most.
    pub fn agent_of(&self, w: &Work) -> Option<&Agent> {
        let folder = w.folder.as_ref()?;
        self.agents.iter().filter(|a| a.folder == *folder).max_by_key(|a| (a.state, a.since))
    }
    /// The agent whose work the user is looking at.
    pub fn agent_here(&self) -> Option<&Agent> {
        self.agent_of(self.review.works.get(self.current_work()?)?)
    }
    /// Whether any agent of this project can't go on without the user.
    pub fn is_awaited(&self) -> bool {
        self.review.works.iter().filter_map(|w| self.agent_of(w)).any(|a| a.state == State::Waiting)
    }
    /// What an agent does, in a sentence.
    pub fn says(&self, a: &Agent) -> String {
        let (who, long) = (clean(&a.who), lasted(self.now() - a.since));
        match a.state {
            State::Working if long.is_empty() => format!("{who} is working"),
            State::Working => format!("{who} has been working{long}"),
            State::Waiting if a.why.is_empty() => format!("{who} waits for you"),
            State::Waiting => format!("{who} waits for you: {}", clean(&a.why)),
            State::Done if long.is_empty() => format!("{who} has just finished"),
            State::Done => format!("{who} finished{} ago", long.replacen(" for", "", 1)),
        }
    }
    pub(crate) fn look_at_agents(&mut self) {
        let Some(place) = &self.state else { return };
        let now = agents::all(place, self.now());
        if now == self.agents {
            return;
        }
        let was = std::mem::replace(&mut self.agents, now);
        let asked = |all: &[Agent], a: &Agent| all.iter().any(|b| b.folder == a.folder && b.state == State::Waiting);
        // Only the moment it starts to wait is news, and only for work in this project.
        let news = self.review.works.iter().find_map(|w| {
            let a = self.agent_of(w).filter(|a| a.state == State::Waiting && !asked(&was, a))?;
            Some((a.folder.clone(), clean(&format!("{}: {}", w.branch, self.says(a)))))
        });
        // Once the user has answered, the old news would only mislead.
        if let Some((folder, said)) = &self.awaited
            && !self.agents.iter().any(|a| a.folder == *folder && a.state == State::Waiting)
        {
            if self.note.as_ref() == Some(said) {
                self.note = None
            }
            self.awaited = None
        }
        if let Some(n) = news
            && self.note.is_none()
        {
            self.note = Some(n.1.clone());
            self.awaited = Some(n)
        }
    }

    /// Starts with what changed in this folder instead of the project. `who` is the program that the user came from.
    pub fn start_with_review(&mut self, who: Option<&str>) {
        self.opens = Opens::FirstChange;
        self.windows.show_left(Left::Review);
        self.windows.show_git = false;
        self.focus = Pane::Review;
        if let Some(who) = who {
            let who = clean(who);
            self.say(format!("C writes a comment for {who}. You can send your comments from the chat"))
        }
    }
    /// Goes to the first change of this folder that nobody has looked at, once it is known what there is.
    pub(crate) fn begin_beside(&mut self) {
        let here = |w: &Work| w.folder.as_ref() == Some(&self.root);
        let Some(w) = self.review.works.iter().position(here) else { return };
        if self.work_todo(&self.review.works[w]).1 == 0 {
            return;
        }
        let branch = self.review.works[w].branch.clone();
        self.review.open.insert(branch);
        self.review_rows();
        self.review.list.sel = self.review.rows.iter().position(|r| *r == crate::ReviewRow::Work(w)).unwrap_or(0);
        let note = self.note.take();
        self.next_to_review();
        self.note = note
    }

    // ---- The plugin ---------------------------------------------------------------------------------------------
    /// Looks which agents' programs are here. `wanted` if the user asked for it.
    pub fn find_hosts(&mut self, wanted: bool) {
        match self.places.clone() {
            Some(p) => self.jobs.push(Job::Hosts(p, wanted)),
            None if wanted => self.say(format!("There is no home folder to look in. By hand: {GUIDE}")),
            None => {}
        }
    }
    pub(crate) fn found_hosts(&mut self, all: Vec<Found>, wanted: bool) {
        let there = connect::names(&all);
        let silent = all.iter().find(|f| f.added && !f.allowed).map(|f| f.host);
        let without: Vec<Found> = all.into_iter().filter(|f| !f.added).collect();
        if !wanted {
            self.ask_hosts = without.into_iter().filter(|f| !self.settings.asked.iter().any(|a| a == f.host.name())).collect();
            return self.offer_hosts();
        }
        if there.is_empty() {
            return self.say(format!("Neither Claude nor Codex was found on this computer. By hand: {GUIDE}"));
        }
        if let (true, Some(h)) = (without.is_empty(), silent) {
            let title = format!("{} doesn't run the plugin yet", h.name());
            self.dialog = Some(Dialog::new(title, format!("Hexcomb is in {} already. {}", h.name(), h.next()), vec![("OK", Then::Close)]));
            return;
        }
        if without.is_empty() {
            return self.say(format!("Hexcomb is in {there} already. Start a new chat there if you don't see it"));
        }
        self.ask_hosts = without;
        self.ask_to_connect(false)
    }
    /// Asks at a quiet moment, so that it never comes between the user and a key.
    pub(crate) fn offer_hosts(&mut self) {
        let quiet = self.dialog.is_none() && matches!(self.mode, Mode::Work) && !self.offering() && self.last_key.elapsed() > QUIET;
        if !self.ask_hosts.is_empty() && quiet && (self.repo.is_none() || self.review.loaded) {
            self.ask_to_connect(true)
        }
    }
    fn ask_to_connect(&mut self, by_itself: bool) {
        let names = connect::names(&self.ask_hosts);
        let new: Vec<String> = self.ask_hosts.iter().map(|f| f.host.name().into()).filter(|n| !self.settings.asked.contains(n)).collect();
        self.settings.asked.extend(new);
        self.keep_settings();
        let text = format!(
            "You have {names} on this computer, and Hexcomb can work right beside {}.\n\n{}\n\nIts plugin comes from Hexcomb's page on GitHub, for your user account only. You can remove it at any time. If you don't want it now, you'll find it under File later.",
            connect::them(&self.ask_hosts),
            connect::WHY
        );
        let only: Vec<(String, Then)> = match self.ask_hosts.as_slice() {
            [one] => vec![(format!("Add to {}", one.host.name()), Then::Connect(None))],
            all => {
                let each = all.iter().map(|f| (format!("Only {}", f.host.name()), Then::Connect(Some(f.host))));
                std::iter::once(("Add to Both".to_string(), Then::Connect(None))).chain(each).collect()
            }
        };
        let mut buttons: Vec<(&str, Then)> = only.iter().map(|(n, t)| (n.as_str(), t.clone())).collect();
        buttons.push(("Not Now", Then::Close));
        let d = Dialog::new(format!("Use Hexcomb beside {names}?"), text, buttons);
        // A quick Enter must not answer a question that came by itself.
        self.dialog = Some(if by_itself { d.careful() } else { d })
    }
    pub(crate) fn connect_hosts(&mut self, only: Option<Host>) {
        let Some(p) = self.places.clone() else { return };
        let mut all = std::mem::take(&mut self.ask_hosts);
        all.retain(|f| only.is_none_or(|h| h == f.host));
        self.begin(Doing::Connect, format!("Adding Hexcomb to {}", connect::names(&all)), None);
        self.jobs.push(Job::Connect(p, all))
    }
    pub(crate) fn connected(&mut self, all: Vec<(Host, Result<(), String>)>) {
        self.end(Doing::Connect);
        let parts = all.iter().map(|(h, r)| match r {
            Ok(()) => format!("Hexcomb is in {} now. {}", h.name(), h.next()),
            Err(e) => format!("Hexcomb could not be added to {}: {e}.\nThe steps to do it by hand are at {GUIDE}", h.name()),
        });
        let text = parts.collect::<Vec<_>>().join("\n\n");
        let title = if all.iter().all(|r| r.1.is_ok()) { "Hexcomb is ready beside your agent" } else { "That didn't work everywhere" };
        self.dialog = Some(Dialog::new(title, text, vec![("OK", Then::Close)]))
    }
}
