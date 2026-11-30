# Attaching a source of your own

1. Copy `providers/example.rs.txt` to `providers/my_source.rs`.
2. Change what it does. `provider()` names it and makes it.
3. Build Rillune. The source is in Settings → Music and services, and in the search page.

Nothing else is edited: `build.rs` finds every `.rs` file in `providers/`.

**Your providers stay yours.** Git ignores `.rs` files in that folder, and
`tools/publish-github.ps1` leaves them out of what it publishes.

## What a provider does

| Method | When it is called | What it may do |
|---|---|---|
| `make` (in `provider()`) | The first time you pick the source | Read what it kept. Not the network |
| `is_authenticated` | While the window is drawn | Answer from memory |
| `login` | You pressed Sign in | Open a page with `with.open`, wait for the answer, `host.keep` the token |
| `logout` | You pressed Sign out | Forget what it kept |
| `search` | You searched with the source picked | Ask the service, return `Track`s |
| `get_stream_url` | Right before a song plays, and when its address stops working | Return the `Track` with `stream` (an address) or `location` (a file) set |

Each call has a thread of its own, so a provider may wait for the network. One that fails
or panics fails alone.

## Addresses

- `http` and `https`, and plain audio: FLAC, AAC, MP3, OGG, M4A, WebM or WAV. FFmpeg plays
  them, reconnects when the connection breaks, and asks `get_stream_url` again when the
  address stops working. The equaliser, speed, effects and crossfade all work.
- Protected streams are not opened, and there is nowhere to put a key. Playlists (HLS,
  DASH) are refused, because they can point at files on your computer.
- An address is never saved, printed or put in an error. Headers are sent only to the
  server they were given for.
- FFmpeg is a program of its own, and its command line, address and headers included, can
  be seen by other programs you run as the same user.
