import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'find.dart';
import 'parts.dart';
import 'tone.dart';

/// One song, and how it is to be saved.
Future<void> saveSheet(BuildContext context, Track s) async {
  final about = await App.it.act('download_about', {'track': s});
  if (about == null || !context.mounted) return;
  if (about['may'] != null) return App.it.say('${about['may']}');
  final outline = await App.it.ask('outline', {'track': s}).then((l) => (l as List?)?.cast<int>(), onError: (_) => null);
  if (!context.mounted) return;
  await sheet<void>(context, (c) => _Save(s, about as Map, outline));
}

class _Save extends StatefulWidget {
  const _Save(this.song, this.about, this.outline);
  final Track song;
  final Map about;
  final List<int>? outline;
  @override
  State<_Save> createState() => _SaveState();
}

class _SaveState extends State<_Save> {
  late final Map<String, dynamic> o = {...((App.it.phone['download'] as Map?) ?? const {}).cast<String, dynamic>(), 'from': 0.0, 'to': 0.0};
  late bool sound = App.it.phone['with_sound'] == true;
  late final double whole = widget.song.seconds;
  late double from = 0, to = whole;
  late double fade = (o['fade_in'] as num? ?? 0).toDouble();

  String get format => '${o['format'] ?? 'same'}';

  Future<void> save() async {
    final cut = whole > 0 && (from > .05 || to < whole - .05);
    final options = {...o, 'from': cut ? from : 0.0, 'to': cut && to < whole - .05 ? to : 0.0, 'fade_in': fade, 'fade_out': fade, 'sound': null, 'parts': const []};
    await App.it.act('phone_set', {
      'values': {
        'download': {...options, 'from': 0.0, 'to': 0.0},
        'with_sound': sound,
      }
    });
    App.it.phone['download'] = {...options, 'from': 0.0, 'to': 0.0};
    App.it.phone['with_sound'] = sound;
    final got = await App.it.act('download', {'tracks': [widget.song], 'options': options, 'with_sound': sound});
    if (got == null) return;
    if (mounted) Navigator.pop(context);
    await tellAdded(got as Map, 1);
  }

  /// About how large the file will be: as much of the song as is kept, as fast as it plays.
  String size(Map f) {
    final part = whole > 0 ? ((to - from) / whole).clamp(0.0, 1.0) : 1.0;
    final speed = sound ? (widget.about['speed'] as num? ?? 1).toDouble() : 1.0;
    final bytes = (f['bytes'] as num? ?? 0) * part / (speed > 0 ? speed : 1);
    if (bytes < 1) return '';
    final mb = bytes / (1 << 20);
    return mb >= 1024 ? '${(mb / 1024).toStringAsFixed(1)} GB' : mb >= 10 ? '${mb.round()} MB' : mb >= .1 ? '${mb.toStringAsFixed(1)} MB' : '${(bytes / 1024).ceil()} KB';
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, s = widget.song;
    final changed = sound && '${widget.about['sound']}' != 'Nothing changed' || whole > 0 && (from > .05 || to < whole - .05) || fade > 0;
    Widget kind(Map f) {
      final on = f['key'] == format;
      return Expanded(
        child: Press(
          on: on,
          pick: true,
          onTap: () => setState(() => o['format'] = f['key']),
          child: AnimatedContainer(
            duration: t.quick,
            padding: const EdgeInsets.fromLTRB(13, 12, 10, 12),
            decoration: BoxDecoration(color: on ? t.box : t.tile, borderRadius: t.r(22), border: Border.all(color: on ? t.accent : t.accent.withValues(alpha: 0), width: 2)),
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 2, children: [
              Text('${f['name']}', maxLines: 1, style: t.t1.copyWith(color: on ? t.onBox : null)),
              Text('${f['note']}', maxLines: 2, overflow: TextOverflow.ellipsis, style: t.t2.copyWith(fontSize: 12, height: 1.3, color: on ? t.onBox : null)),
              Text(size(f), style: t.h3.merge(t.digits).copyWith(color: on ? t.onBox : t.faint)),
            ]),
          ),
        ),
      );
    }

    final formats = mapsOf(widget.about['formats']), across = roomy(context) ? 2 : 3;
    final about = size(formats.firstWhere((f) => f['key'] == format, orElse: () => formats.first));
    Widget tick(String key, String label) => Choice(label, icon: o[key] == false ? null : 'check', on: o[key] != false, soft: true, onTap: () => setState(() => o[key] = o[key] == false));
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(16, 2, 16, 16),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [
        Row(spacing: 14, children: [
          Cover(s.art, size: 58, radius: 18),
          Expanded(
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Text('Download', style: t.t2),
              Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.h2),
              Text([s.artist, if (whole > 0) clock(whole)].where((x) => x.isNotEmpty).join(', '), maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2),
            ]),
          ),
        ]),
        if (widget.about['have'] != null && (widget.about['have'] as Map)['stage'] == 'done') Text((widget.about['have'] as Map)['format'] == 'As it is' ? 'You have it already.' : 'You have it already, as ${(widget.about['have'] as Map)['format']}.', style: t.t2.copyWith(color: t.lit)),
        for (var i = 0; i < formats.length; i += across) IntrinsicHeight(child: Row(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 8, children: [for (final f in formats.skip(i).take(across)) kind(f), if (formats.length - i < across && i > 0) for (var k = formats.length - i; k < across; k++) const Spacer()])),
        Segments(const ['As the song was made', 'With my sound'], sound ? 'With my sound' : 'As the song was made', (v) => setState(() => sound = v == 'With my sound')),
        if (sound) Padding(padding: const EdgeInsets.symmetric(horizontal: 6), child: Text('${widget.about['sound']}', style: t.t2)),
        if (whole > 4)
          Container(
            padding: const EdgeInsets.fromLTRB(16, 14, 16, 14),
            decoration: BoxDecoration(color: t.tile, borderRadius: t.r(26)),
            child: Column(spacing: 12, children: [
              Row(children: [Expanded(child: Text('Cut', style: t.t1)), Text(from < .05 && to > whole - .05 ? 'The whole song' : '${clock(from)} to ${clock(to)}', style: t.t2.merge(t.digits))]),
              CutLine(widget.outline, from / whole, to / whole, (a, b) => setState(() {
                    from = a * whole;
                    to = b * whole;
                  })),
              SizedBox(width: double.infinity, child: Wrap(spacing: 8, children: [
                for (final f in const [0.0, 2.0, 5.0]) Choice(f == 0 ? 'No fades' : 'Fades ${f.round()} s', on: fade == f, soft: true, onTap: () => setState(() => fade = f), height: 34),
              ])),
            ]),
          ),
        if (changed && format == 'same') Text(formats.length > 3 ? 'A changed song is made anew, in the format it has.' : 'A changed song is made anew, so it becomes FLAC.', style: t.t2),
        Wrap(spacing: 8, runSpacing: 8, children: [tick('cover', 'Cover'), tick('tags', 'Tags'), tick('lyrics', 'Lyrics')]),
        Big(about.isEmpty ? 'Download' : 'Download, about $about', save, on: true, icon: 'download', height: 58),
      ]),
    );
  }
}

/// A song between two ends that are pulled.
class CutLine extends StatefulWidget {
  const CutLine(this.levels, this.from, this.to, this.onChanged, {super.key});
  final List<int>? levels;
  final double from, to;
  final void Function(double, double) onChanged;
  @override
  State<CutLine> createState() => _CutLineState();
}

class _CutLineState extends State<CutLine> {
  bool? first;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    void step(bool one, double by) => one ? widget.onChanged((widget.from + by).clamp(0, widget.to - .02), widget.to) : widget.onChanged(widget.from, (widget.to + by).clamp(widget.from + .02, 1));
    return LayoutBuilder(builder: (_, box) {
      final w = box.maxWidth;
      String share(double v) => '${(v.clamp(0, 1) * 100).round()}%';
      // Each of the two ends by itself, for whoever does not pull them.
      Widget end(bool one, double at) => Expanded(
            child: Semantics(
              container: true,
              label: one ? 'Beginning of the cut' : 'End of the cut',
              slider: true,
              value: share(at),
              increasedValue: share(at + .01),
              decreasedValue: share(at - .01),
              onIncrease: () => step(one, .01),
              onDecrease: () => step(one, -.01),
              child: const SizedBox.expand(),
            ),
          );
      return Stack(children: [
        Pulled(
          behavior: HitTestBehavior.opaque,
          onHorizontalDragStart: (d) {
            final x = d.localPosition.dx / w;
            first = (x - widget.from).abs() <= (x - widget.to).abs();
          },
          onHorizontalDragUpdate: (d) {
            final x = (d.localPosition.dx / w).clamp(0.0, 1.0);
            first! ? widget.onChanged(x.clamp(0, widget.to - .02), widget.to) : widget.onChanged(widget.from, x.clamp(widget.from + .02, 1));
          },
          child: CustomPaint(size: Size(w, 60), painter: _CutPainter(widget.levels, widget.from, widget.to, t.accent, t.rest, t.on)),
        ),
        Positioned.fill(child: Row(children: [end(true, widget.from), end(false, widget.to)])),
      ]);
    });
  }
}

class _CutPainter extends CustomPainter {
  _CutPainter(this.levels, this.from, this.to, this.accent, this.rest, this.on);
  final List<int>? levels;
  final double from, to;
  final Color accent, rest, on;
  @override
  void paint(Canvas canvas, Size size) {
    const n = 58;
    final w = size.width / n;
    for (var i = 0; i < n; i++) {
      final l = levels == null || levels!.isEmpty ? .3 : (levels![i * levels!.length ~/ n] / 100).clamp(.08, 1.0);
      final inside = (i + .5) / n >= from && (i + .5) / n <= to;
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromCenter(center: Offset((i + .5) * w, size.height / 2), width: w * .6, height: size.height * l), Radius.circular(w * .3)), Paint()..color = inside ? accent : rest);
    }
    for (final x in [from * size.width, to * size.width]) {
      final c = Offset(x.clamp(3, size.width - 3), size.height / 2);
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromCenter(center: c, width: 5, height: size.height + 8), const Radius.circular(3)), Paint()..color = on);
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromCenter(center: c, width: 20, height: 28), const Radius.circular(10)), Paint()..color = on);
    }
  }

  @override
  bool shouldRepaint(_CutPainter old) => old.from != from || old.to != to || old.accent != accent;
}

Future<void> tellAdded(Map got, int of) async {
  final n = (got['added'] as num).toInt(), why = got['why'];
  if (n == 0) return App.it.say(why == null ? 'It is under way already' : '$why');
  App.it.say(n == 1 ? 'Downloading' : 'Downloading ${plural(n, 'song')}', 'Show', () => App.it.open(const DownloadsScreen()));
}

/// Many songs, as it was chosen last.
Future<void> saveMany(BuildContext context, List<Track> songs) async {
  final list = songs.where((s) => !s.local).toList();
  if (list.isEmpty) return App.it.say('They are on this phone already');
  if (list.length == 1) return saveSheet(context, list.first);
  if (list.length > 60 && !await sure(context, 'Download ${plural(list.length, 'song')}?', 'They are saved as you chose last.', 'Download', danger: false)) return;
  final got = await App.it.act('download', {'tracks': list});
  if (got != null) await tellAdded(got as Map, list.length);
}

class DownloadsScreen extends StatefulWidget {
  const DownloadsScreen({super.key});
  @override
  State<DownloadsScreen> createState() => _DownloadsState();
}

class _DownloadsState extends State<DownloadsScreen> {
  Map? all;

  /// Why the list could not be read, rather than waiting on it for good.
  String unread = '';
  String show = 'All';
  Beat? again;

  @override
  void initState() {
    super.initState();
    read();
    again = Beat(const Duration(milliseconds: 500), () => App.it.playing.underWay.$1 > 0 ? read() : null);
    App.it.addListener(read);
  }

  @override
  void dispose() {
    again?.end();
    App.it.removeListener(read);
    super.dispose();
  }

  Future<void> read() async {
    try {
      final got = await App.it.ask('downloads');
      if (!mounted) return;
      setState(() {
        all = got as Map;
        unread = '';
      });
    } catch (e) {
      if (mounted && all == null) setState(() => unread = '$e');
    }
  }

  Future<void> turn(String to, [int? id]) async {
    await App.it.act('download_turn', {'to': to, 'id': id});
    await read();
  }

  Future<void> menu(Map i) {
    final s = (i['track'] as Map).cast<String, dynamic>(), id = (i['id'] as num).toInt(), stage = i['stage'];
    final files = (i['files'] as List? ?? const []).map((f) => '$f').toList();
    return sheet<void>(context, title: s.title, (c) => acts([
          if (files.isNotEmpty) Act('play', 'Play', () => playFile(i)),
          if (stage == 'running' || stage == 'waiting') Act('pause', 'Pause', () => turn('pause', id)),
          if (stage == 'paused') Act('play', 'Go on', () => turn('go', id)),
          if (stage == 'failed') Act('reset', 'Try again', () => turn('again', id)),
          if (files.isNotEmpty) Act('share', 'Share the file', () => App.it.here('share_file', files.first)),
          Act('trash', stage == 'done' ? 'Remove from this list' : 'Cancel', () => turn('remove', id), danger: stage != 'done'),
        ]));
  }

  /// What was made, or the song it was made of.
  Future<void> playFile(Map i) async {
    final name = (i['track'] as Map).cast<String, dynamic>();
    final files = (i['files'] as List? ?? const []).map((f) => '$f').toSet();
    final mine = tracksOf(await App.it.act('songs_of', {'kind': 'local'}));
    final own = mine.where((t) => files.contains('${t['location']}')).toList();
    await App.it.play(own.isEmpty ? [name] : own);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final items = mapsOf(all?['items']);
    bool under(Map i) => const ['running', 'waiting', 'paused'].contains(i['stage']);
    final going = items.where(under).toList(), failed = items.where((i) => i['stage'] == 'failed').toList(), done = items.where((i) => i['stage'] == 'done').toList();
    final (n, share) = App.it.playing.underWay;
    final paused = going.isNotEmpty && going.every((i) => i['stage'] == 'paused');
    double left = 0;
    for (final i in going) {
      left += (i['left'] as num? ?? 0).toDouble();
    }
    Widget row(Map i) {
      final s = (i['track'] as Map).cast<String, dynamic>(), id = (i['id'] as num).toInt(), stage = i['stage'], d = (i['done'] as num).toDouble();
      final note = switch (stage) {
        'running' => ['${(d * 100).round()}%', if (i['left'] != null) '${(i['left'] as num).round()} seconds left' else '${i['doing']}', if (i['sound'] == true) 'with my sound'].join(', '),
        'waiting' => all?['held'] == true ? 'Waits for Wi-Fi' : 'Waiting',
        'paused' => 'Paused',
        'failed' => '${i['error']}',
        _ => ['${i['format']}', '${i['size']}'].where((x) => x.isNotEmpty).join(', '),
      };
      final spot = Spot(), goes = stage == 'done' && s.credits.isNotEmpty;
      return Press(
        key: ValueKey(id),
        small: .985,
        onTap: () => stage == 'done' ? playFile(i) : menu(i),
        onHold: () => menu(i),
        also: goes ? goTo(s) : const {},
        child: Reach(spot: spot, child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 4, 8),
          child: Row(spacing: 13, children: [
            stage == 'done' || stage == 'failed' ? Opacity(opacity: stage == 'failed' ? .5 : 1, child: Cover(s.art, size: 52)) : Ring(d, size: 54, width: 3.5, child: Cover(s.art, size: 42, round: true)),
            Expanded(
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 1, children: [
                Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1),
                if (goes) ByLine(s, spot: spot, facts: note) else Text(note, maxLines: stage == 'failed' ? 2 : 1, overflow: TextOverflow.ellipsis, style: t.t2.merge(t.digits).copyWith(color: stage == 'failed' ? t.danger : t.muted)),
              ]),
            ),
            switch (stage) {
              'running' || 'waiting' => Tap('pause', 'Pause', () => turn('pause', id), size: 20, color: t.muted),
              'paused' => Tap('play', 'Go on', () => turn('go', id), size: 20, color: t.muted),
              'failed' => Padding(padding: const EdgeInsets.only(right: 10), child: Choice('Again', icon: 'reset', onTap: () => turn('again', id))),
              _ => Tap('more', 'More', () => menu(i), size: 20, color: t.muted),
            },
          ]),
        )),
      );
    }

    final days = <String, List<Map>>{};
    final now = DateTime.now();
    for (final i in done) {
      final at = DateTime.fromMillisecondsSinceEpoch((i['at'] as num).toInt() * 1000);
      final d = DateTime(now.year, now.month, now.day).difference(DateTime(at.year, at.month, at.day)).inDays;
      (days[d <= 0 ? 'Today' : d == 1 ? 'Yesterday' : d < 7 ? 'This week' : 'Earlier'] ??= []).add(i);
    }
    return Sheet(
      slivers: [
        one(Head('', actions: [
          Tap('more', 'More', () => sheet<void>(context, title: 'Downloads', (c) => acts([
                if (going.isNotEmpty) Act(paused ? 'play' : 'pause', paused ? 'Go on with all' : 'Pause all', () => turn(paused ? 'go' : 'pause')),
                if (failed.isNotEmpty) Act('reset', 'Try the failed ones again', () => turn('again')),
                if (done.isNotEmpty) Act('trash', 'Empty the list of finished ones', () async {
                  // It cannot be had back, so it is asked first.
                  if (await sure(context, 'Empty the list?', '${plural(done.length, 'finished download')} ${done.length == 1 ? 'goes' : 'go'} from this list. The songs stay on this phone.', 'Empty')) await turn('forget');
                }),
              ]))),
        ])),
        one(Padding(padding: const EdgeInsets.fromLTRB(18, 0, 18, 12), child: Text('Downloads', style: t.h1))),
        if (all == null && unread.isNotEmpty)
          one(Failed(unread, read))
        else if (all == null)
          one(const Waiting())
        else if (items.isEmpty)
          one(Nothing('Nothing here yet', 'The arrow beside the heart keeps the song that plays, with your sound.', icon: 'download', action: 'Find a song', onTap: () => Navigator.of(context).push(page(const SearchScreen(opened: true)))))
        else ...[
          if (going.isNotEmpty)
            one(Container(
              margin: const EdgeInsets.symmetric(horizontal: 16),
              padding: const EdgeInsets.all(18),
              decoration: BoxDecoration(color: t.box, borderRadius: t.r(30)),
              child: Row(spacing: 18, children: [
                Ring(n > 0 ? share : 0, size: 88, width: 9, child: Text('${((n > 0 ? share : 0) * 100).round()}%', textScaler: TextScaler.noScaling, style: t.big(22).merge(t.digits).copyWith(color: t.onBox))),
                Expanded(
                  child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 2, children: [
                    Text('${going.length} under way', style: t.h2.copyWith(fontSize: 22, color: t.onBox)),
                    Text(all!['held'] == true ? 'They wait for Wi-Fi' : paused ? 'Paused' : left > 1 ? 'About ${left < 90 ? '${left.round()} seconds' : long(left)} left' : 'Getting ready', style: t.t2.copyWith(color: t.onBox)),
                    Text('${plural((all!['done'] as num).toInt(), 'song')} here, ${all!['size']}', style: t.t2.copyWith(color: t.onBox)),
                  ]),
                ),
                Go(paused ? 'play-solid' : 'pause', paused ? 'Go on with all' : 'Pause all', () => turn(paused ? 'go' : 'pause'), box: 52, size: 22, shadow: false),
              ]),
            ))
          else
            one(Padding(padding: const EdgeInsets.symmetric(horizontal: 18), child: Text('${plural((all!['done'] as num).toInt(), 'song')}, ${all!['size']}, in Music, Rillune', style: t.t2))),
          one(Padding(padding: const EdgeInsets.only(top: 12, bottom: 6), child: choices(['All', if (going.isNotEmpty) 'Under way', if (done.isNotEmpty) 'Finished', if (failed.isNotEmpty) 'Failed'], show, (v) => setState(() => show = v)))),
          if (show == 'All' || show == 'Under way') SliverList.list(children: [for (final i in going.reversed) row(i)]),
          if (show == 'All' || show == 'Failed') SliverList.list(children: [for (final i in failed) row(i)]),
          if (show == 'All' || show == 'Finished')
            for (final e in days.entries) ...[one(Padding(padding: const EdgeInsets.fromLTRB(16, 14, 16, 2), child: Text(e.key, style: t.h2.copyWith(fontSize: 18)))), SliverList.builder(itemCount: e.value.length, itemBuilder: (_, k) => row(e.value[k]))],
        ],
      ],
    );
  }
}
