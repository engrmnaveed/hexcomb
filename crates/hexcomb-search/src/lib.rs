//! Finds files by name and text inside files, without keeping an index.
//!
//! Ignored files stay out of the way, as Git's own rules say. This crate must never write anything.
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkMatch};
use ignore::{WalkBuilder, WalkState};
use nucleo_matcher::{
    Config, Matcher as Fuzzy, Utf32Str,
    pattern::{CaseMatching, Normalization, Pattern},
};
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

/// Search uses a few threads at most, so the rest of the machine stays responsive.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4))
}

fn walk(root: &Path) -> WalkBuilder {
    let mut w = WalkBuilder::new(root);
    w.hidden(false).require_git(false).follow_links(false).threads(threads()).filter_entry(|e| e.file_name() != ".git");
    w
}

fn inside(root: &Path, p: &Path) -> Option<String> {
    let rel = p.strip_prefix(root).ok()?.to_str()?;
    Some(if cfg!(windows) { rel.replace('\\', "/") } else { rel.to_string() })
}

/// Many file names in one block of memory.
#[derive(Clone, Debug, Default)]
pub struct Names {
    text: String,
    ends: Vec<u32>,
}

impl Names {
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        let mut n = Names::default();
        for s in names {
            n.text.push_str(&s);
            n.ends.push(n.text.len() as u32);
        }
        n.text.shrink_to_fit();
        n.ends.shrink_to_fit();
        n
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    pub fn get(&self, i: usize) -> &str {
        let from = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.text[from..self.ends[i] as usize]
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        (0..self.len()).map(|i| self.get(i))
    }
}

/// Every file in a project that isn't ignored, in order.
pub fn files(root: &Path, stop: &AtomicBool) -> Names {
    let all = Mutex::new(vec![]);
    walk(root).build_parallel().run(|| {
        let (mut found, all) = (Batch { items: vec![], all: &all }, &all);
        let _ = all;
        Box::new(move |e| {
            if let Ok(e) = e
                && e.file_type().is_some_and(|t| !t.is_dir())
                && let Some(p) = inside(root, e.path())
            {
                found.items.push(p);
            }
            if stop.load(Relaxed) { WalkState::Quit } else { WalkState::Continue }
        })
    });
    let mut all = all.into_inner().unwrap();
    all.sort_unstable();
    Names::new(all)
}

/// Collects on one thread and hands everything over when that thread is done.
struct Batch<'a> {
    items: Vec<String>,
    all: &'a Mutex<Vec<String>>,
}
impl Drop for Batch<'_> {
    fn drop(&mut self) {
        self.all.lock().unwrap().append(&mut self.items);
    }
}

/// Ranks names against typed letters, best first, and says which letters matched.
pub struct Ranker(Fuzzy);

impl Default for Ranker {
    fn default() -> Self {
        Ranker(Fuzzy::new(Config::DEFAULT.match_paths()))
    }
}

impl Ranker {
    pub fn rank<'a>(&mut self, names: impl Iterator<Item = &'a str>, typed: &str, limit: usize) -> Vec<usize> {
        let pattern = Pattern::parse(typed, CaseMatching::Smart, Normalization::Smart);
        let mut buf = vec![];
        let mut hits: Vec<(std::cmp::Reverse<u32>, usize, usize)> = names
            .enumerate()
            .filter_map(|(i, n)| {
                let score = pattern.score(Utf32Str::new(n, &mut buf), &mut self.0)?;
                // A match in the file's own name beats one spread over its folders.
                let base = n.rsplit('/').next().unwrap_or(n);
                let own = if typed.is_empty() { 0 } else { pattern.score(Utf32Str::new(base, &mut buf), &mut self.0).unwrap_or(0) };
                Some((std::cmp::Reverse(score + own), n.len(), i))
            })
            .collect();
        hits.sort_unstable();
        hits.truncate(limit);
        hits.into_iter().map(|h| h.2).collect()
    }

    /// Which characters of a name matched, counted from 0.
    pub fn letters(&mut self, name: &str, typed: &str) -> Vec<u32> {
        let (mut buf, mut out) = (vec![], vec![]);
        Pattern::parse(typed, CaseMatching::Smart, Normalization::Smart).indices(Utf32Str::new(name, &mut buf), &mut self.0, &mut out);
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub regex: bool,
    pub case: bool,
    pub word: bool,
}

/// One line that matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    /// Counted from 1.
    pub line: u32,
    pub text: String,
    /// Which bytes of `text` matched.
    pub ranges: Vec<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub hits: usize,
    pub files: usize,
    /// There was more, but the search stopped at the limit.
    pub more: bool,
}

/// Searches the contents of every file that isn't ignored. Matches arrive file by file while the search runs.
pub fn text(root: &Path, q: &Query, limit: usize, stop: &AtomicBool, found: impl Fn(Vec<Hit>) + Sync) -> Result<Total, String> {
    let mut b = RegexMatcherBuilder::new();
    let m = b
        .case_insensitive(!q.case)
        .word(q.word)
        .fixed_strings(!q.regex)
        .line_terminator(Some(b'\n'))
        .build(&q.text)
        .map_err(|e| first_line(&e.to_string()))?;
    let (hits, files, more) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(false));
    walk(root).max_filesize(Some(LARGEST)).build_parallel().run(|| {
        let mut s = SearcherBuilder::new().line_number(true).binary_detection(BinaryDetection::quit(0)).build();
        let (m, hits, files, more, found) = (&m, &hits, &files, &more, &found);
        Box::new(move |e| {
            if stop.load(Relaxed) || more.load(Relaxed) {
                return WalkState::Quit;
            }
            if let Ok(e) = e
                && e.file_type().is_some_and(|t| t.is_file())
                && let Some(path) = inside(root, e.path())
            {
                let mut c = Collect { m, path, out: vec![], left: limit.saturating_sub(hits.load(Relaxed)), stop };
                if s.search_path(m, e.path(), &mut c).is_ok() && !c.out.is_empty() {
                    let before = hits.fetch_add(c.out.len(), Relaxed);
                    if before + c.out.len() >= limit {
                        more.store(true, Relaxed);
                        c.out.truncate(limit.saturating_sub(before));
                    }
                    files.fetch_add(1, Relaxed);
                    found(c.out);
                }
            }
            WalkState::Continue
        })
    });
    Ok(Total { hits: hits.into_inner().min(limit), files: files.into_inner(), more: more.into_inner() })
}

/// Reads every file that isn't ignored, is `wanted`, and contains this whole word somewhere that `counts`: it gets the path and
/// the text before the word. Several threads hand over what they find.
pub fn with_word(
    root: &Path,
    word: &str,
    largest: u64,
    stop: &[&AtomicBool],
    wanted: impl Fn(&str) -> bool + Sync,
    counts: impl Fn(&str, &[u8]) -> bool + Sync,
    found: impl Fn(String, String) + Sync,
) {
    let finder = memchr::memmem::Finder::new(word);
    walk(root).max_filesize(Some(largest)).build_parallel().run(|| {
        let (finder, wanted, counts, found) = (&finder, &wanted, &counts, &found);
        Box::new(move |e| {
            if stop.iter().any(|s| s.load(Relaxed)) {
                return WalkState::Quit;
            }
            if let Ok(e) = e
                && e.file_type().is_some_and(|t| t.is_file())
                && let Some(path) = inside(root, e.path()).filter(|p| wanted(p))
                && let Ok(bytes) = std::fs::read(e.path())
                && finder.find_iter(&bytes).any(|i| is_word(&bytes, i, word.len()) && counts(&path, &bytes[..i]))
                && let Ok(text) = String::from_utf8(bytes)
            {
                found(path, text)
            }
            WalkState::Continue
        })
    });
}

fn is_word(b: &[u8], i: usize, len: usize) -> bool {
    let part = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c >= 0x80);
    !part(i.checked_sub(1).and_then(|j| b.get(j))) && !part(b.get(i + len))
}

const LARGEST: u64 = 20 << 20;

/// Reports only the part of a pattern error a person needs.
fn first_line(e: &str) -> String {
    e.lines()
        .rev()
        .find(|l| l.starts_with("error:"))
        .map_or(e.lines().next().unwrap_or("This pattern is not valid"), |l| l.trim_start_matches("error: "))
        .to_string()
}

struct Collect<'a> {
    m: &'a RegexMatcher,
    path: String,
    out: Vec<Hit>,
    left: usize,
    stop: &'a AtomicBool,
}

impl Sink for Collect<'_> {
    type Error = std::io::Error;
    fn matched(&mut self, _: &Searcher, l: &SinkMatch) -> Result<bool, Self::Error> {
        let line = String::from_utf8_lossy(l.bytes());
        let line = line.trim_end_matches(['\n', '\r']);
        let mut ranges: Vec<(usize, usize)> = vec![];
        let _ = self.m.find_iter(line.as_bytes(), |r| {
            ranges.push((r.start(), r.end()));
            ranges.len() < 50
        });
        // Long lines are cut down to the part around the first match.
        let first = ranges.first().map_or(0, |r| r.0);
        let lead = line.len() - line.trim_start().len();
        let from = line.floor_char_boundary(if first > 160 { first - 60 } else { lead.min(first) });
        let to = line.ceil_char_boundary((from + 400).min(line.len()));
        let ranges = ranges
            .iter()
            .filter(|r| r.0 >= from && r.0 < to)
            .map(|r| ((r.0 - from) as u32, (r.1.min(to) - from) as u32))
            .filter(|r| r.1 > r.0)
            .collect();
        self.out.push(Hit { path: self.path.clone(), line: l.line_number().unwrap_or(0) as u32, text: line[from..to].to_string(), ranges });
        Ok(self.out.len() < self.left && !self.stop.load(Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn project(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("hexcomb-search-{name}-{}", std::process::id()));
        for (p, t) in [
            (".gitignore", "/build\n*.log\n"),
            ("src/tree.rs", "fn tree() {}\n    // A Tree, two trees\n"),
            ("src/deep/leaf.rs", "leaf\n"),
            ("build/out.rs", "tree\n"),
            ("x.log", "tree\n"),
            (".hidden/tree.txt", "a tree\r\n"),
            (".git/config", "tree\n"),
            ("data.bin", "tree\0tree\n"),
        ] {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        Temp(d)
    }

    fn search(d: &Temp, q: Query, limit: usize) -> (Vec<Hit>, Total) {
        let all = Mutex::new(vec![]);
        let t = text(&d.0, &q, limit, &AtomicBool::new(false), |h| all.lock().unwrap().extend(h)).unwrap();
        let mut all = all.into_inner().unwrap();
        all.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        (all, t)
    }

    fn q(text: &str) -> Query {
        Query { text: text.into(), ..Query::default() }
    }

    #[test]
    fn ignored_files_stay_out_of_the_way() {
        let d = project("files");
        assert_eq!(
            files(&d.0, &AtomicBool::new(false)).iter().collect::<Vec<_>>(),
            [".gitignore", ".hidden/tree.txt", "data.bin", "src/deep/leaf.rs", "src/tree.rs"]
        );
    }

    #[test]
    fn text_search_finds_lines_and_marks_the_match() {
        let d = project("text");
        let (h, t) = search(&d, q("tree"), 100);
        assert_eq!(
            h.iter().map(|h| (h.path.as_str(), h.line)).collect::<Vec<_>>(),
            [(".hidden/tree.txt", 1), ("src/tree.rs", 1), ("src/tree.rs", 2)]
        );
        assert_eq!((t.hits, t.files, t.more), (3, 2, false));
        assert_eq!((h[2].text.as_str(), h[2].ranges.clone()), ("// A Tree, two trees", vec![(5, 9), (15, 19)]));
        assert_eq!(h[0].text, "a tree");
        assert_eq!(search(&d, Query { case: true, word: true, ..q("Tree") }, 100).0.len(), 1);
        assert_eq!(search(&d, Query { regex: true, ..q(r"^fn \w+\(") }, 100).0.len(), 1);
        assert_eq!(search(&d, q("tree() {"), 100).0.len(), 1, "special characters are plain text unless asked");
        assert!(search(&d, q("tree"), 2).1.more);
        assert!(text(&d.0, &Query { regex: true, ..q("(") }, 9, &AtomicBool::new(false), |_| {}).unwrap_err().contains("unclosed group"));
    }

    #[test]
    fn files_with_a_word_need_the_whole_word_in_a_place_that_counts() {
        let d = project("word");
        let with = |word: &str, counts: fn(&str, &[u8]) -> bool| {
            let all = Mutex::new(vec![]);
            with_word(&d.0, word, 1000, &[], |p| p.ends_with(".rs"), counts, |p, _| all.lock().unwrap().push(p));
            let mut all = all.into_inner().unwrap();
            all.sort();
            all
        };
        assert_eq!(with("tree", |_, _| true), ["src/tree.rs"], "neither ignored files nor other kinds");
        assert_eq!(with("tre", |_, _| true), [""; 0]);
        assert_eq!(with("tree", |_, before| before.ends_with(b"let ")), [""; 0]);
    }

    #[test]
    fn ranking_prefers_the_file_name() {
        let names = ["src/tree/other.rs", "src/store/tree.rs", "docs/three_rows_extra_entries.md", "readme"];
        let mut r = Ranker::default();
        assert_eq!(r.rank(names.into_iter(), "tree", 9)[0], 1);
        assert_eq!(r.rank(names.into_iter(), "storetree", 9), [1]);
        assert_eq!(r.rank(names.into_iter(), "", 2).len(), 2);
        assert_eq!(r.letters("src/store/tree.rs", "tree"), [10, 11, 12, 13]);
    }
}
