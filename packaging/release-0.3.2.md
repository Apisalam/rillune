**Rillune updates itself now, on every system.** Press Update, and the new version opens.

## New

- **An update window**: what the new version brings, one press, a bar that shows how far it is, and Rillune opens again by itself. It comes once for every version; "Later" and "Skip this version" are there too.
- **macOS**: the app is replaced where it lies, with its signature checked. If it lies in a folder of somebody else's, macOS asks for the password. Opened from the disk image, it moves into Applications.
- **Linux, AppImage**: the file is replaced under its own name, so shortcuts stay.
- **Linux, Debian package**: your system asks for your password in its own window and installs it.
- **Windows and Android** did it already and have the same window and words now. Nothing opens GitHub any more.
- Rillune looks for new versions as long as it is open, and not only when it starts.

Every download is checked against its SHA-256 before it is touched. If anything goes wrong, the version you have stays.

**From 0.3.1 or earlier on macOS and Linux**, this one still has to be fetched by hand, for the last time.

## Better

- A phone says what is wrong with a song that does not play, and not that yt-dlp is missing.

## Downloads

| File | For |
|---|---|
| `Rillune-Setup-0.3.2.exe` | Windows 10 and 11. Installed copies update themselves. |
| `Rillune-0.3.2.apk` | Android 8 or later, 64-bit |
| `rillune_0.3.2_amd64.deb` | Debian, Ubuntu, Mint |
| `Rillune-0.3.2-x86_64.AppImage` | Other Linux |
| `Rillune-0.3.2.dmg` | macOS. Not signed by Apple: right-click, Open, the first time. |

## Known limits

- On macOS, FFmpeg cannot be fetched from Settings yet. That is mended in 0.3.3, which installs itself.
- Playing on other devices is experimental: it was tried on emulated ones.
- The phone app was tried on emulators with Android 8 and Android 15.
- Android Auto hides apps that do not come from Google Play until "Unknown sources" is turned on in its developer settings. There is no CarPlay, and no app for iPhone yet.
- Columns needs a working Vulkan driver on Linux.
- Songs of Spotify playlists are found on YouTube Music and played from there. Nothing protected is decrypted.
