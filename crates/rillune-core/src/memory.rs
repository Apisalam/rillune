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
}

pub fn asked_for() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RILLUNE_MEMORY").is_some())
}

/// The places in the core that keep things, each with how many.
pub fn kept() -> Vec<(&'static str, usize)> {
    vec![("better", crate::better::kept()), ("streams", crate::stream::kept()), ("lyrics asked", crate::lyrics::kept())]
}
