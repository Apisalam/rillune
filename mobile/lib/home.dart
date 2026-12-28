import 'dart:convert';
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'decks.dart';
import 'library.dart';
import 'pages.dart';
import 'parts.dart';
import 'settings.dart';
import 'songs.dart';
import 'stats.dart';
import 'tone.dart';
import 'welcome.dart';

/// What Home is made of, in the order it comes unless it was changed.
const homeParts = [('jump', 'Where you stopped'), ('today', 'Made for you today'), ('out', 'New from your artists'), ('artists', 'Your artists'), ('service', 'From YouTube Music')];

List<String> homeOrder() {
  final set = ((App.it.phone['order'] as List?) ?? const []).map((e) => '$e').where((k) => homeParts.any((p) => p.$1 == k)).toList();
  return [...set, for (final p in homeParts) if (!set.contains(p.$1)) p.$1];
}

class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key});
  @override
  State<HomeScreen> createState() => _HomeState();
}

class _HomeState extends State<HomeScreen> {
  List<Map> jump = [], mixes = [], artists = [], out = [], shelves = [], dj = [];
  bool ready = false, making = false;
  String chip = 'All', failed = '';

  /// Why the listener's own part could not be read.
  String unread = '';
  Timer? settle;
  DateTime asked = DateTime.fromMillisecondsSinceEpoch(0);
  int version = -1, services = App.it.services;

  @override
  void initState() {
    super.initState();
    load();
    App.it.onFront = lookForUpdate;
    App.it.addListener(changed);
    current.addListener(moved);
  }

  @override
  void dispose() {
    settle?.cancel();
    App.it.removeListener(changed);
    current.removeListener(moved);
    super.dispose();
  }

  void changed() {
    // Signed in to a service, or out of one: what it brings to Home comes, or goes, at once.
    if (services != App.it.services) {
      services = App.it.services;
      version = App.it.libraryVersion;
      if (!App.it.tidalIn && chip == 'TIDAL') chip = 'All';
      load();
      return;
    }
    if (version == App.it.libraryVersion) return mounted ? setState(() {}) : null;
    version = App.it.libraryVersion;
    front();
    today();
  }

  /// What was come back to changes with what is played, a moment after it.
  void moved() {
    settle?.cancel();
    settle = Timer(const Duration(milliseconds: 1800), () {
      front();
      // A new day, or another part of it.
      if (DateTime.now().difference(asked).inMinutes > 30) today();
    });
  }

  Future<void> front() async {
    try {
      final got = await App.it.ask('front') as Map;
      if (!mounted) return;
      setState(() {
        jump = mapsOf(got['jump']);
        artists = mapsOf(got['artists']);
        out = mapsOf(got['out']);
        unread = '';
      });
    } catch (e) {
      if (mounted) setState(() => unread = '$e');
    }
  }

  Future<void> today() async {
    asked = DateTime.now();
    if (mounted) setState(() => making = mixes.isEmpty);
    try {
      final got = await App.it.ask('mixes', {'offset': DateTime.now().timeZoneOffset.inSeconds});
      if (mounted && got is List) setState(() => mixes = mapsOf(got));
      // The DJ is off until there is a voice worth hearing.
      if (mixes.isNotEmpty) App.it.here('mix', jsonEncode({'title': mixes.first['title'], 'art': MixArt.of(tracksOf(mixes.first['tracks'])).take(3).toList()}));
    } catch (_) {}
    if (mounted) setState(() => making = false);
    await front();
  }

  Future<void> load() async {
    // What is on the phone shows at once; the services' part follows.
    await front();
    unawaited(lookForUpdate(true));
    unawaited(today());
    failed = '';
    try {
      final got = await App.it.ask('home');
      if (mounted) setState(() => shelves = mapsOf(got));
    } catch (e) {
      failed = '$e';
    }
    if (mounted) setState(() => ready = true);
  }

  /// When it is due by the clock: at the start, and each time the app comes back to the front.
  /// Only a line at the bottom when there is one.
  Future<void> lookForUpdate([bool starting = false]) async {
    try {
      if (await App.it.ask('update_due', {'starting': starting}) != true) return;
      final got = await App.it.ask('update') as Map;
      if (got['found'] != null) App.it.say('Rillune ${got['found']['version']} is out', 'Show', () => App.it.open(const AboutScreen()));
    } catch (_) {}
  }

  Widget art(Map j, double size, [double radius = 0]) => switch ('${j['kind']}') {
        'liked' => LikedArt(size, radius: radius),
        'artist' => Padding(padding: EdgeInsets.all(size * .12), child: Cover('${j['art']}', size: size * .76, round: true, icon: 'artist')),
        'mix' => MixArt(MixArt.of(tracksOf(mixes.where((m) => m['key'] == j['key']).firstOrNull?['tracks'])), '', size: size, radius: radius),
        _ => Cover('${j['art']}', size: size, radius: radius),
      };
  String note(Map j) => switch ('${j['kind']}') {
        'song' => '${j['artist']}',
        'artist' => 'Artist',
        'album' => 'Album',
        'mix' => 'Made for you',
        'liked' => '${j['song_title']}',
        _ => '${j['song_title']}',
      };

  Future<void> resume(Map j) => App.it.act('come_back', {'kind': j['kind'], 'key': j['key']});
  void openIt(Map j) {
    if (j['kind'] == 'song') {
      resume(j);
    } else if (j['kind'] == 'mix') {
      final m = mixes.where((m) => m['key'] == j['key']).firstOrNull;
      m == null ? resume(j) : Navigator.of(context).push(page(Place.mix(m)));
    } else {
      Navigator.of(context).push(page(Place.of('${j['kind']}', '${j['key']}', '${j['title']}')));
    }
  }

  Widget _hero(Tone t, Map j) {
    final seconds = (j['seconds'] as num? ?? 0).toDouble(), of = (j['of'] as num? ?? 0).toInt();
    final where = j['kind'] == 'song' ? [('${j['artist']}'), if (seconds > 10) 'at ${clock(seconds)}'].where((s) => s.isNotEmpty).join(', ') : ['${j['song_title']}', if (of > 0) 'song ${(j['at'] as num).toInt() + 1} of $of'].where((s) => s.isNotEmpty).join(', ');
    return Press(
      small: .985,
      onTap: () => openIt(j),
      child: LayoutBuilder(builder: (_, box) {
        // Large text has more room, and is not cut off.
        final w = box.maxWidth, h = (wide(context) ? 210.0 : 178.0) + 44 * math.max(0, MediaQuery.textScalerOf(context).scale(14) / 14 - 1);
        return Container(
          height: h,
          margin: const EdgeInsets.symmetric(horizontal: 16),
          decoration: BoxDecoration(color: t.box, borderRadius: t.r(30), boxShadow: t.shadow(.8)),
          clipBehavior: Clip.antiAlias,
          child: Stack(children: [
            Positioned(right: 0, top: (h - 250) / 2, child: j['kind'] == 'mix' ? MixArt(MixArt.of(tracksOf(mixes.where((m) => m['key'] == j['key']).firstOrNull?['tracks'])), '', size: 250, radius: 0) : Cover('${j['art']}', size: 250, radius: 0, icon: j['kind'] == 'liked' ? 'liked' : 'note')),
            // Only over the picture, so that it comes out of the card softly on every width.
            Positioned(top: 0, bottom: 0, right: 0, width: 262, child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(colors: [t.box, t.box, t.box.withValues(alpha: .78), t.box.withValues(alpha: 0)], stops: const [0, .05, .4, .94])))),
            Positioned(
              left: 20,
              top: 16,
              bottom: 16,
              width: math.min(w * .66, 360),
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Text('Where you stopped', style: t.h3.copyWith(color: t.onBox.withValues(alpha: .86))),
                const SizedBox(height: 2),
                Text('${j['title']}', maxLines: 2, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.big('${j['title']}'.length > 18 ? 23 : 29).copyWith(color: t.onBox)),
                const SizedBox(height: 2),
                Text(where, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2.copyWith(color: t.onBox.withValues(alpha: .86))),
                const Spacer(),
                SizedBox(width: math.min(w * .5, 230), child: Tide(levels: _outline['${j['song']}'], share: () => seconds > 0 && (j['long'] as num? ?? 0) > 0 ? (seconds / (j['long'] as num)).clamp(0, 1) : (j['share'] as num? ?? 0).toDouble(), height: 28, knob: false)),
              ]),
            ),
            Positioned(
              right: 16,
              bottom: 16,
              child: ValueListenableBuilder(
                valueListenable: current,
                builder: (_, now, _) {
                  final on = now.$1 == j['song'] && now.$1.isNotEmpty;
                  return Go(on && now.$2 ? 'pause' : 'play-solid', on && now.$2 ? 'Pause' : 'Play ${j['title']}', () => on ? App.it.act('toggle') : resume(j), box: 58, size: 26);
                },
              ),
            ),
          ]),
        );
      }),
    );
  }

  final _outline = <String, List<int>?>{};
  void wantOutline(Map j) {
    final id = '${j['song']}';
    if (id.isEmpty || _outline.containsKey(id)) return;
    _outline[id] = null;
    App.it.ask('outline', {'track': {'id': id}}).then((l) => mounted && l is List ? setState(() => _outline[id] = l.cast<int>()) : null, onError: (_) {});
  }

  Widget _tile(Tone t, Map j) => Press(
        onTap: () => openIt(j),
        onHold: () => resume(j),
        child: ValueListenableBuilder(
          valueListenable: current,
          builder: (_, now, _) {
            final on = now.$1 == j['song'] && now.$1.isNotEmpty, share = (j['share'] as num? ?? 0).toDouble();
            return Container(
              height: 58,
              decoration: BoxDecoration(color: t.tile, borderRadius: t.r(14)),
              clipBehavior: Clip.antiAlias,
              child: Stack(children: [
                Row(children: [
                  art(j, 58),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Column(mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, children: [
                      Text('${j['title']}', maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.2), style: t.t1.copyWith(fontSize: 13.5, color: on ? t.lit : null)),
                      Text(note(j), maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.2), style: t.t2.copyWith(fontSize: 12)),
                    ]),
                  ),
                  if (on) Padding(padding: const EdgeInsets.only(right: 12), child: Bars(size: 15, on: now.$2)) else const SizedBox(width: 8),
                ]),
                if (share > .01 && share < .99)
                  Positioned(
                    left: 58,
                    right: 0,
                    bottom: 0,
                    height: 3,
                    child: ColoredBox(color: t.rest, child: FractionallySizedBox(alignment: Alignment.centerLeft, widthFactor: share, child: ColoredBox(color: t.accent))),
                  ),
              ]),
            );
          },
        ),
      );

  /// The DJ at the top of Home: tonight's set, its words spoken between songs by the phone.
  Widget _dj(Tone t, Map set) => Press(
        onTap: () {
          HapticFeedback.mediumImpact();
          App.it.act('dj_play', {'key': '${set['key']}'});
        },
        label: 'Your DJ: ${set['title']}',
        child: Container(
          height: 200,
          padding: const EdgeInsets.all(20),
          decoration: BoxDecoration(borderRadius: t.r(26), gradient: LinearGradient(begin: Alignment.topLeft, end: Alignment.bottomRight, colors: [Color.alphaBlend(t.accent.withValues(alpha: .35), t.box), t.panel])),
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            Row(spacing: 8, children: [
              Container(padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 2), decoration: BoxDecoration(color: t.accent, borderRadius: BorderRadius.circular(10)), child: Text('DJ', style: t.h3.copyWith(color: t.onAccent, fontWeight: FontWeight.w700))),
              Text('Tonight, for you', style: t.t2),
            ]),
            const Spacer(),
            Text('${set['title']}', maxLines: 2, overflow: TextOverflow.ellipsis, style: t.big(24)),
            const SizedBox(height: 8),
            Row(children: [Expanded(child: Text('Spoken in your phone’s own voice', style: t.t2)), Go('play-solid', 'Play', () => App.it.act('dj_play', {'key': '${set['key']}'}), box: 52, size: 22)]),
          ]),
        ),
      );

  Widget _jump(Tone t) {
    final here = _jumpHere, rest = here.skip(1).take(wide(context) ? 6 : 4).toList();
    wantOutline(here.first);
    return Column(spacing: 12, children: [
      _hero(t, here.first),
      if (rest.isNotEmpty)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: LayoutBuilder(builder: (_, box) {
            final n = box.maxWidth > 620 ? 3 : 2, w = (box.maxWidth - 8 * (n - 1)) / n;
            return Align(alignment: Alignment.centerLeft, child: Wrap(spacing: 8, runSpacing: 8, children: [for (final j in rest) SizedBox(width: rest.length == 1 && n == 2 ? box.maxWidth : w, child: _tile(t, j))]));
          }),
        ),
    ]);
  }

  /// TIDAL is never shown beside another service (TIDAL's design guidelines): its
  /// row and what you were in on TIDAL are under the TIDAL chip only, and nothing of it elsewhere.
  bool get onTidal => chip == 'TIDAL';
  static bool _ofTidal(Map m) => '${m['key'] ?? m['id'] ?? ''}'.startsWith('tidal:') || '${m['song'] ?? ''}'.startsWith('tidal:');
  static bool _tidalShelf(Map s) => '${s['more'] ?? ''}'.startsWith('tidal:') || mapsOf(s['cards']).any(_ofTidal);
  List<Map> get _jumpHere => [for (final j in jump) if (_ofTidal(j) == onTidal) j];

  /// The mixes of a genre stand by themselves where there are several. A single one stands with
  /// the others, and so do all of them where there is nothing else.
  static List<(String, List<Map>)> _shelvesOf(List<Map> mixes) {
    bool genre(Map m) => '${m['key']}'.startsWith('genre-');
    final by = [for (final m in mixes) if (genre(m)) m], rest = [for (final m in mixes) if (!genre(m)) m];
    return by.length < 2 || rest.isEmpty ? [('Made for you today', mixes)] : [('Made for you today', rest), ('By genre', by)];
  }

  List<Widget> _part(Tone t, String key) => switch (key) {
        'jump' => [if (_jumpHere.isNotEmpty && chip != 'Artists') _jump(t)],
        'dj' => [
            if (dj.isNotEmpty && (chip == 'All' || chip == 'Made for you'))
              Padding(padding: const EdgeInsets.fromLTRB(16, 4, 16, 8), child: _dj(t, dj.first)),
          ],
        'today' => [
            if (mixes.isNotEmpty && (chip == 'All' || chip == 'Made for you'))
              for (final (title, those) in _shelvesOf(mixes))
                Shelf(title, width: 166, lines: 1, note: 'New at 4:00', [
                  for (final m in those)
                    CardOf('', '${m['note'] ?? ''}'.isEmpty ? '${m['why']}' : '${m['note']}', MixArt(MixArt.of(tracksOf(m['tracks'])), '${m['title']}', size: 166), () => Navigator.of(context).push(page(Place.mix(m))), width: 166, lines: 1),
                ])
            else if (making && (chip == 'All' || chip == 'Made for you'))
              Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Padding(padding: const EdgeInsets.fromLTRB(16, 8, 16, 12), child: Text('Made for you today', style: t.h2)),
                SizedBox(height: 166, child: ListView(scrollDirection: Axis.horizontal, physics: const NeverScrollableScrollPhysics(), padding: const EdgeInsets.symmetric(horizontal: 16), children: [for (var i = 0; i < 4; i++) const Padding(padding: EdgeInsets.only(right: 14), child: Ghost(width: 166, height: 166, radius: 24))])),
              ])
          ],
        'out' => [
            if (out.isNotEmpty && (chip == 'All' || chip == 'Albums'))
              Shelf(out.any((r) => r['followed'] == true) ? 'New from who you follow' : 'New from your artists', [for (final r in out) CardOf('${r['title']}', r['opened'] == true ? '${r['artist']}' : 'New · ${r['artist']}', Cover('${r['thumbnail']}', size: 146, radius: 20, icon: 'albums'), () => Navigator.of(context).push(page(Place.remote('${r['id']}', '${r['title']}'))))])
          ],
        'artists' => [
            if (artists.isNotEmpty && (chip == 'All' || chip == 'Artists'))
              Shelf('Your artists', width: 112, onMore: () => Navigator.of(context).push(page(const LibraryScreen(tab: 'Artists', opened: true))), [
                for (final a in artists) CardOf('${a['name']}', plural((a['count'] as num).toInt(), 'song'), Cover('${a['thumbnail']}', size: 112, round: true, icon: 'artist'), () => Navigator.of(context).push(page(Place.group('Artist', '${a['name']}'))), width: 112, middle: true),
              ])
          ],
        _ => [
            for (final s in shelves)
              if (_tidalShelf(s) ? onTidal : chip == 'All' || chip != 'Made for you' && chip != 'TIDAL' && mapsOf(s['cards']).any((c) => chip == 'Songs' ? c['track'] != null : chip == '${c['kind']}s')) serviceShelf(context, s)
          ],
      };

  Future<void> pick() async {
    await Navigator.of(context, rootNavigator: true).push(page(const WelcomeScreen(only: true)));
    if (mounted) await load();
  }

  Widget _invite(Tone t) => Padding(
        padding: const EdgeInsets.fromLTRB(16, 4, 16, 18),
        child: Press(
          onTap: pick,
          label: 'Pick the artists you listen to',
          child: Container(
            padding: const EdgeInsets.all(18),
            decoration: BoxDecoration(color: t.box, borderRadius: t.r(26), boxShadow: t.shadow(.6)),
            child: Row(spacing: 16, children: [
              const Moon(54, .3, craters: false),
              Expanded(
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 3, children: [
                  Text('Whom do you listen to?', style: t.t1.copyWith(fontSize: 16)),
                  Text('Pick a few artists, and mixes are made for you every day.', style: t.t2),
                ]),
              ),
              Choice('Pick', on: true, onTap: pick, height: 40),
            ]),
          ),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final t = context.tone, hour = DateTime.now().hour;
    final greeting = hour < 5 ? 'Good night' : hour < 12 ? 'Good morning' : hour < 18 ? 'Good afternoon' : 'Good evening';
    final hidden = ((App.it.phone['hidden'] as List?) ?? const []).map((e) => '$e').toSet();
    final parts = [for (final k in homeOrder()) if (!hidden.contains(k)) ..._part(t, k)];
    final empty = ready && parts.isEmpty;
    return Sheet(
      onRefresh: load,
      skyHeight: 440,
      slivers: [
        one(Head(greeting, mark: true, actions: [
          Tap('decks', 'Decks', () => openDecks(context), size: 23),
          Tap('stats', 'Stats', () => Navigator.of(context).push(page(const StatsScreen())), size: 23),
          Tap('settings', 'Settings', () => Navigator.of(context).push(page(const SettingsScreen())), size: 23),
        ])),
        one(Padding(padding: const EdgeInsets.only(top: 6, bottom: 10), child: choices(['All', 'Made for you', 'Songs', 'Albums', 'Artists', if (shelves.any(_tidalShelf)) 'TIDAL'], chip, (c) => setState(() => chip = c)))),
        if (App.it.settings['offline'] == true)
          one(Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
            child: Row(spacing: 10, children: [Glyph('offline', size: 18, color: t.muted), Expanded(child: Text('Working offline', style: t.t2)), Press(onTap: () async {
              await App.it.set('offline', false);
              await load();
            }, child: Container(constraints: const BoxConstraints(minHeight: finger, minWidth: finger), padding: const EdgeInsets.symmetric(horizontal: 6), alignment: Alignment.center, child: Text('Go online', style: t.t1.copyWith(fontSize: 13.5, color: t.lit))))]),
          )),
        if (onTidal) one(const TidalAbout()),
        // Nothing to go by yet: this is where they say whom they listen to.
        if (ready && !empty && !making && jump.isEmpty && mixes.isEmpty && artists.isEmpty && chip != 'Songs' && chip != 'Albums' && !onTidal) one(_invite(t)),
        for (final (i, p) in parts.indexed) one(Arrive(i, child: Padding(padding: EdgeInsets.only(top: i == 0 ? 0 : 18), child: p))),
        if (!ready && jump.isEmpty && mixes.isEmpty)
          one(Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Column(spacing: 10, children: [
              const Ghost(height: 178, radius: 30),
              for (var i = 0; i < 2; i++) const Row(spacing: 8, children: [Expanded(child: Ghost(height: 58)), Expanded(child: Ghost(height: 58))]),
              const Padding(padding: EdgeInsets.all(26), child: Phases()),
            ]),
          )),
        if (empty && chip != 'All')
          one(Nothing('Nothing of that here now', 'Search finds all of it.', icon: 'filter', small: true, action: 'Show everything', onTap: () => setState(() => chip = 'All')))
        else if (empty && (failed.isNotEmpty || unread.isNotEmpty))
          one(Failed(failed.isEmpty ? unread : failed, load))
        else if (empty)
          one(Nothing('Your mixes start with the first song', 'Pick the artists you listen to, or play something, and this page is yours.', moon: .12, action: 'Pick artists', onTap: pick)),
      ],
    );
  }
}
