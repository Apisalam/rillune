import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'decks.dart';
import 'find.dart';
import 'imports.dart';
import 'pages.dart';
import 'parts.dart';
import 'saving.dart';
import 'settings.dart';
import 'songs.dart';
import 'tone.dart';

/// Something in the library: how it is drawn, and where it leads.
class _It {
  _It(this.kind, this.key, this.name, this.note, this.art);
  final String kind, key, name, note, art;
  String get pin => '$kind:$key';
}

class LibraryScreen extends StatefulWidget {
  const LibraryScreen({super.key, this.tab = 'All', this.opened = false});
  final String tab;
  final bool opened;
  @override
  State<LibraryScreen> createState() => _LibraryState();
}

class _LibraryState extends State<LibraryScreen> {
  late String tab = widget.tab;
  List<_It> lists = [], albums = [], artists = [];

  /// The files of the phone, read when they are looked at: there may be thousands.
  List<Track>? local;
  int liked = 0;
  Map down = const {};
  bool ready = false;
  int version = -1;

  /// Why the library could not be read, rather than waiting on it for good.
  String failed = '';
  final words = TextEditingController();
  bool finding = false;
  final scroll = ScrollController();

  @override
  void initState() {
    super.initState();
    load();
    App.it.addListener(changed);
    current.addListener(heard);
  }

  @override
  void dispose() {
    App.it.removeListener(changed);
    current.removeListener(heard);
    settle?.cancel();
    words.dispose();
    scroll.dispose();
    super.dispose();
  }

  void changed() => version == App.it.libraryVersion ? (mounted ? setState(() {}) : null) : load();

  Future<void> load() async {
    version = App.it.libraryVersion;
    unawaited(_readOrder());
    try {
      final files = tab == 'On this phone';
      final got = await Future.wait([App.it.ask('playlists'), App.it.ask('groups', {'kind': 'Album'}), App.it.ask('groups', {'kind': 'Artist'}), App.it.ask('downloads'), if (files) App.it.ask('songs_of', {'kind': 'local'})]);
      if (!mounted) return;
      _It group(String kind, Map r) => _It(kind, '${r['name']}', '${r['name']}', kind == 'artist' ? 'Artist, ${plural((r['count'] as num).toInt(), 'song')}' : 'Album', '${r['thumbnail']}');
      setState(() {
        liked = (got[0]['liked'] as num).toInt();
        lists = [for (final p in mapsOf(got[0]['playlists'])) _It('playlist', '${p['id']}', '${p['name']}', 'Playlist, ${plural((p['count'] as num).toInt(), 'song')}', pictureOf(p))];
        albums = [for (final r in mapsOf(got[1])) group('album', r)];
        artists = [for (final r in mapsOf(got[2])) group('artist', r)];
        // Those that were read before may be others now.
        local = files ? tracksOf(got[4]) : null;
        down = got[3] as Map;
        ready = true;
        failed = '';
      });
    } catch (e) {
      if (mounted && !ready) setState(() => failed = '$e');
    }
  }

  Future<void> turn(String to) async {
    setState(() => tab = to);
    if (to != 'On this phone' || local != null || !ready) return;
    try {
      final got = tracksOf(await App.it.ask('songs_of', {'kind': 'local'}));
      if (mounted) setState(() => local = got);
    } catch (e) {
      if (mounted) {
        setState(() {
          ready = false;
          failed = '$e';
        });
      }
    }
  }

  /// What was played last is another a moment after another song has come on.
  Timer? settle;
  String on = current.value.$1;

  /// The letter the finger was on last.
  String letter = '';
  void heard() {
    if (on == current.value.$1) return;
    on = current.value.$1;
    settle?.cancel();
    settle = Timer(const Duration(milliseconds: 1800), _readOrder);
  }

  String get sorted => '${App.it.phone['sorted'] ?? 'Last played'}';
  bool get grid => App.it.phone['grid'] == true;
  List<String> get pinned => ((App.it.phone['pinned'] as List?) ?? const []).map((e) => '$e').toList();

  List<_It> get shown {
    final all = [
      if (tab == 'All' || tab == 'Playlists') ...lists,
      if (tab == 'All' || tab == 'Artists') ...artists.take(tab == 'All' ? 60 : 100000),
      if (tab == 'All' || tab == 'Albums') ...albums.take(tab == 'All' ? 60 : 100000),
    ];
    final find = words.text.trim().toLowerCase();
    if (find.isNotEmpty) all.retainWhere((i) => i.name.toLowerCase().contains(find));
    if (sorted == 'By name') {
      all.sort((a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()));
    } else if (sorted == 'Last played' && _order.isNotEmpty) {
      _first(all, _order);
    }
    _first(all, pinned);
    return all;
  }

  /// Those that are named go in front, in the order they are named; the rest stay as they are.
  static void _first(List<_It> all, List<String> names) {
    final at = {for (final (n, name) in names.indexed.toList().reversed) name: n};
    final front = [for (final i in all) if (at.containsKey(i.pin)) i]..sort((a, b) => at[a.pin]!.compareTo(at[b.pin]!));
    if (front.isEmpty) return;
    final rest = [for (final i in all) if (!at.containsKey(i.pin)) i];
    all.replaceRange(0, all.length, [...front, ...rest]);
  }

  List<String> _order = const [];
  Future<void> _readOrder() async {
    try {
      final got = mapsOf((await App.it.ask('front') as Map)['jump']);
      if (mounted) setState(() => _order = [for (final j in got) '${j['kind']}:${j['key']}']);
    } catch (_) {}
  }

  void openIt(_It i) => Navigator.of(context).push(page(Place.of(i.kind, i.key, i.name)));

  Future<void> menu(_It i) => sheet<void>(context, title: i.name, (c) => acts([
        Act('play', 'Play', () async {
          final songs = tracksOf(await App.it.act('songs_of', {'kind': i.kind, 'key': i.key}));
          if (songs.isNotEmpty) await App.it.play(songs, 0, (i.kind, i.key, i.name, i.art));
        }),
        Act('shuffle', 'Play shuffled', () async {
          final songs = tracksOf(await App.it.act('songs_of', {'kind': i.kind, 'key': i.key}))..shuffle();
          if (songs.isNotEmpty) await App.it.play(songs, 0, (i.kind, i.key, i.name, i.art));
        }),
        Act('queue', 'Add to the queue', () async => queueLast(tracksOf(await App.it.act('songs_of', {'kind': i.kind, 'key': i.key})))),
        Act('download', 'Download', () async {
          final songs = tracksOf(await App.it.act('songs_of', {'kind': i.kind, 'key': i.key}));
          if (mounted) await saveMany(context, songs);
        }),
        Act('pin', pinned.contains(i.pin) ? 'Unpin' : 'Pin to the top', () async {
          final all = pinned;
          all.contains(i.pin) ? all.remove(i.pin) : all.add(i.pin);
          await App.it.keep('pinned', all);
        }),
        if (i.kind == 'playlist') ...[
          Act('rename', 'Rename', () async {
            final to = await askName(context, 'Name', i.name);
            if (to == null || await App.it.act('playlist_rename', {'id': int.parse(i.key), 'name': to}) == null) return;
            App.it.changed();
          }),
          Act('trash', 'Delete playlist', () async {
            final id = int.parse(i.key);
            if (await App.it.act('playlist_delete', {'id': id}) == null) return;
            App.it.changed();
            App.it.say('${i.name} is deleted', 'Undo', () => undoList(id));
          }, danger: true),
        ],
      ]));

  Future<void> add() => sheet<void>(context, (c) => acts([
        Act('new-playlist', 'New playlist', () async {
          final name = await askName(context, 'New playlist', 'My playlist', button: 'Create');
          if (name == null) return;
          final id = await App.it.act('playlist_save', {'name': name});
          App.it.changed();
          if (id is int && mounted) Navigator.of(context).push(page(Place.playlist(id, name)));
        }),
        Act('link', 'Import a playlist', () => Navigator.of(context).push(page(const ImportScreen())), note: 'A link or a file'),
        Act('files', 'Music on this phone', () => Navigator.of(context).push(page(const FilesScreen()))),
      ]));

  Widget _big(Tone t, String icon, String name, String note, bool strong, VoidCallback tap, Widget deco) {
    final ink = strong ? t.onAccent : t.onBox;
    return Expanded(
      child: Press(
        onTap: tap,
        child: Container(
          height: 132,
          decoration: BoxDecoration(color: strong ? t.accent : t.box, borderRadius: t.r(28)),
          clipBehavior: Clip.antiAlias,
          child: Stack(clipBehavior: Clip.hardEdge, children: [
            deco,
            Positioned(left: 16, top: 16, child: Glyph(icon, size: 26, color: ink)),
            Positioned(
              left: 16,
              right: 12,
              bottom: 14,
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.2), style: t.t1.copyWith(fontSize: 17, color: ink)),
                Text(note, maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.2), style: t.t2.copyWith(color: ink.withValues(alpha: .86))),
              ]),
            ),
          ]),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, all = shown, find = words.text.trim().toLowerCase();
    final local = this.local ?? const <Track>[];
    final mine = tab == 'On this phone' ? [for (final s in local) if (find.isEmpty || '${s.title} ${s.artist}'.toLowerCase().contains(find)) s] : const <Track>[];
    final (n, share) = App.it.playing.underWay;
    final likedArt = [for (final i in [...lists, ...albums]) if (i.art.isNotEmpty) i.art].take(2).toList();
    final letters = sorted == 'By name' && tab != 'On this phone' && !grid && all.length > 24 ? [for (final i in all) if (!pinned.contains(i.pin) && i.name.isNotEmpty) i.name[0].toUpperCase()] : const <String>[];
    Widget row(_It i) => Press(
          small: .985,
          onTap: () => openIt(i),
          onHold: () => menu(i),
          child: Padding(
            padding: EdgeInsets.fromLTRB(16, 7 * t.density.clamp(.6, 1.6), 16, 7 * t.density.clamp(.6, 1.6)),
            child: Row(spacing: 14, children: [
              Cover(i.art, size: 60, radius: 15, round: i.kind == 'artist', icon: i.kind == 'artist' ? 'artist' : i.kind == 'album' ? 'albums' : 'playlists'),
              Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(i.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 16)), Text(i.note, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)])),
              if (pinned.contains(i.pin)) Padding(padding: const EdgeInsets.only(right: 12), child: Glyph('pin', size: 15, color: t.faint)),
            ]),
          ),
        );
    const rowHeight = 60.0;
    return Material(
      color: t.page,
      child: Stack(children: [
        Sheet(
          controller: scroll,
          onRefresh: load,
          slivers: [
            one(Head(widget.opened ? tab : 'Your Library', mark: !widget.opened, actions: [
              Tap('search', 'Search in your library', () => setState(() {
                    finding = !finding;
                    words.clear();
                  })),
              Tap('decks', 'Decks', () => openDecks(context), size: 23),
              Tap('add', 'New or import', add, size: 24),
            ])),
            if (finding)
              one(Padding(padding: const EdgeInsets.fromLTRB(16, 8, 16, 4), child: Field(words, auto: true, icon: 'search', hint: 'Search in your library', onChanged: (_) => setState(() {}), end: Tap('close', 'Close the search', () => setState(() {
                    finding = false;
                    words.clear();
                  }), size: 18))))
            else if (!widget.opened)
              one(Padding(padding: const EdgeInsets.only(top: 6), child: choices(const ['All', 'Playlists', 'Artists', 'Albums', 'On this phone'], tab, turn))),
            if (tab == 'All' && !finding)
              one(Padding(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
                child: Row(spacing: 10, children: [
                  _big(t, 'liked', 'Liked Songs', ready ? plural(liked, 'song') : '', true, () => Navigator.of(context).push(page(Place.liked())), Stack(clipBehavior: Clip.none, children: [
                    if (liked > 1 && likedArt.length > 1) Positioned(right: 24, top: -18, child: Transform.rotate(angle: -.14, child: Cover(likedArt[1], size: 64, radius: 14))),
                    if (liked > 0 && likedArt.isNotEmpty) Positioned(right: -18, top: 16, child: Transform.rotate(angle: .21, child: Cover(likedArt[0], size: 76, radius: 16))),
                  ])),
                  _big(t, 'downloaded', 'Downloads', n > 0 ? '$n under way' : !ready ? '' : [plural((down['done'] as num? ?? 0).toInt(), 'song'), if ((down['done'] as num? ?? 0) > 0) '${down['size']}'].join(', '), false, () => Navigator.of(context).push(page(const DownloadsScreen())), n > 0 ? Positioned(right: 14, top: 16, child: Ring(share, size: 46, width: 5)) : const SizedBox()),
                ]),
              )),
            if (tab == 'On this phone') ...[
              if (local.isNotEmpty)
                one(Padding(
                  padding: const EdgeInsets.fromLTRB(16, 12, 16, 4),
                  child: Row(children: [
                    Expanded(child: Text('${plural(mine.length, 'song')} on this phone', style: t.t2)),
                    Tap('shuffle', 'Play shuffled', mine.isEmpty ? null : () => App.it.play(mine.toList()..shuffle(), 0, ('local', '', 'On this phone', '')), color: t.lit),
                    Go('play-solid', 'Play', mine.isEmpty ? null : () => App.it.play(mine, 0, ('local', '', 'On this phone', '')), box: 48, size: 21, shadow: false),
                  ]),
                )),
              SliverList.builder(itemCount: mine.length, itemBuilder: (_, i) => SongRow(mine[i], onTap: () => App.it.play(mine, i, ('local', '', 'On this phone', '')))),
              if (ready && this.local == null) one(const Padding(padding: EdgeInsets.all(26), child: Center(child: Phases()))),
              if (ready && this.local != null && local.isEmpty) one(Nothing('No music found yet', 'Rillune can read the music that is on this phone.', icon: 'phone', small: true, action: 'Find it', onTap: () => Navigator.of(context).push(page(const FilesScreen())))),
            ] else ...[
              one(Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 6, 2),
                child: Row(children: [
                  Press(
                    label: 'Order: $sorted',
                    onTap: () => sheet<void>(context, title: 'Order', (c) => acts([for (final o in const ['Last played', 'By name', 'Newest']) Act('sort', o, () => App.it.keep('sorted', o), note: o == sorted ? 'Now' : '')])),
                    child: SizedBox(height: finger, child: Row(spacing: 8, children: [Glyph('sort', size: 18, color: t.muted), Text(sorted, style: t.t2.copyWith(fontWeight: FontWeight.w600))])),
                  ),
                  const Spacer(),
                  Tap(grid ? 'library' : 'grid', grid ? 'As a list' : 'As a grid', () => App.it.keep('grid', !grid), size: 20, color: t.muted),
                ]),
              )),
              if (!ready && failed.isNotEmpty)
                one(Failed(failed, load))
              else if (!ready)
                one(const Waiting())
              else if (all.isEmpty)
                one(find.isNotEmpty
                    ? const Nothing('Nothing found', 'Nothing in your library has this name.', icon: 'search', small: true)
                    : Nothing('Your library starts here', 'Like a song, make a playlist, or bring one in by its link.', icon: 'library', small: true, action: 'Find a song', onTap: () => Navigator.of(context).push(page(const SearchScreen(opened: true)))))
              else if (grid)
                SliverLayoutBuilder(builder: (context, box) {
                  final n = (box.crossAxisExtent / 130).floor().clamp(3, 8), w = (box.crossAxisExtent - 32 - 12 * (n - 1)) / n;
                  return SliverPadding(
                    padding: const EdgeInsets.symmetric(horizontal: 16),
                    sliver: SliverGrid.builder(
                      gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(crossAxisCount: n, crossAxisSpacing: 12, mainAxisSpacing: 14, mainAxisExtent: w + 50 * MediaQuery.textScalerOf(context).scale(14) / 14),
                      itemCount: all.length,
                      itemBuilder: (_, k) {
                        final i = all[k];
                        return CardOf(i.name, i.note, Cover(i.art, size: w, radius: 18, round: i.kind == 'artist', icon: i.kind == 'artist' ? 'artist' : 'albums'), () => openIt(i), width: w, middle: i.kind == 'artist', onHold: () => menu(i));
                      },
                    ),
                  );
                })
              else
                SliverList.builder(itemCount: all.length, itemBuilder: (_, k) => k < 9 ? Arrive(k, child: row(all[k])) : row(all[k])),
            ],
          ],
        ),
        if (letters.isNotEmpty)
          Positioned(
            right: 0,
            top: MediaQuery.paddingOf(context).top + 130,
            bottom: dockRoom(context) + 10,
            child: _Letters(letters, (i) {
              if (letter != letters[i]) HapticFeedback.selectionClick();
              letter = letters[i];
              final each = rowHeight + 14 * t.density.clamp(.6, 1.6);
              final top = scroll.position.maxScrollExtent - (all.length * each + dockRoom(context) - scroll.position.viewportDimension);
              scroll.jumpTo(math.min(scroll.position.maxScrollExtent, math.max(0, top + (all.length - letters.length + i) * each)));
            }),
          ),
      ]),
    );
  }
}

/// The letters at the side: a finger on them goes there.
class _Letters extends StatelessWidget {
  const _Letters(this.of, this.go);
  final List<String> of;
  final void Function(int) go;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final list = <String>[];
    for (final l in of) {
      if (list.isEmpty || list.last != l) list.add(l);
    }
    return ExcludeSemantics(
      child: LayoutBuilder(builder: (_, box) {
        final step = math.max(1, (list.length * 14 / box.maxHeight).ceil());
        final some = [for (final (i, l) in list.indexed) if (i % step == 0) l];
        void at(double y) => go(of.indexOf(some[(y / box.maxHeight * some.length).floor().clamp(0, some.length - 1)]));
        return GestureDetector(
          behavior: HitTestBehavior.opaque,
          onVerticalDragUpdate: (d) => at(d.localPosition.dy),
          onTapDown: (d) => at(d.localPosition.dy),
          child: Container(width: 34, alignment: Alignment.centerRight, padding: const EdgeInsets.only(right: 5), child: SizedBox(width: 12, child: Column(mainAxisAlignment: MainAxisAlignment.spaceEvenly, children: [for (final l in some) Text(l, textScaler: TextScaler.noScaling, textAlign: TextAlign.center, style: t.h3.copyWith(fontSize: 10.5, height: 1.1))]))),
        );
      }),
    );
  }
}
