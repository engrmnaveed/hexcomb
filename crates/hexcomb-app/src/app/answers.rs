//! What comes back from background work, and what changes in the app because of it.
use super::*;

impl App {
    pub fn take(&mut self, e: Event) {
        self.take_in(e);
        self.mind_reader();
        self.mind_tools()
    }
    fn take_in(&mut self, e: Event) {
        match e {
            Event::History(Ok(l)) => {
                if l.history.complete {
                    self.end(Doing::History)
                }
                self.loaded(l)
            }
            Event::History(Err(e)) => {
                self.end(Doing::History);
                self.log.loaded = true;
                self.log.problem = Some(clean(&e))
            }
            Event::Tracking(t) => self.tracking = t,
            Event::Moved => self.read_history(),
            Event::Unfinished(u) => self.unfinished = u,
            Event::Status(s) => {
                self.status(s);
                self.follow_conflicts()
            }
            Event::Merge(p, s, r) => self.merge_came(p, s, *r),
            Event::MergePainted(p, s, c) => self.merge_painted(&p, s, *c),
            Event::Review(r) => {
                self.end(Doing::Review);
                self.review_came(r)
            }
            Event::Pulsed { millis } => {
                self.looking = false;
                self.next_look = Instant::now() + LOOK.max(Duration::from_millis(millis * 20))
            }
            Event::Found(f, r) => {
                if f == self.log.filter {
                    self.log.busy = false;
                    match r {
                        Ok(g) => {
                            self.log.graph = g;
                            // The rest of a long history can still bring the commit that is looked for.
                            let was = self.log.seek;
                            if self.log.history.complete {
                                self.log.seek = None
                            }
                            self.land(was)
                        }
                        Err(e) => self.log.problem = Some(clean(&e)),
                    }
                }
            }
            Event::Fetching(p, n) => {
                if let Some(size) = self.shop.size(p) {
                    self.progress(Doing::Grammar(p), n, size)
                }
            }
            Event::Fetched(p, r) => self.fetched(p, r),
            Event::Hosts(all, wanted) => self.found_hosts(all, wanted),
            Event::Connected(all) => self.connected(all),
            Event::Sought(all, computer) => self.sought(all, computer),
            Event::Getting(t, n) => self.getting(t, n),
            Event::Got(t, r) => self.got(t, r),
            Event::Started(t, root, r) => self.started(t, root, r),
            Event::Checked(c) => self.checked(*c),
            Event::Lost(t, why) => self.lost(t, why),
            Event::Packages(t) => self.packages_changed(t),
            Event::Files(n, packs, tools) => {
                packs.into_iter().for_each(|p| self.need(p));
                self.tools_wanted(tools);
                self.end(Doing::Files);
                self.names = Arc::new(n);
                self.names_ready = true;
                if let Mode::Pick { what: Picking::File, field, .. } = &self.mode {
                    let q = field.value();
                    let h = self.matches(Picking::File, &q);
                    if let Mode::Pick { hits, .. } = &mut self.mode {
                        *hits = h
                    }
                }
            }
            Event::Tables(id, r) => self.tables_read(id, *r),
            Event::Ignored(i) => self.ignored = i.into_iter().collect(),
            Event::Details(id, r) => {
                let r = match r {
                    Ok(r) => r,
                    Err(e) => return self.say(e),
                };
                if self.selected_commit().is_some_and(|c| c.id == id) {
                    self.file_rows = tree(r.iter().map(|f| f.path.as_str()));
                    if self.focus == Pane::Files {
                        self.file_list.sel = self.file_rows.iter().position(|r| r.leaf).unwrap_or(0)
                    }
                }
                if self.details.len() > 300 {
                    self.details.clear()
                }
                self.details.insert(id, r);
            }
            Event::Compared(s, f, d) => self.compared(s, f, *d),
            Event::Painted(s, p, a, b, m) => self.painted(s, p, a, b, m),
            Event::Coloured { tab, version, colours } => self.coloured(tab, version, colours),
            Event::Read { tab, version, items, mistakes } => self.file_read(tab, version, items, mistakes),
            Event::Answered(run, name, a) => self.answered(run, name, a),
            Event::Uses(run, name, p, exact) => self.uses(run, name, p, exact),
            Event::Used(run, more) => self.used(run, more),
            Event::Hits(run, h) => {
                if run == self.finder.run {
                    self.finder.hits.extend(h)
                }
            }
            Event::Searched(run, r) => {
                if run == self.finder.run {
                    let f = &mut self.finder;
                    f.busy = false;
                    match r {
                        Ok(t) => {
                            f.total = t;
                            let at = f.hits.get(f.sel).cloned();
                            f.hits.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
                            f.sel = if f.sel == 0 { 0 } else { at.and_then(|a| f.hits.iter().position(|h| *h == a)).unwrap_or(0) }
                        }
                        Err(e) => f.problem = Some(clean(&e)),
                    }
                }
            }
            Event::MergeChecked(a, c) => self.merge_checked(a, c),
            Event::Done(a, r) => self.done(a, r),
            Event::Broke(what, why) => {
                what.into_iter().for_each(|w| self.end(w));
                self.say(why)
            }
        }
    }

    pub(crate) fn review_came(&mut self, r: Result<(Option<String>, Vec<crate::jobs::Work>), String>) {
        self.reviewed(r);
        if self.beside {
            self.first_review = false;
            return self.begin_beside();
        }
        // If agents have work waiting, open on it. Otherwise start with the project, as JetBrains does.
        if std::mem::take(&mut self.first_review)
            && self.focus == Pane::Log
            && self.left == Some(Left::Project)
            && self.review.works.iter().any(|w| Some(&w.branch) != self.review.into.as_ref() && self.work_todo(w).1 > 0)
        {
            self.left = Some(Left::Review);
            self.last_left = Left::Review;
            self.focus = Pane::Review
        }
    }

    pub(crate) fn done(&mut self, a: Act, r: Result<String, String>) {
        if !a.doing().is_empty() {
            self.end(Doing::Act)
        }
        match (&a, r) {
            (Act::Commit { .. }, Ok(t)) => {
                self.commit.message = Buffer::new("");
                self.commit.amend = false;
                self.commit.spot = Spot::Text;
                // At worst, the message that was just used is there again next time.
                let _ = self.keep_draft();
                self.say(if t.starts_with("Committed") { t } else { "Committed".to_string() });
                if self.focus == Pane::Message {
                    self.go(Pane::Commit)
                }
            }
            (
                Act::Resolve { .. } | Act::Take { .. } | Act::Merge { stop: true, .. } | Act::FinishMerge { .. } | Act::CancelMerge { .. },
                Ok(t),
            ) => {
                match &a {
                    Act::Resolve { path, stages, .. } => {
                        self.resolved.push(path.clone());
                        self.go_on = Some(vec![(path.clone(), Some(*stages))])
                    }
                    Act::Take { files, .. } => {
                        self.resolved.extend(files.iter().map(|f| f.0.clone()));
                        self.go_on = Some(files.iter().map(|f| (f.0.clone(), Some(f.1))).collect())
                    }
                    // A merge that went through leaves nothing to go on with.
                    _ => {
                        self.resolved.clear();
                        self.go_on = t.is_empty().then(Vec::new)
                    }
                }
                if !t.is_empty() {
                    self.say(t)
                }
            }
            // A file that was resolved elsewhere, and is taken as it is.
            (Act::Stage { paths, on: true }, Ok(_)) if self.conflicts().any(|s| paths.contains(&s.path)) => {
                self.go_on = Some(self.conflicts().filter(|s| paths.contains(&s.path)).map(|s| (s.path.clone(), s.stages)).collect())
            }
            (_, Ok(t)) => {
                if !t.is_empty() {
                    self.say(t)
                }
            }
            // Hooks and Git itself can have a lot to say, so failures get a window of their own.
            (_, Err(e)) => {
                let what = match a {
                    Act::Commit { .. } => "The commit didn't go through",
                    Act::Push { .. } => "The push didn't go through",
                    Act::Merge { .. } | Act::CheckMerge { .. } | Act::FinishMerge { .. } => "The merge didn't go through",
                    Act::Resolve { .. } | Act::Take { .. } => "The result could not be saved",
                    Act::Switch { .. } => "Could not switch branches",
                    _ => "Git could not do that",
                };
                self.dialog = Some(Dialog::new(what, e, vec![("OK", Then::Close)]))
            }
        }
        self.check_files();
        self.look_soon();
        if !matches!(a, Act::Stage { .. } | Act::StageText { .. }) {
            self.read_history()
        }
        if matches!(
            a,
            Act::Rollback { .. }
                | Act::Switch { .. }
                | Act::Update
                | Act::Merge { .. }
                | Act::Take { .. }
                | Act::Resolve { .. }
                | Act::CancelMerge { .. }
        ) {
            self.reload_tree();
            self.read_names()
        }
    }

    pub(crate) fn reload(&mut self) {
        self.check_files();
        self.reload_tree();
        self.read_names();
        if self.repo.is_some() {
            self.read_history();
            self.jobs.push(Job::Ignored);
            self.look_soon()
        }
    }
}
