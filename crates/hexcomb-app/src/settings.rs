//! Hexcomb's own settings, the same for all projects. They are one file, and nothing else reads or writes it.
use crate::{Moved, disk};
use serde_json::{Value, json};
use std::{fs, io, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether the mouse may be used. Off, the terminal keeps it for its own selection.
    pub mouse: bool,
    /// Whether Hexcomb may get grammars and the reader by itself.
    pub downloads: bool,
    /// The agents' programs that the user has been asked about. Nobody is asked twice.
    pub(crate) asked: Vec<String>,
    /// How far the borders between the windows were moved.
    pub(crate) moved: Moved,
}

impl Settings {
    /// Reads them from the folder for Hexcomb's own files. What is missing or makes no sense is as at the start.
    pub(crate) fn read(state: Option<&Path>) -> Settings {
        let v = state.map(load).unwrap_or_default();
        let n = |k: &str| v["sizes"][k].as_i64().unwrap_or(0).clamp(-1000, 1000) as i16;
        Settings {
            mouse: v["mouse"].as_bool().unwrap_or(true),
            downloads: v["downloads"].as_bool().unwrap_or(true),
            asked: v["asked"].as_array().into_iter().flatten().filter_map(|a| Some(a.as_str()?.into())).collect(),
            moved: Moved {
                left: n("left"),
                git: n("git"),
                branches: n("branches"),
                files: n("files"),
                message: n("message"),
                details: n("details"),
            },
        }
    }
    pub(crate) fn keep(&self, state: &Path) -> io::Result<()> {
        let m = self.moved;
        let sizes = json!({
            "left": m.left, "git": m.git, "branches": m.branches, "files": m.files, "message": m.message, "details": m.details
        });
        store(state, &json!({ "mouse": self.mouse, "downloads": self.downloads, "asked": self.asked, "sizes": sizes }))
    }
}

/// Notes who the user has been asked about, without a Hexcomb that is open. Everything else stays as it is.
pub(crate) fn remember(state: &Path, more: impl Iterator<Item = String>) -> io::Result<()> {
    let mut asked = Settings::read(Some(state)).asked;
    asked.extend(more);
    asked.sort();
    asked.dedup();
    let mut v = load(state);
    v["asked"] = asked.into();
    store(state, &v)
}

fn load(state: &Path) -> Value {
    let v = fs::read(state.join("settings.json")).ok().and_then(|t| serde_json::from_slice(&t).ok());
    v.filter(Value::is_object).unwrap_or_else(|| json!({}))
}
fn store(state: &Path, v: &Value) -> io::Result<()> {
    fs::create_dir_all(state)?;
    disk::write(&state.join("settings.json"), v.to_string().as_bytes()).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    /// Older and newer versions of Hexcomb read this file as well, so it is compared to the letter.
    #[test]
    fn the_file_is_written_by_the_app_and_by_the_installer() {
        let d = std::env::temp_dir().join(format!("hexcomb-settings-{}", std::process::id()));
        let file = d.join("settings.json");
        let text = || fs::read_to_string(&file).unwrap();
        let asked = |who: &[&str]| remember(&d, who.iter().map(|w| w.to_string())).unwrap();
        let app = || App::new(d.clone(), None, Some(d.clone()), Default::default(), Default::default());
        asked(&["Codex"]);
        assert_eq!(text(), r#"{"asked":["Codex"]}"#);
        let mut a = app();
        a.settings.mouse = false;
        (a.windows.moved.left, a.windows.moved.details) = (3, -2);
        a.keep_settings();
        let sizes = r#""sizes":{"branches":0,"details":-2,"files":0,"git":0,"left":3,"message":0}}"#;
        assert_eq!(text(), format!(r#"{{"asked":["Codex"],"downloads":true,"mouse":false,{sizes}"#));
        asked(&["Codex", "Claude"]);
        assert_eq!(text(), format!(r#"{{"asked":["Claude","Codex"],"downloads":true,"mouse":false,{sizes}"#));
        let a = app();
        assert_eq!((a.settings.mouse, a.windows.moved.left, a.windows.moved.details), (false, 3, -2));

        // Whoever wrote this knew more, or less.
        fs::write(&file, r#"{"new":1,"sizes":{"left":5000,"git":"x"},"mouse":7}"#).unwrap();
        asked(&["Claude"]);
        assert_eq!(text(), r#"{"asked":["Claude"],"mouse":7,"new":1,"sizes":{"git":"x","left":5000}}"#);
        let mut a = app();
        assert_eq!((a.settings.mouse, a.windows.moved.left, a.windows.moved.git), (true, 1000, 0));
        a.keep_settings();
        assert!(text().starts_with(r#"{"asked":["Claude"],"downloads":true,"mouse":true,"sizes""#), "{}", text());
        fs::write(&file, "[1]").unwrap();
        asked(&["Claude"]);
        assert_eq!(text(), r#"{"asked":["Claude"]}"#);
        fs::remove_dir_all(&d).unwrap()
    }
}
