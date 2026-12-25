//! A small server for tests. It takes the place of everything that Hexcomb downloads from.
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

/// Serves files from memory, slowly if asked to, and counts the requests.
pub struct Server {
    pub at: String,
    pub files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    pub slow: Arc<AtomicBool>,
    pub asked: Arc<AtomicU32>,
}
impl Server {
    pub fn start() -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let s = Server {
            at: format!("http://{}/", l.local_addr().unwrap()),
            files: Arc::default(),
            slow: Arc::default(),
            asked: Arc::default(),
        };
        let (files, slow, asked) = (s.files.clone(), s.slow.clone(), s.asked.clone());
        thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (files, slow, asked) = (files.clone(), slow.clone(), asked.clone());
                thread::spawn(move || {
                    let mut lines = BufReader::new(&c).lines();
                    let first = lines.next().and_then(Result::ok).unwrap_or_default();
                    while lines.next().and_then(Result::ok).is_some_and(|l| !l.is_empty()) {}
                    asked.fetch_add(1, Relaxed);
                    let name = first.split(' ').nth(1).unwrap_or("").trim_start_matches('/').to_string();
                    let file = files.lock().unwrap().get(&name).cloned();
                    let mut c = &c;
                    let Some(f) = file else {
                        let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    };
                    let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", f.len()).as_bytes());
                    for part in f.chunks(f.len() / 20 + 1) {
                        if c.write_all(part).is_err() {
                            return;
                        }
                        if slow.load(Relaxed) {
                            thread::sleep(Duration::from_millis(150))
                        }
                    }
                });
            }
        });
        s
    }
}
