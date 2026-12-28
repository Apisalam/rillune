import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'decks.dart';
import 'dj_mix.dart';
import 'growing.dart';
import 'pages.dart';
import 'parts.dart';
import 'saving.dart';
import 'tone.dart';

/// Which song is on and whether it plays. Rows listen to this, and not to the clock.
final current = () {
  final v = ValueNotifier<(String, bool)>(('', false));
  App.it.playing.addListener(() => v.value = (App.it.playing.track?.id ?? '', App.it.playing.playing));
  return v;
}();

/// A song in a list: press to play, hold for several, swipe to queue it.
class SongRow extends StatelessWidget {
  const SongRow(this.track, {super.key, required this.onTap, this.number, this.end, this.ticked, this.onHold, this.list, this.covers = true, this.swipe = true, this.size = 52, this.facts = '', this.links = true});
  final Track track;

  /// What is said after the artist.
  final String facts;
  final VoidCallback onTap;
  final VoidCallback? onHold;
  final int? number;
  final Widget? end;
  final bool? ticked;

  /// Whether its artists are pressed to go to them: not on their own page.
  final bool links;

  /// The playlist it stands in, and where, so that it can be taken out of it.
  final (int, int, VoidCallback)? list;
  final bool covers, swipe;
  final double size;

  @override
  Widget build(BuildContext context) {
    final t = context.tone, spot = Spot();
    // While several are chosen every press on a row chooses.
    final goes = links && ticked == null && track.credits.isNotEmpty;
    final row = ValueListenableBuilder(
      valueListenable: current,
      builder: (context, now, _) {
        final on = now.$1 == track.id && track.id.isNotEmpty;
        final gap = 8.0 * t.density.clamp(.6, 1.5);
        return AnimatedContainer(
          duration: t.quick,
          color: ticked == true ? t.box.withValues(alpha: .75) : t.box.withValues(alpha: 0),
          padding: EdgeInsets.fromLTRB(16, gap, 2, gap),
          child: Row(children: [
            if (ticked != null)
              Padding(
                padding: const EdgeInsets.only(right: 13),
                child: AnimatedContainer(
                  duration: t.quick,
                  width: 27,
                  height: 27,
                  alignment: Alignment.center,
                  decoration: BoxDecoration(shape: BoxShape.circle, color: ticked! ? t.accent : t.accent.withValues(alpha: 0), border: ticked! ? null : Border.all(color: t.high, width: 2)),
                  child: ticked! ? Glyph('check', size: 16, color: t.onAccent) : null,
                ),
              ),
            if (number != null) SizedBox(width: 34, child: on ? Align(alignment: Alignment.centerLeft, child: Bars(on: now.$2)) : Text('$number', style: t.t2.merge(t.digits))),
            if (covers) ...[
              Stack(children: [
                Cover(track.art, size: size),
                if (on && number == null) Positioned.fill(child: Container(alignment: Alignment.center, decoration: BoxDecoration(color: const Color(0x99000000), borderRadius: t.r(12)), child: Bars(on: now.$2, color: Colors.white))),
              ]),
              const SizedBox(width: 13),
            ],
            Expanded(
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 1, children: [
                Text(track.title.isEmpty ? 'Untitled' : track.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(color: on ? t.lit : null)),
                Row(spacing: 5, children: [
                  if (track.local) Glyph('downloaded', size: 13, color: t.lit),
                  if (track.liked) Glyph('liked', size: 12, color: t.lit),
                  Flexible(child: goes ? ByLine(track, spot: spot, facts: facts) : Text([track.artist.isEmpty ? 'Unknown artist' : track.artist, if (facts.isNotEmpty) facts].join(' · '), maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)),
                ]),
              ]),
            ),
            if (track.tidalBadge.isNotEmpty)
              Padding(
                padding: const EdgeInsets.only(left: 6),
                child: Container(
                  padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                  decoration: BoxDecoration(color: track.tidalBadge == 'HI-RES' ? t.accent.withValues(alpha: .22) : t.box, borderRadius: BorderRadius.circular(7)),
                  child: Text(track.tidalBadge, textScaler: TextScaler.noScaling, style: t.h3.copyWith(fontSize: 10, height: 1.3, fontWeight: FontWeight.w700, letterSpacing: .4, color: track.tidalBadge == 'HI-RES' ? t.lit : t.muted)),
                ),
              ),
            end ?? Tap('more', 'More', () => songMenu(context, track, list: list), size: 20, color: t.muted),
          ]),
        );
      },
    );
    final pressed = Press(onTap: onTap, onHold: onHold ?? () => songMenu(context, track, list: list), small: .985, also: goes ? goTo(track) : const {}, child: goes ? Reach(spot: spot, child: row) : row);
    if (!swipe || ticked != null) return pressed;
    return Dismissible(
      key: ValueKey('swipe ${track.id} $number ${list?.$2}'),
      direction: DismissDirection.startToEnd,
      dismissThresholds: const {DismissDirection.startToEnd: .28},
      movementDuration: const Duration(milliseconds: 160),
      confirmDismiss: (_) async {
        HapticFeedback.lightImpact();
        unawaited(queueNext([track]));
        return false;
      },
      background: Container(
        color: t.box,
        padding: const EdgeInsets.only(left: 24),
        alignment: Alignment.centerLeft,
        child: Row(spacing: 10, children: [Glyph('next', color: t.onBox), Text('Play next', style: t.t1.copyWith(color: t.onBox))]),
      ),
      child: pressed,
    );
  }
}

Future<void> queueNext(List<Track> list) async {
  if (await App.it.act('queue_next', {'tracks': list}) != null) App.it.say(list.length == 1 ? '${list.first.title} plays next' : '${plural(list.length, 'song')} play next');
}

Future<void> queueLast(List<Track> list) async {
  if (await App.it.act('queue_add', {'tracks': list}) != null) App.it.say(list.length == 1 ? 'Added to the queue' : '${plural(list.length, 'song')} added to the queue');
}

Future<void> startRadio(Track t) async {
  App.it.say('Looking for songs like it…');
  final list = await App.it.act('radio', {'track': t});
  if (list != null) await App.it.play(tracksOf(list));
}

class _Quick extends StatelessWidget {
  const _Quick(this.icon, this.label, this.onTap, {this.on = false});
  final String icon, label;
  final bool on;
  final VoidCallback onTap;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Expanded(
      child: Press(
        label: label,
        onTap: () {
          Navigator.pop(context);
          onTap();
        },
        child: Column(mainAxisSize: MainAxisSize.min, spacing: 7, children: [
          Container(
            width: 56,
            height: 56,
            decoration: BoxDecoration(color: on ? t.box : t.tile, shape: BoxShape.circle),
            child: Center(child: Glyph(icon, size: 23, color: on ? t.onBox : t.text)),
          ),
          Text(label, maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.h3.copyWith(fontSize: 11.5, color: on ? t.lit : t.muted)),
        ]),
      ),
    );
  }
}

/// Everything that can be done with a song.
Future<void> songMenu(BuildContext context, Track s, {(int, int, VoidCallback)? list, bool mix = false, bool playing = false}) {
  final at = context;
  return sheet<void>(
    context,
    (c) {
      final t = c.tone;
      return SingleChildScrollView(
        padding: const EdgeInsets.only(bottom: 14),
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          // The song first, so that it is clear what the sheet is for.
          Padding(
            padding: const EdgeInsets.fromLTRB(18, 2, 10, 12),
            child: Row(spacing: 14, children: [
              Cover(s.art, size: 58, radius: 12),
              Expanded(
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, mainAxisSize: MainAxisSize.min, children: [
                  Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 17)),
                  Text([s.artist, if (s.album.isNotEmpty) s.album, if (s.album.isEmpty && s.seconds > 0) clock(s.seconds)].where((x) => x.isNotEmpty).join(' · '), maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2.copyWith(fontSize: 13.5)),
                ]),
              ),
              Tap('close', 'Close', () => Navigator.pop(c), size: 18, box: 44, color: t.muted, fill: t.tile),
            ]),
          ),
          // What is pressed most, one press away.
          Padding(
            padding: const EdgeInsets.fromLTRB(10, 0, 10, 10),
            child: Row(children: [
              _Quick('next', 'Play next', () => queueNext([s])),
              _Quick('queue', 'Queue', () => queueLast([s])),
              _Quick(s.liked ? 'liked' : 'like', s.liked ? 'Liked' : 'Like', () => App.it.like(s), on: s.liked),
              // TIDAL's songs are played, and not saved: only previews come for now.
              if (s.savable) _Quick('download', 'Download', () => saveSheet(at, s)),
            ]),
          ),
          Divider(height: 1, thickness: 1, indent: 18, endIndent: 18, color: t.edge),
          const SizedBox(height: 4),
          Act('new-playlist', 'Add to a playlist', () => addSheet(at, [s])),
          if (!s.local && App.it.settings['offline'] != true) Act('radio', 'Start radio', () => startRadio(s)),
          for (final a in s.credits) Act('artist', 'Go to ${a.name}', () => App.it.open(Place.by(a))),
          // The whole song plays in TIDAL's own app, with the listener's plan.
          if (s.source == 'TIDAL' && '${s['location'] ?? ''}'.startsWith('https://tidal.com/')) Act('tidal', 'Open in TIDAL', () => App.it.browse('${s['location']}')),
          if (s.album.isNotEmpty) Act('albums', 'Go to ${s.album}', () => App.it.open(s.albumPage.isNotEmpty ? Place.remote(s.albumPage, s.album) : Place.album(s.album, s.artist))),
          if (playing && App.it.settings['automix'] == true && current.value.$1 == s.id) Act('spark', 'The mix', () => openMix(at)),
          // TIDAL's songs are played as they are, and never lie on a deck.
          if (!s['id'].toString().startsWith('tidal:') && s.source != 'TIDAL')
            Act('decks', playing && current.value.$1 == s.id ? 'Play on a deck' : 'Load on a deck', () => playing && current.value.$1 == s.id ? openDecks(at, withQueue: true) : openDecks(at, on: s), note: 'Mix by hand'),
          Act('info', 'Song details', () => details(at, s), note: s.quality),
          Act('share', 'Share', () => shareSong(s)),
          if (list != null) ...[
            Act('trash', 'Remove from this playlist', () async {
              if (await App.it.act('playlist_drop', {'id': list.$1, 'places': [list.$2]}) == null) return;
              App.it.changed();
              App.it.say('Removed', 'Undo', () => undoList(list.$1));
              list.$3();
            }),
          ],
          if (!playing)
            Act('thumbs-down', 'Not for me', () async {
              if (await App.it.act('mix_refuse', {'track': s}) != null) {
                App.it.say('${s.title} will not be in your mixes');
                App.it.changed();
              }
            }),
        ]),
      );
    },
  );
}

Future<void> undoList(int id) async {
  if (await App.it.act('playlist_undo', {'id': id}) != null) App.it.changed();
}

void shareSong(Track s) {
  final link = '${s['location'] ?? ''}';
  App.it.share(['${s.title}${s.artist.isEmpty ? '' : ' by ${s.artist}'}', if (link.startsWith('https://')) link].join('\n'));
}

Future<void> details(BuildContext context, Track s) => sheet<void>(context, title: 'Song details', (c) {
      final t = c.tone;
      final size = (s['size'] as num? ?? 0) / (1 << 20);
      return SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(22, 0, 22, 20),
        child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 12, children: [
          for (final (name, value) in [
            ('Title', s.title),
            ('Artist', s.artist),
            ('Album', s.album),
            ('Length', s.seconds > 0 ? clock(s.seconds) : ''),
            ('Sound', s.quality),
            ('Plays from', s.place),
            if (size > 0) ('Size', '${size.toStringAsFixed(1)} MB'),
            if (s.local) ('File', '${s['location'] ?? ''}'),
          ])
            if (value.isNotEmpty) Row(crossAxisAlignment: CrossAxisAlignment.start, children: [SizedBox(width: 104, child: Text(name, style: t.t2)), Expanded(child: SelectableText(value, style: t.t1))]),
        ]),
      );
    });

/// Songs into a playlist.
Future<void> addSheet(BuildContext context, List<Track> songs) async {
  final all = await App.it.act('playlists');
  if (all == null || !context.mounted) return;
  final lists = mapsOf(all['playlists']);
  Future<void> add(int id, String name) async {
    final n = await App.it.act('playlist_add_all', {'id': id, 'tracks': songs});
    if (n is! int) return;
    App.it.changed();
    n == 0 ? App.it.say('Already in $name') : App.it.say(songs.length == 1 ? 'Added to $name' : '${plural(n, 'song')} added to $name', 'Undo', () => undoList(id));
  }

  await sheet<void>(
    context,
    title: songs.length == 1 ? 'Add to a playlist' : 'Add ${plural(songs.length, 'song')} to',
    (c) => ListView(
      shrinkWrap: true,
      padding: const EdgeInsets.only(bottom: 12),
      children: [
        Entry('New playlist', lead: const Plate('add', size: 50, on: true), end: const SizedBox(), onTap: () async {
          Navigator.pop(c);
          final name = await askName(context, 'New playlist', 'My playlist', button: 'Create');
          if (name == null) return;
          final id = await App.it.act('playlist_save', {'name': name});
          if (id is int) await add(id, name);
        }),
        for (final p in lists)
          Entry('${p['name']}', note: plural((p['count'] as num).toInt(), 'song'), lead: Cover(pictureOf(p), size: 50, icon: 'playlists'), end: const SizedBox(), onTap: () {
            Navigator.pop(c);
            add((p['id'] as num).toInt(), '${p['name']}');
          }),
      ],
    ),
  );
}

/// The picture a playlist was given, or that of its first song.
String pictureOf(Map p) {
  final own = (App.it.phone['pictures'] as Map? ?? const {})['${p['id']}'];
  return own == null ? '${p['thumbnail'] ?? ''}' : '$own';
}

/// A row of cards that scrolls sideways.
class Shelf extends StatelessWidget {
  const Shelf(this.title, this.cards, {super.key, this.onMore, this.width = 146, this.lines = 1, this.note = ''});
  final String title, note;
  final List<Widget> cards;
  final VoidCallback? onMore;
  final double width;
  final int lines;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final scale = MediaQuery.textScalerOf(context).scale(14) / 14;
    return Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 6, 4),
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: finger),
          child: Row(children: [
            Expanded(child: Semantics(header: true, child: Text(title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.h2))),
            if (note.isNotEmpty || onMore != null) const SizedBox(width: 10),
            if (onMore != null)
              Press(onTap: onMore, label: 'Show all of $title', child: Padding(padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 15), child: Text('Show all', style: t.t2.copyWith(fontWeight: FontWeight.w600))))
            else if (note.isNotEmpty)
              Padding(padding: const EdgeInsets.only(right: 10), child: Text(note, style: t.t2)),
          ]),
        ),
      ),
      SizedBox(
        height: width + 8 + (20 + 18 * lines) * scale + 2,
        child: ListView.separated(scrollDirection: Axis.horizontal, physics: const BouncingScrollPhysics(), padding: const EdgeInsets.symmetric(horizontal: 16), itemCount: cards.length, separatorBuilder: (_, _) => const SizedBox(width: 14), itemBuilder: (_, i) => cards[i]),
      ),
    ]);
  }
}

class CardOf extends StatelessWidget {
  const CardOf(this.name, this.note, this.picture, this.onTap, {super.key, this.width = 146, this.middle = false, this.onHold, this.lines = 1, this.mark});
  final String name, note;
  final Widget picture;
  /// Before the line under the name: where it comes from (TIDAL's mark).
  final Widget? mark;
  final VoidCallback onTap;
  final VoidCallback? onHold;
  final double width;
  final bool middle;
  final int lines;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Press(
      onTap: onTap,
      onHold: onHold,
      child: SizedBox(
        width: width,
        child: Column(crossAxisAlignment: middle ? CrossAxisAlignment.center : CrossAxisAlignment.start, children: [
          picture,
          const SizedBox(height: 8),
          if (name.isNotEmpty) Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, textAlign: middle ? TextAlign.center : null, style: t.t1.copyWith(fontSize: 14)),
          if (note.isNotEmpty && mark == null) Text(note, maxLines: name.isEmpty ? lines + 1 : lines, overflow: TextOverflow.ellipsis, textAlign: middle ? TextAlign.center : null, style: t.t2),
          if (note.isNotEmpty && mark != null)
            Row(mainAxisSize: middle ? MainAxisSize.min : MainAxisSize.max, children: [
              mark!,
              const SizedBox(width: 6),
              Flexible(child: Text(note, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)),
            ]),
        ]),
      ),
    );
  }
}

/// A card of the service: a song plays, anything else opens.
Widget serviceCard(BuildContext context, Map c, List<Track> songs, {double width = 146}) {
  final kind = '${c['kind']}', track = (c['track'] as Map?)?.cast<String, dynamic>(), round = kind == 'Artist', id = '${c['id']}';
  final cover = id == 'tidal:favourites' ? Favourites(size: width) : Cover('${c['thumbnail']}', size: width, radius: 20, round: round, icon: round ? 'artist' : 'note');
  return CardOf(
    '${c['title']}',
    '${c['subtitle'] ?? ''}'.isEmpty ? kind : '${c['subtitle']}',
    // Where it comes from, as TIDAL asks: its mark beside the words, never over the picture.
    cover,
    () => openCard(context, c, songs),
    mark: id.startsWith('tidal:') ? const TidalMark(size: 14) : null,
    width: width,
    middle: round,
    onHold: track == null ? null : () => songMenu(context, track),
  );
}

void openCard(BuildContext context, Map c, List<Track> songs) {
  final track = (c['track'] as Map?)?.cast<String, dynamic>();
  if (track != null) {
    final at = songs.indexWhere((t) => t.id == track.id);
    // The listener's own TIDAL plays on through the rest of it.
    final own = track.source == 'TIDAL';
    at >= 0 && (own || App.it.settings['autoplay'] == false) ? App.it.play(songs, at) : App.it.play([track]);
  } else {
    Navigator.of(context).push(page(Place.remote('${c['id']}', '${c['title']}', round: c['kind'] == 'Artist')));
  }
}

List<Track> songsOf(Iterable<Map> cards) => tracksOf([for (final c in cards) if (c['track'] != null) c['track']]);

Widget serviceShelf(BuildContext context, Map s) {
  final cards = mapsOf(s['cards']), songs = songsOf(cards), more = '${s['more'] ?? ''}', rest = s['rest'] as Map?;
  final goesOn = '${rest?['id'] ?? ''}${rest?['token'] ?? ''}'.isNotEmpty;
  return Shelf(
    '${s['title']}',
    [for (final c in cards) serviceCard(context, c, songs)],
    onMore: more.startsWith('tidal:')
        ? () => Navigator.of(context).push(page(Place.remote(more, '${s['title']}')))
        : cards.length < 4 && !goesOn
            ? null
            : () => Navigator.of(context).push(page(AllCards('${s['title']}', cards, rest: rest))),
  );
}

/// TIDAL's own mark, beside what comes from the listener's TIDAL, as its design guidelines
/// ask: never over a picture, and white on dark, black on light.
class TidalMark extends StatelessWidget {
  const TidalMark({super.key, this.size = 30});
  final double size;
  @override
  Widget build(BuildContext context) => Semantics(label: 'TIDAL', child: Glyph('tidal', size: size, color: tidalInk(context.tone)));
}

/// Said over everything that is the listener's TIDAL: a TIDAL service,
/// not a local copy. Its mark stands beside the words.
class TidalAbout extends StatelessWidget {
  const TidalAbout({super.key});
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 6, 20, 6),
      child: Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 9, children: [
        const Padding(padding: EdgeInsets.only(top: 2), child: TidalMark(size: 14)),
        Expanded(child: Text('${App.it.phone['tidal_about'] ?? ''}', style: t.t2.copyWith(fontSize: 12))),
      ]),
    );
  }
}

/// TIDAL's mark is white on dark and black on light, never in another colour.
Color tidalInk(Tone t) => t.light ? const Color(0xFF000000) : const Color(0xFFFFFFFF);

/// Favourites on TIDAL has no picture of its own: Rillune draws it, a heart on the accent.
class Favourites extends StatelessWidget {
  const Favourites({super.key, required this.size});
  final double size;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final a = HSLColor.fromColor(t.accent);
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(20),
        gradient: LinearGradient(begin: Alignment.topLeft, end: Alignment.bottomRight, colors: [
          a.withLightness((a.lightness + .12).clamp(0, 1)).toColor(),
          t.accent,
          a.withLightness((a.lightness - .3).clamp(0, 1)).toColor(),
        ]),
      ),
      child: Glyph('liked', size: size * .3, color: t.onAccent),
    );
  }
}

/// A song of a list, as the card a shelf would have of it.
Map cardOfSong(Track s) => {'kind': 'Song', 'id': s.id, 'title': s.title, 'subtitle': s.artist, 'thumbnail': s.art, 'track': s};

/// A whole shelf, as a grid. Where the shelf only began a longer list, the rest is read as it
/// is scrolled to.
class AllCards extends StatefulWidget {
  const AllCards(this.title, this.cards, {super.key, this.rest});
  final String title;
  final List<Map> cards;
  final Map? rest;
  @override
  State<AllCards> createState() => _AllCardsState();
}

class _AllCardsState extends State<AllCards> {
  late final list = Growing<Map>(widget.cards, widget.rest, of: (part) => [...tracksOf(part['tracks']).map(cardOfSong), ...mapsOf(part['cards'])]);
  late List<Track> songs = songsOf(list.all);

  @override
  void initState() {
    super.initState();
    // Whoever asks for all of it wants more than was on the shelf.
    WidgetsBinding.instance.addPostFrameCallback((_) => more());
  }

  void more() => list.grow(1, restOf, () => mounted ? setState(() => songs = songsOf(list.all)) : null);

  @override
  Widget build(BuildContext context) => Sheet(slivers: [
        one(Head(widget.title)),
        SliverLayoutBuilder(builder: (context, box) {
          final n = (box.crossAxisExtent / 190).round().clamp(2, 6);
          final w = (box.crossAxisExtent - 32 - 14 * (n - 1)) / n;
          return SliverPadding(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
            sliver: SliverGrid.builder(
              gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(crossAxisCount: n, crossAxisSpacing: 14, mainAxisSpacing: 16, mainAxisExtent: w + 52 * MediaQuery.textScalerOf(context).scale(14) / 14),
              itemCount: list.all.length,
              itemBuilder: (_, i) => serviceCard(context, list.all[i], songs, width: w),
            ),
          );
        }),
        SliverList.builder(itemCount: 1, itemBuilder: (_, _) => Onward(list, more, seen: true)),
      ]);
}

/// Something is asked for, and again when it failed.
class Asked<T> extends StatefulWidget {
  const Asked(this.ask, this.build, {super.key, this.waiting = const Waiting(), this.fill = true});
  final Future<T> Function() ask;
  final Widget Function(BuildContext, T) build;
  final Widget waiting;
  final bool fill;
  @override
  State<Asked<T>> createState() => _AskedState<T>();
}

class _AskedState<T> extends State<Asked<T>> {
  T? got;
  String? error;
  @override
  void initState() {
    super.initState();
    ask();
  }

  Future<void> ask() async {
    setState(() => error = null);
    try {
      final g = await widget.ask();
      if (mounted) setState(() => got = g);
    } catch (e) {
      if (mounted) setState(() => error = '$e');
    }
  }

  @override
  Widget build(BuildContext context) => got != null
      ? widget.build(context, got as T)
      : error != null
          ? Failed(error!, ask)
          : widget.waiting;
}
