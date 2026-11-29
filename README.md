<div align="center">

<img src="assets/hicolor/256x256/apps/rillune.png" width="96" alt="Rillune logo">

# Rillune

**A fast, native music player for Windows, Linux, macOS and Android, written in Rust.**

YouTube Music, your own music server, the Internet Archive, SoundCloud and your own
files (lossless included), with synced lyrics, a sound lab and three designs.

[Download for Windows](https://github.com/Apisalam/rillune/releases/latest) ·
[Linux](#linux) ·
[macOS](#macos) ·
[Android](#android) ·
[Build from source](#build-from-source)

</div>

---

## Why Rillune

- **Native and light.** No browser engine inside. The main window is drawn on the GPU
  with [GPUI](https://www.gpui.rs/). A performance mode built with [Slint](https://slint.dev)
  stays at about 40 MB while playing, and the Classic window at about 20 MB.
- **Plays from where the music is.** YouTube Music is the default source, with search,
  Home shelves, artist, album and playlist pages, and radio for autoplay. Navidrome,
  Jellyfin and other Subsonic servers, the Internet Archive and SoundCloud work too, and
  your own FLAC files play losslessly, bit-perfect in exclusive mode on Windows.
- **Plays the best copy.** A song from a streaming service plays from your own file or
  your server instead when the same recording is there. New songs in the folders you
  add come in by themselves.
- **Lyrics that follow the song.** Synced lyrics from LRCLIB and the services, with a
  word-by-word sweep, a full-screen lyrics view, and karaoke.
- **A sound lab.** A 10-band equaliser, speed, pitch, echo, reverb, distortion,
  crossfade and presets (Slowed + reverb, Nightcore, Bass boost and more), plus
  volume normalisation.
- **Make it yours.** Three designs (Modern, Classic, and Columns with a layout editor),
  light and dark modes,
  accent colours taken from the cover, a theme gallery and your own saved themes.
- **Fits into your desktop.** Discord Rich Presence, Last.fm scrobbling, media keys and
  global shortcuts, a tray icon, taskbar buttons and a sleep timer.
- **Updates itself.** Rillune checks this repository's releases twice a day and, on
  Windows and Android, installs a new version in one click.

## Install

### Windows

1. Download **`Rillune-Setup-<version>.exe`** from the
   [latest release](https://github.com/Apisalam/rillune/releases/latest).
2. Run it. It installs for your user only, so there is no administrator prompt, and it
   takes a few seconds.
3. Rillune opens when it is done. It is in the Start Menu from then on.

Windows 10 or 11, 64-bit. The download is about 15 MB and the installed app about 50 MB.

Updates arrive by themselves: when a new version is out, Rillune says so, and
**Settings → About → Install** downloads it, checks it against the SHA-256 published
with the release, and restarts into the new version. Uninstalling from Windows
Settings removes the app and keeps your library, in case you come back.

### Linux

From the [latest release](https://github.com/Apisalam/rillune/releases/latest):

- **`rillune_<version>_amd64.deb`** for Debian, Ubuntu and Mint: `sudo apt install ./rillune_*_amd64.deb`
- **`Rillune-<version>-x86_64.AppImage`** for anything else: make it executable and run it.

Or build it, for your user only, with no root needed:

```sh
git clone https://github.com/Apisalam/rillune && cd rillune
tools/setup-linux.sh      # build dependencies (asks for sudo once)
tools/install-linux.sh    # builds Rillune and adds it to your applications
```

The main window needs a working Vulkan driver. Where there is none, performance mode
opens instead.

### macOS

Open **`Rillune-<version>.dmg`** and drag Rillune to Applications. It is not signed by
Apple, so the first time use right-click → Open. It has been built and started on
GitHub's machines, and not yet tried by hand on a Mac.

### Android

Download **`Rillune-<version>.apk`** on the phone and open it (Android asks once to allow
it). Android 8 or later, 64-bit. The same engine as the desktop: streaming, your files,
your server, synced lyrics, the equaliser, Smart Shuffle, stats and imports, with
lock-screen and headset controls. It looks for new versions here and installs them after
checking their SHA-256.

On first run Rillune downloads yt-dlp and FFmpeg if they are missing, and verifies their
checksums. You can point it at your own copies in Settings → Music and services instead.

## Sources

| Source | What works | Sign-in |
|---|---|---|
| **YouTube Music** | Search, Home, artists, albums, playlists, radio, lyrics; Low to Max quality | None |
| **TIDAL** | Experimental and unverified. TIDAL lets outside apps play full songs only through its own player, so a TIDAL developer app does not give Rillune lossless | A client ID you are allowed to use; Rillune ships none |
| **SoundCloud** | Search and playback | None |
| **Your music server** | Navidrome, Jellyfin and other Subsonic servers, in the files' own quality, FLAC included | Your own server's |
| **Internet Archive** | Concerts and public-domain recordings in FLAC | None |
| **Local files** | MP3, FLAC, WAV, M4A/AAC, OGG and Opus, with embedded covers | None |
| **Playlist import** | Spotify, Deezer, Apple Music, YouTube Music and SoundCloud links; M3U, PLS, XSPF, CSV and JSON files | None for public playlists |

Streams protected by DRM are refused, never decrypted. Spotify is used for playlists
only; its audio is never played.

## Three ways to run it

| Window | For | How |
|---|---|---|
| **Rillune** (default) | The full player: every page, the sound lab, lyrics and themes | Start Rillune |
| **Performance mode** | Weaker machines and saving battery: the same library in a lighter window | Settings → About → Switch, or `rillune --slim` |
| **Classic** | A compact late-90s style player with an LCD clock, spectrum and playlist editor | Settings → Look → Classic, or `rillune --lite` |

Switching windows carries the queue, the position and the play state across, so the
music does not stop.

## Discord Rich Presence

1. Create an application at [discord.com/developers](https://discord.com/developers/applications).
   Name it **Rillune** (Discord shows "Listening to Rillune"), and give it an icon.
2. Copy its **Application ID** into Settings → Music and services → Discord and turn the
   presence on.

Your profile then shows the song, the artist, the cover, a clock running to the end of
the song, and a **Listen** button. Rillune ships no application ID of its own.

## Your data

Everything stays on your computer: the library, likes, playlists, history, settings and
the audio cache live in a SQLite database under `%LOCALAPPDATA%\Rillune-GPUI` on Windows
and `~/.local/share` on Linux. Rillune has no account, no telemetry and no analytics.
The only network requests go to the music services you use, LRCLIB for lyrics, and
GitHub for the update check (which can be turned off).

## Build from source

You need Rust (stable) and, on Linux, the packages `tools/setup-linux.sh` installs.

```sh
cargo build --release          # target/release/rillune
cargo test --workspace         # the test suite
```

To build the Windows installer, install [Inno Setup 6](https://jrsoftware.org/isinfo.php),
then run:

```powershell
.\tools\package-windows.ps1    # dist\Rillune-Setup-<version>.exe
```

The phone app needs [Flutter](https://flutter.dev), the Android SDK and NDK 27, and
`cargo install cargo-ndk`:

```powershell
.\tools\build-mobile.ps1     # mobile\build\app\outputs\flutter-apk\app-release.apk
```

The installer is built from a size-optimised profile (`cargo build --profile dist`).

### Project layout

| Path | What it is |
|---|---|
| `src/` | The desktop app, drawn with GPUI and gpui-component |
| `crates/rillune-core` | The player itself, with no UI: audio engine, library, sources, lyrics, integrations, updates |
| `crates/rillune-slim` | Performance mode, drawn with Slint's software renderer |
| `crates/rillune-lite` | The Classic window, drawn on the CPU with winit and softbuffer |
| `crates/rillune-mobile`, `mobile/` | The phone app: the core behind four C functions, and a Flutter interface |
| `vendor/` | GPUI and gpui-component with a few fixes; see `vendor/gpui/PATCH.md` |
| `packaging/` | The Windows installer script and the Linux desktop entry |
| `tools/` | Build, packaging and measurement scripts |

## Releasing

1. Raise `version` in `Cargo.toml`.
2. Run `.\tools\package-windows.ps1`.
3. Run `.\tools\publish-github.ps1 -Release`. It publishes the code, creates the tag and
   the GitHub release, and uploads the installer with its `.sha256`.

Installed copies find the release within twelve hours, or straight away with
**Settings → About → Check now**.

## Credits

- Rillune follows [Riff](https://github.com/rootscripts/riff) by rootscripts in what it
  does, with its own code and design. Riff is MIT licensed.
- Built with [GPUI](https://www.gpui.rs/) and
  [gpui-component](https://github.com/longbridge/gpui-component),
  [Slint](https://slint.dev) (royalty-free licence),
  [rodio](https://github.com/RustAudio/rodio) and
  [Symphonia](https://github.com/pdeljanov/Symphonia).
- The [Inter](https://rsms.me/inter/) typeface is under the SIL Open Font Licence.

## Licence

MIT. See [LICENSE](LICENSE).
