import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/core.dart';
import 'package:rillune/find.dart';
import 'package:rillune/home.dart';
import 'package:rillune/library.dart';
import 'package:rillune/lyrics.dart';
import 'package:rillune/main.dart';
import 'package:rillune/pages.dart';
import 'package:rillune/parts.dart';
import 'package:rillune/player.dart';
import 'package:rillune/saving.dart';
import 'package:rillune/settings.dart';
import 'package:rillune/sound.dart';
import 'package:rillune/stats.dart';
import 'package:rillune/tone.dart';

/// The look of the light window, as the core gives it with the soft peach accent.
const _light = <String, dynamic>{
  'light': true,
  'ground': '#efedef', 'page': '#f8f6f8', 'panel': '#ffffff', 'raised': '#ffffff', 'high': '#e4e1e5', 'text': '#1c1b1f', 'muted': '#5c5863', 'faint': '#6f6b76', 'line': '#dcd9de', 'danger': '#ba1a1a',
  'accent': '#d49c83', 'on_accent': '#2c1409', 'lit': '#8a4f36', 'box': '#f6e3da', 'on_box': '#5b3322', 'wash': '#f6ece8', 'wash_panel': '#fbf5f2', 'wash_foot': '#f8f6f8', 'bar': '#ffffff', 'bar_end': '#f8f6f8', 'brand': '#d49c83', 'brand_foot': '#8a4f36',
  'corner': 1, 'density': 1, 'text_size': 1,
};
final light = Tone(_light), still = Tone(const {..._light, 'still': true});

Track song(int i, [String source = 'YouTube Music']) => {'id': 's$i', 'title': 'An invented song, number $i', 'artist': 'Artist ${i % 5}', 'album': 'Record', 'source': source, 'duration': 200 + i};

/// The core's answers for a library with something in it.
dynamic filled(String what, Map<String, dynamic> more) => switch (what) {
      'front' => {
          'jump': [
            {'kind': 'playlist', 'key': '1', 'title': 'Evening', 'song': 's1', 'song_title': 'A song', 'artist': 'Artist 1', 'art': '', 'at': 2, 'of': 9, 'share': .3, 'seconds': 40, 'long': 200},
            for (var i = 0; i < 4; i++) {'kind': 'song', 'key': 's$i', 'title': 'Song $i', 'song': 's$i', 'song_title': 'Song $i', 'artist': 'Artist $i', 'art': '', 'share': .5, 'seconds': 90, 'long': 200},
          ],
          'artists': [for (var i = 0; i < 6; i++) {'name': 'Artist $i', 'count': i + 1, 'thumbnail': ''}],
          'out': [{'id': 'r', 'title': 'A new record', 'artist': 'Artist 1', 'thumbnail': '', 'opened': false}],
        },
      'mixes' => [for (var i = 0; i < 3; i++) {'key': 'm$i', 'title': 'Mix $i', 'why': 'From Artist $i', 'note': '', 'fresh': 2, 'tracks': [for (var k = 0; k < 4; k++) song(k)]}],
      'home' => [{'title': 'Charts', 'more': '', 'cards': [for (var i = 0; i < 5; i++) {'kind': 'Album', 'id': 'c$i', 'title': 'Card $i', 'subtitle': 'Somebody', 'thumbnail': '', 'track': null}]}],
      'playlists' => {'playlists': [for (var i = 0; i < 4; i++) {'id': i, 'name': 'Playlist $i', 'count': 9, 'thumbnail': ''}], 'liked': 12},
      'groups' => [for (var i = 0; i < 40; i++) {'name': '${more['kind']} $i', 'count': i + 1, 'thumbnail': ''}],
      'songs_of' || 'history' => [for (var i = 0; i < 30; i++) song(i, more['kind'] == 'local' ? 'Local' : 'YouTube Music')],
      'playlist_page' => {'id': 1, 'name': 'Evening', 'seconds': 900, 'picture': '', 'doubles': 0, 'tracks': [for (var i = 0; i < 12; i++) song(i)], 'undo': false},
      'downloads' => {
          'items': [
            {'id': 1, 'track': song(1), 'stage': 'done', 'done': 1, 'doing': '', 'left': null, 'files': ['/x.m4a'], 'size': '4 MB', 'error': '', 'at': 1700000000, 'format': 'AAC', 'sound': false},
            {'id': 2, 'track': song(2), 'stage': 'failed', 'done': 0, 'doing': '', 'left': null, 'files': [], 'size': '', 'error': 'It broke off.', 'at': 1700000000, 'format': 'AAC', 'sound': false},
          ],
          'size': '4 MB', 'done': 1, 'held': false, 'under_way': [0, 0],
        },
      'find' => {
          'best': {'track': song(1)}, 'tracks': [for (var i = 0; i < 9; i++) song(i)], 'cloud': [song(20, 'SoundCloud')], 'mine': [song(21, 'Local')], 'lists': [{'id': 1, 'name': 'Evening', 'count': 3}],
          'albums': [{'kind': 'Album', 'id': 'c', 'title': 'Card', 'subtitle': 'Somebody', 'thumbnail': '', 'track': null}], 'artists': [], 'playlists': [],
        },
      'stats' => {'plays': 40, 'seconds': 9000, 'songs': [for (var i = 0; i < 8; i++) {'track': song(i), 'plays': 9 - i}], 'artists': [for (var i = 0; i < 5; i++) {'name': 'Artist $i', 'plays': 9 - i, 'thumbnail': ''}], 'song_count': 8, 'artist_count': 5, 'hours': [for (var i = 0; i < 24; i++) i], 'streak': 3},
      'queue' => [for (var i = 0; i < 20; i++) song(i)],
      'playlist_ideas' => [song(30), song(31)],
      'lyrics' => {'lines': [for (var i = 0; i < 40; i++) [i * 4.0 + 1, 'Line $i of the words']], 'words': [], 'synchronized': true, 'instrumental': false, 'credit': 'Somebody', 'offset': 0},
      'outline' => [for (var i = 0; i < 96; i++) i],
      'storage' => [{'name': 'Songs', 'bytes': 1000, 'size': '1 KB'}],
      'accounts' => {'server': null, 'tidal': {'offered': false, 'in': false, 'ready': false, 'about': '', 'previews': true}, 'lastfm': {'user': null, 'note': '', 'link': '', 'ready': false}},
      'update_due' || 'following' => false,
      _ => null,
    };

/// The same with nothing in it yet.
dynamic empty(String what, Map<String, dynamic> more) => switch (what) {
      'front' => {'jump': [], 'artists': [], 'out': []},
      'playlists' => {'playlists': [], 'liked': 0},
      'playlist_page' => {'id': 1, 'name': 'Evening', 'seconds': 0, 'picture': '', 'doubles': 0, 'tracks': [], 'undo': false},
      'downloads' => {'items': [], 'size': '0 B', 'done': 0, 'held': false, 'under_way': [0, 0]},
      'find' => {'best': null, 'tracks': [], 'cloud': [], 'mine': [], 'lists': [], 'albums': [], 'artists': [], 'playlists': []},
      'stats' => {'plays': 0, 'seconds': 0, 'songs': [], 'artists': [], 'song_count': 0, 'artist_count': 0, 'hours': List.filled(24, 0), 'streak': 0},
      'lyrics' => {'lines': [], 'words': [], 'synchronized': false},
      'mixes' || 'home' || 'groups' || 'songs_of' || 'history' || 'queue' || 'playlist_ideas' || 'storage' => [],
      _ => filled(what, more),
    };

typedef Answers = dynamic Function(String, Map<String, dynamic>);
final asked = <String>[];

/// The core's place is taken, by one that answers, never answers, or always fails.
void core(Answers? answers, {String? fails}) {
  asked.clear();
  Core.it.instead = (what, more) {
    asked.add(what);
    if (fails != null) return Future.error(CoreError(fails));
    if (answers == null) return Completer<dynamic>().future;
    return Future.value(answers(what, more));
  };
}

const phoneSize = Size(390, 844);
Future<void> show(WidgetTester tester, Widget page, {Tone? tone, Size size = phoneSize, double text = 1}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  tester.platformDispatcher.textScaleFactorTestValue = text;
  addTearDown(tester.view.reset);
  addTearDown(tester.platformDispatcher.clearAllTestValues);
  final t = tone ?? firstTone;
  await tester.pumpWidget(Look(
    tone: t,
    child: MaterialApp(
      theme: t.theme,
      builder: (context, child) => MediaQuery(data: MediaQuery.of(context).copyWith(textScaler: Sized(text)), child: child!),
      home: page,
    ),
  ));
  // What is asked answers in turns, and what comes in has come in.
  for (var i = 0; i < 12; i++) {
    await tester.pump(const Duration(milliseconds: 120));
  }
}

Future<void> away(WidgetTester tester) async {
  await tester.pumpWidget(const SizedBox());
  App.it.playing.take({});
  await tester.pump(const Duration(seconds: 90));
}

Map<String, dynamic> on([Map<String, dynamic> more = const {}]) => {'track': song(1), 'duration': 200, 'position': 5, 'playing': false, 'index': 1, 'length': 20, ...more};

final pages = <(String, Widget Function())>[
  ('Home', HomeScreen.new),
  ('Search', () => const SearchScreen()),
  ('the library', () => const LibraryScreen()),
  ('the songs of the phone', () => const LibraryScreen(tab: 'On this phone', opened: true)),
  ('a playlist', () => Place.playlist(1, 'Evening')),
  ('the liked songs', Place.liked),
  ('downloads', () => const DownloadsScreen()),
  ('stats', () => const StatsScreen()),
  ('the player', () => const PlayerScreen()),
  ('the words', () => const LyricsScreen()),
  ('sleep', () => const SleepScreen()),
  ('settings', () => const SettingsScreen()),
  ('the look', () => const LookScreen()),
  ('the dock', () => Align(alignment: Alignment.bottomCenter, child: Dock(tab: 0, onTab: (_) {}))),
];

void main() {
  // Measured in the letters the app is written in, and not in the test's own wide ones.
  setUpAll(() async {
    final inter = FontLoader('Inter');
    for (final w in const ['Regular', 'Medium', 'SemiBold', 'Bold']) {
      inter.addFont(rootBundle.load('fonts/Inter-$w.ttf'));
    }
    await inter.load();
  });
  tearDown(() {
    Core.it.instead = null;
    App.it.settings = {};
    App.it.phone = {};
  });

  for (final (name, page) in pages) {
    for (final (where, size, text) in const [('a phone', phoneSize, 1.0), ('a small phone with the largest text', Size(320, 568), 1.7), ('a phone held sideways', Size(740, 360), 1.0), ('a tablet', Size(1180, 820), 1.0)]) {
      testWidgets('$name, with something in it, fits $where', (tester) async {
        core(filled);
        App.it.playing.take(on());
        await show(tester, page(), size: size, text: text);
        expect(tester.takeException(), isNull);
        await away(tester);
      });
    }
    for (final (how, answers, fails) in <(String, Answers?, String?)>[('while it waits', null, null), ('with nothing in it', empty, null), ('when it cannot be read', null, 'The line went dead.')]) {
      testWidgets('$name draws $how', (tester) async {
        core(answers, fails: fails);
        App.it.playing.take(on());
        await show(tester, page(), size: const Size(320, 568), text: 1.4);
        expect(tester.takeException(), isNull);
        await away(tester);
      });
    }
    for (final (look, tone) in [('dark', firstTone), ('light', light)]) {
      testWidgets('$name can be pressed and is named in the $look', (tester) async {
        final names = tester.ensureSemantics();
        core(filled);
        App.it.playing.take(on());
        // As long as the page is, so that nothing waits below the edge; what fills a screen has one.
        await show(tester, page(), tone: tone, size: const {'the player', 'the words', 'the dock'}.contains(name) ? phoneSize : const Size(390, 2600));
        await expectLater(tester, meetsGuideline(const MinimumTapTargetGuideline(size: Size(48, 48), link: 'https://support.google.com/accessibility/android/answer/7101858')));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        names.dispose();
        await away(tester);
      });
    }
  }

  testWidgets('what cannot be read is said, and asked again', (tester) async {
    for (final Widget Function() page in [HomeScreen.new, () => const LibraryScreen(), () => Place.playlist(1, 'Evening'), () => const DownloadsScreen(), () => const StatsScreen()]) {
      core(null, fails: 'The line went dead.');
      await show(tester, page());
      expect(find.textContaining('The line went dead.'), findsOneWidget, reason: '${page().runtimeType}');
      core(filled);
      await tester.tap(find.text('Try again'));
      for (var i = 0; i < 12; i++) {
        await tester.pump(const Duration(milliseconds: 120));
      }
      expect(find.textContaining('The line went dead.'), findsNothing, reason: '${page()}');
      await away(tester);
    }
  });

  testWidgets('the library reads the files of the phone when they are looked at, and its order not at every turn', (tester) async {
    core(filled);
    await show(tester, const LibraryScreen());
    expect(asked, isNot(contains('songs_of')));
    expect(asked.where((a) => a == 'front').length, 1);
    // The keyboard comes: the window is another size, and the library is the same.
    tester.view.viewInsets = const FakeViewPadding(bottom: 300);
    await tester.pump(const Duration(milliseconds: 100));
    tester.view.viewInsets = FakeViewPadding.zero;
    await tester.pump(const Duration(milliseconds: 100));
    expect(asked.where((a) => a == 'front').length, 1);
    await tester.ensureVisible(find.text('On this phone'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('On this phone'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 400));
    expect(asked.where((a) => a == 'songs_of').length, 1);
    expect(find.text('30 songs on this phone'), findsOneWidget);
    await away(tester);
  });

  test('time alone turns nothing', () {
    final p = Playing();
    var turns = 0, told = 0;
    p.turned.addListener(() => turns++);
    p.addListener(() => told++);
    void say(Map<String, dynamic> more, int turned, String why) {
      final before = turns;
      p.take({...on(), 'playing': true, 'version': told, ...more});
      expect(turns - before, turned, reason: why);
    }

    say({}, 1, 'a song has come on');
    say({'position': 5.3}, 0, 'time');
    say({'position': 5.1, 'under_way': [1, .5]}, 1, 'something new is said');
    say({'position': 5.2, 'under_way': [1, .7]}, 0, 'a download goes on');
    say({'position': 90, 'under_way': [1, .7]}, 1, 'a jump');
    say({'position': 90, 'under_way': [1, .7], 'playing': false}, 1, 'a pause');
    say({'position': 90.2, 'under_way': [1, .7], 'playing': false}, 1, 'a step while it rests');
    say({'position': 90.2, 'under_way': [1, .7], 'playing': false, 'sleep': '14:32 left', 'sleep_whole': 900}, 1, 'a timer is set');
    say({'position': 90.2, 'under_way': [1, .7], 'playing': false, 'sleep': '14:31 left', 'sleep_whole': 900}, 0, 'it counts');
    say({'position': 90.2, 'under_way': [1, .7], 'playing': false, 'sleep': 'End of song', 'sleep_whole': 900}, 1, 'it is another');
    expect(told, 10, reason: 'who draws the time hears all of it');
  });

  test('a song played faster gets on faster', () async {
    final p = Playing()..take({...on(), 'playing': true, 'speed': 2.0, 'position': 10});
    await Future<void>.delayed(const Duration(milliseconds: 500));
    expect(p.position, closeTo(11, .3));
    p.take({...on(), 'playing': false, 'speed': 2.0, 'position': 10});
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(p.position, 10);
  });

  testWidgets('what is asked again and again rests while nobody looks', (tester) async {
    var n = 0;
    final beat = Beat(const Duration(milliseconds: 100), () => n++);
    await tester.pump(const Duration(milliseconds: 350));
    expect(n, 3);
    for (final s in [AppLifecycleState.inactive, AppLifecycleState.hidden, AppLifecycleState.paused]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
    n = 0;
    await tester.pump(const Duration(seconds: 5));
    expect(n, 0);
    for (final s in [AppLifecycleState.hidden, AppLifecycleState.inactive, AppLifecycleState.resumed]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
    expect(n, 1, reason: 'asked at once when somebody looks again');
    beat.end();
    await tester.pump(const Duration(seconds: 1));
    expect(n, 1);
  });

  testWidgets('nothing moves by itself for those who asked for that', (tester) async {
    for (final state in [on({'loading': true}), on({'playing': false})]) {
      core(filled);
      App.it.playing.take(state);
      await show(tester, const PlayerScreen(), tone: still);
      expect(tester.binding.hasScheduledFrame, isFalse, reason: '$state');
      await away(tester);
    }
  });
}
