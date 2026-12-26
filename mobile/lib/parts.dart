import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'tone.dart';

// ------------------------------------------------------------------------- covers

ImageProvider? coverOf(String url, [int? px]) {
  final ImageProvider? image = url.startsWith('http')
      ? NetworkImage(url)
      : url.startsWith('/')
          ? FileImage(File(url))
          : null;
  return image == null || px == null ? image : ResizeImage(image, width: px, policy: ResizeImagePolicy.fit, allowUpscaling: false);
}

/// A cover at exactly the size it is drawn, so a list of them stays small in memory.
class Cover extends StatelessWidget {
  const Cover(this.url, {super.key, required this.size, this.radius = 12, this.round = false, this.icon = 'note'});
  final String url, icon;
  final double size, radius;
  final bool round;

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final px = (size * MediaQuery.devicePixelRatioOf(context)).round();
    final empty = ColoredBox(color: t.high, child: Center(child: Glyph(icon, size: size * .36, color: t.faint)));
    Widget at(String url) => Image(
          image: coverOf(url, px)!,
          width: size,
          height: size,
          fit: BoxFit.cover,
          gaplessPlayback: true,
          filterQuality: FilterQuality.medium,
          excludeFromSemantics: true,
          errorBuilder: (_, _, _) => empty,
          frameBuilder: t.moves ? (_, child, frame, now) => now ? child : AnimatedOpacity(opacity: frame == null ? 0 : 1, duration: const Duration(milliseconds: 220), child: child) : null,
        );
    return ClipRRect(
      borderRadius: round ? BorderRadius.circular(size / 2) : t.r(radius),
      child: SizedBox.square(
        dimension: size,
        child: ColoredBox(
          color: t.tile,
          child: coverOf(url) != null
              ? at(url)
              : url.startsWith('subsonic:')
                  ? FutureBuilder(future: App.it.cover(url), builder: (_, found) => found.data == null ? empty : at(found.data!))
                  : empty,
        ),
      ),
    );
  }
}

/// The light a cover throws behind it. Blurred once, into a small picture that is only
/// drawn larger from then on.
class Halo extends StatefulWidget {
  const Halo(this.url, {super.key, required this.size, this.strength = .7});
  final String url;
  final double size, strength;
  @override
  State<Halo> createState() => _HaloState();
}

class _HaloState extends State<Halo> {
  static final _made = <String, ui.Image>{};
  ui.Image? image;
  String? on;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    make();
  }

  @override
  void didUpdateWidget(Halo old) {
    super.didUpdateWidget(old);
    if (old.url != widget.url) make();
  }

  Future<void> make() async {
    final url = widget.url;
    if (on == url || context.tone.plain) return;
    on = url;
    if (_made[url] != null) return setState(() => image = _made[url]);
    final provider = coverOf(url, 48);
    if (provider == null) return setState(() => image = null);
    final stream = provider.resolve(ImageConfiguration.empty);
    late ImageStreamListener listener;
    listener = ImageStreamListener((info, _) async {
      stream.removeListener(listener);
      final made = await _light(info.image);
      info.dispose();
      if (made == null) return;
      if (_made.length > 24) _made.remove(_made.keys.first);
      _made[url] = made;
      if (mounted && on == url) setState(() => image = made);
    }, onError: (_, _) => stream.removeListener(listener));
    stream.addListener(listener);
  }

  /// Worked out here and not by the graphics chip, so it is the same on every phone: the
  /// cover's colours spread far beyond it, a little stronger, and fading in every direction.
  static Future<ui.Image?> _light(ui.Image from) async {
    final raw = await from.toByteData();
    if (raw == null) return null;
    const n = 64, pad = 16, inner = n - 2 * pad;
    final w = from.width, h = from.height, s = math.min(w, h);
    var now = Float32List(n * n * 3), next = Float32List(n * n * 3);
    for (var y = 0; y < n; y++) {
      for (var x = 0; x < n; x++) {
        final u = (x - pad).clamp(0, inner - 1), v = (y - pad).clamp(0, inner - 1);
        final at = (((h - s) ~/ 2 + v * s ~/ inner) * w + (w - s) ~/ 2 + u * s ~/ inner) * 4;
        for (var c = 0; c < 3; c++) {
          now[(y * n + x) * 3 + c] = raw.getUint8(at + c).toDouble();
        }
      }
    }
    // Three box blurs, across and down, are as good as a Gaussian one.
    const r = 5;
    for (var pass = 0; pass < 6; pass++) {
      for (var y = 0; y < n; y++) {
        for (var c = 0; c < 3; c++) {
          var sum = 0.0;
          for (var k = -r; k <= r; k++) {
            sum += now[(y * n + k.clamp(0, n - 1)) * 3 + c];
          }
          for (var x = 0; x < n; x++) {
            // Turned as it is written, so the second pass goes the other way.
            next[(x * n + y) * 3 + c] = sum / (2 * r + 1);
            sum += now[(y * n + (x + r + 1).clamp(0, n - 1)) * 3 + c] - now[(y * n + (x - r).clamp(0, n - 1)) * 3 + c];
          }
        }
      }
      (now, next) = (next, now);
    }
    final out = Uint8List(n * n * 4);
    for (var y = 0; y < n; y++) {
      for (var x = 0; x < n; x++) {
        final i = (y * n + x) * 3, grey = now[i] * .3 + now[i + 1] * .59 + now[i + 2] * .11;
        // A rounded square that fades: whole under the cover, nothing at the edge.
        final dx = math.max(0.0, (x - 31.5).abs() - 9), dy = math.max(0.0, (y - 31.5).abs() - 9);
        final d = (1 - math.sqrt(dx * dx + dy * dy) / 22).clamp(0.0, 1.0), a = d * d * (3 - 2 * d);
        for (var c = 0; c < 3; c++) {
          out[(y * n + x) * 4 + c] = ((grey + (now[i + c] - grey) * 1.6) * 1.12 * a).clamp(0, 255 * a).round();
        }
        out[(y * n + x) * 4 + 3] = (255 * a).round();
      }
    }
    final done = Completer<ui.Image>();
    ui.decodeImageFromPixels(out, n, n, ui.PixelFormat.rgba8888, done.complete);
    return done.future;
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    if (t.plain || image == null) return const SizedBox.shrink();
    final size = widget.size * 64 / 32;
    return IgnorePointer(
      child: OverflowBox(
        maxWidth: size,
        maxHeight: size,
        child: AnimatedSwitcher(
          duration: t.moves ? const Duration(milliseconds: 600) : Duration.zero,
          child: Opacity(key: ValueKey(on), opacity: t.light ? widget.strength * .55 : widget.strength, child: RawImage(image: image, width: size, height: size, fit: BoxFit.fill, filterQuality: FilterQuality.medium)),
        ),
      ),
    );
  }
}

/// A mix's picture: covers of it as moons on the accent, and its name at the foot.
class MixArt extends StatelessWidget {
  const MixArt(this.covers, this.title, {super.key, required this.size, this.radius = 24, this.fontSize, this.note = ''});
  final List<String> covers;
  final String title, note;
  final double size, radius;
  final double? fontSize;

  static List<String> of(Iterable<Track> tracks, [int n = 3]) {
    final out = <String>[], by = <String>{};
    for (final t in tracks) {
      if (t.art.isNotEmpty && !out.contains(t.art) && by.add(t.artist)) out.add(t.art);
      if (out.length == n) break;
    }
    return out;
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, s = size;
    String at(int i) => i < covers.length ? covers[i] : '';
    return ClipRRect(
      borderRadius: t.r(radius),
      child: Container(
        width: s,
        height: s,
        color: t.box,
        child: Stack(children: [
          Positioned(right: -s * .1, top: s * .16, child: Cover(at(0), size: s * .62, round: true, icon: 'moon')),
          Positioned(
            left: s * .28,
            top: -s * .09,
            child: Container(decoration: BoxDecoration(shape: BoxShape.circle, border: Border.all(color: t.box, width: math.max(2, s * .02), strokeAlign: BorderSide.strokeAlignOutside)), child: Cover(at(1), size: s * .44, round: true, icon: 'moon')),
          ),
          Positioned.fill(top: s * .4, child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.box.withValues(alpha: 0), t.box.withValues(alpha: .92), t.box], stops: const [0, .62, 1])))),
          if (title.isNotEmpty)
            Positioned(
              left: s * .085,
              right: s * .06,
              bottom: s * .07,
              child: Text(title, maxLines: 2, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.big(fontSize ?? math.max(13, s * .135)).copyWith(color: Color.lerp(t.lit, t.onBox, t.light ? .4 : 0))),
            ),
        ]),
      ),
    );
  }
}

/// The record that slides out of an album and turns while it plays.
class Disc extends StatefulWidget {
  const Disc(this.url, {super.key, required this.size, required this.turning});
  final String url;
  final double size;
  final bool turning;
  @override
  State<Disc> createState() => _DiscState();
}

class _DiscState extends State<Disc> with SingleTickerProviderStateMixin {
  late final turn = AnimationController(vsync: this, duration: const Duration(seconds: 12));
  @override
  void dispose() {
    turn.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    if (widget.turning && t.moves) {
      if (!turn.isAnimating) turn.repeat();
    } else {
      turn.stop();
    }
    return RepaintBoundary(
      child: RotationTransition(
        turns: turn,
        child: CustomPaint(
          size: Size.square(widget.size),
          painter: const _DiscPainter(),
          child: SizedBox.square(dimension: widget.size, child: Center(child: Cover(widget.url, size: widget.size * .33, round: true))),
        ),
      ),
    );
  }
}

class _DiscPainter extends CustomPainter {
  const _DiscPainter();
  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero), r = size.width / 2;
    canvas.drawCircle(c, r, Paint()..color = const Color(0xff16151a));
    for (var k = .4; k < .98; k += .045) {
      canvas.drawCircle(
          c,
          r * k,
          Paint()
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1
            ..color = Colors.white.withValues(alpha: k % .18 < .05 ? .1 : .045));
    }
    canvas.drawCircle(c, r, Paint()..shader = const SweepGradient(colors: [Color(0x00ffffff), Color(0x1effffff), Color(0x00ffffff), Color(0x00ffffff), Color(0x16ffffff), Color(0x00ffffff)], stops: [0, .09, .18, .5, .6, .7]).createShader(Offset.zero & size));
  }

  @override
  bool shouldRepaint(_DiscPainter old) => false;
}

// ---------------------------------------------------------------------- the tide

/// A song as its waveform. It is pulled, or pressed, to another place.
class Tide extends StatefulWidget {
  const Tide({super.key, required this.levels, required this.share, this.tick, this.height = 56, this.onSeek, this.live = false, this.knob = true, this.label});
  final List<int>? levels;
  final double Function() share;
  final double height;
  final void Function(double)? onSeek;
  final bool live, knob;
  final String Function(double)? label;

  /// When it is drawn again. Nothing is built or laid out for that.
  final Listenable? tick;
  @override
  State<Tide> createState() => _TideState();
}

class _TideState extends State<Tide> with SingleTickerProviderStateMixin {
  late final grow = AnimationController(vsync: this, duration: const Duration(milliseconds: 620), value: widget.levels == null ? 0 : 1);
  List<int>? old;
  double? held;
  Timer? stays;
  String? said;

  double get share => held ?? widget.share();

  @override
  void initState() {
    super.initState();
    widget.tick?.addListener(says);
  }

  /// Whoever listens to the screen hears where the song is now, and not where it was.
  void says() {
    if (widget.label != null && SemanticsBinding.instance.semanticsEnabled && widget.label!(share) != said) setState(() {});
  }

  @override
  void didUpdateWidget(Tide before) {
    super.didUpdateWidget(before);
    if (before.tick != widget.tick) {
      before.tick?.removeListener(says);
      widget.tick?.addListener(says);
    }
    if (!identical(before.levels, widget.levels)) {
      old = before.levels;
      context.tone.moves ? grow.forward(from: 0) : grow.value = 1;
    }
  }

  @override
  void dispose() {
    widget.tick?.removeListener(says);
    stays?.cancel();
    grow.dispose();
    super.dispose();
  }

  void to(double x, double w) {
    stays?.cancel();
    setState(() => held = (x / w).clamp(0, 1));
  }

  void leave() {
    final to = held;
    if (to != null) widget.onSeek?.call(to);
    // It stays where it was let go until the player says it is there.
    stays?.cancel();
    stays = Timer(const Duration(milliseconds: 320), drop);
  }

  /// The finger went another way: down, to close the player. Nothing was chosen.
  void drop() => mounted && held != null ? setState(() => held = null) : null;

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final share = this.share;
    said = widget.label?.call(share);
    // Its size is settled from outside, so nothing round it is laid out when it changes.
    return SizedBox(height: widget.onSeek == null ? widget.height : math.max(widget.height, finger), width: double.infinity, child: LayoutBuilder(builder: (_, box) {
      final w = box.maxWidth;
      Widget tide = CustomPaint(
        size: Size(w, widget.height),
        painter: _TidePainter(widget.levels, old, grow, () => this.share, t.accent, t.rest, t.on, widget.knob, held != null, widget.live && t.moves, !t.plain, widget.tick),
      );
      if (widget.onSeek == null) return tide;
      // Drawn as low as it is asked for, and pressed anywhere around it.
      if (widget.height < finger) tide = SizedBox(height: finger, child: Center(child: tide));
      tide = Stack(clipBehavior: Clip.none, children: [
        tide,
        if (held != null && widget.label != null)
          Positioned(
            left: (w * held! - 30).clamp(0, w - 60),
            top: -34,
            width: 60,
            child: Container(
              padding: const EdgeInsets.symmetric(vertical: 4),
              alignment: Alignment.center,
              decoration: BoxDecoration(color: t.raised, borderRadius: BorderRadius.circular(14)),
              child: Text(widget.label!(held!), style: t.t2.merge(t.digits).copyWith(color: t.text, fontWeight: FontWeight.w600)),
            ),
          ),
      ]);
      return Semantics(
        slider: true,
        label: 'Where the song is',
        value: said,
        increasedValue: widget.label?.call((share + .05).clamp(0, 1)),
        decreasedValue: widget.label?.call((share - .05).clamp(0, 1)),
        onIncrease: () => widget.onSeek!((share + .05).clamp(0, 1)),
        onDecrease: () => widget.onSeek!((share - .05).clamp(0, 1)),
        child: Pulled(
          behavior: HitTestBehavior.opaque,
          onTapDown: (d) => to(d.localPosition.dx, w),
          onTapUp: (_) => leave(),
          onTapCancel: drop,
          onHorizontalDragStart: (d) {
            HapticFeedback.selectionClick();
            to(d.localPosition.dx, w);
          },
          onHorizontalDragUpdate: (d) => to(d.localPosition.dx, w),
          onHorizontalDragEnd: (_) => leave(),
          child: tide,
        ),
      );
    }));
  }
}

class _TidePainter extends CustomPainter {
  _TidePainter(this.levels, this.old, this.grow, this.of, this.accent, this.rest, this.on, this.knob, this.held, this.live, this.shines, Listenable? tick) : super(repaint: Listenable.merge([grow, tick]));
  final List<int>? levels, old;
  final Animation<double> grow;
  final double Function() of;
  final Color accent, rest, on;
  final bool knob, held, live, shines;

  @override
  void paint(Canvas canvas, Size size) {
    final share = this.of().clamp(0.0, 1.0), grown = Curves.easeOutCubic.transform(grow.value);
    final time = live ? DateTime.now().millisecondsSinceEpoch / 1000 : null;
    final n = (size.width / 5.2).floor().clamp(12, 96), gap = size.width / n * .4, w = size.width / n - gap, mid = size.height / 2;
    double of(List<int>? l, int i) {
      // Until there is an outline it is a calm line.
      if (l == null || l.isEmpty) return .075;
      final from = i * l.length ~/ n, to = math.max(from + 1, (i + 1) * l.length ~/ n);
      var top = 0;
      for (var k = from; k < to && k < l.length; k++) {
        top = math.max(top, l[k]);
      }
      return math.max(.07, top / 100);
    }

    final at = share * n;
    final done = Paint()..color = accent, left = Paint()..color = rest;
    for (var i = 0; i < n; i++) {
      var h = ui.lerpDouble(of(old, i), of(levels, i), grown)!;
      // Where the song is, the water moves.
      if (time != null && (i - at).abs() < 9) h *= 1 + .26 * math.sin(time * 7 + i * 1.3) * (1 - (i - at).abs() / 9);
      final half = (h.clamp(.05, 1) * size.height / 2);
      final rect = RRect.fromRectAndRadius(Rect.fromLTRB(i * (w + gap) + gap / 2, mid - half, i * (w + gap) + gap / 2 + w, mid + half), Radius.circular(w / 2));
      final part = (at - i).clamp(0.0, 1.0);
      canvas.drawRRect(rect, part >= 1 ? done : left);
      if (part > 0 && part < 1) {
        canvas.save();
        canvas.clipRect(Rect.fromLTRB(0, 0, rect.left + w * part, size.height));
        canvas.drawRRect(rect, done);
        canvas.restore();
      }
    }
    if (!knob) return;
    final x = (share * size.width).clamp(2.0, size.width - 2);
    final line = RRect.fromRectAndRadius(Rect.fromCenter(center: Offset(x, mid), width: held ? 5 : 4, height: size.height + (held ? 16 : 8)), const Radius.circular(3));
    if (shines) {
      canvas.drawRRect(
          line,
          Paint()
            ..color = accent.withValues(alpha: .7)
            ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 7));
    }
    canvas.drawRRect(line, Paint()..color = on);
  }

  @override
  bool shouldRepaint(_TidePainter old) => true;
}

/// A slider of the plain kind.
class Line extends StatefulWidget {
  const Line(this.value, {super.key, this.low = 0, this.high = 1, required this.onChanged, this.onEnd, this.label = '', this.middle, this.say});
  final double value, low, high;
  final void Function(double) onChanged;
  final void Function(double)? onEnd;
  final String label;

  /// A place it likes to stop at.
  final double? middle;
  final String Function(double)? say;
  @override
  State<Line> createState() => _LineState();
}

class _LineState extends State<Line> {
  bool held = false;
  double last = 0;
  double at(double x, double w) {
    var v = widget.low + (x / w).clamp(0, 1) * (widget.high - widget.low);
    if (widget.middle != null && (v - widget.middle!).abs() < (widget.high - widget.low) * .025) {
      if (last != widget.middle) HapticFeedback.selectionClick();
      v = widget.middle!;
    }
    return last = v;
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, span = widget.high - widget.low, p = ((widget.value - widget.low) / span).clamp(0.0, 1.0);
    void step(double by) {
      final v = (widget.value + span * by).clamp(widget.low, widget.high);
      widget.onChanged(v);
      widget.onEnd?.call(v);
    }

    String say(double by) => widget.say?.call((widget.value + span * by).clamp(widget.low, widget.high)) ?? '${((p + by).clamp(0, 1) * 100).round()}%';
    // What is laid out goes round what is said, and not the other way: a slider that is drawn
    // again from inside its own words is lost to TalkBack.
    return LayoutBuilder(
      builder: (_, box) => Semantics(
        slider: true,
        label: widget.label,
        value: say(0),
        increasedValue: say(.05),
        decreasedValue: say(-.05),
        onIncrease: () => step(.05),
        onDecrease: () => step(-.05),
        child: Pulled(
          behavior: HitTestBehavior.opaque,
          onHorizontalDragStart: (_) => setState(() => held = true),
          onHorizontalDragUpdate: (d) => widget.onChanged(at(d.localPosition.dx, box.maxWidth)),
          onHorizontalDragEnd: (_) {
            setState(() => held = false);
            widget.onEnd?.call(last);
          },
          onTapUp: (d) {
            final v = at(d.localPosition.dx, box.maxWidth);
            widget.onChanged(v);
            widget.onEnd?.call(v);
          },
          child: SizedBox(
            height: finger,
            width: box.maxWidth,
            child: Stack(alignment: Alignment.centerLeft, clipBehavior: Clip.none, children: [
              Container(height: 5, decoration: BoxDecoration(color: t.rest, borderRadius: BorderRadius.circular(3))),
              Container(height: 5, width: box.maxWidth * p, decoration: BoxDecoration(color: t.accent, borderRadius: BorderRadius.circular(3))),
              Positioned(
                left: (box.maxWidth * p - 9).clamp(-2, box.maxWidth - 16),
                child: AnimatedScale(
                  scale: held ? 1.25 : 1,
                  duration: t.quick,
                  child: Container(width: 18, height: 18, decoration: BoxDecoration(color: t.accent, shape: BoxShape.circle, boxShadow: t.plain ? null : const [BoxShadow(color: Color(0x55000000), blurRadius: 8, offset: Offset(0, 2))])),
                ),
              ),
            ]),
          ),
        ),
      ),
    );
  }
}

/// How much of something is done, round what it is.
class Ring extends StatelessWidget {
  const Ring(this.share, {super.key, required this.size, this.width = 3, this.child});
  final double share, size, width;
  final Widget? child;
  @override
  Widget build(BuildContext context) => CustomPaint(
        painter: _RingPainter(share, width, context.tone.accent, context.tone.text.withValues(alpha: .13)),
        child: SizedBox.square(dimension: size, child: Center(child: child)),
      );
}

class _RingPainter extends CustomPainter {
  _RingPainter(this.share, this.width, this.accent, this.rest);
  final double share, width;
  final Color accent, rest;
  @override
  void paint(Canvas canvas, Size size) {
    final r = Rect.fromLTWH(width / 2, width / 2, size.width - width, size.height - width);
    final p = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = width
      ..strokeCap = StrokeCap.round;
    canvas.drawArc(r, 0, 2 * math.pi, false, p..color = rest);
    if (share > .004) canvas.drawArc(r, -math.pi / 2, 2 * math.pi * share.clamp(0, 1), false, p..color = accent);
  }

  @override
  bool shouldRepaint(_RingPainter old) => old.share != share || old.accent != accent || old.rest != rest;
}

/// The three bars beside what plays.
class Bars extends StatefulWidget {
  const Bars({super.key, this.size = 18, this.color, this.on = true});
  final double size;
  final Color? color;
  final bool on;
  @override
  State<Bars> createState() => _BarsState();
}

class _BarsState extends State<Bars> {
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Pace(on: widget.on && t.moves, fps: _BarsPainter.fps, builder: (_, tick) => CustomPaint(size: Size.square(widget.size), painter: _BarsPainter(tick, widget.color ?? t.lit)));
  }
}

class _BarsPainter extends CustomPainter {
  _BarsPainter(this.beat, this.color) : super(repaint: beat);
  static const fps = 30;
  final ValueListenable<int> beat;
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    final w = size.width / 5, at = beat.value / fps / 1.1;
    for (var i = 0; i < 3; i++) {
      final h = size.height * (.35 + .65 * (.5 + .5 * math.sin((at + i * .31) * 2 * math.pi)) * const [.7, 1, .8][i]);
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromLTWH(i * 2 * w, size.height - h, w, h), Radius.circular(w / 2)), Paint()..color = color);
    }
  }

  @override
  bool shouldRepaint(_BarsPainter old) => old.color != color;
}

// ------------------------------------------------------------------------- places

/// The window's wash behind a page: one colour, and two soft lights in it.
class Sky extends StatelessWidget {
  const Sky({super.key, this.height = 420});
  final double height;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    if (t.plain) return const SizedBox.shrink();
    return IgnorePointer(child: RepaintBoundary(child: CustomPaint(size: Size(double.infinity, height), painter: _SkyPainter(t.wash, t.page, t.accent))));
  }
}

class _SkyPainter extends CustomPainter {
  _SkyPainter(this.wash, this.page, this.accent);
  final Color wash, page, accent;
  @override
  void paint(Canvas canvas, Size size) {
    final all = Offset.zero & size;
    canvas.clipRect(all);
    canvas.drawRect(all, Paint()..shader = LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [wash, page]).createShader(all));
    void light(Offset c, double r, double a) => canvas.drawCircle(c, r, Paint()..shader = RadialGradient(colors: [accent.withValues(alpha: a), accent.withValues(alpha: 0)], stops: const [0, 1]).createShader(Rect.fromCircle(center: c, radius: r)));
    light(Offset(size.width - 40, 20), 190, .17);
    light(Offset(10, size.height * .5), 180, .075);
  }

  @override
  bool shouldRepaint(_SkyPainter old) => old.wash != wash || old.page != page || old.accent != accent;
}

/// How much of the bottom the dock takes, so that the last row can be scrolled above it.
double dockRoom(BuildContext context) => MediaQuery.viewPaddingOf(context).bottom + (wide(context) ? 116 : 158);
bool wide(BuildContext context) => MediaQuery.sizeOf(context).width >= 760;

/// A phone on its side: hardly any height, so that what stands above a list goes with it.
bool low(BuildContext context) => MediaQuery.sizeOf(context).height < 560;

/// Low, and with room for two things beside each other. Half a phone's screen is low and
/// narrow: there one stays under the other, until hardly anything is left.
bool lying(BuildContext context) => low(context) && (MediaQuery.sizeOf(context).width > 560 || MediaQuery.sizeOf(context).height < 380);

/// Text so large that a word and what is chosen for it no longer fit in one line.
bool roomy(BuildContext context) => MediaQuery.textScalerOf(context).scale(14) > 17.4;

/// A page that scrolls under the dock, with the sky behind it.
class Sheet extends StatelessWidget {
  const Sheet({super.key, required this.slivers, this.sky = true, this.onRefresh, this.controller, this.top = true, this.room = true, this.skyHeight = 420});
  final List<Widget> slivers;
  final bool sky, top, room;
  final double skyHeight;
  final Future<void> Function()? onRefresh;
  final ScrollController? controller;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    Widget list = CustomScrollView(
      controller: controller,
      keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
      physics: const AlwaysScrollableScrollPhysics(parent: BouncingScrollPhysics()),
      slivers: [
        if (top) SliverPadding(padding: EdgeInsets.only(top: MediaQuery.paddingOf(context).top + 8)),
        ...slivers,
        SliverPadding(padding: EdgeInsets.only(bottom: room ? dockRoom(context) : MediaQuery.viewPaddingOf(context).bottom + 24)),
      ],
    );
    if (onRefresh != null) list = RefreshIndicator(onRefresh: onRefresh!, color: t.onAccent, backgroundColor: t.accent, edgeOffset: MediaQuery.paddingOf(context).top, child: list);
    return Material(color: t.page, child: Stack(children: [if (sky) Positioned(left: 0, right: 0, top: 0, child: Sky(height: skyHeight)), _Veiled(list)]));
  }
}

/// What is scrolled goes under the clock without being mixed up with it.
class _Veiled extends StatefulWidget {
  const _Veiled(this.child);
  final Widget child;
  @override
  State<_Veiled> createState() => _VeiledState();
}

class _VeiledState extends State<_Veiled> {
  bool on = false;
  @override
  Widget build(BuildContext context) {
    final t = context.tone, top = MediaQuery.paddingOf(context).top;
    return NotificationListener<ScrollUpdateNotification>(
      onNotification: (n) {
        final now = n.metrics.pixels > 24;
        if (n.depth == 0 && n.metrics.axis == Axis.vertical && now != on) setState(() => on = now);
        return false;
      },
      child: Stack(children: [
        widget.child,
        if (top > 0)
          Positioned(
            left: 0,
            right: 0,
            top: 0,
            height: top + 14,
            child: IgnorePointer(child: AnimatedOpacity(opacity: on ? 1 : 0, duration: t.quick, child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.wash, t.wash.withValues(alpha: .9), t.wash.withValues(alpha: 0)], stops: const [0, .6, 1]))))),
          ),
      ]),
    );
  }
}

/// Something that is asked again and again while the app is seen. Behind another app, or with
/// the screen off, it rests, and it is asked at once when the app is back.
class Beat with WidgetsBindingObserver {
  Beat(this.every, this.what) {
    WidgetsBinding.instance.addObserver(this);
    final now = WidgetsBinding.instance.lifecycleState;
    if (now == null || _seen(now)) _on();
  }
  final Duration every;
  final void Function() what;
  Timer? _timer;
  static bool _seen(AppLifecycleState s) => s == AppLifecycleState.resumed || s == AppLifecycleState.inactive;
  void _on() => _timer ??= Timer.periodic(every, (_) => what());
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (!_seen(state)) {
      _timer?.cancel();
      _timer = null;
    } else if (_timer == null) {
      _on();
      what();
    }
  }

  void end() {
    WidgetsBinding.instance.removeObserver(this);
    _timer?.cancel();
  }
}

/// Tells what moves slowly when to draw itself again, so many times a second and only while it is
/// wanted and seen. An animation asks the phone for every picture its screen can show, sixty or a
/// hundred and twenty a second, also where it uses four of them.
class Pace extends StatefulWidget {
  const Pace({super.key, required this.on, required this.fps, required this.builder});
  final bool on;
  final int fps;
  final Widget Function(BuildContext, ValueListenable<int> tick) builder;
  @override
  State<Pace> createState() => _PaceState();
}

class _PaceState extends State<Pace> {
  final tick = ValueNotifier(0);
  Beat? beat;
  int pace = 0;

  void check() {
    final now = widget.on && TickerMode.valuesOf(context).enabled ? widget.fps : 0;
    if (now == pace) return;
    pace = now;
    beat?.end();
    beat = now == 0 ? null : Beat(Duration(microseconds: 1000000 ~/ now), () => tick.value++);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    check();
  }

  @override
  void didUpdateWidget(Pace old) {
    super.didUpdateWidget(old);
    check();
  }

  @override
  void dispose() {
    beat?.end();
    tick.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => RepaintBoundary(child: widget.builder(context, tick));
}

/// Passes a beat on only when what is seen would be another: a screen on which nothing moved
/// is not drawn again.
class Changed implements Listenable {
  Changed(this.tick, this.seen);
  final Listenable tick;
  final Object Function() seen;
  final _told = <VoidCallback, VoidCallback>{};
  @override
  void addListener(VoidCallback listener) {
    var was = seen();
    void look() {
      final now = seen();
      if (now == was) return;
      was = now;
      listener();
    }

    tick.addListener(_told[listener] = look);
  }

  @override
  void removeListener(VoidCallback listener) {
    final look = _told.remove(listener);
    if (look != null) tick.removeListener(look);
  }
}

SliverToBoxAdapter one(Widget child) => SliverToBoxAdapter(child: child);

/// The head of a page inside another: the way back, its name and what can be done.
class Head extends StatelessWidget {
  const Head(this.title, {super.key, this.actions = const [], this.back = true, this.mark = false, this.icon = 'arrow-back'});
  final String title, icon;
  final List<Widget> actions;
  final bool back, mark;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Padding(
      padding: EdgeInsets.fromLTRB(mark ? 16 : 8, 0, 8, 0),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 50),
        child: Row(children: [
          if (back && !mark) Tap(icon, 'Back', () => Navigator.maybePop(context)),
          if (mark && !wide(context)) ...[const Mark(size: 38), const SizedBox(width: 12)],
          Expanded(child: Padding(padding: EdgeInsets.only(left: back && !mark ? 4 : 0), child: Semantics(header: true, child: mark ? FittedBox(fit: BoxFit.scaleDown, alignment: Alignment.centerLeft, child: Text(title, maxLines: 1, style: t.h1.copyWith(fontSize: 28))) : Text(title, maxLines: roomy(context) ? 2 : 1, overflow: TextOverflow.ellipsis, style: t.h2)))),
          ...actions,
        ]),
      ),
    );
  }
}

class Choice extends StatelessWidget {
  const Choice(this.label, {super.key, this.on = false, required this.onTap, this.icon, this.soft = false, this.pick = false, this.height = 37, this.room = 0});
  final String label;
  final bool on, soft, pick;
  final VoidCallback? onTap;
  final String? icon;
  final double height;

  /// How much more than is seen of it can be pressed, above and below.
  final double room;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final ink = on ? (soft ? t.onBox : t.onAccent) : t.text;
    return Press(
      onTap: onTap,
      on: on,
      pick: pick,
      label: label,
      child: Padding(
        padding: EdgeInsets.symmetric(vertical: math.max(room, (finger - height) / 2)),
        child: AnimatedContainer(
          duration: t.quick,
          constraints: BoxConstraints(minHeight: height),
          padding: const EdgeInsets.symmetric(horizontal: 15),
          decoration: BoxDecoration(color: on ? (soft ? t.box : t.accent) : t.tile, borderRadius: BorderRadius.circular(height)),
          child: Row(mainAxisSize: MainAxisSize.min, spacing: 7, children: [
            if (icon != null) Glyph(icon!, size: 16, color: ink),
            Text(label, style: t.t1.copyWith(fontSize: 14, color: ink, fontWeight: on ? FontWeight.w600 : FontWeight.w500)),
          ]),
        ),
      ),
    );
  }
}

Widget choices(List<String> names, String on, void Function(String) tap, {double pad = 16}) => SizedBox(
      height: finger,
      child: ListView.separated(
        scrollDirection: Axis.horizontal,
        padding: EdgeInsets.symmetric(horizontal: pad),
        itemCount: names.length,
        separatorBuilder: (_, _) => const SizedBox(width: 8),
        itemBuilder: (_, i) => Choice(names[i], on: names[i] == on, pick: true, onTap: () => tap(names[i])),
      ),
    );

/// A wide button.
class Big extends StatelessWidget {
  const Big(this.label, this.onTap, {super.key, this.icon, this.on = false, this.height = 54, this.danger = false});
  final String label;
  final VoidCallback? onTap;
  final String? icon;
  final bool on, danger;
  final double height;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final ink = on ? t.onAccent : danger ? t.danger : t.text;
    return Press(
      onTap: onTap,
      label: label,
      haptic: on,
      child: Opacity(
        opacity: onTap == null ? .5 : 1,
        child: Container(
          constraints: BoxConstraints(minHeight: height),
          padding: const EdgeInsets.symmetric(horizontal: 16),
          decoration: BoxDecoration(color: on ? t.accent : t.tile, borderRadius: BorderRadius.circular(height / 2)),
          child: Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 10, children: [
            if (icon != null) Glyph(icon!, size: 21, color: ink),
            // Rather a little smaller than cut off.
            Flexible(child: FittedBox(fit: BoxFit.scaleDown, child: Text(label, maxLines: 1, style: t.t1.copyWith(fontSize: 16, color: ink)))),
          ]),
        ),
      ),
    );
  }
}

class Flip extends StatelessWidget {
  const Flip(this.on, this.onTap, {super.key, this.label});
  final bool on;

  /// What it switches, for whoever does not see it. Without one, what it stands in says it.
  final String? label;
  final VoidCallback? onTap;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    // Drawn 27 high, and pressed anywhere around it.
    final seen = GestureDetector(
      onTap: onTap,
      behavior: HitTestBehavior.opaque,
      excludeFromSemantics: true,
      child: SizedBox(
        width: finger,
        height: finger,
        child: Center(
          child: AnimatedContainer(
            duration: t.quick,
            width: 46,
            height: 27,
            padding: const EdgeInsets.all(3),
            decoration: BoxDecoration(color: on ? t.accent : t.high, borderRadius: BorderRadius.circular(14)),
            child: AnimatedAlign(duration: t.quick, curve: Tone.ease, alignment: on ? Alignment.centerRight : Alignment.centerLeft, child: Container(width: 21, height: 21, decoration: BoxDecoration(color: on ? t.onAccent : t.faint, shape: BoxShape.circle))),
          ),
        ),
      ),
    );
    return label == null ? seen : Semantics(toggled: on, label: label, onTap: onTap, child: seen);
  }
}

/// One of a few, side by side.
class Segments extends StatelessWidget {
  const Segments(this.names, this.on, this.tap, {super.key, this.height = 38});
  final List<String> names;
  final String on;
  final void Function(String) tap;
  final double height;
  @override
  Widget build(BuildContext context) {
    final t = context.tone, scaler = MediaQuery.textScalerOf(context);
    final style = t.t1.copyWith(fontSize: 13.5, fontWeight: FontWeight.w600);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 4),
      decoration: BoxDecoration(color: t.tile, borderRadius: BorderRadius.circular(17)),
      child: LayoutBuilder(builder: (_, box) {
        // Where the longest does not fit, all of them are drawn smaller, and not that one alone.
        final room = (box.maxWidth - 3 * (names.length - 1)) / names.length - 6;
        var widest = 1.0;
        for (final n in names) {
          final p = TextPainter(text: TextSpan(text: n, style: style), textScaler: scaler, textDirection: TextDirection.ltr, maxLines: 1)..layout();
          widest = math.max(widest, p.width);
          p.dispose();
        }
        // Several words stand on two lines before they become too small to read.
        final two = room / widest < .8 && names.every((n) => n.contains(' ')), size = scaler.scale(13.5) * math.min(1, room * (two ? 1.7 : 1) / widest);
        return Row(spacing: 3, children: [
        for (final n in names)
          Expanded(
            child: Press(
              on: n == on,
              pick: true,
              label: n,
              onTap: () => tap(n),
              // The rim above and below is pressed as well.
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: AnimatedContainer(
                  duration: t.quick,
                  constraints: BoxConstraints(minHeight: math.max(height, finger - 8)),
                  alignment: Alignment.center,
                  decoration: BoxDecoration(color: n == on ? t.box : t.box.withValues(alpha: 0), borderRadius: BorderRadius.circular(13)),
                  child: two ? Text(n, maxLines: 2, textAlign: TextAlign.center, textScaler: TextScaler.noScaling, style: t.t1.copyWith(fontSize: size, color: n == on ? t.onBox : t.muted, fontWeight: n == on ? FontWeight.w600 : FontWeight.w500)) : FittedBox(fit: BoxFit.scaleDown, child: Text(n, textScaler: TextScaler.noScaling, style: t.t1.copyWith(fontSize: size, color: n == on ? t.onBox : t.muted, fontWeight: n == on ? FontWeight.w600 : FontWeight.w500))),
                ),
              ),
            ),
          ),
        ]);
      }),
    );
  }
}

/// A word and what is chosen for it: side by side, and one above the other when text is large.
class Pick extends StatelessWidget {
  const Pick(this.name, this.child, {super.key, this.width = 84});
  final String name;
  final Widget child;
  final double width;
  @override
  Widget build(BuildContext context) {
    final word = Text(name, style: context.tone.t1);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 5),
      child: roomy(context) ? Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 6, children: [word, child]) : Row(children: [SizedBox(width: width, child: word), Expanded(child: child)]),
    );
  }
}

/// A group of rows on a panel.
class Group extends StatelessWidget {
  const Group(this.rows, {super.key, this.pad = EdgeInsets.zero});
  final List<Widget> rows;
  final EdgeInsets pad;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Container(
      margin: const EdgeInsets.symmetric(horizontal: 16),
      padding: pad,
      decoration: BoxDecoration(color: t.light ? t.panel : t.panel.withValues(alpha: .9), borderRadius: t.r(24)),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: rows),
    );
  }
}

class Entry extends StatelessWidget {
  const Entry(this.title, {super.key, this.note = '', this.icon, this.end, this.onTap, this.lead, this.danger = false, this.noteColor});
  final String title, note;
  final String? icon;
  final Widget? end, lead;
  final VoidCallback? onTap;
  final bool danger;
  final Color? noteColor;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final body = Padding(
      // As high as ever: a switch at the end fills more of it.
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: finger),
        child: Row(spacing: 14, children: [
          ?lead,
          if (icon != null) Plate(icon!),
          Expanded(
            child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, spacing: 1, children: [
              Text(title, style: t.t1.copyWith(color: danger ? t.danger : null)),
              if (note.isNotEmpty) Text(note, style: t.t2.copyWith(color: noteColor)),
            ]),
          ),
          if (end != null) end! else if (onTap != null) Glyph('forward', size: 17, color: t.faint),
        ]),
      ),
    );
    return onTap == null ? body : Press(small: .985, onTap: onTap, child: body);
  }
}

class Plate extends StatelessWidget {
  const Plate(this.icon, {super.key, this.size = 42, this.on = false, this.soft = true});
  final String icon;
  final double size;
  final bool on, soft;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(color: on ? t.accent : soft ? t.box : t.tile, borderRadius: t.r(size * .33)),
      child: Glyph(icon, size: size * .5, color: on ? t.onAccent : soft ? t.onBox : t.muted),
    );
  }
}

/// A heart on the accent, for Liked Songs.
class LikedArt extends StatelessWidget {
  const LikedArt(this.size, {super.key, this.radius = 14, this.icon = 'liked'});
  final double size, radius;
  final String icon;
  @override
  Widget build(BuildContext context) => Container(width: size, height: size, alignment: Alignment.center, decoration: BoxDecoration(color: context.tone.accent, borderRadius: context.tone.r(radius)), child: Glyph(icon, size: size * .42, color: context.tone.onAccent));
}

/// Nothing to show, and the one thing to do about it.
class Nothing extends StatelessWidget {
  const Nothing(this.title, this.note, {super.key, this.icon, this.moon, this.action, this.onTap, this.small = false});
  final String title, note;
  final String? icon, action;
  final double? moon;
  final VoidCallback? onTap;
  final bool small;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Center(
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: 36, vertical: small ? 28 : 40),
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          if (moon != null)
            Stack(alignment: Alignment.center, children: [Moon(small ? 120 : 210, moon!), if (icon != null) Glyph(icon!, size: small ? 30 : 54, color: t.muted)])
          else if (icon != null)
            Container(
                width: small ? 76 : 116,
                height: small ? 76 : 116,
                alignment: Alignment.center,
                decoration: BoxDecoration(color: t.box, borderRadius: t.r(small ? 26 : 36), boxShadow: t.shadow(.6)),
                child: Glyph(icon!, size: small ? 32 : 48, color: t.onBox)),
          const SizedBox(height: 20),
          Text(title, textAlign: TextAlign.center, style: small ? t.h2 : t.h1.copyWith(fontSize: 26)),
          const SizedBox(height: 6),
          Text(note, textAlign: TextAlign.center, style: t.body.copyWith(color: t.muted)),
          if (action != null) ...[
            const SizedBox(height: 18),
            IntrinsicWidth(child: Big(action!, onTap, on: true, height: 50)),
          ],
        ]),
      ),
    );
  }
}

/// A page that could not be read: why, and again.
class Failed extends StatelessWidget {
  const Failed(this.why, this.again, {super.key});
  final String why;
  final VoidCallback again;
  @override
  Widget build(BuildContext context) => App.it.settings['offline'] == true
      ? Nothing('New moon', 'You are offline. Your own songs and downloads still play.', icon: 'offline', moon: .04, action: 'Go online', onTap: () async {
          await App.it.set('offline', false);
          again();
        })
      : Nothing('That did not work', why, icon: 'alert', moon: .1, action: 'Try again', onTap: again);
}

/// What is there before what will be there.
class Ghost extends StatelessWidget {
  const Ghost({super.key, this.width, required this.height, this.radius = 14});
  final double? width;
  final double height, radius;
  @override
  Widget build(BuildContext context) => Container(width: width, height: height, decoration: BoxDecoration(color: context.tone.tile, borderRadius: context.tone.r(radius)));
}

/// Comes in when it is first seen, a little after what is before it.
class Arrive extends StatefulWidget {
  const Arrive(this.order, {super.key, required this.child});
  final int order;
  final Widget child;
  @override
  State<Arrive> createState() => _ArriveState();
}

class _ArriveState extends State<Arrive> with SingleTickerProviderStateMixin {
  late final a = AnimationController(vsync: this, duration: const Duration(milliseconds: 460));
  late final c = CurvedAnimation(parent: a, curve: Tone.ease);
  late final up = Tween(begin: const Offset(0, .06), end: Offset.zero).animate(c);
  @override
  void initState() {
    super.initState();
    Future<void>.delayed(Duration(milliseconds: 45 * widget.order.clamp(0, 8)), () => mounted ? a.forward() : null);
  }

  @override
  void dispose() {
    c.dispose();
    a.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => context.tone.moves ? FadeTransition(opacity: c, child: SlideTransition(position: up, child: widget.child)) : widget.child;
}

// ------------------------------------------------------------------------- sheets

/// A card that comes up from below, and goes when it is pulled down.
Future<T?> sheet<T>(BuildContext context, Widget Function(BuildContext) body, {String? title, List<Widget> Function(BuildContext)? actions, double? height}) => showModalBottomSheet<T>(
      context: context,
      isScrollControlled: true,
      useRootNavigator: true,
      backgroundColor: Colors.transparent,
      barrierColor: context.tone.light ? const Color(0x661b1a1d) : const Color(0xa6000000),
      elevation: 0,
      sheetAnimationStyle: context.tone.moves ? const AnimationStyle(duration: Duration(milliseconds: 360), reverseDuration: Duration(milliseconds: 240), curve: Tone.ease) : AnimationStyle.noAnimation,
      constraints: const BoxConstraints(maxWidth: 560),
      builder: (c) {
        final t = c.tone, media = MediaQuery.of(c);
        return Padding(
          padding: EdgeInsets.fromLTRB(8, 0, 8, math.max(media.viewPadding.bottom, 10) + media.viewInsets.bottom),
          child: Container(
            constraints: BoxConstraints(maxHeight: media.size.height - View.of(c).viewPadding.top / View.of(c).devicePixelRatio - 24 - media.viewInsets.bottom),
            height: height == null ? null : media.size.height * height,
            decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.washPanel, t.panel], stops: const [0, .34]), color: t.panel, borderRadius: t.r(34), boxShadow: t.shadow(), border: Border.all(color: t.edge)),
            clipBehavior: Clip.antiAlias,
            child: Material(
              type: MaterialType.transparency,
              child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, children: [
                Center(child: Container(width: 38, height: 5, margin: const EdgeInsets.only(top: 10, bottom: 6), decoration: BoxDecoration(color: t.high, borderRadius: BorderRadius.circular(3)))),
                if (title != null)
                  Padding(
                    padding: const EdgeInsets.fromLTRB(22, 0, 10, 6),
                    child: ConstrainedBox(constraints: const BoxConstraints(minHeight: 48), child: Row(children: [Expanded(child: Semantics(header: true, child: Text(title, style: t.h2.copyWith(fontSize: 22)))), ...?actions?.call(c)])),
                  ),
                Flexible(child: body(c)),
              ]),
            ),
          ),
        );
      },
    );

/// A list of things to do, in a sheet.
Widget acts(List<Widget> rows) => SingleChildScrollView(padding: const EdgeInsets.only(bottom: 12), child: Column(mainAxisSize: MainAxisSize.min, children: rows));

class Act extends StatelessWidget {
  const Act(this.icon, this.label, this.onTap, {super.key, this.note = '', this.danger = false});
  final String icon, label, note;
  final VoidCallback onTap;
  final bool danger;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final ink = danger ? t.danger : t.text;
    return Press(
      small: .985,
      onTap: () {
        Navigator.pop(context);
        onTap();
      },
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 14),
        child: Row(spacing: 18, children: [
          // The words lead; the icon beside them is quieter, as in the window's menus.
          Glyph(icon, size: 22, color: danger ? ink : t.muted),
          Expanded(child: Text(label, style: t.t1.copyWith(fontWeight: FontWeight.w500, fontSize: 15.5, color: ink))),
          if (note.isNotEmpty) ConstrainedBox(constraints: const BoxConstraints(maxWidth: 150), child: Text(note, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)),
        ]),
      ),
    );
  }
}

/// A line to write on.
class Field extends StatelessWidget {
  const Field(this.controller, {super.key, this.hint = '', this.icon, this.onChanged, this.onDone, this.auto = false, this.hidden = false, this.end, this.type, this.action});
  final TextEditingController controller;
  final String hint;
  final String? icon;
  final void Function(String)? onChanged, onDone;
  final bool auto, hidden;
  final Widget? end;
  final TextInputType? type;
  final TextInputAction? action;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Container(
      constraints: const BoxConstraints(minHeight: 54),
      padding: const EdgeInsets.only(left: 18, right: 6),
      decoration: BoxDecoration(color: t.light ? t.panel : t.tile, borderRadius: BorderRadius.circular(28), border: Border.all(color: t.edge)),
      child: Row(children: [
        if (icon != null) ...[Glyph(icon!, size: 21, color: t.lit), const SizedBox(width: 12)],
        Expanded(
          child: TextField(
            controller: controller,
            autofocus: auto,
            obscureText: hidden,
            autocorrect: false,
            enableSuggestions: !hidden,
            keyboardType: type,
            textInputAction: action,
            onChanged: onChanged,
            onSubmitted: onDone,
            onTapOutside: (_) => FocusManager.instance.primaryFocus?.unfocus(),
            style: t.body.copyWith(fontSize: 16),
            decoration: InputDecoration(isCollapsed: true, contentPadding: const EdgeInsets.symmetric(vertical: 14), border: InputBorder.none, hintText: hint, hintStyle: t.body.copyWith(fontSize: 16, color: t.faint)),
          ),
        ),
        ?end,
      ]),
    );
  }
}

Future<String?> askName(BuildContext context, String title, String start, {String button = 'Save'}) {
  final field = TextEditingController(text: start)..selection = TextSelection(baseOffset: 0, extentOffset: start.length);
  void done(BuildContext c) => field.text.trim().isEmpty ? null : Navigator.pop(c, field.text.trim());
  return sheet<String>(
    context,
    title: title,
    (c) => Padding(
      padding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
      child: Column(mainAxisSize: MainAxisSize.min, spacing: 12, children: [Field(field, auto: true, onDone: (_) => done(c), hint: 'Name'), Big(button, () => done(c), on: true)]),
    ),
  ).whenComplete(field.dispose);
}

Future<bool> sure(BuildContext context, String title, String note, String yes, {bool danger = true}) async =>
    await sheet<bool>(
      context,
      title: title,
      (c) => Padding(
        padding: const EdgeInsets.fromLTRB(22, 0, 22, 18),
        child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [
          Text(note, style: c.tone.body.copyWith(color: c.tone.muted)),
          const SizedBox(height: 6),
          Big(yes, () => Navigator.pop(c, true), on: !danger, danger: danger),
          Big('Cancel', () => Navigator.pop(c, false)),
        ]),
      ),
    ) ==
    true;

Route<T> page<T>(Widget child) => _Page(builder: (_) => child);

/// Android tells every page that is the last of its own navigator about a back gesture. One in
/// a tab leaves it alone while the player, a page or a sheet lies over it, and while another tab
/// is seen: it closed along with what was in front, or in its place.
class _Page<T> extends MaterialPageRoute<T> {
  _Page({required super.builder});
  @override
  bool get popGestureEnabled {
    final own = navigator;
    if (own == null || !super.popGestureEnabled) return false;
    final root = Navigator.of(own.context, rootNavigator: true);
    return own == root || !root.canPop() && TickerMode.getValuesNotifier(own.context).value.enabled;
  }
}

/// What is moved under the finger, taken hold of as soon as it is touched: the sheet it is
/// in does not scroll instead. It tells where the finger is, and when it is lifted.
class Grab extends StatefulWidget {
  const Grab({super.key, required this.down, required this.move, required this.end, this.twice, required this.child});
  final void Function(Offset at) down, end;
  final void Function(Offset at, Offset by) move;
  final VoidCallback? twice;
  final Widget child;
  @override
  State<Grab> createState() => _GrabState();
}

class _AtOnce extends PanGestureRecognizer {
  @override
  void addAllowedPointer(PointerDownEvent event) {
    super.addAllowedPointer(event);
    resolve(GestureDisposition.accepted);
  }
}

class _GrabState extends State<Grab> {
  Offset at = Offset.zero;
  double gone = 0;
  DateTime? tapped;

  @override
  Widget build(BuildContext context) => RawGestureDetector(
        behavior: HitTestBehavior.opaque,
        gestures: {
          _AtOnce: GestureRecognizerFactoryWithHandlers<_AtOnce>(_AtOnce.new, (r) => r
            ..dragStartBehavior = DragStartBehavior.down
            ..gestureSettings = const DeviceGestureSettings(touchSlop: 1)
            ..onStart = (d) {
              gone = 0;
              widget.down(at = d.localPosition);
            }
            ..onUpdate = (d) {
              gone += d.delta.distance;
              widget.move(at = d.localPosition, d.delta);
            }
            ..onEnd = (_) {
              widget.end(at);
              final now = DateTime.now(), tap = gone < 8;
              if (tap && tapped != null && now.difference(tapped!).inMilliseconds < 320) {
                tapped = null;
                widget.twice?.call();
              } else {
                tapped = tap ? now : null;
              }
            }),
        },
        child: widget.child,
      );
}

/// Controls that are pulled in one direction inside something that scrolls in the other: a
/// short pull is enough.
class Pulled extends GestureDetector {
  Pulled({super.key, super.behavior, super.onHorizontalDragStart, super.onHorizontalDragUpdate, super.onHorizontalDragEnd, super.onHorizontalDragCancel, super.onTapDown, super.onTapUp, super.onTapCancel, super.child});
  @override
  Widget build(BuildContext context) => MediaQuery(
        data: MediaQuery.of(context).copyWith(gestureSettings: const DeviceGestureSettings(touchSlop: 4)),
        child: Builder(builder: (c) => super.build(c)),
      );
}
