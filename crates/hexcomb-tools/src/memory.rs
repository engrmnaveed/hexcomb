//! How much memory a tool takes, and how much this computer has. Each system tells it in its own way.
#[cfg(not(windows))]
use std::process::Child;

/// The memory a program takes right now, in bytes.
#[cfg(target_os = "linux")]
pub fn memory_of(c: &Child) -> Option<u64> {
    kilobytes(&std::fs::read_to_string(format!("/proc/{}/status", c.id())).ok()?, "VmRSS:")
}
/// How much memory this computer has, in bytes.
#[cfg(target_os = "linux")]
pub fn of_this_computer() -> Option<u64> {
    kilobytes(&std::fs::read_to_string("/proc/meminfo").ok()?, "MemTotal:")
}
#[cfg(target_os = "linux")]
fn kilobytes(text: &str, name: &str) -> Option<u64> {
    let n: u64 = text.lines().find_map(|l| l.strip_prefix(name))?.split_whitespace().next()?.parse().ok()?;
    Some(n * 1024)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn number(program: &str, args: &[&str]) -> Option<u64> {
    let o = std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}
/// The memory a program takes right now, in bytes.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn memory_of(c: &Child) -> Option<u64> {
    number("/bin/ps", &["-o", "rss=", "-p", &c.id().to_string()]).map(|k| k * 1024)
}
/// How much memory this computer has, in bytes.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn of_this_computer() -> Option<u64> {
    number("/usr/sbin/sysctl", &["-n", "hw.memsize"])
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::{ffi::c_void, mem::size_of, os::windows::io::AsRawHandle, process::Child};

    /// PROCESS_MEMORY_COUNTERS
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        most: usize,
        now: usize,
        others: [usize; 6],
    }
    /// MEMORYSTATUSEX
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        size: u32,
        load: u32,
        all: u64,
        others: [u64; 6],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut Counters, size: u32) -> i32;
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }

    pub fn memory_of(c: &Child) -> Option<u64> {
        let mut n = Counters { size: size_of::<Counters>() as u32, ..Counters::default() };
        // SAFETY: the handle belongs to a child that we still own, and the size says how much may be written.
        let ok = unsafe { K32GetProcessMemoryInfo(c.as_raw_handle(), &mut n, n.size) };
        (ok != 0).then_some(n.now as u64)
    }
    pub fn of_this_computer() -> Option<u64> {
        let mut s = Status { size: size_of::<Status>() as u32, ..Status::default() };
        // SAFETY: the size says how much may be written.
        let ok = unsafe { GlobalMemoryStatusEx(&mut s) };
        (ok != 0).then_some(s.all)
    }
}
#[cfg(windows)]
pub use windows::{memory_of, of_this_computer};

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_are_plausible() {
        let all = super::of_this_computer().unwrap();
        assert!(all > 500 << 20, "{all}");
        // This very program, listing its tests, would be too quick. One that waits for input isn't.
        let mut c = std::process::Command::new(if cfg!(windows) { "more" } else { "cat" });
        c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null());
        let mut c = if cfg!(windows) {
            let mut w = std::process::Command::new("cmd");
            w.args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null());
            w.spawn().unwrap()
        } else {
            c.spawn().unwrap()
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        let n = super::memory_of(&c);
        let _ = c.kill();
        let _ = c.wait();
        let n = n.unwrap();
        assert!(n > 100 << 10 && n < 200 << 20, "{n}");
    }
}
