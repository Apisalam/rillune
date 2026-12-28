/// How the song that is on goes over into the next, and what the listener can do about it.
/// The core plans and plays it (rillune_core::mix); this only shows it and asks.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'decks.dart';
import 'dj_set.dart';
import 'pages.dart' show large;
import 'parts.dart';
import 'player.dart';
import 'queue.dart';
import 'settings.dart' show PlayingSettings;
import 'tone.dart';

void openMix(BuildContext context) => Navigator.of(context, rootNavigator: true).push(page(const MixScreen()));

/// What comes is put in an order that mixes well. The playlist it came from is not touched.
Future<void> orderForMixing() async {
  if (await App.it.act('dj_mix_ask', {'ask': 'order'}) != null) {
    App.it.say('What comes next is in an order for mixing. Songs Rillune has not listened to, and TIDAL\'s, come last.');
  }
}

class MixScreen extends StatefulWidget {
  const MixScreen({super.key});
  @override
  State<MixScreen> createState() => _MixState();
}

class _MixState extends State<MixScreen> {
  final p = App.it.playing;
  Map? told;
  String error = '';
  DateTime at = DateTime.now();
  bool asking = false, again = false;

  @override
  void initState() {
    super.initState();
    p.addListener(read);
    read();
  }

  @override
  void dispose() {
    p.removeListener(read);
    super.dispose();
  }

  /// The player speaks every second while a song plays, and at once when something happens.
  Future<void> read() async {
    if (asking) {
      again = true;
      return;
    }
    asking = true;
    do {
      again = false;
      try {
        final got = await App.it.ask('dj_mix') as Map;
        if (!mounted) return;
        setState(() {
          told = got;
          error = '';
          at = DateTime.now();
        });
      } catch (e) {
        if (!mounted) return;
        setState(() => error = '$e');
      }
    } while (again);
    asking = false;
  }

  Map? get mix => told?['mix'] as Map?;
  double _n(String key) => (mix?[key] as num? ?? 0).toDouble();
  double get passed => p.playing && !p.loading ? DateTime.now().difference(at).inMilliseconds / 1000 : 0;
  bool get running => mix?['running'] == true;

  /// While both are heard, how far it is; before, how many seconds are left until then.
  double get done => (_n('done') + passed / math.max(.1, _n('seconds'))).clamp(0, 1);
  double get wait => math.max(0, _n('starts_in') - passed);

  /// Where the picture is heard now.
  double get place => (running ? _n('begins') + _n('takes') * done : _n('begins') - wait / math.max(.1, _n('length'))).clamp(0, 1);

  String get left {
    if (!running) return '${mix?['words']}, in ${clock(wait.ceil())}';
    final beats = _n('beats');
    if (beats == 0) return '${(_n('seconds') * (1 - done)).ceil()} s left';
    final n = (beats * (1 - done)).ceil();
    return '${plural(n, 'beat')} left';
  }

  Future<void> ask(String what) async {
    if (await App.it.act('dj_mix_ask', {'ask': what}) == null) return;
    // The engine does it at its next look, a moment later.
    await Future<void>.delayed(const Duration(milliseconds: 180));
    if (mounted) await read();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, side = lying(context);
    final from = '${told?['from'] ?? ''}';
    final head = SizedBox(
      height: 52,
      child: Row(children: [
        const SizedBox(width: 12),
        Tap('chevron-down', 'Close', () => Navigator.maybePop(context), size: 24),
        Expanded(child: Semantics(header: true, child: Text(from.isEmpty ? 'The mix' : from, textAlign: TextAlign.center, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1))),
        if (side) Tap('queue', 'The set', () => openSet(context), size: 24),
        Tap('more', 'More', () => sheet<void>(context, title: 'The mix', (c) => SingleChildScrollView(
              child: Column(mainAxisSize: MainAxisSize.min, children: [
                acts([
                  Act('sort', 'Order for mixing', orderForMixing),
                  Act('download', 'The set', () => openSet(context), note: 'What is on this phone'),
                  Act('queue', 'Queue', () => queueSheet(context)),
                  Act('decks', 'Mix by hand on the decks', () => openDecks(context, withQueue: true)),
                  Act('settings', 'Automix in Settings', () => Navigator.of(context).push(page(const PlayingSettings()))),
                ]),
                Padding(
                  padding: const EdgeInsets.fromLTRB(22, 0, 22, 18),
                  child: Text('The order changes only what plays next, never the playlist. TIDAL\'s songs are never analysed, mixed or kept: they play as they are.', style: c.tone.t2),
                ),
              ]),
            )), size: 24),
        const SizedBox(width: 12),
      ]),
    );
    return Material(
      color: t.page,
      child: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: BoxConstraints(maxWidth: side ? 900 : 560),
            child: Column(children: [
              head,
              Expanded(child: told == null ? (error.isEmpty ? const Waiting() : SingleChildScrollView(child: Failed(error, read))) : side ? _side(t) : _tall(t)),
            ]),
          ),
        ),
      ),
    );
  }

  Widget _tall(Tone t) => LayoutBuilder(builder: (context, box) {
        final grown = math.max(1.0, MediaQuery.textScalerOf(context).scale(14) / 14), close = box.maxHeight < 700;
        final wave = close ? 72.0 : 104.0, pad = close ? 14.0 : 24.0;
        // What is left beside everything else is the covers'.
        final rest = wave + 78 + (_stacked(context) ? 108 : 50) + (close ? 16 : 34) + 108 * grown + pad * 4.2 + 56;
        final high = (box.maxHeight - rest).clamp(92.0, wide(context) ? 400.0 : 300.0);
        return Column(children: [
          Expanded(
            child: SingleChildScrollView(
              child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
                SizedBox(height: close ? 4 : 22),
                Center(child: _covers(t, math.min(high, box.maxWidth * 300 / 412))),
                SizedBox(height: pad),
                Padding(padding: const EdgeInsets.symmetric(horizontal: 28), child: _names(t)),
                SizedBox(height: close ? 8 : 22),
                if (mix != null) Padding(padding: const EdgeInsets.symmetric(horizontal: 28), child: _wave(t, wave)),
                SizedBox(height: pad),
                _keys(),
                const SizedBox(height: 12),
              ]),
            ),
          ),
          Padding(padding: EdgeInsets.fromLTRB(28, 4, 28, close ? 12 : 34), child: Column(spacing: 8, crossAxisAlignment: CrossAxisAlignment.stretch, children: [_asks(), Big('The set', () => openSet(context), icon: 'queue', height: 48)])),
        ]);
      });

  Widget _side(Tone t) => LayoutBuilder(
        builder: (_, box) => Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 12),
          child: Row(spacing: 24, children: [
            Expanded(child: Center(child: _covers(t, math.min(box.maxHeight - 16, (box.maxWidth - 72) / 2 * 300 / 412)))),
            Expanded(
              child: Column(children: [
                Expanded(child: Center(child: SingleChildScrollView(child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 8, children: [_names(t), if (mix != null) _wave(t, 60), _keys(60)])))),
                const SizedBox(height: 8),
                _asks(),
              ]),
            ),
          ]),
        ),
      );

  Track? get now => (mix?['old'] as Map?)?.cast<String, dynamic>() ?? p.track;
  Track? get next => (mix?['new'] as Map?)?.cast<String, dynamic>();

  /// The one that goes behind the one that comes, on a field of 412 by 300.
  Widget _covers(Tone t, double high) {
    final k = high / 300, a = now, b = next;
    Widget one(Track s, double size, double round, double turn, [bool shade = true]) => Transform.rotate(
          angle: turn * math.pi / 180,
          child: DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(round * k), boxShadow: shade ? t.shadow(1.2) : null), child: Cover(large(s.art), size: size * k, radius: round * k)),
        );
    return AnimatedSwitcher(
      duration: t.calm,
      child: SizedBox(
        key: ValueKey('${a?.id} ${b?.id}'),
        width: 412 * k,
        height: high,
        child: b == null
            ? Center(child: a == null ? null : one(a, 256, 24, 0))
            : Stack(clipBehavior: Clip.none, children: [
                if (a != null) Positioned(left: 14 * k, top: 26 * k, child: Opacity(opacity: .75, child: one(a, 232, 22, -5, false))),
                Positioned(right: 14 * k, top: 14 * k, child: one(b, 256, 24, 3)),
              ]),
      ),
    );
  }

  Widget _names(Tone t) {
    final a = now, b = next, quiet = t.body.copyWith(color: t.muted);
    final big = t.big(30).copyWith(height: 36 / 30, letterSpacing: -.6);
    if (b != null) {
      return SongNames(b, title: big, by: quiet, lines: 2, says: '${a?.title ?? ''} goes into ', above: Text('${a?.title ?? ''} goes into', maxLines: 1, overflow: TextOverflow.ellipsis, style: quiet));
    }
    return MergeSemantics(
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 2, children: [
        ...[
          if (a != null) Text(a.title, maxLines: 2, overflow: TextOverflow.ellipsis, style: big),
          Text('${told?['why'] ?? ''}', style: quiet),
        ],
      ]),
    );
  }

  Widget _wave(Tone t, double high) {
    final m = mix!, small = t.t2.copyWith(color: t.faint).merge(t.digits);
    List<int> of(String key) => [for (final v in m[key] as List) (v as num).toInt()];
    return Column(children: [
      Semantics(
        image: true,
        label: running ? 'Both songs are heard' : 'Where the two songs will meet',
        child: SizedBox(
          height: high * 92 / 104,
          width: double.infinity,
          child: Moving.drawn((_, tick) => CustomPaint(painter: _MeetPainter(of('old_wave'), of('new_wave'), () => place, tick, t.muted, t.accent, t.text, t.light))),
        ),
      ),
      SizedBox(height: high * 12 / 104),
      Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 16, children: [
        Expanded(child: Moving.drawn((_, tick) => ListenableBuilder(listenable: Changed(tick, () => left), builder: (_, _) => Text(left, maxLines: 3, overflow: TextOverflow.ellipsis, style: small)), fps: 4)),
        if ('${m['facts']}'.isNotEmpty) ConstrainedBox(constraints: BoxConstraints(maxWidth: MediaQuery.sizeOf(context).width * (lying(context) ? .2 : .42)), child: Text('${m['facts']}', textAlign: TextAlign.end, style: small)),
      ]),
    ]);
  }

  Widget _keys([double box = 78]) => ListenableBuilder(
        listenable: p.turned,
        builder: (_, _) => Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 22, children: [
          Tap('previous', 'Previous', () => App.it.act('previous'), size: 30, box: 54),
          Go(p.playing ? 'pause' : 'play-solid', p.playing ? 'Pause' : 'Play', () => App.it.act('toggle'), box: box, size: box * .43),
          Tap('next', 'Next', () => App.it.act('next'), size: 30, box: 54),
        ]),
      );

  bool _stacked(BuildContext context) => !lying(context) && MediaQuery.textScalerOf(context).scale(14) > 17.4;

  /// What can be asked just now. Two songs that follow each other cleanly are not to be kept
  /// apart, and with Automix off there is only one thing to ask.
  Widget _asks() {
    final all = [
      if (told?['on'] != true)
        ('Turn Automix on', () async {
          await App.it.set('automix', true);
          await read();
        })
      else if (running) ...[('Stay on this one', () => ask('stay')), ('Skip ahead', () => ask('skip_ahead'))]
      else if (mix != null) ...[if (mix!['clean'] != true) ('Not this time', () => ask('not_this_time')), ('Go over now', () => ask('now'))],
    ];
    if (all.isEmpty) return const SizedBox();
    final buttons = [for (final (label, act) in all) Big(label, act, height: 50)];
    // Large letters need the whole width.
    if (_stacked(context)) return Column(spacing: 8, children: buttons);
    return Row(spacing: 10, children: [for (final b in buttons) Expanded(child: b)]);
  }
}

/// Both songs as they are heard, the one going and the other coming, and where it is now.
class _MeetPainter extends CustomPainter {
  _MeetPainter(this.old, this.now, this.place, Listenable tick, this.going, this.coming, this.line, this.light) : super(repaint: Changed(tick, () => _step(place())));

  /// As fine as the line is seen to move: about a dot of the screen.
  static int _step(double place) => (place * 1000).round();
  int drawn = -1;
  final List<int> old, now;
  final double Function() place;
  final Color going, coming, line;
  final bool light;
  @override
  void paint(Canvas canvas, Size size) {
    final at = place();
    drawn = _step(at);
    final step = size.width / math.max(1, old.length), wide = step * .6, middle = size.height / 2, most = size.height * 64 / 92;
    // Where both stand in one place, both are seen.
    for (final (bars, color, blend) in [(old, going, BlendMode.srcOver), (now, coming, light ? BlendMode.multiply : BlendMode.screen)]) {
      final ink = Paint()
        ..color = color
        ..blendMode = blend;
      // As one shape: each time something is blended the whole screen is read back.
      final all = Path();
      for (final (i, v) in bars.indexed) {
        if (v <= 0) continue;
        final h = math.max(wide, most * v / 100);
        all.addRRect(RRect.fromRectAndRadius(Rect.fromLTWH(i * step, middle - h / 2, wide, h), Radius.circular(wide / 2)));
      }
      canvas.drawPath(all, ink);
    }
    canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromLTWH((size.width - 4) * at, 0, 4, size.height), const Radius.circular(2)), Paint()..color = line);
  }

  @override
  bool shouldRepaint(_MeetPainter o) => o.drawn != _step(place()) || !listEquals(o.old, old) || !listEquals(o.now, now) || o.coming != coming || o.going != going || o.line != line;
}
