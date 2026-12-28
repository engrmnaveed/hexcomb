//! What each action does, and why it may not be possible now.
use super::*;

impl App {
    /// Why an action can't be used right now, if it can't.
    pub fn why_not(&self, c: Cmd) -> Option<&'static str> {
        let (file, diff) = (self.tab().is_some_and(|t| t.file().is_some()), self.tab().and_then(Tab::diff));
        let writes = diff.is_some_and(crate::DiffView::writes);
        let merge = self.tab().is_some_and(|t| t.merge().is_some());
        let no = |bad: bool, why| bad.then_some(why);
        match c {
            // In the Git window, this is the filter of the log.
            Cmd::Find if self.focus.area() == Area::Git => no(self.repo.is_none(), "This folder isn't a Git project"),
            Cmd::Undo if self.focus == Pane::Project => no(self.steps.is_empty(), "There is nothing to take back here"),
            Cmd::Rename | Cmd::Delete => no(self.file_here().is_none(), "Choose a file or folder in the Project window first"),
            Cmd::Undo | Cmd::Redo | Cmd::Save if merge || diff.is_some_and(|d| d.edit.is_some()) => None,
            Cmd::Cut | Cmd::Paste | Cmd::SelectAll | Cmd::Duplicate | Cmd::DeleteLine | Cmd::Comment if writes => None,
            Cmd::Undo
            | Cmd::Redo
            | Cmd::Cut
            | Cmd::Paste
            | Cmd::SelectAll
            | Cmd::Duplicate
            | Cmd::DeleteLine
            | Cmd::Comment
            | Cmd::Save => no(!file && self.focus != Pane::Message, "Open a file first"),
            Cmd::GoToLine | Cmd::Find | Cmd::FindNext | Cmd::FindPrev | Cmd::Replace | Cmd::CloseTab | Cmd::Definition | Cmd::Usages => {
                no(self.tabs.is_empty(), "Open a file first")
            }
            Cmd::NextError | Cmd::PrevError => no(!file && diff.is_none(), "Open a file first"),
            Cmd::Structure => no(!file, "Open a file first"),
            Cmd::NextDiff | Cmd::PrevDiff | Cmd::Unified if merge => None,
            Cmd::TakeYours | Cmd::TakeTheirs | Cmd::TakeBoth | Cmd::WritePart => no(!merge, "Open a file with conflicts first"),
            Cmd::FileYours | Cmd::FileTheirs => no(self.conflicts().next().is_none(), "There are no conflicts to resolve"),
            Cmd::FinishMerge | Cmd::CancelMerge => {
                no(self.merging.what() != Some(hexcomb_git::What::Merge), "No merge is waiting to be finished")
            }
            Cmd::NextDiff | Cmd::PrevDiff | Cmd::Unified | Cmd::EditSource | Cmd::EditHere | Cmd::TakeBack | Cmd::Mark => {
                no(diff.is_none(), "Open a comparison first: choose a commit or some work, then a file")
            }
            Cmd::AddComment => {
                no(!diff.is_some_and(|d| matches!(d.source, Source::Review { .. })), "Open a file from the Review window first")
            }
            Cmd::WholeRow => no(self.record().is_none(), "Go to a row of a database or a spreadsheet first"),
            Cmd::Trust => no(self.trusted(), "This project is already trusted"),
            Cmd::FilterClear => no(self.log.filter.is_empty(), "The log already shows everything"),
            Cmd::Review
            | Cmd::CommitWindow
            | Cmd::Git
            | Cmd::NextToReview
            | Cmd::MarkFile
            | Cmd::MarkAll
            | Cmd::CopyComments
            | Cmd::ClearComments
            | Cmd::MergeReviewed
            | Cmd::Resolve
            | Cmd::Rollback
            | Cmd::Push
            | Cmd::Update
            | Cmd::Fetch
            | Cmd::Branches
            | Cmd::NewBranch
            | Cmd::SwitchBranch
            | Cmd::MergeBranch
            | Cmd::CurrentBranch
            | Cmd::ChangedFiles
            | Cmd::FullMessage
            | Cmd::ParentCommit
            | Cmd::ChildCommit
            | Cmd::MergedCommit
            | Cmd::JumpBack
            | Cmd::CopyId
            | Cmd::FilterText
            | Cmd::FilterUser
            | Cmd::FilterBranch
            | Cmd::FilterPath
            | Cmd::FilterDays => no(self.repo.is_none(), "This folder isn't a Git project"),
            _ => None,
        }
    }

    pub(crate) fn hide(&mut self, a: Area) {
        self.windows.hide(a);
        if self.focus.area() == a {
            self.focus = Pane::Editor
        }
    }
    pub fn go(&mut self, p: Pane) {
        self.find.clear();
        self.focus = p;
        self.windows.show(p);
        if p.left().is_some_and(|l| l != Left::Project) {
            self.look_soon()
        }
    }
    /// Goes to a window. If it is already in use, hides it, as in JetBrains.
    pub(crate) fn toggle(&mut self, p: Pane) {
        let same = if p.area() == Area::Git {
            self.focus.area() == Area::Git
        } else {
            p.left() == self.focus.left() && self.focus.left().is_some()
        };
        if same { self.hide(p.area()) } else { self.go(p) }
    }

    pub fn run(&mut self, c: Cmd) {
        self.mode = Mode::Work;
        if let Some(why) = self.why_not(c) {
            return self.say(why);
        }
        match c {
            Cmd::Menu => self.mode = Mode::Menu { root: Root::Bar(0), path: vec![NONE] },
            Cmd::Nav => {
                self.find.clear();
                self.mode = Mode::Nav { at: self.focus }
            }
            Cmd::Context => {
                let shows = match self.tab().map(|t| &t.body) {
                    Some(Body::File(f)) if f.table.is_some() => menu::Shows::Table,
                    Some(Body::Diff(d)) if d.data.papers.is_some() => menu::Shows::TableDiff,
                    Some(Body::Diff(_)) => menu::Shows::Diff,
                    Some(Body::Merge(_)) => menu::Shows::Merge,
                    _ => menu::Shows::File,
                };
                self.pointer.menu = None;
                self.mode = Mode::Menu { root: Root::Here(self.focus, shows), path: vec![0] }
            }
            Cmd::Help => self.mode = Mode::Help { top: 0 },
            Cmd::Quit => self.ask_quit(),
            Cmd::GoToFile => self.pick(Picking::File),
            Cmd::FindAction => self.pick(Picking::Action),
            Cmd::Recent => self.pick(Picking::Recent),
            Cmd::Branches => self.pick(Picking::Branch),
            Cmd::FilterBranch => self.pick(Picking::BranchFilter),
            Cmd::FindInFiles => self.open_finder(false, false),
            Cmd::ReplaceInFiles => self.open_finder(true, false),
            Cmd::Replace => self.open_finder(true, true),
            Cmd::NewFile => self.ask_new(),
            Cmd::Rename => self.ask_rename(),
            Cmd::Delete => self.ask_delete(),
            Cmd::Project => self.toggle(Pane::Project),
            Cmd::Review => self.toggle(Pane::Review),
            Cmd::CommitWindow => self.toggle(Pane::Commit),
            Cmd::Git => self.toggle(Pane::Log),
            Cmd::Hide => {
                if self.focus != Pane::Editor {
                    self.hide(self.focus.area())
                }
            }
            Cmd::Maximise => self.windows.maximise(self.focus.area()),
            Cmd::Restore => {
                self.windows.restore(self.repo.is_some());
                self.keep_settings()
            }
            Cmd::NextTab | Cmd::PrevTab => {
                if !self.tabs.is_empty() {
                    let n = self.tabs.len();
                    self.tab = (self.tab + if c == Cmd::NextTab { 1 } else { n - 1 }) % n;
                    self.go(Pane::Editor)
                }
            }
            Cmd::CloseTab => self.close_tab(self.tab),
            Cmd::Reload => {
                self.reload();
                self.say("Reloaded")
            }
            Cmd::Trust => self.ask_trust(),
            Cmd::Connect => self.find_hosts(true),
            Cmd::Mouse => {
                self.settings.mouse = !self.settings.mouse;
                self.pointer = Pointer::default();
                self.keep_settings();
                self.say(if self.settings.mouse {
                    "The mouse works in Hexcomb again"
                } else {
                    "The mouse is off here, so your terminal can use it to select text"
                })
            }
            Cmd::Save => match self.tab().filter(|t| t.merge().is_some()).map(|t| t.id) {
                Some(id) => self.save_merge(id),
                None => {
                    self.save(self.tab, false);
                }
            },
            Cmd::Undo if self.focus == Pane::Project => self.step_back(),
            Cmd::Undo | Cmd::Redo => {
                let back = c == Cmd::Undo;
                if self.focus != Pane::Message && self.merge_mut().is_some() {
                    return self.take_back(back);
                }
                if self.focus != Pane::Message && self.tab().and_then(Tab::diff).is_some_and(|d| !d.writes()) {
                    return self.undo_taking_back(back);
                }
                self.text(move |b| {
                    if back {
                        b.undo()
                    } else {
                        b.redo()
                    };
                })
            }
            Cmd::SelectAll => self.text(Buffer::select_all),
            Cmd::Duplicate => self.text(Buffer::duplicate_line),
            Cmd::DeleteLine => self.text(Buffer::delete_line),
            Cmd::Cut => {
                let mut t = String::new();
                self.text(|b| t = b.cut());
                self.copy(t)
            }
            Cmd::Copy => self.copy_here(),
            Cmd::Paste => self.effects.push(Effect::Paste),
            Cmd::Comment => match self.tab().and_then(Tab::writing_view).and_then(|f| f.language).and_then(Language::comment) {
                Some(m) => self.change(|b| b.toggle_comment(m)),
                None => self.say("This kind of file has no line comments"),
            },
            Cmd::Find => {
                if self.focus.area() == Area::Git {
                    self.run(Cmd::FilterText)
                } else {
                    let t = self.selected_text().filter(|t| !t.contains('\n')).unwrap_or(self.last_find.clone());
                    self.dialog = Some(
                        Dialog::new(
                            "Find in this file",
                            "",
                            vec![("Find", Then::FindText), ("Replace…", Then::ReplaceText), ("Cancel", Then::Close)],
                        )
                        .field(Field::new(&t)),
                    )
                }
            }
            Cmd::FindNext | Cmd::FindPrev => {
                let t = self.last_find.clone();
                if t.is_empty() { self.run(Cmd::Find) } else { self.find_text(&t, c == Cmd::FindNext, true) }
            }
            Cmd::GoToLine => {
                self.dialog =
                    Some(Dialog::new("Go to line", "", vec![("Go", Then::GoToLine), ("Cancel", Then::Close)]).field(Field::new("")))
            }
            Cmd::Definition => self.lead(false),
            Cmd::Usages => self.lead(true),
            Cmd::Structure => self.structure(),
            Cmd::Back => self.go_back(true),
            Cmd::Forward => self.go_back(false),
            Cmd::NextError => self.next_error(true),
            Cmd::PrevError => self.next_error(false),
            Cmd::Tasks => self.mode = Mode::Tasks { sel: 0 },
            Cmd::Tools => self.show_tools(),
            Cmd::Downloads => {
                self.settings.downloads = !self.settings.downloads;
                self.keep_settings();
                if self.settings.downloads {
                    self.gave_up.clear();
                    self.read_names()
                } else {
                    self.stop_grammars()
                }
                self.say(if self.settings.downloads {
                    "Hexcomb gets what it needs to read a project's files, in the background"
                } else {
                    "Hexcomb downloads nothing by itself any more. Files in languages it doesn't have stay plain"
                })
            }
            Cmd::WholeRow => self.mode = Mode::Record { top: 0 },
            Cmd::NextDiff => self.next_diff(true),
            Cmd::PrevDiff => self.next_diff(false),
            Cmd::EditSource => self.edit_source(),
            Cmd::EditHere => self.write_here(None),
            Cmd::TakeBack => self.take_back_change(None),
            Cmd::Unified => {
                self.unified = !self.unified;
                for i in 0..self.tabs.len() {
                    let u = self.unified;
                    if let Body::Diff(d) = &mut self.tabs[i].body {
                        let c = d.change();
                        d.unified = u;
                        self.line_up(i);
                        if let Body::Diff(d) = &mut self.tabs[i].body {
                            if let Some(s) = c.and_then(|c| d.start(c)) {
                                d.sel = s
                            }
                            d.follow_caret()
                        }
                    }
                    if let Body::Merge(m) = &mut self.tabs[i].body {
                        m.narrow = u;
                        m.line_up()
                    }
                }
                self.centre()
            }
            Cmd::TakeYours | Cmd::TakeTheirs | Cmd::TakeBoth => self.decide_here(c),
            Cmd::WritePart => self.write_part(),
            Cmd::Resolve => self.resolve_next(),
            Cmd::FileYours => self.take_files(hexcomb_diff::Side::Ours),
            Cmd::FileTheirs => self.take_files(hexcomb_diff::Side::Theirs),
            Cmd::FinishMerge => self.ask_finish(),
            Cmd::CancelMerge => self.ask_cancel_merge(),
            Cmd::Mark => match self.tab().and_then(Tab::diff).map(|d| &d.source) {
                Some(Source::Review { .. }) => self.mark_change(true),
                Some(Source::Work) => self.tick_change(),
                _ => self.say("This is history. Open work from the Review window to mark it"),
            },
            Cmd::AddComment => self.add_comment(),
            // In a merge, a conflict without an answer is what needs a look.
            Cmd::NextToReview if self.focus == Pane::Editor && self.merge_mut().is_some() => self.next_conflict(),
            Cmd::NextToReview => self.next_to_review(),
            Cmd::MarkFile => self.mark_file(),
            Cmd::MarkAll => self.mark_all(),
            Cmd::CopyComments => self.copy_comments(),
            Cmd::ClearComments => self.clear_comments(),
            Cmd::MergeReviewed => self.merge_work(),
            // In a comparison, it is about the change that the user is looking at.
            Cmd::Rollback if self.focus == Pane::Editor && self.tab().is_some_and(|t| t.diff().is_some()) => self.take_back_change(None),
            Cmd::Rollback => self.roll_back(),
            Cmd::Push => self.push(),
            Cmd::Update => self.act(Act::Update),
            Cmd::Fetch => self.act(Act::Fetch),
            Cmd::CurrentBranch => {
                if let Some(c) = self.log.head.commit {
                    self.show_commit(c)
                }
            }
            Cmd::NewBranch => {
                if let Some(c) = self.log.selected_commit() {
                    let t = format!("It will start at “{}”.", c.subject);
                    self.dialog = Some(
                        Dialog::new("New branch", t, vec![("Create and Switch", Then::NewBranch(c.id)), ("Cancel", Then::Close)])
                            .field(Field::new("")),
                    )
                }
            }
            Cmd::SwitchBranch | Cmd::MergeBranch => match self.log.selected_branch().cloned() {
                Some(r) if c == Cmd::SwitchBranch => self.switch(&r),
                Some(r) => self.merge_ref(&r),
                None => self.say("Choose a branch in the Git window first"),
            },
            Cmd::ChangedFiles => self.go(Pane::Files),
            Cmd::FullMessage => self.go(Pane::Details),
            Cmd::ParentCommit => self.go_to_parent(0),
            Cmd::MergedCommit => self.go_to_parent(1),
            Cmd::ChildCommit => self.go_to_child(),
            Cmd::JumpBack => self.jump_back(),
            Cmd::CopyId => {
                if let Some(c) = self.log.selected_commit() {
                    self.effects.push(Effect::Copy(c.id.to_string()));
                    self.say(format!("Copied {}", &c.id.to_string()[..10]))
                }
            }
            Cmd::FilterText => self.ask_filter(
                "Show commits with this text",
                "Part of a message, or the start of a commit id.",
                Then::FilterText,
                &self.log.filter.text.clone(),
            ),
            Cmd::FilterUser => self.ask_filter(
                "Show commits by this person",
                "Part of a name or email address.",
                Then::FilterUser,
                &self.log.filter.user.clone(),
            ),
            Cmd::FilterPath => {
                let start = if self.focus == Pane::Project { self.project.selected().map(|n| n.path.clone()) } else { None }
                    .unwrap_or(self.log.filter.path.clone());
                self.ask_filter("Show commits that changed this", "A file or folder in the project.", Then::FilterPath, &start)
            }
            Cmd::FilterDays => {
                let f = |d| Then::Filter(Filter { days: d, ..self.log.filter.clone() });
                self.dialog = Some(Dialog::new(
                    "Show commits from",
                    "",
                    vec![("Last Day", f(Some(1))), ("Last Week", f(Some(7))), ("Last 30 Days", f(Some(30))), ("Any Time", f(None))],
                ))
            }
            Cmd::FilterClear => self.filter(Filter::default()),
        }
    }
    pub(crate) fn ask_filter(&mut self, title: &str, body: &str, then: Then, start: &str) {
        self.dialog = Some(Dialog::new(title, body, vec![("Show", then), ("Cancel", Then::Close)]).field(Field::new(start)))
    }

    /// Runs an edit wherever text is being written.
    pub(crate) fn text(&mut self, f: impl FnOnce(&mut Buffer)) {
        if self.focus == Pane::Message { f(&mut self.commit.message) } else { self.change(f) }
    }
    pub(crate) fn selected_text(&self) -> Option<String> {
        if self.focus == Pane::Message { self.commit.message.selected() } else { self.tab()?.open_text()?.selected() }
    }
    pub(crate) fn copy(&mut self, t: String) {
        if !t.is_empty() {
            self.clipboard = t.clone();
            self.effects.push(Effect::Copy(t))
        }
    }
    /// What was last copied here, for when the system's clipboard can't be reached.
    pub fn clipboard(&self) -> &str {
        &self.clipboard
    }
    pub(crate) fn copy_here(&mut self) {
        let t = match (self.focus, self.tab().map(|t| &t.body)) {
            (Pane::Message, _) => self.commit.message.selected(),
            (Pane::Editor, Some(Body::File(f))) => {
                f.buffer.selected().or_else(|| Some(format!("{}\n", f.buffer.lines()[f.buffer.caret.line])))
            }
            (Pane::Editor, Some(Body::Diff(d))) if d.writes() => {
                let b = d.edit.as_ref().map(|e| &e.buffer);
                b.and_then(|b| b.selected().or_else(|| Some(format!("{}\n", b.lines()[b.caret.line]))))
            }
            (Pane::Editor, Some(Body::Diff(d))) => d.lines.get(d.sel).and_then(|l| match l {
                crate::DiffLine::Code(r) => r.new.map(|n| d.data.new.line(n)).or(r.old.map(|o| d.data.old.line(o))).map(String::from),
                crate::DiffLine::Note { text, .. } => Some(text.clone()),
                crate::DiffLine::Users(k) => d.users.get(*k).map(crate::Users::says),
            }),
            (Pane::Editor, Some(Body::Merge(m))) => m.words(m.sel).first().map(|t| t.to_string()),
            (Pane::Log, _) => self.log.selected_commit().map(|c| c.id.to_string()),
            (Pane::Details, _) => self.log.selected_commit().map(|c| format!("{}\n\n{}", c.subject, c.body).trim().to_string()),
            (p, _) => Some(self.row_text(p, self.list_of(p).sel)),
        };
        match t.filter(|t| !t.is_empty()) {
            Some(t) => {
                self.copy(t);
                self.say("Copied")
            }
            None => {
                let k = self.key_for(Cmd::Quit);
                self.say(format!("Nothing to copy here. To quit, press {k}"))
            }
        }
    }

    pub fn find_text(&mut self, t: &str, down: bool, again: bool) {
        self.last_find = t.into();
        let from = t.to_lowercase();
        let mut hit = false;
        match self.tab_mut().map(|t| &mut t.body) {
            Some(Body::File(f)) => hit = f.buffer.find(t, down, again),
            Some(Body::Diff(d)) => {
                let n = d.lines.len();
                let has = |i: &usize| match &d.lines[*i] {
                    crate::DiffLine::Code(r) => {
                        r.old.is_some_and(|o| d.data.old.line(o).to_lowercase().contains(&from))
                            || r.new.is_some_and(|o| d.data.new.line(o).to_lowercase().contains(&from))
                    }
                    crate::DiffLine::Note { text, .. } => text.to_lowercase().contains(&from),
                    crate::DiffLine::Users(_) => false,
                };
                let k = usize::from(again);
                if let Some(i) = (k..n + k).map(|s| if down { (d.sel + s) % n } else { (d.sel + 2 * n - s) % n }).find(has) {
                    d.sel = i;
                    d.bring_caret();
                    hit = true
                }
            }
            Some(Body::Merge(m)) => {
                let (n, k) = (m.lines.len(), usize::from(again));
                let has = |i: &usize| m.words(*i).iter().any(|t| t.to_lowercase().contains(&from));
                if let Some(i) = (k..n + k).map(|s| if down { (m.sel + s) % n } else { (m.sel + 2 * n - s) % n }).find(has) {
                    m.sel = i;
                    hit = true
                }
            }
            None => return,
        }
        if hit {
            self.focus = Pane::Editor;
            self.centre()
        } else {
            self.say(format!("“{t}” isn't in this file"))
        }
    }
}
