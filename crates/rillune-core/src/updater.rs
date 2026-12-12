//! Putting a newer Rillune in the place of this one, from inside Rillune.
//!
//! How that is done depends on what this copy is: on Windows the installer does it, a Mac's
//! app is swapped for the one in the disk image, an AppImage is one file and so is its
//! successor, and a Debian package is the system's to install, which asks for the password
//! in a window of its own. The file was checked against its SHA-256 before it comes here
//! (update.rs). The old copy stays until the new one is in its place.

use crate::process::CommandExt as _;
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// What this copy of Rillune is, and so what it is replaced by.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    /// Windows' installer.
    Setup,
    /// A Mac's app, where it lies.
    Bundle(PathBuf),
    /// The one file it was started from.
    AppImage(PathBuf),
    /// Installed by the system's package manager.
    Deb,
    /// Android installs it, when it is asked to.
    Apk,
    /// An iPhone's: AltStore or SideStore installs it over this one, given where it is.
    Ipa,
    /// Nothing to put it in the place of, and why.
    Never(&'static str),
}

impl Way {
    /// Whether a release's file is the one for this copy.
    pub fn wants(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        match self {
            Way::Setup => name.ends_with(".exe") && name.contains("setup"),
            Way::Bundle(_) => name.ends_with(".dmg"),
            Way::AppImage(_) => name.ends_with(&format!("-{}.appimage", std::env::consts::ARCH)),
            Way::Deb => name.ends_with(if cfg!(target_arch = "aarch64") { "_arm64.deb" } else { "_amd64.deb" }),
            Way::Apk => name.ends_with(".apk"),
            Way::Ipa => name.ends_with(".ipa"),
            Way::Never(_) => false,
        }
    }
    /// What its file is called, for the same version.
    pub fn file(&self, version: &str) -> Option<String> {
        Some(match self {
            Way::Setup => format!("Rillune-Setup-{version}.exe"),
            Way::Bundle(_) => format!("Rillune-{version}.dmg"),
            Way::AppImage(_) => format!("Rillune-{version}-{}.AppImage", std::env::consts::ARCH),
            Way::Deb => format!("rillune_{version}_{}.deb", if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" }),
            Way::Apk => format!("Rillune-{version}.apk"),
            Way::Ipa => format!("Rillune-{version}.ipa"),
            Way::Never(_) => return None,
        })
    }
    /// What is about to happen, where it is more than putting a file in place.
    pub fn warns(&self) -> &'static str {
        match self {
            Way::Deb => "Your computer asks for your password before it installs.",
            _ => "",
        }
    }
}

const BY_HAND: &str = "This copy was built by hand, so it is updated the way it was built.";

/// What this copy is.
pub fn way() -> Way {
    let exe = std::env::current_exe().unwrap_or_default();
    if cfg!(windows) {
        return Way::Setup;
    }
    if cfg!(target_os = "android") {
        return Way::Apk;
    }
    if cfg!(target_os = "ios") {
        return Way::Ipa;
    }
    if cfg!(target_os = "macos") {
        return bundle_of(&exe).map_or(Way::Never(BY_HAND), Way::Bundle);
    }
    of_linux(&exe, std::env::var_os("APPIMAGE").map(PathBuf::from), std::env::var_os("APPDIR").map(PathBuf::from))
}

/// The app a Mac's program belongs to.
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    (exe.parent()?.ends_with("Contents/MacOS") && app.extension().is_some_and(|e| e == "app")).then(|| app.to_owned())
}

fn of_linux(exe: &Path, image: Option<PathBuf>, inside: Option<PathBuf>) -> Way {
    if Path::new("/.flatpak-info").is_file() {
        return Way::Never("This is the Flatpak: the new one is on the release page, and is installed over this one.");
    }
    // Both are set for whatever an AppImage starts, so it has to be the one this came out of.
    if let (Some(image), Some(inside)) = (image, inside)
        && exe.starts_with(&inside)
        && image.is_file()
    {
        return Way::AppImage(image);
    }
    if exe.starts_with("/usr/bin") && Path::new("/var/lib/dpkg/info/rillune.list").is_file() {
        return Way::Deb;
    }
    Way::Never(BY_HAND)
}

/// Waits for a process to end, clears away what it ran from, and starts the next. What comes
/// from outside is always an argument, and never part of this.
#[cfg_attr(windows, allow(dead_code))]
const WAIT: &str = "n=0; while kill -0 \"$1\" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.2; n=$((n+1)); done; [ -n \"$2\" ] && rm -rf -- \"$2\"; shift 2; exec \"$@\"";

/// Starts Rillune once this one has closed.
#[derive(Debug, PartialEq)]
pub struct Restart {
    run: Vec<OsString>,
    /// What lay here before, to be cleared away when nothing runs from it any more.
    old: Option<PathBuf>,
}
impl Restart {
    /// Waits for this process to end and starts the new Rillune. To be called right before
    /// closing; where the installer does it, nothing is left to do.
    pub fn go(self) -> Result<()> {
        if self.run.is_empty() {
            return Ok(());
        }
        let mut c = Command::new("/bin/sh");
        c.args(["-c", WAIT, "rillune-restart"]).arg(std::process::id().to_string()).arg(self.old.unwrap_or_default()).args(self.run);
        // What an AppImage set for this one is not true of the next.
        for gone in ["APPIMAGE", "APPDIR", "ARGV0", "OWD", "LD_LIBRARY_PATH"] {
            c.env_remove(gone);
        }
        c.current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        c.spawn().context("Rillune could not be started again. Open it yourself: it is the new one.")?;
        Ok(())
    }
}

/// Put a downloaded and checked file in the place of this Rillune. It may take a while, and
/// may ask the listener for their password. Afterwards: save, [`Restart::go`], and close.
pub fn install(file: &Path, way: &Way) -> Result<Restart> {
    let done = match way {
        Way::Setup => {
            // It closes what is left, replaces it and opens the new version.
            Command::new(file)
                .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/UPDATE=1"])
                .spawn()
                .context("The installer could not be started.")?;
            return Ok(Restart { run: Vec::new(), old: None });
        }
        Way::Bundle(app) => bundle(file, app),
        Way::AppImage(image) => appimage(file, image),
        Way::Deb => deb(file),
        Way::Apk => bail!("Android installs it."),
        Way::Ipa => bail!("AltStore or SideStore installs it."),
        Way::Never(why) => bail!("{why}"),
    };
    let _ = std::fs::remove_file(file);
    done
}

fn run(c: &mut Command) -> Result<String> {
    let name = c.get_program().to_string_lossy().into_owned();
    let out = c.stdin(Stdio::null()).without_console().output().with_context(|| format!("{name} could not be started."))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    bail!("{}", said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("It did not work.").trim())
}

fn may_write(folder: &Path) -> bool {
    let trial = folder.join(format!(".rillune-may-write-{}", std::process::id()));
    let may = std::fs::create_dir(&trial).is_ok();
    let _ = std::fs::remove_dir(&trial);
    may
}

// ------------------------------------------------------------------------------ macOS

/// Where an app is put. One that was opened from its disk image, or that macOS runs from a
/// hidden copy because it was never moved, goes to where apps belong.
fn home_of(app: &Path, home: &Path, may: impl Fn(&Path) -> bool) -> PathBuf {
    let passing = app.starts_with("/Volumes") || app.components().any(|c| c.as_os_str() == "AppTranslocation");
    if !passing {
        return app.to_owned();
    }
    let all = Path::new("/Applications");
    if may(all) { all.join("Rillune.app") } else { home.join("Applications/Rillune.app") }
}

/// A disk image, let go of again whatever happens.
struct Mounted(PathBuf);
impl Drop for Mounted {
    fn drop(&mut self) {
        let _ = run(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&self.0));
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn bundle(image: &Path, app: &Path) -> Result<Restart> {
    let at = std::env::temp_dir().join(format!("rillune-image-{}", std::process::id()));
    std::fs::create_dir_all(&at)?;
    let mounted = Mounted(at);
    run(Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mounted.0).arg(image)).context("The disk image could not be opened.")?;
    let new = mounted.0.join("Rillune.app");
    let id = run(Command::new("/usr/bin/plutil").args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"]).arg(new.join("Contents/Info.plist")))?;
    ensure!(id == "app.rillune.player", "That is not Rillune.");
    run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&new)).context("The new app is damaged, so it was not installed.")?;
    let user = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let place = home_of(app, &user, may_write);
    let folder = place.parent().context("Rillune lies nowhere.")?.to_owned();
    let _ = std::fs::create_dir_all(&folder);
    let n = std::process::id();
    let (coming, going) = (folder.join(format!(".Rillune-new-{n}.app")), folder.join(format!(".Rillune-old-{n}.app")));
    if may_write(&folder) && (!place.exists() || owned(&place)) {
        let copied = run(Command::new("/usr/bin/ditto").arg(&new).arg(&coming)).context("There is no room for the new version.");
        if copied.is_err() {
            let _ = std::fs::remove_dir_all(&coming);
        }
        copied?;
        swap(&coming, &place, &going)?;
    } else {
        // Somebody else put it there: macOS asks for an administrator's password.
        const ASK: [&str; 3] = [
            "on run a",
            "do shell script \"/usr/bin/ditto \" & quoted form of item 1 of a & \" \" & quoted form of item 2 of a & \" && if [ -e \" & quoted form of item 3 of a & \" ]; then /bin/mv \" & quoted form of item 3 of a & \" \" & quoted form of item 4 of a & \"; fi && /bin/mv \" & quoted form of item 2 of a & \" \" & quoted form of item 3 of a & \" && /bin/rm -rf \" & quoted form of item 4 of a with prompt \"Rillune puts its new version in place.\" with administrator privileges",
            "end run",
        ];
        let mut c = Command::new("/usr/bin/osascript");
        for line in ASK {
            c.arg("-e").arg(line);
        }
        run(c.args([&new, &coming, &place, &going])).context("It was not allowed, so nothing has changed.")?;
    }
    let old = going.exists().then_some(going);
    Ok(Restart { run: ["/usr/bin/open".into(), "-n".into(), place.into()].into(), old })
}

/// Whether what lies there can be moved away by this listener.
fn owned(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mine = std::env::var_os("HOME").and_then(|h| std::fs::metadata(h).ok()).map(|m| m.uid());
        std::fs::metadata(path).is_ok_and(|m| mine.is_some_and(|me| m.uid() == me))
    }
    #[cfg(not(unix))]
    {
        path.exists()
    }
}

/// The new one takes the place of the old one, which waits beside it; or nothing happens.
fn swap(coming: &Path, place: &Path, going: &Path) -> Result<()> {
    let there = place.exists();
    if there && let Err(e) = std::fs::rename(place, going) {
        let _ = std::fs::remove_dir_all(coming);
        return Err(e).context("The old version could not be moved.");
    }
    if let Err(e) = std::fs::rename(coming, place) {
        if there {
            let _ = std::fs::rename(going, place);
        }
        let _ = std::fs::remove_dir_all(coming);
        return Err(e).context("The new version could not be put in place.");
    }
    Ok(())
}

// ------------------------------------------------------------------------------ Linux

fn appimage(file: &Path, image: &Path) -> Result<Restart> {
    use std::io::Read;
    let mut head = [0u8; 11];
    std::fs::File::open(file)?.read_exact(&mut head)?;
    ensure!(head.starts_with(b"\x7fELF") && head[8..] == *b"AI\x02", "The downloaded file is not an AppImage.");
    let folder = image.parent().context("Rillune lies nowhere.")?;
    let coming = folder.join(format!(".rillune-new-{}", std::process::id()));
    let placed = (|| -> std::io::Result<()> {
        std::fs::copy(file, &coming)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&coming, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::OpenOptions::new().write(true).open(&coming)?.sync_all()?;
        // The name stays, and with it every shortcut. What runs has the old file open.
        std::fs::rename(&coming, image)
    })();
    if placed.is_err() {
        let _ = std::fs::remove_file(&coming);
    }
    placed.with_context(|| format!("Rillune may not change {}. Move it to a folder of yours and try again.", folder.display()))?;
    Ok(Restart { run: [image.into()].into(), old: None })
}

fn deb(file: &Path) -> Result<Restart> {
    let has = |p: &str| Path::new(p).is_file();
    ensure!(has("/usr/bin/pkexec"), "This computer has no window that asks for the password (pkexec), so the package cannot be installed from here.");
    let mut c = Command::new("/usr/bin/pkexec");
    if has("/usr/bin/apt-get") {
        c.args(["/usr/bin/apt-get", "install", "-y", "--no-install-recommends"]);
    } else {
        c.args(["/usr/bin/dpkg", "-i"]);
    }
    let out = c.arg(file).current_dir("/").stdin(Stdio::null()).output().context("The password could not be asked for.")?;
    if !out.status.success() {
        // 126: the window was closed. 127: the password was wrong, or nobody may.
        ensure!(!matches!(out.status.code(), Some(126 | 127)), "It was not allowed, so nothing has changed.");
        let said = String::from_utf8_lossy(&out.stderr);
        bail!("The package was not installed. {}", said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default().trim());
    }
    Ok(Restart { run: ["/usr/bin/rillune".into()].into(), old: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rillune-updater-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn every_copy_wants_its_own_file_and_no_other() {
        let files = ["Rillune-Setup-0.4.0.exe", "Rillune-0.4.0.dmg", "Rillune-0.4.0-x86_64.AppImage", "rillune_0.4.0_amd64.deb", "Rillune-0.4.0.apk", "Rillune-0.4.0.ipa"];
        let wants = |w: Way| files.iter().filter(|f| w.wants(f) && !w.wants(&format!("{f}.sha256"))).copied().collect::<Vec<_>>();
        assert_eq!(wants(Way::Setup), [files[0]]);
        assert_eq!(wants(Way::Bundle("/Applications/Rillune.app".into())), [files[1]]);
        if cfg!(target_arch = "x86_64") {
            assert_eq!(wants(Way::AppImage("/home/a/Rillune.AppImage".into())), [files[2]]);
            assert_eq!(wants(Way::Deb), [files[3]]);
        }
        assert_eq!(wants(Way::Apk), [files[4]]);
        assert_eq!(wants(Way::Ipa), [files[5]]);
        assert!(wants(Way::Never("")).is_empty());
        // And asks for it by the name it has.
        for w in [Way::Setup, Way::Bundle("/a.app".into()), Way::AppImage("/a".into()), Way::Deb, Way::Apk, Way::Ipa] {
            assert!(w.wants(&w.file("0.4.0").unwrap()), "{w:?}");
        }
        assert_eq!(Way::Never("").file("0.4.0"), None);
    }

    #[test]
    fn a_copy_knows_what_it_is() {
        assert_eq!(bundle_of(Path::new("/Applications/Rillune.app/Contents/MacOS/rillune")), Some("/Applications/Rillune.app".into()));
        assert_eq!(bundle_of(Path::new("/Users/a/My Apps/Mine.app/Contents/MacOS/rillune")), Some("/Users/a/My Apps/Mine.app".into()));
        assert_eq!(bundle_of(Path::new("/Users/a/rillune/target/release/rillune")), None);
        let d = place("what");
        let image = d.join("Rillune.AppImage");
        std::fs::write(&image, b"x").unwrap();
        let inside = d.join("mnt");
        assert_eq!(of_linux(&inside.join("usr/bin/rillune"), Some(image.clone()), Some(inside.clone())), Way::AppImage(image.clone()));
        // Started from a terminal that came out of some AppImage: not ours.
        assert!(matches!(of_linux(&d.join("rillune"), Some(image), Some(inside)), Way::Never(_)));
        assert!(matches!(of_linux(&d.join("rillune"), None, None), Way::Never(_)));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_app_that_is_only_passing_through_goes_where_apps_belong() {
        let home = Path::new("/Users/a");
        let at = |p: &str, may: bool| home_of(Path::new(p), home, |_| may);
        assert_eq!(at("/Applications/Rillune.app", true), Path::new("/Applications/Rillune.app"));
        assert_eq!(at("/Users/a/Desktop/Rillune.app", false), Path::new("/Users/a/Desktop/Rillune.app"));
        assert_eq!(at("/Volumes/Rillune/Rillune.app", true), Path::new("/Applications/Rillune.app"));
        assert_eq!(at("/private/var/folders/x/AppTranslocation/1/d/Rillune.app", false), Path::new("/Users/a/Applications/Rillune.app"));
    }

    #[test]
    fn the_new_one_is_in_place_or_nothing_has_changed() {
        let d = place("swap");
        let (coming, at, going) = (d.join("coming"), d.join("Rillune.app"), d.join("going"));
        let app = |p: &Path, what: &str| {
            std::fs::create_dir_all(p).unwrap();
            std::fs::write(p.join("which"), what).unwrap();
        };
        let which = |p: &Path| std::fs::read_to_string(p.join("which")).ok();
        app(&at, "old");
        app(&coming, "new");
        swap(&coming, &at, &going).unwrap();
        assert_eq!((which(&at).as_deref(), which(&going).as_deref(), coming.exists()), (Some("new"), Some("old"), false));
        // There is nothing that could come: what is there stays.
        std::fs::remove_dir_all(&going).unwrap();
        assert!(swap(&coming, &at, &going).is_err());
        assert_eq!((which(&at).as_deref(), going.exists()), (Some("new"), false));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_appimage_is_replaced_under_its_own_name_and_anything_else_is_not() {
        let d = place("image");
        let (file, image) = (d.join("down.AppImage"), d.join("My Rillune.AppImage"));
        std::fs::write(&image, b"old").unwrap();
        std::fs::write(&file, b"\x7fELF\x02\x01\x01\x00AI\x02 the new one").unwrap();
        let r = appimage(&file, &image).unwrap();
        assert_eq!(r, Restart { run: [image.clone().into()].into(), old: None });
        assert!(std::fs::read(&image).unwrap().ends_with(b"the new one"));
        for bad in [&b"<html>not found</html>"[..], b"\x7fELF\x02\x01\x01\x00\0\0\0 a program", b""] {
            std::fs::write(&file, bad).unwrap();
            assert!(appimage(&file, &image).is_err());
            assert!(std::fs::read(&image).unwrap().ends_with(b"the new one"));
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "nothing is left lying about");
        assert!(appimage(&file, &d.join("nowhere/Rillune.AppImage")).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_copy_that_cannot_be_replaced_says_why() {
        let e = install(Path::new("/nowhere"), &Way::Never(BY_HAND)).unwrap_err().to_string();
        assert!(e.contains("built by hand"), "{e}");
    }

    /// The new one starts when this one has gone, with its name kept in one piece.
    #[cfg(unix)]
    #[test]
    fn it_is_started_again_once_this_one_is_gone() {
        let d = place("again");
        let (says, old) = (d.join("it's said"), d.join("old; rm"));
        std::fs::create_dir_all(&old).unwrap();
        let script = d.join("a b.sh");
        std::fs::write(&script, "#!/bin/sh\necho \"$1\" > \"$2\"\n").unwrap();
        // This process lives on, so the wait is tried with one that has ended.
        let mut gone = Command::new("/bin/sh").args(["-c", "exit 0"]).spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        let ok = Command::new("/bin/sh").args(["-c", WAIT, "rillune-restart"]).arg(pid.to_string()).arg(&old).arg("/bin/sh").arg(&script).arg("one two").arg(&says).status().unwrap();
        assert!(ok.success());
        assert_eq!(std::fs::read_to_string(&says).unwrap(), "one two\n");
        assert!(!old.exists());
        let _ = std::fs::remove_dir_all(d);
    }
}
