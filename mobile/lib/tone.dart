import 'dart:math' as math;

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'glyphs.dart';

/// The colours and shapes everything is drawn in. The core works them out from the one
/// accent, as it does for the window.
class Tone {
  Tone._(this._c, {this.light = false, this.plain = false, this.still = false, this.corner = 1, this.density = 1, this.size = 1});

  factory Tone(Map<String, dynamic> m) {
    Color of(String key) => Color(0xff000000 | (int.tryParse('${m[key] ?? ''}'.replaceFirst('#', ''), radix: 16) ?? 0x888888));
    double num_(String key) => (m[key] as num? ?? 1).toDouble();
    return Tone._(
      [for (final k in _keys) of(k)],
      light: m['light'] == true,
      plain: m['plain'] == true,
      still: m['still'] == true,
      corner: num_('corner'),
      density: num_('density'),
      size: num_('text_size').clamp(.8, 1.4),
    );
  }
  static const _keys = ['ground', 'page', 'panel', 'raised', 'high', 'text', 'muted', 'faint', 'line', 'danger', 'accent', 'on_accent', 'lit', 'box', 'on_box', 'wash', 'wash_panel', 'wash_foot', 'bar', 'bar_end', 'brand', 'brand_foot'];
  final List<Color> _c;
  final bool light, plain, still;
  final double corner, density, size;

  Color get ground => _c[0];
  Color get page => _c[1];
  Color get panel => _c[2];
  Color get raised => _c[3];
  Color get high => _c[4];
  Color get text => _c[5];
  Color get muted => _c[6];
  Color get faint => _c[7];
  Color get line => _c[8];
  Color get danger => _c[9];
  Color get accent => _c[10];
  Color get onAccent => _c[11];

  /// The accent as words are written in it.
  Color get lit => _c[12];
  Color get box => _c[13];
  Color get onBox => _c[14];
  Color get wash => _c[15];
  Color get washPanel => _c[16];
  Color get washFoot => _c[17];
  Color get bar => _c[18];
  Color get barEnd => _c[19];
  Color get brand => _c[20];
  Color get brandFoot => _c[21];
  Color get tile => text.withValues(alpha: light ? .06 : .075);
  Color get edge => text.withValues(alpha: light ? .07 : .08);
  Color get rest => text.withValues(alpha: .17);
  Color get on => light ? const Color(0xff1b1a1d) : const Color(0xffffffff);

  /// Whether things move and shine.
  bool get moves => !plain && !still;
  Duration get quick => moves ? const Duration(milliseconds: 180) : Duration.zero;
  Duration get calm => moves ? const Duration(milliseconds: 420) : Duration.zero;
  static const ease = Cubic(.2, .8, .2, 1);
  BorderRadius r(double radius) => BorderRadius.circular(radius * corner);
  List<BoxShadow> shadow([double depth = 1]) => plain ? const [] : [BoxShadow(color: Color.fromRGBO(0, 0, 0, light ? .13 * depth : .5 * depth), blurRadius: 34 * depth, offset: Offset(0, 14 * depth))];
  LinearGradient get barFill => LinearGradient(colors: [bar, barEnd], stops: const [0, .8], begin: Alignment.centerLeft, end: Alignment.centerRight);

  // Inter is drawn to sit close.
  TextStyle _t(double size, FontWeight weight, double line, {double space = 0, Color? color}) =>
      TextStyle(fontFamily: 'Inter', fontSize: size, fontWeight: weight, height: line / size, letterSpacing: space * size, color: color ?? text, leadingDistribution: TextLeadingDistribution.even);
  TextStyle get t1 => _t(15, FontWeight.w600, 20);
  TextStyle get t2 => _t(13, FontWeight.w400, 18, color: muted);
  TextStyle get body => _t(15, FontWeight.w400, 21);
  TextStyle get h1 => _t(30, FontWeight.w700, 36, space: -.022);
  TextStyle get h2 => _t(20, FontWeight.w700, 26, space: -.012);
  TextStyle get h3 => _t(12.5, FontWeight.w600, 18, color: faint);
  TextStyle big(double size) => _t(size, FontWeight.w700, size * 1.1, space: size > 40 ? -.04 : -.026);
  TextStyle get digits => const TextStyle(fontFeatures: [FontFeature.tabularFigures()]);

  ThemeData get theme {
    final scheme = ColorScheme.fromSeed(seedColor: accent, brightness: light ? Brightness.light : Brightness.dark).copyWith(surface: page, primary: accent, onPrimary: onAccent, onSurface: text, secondary: accent, error: danger);
    return ThemeData(
      colorScheme: scheme,
      scaffoldBackgroundColor: page,
      canvasColor: page,
      fontFamily: 'Inter',
      splashFactory: NoSplash.splashFactory,
      highlightColor: Colors.transparent,
      textSelectionTheme: TextSelectionThemeData(cursorColor: lit, selectionColor: accent.withValues(alpha: .3), selectionHandleColor: accent),
      textTheme: TextTheme(bodyLarge: body, bodyMedium: body, bodySmall: t2, titleMedium: t1, labelLarge: t1),
      pageTransitionsTheme: PageTransitionsTheme(builders: {TargetPlatform.android: moves ? const PredictiveBackPageTransitionsBuilder() : const _Still()}),
      snackBarTheme: SnackBarThemeData(
        behavior: SnackBarBehavior.floating,
        backgroundColor: raised,
        contentTextStyle: t1.copyWith(fontSize: 14),
        actionTextColor: lit,
        elevation: plain ? 0 : 8,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(22)),
      ),
    );
  }
}

class _Still extends PageTransitionsBuilder {
  const _Still();
  @override
  Widget buildTransitions<T>(PageRoute<T> route, BuildContext context, Animation<double> a, Animation<double> b, Widget child) => child;
}

class Look extends InheritedWidget {
  const Look({super.key, required this.tone, required super.child});
  final Tone tone;
  @override
  bool updateShouldNotify(Look old) => old.tone != tone;
}

/// The window's own colours, for what is drawn before the core has answered.
final firstTone = Tone(const {
  'ground': '#080808', 'page': '#0a0a0a', 'panel': '#121212', 'raised': '#1d1d20', 'high': '#2a2a2e', 'text': '#e6e6e8', 'muted': '#c4c1cb', 'faint': '#9d9aa6', 'line': '#333338', 'danger': '#ffb4ab',
  'accent': '#a49fe0', 'on_accent': '#1b1830', 'lit': '#b2adec', 'box': '#262531', 'on_box': '#dad7f5', 'wash': '#24242f', 'wash_panel': '#201f28', 'wash_foot': '#131314', 'bar': '#27272d', 'bar_end': '#131314', 'brand': '#7f5ae9', 'brand_foot': '#321287',
  'corner': 1, 'density': 1, 'text_size': 1,
});

extension ToneOf on BuildContext {
  Tone get tone => dependOnInheritedWidgetOfExactType<Look>()?.tone ?? firstTone;
}

// ------------------------------------------------------------------------- icons

/// One of the window's icons.
class Glyph extends StatelessWidget {
  const Glyph(this.name, {super.key, this.size = 22, this.color});
  final String name;
  final double size;
  final Color? color;
  @override
  Widget build(BuildContext context) => CustomPaint(size: Size.square(size), painter: _GlyphPainter(name, color ?? DefaultTextStyle.of(context).style.color ?? context.tone.text));
}

class _GlyphPainter extends CustomPainter {
  _GlyphPainter(this.name, this.color);
  final String name;
  final Color color;
  static final _paths = <String, List<(Path, bool, bool, double)>>{};
  @override
  void paint(Canvas canvas, Size size) {
    final glyph = glyphs[name];
    if (glyph == null) return;
    final parts = _paths[name] ??= [for (final (d, fill, draw, wide) in glyph.$2) (pathOf(d), fill, draw, wide)];
    canvas.scale(size.width / glyph.$1);
    for (final (path, fill, draw, wide) in parts) {
      if (fill) canvas.drawPath(path, Paint()..color = color);
      if (draw) {
        canvas.drawPath(
            path,
            Paint()
              ..color = color
              ..style = PaintingStyle.stroke
              ..strokeWidth = wide
              ..strokeCap = StrokeCap.round
              ..strokeJoin = StrokeJoin.round);
      }
    }
  }

  @override
  bool shouldRepaint(_GlyphPainter old) => old.name != name || old.color != color;
}

/// A path as SVG writes it.
Path pathOf(String d) {
  final tokens = RegExp(r'[a-zA-Z]|[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?').allMatches(d).map((m) => m[0]!).toList();
  final path = Path();
  var i = 0, x = 0.0, y = 0.0, sx = 0.0, sy = 0.0, cx = 0.0, cy = 0.0;
  var cmd = '', last = '';
  bool isCmd(String t) => RegExp(r'^[a-zA-Z]$').hasMatch(t);
  double n() => double.parse(tokens[i++]);
  // An arc's two flags may stand together with what follows them.
  bool flag() {
    final t = tokens[i];
    if (t.length > 1 && (t[0] == '0' || t[0] == '1') && !t.startsWith('0.') && !t.startsWith('1.')) {
      tokens[i] = t.substring(1);
      return t[0] == '1';
    }
    i++;
    return t.startsWith('1');
  }

  while (i < tokens.length) {
    if (isCmd(tokens[i])) {
      cmd = tokens[i++];
    } else if (cmd == 'M') {
      cmd = 'L';
    } else if (cmd == 'm') {
      cmd = 'l';
    }
    final rel = cmd == cmd.toLowerCase();
    final ox = rel ? x : 0.0, oy = rel ? y : 0.0;
    switch (cmd.toUpperCase()) {
      case 'M':
        x = ox + n();
        y = oy + n();
        path.moveTo(sx = x, sy = y);
      case 'L':
        x = ox + n();
        y = oy + n();
        path.lineTo(x, y);
      case 'H':
        path.lineTo(x = ox + n(), y);
      case 'V':
        path.lineTo(x, y = oy + n());
      case 'C' || 'S':
        double ax, ay;
        if (cmd.toUpperCase() == 'C') {
          ax = ox + n();
          ay = oy + n();
        } else {
          ax = 'CS'.contains(last) ? 2 * x - cx : x;
          ay = 'CS'.contains(last) ? 2 * y - cy : y;
        }
        cx = ox + n();
        cy = oy + n();
        x = ox + n();
        y = oy + n();
        path.cubicTo(ax, ay, cx, cy, x, y);
      case 'Q' || 'T':
        if (cmd.toUpperCase() == 'Q') {
          cx = ox + n();
          cy = oy + n();
        } else {
          cx = 'QT'.contains(last) ? 2 * x - cx : x;
          cy = 'QT'.contains(last) ? 2 * y - cy : y;
        }
        x = ox + n();
        y = oy + n();
        path.quadraticBezierTo(cx, cy, x, y);
      case 'A':
        final rx = n(), ry = n(), turn = n(), large = flag(), sweep = flag();
        x = ox + n();
        y = oy + n();
        path.arcToPoint(Offset(x, y), radius: Radius.elliptical(rx, ry), rotation: turn, largeArc: large, clockwise: sweep);
      case 'Z':
        path.close();
        x = sx;
        y = sy;
      default:
        return path;
    }
    last = cmd.toUpperCase();
  }
  return path;
}

/// The mark: a moon over a rill. With its tile, or alone.
class Mark extends StatelessWidget {
  const Mark({super.key, this.size = 40, this.tile = true, this.color});
  final double size;
  final bool tile;
  final Color? color;
  @override
  Widget build(BuildContext context) => CustomPaint(size: Size.square(size), painter: _MarkPainter(tile ? [context.tone.brand, context.tone.brandFoot] : null, color ?? Colors.white));
}

class _MarkPainter extends CustomPainter {
  _MarkPainter(this.tile, this.color);
  final List<Color>? tile;
  final Color color;
  static final _wave = pathOf('M-2 17.2C2 13.6 4.8 13.9 8.2 16.2S14.4 18.9 18 16.3 22.5 13.6 26 15.4');
  @override
  void paint(Canvas canvas, Size size) {
    final all = Offset.zero & size;
    if (tile != null) {
      canvas.drawRRect(RRect.fromRectAndRadius(all, Radius.circular(size.width / 4)), Paint()..shader = LinearGradient(colors: tile!, begin: Alignment.topLeft, end: Alignment.bottomRight).createShader(all));
      canvas.translate(size.width * .16, size.width * .16);
    }
    canvas.scale(size.width * (tile == null ? 1 : .68) / 24);
    canvas.saveLayer(const Rect.fromLTWH(-2, -2, 28, 28), Paint());
    canvas.drawCircle(const Offset(12, 12), 10.2, Paint()..color = color);
    final cut = Paint()..blendMode = BlendMode.clear;
    canvas.drawCircle(const Offset(17, 7.6), 7.7, cut);
    canvas.drawPath(
        _wave,
        cut
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2);
    canvas.restore();
  }

  @override
  bool shouldRepaint(_MarkPainter old) => old.color != color || old.tile?.first != tile?.first || old.tile?.last != tile?.last;
}

// ------------------------------------------------------------------------ the moon

/// A moon, of which the share [lit] can be seen.
class Moon extends StatelessWidget {
  const Moon(this.size, this.lit, {super.key, this.craters = true, this.glow = true});
  final double size, lit;
  final bool craters, glow;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return CustomPaint(size: Size.square(size), painter: _MoonPainter(lit.clamp(.02, .99), t.accent, t.light ? const Color(0xfffffaf6) : const Color(0xfff3efff), Color.lerp(t.box, t.ground, t.light ? 0 : .35)!, craters, glow && !t.plain, size));
  }
}

class _MoonPainter extends CustomPainter {
  _MoonPainter(this.lit, this.glow, this.face, this.dark, this.craters, this.shines, this.side);
  final double lit, side;
  final Color glow, face, dark;
  final bool craters, shines;
  @override
  void paint(Canvas canvas, Size size) {
    // The light round it is part of its size, so that it is never cut.
    final c = size.center(Offset.zero), r = size.width / 2 * (shines ? .78 : 1);
    if (shines) {
      canvas.drawCircle(c, size.width / 2, Paint()..shader = RadialGradient(colors: [glow.withValues(alpha: .5), glow.withValues(alpha: 0)], stops: const [.7, 1]).createShader(Rect.fromCircle(center: c, radius: size.width / 2)));
    }
    final disc = Rect.fromCircle(center: c, radius: r);
    canvas.drawCircle(c, r, Paint()..color = dark);
    final k = (2 * lit - 1) * r;
    final path = Path()
      ..moveTo(c.dx, c.dy - r)
      ..arcTo(disc, -math.pi / 2, math.pi, false)
      ..arcToPoint(Offset(c.dx, c.dy - r), radius: Radius.elliptical(math.max(k.abs(), .01), r), clockwise: k > 0)
      ..close();
    canvas.drawPath(path, Paint()..shader = RadialGradient(center: const Alignment(.24, -.32), radius: .95, colors: [Colors.white, face, Color.lerp(face, glow, .75)!], stops: const [0, .5, 1]).createShader(disc));
    if (craters) {
      canvas.save();
      canvas.clipPath(path);
      for (final (x, y, s, o) in const [(.38, -.38, .17, .06), (.6, .12, .12, .07), (.2, .32, .22, .05), (-.04, -.3, .11, .05), (.48, .56, .09, .06), (-.3, .2, .13, .05), (-.14, .64, .08, .05)]) {
        canvas.drawCircle(c + Offset(x * r, y * r), s * r, Paint()..color = Colors.black.withValues(alpha: o));
      }
      canvas.restore();
    }
  }

  @override
  bool shouldRepaint(_MoonPainter old) => old.lit != lit || old.glow != glow || old.dark != dark || old.face != face || old.shines != shines;
}

/// Waiting: the moon goes through its phases.
class Phases extends StatefulWidget {
  const Phases({super.key, this.size = 34, this.many = 5});
  final double size;
  final int many;
  @override
  State<Phases> createState() => _PhasesState();
}

class _PhasesState extends State<Phases> with SingleTickerProviderStateMixin {
  late final turn = AnimationController(vsync: this, duration: const Duration(milliseconds: 1600));
  @override
  void dispose() {
    turn.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    t.moves ? (turn.isAnimating ? null : turn.repeat()) : turn.stop();
    return Semantics(
      label: 'Loading',
      child: AnimatedBuilder(
        animation: turn,
        builder: (_, _) => Row(mainAxisSize: MainAxisSize.min, spacing: widget.size * .35, children: [
          for (var i = 0; i < widget.many; i++)
            Opacity(
              // A pale moon on a light page needs more of itself to be seen at all.
              opacity: t.moves ? (t.light ? .55 : .3) + (t.light ? .45 : .7) * math.pow(.5 + .5 * math.cos((turn.value - i / widget.many) * 2 * math.pi), 3).toDouble() : .6,
              child: Moon(widget.size, (i + .4) / widget.many, craters: false),
            ),
        ]),
      ),
    );
  }
}

/// Waits a moment before it shows that it waits.
class Waiting extends StatefulWidget {
  const Waiting({super.key, this.size = 30});
  final double size;
  @override
  State<Waiting> createState() => _WaitingState();
}

class _WaitingState extends State<Waiting> {
  bool shown = false;
  @override
  void initState() {
    super.initState();
    Future<void>.delayed(const Duration(milliseconds: 280), () => mounted ? setState(() => shown = true) : null);
  }

  @override
  Widget build(BuildContext context) => Center(child: Padding(padding: const EdgeInsets.all(40), child: shown ? Phases(size: widget.size) : SizedBox(height: widget.size)));
}

/// Feels a press.
class Press extends StatefulWidget {
  const Press({super.key, required this.child, this.onTap, this.onHold, this.label, this.on, this.pick = false, this.small = .965, this.haptic = false, this.behavior = HitTestBehavior.opaque, this.also = const {}});
  final Widget child;
  final VoidCallback? onTap, onHold;
  final String? label;
  final bool? on;

  /// One of a few, of which one is chosen, and not something that is switched on and off.
  final bool pick;
  final double small;
  final bool haptic;
  final HitTestBehavior behavior;

  /// What else can be done here, for whoever listens to the screen.
  final Map<CustomSemanticsAction, VoidCallback> also;
  @override
  State<Press> createState() => _PressState();
}

class _PressState extends State<Press> {
  bool down = false;
  void set(bool v) {
    if (mounted && down != v && widget.onTap != null) setState(() => down = v);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    // What does nothing here is not told as a button that cannot be pressed.
    if (widget.onTap == null && widget.onHold == null && widget.label == null) return widget.child;
    return Semantics(
      button: true,
      enabled: widget.onTap != null,
      toggled: widget.pick ? null : widget.on,
      selected: widget.pick ? widget.on : null,
      inMutuallyExclusiveGroup: widget.pick ? true : null,
      label: widget.label,
      excludeSemantics: widget.label != null,
      onTap: widget.onTap,
      onLongPress: widget.onHold,
      customSemanticsActions: widget.also.isEmpty ? null : widget.also,
      child: GestureDetector(
        behavior: widget.behavior,
        excludeFromSemantics: true,
        onTapDown: (_) => set(true),
        onTapUp: (_) => set(false),
        onTapCancel: () => set(false),
        onTap: widget.onTap == null
            ? null
            : () {
                if (widget.haptic) HapticFeedback.selectionClick();
                widget.onTap!();
              },
        onLongPress: widget.onHold == null
            ? null
            : () {
                HapticFeedback.mediumImpact();
                widget.onHold!();
              },
        child: AnimatedScale(scale: down && t.moves ? widget.small : 1, duration: const Duration(milliseconds: 110), curve: Curves.easeOut, child: widget.child),
      ),
    );
  }
}

/// What a finger finds is this wide and high at least, however small it is drawn.
const finger = 48.0;

/// An icon that is pressed.
class Tap extends StatelessWidget {
  const Tap(this.icon, this.label, this.onTap, {super.key, this.size = 22, this.color, this.on, this.box = 46, this.fill, this.onHold});
  final String icon, label;
  final VoidCallback? onTap, onHold;
  final double size, box;
  final Color? color, fill;
  final bool? on;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Press(
      label: label,
      on: on,
      small: .86,
      onTap: onTap,
      onHold: onHold,
      child: SizedBox.square(
        dimension: math.max(box, finger),
        child: Center(
          child: Container(
            width: box,
            height: box,
            alignment: Alignment.center,
            decoration: fill == null ? null : BoxDecoration(color: fill, shape: BoxShape.circle),
            child: Opacity(opacity: onTap == null ? .4 : 1, child: Glyph(icon, size: size, color: color ?? (on == true ? t.lit : t.text))),
          ),
        ),
      ),
    );
  }
}

/// The round button that plays.
class Go extends StatelessWidget {
  const Go(this.icon, this.label, this.onTap, {super.key, this.box = 56, this.size = 24, this.shadow = true, this.child});
  final String icon, label;
  final VoidCallback? onTap;
  final double box, size;
  final bool shadow;
  final Widget? child;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return Press(
      label: label,
      small: .92,
      haptic: true,
      onTap: onTap,
      child: SizedBox.square(
        dimension: math.max(box, finger),
        child: Center(
          child: AnimatedContainer(
            duration: t.quick,
            width: box,
            height: box,
            alignment: Alignment.center,
            // With nothing to play it steps back, as the buttons beside it do.
            decoration: BoxDecoration(color: onTap == null ? t.accent.withValues(alpha: .4) : t.accent, shape: BoxShape.circle, boxShadow: onTap != null && shadow && box > 50 ? t.shadow(.7) : null),
            child: child ?? Glyph(icon, size: size, color: onTap == null ? t.onAccent.withValues(alpha: .5) : t.onAccent),
          ),
        ),
      ),
    );
  }
}
