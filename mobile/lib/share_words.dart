/// A few lines of a song as a picture to hand on: its cover, its title and artist, the lines
/// and Rillune's name, and nothing of the listener. The core says where everything stands
/// (rillune_core::words); it is drawn here, and what is seen is what is shared.
library;

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import 'app_state.dart';
import 'lyrics.dart';
import 'parts.dart';
import 'tone.dart';

/// How many lines go on one picture.
const most = 5;

/// Where a picture lies while it is handed on. Android lends out this folder alone.
Future<Directory> Function() sharing = () async => Directory('${(await getTemporaryDirectory()).path}/share');

/// The lines a picture begins with: from the one that is sung, or the one that was held, four
/// that have words.
List<int> firstLines(Words w, int from, [int many = 4]) {
  final all = [for (final (i, l) in w.lines.indexed) if (l.$2.isNotEmpty) i];
  final after = all.where((i) => i >= from).take(many).toList();
  // Near the end there are fewer after it.
  return after.length == many || all.length <= after.length ? after : all.sublist(math.max(0, all.length - many));
}

void openShareWords(BuildContext context, Track track, Words words, int from, {int many = 4}) =>
    Navigator.of(context, rootNavigator: true).push(page(ShareWords(track, words, firstLines(words, from, many))));

class ShareWords extends StatefulWidget {
  const ShareWords(this.track, this.words, this.chosen, {super.key});
  final Track track;
  final Words words;
  final List<int> chosen;
  @override
  State<ShareWords> createState() => _ShareWordsState();
}

class _ShareWordsState extends State<ShareWords> {
  late List<int> chosen = widget.chosen;
  String shape = 'story', says = '', error = '', doing = '';
  WordsBoard? board;
  ui.Image? cover;
  int turn = 0;
  Tone? tone;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final t = context.tone;
    if (tone?.accent == t.accent && tone?.light == t.light) return;
    tone = t;
    lay();
  }

  @override
  void dispose() {
    turn++;
    cover?.dispose();
    super.dispose();
  }

  Future<void> lay() async {
    final mine = ++turn, t = tone!;
    if (error.isNotEmpty) setState(() => error = '');
    try {
      final got = await App.it.ask('words_card', {'track': widget.track, 'places': chosen, 'shape': shape, 'light': t.light, 'accent': '#${(t.accent.toARGB32() & 0xffffff).toRadixString(16).padLeft(6, '0')}'}) as Map;
      final next = WordsBoard((got['board'] as Map).cast<String, dynamic>());
      cover ??= await _picture(next.area('cover').width.round());
      if (!mounted || mine != turn) return;
      setState(() {
        board = next;
        says = '${got['says']}';
      });
    } catch (e) {
      if (mounted && mine == turn) setState(() => error = '$e');
    }
  }

  /// The cover at the size it has on the picture. TIDAL's stays with TIDAL: the moon stands
  /// there instead, as for a song without one.
  Future<ui.Image?> _picture(int px) async {
    var url = widget.track.art;
    if (widget.track['source'] == 'TIDAL') return null;
    if (url.startsWith('subsonic:')) url = await App.it.cover(url) ?? '';
    final from = coverOf(url, px);
    if (from == null) return null;
    final done = Completer<ui.Image?>();
    final stream = from.resolve(ImageConfiguration.empty);
    final listener = ImageStreamListener((info, _) {
      done.isCompleted ? null : done.complete(info.image.clone());
      info.dispose();
    }, onError: (_, _) => done.isCompleted ? null : done.complete(null));
    stream.addListener(listener);
    final got = await done.future.timeout(const Duration(seconds: 8), onTimeout: () => null);
    stream.removeListener(listener);
    if (!mounted) got?.dispose();
    return mounted ? got : null;
  }

  Future<void> choose() async {
    final now = await sheet<List<int>>(context, title: 'Choose the lines', height: .8, (_) => _Lines(widget.words, chosen));
    if (now == null || !mounted || now.isEmpty) return;
    chosen = now;
    await lay();
  }

  Future<Uint8List> _png() async {
    final b = board!, recorder = ui.PictureRecorder();
    b.draw(Canvas(recorder), cover);
    final picture = recorder.endRecording();
    final image = await picture.toImage(b.width.round(), b.height.round());
    picture.dispose();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    image.dispose();
    return png!.buffer.asUint8List();
  }

  String get name => '${board!.of['artist_text']} - ${board!.of['title_text']}'.replaceAll(RegExp(r'[<>:"/\\|?*\x00-\x1f]'), '_').replaceAll(RegExp(r'^[ .]+|[ .]+$'), '');
  String _file([int n = 1]) => '${String.fromCharCodes((name.isEmpty ? 'Rillune' : name).runes.take(80))}${n > 1 ? ' ($n)' : ''}.png';

  /// Above the buttons, which are often pressed one after the other.
  void tell(String text) => App.it.say(text, null, null, !mounted || lying(context) ? null : 96);

  Future<void> _do(String what, Future<void> Function() job) async {
    if (doing.isNotEmpty || board == null) return;
    setState(() => doing = what);
    try {
      await job();
    } catch (_) {
      tell(what == 'save' ? 'The picture could not be saved.' : 'The picture could not be shared.');
    }
    if (mounted) setState(() => doing = '');
  }

  Future<void> share() => _do('share', () async {
        final folder = await sharing();
        // Only the one that is handed on now is kept.
        if (await folder.exists()) await folder.delete(recursive: true);
        await folder.create(recursive: true);
        final file = File('${folder.path}/${_file()}');
        await file.writeAsBytes(await _png());
        if (await App.it.here('share_file', file.path) != true) tell('The picture could not be shared.');
      });

  Future<void> save() => _do('save', () async {
        final png = await _png(), at = App.it.pictures;
        Future<File> write() async {
          final folder = Directory(at);
          await folder.create(recursive: true);
          var n = 1;
          while (await File('$at/${_file(n)}').exists()) {
            n++;
          }
          final file = File('$at/${_file(n)}');
          try {
            return await file.writeAsBytes(png);
          } catch (_) {
            // Half a picture is none: on a full phone it stood among the others.
            if (await file.exists()) await file.delete();
            rethrow;
          }
        }

        File file;
        try {
          file = await write();
        } catch (_) {
          // Before Android 11 the phone has to be asked first.
          await App.it.here('store');
          file = await write();
        }
        await App.it.here('scan', [file.path]);
        tell(Platform.isIOS ? 'Saved. Files has it, under Rillune, Pictures.' : 'Saved with your pictures, under Rillune.');
      });

  @override
  Widget build(BuildContext context) {
    final t = context.tone, side = lying(context), b = board;
    final preview = error.isNotEmpty
        ? Center(child: SingleChildScrollView(child: Failed(error, lay)))
        : b == null
            ? const Waiting()
            : Center(
                child: AspectRatio(
                  aspectRatio: b.width / b.height,
                  child: LayoutBuilder(
                    builder: (_, box) => Semantics(
                      image: true,
                      button: true,
                      label: 'The picture. ${b.of['title_text']}, ${b.of['artist_text']}. ${b.lines.map((l) => l['text']).join('. ')}',
                      hint: 'Choose other lines',
                      excludeSemantics: true,
                      onTap: choose,
                      child: GestureDetector(
                        onTap: choose,
                        child: DecoratedBox(
                          decoration: BoxDecoration(borderRadius: t.r(28), boxShadow: t.shadow(.5)),
                          child: ClipRRect(borderRadius: t.r(28), child: RepaintBoundary(child: CustomPaint(size: Size.infinite, painter: _BoardPainter(b, cover)))),
                        ),
                      ),
                    ),
                  ),
                ),
              );
    final shapes = FittedBox(fit: BoxFit.scaleDown, child: Row(mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, spacing: 22, children: [
      for (final (key, label, w, h) in const [('square', 'Square', 26.0, 26.0), ('story', 'Story', 19.0, 32.0), ('wide', 'Wide', 34.0, 20.0)])
        Press(
          label: label,
          on: shape == key,
          pick: true,
          onTap: () {
            if (shape == key) return;
            setState(() => shape = key);
            lay();
          },
          child: Column(spacing: 9, children: [
            AnimatedContainer(
              duration: t.quick,
              width: 64,
              height: 64,
              alignment: Alignment.center,
              decoration: BoxDecoration(color: shape == key ? t.box : t.tile, borderRadius: t.r(18)),
              child: Container(width: w, height: h, decoration: BoxDecoration(color: shape == key ? t.accent : t.muted, borderRadius: BorderRadius.circular(5))),
            ),
            Text(label, style: t.t2.copyWith(color: shape == key ? t.text : t.muted, fontWeight: shape == key ? FontWeight.w700 : null)),
          ]),
        ),
    ]));
    final note = Press(
      onTap: choose,
      label: '$says. Choose the lines',
      child: Container(
        constraints: const BoxConstraints(minHeight: 48),
        padding: const EdgeInsets.symmetric(horizontal: 14),
        alignment: Alignment.center,
        child: Row(mainAxisSize: MainAxisSize.min, spacing: 6, children: [
          Flexible(child: Text(says, textAlign: TextAlign.center, style: t.body.copyWith(color: t.muted))),
          if (says.isNotEmpty) Glyph('chevron-down', size: 16, color: t.muted),
        ]),
      ),
    );
    final ready = b != null && error.isEmpty && doing.isEmpty;
    final buttons = Row(spacing: 10, children: [Expanded(child: Big('Save picture', ready ? save : null)), Expanded(child: Big('Share', ready ? share : null, icon: 'share', on: true))]);
    final head = SizedBox(
      height: 52,
      child: Row(children: [
        const SizedBox(width: 12),
        Tap('close', 'Close', () => Navigator.maybePop(context), size: 24),
        Expanded(child: Semantics(header: true, child: FittedBox(fit: BoxFit.scaleDown, child: Text('Share these words', style: t.t1.copyWith(fontSize: 17))))),
        const SizedBox(width: 60),
      ]),
    );
    return Material(
      color: t.page,
      child: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: BoxConstraints(maxWidth: side ? 900 : 560),
            child: side
                ? Column(children: [
                    head,
                    Expanded(
                      child: Padding(
                        padding: const EdgeInsets.fromLTRB(24, 4, 24, 12),
                        child: Row(spacing: 28, children: [
                          Expanded(child: preview),
                          Expanded(child: Column(children: [Expanded(child: Center(child: SingleChildScrollView(child: Column(children: [shapes, note])))), buttons])),
                        ]),
                      ),
                    ),
                  ])
                : Column(children: [
                    head,
                    if (low(context))
                      // In half a screen the picture keeps a size at which it can be read.
                      Expanded(child: SingleChildScrollView(child: Column(children: [Container(height: 230, padding: const EdgeInsets.fromLTRB(28, 4, 28, 14), child: preview), shapes, note])))
                    else ...[
                      Expanded(child: Padding(padding: EdgeInsets.fromLTRB(40, MediaQuery.sizeOf(context).height < 700 ? 8 : 26, 40, MediaQuery.sizeOf(context).height < 700 ? 14 : 30), child: preview)),
                      shapes,
                      const SizedBox(height: 8),
                      note,
                    ],
                    Padding(padding: EdgeInsets.fromLTRB(28, MediaQuery.sizeOf(context).height < 700 ? 6 : 26, 28, MediaQuery.sizeOf(context).height < 700 ? 14 : 34), child: buttons),
                  ]),
          ),
        ),
      ),
    );
  }
}

/// All the words, those of the picture marked.
class _Lines extends StatefulWidget {
  const _Lines(this.words, this.chosen);
  final Words words;
  final List<int> chosen;
  @override
  State<_Lines> createState() => _LinesState();
}

class _LinesState extends State<_Lines> {
  late final now = {...widget.chosen};
  final first = GlobalKey();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final c = first.currentContext;
      if (c != null) Scrollable.ensureVisible(c, alignment: .25);
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, lines = widget.words.lines, top = now.isEmpty ? -1 : now.reduce(math.min);
    return Column(children: [
      Expanded(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(10, 0, 10, 10),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            for (final (i, l) in lines.indexed)
              if (l.$2.isNotEmpty)
                Press(
                  key: i == (widget.chosen.isEmpty ? top : widget.chosen.first) ? first : null,
                  small: .99,
                  on: now.contains(i),
                  onTap: () {
                    if (!now.contains(i) && now.length >= most) return App.it.say('Five lines at most.');
                    setState(() => now.contains(i) ? now.remove(i) : now.add(i));
                  },
                  child: Container(
                    constraints: const BoxConstraints(minHeight: 48),
                    margin: const EdgeInsets.symmetric(vertical: 1),
                    padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                    decoration: BoxDecoration(color: now.contains(i) ? t.box : null, borderRadius: t.r(16)),
                    child: Row(spacing: 10, children: [
                      Expanded(child: Text(l.$2, style: t.h3.copyWith(color: now.contains(i) ? t.onBox : t.muted))),
                      if (now.contains(i)) Glyph('check', size: 18, color: t.onBox),
                    ]),
                  ),
                ),
          ]),
        ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(18, 8, 18, 16),
        child: Big(now.isEmpty ? 'Choose a line first' : now.length == 1 ? 'Use this line' : 'Use these ${now.length} lines', now.isEmpty ? null : () => Navigator.pop(context, now.toList()..sort()), on: true),
      ),
    ]);
  }
}

// ----------------------------------------------------------------------- the picture

/// What rillune_core::words laid out, and the drawing of it, in the pixels of the picture.
class WordsBoard {
  WordsBoard(this.of);
  final Map<String, dynamic> of;
  double _n(String key) => (of[key] as num).toDouble();
  double get width => _n('width');
  double get height => _n('height');
  bool get rtl => of['rtl'] == true;
  List<Map> get lines => mapsOf(of['lines']);
  Rect area(String key) {
    final a = of[key] as Map;
    double n(String k) => (a[k] as num).toDouble();
    return Rect.fromLTWH(n('x'), n('y'), n('width'), n('height'));
  }

  Color colour(String key) => Color(0xff000000 | (of[key] as num).toInt());

  static TextPainter _row(String text, double size, FontWeight weight, Color color, double width, {int? rows = 1, double? high, bool rtl = false, bool right = false}) => TextPainter(
        text: TextSpan(text: text, style: TextStyle(fontFamily: 'Inter', fontSize: size, fontWeight: weight, color: color, letterSpacing: weight == FontWeight.w700 ? -.015 * size : 0, height: high)),
        strutStyle: high == null ? null : StrutStyle(fontFamily: 'Inter', fontSize: size, height: high, forceStrutHeight: true),
        textDirection: rtl ? TextDirection.rtl : TextDirection.ltr,
        textAlign: right ? TextAlign.right : TextAlign.left,
        maxLines: rows,
        ellipsis: rows == null ? null : '…',
      )..layout(minWidth: width, maxWidth: width);

  /// The words as they stand: each line on one row if they need not get much smaller for it,
  /// else broken between words, else within them, and cut only where nothing else is left.
  late final (double, List<TextPainter>) set = () {
    final at = area('words'), sizes = of['words_size'] as List, row = _n('row');
    final least = (sizes[0] as num).toDouble(), most = (sizes[1] as num).toDouble();
    TextPainter line(Map l, double size, {int? rows, String more = ''}) => _row('${l['text']}$more', size, FontWeight.w700, colour(l['accent'] == true ? 'accent' : 'text'), at.width, rows: rows, high: row, rtl: l['rtl'] == true, right: rtl);
    for (final (whole, apart, least) in [(true, false, most * .6), (false, false, least), (false, true, least)]) {
      for (var size = most; size >= least; size -= 2) {
        final all = [for (final l in lines) line(l, size)];
        final fits = all.fold(0.0, (h, p) => h + p.height) <= at.height + .5 && all.every((p) => whole ? p.computeLineMetrics().length <= 1 : apart || p.minIntrinsicWidth <= at.width);
        if (fits) return (size, all);
        for (final p in all) {
          p.dispose();
        }
      }
    }
    final out = <TextPainter>[];
    var left = (at.height / (least * row)).floor();
    for (final (i, l) in lines.indexed) {
      if (left <= 0) break;
      final whole = line(l, least), rows = whole.computeLineMetrics().length;
      whole.dispose();
      final last = rows >= left && i + 1 < lines.length;
      out.add(line(l, least, rows: left, more: last ? ' …' : ''));
      left -= rows;
    }
    return (least, out);
  }();

  /// A moon as Rillune's mark has it, on its square of 24.
  static Path moon(Rect at) {
    final u = at.width / 24, c = at.topLeft;
    return Path.combine(PathOperation.difference, Path()..addOval(Rect.fromCircle(center: c + Offset(12 * u, 12 * u), radius: 10.2 * u)), Path()..addOval(Rect.fromCircle(center: c + Offset(17 * u, 7.6 * u), radius: 7.7 * u)));
  }

  void draw(Canvas canvas, ui.Image? cover) {
    canvas.drawRect(Rect.fromLTWH(0, 0, width, height), Paint()..color = colour('ground'));
    final at = area('cover'), round = RRect.fromRectAndRadius(at, Radius.circular(_n('cover_round')));
    if (cover == null) {
      canvas.drawRRect(round, Paint()..color = Color.lerp(colour('ground'), colour('accent'), .22)!);
      canvas.drawPath(moon(at.deflate(at.width / 4)), Paint()..color = colour('accent'));
    } else {
      final side = math.min(cover.width, cover.height).toDouble();
      canvas.save();
      canvas.clipRRect(round);
      canvas.drawImageRect(cover, Rect.fromCenter(center: Offset(cover.width / 2, cover.height / 2), width: side, height: side), at, Paint()..filterQuality = FilterQuality.medium);
      canvas.restore();
    }
    void one(String key, String text, double size, FontWeight weight, Color color) {
      final a = area(key), p = _row(text, size, weight, color, a.width, rtl: rtl, right: rtl);
      p.paint(canvas, Offset(a.left, a.top + (a.height - p.height) / 2));
      p.dispose();
    }

    one('title', '${of['title_text']}', _n('title_size'), FontWeight.w700, colour('text'));
    one('artist', '${of['artist_text']}', _n('artist_size'), FontWeight.w400, colour('quiet'));
    final words = area('words'), all = set.$2, high = all.fold(0.0, (h, p) => h + p.height);
    var y = words.top + (of['middle'] == true ? math.max(0, (words.height - high) / 2) : 0);
    for (final p in all) {
      p.paint(canvas, Offset(words.left, y));
      y += p.height;
    }
    canvas.drawPath(moon(area('moon')), Paint()..color = colour('accent'));
    one('name', 'Rillune', _n('name_size'), FontWeight.w400, colour('quiet'));
  }
}

class _BoardPainter extends CustomPainter {
  _BoardPainter(this.board, this.cover);
  final WordsBoard board;
  final ui.Image? cover;
  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / board.width);
    board.draw(canvas, cover);
  }

  @override
  bool shouldRepaint(_BoardPainter old) => old.board != board || old.cover != cover;
}
