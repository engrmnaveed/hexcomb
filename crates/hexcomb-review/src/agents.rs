//! What coding agents say about themselves: a small file for each session, which goes out of date by itself.
//!
//! An agent that crashes can't say goodbye, so every word is only good until a time that comes with it.
use crate::{Print, save};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

/// The later ones matter more to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Done,
    Working,
    Waiting,
}
impl State {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "working" => State::Working,
            "waiting" => State::Waiting,
            "done" => State::Done,
            _ => return None,
        })
    }
    /// For how many minutes this is believed if nothing else is said. Working agents have news often. One that waits may wait all day.
    pub fn minutes(self) -> i64 {
        if self == State::Working { 30 } else { 12 * 60 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    /// The worktree it works in.
    pub folder: PathBuf,
    /// The name of the agent, for the user.
    pub who: String,
    pub state: State,
    /// What it waits for, if it said so.
    #[serde(default)]
    pub why: String,
    /// When it came into this state, and until when that is believed, in seconds since 1970.
    pub since: i64,
    pub until: i64,
    /// What the changes were when it last stopped, to tell whether it changed anything since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print: Option<String>,
}

fn read(file: &Path) -> Option<Agent> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}
fn files(state: &Path) -> impl Iterator<Item = PathBuf> {
    let all = std::fs::read_dir(state.join("agents")).into_iter().flatten().flatten().map(|f| f.path());
    all.filter(|f| f.extension().is_some_and(|e| e == "json"))
}

fn file_of(state: &Path, folder: &Path, session: &str) -> PathBuf {
    let name = Print::of(&folder.to_string_lossy(), &[session.as_bytes()]).hex();
    state.join("agents").join(format!("{name}.json"))
}
/// What one session said last, even if nobody believes it any more.
pub fn last(state: &Path, folder: &Path, session: &str) -> Option<Agent> {
    read(&file_of(state, folder, session))
}
/// Notes what one session does now, or that it is over. `state` is the folder for Hexcomb's own files.
pub fn tell(state: &Path, folder: &Path, session: &str, now: i64, agent: Option<Agent>) -> io::Result<()> {
    let file = file_of(state, folder, session);
    let was = read(&file);
    // What nobody believes any more goes, whoever left it.
    for old in files(state).filter(|f| read(f).is_some_and(|a| a.until < now)) {
        let _ = std::fs::remove_file(old);
    }
    let Some(mut a) = agent else {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    // Saying the same again only makes it last longer.
    if let Some(was) = was {
        if was.state == a.state && was.until >= now {
            a.since = was.since
        }
        a.print = a.print.or(was.print)
    }
    std::fs::create_dir_all(state.join("agents"))?;
    save(&file, serde_json::to_string(&a)?.as_bytes())
}
/// Every session that can still be believed.
pub fn all(state: &Path, now: i64) -> Vec<Agent> {
    let mut all: Vec<Agent> = files(state).filter_map(|f| read(&f)).filter(|a| a.until >= now).collect();
    all.sort_by(|a, b| (&a.folder, a.state, a.since, &a.who).cmp(&(&b.folder, b.state, b.since, &b.who)));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_says_what_it_does_until_nobody_believes_it() {
        let top = std::env::temp_dir().join(format!("hexcomb-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (a, b) = (Path::new("/work/a"), Path::new("/work/b"));
        let say = |folder: &Path, session: &str, state: State, now: i64, minutes: i64| {
            let x = Agent {
                folder: folder.into(),
                who: "Claude".into(),
                state,
                why: String::new(),
                since: now,
                until: now + minutes * 60,
                print: None,
            };
            tell(&top, folder, session, now, Some(x)).unwrap()
        };
        assert!(all(&top, 0).is_empty(), "nothing there yet");
        say(a, "1", State::Working, 100, 10);
        say(a, "2", State::Done, 110, 600);
        say(b, "1", State::Waiting, 120, 600);
        assert_eq!(all(&top, 130).iter().map(|x| x.state).collect::<Vec<_>>(), [State::Done, State::Working, State::Waiting]);
        // Repeating it keeps the time it began, a new state doesn't.
        say(a, "1", State::Working, 400, 10);
        assert_eq!(all(&top, 400)[1].since, 100);
        assert_eq!(all(&top, 1000).len(), 3);
        assert_eq!(all(&top, 1001).len(), 2, "it crashed, or it would have said something");
        say(a, "2", State::Waiting, 1100, 600);
        assert_eq!(all(&top, 1100)[0].since, 1100);
        assert_eq!(files(&top).count(), 2, "the old one is cleared away");
        tell(&top, a, "2", 1200, None).unwrap();
        tell(&top, a, "2", 1200, None).unwrap();
        assert_eq!(all(&top, 1200).len(), 1);
        // Something else in the folder does no harm, and stays.
        std::fs::write(top.join("agents/x.json"), "{").unwrap();
        assert_eq!((all(&top, 1200).len(), files(&top).count()), (1, 2));
        std::fs::remove_dir_all(&top).unwrap();
    }
}
