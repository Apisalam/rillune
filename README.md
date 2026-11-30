<div align="center">

<img src="assets/hicolor/256x256/apps/rillune.png" width="96" alt="Rillune logo">

# Rillune

**A fast, native music player for Windows, Linux, macOS and Android, written in Rust.**

YouTube Music, your own music server, the Internet Archive, SoundCloud and your own
files, with synced lyrics, playlists made for you every day, a sound lab and three designs.

[Download for Windows](https://github.com/Apisalam/rillune/releases/latest) ·
[Linux](#linux) ·
[macOS](#macos) ·
[Android](#android) ·
[Build from source](#build-from-source)

</div>

---

## Why Rillune

- **Native and light.** No browser engine inside. The window is built with
  [Slint](https://slint.dev) and drawn on the processor: about 30 to 60 MB of memory with
  every detail on, and less in performance mode, which turns the shadows, washes and motion
  off. The Classic window needs about 20 MB.
- **A Home of your own.** What you were in, with where you stopped; six mixes a day from
  what you play, at the time you play it; what is new to you, what you could not stop
  playing, what you have not heard for long; new records by your artists. All made on your
  computer, kept for the day, and yours to save.
- **Plays from where the music is.** YouTube Music is the default source, with search,
  Home shelves, artist, album and playlist pages, and radio for autoplay. Navidrome,
  Jellyfin and other Subsonic servers, the Internet Archive and SoundCloud work too, and
  your own files, FLAC among them, with exclusive mode on Windows.
- **Plays the best copy.** A song from a streaming service plays from your own file or
  your server instead when the same recording is there. New songs in the folders you
  add come in by themselves.
- **Downloads.** Any song as it is, or as FLAC, MP3, AAC, Opus or WAV, with your effects
  and cut where you want it, with its cover, tags and words.
- **Plays on your other devices.** Televisions and speakers that know DLNA or Google Cast,
  with your effects and crossfades (experimental).
- **Lyrics that follow the song.** Synced lyrics from LRCLIB and the services, with a
  word-by-word sweep, a full-screen lyrics view, and karaoke.
- **A sound lab.** A 10-band equaliser, speed, pitch, echo, reverb, distortion,
  crossfade and presets (Slowed + reverb, Nightcore, Bass boost and more), plus
  volume normalisation.
- **Make it yours.** Three designs (Rillune, Classic, and Columns with a layout editor),
  light and dark, one accent everywhere, rows, corners, sizes, a theme gallery and your own
  saved themes. A mini player that stays over the other windows.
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

The window is drawn on the processor and needs no graphics driver. Columns needs a working
Vulkan driver.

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
| **SoundCloud** | Search and playback | None |
| **Your music server** | Navidrome, Jellyfin and other Subsonic servers, in the files' own quality, FLAC included | Your own server's |
| **Internet Archive** | Concerts and public-domain recordings in FLAC | None |
| **Local files** | MP3, FLAC, WAV, M4A/AAC, OGG and Opus, with embedded covers | None |
| **Playlist import** | Spotify, Deezer, Apple Music, YouTube Music and SoundCloud links; M3U, PLS, XSPF, CSV and JSON files | None for public playlists |

Streams protected by DRM are refused, never decrypted. Spotify is used for playlists
only; its audio is never played.

## Three designs

| Design | For | How |
|---|---|---|
| **Rillune** (default) | Everything. Performance mode, for weaker machines, is a switch in its settings | Start Rillune |
| **Columns** | Your own layout of lists, side by side | Settings → Look → Columns |
| **Classic** | A compact late-90s style player with an LCD clock, spectrum and playlist editor | Settings → Look → Classic, or `rillune --lite` |

Switching windows carries the queue, the position and the play state across, so the
music does not stop.

## Discord Rich Presence

Settings → Music and services → Discord. Your profile then shows the song, the artist, the
cover, a clock running to the end of the song, and a **Listen** button.

## Your data

Everything stays on your computer: the library, likes, playlists, history, settings and
the audio cache live in a SQLite database under `%LOCALAPPDATA%\Rillune-GPUI` on Windows
and `~/.local/share` on Linux. Rillune has no account, no telemetry and no analytics.
The only network requests go to the music services you use, LRCLIB for lyrics, and
GitHub for the update check (which can be turned off). While music plays on a television or
speaker, that device alone fetches it from a small server on your computer, at an address
nobody can guess.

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
| `src/` | The program, and the Columns design, drawn with GPUI and gpui-component |
| `crates/rillune-core` | The player itself, with no UI: audio engine, library, sources, lyrics, integrations, updates |
| `crates/rillune-slim` | The window, drawn with Slint's software renderer |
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

- Built with [GPUI](https://www.gpui.rs/) and
  [gpui-component](https://github.com/longbridge/gpui-component),
  [Slint](https://slint.dev) (royalty-free licence),
  [rodio](https://github.com/RustAudio/rodio) and
  [Symphonia](https://github.com/pdeljanov/Symphonia).
- The [Inter](https://rsms.me/inter/) typeface is under the SIL Open Font Licence.
- Notices of the open-source work in Rillune: [packaging/third-party.txt](packaging/third-party.txt).

## Licence

MIT. See [LICENSE](LICENSE).
