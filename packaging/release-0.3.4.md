**Rillune 0.3.4** is lighter on macOS and Linux, has its own buttons everywhere, and brings SoundCloud to the phone.

## macOS and Linux

- **Much less memory on a Mac.** On a Retina screen Rillune held three pictures of its whole window. It is kept in tiles now, of which only what changes is written, and a tile of one colour needs no memory at all.
- **Less memory on Linux**, above all on dense screens: what the X server already has is not held a second time.
- **The window fits its screen** also when the first start is slow, and Columns is drawn at once on Linux.

## Everywhere

- **The window's own buttons** are there in full screen, in the mini player and while Settings or another panel is open, in every theme.
- **SoundCloud without a helper program:** songs are found and begin in under a second. Songs SoundCloud gives only to subscribers, or encrypted, are not shown.
- **Columns** is dark or light throughout, also in its lyrics, its mini player and its windows.
- A song that cannot be decoded no longer stops the player.

## On the phone

- **SoundCloud:** search, songs and playlists, as on the computer.
- **The artists you listen to:** Home asks until it knows, and Settings has them at any time.
- A download's size is shown for songs of the radio as well.

## Downloads

| File | For |
|---|---|
| `Rillune-Setup-0.3.4.exe` | Windows 10 and 11. Installed copies update themselves. |
| `Rillune-0.3.4.apk` | Android 8 or later, 64-bit |
| `rillune_0.3.4_amd64.deb` | Debian, Ubuntu, Mint |
| `Rillune-0.3.4-x86_64.AppImage` | Other Linux |
| `Rillune-0.3.4.dmg` | macOS. Not signed by Apple: right-click, Open, the first time. |

## Known limits

- Playing on other devices is experimental: it was tried on emulated ones.
- The phone app was tried on emulators with Android 8 and Android 15.
- Android Auto hides apps that do not come from Google Play until "Unknown sources" is turned on in its developer settings. There is no CarPlay, and no app for iPhone yet.
- Columns needs a working Vulkan driver on Linux.
- Songs of Spotify playlists are found on YouTube Music and played from there. Nothing protected is decrypted.
