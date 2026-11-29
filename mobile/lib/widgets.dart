import 'dart:io';

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'collection.dart';

/// The design system's colours, dark.
class Tone {
  static const ground = Color(0xff121214), raised = Color(0xff1e1f22), high = Color(0xff333438);
  static const text = Color(0xffe6e6e8), muted = Color(0xffcac4d0), accent = Color(0xffb69df8);
  static const chosen = Color(0xff282366), onChosen = Color(0xffe0dfff), mini = Color(0xff3b2f7a);
}

ThemeData theme() {
  final base = ColorScheme.fromSeed(seedColor: const Color(0xff5247d1), brightness: Brightness.dark).copyWith(
    surface: Tone.ground, primary: Tone.accent, onPrimary: const Color(0xff1b1240), onSurface: Tone.text, surfaceContainerHigh: Tone.raised);
  // Material spaces its letters out; Inter is drawn to sit close.
  TextStyle at(double size, [FontWeight weight = FontWeight.w400]) => TextStyle(fontFamily: 'Inter', fontSize: size, fontWeight: weight, letterSpacing: 0, color: Tone.text);
  final words = TextTheme(
    headlineSmall: at(22, FontWeight.w700),
    titleLarge: at(20, FontWeight.w700),
    titleMedium: at(16, FontWeight.w500),
    titleSmall: at(14, FontWeight.w500),
    bodyLarge: at(16),
    bodyMedium: at(14),
    bodySmall: at(12),
    labelLarge: at(14, FontWeight.w600),
    labelMedium: at(12, FontWeight.w500),
    labelSmall: at(11, FontWeight.w500),
  );
  return ThemeData(
    textTheme: words,
    colorScheme: base,
    scaffoldBackgroundColor: Tone.ground,
    appBarTheme: const AppBarTheme(backgroundColor: Tone.ground, scrolledUnderElevation: 0, surfaceTintColor: Colors.transparent),
    fontFamily: 'Inter',
    splashFactory: InkSparkle.splashFactory,
    bottomSheetTheme: const BottomSheetThemeData(backgroundColor: Tone.raised, showDragHandle: true),
    sliderTheme: const SliderThemeData(trackHeight: 4, inactiveTrackColor: Tone.high),
    snackBarTheme: const SnackBarThemeData(behavior: SnackBarBehavior.floating, backgroundColor: Tone.high, contentTextStyle: TextStyle(color: Tone.text, fontFamily: 'Inter')),
  );
}

const titleStyle = TextStyle(fontSize: 15, fontWeight: FontWeight.w500, height: 1.3);
const subStyle = TextStyle(fontSize: 13, color: Tone.muted, height: 1.3);

/// A cover at exactly the size it is drawn, so a list of them stays small in memory.
class Cover extends StatelessWidget {
  const Cover(this.url, {super.key, required this.size, this.radius = 6, this.round = false, this.icon = Icons.music_note});
  final String url;
  final double size, radius;
  final bool round;
  final IconData icon;

  @override
  Widget build(BuildContext context) {
    final px = (size * MediaQuery.devicePixelRatioOf(context)).round();
    final empty = Container(color: Tone.high, alignment: Alignment.center, child: Icon(icon, size: size * .4, color: Tone.muted));
    return ClipRRect(
      borderRadius: BorderRadius.circular(round ? size / 2 : radius),
      child: SizedBox.square(
        dimension: size,
        child: url.startsWith('http')
            ? Image.network(url, fit: BoxFit.cover, cacheHeight: px, gaplessPlayback: true, errorBuilder: (_, _, _) => empty)
            : url.startsWith('/')
                ? Image.file(File(url), fit: BoxFit.cover, cacheHeight: px, errorBuilder: (_, _, _) => empty)
                : url.startsWith('subsonic:')
                    ? FutureBuilder(
                        future: App.it.cover(url),
                        builder: (_, found) => found.data == null ? empty : Image.file(File(found.data!), fit: BoxFit.cover, cacheHeight: px, errorBuilder: (_, _, _) => empty))
                    : empty,
      ),
    );
  }
}

class Pill extends StatelessWidget {
  const Pill(this.label, {super.key, required this.on, required this.tap});
  final String label;
  final bool on;
  final VoidCallback tap;
  @override
  Widget build(BuildContext context) => Semantics(
        selected: on,
        button: true,
        child: Material(
          color: on ? Tone.chosen : Tone.high,
          borderRadius: BorderRadius.circular(18),
          child: InkWell(
            borderRadius: BorderRadius.circular(18),
            onTap: tap,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
              child: Text(label, style: TextStyle(fontSize: 13, fontWeight: on ? FontWeight.w600 : FontWeight.w500, color: on ? Tone.onChosen : Tone.text)),
            ),
          ),
        ),
      );
}

Widget pills(List<String> names, String on, void Function(String) tap) => Align(
      alignment: Alignment.centerLeft,
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: 16),
        child: Row(spacing: 8, children: [for (final n in names) Pill(n, on: n == on, tap: () => tap(n))]),
      ),
    );

/// A song in a list: press to play, hold for everything else.
class TrackTile extends StatelessWidget {
  const TrackTile(this.track, {super.key, required this.tap, this.extra, this.number});
  final Track track;
  final VoidCallback tap;
  final List<(IconData, String, VoidCallback)>? extra;
  final int? number;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it.playing,
        builder: (context, _) {
          final on = App.it.playing.track?.id == track.id;
          return InkWell(
            onTap: tap,
            onLongPress: () => trackSheet(context, track, extra),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 6, 4, 6),
              child: Row(children: [
                if (number != null)
                  SizedBox(width: 28, child: Text('$number', style: subStyle))
                else
                  Padding(padding: const EdgeInsets.only(right: 12), child: Cover(track.art, size: 52)),
                Expanded(
                  child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                    Text(track.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: titleStyle.copyWith(color: on ? Tone.accent : Tone.text)),
                    Text(track.artist.isEmpty ? 'Unknown artist' : track.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: subStyle),
                  ]),
                ),
                if (track.liked) const Icon(Icons.favorite, size: 18, color: Tone.accent),
                IconButton(tooltip: 'More', icon: const Icon(Icons.more_vert, color: Tone.muted), onPressed: () => trackSheet(context, track, extra)),
              ]),
            ),
          );
        },
      );
}

Future<void> trackSheet(BuildContext context, Track t, [List<(IconData, String, VoidCallback)>? extra]) {
  final go = Navigator.of(context);
  Widget row(BuildContext c, IconData icon, String label, VoidCallback act) => ListTile(
        leading: Icon(icon, color: Tone.muted),
        title: Text(label, style: titleStyle),
        onTap: () {
          Navigator.pop(c);
          act();
        },
      );
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useRootNavigator: true,
    builder: (c) => SafeArea(
      child: SingleChildScrollView(
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          ListTile(
            leading: Cover(t.art, size: 48),
            title: Text(t.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: titleStyle),
            subtitle: Text([t.artist, if (t.quality.isNotEmpty) t.quality].join(' · '), style: subStyle),
          ),
          const Divider(height: 1, color: Tone.high),
          row(c, Icons.playlist_play, 'Play next', () async {
            if (await App.it.act('queue_next', {'tracks': [t]}) != null) App.it.say('${t.title} plays next');
          }),
          row(c, Icons.queue_music, 'Add to queue', () async {
            if (await App.it.act('queue_add', {'tracks': [t]}) != null) App.it.say('Added to the queue');
          }),
          row(c, t.liked ? Icons.favorite : Icons.favorite_border, t.liked ? 'Remove from Liked Songs' : 'Like', () => App.it.like(t)),
          row(c, Icons.add, 'Add to playlist', () => playlistSheet(go.context, t)),
          row(c, Icons.radio, 'Start a radio', () async {
            final list = await App.it.act('radio', {'track': t});
            if (list != null) App.it.play(tracksOf(list));
          }),
          if (t.artist.isNotEmpty) row(c, Icons.person_outline, 'Go to artist', () => App.it.open(CollectionScreen.lookup('Artist', t.artist.split(', ').first, t.artist))),
          if (t.album.isNotEmpty) row(c, Icons.album_outlined, 'Go to album', () => App.it.open(CollectionScreen.lookup('Album', t.album, '${t.artist} ${t.album}'))),
          for (final (icon, label, act) in extra ?? const <(IconData, String, VoidCallback)>[]) row(c, icon, label, act),
        ]),
      ),
    ),
  );
}

Future<void> playlistSheet(BuildContext context, Track t) async {
  final all = await App.it.act('playlists');
  if (all == null || !context.mounted) return;
  final lists = (all['playlists'] as List).cast<Map>();
  Future<void> add(int id, String name) async {
    final added = await App.it.act('playlist_add', {'id': id, 'track': t});
    if (added != null) App.it.say(added == true ? 'Added to $name' : 'Already in $name');
    App.it.changed();
  }

  await showModalBottomSheet<void>(
    context: context,
    useRootNavigator: true,
    builder: (c) => SafeArea(
      child: ListView(shrinkWrap: true, children: [
        ListTile(
          leading: const Icon(Icons.add),
          title: const Text('New playlist', style: titleStyle),
          onTap: () async {
            Navigator.pop(c);
            final name = await askName(context, 'New playlist', 'My playlist');
            if (name == null) return;
            final id = await App.it.act('playlist_save', {'name': name});
            if (id is int) add(id, name);
          },
        ),
        for (final p in lists)
          ListTile(
            leading: Cover('${p['thumbnail']}', size: 44, icon: Icons.queue_music),
            title: Text('${p['name']}', style: titleStyle),
            subtitle: Text(plural((p['count'] as num).toInt(), 'song'), style: subStyle),
            onTap: () {
              Navigator.pop(c);
              add((p['id'] as num).toInt(), '${p['name']}');
            },
          ),
      ]),
    ),
  );
}

Future<String?> askName(BuildContext context, String title, String start) {
  final field = TextEditingController(text: start)..selection = TextSelection(baseOffset: 0, extentOffset: start.length);
  return showDialog<String>(
    context: context,
    builder: (c) => AlertDialog(
      backgroundColor: Tone.raised,
      title: Text(title),
      content: TextField(controller: field, autofocus: true, onSubmitted: (v) => Navigator.pop(c, v.trim())),
      actions: [
        TextButton(onPressed: () => Navigator.pop(c), child: const Text('Cancel')),
        FilledButton(onPressed: () => Navigator.pop(c, field.text.trim()), child: const Text('Save')),
      ],
    ),
  );
}

Route<T> page<T>(Widget child) => MaterialPageRoute(builder: (_) => child);

class Waiting extends StatelessWidget {
  const Waiting({super.key});
  @override
  Widget build(BuildContext context) => const Center(child: Padding(padding: EdgeInsets.all(40), child: CircularProgressIndicator(strokeWidth: 3)));
}

class Nothing extends StatelessWidget {
  const Nothing(this.icon, this.title, this.note, {super.key});
  final IconData icon;
  final String title, note;
  @override
  Widget build(BuildContext context) => Center(
        child: Padding(
          padding: const EdgeInsets.all(40),
          child: Column(mainAxisSize: MainAxisSize.min, spacing: 8, children: [
            Icon(icon, size: 44, color: Tone.muted),
            Text(title, style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600)),
            Text(note, textAlign: TextAlign.center, style: subStyle),
          ]),
        ),
      );
}

/// A row of covers that scrolls sideways.
class Shelf extends StatelessWidget {
  const Shelf(this.title, this.cards, {super.key});
  final String title;
  final List<({String art, String name, String sub, bool round, VoidCallback tap})> cards;
  @override
  Widget build(BuildContext context) => Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 16, 4, 4),
          child: Row(children: [
            Expanded(child: Text(title, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 19, fontWeight: FontWeight.w700))),
            if (cards.length > 2)
              TextButton(onPressed: () => Navigator.of(context).push(page(AllCards(title, cards))), child: const Text('Show all', style: TextStyle(fontSize: 13, color: Tone.muted)))
            else
              const SizedBox(height: 48),
          ]),
        ),
        SizedBox(
          height: 192,
          child: ListView.separated(
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 16),
            itemCount: cards.length,
            separatorBuilder: (_, _) => const SizedBox(width: 12),
            itemBuilder: (_, i) {
              final c = cards[i];
              return GestureDetector(
                onTap: c.tap,
                child: SizedBox(
                  width: 140,
                  child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                    Cover(c.art, size: 140, radius: 12, round: c.round),
                    const SizedBox(height: 8),
                    Text(c.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600)),
                    Text(c.sub, maxLines: 1, overflow: TextOverflow.ellipsis, style: subStyle),
                  ]),
                ),
              );
            },
          ),
        ),
      ]);
}

/// A whole shelf, as a grid.
class AllCards extends StatelessWidget {
  const AllCards(this.title, this.cards, {super.key});
  final String title;
  final List<({String art, String name, String sub, bool round, VoidCallback tap})> cards;
  @override
  Widget build(BuildContext context) => Scaffold(
        appBar: AppBar(backgroundColor: Tone.ground, title: Text(title, style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w700))),
        body: GridView.builder(
          padding: const EdgeInsets.all(16),
          gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(maxCrossAxisExtent: 200, mainAxisExtent: 226, crossAxisSpacing: 12, mainAxisSpacing: 12),
          itemCount: cards.length,
          itemBuilder: (_, i) {
            final c = cards[i];
            return GestureDetector(
              onTap: c.tap,
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Expanded(child: LayoutBuilder(builder: (_, box) => Cover(c.art, size: box.biggest.shortestSide, radius: 12, round: c.round))),
                const SizedBox(height: 8),
                Text(c.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600)),
                Text(c.sub, maxLines: 1, overflow: TextOverflow.ellipsis, style: subStyle),
              ]),
            );
          },
        ),
      );
}

/// A service's card: a song plays, anything else opens.
({String art, String name, String sub, bool round, VoidCallback tap}) cardOf(BuildContext context, Map card, List<Track> songs) {
  final kind = '${card['kind']}';
  final track = (card['track'] as Map?)?.cast<String, dynamic>();
  return (
    art: '${card['thumbnail']}',
    name: '${card['title']}',
    sub: '${card['subtitle']}'.isEmpty ? kind : '${card['subtitle']}',
    round: kind == 'Artist',
    tap: () {
      if (track != null) {
        final at = songs.indexWhere((t) => t.id == track.id);
        at >= 0 ? App.it.play(songs, at) : App.it.play([track]);
      } else {
        Navigator.of(context).push(page(CollectionScreen.remote('${card['id']}', '${card['title']}')));
      }
    },
  );
}
