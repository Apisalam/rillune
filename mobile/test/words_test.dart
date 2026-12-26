import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/glyphs.dart';
import 'package:rillune/lyrics.dart';
import 'package:rillune/parts.dart';
import 'package:rillune/player.dart';
import 'package:rillune/settings.dart';
import 'package:rillune/songs.dart';
import 'package:rillune/sound.dart';
import 'package:rillune/tone.dart';

Widget app(Widget child) => Look(tone: firstTone, child: MaterialApp(theme: firstTone.theme, home: child));

const song = <String, dynamic>{'id': 'a', 'title': 'A song whose name goes on for longer than any screen', 'artist': 'Somebody', 'codec': 'AAC', 'bitrate': 130};

void main() {
  test('times, counts and qualities read as a listener expects', () {
    expect([clock(0), clock(65.9), clock(3661), clock(-2)], ['0:00', '1:05', '1:01:01', '0:00']);
    expect([plural(1, 'song'), plural(2, 'song')], ['1 song', '2 songs']);
    expect(<String, dynamic>{'codec': 'FLAC', 'bit_depth': 24, 'sample_rate': 96000}.quality, 'FLAC 24/96');
    expect(<String, dynamic>{'codec': 'FLAC', 'bit_depth': 16, 'sample_rate': 44100}.quality, 'FLAC 16/44.1');
    expect(<String, dynamic>{'codec': 'AAC', 'bitrate': 130}.quality, 'AAC 130 kbps');
    expect(<String, dynamic>{'codec': 'FLAC', 'bit_depth': 16, 'sample_rate': 44100, 'bitrate': 1411}.quality, 'FLAC 16/44.1 · 1411 kbps');
    expect(<String, dynamic>{'codec': 'OPUS', 'bitrate': 133000}.quality, 'OPUS 133 kbps');
    expect(<String, dynamic>{'source': 'TIDAL', 'quality': 'LOSSLESS HIRES_LOSSLESS'}.quality, 'HiRes');
    const preview = <String, dynamic>{'source': 'TIDAL', 'codec': 'FLAC', 'bit_depth': 16, 'sample_rate': 44100, 'bitrate': 939, 'quality': 'PREVIEW'};
    expect([preview.preview, preview.place, preview.quality], [true, 'TIDAL · 30-second preview', 'FLAC 16/44.1 · 939 kbps']);
    expect(<String, dynamic>{}.quality, '');
    expect(<String, dynamic>{'thumbnail': '', 'cover': '/a.jpg'}.art, '/a.jpg');
    expect(<String, dynamic>{'thumbnail': 'https://x/a', 'cover': '/a.jpg'}.art, 'https://x/a');
  });

  test('the clock runs on while a song plays and stands still while it does not', () async {
    final p = Playing()..take({'position': 10, 'duration': 10.02, 'playing': true});
    await Future<void>.delayed(const Duration(milliseconds: 60));
    expect(p.position, 10.02, reason: 'never past the end');
    p.take({'position': 4, 'duration': 10, 'playing': false});
    await Future<void>.delayed(const Duration(milliseconds: 30));
    expect(p.position, 4);
  });

  test('the words know the line and the word that is sung', () {
    final w = Words.of({
      'lines': [[1, 'one two'], [5, 'three']],
      'words': [[[1, 'one'], [3, 'two']], [[5, 'three']]],
      'synchronized': true,
      'offset': 0,
    });
    expect([w.at(0), w.at(1), w.at(4.9), w.at(9)], [-1, 0, 0, 1]);
    expect(w.sung(0, 2), (0, .5));
    expect(w.sung(0, 3.1).$1, 1);
    expect(w.moved(2).at(3), 1, reason: 'shifted words come earlier');
    expect(Words.of(const {'lines': []}).state, 'none');
  });

  test('every icon can be drawn', () {
    for (final g in glyphs.entries) {
      for (final part in g.value.$2) {
        final box = pathOf(part.$1).getBounds();
        expect(box.isFinite && box.longestSide > 0, true, reason: g.key);
        expect(box.left > -4 && box.top > -4 && box.right < g.value.$1 + 4 && box.bottom < g.value.$1 + 4, true, reason: '${g.key} $box');
      }
    }
  });

  testWidgets('what is moved reacts at once, and the sheet under it stands still', (tester) async {
    final scroll = ScrollController(), seen = <Offset>[];
    var ends = 0, twice = 0;
    await tester.pumpWidget(app(SingleChildScrollView(
      controller: scroll,
      child: Column(children: [
        Grab(down: seen.add, move: (o, _) => seen.add(o), end: (_) => ends++, twice: () => twice++, child: const SizedBox(width: 300, height: 300)),
        const SizedBox(height: 2000),
      ]),
    )));
    final g = await tester.startGesture(const Offset(400, 200));
    await tester.pump();
    expect(seen.length, 1, reason: 'touching is enough');
    await g.moveBy(const Offset(0, -4));
    await tester.pump();
    expect(seen.length, 2, reason: 'four points up and it follows');
    await g.moveBy(const Offset(0, -90));
    await g.up();
    await tester.pump();
    expect([scroll.offset, ends, twice], [0, 1, 0]);
    await tester.tapAt(const Offset(400, 100));
    await tester.tapAt(const Offset(400, 100));
    expect([ends, twice], [3, 1]);
  });

  testWidgets('the dock shows the song, and only the places when there is none', (tester) async {
    await tester.pumpWidget(app(Scaffold(bottomNavigationBar: Dock(tab: 0, onTab: (_) {}))));
    expect(find.bySemanticsLabel('Play'), findsNothing);
    App.it.playing.take({'track': {...song, 'title': 'A song'}, 'duration': 100, 'position': 5, 'playing': false});
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('A song'), findsOneWidget);
    App.it.playing.take({});
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('A song'), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 60));
  });

  testWidgets('what is pressed is 48 high at least, however small it is drawn', (tester) async {
    await tester.pumpWidget(app(Material(child: Center(child: Column(mainAxisSize: MainAxisSize.min, children: [Choice('Small', height: 30, onTap: () {}), Flip(true, () {}, label: 'On'), const SizedBox(width: 300, child: Segments(['One', 'Two'], 'One', print, height: 28))])))));
    expect(tester.getSize(find.byType(Choice)).height, greaterThanOrEqualTo(48));
    expect(tester.getSize(find.byType(Flip)).height, greaterThanOrEqualTo(48));
    expect(tester.getSize(find.byType(Segments)).height, greaterThanOrEqualTo(48));
  });

  const preview = <String, dynamic>{'id': 'tidal:1', 'title': 'A preview', 'artist': 'Somebody', 'source': 'TIDAL', 'codec': 'AAC', 'bitrate': 96, 'quality': 'PREVIEW', 'location': 'https://tidal.com/browse/track/1'};

  testWidgets('a TIDAL preview says so held either way, and is not saved', (tester) async {
    for (final size in const [Size(400, 800), Size(800, 380)]) {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      App.it.playing.take({'track': preview, 'duration': 30, 'position': 5, 'playing': false});
      await tester.pumpWidget(app(const PlayerScreen()));
      await tester.pump(const Duration(seconds: 1));
      expect(tester.takeException(), isNull);
      expect(find.text('TIDAL \u00b7 30-second preview'), findsOneWidget, reason: '$size');
      expect(find.bySemanticsLabel('Download'), findsNothing, reason: '$size');
      expect(find.bySemanticsLabel('More'), findsOneWidget, reason: '$size');
      await tester.pumpWidget(const SizedBox());
      App.it.playing.take({});
      await tester.pump(const Duration(seconds: 60));
    }
  });

  testWidgets('a TIDAL song opens in TIDAL, and is not downloaded', (tester) async {
    await tester.pumpWidget(app(Builder(builder: (context) => Center(child: TextButton(onPressed: () => songMenu(context, Map.of(preview)), child: const Text('menu'))))));
    await tester.tap(find.text('menu'));
    await tester.pumpAndSettle();
    expect(find.text('Open in TIDAL'), findsOneWidget);
    expect(find.text('Download'), findsNothing);
    expect(find.text('Add to a playlist'), findsOneWidget, reason: 'one song may stand in a playlist, as on the computer');
  });

  testWidgets('the TIDAL sign-in that waits fits a small phone with large text', (tester) async {
    tester.view.physicalSize = const Size(320, 568);
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = 1.6;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    await tester.pumpWidget(app(const Material(child: Align(alignment: Alignment.bottomCenter, child: TidalSignIn()))));
    await tester.pump(const Duration(seconds: 2));
    expect(tester.takeException(), isNull);
    expect(find.text('Finish signing in'), findsOneWidget);
    expect(find.text('Start again'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
  });

  for (final (name, size, text) in [('a small phone', const Size(320, 568), 1.0), ('a small phone with large text', const Size(360, 640), 1.4), ('a phone held sideways', const Size(740, 360), 1.0), ('a tablet', const Size(1000, 700), 1.0)]) {
    for (final (what, page) in [('the player', const PlayerScreen()), ('the words', const LyricsScreen()), ('sleep', const SleepScreen()), ('settings', const SettingsScreen()), ('a page of settings', const StorageScreen()), ('nothing', const Material(child: Nothing('Nothing here', 'And why that is so, in a sentence that is long.', icon: 'note')))]) {
      testWidgets('$what fits $name', (tester) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        tester.platformDispatcher.textScaleFactorTestValue = text;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearAllTestValues);
        App.it.playing.take({'track': song, 'duration': 100, 'position': 5, 'playing': false});
        await tester.pumpWidget(app(page));
        await tester.pump(const Duration(seconds: 1));
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox());
        App.it.playing.take({});
        await tester.pump(const Duration(seconds: 60));
      });
    }
  }
}
