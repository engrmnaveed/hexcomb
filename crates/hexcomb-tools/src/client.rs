//! One running tool, and the questions it can be asked.
use crate::{Found, Tool, id_of};
use hexcomb_text::Language;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering::Relaxed},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Something a tool says about a piece of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    /// The bytes it is about, within its first line.
    pub at: Range<usize>,
    pub weight: Weight,
    pub what: String,
    /// The tool's own name for this kind of problem.
    pub code: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    Error,
    Warning,
    /// Code that nothing needs.
    Unused,
}

/// A place that a name leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    /// The path within the project, or `None` if it is outside.
    pub path: Option<String>,
    pub file: PathBuf,
    pub line: usize,
    /// The bytes of the name within its line.
    pub at: Range<usize>,
}

/// No message is larger than this, so a larger number means that something is broken.
const LARGEST: usize = 256 << 20;
/// How long an answer may take. The first one can wait for a whole project to be read.
const PATIENCE: Duration = Duration::from_secs(120);

#[derive(Default)]
struct State {
    /// Answers that have come, by the number of their question. Only expected ones are kept.
    answers: HashMap<i64, Option<Value>>,
    /// What it does right now that takes a while, such as reading the project.
    busy: HashSet<String>,
    /// Whether it was done with that at least once.
    was_done: bool,
    /// Whether Rust's tool has read everything. It says so itself.
    quiet: bool,
    /// Why it can't work as it should, in its own words.
    trouble: Option<String>,
    /// Errors in files that a tool sends when it wants to, and the version of the text that they are about.
    sent: HashMap<PathBuf, (i64, Value)>,
    gone: bool,
}
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    came: Condvar,
}

pub struct Client {
    pub tool: Tool,
    pub root: PathBuf,
    child: Mutex<Child>,
    /// Messages on their way. A thread of its own writes them, so a tool that is slow to read never holds anyone up.
    to: Sender<Value>,
    shared: Arc<Shared>,
    next: AtomicI64,
    started: Instant,
    /// Files whose text the tool has from us and not from the disk.
    open: Mutex<HashMap<String, Opened>>,
    /// How often other files changed.
    changes: AtomicI64,
    /// Settings files that it should read in another way than they are on the disk.
    settings: Mutex<Vec<String>>,
    /// Whether positions in a line are counted in bytes, as here, or in the units of UTF-16.
    bytes: bool,
    /// Whether Rust's tool had to start without the packages from elsewhere.
    alone: bool,
}

struct Opened {
    version: i64,
    text: String,
    /// How often other files had changed when the tool last looked at this one.
    changes: i64,
}

impl Client {
    /// Starts a tool for a folder and waits until it can be asked.
    pub fn start(tool: Tool, found: &Found, root: &Path, stop: &AtomicBool) -> Result<Client, String> {
        let mut c = Command::new(&found.program);
        c.args(tool.args()).args(&found.args).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        for (k, v) in &found.settings {
            c.env(k, v);
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        // Linux doesn't start a file that someone may still write to. Right after a download, that can be another program that Hexcomb
        // started at the same moment. It lets go of the file almost at once.
        let mut tries = 0;
        let child = loop {
            match c.spawn() {
                Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && tries < 100 => tries += 1,
                r => break r,
            }
            thread::sleep(Duration::from_millis(10))
        };
        let mut child = child.map_err(|e| format!("it could not be started: {e}"))?;
        let pipes = (child.stdin.take(), child.stdout.take());
        let (Some(mut stdin), Some(stdout)) = pipes else { return Err("it could not be started".into()) };

        let (to, messages) = channel::<Value>();
        thread::spawn(move || {
            for m in messages {
                let body = m.to_string();
                let sent = write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| stdin.flush());
                if sent.is_err() {
                    break;
                }
            }
        });
        let shared: Arc<Shared> = Arc::default();
        let (back, seen) = (to.clone(), shared.clone());
        thread::spawn(move || {
            listen(BufReader::new(stdout), &seen, &back);
            seen.state.lock().unwrap().gone = true;
            seen.came.notify_all()
        });

        let mut c = Client {
            tool,
            root: root.to_path_buf(),
            child: Mutex::new(child),
            to,
            shared,
            next: AtomicI64::new(1),
            started: Instant::now(),
            open: Mutex::default(),
            changes: AtomicI64::new(0),
            settings: Mutex::default(),
            bytes: false,
            alone: crate::rust::is_alone(&found.options),
        };
        let here = address(root);
        let r = c.ask(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": here,
                "workspaceFolders": [{ "uri": here, "name": root.file_name().map_or("project".into(), |n| n.to_string_lossy()) }],
                "capabilities": {
                    "general": { "positionEncodings": ["utf-8", "utf-16"] },
                    "workspace": { "configuration": true, "workspaceFolders": true, "didChangeWatchedFiles": { "dynamicRegistration": true } },
                    "textDocument": {
                        "synchronization": {},
                        "definition": { "linkSupport": true },
                        "references": {},
                        "diagnostic": { "dynamicRegistration": tool == Tool::Swift, "tagSupport": { "valueSet": [1] } },
                        "publishDiagnostics": { "tagSupport": { "valueSet": [1] }, "versionSupport": true },
                    },
                    "window": { "workDoneProgress": tool.tells_progress() },
                    "experimental": { "serverStatusNotification": tool == Tool::Rust },
                },
                "initializationOptions": found.options,
            }),
            PATIENCE,
            stop,
        )?;
        let can = &r["capabilities"];
        c.bytes = can["positionEncoding"] == "utf-8";
        for (what, key) in [("errors", "diagnosticProvider"), ("definitions", "definitionProvider"), ("usages", "referencesProvider")] {
            // Swift's tool says that it knows errors only after a file is open, and clangd sends them.
            let later = matches!(tool, Tool::Swift | Tool::Cpp) && what == "errors";
            if matches!(can[key], Value::Null | Value::Bool(false)) && !later {
                return Err(format!("this version can't be asked for {what}"));
            }
        }
        c.tell("initialized", json!({}));
        Ok(c)
    }

    /// Whether it is still reading the project, so it doesn't know every place where a name is used.
    pub fn busy(&self) -> bool {
        let (busy, quiet) = {
            let s = self.shared.state.lock().unwrap();
            (!s.busy.is_empty(), s.quiet)
        };
        busy || self.is_new() || self.tool == Tool::Rust && !quiet
    }
    /// Whether it has yet to read the project for the first time. If it says nothing about that for a while, there was nothing to read.
    fn is_new(&self) -> bool {
        let s = self.shared.state.lock().unwrap();
        if self.tool == Tool::Rust {
            return !s.was_done;
        }
        self.tool.tells_progress() && !s.was_done && (!s.busy.is_empty() || self.started.elapsed() < Duration::from_secs(20))
    }
    /// Why it can't work as it should, if it says so.
    pub fn trouble(&self) -> Option<String> {
        if self.alone {
            let why = "packages can't be looked up without changing Cargo.lock. Rust 1.97 or newer can do that";
            return Some(why.into());
        }
        self.shared.state.lock().unwrap().trouble.clone()
    }
    pub fn gone(&self) -> bool {
        self.shared.state.lock().unwrap().gone
    }
    /// How much memory it takes right now, in bytes.
    pub fn memory(&self) -> Option<u64> {
        crate::memory_of(&self.child.lock().unwrap())
    }

    fn tell(&self, method: &str, about: Value) {
        let _ = self.to.send(json!({ "jsonrpc": "2.0", "method": method, "params": about }));
    }
    fn ask(&self, method: &str, about: Value, most: Duration, stop: &AtomicBool) -> Result<Value, String> {
        for _ in 0..5 {
            let mut a = self.ask_once(method, about.clone(), most, stop)?;
            let Some(e) = a.get_mut("error").map(Value::take).filter(|e| !e.is_null()) else { return Ok(a["result"].take()) };
            // The project changed while the tool was thinking. It wants to be asked again.
            if !matches!(e["code"].as_i64(), Some(-32801 | -32802)) {
                return Err(e["message"].as_str().unwrap_or("it gave no reason").to_string());
            }
            thread::sleep(Duration::from_millis(100))
        }
        Err("the project changes too quickly".into())
    }
    fn ask_once(&self, method: &str, about: Value, most: Duration, stop: &AtomicBool) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Relaxed);
        self.shared.state.lock().unwrap().answers.insert(id, None);
        let _ = self.to.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": about }));
        let started = Instant::now();
        let mut s = self.shared.state.lock().unwrap();
        let why = loop {
            if s.answers.get(&id).is_some_and(Option::is_some) {
                return Ok(s.answers.remove(&id).flatten().unwrap_or_default());
            }
            if s.gone {
                break "it has ended";
            }
            if stop.load(Relaxed) {
                break "stopped";
            }
            if started.elapsed() > most {
                break "it doesn't answer";
            }
            // Whoever wants to stop this can't wake it up, so it looks now and then.
            s = self.shared.came.wait_timeout(s, Duration::from_millis(50)).unwrap().0;
        };
        s.answers.remove(&id);
        drop(s);
        self.tell("$/cancelRequest", json!({ "id": id }));
        Err(why.into())
    }

    // ---- What the tool should know ------------------------------------------------------------------------------------
    /// Gives the tool the text of a file, which may not be saved yet.
    pub fn show(&self, path: &str, language: Language, text: &str) {
        let mut open = self.open.lock().unwrap();
        let changes = self.changes.load(Relaxed);
        let uri = self.uri(path);
        match open.get_mut(path) {
            // clangd looks at a file again only when it is told to, also if a header has changed.
            Some(o) if o.text == text && (self.tool != Tool::Cpp || o.changes == changes) => {}
            Some(o) => {
                *o = Opened { version: o.version + 1, text: text.to_string(), changes };
                let mut m = json!({ "textDocument": { "uri": uri, "version": o.version }, "contentChanges": [{ "text": text }] });
                if self.tool == Tool::Cpp {
                    m["forceRebuild"] = true.into()
                }
                self.tell("textDocument/didChange", m)
            }
            None => {
                open.insert(path.to_string(), Opened { version: 1, text: text.to_string(), changes });
                let doc = json!({ "uri": uri, "languageId": id_of(language), "version": 1, "text": text });
                self.tell("textDocument/didOpen", json!({ "textDocument": doc }))
            }
        }
    }
    /// Gives it settings files with another text than on the disk. They stay until this is called again.
    pub fn use_settings(&self, files: &[(String, String)]) {
        *self.settings.lock().unwrap() = files.iter().map(|f| f.0.clone()).collect();
        files.iter().for_each(|(p, t)| self.show(p, Language::Json, t))
    }
    /// From now on, what is on the disk counts for every file but these.
    pub fn keep_only(&self, paths: &[&str]) {
        let settings = self.settings.lock().unwrap();
        self.open.lock().unwrap().retain(|p, _| {
            let keep = paths.contains(&p.as_str()) || settings.contains(p);
            if !keep {
                self.tell("textDocument/didClose", json!({ "textDocument": { "uri": self.uri(p) } }))
            }
            keep
        })
    }
    /// Files that are new, changed or gone on the disk. Tools don't look by themselves.
    pub fn changed(&self, files: &[(String, Change)]) {
        self.changes.fetch_add(i64::from(!files.is_empty()), Relaxed);
        for part in files.chunks(1000) {
            let all: Vec<Value> = part.iter().map(|(p, c)| json!({ "uri": self.uri(p), "type": *c as u8 })).collect();
            self.tell("workspace/didChangeWatchedFiles", json!({ "changes": all }))
        }
    }

    // ---- Questions ------------------------------------------------------------------------------------------------------
    /// Waits for the errors in a file from a tool that sends them, until they are about the text it has now.
    fn wait_for(&self, path: &str, stop: &AtomicBool) -> Result<Value, String> {
        let version = self.open.lock().unwrap().get(path).map_or(0, |o| o.version);
        let (file, started) = (self.root.join(path), Instant::now());
        let mut s = self.shared.state.lock().unwrap();
        loop {
            if let Some((v, all)) = s.sent.get(&file).filter(|s| s.0 >= version) {
                return Ok(if *v == version { all.clone() } else { Value::Null });
            }
            if s.gone || stop.load(Relaxed) || started.elapsed() > PATIENCE {
                return Err("it doesn't answer".into());
            }
            s = self.shared.came.wait_timeout(s, Duration::from_millis(50)).unwrap().0
        }
    }
    /// Everything that is wrong in a file, from the top.
    pub fn problems(&self, path: &str, text: &str, stop: &AtomicBool) -> Result<Vec<Problem>, String> {
        // What it can't see would look wrong.
        if let Some(why) = self.trouble() {
            return Err(why);
        }
        let r = if self.tool == Tool::Cpp {
            json!({ "items": self.wait_for(path, stop)? })
        } else {
            self.ask("textDocument/diagnostic", json!({ "textDocument": { "uri": self.uri(path) } }), PATIENCE, stop)?
        };
        let lines: Vec<&str> = text.split('\n').collect();
        let mut out: Vec<Problem> = vec![];
        for d in r["items"].as_array().into_iter().flatten() {
            let unused = d["tags"].as_array().is_some_and(|t| t.iter().any(|t| *t == 1));
            let weight = match d["severity"].as_u64().unwrap_or(1) {
                // In Go, a variable that nobody uses is an error like any other.
                1 if self.tool == Tool::Go => Weight::Error,
                _ if unused => Weight::Unused,
                1 => Weight::Error,
                2 => Weight::Warning,
                _ => continue,
            };
            let (line, mut at) = self.range(&d["range"], &lines);
            if at.is_empty() {
                at.end = word_end(lines.get(line).copied().unwrap_or(""), at.start)
            }
            let what = d["message"].as_str().unwrap_or("").to_string();
            let code = d["code"].as_str().map_or_else(|| d["code"].to_string(), String::from);
            out.push(Problem { line, at, weight, what, code })
        }
        // These two find nothing wrong before they know the project.
        if out.is_empty() && matches!(self.tool, Tool::Swift | Tool::Rust) && self.is_new() {
            return Err("it is still reading the project".into());
        }
        out.sort_by_key(|p| (p.line, p.at.start, p.weight));
        Ok(out)
    }
    /// Where the name at a place is defined. Several answers are all right.
    pub fn definition(
        &self,
        path: &str,
        text: &str,
        line: usize,
        at: usize,
        most: Duration,
        stop: &AtomicBool,
    ) -> Result<Vec<Spot>, String> {
        let r = self.ask("textDocument/definition", self.place(path, text, line, at), most, stop)?;
        Ok(self.spots(&r))
    }
    /// Every place where the name at a place is used or defined.
    pub fn usages(&self, path: &str, text: &str, line: usize, at: usize, most: Duration, stop: &AtomicBool) -> Result<Vec<Spot>, String> {
        let mut about = self.place(path, text, line, at);
        about["context"] = json!({ "includeDeclaration": true });
        let r = self.ask("textDocument/references", about, most, stop)?;
        Ok(self.spots(&r))
    }

    // ---- Places -----------------------------------------------------------------------------------------------------------
    fn uri(&self, path: &str) -> String {
        address(&self.root.join(path))
    }
    fn place(&self, path: &str, text: &str, line: usize, at: usize) -> Value {
        let l = text.split('\n').nth(line).unwrap_or("");
        let at = l.floor_char_boundary(at.min(l.len()));
        let column = if self.bytes { at } else { l[..at].encode_utf16().count() };
        json!({ "textDocument": { "uri": self.uri(path) }, "position": { "line": line, "character": column } })
    }
    /// A range as a line and the bytes in it. What goes on in further lines is left out.
    fn range(&self, r: &Value, lines: &[&str]) -> (usize, Range<usize>) {
        let n = |v: &Value| v.as_u64().unwrap_or(0) as usize;
        let line = n(&r["start"]["line"]);
        let l = lines.get(line).copied().unwrap_or("").trim_end_matches('\r');
        let byte = |c: usize| if self.bytes { l.floor_char_boundary(c.min(l.len())) } else { from_utf16(l, c) };
        let from = byte(n(&r["start"]["character"]));
        let to = if n(&r["end"]["line"]) > line { l.len() } else { byte(n(&r["end"]["character"])) };
        (line, from..to.max(from))
    }
    fn spots(&self, r: &Value) -> Vec<Spot> {
        let all = match r {
            Value::Array(a) => a.as_slice(),
            Value::Null => &[],
            one => std::slice::from_ref(one),
        };
        let open = self.open.lock().unwrap();
        let mut texts: HashMap<PathBuf, String> = HashMap::new();
        let mut out: Vec<Spot> = vec![];
        for s in all {
            let uri = s["targetUri"].as_str().or(s["uri"].as_str());
            let Some(file) = uri.and_then(file_of) else { continue };
            let range = [&s["targetSelectionRange"], &s["range"]].into_iter().find(|r| !r.is_null()).unwrap_or(&Value::Null);
            let path = inside(&file, &self.root);
            let text = texts.entry(file.clone()).or_insert_with(|| {
                let known = path.as_ref().and_then(|p| open.get(p)).map(|o| o.text.clone());
                known.unwrap_or_else(|| std::fs::read_to_string(&file).unwrap_or_default())
            });
            let row = range["start"]["line"].as_u64().unwrap_or(0) as usize;
            // Only one line is needed, so the others aren't collected.
            let mut lines = vec![""; row];
            lines.push(text.split('\n').nth(row).unwrap_or(""));
            let (line, mut at) = self.range(range, &lines);
            // Some tools only say where the name begins.
            if at.is_empty() {
                at.end = word_end(lines[row], at.start)
            }
            out.push(Spot { path, file, line, at })
        }
        out.sort_by(|a, b| (&a.file, a.line, a.at.start).cmp(&(&b.file, b.line, b.at.start)));
        out.dedup();
        out
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // It is asked to end, and made to if it doesn't.
        let _ = self.to.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "shutdown" }));
        let _ = self.to.send(json!({ "jsonrpc": "2.0", "method": "exit" }));
        let mut child = self.child.lock().unwrap();
        for _ in 0..30 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// What happened to a file on the disk. The numbers are those that tools expect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Created = 1,
    Changed = 2,
    Deleted = 3,
}

/// Takes in everything a tool says, until it ends. Its own questions get the plainest answer there is.
fn listen(mut from: impl BufRead, shared: &Shared, back: &Sender<Value>) {
    loop {
        let mut size = None;
        loop {
            let mut line = String::new();
            match from.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                _ => {}
            }
            if let Some((k, v)) = line.split_once(':')
                && k.trim().eq_ignore_ascii_case("content-length")
            {
                size = v.trim().parse::<usize>().ok()
            }
            if line.trim().is_empty() && size.is_some() {
                break;
            }
        }
        let size = size.unwrap_or(0);
        if size > LARGEST {
            return;
        }
        let mut body = vec![];
        if from.by_ref().take(size as u64).read_to_end(&mut body).is_err() || body.len() < size {
            return;
        }
        let Ok(m) = serde_json::from_slice::<Value>(&body) else { continue };
        let id = m.get("id").filter(|i| !i.is_null());
        match (m["method"].as_str(), id) {
            (Some(method), Some(id)) => {
                let answer = match method {
                    // No special settings: the project's own files say how it wants to be checked.
                    "workspace/configuration" => Value::Array(vec![Value::Null; m["params"]["items"].as_array().map_or(0, Vec::len)]),
                    "workspace/applyEdit" => json!({ "applied": false, "failureReason": "Tools may not change files" }),
                    _ => Value::Null,
                };
                let _ = back.send(json!({ "jsonrpc": "2.0", "id": id, "result": answer }));
            }
            (None, Some(id)) => {
                let mut s = shared.state.lock().unwrap();
                if let Some(a) = id.as_i64().and_then(|i| s.answers.get_mut(&i)) {
                    *a = Some(m);
                    shared.came.notify_all()
                }
            }
            (Some("textDocument/publishDiagnostics"), None) => {
                let p = &m["params"];
                if let (Some(f), Some(v)) = (p["uri"].as_str().and_then(file_of), p["version"].as_i64()) {
                    shared.state.lock().unwrap().sent.insert(f, (v, p["diagnostics"].clone()));
                    shared.came.notify_all()
                }
            }
            (Some("experimental/serverStatus"), None) => {
                let p = &m["params"];
                let mut s = shared.state.lock().unwrap();
                s.quiet = p["quiescent"] == true;
                s.was_done |= s.quiet;
                let says = p["message"].as_str().unwrap_or("it doesn't say why").to_string();
                s.trouble = (p["health"] != "ok").then_some(says)
            }
            (Some("$/progress"), None) => {
                let what = m["params"]["token"].to_string();
                let mut s = shared.state.lock().unwrap();
                match m["params"]["value"]["kind"].as_str() {
                    Some("begin") => drop(s.busy.insert(what)),
                    Some("end") => {
                        s.busy.remove(&what);
                        s.was_done |= s.busy.is_empty()
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// Where the word ends that begins at a byte.
fn word_end(line: &str, from: usize) -> usize {
    let rest = &line[from..];
    from + rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len())
}

fn from_utf16(line: &str, units: usize) -> usize {
    let mut n = 0;
    for (i, c) in line.char_indices() {
        if n >= units {
            return i;
        }
        n += c.len_utf16()
    }
    line.len()
}

/// The path of a file within a folder, written with `/`.
fn inside(file: &Path, root: &Path) -> Option<String> {
    let r = file.strip_prefix(root).ok()?;
    Some(r.to_string_lossy().replace('\\', "/"))
}

/// A path as an address that begins with `file://`.
pub(crate) fn address(p: &Path) -> String {
    let p = p.to_string_lossy();
    let p = if cfg!(windows) { p.trim_start_matches(r"\\?\").replace('\\', "/") } else { p.into_owned() };
    let mut out = String::from(if p.starts_with('/') { "file://" } else { "file:///" });
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~:@".contains(&b) {
            // The colon of `C:` stays, and any other is as harmless.
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
pub(crate) fn file_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let (mut out, mut bytes) = (vec![], rest.bytes());
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let two = [bytes.next()?, bytes.next()?];
            u8::from_str_radix(std::str::from_utf8(&two).ok()?, 16).ok()?
        } else {
            b
        })
    }
    let p = String::from_utf8(out).ok()?;
    if !cfg!(windows) {
        return Some(p.into());
    }
    let p = p.trim_start_matches('/').replace('/', "\\");
    // Tools write `c:` where Windows says `C:`.
    Some(match p.split_at_checked(1) {
        Some((d, rest)) if rest.starts_with(':') => format!("{}{rest}", d.to_uppercase()).into(),
        _ => p.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_paths_fit_together() {
        let paths: &[&str] = if cfg!(windows) { &[r"C:\a b\ä#1.ts", r"D:\x"] } else { &["/a b/ä#1%.ts", "/x/@y/[id].ts"] };
        for p in paths {
            let u = address(Path::new(p));
            assert!(u.is_ascii() && u.starts_with("file:///") && !u.contains([' ', '#', '[']), "{u}");
            assert_eq!(file_of(&u).unwrap(), Path::new(p), "{u}");
        }
        assert_eq!(file_of("untitled:1"), None);
        assert_eq!(file_of("file:///a%2"), None);
    }

    #[test]
    fn positions_are_counted_as_the_tool_does() {
        let l = "ä漢😀x";
        assert_eq!([0, 1, 2, 4, 5, 9].map(|u| from_utf16(l, u)), [0, 2, 5, 9, 10, 10]);
    }
}
