/// Two decks: the page where the listener mixes by hand. What sounds is the core's
/// (rillune_core::mix::decks); here it is shown and asked for.
library;

import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui show PointMode;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'parts.dart';
import 'songs.dart';
import 'tone.dart';

const sideNames = ['left', 'right'];

/// To the decks as they were left; [on] puts a song on one of them, and [withQueue] the song
/// that plays and the one after it.
Future<void> openDecks(BuildContext context, {Track? on, int? side, bool withQueue = false}) async {
  final nav = Navigator.of(context, rootNavigator: true);
  if (await App.it.act('decks_open', {'track': ?on, 'side': ?side, if (withQueue) 'with': true}) == null) return;
  if (Desk.it.shown) return Desk.it.look();
  await nav.push<void>(page(const DecksScreen()));
}

/// What is drawn of a song, read once for each time it is put on a deck.
class Drawn {
  Drawn(this.shape, Map m)
      : ring = _of(m['ring']),
        wave = _of(m['wave']),
        bars = Float32List.fromList([for (final b in m['bars'] as List? ?? const []) (b as num).toDouble()]);
  static Uint8List _of(dynamic all) => Uint8List.fromList([for (final v in all as List? ?? const []) (v as num).toInt()]);
  final String shape;

  /// How loud it is all the way round the disc, and for each sixteenth of a second, 0 to 100;
  /// and where its bars begin, in seconds.
  final Uint8List ring, wave;
  final Float32List bars;
}

/// One side, as the core said last.
class DeckNow {
  DeckNow(this.m);
  final Map m;
  Track? get track => (m['track'] as Map?)?.cast<String, dynamic>();
  bool get there => track != null;
  bool get loading => m['loading'] == true;
  bool get ready => there && !loading;
  bool get playing => m['playing'] == true;
  bool get inStep => m['in_step'] == true;
  bool get canStep => m['can_step'] == true;
  double _n(String key) => (m[key] as num? ?? 0).toDouble();
  double? get fetching => (m['fetching'] as num?)?.toDouble();
  double get length => _n('length');
  double get bpm => _n('bpm');
  double get own => _n('own');
  double get rate => own > 0 && bpm > 0 ? bpm / own : 1;
  String get key => '${m['key'] ?? ''}';
  String get back => '${m['back'] ?? ''}';
  List<double> get bands => [for (final b in m['bands'] as List? ?? const [0, 0, 0]) (b as num).toDouble()];
  List<Map> get marks => mapsOf(m['marks']);
  String get title => track?.title ?? '';
}

/// The decks while they are shown. They are asked five times a second while something moves, for
/// a moment after a press, and not at all otherwise: between two answers the places go on by themselves.
class Desk extends ChangeNotifier {
  Desk._();
  static final it = Desk._();
  Map told = const {};
  List<DeckNow> sides = [DeckNow(const {}), DeckNow(const {})];
  final drawn = <Drawn?>[null, null];

  /// Raised with every answer, for what draws a place and nothing else.
  final placed = ValueNotifier<int>(0);
  final _clock = Stopwatch()..start();
  int _at = 0, _until = 0, _said = -1;
  Beat? _beat;
  bool shown = false, _asking = false, _again = false;

  /// Where a wave is pulled to while a finger is on it.
  final pulled = <double?>[null, null];

  bool get on => told['on'] == true;
  bool get opening => told['opening'] == true;
  String get trouble => '${told['trouble'] ?? ''}';
  bool get playing => sides.any((d) => d.playing);
  bool get mixing => told['mixing'] != null;
  bool get canMix => told['can_mix'] == true;
  String get plan => '${told['plan'] ?? ''}';
  int? get into => (told['into'] as num?)?.toInt();
  int get heard => (told['heard'] as num? ?? 0).toInt();
  int get out => (told['out'] as num? ?? 0).toInt();
  double get fade => held('fade') ?? (told['fade'] as num? ?? 0).toDouble();
  double band(int side, int n) => held('band $side $n') ?? sides[side].bands.elementAtOrNull(n) ?? 0;
  double tempo(int side) => held('tempo $side') ?? sides[side].rate;
  bool get _moves => opening || mixing || sides.any((d) => d.playing || d.loading);

  double place(int side) {
    final d = sides[side], at = pulled[side];
    if (at != null) return at;
    final gone = d.playing ? (_clock.elapsedMilliseconds - _at) / 1000 * d.rate : 0.0;
    return (d._n('position') + gone).clamp(0, math.max(0, d.length)).toDouble();
  }

  double share(int side) => sides[side].length > 0 ? (place(side) / sides[side].length).clamp(0, 1) : 0;

  void begin() {
    shown = true;
    _said = -1;
    _until = 0;
    _again = false;
    App.it.playing.turned.addListener(look);
    look();
  }

  void end() {
    shown = false;
    App.it.playing.turned.removeListener(look);
    _beat?.end();
    _beat = null;
    for (final t in _later.values) {
      t.$1?.cancel();
    }
    _later.clear();
    _held.clear();
    pulled.fillRange(0, 2, null);
    drawn.fillRange(0, 2, null);
    told = const {};
    sides = [DeckNow(const {}), DeckNow(const {})];
  }

  /// Songs, what is pressed and what is set. The place is not of it.
  static String _look(Map m) => '${{...m, 'sides': [for (final s in mapsOf(m['sides'])) {...s, 'position': 0, 'drawn': 0, 'track': '${(s['track'] as Map?)?['id']}'}]}}';

  Future<void> look() async {
    if (!shown) return;
    if (_asking) {
      _again = true;
      return;
    }
    _asking = true;
    try {
      final got = await App.it.ask('decks_state', {'seen': [for (final d in drawn) d?.shape ?? '']});
      if (shown && got is Map) _take(got);
    } catch (_) {
    } finally {
      _asking = false;
    }
    if (_again && shown) {
      _again = false;
      unawaited(look());
    }
  }

  void _take(Map got) {
    final was = told, now = [for (final s in mapsOf(got['sides'])) DeckNow(s)];
    if (now.length != 2) return;
    told = got;
    sides = now;
    _at = _clock.elapsedMilliseconds;
    for (final (i, d) in now.indexed) {
      final shape = '${d.m['shape'] ?? ''}';
      if (d.m['drawn'] is Map) {
        drawn[i] = Drawn(shape, d.m['drawn'] as Map);
      } else if (shape != drawn[i]?.shape) {
        drawn[i] = null;
      }
    }
    final said = got['said'] as List? ?? const [0, ''], n = (said.first as num).toInt();
    if (_said >= 0 && n > _said && '${said.last}'.isNotEmpty) App.it.say('${said.last}');
    _said = n;
    placed.value++;
    if (_look(was) != _look(got)) notifyListeners();
    _pace();
  }

  void _pace() {
    final wanted = shown && (_moves || _clock.elapsedMilliseconds < _until);
    if (wanted) {
      _beat ??= Beat(const Duration(milliseconds: 200), look);
    } else {
      _beat?.end();
      _beat = null;
    }
  }

  Future<void> ask(String what, [int? side, Map<String, dynamic> more = const {}]) async {
    _until = _clock.elapsedMilliseconds + 1200;
    await App.it.act('decks_do', {'ask': what, 'side': ?side, ...more});
    // The table does it at its next look, a moment later.
    await Future<void>.delayed(const Duration(milliseconds: 60));
    await look();
    _pace();
  }

  /// What is turned by hand is seen at once, and stays there until the core has it as well.
  final _held = <String, (double, int)>{};
  double? held(String key) {
    final h = _held[key];
    if (h != null && _clock.elapsedMilliseconds - h.$2 < 600) return h.$1;
    _held.remove(key);
    return null;
  }

  /// A finger moves more often than anybody hears: at most twenty of it a second are told, and
  /// always the last one.
  final _later = <String, (Timer?, int)>{};
  void turn(String key, double v, String what, [int? side, int? n]) {
    _held[key] = (v, _clock.elapsedMilliseconds);
    notifyListeners();
    void tell() {
      _later[key] = (null, _clock.elapsedMilliseconds);
      ask(what, side, {'v': v, 'n': ?n});
    }

    final last = _later[key];
    last?.$1?.cancel();
    final wait = last == null ? 0 : last.$2 + 50 - _clock.elapsedMilliseconds;
    wait <= 0 ? tell() : _later[key] = (Timer(Duration(milliseconds: wait), tell), last!.$2);
  }

  Future<void> load(Track s, [int? side]) async {
    _until = _clock.elapsedMilliseconds + 1200;
    await App.it.act('decks_load', {'track': s, 'side': ?side});
    await look();
    _pace();
  }
}

/// Tells what moves on the decks when to draw itself: with every picture of the screen while one
/// plays and is seen, a few times a second where the listener wants no motion, and otherwise only
/// when the core has said something.
class _Rolling extends StatefulWidget {
  const _Rolling(this.builder, {this.slow = false});
  final Widget Function(BuildContext, Listenable tick) builder;
  final bool slow;
  @override
  State<_Rolling> createState() => _RollingState();
}

class _RollingState extends State<_Rolling> with SingleTickerProviderStateMixin {
  final desk = Desk.it, tick = ValueNotifier<int>(0);
  late final Ticker ticker = createTicker((at) => tick.value = widget.slow ? at.inMilliseconds ~/ 125 : tick.value + 1);
  late final both = Listenable.merge([tick, desk.placed]);

  void check() {
    final run = desk.playing && context.tone.moves;
    if (run == ticker.isActive) return;
    run ? ticker.start() : ticker.stop();
  }

  @override
  void initState() {
    super.initState();
    desk.addListener(check);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    check();
  }

  @override
  void dispose() {
    desk.removeListener(check);
    ticker.dispose();
    tick.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => RepaintBoundary(child: widget.builder(context, both));
}

class DecksScreen extends StatefulWidget {
  const DecksScreen({super.key});
  @override
  State<DecksScreen> createState() => _DecksState();
}

class _DecksState extends State<DecksScreen> {
  final desk = Desk.it;
  String tab = 'Songs';
  bool leaving = false, was = false;

  @override
  void initState() {
    super.initState();
    desk.addListener(follow);
    desk.begin();
  }

  @override
  void dispose() {
    desk.removeListener(follow);
    desk.end();
    if (!leaving) App.it.act('decks_close');
    super.dispose();
  }

  /// Something else began to play, from a car or a voice: the decks are closed then.
  void follow() {
    if (desk.on) was = true;
    if (!was || desk.on || leaving || !mounted) return;
    leaving = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final route = mounted ? ModalRoute.of(context) : null;
      if (route != null && route.isActive) Navigator.of(context).removeRoute(route);
    });
  }

  Future<void> leave() async {
    if (desk.playing && !await sure(context, 'Leave the decks?', 'The music stops. Both songs stay on the decks, where they are now.', 'Leave', danger: false)) return;
    if (!mounted || leaving) return;
    leaving = true;
    // Silent at once, not only when the page has gone.
    unawaited(App.it.act('decks_close'));
    setState(() {});
    WidgetsBinding.instance.addPostFrameCallback((_) => mounted ? Navigator.of(context).pop() : null);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, size = MediaQuery.sizeOf(context), two = size.width >= 700 || lying(context);
    final head = Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8),
      child: Row(children: [
        Tap('arrow-back', 'Back', leave, box: 48),
        const SizedBox(width: 4),
        Semantics(header: true, child: Text('Decks', style: t.h2)),
        const SizedBox(width: 12),
        Expanded(
          child: ListenableBuilder(
            listenable: desk,
            builder: (_, _) => Text(desk.plan, textAlign: TextAlign.end, maxLines: 2, overflow: TextOverflow.ellipsis, style: t.t2),
          ),
        ),
        const SizedBox(width: 10),
      ]),
    );
    final trouble = ListenableBuilder(
      listenable: Changed(desk, () => desk.trouble),
      builder: (_, _) => desk.trouble.isEmpty
          ? const SizedBox(width: double.infinity)
          : Padding(
              padding: const EdgeInsets.fromLTRB(12, 0, 12, 10),
              child: Container(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
                decoration: BoxDecoration(color: t.panel, borderRadius: t.r(18)),
                child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [Text(desk.trouble, style: t.t1), Big('Try again', () async {
                  await App.it.act('decks_open');
                  await desk.look();
                }, height: 48)]),
              ),
            ),
    );
    final waves = Padding(
      padding: const EdgeInsets.fromLTRB(12, 0, 12, 10),
      child: ClipRRect(
        borderRadius: t.r(14),
        child: ColoredBox(color: t.panel, child: Column(children: [for (var i = 0; i < 2; i++) _Strip(i)])),
      ),
    );
    const cards = Padding(
      padding: EdgeInsets.symmetric(horizontal: 12),
      child: IntrinsicHeight(child: Row(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [Expanded(child: _Card(0)), Expanded(child: _Card(1))])),
    );
    final between = Padding(
      padding: const EdgeInsets.fromLTRB(20, 6, 20, 10),
      child: ListenableBuilder(
        listenable: Changed(desk, () => (desk.fade, desk.mixing, desk.canMix, desk.plan)),
        builder: (_, _) => Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
          _Turn(desk.fade, 'Fader between the two songs', _fadeSays, (v) => desk.turn('fade', v, 'fade')),
          Semantics(
            hint: desk.canMix || desk.plan.isEmpty ? null : desk.plan,
            child: Big(desk.mixing ? 'Stay where it is' : 'Mix it for me', desk.canMix ? () => desk.ask('mix') : null, on: true, height: 48),
          ),
        ]),
      ),
    );
    final tabs = Padding(padding: const EdgeInsets.fromLTRB(12, 0, 12, 8), child: Segments(const ['Songs', 'Sound', 'Marks'], tab, (n) => setState(() => tab = n)));
    final under = switch (tab) { 'Songs' => const _Songs(), 'Sound' => const _Sound(), _ => const _Marks() };
    final foot = SliverPadding(padding: EdgeInsets.only(bottom: 20 + MediaQuery.paddingOf(context).bottom));
    Widget scroll(List<Widget> slivers) => CustomScrollView(
          keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
          physics: const AlwaysScrollableScrollPhysics(parent: BouncingScrollPhysics()),
          slivers: [...slivers, foot],
        );
    return PopScope(
      canPop: leaving,
      onPopInvokedWithResult: (popped, _) => popped ? null : leave(),
      child: Material(
        color: t.page,
        child: SafeArea(
          bottom: false,
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 1180),
              child: Column(children: [
                head,
                Expanded(
                  child: two
                      ? Row(children: [
                          Expanded(child: scroll([one(trouble), one(waves), one(cards), one(between)])),
                          Expanded(child: scroll([one(tabs), under])),
                        ])
                      : Column(children: [
                          // The waves stay in sight where there is room for more than them.
                          if (size.height >= 640) waves,
                          Expanded(child: scroll([one(trouble), if (size.height < 640) one(waves), one(cards), one(between), one(tabs), under])),
                        ]),
                ),
              ]),
            ),
          ),
        ),
      ),
    );
  }
}

String _fadeSays(double v) => v.abs() < .01 ? 'Both alike' : v.abs() > .995 ? 'Only the ${sideNames[v > 0 ? 1 : 0]} deck' : '${(v.abs() * 100).round()} % to the ${sideNames[v > 0 ? 1 : 0]}';
String _bandSays(double v) => v.abs() < .01 ? 'As it is' : v > 0 ? '+${(v * 6).toStringAsFixed(1)} dB' : v <= -.995 ? 'Silent' : 'Down ${(-v * 100).round()} %';

/// A line that is turned, from -1 to 1, and goes back to its middle when it is pressed twice.
class _Turn extends StatefulWidget {
  const _Turn(this.value, this.label, this.say, this.to);
  final double value;
  final String label;
  final String Function(double) say;
  final void Function(double) to;
  @override
  State<_Turn> createState() => _TurnState();
}

class _TurnState extends State<_Turn> {
  Duration? last;
  Offset? down, first;
  void up(PointerUpEvent e) {
    if (down == null || (e.position - down!).distance > 10) {
      last = null;
      return;
    }
    final twice = last != null && e.timeStamp - last! < const Duration(milliseconds: 320) && (e.position - first!).distance < 40;
    last = twice ? null : e.timeStamp;
    first = e.position;
    if (!twice) return;
    HapticFeedback.selectionClick();
    // After the line itself has taken the press for a place on it.
    scheduleMicrotask(() => mounted ? widget.to(0) : null);
  }

  @override
  Widget build(BuildContext context) => Semantics(
        customSemanticsActions: {CustomSemanticsAction(label: 'Back to the middle'): () => widget.to(0)},
        child: Listener(
          onPointerDown: (e) => down = e.position,
          onPointerUp: up,
          child: Line(widget.value, low: -1, high: 1, middle: 0, label: widget.label, say: widget.say, onChanged: widget.to),
        ),
      );
}

/// The song from beat to beat round where it is, which is the line in the middle.
class _Strip extends StatelessWidget {
  const _Strip(this.side);
  final int side;

  /// So many seconds of the clock on the wall are seen.
  static const span = 8.0;

  @override
  Widget build(BuildContext context) {
    final desk = Desk.it, t = context.tone;
    return LayoutBuilder(builder: (_, box) {
      final w = math.max(1.0, box.maxWidth);
      return ListenableBuilder(
        listenable: Changed(desk, () => (desk.sides[side].title, desk.sides[side].ready, desk.drawn[side]?.shape ?? '', desk.sides[side].playing ? 0 : desk.place(side).round())),
        builder: (context, _) {
          final d = desk.sides[side], at = desk.place(side);
          void end() {
            final to = desk.pulled[side];
            if (to != null) desk.ask('seek', side, {'v': to}).whenComplete(() => desk.pulled[side] = null);
          }

          return Semantics(
            slider: true,
            enabled: d.ready,
            label: 'Place in the song on the ${sideNames[side]} deck',
            value: d.ready ? '${clock(at)} of ${clock(d.length)}' : 'Empty',
            increasedValue: d.ready ? 'A bar on' : null,
            decreasedValue: d.ready ? 'A bar back' : null,
            onIncrease: d.ready ? () => desk.ask('nudge', side, {'n': 1}) : null,
            onDecrease: d.ready ? () => desk.ask('nudge', side, {'n': -1}) : null,
            child: Pulled(
              behavior: HitTestBehavior.opaque,
              onHorizontalDragStart: d.ready ? (_) => desk.pulled[side] = desk.place(side) : null,
              onHorizontalDragUpdate: d.ready
                  ? (e) {
                      final from = desk.pulled[side];
                      if (from == null) return;
                      desk.pulled[side] = (from - e.delta.dx / w * span * d.rate).clamp(0, d.length);
                      desk.placed.value++;
                    }
                  : null,
              onHorizontalDragEnd: d.ready ? (_) => end() : null,
              onHorizontalDragCancel: d.ready ? end : null,
              child: SizedBox(
                height: 54,
                width: double.infinity,
                child: _Rolling((_, tick) => CustomPaint(painter: _WavePainter(side, tick, side == 0 ? t.lit : t.muted, t.text.withValues(alpha: .28), t.text))),
              ),
            ),
          );
        },
      );
    });
  }
}

class _WavePainter extends CustomPainter {
  _WavePainter(this.side, Listenable tick, this.ink, this.bar, this.line) : super(repaint: tick);
  final int side;
  final Color ink, bar, line;

  /// Used again for every picture: a new list sixty times a second is work for nothing.
  static Float32List _lines = Float32List(4096);

  @override
  void paint(Canvas canvas, Size size) {
    final desk = Desk.it, all = desk.drawn[side], d = desk.sides[side], middle = size.height / 2;
    if (all != null && d.ready) {
      final at = desk.place(side), wide = _Strip.span * d.rate, from = at - wide / 2, dot = size.width / wide;
      final first = math.max(0, (from * 16).floor()), last = math.min(all.wave.length, ((from + wide) * 16).ceil() + 1);
      if ((last - first) * 4 > _lines.length) _lines = Float32List((last - first) * 4);
      var n = 0;
      for (var i = first; i < last; i++) {
        final x = (i / 16 - from) * dot, h = math.max(1.0, (middle - 4) * all.wave[i] / 100);
        _lines[n++] = x;
        _lines[n++] = middle - h;
        _lines[n++] = x;
        _lines[n++] = middle + h;
      }
      canvas.drawRawPoints(ui.PointMode.lines, Float32List.sublistView(_lines, 0, n), Paint()
        ..color = ink
        ..strokeWidth = math.max(1.2, dot / 16 * .62));
      final mark = Paint()
        ..color = bar
        ..strokeWidth = 1.5;
      for (var i = _after(all.bars, from); i < all.bars.length && all.bars[i] < from + wide; i++) {
        final x = (all.bars[i] - from) * dot;
        canvas.drawLine(Offset(x, 2), Offset(x, size.height - 2), mark);
      }
    }
    canvas.drawRect(Rect.fromLTWH(size.width / 2 - 1, side == 0 ? 4 : 0, 2, size.height - 4), Paint()..color = line);
  }

  /// The first bar from there on.
  static int _after(Float32List bars, double from) {
    var (low, high) = (0, bars.length);
    while (low < high) {
      final m = (low + high) >> 1;
      bars[m] < from ? low = m + 1 : high = m;
    }
    return low;
  }

  @override
  bool shouldRepaint(_WavePainter o) => o.ink != ink || o.bar != bar || o.line != line || o.side != side;
}

/// A deck: the song that lies on it, how far it is, and what is done with it.
class _Card extends StatelessWidget {
  const _Card(this.side);
  final int side;
  @override
  Widget build(BuildContext context) {
    final desk = Desk.it, t = context.tone, name = sideNames[side];
    return ListenableBuilder(
      listenable: desk,
      builder: (context, _) {
        final d = desk.sides[side], s = d.track, tight = roomy(context) || MediaQuery.sizeOf(context).width < 350;
        final quiet = t.t2.merge(t.digits);
        return Container(
          padding: const EdgeInsets.fromLTRB(12, 6, 6, 10),
          decoration: BoxDecoration(color: t.panel, borderRadius: t.r(18)),
          child: Column(children: [
            Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: MergeSemantics(
                    child: Semantics(
                      label: 'On the $name deck',
                      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                        Text(s?.title ?? 'Nothing here', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1),
                        Text(s == null ? 'Load a song below' : s.artist, maxLines: s == null ? 2 : 1, overflow: TextOverflow.ellipsis, style: t.t2),
                      ]),
                    ),
                  ),
                ),
              ),
              if (s != null) Tap('close', 'Take ${s.title} off the $name deck', () => desk.ask('off', side), size: 16, color: t.muted, box: 48) else const SizedBox(width: 6, height: 48),
            ]),
            const SizedBox(height: 6),
            Padding(padding: const EdgeInsets.only(right: 6), child: FittedBox(fit: BoxFit.scaleDown, child: _Disc(side, 132))),
            const SizedBox(height: 8),
            if (s == null)
              Padding(
                padding: const EdgeInsets.only(right: 6),
                child: d.back.isEmpty ? const SizedBox(height: 48) : Semantics(label: 'Put ${d.back} back on the $name deck', button: true, excludeSemantics: true, onTap: () => desk.ask('back', side), child: Big('Put it back', () => desk.ask('back', side), height: 48)),
              )
            else if (d.loading)
              Padding(
                padding: const EdgeInsets.only(right: 6),
                child: ConstrainedBox(
                  constraints: const BoxConstraints(minHeight: 48),
                  child: Center(child: Text(d.fetching == null ? 'Getting it ready' : d.fetching! > 0 ? 'Loading onto this phone, ${(d.fetching! * 100).round()} %' : 'Loading onto this phone', textAlign: TextAlign.center, style: quiet)),
                ),
              )
            else
              Padding(
                padding: const EdgeInsets.only(right: 6),
                child: Flex(direction: tight ? Axis.vertical : Axis.horizontal, mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
                  Flexible(
                    flex: tight ? 0 : 1,
                    child: Semantics(
                      label: [if (d.bpm > 0) '${d.bpm.toStringAsFixed(1)} beats a minute', if (d.key.isNotEmpty) 'key ${d.key}'].join(', '),
                      excludeSemantics: true,
                      child: Text([if (d.bpm > 0) d.bpm.toStringAsFixed(1), if (d.key.isNotEmpty) d.key].join(' · '), maxLines: 1, overflow: TextOverflow.ellipsis, style: quiet),
                    ),
                  ),
                  Press(
                    on: d.inStep,
                    label: d.inStep ? 'The $name deck is in step' : 'Bring the $name deck in step',
                    onTap: d.canStep ? () => desk.ask('step', side, {'on': !d.inStep}) : null,
                    child: SizedBox(
                      height: 48,
                      child: Center(
                        widthFactor: 1,
                        child: Opacity(
                          opacity: d.canStep ? 1 : .45,
                          child: Container(
                            padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 7),
                            decoration: BoxDecoration(color: d.inStep ? t.accent : t.tile, borderRadius: BorderRadius.circular(18)),
                            child: Text('In step', maxLines: 1, style: t.t2.copyWith(fontWeight: FontWeight.w600, color: d.inStep ? t.onAccent : t.text)),
                          ),
                        ),
                      ),
                    ),
                  ),
                ]),
              ),
          ]),
        );
      },
    );
  }
}

/// The cover, round, in a ring of how loud the song is all the way through. What has been heard is lit.
class _Disc extends StatelessWidget {
  const _Disc(this.side, this.size);
  final int side;
  final double size;
  @override
  Widget build(BuildContext context) {
    final desk = Desk.it, t = context.tone, d = desk.sides[side], cover = size * .7, box = math.max(48.0, size * .42);
    return SizedBox.square(
      dimension: size,
      child: Stack(alignment: Alignment.center, children: [
        Positioned.fill(child: _Rolling((_, tick) => CustomPaint(painter: _RingPainter(side, Changed(tick, () => _RingPainter.lit(side)), d.playing ? t.accent : t.muted, t.rest)), slow: true)),
        if (d.track case final Track s) Cover(s.art, size: cover, round: true) else Container(width: cover, height: cover, decoration: BoxDecoration(color: t.tile, shape: BoxShape.circle)),
        if (d.there)
          Press(
            onTap: d.ready ? () => desk.ask(d.playing ? 'pause' : 'play', side) : null,
            label: '${d.playing ? 'Pause' : 'Play'} ${d.title} on the ${sideNames[side]} deck',
            child: Container(
              width: box,
              height: box,
              alignment: Alignment.center,
              decoration: const BoxDecoration(color: Color(0x99000000), shape: BoxShape.circle),
              child: d.loading ? const Phases(size: 11, many: 3) : Glyph(d.playing ? 'pause' : 'play-solid', size: box * .46, color: Colors.white),
            ),
          ),
      ]),
    );
  }
}

class _RingPainter extends CustomPainter {
  _RingPainter(this.side, Listenable tick, this.ink, this.rest) : super(repaint: tick);
  static const lines = 96;
  final int side;
  final Color ink, rest;

  /// How many of its lines are lit: while the song comes, how much of it is here.
  static int lit(int side) {
    final d = Desk.it.sides[side], share = d.ready ? Desk.it.share(side) : d.fetching ?? 0;
    return math.min(lines, (share * lines).floor() + (share > 0 ? 1 : 0));
  }

  @override
  void paint(Canvas canvas, Size size) {
    final ring = Desk.it.drawn[side]?.ring, on = lit(side), c = size.center(Offset.zero), r = size.width / 2;
    final low = r * .76, most = r - low - 1;
    for (final (from, to, color) in [(0, on, ink), (on, lines, rest)]) {
      final path = Path();
      for (var i = from; i < to; i++) {
        final v = ring == null || ring.isEmpty ? 0.0 : ring[i * ring.length ~/ lines] / 100, a = (i + .5) / lines * 2 * math.pi - math.pi / 2, way = Offset(math.cos(a), math.sin(a));
        final p = c + way * low, q = c + way * (low + math.max(1.5, most * v));
        path
          ..moveTo(p.dx, p.dy)
          ..lineTo(q.dx, q.dy);
      }
      canvas.drawPath(path, Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeWidth = math.max(1.4, r * .035));
    }
  }

  @override
  bool shouldRepaint(_RingPainter o) => true;
}

// ------------------------------------------------------------------ the songs below

class _Songs extends StatefulWidget {
  const _Songs();
  @override
  State<_Songs> createState() => _SongsState();
}

class _SongsState extends State<_Songs> {
  final desk = Desk.it, words = TextEditingController();
  String tab = 'fits', error = '', known = '';
  Map? told;
  int turn = 0;
  Timer? soon;

  @override
  void initState() {
    super.initState();
    desk.addListener(follow);
    follow();
  }

  @override
  void dispose() {
    desk.removeListener(follow);
    soon?.cancel();
    words.dispose();
    super.dispose();
  }

  /// Another list belongs to another song that is heard, once that song is known.
  void follow() {
    final one = desk.sides[desk.heard], two = desk.sides[1 - desk.heard];
    if (desk.told.isEmpty || one.loading) return;
    final now = '${one.track?.id} ${one.own > 0} ${two.track?.id} ${desk.out}';
    if (now == known) return;
    known = now;
    read();
  }

  Future<void> read() async {
    final mine = ++turn;
    try {
      final got = await App.it.ask('decks_songs', {'tab': tab, 'query': words.text.trim()}) as Map;
      if (!mounted || mine != turn) return;
      setState(() {
        told = got;
        error = '';
      });
    } catch (e) {
      if (mounted && mine == turn) setState(() => error = '$e');
    }
  }

  void find(String _) {
    soon?.cancel();
    soon = Timer(const Duration(milliseconds: 250), read);
    setState(() {});
  }

  Future<void> discard(Track s) async {
    HapticFeedback.lightImpact();
    if (await App.it.act('decks_out', {'tracks': [s]}) == null) return;
    App.it.say('${s.title} was discarded', 'Undo', () => back(s));
    await desk.look();
  }

  Future<void> back(Track s) async {
    if (await App.it.act('decks_back', {'ids': [s.id]}) == null) return;
    await desk.look();
  }

  void menu(Track s, bool out) => sheet<void>(context, title: s.title, (_) => acts([
        Act('decks', 'On the left deck', () => desk.load(s, 0)),
        Act('decks', 'On the right deck', () => desk.load(s, 1)),
        out ? Act('undo', 'Put back', () => back(s)) : Act('close', 'Discard', () => discard(s), note: 'Only from this list'),
      ]));

  @override
  Widget build(BuildContext context) {
    final t = context.tone, finding = words.text.trim().isNotEmpty, list = mapsOf(told?['songs']), out = tab == 'out' && !finding;
    return SliverMainAxisGroup(slivers: [
      one(Padding(
        padding: const EdgeInsets.fromLTRB(12, 0, 12, 8),
        child: Field(words, icon: 'search', hint: 'Search in your library', onChanged: find, end: finding ? Tap('close', 'Clear the search', () {
          words.clear();
          find('');
        }, size: 18) : null),
      )),
      if (!finding)
        one(ListenableBuilder(
          listenable: Changed(desk, () => desk.out),
          builder: (_, _) {
            final names = {'fits': 'What fits', 'here': 'On this phone', 'out': desk.out == 0 ? 'Discarded' : 'Discarded ${desk.out}'};
            return choices([...names.values], names[tab]!, (n) {
              setState(() => tab = names.entries.firstWhere((e) => e.value == n).key);
              read();
            }, pad: 12);
          },
        )),
      if (error.isNotEmpty)
        one(Failed(error, read))
      else if (told == null)
        one(const Waiting())
      else ...[
        if ('${told!['heading']}'.isNotEmpty && list.isNotEmpty) one(Padding(padding: const EdgeInsets.fromLTRB(16, 10, 16, 4), child: Semantics(header: true, child: Text('${told!['heading']}', style: t.t1)))),
        if (out && list.isNotEmpty) one(Padding(padding: const EdgeInsets.fromLTRB(16, 10, 16, 4), child: Text('They are only left out of these lists. No file is deleted, and your library keeps them.', style: t.t2))),
        if (list.isEmpty) one(Padding(padding: const EdgeInsets.fromLTRB(20, 20, 20, 20), child: Text('${told!['note']}', textAlign: TextAlign.center, style: t.body.copyWith(color: t.muted)))),
        SliverList.builder(itemCount: list.length, itemBuilder: (_, i) => _row(t, list[i], out)),
      ],
    ]);
  }

  Widget _row(Tone t, Map row, bool out) {
    final s = (row['track'] as Map).cast<String, dynamic>(), can = '${row['can']}', bpm = (row['bpm'] as num? ?? 0).toDouble();
    final narrow = MediaQuery.sizeOf(context).width < 360 || roomy(context);
    final facts = can == 'never' ? '${row['not']}' : ['${row['why']}', if (bpm > 0) '${bpm.round()} BPM', '${row['key']}'].where((x) => x.isNotEmpty).join(' · ');
    final load = out ? () => back(s) : can == 'never' ? null : () => desk.load(s);
    final (act, says) = out ? ('Put back', 'Put ${s.title} back') : can == 'here' ? ('Load', 'Load ${s.title}') : ('Get and load', 'Get and load ${s.title}');
    return Semantics(
      key: ValueKey('${s.id} $can'),
      customSemanticsActions: {if (!out) CustomSemanticsAction(label: 'Discard'): () => discard(s)},
      child: SongRow(
        s,
        swipe: false,
        links: false,
        size: 46,
        facts: facts,
        onTap: () => menu(s, out),
        onHold: () => menu(s, out),
        end: Row(mainAxisSize: MainAxisSize.min, children: [
          const SizedBox(width: 6),
          if (load != null)
            narrow
                ? Tap(out ? 'undo' : can == 'here' ? 'add' : 'download', says, load, size: 20, box: 48)
                : Semantics(label: says, button: true, excludeSemantics: true, onTap: load, child: Choice(act, onTap: load, room: 6)),
          if (!out && !narrow) Tap('close', 'Discard ${s.title}', () => discard(s), size: 16, color: t.muted, box: 48) else const SizedBox(width: 8),
        ]),
      ),
    );
  }
}

// ------------------------------------------------------------------ the sound of either side

class _Sound extends StatelessWidget {
  const _Sound();
  @override
  Widget build(BuildContext context) {
    final desk = Desk.it, t = context.tone;
    Widget turn(String name, int side, double v, String Function(double) say, void Function(double) to) => Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
          ExcludeSemantics(child: Text('$name, ${sideNames[side]}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)),
          _Turn(v, '$name, ${sideNames[side]} deck', say, to),
          ExcludeSemantics(child: Text(say(v), maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2.merge(t.digits).copyWith(color: t.faint))),
        ]);
    String tempo(int side, double v) {
      final d = desk.sides[side], share = 1 + v * .08;
      if (v.abs() < .005) return 'As it is';
      return d.own > 0 ? '${(d.own * share).toStringAsFixed(1)} BPM' : '${v > 0 ? '+' : ''}${(v * 8).toStringAsFixed(1)} %';
    }

    return SliverToBoxAdapter(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 6, 20, 6),
        child: ListenableBuilder(
          listenable: desk,
          builder: (_, _) => Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [
            for (final (n, name) in const ['High', 'Middle', 'Bass'].indexed)
              Row(spacing: 26, children: [for (var i = 0; i < 2; i++) Expanded(child: turn(name, i, desk.band(i, n), _bandSays, (v) => desk.turn('band $i $n', v, 'band', i, n)))]),
            Row(spacing: 26, children: [
              for (var i = 0; i < 2; i++)
                Expanded(child: IgnorePointer(ignoring: !desk.sides[i].ready, child: Opacity(opacity: desk.sides[i].ready ? 1 : .5, child: turn('Tempo', i, ((desk.tempo(i) - 1) / .08).clamp(-1, 1), (v) => tempo(i, v), (v) => desk.turn('tempo $i', 1 + v * .08, 'tempo', i))))),
            ]),
            Text('Press a line twice and it goes back to its middle.', style: t.t2),
          ]),
        ),
      ),
    );
  }
}

// ------------------------------------------------------------------ the marks

class _Marks extends StatelessWidget {
  const _Marks();
  @override
  Widget build(BuildContext context) {
    final desk = Desk.it, t = context.tone;
    Widget plate(List<Widget> children) => Container(constraints: const BoxConstraints(minHeight: 56), decoration: BoxDecoration(color: t.tile, borderRadius: t.r(14)), child: Row(children: children));
    Widget side(int i) {
      final d = desk.sides[i], name = sideNames[i];
      return Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 8, children: [
        Text(d.there ? d.title : 'The $name deck is empty', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2),
        for (final (n, m) in d.marks.indexed)
          plate([
            Expanded(
              child: Press(
                onTap: () => desk.ask('cue', i, {'n': n}),
                label: 'Go to ${m['name']}, ${clock((m['at'] as num).toDouble())}, on the $name deck',
                child: ConstrainedBox(
                  constraints: const BoxConstraints(minHeight: 56),
                  child: Padding(
                    padding: const EdgeInsets.fromLTRB(14, 8, 6, 8),
                    child: Column(mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, children: [
                      Text('${m['name']}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 14)),
                      Text(clock((m['at'] as num).toDouble()), style: t.t2.merge(t.digits)),
                    ]),
                  ),
                ),
              ),
            ),
            if (m['own'] == true) Tap('close', 'Remove ${m['name']} from the $name deck', () => desk.ask('unmark', i, {'n': n}), size: 16, color: t.muted, box: 48),
          ]),
        if (d.ready)
          Semantics(label: 'Set a mark here on the $name deck', button: true, excludeSemantics: true, onTap: () => desk.ask('mark', i), child: Big('Set a mark', () => desk.ask('mark', i), height: 48)),
      ]);
    }

    return SliverToBoxAdapter(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(12, 4, 12, 4),
        child: ListenableBuilder(listenable: desk, builder: (_, _) => Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [Expanded(child: side(0)), Expanded(child: side(1))])),
      ),
    );
  }
}
