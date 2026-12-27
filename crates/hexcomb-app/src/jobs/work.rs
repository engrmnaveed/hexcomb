//! What agents and people have changed: every worktree and the latest branches, each compared with where it started.
use super::*;

impl Bench {
    /// Only what changed in this folder.
    pub(crate) fn work_here(&mut self, repo: &Repo) -> Result<Work, String> {
        let trees = words(repo.worktrees())?;
        let here = trees.iter().find(|t| t.path == repo.root()).ok_or("This folder isn't a worktree")?;
        let into = repo.default_branch();
        let refs = words(repo.reader().refs())?;
        let target = &targets(&refs, &into);
        let never = AtomicBool::new(false);
        Ok(self.work(repo, Some(here), here.head.branch.clone(), here.head.commit, target, &into, &mut HashMap::new(), &never))
    }

    /// Everything that might need a look: worktrees first, then recent branches that have none.
    pub(super) fn review(&mut self, repo: &Repo, stop: &AtomicBool) -> Result<(Option<String>, Vec<Work>), String> {
        let trees = words(repo.worktrees())?;
        let refs = words(repo.reader().refs())?;
        let into = repo.default_branch();
        let target = &targets(&refs, &into);
        let mut out = vec![];
        let mut used = HashMap::new();
        for t in &trees {
            out.push(self.work(repo, Some(t), t.head.branch.clone(), t.head.commit, target, &into, &mut used, stop));
        }
        let reader = repo.reader();
        let taken = |n: &str| trees.iter().any(|t| t.head.branch.as_deref() == Some(n));
        let mut loose: Vec<(i64, &Ref)> = refs
            .iter()
            .filter(|r| r.kind == RefKind::Local && Some(&r.name) != into.as_ref() && !taken(&r.name))
            .filter_map(|r| Some((reader.commit(r.target).ok()?.committed, r)))
            .collect();
        loose.sort_by_key(|l| std::cmp::Reverse(l.0));
        for (_, r) in loose.into_iter().take(MOST_BRANCHES) {
            let w = self.work(repo, None, Some(r.name.clone()), Some(r.target), target, &into, &mut used, stop);
            if w.commits > 0 && !w.files.is_empty() {
                out.push(w)
            }
        }
        // A comparison that was stopped halfway says nothing worth keeping.
        if !stop.load(Relaxed) {
            self.known = used
        }
        Ok((into, out))
    }

    #[allow(clippy::too_many_arguments)]
    fn work(
        &mut self,
        repo: &Repo,
        tree: Option<&Worktree>,
        branch: Option<String>,
        tip: Option<Id>,
        target: &[Id],
        into: &Option<String>,
        used: &mut Known,
        stop: &AtomicBool,
    ) -> Work {
        let folder = tree.map(|t| t.path.clone());
        let home = branch.is_some() && branch == *into;
        let base = match (tip, target) {
            (Some(a), [_, ..]) if !home => repo.common_ancestor(a, target).or(Some(a)),
            _ => tip,
        };
        let mut w = Work {
            branch: branch.unwrap_or_else(|| tip.map_or("no branch".into(), |t| t.to_string()[..8].to_string())),
            folder: folder.clone(),
            tip,
            base,
            main: tree.is_some_and(|t| t.main),
            commits: 0,
            loose: 0,
            files: vec![],
            broken: HashMap::new(),
            problem: None,
        };
        let Some(base) = base else { return w };
        let loose = tree.and_then(|t| repo.status(&t.path).ok());
        w.loose = loose.as_ref().map_or(0, Vec::len);
        let files = match &folder {
            Some(f) => repo.changed_since(f, base, tip, loose.as_deref()),
            None => tip.map_or(Ok(vec![]), |t| repo.commit_files(t, Some(base))),
        };
        match files {
            Ok(files) => {
                let at = folder.unwrap_or_default();
                let state = |f: FileChange| {
                    let mut h = DefaultHasher::new();
                    (
                        f.old.map(|i| i.to_string()),
                        f.new.map(|i| i.to_string()),
                        &f.was,
                        f.old_mode,
                        f.new_mode,
                        if f.new.is_none() { disk::stamp(&at.join(&f.path)) } else { None },
                        // Errors can be seen only when the grammar is there.
                        Language::of(&f.path).is_some_and(|l| self.grammars.works(l)),
                        Part::Reader.is_here(&self.grammars),
                    )
                        .hash(&mut h);
                    ((if f.new.is_none() { at.clone() } else { PathBuf::new() }, f.path.clone()), h.finish(), f)
                };
                let files: Vec<_> = files.into_iter().map(state).collect();
                let is_news = |(key, now, _): &&(_, u64, _)| self.known.get(key).is_none_or(|k| k.0 != *now);
                let news: Vec<&FileChange> = files.iter().filter(is_news).map(|f| &f.2).collect();
                let back = repo.back_again(&at, &news, loose.as_deref().unwrap_or_default());
                for (key, now, f) in files {
                    let known = self.known.get(&key).filter(|k| k.0 == now).map(|k| k.1.clone());
                    let (p, wrong) = match known.or_else(|| back.contains(&f.path).then_some(None)) {
                        Some(None) => {
                            used.insert(key, (now, None));
                            continue;
                        }
                        Some(Some((p, wrong))) => (p, Some(wrong)),
                        None => {
                            let source = Source::Review { branch: String::new(), folder: Some(at.clone()), base: Some(base) };
                            let c = compare(repo, &self.grammars, &source, &f, stop);
                            let known = Language::of(&f.path).filter(|l| self.grammars.works(*l));
                            let wrong = known.map_or(Some(0), |l| Some(new_mistakes(&self.grammars, c.old.raw(), c.new.raw(), l)?.len()));
                            (c.prints, wrong)
                        }
                    };
                    if let Some(n) = wrong.filter(|n| *n > 0) {
                        w.broken.insert(f.path.clone(), n);
                    }
                    // Where nobody could say what is wrong, the next look asks again.
                    if let Some(n) = wrong {
                        used.insert(key, (now, Some((p.clone(), n))));
                    }
                    w.files.push((f, p));
                }
            }
            Err(e) => w.problem = Some(e.0),
        }
        if let Some(t) = tip
            && t != base
        {
            w.commits = repo.distance(base, t)
        }
        w
    }
}

const MOST_BRANCHES: usize = 30;

/// Where the finished work is: on the branch it goes into, here and on the server. People often leave their own copy of that branch
/// behind for weeks, and what the server has already is no news.
fn targets(refs: &[Ref], into: &Option<String>) -> Vec<Id> {
    let Some(b) = into else { return vec![] };
    let here = refs.iter().find(|r| r.kind == RefKind::Local && r.name == *b);
    let there = refs.iter().find(|r| r.kind == RefKind::Remote && r.name.strip_prefix("origin/") == Some(b));
    here.into_iter().chain(there).map(|r| r.target).collect()
}
