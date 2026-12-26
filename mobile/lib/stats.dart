import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'pages.dart';
import 'parts.dart';
import 'recap.dart';
import 'songs.dart';
import 'tone.dart';

class StatsScreen extends StatefulWidget {
  const StatsScreen({super.key});
  @override
  State<StatsScreen> createState() => _StatsState();
}

class _StatsState extends State<StatsScreen> {
  String range = '4 weeks', error = '';
  Map? report;
  List<Map> periods = [];

  @override
  void initState() {
    super.initState();
    read();
    tell();
  }

  /// Which months and years there is a story of. Without an answer there is none.
  Future<void> tell() async {
    try {
      final got = await App.it.ask('recap_periods', recapAsk());
      if (mounted) setState(() => periods = mapsOf(got));
    } catch (_) {}
  }

  Future<void> read() async {
    final asked = range;
    setState(() => error = '');
    try {
      final got = await App.it.ask('stats', {'range': asked, 'offset': DateTime.now().timeZoneOffset.inSeconds});
      if (mounted && asked == range) setState(() => report = got as Map);
    } catch (e) {
      if (mounted) setState(() => error = '$e');
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, r = report;
    final songs = [for (final s in mapsOf(r?['songs'])) ((s['track'] as Map).cast<String, dynamic>(), (s['plays'] as num).toInt())];
    final artists = mapsOf(r?['artists']);
    final seconds = (r?['seconds'] as num? ?? 0).toDouble();
    final hours = seconds / 3600, big = hours >= 10 ? '${hours.round()} h' : hours >= 1 ? '${hours.toStringAsFixed(1)} h' : '${(seconds / 60).round()} min';
    final by = [for (final h in (r?['hours'] as List? ?? const [])) (h as num).toInt()];
    Widget number(int n, String what) => Expanded(
          child: Column(children: [
            TweenAnimationBuilder(tween: Tween(begin: 0.0, end: n.toDouble()), duration: t.moves ? const Duration(milliseconds: 900) : Duration.zero, curve: Curves.easeOutCubic, builder: (_, v, _) => Text('${v.round()}', style: t.big(24).merge(t.digits))),
            Text(what, textAlign: TextAlign.center, maxLines: 2, style: t.t2.copyWith(fontSize: 12.5)),
          ]),
        );
    Widget artist(int i, double size) {
      if (i >= artists.length) return const Expanded(child: SizedBox());
      final a = artists[i];
      return Expanded(
        child: Press(
          onTap: () => Navigator.of(context).push(page(Place.artist('${a['name']}'.split(', ').first))),
          child: Column(children: [
            Stack(clipBehavior: Clip.none, alignment: Alignment.bottomCenter, children: [
              Cover('${a['thumbnail']}', size: size, round: true, icon: 'artist'),
              Positioned(bottom: -9, child: Container(width: 27, height: 27, alignment: Alignment.center, decoration: BoxDecoration(color: t.accent, shape: BoxShape.circle), child: Text('${i + 1}', textScaler: TextScaler.noScaling, style: t.t1.copyWith(fontSize: 13, color: t.onAccent)))),
            ]),
            const SizedBox(height: 14),
            Text('${a['name']}', maxLines: 1, overflow: TextOverflow.ellipsis, textAlign: TextAlign.center, style: t.t1.copyWith(fontSize: 14)),
            Text(plural((a['plays'] as num).toInt(), 'play'), style: t.t2),
          ]),
        ),
      );
    }

    return Sheet(
      onRefresh: read,
      slivers: [
        one(Head('Stats', actions: [
          if (songs.isNotEmpty)
            Tap('share', 'Share', () => App.it.share('My $range on Rillune: $big, ${r!['plays']} plays.\n${artists.isEmpty ? '' : 'Most: ${artists.take(3).map((a) => a['name']).join(', ')}'}')),
        ])),
        one(Padding(padding: const EdgeInsets.only(top: 4), child: choices(const ['4 weeks', '6 months', 'All time'], range, (v) {
          setState(() => range = v);
          read();
        }))),
        if (error.isNotEmpty)
          one(Failed(error, read))
        else if (r == null)
          one(const Waiting())
        else if (songs.isEmpty)
          one(const Nothing('Nothing played yet', 'What you listen to is counted on this phone only.', moon: .1))
        else ...[
          one(Center(
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 12),
              child: TweenAnimationBuilder(
                key: ValueKey('$range ${r['plays']}'),
                tween: Tween(begin: t.moves ? 0.0 : 1.0, end: 1.0),
                duration: const Duration(milliseconds: 1000),
                curve: Curves.easeOutCubic,
                builder: (_, grown, _) => SizedBox.square(
                  dimension: 312,
                  child: CustomPaint(
                    painter: _ClockPainter(by, grown, t.accent, t.muted),
                    child: Stack(alignment: Alignment.center, children: [
                      const Moon(160, .97),
                      Column(mainAxisSize: MainAxisSize.min, children: [
                        Text(big, textScaler: TextScaler.noScaling, style: t.big(32).copyWith(color: const Color(0xff1b1a2b))),
                        Text(range == 'All time' ? 'in all' : 'in $range', textScaler: TextScaler.noScaling, style: t.h3.copyWith(color: const Color(0xff2b2940), fontSize: 11.5)),
                      ]),
                    ]),
                  ),
                ),
              ),
            ),
          )),
          one(Padding(padding: const EdgeInsets.only(bottom: 12), child: Text('When you listen, round the clock', textAlign: TextAlign.center, style: t.t2))),
          one(Container(
            margin: const EdgeInsets.symmetric(horizontal: 16),
            padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 14),
            decoration: BoxDecoration(color: t.tile, borderRadius: t.r(26)),
            child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [for (final (key, one) in const [('plays', 'play'), ('song_count', 'song'), ('artist_count', 'artist')]) number((r[key] as num).toInt(), (r[key] as num) == 1 ? one : '${one}s'), number((r['streak'] as num? ?? 0).toInt(), (r['streak'] as num? ?? 0) == 1 ? 'day in a row' : 'days in a row')]),
          )),
          if (periods.isNotEmpty) one(Padding(padding: const EdgeInsets.only(top: 18), child: RecapShelf(periods))),
          one(Padding(padding: const EdgeInsets.fromLTRB(16, 22, 16, 12), child: Text('Top artists', style: t.h2))),
          one(Padding(padding: const EdgeInsets.symmetric(horizontal: 16), child: Row(crossAxisAlignment: CrossAxisAlignment.end, children: [artist(1, 84), artist(0, 112), artist(2, 76)]))),
          if (artists.length > 3)
            one(Padding(
              padding: const EdgeInsets.only(top: 14),
              child: Shelf('And then', width: 96, [for (final a in artists.skip(3).take(20)) CardOf('${a['name']}', plural((a['plays'] as num).toInt(), 'play'), Cover('${a['thumbnail']}', size: 96, round: true, icon: 'artist'), () => Navigator.of(context).push(page(Place.artist('${a['name']}'.split(', ').first))), width: 96, middle: true)]),
            )),
          one(Padding(
            padding: const EdgeInsets.fromLTRB(16, 18, 10, 2),
            child: Row(children: [
              Expanded(child: Text('Top songs', style: t.h2)),
              Tap('new-playlist', 'Save as a playlist', () async {
                final id = await App.it.act('playlist_save', {'name': 'Top songs, $range', 'tracks': [for (final s in songs) s.$1]});
                if (id is! int) return;
                App.it.changed();
                App.it.say('Saved to Your Library', 'Open', () => App.it.open(Place.playlist(id, 'Top songs, $range')));
              }, color: t.muted),
              Go('play-solid', 'Play them', () => App.it.play([for (final s in songs) s.$1]), box: 46, size: 20, shadow: false),
            ]),
          )),
          SliverList.builder(itemCount: songs.length, itemBuilder: (_, i) => SongRow(songs[i].$1, note: [if (songs[i].$1.artist.isNotEmpty) songs[i].$1.artist, plural(songs[i].$2, 'play')].join(', '), onTap: () => App.it.play([for (final s in songs) s.$1], i))),
        ],
      ],
    );
  }
}

/// The hours of the day as rays round the moon: midnight above, noon below.
class _ClockPainter extends CustomPainter {
  _ClockPainter(this.hours, this.grown, this.accent, this.word);
  final List<int> hours;
  final double grown;
  final Color accent, word;
  @override
  void paint(Canvas canvas, Size size) {
    if (hours.length != 24) return;
    final c = size.center(Offset.zero), top = math.max(1, hours.reduce(math.max));
    for (var i = 0; i < 24; i++) {
      final a = (i * 15 - 90) * math.pi / 180, d = Offset(math.cos(a), math.sin(a)), h = hours[i] / top * grown;
      canvas.drawLine(
          c + d * 76,
          c + d * (76 + 5 + 54 * h),
          Paint()
            ..color = accent.withValues(alpha: .28 + .72 * h)
            ..strokeWidth = 10
            ..strokeCap = StrokeCap.round);
    }
    for (final (n, a) in const [('0', -90.0), ('6', 0.0), ('12', 90.0), ('18', 180.0)]) {
      final text = TextPainter(text: TextSpan(text: n, style: TextStyle(fontFamily: 'Inter', fontSize: 11, color: word)), textDirection: TextDirection.ltr)..layout();
      final p = c + Offset(math.cos(a * math.pi / 180), math.sin(a * math.pi / 180)) * 149;
      text.paint(canvas, p - Offset(text.width / 2, text.height / 2));
    }
  }

  @override
  bool shouldRepaint(_ClockPainter old) => old.grown != grown || old.hours != hours || old.accent != accent;
}
