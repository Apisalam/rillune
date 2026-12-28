/// The set Automix plays: the song that is on and those that follow it. Which of them are on
/// this phone, loading those that are not, and putting songs aside that come back with a press.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'dj_mix.dart' show orderForMixing;
import 'parts.dart';
import 'songs.dart';
import 'tone.dart';

void openSet(BuildContext context) => Navigator.of(context, rootNavigator: true).push(page(const SetScreen()));

/// Songs on their way onto this phone. They go on when the screen is closed, and are looked
/// after only while one is open that shows them.
class Loads extends ChangeNotifier {
  Loads._();
  static final it = Loads._();
  Map told = const {};

  /// Raised when more is known of a song than before: whatever stands in the list may have changed.
  final news = ValueNotifier<int>(0);
  int _open = 0;
  Beat? _beat;
  bool _asking = false, _quick = false;

  bool get on => told['on'] == true;
  String get says => '${told['says'] ?? ''}';
  int get left => (told['left'] as num? ?? 0).toInt();
  Set<String> get wanted => {for (final id in told['wanted'] as List? ?? const []) '$id'};

  /// The song that is on its way now, and how much of it is here.
  (String, double)? get now => told['now'] is List ? ('${told['now'][0]}', (told['now'][1] as num).toDouble()) : null;

  /// How much of all of them.
  double get share {
    final all = (told['all'] as num? ?? 0).toDouble();
    return all <= 0 ? 0 : (((told['done'] as num? ?? 0) + (now?.$2 ?? 0)) / all).clamp(0, 1).toDouble();
  }

  void watch() {
    _open++;
    look();
  }

  void leave() {
    if (--_open == 0) {
      _beat?.end();
      _beat = null;
    }
  }

  void take(dynamic got) {
    if (got is! Map) return;
    final was = told;
    told = got;
    // Four times a second while songs come, once a second while Rillune hears what has come,
    // and not at all otherwise.
    final quick = on, some = quick || (got['hearing'] as num? ?? 0) > 0;
    if (_open == 0 || !some || quick != _quick) {
      _beat?.end();
      _beat = null;
    }
    _quick = quick;
    if (_open > 0 && some) _beat ??= Beat(Duration(milliseconds: quick ? 250 : 1000), look);
    if (!mapEquals({...was, 'now': '${was['now']}', 'wanted': 0}, {...got, 'now': '${got['now']}', 'wanted': 0})) notifyListeners();
    if (was.isNotEmpty && (was['version'] != got['version'] || was['done'] != got['done'] || was['on'] != got['on'])) news.value++;
  }

  Future<void> look() async {
    if (_asking) return;
    _asking = true;
    try {
      take(await App.it.ask('dj_mix_getting'));
    } catch (_) {
    } finally {
      _asking = false;
    }
  }

  Future<bool> get(List<Track> songs) async {
    final got = await App.it.act('dj_mix_get', {'tracks': songs});
    take(got);
    return got != null;
  }

  Future<void> stop() async => take(await App.it.act('dj_mix_stop'));

  /// What came of it has been read.
  Future<void> read() async => take(await App.it.act('dj_mix_stop', {'read': true}));
}

class SetScreen extends StatefulWidget {
  const SetScreen({super.key});
  @override
  State<SetScreen> createState() => _SetState();
}

class _SetState extends State<SetScreen> {
  final loads = Loads.it, p = App.it.playing;
  Map? told;
  String error = '';
  Set<String>? chosen;

  /// Which answer is the newest, and what is still being done to the queue.
  int turn = 0;
  Future<void> doing = Future.value();
  late String known = _queue;
  String get _queue => '${p.track?.id} ${p.index} ${p.length} ${p.shuffle} ${App.it.settings['automix']} ${App.it.settings['offline']}';

  @override
  void initState() {
    super.initState();
    loads.watch();
    loads.news.addListener(read);
    p.addListener(follow);
    App.it.addListener(follow);
    read(true);
  }

  @override
  void dispose() {
    loads.news.removeListener(read);
    loads.leave();
    p.removeListener(follow);
    App.it.removeListener(follow);
    super.dispose();
  }

  void follow() {
    if (_queue == known) return;
    known = _queue;
    read();
  }

  Future<void> read([bool fresh = false]) async {
    final mine = ++turn;
    // What is being done to the queue is done first: read before it, the list would jump back.
    await doing;
    if (!mounted || mine != turn) return;
    try {
      final got = await App.it.ask('dj_set', {if (fresh) 'fresh': true}) as Map;
      if (mounted && mine == turn) _take(got);
      if (fresh) unawaited(loads.look());
    } catch (e) {
      if (mounted && mine == turn) setState(() => error = '$e');
    }
  }

  void _take(Map got) => setState(() {
        told = got;
        error = '';
        chosen?.retainAll(ids);
      });

  List<Map> get songs => mapsOf(told?['songs']);
  List<Track> get aside => tracksOf(told?['aside']);
  Set<String> get ids => {for (final s in songs) _of(s).id};
  static Track _of(Map row) => (row['track'] as Map).cast<String, dynamic>();
  List<Track> get missing => [for (final s in songs) if (s['can'] == 'load') _of(s)];

  /// Out of what comes, or back into it. It is seen at once and done behind that, one after the other.
  void _move(String what, Set<String> which, void Function(Map now) seen) {
    final now = {...told!}, mine = ++turn;
    seen(now);
    HapticFeedback.lightImpact();
    setState(() {
      told = now;
      chosen = null;
    });
    doing = doing.then((_) async {
      final got = await App.it.act(what, {'ids': [...which]});
      if (!mounted || mine != turn) return;
      got is Map ? _take(got) : await read();
    });
  }

  void discard(List<Track> list) {
    if (list.isEmpty) return;
    final which = {for (final s in list) s.id};
    _move('dj_set_out', which, (now) {
      now['songs'] = [for (final s in songs) if (!which.contains(_of(s).id)) s];
      now['aside'] = [...aside, ...list];
    });
    App.it.say(list.length == 1 ? '${list.first.title} was discarded' : '${list.length} songs were discarded', 'Undo', () => mounted ? putBack(list) : App.it.act('dj_set_back', {'ids': [...which]}));
  }

  void putBack(List<Track> list) {
    final which = {for (final s in list) s.id};
    _move('dj_set_back', which, (now) => now['aside'] = [for (final s in aside) if (!which.contains(s.id)) s]);
  }

  Future<void> load(List<Track> list) async {
    setState(() => chosen = null);
    // Refused, it says why, and why stands on the screen as well.
    if (!await loads.get(list)) await read();
  }

  void choose(String id) {
    HapticFeedback.selectionClick();
    setState(() {
      final c = chosen ??= {};
      c.remove(id) || c.add(id);
      if (c.isEmpty) chosen = null;
    });
  }

  Future<void> play(int i) async {
    await doing;
    await App.it.act('select', {'index': ((told?['first'] as num? ?? 0).toInt()) + i});
  }

  String get _count {
    final all = songs, ready = all.where((s) => s['can'] == 'here' && s['known'] == true).length;
    if (told?['on'] != true) return '${plural(all.length, 'song')}. Automix is off';
    if (ready == all.length) return '${plural(all.length, 'song')}, mixed into one set';
    return '${plural(all.length, 'song')}, ${ready == 0 ? 'none' : ready} ready to mix';
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, list = songs, picking = chosen != null, gone = aside, all = told != null && list.isNotEmpty;
    final head = Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8),
      child: Row(children: [
        Tap(picking ? 'close' : 'arrow-back', picking ? 'Done' : 'Back', () => picking ? setState(() => chosen = null) : Navigator.maybePop(context), box: 48),
        if (picking) Padding(padding: const EdgeInsets.only(left: 8), child: Text('${chosen!.length} chosen', style: t.h2)),
        const Spacer(),
        if (picking)
          Choice('All', onTap: () => setState(() => chosen = {for (final s in list.skip(_first)) _of(s).id}))
        else if (list.length > _first + 1) ...[
          Tap('check', 'Choose songs', () => setState(() => chosen = {}), box: 48),
          if (told?['on'] == true && list.length > 2)
            Tap('sort', 'Order for mixing', () async {
              await orderForMixing();
              // The engine has done it a moment later, and nothing else says so.
              await Future<void>.delayed(const Duration(milliseconds: 250));
              if (mounted) await read();
            }, box: 48),
        ],
      ]),
    );
    final bar = MediaQuery.textScalerOf(context).scale(14) > 17.4 ? 178.0 : 122.0;
    return PopScope(
      canPop: !picking,
      onPopInvokedWithResult: (popped, _) => popped ? null : setState(() => chosen = null),
      child: Material(
        color: t.page,
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 680),
            child: Stack(children: [
              Sheet(slivers: [
                one(head),
                if (told == null)
                  one(error.isEmpty ? const Waiting() : Failed(error, read))
                else ...[
                  one(Padding(
                    padding: const EdgeInsets.fromLTRB(20, 4, 20, 14),
                    child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 2, children: [
                      Semantics(header: true, child: Text('${told!['from']}'.isEmpty ? 'The set' : '${told!['from']}', maxLines: 2, overflow: TextOverflow.ellipsis, style: t.big(27))),
                      if (all) Text(_count, style: t.body.copyWith(color: t.muted)),
                      if (all && told!['on'] != true) Padding(padding: const EdgeInsets.only(top: 10), child: Big('Turn Automix on', () => App.it.set('automix', true), height: 48)),
                    ]),
                  )),
                  if (!all) one(const Nothing('Nothing to mix yet', 'Play a list or a mix. Its songs stand here, and which of them are on this phone.', icon: 'queue', small: true)),
                  one(ListenableBuilder(listenable: loads, builder: (_, _) => _card(t))),
                  SliverList.builder(itemCount: list.length, itemBuilder: (_, i) => _row(t, i, list[i])),
                  if ((told!['more'] as num? ?? 0) > 0) one(Padding(padding: const EdgeInsets.fromLTRB(20, 8, 20, 8), child: Text('And ${plural((told!['more'] as num).toInt(), 'more song')} after these.', style: t.t2))),
                  if (gone.isNotEmpty && !picking) ...[
                    one(Padding(
                      padding: const EdgeInsets.fromLTRB(20, 24, 20, 6),
                      child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 2, children: [
                        Semantics(header: true, child: Text('Discarded ${gone.length}', style: t.h2)),
                        Text('They are only left out of this set. No file is deleted, and your library and the playlist keep them. They wait here until you play another list.', style: t.t2),
                      ]),
                    )),
                    SliverList.builder(
                      itemCount: gone.length,
                      itemBuilder: (_, i) => SongRow(
                        gone[i],
                        key: ValueKey('gone $i ${gone[i].id}'),
                        swipe: false,
                        links: false,
                        onTap: () => putBack([gone[i]]),
                        onHold: () => songMenu(context, gone[i]),
                        end: Padding(padding: const EdgeInsets.only(right: 10), child: Semantics(label: 'Put ${gone[i].title} back', button: true, excludeSemantics: true, onTap: () => putBack([gone[i]]), child: Choice('Put back', onTap: () => putBack([gone[i]]), room: 6))),
                      ),
                    ),
                  ],
                  SliverPadding(padding: EdgeInsets.only(top: picking ? bar : 16)),
                ],
              ]),
              if (picking) Positioned(left: 0, right: 0, bottom: 0, child: _bar(t)),
            ]),
          ),
        ),
      ),
    );
  }

  /// The song that is on stays: from which row on something can be done.
  int get _first => told?['playing'] == true ? 1 : 0;

  Widget _box(Tone t, List<Widget> children) => Container(
        margin: const EdgeInsets.fromLTRB(16, 0, 16, 12),
        padding: const EdgeInsets.all(16),
        decoration: BoxDecoration(color: t.panel, borderRadius: t.r(20)),
        child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 12, children: children),
      );

  /// What is not here yet, or how far it is.
  Widget _card(Tone t) {
    if (loads.on) {
      return _box(t, [
        Semantics(liveRegion: true, child: Text(loads.says, style: t.t1)),
        Semantics(
          label: 'Loaded',
          value: '${(loads.share * 100).round()} %',
          child: ClipRRect(
            borderRadius: BorderRadius.circular(3),
            child: SizedBox(height: 6, child: ColoredBox(color: t.tile, child: Align(alignment: Alignment.centerLeft, child: FractionallySizedBox(widthFactor: math.max(.01, loads.share), heightFactor: 1, child: ColoredBox(color: t.accent))))),
          ),
        ),
        Text('You can close this. They go on coming, and what has come stays.', style: t.t2),
        Big('Stop', loads.stop, height: 48),
      ]);
    }
    final here = missing, n = here.length, again = [for (final s in here) if (loads.wanted.contains(s.id)) s];
    final end = loads.says, held = '${told?['held'] ?? ''}';
    if (n == 0 && end.isEmpty) return const SizedBox(width: double.infinity);
    return _box(t, [
      if (end.isNotEmpty)
        Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [
          Padding(padding: const EdgeInsets.only(top: 14), child: Glyph(loads.left > 0 ? 'alert' : 'check', size: 20, color: loads.left > 0 ? t.muted : t.lit)),
          Expanded(child: Padding(padding: const EdgeInsets.symmetric(vertical: 13), child: Semantics(liveRegion: true, child: Text(end, style: t.t1)))),
          Tap('close', 'Close the message', loads.read, size: 18, color: t.muted, box: 48),
        ]),
      if (n > 0 && end.isEmpty)
        Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 4, children: [
          Text(n == 1 ? 'One song is not on this phone yet' : '$n songs are not on this phone yet', style: t.t1),
          Text(held.isEmpty ? 'Automix can mix a song once Rillune has loaded and heard it.' : held, style: t.t2),
        ]),
      if (again.isNotEmpty)
        Big('Try again', () => load(again), on: true, height: 48)
      else if (n > 0)
        Big(n > 100 ? 'Load the next 100 songs' : n == 1 ? 'Load the missing song' : 'Load $n missing songs', () => load(here), on: true, height: 48),
    ]);
  }

  /// What is said of a song after its artist.
  String _says(Map row, String id) {
    final now = loads.now;
    if (now != null && now.$1 == id) return now.$2 >= .005 ? 'loading, ${(now.$2 * 100).floor()} %' : 'loading';
    return switch (row['can']) {
      'never' => '${row['why']}',
      'load' => 'not on this phone',
      _ => '${row['facts']}'.isNotEmpty ? '${row['facts']}' : row['known'] == true ? '' : 'not heard yet',
    };
  }

  Widget _row(Tone t, int i, Map row) {
    final s = _of(row), stays = i < _first;
    // Only the row whose song is on its way is drawn anew with it.
    return ListenableBuilder(
      key: ValueKey('$i ${s.id}'),
      listenable: Changed(loads, () => (_says(row, s.id), loads.on)),
      builder: (context, _) => SongRow(
        s,
        swipe: false,
        facts: _says(row, s.id),
        ticked: chosen == null || stays ? null : chosen!.contains(s.id),
        onTap: () => chosen == null ? play(i) : stays ? null : choose(s.id),
        onHold: () => stays ? songMenu(context, s, playing: true) : choose(s.id),
        end: chosen != null || stays
            ? const SizedBox(width: 14, height: 48)
            : Row(mainAxisSize: MainAxisSize.min, children: [
                if (loads.now?.$1 == s.id)
                  SizedBox.square(dimension: 48, child: Center(child: Ring(loads.now!.$2, size: 24)))
                else if (row['can'] == 'load' && !loads.on)
                  Tap('download', 'Load ${s.title}', () => load([s]), size: 20, color: t.muted, box: 48),
                Tap('close', 'Discard ${s.title}', () => discard([s]), size: 18, color: t.muted, box: 48),
              ]),
      ),
    );
  }

  Widget _bar(Tone t) {
    final picked = [for (final s in songs) if (chosen!.contains(_of(s).id)) s], some = picked.isNotEmpty;
    final get = [for (final s in picked) if (s['can'] == 'load') _of(s)];
    final buttons = [
      ListenableBuilder(listenable: loads, builder: (_, _) => Big('Load onto this phone', get.isEmpty || loads.on ? null : () => load(get), on: true, height: 48)),
      Big('Discard', some ? () => discard([for (final s in picked) _of(s)]) : null, height: 48),
    ];
    return Container(
      padding: EdgeInsets.fromLTRB(16, 4, 16, 12 + MediaQuery.paddingOf(context).bottom),
      decoration: BoxDecoration(color: t.raised, borderRadius: const BorderRadius.vertical(top: Radius.circular(24)), boxShadow: t.shadow()),
      child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        Row(children: [
          Expanded(child: Text(some ? plural(picked.length, 'song') : 'Choose songs', style: t.t1)),
          Press(onTap: () => setState(() => chosen = null), label: 'Clear', child: SizedBox(height: 48, child: Padding(padding: const EdgeInsets.symmetric(horizontal: 8), child: Center(widthFactor: 1, child: Text('Clear', style: t.t1.copyWith(color: t.lit)))))),
        ]),
        if (MediaQuery.textScalerOf(context).scale(14) > 17.4) Column(spacing: 8, children: buttons) else Row(spacing: 8, children: [Expanded(flex: 3, child: buttons[0]), Expanded(flex: 2, child: buttons[1])]),
      ]),
    );
  }
}
