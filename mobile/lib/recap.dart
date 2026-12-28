/// The story of a month or a year: one card after another, over the whole screen. It is made
/// on this phone out of the library and of what was played, and goes nowhere.
library;

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'pages.dart';
import 'parts.dart';
import 'songs.dart';
import 'tone.dart';

/// How far the phone's clock is from Greenwich, and since when, as the core reads it: summer
/// time comes and goes within a year.
List<List<int>> zoneOf(int from, int to, int Function(int) east) {
  const week = 7 * 86400;
  var last = east(from);
  final out = [[-9223372036854775808, last]];
  for (var at = from; at < to; at += week) {
    final next = math.min(at + week, to), then = east(next);
    if (then == last) continue;
    var a = at, b = next;
    while (b - a > 1) {
      final m = a + (b - a) ~/ 2;
      east(m) == last ? a = m : b = m;
    }
    out.add([b, then]);
    last = then;
  }
  return out;
}

final _zone = () {
  final now = DateTime.now();
  return zoneOf(DateTime.utc(now.year - 12).millisecondsSinceEpoch ~/ 1000, now.millisecondsSinceEpoch ~/ 1000 + 86400, (at) => DateTime.fromMillisecondsSinceEpoch(at * 1000).timeZoneOffset.inSeconds);
}();

/// What a recap is asked with, besides its time.
Map<String, dynamic> recapAsk([String? period]) => {'period': ?period, 'zone': _zone, 'country': WidgetsBinding.instance.platformDispatcher.locale.countryCode ?? ''};

void openRecap(BuildContext context, String period, String name) => Navigator.of(context, rootNavigator: true).push(page(RecapScreen(period, name)));

/// The months and years there is something to tell of, for Stats. Nothing while there is none.
class RecapShelf extends StatelessWidget {
  const RecapShelf(this.periods, {super.key});
  final List<Map> periods;

  /// The months first, and after the newest of them the year: a month is what has just been.
  static List<Map> order(List<Map> all) {
    final told = [for (final p in all) if ((p['plays'] as num? ?? 0) >= 10) p];
    final months = [for (final p in told) if ('${p['period']}'.length > 4) p], years = [for (final p in told) if ('${p['period']}'.length == 4) p];
    return [...months.take(1), ...years.take(1), ...months.skip(1), ...years.skip(1)];
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, now = DateTime.now(), here = '${now.year}-${'${now.month}'.padLeft(2, '0')}';
    final list = order(periods);
    if (list.isEmpty) return const SizedBox();
    return Shelf('Your story', width: 132, [
      for (final p in list)
        CardOf(
          '${p['name']}'.replaceFirst(RegExp(' ${now.year}\$'), ''),
          p['period'] == here || p['period'] == '${now.year}' ? 'So far' : plural((p['plays'] as num).toInt(), 'play'),
          Container(
            width: 132,
            height: 132,
            alignment: Alignment.center,
            decoration: BoxDecoration(color: t.box, borderRadius: t.r(26)),
            child: Crescent(68, color: t.accent),
          ),
          () => openRecap(context, '${p['period']}', '${p['name']}'),
          width: 132,
        ),
    ]);
  }
}

class RecapScreen extends StatefulWidget {
  const RecapScreen(this.period, this.name, {super.key});
  final String period, name;
  @override
  State<RecapScreen> createState() => _RecapState();
}

class _RecapState extends State<RecapScreen> {
  Map? story;
  String error = '';
  int at = 0;
  double pulled = 0, over = 0;
  bool keeping = false;
  Map? kept;

  List<Map> get cards => mapsOf(story?['cards']);
  List<Track> get playlist => tracksOf(story?['playlist']);

  @override
  void initState() {
    super.initState();
    read();
  }

  Future<void> read() async {
    if (error.isNotEmpty) setState(() => error = '');
    try {
      final got = await App.it.ask('recap', recapAsk(widget.period));
      if (mounted) setState(() => story = got as Map);
    } catch (e) {
      if (mounted) setState(() => error = '$e');
    }
  }

  void close() => Navigator.maybePop(context);

  /// To another card. After the last one the story is over.
  void turn(int by) {
    if (cards.isEmpty) return;
    if (at + by >= cards.length) return close();
    if (at + by < 0) return;
    HapticFeedback.selectionClick();
    setState(() => at += by);
  }

  Future<void> keep() async {
    setState(() => keeping = true);
    final got = await App.it.act('recap_keep', {...recapAsk(widget.period), 'name': '${story!['name']}'});
    if (!mounted) return;
    setState(() {
      keeping = false;
      if (got is Map) kept = got;
    });
    if (got is Map) App.it.changed();
  }

  void openKept() {
    final id = (kept!['id'] as num).toInt(), name = '${story!['name']}';
    Navigator.pop(context);
    App.it.open(Place.playlist(id, name));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, media = MediaQuery.of(context);
    final Widget body;
    if (error.isNotEmpty) {
      body = Column(children: [Head(widget.name, icon: 'close'), Expanded(child: SingleChildScrollView(child: Failed(error, read)))]);
    } else if (story == null) {
      body = Column(children: [Head(widget.name, icon: 'close'), const Expanded(child: Waiting())]);
    } else if (story!['enough'] != true || cards.isEmpty) {
      final note = '${story!['note'] ?? ''}';
      body = Column(children: [Head(widget.name, icon: 'close'), Expanded(child: SingleChildScrollView(child: Nothing('Not much to tell yet', note.isEmpty ? 'A few more songs, and there is a story here.' : note, moon: .1)))]);
    } else {
      body = _story(t);
    }
    final all = SafeArea(child: Center(child: ConstrainedBox(constraints: BoxConstraints(maxWidth: lying(context) ? 900 : 560), child: body)));
    return Material(color: t.page, child: cards.isEmpty || story!['enough'] != true ? all : _turned(media, all));
  }

  /// A press on the right goes on, one on the left goes back, and pulling down closes: from
  /// edge to edge, however narrow the story stands on a tablet.
  Widget _turned(MediaQueryData media, Widget child) => GestureDetector(
      behavior: HitTestBehavior.opaque,
      excludeFromSemantics: true,
      onTapUp: (d) => turn(d.globalPosition.dx < media.size.width * .3 ? -1 : 1),
      onHorizontalDragEnd: (d) => (d.primaryVelocity ?? 0).abs() < 120 ? null : turn(d.primaryVelocity! < 0 ? 1 : -1),
      onVerticalDragUpdate: (d) => setState(() => pulled = math.max(0, pulled + d.delta.dy)),
      onVerticalDragCancel: () => setState(() => pulled = 0),
      onVerticalDragEnd: (d) {
        if (pulled > 110 || pulled > 20 && (d.primaryVelocity ?? 0) > 800) return close();
        setState(() => pulled = 0);
      },
      child: NotificationListener<ScrollNotification>(onNotification: scrolled, child: Transform.translate(offset: Offset(0, context.tone.moves ? pulled * .5 : 0), child: child)),
      );

  /// A card longer than the screen scrolls, and closes when it is pulled on from its top.
  bool scrolled(ScrollNotification n) {
    if (n is OverscrollNotification && n.dragDetails != null) {
      setState(() => pulled = math.max(0, pulled - n.overscroll));
    } else if (n is ScrollUpdateNotification && n.dragDetails != null) {
      // On an iPhone the card itself gives way.
      over = math.max(0, -n.metrics.pixels);
    } else if (n is ScrollEndNotification || n is ScrollUpdateNotification) {
      final far = pulled > 110 || over > 70;
      over = 0;
      if (pulled > 0) setState(() => pulled = 0);
      if (far) close();
    }
    return false;
  }

  Widget _story(Tone t) {
    final card = cards[at];
    return Column(children: [
          Semantics(
            container: true,
            label: 'The story of ${story!['name']}',
            value: 'Card ${at + 1} of ${cards.length}',
            increasedValue: at + 1 < cards.length ? 'Card ${at + 2} of ${cards.length}' : 'Close',
            decreasedValue: 'Card ${math.max(at, 1)} of ${cards.length}',
            onIncrease: () => turn(1),
            onDecrease: () => turn(-1),
            onDismiss: close,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(24, 10, 24, 0),
              child: Row(spacing: 5, children: [
                for (var i = 0; i < cards.length; i++)
                  Expanded(child: AnimatedContainer(duration: t.quick, height: 3, decoration: BoxDecoration(color: i <= at ? t.accent : t.text.withValues(alpha: t.light ? .16 : .14), borderRadius: BorderRadius.circular(2)))),
              ]),
            ),
          ),
          Expanded(
            child: AnimatedSwitcher(
              duration: t.calm,
              reverseDuration: t.quick,
              switchInCurve: Tone.ease,
              transitionBuilder: (child, a) => FadeTransition(opacity: a, child: child),
              child: KeyedSubtree(key: ValueKey(at), child: _card(t, card)),
            ),
          ),
        ]);
  }

  Widget _card(Tone t, Map c) {
    final kind = '${c['kind']}', value = '${c['value']}', line = '${c['line']}', detail = '${c['detail'] ?? ''}';
    final songs = mapsOf(c['songs']), names = mapsOf(c['names']);
    final chart = c['chart'] as Map?;
    final play = kind == 'end' ? playlist : [if (c['play'] is Map) (c['play'] as Map).cast<String, dynamic>()];
    return LayoutBuilder(builder: (context, box) {
      final w = box.maxWidth, h = box.maxHeight, side = lying(context), scaler = MediaQuery.textScalerOf(context);
      final high = side ? h : h + 57;
      // One great thing, or a sentence.
      final great = const {'time', 'hours', 'streak'}.contains(kind) || kind == 'end';
      final size = (great ? 52.0 : 40.0) * math.min(1, side ? .7 : math.min(w / 412, high / 760));
      final cover = side ? math.min(h * .62, w * .28) : math.min(w >= 560 ? 340.0 : 256.0, math.min(w * .622, high * (kind == 'back' && high < 800 ? .2 : .3)));
      final head = Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Text('${c['title']}', style: t.body.copyWith(fontSize: 17, height: 20 / 17, color: t.muted)),
        const SizedBox(height: 4),
        Semantics(header: true, child: Text(kind == 'time' && !side ? value.replaceFirst(' of music', '\nof music') : value, textScaler: scaler.clamp(maxScaleFactor: 1.25), style: t.big(size).copyWith(height: great ? 56 / 52 : 45 / 40, letterSpacing: -.03 * size))),
      ]);
      Widget said({bool strong = true}) => Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            if (line.isNotEmpty) Text(line, style: strong ? t.h2.copyWith(fontWeight: FontWeight.w600) : t.body.copyWith(color: t.muted)),
            if (detail.isNotEmpty) Padding(padding: const EdgeInsets.only(top: 4), child: Text(detail, style: t.body.copyWith(color: t.muted))),
            if (kind == 'end' && (kept?['left_out'] as num? ?? 0) > 0)
              Padding(padding: const EdgeInsets.only(top: 8), child: Text('${plural((kept!['left_out'] as num).toInt(), 'song')} from TIDAL left out: Rillune never keeps those.', style: t.body.copyWith(color: t.muted))),
          ]);

      // What is seen of it, and what is said under that.
      final Widget art, foot;
      if (kind == 'time' || kind == 'hours' || kind == 'streak') {
        final ring = side ? math.min(h - 16, w * .45) : math.min(math.min(w - 11, 400.0), high * .448);
        art = Center(child: Rays(ring, chart));
        foot = said();
      } else if (kind == 'songs' || kind == 'artists' || kind == 'albums' || kind == 'seasons' || kind == 'ways') {
        final rows = kind == 'songs'
            ? [for (final s in songs) ((s['track'] as Map).cast<String, dynamic>().title, (s['track'] as Map).cast<String, dynamic>().artist, (s['track'] as Map).cast<String, dynamic>().art, (s['plays'] as num).toInt())]
            : [for (final n in names) ('${n['name']}', '${n['note']}', ((n['track'] as Map?)?.cast<String, dynamic>())?.art ?? '', kind == 'ways' ? 0 : (n['plays'] as num).toInt())];
        Widget row(int i, (String, String, String, int) r) {
          final s = kind == 'songs' ? (songs[i]['track'] as Map).cast<String, dynamic>() : null, spot = Spot();
          final goes = s != null && s.credits.isNotEmpty;
          return Reach(
            spot: spot,
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 7),
              child: MergeSemantics(
                child: Semantics(
                  customSemanticsActions: goes ? goTo(s) : null,
                  child: Row(spacing: 14, children: [
                  if (kind != 'ways') Cover(r.$3, size: 52, round: kind == 'artists' || kind == 'seasons', icon: kind == 'artists' ? 'artist' : 'note'),
                  Expanded(
                    child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                      Text(r.$1, maxLines: 2, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(color: i == 0 ? t.lit : null)),
                      if (goes) ByLine(s, spot: spot) else if (r.$2.isNotEmpty) Text(r.$2, maxLines: kind == 'ways' ? 4 : 1, overflow: TextOverflow.ellipsis, style: t.t2),
                    ]),
                  ),
                  if (r.$4 > 0) Text(plural(r.$4, 'play'), style: t.t2.merge(t.digits)),
                ]),
                ),
              ),
            ),
          );
        }

        art = Column(children: [for (final (i, r) in rows.indexed) row(i, r)]);
        foot = kind == 'ways' ? const SizedBox() : said(strong: false);
      } else if (kind == 'end') {
        art = Center(child: _Fan([for (final s in songs) (s['track'] as Map).cast<String, dynamic>().art], cover));
        foot = said();
      } else {
        final track = songs.isEmpty ? null : (songs.first['track'] as Map).cast<String, dynamic>(), spot = Spot();
        art = Reach(spot: spot, child: Column(children: [
          DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(26), boxShadow: t.shadow(1.4)), child: Cover(track?.art ?? '', size: cover, radius: 26)),
          if (kind == 'back' || kind == 'row') ...[
            const SizedBox(height: 26),
            Text(track?.title ?? '', textAlign: TextAlign.center, maxLines: 2, overflow: TextOverflow.ellipsis, style: t.h2.copyWith(fontSize: 22, height: 28 / 22, fontWeight: FontWeight.w600)),
            if (track != null) Semantics(customSemanticsActions: goTo(track), child: ByLine(track, spot: spot, align: TextAlign.center, style: t.body.copyWith(color: t.muted))),
          ],
        ]));
        foot = kind == 'back' && chart != null ? Months(chart, line) : said(strong: kind != 'row');
      }

      final pad = EdgeInsets.symmetric(horizontal: side ? 24 : 28);
      final buttons = play.isEmpty
          ? null
          : ListenableBuilder(
              listenable: current,
              builder: (_, _) {
                final now = current.value, on = play.any((s) => s.id == now.$1) && now.$1.isNotEmpty;
                final go = Big(on && now.$2 ? 'Pause' : kind == 'end' ? 'Play them' : 'Play it', () => on ? App.it.act('toggle') : App.it.play(play), icon: on && now.$2 ? 'pause' : 'play-solid', on: true);
                if (kind != 'end') return go;
                final keeps = kept == null ? Big('Keep as a playlist', keeping ? null : keep) : Big('Open the playlist', openKept);
                return scaler.scale(14) > 17.4 && !side ? Column(spacing: 10, children: [keeps, go]) : Row(spacing: 10, children: [Expanded(child: keeps), Expanded(child: go)]);
              });

      if (side) {
        return Padding(
          padding: pad.copyWith(top: 12, bottom: 12),
          child: Row(spacing: 28, children: [
            Expanded(
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                Expanded(child: SingleChildScrollView(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [head, const SizedBox(height: 14), foot]))),
                ?buttons,
              ]),
            ),
            Expanded(child: Center(child: SingleChildScrollView(child: art))),
          ]),
        );
      }
      final k = (high / 892).clamp(.5, 1.0), ring = kind == 'time' || kind == 'hours' || kind == 'streak';
      return Column(children: [
        Expanded(
          child: SingleChildScrollView(
            child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
              SizedBox(height: 30 * k),
              Padding(padding: pad, child: head),
              SizedBox(height: (ring ? 18 : 34) * k),
              Padding(padding: ring ? EdgeInsets.zero : pad, child: art),
              SizedBox(height: (ring ? 22 : 28) * k),
              Padding(padding: pad, child: foot),
              const SizedBox(height: 16),
            ]),
          ),
        ),
        if (buttons != null) Padding(padding: pad.copyWith(top: 6, bottom: 34 * k), child: buttons),
      ]);
    });
  }
}

/// The moon of a story alone, in one colour.
class Crescent extends StatelessWidget {
  const Crescent(this.size, {super.key, this.color});
  final double size;
  final Color? color;
  @override
  Widget build(BuildContext context) => CustomPaint(size: Size.square(size), painter: _CrescentPainter(color ?? context.tone.accent));
}

/// A narrow moon: the same round again, a little up and to the right, is cut out of it.
Path crescent(Offset middle, double radius) => Path.combine(
      PathOperation.difference,
      Path()..addOval(Rect.fromCircle(center: middle, radius: radius)),
      Path()..addOval(Rect.fromCircle(center: middle + Offset(44, -26) * (radius / 84), radius: radius)),
    );

class _CrescentPainter extends CustomPainter {
  _CrescentPainter(this.color);
  final Color color;
  @override
  void paint(Canvas canvas, Size size) => canvas.drawPath(crescent(size.center(Offset.zero), size.width / 2), Paint()..color = color);
  @override
  bool shouldRepaint(_CrescentPainter old) => old.color != color;
}

/// The days of a month, the months of a year or the hours of a day as rays round the moon,
/// the first one above. The longest is in the accent.
class Rays extends StatelessWidget {
  const Rays(this.size, this.chart, {super.key});
  final double size;
  final Map? chart;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final values = [for (final v in (chart?['values'] as List? ?? const [])) (v as num).toDouble()], top = (chart?['top'] as num?)?.toInt();
    final labels = (chart?['labels'] as List?) ?? const [], of = values.length == 24 ? 'hour of the day' : values.length == 12 ? 'month of the year' : 'day of the month';
    return Semantics(
      image: true,
      label: values.isEmpty ? 'A moon' : '${'${chart!['unit']}'.replaceFirstMapped(RegExp('^.'), (m) => m[0]!.toUpperCase())} for each $of${top == null ? '' : ', most at ${labels[top]}: ${values[top].round()}'}',
      child: TweenAnimationBuilder(
        tween: Tween(begin: t.moves ? 0.0 : 1.0, end: 1.0),
        duration: t.moves ? const Duration(milliseconds: 900) : Duration.zero,
        curve: Curves.easeOutCubic,
        builder: (_, grown, _) => CustomPaint(size: Size.square(size), painter: _RaysPainter(values, top, grown, t.accent, t.muted)),
      ),
    );
  }
}

class _RaysPainter extends CustomPainter {
  _RaysPainter(this.values, this.top, this.grown, this.accent, this.rest);
  final List<double> values;
  final int? top;
  final double grown;
  final Color accent, rest;
  @override
  void paint(Canvas canvas, Size size) {
    final k = size.width / 401, c = size.center(Offset.zero);
    canvas.drawPath(crescent(c, 84 * k), Paint()..color = accent);
    if (values.isEmpty) return;
    final most = math.max(1e-9, values.reduce(math.max));
    for (final (i, v) in values.indexed) {
      canvas.save();
      canvas.translate(c.dx, c.dy);
      canvas.rotate(2 * math.pi * i / values.length);
      final long = (9 + 57 * v / most * grown) * k;
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromLTWH(-4.5 * k, -118 * k - long, 9 * k, long), Radius.circular(4.5 * k)), Paint()..color = i == top ? accent : rest.withValues(alpha: .55));
      canvas.restore();
    }
  }

  @override
  bool shouldRepaint(_RaysPainter old) => old.grown != grown || old.values != values || old.accent != accent || old.rest != rest;
}

/// The plays of a song in each of twelve months, with the first and the last named.
class Months extends StatelessWidget {
  const Months(this.chart, this.said, {super.key});
  final Map chart;

  /// The same in words, for whoever does not see it.
  final String said;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final values = [for (final v in chart['values'] as List) (v as num).toDouble()], labels = [for (final l in chart['labels'] as List) '$l'];
    return Semantics(
      image: true,
      label: said,
      excludeSemantics: true,
      child: Column(spacing: 6, children: [
        SizedBox(height: 66, width: double.infinity, child: CustomPaint(painter: _MonthsPainter(values, (chart['top'] as num?)?.toInt(), t.accent, t.muted))),
        Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [for (final l in [labels.first, labels.last]) Text(l, style: t.t2.copyWith(color: t.faint))]),
      ]),
    );
  }
}

class _MonthsPainter extends CustomPainter {
  _MonthsPainter(this.values, this.top, this.accent, this.rest);
  final List<double> values;
  final int? top;
  final Color accent, rest;
  @override
  void paint(Canvas canvas, Size size) {
    final n = values.length, wide = size.width * 16 / 346, step = n < 2 ? 0.0 : (size.width - wide) / (n - 1), most = math.max(1.0, values.reduce(math.max));
    for (final (i, v) in values.indexed) {
      final high = v <= 0 ? 4.0 : 10 + (size.height - 10) * v / most;
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromLTWH(step * i, size.height - high, wide, high), Radius.circular(math.min(6, high / 2))), Paint()..color = i == top ? accent : rest.withValues(alpha: v <= 0 ? .3 : 1));
    }
  }

  @override
  bool shouldRepaint(_MonthsPainter old) => old.values != values || old.accent != accent || old.rest != rest;
}

/// The covers of a playlist, one over the other.
class _Fan extends StatelessWidget {
  const _Fan(this.art, this.size);
  final List<String> art;
  final double size;
  @override
  Widget build(BuildContext context) {
    final t = context.tone, three = [for (var i = 0; i < math.min(3, art.length); i++) art[i]];
    Widget one(String a, double by, double turn, double of) => Transform.translate(
          offset: Offset(by * size, 0),
          child: Transform.rotate(angle: turn, child: DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(24), boxShadow: t.shadow(.9)), child: Cover(a, size: size * of, radius: 24))),
        );
    return SizedBox(
      height: size,
      child: Stack(alignment: Alignment.center, children: [
        if (three.length > 2) one(three[2], -.24, -.13, .74),
        if (three.length > 1) one(three[1], .24, .13, .74),
        if (three.isNotEmpty) one(three[0], 0, 0, .88),
      ]),
    );
  }
}
