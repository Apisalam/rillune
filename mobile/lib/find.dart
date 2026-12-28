import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'growing.dart';
import 'pages.dart';
import 'parts.dart';
import 'songs.dart';
import 'tone.dart';

/// The country the phone is set to, for charts.
String get country => WidgetsBinding.instance.platformDispatcher.locale.countryCode ?? '';

/// Which parts of a search are still on their way.
Set<String> waiting(Map? found) => {for (final w in found?['waiting'] as List? ?? const []) '$w'};

const _lists = ['tracks', 'cloud', 'mine', 'lists', 'albums', 'artists', 'playlists'];
bool _some(Map found) => found['best'] != null || _lists.any((k) => (found[k] as List? ?? const []).isNotEmpty);

/// What of an answer is true under another filter too, for as long as that one is looked for;
/// nothing where none of it is.
Map? carried(Map? found, String from, String to) {
  if (found == null || from == to) return found;
  const own = {'Songs': 'tracks', 'SoundCloud': 'cloud', 'Albums': 'albums', 'Artists': 'artists', 'Playlists': 'playlists'};
  final was = from == 'All' ? own[to] : own[from], stays = <String, dynamic>{};
  if (from == 'All' && was != null) {
    // Asked alone, SoundCloud's songs are the list.
    stays[was == 'cloud' ? 'tracks' : was] = found[was];
  } else if (to == 'All' && was != null) {
    stays[was] = found[was == 'cloud' ? 'tracks' : was];
  }
  return _some(stays) ? stays : null;
}

/// An answer that is still coming, with what was [kept] in the place of what is not there yet.
Map onto(Map? kept, Map got) => kept == null ? got : {...got, for (final k in _lists) if ((got[k] as List? ?? const []).isEmpty) k: kept[k], 'best': got['best'] ?? kept['best']};

class SearchScreen extends StatefulWidget {
  const SearchScreen({super.key, this.opened = false});

  /// Opened to write in, and to go back from.
  final bool opened;
  @override
  State<SearchScreen> createState() => _SearchState();
}

class _SearchState extends State<SearchScreen> {
  final field = TextEditingController(), focus = FocusNode();
  Timer? settle;
  String filter = _chosen(), error = '';

  /// The words that are looked for or were found, and under which filter.
  String asked = '', under = '';
  Map? found;
  Growing<Track>? songs;
  bool busy = false;
  late bool writing = widget.opened;
  int n = 0, services = App.it.services;

  /// Where Search looks as the listener chose it, and everywhere for a TIDAL signed out of.
  static String _chosen() {
    final f = filterOf('${App.it.phone['source'] ?? ''}');
    return f == 'TIDAL' && !App.it.tidalIn ? 'All' : f;
  }

  @override
  void initState() {
    super.initState();
    if (widget.opened) WidgetsBinding.instance.addPostFrameCallback((_) => focus.requestFocus());
    App.it.addListener(signed);
  }

  /// TIDAL is a filter of its own once the listener is signed in to it.
  bool get tidal => App.it.tidalIn;

  /// Signed in to TIDAL, or out of it, while Search was open: its chip comes or goes, and a
  /// search that looked only in TIDAL looks everywhere again.
  void signed() {
    if (!mounted || services == App.it.services) return;
    services = App.it.services;
    setState(() {});
    if (!tidal && filter == 'TIDAL') {
      filter = 'All';
      if (field.text.trim().isNotEmpty) look('All');
    }
  }

  @override
  void dispose() {
    App.it.removeListener(signed);
    settle?.cancel();
    if (busy) App.it.ask('find_turn').ignore();
    field.dispose();
    focus.dispose();
    super.dispose();
  }

  List<Map> get searched => mapsOf(App.it.phone['searched']);

  Future<void> remember(Map what) async {
    final key = '${what['kind']} ${what['id']}';
    await App.it.keep('searched', [what, ...searched.where((s) => '${s['kind']} ${s['id']}' != key)].take(12).toList());
  }

  /// What was looked for is let go, and can be had back.
  Future<void> forget() async {
    final had = searched;
    Future<void> to(List<Map> list) async {
      await App.it.keep('searched', list);
      if (mounted) setState(() {});
    }

    await to(const []);
    App.it.say('Cleared', 'Undo', () => to(had));
  }

  void typed(String text) {
    settle?.cancel();
    final words = text.trim();
    if (words.isEmpty) return clear();
    // A space at the end is no other search.
    if (words == asked) return setState(() {});
    // What was found is for other words now, and goes at once.
    n++;
    setState(() {
      asked = error = '';
      busy = true;
      _show(null);
    });
    settle = Timer(const Duration(milliseconds: 320), run);
  }

  /// The words were let go: nothing of them stays, and nobody is asked for them any longer.
  void clear() {
    settle?.cancel();
    n++;
    if (busy) App.it.ask('find_turn').ignore();
    setState(() {
      found = null;
      songs = null;
      busy = false;
      error = asked = '';
    });
  }

  /// Looks somewhere else for the same words.
  void look(String to) {
    filter = to;
    run();
  }

  /// Looks for what is written, unless that is under way or here already. [again] is said when
  /// the listener asks once more after a service failed.
  Future<void> run({bool again = false}) async {
    settle?.cancel();
    final query = field.text.trim(), where = filter;
    if (query.isEmpty) return clear();
    if (!again && query == asked && where == under && error.isEmpty && (busy || found != null)) return setState(() {});
    final mine = ++n;
    // The same words in another place keep what suits it; other words keep nothing, so that
    // what is read is never the answer to something else.
    final kept = query == asked ? carried(found, under, where) : null;
    setState(() {
      asked = query;
      under = where;
      busy = true;
      error = '';
      _show(kept);
    });
    bool over() => !mounted || mine != n;
    try {
      // The turn is taken past the line the searches stand in, and ends the one before.
      final turn = await App.it.ask('find_turn');
      if (over()) return;
      var got = await App.it.ask('find', {'query': query, 'filter': where, 'turn': ?turn, if (again) 'again': true}) as Map?;
      while (!over()) {
        final coming = waiting(got).isNotEmpty;
        setState(() {
          busy = coming;
          _show(coming ? onto(kept, got!) : got);
        });
        if (!coming) return;
        got = await App.it.ask('find_more', {'turn': got!['turn']}) as Map?;
      }
    } catch (e) {
      if (over()) return;
      setState(() {
        busy = false;
        // Another page of the app looked for something meanwhile.
        error = '$e' == 'Canceled' ? 'Another search took the place of this one.' : '$e';
        _show(null);
      });
    }
  }

  /// Puts an answer on the page. Its songs may go on, once all of it is there.
  void _show(Map? got) {
    found = got;
    songs = got == null ? null : Growing<Track>(tracksOf(got['tracks']), under == 'Songs' && !busy ? {'token': got['next']} : null, of: (part) => tracksOf(part['tracks']));
  }

  void moreSongs() {
    final of = songs!, turn = found?['turn'];
    of.grow(1, (rest) async {
      final got = await App.it.ask('find_page', {'turn': turn, 'next': rest['token']}) as Map;
      return {...got, 'more': {'token': got['next']}};
    }, () => mounted && identical(of, songs) ? setState(() {}) : null);
  }

  void leave() {
    focus.unfocus();
    if (widget.opened) return Navigator.pop(context);
    field.clear();
    clear();
    setState(() {
      writing = false;
      filter = _chosen();
    });
  }

  void openCardHere(Map c, [List<Track> songs = const []]) {
    focus.unfocus();
    if (c['track'] == null) remember({'kind': c['kind'], 'id': c['id'], 'title': c['title'], 'art': c['thumbnail']});
    openCard(context, c, songs);
  }

  void playHere(List<Track> list, int i) {
    focus.unfocus();
    final s = list[i];
    remember({'kind': 'Song', 'id': s.id, 'title': s.title, 'art': s.art, 'track': s});
    // The song alone: what suits it follows by itself.
    App.it.settings['autoplay'] == false ? App.it.play(list, i) : App.it.play([s]);
  }

  /// The mark of where Search looks, beside it: pressing it lifts Play from.
  Widget _mark(Tone t, double size) {
    final s = '${App.it.phone['source'] ?? ''}';
    final glyph = _services.where((x) => x.$1 == s).map((x) => x.$2).firstOrNull ?? 'globe';
    return Press(
      label: s.isEmpty ? 'Search looks everywhere. Press to choose.' : 'Search looks in $s. Press to change.',
      onTap: () => playFromSheet(context, tidal: tidal, chose: (n) => look(filterOf(n))),
      child: Container(
        width: size,
        height: size,
        decoration: BoxDecoration(color: s.isEmpty ? t.accent.withValues(alpha: .18) : t.accent, shape: BoxShape.circle),
        // TIDAL's mark is black or white only, as its design guidelines ask.
        child: Center(child: Glyph(glyph, size: size * .46, color: s == 'TIDAL' ? tidalInk(t) : s.isEmpty ? t.lit : t.onAccent)),
      ),
    );
  }

  // ---- before anything was written

  Widget _mood(Tone t, String name, double lit, double h, bool strong) => Press(
        onTap: () => Navigator.of(context).push(page(Around(name))),
        child: Container(
          height: h,
          decoration: BoxDecoration(color: strong ? t.box : t.tile, borderRadius: t.r(26)),
          clipBehavior: Clip.antiAlias,
          child: Stack(clipBehavior: Clip.hardEdge, children: [
            Positioned(right: h < 130 ? -30 : -8, bottom: h < 130 ? -28 : -4, child: Moon(h < 130 ? 108 : 140, lit)),
            Positioned(left: 16, top: 14, right: 12, child: Text(name, maxLines: 2, textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.2), style: t.h2.copyWith(fontSize: 19, color: strong ? t.onBox : t.text))),
          ]),
        ),
      );

  List<Widget> _idle(Tone t) => [
        one(const Padding(padding: EdgeInsets.only(bottom: 10), child: Head('Search', mark: true))),
        one(Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Press(
            label: 'Search',
            small: .985,
            onTap: () {
              setState(() => writing = true);
              WidgetsBinding.instance.addPostFrameCallback((_) => focus.requestFocus());
            },
            child: Container(
              height: 58,
              padding: const EdgeInsets.only(left: 20, right: 5),
              decoration: BoxDecoration(color: t.light ? t.panel : t.panel, borderRadius: BorderRadius.circular(29), border: Border.all(color: t.edge)),
              child: Row(spacing: 13, children: [Glyph('search', size: 23, color: t.lit), Expanded(child: Text('What do you want to play?', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.body.copyWith(fontSize: 16, color: t.muted))), _mark(t, 48)]),
            ),
          ),
        )),
        if (searched.isNotEmpty) ...[
          one(Padding(
            padding: const EdgeInsets.fromLTRB(16, 14, 6, 0),
            child: Row(children: [Expanded(child: Semantics(header: true, child: Text('Last looked for', style: t.h3))), Press(label: 'Clear what was last looked for', onTap: forget, child: Padding(padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 15), child: Text('Clear', style: t.h3.copyWith(color: t.muted))))]),
          )),
          one(SizedBox(
            height: 64 + 8 + 32 * MediaQuery.textScalerOf(context).scale(14) / 14,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              itemCount: searched.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (_, i) {
                final s = searched[i], track = (s['track'] as Map?)?.cast<String, dynamic>();
                return Press(
                  onTap: () => track != null ? App.it.play([track]) : Navigator.of(context).push(page(Place.remote('${s['id']}', '${s['title']}', round: s['kind'] == 'Artist'))),
                  child: SizedBox(
                    // As wide as its letters are large, so that no name breaks within a word.
                    width: (MediaQuery.textScalerOf(context).scale(14) / 14 * 70).clamp(70, 112),
                    child: Column(spacing: 7, children: [
                      Cover('${s['art']}', size: 62, radius: 18, round: s['kind'] == 'Artist', icon: s['kind'] == 'Artist' ? 'artist' : 'note'),
                      Text('${s['title']}', maxLines: 2, overflow: TextOverflow.ellipsis, textAlign: TextAlign.center, style: t.t2.copyWith(fontSize: 12, height: 1.25)),
                    ]),
                  ),
                );
              },
            ),
          )),
        ],
        one(Padding(padding: const EdgeInsets.fromLTRB(16, 16, 16, 10), child: Semantics(header: true, child: Text('Look around', style: t.h3)))),
        one(Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: LayoutBuilder(builder: (_, box) {
            final left = [_mood(t, 'Charts', .97, 168, true), _mood(t, 'Quiet', .2, 106, false), _mood(t, 'Focus', .5, 106, false), _mood(t, 'Party', .88, 168, true)];
            final right = [_mood(t, 'New this week', .07, 106, false), _mood(t, 'Late night', .72, 168, true), _mood(t, 'Morning', .34, 106, false), _mood(t, 'Work out', .6, 168, false)];
            final columns = box.maxWidth > 620 ? [left.sublist(0, 2), right.sublist(0, 2), left.sublist(2), right.sublist(2)] : [left, right];
            return Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [for (final c in columns) Expanded(child: Column(spacing: 10, children: c))]);
          }),
        )),
      ];

  // ---- what was found

  Widget _best(Tone t, Map best) {
    final card = best['card'] as Map?, track = (best['track'] as Map?)?.cast<String, dynamic>();
    final title = card != null ? '${card['title']}' : track!.title, art = card != null ? '${card['thumbnail']}' : track!.art;
    void play() => track != null ? playHere([track], 0) : openCardHere(card!);
    final spot = Spot();
    return Press(
      small: .985,
      onTap: () => track != null ? playHere([track], 0) : openCardHere(card!),
      onHold: track == null ? null : () => songMenu(context, track),
      also: track == null ? const {} : goTo(track),
      child: Reach(
        spot: spot,
        // Right under the names stand the buttons.
        below: 8,
        child: Container(
        margin: const EdgeInsets.symmetric(horizontal: 16),
        decoration: BoxDecoration(color: t.box, borderRadius: t.r(30)),
        clipBehavior: Clip.antiAlias,
        child: Stack(children: [
          Positioned(right: 0, top: -24, child: Cover(card != null ? large(art) : art, size: 224, radius: 0, icon: card != null ? 'artist' : 'note')),
          // Only over the picture, so that it comes out of the card softly on every width.
          Positioned(top: 0, bottom: 0, right: 0, width: 225, child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(colors: [t.box, t.box, t.box.withValues(alpha: 0)], stops: const [0, .24, .9])))),
          // The words settle the height: large ones need more of it.
          Container(
            constraints: const BoxConstraints(minHeight: 176),
            padding: const EdgeInsets.fromLTRB(20, 16, 130, 18),
            child: Column(mainAxisSize: MainAxisSize.min, mainAxisAlignment: MainAxisAlignment.spaceBetween, crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [
              Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Text('Best match', style: t.h3.copyWith(color: t.onBox.withValues(alpha: .86))),
              Text(title, maxLines: 2, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.big(title.length > 12 || title.split(' ').any((w) => w.length > 8) ? 25 : 37).copyWith(color: t.onBox)),
              if (track != null && track.credits.isNotEmpty) ByLine(track, spot: spot, style: t.t2.copyWith(color: t.onBox.withValues(alpha: .86)), lit: t.onBox) else Text(card != null ? '${card['kind']}' : '', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2.copyWith(color: t.onBox.withValues(alpha: .86))),
              ]),
              Row(spacing: 8, children: [
                Go(track != null ? 'play-solid' : 'forward', track != null ? 'Play' : 'Open', play, box: 46, size: 21, shadow: false),
                if (track != null) Choice('Radio', onTap: () => startRadio(track), height: 46),
              ]),
            ]),
          ),
        ]),
        ),
      ),
    );
  }

  List<Widget> _results(Tone t) {
    final f = found!, list = this.songs!, coming = waiting(f), failed = mapsOf(f['failed']);
    final songs = list.all, mine = tracksOf(f['mine']), cloud = tracksOf(f['cloud']), lists = mapsOf(f['lists']), albums = mapsOf(f['albums']), artists = mapsOf(f['artists']), playlists = mapsOf(f['playlists']);
    final all = filter == 'All', some = all ? songs.take(5).toList() : songs;
    // One filter shows artists, records and playlists in plain rows: built once, not per row drawn.
    final cards = all || filter == 'TIDAL' ? const <Map>[] : [...artists, ...albums, ...playlists];
    Widget head(String text, [String? to]) => Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 6, 0),
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 44),
            child: Row(children: [
              Expanded(child: Semantics(header: true, child: Text(text, style: t.h2))),
              if (to != null) Press(onTap: () => look(to), child: Padding(padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 15), child: Text('Show all', style: t.t2.copyWith(fontWeight: FontWeight.w600)))),
            ]),
          ),
        );
    Widget line(Map c) => Press(
          small: .985,
          onTap: () => openCardHere(c, songsOf([c])),
          child: Padding(
            padding: EdgeInsets.fromLTRB(16, 8 * t.density.clamp(.6, 1.5), 16, 8 * t.density.clamp(.6, 1.5)),
            child: Row(spacing: 13, children: [
              Cover('${c['thumbnail']}', size: 56, round: c['kind'] == 'Artist', icon: c['kind'] == 'Artist' ? 'artist' : 'albums'),
              Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text('${c['title']}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1), Text('${c['subtitle'] ?? ''}'.isEmpty ? '${c['kind']}' : '${c['subtitle']}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)])),
              Glyph('forward', size: 17, color: t.faint),
            ]),
          ),
        );
    final nothing = songs.isEmpty && cloud.isEmpty && mine.isEmpty && lists.isEmpty && albums.isEmpty && artists.isEmpty && playlists.isEmpty;
    if (nothing && coming.isNotEmpty) return [one(_Coming(best: all, rows: 7))];
    if (nothing) {
      return [one(Nothing('Nothing found', 'Other words, or another filter, may find it.', icon: 'search', small: true, action: all ? null : 'Look in everything', onTap: () => look('All')))];
    }
    return [
      if (f['tidal'] == true) one(const TidalAbout()),
      if (failed.isNotEmpty) one(_Missing(failed, () => run(again: true))),
      if (all && f['best'] != null) one(Arrive(0, child: Padding(padding: const EdgeInsets.only(top: 6), child: _best(t, f['best'] as Map))))
      else if (all && (coming.contains('songs') || coming.contains('cards'))) one(const _Coming(best: true, rows: 0)),
      if (mine.isNotEmpty) ...[one(head('On this phone')), SliverList.list(children: [for (final (i, s) in mine.indexed) SongRow(s, onTap: () => playHere(mine, i))])],
      if (lists.isNotEmpty) ...[
        one(head('Your playlists')),
        SliverList.list(children: [for (final l in lists) Entry('${l['name']}', note: plural((l['count'] as num).toInt(), 'song'), lead: Cover(pictureOf(l), size: 52, icon: 'playlists'), onTap: () => Navigator.of(context).push(page(Place.playlist((l['id'] as num).toInt(), '${l['name']}'))))]),
      ],
      if (some.isNotEmpty) ...[
        if (all) one(head('Songs', songs.length > 5 ? 'Songs' : null)),
        SliverList.builder(itemCount: some.length, itemBuilder: (_, i) => SongRow(some[i], onTap: () => playHere(songs, i))),
        // Built when it is scrolled to, which asks for what follows.
        if (filter == 'Songs') SliverList.builder(itemCount: 1, itemBuilder: (_, _) => Onward(list, moreSongs, seen: true)),
      ] else if (coming.contains('songs')) ...[
        if (all) one(head('Songs')),
        one(_Coming(rows: all ? 5 : 7)),
      ],
      if (all && cloud.isNotEmpty) ...[
        one(head('SoundCloud', 'SoundCloud')),
        SliverList.list(children: [for (final (i, s) in cloud.take(4).indexed) SongRow(s, onTap: () => playHere(cloud, i))]),
      ],
      // TIDAL's artists, records and playlists stand in rows as in everything, without "Show all".
      if (all || filter == 'TIDAL') ...[
        if (artists.isNotEmpty)
          one(Padding(padding: const EdgeInsets.only(top: 14), child: Shelf('Artists', width: 112, onMore: !all ? null : () => look('Artists'), [for (final c in artists) CardOf('${c['title']}', '${c['subtitle'] ?? ''}', Cover('${c['thumbnail']}', size: 112, round: true, icon: 'artist'), () => openCardHere(c), width: 112, middle: true)]))),
        if (albums.isNotEmpty)
          one(Padding(padding: const EdgeInsets.only(top: 14), child: Shelf('Albums', onMore: !all ? null : () => look('Albums'), [for (final c in albums) CardOf('${c['title']}', '${c['subtitle'] ?? ''}', Cover('${c['thumbnail']}', size: 146, radius: 20, icon: 'albums'), () => openCardHere(c))]))),
        if (playlists.isNotEmpty)
          one(Padding(padding: const EdgeInsets.only(top: 14), child: Shelf('Playlists', onMore: !all ? null : () => look('Playlists'), [for (final c in playlists) CardOf('${c['title']}', '${c['subtitle'] ?? ''}', Cover('${c['thumbnail']}', size: 146, radius: 20, icon: 'playlists'), () => openCardHere(c))]))),
      ] else
        SliverList.builder(itemCount: cards.length, itemBuilder: (_, i) => line(cards[i])),
      if (cards.isEmpty && artists.isEmpty && albums.isEmpty && playlists.isEmpty && coming.contains('cards')) one(_Coming(rows: all ? 3 : 7)),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    if (!writing) return Sheet(slivers: _idle(t));
    return PopScope(
      canPop: widget.opened,
      onPopInvokedWithResult: (popped, _) => popped ? null : leave(),
      child: Material(
        color: t.page,
        child: Column(children: [
          SizedBox(height: MediaQuery.paddingOf(context).top + 6),
          Padding(
            padding: const EdgeInsets.fromLTRB(6, 0, 16, 4),
            child: Row(children: [
              Tap('arrow-back', 'Back', leave),
              Expanded(
                child: Container(
                    height: 52,
                    padding: const EdgeInsets.only(left: 18, right: 2),
                    decoration: BoxDecoration(color: t.light ? t.panel : t.panel, borderRadius: BorderRadius.circular(26), border: Border.all(color: t.accent, width: 1.5)),
                    child: Row(children: [
                      Expanded(
                        child: TextField(
                          controller: field,
                          focusNode: focus,
                          onChanged: typed,
                          onSubmitted: (_) => run(again: error.isNotEmpty),
                          textInputAction: TextInputAction.search,
                          autocorrect: false,
                          style: t.body.copyWith(fontSize: 16),
                          decoration: InputDecoration(isCollapsed: true, border: InputBorder.none, hintText: 'Songs, artists, albums, playlists', hintStyle: t.body.copyWith(fontSize: 16, color: t.faint)),
                        ),
                      ),
                      if (field.text.isNotEmpty) Tap('close', 'Clear', () {
                        field.clear();
                        focus.requestFocus();
                        clear();
                      }, size: 18, color: t.muted),
                      _mark(t, 42),
                      const SizedBox(width: 3),
                    ]),
                ),
              ),
            ]),
          ),
          if (field.text.trim().isNotEmpty) choices(['All', 'Songs', if (tidal) 'TIDAL', 'SoundCloud', 'Albums', 'Artists', 'Playlists', 'Yours', 'Archive'], filter, look),
          Expanded(
            child: MediaQuery.removePadding(
              context: context,
              removeTop: true,
              child: found == null && error.isEmpty
                  ? (busy ? Sheet(top: false, sky: false, slivers: [one(_Coming(best: filter == 'All', rows: 7))]) : Sheet(top: false, sky: false, slivers: [
                      one(Padding(padding: const EdgeInsets.fromLTRB(16, 14, 16, 4), child: Text(searched.isEmpty ? 'Songs, artists, albums, playlists, and what is on this phone.' : 'Last looked for', style: t.h3))),
                      SliverList.list(children: [
                        for (final s in searched)
                          Entry('${s['title']}', note: '${s['kind']}', lead: Cover('${s['art']}', size: 48, round: s['kind'] == 'Artist'), end: const SizedBox(), onTap: () {
                            focus.unfocus();
                            final track = (s['track'] as Map?)?.cast<String, dynamic>();
                            track != null ? App.it.play([track]) : Navigator.of(context).push(page(Place.remote('${s['id']}', '${s['title']}', round: s['kind'] == 'Artist')));
                          }),
                      ]),
                    ]))
                  : error.isNotEmpty
                      ? Failed(error, () => run(again: true))
                      : Sheet(top: false, sky: false, slivers: _results(t)),
            ),
          ),
        ]),
      ),
    );
  }
}

/// The places of what is being looked for: still, so that nothing moves while words are written.
class _Coming extends StatelessWidget {
  const _Coming({this.best = false, required this.rows});
  final bool best;
  final int rows;
  @override
  Widget build(BuildContext context) => Semantics(
        label: 'Loading',
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            if (best) const Padding(padding: EdgeInsets.only(top: 6, bottom: 8), child: Ghost(height: 176, width: double.infinity, radius: 30)),
            for (var i = 0; i < rows; i++)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 8),
                child: Row(spacing: 13, children: [
                  const Ghost(width: 52, height: 52),
                  Expanded(
                    child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 8, children: [
                      FractionallySizedBox(widthFactor: .7 - .12 * (i % 3), child: const Ghost(height: 13, radius: 7)),
                      FractionallySizedBox(widthFactor: .36 + .08 * (i % 2), child: const Ghost(height: 11, radius: 6)),
                    ]),
                  ),
                ]),
              ),
          ]),
        ),
      );
}

/// Beside what the others found: who did not answer, why, and the way to ask again.
class _Missing extends StatelessWidget {
  const _Missing(this.failed, this.again);
  final List<Map> failed;
  final VoidCallback again;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    String said(Map f) => '${f['why']}'.contains('${f['name']}'.split(' ').first) ? '${f['why']}' : '${f['name']} did not answer. ${f['why']}';
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 6, 6, 2),
      child: Row(spacing: 10, children: [
        Glyph('alert', size: 18, color: t.muted),
        Expanded(child: Semantics(liveRegion: true, child: Text(failed.map(said).join(' '), style: t.t2))),
        Choice('Try again', onTap: again),
      ]),
    );
  }
}

/// Charts, what is new, and moods.
class Around extends StatelessWidget {
  const Around(this.what, {super.key});
  final String what;
  @override
  Widget build(BuildContext context) => Sheet(slivers: [
        one(Head(what)),
        one(Asked<List<Map>>(
          () async => mapsOf(await App.it.ask('around', {'what': what, 'country': country})),
          (context, shelves) => shelves.isEmpty ? const Nothing('Nothing here now', 'The service has nothing for it at the moment.', moon: .1, small: true) : Column(spacing: 18, children: [for (final (i, s) in shelves.indexed) Arrive(i, child: serviceShelf(context, s))]),
        )),
      ]);
}

// ------------------------------------------------------------------------- play from

/// The services Search can look in, as the window's picker beside its search shows them.
const _services = [
  ('YouTube Music', 'play-circle', 'Every song there is', 'Songs'),
  ('SoundCloud', 'cloud', 'What artists put up themselves', 'SoundCloud'),
  ('TIDAL', 'tidal', 'What there is on TIDAL, and yours', 'TIDAL'),
];

/// The search filter a service stands for, and back.
String filterOf(String service) => _services.firstWhere((s) => s.$1 == service, orElse: () => ('', '', '', 'All')).$4;

/// Where Search looks, and how good songs sound: the mark beside the search lifts it.
/// Choosing a service again lets Search look everywhere once more.
Future<void> playFromSheet(BuildContext context, {required bool tidal, required void Function(String) chose}) => sheet<void>(
      context,
      (c) => _PlayFrom(tidal: tidal, chose: chose),
      title: 'Play from',
    );

class _PlayFrom extends StatefulWidget {
  const _PlayFrom({required this.tidal, required this.chose});
  final bool tidal;
  final void Function(String) chose;
  @override
  State<_PlayFrom> createState() => _PlayFromState();
}

class _PlayFromState extends State<_PlayFrom> {
  late String chosen = '${App.it.phone['source'] ?? ''}';

  /// Whether TIDAL gives Rillune's app only 30-second previews for now, as it has said.
  bool previews = false;
  static const _previews = 'Rillune plays TIDAL\'s 30-second previews, whatever your plan. Whole songs need TIDAL\'s authorization, which Rillune does not have: open them in TIDAL. A preview is never kept.';

  @override
  void initState() {
    super.initState();
    if (widget.tidal) {
      App.it.ask('accounts').then((a) {
        if (mounted && a is Map && (a['tidal'] as Map?)?['previews'] == true) setState(() => previews = true);
      }, onError: (_) {});
    }
  }

  void pick(String name) {
    final next = chosen == name ? '' : name;
    setState(() => chosen = next);
    App.it.keep('source', next);
    widget.chose(next);
  }

  /// The steps of the chosen service, named as it names them, and what each plays.
  List<(String, String, String)> get steps => switch (chosen) {
        'TIDAL' => const [('Low', 'Low', 'AAC 96 kbps'), ('Medium', 'High', 'AAC 320 kbps'), ('High', 'Lossless', 'FLAC 16-bit/44.1 kHz'), ('Max', 'Max', 'FLAC up to 24-bit/192 kHz')],
        'SoundCloud' => const [('Low', 'Low', 'The smallest stream'), ('High', 'Best', 'The best SoundCloud sends')],
        _ => const [],
      };

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final quality = '${App.it.settings['quality'] ?? 'Medium'}';
    final list = steps;
    // SoundCloud has two steps: everything above Low is its best.
    int at(String key) => list.indexWhere((s) => s.$1 == key);
    final on = list.isEmpty ? -1 : chosen == 'SoundCloud' ? (quality == 'Low' ? 0 : 1) : at(quality).clamp(0, list.length - 1);
    Widget name(String s) => Text(s, maxLines: 2, textScaler: TextScaler.noScaling, style: t.t1.copyWith(fontSize: MediaQuery.sizeOf(context).width < 400 ? 12 : 14, height: 1.2));
    final services = [for (final s in _services) if (s.$1 != 'TIDAL' || widget.tidal) s];
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(16, 0, 16, 14),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, mainAxisSize: MainAxisSize.min, children: [
        // As high as the one with the most to say.
        IntrinsicHeight(child: Row(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 8, children: [
          for (final s in services)
            Expanded(
              child: Semantics(
                selected: chosen == s.$1,
                child: Press(
                  label: '${s.$1}. ${s.$3}',
                  onTap: () => pick(s.$1),
                  child: AnimatedContainer(
                    duration: t.moves ? const Duration(milliseconds: 180) : Duration.zero,
                    constraints: const BoxConstraints(minHeight: 128),
                    padding: const EdgeInsets.all(12),
                    decoration: BoxDecoration(
                      color: chosen == s.$1 ? t.accent.withValues(alpha: .16) : t.tile,
                      borderRadius: t.r(20),
                      border: Border.all(color: chosen == s.$1 ? t.accent.withValues(alpha: .55) : Colors.transparent, width: 1.5),
                    ),
                    child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 8, children: [
                      Container(
                        width: 44,
                        height: 44,
                        decoration: BoxDecoration(color: chosen == s.$1 ? t.accent : t.high, borderRadius: t.r(14)),
                        // TIDAL's mark is black or white only, as its design guidelines ask.
                        child: Center(child: Glyph(s.$2, size: 24, color: s.$1 == 'TIDAL' ? tidalInk(t) : chosen == s.$1 ? t.onAccent : t.text)),
                      ),
                      // Two words may stand on two lines; one is drawn smaller and never broken.
                      if (s.$1.contains(' ')) name(s.$1) else FittedBox(fit: BoxFit.scaleDown, alignment: Alignment.centerLeft, child: name(s.$1)),
                      Text(s.$3, maxLines: 3, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.t2.copyWith(fontSize: 11, height: 1.3)),
                    ]),
                  ),
                ),
              ),
            ),
        ])),
        Padding(
          padding: const EdgeInsets.fromLTRB(4, 10, 4, 0),
          child: Text(chosen.isEmpty ? 'Search looks everywhere. Choose one to look only there.' : 'Search looks in $chosen. Press it again to look everywhere.', style: t.t2.copyWith(fontSize: 12.5)),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(4, 18, 4, 8),
          child: Row(children: [
            Expanded(child: Text('Sound quality', style: t.t1.copyWith(fontSize: 16))),
            if (on >= 0) Text(list[on].$3, style: t.t2.copyWith(fontWeight: FontWeight.w700, color: t.lit)),
          ]),
        ),
        if (list.isEmpty)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 4),
            child: Text('On a phone YouTube Music plays in AAC 128 kbps, which needs no extra decoder and spares the battery. Choose TIDAL or SoundCloud to set theirs.', style: t.t2.copyWith(fontSize: 12.5)),
          )
        else ...[
          Container(
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(color: t.tile, borderRadius: t.r(18)),
            child: Row(spacing: 4, children: [
              for (final (i, s) in list.indexed)
                Expanded(
                  child: Semantics(
                    selected: i == on,
                    child: Press(
                      label: '${s.$2}, ${s.$3}',
                      onTap: () => App.it.set('quality', s.$1).then((_) => mounted ? setState(() {}) : null),
                      child: AnimatedContainer(
                        duration: t.moves ? const Duration(milliseconds: 180) : Duration.zero,
                        height: 62,
                        decoration: BoxDecoration(color: i == on ? t.accent : Colors.transparent, borderRadius: t.r(14)),
                        child: Column(mainAxisAlignment: MainAxisAlignment.center, spacing: 5, children: [
                          _Meter(list.length == 2 ? (i == 0 ? 1 : 4) : i + 1, i == on ? t.onAccent : t.text),
                          Text(s.$2, textScaler: TextScaler.noScaling, style: t.h3.copyWith(fontSize: 12.5, fontWeight: FontWeight.w700, color: i == on ? t.onAccent : t.text)),
                        ]),
                      ),
                    ),
                  ),
                ),
            ]),
          ),
          if (chosen == 'TIDAL')
            Padding(
              padding: const EdgeInsets.fromLTRB(4, 12, 4, 0),
              child: Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 9, children: [
                Padding(padding: const EdgeInsets.only(top: 1), child: Glyph('tidal', size: 15, color: tidalInk(t))),
                Expanded(child: Text(previews ? _previews : '${App.it.phone['tidal_about'] ?? ''}', style: t.t2.copyWith(fontSize: 11.5, height: 1.4))),
              ]),
            ),
        ],
      ]),
    );
  }
}

/// Four bars, as many lit as the step is good.
class _Meter extends StatelessWidget {
  const _Meter(this.level, this.ink);
  final int level;
  final Color ink;
  @override
  Widget build(BuildContext context) => SizedBox(
        height: 14,
        child: Row(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.end, spacing: 2, children: [
          for (var i = 0; i < 4; i++) Container(width: 4, height: 5 + i * 3.0, decoration: BoxDecoration(color: ink.withValues(alpha: i < level ? 1 : .28), borderRadius: BorderRadius.circular(2))),
        ]),
      );
}
