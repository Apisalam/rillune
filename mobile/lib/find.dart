import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'pages.dart';
import 'parts.dart';
import 'songs.dart';
import 'tone.dart';

/// The country the phone is set to, for charts.
String get country => WidgetsBinding.instance.platformDispatcher.locale.countryCode ?? '';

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
  String filter = 'All', error = '', asked = '';
  Map? found;
  bool busy = false;
  late bool writing = widget.opened;
  int n = 0;

  @override
  void initState() {
    super.initState();
    if (widget.opened) WidgetsBinding.instance.addPostFrameCallback((_) => focus.requestFocus());
    // TIDAL is a filter of its own once the listener is signed in to it.
    App.it.ask('accounts').then((a) {
      if (mounted && a is Map && (a['tidal'] as Map?)?['in'] == true) setState(() => tidal = true);
    }, onError: (_) {});
  }

  bool tidal = false;

  @override
  void dispose() {
    settle?.cancel();
    field.dispose();
    focus.dispose();
    super.dispose();
  }

  List<Map> get searched => mapsOf(App.it.phone['searched']);

  Future<void> remember(Map what) async {
    final key = '${what['kind']} ${what['id']}';
    await App.it.keep('searched', [what, ...searched.where((s) => '${s['kind']} ${s['id']}' != key)].take(12).toList());
  }

  void typed(String text) {
    settle?.cancel();
    setState(() {});
    settle = Timer(const Duration(milliseconds: 320), run);
  }

  Future<void> run() async {
    final query = field.text.trim(), mine = ++n;
    if (query.isEmpty) return setState(() => found = null);
    setState(() {
      busy = true;
      error = '';
      if (query != asked) found = found;
    });
    try {
      final got = await App.it.ask('find', {'query': query, 'filter': filter});
      if (!mounted || mine != n) return;
      setState(() {
        found = got as Map?;
        asked = query;
        busy = false;
      });
    } catch (e) {
      if (mounted && mine == n) {
        setState(() {
          busy = false;
          error = '$e';
          found = null;
        });
      }
    }
  }

  void leave() {
    focus.unfocus();
    field.clear();
    if (widget.opened) return Navigator.pop(context);
    setState(() {
      writing = false;
      found = null;
      error = '';
      filter = 'All';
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
              padding: const EdgeInsets.symmetric(horizontal: 20),
              decoration: BoxDecoration(color: t.light ? t.panel : t.panel, borderRadius: BorderRadius.circular(29), border: Border.all(color: t.edge)),
              child: Row(spacing: 13, children: [Glyph('search', size: 23, color: t.lit), Expanded(child: Text('What do you want to play?', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.body.copyWith(fontSize: 16, color: t.muted)))]),
            ),
          ),
        )),
        if (searched.isNotEmpty) ...[
          one(Padding(
            padding: const EdgeInsets.fromLTRB(16, 14, 6, 0),
            child: Row(children: [Expanded(child: Text('Last looked for', style: t.h3)), Press(onTap: () => App.it.keep('searched', const []).then((_) => setState(() {})), child: Padding(padding: const EdgeInsets.all(12), child: Text('Clear', style: t.h3.copyWith(color: t.muted))))]),
          )),
          one(SizedBox(
            height: 64 + 8 + 32 * MediaQuery.textScalerOf(context).scale(100) / 100,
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
                    width: 70,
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
        one(Padding(padding: const EdgeInsets.fromLTRB(16, 16, 16, 10), child: Text('Look around', style: t.h3))),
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
    return Press(
      small: .985,
      onTap: () => track != null ? playHere([track], 0) : openCardHere(card!),
      onHold: track == null ? null : () => songMenu(context, track),
      child: Container(
        height: 176,
        margin: const EdgeInsets.symmetric(horizontal: 16),
        decoration: BoxDecoration(color: t.box, borderRadius: t.r(30)),
        clipBehavior: Clip.antiAlias,
        child: Stack(children: [
          Positioned(right: 0, top: -12, child: Cover(card != null ? large(art) : art, size: 200, radius: 0, icon: card != null ? 'artist' : 'note')),
          Positioned.fill(child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(colors: [t.box, t.box, t.box.withValues(alpha: 0)], stops: const [0, .46, .92])))),
          Positioned(
            left: 20,
            top: 16,
            bottom: 18,
            right: 130,
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Text('Best match', style: t.h3.copyWith(color: t.onBox.withValues(alpha: .86))),
              Text(title, maxLines: 2, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.big(title.length > 12 || title.split(' ').any((w) => w.length > 8) ? 25 : 37).copyWith(color: t.onBox)),
              Text(card != null ? '${card['kind']}' : track!.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2.copyWith(color: t.onBox.withValues(alpha: .86))),
              const Spacer(),
              Row(spacing: 8, children: [
                Go(track != null ? 'play-solid' : 'forward', track != null ? 'Play' : 'Open', play, box: 46, size: 21, shadow: false),
                if (track != null) Choice('Radio', onTap: () => startRadio(track), height: 46),
              ]),
            ]),
          ),
        ]),
      ),
    );
  }

  List<Widget> _results(Tone t) {
    final f = found!;
    final songs = tracksOf(f['tracks']), mine = tracksOf(f['mine']), cloud = tracksOf(f['cloud']), lists = mapsOf(f['lists']), albums = mapsOf(f['albums']), artists = mapsOf(f['artists']), playlists = mapsOf(f['playlists']);
    final all = filter == 'All', some = all ? songs.take(5).toList() : songs;
    Widget head(String text, [String? to]) => Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 6, 0),
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 44),
            child: Row(children: [
              Expanded(child: Text(text, style: t.h2)),
              if (to != null) Press(onTap: () => setState(() {
                    filter = to;
                    run();
                  }), child: Padding(padding: const EdgeInsets.all(12), child: Text('Show all', style: t.t2.copyWith(fontWeight: FontWeight.w600)))),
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
    if (nothing) {
      return [one(Nothing('Nothing found', 'Other words, or another filter, may find it.', icon: 'search', small: true, action: all ? null : 'Look in everything', onTap: () => setState(() {
          filter = 'All';
          run();
        })))];
    }
    return [
      if (all && f['best'] != null) one(Arrive(0, child: Padding(padding: const EdgeInsets.only(top: 6), child: _best(t, f['best'] as Map)))),
      if (mine.isNotEmpty) ...[one(head('On this phone')), SliverList.list(children: [for (final (i, s) in mine.indexed) SongRow(s, onTap: () => playHere(mine, i))])],
      if (lists.isNotEmpty) ...[
        one(head('Your playlists')),
        SliverList.list(children: [for (final l in lists) Entry('${l['name']}', note: plural((l['count'] as num).toInt(), 'song'), lead: Cover(pictureOf(l), size: 52, icon: 'playlists'), onTap: () => Navigator.of(context).push(page(Place.playlist((l['id'] as num).toInt(), '${l['name']}'))))]),
      ],
      if (some.isNotEmpty) ...[
        if (all) one(head('Songs', songs.length > 5 ? 'Songs' : null)),
        SliverList.builder(itemCount: some.length, itemBuilder: (_, i) => SongRow(some[i], onTap: () => playHere(songs, i))),
      ],
      if (all && cloud.isNotEmpty) ...[
        one(head('SoundCloud', 'SoundCloud')),
        SliverList.list(children: [for (final (i, s) in cloud.take(4).indexed) SongRow(s, onTap: () => playHere(cloud, i))]),
      ],
      // TIDAL's artists, records and playlists stand in rows as in everything, without "Show all".
      if (all || filter == 'TIDAL') ...[
        if (artists.isNotEmpty)
          one(Padding(padding: const EdgeInsets.only(top: 14), child: Shelf('Artists', width: 112, onMore: !all ? null : () => setState(() {
                filter = 'Artists';
                run();
              }), [for (final c in artists) CardOf('${c['title']}', '${c['subtitle'] ?? ''}', Cover('${c['thumbnail']}', size: 112, round: true, icon: 'artist'), () => openCardHere(c), width: 112, middle: true)]))),
        if (albums.isNotEmpty)
          one(Padding(padding: const EdgeInsets.only(top: 14), child: Shelf('Albums', onMore: !all ? null : () => setState(() {
                filter = 'Albums';
                run();
              }), [for (final c in albums) CardOf('${c['title']}', '${c['subtitle'] ?? ''}', Cover('${c['thumbnail']}', size: 146, radius: 20, icon: 'albums'), () => openCardHere(c))]))),
        if (playlists.isNotEmpty)
          one(Padding(padding: const EdgeInsets.only(top: 14), child: Shelf('Playlists', onMore: !all ? null : () => setState(() {
                filter = 'Playlists';
                run();
              }), [for (final c in playlists) CardOf('${c['title']}', '${c['subtitle'] ?? ''}', Cover('${c['thumbnail']}', size: 146, radius: 20, icon: 'playlists'), () => openCardHere(c))]))),
      ] else
        SliverList.builder(itemCount: artists.length + albums.length + playlists.length, itemBuilder: (_, i) => line([...artists, ...albums, ...playlists][i])),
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
                child: Focus(
                  focusNode: null,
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
                          onSubmitted: (_) => run(),
                          textInputAction: TextInputAction.search,
                          autocorrect: false,
                          style: t.body.copyWith(fontSize: 16),
                          decoration: InputDecoration(isCollapsed: true, border: InputBorder.none, hintText: 'Songs, artists, albums, playlists', hintStyle: t.body.copyWith(fontSize: 16, color: t.faint)),
                        ),
                      ),
                      if (field.text.isNotEmpty) Tap('close', 'Clear', () {
                        field.clear();
                        focus.requestFocus();
                        run();
                      }, size: 18, color: t.muted),
                    ]),
                  ),
                ),
              ),
            ]),
          ),
          if (field.text.trim().isNotEmpty) choices(['All', 'Songs', if (tidal) 'TIDAL', 'SoundCloud', 'Albums', 'Artists', 'Playlists', 'Yours', 'Archive'], filter, (f) => setState(() {
                filter = f;
                run();
              })),
          SizedBox(height: 2, child: busy ? LinearProgressIndicator(color: t.accent, backgroundColor: Colors.transparent, minHeight: 2) : null),
          Expanded(
            child: MediaQuery.removePadding(
              context: context,
              removeTop: true,
              child: found == null && error.isEmpty
                  ? (busy ? const Waiting() : Sheet(top: false, sky: false, slivers: [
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
                      ? Failed(error, run)
                      : Sheet(top: false, sky: false, slivers: _results(t)),
            ),
          ),
        ]),
      ),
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
