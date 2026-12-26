import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'parts.dart';
import 'player.dart';
import 'settings.dart';
import 'share_words.dart';
import 'songs.dart';
import 'tone.dart';

/// The words of a song, with their times if they have any.
class Words {
  const Words(this.lines, {this.synced = false, this.offset = 0, this.parts = const [], this.second, this.state = '', this.instrumental = false, this.credit = '', this.why = ''});
  /// Why they could not be asked for, which is another thing than there being none.
  final String why;
  static const none = Words([]), waiting = Words([], state: 'waiting'), nothing = Words([], state: 'none');

  factory Words.of(Map m) {
    final lines = [for (final l in (m['lines'] as List? ?? const [])) ((l[0] as num).toDouble(), '${l[1]}'.trim())];
    return Words(
      lines,
      synced: m['synchronized'] != false && lines.any((l) => l.$1 > 0),
      offset: (m['offset'] as num? ?? 0).toDouble(),
      parts: [for (final l in (m['words'] as List? ?? const [])) [for (final w in l as List) ((w[0] as num).toDouble(), '${w[1]}'.trim())]],
      state: lines.isEmpty ? 'none' : '',
      instrumental: m['instrumental'] == true,
      credit: '${m['credit'] ?? ''}',
    );
  }
  final List<(double, String)> lines;
  final List<List<(double, String)>> parts;
  final List<String>? second;
  final bool synced, instrumental;
  final double offset;
  final String state, credit;

  Words with_(List<String> second) => Words(lines, synced: synced, offset: offset, parts: parts, second: second, instrumental: instrumental, credit: credit);
  Words moved(double offset) => Words(lines, synced: synced, offset: offset, parts: parts, second: second, instrumental: instrumental, credit: credit);

  /// The line that is sung at a moment.
  int at(double position) => synced ? lines.lastIndexWhere((l) => l.$1 <= position + offset) : -1;

  /// Which of a line's words have been sung, and how far into the one that is.
  (int, double) sung(int line, double position) {
    if (line < 0 || line >= parts.length || parts[line].isEmpty) return (1 << 20, 0);
    final now = position + offset, words = parts[line];
    final i = words.lastIndexWhere((w) => w.$1 <= now);
    if (i < 0) return (-1, 0);
    final end = i + 1 < words.length ? words[i + 1].$1 : (line + 1 < lines.length ? math.min(lines[line + 1].$1, words[i].$1 + .6) : words[i].$1 + .6);
    return (i, end > words[i].$1 ? ((now - words[i].$1) / (end - words[i].$1)).clamp(0, 1) : 1);
  }
}

String? wordsFont(String name) => switch (name) { 'Serif' => 'serif', 'Mono' => 'monospace', _ => 'Inter' };

/// The line that is sung, on one line.
class SungLine extends StatelessWidget {
  // Not const: it is drawn again as the song goes on.
  // ignore: prefer_const_constructors_in_immutables
  SungLine({super.key});
  @override
  Widget build(BuildContext context) {
    final t = context.tone, w = Now.it.words, pos = App.it.playing.position, i = w.at(pos);
    final text = i < 0 ? '' : w.lines[i].$2;
    return AnimatedSwitcher(
      duration: t.quick,
      child: FittedBox(
        key: ValueKey(i),
        fit: BoxFit.scaleDown,
        child: text.isEmpty ? Phases(size: 12, many: 3) : _Sung(i, t.big(20).copyWith(height: 1.25)),
      ),
    );
  }
}

/// A line whose words are lit as they are sung.
class _Sung extends StatelessWidget {
  const _Sung(this.line, this.style, {this.align = TextAlign.center});
  final int line;
  final TextStyle style;
  final TextAlign align;
  @override
  Widget build(BuildContext context) {
    final t = context.tone, w = Now.it.words;
    final words = line < w.parts.length ? w.parts[line] : const <(double, String)>[];
    if (words.length < 2) return Text(w.lines[line].$2, textAlign: align, style: style.copyWith(color: t.on));
    final (at, share) = w.sung(line, App.it.playing.position);
    Color of(int i) => i < at ? t.on : i > at ? t.on.withValues(alpha: .42) : t.on.withValues(alpha: .42 + .58 * Curves.easeOut.transform(share));
    return Text.rich(TextSpan(children: [for (final (i, p) in words.indexed) TextSpan(text: i == words.length - 1 ? p.$2 : '${p.$2} ', style: TextStyle(color: of(i)))]), textAlign: align, style: style);
  }
}

/// All the words, the one being sung kept in view until the listener scrolls.
class LyricsView extends StatefulWidget {
  const LyricsView({super.key, this.compact = false, this.size, this.onFull});
  final bool compact;
  final double? size;
  final VoidCallback? onFull;
  @override
  State<LyricsView> createState() => _LyricsViewState();
}

class _LyricsViewState extends State<LyricsView> {
  final scroll = ScrollController();
  final keys = <int, GlobalKey>{};
  bool mine = false;
  int at = -2;
  String id = '';
  Timer? back;

  @override
  void initState() {
    super.initState();
    App.it.playing.addListener(check);
    Now.it.addListener(fresh);
    fresh();
  }

  @override
  void dispose() {
    back?.cancel();
    next?.cancel();
    App.it.playing.removeListener(check);
    Now.it.removeListener(fresh);
    scroll.dispose();
    super.dispose();
  }

  Timer? next;
  void fresh() {
    if (id != Now.it.id) {
      id = Now.it.id;
      keys.clear();
      mine = false;
      if (scroll.hasClients) scroll.jumpTo(0);
    }
    at = -2;
    if (mounted) setState(() {});
    check();
  }

  /// The next line comes at its own moment, not when the player speaks next.
  void check() {
    final p = App.it.playing, w = Now.it.words;
    next?.cancel();
    if (!w.synced) return;
    final now = w.at(p.position);
    if (now != at) {
      at = now;
      if (mounted) setState(() {});
      if (!mine) centre();
    }
    if (p.playing && now + 1 < w.lines.length) {
      final wait = (w.lines[now + 1].$1 - w.offset - p.position) / p.speed;
      if (wait < 30) next = Timer(Duration(milliseconds: math.max(16, (wait * 1000).round() + 12)), () => mounted ? check() : null);
    }
  }

  void centre([bool jump = false]) => WidgetsBinding.instance.addPostFrameCallback((_) {
        final c = keys[math.max(at, 0)]?.currentContext;
        if (c == null || !mounted) return;
        Scrollable.ensureVisible(c, alignment: widget.compact ? .36 : .24, duration: jump || !context.tone.moves ? Duration.zero : const Duration(milliseconds: 620), curve: Tone.ease);
      });

  @override
  Widget build(BuildContext context) {
    final t = context.tone, w = Now.it.words;
    if (w.state == 'waiting') return const Waiting();
    if (w.why.isNotEmpty) return Center(child: SingleChildScrollView(child: Nothing('The lyrics did not come', w.why, icon: widget.compact && low(context) ? null : 'lyrics', small: true, action: 'Try again', onTap: Now.it.wordsAgain)));
    if (w.lines.isEmpty) {
      return Center(child: SingleChildScrollView(child: Nothing(w.instrumental ? 'Nobody sings here' : 'No lyrics', w.instrumental ? 'This one is for listening.' : 'None of the services has the words of this song.', icon: widget.compact && low(context) ? null : 'lyrics', small: true)));
    }
    final factor = (App.it.phone['words_size'] as num? ?? 1).toDouble();
    final size = (widget.size ?? (widget.compact ? 26 : 34)) * factor;
    final font = wordsFont('${App.it.phone['words_font'] ?? 'Sans'}');
    final style = t.big(size).copyWith(fontFamily: font, height: 1.18);
    final shown = App.it.phone['translated'] == true ? w.second : null;
    Widget line(int i) {
      final l = w.lines[i], on = i == at, far = at < 0 ? 1 : (i - at).abs();
      final text = l.$2.isEmpty ? '♪' : l.$2;
      final dim = w.synced ? (on ? 1.0 : far == 1 ? .6 : far == 2 ? .42 : .28) : .92;
      final blur = !w.synced || on || mine || !t.moves || far < 2 ? 0.0 : math.min(2.2, (far - 1) * .55);
      // Held, a line is the first one of a picture to share.
      void hold() => App.it.playing.track == null || l.$2.isEmpty ? null : openShareWords(context, App.it.playing.track!, w, i);
      final seen = Press(
        key: keys.putIfAbsent(i, GlobalKey.new),
        small: .985,
        onHold: w.synced ? hold : null,
        onTap: !w.synced
            ? null
            : () {
                setState(() => mine = false);
                App.it.act('seek', {'to': math.max(0, l.$1 - w.offset)});
              },
        child: Padding(
          padding: EdgeInsets.symmetric(vertical: size * .34),
          child: AnimatedScale(
            scale: on || !w.synced ? 1 : .93,
            alignment: Alignment.centerLeft,
            duration: t.calm,
            curve: Tone.ease,
            child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
              if (on && w.synced)
                Moving((_) => _Sung(i, style, align: TextAlign.start), fps: 16)
              else
                Text(
                  text,
                  style: style.copyWith(
                    color: blur == 0 ? t.on.withValues(alpha: dim) : null,
                    foreground: blur == 0
                        ? null
                        : (Paint()
                          ..color = t.on.withValues(alpha: dim)
                          ..maskFilter = MaskFilter.blur(BlurStyle.normal, blur)),
                  ),
                ),
              if (shown != null && i < shown.length && shown[i].isNotEmpty && shown[i].trim() != l.$2)
                Padding(padding: const EdgeInsets.only(top: 3), child: Text(shown[i], style: t.body.copyWith(fontSize: size * .5, height: 1.3, color: t.muted.withValues(alpha: on ? 1 : .6)))),
            ]),
          ),
        ),
      );
      // Without times a line is only read, and is told as nothing that can be pressed.
      return w.synced ? seen : GestureDetector(excludeFromSemantics: true, onLongPress: hold, child: seen);
    }

    return Stack(children: [
      ShaderMask(
        shaderCallback: (r) => LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: const [Color(0x00ffffff), Color(0xffffffff), Color(0xffffffff), Color(0x00ffffff)], stops: [0, widget.compact ? .1 : .05, .84, 1]).createShader(r),
        blendMode: BlendMode.dstIn,
        child: NotificationListener<UserScrollNotification>(
          onNotification: (n) {
            if (!mine && w.synced) setState(() => mine = true);
            back?.cancel();
            // Left alone it goes back by itself.
            back = Timer(const Duration(seconds: 6), () {
              if (!mounted || !mine) return;
              setState(() => mine = false);
              centre();
            });
            return false;
          },
          child: SingleChildScrollView(
            controller: scroll,
            padding: EdgeInsets.fromLTRB(2, widget.compact ? 60 : 12, 2, widget.compact ? 120 : 300),
            child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
              for (var i = 0; i < w.lines.length; i++) line(i),
              if (w.credit.isNotEmpty) Padding(padding: const EdgeInsets.only(top: 18), child: Text(w.credit, style: t.t2)),
            ]),
          ),
        ),
      ),
      if (mine)
        Positioned(
          left: 0,
          right: 0,
          bottom: widget.compact ? 4 : 190,
          child: Center(
              child: Choice('Back to the line', icon: 'sync', on: true, onTap: () {
            setState(() => mine = false);
            centre();
          })),
        ),
    ]);
  }
}

/// The words over the whole screen.
class LyricsScreen extends StatefulWidget {
  const LyricsScreen({super.key});
  @override
  State<LyricsScreen> createState() => _LyricsScreenState();
}

class _LyricsScreenState extends State<LyricsScreen> {
  final _heard = Listenable.merge([App.it.playing.turned, Now.it, App.it]);

  @override
  void initState() {
    super.initState();
    // The screen stays on while somebody sings along.
    App.it.here('awake', true);
  }

  @override
  void dispose() {
    App.it.here('awake', false);
    super.dispose();
  }

  Future<void> translate() async {
    final on = App.it.phone['translated'] == true;
    await App.it.keep('translated', !on);
    if (mounted) setState(() {});
    if (!on) await Now.it.translate();
    if (mounted) setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return ListenableBuilder(
      listenable: _heard,
      builder: (context, _) {
        final p = App.it.playing, s = p.track, w = Now.it.words;
        if (s == null) return Material(color: t.page);
        final translated = App.it.phone['translated'] == true;
        final media = MediaQuery.of(context), bars = App.it.settings['karaoke_visualizer'] != false && t.moves;
        return Material(
          color: t.page,
          child: Stack(children: [
            Positioned.fill(child: Sky(height: media.size.height)),
            SafeArea(
              bottom: false,
              child: Column(children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(6, 4, 6, 4),
                  child: Row(children: [
                    Tap('chevron-down', 'Close', () => Navigator.pop(context), size: 26),
                    Cover(s.art, size: 44, radius: 13),
                    const SizedBox(width: 11),
                    Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1), Text(s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)])),
                    if (w.lines.isNotEmpty) Tap('translate', 'Translation', translate, on: translated),
                    Tap('more', 'More', () => sheet<void>(context, title: 'Lyrics', (c) => acts([
                          if (w.synced) Act('sync', 'Words early or late', () => setState(() => moving = !moving), note: w.offset.abs() < .05 ? '' : '${w.offset > 0 ? 'earlier' : 'later'} by ${w.offset.abs().toStringAsFixed(1)} s'),
                          if (w.lines.any((l) => l.$2.isNotEmpty)) Act('share', 'Share these words', () => openShareWords(context, s, w, math.max(0, w.at(p.position)))),
                          Act('words', 'Size, typeface, language', () => Navigator.of(context).push(page(const LyricsSettings()))),
                          Act('info', 'Song', () => songMenu(context, s, playing: true)),
                        ]))),
                  ]),
                ),
                const Expanded(child: Padding(padding: EdgeInsets.symmetric(horizontal: 22), child: LyricsView())),
              ]),
            ),
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: IgnorePointer(child: Container(height: 250, decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.page.withValues(alpha: 0), t.page.withValues(alpha: .94), t.page], stops: const [0, .5, 1])))),
            ),
            if (bars) const Positioned(left: 0, right: 0, bottom: 0, height: 62, child: Spectrum()),
            Positioned(
              left: 24,
              right: 24,
              bottom: media.viewPadding.bottom + (bars ? 70 : 22),
              child: Column(spacing: 10, children: [
                if (moving && w.synced)
                  Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 8, children: [
                    Tap('minus', 'Words later', () => Now.it.nudge(-.2), fill: t.tile, size: 18, box: 44),
                    SizedBox(width: 138, child: Text(w.offset.abs() < .05 ? 'As they came' : 'Words ${w.offset.abs().toStringAsFixed(1)} s ${w.offset > 0 ? 'earlier' : 'later'}', textAlign: TextAlign.center, style: t.t2.merge(t.digits))),
                    Tap('add', 'Words earlier', () => Now.it.nudge(.2), fill: t.tile, size: 18, box: 44),
                  ]),
                Row(spacing: 16, children: [
                  Expanded(child: Moving.drawn((_, tick) => Tide(levels: Now.it.outline, share: () => p.share, tick: tick, height: 40, onSeek: (v) => App.it.act('seek', {'to': v * p.duration}), label: (v) => clock(v * p.duration)), fps: 10)),
                  Go(p.playing ? 'pause' : 'play-solid', p.playing ? 'Pause' : 'Play', () => App.it.act('toggle'), box: 60, size: 26, shadow: false),
                ]),
              ]),
            ),
          ]),
        );
      },
    );
  }

  bool moving = false;
}

/// The bars at the foot, as the music goes.
class Spectrum extends StatefulWidget {
  const Spectrum({super.key, this.color});
  final Color? color;
  @override
  State<Spectrum> createState() => _SpectrumState();
}

class _SpectrumState extends State<Spectrum> {
  final bars = ValueNotifier<List<double>>(List.filled(40, 0));
  Beat? beat;
  bool asking = false;
  @override
  void initState() {
    super.initState();
    beat = Beat(const Duration(milliseconds: 50), () async {
      final still = bars.value.every((b) => b < .01);
      if (asking || !App.it.playing.playing && still || !TickerMode.valuesOf(context).enabled) return;
      asking = true;
      try {
        final got = await App.it.ask('bars') as List;
        if (mounted) bars.value = [for (final b in got) (b as num) / 100];
      } catch (_) {}
      asking = false;
    });
  }

  @override
  void dispose() {
    beat?.end();
    bars.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ExcludeSemantics(child: RepaintBoundary(child: CustomPaint(painter: _SpectrumPainter(bars, widget.color ?? context.tone.accent), size: Size.infinite)));
}

class _SpectrumPainter extends CustomPainter {
  _SpectrumPainter(this.bars, this.color) : super(repaint: bars);
  final ValueNotifier<List<double>> bars;
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    final n = bars.value.length, w = size.width / n;
    final fill = Paint()..shader = LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [color, color.withValues(alpha: .3)]).createShader(Offset.zero & size);
    for (final (i, b) in bars.value.indexed) {
      final h = math.max(2.0, b * size.height);
      canvas.drawRRect(RRect.fromRectAndCorners(Rect.fromLTWH(i * w + 1.5, size.height - h, w - 3, h), topLeft: const Radius.circular(4), topRight: const Radius.circular(4)), fill);
    }
  }

  @override
  bool shouldRepaint(_SpectrumPainter old) => old.color != color;
}
