//! What each job does, and the events it answers with.
use super::*;

fn state(refs: &[Ref], head: &Head) -> u64 {
    let mut h = DefaultHasher::new();
    for r in refs {
        (&r.name, r.target.as_slice()).hash(&mut h)
    }
    (&head.branch, head.commit.map(|c| c.to_string())).hash(&mut h);
    h.finish()
}

impl Bench {
    pub fn run(&mut self, job: Job, stop: &AtomicBool, send: &(dyn Fn(Event) + Sync)) {
        match job {
            Job::Files => {
                let names = hexcomb_search::files(&self.root, stop);
                let mut parts: Vec<Part> = names.iter().filter_map(|n| Some(Part::Grammar(Language::of(n)?.pack()?))).collect();
                // Many files can have such a name, and only the first bytes tell. A few are enough.
                let table = |n: &&str| hexcomb_tables::Kind::likely(n) && tables::kind_of(n, &self.root.join(n)).is_some();
                if names.iter().filter(|n| hexcomb_tables::Kind::likely(n)).take(200).any(|n| table(&n)) {
                    parts.push(Part::Reader)
                }
                parts.sort();
                parts.dedup();
                let tools = Toolbox::wanted(&names);
                return send(Event::Files(names, parts, tools));
            }
            Job::Hosts(p, wanted) => return send(Event::Hosts(connect::look(&p), wanted)),
            Job::Connect(p, all) => return send(Event::Connected(all.iter().map(|f| (f.host, connect::add(f, &p))).collect())),
            Job::Fetch { part, shop, stop } => {
                let r = match part.program(&self.grammars) {
                    Some(p) => shop.fetch(part, &p, &stop, &|n| send(Event::Fetching(part, n))),
                    None => Err("there is no place to keep it".into()),
                };
                return send(Event::Fetched(part, r));
            }
            Job::Find { query, run } => {
                let r = hexcomb_search::text(&self.root, &query, MOST_HITS, stop, |h| send(Event::Hits(run, h)));
                if !stop.load(Relaxed) {
                    send(Event::Searched(run, r))
                }
                return;
            }
            Job::Colour { tab, version, text, language, path, tip } => {
                // Colours come first, because they are what people see.
                let g = self.grammars.clone();
                let colours = g.colour(&text, language).unwrap_or_default();
                send(Event::Coloured { tab, version, colours });
                if let Some(r) = g.read(&text, language) {
                    let before = || {
                        let r = self.repo.as_ref()?.reader();
                        let id = r.file_at(tip.or(r.head().commit)?, &path).ok()??;
                        String::from_utf8(r.blob(id).ok()?).ok()
                    };
                    let old = if r.mistakes.is_empty() { None } else { before() };
                    // Only what is surely new is called new.
                    let new = leads::fresh(&g, old.as_deref(), &text, language, r.mistakes.clone()).unwrap_or_default();
                    let mistakes = r.mistakes.into_iter().map(|m| (!new.contains(&m), m)).map(|(old, m)| (m, old)).collect();
                    send(Event::Read { tab, version, items: r.items, mistakes })
                }
                return;
            }
            Job::Tables { tab, kind, full, more } => {
                let r = tables::read(&self.grammars, kind, &full, &more, stop);
                return send(Event::Tables(tab, Box::new(r)));
            }
            Job::Ask(a) => return leads::answer(&a, self.repo.as_ref(), &self.grammars, &self.toolbox, send),
            Job::Users(q) => return callers::who_uses(&q, self.repo.as_ref(), &self.grammars, &self.toolbox, send),
            Job::Tool(o) => return self.toolbox.run(o, send),
            Job::Change(c) => {
                let r = c.run(&self.root);
                return send(Event::Changed(c, r));
            }
            _ => {}
        }
        let Some(repo) = self.repo.clone() else { return };
        match job {
            Job::History => {
                let r = history(&repo, stop, send);
                if let Err(e) = r {
                    send(Event::History(Err(e)))
                }
                if !stop.load(Relaxed)
                    && let Ok(t) = repo.tracking()
                {
                    send(Event::Tracking(t))
                }
            }
            Job::Pulse { seen, status, review } => {
                let started = std::time::Instant::now();
                let r = repo.reader();
                if seen != 0 && r.refs().is_ok_and(|refs| state(&refs, &r.head()) != seen) {
                    send(Event::Moved)
                }
                if status {
                    send(Event::Unfinished(repo.unfinished()));
                    send(Event::Status(words(repo.status(repo.root()))))
                }
                if review {
                    let found = self.review(&repo, stop);
                    if !stop.load(Relaxed) {
                        send(Event::Review(found))
                    }
                }
                send(Event::Pulsed { millis: started.elapsed().as_millis() as u64 })
            }
            Job::Search(h, f) => {
                let r = words(repo.search_history(&f)).map(|ids| {
                    let mut rows: Vec<u32> = ids
                        .iter()
                        .filter_map(|i| h.row(*i))
                        .chain((f.text.len() >= 4).then(|| h.row_by_prefix(&f.text)).flatten())
                        .map(|r| r as u32)
                        .collect();
                    rows.sort_unstable();
                    rows.dedup();
                    Graph::new(&h, Some(rows))
                });
                if !stop.load(Relaxed) {
                    send(Event::Found(f, r))
                }
            }
            Job::Ignored => send(Event::Ignored(repo.ignored())),
            Job::Details { id, parent } => send(Event::Details(id, words(repo.commit_files(id, parent)))),
            Job::Compare { source, file } => {
                let c = compare(&repo, &self.grammars, &source, &file, stop);
                if stop.load(Relaxed) {
                    return;
                }
                let sides = [&c.old, &c.new].map(|t| t.raw().to_string());
                send(Event::Compared(source.clone(), file.clone(), Box::new(c)));
                if let Some(l) = Language::of(&file.path) {
                    let wrong = new_mistakes(&self.grammars, &sides[0], &sides[1], l).unwrap_or_default();
                    let [a, b] = sides.map(|t| self.grammars.colour(&t, l));
                    send(Event::Painted(source, file.path, a, b, wrong))
                }
            }
            Job::Merge { path, stages } => {
                let r = three(&repo, &path, &stages);
                let sides = r.as_ref().ok().map(|r| [&r.merge.base, &r.merge.ours, &r.merge.theirs].map(|t| t.raw().to_string()));
                send(Event::Merge(path.clone(), stages, Box::new(r)));
                if let (Some(sides), Some(l)) = (sides, Language::of(&path)) {
                    send(Event::MergePainted(path, stages, Box::new(sides.map(|t| self.grammars.colour(&t, l).unwrap_or_default()))))
                }
            }
            Job::Act(act) => {
                let r = act_on(&repo, &act, send);
                if let Some(r) = r {
                    send(Event::Done(act, r))
                }
            }
            Job::Files | Job::Find { .. } | Job::Colour { .. } | Job::Tables { .. } | Job::Ask(_) | Job::Fetch { .. } | Job::Tool(_) => {}
            Job::Hosts(..) | Job::Connect(..) | Job::Change(_) | Job::Users(_) => {}
        }
    }
}

fn history(repo: &Repo, stop: &AtomicBool, send: &(dyn Fn(Event) + Sync)) -> Result<(), String> {
    let r = repo.reader();
    let (refs, head) = (words(r.refs())?, r.head());
    let seen = state(&refs, &head);
    let pack = |h: History| {
        let graph = Graph::new(&h, None);
        Event::History(Ok(Loaded {
            mine: head.commit.map_or(vec![], |c| h.reachable(c)),
            graph,
            history: Arc::new(h),
            refs: refs.clone(),
            head: head.clone(),
            seen,
        }))
    };
    // Git keeps times in whole seconds, so commits by several agents can tie. The current branch comes first then.
    let tips = head.commit.into_iter().chain(refs.iter().map(|r| r.target)).collect();
    if let Some(h) = words(r.history(tips, stop, |h| send(pack(h))))? {
        send(pack(h))
    }
    Ok(())
}
