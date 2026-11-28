<div align="center">

<img src="assets/hicolor/256x256/apps/rillune.png" width="96" alt="Rillune logo">

# Rillune

**A fast, native music player for Windows and Linux, written in Rust.**

YouTube Music by default, SoundCloud and your own files (lossless included), with
synced lyrics, a sound lab and three skins.

[Download for Windows](https://github.com/Apisalam/rillune/releases/latest) ·
[Install on Linux](#linux) ·
[Build from source](#build-from-source)

</div>

---

## Why Rillune

- **Native and light.** No browser engine inside. The main window is drawn on the GPU
  with [GPUI](https://www.gpui.rs/). A performance mode built with [Slint](https://slint.dev)
  stays at about 40 MB while playing, and the Classic window at about 20 MB.
- **Plays from where the music is.** YouTube Music is the default source, with search,
  Home shelves, artist, album and playlist pages, and radio for autoplay. SoundCloud
  works too, and your own FLAC files play losslessly, bit-perfect in exclusive mode
  on Windows.
- **Lyrics that follow the song.** Synced lyrics from LRCLIB and the services, with a
  word-by-word sweep, a full-screen lyrics view, and karaoke.
- **A sound lab.** A 10-band equaliser, speed, pitch, echo, reverb, distortion,
  crossfade and presets (Slowed + reverb, Nightcore, Bass boost and more), plus
  volume normalisation.
- **Make it yours.** Three skins (Rillune, Classic and Columns), light and dark modes,
  accent colours taken from the cover, a theme gallery and your own saved themes.
- **Fits into your desktop.** Discord Rich Presence, Last.fm scrobbling, media keys and
  global shortcuts, a tray icon, taskbar buttons and a sleep timer.
- **Updates itself.** Rillune checks this repository's releases twice a day and, on
  Windows, installs a new version in one click.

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

For your user only, with no root needed:

```sh
git clone https://github.com/Apisalam/rillune && cd rillune
tools/setup-linux.sh      # build dependencies (asks for sudo once)
tools/install-linux.sh    # builds Rillune and adds it to your applications
```

To install it for every user, build a Debian package and install it:

```sh
tools/package-linux.sh
sudo apt install ./dist/rillune_*_amd64.deb
```

On first run Rillune downloads yt-dlp and FFmpeg if they are missing, and verifies their
checksums. You can point it at your own copies in Settings → Connections instead.

## Sources

| Source | What works | Sign-in |
|---|---|---|
| **YouTube Music** | Search, Home, artists, albums, playlists, radio, lyrics; Low to Max quality | None |
| **TIDAL** | Experimental and unverified. TIDAL lets outside apps play full songs only through its own player, so a TIDAL developer app does not give Rillune lossless | A client ID you are allowed to use; Rillune ships none |
| **SoundCloud** | Search and playback | None |
| **Local files** | MP3, FLAC, WAV, M4A/AAC, OGG and Opus, with embedded covers | None |
| **Playlist import** | Spotify, Deezer, Apple Music, YouTube Music and SoundCloud links, M3U and JSON | None for public playlists |

Streams protected by DRM are refused, never decrypted. Spotify is used for playlists
only; its audio is never played.

## Three ways to run it

| Window | For | How |
|---|---|---|
| **Rillune** (default) | The full player: every page, the sound lab, lyrics and themes | Start Rillune |
| **Performance mode** | Weaker machines and saving battery: the same library in a lighter window | `rillune --slim` |
| **Classic** | A compact late-90s style player with an LCD clock, spectrum and playlist editor | Settings → Appearance → Classic, or `rillune --lite` |

Switching windows carries the queue, the position and the play state across, so the
music does not stop.

## Discord Rich Presence

1. Create an application at [discord.com/developers](https://discord.com/developers/applications).
   Name it **Rillune** (Discord shows "Listening to Rillune"), and give it an icon.
2. Copy its **Application ID** into Settings → Connections → Discord and turn the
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

The installer is built from a size-optimised profile (`cargo build --profile dist`).

### Project layout

| Path | What it is |
|---|---|
| `src/` | The desktop app, drawn with GPUI and gpui-component |
| `crates/rillune-core` | The player itself, with no UI: audio engine, library, sources, lyrics, integrations, updates |
| `crates/rillune-slim` | Performance mode, drawn with Slint's software renderer |
| `crates/rillune-lite` | The Classic window, drawn on the CPU with winit and softbuffer |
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
