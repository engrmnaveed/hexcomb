//! The system clipboard. Where no clipboard program is available, the terminal itself is asked to copy.
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn far() -> bool {
    std::env::var_os("SSH_CONNECTION").is_some()
}
fn has(v: &str) -> bool {
    std::env::var_os(v).is_some_and(|v| !v.is_empty())
}

fn programs(paste: bool) -> Vec<(&'static str, &'static [&'static str])> {
    // Over SSH these would reach the wrong computer's clipboard.
    if far() {
        return vec![];
    }
    let mut out: Vec<(&str, &[&str])> = vec![];
    if cfg!(target_os = "macos") {
        out.push(if paste { ("pbpaste", &[]) } else { ("pbcopy", &[]) })
    }
    if has("WAYLAND_DISPLAY") {
        out.push(if paste { ("wl-paste", &["--no-newline"]) } else { ("wl-copy", &[]) })
    }
    if has("DISPLAY") {
        out.push(if paste { ("xclip", &["-selection", "clipboard", "-o"]) } else { ("xclip", &["-selection", "clipboard"]) });
        out.push(if paste { ("xsel", &["-bo"]) } else { ("xsel", &["-bi"]) })
    }
    out
}

pub fn copy(text: &str) {
    for (p, args) in programs(false) {
        let Ok(mut c) = Command::new(p).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
            continue;
        };
        let sent = c.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
        if c.wait().is_ok_and(|s| s.success()) && sent {
            return;
        }
    }
    let _ = write!(std::io::stdout(), "\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let _ = std::io::stdout().flush();
}

pub fn paste() -> Option<String> {
    programs(true).into_iter().find_map(|(p, args)| {
        let o = Command::new(p).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
    })
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
            (0..4).map(move |i| if i > c.len() { '=' } else { A[(n >> (18 - 6 * i) & 63) as usize] as char })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_standard() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(super::base64(a.as_bytes()), b)
        }
    }
}
