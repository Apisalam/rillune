**Rillune 0.4.0** comes to the iPhone, mends the buttons outside the app, and finds more.

## iPhone and iPad (first version)

- The whole app, for iOS 15 and later: `Rillune-0.4.0.ipa`, to be signed with AltStore, SideStore or Xcode. It has no signature of its own.
- The lock screen, Control Centre and headphones; it goes on in the background, and after a call where it was.
- **CarPlay** is in it: Home, mixes, library and your files. iOS shows the lists only if Apple has granted CarPlay to whoever signs the app. Without that a car still shows what plays, with its buttons.
- Opus and WMA are not played on it yet, and downloads are kept as they are, or as FLAC and WAV.

## Android

- **The buttons outside the app go straight to the player**: the card in the notifications and quick settings, the lock screen, headsets, watches and cars. Before, they went through several parts of the app, and could be dead while the card looked alive.
- **Messages under the player are shown in full.**
- **The right cover when the lyrics close**: it was that of the first song in the queue.
- "Play" and "pause" of a car or a headset mean that, and not the other.

## macOS

- **Less memory, however Rillune is opened.** macOS took back what was free only if it was started in one certain way; now it always does, in all three themes.

## Linux

- **A Flatpak**, for every Linux that has it. It may use the network, the sound, and your music and downloads folders, and nothing else of the computer.

## Everywhere

- **SoundCloud in every search**, beside YouTube Music, and as a filter of its own.
- **MusicBrainz** fills in what your own files leave out: artist, album, title and cover. Nothing is written into the files, and it can be turned off in Settings.
- **Home is there** after the lyrics over the whole screen and after the mini player. Its tiles could stay invisible.
- **A download's size** is never shown as 0: it is what the song's length says, or it says that it is not known yet.
- **A song that is blocked in your country** no longer stops everything: another upload of the same song plays if there is one, otherwise the next in the list. It is said once, in plain words.
- **Playlists leave out what YouTube does not play where you are**, and say how many songs that is.
- **Mixes of an hour begin at once**, also at High and Max quality. They had to arrive whole first.
- **A button beside the search field** changes between YouTube Music and SoundCloud, and the top bar stands in the middle of the window.
- **History in the narrow sidebar.**
- **Exclusive mode** (Windows) also stands under Streaming quality.
- **What is kept clears itself**: streamed songs at the size you set, covers at about 128 MB, lyrics at 16 MB, and what a crash or an update left behind at the next start. Settings says so.
- **Titles in decorative letters** are no longer blank.
- **Columns:** the cards of "Edit layout" can be dragged into a place, and the box can be moved by its title.
- **Listening time is what really sounded.** Before, every song that was begun counted with its whole length. What was played before this version is still counted that way.

## Downloads

| File | For |
|---|---|
| `Rillune-Setup-0.4.0.exe` | Windows 10 and 11. Installed copies update themselves. |
| `Rillune-0.4.0.apk` | Android 8 or later, 64-bit |
| `Rillune-0.4.0.ipa` | iOS and iPadOS 15 or later, unsigned |
| `rillune_0.4.0_amd64.deb` | Debian, Ubuntu, Mint |
| `Rillune-0.4.0-x86_64.AppImage` | Other Linux |
| `Rillune-0.4.0-x86_64.flatpak` | Every Linux with Flatpak: `flatpak install --user Rillune-0.4.0-x86_64.flatpak` |
| `Rillune-0.4.0.dmg` | macOS. Not signed by Apple: right-click, Open, the first time. |

## Known limits

- The iPhone app was tried in the simulator, not on a real iPhone yet.
- Playing on other devices is experimental: it was tried on emulated ones.
- The phone app was tried on emulators with Android 8 and Android 15.
- Android Auto hides apps that do not come from Google Play until "Unknown sources" is turned on in its developer settings.
- Columns needs a working Vulkan driver on Linux.
- Songs of Spotify playlists are found on YouTube Music and played from there. Nothing protected is decrypted.
