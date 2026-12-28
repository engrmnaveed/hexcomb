//! Finds files by name and text inside files, without keeping an index.
//!
//! Ignored files stay out of the way, as Git's own rules say. This crate must never write anything.
use grep_matcher::{Captures, LineTerminator, Match, Matcher};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkMatch};
use ignore::{WalkBuilder, WalkState};
use nucleo_matcher::{
    Config, Matcher as Fuzzy, Utf32Str,
    pattern::{CaseMatching, Normalization, Pattern},
};
use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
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
    /// The whole line, unless it is a very long one, and where `text` starts in it.
    pub whole: Option<String>,
    pub from: u32,
    /// How often the line has what is looked for. That can be more than `ranges` says.
    pub places: u32,
    /// Tells whether the line is still the same later on.
    pub print: u64,
}

/// Longer lines are not kept as a whole. Thousands of them would take a lot of memory.
const WHOLE: usize = 1000;

/// A number for a line without its line break. Another line has another one.
pub fn fingerprint(line: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    line.hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub hits: usize,
    pub files: usize,
    /// There was more, but the search stopped at the limit.
    pub more: bool,
}

fn matcher(q: &Query) -> Result<RegexMatcher, String> {
    let mut b = RegexMatcherBuilder::new();
    b.case_insensitive(!q.case).word(q.word).fixed_strings(!q.regex);
    // `^` and `$` are about each line. On Windows a line ends with two signs, and neither belongs to what is in it.
    b.multi_line(true).crlf(true);
    b.build(&q.text).map_err(|e| first_line(&e.to_string()))
}

/// Works out what a line becomes if something else takes the place of what a search finds in it. It changes no file.
pub struct Swap {
    m: RegexMatcher,
    with: String,
    /// In a pattern, `$1` or `${name}` stands for a part of what was found.
    parts: bool,
}

impl Swap {
    pub fn new(q: &Query, with: &str) -> Result<Self, String> {
        let m = matcher(q)?;
        if let Some(n) = q.regex.then(|| unknown_part(&m, with)).flatten() {
            let number = n.trim_end_matches(|c: char| !c.is_ascii_digit());
            let meant = !number.is_empty() && number != n;
            let mean = if meant { format!(". Did you mean ${{{number}}}{}", &n[number.len()..]) } else { String::new() };
            return Err(format!("The pattern has no part called ${n}{mean}"));
        }
        Ok(Swap { m, with: with.into(), parts: q.regex })
    }
    /// What goes from a line, and what comes there instead, in order. The line is without its line break.
    pub fn parts(&self, line: &[u8]) -> Vec<(Range<usize>, Vec<u8>)> {
        let mut out = vec![];
        let Ok(mut caps) = self.m.new_captures() else { return out };
        let _ = self.m.captures_iter(line, &mut caps, |c| {
            let Some(at) = c.get(0) else { return true };
            let mut new = vec![];
            if self.parts {
                c.interpolate(|name| self.m.capture_index(name), line, self.with.as_bytes(), &mut new)
            } else {
                new.extend(self.with.as_bytes())
            }
            out.push((at.start()..at.end(), new));
            true
        });
        out
    }
    /// The new line, and how many places in it are different. `None` if nothing in it was found.
    pub fn line(&self, line: &[u8]) -> Option<(Vec<u8>, usize)> {
        let parts = self.parts(line);
        let (mut out, mut from) = (Vec::with_capacity(line.len()), 0);
        for (at, new) in &parts {
            out.extend(&line[from..at.start]);
            out.extend(new);
            from = at.end
        }
        out.extend(&line[from..]);
        (!parts.is_empty()).then_some((out, parts.len()))
    }
}

/// A part that a replacement asks for, but the pattern doesn't have. It would leave nothing behind, and nobody would notice.
fn unknown_part(m: &RegexMatcher, with: &str) -> Option<String> {
    /// Notes which numbers are asked for.
    struct Asked(RefCell<Vec<usize>>);
    impl Captures for Asked {
        fn len(&self) -> usize {
            0
        }
        fn get(&self, i: usize) -> Option<Match> {
            self.0.borrow_mut().push(i);
            None
        }
    }
    let (asked, mut unknown) = (Asked(RefCell::default()), None);
    let mut named = |n: &str| {
        let i = m.capture_index(n);
        if i.is_none() && unknown.is_none() {
            unknown = Some(n.to_string())
        }
        i
    };
    asked.interpolate(&mut named, b"", with.as_bytes(), &mut vec![]);
    unknown.or_else(|| asked.0.into_inner().into_iter().find(|i| *i >= m.capture_count()).map(|i| i.to_string()))
}

/// Searches a text that is open, which may be different from its file.
pub fn lines(path: &str, text: &[String], q: &Query, limit: usize) -> Result<(Vec<Hit>, Total), String> {
    let m = matcher(q)?;
    let hits = text.iter().enumerate().filter(|(_, l)| m.is_match(l.as_bytes()).unwrap_or(false));
    let mut all: Vec<Hit> = hits.take(limit + 1).map(|(i, l)| hit(&m, path, i as u32 + 1, l)).collect();
    let more = all.len() > limit;
    all.truncate(limit);
    let total = Total { hits: all.len(), files: usize::from(!all.is_empty()), more };
    Ok((all, total))
}

/// Searches the contents of every file that isn't ignored. Matches arrive file by file while the search runs.
pub fn text(root: &Path, q: &Query, limit: usize, stop: &AtomicBool, found: impl Fn(Vec<Hit>) + Sync) -> Result<Total, String> {
    let m = matcher(q)?;
    let (hits, files, more) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(false));
    walk(root).max_filesize(Some(LARGEST)).build_parallel().run(|| {
        let mut s = SearcherBuilder::new()
            .line_terminator(LineTerminator::crlf())
            .line_number(true)
            .binary_detection(BinaryDetection::quit(0))
            .build();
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

fn hit(m: &RegexMatcher, path: &str, number: u32, line: &str) -> Hit {
    let (mut ranges, mut places) = (Vec::<(usize, usize)>::new(), 0);
    let _ = m.find_iter(line.as_bytes(), |r| {
        if ranges.len() < 50 {
            ranges.push((r.start(), r.end()))
        }
        places += 1;
        true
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
    Hit {
        path: path.into(),
        line: number,
        text: line[from..to].into(),
        ranges,
        whole: (line.len() <= WHOLE).then(|| line.into()),
        from: from as u32,
        places,
        print: fingerprint(line.as_bytes()),
    }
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
        let number = l.line_number().unwrap_or(0) as u32;
        self.out.push(hit(self.m, &self.path, number, line.trim_end_matches(['\n', '\r'])));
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
    fn an_open_text_is_searched_as_a_file_is() {
        let text: Vec<String> = ["fn tree() {}", "    // A Tree, two trees", ""].map(String::from).into();
        let (h, t) = lines("a.rs", &text, &q("tree"), 9).unwrap();
        assert_eq!((h.len(), h[1].line, h[1].text.as_str(), h[1].from), (2, 2, "// A Tree, two trees", 4));
        assert_eq!((h[1].whole.as_deref(), h[1].places, t.hits, t.more), (Some("    // A Tree, two trees"), 2, 2, false));
        // Of a long line only a part is kept, and enough to know it again.
        let long = "x".repeat(400) + &"tree ".repeat(200);
        let (h, _) = lines("a.rs", std::slice::from_ref(&long), &q("tree"), 9).unwrap();
        assert_eq!((h[0].whole.as_deref(), h[0].places, h[0].print), (None, 200, fingerprint(long.as_bytes())));
        assert!(h[0].text.len() <= 400 && h[0].ranges.len() <= 50);
        assert!(lines("a.rs", &text, &q("tree"), 1).unwrap().1.more);
    }

    #[test]
    fn a_line_ends_before_its_line_break_on_windows_too() {
        let d = project("crlf");
        std::fs::write(d.0.join("w.txt"), "one  \r\ntwo;\r\nthree \n").unwrap();
        let found = |t: &str| {
            let (h, _) = search(&d, Query { regex: true, ..q(t) }, 100);
            h.into_iter().filter(|h| h.path == "w.txt").map(|h| (h.line, h.places)).collect::<Vec<_>>()
        };
        assert_eq!((found(r"\s+$"), found(";$"), found("^two;$")), (vec![(1, 1), (3, 1)], vec![(2, 1)], vec![(2, 1)]));
        let end = Swap::new(&Query { regex: true, ..q(r"\s+$") }, "").unwrap();
        assert_eq!((end.line(b"one  "), end.line(b"two;")), (Some((b"one".to_vec(), 1)), None));
    }

    #[test]
    fn something_else_takes_the_place_of_what_was_found() {
        let swap = |q: Query, with: &str, line: &str| {
            let new = Swap::new(&q, with).unwrap().line(line.as_bytes());
            new.map(|(l, n)| (String::from_utf8(l).unwrap(), n))
        };
        let some = |l: &str, n: usize| Some((l.to_string(), n));
        assert_eq!(swap(q("tree"), "bush", "A Tree, two trees"), some("A bush, two bushs", 2));
        assert_eq!(swap(Query { case: true, ..q("tree") }, "bush", "A Tree"), None);
        assert_eq!(swap(Query { word: true, ..q("tree") }, "bush", "tree trees (tree)"), some("bush trees (bush)", 2));
        // In plain text, nothing has a second meaning. Neither what is looked for, nor what comes instead.
        assert_eq!(swap(q("a.b("), "$1\\n", "a.b(c) axb("), some("$1\\nc) axb(", 1));
        assert_eq!(swap(q("tree"), "", "tree house"), some(" house", 1));
        // In a pattern, a part of what was found can be used again.
        let pattern = |t: &str| Query { regex: true, case: true, ..q(t) };
        assert_eq!(swap(pattern(r"(\w+)\((\w+)\)"), "$2.$1()", "go(tree) go(bush)"), some("tree.go() bush.go()", 2));
        assert_eq!(swap(pattern(r"(?P<a>\w+)=1"), "${a}_x=2", "n=1"), some("n_x=2", 1));
        assert_eq!(swap(Query { word: true, ..pattern("(t)ree") }, "${1}_", "tree xtree"), some("t_ xtree", 1));
        assert_eq!(swap(pattern("(a)"), "$$1", "a"), some("$1", 1));
        // A part that isn't there would silently leave nothing behind.
        let wrong = |with: &str| Swap::new(&pattern("(a)(?P<b>b)"), with).err();
        assert_eq!(wrong("$1_"), Some("The pattern has no part called $1_. Did you mean ${1}_".into()));
        assert_eq!(
            (wrong("$3"), wrong("$c$1")),
            (Some("The pattern has no part called $3".into()), Some("The pattern has no part called $c".into()))
        );
        assert_eq!((wrong("$0 $1 $2 $b ${b}"), wrong("100 $")), (None, None));
        assert_eq!(swap(pattern("^"), "// ", "let a"), some("// let a", 1));
        assert_eq!(swap(pattern("ä+"), "ö", "bäär"), some("bör", 1));
        assert!(Swap::new(&pattern("("), "").is_err());
        // What isn't text stays as it is around the match.
        assert_eq!(Swap::new(&q("b"), "c").unwrap().line(b"a\xffb\xfe").unwrap().0, b"a\xffc\xfe");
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
