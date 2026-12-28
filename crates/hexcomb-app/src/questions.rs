//! Questions Hexcomb asks, and what each answer does.
use crate::{
    app::*,
    jobs::Act,
    keys::{Cmd, Key, Press, Scope},
    *,
};
use hexcomb_git::Filter;

impl App {
    pub(crate) fn dialog_key(&mut self, p: Press) {
        let Some(d) = &mut self.dialog else { return };
        let n = d.buttons.len();
        let mac = self.term.mac;
        // Enter belongs to the code, so another key has to save it.
        let code = d.in_field && d.field.as_ref().is_some_and(|f| f.code);
        if code && p.ctrl && p.key == Key::Char('s') {
            d.in_field = false;
            d.at = 0;
            return self.dialog_key(Key::Enter.into());
        }
        // The usual editing keys work here as they do in a file.
        if code
            && let Some(f) = &mut d.field
            && let Some(c) = self.keymap.find(Scope::Text, p)
        {
            match c {
                Cmd::Undo => drop(f.text.undo()),
                Cmd::Redo => drop(f.text.redo()),
                Cmd::SelectAll => f.text.select_all(),
                Cmd::Duplicate => f.text.duplicate_line(),
                Cmd::DeleteLine => f.text.delete_line(),
                Cmd::Cut => {
                    let t = f.text.cut();
                    self.copy(t)
                }
                Cmd::Paste => self.effects.push(Effect::Paste),
                _ => {}
            }
            return;
        }
        // While typing, plain letters, arrows and line breaks belong to the field.
        if d.in_field
            && let Some(f) = &mut d.field
            && !(p.key == Key::Enter && !p.shift && !p.alt && !code)
            && !matches!(p.key, Key::Tab | Key::Esc)
        {
            if p.key == Key::Enter && f.lines {
                f.text.new_line()
            } else {
                f.press(p, mac);
            }
            return;
        }
        match p.key {
            Key::Esc => self.dialog = None,
            Key::Tab => {
                if d.field.is_some() {
                    if d.in_field {
                        d.in_field = false;
                        d.at = if p.shift { n - 1 } else { 0 }
                    } else if p.shift && d.at == 0 || !p.shift && d.at + 1 == n {
                        d.in_field = true
                    } else {
                        d.at = if p.shift { d.at - 1 } else { d.at + 1 }
                    }
                } else {
                    d.at = (d.at + if p.shift { n - 1 } else { 1 }) % n
                }
            }
            Key::Right | Key::Down => d.at = (d.at + 1) % n,
            Key::Left | Key::Up => d.at = (d.at + n - 1) % n,
            Key::Enter => {
                let d = self.dialog.take().unwrap();
                let then = d.buttons[if d.in_field { 0 } else { d.at }].1.clone();
                self.answer(then, d.field.map(|f| f.value()).unwrap_or_default())
            }
            Key::Char(c) => {
                if let Some(i) = d.buttons.iter().position(|b| b.0.to_lowercase().starts_with(c.to_ascii_lowercase())) {
                    d.at = i
                }
            }
            _ => {}
        }
    }

    pub(crate) fn answer(&mut self, then: Then, typed: String) {
        let line = typed.trim().to_string();
        match then {
            Then::Close => {}
            Then::Quit => self.leave(),
            Then::QuitWithoutDraft => self.quit = true,
            Then::Do(a) => self.act(a),
            Then::SaveAllAndQuit => {
                if (0..self.tabs.len()).all(|i| self.save(i, false)) {
                    self.leave()
                }
            }
            Then::Connect(only) => self.connect_hosts(only),
            Then::Trust(yes) => {
                if yes {
                    let kept = match &self.repo {
                        Some(r) if !r.knows_folder() => self.notes.trust_folder(r.root()),
                        _ => self.notes.trust(true),
                    };
                    if let Err(e) = kept {
                        self.say(format!("Your choice could not be saved: {e}"))
                    }
                    if let Some(r) = &self.repo {
                        r.trust(true)
                    }
                    self.look_soon();
                    self.seek_tools()
                } else {
                    self.say("Safe mode: nothing in this project can run, and nothing can be changed with Git")
                }
            }
            Then::CloseTab { id, save } => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id)
                    && (!save || self.save(i, false))
                {
                    self.drop_tab(i)
                }
            }
            Then::SaveAnyway(id) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.save(i, true);
                }
            }
            Then::LoadAgain(id) => self.load_again(id),
            Then::SaveMerge(id) => self.save_merge(id),
            Then::OwnPart { tab, chunk } => self.wrote_part(tab, chunk, typed),
            Then::Comment(c) => self.save_comment(hexcomb_review::Comment { text: typed, sent: false, ..c }),
            Then::ClearComments(b) => {
                if let Err(e) = self.notes.clear_comments(&b) {
                    self.say(e.to_string())
                }
                for i in 0..self.tabs.len() {
                    self.line_up(i)
                }
            }
            Then::MarkAll(b) => self.mark_everything(&b),
            Then::GoToLine => match line.split(':').map(|n| n.trim().parse::<usize>().ok()).collect::<Option<Vec<_>>>().as_deref() {
                Some([l, rest @ ..]) => {
                    let (l, c) = (l.saturating_sub(1), rest.first().map_or(0, |c| c.saturating_sub(1)));
                    match self.tab_mut().map(|t| &mut t.body) {
                        Some(Body::File(f)) if f.table.is_some() => {
                            // People count the rows of the table they are looking at.
                            let line = f.buffer.caret.line;
                            let paper = f.table.as_ref().map(|t| &t.paper);
                            let table = paper.and_then(|p| p.tables.iter().find(|t| t.lines.contains(&line)));
                            let found =
                                table.and_then(|t| t.lines.clone().find(|k| paper.is_some_and(|p| p.number(*k) == Some(l as u64 + 1))));
                            match found {
                                Some(k) => f.buffer.go_to(k, 0),
                                None => return self.say(format!("Row {} isn't among those shown here", l + 1)),
                            }
                        }
                        Some(Body::File(f)) => f.buffer.go_to(l, c),
                        Some(Body::Diff(d)) => {
                            if let Some(i) = d.lines.iter().position(|x| matches!(x, crate::DiffLine::Code(r) if r.new == Some(l))) {
                                d.sel = i;
                                d.bring_caret()
                            }
                        }
                        Some(Body::Merge(m)) => {
                            if let Some(i) = m.lines.iter().position(|x| matches!(x, crate::MergeLine::Row(r) if r.ours == Some(l))) {
                                m.sel = i
                            }
                        }
                        None => {}
                    }
                    self.go(Pane::Editor);
                    self.centre()
                }
                _ => {
                    if !line.is_empty() {
                        self.say(format!("“{line}” isn't a line number"))
                    }
                }
            },
            Then::FindText => {
                if !typed.is_empty() {
                    self.find_text(&typed, true, false)
                }
            }
            Then::ReplaceText => {
                if !typed.is_empty() {
                    self.last_find = typed
                }
                self.run(Cmd::Replace)
            }
            Then::Replace => self.replace_in_project(),
            Then::SaveFirst(ids) => self.save_first(ids),
            Then::Make { folder, dir } => self.make(folder, &typed, dir),
            Then::Rename(path) => self.rename(path, &typed),
            Then::Files(c) => self.change_files(c),
            Then::Forget(s) => self.forget_step(&s),
            Then::Filter(f) => self.filter(f),
            Then::FilterText => self.filter(Filter { text: line, ..self.log.filter.clone() }),
            Then::FilterUser => self.filter(Filter { user: line, ..self.log.filter.clone() }),
            Then::FilterPath => self.filter(Filter { path: line.trim_end_matches('/').into(), ..self.log.filter.clone() }),
            Then::NewBranch(at) => {
                if line.is_empty() {
                    self.say("A branch needs a name")
                } else {
                    self.act(Act::NewBranch { name: line, at })
                }
            }
        }
    }

    pub(crate) fn ask_quit(&mut self) {
        let unsaved: Vec<String> = self.tabs.iter().filter(|t| t.dirty()).map(|t| format!("  {}", t.path)).collect();
        if let Some(b) = self.doing(crate::Doing::Act).map(|t| &t.name) {
            let b = b.clone();
            self.dialog = Some(
                Dialog::new("Quit now?", format!("This isn't finished yet: {b}"), vec![("Quit", Then::Quit), ("Wait", Then::Close)])
                    .careful(),
            )
        } else if self.tabs.iter().any(|t| t.dirty() && t.merge().is_some()) {
            self.dialog = Some(
                Dialog::new(
                    "Quit in the middle of a merge?",
                    "Your answers in this file are not saved yet. The merge itself stays as it is, and you can go on with it next time.",
                    vec![("Quit", Then::Quit), ("Stay", Then::Close)],
                )
                .careful(),
            )
        } else if unsaved.is_empty() {
            self.leave()
        } else {
            self.dialog = Some(Dialog::new(
                "Save your changes?",
                unsaved.join("\n"),
                vec![("Save All", Then::SaveAllAndQuit), ("Don't Save", Then::Quit), ("Cancel", Then::Close)],
            ))
        }
    }
    pub(crate) fn leave(&mut self) {
        let Err(e) = self.keep_draft() else { return self.quit = true };
        let body = format!("It isn't used yet, and Hexcomb can't keep it for the next time: {e}");
        let choice = vec![("Quit", Then::QuitWithoutDraft), ("Stay", Then::Close)];
        self.dialog = Some(Dialog::new("Quit without your commit message?", body, choice).careful())
    }
    pub(crate) fn keep_draft(&mut self) -> std::io::Result<()> {
        let t = self.commit.message.plain();
        if self.commit.amend { Ok(()) } else { self.notes.set_draft(&t) }
    }
}
