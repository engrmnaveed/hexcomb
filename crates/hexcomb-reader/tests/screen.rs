//! Databases and spreadsheets in Hexcomb, with the real reader, a real Git and a small server in the place of our releases.
//!
//! With `HEXCOMB_READER` set to a folder that `scripts/reader.sh` has filled, the last test uses the program that is published:
//! `cargo test -p hexcomb-reader --test screen -- --ignored`
mod make;
#[path = "../../hexcomb-tui/tests/server/mod.rs"]
mod server;

use hexcomb_app::{
    App, Body, DiffView, Mode, Mouse,
    fetch::Shop,
    git::{Repo, real},
    jobs::{Event, Runner, Source},
    keys::{Cmd, Key, Keymap, Press, Terminal},
    text::Pack,
};
use hexcomb_tui::draw;
use make::{Temp, sheet, workbook};
use ratatui::{Terminal as Screen, backend::TestBackend};
use rusqlite::Connection;
use server::Server;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

const PROGRAM: &str = env!("CARGO_BIN_EXE_hexcomb-reader");
const TREES: &str = "create table trees(id integer primary key, kind text, height real, note text);
    insert into trees values (1, 'apple', 3.5, null), (2, 'pear', 4, 'needs water'), (3, 'plum', 7, 'x'), (4, 'fig', 1, 'y');
    create table visits(who text); insert into visits values ('Ann'), ('Bo');";

fn sql(p: &Path, sql: &str) {
    Connection::open(p).unwrap().execute_batch(sql).unwrap()
}
fn git(at: &Path, args: &[&str]) {
    let safe = ["-c", "user.name=Sam", "-c", "user.email=dev@example.com", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"];
    let r = Command::new("git").current_dir(at).args(safe).args(args).output().unwrap();
    assert!(r.status.success(), "{args:?}: {}", String::from_utf8_lossy(&r.stderr))
}

struct Desk {
    app: App,
    runner: Runner,
    rx: Receiver<Event>,
    home: PathBuf,
    _top: Temp,
}
impl Desk {
    /// A project with one commit. `fill` puts files into it.
    fn new(name: &str, with_reader: bool, fill: impl FnOnce(&Path)) -> Desk {
        let top = Temp::new(name);
        let home = top.0.join("farm");
        fs::create_dir_all(&home).unwrap();
        git(&home, &["init", "-q", "-b", "main", "."]);
        fill(&home);
        git(&home, &["add", "-A"]);
        git(&home, &["commit", "-qm", "Start"]);
        let home = real(&home).unwrap();
        let repo = Repo::open(&home).unwrap();
        let term = Terminal { every_key: true, ..Terminal::default() };
        let mut app = App::new(home.clone(), Some(repo.clone()), Some(top.0.join("notes")), term, Keymap::default());
        app.size = (150, 40);
        if with_reader {
            let p = app.grammars.program(Pack::Reader).unwrap();
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::copy(PROGRAM, p).unwrap();
        }
        app.press(Key::Enter.into());
        let (tx, rx) = channel();
        let runner = Runner::new(home.clone(), Some(repo), app.grammars.clone(), app.toolbox.clone(), move |e| drop(tx.send(e)));
        Desk { app, runner, rx, home, _top: top }
    }
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while !done(&self.app) {
            assert!(t.elapsed() < Duration::from_secs(40), "waited too long for {what}\n{}\n{:?}", self.screen(), self.app.note);
            if self.app.next_tick() <= Instant::now() {
                self.app.tick()
            }
            for j in self.app.jobs.drain(..) {
                self.runner.submit(j)
            }
            if let Ok(e) = self.rx.recv_timeout(Duration::from_millis(10)) {
                self.app.take(e)
            }
        }
    }
    fn screen(&mut self) -> String {
        let (w, h) = self.app.size;
        let mut s = Screen::new(TestBackend::new(w, h)).unwrap();
        s.draw(|f| draw(f, &mut self.app)).unwrap();
        let b = s.backend().buffer();
        (0..h).map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }
    fn keys(&mut self, all: &str) {
        for k in all.split(' ') {
            self.app.press(Press::parse(&k.replace('_', " ")).unwrap());
            // Hexcomb knows only after drawing what fits.
            self.screen();
        }
    }
    fn open(&mut self, path: &str) {
        self.app.open_file(path, None);
        self.app.max = Some(hexcomb_app::Area::Editor);
        self.until(path, |a| a.tab().unwrap().file().unwrap().table.as_ref().is_some_and(|t| !t.paper.lines.is_empty()));
    }
    fn note(&self) -> &str {
        self.app.note.as_deref().unwrap_or("")
    }
    /// Opens a changed file from the Commit window.
    fn changes(&mut self, path: &str) {
        self.until("the changes", |a| a.commit.loaded && a.commit.status.iter().any(|s| s.path == path));
        self.app.run(Cmd::CommitWindow);
        let at = |a: &App| a.commit.rows.iter().position(|r| r.leaf && a.commit.status[r.files[0]].path == path);
        self.app.commit.list.sel = at(&self.app).unwrap();
        self.keys("Enter");
        self.app.max = Some(hexcomb_app::Area::Editor);
        self.until("the comparison", |a| a.tab().and_then(|t| t.diff()).is_some_and(|d| d.ready));
    }
    fn diff(&self) -> &DiffView {
        self.app.tab().unwrap().diff().unwrap()
    }
    fn row(&self) -> Option<String> {
        Some(self.app.record()?.text())
    }
}

#[test]
fn a_database_opens_like_a_file() {
    let mut d = Desk::new("open", true, |h| {
        sql(&h.join("a.db"), TREES);
        sql(
            &h.join("a.db"),
            "with recursive n(i) as (select 1 union all select i + 1 from n where i < 3000) insert into visits select 'guest ' || i from n",
        );
    });
    d.open("a.db");
    let s = d.screen();
    for want in ["trees  4 rows", "id │ kind  │ height │ note", "   2   2 │ pear  │    4.0 │ needs water", "visits  3,002 rows", "Database"]
    {
        assert!(s.contains(want), "{want}\n{s}");
    }
    // The names of the columns stay in sight, and never cover the row someone is on.
    d.keys("Page_Down Page_Down");
    let s = d.screen();
    let top = s.lines().nth(2).unwrap();
    assert!(top.contains("who") && !s.contains("trees"), "{s}");
    d.keys("Ctrl+Home Down Down Down Down");
    assert_eq!(d.row().unwrap(), "trees, row 3\nid: 3\nkind: plum\nheight: 7.0\nnote: x\n");
    d.keys("Enter");
    let s = d.screen();
    assert!(matches!(d.app.mode, Mode::Record { .. }) && s.contains("trees, row 3") && s.contains("←→ other rows"), "{s}");
    d.keys("Left Left Left");
    assert!(d.screen().contains("trees, row 1"), "there is nothing before the first row");
    d.keys("Esc x");
    assert_eq!(d.note(), "Databases and spreadsheets can only be looked at here");
    // The list of what is in the file.
    d.app.run(Cmd::Structure);
    let s = d.screen();
    assert!(s.contains("visits") && s.contains("3,002 rows") && s.contains("Definitions"), "{s}");
    d.keys("Down Enter");
    assert!(d.app.record().is_none());
    d.keys("Ctrl+G 4 0 1 Enter");
    assert_eq!(d.note(), "Row 401 isn't among those shown here");
    d.keys("Ctrl+G 4 0 0 Enter Down");
    assert!(d.screen().contains("⋯ 2,502 more rows. Enter shows more"));
    d.keys("Enter");
    d.until("more rows", |a| a.record().is_some_and(|r| r.title == "visits, row 401"));
    // Someone else changes it. The same row stays under the cursor, although there is one more above it.
    sql(&d.home.join("a.db"), "insert into trees values (5, 'cherry', 2, 'a much longer note than all the others here')");
    d.until("the new row", |a| a.tab().unwrap().file().unwrap().buffer.lines().iter().any(|l| l.contains("cherry")));
    assert_eq!(d.app.record().unwrap().title, "visits, row 401");
}

#[test]
fn a_changed_database_shows_only_what_differs() {
    let mut d = Desk::new("work", true, |h| sql(&h.join("a.db"), TREES));
    let p = d.home.join("a.db");
    sql(&p, "update trees set height = 9 where id = 2; delete from trees where id = 3; insert into visits values ('Cy')");
    d.changes("a.db");
    let s = d.screen();
    for want in ["trees  rows: 1 gone, 1 changed", "2 │ pear  │    4.0 │", "2 │ pear  │    9.0 │", "visits  rows: 1 new", "Enter whole row"]
    {
        assert!(s.contains(want), "{want}\n{s}");
    }
    assert_eq!(d.diff().data.changes.len(), 3);
    assert_eq!(d.row().unwrap(), "trees, row 2\nid: 2\nkind: pear\nheight: 4.0 -> 9.0\nnote: needs water\n");
    d.keys("U");
    assert_eq!(d.row().unwrap(), "trees, row 2\nid: 2\nkind: pear\nheight: 4.0 -> 9.0\nnote: needs water\n", "in one column as well");
    d.keys("U F7");
    assert!(d.row().unwrap().contains("kind: plum -> (nothing)"), "{:?}", d.row());
    // It goes into a commit as a whole.
    d.keys("Space");
    assert_eq!(d.note(), "Databases and spreadsheets are committed as a whole");
    d.until("the tick", |a| a.tab().unwrap().diff().unwrap().data.staged == [true; 3]);
    // From here to the same row in the file.
    d.keys("Shift+F7 F4");
    d.until("the file", |a| a.record().is_some());
    assert_eq!(d.app.record().unwrap().title, "trees, row 2");
    // Rewriting a database changes the file, but nothing in it.
    git(&d.home, &["commit", "-qam", "Next"]);
    d.until("the commit", |a| a.commit.status.is_empty());
    sql(&p, "create table more(x); drop table more; vacuum");
    d.app.tabs.clear();
    d.changes("a.db");
    let s = d.screen();
    assert!(s.contains("What is in the tables is the same. Only the way it is stored has changed."), "{s}");
}

#[test]
fn reviewed_rows_stay_reviewed_and_comments_name_the_row() {
    let mut d = Desk::new("review", true, |h| sql(&h.join("a.db"), TREES));
    git(&d.home, &["worktree", "add", "-q", "../agent", "-b", "agent"]);
    let p = d.home.join("../agent/a.db");
    sql(&p, "update trees set height = 9 where id = 2; update trees set height = 2 where id = 4");
    d.app.run(Cmd::Review);
    let todo = |a: &App| a.review.works.iter().find(|w| w.branch == "agent").map(|w| a.work_todo(w));
    d.until("the work", |a| todo(a) == Some((2, 2)));
    d.keys("F8");
    d.until("the comparison", |a| a.tab().and_then(|t| t.diff()).is_some_and(|d| d.ready && matches!(d.source, Source::Review { .. })));
    assert!(d.row().unwrap().contains("height: 4.0 -> 9.0"));
    d.keys("C T o o Enter");
    let text = d.app.notes.for_agent("agent", false).unwrap_or_default().1;
    assert!(text.contains("1. a.db, trees, row 2\n\n```\n2 │ pear  │    9.0 │ needs water\n```\n\ntoo"), "{text}");
    d.keys("Space");
    assert_eq!(todo(&d.app), Some((2, 1)));
    // Another change makes a column wider. That changes every line on the screen, but not what was reviewed.
    sql(&p, "update trees set kind = 'a very tall cherry tree' where id = 4");
    d.until("the third look", |a| a.tab().unwrap().diff().unwrap().data.new.raw().contains("a very tall cherry tree"));
    d.until("the marks", |a| todo(a) == Some((2, 1)));
    let s = d.screen();
    assert!(s.contains("╰ too") && !s.contains("about a line that is gone"), "{s}");
    // The reviewed row itself changes again, so it comes back.
    sql(&p, "update trees set height = 10 where id = 2");
    d.until("the row to come back", |a| todo(a) == Some((2, 2)));
}

#[test]
fn a_version_that_git_lfs_keeps_is_found() {
    let mut d = Desk::new("lfs", true, |h| {
        sql(&h.join("a.db"), TREES);
        // What Git LFS does, without needing it: the file goes beside the repository, and a note goes into it.
        let real = fs::read(h.join("a.db")).unwrap();
        let id: String = Sha256::digest(&real).iter().map(|b| format!("{b:02x}")).collect();
        let place = h.join(".git/lfs/objects").join(&id[..2]).join(&id[2..4]);
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join(&id), &real).unwrap();
        fs::write(h.join("a.db"), format!("version https://git-lfs.github.com/spec/v1\noid sha256:{id}\nsize {}\n", real.len())).unwrap()
    });
    fs::remove_file(d.home.join("a.db")).unwrap();
    sql(&d.home.join("a.db"), &TREES.replace("7,", "8,"));
    d.changes("a.db");
    assert_eq!(d.row().unwrap(), "trees, row 3\nid: 3\nkind: plum\nheight: 7.0 -> 8.0\nnote: x\n");
}

#[test]
fn a_change_far_to_the_right_comes_into_view() {
    let columns = |v: &str| (0..40).map(|i| format!("{v}{i}")).collect::<Vec<_>>().join(", ");
    let mut d = Desk::new("wide", true, |h| {
        sql(
            &h.join("a.db"),
            &format!("create table w(id integer primary key, {}); insert into w values (1, {})", columns("column_"), columns("10")),
        );
    });
    sql(&d.home.join("a.db"), "update w set column_35 = 'here'");
    d.changes("a.db");
    let s = d.screen();
    assert!(s.contains("here") && s.contains("1035"), "{s}");
}

#[test]
fn a_spreadsheet_is_compared_by_its_rows() {
    let make = |h: &Path, tall: &str| {
        let rows: Vec<(u32, String)> =
            (1..=30).map(|i| (i, format!("tree {i},{}", if i == 12 { tall.into() } else { i.to_string() }))).collect();
        let rows: Vec<(u32, &str)> = rows.iter().map(|(n, t)| (*n, t.as_str())).collect();
        workbook(&h.join("plan.xlsx"), &[("Trees", &sheet(&rows), false), ("Notes", &sheet(&[(1, "x")]), false)])
    };
    let mut d = Desk::new("sheet", true, |h| make(h, "12"));
    make(&d.home.clone(), "=SUM(B1:B11)");
    d.changes("plan.xlsx");
    let s = d.screen();
    for want in ["Trees  rows: 1 changed", "⋯ 8 rows without changes", "tree 12 │ =SUM(B1:B11)", "Nothing changed in Notes"] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    d.open("plan.xlsx");
    assert!(d.screen().contains("Spreadsheet"));
}

/// Presses and clicks anything at all, in windows of any size, while the files change. Nothing may break.
fn random_keys(part: u64) {
    let odd = "create table odd(\"a │ b\" text, \"漢字\" text, \"\" text, primary key(\"漢字\"));
        insert into odd values ('│ │', '漢' || char(10) || char(9) || '字', char(27) || '[31m'), (null, 'é́', x'00'), ('x', printf('%.*c', 9000, 'y'), 1e300);
        create table empty(x); create view v as select 1;";
    let mut d = Desk::new(&format!("random-{part}"), true, |h| {
        sql(&h.join("a.db"), TREES);
        sql(&h.join("a.db"), odd);
        workbook(&h.join("plan.xlsx"), &[("Trees", &sheet(&[(1, "Kind,Height"), (9, "apple,=A1")]), false), ("漢", "", false)])
    });
    git(&d.home, &["worktree", "add", "-q", "../agent", "-b", "agent"]);
    sql(
        &d.home.join("../agent/a.db"),
        "update odd set \"a │ b\" = 'z'; alter table trees add column more text; drop table empty; delete from visits",
    );
    sql(
        &d.home.join("a.db"),
        "update odd set \"\" = '漢'; insert into visits select kind from trees; alter table visits add column n int default 7",
    );
    let mut seed = 0x9e37_79b9 * (part + 1);
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let keys = "Up Down Down Left Right Enter Enter Enter Esc Tab Page_Up Page_Down Home End Ctrl+Home Ctrl+End F7 F7 Shift+F7 F8 F4 U U Space C \
        Ctrl+L Ctrl+G Ctrl+F F3 Shift+F10 Ctrl+W 1 3 x é Ctrl+C Ctrl+A Shift+Down Ctrl+B Alt+F7 F2 F5 Ctrl+Z Delete Backspace";
    let keys: Vec<Press> = keys.split_whitespace().map(|k| Press::parse(&k.replace('_', " ")).unwrap()).collect();
    for round in 0..10 {
        match next(4) {
            0 => d.app.open_file("a.db", None),
            1 => d.app.open_file("plan.xlsx", None),
            2 => {
                d.app.press(Key::Esc.into());
                d.app.run(Cmd::NextToReview)
            }
            _ => {
                d.app.run(Cmd::CommitWindow);
                d.app.commit.list.sel = next(3);
                d.app.press(Key::Enter.into())
            }
        }
        let (w, h) = if next(3) == 0 { (40, 14) } else { (200, 60) };
        d.app.size = (next(w) as u16 + 1, next(h) as u16 + 1);
        let mut s = Screen::new(TestBackend::new(d.app.size.0, d.app.size.1)).unwrap();
        for _ in 0..200 {
            if next(4) == 0 {
                let m =
                    [Mouse::Press, Mouse::Press, Mouse::Press, Mouse::Drag, Mouse::Release, Mouse::Menu, Mouse::Wheel(3), Mouse::Wheel(-3)];
                let (m, x, y) = (m[next(m.len())], next(d.app.size.0 as usize) as u16, next(d.app.size.1 as usize) as u16);
                d.app.mouse(m, x, y, next(6) == 0)
            } else {
                d.app.press(keys[next(keys.len())])
            }
            d.app.quit = false;
            // Whatever would change the project waits for a yes that never comes.
            d.app.jobs.retain(|j| !matches!(j, hexcomb_app::jobs::Job::Act(_)));
            d.app.jobs.drain(..).for_each(|j| d.runner.submit(j));
            while let Ok(e) = d.rx.try_recv() {
                d.app.take(e)
            }
            s.draw(|f| draw(f, &mut d.app)).unwrap();
            assert!(!s.backend().buffer().content().iter().any(|c| c.symbol().contains('\u{1b}')), "a value controls the terminal");
        }
        if round % 3 == 0 {
            sql(&d.home.join("a.db"), &format!("insert into trees values ({}, 'new', {round}, null)", 100 + round))
        }
    }
}
#[test]
fn random_keys_never_break_it_1() {
    (1..4).for_each(random_keys)
}
#[test]
fn random_keys_never_break_it_2() {
    (4..7).for_each(random_keys)
}

fn shop(s: &Server, program: &[u8], sum: Option<&str>) -> Arc<Shop> {
    let mut packed = vec![0; program.len() + 1000];
    let gzip = zlib_rs::DeflateConfig { window_bits: 16 + 15, level: 1, ..Default::default() };
    let n = zlib_rs::compress_slice(&mut packed, program, gzip).0.len();
    packed.truncate(n);
    offer(s, packed, program.len() as u64, sum)
}
fn offer(s: &Server, packed: Vec<u8>, unpacked: u64, sum: Option<&str>) -> Arc<Shop> {
    let name = format!("reader-{}-{}.gz", std::env::consts::OS, std::env::consts::ARCH);
    let real: String = Sha256::digest(&packed).iter().map(|b| format!("{b:02x}")).collect();
    let file = serde_json::json!({ "size": packed.len(), "unpacked": unpacked, "sha256": sum.unwrap_or(&real) });
    s.files.lock().unwrap().insert(name.clone(), packed);
    Arc::new(serde_json::from_value(serde_json::json!({ "from": s.at, "files": { name: file } })).unwrap())
}

#[test]
fn the_reader_comes_by_itself_when_a_project_needs_it() {
    let s = Server::start();
    s.slow.store(true, Relaxed);
    let mut d = Desk::new("fetch", false, |h| {
        sql(&h.join("a.db"), TREES);
        fs::write(h.join("Thumbs.db"), "something else").unwrap()
    });
    sql(&d.home.join("a.db"), "update trees set height = 9 where id = 2");
    d.app.shop = shop(&s, &fs::read(PROGRAM).unwrap(), None);
    d.changes("a.db");
    let on_the_way = d.screen();
    assert!(on_the_way.contains("Getting a reader for databases and spreadsheets"), "{on_the_way}");
    d.app.open_file("a.db", None);
    let on_the_way = d.screen();
    assert!(on_the_way.contains("It is needed only once, for all projects."), "{on_the_way}");
    d.until("the tables", |a| a.record().is_none() && a.tab().unwrap().file().unwrap().buffer.lines().len() > 5);
    // The other tab waited as well.
    d.app.tab = 0;
    d.keys("Left");
    d.until("the comparison", |a| a.tab().and_then(|t| t.diff()).is_some_and(|d| d.data.papers.is_some()));
    assert_eq!(s.asked.load(Relaxed), 1);
}

#[test]
fn nothing_comes_against_the_users_will() {
    let s = Server::start();
    let mut d = Desk::new("ask", false, |h| sql(&h.join("a.db"), TREES));
    let program = fs::read(PROGRAM).unwrap();
    d.app.shop = shop(&s, &program, Some(&"0".repeat(64)));
    d.app.downloads = false;
    d.until("the files", |a| a.names_ready);
    d.app.open_file("a.db", None);
    let t = d.screen();
    assert!(t.contains("To look inside, Hexcomb needs a small reader") && t.contains("Enter gets it."), "{t}");
    assert_eq!(s.asked.load(Relaxed), 0);
    d.keys("Enter");
    d.until("the trouble", |a| a.tasks.iter().any(|t| t.failed.is_some()));
    let t = d.screen();
    assert!(t.contains("not what we published") && t.contains("Enter tries again."), "{t}");
    d.app.shop = shop(&s, &program, None);
    d.keys("Enter");
    d.until("the tables", |a| a.tab().unwrap().file().unwrap().buffer.lines().len() > 5);
    assert!(!d.app.downloads, "this was only about the reader");
}

/// The program as it will be published for this computer.
#[test]
#[ignore = "needs the folder that scripts/reader.sh fills"]
fn the_published_one_works() {
    let from = PathBuf::from(std::env::var("HEXCOMB_READER").expect("HEXCOMB_READER says where it is"));
    let list: serde_json::Value = serde_json::from_slice(&fs::read(from.join("reader.json")).unwrap()).unwrap();
    let name = format!("reader-{}-{}.gz", std::env::consts::OS, std::env::consts::ARCH);
    let (f, s) = (&list["files"][&name], Server::start());
    let packed = fs::read(from.join(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    println!("{name}: {:.1} MB to download", packed.len() as f64 / 1e6);
    let mut d = Desk::new("real", false, |h| {
        sql(&h.join("a.db"), TREES);
        workbook(&h.join("plan.xlsx"), &[("Trees", &sheet(&[(1, "apple,3")]), false)])
    });
    d.app.shop = offer(&s, packed, f["unpacked"].as_u64().unwrap(), f["sha256"].as_str());
    d.open("a.db");
    assert!(d.screen().contains("needs water"));
    d.open("plan.xlsx");
    assert!(d.screen().contains("apple │ 3"));
    let Body::File(_) = &d.app.tab().unwrap().body else { panic!() };
}
