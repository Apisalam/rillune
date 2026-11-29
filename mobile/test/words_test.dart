import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/playing.dart';
import 'package:rillune/widgets.dart';

void main() {
  test('times, counts and qualities read as a listener expects', () {
    expect([clock(0), clock(65.9), clock(3661), clock(-2)], ['0:00', '1:05', '1:01:01', '0:00']);
    expect([plural(1, 'song'), plural(2, 'song')], ['1 song', '2 songs']);
    expect(<String, dynamic>{'codec': 'FLAC', 'bit_depth': 24, 'sample_rate': 96000}.quality, 'FLAC 24/96');
    expect(<String, dynamic>{'codec': 'FLAC', 'bit_depth': 16, 'sample_rate': 44100}.quality, 'FLAC 16/44.1');
    expect(<String, dynamic>{'codec': 'AAC', 'bitrate': 130}.quality, 'AAC 130');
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

  testWidgets('the mini player shows the song and hides when there is none', (tester) async {
    await tester.pumpWidget(MaterialApp(theme: theme(), home: const Scaffold(body: MiniPlayer())));
    expect(find.byType(IconButton), findsNothing);
    App.it.playing.take({
      'track': {'id': 'a', 'title': 'A song', 'artist': 'Somebody'},
      'duration': 100,
      'position': 5,
      'playing': false,
    });
    await tester.pump();
    expect(find.text('A song'), findsOneWidget);
    expect(find.byTooltip('Play'), findsOneWidget);
    App.it.playing.take({});
    await tester.pump();
    expect(find.text('A song'), findsNothing);
  });

  for (final (name, size) in [('a small phone', const Size(320, 568)), ('a phone held sideways', const Size(740, 360)), ('a tablet', const Size(1000, 700))]) {
    testWidgets('Now Playing fits $name', (tester) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      App.it.playing.take({
        'track': {'id': 'a', 'title': 'A song whose name goes on for longer than any screen', 'artist': 'Somebody', 'codec': 'AAC', 'bitrate': 130},
        'duration': 100,
        'position': 5,
        'playing': false,
      });
      await tester.pumpWidget(MaterialApp(theme: theme(), home: PlayingScreen(key: ValueKey(name))));
      await tester.pump(const Duration(seconds: 1));
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
      App.it.playing.take({});
    });
  }
}
