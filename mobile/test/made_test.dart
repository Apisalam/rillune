import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/core.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/dj_mix.dart';
import 'package:rillune/home.dart';
import 'package:rillune/lyrics.dart';
import 'package:rillune/parts.dart' show Flip;
import 'package:rillune/player.dart';
import 'package:rillune/queue.dart';
import 'package:rillune/recap.dart';
import 'package:rillune/settings.dart' show PlayingSettings, SettingsScreen;
import 'package:rillune/share_words.dart';
import 'package:rillune/songs.dart';
import 'package:rillune/sound.dart';
import 'package:rillune/stats.dart';

import 'ease_test.dart' show listen, said, sideways, small, wait;
import 'pages_test.dart' show away, core, light, show, song, still;

/// As rillune_core::words::board lays a picture out.
Map<String, dynamic> boardOf(List<String> lines, String shape, {bool light = false, int accent = 0xa49fe0, String title = 'Hidden Lanterns', String artist = 'The Marble Station', bool rtl = false}) {
  int blend(int a, int b, double k) => [for (final s in [16, 8, 0]) (((a >> s & 255) * (1 - k) + (b >> s & 255) * k).round()) << s].fold(0, (x, y) => x | y);
  final (w, h) = switch (shape) { 'square' => (1080.0, 1080.0), 'wide' => (1600.0, 900.0), _ => (1080.0, 1920.0) };
  final story = shape == 'story', pad = story ? 96.0 : 80.0, edge = story ? 250.0 : pad;
  final ground = light ? blend(0xffffff, accent, .1) : blend(0x131316, accent, .12), text = light ? 0x1c1b20 : 0xecebf0;
  Map area(double x, double y, double wide, double high) => {'x': rtl ? w - x - wide : x, 'y': y, 'width': wide, 'height': high};
  return {
    'shape': shape, 'width': w, 'height': h, 'ground': ground, 'text': text, 'quiet': blend(text, ground, .28), 'accent': light ? blend(accent, 0, .4) : accent,
    'cover': area(pad, edge, 184, 184), 'cover_round': 26.0,
    'title': area(pad + 220, edge + 34, w - 2 * pad - 220, 60), 'title_text': title, 'title_size': 46.0,
    'artist': area(pad + 220, edge + 98, w - 2 * pad - 220, 52), 'artist_text': artist, 'artist_size': 38.0,
    'words': area(pad, edge + 240, w - 2 * pad, h - 2 * edge - 340), 'words_size': [30.0, story ? 104.0 : 88.0], 'row': 1.24, 'middle': story,
    'lines': [for (final (i, l) in lines.indexed) {'text': l, 'accent': i >= (lines.length + 1) ~/ 2, 'rtl': rtl}],
    'moon': area(pad, h - edge - 44, 44, 44), 'name': area(pad + 62, h - edge - 44, 400, 44), 'name_size': 34.0, 'rtl': rtl,
  };
}

/// The app under another, on one phone.
const half = Size(411, 428);

const saysOf = ['No lines', 'One line', 'Two lines', 'Three lines', 'Four lines', 'Five lines'];

List<Map> _songs(int n) => [for (var i = 0; i < n; i++) {'track': song(i), 'plays': 9 - i}];
List<Map> _names(int n) => [for (var i = 0; i < n; i++) {'name': 'A name that is rather long $i', 'note': '$i songs', 'plays': 9 - i, 'track': song(i)}];
Map _chart(int n, [int? top]) => {'unit': 'minutes', 'labels': [for (var i = 0; i < n; i++) '${i + 1}'], 'values': [for (var i = 0; i < n; i++) i == top ? 90.0 : i % 4 * 10.0], 'top': ?top};

/// One card of each kind the core has, as it writes them.
final cards = <Map>[
  {'kind': 'time', 'title': 'Your December', 'value': '36 hours of music', 'line': 'The 20th was your longest day.', 'detail': 'Three hours and ten minutes, most of it after midnight.', 'chart': _chart(31, 19)},
  {'kind': 'first', 'title': 'It began with', 'value': 'An invented song', 'line': 'By Artist 1: the first song of 2026.', 'songs': _songs(1), 'play': song(0)},
  {'kind': 'songs', 'title': 'Songs of the month', 'value': 'An invented song', 'line': 'By Artist 0: played nine times.', 'songs': _songs(5), 'play': song(0)},
  {'kind': 'artists', 'title': 'Artists of the month', 'value': 'Artist 0', 'line': '9 plays.', 'names': _names(5), 'play': song(0)},
  {'kind': 'back', 'title': 'The comeback', 'value': 'Eleven months apart, then nine times in a week', 'line': '“Glass Mirrors” was last played in January.', 'songs': _songs(1), 'play': song(3), 'chart': _chart(12, 11)},
  {'kind': 'new', 'title': 'New to you', 'value': '12 songs', 'line': 'Heard for the first time.', 'songs': _songs(1), 'play': song(0)},
  {'kind': 'row', 'title': 'Again, and again', 'value': '8 times in a row', 'line': 'With no other song in between.', 'songs': _songs(1), 'play': song(0)},
  {'kind': 'albums', 'title': 'Albums of the month', 'value': 'Record', 'line': '9 plays in all.', 'names': _names(5), 'play': song(0)},
  {'kind': 'streak', 'title': 'Day after day', 'value': '7 days', 'line': 'There was music every day.'},
  {'kind': 'hours', 'title': 'Your hours', 'value': 'The evening', 'line': '58% of your songs began then.', 'chart': _chart(24, 22)},
  {'kind': 'night', 'title': 'After midnight', 'value': 'An invented song', 'line': '10 of its plays were at night.', 'songs': _songs(1), 'play': song(0)},
  {'kind': 'ways', 'title': 'The way you listen', 'value': 'Keeper, Night owl', 'line': '', 'names': _names(2)},
  {'kind': 'seasons', 'title': 'Through the year', 'value': 'Artist 0 → Artist 1', 'line': 'From winter to December.', 'names': _names(4), 'play': song(0)},
  {'kind': 'end', 'title': 'Your December as a playlist', 'value': '30 songs', 'line': 'The ones you played most.', 'songs': _songs(3)},
];

Map story([List<Map>? of]) => {'period': '2026-12', 'name': 'December 2026', 'enough': true, 'note': '', 'cards': of ?? cards, 'playlist': [song(1), song(2), song(3)]};
const recap = RecapScreen('2026-12', 'December 2026');

/// Where the story stands, as a screen reader hears it.
SemanticsData bar(WidgetTester tester) => tester.getSemantics(find.bySemanticsLabel('The story of December 2026')).getSemanticsData();

Future<void> right(WidgetTester tester) async {
  final s = tester.view.physicalSize;
  await tester.tapAt(Offset(s.width - 6, s.height - 4));
  await wait(tester, 5);
}

const _lines = ['The boats are in, the day is done', 'Leave a light on', 'by the water,', '', 'I will find my own', 'way over', 'When the wind turns and nobody is awake to hear it', 'and so on'];
final _words = Words([for (final (i, l) in _lines.indexed) (i * 4.0, l)], synced: true);
Map _card(Map<String, dynamic> more) {
  final at = (more['places'] as List).cast<int>();
  return {'says': '${saysOf[at.length]} chosen${at.length < 5 ? ', five at most' : ''}', 'board': boardOf([for (final i in at) _lines[i]], '${more['shape']}', light: more['light'] == true)};
}

/// What the phone was asked for, in place of the phone.
List<(String, dynamic)> _phone(WidgetTester tester, [dynamic Function(MethodCall)? says]) {
  final told = <(String, dynamic)>[];
  const channel = MethodChannel('rillune');
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (c) async {
    told.add((c.method, c.arguments));
    return says == null ? true : says(c);
  });
  addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));
  return told;
}

/// Lets files be written and pictures be made, which goes on outside the test's own time.
Future<void> _real(WidgetTester tester, bool Function() done) async {
  for (var i = 0; i < 100 && !done(); i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    await tester.pump(const Duration(milliseconds: 20));
  }
}

void sharing_() {
  Widget share([List<int>? at]) => ShareWords(song(1), _words, at ?? firstLines(_words, 1));

  test('a picture begins with four lines that have words', () {
    expect(firstLines(_words, 1), [1, 2, 4, 5]);
    expect(firstLines(_words, 3), [4, 5, 6, 7]);
    expect(firstLines(_words, 6), [4, 5, 6, 7], reason: 'near the end');
    expect(firstLines(const Words([(0, 'One'), (0, '')]), 0), [0]);
    expect(firstLines(Words.none, 0), isEmpty);
  });

  for (final (name, size, text, tone) in [
    ('a small phone', small, 1.0, light),
    ('large letters', const Size(360, 740), 1.6, null),
    ('the largest letters', small, 2.0, light),
    ('sideways', sideways, 1.0, null),
    ('half a screen', half, 1.0, null),
    ('half a screen with large letters', half, 1.6, light),
    ('a tablet', const Size(820, 1180), 1.0, still),
  ]) {
    testWidgets('the words to share fit on $name', (tester) async {
      final sem = tester.ensureSemantics();
      listen({'words_card': _card});
      await show(tester, share(), size: size, text: text, tone: tone);
      for (final shape in ['Square', 'Wide', 'Story']) {
        await tester.tap(find.bySemanticsLabel(shape));
        await wait(tester);
        expect(tester.takeException(), isNull, reason: shape);
        expect(said.last.$2['shape'], shape.toLowerCase());
        expect(tester.getSemantics(find.bySemanticsLabel(shape)).getSemanticsData().flagsCollection.isSelected.name, 'isTrue');
        await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      }
      expect(find.bySemanticsLabel(RegExp('The picture. Hidden Lanterns, The Marble Station. Leave a light on. by the water,')), findsOneWidget);
      await tester.tap(find.bySemanticsLabel(RegExp('Choose the lines')));
      await wait(tester);
      expect(tester.takeException(), isNull);
      await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
      await away(tester);
      sem.dispose();
    });
  }

  testWidgets('lines are chosen, five at most and one at least', (tester) async {
    listen({'words_card': _card});
    await show(tester, share());
    expect(find.text('Four lines chosen, five at most'), findsOneWidget);
    await tester.tap(find.text('Four lines chosen, five at most'));
    await wait(tester);
    await tester.tap(find.text(_lines[0]));
    await tester.pump();
    expect(find.text('Use these 5 lines'), findsOneWidget);
    await tester.tap(find.text(_lines[6]));
    await tester.pump();
    expect(App.it.message.value?.$1, 'Five lines at most.');
    expect(find.text('Use these 5 lines'), findsOneWidget);
    App.it.message.value = null;
    for (final i in [0, 1, 2, 4, 5]) {
      await tester.tap(find.text(_lines[i]));
      await tester.pump();
    }
    expect(find.text('Choose a line first'), findsOneWidget);
    await tester.tap(find.text(_lines[6]));
    await tester.pump();
    await tester.tap(find.text(_lines[0]));
    await tester.pump();
    await tester.tap(find.text('Use these 2 lines'));
    await wait(tester);
    expect(said.last.$2['places'], [0, 6], reason: 'in the order of the song');
    expect(find.text('Two lines chosen, five at most'), findsOneWidget);
    await away(tester);
  });

  testWidgets('what is shared is one PNG of the shape, and nothing else is kept', (tester) async {
    final folder = Directory.systemTemp.createTempSync('rillune-made-');
    addTearDown(() => folder.deleteSync(recursive: true));
    final before = sharing;
    sharing = () async => Directory('${folder.path}/share');
    addTearDown(() => sharing = before);
    final told = _phone(tester);
    listen({'words_card': _card});
    await show(tester, share());
    for (final (shape, w, h) in [('Story', 1080, 1920), ('Wide', 1600, 900)]) {
      await tester.tap(find.text(shape));
      await wait(tester);
      told.clear();
      await tester.tap(find.text('Share'));
      await _real(tester, () => told.isNotEmpty);
      expect(told.single.$1, 'share_file');
      final files = Directory('${folder.path}/share').listSync();
      expect(files.length, 1);
      expect(File('${told.single.$2}').uri.pathSegments.last, 'The Marble Station - Hidden Lanterns.png');
      await tester.runAsync(() async {
        final bytes = File('${told.single.$2}').readAsBytesSync();
        final image = (await (await ui.instantiateImageCodec(bytes)).getNextFrame()).image;
        expect((image.width, image.height), (w, h));
        // Ground at the edge, something drawn within.
        final raw = (await image.toByteData())!.buffer.asUint8List();
        expect(raw[3], 255);
        expect({for (var i = 0; i < raw.length; i += 4) raw[i]}.length, greaterThan(20));
        // Nothing is written into the file besides the picture.
        expect(String.fromCharCodes(bytes), isNot(matches(RegExp('tEXt|iTXt|eXIf'))));
        image.dispose();
      });
      await wait(tester);
    }
    await away(tester);
  });

  testWidgets('a saved picture never takes the place of another, and a phone that refuses is said', (tester) async {
    final folder = Directory.systemTemp.createTempSync('rillune-made-');
    addTearDown(() => folder.deleteSync(recursive: true));
    final was = App.it.folder;
    App.it.folder = '${folder.path}/Music/Rillune';
    addTearDown(() => App.it.folder = was);
    expect(App.it.pictures, '${folder.path}/Pictures/Rillune');
    final told = _phone(tester, (c) => c.method != 'share_file');
    listen({'words_card': _card});
    await show(tester, share());
    for (final name in ['The Marble Station - Hidden Lanterns.png', 'The Marble Station - Hidden Lanterns (2).png']) {
      told.clear();
      App.it.message.value = null;
      await tester.tap(find.text('Save picture'));
      await _real(tester, () => App.it.message.value != null);
      expect(File('${folder.path}/Pictures/Rillune/$name').existsSync(), isTrue);
      expect(told.map((t) => t.$1), ['scan'], reason: 'no leave is asked for where none is needed');
      expect(App.it.message.value?.$1, 'Saved with your pictures, under Rillune.');
      await wait(tester);
    }
    final before = sharing;
    sharing = () async => Directory('${folder.path}/share');
    addTearDown(() => sharing = before);
    App.it.message.value = null;
    await tester.tap(find.text('Share'));
    await _real(tester, () => App.it.message.value != null);
    expect(App.it.message.value?.$1, 'The picture could not be shared.');
    App.it.message.value = null;
    await away(tester);
  });

  test('words are never drawn outside their place', () {
    final cases = [
      ['One'],
      _lines.where((l) => l.isNotEmpty).take(5).toList(),
      [for (var i = 0; i < 5; i++) 'A line that goes on and on, with many more words in it than anybody would sing in one breath, and then a few more of them after that, until it is as long as a line may be $i'],
      ['Donaudampfschifffahrtselektrizitätenhauptbetriebswerkbauunterbeamtengesellschaft' * 2],
      ['夜の海に灯りをともして' * 8, '私は自分の道を見つける'],
      ['أترك ضوءا عند الماء', 'سأجد طريقي بنفسي'],
    ];
    for (final shape in ['square', 'story', 'wide']) {
      for (final lines in cases) {
        final b = WordsBoard(boardOf(lines, shape, rtl: lines.first.startsWith('أ')));
        final (size, all) = b.set;
        final at = b.area('words');
        expect(all.fold(0.0, (h, p) => h + p.height), lessThanOrEqualTo(at.height + 1), reason: '$shape ${lines.first}');
        expect(size, greaterThanOrEqualTo(30));
        for (final p in all) {
          expect(p.width, lessThanOrEqualTo(at.width + .1));
        }
      }
    }
    // Short lines each stand on one row, the longest shape with the largest letters.
    final story = WordsBoard(boardOf(['By now', 'at sea'], 'story'));
    expect(story.set.$2.every((p) => p.computeLineMetrics().length == 1), isTrue);
  });

  testWidgets('the way in is in the words themselves: from “More”, and by holding a line', (tester) async {
    listen({'words_card': _card, 'lyrics': (_) => {'lines': [for (final (i, l) in _lines.indexed) [i * 4.0 + 1, l]], 'words': [], 'synchronized': true, 'instrumental': false, 'credit': '', 'offset': 0}});
    await show(tester, const LyricsScreen());
    App.it.playing.take({'track': song(1), 'duration': 200, 'position': 5.5, 'playing': false, 'index': 1, 'length': 20});
    await wait(tester, 12);
    await tester.tap(find.bySemanticsLabel('More'));
    await wait(tester);
    await tester.tap(find.text('Share these words'));
    await wait(tester);
    expect(find.byType(ShareWords), findsOneWidget);
    expect(said.last.$2['places'], [1, 2, 4, 5], reason: 'from the line that is sung');
    await tester.tap(find.bySemanticsLabel('Close').last);
    await wait(tester);
    await tester.longPress(find.text(_lines[2]));
    await wait(tester);
    expect(find.byType(ShareWords), findsOneWidget);
    expect(said.last.$2['places'], [2, 4, 5, 6]);
    await away(tester);
  });
}

/// What the core tells of a mix, as made.rs writes it.
Map _mix({bool running = true, bool clean = false, double wait = 0}) => {
      'on': true, 'from': 'Quiet Harbour', 'why': '',
      'mix': {
        'old': {...song(2), 'title': 'Copper Skyline'}, 'new': {...song(1), 'title': 'Hidden Lanterns with a rather long name', 'artist': 'The Marble Station'},
        'words': clean ? 'Clean cut, they belong together on one record' : 'Bass swap over 16 beats', 'clean': clean, 'running': running, 'starts_in': wait, 'done': running ? .4376 : 0.0, 'beats': clean ? 0 : 16, 'beats_left': 9,
        'seconds': 8.0, 'length': 32.0, 'facts': '120 BPM · 9A', 'begins': .315, 'takes': clean ? 0.0 : .25,
        'old_wave': [for (var i = 0; i < 88; i++) i < 50 ? 60 : 0], 'new_wave': [for (var i = 0; i < 88; i++) i < 28 ? 0 : 60],
      },
    };
Map _none(String why, [bool on = true]) => {'on': on, 'from': '', 'mix': null, 'why': why};

void mixing() {
  void play([Map<String, dynamic> more = const {}]) => App.it.playing.take({'track': song(2), 'duration': 200, 'position': 5, 'playing': false, 'index': 1, 'length': 20, ...more});
  setUp(() => App.it.settings = {'automix': true});
  tearDown(() => App.it.settings = {});

  for (final (name, size, text, tone) in [
    ('a small phone', small, 1.0, light),
    ('large letters', const Size(360, 740), 1.6, null),
    ('the largest letters', small, 2.0, light),
    ('sideways', sideways, 1.0, null),
    ('half a screen', half, 1.0, null),
    ('half a screen with large letters', half, 1.6, light),
    ('a tablet', const Size(820, 1180), 1.0, light),
    ('a phone without movement', small, 1.0, still),
  ]) {
    testWidgets('the mix fits on $name, whatever happens', (tester) async {
      final sem = tester.ensureSemantics();
      for (final told in [_mix(), _mix(running: false, wait: 40), _mix(running: false, clean: true, wait: 90), _none('“Nine” is TIDAL\'s. TIDAL\'s songs are played as they are: Rillune never analyses, mixes or keeps them.'), _none('Automix is off.', false)]) {
        listen({'dj_mix': (_) => told});
        play();
        await show(tester, const MixScreen(), size: size, text: text, tone: tone);
        expect(tester.takeException(), isNull);
        await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        await away(tester);
      }
      sem.dispose();
    });
  }

  testWidgets('while both are heard one can stay, or skip ahead', (tester) async {
    listen({'dj_mix': (_) => _mix(), 'dj_mix_ask': (_) => true});
    play();
    await show(tester, const MixScreen());
    expect(find.text('Quiet Harbour'), findsOneWidget);
    expect(find.text('Copper Skyline goes into'), findsOneWidget);
    expect(find.text('9 beats left'), findsOneWidget);
    expect(find.text('120 BPM · 9A'), findsOneWidget);
    for (final (label, what) in [('Stay on this one', 'stay'), ('Skip ahead', 'skip_ahead')]) {
      final before = said.where((s) => s.$1 == 'dj_mix').length;
      await tester.tap(find.text(label));
      await wait(tester);
      expect(said.lastWhere((s) => s.$1 == 'dj_mix_ask').$2, {'ask': what});
      expect(said.where((s) => s.$1 == 'dj_mix').length, greaterThan(before), reason: 'what came of it is asked for');
    }
    await away(tester);
  });

  testWidgets('before it one can have it now, or not this time', (tester) async {
    var told = _mix(running: false, wait: 65);
    listen({'dj_mix': (_) => told, 'dj_mix_ask': (_) => true});
    play();
    await show(tester, const MixScreen());
    expect(find.text('Bass swap over 16 beats, in 1:05'), findsOneWidget);
    await tester.tap(find.text('Not this time'));
    await wait(tester);
    expect(said.lastWhere((s) => s.$1 == 'dj_mix_ask').$2, {'ask': 'not_this_time'});
    // Two that follow each other cleanly are not to be kept apart.
    told = _mix(running: false, clean: true, wait: 65);
    play({'position': 6});
    await wait(tester);
    expect(find.text('Clean cut, they belong together on one record, in 1:05'), findsOneWidget);
    expect(find.text('Not this time'), findsNothing);
    await tester.tap(find.text('Go over now'));
    await wait(tester);
    expect(said.lastWhere((s) => s.$1 == 'dj_mix_ask').$2, {'ask': 'now'});
    await away(tester);
  });

  testWidgets('the picture moves on between what the core says, and stands while it is paused', (tester) async {
    listen({'dj_mix': (_) => _mix(running: false, wait: 65)});
    play();
    await show(tester, const MixScreen());
    expect(find.textContaining('in 1:05'), findsOneWidget);
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 1200)));
    await wait(tester);
    expect(find.textContaining('in 1:05'), findsOneWidget, reason: 'paused');
    play({'playing': true});
    await wait(tester, 2);
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 1200)));
    await wait(tester);
    expect(find.textContaining('in 1:04'), findsOneWidget);
    await away(tester);
  });

  testWidgets('without a mix it says why, and Automix is turned on only by the listener', (tester) async {
    App.it.settings = {'automix': false};
    listen({'dj_mix': (_) => _none('Automix is off. It is in Settings, under Sound and playing.', false), 'set': (_) => true});
    play();
    await show(tester, const MixScreen());
    expect(find.textContaining('Automix is off'), findsOneWidget);
    expect(said.any((s) => s.$1 == 'set'), isFalse);
    await tester.tap(find.text('Turn Automix on'));
    await wait(tester);
    expect(said.firstWhere((s) => s.$1 == 'set').$2['values'], {'automix': true});
    await away(tester);
    core(null, fails: 'It broke off.');
    await show(tester, const MixScreen());
    expect(find.textContaining('It broke off.'), findsOneWidget);
    await away(tester);
  });

  testWidgets('ordering for mixing says what it leaves alone', (tester) async {
    listen({'dj_mix': (_) => _mix(), 'dj_mix_ask': (_) => true});
    play();
    await show(tester, const MixScreen());
    await tester.tap(find.bySemanticsLabel('More'));
    await wait(tester);
    expect(find.textContaining('never the playlist'), findsOneWidget);
    expect(find.textContaining('never analysed, mixed or kept'), findsOneWidget);
    await tester.tap(find.text('Order for mixing'));
    await wait(tester);
    expect(said.lastWhere((s) => s.$1 == 'dj_mix_ask').$2, {'ask': 'order'});
    expect(said.any((s) => s.$1.startsWith('playlist')), isFalse);
    App.it.message.value = null;
    await away(tester);
  });

  testWidgets('the switch stands in Settings, off, and says what is done with TIDAL', (tester) async {
    App.it.settings = {};
    listen({'set': (_) => true});
    await show(tester, const PlayingSettings());
    expect(find.text('Automix'), findsOneWidget);
    expect(find.textContaining('never analysed, mixed or kept'), findsOneWidget);
    await tester.ensureVisible(find.text('Automix'));
    await tester.pump();
    await tester.tap(find.text('Automix'));
    await wait(tester);
    expect(said.firstWhere((s) => s.$1 == 'set').$2['values'], {'automix': true});
    await away(tester);
  });

  testWidgets('who looks for it in Settings is led to its switch', (tester) async {
    App.it.settings = {};
    listen();
    await show(tester, const SettingsScreen());
    await tester.tap(find.bySemanticsLabel('Find a setting'));
    await wait(tester);
    await tester.enterText(find.byType(TextField), 'automix');
    await wait(tester);
    await tester.tap(find.text('Automix'));
    await wait(tester);
    expect(find.byType(PlayingSettings), findsOneWidget);
    // Right under Crossfade, before anything else.
    double top(String words) => tester.getTopLeft(find.descendant(of: find.byType(PlayingSettings), matching: find.text(words))).dy;
    expect(top('Crossfade') < top('Automix') && top('Automix') < top('Even loudness'), isTrue);
    await away(tester);
  });

  testWidgets('the Sound Lab has its switch, and Reset leaves it alone', (tester) async {
    App.it.settings = {'eq': List.filled(10, 0.0), 'speed': 1.0, 'linked': true, 'crossfade': 4.0};
    // The core keeps what it is told.
    listen({'set': (more) {
      App.it.settings = {...App.it.settings, ...(more['values'] as Map).cast<String, dynamic>()};
      return true;
    }});
    await show(tester, const HomeScreen());
    final flip = find.byWidgetPredicate((w) => w is Flip && w.label == 'Automix');
    Future<void> lab() async {
      soundSheet(tester.element(find.byType(HomeScreen)));
      await wait(tester, 12);
      await tester.ensureVisible(flip);
      await tester.pump();
    }

    bool on() => tester.widget<Flip>(flip).on;
    await lab();
    expect(on(), isFalse, reason: 'off until somebody turns it on');
    await tester.tap(flip);
    await wait(tester);
    expect(said.firstWhere((s) => s.$1 == 'set').$2['values'], {'automix': true});
    expect(on(), isTrue);
    await tester.ensureVisible(find.text('Reset'));
    await tester.pump();
    await tester.tap(find.text('Reset'));
    await wait(tester);
    expect((said.lastWhere((s) => s.$1 == 'set').$2['values'] as Map).containsKey('automix'), isFalse);
    expect(on(), isTrue);
    // Turned off in Settings, it is off here.
    Navigator.of(tester.element(find.byType(HomeScreen)), rootNavigator: true).pop();
    await wait(tester);
    App.it.settings = {...App.it.settings, 'automix': false};
    await lab();
    expect(on(), isFalse);
    await away(tester);
  });

  testWidgets('the player leads to it when the next song is near', (tester) async {
    listen({'dj_mix': (_) => _mix()});
    play();
    await show(tester, const PlayerScreen());
    expect(find.textContaining('Goes into'), findsNothing);
    play({'mix': {'new': 'Hidden Lanterns', 'running': false}});
    await wait(tester);
    await tester.tap(find.text('Goes into Hidden Lanterns'));
    await wait(tester);
    expect(find.byType(MixScreen), findsOneWidget);
    await away(tester);
  });

  testWidgets('the queue has tempo and key only with Automix on', (tester) async {
    for (final on in [true, false]) {
      App.it.settings = {'automix': on};
      listen({'dj_mix_rows': (_) => [for (var i = 0; i < 20; i++) {'facts': '12$i BPM · 9A', 'known': true, 'mixes': i != 3, 'energy': .5, 'join': null}]});
      await show(tester, const HomeScreen());
      play();
      queueSheet(tester.element(find.byType(HomeScreen)));
      await wait(tester, 12);
      expect(find.text('Artist 2 · 122 BPM · 9A'), on ? findsOneWidget : findsNothing);
      expect(find.text('Artist 3 · never mixed'), on ? findsOneWidget : findsNothing);
      expect(said.any((s) => s.$1 == 'dj_mix_rows'), on);
      await away(tester);
    }
  });
}

void main() {
  tearDown(() {
    Core.it.instead = null;
    current.value = ('', false);
  });

  for (final (name, size, text, tone) in [
    ('a small phone', small, 1.0, light),
    ('a small phone, dark', small, 1.0, null),
    ('large letters', const Size(360, 740), 1.6, light),
    ('the largest letters', small, 2.0, light),
    ('sideways', sideways, 1.0, null),
    ('half a screen', half, 1.0, null),
    ('half a screen with large letters', half, 1.6, light),
    ('sideways with large letters', const Size(640, 360), 1.6, light),
    ('a tablet', const Size(820, 1180), 1.0, light),
    ('without movement', small, 1.0, still),
  ]) {
    testWidgets('the whole story fits on $name', (tester) async {
      final sem = tester.ensureSemantics();
      listen({'recap': (_) => story()});
      await show(tester, recap, size: size, text: text, tone: tone);
      for (var i = 0; i < cards.length; i++) {
        expect(tester.takeException(), isNull, reason: '${cards[i]['kind']}');
        expect(bar(tester).value, 'Card ${i + 1} of ${cards.length}');
        expect(find.text('${cards[i]['title']}'), findsOneWidget);
        await expectLater(tester, meetsGuideline(androidTapTargetGuideline), reason: '${cards[i]['kind']}');
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline), reason: '${cards[i]['kind']}');
        if (i + 1 < cards.length) await right(tester);
      }
      await away(tester);
      sem.dispose();
    });
  }

  testWidgets('a story goes on, goes back, and is over after the last card', (tester) async {
    final sem = tester.ensureSemantics();
    listen({'recap': (_) => story(cards.sublist(0, 3))});
    await show(tester, Builder(builder: (c) => Center(child: TextButton(onPressed: () => openRecap(c, '2026-12', 'December 2026'), child: const Text('Open it')))));
    await tester.tap(find.text('Open it'));
    await wait(tester);
    await right(tester);
    expect(bar(tester).value, 'Card 2 of 3');
    await tester.tapAt(const Offset(10, 700));
    await wait(tester, 5);
    expect(bar(tester).value, 'Card 1 of 3');
    // There is nothing before the first.
    await tester.tapAt(const Offset(10, 700));
    await wait(tester, 5);
    expect(bar(tester).value, 'Card 1 of 3');
    await tester.fling(find.byType(RecapScreen), const Offset(-200, 0), 900);
    await wait(tester, 5);
    expect(bar(tester).value, 'Card 2 of 3');
    // A screen reader goes on and closes it by the bar.
    final node = tester.getSemantics(find.bySemanticsLabel('The story of December 2026'));
    tester.binding.performSemanticsAction(SemanticsActionEvent(type: SemanticsAction.increase, viewId: tester.view.viewId, nodeId: node.id));
    await wait(tester, 5);
    expect(bar(tester).value, 'Card 3 of 3');
    await right(tester);
    await wait(tester);
    expect(find.byType(RecapScreen), findsNothing);
    expect(find.text('Open it'), findsOneWidget);
    await away(tester);
    sem.dispose();
  });

  testWidgets('pulled down it closes, pulled a little it stays', (tester) async {
    listen({'recap': (_) => story()});
    await show(tester, Builder(builder: (c) => Center(child: TextButton(onPressed: () => openRecap(c, '2026-12', 'December 2026'), child: const Text('Open it')))));
    await tester.tap(find.text('Open it'));
    await wait(tester);
    await tester.timedDragFrom(const Offset(200, 780), const Offset(0, 50), const Duration(milliseconds: 600));
    await wait(tester);
    expect(find.byType(RecapScreen), findsOneWidget);
    await tester.timedDragFrom(const Offset(200, 640), const Offset(0, 190), const Duration(milliseconds: 500));
    await wait(tester);
    expect(find.byType(RecapScreen), findsNothing);
    await away(tester);
  });

  testWidgets('a card that scrolls closes from its top too', (tester) async {
    for (final platform in [TargetPlatform.android, TargetPlatform.iOS]) {
      debugDefaultTargetPlatformOverride = platform;
      listen({'recap': (_) => story(cards.sublist(2, 4))});
      await show(tester, Builder(builder: (c) => Center(child: TextButton(onPressed: () => openRecap(c, '2026-12', 'December 2026'), child: const Text('Open it')))), size: small, text: 2);
      await tester.tap(find.text('Open it'));
      await wait(tester);
      final at = find.descendant(of: find.byType(RecapScreen), matching: find.byType(Scrollable)).first;
      await tester.timedDrag(at, const Offset(0, -120), const Duration(milliseconds: 400));
      await wait(tester);
      expect(find.byType(RecapScreen), findsOneWidget);
      await tester.timedDragFrom(const Offset(180, 160), const Offset(0, 440), const Duration(milliseconds: 600));
      await wait(tester, 12);
      expect(find.byType(RecapScreen), findsNothing, reason: '$platform');
      await away(tester);
    }
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('“Play it” plays that song, and stops it again', (tester) async {
    listen({'recap': (_) => story([cards[4]]), 'play': (_) => true, 'toggle': (_) => true});
    await show(tester, recap);
    await tester.tap(find.text('Play it'));
    await wait(tester);
    final play = said.firstWhere((s) => s.$1 == 'play');
    expect((play.$2['tracks'] as List).single['id'], 's3');
    current.value = ('s3', true);
    await tester.pump();
    await tester.tap(find.text('Pause'));
    await wait(tester);
    expect(said.any((s) => s.$1 == 'toggle'), isTrue);
    // The press on the button did not turn the card.
    expect(find.text('The comeback'), findsOneWidget);
    await away(tester);
  });

  testWidgets('the month is kept as a playlist, and what is of TIDAL is said to be left out', (tester) async {
    listen({'recap': (_) => story([cards.last]), 'recap_keep': (_) => {'id': 7, 'left_out': 2}});
    await show(tester, recap);
    expect(said.any((s) => s.$1 == 'recap_keep'), isFalse);
    await tester.tap(find.text('Keep as a playlist'));
    await wait(tester);
    final kept = said.firstWhere((s) => s.$1 == 'recap_keep').$2;
    expect((kept['name'], kept['period']), ('December 2026', '2026-12'));
    expect(find.text('2 songs from TIDAL left out: Rillune never keeps those.'), findsOneWidget);
    expect(find.text('Open the playlist'), findsOneWidget);
    expect(find.text('Keep as a playlist'), findsNothing);
    await away(tester);
  });

  testWidgets('a month with too little in it says so, and one that failed can be asked again', (tester) async {
    listen({'recap': (_) => {...story([]), 'enough': false, 'note': 'Only three songs were played in December.'}});
    await show(tester, recap);
    expect(find.text('Only three songs were played in December.'), findsOneWidget);
    await away(tester);
    core(null, fails: 'It broke off.');
    await show(tester, recap);
    expect(find.textContaining('It broke off.'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await away(tester);
  });

  testWidgets('the way in stands in Stats, when there is a story', (tester) async {
    final all = [for (final (k, n, p) in [('2026', '2026', 500), ('2026-12', 'December 2026', 90), ('2026-11', 'November 2026', 4)]) {'period': k, 'name': n, 'plays': p}];
    listen({'recap_periods': (_) => all, 'recap': (_) => story()});
    await show(tester, const StatsScreen());
    await tester.scrollUntilVisible(find.text('Your story'), 200, scrollable: find.byType(Scrollable).first);
    await tester.pump();
    // Four plays are no story.
    expect(find.textContaining('November'), findsNothing);
    await tester.ensureVisible(find.byType(RecapShelf));
    await tester.pump();
    await tester.tap(find.descendant(of: find.byType(RecapShelf), matching: find.byType(Crescent)).first);
    await wait(tester);
    expect(find.byType(RecapScreen), findsOneWidget);
    expect(said.lastWhere((s) => s.$1 == 'recap').$2['period'], '2026-12');
    await away(tester);
    listen({'recap_periods': (_) => []});
    await show(tester, const StatsScreen());
    expect(find.text('Your story'), findsNothing);
    await away(tester);
  });

  sharing_();
  mixing();

  test('summer time is found to the second', () {
    const spring = 1774746000, autumn = 1792890000;
    int east(int at) => at >= spring && at < autumn ? 7200 : 3600;
    expect(zoneOf(1767225600, 1798761600, east), [[-9223372036854775808, 3600], [spring, 7200], [autumn, 3600]]);
    expect(zoneOf(0, 1000, (_) => -18000), [[-9223372036854775808, -18000]]);
  });
}
