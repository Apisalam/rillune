//! Putting Rillune where a desktop can find it, so it opens from the app grid like
//! any other player rather than from a terminal.
//!
//! The desktop entry, the icon and the executable are the three pieces. The entry
//! lives in `packaging/rillune.desktop` with two placeholders so the file shipped in
//! a package and the file written by `--install-desktop` are the same text, and the
//! icons are the ones `tools/make-icons.py` draws.

use anyhow::{Context, Result, anyhow};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The menu entry, with `@EXEC@` and `@ICON@` filled in at install time.
pub const DESKTOP_TEMPLATE: &str = include_str!("../../../packaging/rillune.desktop");
/// The picture the executable and the menu entry both point at.
pub const ICON: &[u8] = include_bytes!("../../../assets/rillune.ico");
pub const ICON_SVG: &[u8] = include_bytes!("../../../assets/hicolor/scalable/apps/rillune.svg");
pub const ICON_PNGS: [(u32, &[u8]); 7] = [
    (
        16,
        include_bytes!("../../../assets/hicolor/16x16/apps/rillune.png"),
    ),
    (
        24,
        include_bytes!("../../../assets/hicolor/24x24/apps/rillune.png"),
    ),
    (
        32,
        include_bytes!("../../../assets/hicolor/32x32/apps/rillune.png"),
    ),
    (
        48,
        include_bytes!("../../../assets/hicolor/48x48/apps/rillune.png"),
    ),
    (
        64,
        include_bytes!("../../../assets/hicolor/64x64/apps/rillune.png"),
    ),
    (
        128,
        include_bytes!("../../../assets/hicolor/128x128/apps/rillune.png"),
    ),
    (
        256,
        include_bytes!("../../../assets/hicolor/256x256/apps/rillune.png"),
    ),
];
/// Where the menu entry is called, which also decides how the shell groups windows.
pub const APP_ID: &str = "rillune";

/// What an install produced, so the person running it can be told where things went.
pub struct Placement {
    pub entry: PathBuf,
    pub icon: PathBuf,
    pub executable: PathBuf,
}

/// The directory user-installed applications and icons go into.
pub fn data_home() -> PathBuf {
    if let Some(known) = std::env::var_os("XDG_DATA_HOME") {
        let path = PathBuf::from(known);
        if path.is_absolute() {
            return path;
        }
    }
    dirs_home().join(".local/share")
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A path as the `Exec` line has it: in quotes if it holds a blank or a sign that means something
/// there, and a percent sign twice.
fn quoted(path: &str) -> String {
    let path = path.replace('%', "%%");
    if path.chars().all(|c| c.is_alphanumeric() || "/._-+%".contains(c)) {
        return path;
    }
    let inside: String = path.chars().flat_map(|c| "\"`$\\".contains(c).then_some('\\').into_iter().chain([c])).collect();
    // What stands in the file has its backslashes twice, before the quotes are looked at.
    format!("\"{}\"", inside.replace('\\', "\\\\"))
}

/// The desktop entry with this executable's own path in it.
pub fn desktop_text(executable: &Path, icon: &Path) -> String {
    DESKTOP_TEMPLATE
        .replace("@EXEC@", &quoted(&executable.display().to_string()))
        .replace("@ICON@", &icon.display().to_string())
}

/// Install for the current user: the icon in the icon theme, the entry in the
/// application directory, and the caches refreshed if the tools are around. Nothing
/// here needs root, which is the point — a downloaded binary becomes an app in the
/// grid with one command.
pub fn install() -> Result<Placement> {
    if cfg!(windows) {
        return Err(anyhow!(
            "Windows installs with the setup program. Build it from packaging/Rillune.iss with Inno Setup, or run the finished Rillune Setup."
        ));
    }
    if cfg!(target_os = "macos") {
        return Err(anyhow!(
            "On a Mac nothing has to be installed: drag Rillune from its disk image to Applications."
        ));
    }
    // Inside an AppImage the program lies in a folder that is gone when it ends.
    let executable = match std::env::var_os("APPIMAGE").map(PathBuf::from) {
        Some(image) if image.is_file() => image,
        _ => std::env::current_exe().context("Rillune could not find its own file")?,
    };
    install_into(&data_home(), &executable)
}

/// The same install with the destination named, which is how a package builds a
/// staging tree and how the checks run without touching a real session.
pub fn install_into(data: &Path, executable: &Path) -> Result<Placement> {
    let scalable = data.join("icons/hicolor/scalable/apps");
    std::fs::create_dir_all(&scalable).context("create the icon directory")?;
    let icon = scalable.join(format!("{APP_ID}.svg"));
    std::fs::write(&icon, ICON_SVG).context("write the icon")?;
    for (size, bytes) in ICON_PNGS {
        let folder = data.join(format!("icons/hicolor/{size}x{size}/apps"));
        std::fs::create_dir_all(&folder).context("create the icon directory")?;
        std::fs::write(folder.join(format!("{APP_ID}.png")), bytes).context("write the icon")?;
    }
    let entries = data.join("applications");
    std::fs::create_dir_all(&entries).context("create the applications directory")?;
    let entry = entries.join(format!("{APP_ID}.desktop"));
    std::fs::write(&entry, desktop_text(executable, &icon)).context("write the menu entry")?;
    // The caches make the entry show up without a logout. Failing at this step is not
    // a failure to install, so the outcome is noted rather than returned.
    refresh(data);
    Ok(Placement {
        entry,
        icon,
        executable: executable.to_path_buf(),
    })
}

/// Take the menu entry and the icons back out.
pub fn uninstall() -> Result<Vec<PathBuf>> {
    uninstall_from(&data_home())
}
pub fn uninstall_from(data: &Path) -> Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    let entry = data.join(format!("applications/{APP_ID}.desktop"));
    if entry.exists() {
        std::fs::remove_file(&entry).context("remove the menu entry")?;
        removed.push(entry);
    }
    for (size, extension) in std::iter::once(("scalable".to_string(), "svg".to_string())).chain(
        ICON_PNGS
            .iter()
            .map(|(size, _)| (format!("{size}x{size}"), "png".to_string())),
    ) {
        let path = data.join(format!("icons/hicolor/{size}/apps/{APP_ID}.{extension}"));
        if path.exists() {
            std::fs::remove_file(&path).context("remove the icon")?;
            removed.push(path);
        }
    }
    refresh(data);
    Ok(removed)
}

fn refresh(data: &Path) {
    for (program, argument) in [
        ("update-desktop-database", data.join("applications")),
        ("gtk-update-icon-cache", data.join("icons/hicolor")),
    ] {
        // Best effort: a desktop without these tools still reads the files.
        let _ = Command::new(program)
            .arg(argument)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// The pictures inside the `.ico`, read from its own directory rather than trusted
/// from the generator, so a broken container cannot slip into a Windows build.
pub fn icon_pictures() -> Vec<(u32, &'static [u8])> {
    let bytes = ICON;
    if bytes.len() < 6 {
        return Vec::new();
    }
    let read = |offset: usize| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize;
    if read(0) != 0 || read(2) != 1 {
        return Vec::new();
    }
    let count = read(4);
    let mut sizes: Vec<(u32, &'static [u8])> = Vec::new();
    for index in 0..count {
        let record = 6 + index * 16;
        if bytes.len() < record + 16 {
            break;
        }
        let width = bytes[record] as usize;
        let height = bytes[record + 1] as usize;
        let payload = u32::from_le_bytes([
            bytes[record + 8],
            bytes[record + 9],
            bytes[record + 10],
            bytes[record + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            bytes[record + 12],
            bytes[record + 13],
            bytes[record + 14],
            bytes[record + 15],
        ]) as usize;
        // A zero width is how a 256 pixel icon is recorded in this container.
        let size = if width == 0 || height == 0 {
            256
        } else {
            width
        };
        // PNG payloads are what the generator writes; a classic DIB header is also
        // legal, so both are accepted.
        let signature_ok = bytes[offset..].starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes[offset..].starts_with(&[0x28, 0, 0, 0]);
        if offset + payload <= bytes.len() && signature_ok {
            sizes.push((size as u32, &bytes[offset..offset + payload]));
        }
    }
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_entry_names_the_program_and_needs_no_terminal() {
        let text = desktop_text(
            Path::new("/opt/rillune/rillune"),
            Path::new("/home/listener/.local/share/icons/hicolor/scalable/apps/rillune.svg"),
        );
        assert!(text.contains("Exec=/opt/rillune/rillune %F\n") || text.contains("Exec=/opt/rillune/rillune %F\r\n"), "{text}");
        let text = desktop_text(Path::new("/home/a b/100%/rillune"), Path::new("rillune"));
        assert!(text.contains("Exec=\"/home/a b/100%%/rillune\" %F"), "a folder with a blank in its name: {text}");
        assert!(
            text.contains("Terminal=false"),
            "a menu launch must not open a terminal: {text}"
        );
        assert!(
            text.contains("StartupWMClass=rillune"),
            "the shell has to group the window with this entry: {text}"
        );
        assert!(!text.contains('@'), "no placeholder is left behind: {text}");
    }

    /// One command has to be enough for the app to appear in the grid, at every size
    /// the desktop might ask for.
    #[test]
    fn one_install_puts_the_entry_and_every_icon_size_where_the_desktop_looks() {
        let dir = std::env::temp_dir().join(format!("rillune-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let placed = install_into(&dir, Path::new("/opt/rillune/rillune")).unwrap();
        assert!(placed.entry.is_file(), "the menu entry is written");
        assert!(placed.icon.is_file(), "the scalable icon is written");
        for size in [16, 24, 32, 48, 64, 128, 256] {
            let path = dir.join(format!("icons/hicolor/{size}x{size}/apps/rillune.png"));
            assert!(path.is_file(), "there is no {size} pixel icon");
            let picture = image::load_from_memory(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(
                picture.width() as usize,
                size,
                "the {size} icon is the wrong size"
            );
        }
        let removed = uninstall_from(&dir).unwrap();
        assert_eq!(
            removed.len(),
            9,
            "the entry, the scalable icon and seven pngs"
        );
        assert!(!placed.entry.exists(), "and they are gone afterwards");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The executable icon is read from its own directory, so a container that lies
    /// about its pictures is caught here rather than on a taskbar.
    #[test]
    fn the_windows_icon_carries_every_size_it_claims() {
        let mut sizes: Vec<u32> = icon_pictures().iter().map(|(size, _)| *size).collect();
        sizes.sort_unstable();
        assert_eq!(
            sizes,
            vec![16, 24, 32, 48, 64, 128, 256],
            "every size is intact"
        );
    }
}
