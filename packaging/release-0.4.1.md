**Rillune 0.4.1** is louder, keeps playing on its own, and behaves as a Mac and an iPhone expect.

## Everywhere

- **Autoplay as Spotify's.** After one song, more of its kind come at once, in every edition the same way. Eight in ten are songs you have not heard; nothing you heard in the past week or the last 150 songs, no artist more than twice in ten, and one song under two names (Radio Edit, Remastered, Live) only once. If nothing came, it asks again instead of stopping.
- **Louder.** On phones the player plays at full and the phone's own volume decides; before, it played at a third of that, quieter than other apps. On computers the same place on the volume slider is a little louder.
- **yt-dlp and FFmpeg come by themselves** on every computer the first time they are needed, a Mac's FFmpeg too, and yt-dlp keeps up once a day.
- **No update is missed.** Only a look that worked counts; one that failed is tried again soon, and every window asks by the clock while it is open and when it comes back.

## Mac

- **The three lights at the left** of the top bar, in the main window and in Columns, as a Mac has them.
- **A Mac's keys:** Command Q quits, Command W closes the window, Command M puts it away, Control Command F and the green light give it the whole screen.
- **Columns:** dragging the song's place or the volume no longer moves the window.

## iPhone

- **Taking headphones off** pauses the song, and the next press of play is heard; before, it stood still until the app was closed.
- **After another app's sound** (a video, a call) the next press of play is heard again.
- **Play on** says what an iPhone has: AirPlay and Bluetooth in its own list, and where CarPlay is.

## Phones

- **Songs may change the accent** works on phones: the cover of a streamed song is fetched for it.

## Downloads

| File | For |
|---|---|
| `Rillune-Setup-0.4.1.exe` | Windows 10 and 11. Installed copies update themselves. |
| `Rillune-0.4.1.apk` | Android 8 or later, 64-bit |
| `Rillune-0.4.1.ipa` | iOS and iPadOS 15 or later, unsigned |
| `rillune_0.4.1_amd64.deb` | Debian, Ubuntu, Mint |
| `Rillune-0.4.1-x86_64.AppImage` | Other Linux |
| `Rillune-0.4.1-x86_64.flatpak` | Every Linux with Flatpak: `flatpak install --user Rillune-0.4.1-x86_64.flatpak` |
| `Rillune-0.4.1.dmg` | macOS. Not signed by Apple: right-click, Open, the first time. |

## Known limits

- The iPhone app was tried in the simulator, not on a real iPhone yet.
- Playing on other devices is experimental: it was tried on emulated ones.
- The phone app was tried on emulators with Android 8 and Android 15.
- Android Auto hides apps that do not come from Google Play until "Unknown sources" is turned on in its developer settings.
- Columns needs a working Vulkan driver on Linux.
- Songs of Spotify playlists are found on YouTube Music and played from there. Nothing protected is decrypted.
