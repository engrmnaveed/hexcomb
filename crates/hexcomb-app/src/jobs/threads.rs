//! The threads. Each has its own kinds of jobs, and a mistake in one job ends neither the thread nor Hexcomb.
use super::*;

/// One thread and the jobs waiting for it.
#[derive(Default)]
struct Lane {
    state: Mutex<Waiting>,
    wake: Condvar,
}
#[derive(Default)]
struct Waiting {
    jobs: VecDeque<(Job, Arc<AtomicBool>)>,
    running: Option<(Option<u8>, Arc<AtomicBool>)>,
    closed: bool,
}

/// Hands jobs to threads. Newer questions replace older ones of the same kind.
pub struct Runner {
    lanes: Vec<Arc<Lane>>,
}

const LANES: usize = 11;

fn lane(j: &Job) -> usize {
    match j {
        Job::History | Job::Search(..) => 0,
        Job::Details { .. } | Job::Compare { .. } | Job::Merge { .. } => 1,
        Job::Pulse { .. } | Job::Ignored => 2,
        Job::Find { .. } | Job::Files => 3,
        Job::Colour { .. } => 4,
        Job::Act(_) | Job::Change(_) => 5,
        Job::Ask(_) => 6,
        Job::Fetch { .. } | Job::Tool(Order::Get(..)) | Job::Hosts(..) | Job::Connect(..) => 7,
        Job::Tool(_) => 8,
        Job::Tables { .. } => 9,
        Job::Users(_) => 10,
    }
}
/// Jobs with the same number replace each other. The rest all run.
fn replaces(j: &Job) -> Option<u8> {
    match j {
        Job::History => Some(0),
        Job::Search(..) => Some(1),
        Job::Details { .. } => Some(2),
        Job::Compare { .. } => Some(3),
        Job::Find { .. } => Some(4),
        Job::Files => Some(5),
        Job::Pulse { .. } => Some(6),
        Job::Merge { .. } => Some(7),
        Job::Ask(_) => Some(8),
        Job::Users(_) => Some(9),
        Job::Ignored
        | Job::Colour { .. }
        | Job::Tables { .. }
        | Job::Act(_)
        | Job::Change(_)
        | Job::Fetch { .. }
        | Job::Tool(_)
        | Job::Hosts(..)
        | Job::Connect(..) => None,
    }
}

/// What tells the app that a job broke off, so that nothing waits for its answer forever.
fn without_answer(job: &Job) -> Box<dyn FnOnce(String) -> Vec<Event>> {
    match job {
        Job::History => Box::new(|why| vec![Event::History(Err(why))]),
        Job::Pulse { review, .. } => {
            let review = *review;
            Box::new(move |why| review.then_some(Event::Review(Err(why))).into_iter().chain([Event::Pulsed { millis: 0 }]).collect())
        }
        Job::Search(_, f) => {
            let f = f.clone();
            Box::new(|why| vec![Event::Found(f, Err(why))])
        }
        Job::Details { id, .. } => {
            let id = *id;
            Box::new(move |why| vec![Event::Details(id, Err(why))])
        }
        Job::Compare { source, file } => {
            let (source, file) = (source.clone(), file.clone());
            Box::new(|why| vec![Event::Compared(source, file, Box::new(Compared { why: Some(why), ..Compared::default() }))])
        }
        Job::Merge { path, stages } => {
            let (path, stages) = (path.clone(), *stages);
            Box::new(move |why| vec![Event::Merge(path, stages, Box::new(Err(why)))])
        }
        Job::Find { run, .. } => {
            let run = *run;
            Box::new(move |why| vec![Event::Searched(run, Err(why))])
        }
        Job::Tables { tab, .. } => {
            let tab = *tab;
            Box::new(move |why| vec![Event::Tables(tab, Box::new(Err(why)))])
        }
        Job::Ask(a) => {
            let (run, usages) = (a.run, a.usages);
            Box::new(move |why| {
                if usages {
                    vec![Event::Used(run, false), Event::Broke(None, why)]
                } else {
                    vec![Event::Answered(run, String::new(), Answer::Nowhere(why))]
                }
            })
        }
        Job::Users(q) => {
            // Without the line, everything else still works, so nobody has to hear about it.
            let (tab, state) = (q.tab, q.state);
            Box::new(move |_| vec![Event::Users(tab, state, vec![], Some(Duration::from_secs(3)))])
        }
        Job::Fetch { part, .. } => {
            let part = *part;
            Box::new(move |why| vec![Event::Fetched(part, Err(why))])
        }
        Job::Tool(Order::Get(t, _)) => {
            let t = *t;
            Box::new(move |why| vec![Event::Got(t, Err(why))])
        }
        Job::Tool(Order::Start(t, root, _)) => {
            let (t, root) = (*t, root.clone());
            Box::new(move |why| vec![Event::Started(t, root, Err(why))])
        }
        Job::Tool(Order::Check(c)) => {
            let t = c.tool;
            Box::new(move |why| vec![Event::Lost(t, why)])
        }
        Job::Connect(_, all) => {
            let all: Vec<Host> = all.iter().map(|f| f.host).collect();
            Box::new(|why| vec![Event::Connected(all.into_iter().map(|h| (h, Err(why.clone()))).collect())])
        }
        Job::Act(act) => {
            let act = act.clone();
            Box::new(|why| vec![Event::Done(act, Err(why))])
        }
        Job::Change(c) => {
            let c = c.clone();
            Box::new(|why| vec![Event::Changed(c, Err(why))])
        }
        Job::Files => Box::new(|why| vec![Event::Broke(Some(Doing::Files), why)]),
        Job::Ignored | Job::Colour { .. } | Job::Hosts(..) | Job::Tool(Order::Seek(_) | Order::Stop(_)) => {
            Box::new(|why| vec![Event::Broke(None, why)])
        }
    }
}

/// Where something broke off. A job can have helping threads, and then the first place is the one that matters.
static BROKE_AT: Mutex<Vec<String>> = Mutex::new(vec![]);

/// Notes where a job broke off, for the message about it. Only the hook for panics is told.
pub fn broke_off(p: &PanicHookInfo) {
    let place = |l: &Location| Some(format!("{}:{}", Path::new(l.file()).file_name()?.to_str()?, l.line()));
    if let (Some(at), Ok(mut all)) = (p.location().and_then(place), BROKE_AT.lock()) {
        all.push(at)
    }
}

impl Runner {
    pub fn new(
        root: PathBuf,
        repo: Option<Repo>,
        grammars: Arc<Grammars>,
        toolbox: Arc<Toolbox>,
        send: impl Fn(Event) + Send + Sync + Clone + 'static,
    ) -> Self {
        let lanes: Vec<Arc<Lane>> = (0..LANES).map(|_| Arc::default()).collect();
        for l in &lanes {
            let (l, send) = (l.clone(), send.clone());
            let (root, repo, grammars, toolbox) = (root.clone(), repo.clone(), grammars.clone(), toolbox.clone());
            std::thread::spawn(move || {
                let fresh = || Bench::new(root.clone(), repo.clone(), grammars.clone(), toolbox.clone());
                let mut bench = fresh();
                while let Some((job, stop)) = l.next() {
                    let sorry = without_answer(&job);
                    // A mistake in one job must not end all the others that would come after it on this thread.
                    if catch_unwind(AssertUnwindSafe(|| bench.run(job, &stop, &send))).is_err() {
                        // What it remembered may be half done.
                        bench = fresh();
                        let all = BROKE_AT.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default();
                        let at = all.first().map_or(String::new(), |at| format!(" ({at})"));
                        sorry(format!("This broke off because of a mistake in Hexcomb{at}. Everything else goes on"))
                            .into_iter()
                            .for_each(&send)
                    }
                }
            });
        }
        Runner { lanes }
    }
    pub fn submit(&self, job: Job) {
        let l = &self.lanes[lane(&job)];
        let mut w = l.state.lock().unwrap();
        let kind = replaces(&job);
        if kind.is_some() {
            w.jobs.retain(|(j, _)| replaces(j) != kind);
            if let Some((k, stop)) = &w.running
                && *k == kind
            {
                stop.store(true, Relaxed)
            }
        }
        w.jobs.push_back((job, Arc::default()));
        l.wake.notify_one();
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        for l in &self.lanes {
            let mut w = l.state.lock().unwrap();
            w.closed = true;
            w.jobs.clear();
            if let Some((_, s)) = &w.running {
                s.store(true, Relaxed)
            }
            l.wake.notify_one();
        }
    }
}

impl Lane {
    fn next(&self) -> Option<(Job, Arc<AtomicBool>)> {
        let mut w = self.state.lock().unwrap();
        w.running = None;
        loop {
            if w.closed {
                return None;
            }
            if let Some((j, s)) = w.jobs.pop_front() {
                w.running = Some((replaces(&j), s.clone()));
                return Some((j, s));
            }
            w = self.wake.wait(w).unwrap();
        }
    }
}
