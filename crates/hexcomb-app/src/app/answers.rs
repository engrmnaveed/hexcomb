//! What comes back from background work, and what changes in the app because of it.
use super::*;

impl App {
    pub fn take(&mut self, e: Event) {
        self.take_in(e);
        self.mind_reader();
        self.mind_tools();
        self.mind_users()
    }
    fn take_in(&mut self, e: Event) {
        match e {
            Event::History(Ok(l)) => {
                if l.history.complete {
                    self.end(Doing::History)
                }
                self.log.came(l, &mut self.jobs)
            }
            Event::History(Err(e)) => {
                self.end(Doing::History);
                self.log.loaded = true;
                self.log.problem = Some(clean(&e))
            }
            Event::Tracking(t) => self.log.tracking = t,
            Event::Moved => self.read_history(),
            Event::Unfinished(u) => self.merging.unfinished = u,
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
            Event::Found(f, r) => self.log.found(f, r, &mut self.jobs),
            Event::Fetching(p, n) => {
                if let Some(size) = self.shop.size(p) {
                    self.progress(Doing::Get(p), n, size)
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
            Event::Files(n, parts, tools) => {
                parts.into_iter().for_each(|p| self.need(p));
                self.tools_wanted(tools);
                self.end(Doing::Files);
                let before = std::mem::replace(&mut self.names, Arc::new(n));
                self.names_ready = true;
                if let Mode::Pick { what: Picking::File, field, sel, hits } = &self.mode {
                    let (q, chosen) = (field.value(), hits.get(*sel).map(|i| before.get(*i).to_string()));
                    let h = self.matches(Picking::File, &q);
                    // The same file stays chosen, or Enter would open another one than the user sees.
                    let at = h.iter().position(|i| Some(self.names.get(*i)) == chosen.as_deref()).unwrap_or(0);
                    if let Mode::Pick { hits, sel, .. } = &mut self.mode {
                        (*hits, *sel) = (h, at)
                    }
                }
            }
            Event::Tables(id, r) => self.tables_read(id, *r),
            Event::Ignored(i) => self.project.ignored = i.into_iter().collect(),
            Event::Details(id, r) => match r {
                Ok(r) => self.log.details_came(id, r, self.focus == Pane::Files),
                Err(e) => self.say(e),
            },
            Event::Compared(s, f, d) => self.compared(s, f, *d),
            Event::Painted(s, p, a, b, m) => self.painted(s, p, a, b, m),
            Event::Coloured { tab, version, colours } => self.coloured(tab, version, colours),
            Event::Read { tab, version, items, mistakes } => self.file_read(tab, version, items, mistakes),
            Event::Answered(run, name, a) => self.answered(run, name, a),
            Event::Uses(run, name, p, exact) => self.uses(run, name, p, exact),
            Event::Used(run, more) => self.used(run, more),
            Event::Users(tab, state, users, took) => self.users_came(tab, state, users, took),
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
                    self.leave_agents_out()
                }
            }
            Event::MergeChecked(a, c) => self.merge_checked(a, c),
            Event::Changed(c, r) => self.changed_files(*c, r),
            Event::Recovered(all) => self.recovered(all),
            Event::Done(a, r) => self.done(a, r),
            Event::Broke(what, why) => {
                what.into_iter().for_each(|w| self.end(w));
                self.say(why)
            }
        }
    }

    pub(crate) fn review_came(&mut self, r: Result<(Option<String>, Vec<crate::jobs::Work>), String>) {
        self.reviewed(r);
        match std::mem::replace(&mut self.opens, Opens::Nothing) {
            Opens::FirstChange => self.begin_beside(),
            // The project comes first, and stays on screen. Whoever wants to review hears where that is.
            Opens::Waiting if self.note.is_none() => {
                let others = self.review.works.iter().filter(|w| Some(&w.branch) != self.review.into.as_ref());
                let n: usize = others.map(|w| self.work_todo(w).1).sum();
                if n > 0 {
                    let k = self.key_for(Cmd::NextToReview);
                    self.say(format!("{} in other branches to review. {k} goes to the first", count(n, "change")))
                }
            }
            _ => {}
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
                self.merging.decided(&a, &t);
                if !t.is_empty() {
                    self.say(t)
                }
            }
            // A file that was resolved elsewhere, and is taken as it is.
            (Act::Stage { paths, on: true }, Ok(_)) if self.conflicts().any(|s| paths.contains(&s.path)) => {
                self.merging.go_on =
                    Some(self.conflicts().filter(|s| paths.contains(&s.path)).map(|s| (s.path.clone(), s.stages)).collect())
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
            self.project.reload();
            self.read_names()
        }
    }

    pub(crate) fn reload(&mut self) {
        self.next_review = Instant::now();
        self.check_files();
        self.project.reload();
        self.read_names();
        if self.repo.is_some() {
            self.read_history();
            self.jobs.push(Job::Ignored);
            self.look_soon()
        }
    }
}
