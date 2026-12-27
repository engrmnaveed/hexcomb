//! What Hexcomb gets by itself when a project needs it, and where that is kept.
use hexcomb_code::Grammars;
use hexcomb_tables::VERSION;
use hexcomb_text::Pack;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Grammar(Pack),
    /// Shows and compares databases and spreadsheets.
    Reader,
}
impl Part {
    /// Its name in files and addresses.
    pub fn id(self) -> &'static str {
        match self {
            Part::Grammar(p) => p.id(),
            Part::Reader => "reader",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Part::Grammar(p) => p.name(),
            Part::Reader => "a reader for databases and spreadsheets",
        }
    }
    /// Where its program belongs. The grammars have a folder for their version. The reader lies beside such folders and has its own
    /// version in its name, so each can change without the other.
    pub fn program(self, g: &Grammars) -> Option<PathBuf> {
        match self {
            Part::Grammar(p) => g.program(p),
            Part::Reader => Some(g.folder()?.with_file_name(format!("reader-{VERSION}{}", std::env::consts::EXE_SUFFIX))),
        }
    }
    pub fn is_here(self, g: &Grammars) -> bool {
        self.program(g).is_some_and(|p| p.is_file())
    }
}

/// Up to 0.8.6, the reader lay among the grammars. Whoever has it already must not have to get it again.
pub(crate) fn move_the_reader(g: &Grammars) {
    let Some(new) = Part::Reader.program(g).filter(|p| !p.exists()) else { return };
    let old = new.with_file_name("1").join(new.file_name().unwrap_or_default());
    if fs::rename(old, &new).is_ok() {
        forget_older_readers(&new)
    }
}
/// Removes readers from before this one, also from where they were kept up to 0.8.6.
pub(crate) fn forget_older_readers(now: &Path) {
    let version = |p: &Path| p.file_stem()?.to_str()?.strip_prefix("reader-")?.parse::<u32>().ok();
    for folder in now.parent().into_iter().chain([now.with_file_name("1").as_path()]) {
        for f in fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| version(f).is_some_and(|v| v < VERSION))
        {
            let _ = fs::remove_file(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// What is in a folder and in those inside it.
    fn all(d: &Path) -> Vec<String> {
        let mut out = vec![];
        for f in fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
            let name = f.file_name().unwrap().to_str().unwrap().to_string();
            if f.is_dir() { out.extend(all(&f).into_iter().map(|n| format!("{name}/{n}"))) } else { out.push(name) }
        }
        out.sort();
        out
    }
    #[test]
    fn the_reader_that_is_here_already_is_kept() {
        let top = std::env::temp_dir().join(format!("hexcomb-packs-{}", std::process::id()));
        let exe = std::env::consts::EXE_SUFFIX;
        let name = |v: u32| format!("reader-{v}{exe}");
        let put = |f: String, text: &str| {
            let f = top.join(f);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, text).unwrap()
        };
        // As 0.8.6 left it, after 0.8.5.
        put(format!("1/{}", name(VERSION)), "the reader");
        put(format!("1/{}", name(VERSION - 1)), "an older one");
        put(format!("1/kotlin{exe}"), "a grammar");
        let g = Grammars::new(Some(top.join("1")));
        move_the_reader(&g);
        assert_eq!(all(&top), [format!("1/kotlin{exe}"), name(VERSION)]);
        assert!(Part::Reader.is_here(&g) && Part::Grammar(Pack::Kotlin).is_here(&g));
        // Another start changes nothing. Neither does a new version of the grammars, whose folder is another one.
        move_the_reader(&g);
        let newer = Grammars::new(Some(top.join("2")));
        move_the_reader(&newer);
        assert!(Part::Reader.is_here(&newer) && !Part::Grammar(Pack::Kotlin).is_here(&newer));
        fs::remove_dir_all(top.join("1")).unwrap();
        assert_eq!(fs::read_to_string(Part::Reader.program(&newer).unwrap()).unwrap(), "the reader");
        // Somebody who comes from an older version gets the new reader, and then the old ones go, but no newer one.
        put(format!("1/{}", name(VERSION - 1)), "an older one");
        put(name(VERSION - 1), "another older one");
        put(name(VERSION + 1), "a newer one");
        forget_older_readers(&Part::Reader.program(&newer).unwrap());
        assert_eq!(all(&top), [name(VERSION), name(VERSION + 1)]);
        fs::remove_dir_all(&top).unwrap()
    }
}
