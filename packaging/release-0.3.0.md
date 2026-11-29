# Rillune 0.3.0

**Rillune is on Android now**, and on Linux and macOS as downloads. The desktop app has a new design.

## New

- **Phone app for Android** with the same engine: streaming, your own files, your music server, synced lyrics, equaliser, Smart Shuffle, stats, imports, sleep timer, lock-screen and headset controls.
- **Your music server:** Navidrome, Jellyfin and other Subsonic servers, in the files' own quality.
- **Internet Archive:** concerts and public-domain recordings in FLAC.
- **Play the best copy:** a streamed song plays from your own file or your server when the same recording is there.
- **Watched folders:** new songs in folders you added come in by themselves.
- **Imports** from Spotify, Deezer, Apple Music, YouTube Music and SoundCloud links, and from M3U, PLS, XSPF, CSV and JSON files.
- **Columns** has a layout editor. **Classic** was rewritten: player, equaliser, playlist editor and shade mode in a small window.
- **Performance mode** has a tray icon, media keys, shortcuts, Last.fm, Smart Shuffle and stats.

## Better

- New design for the window, sidebar, shelves, menus, settings, imports and Sound.
- Sharper covers everywhere.
- Lyrics that come early or late are moved per song and stay that way.
- A download that breaks off is no longer played or kept as if it were whole.

## Downloads

| File | For |
|---|---|
| `Rillune-Setup-0.3.0.exe` | Windows 10 and 11. Installed copies update themselves. |
| `Rillune-0.3.0.apk` | Android 8 or later, 64-bit |
| `rillune_0.3.0_amd64.deb` | Debian, Ubuntu, Mint |
| `Rillune-0.3.0-x86_64.AppImage` | Other Linux |
| `Rillune-0.3.0.dmg` | macOS. Not signed by Apple: right-click, Open, the first time. |

## Known limits

- The macOS app was built and started on GitHub's machines, and not yet used by hand on a Mac.
- On Linux the main window needs a working Vulkan driver. Without one, performance mode opens.
- Spotify and TIDAL songs are found and played from where they can be. Nothing protected is decrypted.
