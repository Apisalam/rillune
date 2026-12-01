//! What the program holds in memory: the heap as the system sees it, and what is kept in
//! the places that could grow. `RILLUNE_MEMORY=1` prints it as it runs.

/// The process heap: bytes in use, and bytes taken from the system for it.
#[cfg(windows)]
pub fn heap() -> (usize, usize) {
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HEAP_SUMMARY, HeapSummary};
    let mut s: HEAP_SUMMARY = unsafe { std::mem::zeroed() };
    s.cb = std::mem::size_of::<HEAP_SUMMARY>() as u32;
    // The call only reads the heap it is given and writes into `s`.
    unsafe { HeapSummary(GetProcessHeap(), 0, &mut s) };
    (s.cbAllocated, s.cbCommitted)
}
#[cfg(not(windows))]
pub fn heap() -> (usize, usize) {
    (0, 0)
}

/// Hand back to the system what is free.
pub fn give_back() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
        // Joins free blocks and lets go of whole pages among them; nothing in use moves.
        unsafe { HeapCompact(GetProcessHeap(), 0) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // Only the allocator's own free pages are given back.
        unsafe { malloc_trim(0) };
    }
    #[cfg(target_os = "linux")]
    unmap();
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // Of every zone, as much as there is.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
}

/// The parts of a listing like `/proc/self/smaps` that are read from a file and hold nothing
/// of one's own: where each begins, and how long it is.
#[cfg(any(target_os = "linux", test))]
fn only_read(smaps: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut part: Option<(usize, usize)> = None;
    for line in smaps.lines() {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { continue };
        if let Some((from, to)) = first.split_once('-')
            && let (Ok(from), Ok(to)) = (usize::from_str_radix(from, 16), usize::from_str_radix(to, 16))
        {
            let may = words.next().unwrap_or_default();
            let file = words.nth(3).unwrap_or_default();
            part = (matches!(may, "r--p" | "r-xp") && file.starts_with('/')).then_some((from, to - from));
        } else if first == "Anonymous:" && words.next() == Some("0") {
            found.extend(part.take());
        }
    }
    found
}

/// The program's own file is mapped, and most of it was read for the start alone. It is let go
/// of; what is needed again comes back from the system's cache, without the disk.
#[cfg(target_os = "linux")]
fn unmap() {
    unsafe extern "C" {
        fn madvise(at: *mut std::ffi::c_void, len: usize, advice: i32) -> i32;
    }
    const DONTNEED: i32 = 4;
    let Ok(smaps) = std::fs::read_to_string("/proc/self/smaps") else { return };
    for (at, len) in only_read(&smaps) {
        // SAFETY: these pages are as the file has them, so that reading them anew is the same.
        unsafe { madvise(at as *mut _, len, DONTNEED) };
    }
    // What the window was drawn on, under X11: the server took it over long ago, and only
    // what changes is drawn and sent again. Nobody draws while this runs.
    const REMOVE: i32 = 9;
    for (at, len) in drawn_on(&smaps) {
        // SAFETY: it is memory of this program's own, which is read as zero from then on.
        unsafe { madvise(at as *mut _, len, REMOVE) };
    }
}

/// The parts of such a listing that a window under X11 is drawn on.
#[cfg(any(target_os = "linux", test))]
fn drawn_on(smaps: &str) -> Vec<(usize, usize)> {
    let part = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (from, to) = words.first()?.split_once('-')?;
        let at = usize::from_str_radix(from, 16).ok()?;
        (words.get(1)? == &"rw-s" && words.get(5)?.starts_with("/dev/shm/softbuffer-x11-")).then_some(())?;
        Some((at, usize::from_str_radix(to, 16).ok()?.checked_sub(at)?))
    };
    smaps.lines().filter_map(part).collect()
}

/// Once, before the threads begin. Every thread on Linux may get a heap of its own, each of
/// which keeps what it once took: one is enough, and what is large goes straight back.
pub fn thrift() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn mallopt(what: i32, value: i32) -> i32;
        }
        const ARENAS: i32 = -8;
        const FROM_THE_SYSTEM: i32 = -3;
        const TRIM: i32 = -1;
        unsafe {
            mallopt(ARENAS, 1);
            mallopt(FROM_THE_SYSTEM, 64 * 1024);
            mallopt(TRIM, 128 * 1024);
        }
    }
}

pub fn asked_for() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RILLUNE_MEMORY").is_some())
}

/// The places in the core that keep things, each with how many.
pub fn kept() -> Vec<(&'static str, usize)> {
    vec![("better", crate::better::kept()), ("streams", crate::stream::kept()), ("lyrics asked", crate::lyrics::kept())]
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_a_window_is_drawn_on_is_found_and_nothing_else() {
        let smaps = "5000-7000 rw-s 00000000 00:01 12 /dev/shm/softbuffer-x11-Ab12 (deleted)
Rss: 8 kB
7000-9000 rw-s 00000000 00:01 13 /dev/shm/pulse-shm-1
9000-a000 r--p 00004000 08:01 11 /usr/bin/rillune
b000-c000 rw-p 00000000 00:00 0 [heap]";
        assert_eq!(super::drawn_on(smaps), [(0x5000, 0x2000)]);
    }
    #[test]
    fn only_what_is_as_the_file_has_it_is_let_go_of() {
        let smaps = "5000-7000 r--p 00000000 08:01 11 /usr/bin/rillune
Rss: 8 kB
Anonymous:             0 kB
7000-9000 r-xp 00002000 08:01 11 /usr/bin/rillune
Anonymous:             0 kB
9000-a000 r--p 00004000 08:01 11 /usr/bin/rillune
Anonymous:             4 kB
a000-b000 rw-p 00005000 08:01 11 /usr/bin/rillune
Anonymous:             0 kB
b000-c000 rw-p 00000000 00:00 0 [heap]
Anonymous:             0 kB
c000-d000 r--s 00000000 00:01 12 /dev/shm/x
Anonymous:             0 kB
d000-e000 r--p 00000000 00:00 0
Anonymous:             0 kB
";
        assert_eq!(super::only_read(smaps), [(0x5000, 0x2000), (0x7000, 0x2000)]);
    }
}
