import 'dart:async';

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'dj_mix.dart';
import 'pages.dart';
import 'parts.dart';
import 'player.dart';
import 'songs.dart';
import 'tone.dart';

Future<void> queueSheet(BuildContext context) async {
  final list = tracksOf(await App.it.act('queue'));
  if (!context.mounted) return;
  await sheet<void>(context, height: .88, (c) => _Queue(list));
}

class _Queue extends StatefulWidget {
  const _Queue(this.list);
  final List<Track> list;
  @override
  State<_Queue> createState() => _QueueState();
}

class _QueueState extends State<_Queue> {
  late List<Track> list = widget.list;
  final p = App.it.playing;
  bool before = false;

  /// What is known of each song for mixing, while Automix is on.
  Map<String, String> facts = {};
  String known = '';

  @override
  void initState() {
    super.initState();
    known = '${p.track?.id} ${p.index} ${p.length} ${p.shuffle}';
    p.addListener(follow);
    learn();
  }

  @override
  void dispose() {
    p.removeListener(follow);
    super.dispose();
  }

  Future<void> follow() async {
    final now = '${p.track?.id} ${p.index} ${p.length} ${p.shuffle}';
    if (now == known) return;
    known = now;
    await read();
  }

  Future<void> read() async {
    final got = tracksOf(await App.it.act('queue'));
    if (mounted) setState(() => list = got);
    await learn();
  }

  /// Tempo and key, as far as they are known. TIDAL's songs are said to be left alone.
  Future<void> learn() async {
    if (App.it.settings['automix'] != true || list.isEmpty) return;
    final of = list;
    try {
      final rows = mapsOf(await App.it.ask('dj_mix_rows'));
      if (!mounted || rows.length != of.length) return;
      setState(() => facts = {for (final (i, r) in rows.indexed) of[i].id: r['mixes'] == false ? 'never mixed' : '${r['facts']}'});
    } catch (_) {}
  }

  Future<void> save() async {
    final name = await askName(context, 'Save as playlist', 'My queue');
    if (name == null) return;
    final id = await App.it.act('playlist_save', {'name': name, 'tracks': list});
    if (id is! int) return;
    App.it.changed();
    App.it.say('Saved ${plural(list.length, 'song')}', 'Open', () => App.it.open(Place.playlist(id, name)));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, at = p.index.clamp(-1, list.length - 1);
    final s = at >= 0 && at < list.length ? list[at] : p.track;
    final first = before ? 0 : at + 1, shown = list.length - first;
    final left = list.skip(at + 1).fold(p.duration - p.position, (a, x) => a + x.seconds);
    final ends = DateTime.now().add(Duration(seconds: left.isFinite ? left.round() : 0));
    final until = '${'${ends.hour}'.padLeft(2, '0')}:${'${ends.minute}'.padLeft(2, '0')}';
    void remove(int i, Track x) {
      HapticFeedback.lightImpact();
      setState(() => list = list.without([i]));
      App.it.act('queue_remove', {'index': i});
      App.it.say('Removed from the queue', 'Undo', () async {
        await App.it.act('queue_next', {'tracks': [x]});
        await App.it.act('queue_move', {'from': p.index + 1, 'to': i});
        await read();
      });
    }

    Widget row(int k) {
      final i = first + k, x = list[i], on = i == at;
      final swiped = Dismissible(
        key: ValueKey('${x.id} $i ${list.length}'),
        direction: on ? DismissDirection.none : DismissDirection.endToStart,
        dismissThresholds: const {DismissDirection.endToStart: .32},
        onDismissed: (_) => remove(i, x),
        background: Container(
          color: t.danger,
          alignment: Alignment.centerRight,
          padding: const EdgeInsets.only(right: 24),
          child: Row(mainAxisSize: MainAxisSize.min, spacing: 8, children: [Glyph('trash', size: 20, color: t.page), Text('Remove', style: t.t1.copyWith(color: t.page))]),
        ),
        child: ColoredBox(
          color: t.panel,
          child: SongRow(
            x,
            facts: facts[x.id] ?? '',
            swipe: false,
            onTap: () => App.it.act('select', {'index': i}),
            onHold: () => songMenu(context, x, playing: true),
            end: ReorderableDragStartListener(index: k, child: Semantics(label: 'Move', child: SizedBox(width: 50, height: 50, child: Center(child: Glyph('drag', size: 20, color: t.faint))))),
          ),
        ),
      );
      // A swipe is not there for whoever listens to the screen: the same, as an action.
      return on ? swiped : Semantics(customSemanticsActions: {CustomSemanticsAction(label: 'Remove from the queue'): () => remove(i, x)}, child: swiped);
    }

    // What is on and how much is to come: above the list, or on a phone held sideways its first part.
    final top = Column(children: [
      if (s != null)
        Container(
          margin: const EdgeInsets.symmetric(horizontal: 12),
          padding: const EdgeInsets.fromLTRB(16, 14, 14, 12),
          decoration: BoxDecoration(color: t.box, borderRadius: t.r(28)),
          child: Column(spacing: 10, children: [
            Row(spacing: 14, children: [
              Cover(s.art, size: 70, radius: 20),
              Expanded(
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                  Text('Now', style: t.h3.copyWith(color: t.onBox.withValues(alpha: .86))),
                  Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.h2.copyWith(color: t.onBox)),
                  Text(s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2.copyWith(color: t.onBox.withValues(alpha: .86))),
                ]),
              ),
              ValueListenableBuilder(valueListenable: current, builder: (_, now, _) => Bars(size: 24, on: now.$2)),
            ]),
            ListenableBuilder(listenable: Now.it, builder: (_, _) => Moving.drawn((_, tick) => Tide(levels: Now.it.outline, share: () => p.share, tick: tick, height: 26, knob: false, onSeek: (v) => App.it.act('seek', {'to': v * p.duration}), label: (v) => clock(v * p.duration)), fps: 6)),
          ]),
        ),
      Padding(
        padding: const EdgeInsets.fromLTRB(20, 10, 14, 2),
        child: Row(children: [
          Expanded(
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Text(before ? 'All of it' : 'Next', style: t.t1),
              Text(list.length - at - 1 <= 0 ? 'Nothing more' : '${plural(list.length - at - 1, 'song')}, until $until', style: t.t2),
            ]),
          ),
        ]),
      ),
    ]);
    final sideways = low(context);
    return Column(children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(22, 0, 8, 6),
        child: Row(children: [
          Expanded(child: Semantics(header: true, child: Text('Queue', style: t.h2.copyWith(fontSize: 22)))),
          ListenableBuilder(listenable: p, builder: (_, _) => Tap(p.smart ? 'smart-shuffle' : 'shuffle', p.smart ? 'Smart Shuffle' : 'Shuffle', () => App.it.act('shuffle'), on: p.shuffle)),
          Tap('more', 'More', () => sheet<void>(context, (c) => acts([
                Act('new-playlist', 'Add all to a playlist', () => addSheet(context, list)),
                if (App.it.settings['automix'] == true && list.length - at > 2)
                  Act('sort', 'Order for mixing', () async {
                    await orderForMixing();
                    // The engine has done it a moment later, and nothing else says so.
                    await Future<void>.delayed(const Duration(milliseconds: 250));
                    await read();
                  }, note: 'Not the playlist'),
                Act('history', before ? 'Hide what was on' : 'Show what was on', () => setState(() => before = !before)),
                Act('trash', 'Clear the queue', () async {
                  final had = list, from = p.index, played = p.playing;
                  if (await App.it.act('queue_clear') == null) return;
                  if (had.isNotEmpty) {
                    App.it.say('The queue is empty', 'Undo', () async {
                      await App.it.act('play', {'tracks': had, 'index': from.clamp(0, had.length - 1)});
                      if (!played) await App.it.act('pause');
                    });
                  }
                  if (context.mounted) Navigator.pop(context);
                }, danger: true),
              ]))),
        ]),
      ),
      if (!sideways) top,
      Expanded(
        child: shown <= 0
            ? SingleChildScrollView(child: Column(children: [if (sideways) top, Nothing('The queue ends here', App.it.settings['autoplay'] == true ? 'Songs like it come when it does.' : 'Songs you add to the queue stand here.', icon: 'queue', small: true)]))
            : ReorderableListView.builder(
                buildDefaultDragHandles: false,
                padding: const EdgeInsets.only(bottom: 8),
                header: sideways ? top : null,
                itemCount: shown,
                itemBuilder: (_, k) => KeyedSubtree(key: ValueKey('row ${list[first + k].id} ${first + k}'), child: row(k)),
                proxyDecorator: (child, _, _) => Transform.rotate(angle: -.018, child: Material(color: t.raised, borderRadius: t.r(22), clipBehavior: Clip.antiAlias, elevation: t.plain ? 0 : 12, child: child)),
                onReorderStart: (_) => HapticFeedback.mediumImpact(),
                onReorderItem: (from, to) {
                  final a = first + from, b = first + to;
                  setState(() {
                    list = [...list];
                    list.insert(b, list.removeAt(a));
                  });
                  unawaited(App.it.act('queue_move', {'from': a, 'to': b}));
                },
              ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(14, 6, 14, 14),
        child: Row(spacing: 8, children: [
          Expanded(child: Big('What was on', () {
            Navigator.pop(context);
            App.it.open(Place.history());
          }, icon: 'history', height: 50)),
          Expanded(child: Big('Save', list.isEmpty ? null : save, icon: 'new-playlist', height: 50)),
        ]),
      ),
    ]);
  }
}
