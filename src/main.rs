#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The theme audit writes its whole report as one literal, and that literal is larger
// than the default macro expansion depth allows.
#![recursion_limit = "256"]
mod app;
mod fonts;
mod icons;
/// The core's integrations, plus the one that needs the GPUI window.
mod integrations {
    pub use rillune_core::integrations::*;
    pub mod window;
}
mod verify;
#[allow(unused_imports)]
use rillune_core::{audio, download, dsp, imports, library, lyrics, model, pack, palette, pcm, process, provider, recommend, source, spectrum, store, stream, theme, tools, work};

fn main() {
    // The clock a smoke run reads: everything from process entry to the first
    // frame the app builds.
    app::START.set(std::time::Instant::now()).ok();
    if let Err(error) = run() {
        eprintln!("Rillune: {error:#}");
        std::process::exit(1)
    }
}
/// The player's window is on screen; from then on a failure is not about opening it.
pub static OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The main window needs a graphics driver. Where there is none that works (Linux in a
/// virtual machine, a remote desktop), performance mode opens instead: it needs none.
#[cfg(target_os = "linux")]
fn open_without_a_driver() {
    let normal = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        normal(info);
        if !OPENED.load(std::sync::atomic::Ordering::Relaxed) && hand_over(Some("--slim")).is_ok() {
            eprintln!("Rillune: the main window could not open here, so performance mode opens instead.");
            std::process::exit(0);
        }
    }));
}

/// macOS takes what a program freed back only if the program was started that way, which the
/// package asks for but not every way of opening it heeds. So it begins once more, as the same
/// process, before anything is there that would have to be begun again.
#[cfg(target_os = "macos")]
fn thrifty() {
    use std::os::unix::process::CommandExt;
    const ASK: &str = "MallocSpaceEfficient";
    if std::env::var_os(ASK).is_none()
        && let Ok(me) = std::env::current_exe()
    {
        // It comes back only if it did not work, and then everything goes on as it is.
        let _ = std::process::Command::new(me).args(std::env::args_os().skip(1)).env(ASK, "1").exec();
    }
}

fn run() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    thrifty();
    let args: Vec<_> = std::env::args().skip(1).collect();
    // One command makes the player show up in the applications grid, which is the
    // difference between a downloaded binary and an installed app.
    match args.first().map(String::as_str) {
        Some("--install-desktop") => {
            let placed = pack::install()?;
            println!(
                "Rillune is in the applications menu: {}",
                placed.entry.display()
            );
            println!("Starting from: {}", placed.executable.display());
            println!("Icon: {}", placed.icon.display());
            return Ok(());
        }
        Some("--uninstall-desktop") => {
            let removed = pack::uninstall()?;
            if removed.is_empty() {
                println!("Rillune had not added a menu entry.");
            } else {
                println!("Removed {} files:", removed.len());
                for path in removed {
                    println!("  {}", path.display());
                }
            }
            return Ok(());
        }
        Some("--update") => return update_here(),
        _ => {}
    }
    if args.first().is_some_and(|s| s.starts_with("--verify-")) {
        return verify::run(&args);
    }
    rillune_plugins::register();
    let resume = args.iter().any(|a| a == "--resume");
    let instance = single_instance(resume);
    // The lean edition (performance mode), drawn with Slint.
    let kept = store::Store::open(&store::data_dir().join("library.sqlite"))
        .and_then(|s| s.state::<model::Settings>("settings"))
        .unwrap_or_default();
    // Said in so many words, or the one it was closed in.
    let asked = ["--slim", "--lite", "--full"].into_iter().find(|e| args.iter().any(|a| a == e));
    // The window is this one. Classic and Columns are designs of their own, and the old
    // full window is only there to draw Columns.
    let skin = theme::skin(&kept.theme);
    let slim = asked == Some("--slim")
        || asked != Some("--lite") && skin == theme::Skin::Rillune
        || asked.is_none() && skin == theme::Skin::Columns && kept.edition == "slim";
    if slim {
        let result = rillune_slim::run();
        drop(instance);
        if let Err(error) = &result {
            eprintln!("Rillune: {error:#}");
        }
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    // The classic skin is the lightweight window: no GPU renderer at all. It is
    // chosen by its saved skin or by `--lite`, before GPUI is ever started.
    let classic = args.iter().any(|a| a == "--lite")
        || asked.is_none() && theme::skin(&kept.theme) == theme::Skin::Amp;
    if classic {
        let exit = rillune_lite::run(resume)?;
        if exit == rillune_lite::Exit::FullPlayer {
            drop(instance);
            hand_over(None)?;
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    open_without_a_driver();
    // Opened here, it opens here the next time.
    if kept.edition != "full"
        && let Ok(store) = store::Store::open(&store::data_dir().join("library.sqlite"))
    {
        let _ = store.save_state("settings", &model::Settings { edition: "full".into(), ..kept });
    }
    let result = app::run();
    // Everything worth keeping is saved by now. Leave at once rather than wait on
    // audio and window threads tearing themselves down: a quit, or a hand-over to
    // the classic window, must not leave a process behind.
    drop(instance);
    if let Err(error) = &result {
        eprintln!("Rillune: {error:#}");
    }
    std::process::exit(if result.is_ok() { 0 } else { 1 })
}

/// Look for a newer Rillune, put it in the place of this one and start it: what the button
/// does, said in a terminal.
fn update_here() -> anyhow::Result<()> {
    use rillune_core::{update, updater};
    let way = updater::way();
    println!("Rillune {}: {way:?}", update::current());
    let Some(release) = update::latest()? else {
        println!("Rillune is up to date.");
        return Ok(());
    };
    println!("Rillune {} is out.", release.version);
    anyhow::ensure!(release.here(), "Its package for this computer is not there yet. Try again in half an hour.");
    let mut said = 0;
    let file = update::download(&release, &update::download_dir(), |done, total| {
        let tenth = done * 10 / total.max(1);
        if tenth > said {
            said = tenth;
            println!("{}0 percent", tenth);
        }
        true
    })?;
    println!("Checked. {}", way.warns());
    let restart = updater::install(&file, &way)?;
    println!("Rillune {} is in place and opens now.", release.version);
    restart.go()
}

/// Start the other window and let this process end: the full player hands over to
/// the classic window and back. The new process waits for this one's lock, then
/// plays on from the saved position.
pub fn hand_over(edition: Option<&str>) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let mut command = std::process::Command::new(exe);
    command.args(edition);
    command.arg("--resume");
    // Off the parent's process group on Unix, so the new window outlives this one
    // and a terminal closing does not take it along.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()?;
    Ok(())
}

/// One player per library. A second launch, from a shortcut pressed twice or a
/// start menu entry, brings the running window forward and leaves, rather than
/// starting a second player that fights the first over the sound and the catalogue.
/// The lock lives in the data folder, so a test run with a folder of its own is
/// never turned away. If the lock cannot be taken for any other reason the
/// player starts anyway.
fn single_instance(resume: bool) -> Option<std::fs::File> {
    let dir = store::data_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("rillune.lock"))
        .ok()?;
    // A window taking over waits for the one handing over to let go.
    let tries = if resume { 100 } else { 1 };
    for attempt in 0..tries {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) if attempt + 1 < tries => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                bring_forward();
                std::process::exit(0)
            }
            Err(_) => return None,
        }
    }
    None
}

#[cfg(windows)]
fn bring_forward() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };
    let title: Vec<u16> = "Rillune".encode_utf16().chain(Some(0)).collect();
    // SAFETY: the title is a NUL-terminated UTF-16 string that outlives the call,
    // and a null class name asks for any window class.
    unsafe {
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        if !window.is_null() {
            // Shown from the tray, restored from the taskbar, and a maximised window
            // left maximised.
            ShowWindow(window, SW_SHOW);
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    }
}

#[cfg(not(windows))]
fn bring_forward() {
    eprintln!("Rillune is already running.");
}
