import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'decks.dart';
import 'lyrics.dart';
import 'parts.dart';
import 'steer.dart';
import 'tone.dart';

// -------------------------------------------------------------------- the Sound Lab

Future<void> soundSheet(BuildContext context) async {
  final presets = mapsOf(await App.it.act('presets'));
  if (!context.mounted) return;
  await sheet<void>(context, (c) => _Sound(presets));
}

class _Sound extends StatefulWidget {
  const _Sound(this.presets);
  final List<Map> presets;
  @override
  State<_Sound> createState() => _SoundState();
}

class _SoundState extends State<_Sound> {
  late List<Map> presets = widget.presets;
  late Map<String, dynamic> s = {...App.it.settings};
  Map<String, dynamic>? without;
  Timer? settle;

  double of(String k) => (s[k] as num? ?? 0).toDouble();
  List<double> get eq => [for (final g in s['eq'] as List) (g as num).toDouble()];
  static const bands = ['31', '62', '125', '250', '500', '1k', '2k', '4k', '8k', '16k'];
  static const sounds = ['eq', 'reverb', 'echo', 'distortion', 'preamp'];

  /// The core decides what speed and pitch do to each other, here as everywhere.
  Future<void> put(Map<String, dynamic> values) async {
    await App.it.setAll(values);
    final p = mapsOf(await App.it.act('presets'));
    if (mounted) {
      setState(() {
        s = {...App.it.settings};
        presets = p;
      });
    }
  }

  /// Heard while it is moved, and not asked for more often than is heard.
  void live(Map<String, dynamic> values) {
    setState(() => s.addAll(values));
    if (settle?.isActive ?? false) return;
    settle = Timer(const Duration(milliseconds: 70), () => App.it.act('set', {'values': {for (final k in values.keys) k: s[k]}}));
  }

  Future<void> compare(bool with_) async {
    HapticFeedback.selectionClick();
    if (!with_) {
      without = {for (final k in [...sounds, 'speed', 'pitch']) k: s[k], 'linked': s['linked']};
      setState(() {});
      await App.it.act('set', {'values': {'eq': List.filled(10, 0.0), 'reverb': 0.0, 'echo': 0.0, 'distortion': 0.0, 'preamp': 0.0}});
      await App.it.act('set', {'values': {'speed': 1.0, 'pitch': 0.0}});
    } else if (without != null) {
      final back = without!;
      without = null;
      await put(back);
    }
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    settle?.cancel();
    // What was only compared comes back.
    if (without != null) unawaited(App.it.setAll(without!));
    super.dispose();
  }

  Future<void> keepAs() async {
    final name = await askName(context, 'Keep as my own preset', 'My sound');
    if (name == null) return;
    final mine = [for (final p in (App.it.settings['presets'] as List? ?? const [])) if ((p as Map)['name'] != name) p];
    final base = {...((presets.first['preset'] as Map).cast<String, dynamic>())};
    await put({'presets': [...mine, {...base, 'name': name, 'eq': s['eq'], 'reverb': s['reverb'], 'echo': s['echo'], 'distortion': s['distortion'], 'speed': s['speed'], 'pitch': s['pitch'], if (s['ranges'] != null) 'ranges': s['ranges']}]});
    App.it.say('$name is kept');
  }

  Widget _preset(Tone t, Map p) {
    final on = p['on'] == true, curve = [for (final g in ((p['preset'] as Map)['eq'] as List? ?? const [])) (g as num).toDouble()];
    final own = (App.it.settings['presets'] as List? ?? const []).any((m) => (m as Map)['name'] == p['name']);
    return Press(
      on: on,
      pick: true,
      label: '${p['name']}',
      onTap: () {
        HapticFeedback.selectionClick();
        without = null;
        put({'preset': p['preset']});
      },
      onHold: !own
          ? null
          : () => sheet<void>(context, title: '${p['name']}', (c) => acts([
                Act('trash', 'Delete this preset', () async {
                  final had = App.it.settings['presets'] as List;
                  await put({'presets': [for (final m in had) if ((m as Map)['name'] != p['name']) m]});
                  App.it.say('${p['name']} is deleted', 'Undo', () => put({'presets': had}));
                }, danger: true),
              ])),
      child: AnimatedContainer(
        duration: t.quick,
        width: 98,
        padding: const EdgeInsets.fromLTRB(12, 10, 10, 10),
        decoration: BoxDecoration(color: on ? t.box : t.tile, borderRadius: t.r(22), border: Border.all(color: on ? t.accent : t.accent.withValues(alpha: 0), width: 2)),
        child: Column(crossAxisAlignment: CrossAxisAlignment.start, mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
          SizedBox(height: 26, width: 70, child: CustomPaint(painter: _SparkPainter(curve, on ? t.accent : t.faint))),
          Text('${p['name']}', maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.h3.copyWith(color: on ? t.onBox : t.text)),
        ]),
      ),
    );
  }

  String percent(double v) => v < .005 ? 'Off' : '${(v * 100).round()}%';
  Widget _knob(Tone t, String label, String key, double low, double high, String Function(double) say, [double? middle]) {
    // The slider says its name and where it stands: the words beside it are for the eye.
    final name = ExcludeSemantics(child: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontWeight: FontWeight.w500)));
    final now = ExcludeSemantics(child: Text(say(of(key)), textAlign: TextAlign.right, maxLines: 1, style: t.t2.merge(t.digits)));
    final line = Line(of(key), low: low, high: high, middle: middle, label: label, say: say, onChanged: (v) => live({key: v}), onEnd: (v) => put({key: v}));
    return roomy(context)
        ? Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [const SizedBox(height: 8), Row(children: [Expanded(child: name), now]), line])
        : Row(children: [SizedBox(width: 88, child: name), Expanded(child: line), SizedBox(width: 62, child: now)]);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, linked = s['linked'] == true, speed = of('speed').clamp(.5, 2.0);
    final semitones = 12 * math.log(speed) / math.ln2;
    return SingleChildScrollView(
      padding: const EdgeInsets.only(bottom: 16),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(22, 0, 14, 0),
          child: Row(children: [
            Expanded(child: Semantics(header: true, child: Text('Sound Lab', style: t.h2.copyWith(fontSize: 22)))),
            SizedBox(width: 164, child: Segments(const ['Without', 'With'], without != null ? 'Without' : 'With', (v) => compare(v == 'With'), height: 32)),
          ]),
        ),
        SizedBox(height: 84, child: ListView.separated(scrollDirection: Axis.horizontal, padding: const EdgeInsets.symmetric(horizontal: 14), itemCount: presets.length, separatorBuilder: (_, _) => const SizedBox(width: 8), itemBuilder: (_, i) => _preset(t, presets[i]))),
        Container(
          margin: const EdgeInsets.symmetric(horizontal: 14),
          height: 164,
          decoration: BoxDecoration(color: t.tile, borderRadius: t.r(28)),
          clipBehavior: Clip.antiAlias,
          child: Stack(children: [
            Positioned(left: 8, right: 8, bottom: 24, height: 92, child: Opacity(opacity: .28, child: Spectrum(color: t.text))),
            Positioned.fill(child: _Curve(eq, bands, (v) => live({'eq': v}), (v) => put({'eq': v}))),
          ]),
        ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14),
          child: SizedBox(
            height: 204,
            child: Row(spacing: 10, crossAxisAlignment: CrossAxisAlignment.stretch, children: [
              Expanded(child: _Dial(speed, linked, semitones, (v) => live({'speed': v}), (v) => put({'speed': v}))),
              Expanded(child: _Pad(of('echo'), of('reverb'), (x, y) => live({'echo': x, 'reverb': y}), (x, y) => put({'echo': x, 'reverb': y}))),
            ]),
          ),
        ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 20),
          child: Column(children: [
            Row(children: [
              Expanded(child: Text('Pitch separately', style: t.t1.copyWith(fontWeight: FontWeight.w500))),
              Flip(!linked, () => put({'linked': !linked}), label: 'Pitch separately'),
            ]),
            if (!linked) _knob(t, 'Pitch', 'pitch', -12, 12, (v) => v.abs() < .05 ? 'As it is' : '${v > 0 ? '+' : ''}${v.toStringAsFixed(1)} st', 0),
            _knob(t, 'Drive', 'distortion', 0, 1, percent),
            _knob(t, 'Preamp', 'preamp', -12, 12, (v) => v.abs() < .05 ? '0 dB' : '${v > 0 ? '+' : ''}${v.toStringAsFixed(1)} dB', 0),
            _knob(t, 'Crossfade', 'crossfade', 0, 12, (v) => v < .25 ? 'Off' : '${v.toStringAsFixed(1)} s'),
            Row(children: [
              Expanded(child: Text('Automix', style: t.t1.copyWith(fontWeight: FontWeight.w500))),
              // As the settings have it, and not as this sheet found it.
              Flip(App.it.settings['automix'] == true, () => put({'automix': App.it.settings['automix'] != true}), label: 'Automix'),
            ]),
            Press(
              onTap: () => openDecks(context),
              label: 'Decks, mix two songs by hand',
              child: SizedBox(height: 48, child: Row(spacing: 10, children: [Expanded(child: Text('Decks', style: t.t1.copyWith(fontWeight: FontWeight.w500))), Text('Mix by hand', style: t.t2), Glyph('forward', size: 18, color: t.faint)])),
            ),
            Row(children: [
              Expanded(child: Text('Even loudness', style: t.t1.copyWith(fontWeight: FontWeight.w500))),
              Flip(s['normalize'] == true, () => put({'normalize': s['normalize'] != true}), label: 'Even loudness'),
            ]),
            const SizedBox(height: 12),
            Row(spacing: 8, children: [
              Expanded(child: Big('Keep', keepAs, icon: 'add', height: 48)),
              Expanded(child: Big('Reset', presets.isEmpty ? null : () => put({'preset': presets.first['preset'], 'preamp': 0.0, 'crossfade': 0.0}), icon: 'reset', height: 48)),
            ]),
          ]),
        ),
      ]),
    );
  }
}

Path smooth(List<Offset> p) {
  final path = Path()..moveTo(p.first.dx, p.first.dy);
  for (var i = 0; i + 1 < p.length; i++) {
    final m = (p[i].dx + p[i + 1].dx) / 2;
    path.cubicTo(m, p[i].dy, m, p[i + 1].dy, p[i + 1].dx, p[i + 1].dy);
  }
  return path;
}

class _SparkPainter extends CustomPainter {
  _SparkPainter(this.curve, this.color);
  final List<double> curve;
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    final c = curve.isEmpty ? const [0.0, 0.0] : curve;
    canvas.drawPath(
        smooth([for (final (i, g) in c.indexed) Offset(2 + i * (size.width - 4) / (c.length - 1), size.height / 2 - g / 12 * size.height / 2)]),
        Paint()
          ..color = color
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.6
          ..strokeCap = StrokeCap.round);
  }

  @override
  bool shouldRepaint(_SparkPainter old) => old.color != color || old.curve != curve;
}

/// The equaliser as a curve that is pulled.
class _Curve extends StatefulWidget {
  const _Curve(this.gains, this.names, this.live, this.put);
  final List<double> gains;
  final List<String> names;
  final void Function(List<double>) live, put;
  @override
  State<_Curve> createState() => _CurveState();
}

class _CurveState extends State<_Curve> {
  int? held;
  late List<double> last;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    return LayoutBuilder(builder: (_, box) {
      const pad = 22.0, foot = 26.0;
      final w = box.maxWidth - 2 * pad, h = box.maxHeight - foot - 16;
      List<double> at(Offset o) {
        final g = (6 - (o.dy - 8) / h * 12) * 2;
        final v = g.abs() < .7 ? 0.0 : (g.clamp(-12, 12) * 2).round() / 2;
        if (v == 0 && widget.gains[held!] != 0) HapticFeedback.selectionClick();
        return last = [for (final (i, x) in widget.gains.indexed) i == held ? v : x];
      }

      return Semantics(
        container: true,
        explicitChildNodes: true,
        label: 'Equaliser',
        child: Grab(
          down: (o) {
            HapticFeedback.selectionClick();
            setState(() => held = ((o.dx - pad) / w * 9).round().clamp(0, 9));
            widget.live(at(o));
          },
          move: (o, _) => widget.live(at(o)),
          end: (o) {
            widget.put(at(o));
            setState(() => held = null);
          },
          twice: () => widget.put(List.filled(10, 0.0)),
          child: CustomPaint(size: box.biggest, painter: _CurvePainter(widget.gains, widget.names, held, t.accent, t.panel, t.faint, t.text.withValues(alpha: .13), pad, foot, (i, to) => widget.put([for (final (k, x) in widget.gains.indexed) k == i ? to : x]))),
        ),
      );
    });
  }
}

class _CurvePainter extends CustomPainter {
  _CurvePainter(this.gains, this.names, this.held, this.accent, this.ground, this.word, this.line, this.pad, this.foot, this.set);
  final List<double> gains;
  final List<String> names;
  final int? held;
  final Color accent, ground, word, line;
  final double pad, foot;
  final void Function(int, double) set;

  /// For whoever does not see the curve, every band is a slider of its own.
  @override
  SemanticsBuilderCallback get semanticsBuilder => (size) {
        final each = (size.width - 2 * pad) / 9;
        String say(double g) => '${g.toStringAsFixed(g % 1 == 0 ? 0 : 1)} decibels';
        return [
          for (final (i, g) in gains.indexed)
            CustomPainterSemantics(
              rect: Rect.fromLTWH(pad + each * (i - .5), 0, each, size.height),
              properties: SemanticsProperties(
                slider: true,
                label: '${names[i].replaceFirst('k', ' kilo')}${names[i].endsWith('k') ? 'hertz' : ' hertz'}',
                value: say(g),
                increasedValue: say(math.min(12, g + 1)),
                decreasedValue: say(math.max(-12, g - 1)),
                onIncrease: () => set(i, math.min(12, g + 1)),
                onDecrease: () => set(i, math.max(-12, g - 1)),
                textDirection: TextDirection.ltr,
              ),
            ),
        ];
      };
  @override
  bool shouldRebuildSemantics(_CurvePainter old) => old.gains != gains;
  @override
  void paint(Canvas canvas, Size size) {
    final h = size.height - foot - 16, w = size.width - 2 * pad;
    Offset at(int i) => Offset(pad + w * i / 9, 8 + h * (.5 - gains[i] / 24));
    final points = [for (var i = 0; i < 10; i++) at(i)];
    canvas.drawLine(Offset(10, 8 + h / 2), Offset(size.width - 10, 8 + h / 2), Paint()..color = line);
    final path = smooth(points);
    final bottom = size.height - foot;
    canvas.drawPath(
        Path.from(path)
          ..lineTo(points.last.dx, bottom)
          ..lineTo(points.first.dx, bottom)
          ..close(),
        Paint()..shader = LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [accent.withValues(alpha: .42), accent.withValues(alpha: 0)]).createShader(Offset.zero & size));
    canvas.drawPath(
        path,
        Paint()
          ..color = accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 3.2
          ..strokeCap = StrokeCap.round);
    for (final (i, p) in points.indexed) {
      canvas.drawCircle(p, i == held ? 10 : 6.5, Paint()..color = i == held ? accent : ground);
      canvas.drawCircle(
          p,
          i == held ? 10 : 6.5,
          Paint()
            ..color = accent
            ..style = PaintingStyle.stroke
            ..strokeWidth = 3);
      final say = i == held ? (gains[i] == 0 ? '0' : '${gains[i] > 0 ? '+' : ''}${gains[i].toStringAsFixed(gains[i] % 1 == 0 ? 0 : 1)}') : names[i];
      final text = TextPainter(text: TextSpan(text: say, style: TextStyle(fontFamily: 'Inter', fontSize: 10.5, fontWeight: i == held ? FontWeight.w700 : FontWeight.w400, color: i == held ? accent : word)), textDirection: TextDirection.ltr)..layout();
      text.paint(canvas, Offset(p.dx - text.width / 2, size.height - 19));
    }
  }

  @override
  bool shouldRepaint(_CurvePainter old) => old.gains != gains || old.held != held || old.accent != accent;
}

/// Speed, as a dial that is turned.
class _Dial extends StatefulWidget {
  const _Dial(this.speed, this.linked, this.semitones, this.live, this.put);
  final double speed, semitones;
  final bool linked;
  final void Function(double) live, put;
  @override
  State<_Dial> createState() => _DialState();
}

class _DialState extends State<_Dial> {
  double? turned, from;
  late double value = widget.speed;
  // 0.5 is far left, 1 above, 2 far right: every half turn the same step to the ear.
  static double angle(double v) => math.log(v) / math.ln2 * 135;
  static double of(double a) => math.pow(2, a / 135).toDouble();
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    double by(double by) => (widget.speed + by).clamp(.5, 2).toDouble();
    return LayoutBuilder(
      builder: (_, box) => Semantics(
        slider: true,
        label: widget.linked ? 'Speed, with pitch' : 'Speed',
        value: '${widget.speed.toStringAsFixed(2)} times',
        increasedValue: '${by(.05).toStringAsFixed(2)} times',
        decreasedValue: '${by(-.05).toStringAsFixed(2)} times',
        onIncrease: () => widget.put(by(.05)),
        onDecrease: () => widget.put(by(-.05)),
        excludeSemantics: true,
        child: Grab(
          down: (_) {
            HapticFeedback.selectionClick();
            from = angle(widget.speed);
            turned = 0;
            value = widget.speed;
          },
          move: (at, by) {
            // Round the middle, as a dial is turned; and sideways, as a thumb moves.
            final c = Offset(box.maxWidth / 2, (box.maxHeight - 25) / 2), o = at - c;
            final r = math.max(o.distance, 30);
            turned = turned! + (o.dx * by.dy - o.dy * by.dx) / (r * r) * 180 / math.pi;
            var v = of((from! + turned!).clamp(-135, 135));
            v = (v - 1).abs() < .02 ? 1 : (v * 100).round() / 100;
            if (v == 1 && value != 1) HapticFeedback.selectionClick();
            value = v;
            widget.live(v);
          },
          end: (_) => widget.put(value),
          twice: () => widget.put(1),
          child: Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(color: t.tile, borderRadius: t.r(28)),
            // Its name stands as high as the one of the Space beside it.
            child: Column(spacing: 8, children: [
              Expanded(child: Center(child: SizedBox(
                width: 146,
                height: 146,
                child: CustomPaint(
                  painter: _DialPainter(angle(widget.speed), t.accent, t.text.withValues(alpha: .2), t.panel),
                  child: Column(mainAxisAlignment: MainAxisAlignment.center, children: [
                    Text('${widget.speed.toStringAsFixed(2)}×', textScaler: TextScaler.noScaling, style: t.big(27).merge(t.digits)),
                    Text(widget.linked ? (widget.semitones.abs() < .05 ? 'Normal' : '${widget.semitones > 0 ? '+' : ''}${widget.semitones.toStringAsFixed(1)} st') : 'Pitch kept', textScaler: TextScaler.noScaling, style: t.t2),
                  ]),
                ),
              ))),
              Text(widget.linked ? 'Speed with pitch' : 'Speed', textScaler: TextScaler.noScaling, style: t.t1.copyWith(fontSize: 13.5)),
            ]),
          ),
        ),
      ),
    );
  }
}

class _DialPainter extends CustomPainter {
  _DialPainter(this.angle, this.accent, this.rest, this.face);
  final double angle;
  final Color accent, rest, face;
  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero), r = size.width / 2;
    for (var k = 0; k <= 30; k++) {
      final a = -135.0 + k * 9, between = angle < 0 ? a <= 0 && a >= angle - 1 : a >= 0 && a <= angle + 1;
      final rad = (a - 90) * math.pi / 180, d = Offset(math.cos(rad), math.sin(rad));
      canvas.drawLine(
          c + d * (r - 2),
          c + d * (r - (k % 5 == 0 ? 12 : 9)),
          Paint()
            ..color = between ? accent : rest
            ..strokeWidth = 2.4
            ..strokeCap = StrokeCap.round);
    }
    canvas.drawCircle(c, r - 22, Paint()..color = face);
    final rad = (angle - 90) * math.pi / 180;
    canvas.drawCircle(c + Offset(math.cos(rad), math.sin(rad)) * (r - 33), 5, Paint()..color = accent);
  }

  @override
  bool shouldRepaint(_DialPainter old) => old.angle != angle || old.accent != accent || old.face != face;
}

/// The room the music is in: echo across, reverb up, the moon where it is.
class _Pad extends StatelessWidget {
  const _Pad(this.x, this.y, this.live, this.put);
  final double x, y;
  final void Function(double, double) live, put;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    double by(double v, double by) => (v + by).clamp(0, 1).toDouble();
    return Container(
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(color: t.tile, borderRadius: t.r(28)),
        child: Column(spacing: 8, children: [
          Expanded(
            child: LayoutBuilder(builder: (_, box) {
              (double, double) at(Offset o) {
                double v(double f) => f < .05 ? 0 : (f.clamp(0, 1) * 50).round() / 50;
                return (v((o.dx - 18) / (box.maxWidth - 36)), v(1 - (o.dy - 18) / (box.maxHeight - 36)));
              }

              final c = Offset(18 + x * (box.maxWidth - 36), 18 + (1 - y) * (box.maxHeight - 36));
              void to(Offset o, void Function(double, double) f) {
                final (a, b) = at(o);
                if ((a == 0) != (x == 0) || (b == 0) != (y == 0)) HapticFeedback.selectionClick();
                f(a, b);
              }

              // Two values under one finger: by name for whoever cannot pull the moon.
              return Semantics(
                container: true,
                label: 'Space',
                value: 'Echo ${(x * 100).round()}%, reverb ${(y * 100).round()}%',
                excludeSemantics: true,
                customSemanticsActions: {
                  if (x < 1) const CustomSemanticsAction(label: 'More echo'): () => put(by(x, .1), y),
                  if (x > 0) const CustomSemanticsAction(label: 'Less echo'): () => put(by(x, -.1), y),
                  if (y < 1) const CustomSemanticsAction(label: 'More reverb'): () => put(x, by(y, .1)),
                  if (y > 0) const CustomSemanticsAction(label: 'Less reverb'): () => put(x, by(y, -.1)),
                },
                child: Grab(
                down: (o) => to(o, live),
                move: (o, _) => to(o, live),
                end: (o) => to(o, put),
                twice: () => put(0, 0),
                child: Container(
                  decoration: BoxDecoration(color: t.panel, borderRadius: t.r(20), gradient: t.plain ? null : RadialGradient(center: Alignment(c.dx / box.maxWidth * 2 - 1, c.dy / box.maxHeight * 2 - 1), radius: .9, colors: [Color.lerp(t.panel, t.accent, .34)!, t.panel])),
                  clipBehavior: Clip.antiAlias,
                  child: Stack(children: [
                    Positioned.fill(child: CustomPaint(painter: _GridPainter(t.text.withValues(alpha: .06)))),
                    Positioned(left: 10, top: 6, child: Text(y == 0 ? 'Reverb' : 'Reverb ${(y * 100).round()}%', textScaler: TextScaler.noScaling, style: t.t2.copyWith(fontSize: 11.5))),
                    Positioned(right: 10, bottom: 6, child: Text(x == 0 ? 'Echo' : 'Echo ${(x * 100).round()}%', textScaler: TextScaler.noScaling, style: t.t2.copyWith(fontSize: 11.5))),
                    Positioned(left: c.dx - 26, top: c.dy - 26, child: Moon(52, .12 + .86 * math.max(x, y), craters: false)),
                  ]),
                ),
              ));
            }),
          ),
          ExcludeSemantics(child: Text('Space', textScaler: TextScaler.noScaling, style: t.t1.copyWith(fontSize: 13.5))),
        ]),
    );
  }
}

class _GridPainter extends CustomPainter {
  _GridPainter(this.color);
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    for (final f in const [.25, .5, .75]) {
      canvas.drawLine(Offset(size.width * f, 0), Offset(size.width * f, size.height), Paint()..color = color);
      canvas.drawLine(Offset(0, size.height * f), Offset(size.width, size.height * f), Paint()..color = color);
    }
  }

  @override
  bool shouldRepaint(_GridPainter old) => old.color != color;
}

// ------------------------------------------------------------------ the sleep timer

/// A moon that wanes as the time runs. It is pulled round, or pressed.
class SleepScreen extends StatefulWidget {
  const SleepScreen({super.key});
  @override
  State<SleepScreen> createState() => _SleepState();
}

class _SleepState extends State<SleepScreen> {
  final p = App.it.playing;
  Beat? ticker;
  DateTime at = DateTime.now();
  double? pulled;
  double sum = 0;
  bool moved = false;

  @override
  void initState() {
    super.initState();
    p.addListener(told);
    ticker = Beat(const Duration(seconds: 1), () => mounted && p.sleepLeft != null ? setState(() {}) : null);
  }

  @override
  void dispose() {
    ticker?.end();
    p.removeListener(told);
    super.dispose();
  }

  int? lastLeft;
  int seen = -1;
  void told() {
    if (p.sleepLeft != lastLeft) {
      lastLeft = p.sleepLeft;
      at = DateTime.now();
    }
    // The rest it does by itself, second by second.
    if (p.turned.value == seen) return;
    seen = p.turned.value;
    if (mounted) setState(() {});
  }

  void to(String what) {
    HapticFeedback.selectionClick();
    App.it.act('sleep', {'to': what});
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, media = MediaQuery.of(context);
    final left = p.sleepLeft == null ? null : (p.sleepLeft! - (p.playing ? DateTime.now().difference(at).inSeconds : 0)).clamp(0, 1 << 30);
    final whole = math.max(p.sleepWhole ?? 0, left ?? 0);
    final minutes = pulled;
    final share = minutes != null ? minutes / 90 : left != null && whole > 0 ? left / math.max(whole, 1) : p.sleep.isNotEmpty ? 1.0 : 0.0;
    final ends = DateTime.now().add(Duration(seconds: minutes != null ? (minutes * 60).round() : left ?? 0));
    final until = '${'${ends.hour}'.padLeft(2, '0')}:${'${ends.minute}'.padLeft(2, '0')}';
    final big = minutes != null ? '${minutes.round()} min' : left != null ? clock(left) : p.sleep.isEmpty ? 'Off' : p.sleep;
    final fade = (App.it.settings['sleep_fade'] as num? ?? 10).toDouble();
    // On its side there is room beside the moon, and hardly any under it.
    final lying = low(context) && media.size.width > 560;
    Widget button(String label, bool on, VoidCallback tap) => Expanded(
          child: Press(
            on: on,
            label: label,
            onTap: tap,
            child: AnimatedContainer(
              duration: t.quick,
              constraints: const BoxConstraints(minHeight: 52),
              alignment: Alignment.center,
              decoration: BoxDecoration(color: on ? t.accent : t.tile, borderRadius: t.r(20)),
              child: FittedBox(child: Padding(padding: const EdgeInsets.symmetric(horizontal: 8), child: Text(label, style: t.t1.copyWith(color: on ? t.onAccent : null)))),
            ),
          ),
        );
    return Material(
      color: t.page,
      child: Stack(children: [
        Positioned.fill(child: Sky(height: math.min(media.size.height, 720))),
        if (!t.light && !t.plain) const Positioned.fill(child: Stars()),
        SafeArea(
          child: Column(children: [
            Row(children: [
              Tap('chevron-down', 'Close', () => Navigator.pop(context), size: 26),
              Expanded(child: Text('Sleep timer', textAlign: TextAlign.center, style: t.t1)),
              SizedBox(width: 64, child: p.sleep.isEmpty ? null : Press(onTap: () => to('off'), child: Padding(padding: const EdgeInsets.symmetric(vertical: 12), child: Text('Off', textAlign: TextAlign.center, style: t.t1)))),
            ]),
            Expanded(
              child: Flex(direction: lying ? Axis.horizontal : Axis.vertical, children: [
            Expanded(
              child: LayoutBuilder(builder: (_, box) {
                // The moon takes what the words under it leave.
                final side = math.min(math.min(340.0, box.maxWidth - 40), box.maxHeight - 98 - media.textScaler.scale(15) * 1.6).clamp(120.0, 340.0);
                return Center(
                child: SingleChildScrollView(
                  child: Column(mainAxisSize: MainAxisSize.min, children: [
                    Semantics(
                      label: 'Minutes until it stops',
                      slider: true,
                      value: big,
                      increasedValue: '${((left ?? 0) ~/ 60 + 5).clamp(5, 90)} min',
                      decreasedValue: (left ?? 0) < 600 ? 'Off' : '${((left ?? 0) ~/ 60 - 5).clamp(5, 90)} min',
                      onIncrease: () => to('${((left ?? 0) ~/ 60 + 5).clamp(5, 90)}'),
                      onDecrease: () => (left ?? 0) < 600 ? to('off') : to('${((left ?? 0) ~/ 60 - 5).clamp(5, 90)}'),
                      child: Grab(
                        down: (_) {
                          sum = (left ?? 0) / 60;
                          moved = false;
                        },
                        move: (at, by) {
                          final c = Offset(side / 2, side / 2), o = at - c, r = math.max(o.distance, 40);
                          sum = (sum + (o.dx * by.dy - o.dy * by.dx) / (r * r) / (2 * math.pi) * 90).clamp(0, 90);
                          final v = (sum / 5).round() * 5.0;
                          if (!moved && (v - (left ?? 0) / 60).abs() < 3) return;
                          moved = true;
                          if (v != pulled) HapticFeedback.selectionClick();
                          setState(() => pulled = v);
                        },
                        end: (_) {
                          // Only touched, it changes nothing.
                          if (!moved || pulled == null) return;
                          to(pulled! < 1 ? 'off' : '${pulled!.round()}');
                          Future<void>.delayed(const Duration(milliseconds: 500), () => mounted ? setState(() => pulled = null) : null);
                        },
                        child: SizedBox.square(
                          dimension: side,
                          child: CustomPaint(
                            painter: _OrbitPainter(share, t.accent, t.text.withValues(alpha: .2), t.panel),
                            child: Center(child: Moon(side * .84, .03 + .94 * share)),
                          ),
                        ),
                      ),
                    ),
                    const SizedBox(height: 10),
                    Text(big, textScaler: TextScaler.noScaling, style: t.big(big.length > 8 ? 34 : 62).merge(t.digits)),
                    Text(left != null || minutes != null ? 'Music stops at $until' : p.sleep.isEmpty ? 'Pull round the moon, or choose' : '', textAlign: TextAlign.center, style: t.body.copyWith(color: t.muted)),
                    const SizedBox(height: 12),
                  ]),
                ),
              );
              }),
            ),
            Flexible(
              flex: lying ? 1 : 0,
              child: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 14),
              child: Column(spacing: 8, children: [
                Row(spacing: 8, children: [for (final m in const [15, 30, 45, 60]) button('$m', whole == m * 60 && left != null && pulled == null, () => to('$m'))]),
                Row(spacing: 8, children: [button('End of this song', p.sleep == 'End of song', () => to('end')), button('End of queue', p.sleep == 'End of queue', () => to('queue')), SizedBox(width: 84, child: Row(children: [button('+5 min', false, () => to('plus'))]))]),
                const SizedBox(height: 2),
                Row(spacing: 12, children: [
                  Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text('Fade out over', style: t.t1), Text('It sets like the moon', style: t.t2)])),
                  SizedBox(width: 188, child: Segments(const ['10 s', '1 min', '5 min'], fade >= 300 ? '5 min' : fade >= 60 ? '1 min' : '10 s', (v) => App.it.set('sleep_fade', v == '10 s' ? 10.0 : v == '1 min' ? 60.0 : 300.0))),
                ]),
              ]),
            )),
              ]),
            ),
          ]),
        ),
      ]),
    );
  }
}

class _OrbitPainter extends CustomPainter {
  _OrbitPainter(this.share, this.accent, this.rest, this.face);
  final double share;
  final Color accent, rest, face;
  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero), r = size.width / 2 - 16;
    for (var a = 0.0; a < 360; a += 4.5) {
      final d = Offset(math.cos(a * math.pi / 180), math.sin(a * math.pi / 180));
      canvas.drawCircle(c + d * r, 1.3, Paint()..color = rest);
    }
    final sweep = 2 * math.pi * share.clamp(0.0, 1.0);
    canvas.drawArc(
        Rect.fromCircle(center: c, radius: r),
        -math.pi / 2,
        sweep,
        false,
        Paint()
          ..color = accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 5
          ..strokeCap = StrokeCap.round);
    final k = c + Offset(math.cos(sweep - math.pi / 2), math.sin(sweep - math.pi / 2)) * r;
    canvas.drawCircle(k, 13, Paint()..color = face);
    canvas.drawCircle(
        k,
        12,
        Paint()
          ..color = accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 5);
  }

  @override
  bool shouldRepaint(_OrbitPainter old) => old.share != share || old.accent != accent;
}

class Stars extends StatelessWidget {
  const Stars({super.key, this.many = 46, this.until = .7});
  final int many;
  final double until;
  @override
  Widget build(BuildContext context) => IgnorePointer(child: RepaintBoundary(child: CustomPaint(painter: _StarsPainter(many, until))));
}

class _StarsPainter extends CustomPainter {
  _StarsPainter(this.many, this.until);
  final int many;
  final double until;
  @override
  void paint(Canvas canvas, Size size) {
    final r = math.Random(7);
    for (var i = 0; i < many; i++) {
      canvas.drawCircle(Offset(r.nextDouble() * size.width, r.nextDouble() * size.height * until), .6 + r.nextDouble() * 1.1, Paint()..color = Colors.white.withValues(alpha: .18 + r.nextDouble() * .55));
    }
  }

  @override
  bool shouldRepaint(_StarsPainter old) => false;
}

// --------------------------------------------------------------------- other devices

Future<void> playOnSheet(BuildContext context) => sheet<void>(context, (c) => const _PlayOn());

class _PlayOn extends StatefulWidget {
  const _PlayOn();
  @override
  State<_PlayOn> createState() => _PlayOnState();
}

class _PlayOnState extends State<_PlayOn> {
  List<Map> found = [];
  Map here = const {};
  bool looking = true;
  Beat? again;

  @override
  void initState() {
    super.initState();
    start();
    again = Beat(const Duration(milliseconds: 700), read);
  }

  @override
  void dispose() {
    again?.end();
    // Listening for devices costs the battery, so it ends with the sheet.
    App.it.here('multicast', false);
    super.dispose();
  }

  Future<void> start() async {
    await App.it.here('multicast', true);
    final o = await App.it.here('output');
    if (o is Map && mounted) setState(() => here = o);
    await read(true);
  }

  Future<void> read([bool look = false]) async {
    try {
      final got = await App.it.ask('devices', {'look': look});
      if (mounted) {
        setState(() {
          found = mapsOf(got['found']);
          looking = got['looking'] == true;
        });
      }
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it.playing.turned,
        builder: (context, _) {
          final t = context.tone, p = App.it.playing, there = p.elsewhere;
          final name = there != null ? '${there['name']}' : '${here['name'] ?? 'This phone'}';
          final note = there != null
              ? switch ('${there['stage']}') { 'starting' => 'Connecting', 'playing' => 'Playing now', 'stopped' => 'Stopped there', 'lost' => '${there['why']}', _ => 'Connected' }
              : '${here['note'] ?? 'Playing here'}';
          final icon = there != null ? 'speaker' : '${here['icon'] ?? 'phone'}';
          Widget device(String icon, String name, String note, String tag, VoidCallback tap) => Entry(name, note: note, lead: Plate(icon, soft: false), end: tag.isEmpty ? const SizedBox() : Container(padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 3), decoration: BoxDecoration(color: t.tile, borderRadius: BorderRadius.circular(10)), child: Text(tag, style: t.h3.copyWith(fontSize: 11, color: t.muted))), onTap: tap);
          return SingleChildScrollView(
            padding: const EdgeInsets.only(bottom: 16),
            child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
              Padding(padding: const EdgeInsets.fromLTRB(22, 0, 8, 6), child: Row(children: [Expanded(child: Semantics(header: true, child: Text('Play on', style: t.h2.copyWith(fontSize: 22)))), Tap('reset', 'Look again', () => read(true), size: 20, color: t.muted)])),
              Container(
                margin: const EdgeInsets.symmetric(horizontal: 12),
                padding: const EdgeInsets.all(16),
                decoration: BoxDecoration(color: t.box, borderRadius: t.r(30)),
                child: Column(spacing: 8, children: [
                  Row(spacing: 14, children: [
                    Plate(icon, size: 56, on: true),
                    Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.h2.copyWith(fontSize: 19, color: t.onBox)), Text(note, style: t.t2.copyWith(color: t.onBox.withValues(alpha: .88)))])),
                    Bars(size: 24, on: p.playing),
                  ]),
                  Row(spacing: 12, children: [
                    Glyph('volume-low', size: 19, color: t.onBox),
                    Expanded(
                      child: there != null
                          ? Line((there['volume'] as num? ?? .4).toDouble(), label: 'Volume', onChanged: (v) => App.it.act('volume_there', {'to': v}))
                          : Line((here['volume'] as num? ?? 0).toDouble(), label: 'Volume', onChanged: (v) {
                              setState(() => here = {...here, 'volume': v});
                              App.it.here('volume', v);
                            }),
                    ),
                    Glyph('volume', size: 19, color: t.onBox),
                  ]),
                ]),
              ),
              Padding(padding: const EdgeInsets.fromLTRB(22, 14, 22, 2), child: Text('This phone', style: t.h3)),
              if (there != null) device('phone', 'This phone', 'Play here again', '', () => App.it.act('play_on', {'id': ''})),
              device('bluetooth', 'Another output', Platform.isIOS ? 'AirPlay, headphones and Bluetooth' : 'Headphones, speakers and Bluetooth, in Android\'s list', '', () async {
                if (await App.it.here('outputs') != true) App.it.say('There is no list of outputs here.');
              }),
              const Computers(),
              // An iPhone looks on the network only with a permission Apple gives; what it has
              // instead is AirPlay, above, and the car.
              if (Platform.isIOS) ...[
                Padding(padding: const EdgeInsets.fromLTRB(22, 12, 22, 2), child: Text('Televisions and speakers', style: t.h3)),
                Padding(padding: const EdgeInsets.fromLTRB(22, 6, 22, 4), child: Text('Those with AirPlay are under Another output. Others on your network, with DLNA or Google Cast, need a permission from Apple that this version does not have yet.', style: t.t2)),
                Padding(padding: const EdgeInsets.fromLTRB(22, 14, 22, 2), child: Text('In the car', style: t.h3)),
                Padding(padding: const EdgeInsets.fromLTRB(22, 6, 22, 4), child: Text('CarPlay shows Rillune by itself when this iPhone is connected to the car, by cable or without: what plays, with its buttons. Rillune’s own lists come there once Apple has given CarPlay to whoever signed the app.', style: t.t2)),
              ] else ...[
              Padding(
                padding: const EdgeInsets.fromLTRB(22, 12, 22, 2),
                child: Row(children: [Expanded(child: Text('On your network', style: t.h3)), if (looking) ...[const Phases(size: 10, many: 3), const SizedBox(width: 10), Text('Looking', style: t.t2)]]),
              ),
              for (final d in found)
                device('${d['looks']}' == 'tv' ? 'tv' : '${d['looks']}' == 'headphones' ? 'headphones' : 'speaker', '${d['name']}', there?['id'] == d['id'] ? note : 'Plays with your sound', '${d['way']}', () {
                  HapticFeedback.mediumImpact();
                  App.it.act('play_on', {'id': d['id']});
                }),
              if (found.isEmpty && !looking) Padding(padding: const EdgeInsets.fromLTRB(22, 8, 22, 4), child: Text('No television or speaker answered. They have to be on, and on the same Wi-Fi as this phone.', style: t.t2)),
              Padding(padding: const EdgeInsets.fromLTRB(22, 10, 22, 0), child: Text('Televisions and speakers are experimental.', style: t.t2)),
              ],
            ]),
          );
        },
      );
}
