import 'dart:async';
import 'dart:math' as math;

import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'growing.dart';
import 'parts.dart';
import 'saving.dart';
import 'songs.dart';
import 'tone.dart';

/// Something that is opened: an album, an artist, a playlist, a mix, or a service's page.
class Place extends StatefulWidget {
  const Place._(this.kind, this.name, {this.id = '', this.songs, this.why = '', this.note = '', this.round = false, super.key});
  factory Place.group(String kind, String name) => Place._(kind.toLowerCase(), name, id: name, round: kind == 'Artist');
  factory Place.playlist(int id, String name) => Place._('playlist', name, id: '$id', key: ValueKey('playlist $id'));
  factory Place.remote(String id, String name, {bool round = false}) => Place._('remote', name, id: id, round: round);

  /// The service's own page of it, or what the library has when there is none.
  factory Place.artist(String name) => Place._('find artist', name, id: name, round: true);

  /// Somebody a song is by: their page at the service, unless there is no way to it.
  factory Place.by(Credit a) => a.id.isEmpty || App.it.settings['offline'] == true ? Place.artist(a.name) : Place.remote(a.id, a.name, round: true);
  factory Place.album(String name, String artist) => Place._('find album', name, id: '$artist $name', note: artist);
  factory Place.liked() => const Place._('liked', 'Liked Songs');
  factory Place.history() => const Place._('history', 'What you played');
  factory Place.local() => const Place._('local', 'On this phone');
  factory Place.mix(Map m) => Place._('mix', '${m['title']}', id: '${m['key']}', songs: tracksOf(m['tracks']), why: '${m['why']}', note: (m['fresh'] as num? ?? 0) > 0 ? '${m['fresh']} new to you' : '');
  final String kind, name, id, why, note;
  final bool round;

  /// What a mix of the day is made of: it is here already.
  final List<Track>? songs;

  /// What was found under a kind and a key, as Home names things.
  static Widget of(String kind, String key, String title) => switch (kind) {
        'liked' => Place.liked(),
        'playlist' => Place.playlist(int.tryParse(key) ?? 0, title),
        'remote' => Place.remote(key, title),
        'local' => Place.local(),
        _ => Place.group(kind == 'artist' ? 'Artist' : 'Album', key),
      };

  @override
  State<Place> createState() => _PlaceState();
}

class _PlaceState extends State<Place> {
  List<Track>? tracks;
  List<Map> shelves = const [];
  String name = '', sub = '', detail = '', art = '', error = '', artist = '';
  bool isArtist = false, isAlbum = false, undo = false, finding = false;
  /// An artist the listener follows; null until it is known.
  bool? following;
  int version = -1;
  Set<int>? chosen;
  bool hid = false;
  List<Track>? ideas;
  bool asking = false;
  /// A few words about the artist and their work, once they come; null until asked.
  Map? about;
  bool aboutMore = false;

  /// An artist's songs at the service: five of them at first, and the rest as it is asked for.
  /// What is read of it is in [tracks].
  Growing<Track>? popular;
  final popularHead = GlobalKey();
  static const _few = 5, _more = 50;
  final words = TextEditingController();

  bool get mine => widget.kind == 'playlist';
  bool get mix => widget.kind == 'mix';
  bool get remote => widget.kind == 'remote';
  int get list => int.parse(widget.id);

  @override
  void initState() {
    super.initState();
    name = widget.name;
    isArtist = widget.round;
    isAlbum = widget.kind.endsWith('album');
    load();
    App.it.addListener(refresh);
  }

  @override
  void dispose() {
    App.it.removeListener(refresh);
    words.dispose();
    if (hid) scheduleMicrotask(() => App.it.hidden.value = false);
    super.dispose();
  }

  void refresh() {
    if (widget.kind != 'remote' && !widget.kind.startsWith('find') && !mix && version != App.it.libraryVersion) load();
  }

  /// Which reading is the last: one that answers after a later one is let go.
  int reading = 0;

  /// [again] is said when the listener asks once more after it failed.
  Future<void> load({bool again = false}) async {
    version = App.it.libraryVersion;
    final turn = ++reading;
    if (error.isNotEmpty) setState(() => error = '');
    try {
      final got = await switch (widget.kind) {
        'mix' => Future.value({'tracks': widget.songs}),
        'liked' => App.it.ask('songs_of', {'kind': 'liked'}),
        'local' => App.it.ask('songs_of', {'kind': 'local'}),
        'history' => App.it.ask('history'),
        'playlist' => App.it.ask('playlist_page', {'id': list}),
        'remote' => App.it.ask('page', {'id': widget.id}),
        'find artist' || 'find album' => find(again),
        _ => App.it.ask('songs_of', {'kind': widget.kind, 'key': widget.id}),
      };
      if (!mounted || turn != reading) return;
      setState(() {
        tracks = tracksOf(got is Map ? got['tracks'] : got);
        if (got is Map && got['shelves'] != null) {
          if ('${got['title']}'.isNotEmpty) name = '${got['title']}';
          sub = '${got['subtitle'] ?? ''}';
          detail = '${got['detail'] ?? ''}';
          // What the service does not play here is left out, and its own count is not right then.
          final gone = (got['gone'] as num? ?? 0).toInt();
          if (gone > 0) detail = '${tracks!.isEmpty ? 'None' : plural(tracks!.length, 'song')}, $gone not available here';
          art = '${got['thumbnail'] ?? ''}';
          shelves = mapsOf(got['shelves']);
          isArtist = got['kind'] == 'Artist';
          popular = null;
          if (isArtist) {
            shelves = inOrder(shelves);
            popular = Growing(tracks!, got['rest'] as Map?, of: (part) => tracksOf(part['tracks']), shown: _few);
            tracks = popular!.all;
          }
          if (got['following'] is bool) following = got['following'] as bool;
          isAlbum = got['kind'] == 'Album' || got['kind'] == 'Single';
        }
        if (mine && got is Map) {
          name = '${got['name']}';
          art = '${got['picture'] ?? ''}';
          undo = got['undo'] == true;
        }
        if (art.isEmpty) art = firstArt(tracks!);
        artist = isAlbum && tracks!.isNotEmpty ? tracks!.first.artist : '';
      });
      if (mine && ideas == null) unawaited(suggest());
      // An artist of the phone's own, known by name.
      if (isArtist && following == null) {
        final f = await App.it.ask('following', {'id': widget.kind == 'remote' ? widget.id : '', 'name': name});
        if (mounted && f is bool) setState(() => following = f);
      }
      if (isArtist) unawaited(askAbout());
    } catch (e) {
      if (mounted && turn == reading) setState(() => error = '$e');
    }
  }

  /// Asks for a few words about the artist and their work, and shows them when they come.
  /// Filled in after the page, never blocking it; nothing is shown when nothing was found.
  Future<void> askAbout() async {
    if (name.isEmpty) return;
    // The titles the page shows, so two artists of one name are not mixed up.
    final known = <String>{};
    for (final s in (tracks ?? const <Track>[]).take(60)) {
      if (s.title.isNotEmpty) known.add(s.title);
      if (s.album.isNotEmpty) known.add(s.album);
    }
    for (final sh in shelves) {
      for (final c in (sh['cards'] as List? ?? const [])) {
        final title = '${(c as Map)['title'] ?? ''}';
        if (title.isNotEmpty) known.add(title);
      }
    }
    var service = widget.kind == 'remote' ? widget.id : '';
    if (service.isEmpty) {
      for (final s in tracks ?? const <Track>[]) {
        if (s.artistPage.startsWith('UC') || s.artistPage.startsWith('tidal:artist:')) {
          service = s.artistPage;
          break;
        }
      }
    }
    final got = await App.it.ask('artist_about', {'name': name, 'service': service, 'known': known.take(80).toList(), 'language': '', 'tidal': tidal});
    if (mounted && got is Map && got['shown'] == true) setState(() => about = got);
  }

  /// Fifty more of the artist's songs.
  void morePopular() {
    final of = popular!;
    // A page that was read anew meanwhile has a list of its own.
    of.grow(_more, restOf, () => mounted && identical(of, popular) ? setState(() {}) : null);
  }

  /// The first five again, and back to where they stand.
  void lessPopular() {
    setState(() => popular!.less(_few));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final head = popularHead.currentContext;
      if (head != null && head.mounted) Scrollable.ensureVisible(head, alignment: .12, duration: head.tone.moves ? const Duration(milliseconds: 360) : Duration.zero, curve: Tone.ease);
    });
  }

  Future<dynamic> find(bool again) async {
    final kind = widget.kind == 'find artist' ? 'Artists' : 'Albums', name = widget.name.toLowerCase();
    Future<dynamic> own() => App.it.ask('songs_of', {'kind': kind == 'Artists' ? 'artist' : 'album', 'key': widget.name});
    if (App.it.settings['offline'] == true) return own();
    try {
      final got = await App.it.ask('search', {'query': widget.id, 'source': 'YouTube Music', 'chip': kind, if (again) 'again': true});
      final cards = mapsOf(got['cards']);
      if (cards.isEmpty) return await own();
      return await App.it.ask('page', {'id': cards.firstWhere((c) => '${c['title']}'.toLowerCase() == name, orElse: () => cards.first)['id']});
    } catch (_) {
      // What the library has is an answer. Where it has nothing, why the service gave none is.
      final here = await own();
      if (here is! List || here.isEmpty) rethrow;
      return here;
    }
  }

  Future<void> suggest() async {
    if (asking) return;
    setState(() => asking = true);
    try {
      final got = tracksOf(await App.it.ask('playlist_ideas', {'id': list}));
      if (mounted) setState(() => ideas = got);
    } catch (_) {}
    if (mounted) setState(() => asking = false);
  }

  (String, String, String, String)? get from => switch (widget.kind) {
        'history' => null,
        'find artist' || 'find album' => shelves.isEmpty ? (widget.kind.substring(5), widget.name, name, art) : null,
        _ => (widget.kind, widget.id, name, art),
      };
  Future<void> play(List<Track> songs, [int at = 0]) => App.it.play(songs, at, from);

  Future<void> shuffle(List<Track> songs) async {
    await App.it.play(songs.toList()..shuffle(), 0, from);
  }

  // ---- what can be done with a playlist of one's own

  Future<void> doing(String what, Map<String, dynamic> more, String said) async {
    if (await App.it.act(what, {'id': list, ...more}) == null) return;
    App.it.changed();
    App.it.say(said, 'Undo', () => undoList(list));
  }

  Future<void> rename() async {
    final to = await askName(context, 'Name', name);
    if (to != null && to != name) await doing('playlist_rename', {'name': to}, 'Renamed');
  }

  Future<void> picture() async {
    final picked = await FilePicker.platform.pickFiles(type: FileType.image);
    final path = picked?.files.single.path;
    if (path == null) return;
    if (await App.it.act('playlist_picture', {'id': list, 'file': path}) == null) return;
    await _readPhone();
  }

  Future<void> _readPhone() async {
    final p = await App.it.act('phone');
    if (p is Map) App.it.phone = p.cast<String, dynamic>();
    App.it.changed();
  }

  Future<void> order() => sheet<void>(context, title: 'Put in order by', (c) => acts([
        for (final by in const ['Title', 'Artist', 'Album', 'Length', 'Turned round', 'Shuffled']) Act('sort', by, () => doing('playlist_sort', {'by': by}, 'Put in order')),
      ]));

  /// A page of the listener's TIDAL: played, never kept.
  bool get tidal => widget.id.startsWith('tidal:');

  /// Whoever made the record: its songs know them.
  List<Credit> get makers => tracks?.firstOrNull?.credits ?? const [];

  /// The page on TIDAL itself, for a record, a playlist or an artist of TIDAL's.
  String get onTidal {
    final p = widget.id.split(':');
    return p.length == 3 && const ['album', 'playlist', 'artist'].contains(p[1]) ? 'https://tidal.com/browse/${p[1]}/${p[2]}' : '';
  }

  Future<void> menu() => sheet<void>(context, title: name, (c) {
        final songs = tracks ?? const <Track>[];
        return acts([
          if (songs.isNotEmpty) ...[
            Act('next', 'Play next', () => queueNext(songs)),
            Act('queue', 'Add to the queue', () => queueLast(songs)),
            if (!tidal) ...[
              Act('new-playlist', 'Add to a playlist', () => addSheet(context, songs)),
              Act('download', 'Download', () => saveMany(context, songs)),
            ],
          ],
          if (!mine && !mix && !tidal && from != null) ...[
            Act('pin', pinned ? 'Unpin from Your Library' : 'Pin to Your Library', pin),
          ],
          if (isAlbum) for (final a in makers) Act('artist', 'Go to ${a.name}', () => App.it.open(Place.by(a))),
          if (isArtist && songs.isNotEmpty) Act('radio', 'Start radio', () => startRadio(songs.first)),
          if (onTidal.isNotEmpty) Act('tidal', 'Open in TIDAL', () => App.it.browse(onTidal)),
          if (mine) ...[
            Act('pin', pinned ? 'Unpin' : 'Pin to the top', pin),
            Act('rename', 'Rename', rename),
            Act('image', 'Choose a picture', picture),
            if ((App.it.phone['pictures'] as Map? ?? const {})[widget.id] != null)
              Act('reset', 'Remove the picture', () async {
                await App.it.act('playlist_picture', {'id': list, 'file': ''});
                await _readPhone();
              }),
            Act('share', 'Share as a list', () async {
              final text = await App.it.act('playlist_text', {'id': list});
              if (text is String) await App.it.share(text);
            }),
            if (undo) Act('undo', 'Undo', () => undoList(list)),
            Act('trash', 'Delete playlist', () async {
              final id = list;
              if (await App.it.act('playlist_delete', {'id': id}) == null) return;
              if (mounted) Navigator.pop(context);
              App.it.changed();
              App.it.say('$name is deleted', 'Undo', () => undoList(id));
            }, danger: true),
          ],
          if (mix) ...[
            Act('pin', 'Save as a playlist', save),
            Act('thumbs-down', 'Not for me', drop),
          ],
        ]);
      });

  String get pinKey => '${from?.$1}:${from?.$2}';
  bool get pinned => (App.it.phone['pinned'] as List? ?? const []).contains(pinKey);
  Future<void> pin() async {
    final all = [...(App.it.phone['pinned'] as List? ?? const [])];
    pinned ? all.remove(pinKey) : all.add(pinKey);
    await App.it.keep('pinned', all);
    App.it.changed();
  }

  Future<void> save() async {
    final id = await App.it.act('playlist_save', {'name': name, 'tracks': tracks});
    if (id is! int) return;
    App.it.changed();
    App.it.say('Saved to Your Library', 'Open', () => App.it.open(Place.playlist(id, name)));
  }

  Future<void> drop() async {
    if (await App.it.act('mix_drop', {'key': widget.id}) == null) return;
    App.it.changed();
    App.it.say('It is gone, and there will be fewer like it');
    if (mounted) Navigator.pop(context);
  }

  // ---- several at once

  void choose(int i) => setState(() {
        final c = chosen ??= {};
        c.contains(i) ? c.remove(i) : c.add(i);
        if (c.isEmpty) chosen = null;
      });

  List<Track> get picked => [for (final i in chosen!.toList()..sort()) tracks![i]];

  Widget _bar(Tone t) {
    Widget act(String icon, String label, VoidCallback tap, {bool danger = false}) => Expanded(
          child: Press(
            label: label,
            onTap: () {
              tap();
              setState(() => chosen = null);
            },
            child: Column(mainAxisAlignment: MainAxisAlignment.center, spacing: 5, children: [
              Glyph(icon, size: 23, color: danger ? t.danger : t.text),
              Text(label, maxLines: 1, textScaler: TextScaler.noScaling, style: t.h3.copyWith(color: danger ? t.danger : t.text, fontSize: 12)),
            ]),
          ),
        );
    return Container(
      height: 78,
      margin: EdgeInsets.fromLTRB(10, 0, 10, math.max(MediaQuery.viewPaddingOf(context).bottom, 14)),
      padding: const EdgeInsets.symmetric(horizontal: 8),
      decoration: BoxDecoration(gradient: t.barFill, borderRadius: t.r(32), border: Border.all(color: t.edge), boxShadow: t.shadow()),
      child: Row(children: [
        act('queue', 'Queue', () => queueLast(picked)),
        // A TIDAL page is played, and never copied into a playlist or downloaded.
        if (!tidal) ...[
          act('new-playlist', 'Playlist', () => addSheet(context, picked)),
          act('download', 'Download', () => saveMany(context, picked)),
        ],
        act('like', 'Like', () async {
          final songs = picked.where((s) => !s.liked).toList();
          for (final s in songs) {
            await App.it.act('like', {'track': s});
          }
          App.it.changed();
          App.it.say('${plural(songs.length, 'song')} liked');
        }),
        if (mine)
          act('trash', 'Remove', () {
            final n = chosen!.length;
            doing('playlist_drop', {'places': chosen!.toList()}, n == 1 ? 'Removed' : '${plural(n, 'song')} removed');
          }, danger: true),
      ]),
    );
  }

  /// Follow this artist, or stop: their new songs come first on Home and some are in every mix.
  Future<void> follow() async {
    HapticFeedback.selectionClick();
    final on = await App.it.act('follow', {'id': widget.kind == 'remote' ? widget.id : '', 'name': name, 'thumbnail': art, 'on': following != true});
    if (on is! bool || !mounted) return;
    setState(() => following = on);
    App.it.say(on ? 'Following $name' : 'No longer following $name');
  }

  // ---- the heads

  /// On TIDAL's pages, under the buttons: a TIDAL service, not a local copy.
  Widget _buttons(Tone t, List<Track> songs) => !tidal
      ? _row(t, songs)
      : Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
          _row(t, songs),
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 0, 20, 10),
            child: Row(children: [
              Glyph('tidal', size: 14, color: tidalInk(t)),
              const SizedBox(width: 8),
              Expanded(child: Text('${App.it.phone['tidal_about'] ?? ''}', style: t.t2.copyWith(fontSize: 12))),
            ]),
          ),
        ]);

  Widget _row(Tone t, List<Track> songs) {
    final media = MediaQuery.of(context), word = mix ? 'Save' : isArtist ? (following == true ? 'Following' : 'Follow') : '';
    // On a small phone, or with large words, the last of them are only under More, where all of
    // them are: what plays keeps its place.
    var room = media.size.width - (wide(context) ? 90 : 0) - 26 - 116 - (word.isEmpty ? 0 : 63 + 8.4 * word.length * media.textScaler.scale(14) / 14);
    bool fits() => (room -= finger) >= 0;
    return Padding(
        padding: const EdgeInsets.fromLTRB(10, 14, 16, 8),
        child: Row(children: [
          if (mix) Padding(padding: const EdgeInsets.only(left: 6, right: 4), child: Choice(word, icon: 'pin', onTap: save, height: 42)),
          if (!tidal && widget.kind != 'history' && fits()) Tap('download', 'Download', songs.isEmpty ? null : () => saveMany(context, songs)),
          if (mix && fits()) Tap('thumbs-down', 'Not for me', drop),
          if (mine) ...[Tap('sort', 'Order', songs.length < 2 ? null : order), Tap('search', 'Search in it', songs.length < 2 ? null : () => setState(() => finding = true))],
          if (isArtist) Padding(padding: const EdgeInsets.only(left: 6, right: 4), child: Choice(word, icon: following == true ? 'check' : 'add', on: following == true, onTap: follow, height: 42)),
          if (isArtist && songs.isNotEmpty && fits()) Tap('radio', 'Start radio', () => startRadio(songs.first)),
          if (!mine && !mix && !tidal && fits()) Tap('new-playlist', 'Add to a playlist', songs.isEmpty ? null : () => addSheet(context, songs)),
          const Spacer(),
          Tap('shuffle', 'Play shuffled', songs.isEmpty ? null : () => shuffle(songs), size: 24, color: t.lit),
          const SizedBox(width: 6),
          ValueListenableBuilder(
            valueListenable: current,
            builder: (_, now, _) {
              final here = now.$2 && songs.any((s) => s.id == now.$1);
              return Go(here ? 'pause' : 'play-solid', here ? 'Pause' : 'Play', songs.isEmpty ? null : () => here || (songs.any((s) => s.id == now.$1) && now.$1.isNotEmpty && App.it.playing.position > 1) ? App.it.act('toggle') : play(songs), box: 62, size: 28);
            },
          ),
        ]),
      );
  }

  /// How high a picture that fills the head is: on a phone turned on its side its name and the
  /// buttons under it are still seen.
  double _tall(double want, double most) => math.min(math.min(want, most), math.max(MediaQuery.sizeOf(context).height * .7, 220));

  Widget _mixHead(Tone t, double w, List<Track> songs) {
    final covers = MixArt.of(songs), h = _tall(w * 1.06, 430);
    String at(int i) => i < covers.length ? covers[i] : '';
    Widget moon(int i, double size, double edge) => Container(decoration: BoxDecoration(shape: BoxShape.circle, border: edge == 0 ? null : Border.all(color: t.box, width: edge, strokeAlign: BorderSide.strokeAlignOutside)), child: Cover(at(i), size: size, round: true, icon: 'moon'));
    return SizedBox(
      height: h,
      child: Stack(clipBehavior: Clip.hardEdge, children: [
        Positioned.fill(child: ColoredBox(color: t.box)),
        Positioned(right: -w * .235, top: h * .175, child: moon(0, w * .81, 0)),
        Positioned(left: w * .056, top: -h * .11, child: moon(1, w * .55, 7)),
        Positioned(left: -w * .08, top: h * .47, child: moon(2, w * .33, 6)),
        // A little further than the picture, or a hair of it is seen along the edge.
        Positioned.fill(top: h * .28, bottom: -1, child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.page.withValues(alpha: 0), t.page.withValues(alpha: .84), t.page], stops: const [0, .64, .99])))),
        Positioned(
          left: 18,
          right: 18,
          bottom: 0,
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            FittedBox(fit: BoxFit.scaleDown, alignment: Alignment.centerLeft, child: Semantics(header: true, child: Text(name, maxLines: 1, textScaler: TextScaler.noScaling, style: t.big(name.length > 12 ? 52 : 76).copyWith(color: t.lit)))),
            const SizedBox(height: 4),
            if (widget.why.isNotEmpty) Text(widget.why, style: t.body.copyWith(fontWeight: FontWeight.w500)),
            Text([plural(songs.length, 'song'), long(songs.fold(0.0, (a, s) => a + s.seconds)), widget.note].where((s) => s.isNotEmpty).join(', '), style: t.t2),
          ]),
        ),
      ]),
    );
  }

  /// A few calm words about the artist and their work year by year. From MusicBrainz (the
  /// facts, CC0) and Wikipedia (the words, CC BY-SA 4.0), each named with a link, as their
  /// licences ask. On a TIDAL page a mark stands beside the text, over no picture.
  Widget _aboutSection(Tone t) {
    final a = about!;
    final facts = '${a['facts'] ?? ''}', members = '${a['members'] ?? ''}';
    final text = '${a['text'] ?? ''}', brief = '${a['brief'] ?? ''}';
    final article = '${a['article'] ?? ''}', licence = '${a['licence'] ?? ''}', licenceName = '${a['licenceName'] ?? ''}', source = '${a['source'] ?? ''}';
    final isTidal = a['tidal'] == true;
    final works = (a['works'] as List? ?? const []).cast<Map>();
    final body = (aboutMore || brief.isEmpty) ? text : brief;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 28, 16, 12),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Semantics(header: true, child: Text('About', style: t.h2)),
        if (facts.isNotEmpty) Padding(padding: const EdgeInsets.only(top: 10), child: Text(facts, style: t.t1)),
        if (members.isNotEmpty) Padding(padding: const EdgeInsets.only(top: 4), child: Text('With $members', style: t.t2)),
        if (text.isNotEmpty) Padding(padding: const EdgeInsets.only(top: 10), child: Text(body, style: t.body.copyWith(color: t.muted))),
        if (text.isNotEmpty && brief.isNotEmpty)
          Padding(
            padding: EdgeInsets.zero,
            child: Press(onTap: () => setState(() => aboutMore = !aboutMore), child: Container(constraints: const BoxConstraints(minHeight: finger, minWidth: finger), alignment: Alignment.centerLeft, child: Text(aboutMore ? 'Less' : 'More', style: t.t1.copyWith(color: t.lit)))),
          ),
        Padding(
          padding: EdgeInsets.zero,
          child: Wrap(spacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: [
            if (isTidal) const TidalMark(size: 13),
            if (article.isNotEmpty) _aboutLink(t, 'From Wikipedia', article),
            if (article.isNotEmpty && licence.isNotEmpty) Text('·', style: t.t2),
            if (licence.isNotEmpty) _aboutLink(t, licenceName, licence),
            if ((article.isNotEmpty || licence.isNotEmpty) && source.isNotEmpty) Text('·', style: t.t2),
            if (source.isNotEmpty) _aboutLink(t, 'Facts from MusicBrainz', source),
          ]),
        ),
        if (works.isNotEmpty) ...[
          const SizedBox(height: 22),
          Semantics(header: true, child: Text('Releases', style: t.h2)),
          const SizedBox(height: 12),
          SizedBox(
            height: 94 * math.max(1, MediaQuery.textScalerOf(context).scale(13) / 13),
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: EdgeInsets.zero,
              itemCount: works.length,
              separatorBuilder: (_, _) => const SizedBox(width: 10),
              itemBuilder: (_, i) => _aboutWork(t, works[i]),
            ),
          ),
        ],
      ]),
    );
  }

  Widget _aboutLink(Tone t, String label, String url) =>
      Press(onTap: () => App.it.browse(url), child: ConstrainedBox(constraints: const BoxConstraints(minHeight: finger, minWidth: finger), child: Center(widthFactor: 1, heightFactor: 1, child: Text(label, style: t.t2.copyWith(color: t.lit, fontWeight: FontWeight.w600)))));

  /// One release of the line of time: the year over it when it begins a year, its name and
  /// what it is under. An album stands out; pressing it opens the record as the page's do.
  Widget _aboutWork(Tone t, Map w) {
    final album = w['album'] == true;
    final title = '${w['title'] ?? ''}', form = '${w['form'] ?? ''}';
    final yearStart = w['yearStart'] == true;
    return SizedBox(
      width: 134,
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        SizedBox(height: 16 * math.max(1, MediaQuery.textScalerOf(context).scale(13) / 13), child: yearStart ? Text('${w['year']}', style: t.h3.copyWith(color: t.muted, fontWeight: FontWeight.w700)) : null),
        const SizedBox(height: 4),
        Expanded(
          child: Press(
            onTap: () => App.it.open(Place.album(title, name)),
            child: Container(
              width: 134,
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(color: album ? t.box : t.tile, borderRadius: t.r(12)),
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, mainAxisAlignment: MainAxisAlignment.center, children: [
                Text(title, maxLines: 2, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(color: album ? t.onBox : t.text, fontSize: 13)),
                const SizedBox(height: 2),
                Text(form, style: t.t2.copyWith(color: album ? t.onBox.withValues(alpha: .82) : t.muted, fontSize: 11)),
              ]),
            ),
          ),
        ),
      ]),
    );
  }

  Widget _artistHead(Tone t, double w) {
    final h = _tall(w * 1.02, 420);
    final px = (w * MediaQuery.devicePixelRatioOf(context)).round();
    final image = coverOf(large(art), math.min(px, 1200));
    return SizedBox(
      height: h,
      child: Stack(children: [
        Positioned.fill(child: image == null ? ColoredBox(color: t.box, child: Center(child: Glyph('artist', size: 120, color: t.onBox))) : Image(image: image, fit: BoxFit.cover, alignment: const Alignment(0, -.35), gaplessPlayback: true, excludeFromSemantics: true, errorBuilder: (_, _, _) => ColoredBox(color: t.box))),
        Positioned.fill(bottom: -1, child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.page.withValues(alpha: .4), t.page.withValues(alpha: 0), t.page.withValues(alpha: 0), t.page.withValues(alpha: .86), t.page], stops: const [0, .24, .44, .86, .99])))),
        Positioned(
          left: 18,
          right: 18,
          bottom: 0,
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            FittedBox(fit: BoxFit.scaleDown, alignment: Alignment.centerLeft, child: Semantics(header: true, child: Text(name, maxLines: 1, textScaler: TextScaler.noScaling, style: t.big(name.length > 14 ? 46 : 62)))),
            const SizedBox(height: 4),
            Text([detail, sub].firstWhere((s) => s.isNotEmpty, orElse: () => tracks == null ? '' : plural(tracks!.length, 'song')), maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2),
          ]),
        ),
      ]),
    );
  }

  Widget _albumHead(Tone t, double w, List<Track> songs) {
    final s = math.min(math.min(w * .6, 250.0), MediaQuery.sizeOf(context).height * .44);
    return Column(children: [
      SizedBox(
        height: s + 8,
        width: s * 1.42,
        child: ValueListenableBuilder(
          valueListenable: current,
          builder: (_, now, _) {
            final on = now.$2 && songs.any((x) => x.id == now.$1);
            return Stack(clipBehavior: Clip.none, children: [
              Positioned(left: s * .1, top: s * .05, width: s, height: s, child: Halo(art, size: s, strength: .5)),
              AnimatedPositioned(duration: t.calm, curve: Tone.ease, left: on ? s * .5 : s * .4, top: s * .05, child: Disc(art, size: s * .9, turning: on)),
              DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(24), boxShadow: t.shadow()), child: Cover(art, size: s, radius: 24, icon: 'albums')),
            ]);
          },
        ),
      ),
      _title(t, songs),
    ]);
  }

  Widget _title(Tone t, List<Track> songs) {
    final long_ = long(songs.fold(0.0, (a, s) => a + s.seconds));
    // Nothing is counted before it has been read.
    final words = tracks == null ? [if (widget.kind == 'playlist') 'Your playlist', if (!isAlbum) sub, detail].where((s) => s.isNotEmpty).join(', ') : switch (widget.kind) {
      'playlist' => 'Your playlist, ${plural(songs.length, 'song')}, $long_',
      'liked' || 'local' || 'history' => '${plural(songs.length, 'song')}, $long_',
      _ when isAlbum => [detail.isEmpty ? plural(songs.length, 'song') : detail, if (detail.isEmpty) long_].join(', '),
      _ => [sub, detail.isEmpty ? plural(songs.length, 'song') : detail].where((s) => s.isNotEmpty).join(', '),
    };
    // The name is pressed to change it: the room around it is part of it, up to a finger's height.
    final size = name.length > 22 ? 27.0 : 35.0, room = finger - 4 - (size * 1.1).floor();
    return Padding(
      padding: EdgeInsets.fromLTRB(18, 18 - room, 18, 0),
      child: Column(children: [
        Press(
          onTap: mine ? rename : null,
          small: .98,
          child: Padding(
            padding: EdgeInsets.only(top: room, bottom: 4),
            child: Semantics(header: true, child: Text(name, textAlign: TextAlign.center, maxLines: 3, overflow: TextOverflow.ellipsis, style: t.big(size))),
          ),
        ),
        if (isAlbum && artist.isNotEmpty)
          // The artist's line alone is too low for a finger: what is under it leads there too.
          Press(
            onTap: () => openArtist(context, tracks!.first),
            child: Container(
              constraints: const BoxConstraints(minHeight: finger, minWidth: 120),
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 2),
              child: Column(children: [Text(artist, textAlign: TextAlign.center, style: t.t1), Text(words, textAlign: TextAlign.center, style: t.t2)]),
            ),
          )
        else
          Text(words, textAlign: TextAlign.center, style: t.t2),
      ]),
    );
  }

  Widget _fanHead(Tone t, double w, List<Track> songs) {
    final s = math.min(math.min(w * .48, 200.0), MediaQuery.sizeOf(context).height * .44);
    final covers = MixArt.of(songs);
    final own = art.isNotEmpty ? art : (covers.isEmpty ? '' : covers.first);
    final sides = covers.where((c) => c != own).toList();
    Widget side(int i, double turn, double dx) => i >= sides.length ? const SizedBox() : Transform.translate(offset: Offset(dx, s * .06), child: Transform.rotate(angle: turn, child: Cover(sides[i], size: s * .75, radius: 22)));
    return Column(children: [
      SizedBox(
        height: s + 14,
        width: w,
        child: Stack(alignment: Alignment.center, clipBehavior: Clip.none, children: [
          SizedBox.square(dimension: s, child: Halo(own, size: s * 1.05, strength: .55)),
          side(1, -.22, -s * .52),
          side(0, .22, s * .52),
          if (widget.kind == 'liked')
            DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(30), boxShadow: t.shadow()), child: LikedArt(s, radius: 30))
          else
            Press(
              onTap: mine ? picture : null,
              label: mine ? 'Choose a picture' : null,
              child: DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(30), boxShadow: t.shadow()), child: Cover(own, size: s, radius: 30, icon: widget.kind == 'local' ? 'phone' : 'playlists')),
            ),
        ]),
      ),
      _title(t, songs),
    ]);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, w = MediaQuery.sizeOf(context).width - (wide(context) ? 90 : 0);
    final list = tracks;
    final find = words.text.trim().toLowerCase();
    final shown = list == null
        ? const <int>[]
        : popular != null && !finding
        ? [for (var i = 0; i < popular!.seen; i++) i]
        : [for (final (i, s) in list.indexed) if (!finding || find.isEmpty || '${s.title} ${s.artist} ${s.album}'.toLowerCase().contains(find)) i];
    final full = (isArtist && !widget.kind.startsWith('artist') || isArtist) || mix;
    final moving = mine && !finding && list != null && list.length > 1;
    Widget rowAt(int k) {
      final i = shown[k], s = list![i];
      return SongRow(
        s,
        key: ValueKey('$i ${s.id}'),
        number: isAlbum ? i + 1 : null,
        covers: !isAlbum,
        ticked: chosen?.contains(i),
        links: !(isArtist && s.credits.length < 2),
        // What is read of an artist's songs plays on, and not only what is shown of them.
        onTap: () => chosen != null ? choose(i) : popular != null && !finding ? play(list, i) : play([for (final j in shown) list[j]], k),
        onHold: () => choose(i),
        list: mine ? (this.list, i, load) : null,
        end: chosen != null && moving ? ReorderableDragStartListener(index: k, child: SizedBox(width: 48, height: 48, child: Center(child: Glyph('drag', size: 20, color: t.faint)))) : (isAlbum ? Row(children: [const SizedBox(width: 12), Text(clock(s.seconds), style: t.t2.merge(t.digits)), Tap('more', 'More', () => songMenu(context, s), size: 20, color: t.muted)]) : mix && chosen == null ? Tap('more', 'More', () => songMenu(context, s, mix: true), size: 20, color: t.muted) : null),
      );
    }

    final actions = [
      Tap('more', 'More', list == null ? null : menu, fill: full ? t.page.withValues(alpha: .6) : null, box: 44),
    ];
    final bar = Padding(
      padding: EdgeInsets.only(left: 8, right: 8, top: full ? MediaQuery.paddingOf(context).top + 4 : 0),
      child: Row(children: [
        Tap(chosen == null ? 'arrow-back' : 'close', chosen == null ? 'Back' : 'Done', () => chosen == null ? Navigator.maybePop(context) : setState(() => chosen = null), fill: full ? t.page.withValues(alpha: .6) : null, box: 44),
        if (chosen != null) Padding(padding: const EdgeInsets.only(left: 8), child: Text('${chosen!.length} chosen', style: t.h2)),
        const Spacer(),
        if (chosen != null)
          Choice('All', onTap: () => setState(() => chosen = {...shown}))
        else ...[
          if (mine && undo) Tap('undo', 'Undo', () => undoList(this.list), box: 44),
          ...actions,
        ],
      ]),
    );
    final body = Sheet(
      top: !full,
      sky: !full,
      skyHeight: 460,
      onRefresh: remote ? load : null,
      slivers: [
        if (!full) one(bar),
        if (finding)
          one(Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
            child: Field(words, auto: true, icon: 'search', hint: 'Search in ${widget.name}', onChanged: (_) => setState(() {}), end: Tap('close', 'Close the search', () {
              words.clear();
              setState(() => finding = false);
            }, size: 18)),
          ))
        else if (mix)
          one(_mixHead(t, w, list ?? const []))
        else if (isArtist)
          one(_artistHead(t, w))
        else if (isAlbum)
          one(Center(child: _albumHead(t, w, list ?? const [])))
        else
          one(_fanHead(t, w, list ?? const [])),
        if (!finding) one(_buttons(t, list ?? const [])),
        if (error.isNotEmpty)
          one(Failed(error, () => load(again: true)))
        else if (list == null)
          one(const Waiting())
        else if (list.isEmpty && shelves.isEmpty)
          one(switch (widget.kind) {
            'liked' => const Nothing('No liked songs yet', 'The heart of a song puts it here.', icon: 'like', small: true),
            'local' => const Nothing('Nothing found yet', 'Settings, Music on this phone, looks for your files.', icon: 'phone', small: true),
            'history' => const Nothing('Nothing played yet', 'What you play stands here, newest first.', icon: 'history', small: true),
            'playlist' => const Nothing('Nothing in here yet', 'Songs that would suit it are below, or add one from its menu.', icon: 'playlists', small: true),
            'find artist' => Nothing('No page was found', 'Neither YouTube Music nor your library knows $name.', icon: 'artist', small: true, action: 'Try again', onTap: () => load(again: true)),
            _ => Nothing('Nothing here', 'The service has no songs for this page.', icon: 'note', small: true, action: remote ? 'Try again' : null, onTap: () => load(again: true)),
          })
        else if (finding && shown.isEmpty)
          one(const Nothing('Nothing found', 'No song in here has these words.', icon: 'search', small: true))
        else if (moving && chosen != null)
          SliverReorderableList(
            itemCount: shown.length,
            itemBuilder: (_, k) => rowAt(k),
            proxyDecorator: (child, _, _) => Transform.rotate(angle: -.02, child: Container(decoration: BoxDecoration(color: t.raised, borderRadius: t.r(24), border: Border.all(color: t.accent, width: 1.5), boxShadow: t.shadow()), clipBehavior: Clip.antiAlias, child: Material(type: MaterialType.transparency, child: child))),
            onReorderStart: (_) => HapticFeedback.mediumImpact(),
            onReorderItem: (from, at) {
              // Counted as if the row were still where it was, as the player counts.
              final to = at > from ? at + 1 : at;
              // One of several that are chosen takes the others with it.
              final moved = chosen!.contains(from) ? (chosen!.toList()..sort()) : [from];
              setState(() {
                final kept = [for (final i in moved) list[i]];
                final before = [for (var i = 0; i < to; i++) if (!moved.contains(i)) list[i]], after = [for (var i = to; i < list.length; i++) if (!moved.contains(i)) list[i]];
                tracks = [...before, ...kept, ...after];
                chosen = null;
              });
              doing('playlist_move', {'from': moved, 'to': to}, 'Moved');
            },
          )
        else ...[
          if (popular != null && !finding && shown.isNotEmpty) one(Padding(key: popularHead, padding: const EdgeInsets.fromLTRB(16, 10, 16, 4), child: Semantics(header: true, child: Text('Popular', style: t.h2)))),
          SliverList.builder(itemCount: shown.length, itemBuilder: (_, k) => k < 10 ? Arrive(k, child: rowAt(k)) : rowAt(k)),
          if (popular case final Growing<Track> p when !finding && shown.isNotEmpty && chosen == null) one(Onward(p, morePopular, less: p.seen > _few ? lessPopular : null)),
        ],
        if (mine && !finding && chosen == null && (ideas?.isNotEmpty ?? asking)) ...[
          one(Padding(
            padding: const EdgeInsets.fromLTRB(16, 20, 6, 2),
            child: Row(children: [
              Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text('Would suit it', style: t.h2.copyWith(fontSize: 18)), Text(list?.isEmpty ?? true ? 'From its name and what you play' : 'From what is in here', style: t.t2)])),
              if (asking) const Padding(padding: EdgeInsets.all(12), child: Phases(size: 12, many: 3)) else Tap('reset', 'Others', suggest, size: 20, color: t.muted),
            ]),
          )),
          SliverList.builder(
            itemCount: ideas?.length ?? 0,
            itemBuilder: (_, i) => SongRow(
              ideas![i],
              swipe: false,
              onTap: () => App.it.play([ideas![i]]),
              end: Padding(
                padding: const EdgeInsets.only(right: 10),
                child: Tap('add', 'Add to $name', () async {
                  final s = ideas![i];
                  setState(() => ideas!.removeAt(i));
                  if (await App.it.act('playlist_add', {'id': this.list, 'track': s}) != null) App.it.changed();
                }, fill: t.tile, size: 20, box: 42),
              ),
            ),
          ),
        ],
        for (final s in shelves) ...[const SliverPadding(padding: EdgeInsets.only(top: 18)), one(serviceShelf(context, s))],
        if (isArtist && about != null && chosen == null && !finding) one(_aboutSection(t)),
      ],
    );
    // What can be done with the chosen songs stands where the dock was.
    if ((chosen != null) != hid) {
      hid = chosen != null;
      WidgetsBinding.instance.addPostFrameCallback((_) => App.it.hidden.value = hid);
    }
    return PopScope(
      canPop: chosen == null && !finding,
      onPopInvokedWithResult: (popped, _) {
        if (popped) return;
        words.clear();
        setState(() {
          chosen = null;
          finding = false;
        });
      },
      child: Material(
        color: t.page,
        child: Stack(children: [
          body,
          if (full) Positioned(left: 0, right: 0, top: 0, child: bar),
          if (chosen != null) Positioned(left: 0, right: 0, bottom: 0, child: _bar(t)),
        ]),
      ),
    );
  }
}

/// The shelves of an artist's page in the order they are looked for: records, singles, videos
/// and whatever else is their own, then lists they are in, and others like them.
List<Map> inOrder(List<Map> shelves) {
  int place(Map s) {
    final title = '${s['title']}'.toLowerCase(), cards = mapsOf(s['cards']);
    if (cards.isNotEmpty && cards.every((c) => c['kind'] == 'Artist')) return 6;
    if (title.startsWith('albums')) return 0;
    if (title.startsWith('singles')) return 1;
    if (title.contains('videos')) return 2;
    if (title.startsWith('playlists')) return 4;
    if (title.startsWith('featured')) return 5;
    return 3;
  }

  // Told apart by where they stood too, so that two of a kind keep their order.
  final all = [for (final (i, s) in shelves.indexed) (place(s), i, s)]..sort((a, b) => a.$1 != b.$1 ? a.$1 - b.$1 : a.$2 - b.$2);
  return [for (final (_, _, s) in all) s];
}

/// The service's picture, as large as a head needs it.
String large(String url) => url.replaceFirst(RegExp(r'=w\d+-h\d+'), '=w1000-h1000');
