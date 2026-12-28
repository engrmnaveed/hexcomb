//! Two versions of a file side by side, and the three behind a conflict.
use super::*;

/// The syntax errors in the new version that the old one didn't have. `None` if nobody can say that now.
pub(super) fn new_mistakes(g: &Grammars, old: &str, new: &str, language: Language) -> Option<Vec<Mistake>> {
    leads::fresh(g, Some(old), new, language, g.mistakes(new, language)?)
}

/// Puts the two versions of a file side by side.
pub(super) fn compare(repo: &Repo, g: &Grammars, source: &Source, f: &FileChange, stop: &AtomicBool) -> Compared {
    let mut c = Compared::default();
    let r = repo.reader();
    let folder = match source {
        Source::Review { folder, .. } => folder.clone(),
        Source::Work => Some(repo.root().to_path_buf()),
        Source::Commit { .. } => None,
    };
    let place = folder.filter(|_| f.new.is_none() && f.kind != Kind::Deleted).map(|d| d.join(&f.path));
    // Databases and spreadsheets may be larger, because only what differs is kept. Those on the disk are never read here.
    let kind = place.as_ref().and_then(|p| tables::kind_of(&f.path, p));
    let most = if kind.is_some() || hexcomb_tables::Kind::likely(&f.path) { tables::LARGEST } else { hexcomb_git::LARGEST_FILE };
    let old = f.old.map_or(Ok(vec![]), |i| stored(&r, i, f.old_mode, most));
    let new = match (f.new, &place) {
        (Some(i), _) if f.kind != Kind::Deleted => stored(&r, i, f.new_mode, most),
        (_, Some(p)) if kind.is_none() => on_disk(p),
        _ => Ok(vec![]),
    };
    let mark = |what: &[u8]| vec![Print::of(&f.path, &[what])];
    let stamped = || mark(format!("{:?}{:?}", f.new, place.as_ref().map(|p| disk::stamp(p))).as_bytes());
    let (mut old, mut new) = match (old, new) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            c.prints = stamped();
            c.why = Some(e);
            return c;
        }
    };
    if most > hexcomb_git::LARGEST_FILE {
        // Git LFS keeps large files beside the repository, and only a note about each one in it.
        [&mut old, &mut new].into_iter().for_each(|b| from_lfs(repo.common(), b, most))
    }
    let kinds = (hexcomb_tables::Kind::of(&f.path, &old), kind.or_else(|| hexcomb_tables::Kind::of(&f.path, &new)));
    let both = (kinds.0.is_some() || old.is_empty())
        && (kinds.1.is_some() || new.is_empty())
        && kinds.0.is_none_or(|k| kinds.1.is_none_or(|l| k == l));
    if let Some(k) = kinds.0.or(kinds.1).filter(|_| both) {
        c.prints = stamped();
        if !Part::Reader.is_here(g) {
            c.needs_reader = true;
            c.why = Some(format!("This is a {}.", k.name().to_lowercase()));
            return c;
        }
        let version = |b: &mut Vec<u8>| if b.is_empty() { Version::Nothing } else { Version::Stored(std::mem::take(b)) };
        let new = match &place {
            Some(p) if kind.is_some() => {
                if let Some(size) = std::fs::metadata(p).ok().map(|m| m.len()).filter(|n| *n > tables::LARGEST) {
                    c.why = Some(format!("This file is too large to compare: {}.", size_of(size)));
                    return c;
                }
                Version::OnDisk(p.to_string_lossy().into_owned())
            }
            _ => version(&mut new),
        };
        match tables::compare(g, k, &f.path, version(&mut old), new, stop) {
            Ok(p) => {
                (c.old, c.new) = (Text::new(p.old.text.as_str()), Text::new(p.new.text.as_str()));
                if p.changes.is_empty() {
                    c.why = Some("What is in the tables is the same. Only the way it is stored has changed.".into())
                } else {
                    c.prints = p.prints.clone();
                    c.changes = p.changes.clone()
                }
                if *source == Source::Work {
                    let on = repo.status(repo.root()).ok().is_some_and(|s| s.iter().any(|s| s.path == f.path && s.staged && !s.unstaged));
                    c.staged = vec![on; c.changes.len()]
                }
                c.papers = Some(Box::new(p))
            }
            Err(e) => c.why = Some(e),
        }
        return c;
    }
    if let (Some(p), true) = (&place, kind.is_some()) {
        match on_disk(p) {
            Ok(b) => new = b,
            Err(e) => {
                (c.why, c.prints) = (Some(e), stamped());
                return c;
            }
        }
    }
    if disk::is_binary(&old) || disk::is_binary(&new) {
        c.prints = mark(&new);
        c.why = Some(format!("This is a binary file. It went from {} to {}.", size_of(old.len() as u64), size_of(new.len() as u64)));
        return c;
    }
    c.old = Text::new(String::from_utf8_lossy(&old));
    let new = String::from_utf8_lossy(&new).into_owned();
    c.new = Text::new(if f.new.is_none() { comparable(&c.old, new) } else { new });
    if *source == Source::Work {
        // Which version would be committed?
        let ready = repo.status(repo.root()).ok().and_then(|s| s.into_iter().find(|s| s.path == f.path)).filter(|s| s.staged);
        c.index =
            ready.map(|s| s.index.map(|i| Text::new(r.blob(i).ok().map_or(String::new(), |b| String::from_utf8_lossy(&b).into_owned()))));
    }
    c.find_changes(f, *source == Source::Work);
    c
}

/// Files checked out with Windows line endings are stored without them. That isn't a change.
pub(crate) fn comparable(old: &Text, new: String) -> String {
    if old.lines() > 0 && !old.raw().contains('\r') && new.contains('\r') { new.replace("\r\n", "\n") } else { new }
}

impl Compared {
    /// Works out what differs between the two texts, and in the working folder, what of that is ticked for the next commit.
    pub(crate) fn find_changes(&mut self, f: &FileChange, work: bool) {
        let c = self;
        let mark = |what: &[u8]| vec![Print::of(&f.path, &[what])];
        c.changes = changes(&c.old, &c.new);
        c.prints = prints(&f.path, &c.old, &c.new, &c.changes);
        c.why = None;
        if c.changes.is_empty() {
            c.why = Some(match (&f.was, f.kind) {
                (Some(w), _) => format!("Renamed from {w}, with nothing else changed."),
                (_, Kind::Added | Kind::New) => "A new, empty file.".into(),
                (_, Kind::Deleted) => "An empty file that was deleted.".into(),
                _ if f.old_mode != f.new_mode => {
                    format!("Only the file's permissions changed, from {:o} to {:o}.", f.old_mode & 0o777, f.new_mode & 0o777)
                }
                _ => "There is nothing left to compare.".into(),
            });
            c.prints = mark(format!("{:?}{}{}", f.was, f.old_mode, f.new_mode).as_bytes());
        }
        if !work {
            return;
        }
        let nothing = Text::default();
        let (texts, gone) = match &c.index {
            None => (&c.old, false),
            Some(t) => (t.as_ref().unwrap_or(&nothing), t.is_none()),
        };
        let ready = changes(&c.old, texts);
        let same = |a: &Change| ready.iter().any(|b| a.old == b.old && c.new.slice(a.new.clone()) == texts.slice(b.new.clone()));
        c.staged = c.changes.iter().map(same).collect();
        c.mixed = !gone && ready.len() != c.staged.iter().filter(|s| **s).count()
    }
}

/// Reads the versions behind a conflict. What isn't text can only be taken as a whole.
pub(super) fn three(repo: &Repo, path: &str, s: &Stages) -> Result<Ready, String> {
    let r = repo.reader();
    let mut read = [s.base, s.ours, s.theirs].into_iter().map(|v| {
        let b = v.map_or(Ok(vec![]), |(_, id)| words(r.blob(id)))?;
        if disk::is_binary(&b) {
            return Err("This is a binary file, so only one whole version can stay.".to_string());
        }
        String::from_utf8(b).map(Text::new).map_err(|_| "This file isn't UTF-8 text, so only one whole version can stay.".to_string())
    });
    let mut next = || read.next().unwrap();
    let (base, ours, theirs) = (next()?, next()?, next()?);
    let now = std::fs::read(repo.root().join(path)).unwrap_or_default();
    let settled = !now.split(|b| *b == b'\n').any(|l| l.starts_with(b"<<<<<<<"));
    Ok(Ready { merge: Merge::new(base, ours, theirs), settled })
}

fn size_of(n: u64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1 << 20 {
        format!("{} KB", n >> 10)
    } else {
        format!("{:.1} MB", n as f64 / 1048576.0)
    }
}

fn stored(r: &hexcomb_git::Reader, id: Id, mode: u32, most: u64) -> Result<Vec<u8>, String> {
    // A submodule is stored as the id of a commit in another repository.
    if mode == 0o160000 {
        return Ok(format!("Submodule at commit {id}\n").into_bytes());
    }
    words(r.blob_up_to(id, most))
}

/// Puts the real file in the place of a note from Git LFS, if it is on this computer.
fn from_lfs(git: &Path, b: &mut Vec<u8>, most: u64) {
    let note = std::str::from_utf8(b).ok().filter(|t| t.len() < 1024 && t.starts_with("version https://git-lfs.github.com/spec/"));
    let id = note.and_then(|t| t.lines().find_map(|l| l.strip_prefix("oid sha256:")));
    let Some(id) = id.filter(|i| i.len() == 64 && i.bytes().all(|b| b.is_ascii_hexdigit())) else { return };
    let real = git.join("lfs/objects").join(&id[..2]).join(&id[2..4]).join(id);
    if std::fs::metadata(&real).is_ok_and(|m| m.len() <= most)
        && let Ok(r) = std::fs::read(real)
    {
        *b = r
    }
}

fn on_disk(p: &Path) -> Result<Vec<u8>, String> {
    let m = match std::fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    if m.is_symlink() {
        return std::fs::read_link(p).map(|t| t.to_string_lossy().into_owned().into_bytes()).map_err(|e| e.to_string());
    }
    if m.is_dir() {
        return Ok(b"A folder with its own repository\n".to_vec());
    }
    if !m.is_file() {
        return Err("This is not a regular file".into());
    }
    if m.len() > hexcomb_git::LARGEST_FILE {
        return Err("This file is too large to show".into());
    }
    std::fs::read(p).map_err(|e| e.to_string())
}
