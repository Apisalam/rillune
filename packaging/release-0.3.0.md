**A new Rillune.** A new window, playlists made for you every day, downloads, your television and speakers, and an app for Android. On Linux and macOS there are downloads now.

## New

- **A new window**, light and quick, with one accent everywhere, shadows and motion. **Performance mode** is a switch in it that turns those off. The first launch is five short screens, each of which can be skipped.
- **Home**: what you were in, with where you stopped, and **playlists made for you every day**: six mixes, new to you, on repeat, long time no hear, the time of day, just out. Open one, save it, or say it is not for you. They are made on your computer.
- **Downloads**: a song, an album, a playlist or a mix, as it is or as FLAC, MP3, AAC, Opus or WAV, with your effects, cut and faded where you want, split into parts, with its cover, tags and words.
- **Play on**: televisions and speakers that know DLNA or Google Cast, with your effects and crossfades, and their own volume. Experimental.
- **Pages of the service**: artists with their albums, albums, playlists, and a search that finds all of them.
- **Playlists**: search in them and for them, ten songs that would suit them, order by hand, several songs at once, undo, export. Songs are pulled onto a playlist. The queue can be put in order and saved.
- **Mini player** that stays over the other windows.
- **A phone app for Android**, drawn anew for this release, with the same engine: the day's mixes, streaming, your files and your music server; the song's own waveform as the slider, words lit as they are sung, the Sound Lab, downloads as they are, FLAC or WAV, stats, imports, a sleep timer with a moon, light and dark; five widgets, two quick tiles, lock-screen and headset controls; Android Auto with your lists and voice; phones, tablets, large text.
- **Your music server:** Navidrome, Jellyfin and other Subsonic servers, in the files' own quality.
- **Internet Archive:** concerts and public-domain recordings in FLAC.
- **Play the best copy:** a streamed song plays from your own file or your server when the same recording is there. New songs in folders you added come in by themselves.
- **Imports** from Spotify, Deezer, Apple Music, YouTube Music and SoundCloud links, and from M3U, PLS, XSPF, CSV and JSON files.
- **Columns** has a layout editor. **Classic** was rewritten: player, equaliser, playlist editor and shade mode.

## Better

- Memory stays down: every cache has a limit, and what is not needed goes back to the system.
- Songs follow each other without a gap or fade into each other, and a song that cannot be played is passed over.
- Lyrics can be scrolled and lead back to the song; those that come early or late are moved per song and stay that way. Their typeface, and the size of everything, can be chosen.
- Covers are sharp everywhere, and stay.
- The Sound Lab has ranges for its effects and presets of your own.

## Changed

- The old full window is gone. Whoever used it finds everything in the new one.
- Spotify is for public playlist links. Signing in to it is gone, and what it had kept on your computer is removed.

## Downloads

| File | For |
|---|---|
| `Rillune-Setup-0.3.0.exe` | Windows 10 and 11. Installed copies update themselves. |
| `Rillune-0.3.0.apk` | Android 8 or later, 64-bit |
| `rillune_0.3.0_amd64.deb` | Debian, Ubuntu, Mint |
| `Rillune-0.3.0-x86_64.AppImage` | Other Linux |
| `Rillune-0.3.0.dmg` | macOS. Not signed by Apple: right-click, Open, the first time. |

## Known limits

- Playing on other devices: when one song runs into the next by itself, the device may go on showing the first one's name.
- The macOS app was built and started on GitHub's machines, and not yet used by hand on a Mac.
- Playing on televisions and speakers was tried on emulated ones, and the phone app on an emulator with Android 15. If something is off on yours, say so in an issue and it goes into 0.3.1.
- The phone package was replaced on 30 November 2026, at 12:38 UTC and once more at 15:29 UTC. With the first one, FLAC files have no tags or cover and may miss their first tenth of a second; with the first two, play under "Where you stopped" only went on with what was on. Whoever has one of them installs it again from here; it is not offered as an update.
- Android Auto was tried with a program that asks what a car asks, and not yet in a car. Android Auto hides apps that do not come from Google Play until "Unknown sources" is turned on in its developer settings. There is no CarPlay.
- The phone cannot make MP3, AAC or Opus, and SoundCloud works on a computer only.
- New songs in watched folders come in by themselves in Columns and on the phone; in the window they do from 0.3.1 on.
- Columns needs a working Vulkan driver on Linux.
- Songs of Spotify playlists are found on YouTube Music and played from there. Nothing protected is decrypted.
