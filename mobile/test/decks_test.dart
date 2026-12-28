import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/core.dart';
import 'package:rillune/decks.dart';
import 'package:rillune/dj_mix.dart';
import 'package:rillune/dj_set.dart';
import 'package:rillune/home.dart';
import 'package:rillune/library.dart';
import 'package:rillune/settings.dart' show SettingsScreen;
import 'package:rillune/songs.dart';
import 'package:rillune/sound.dart';
import 'package:rillune/tone.dart';

import 'ease_test.dart' show listen, over, said, sideways, small, wait;
import 'pages_test.dart' show away, filled, light, on, phoneSize, show, song, still;

const _narrow = Size(320, 640), _tablet = Size(1024, 768);
Iterable<Map<String, dynamic>> _told(String what) => said.where((s) => s.$1 == what).map((s) => s.$2);
Iterable<Map<String, dynamic>> _asks(String ask) => _told('decks_do').where((m) => m['ask'] == ask);

// ------------------------------------------------------------------ the set

Map _in(int i, String can, {String why = '', String facts = '', bool known = false}) => {'can': can, 'why': why, 'facts': facts, 'known': known, 'track': song(i)};
Map<String, dynamic> _set({List<Map>? songs, List<Track> aside = const [], String held = '', bool automix = true}) => {
      'on': automix, 'playing': true, 'first': 4, 'more': 3, 'aside': aside, 'from': 'Evening', 'held': held, 'version': 1,
      'songs': songs ?? [_in(0, 'here', facts: '124 BPM · 8A', known: true), _in(1, 'load'), _in(2, 'load'), _in(3, 'never', why: 'TIDAL\'s, never mixed'), _in(4, 'here')],
    };
Map<String, dynamic> _loading({bool on = false, String says = '', int all = 0, int done = 0, int left = 0, List<String>? wanted, List? now, int version = 1}) => {'version': version, 'hearing': 0, 'on': on, 'says': says, 'all': all, 'done': done, 'left': left, 'wanted': ?wanted, 'now': now};

// ------------------------------------------------------------------ the decks

Map<String, dynamic> _side([int? i, Map<String, dynamic> more = const {}]) => {
      'track': i == null ? null : song(i), 'loading': false, 'fetching': null, 'playing': false, 'position': 30.0, 'length': 200.0, 'bpm': i == null ? 0.0 : 124.0, 'own': i == null ? 0.0 : 124.0, 'key': i == null ? '' : '8A',
      'in_step': false, 'can_step': i != null, 'bands': [0.0, 0.0, 0.0], 'shape': i == null ? '' : 'shape $i', 'back': '',
      'marks': i == null ? [] : [{'name': 'Drop', 'at': 61.0, 'own': false}, {'name': 'Mark 1', 'at': 75.0, 'own': true}],
      if (i != null) 'drawn': {'ring': List.filled(180, 60), 'wave': List.filled(3200, 50), 'bars': [for (var b = 0; b < 100; b++) b * 1.935]},
      ...more,
    };
Map<String, dynamic> _desk({Map<String, dynamic>? left, Map<String, dynamic>? right, Map<String, dynamic> more = const {}}) => {
      'on': true, 'open': true, 'opening': false, 'trouble': '', 'sides': [left ?? _side(1), right ?? _side(2)], 'fade': -1.0, 'mixing': null, 'plan': 'Bass swap over 16 beats', 'can_mix': true, 'into': null, 'heard': 0, 'out': 0, 'said': [0, ''],
      ...more,
    };
Map<String, dynamic> _below([String tab = 'fits']) => {
      'heading': tab == 'fits' ? 'What fits An invented song, number 1' : '', 'note': 'Nothing here yet.', 'out': 0,
      'songs': [
        {'track': song(5), 'why': 'Same key', 'bpm': 125.0, 'key': '8A', 'can': 'here', 'not': ''},
        {'track': song(6), 'why': 'Close in tempo', 'bpm': 122.0, 'key': '9A', 'can': 'load', 'not': ''},
        {'track': song(7), 'why': '', 'bpm': 0.0, 'key': '', 'can': 'never', 'not': 'TIDAL\'s songs are never mixed'},
      ],
    };

late Map<String, dynamic> table;
void _decks([Map<String, dynamic>? of]) {
  table = of ?? _desk();
  listen({'decks_state': (_) => table, 'decks_songs': (m) => _below('${m['tab']}'), 'decks_open': (_) => true, 'decks_do': (_) => true, 'decks_load': (_) => {'side': 1}, 'decks_out': (_) => true, 'decks_back': (_) => true, 'decks_close': (_) => true});
}

Future<void> _open(WidgetTester tester, {Size size = phoneSize, double text = 1, Tone? tone}) async {
  await show(tester, const DecksScreen(), size: size, text: text, tone: tone);
  await wait(tester, 4);
}

void main() {
  setUpAll(() async {
    final inter = FontLoader('Inter');
    for (final w in const ['Regular', 'Medium', 'SemiBold', 'Bold']) {
      inter.addFont(rootBundle.load('fonts/Inter-$w.ttf'));
    }
    await inter.load();
  });
  setUp(() {
    App.it.settings = {'automix': true};
    App.it.message.value = null;
    App.it.playing.take(on());
  });
  tearDown(() {
    Core.it.instead = null;
    App.it.message.value = null;
    Loads.it.told = const {};
  });

  for (final (name, size, text, tone) in [
    ('a phone', phoneSize, 1.0, null),
    ('a small phone', small, 1.0, light),
    ('the narrowest phone', _narrow, 1.0, null),
    ('the narrowest phone with large letters', _narrow, 1.6, light),
    ('a phone on its side', sideways, 1.0, null),
    ('a phone on its side with large letters', sideways, 1.6, light),
    ('a tablet', _tablet, 1.0, light),
    ('a phone without movement', phoneSize, 1.0, still),
  ]) {
    testWidgets('the set fits on $name, whatever happens', (tester) async {
      final sem = tester.ensureSemantics();
      for (final (told, loads) in [
        (_set(), _loading()),
        (_set(aside: [song(8)], held: 'You are offline.'), _loading()),
        (_set(), _loading(on: true, says: 'Loading 3 of 12', all: 12, done: 2, now: ['s1', .43])),
        (_set(automix: false), _loading(says: 'One of 2 songs could not be loaded: the line went dead.', all: 2, done: 1, left: 1, wanted: ['s1'])),
      ]) {
        listen({'dj_set': (_) => told, 'dj_mix_getting': (_) => loads});
        await show(tester, const SetScreen(), size: size, text: text, tone: tone);
        await wait(tester, 4);
        expect(tester.takeException(), isNull);
        await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        await away(tester);
        Loads.it.told = const {};
      }
      sem.dispose();
    });

    testWidgets('the decks fit on $name, whatever lies on them', (tester) async {
      final sem = tester.ensureSemantics();
      for (final of in [
        _desk(),
        _desk(left: _side(1, {'playing': true, 'in_step': true}), right: _side(2, {'loading': true, 'fetching': .43}), more: {'mixing': .4, 'fade': .2}),
        _desk(left: _side(), right: _side(null, {'back': 'An invented song'}), more: {'can_mix': false, 'plan': ''}),
        _desk(more: {'trouble': 'There is no sound output. Is something plugged in?', 'open': false}),
      ]) {
        _decks(of);
        await _open(tester, size: size, text: text, tone: tone);
        expect(tester.takeException(), isNull);
        for (final tab in ['Sound', 'Marks', 'Songs']) {
          // Below the edge of a small screen, and not built before it is scrolled to.
          for (var i = 0; i < 12 && find.text(tab).hitTestable().evaluate().isEmpty; i++) {
            await tester.drag(find.byType(CustomScrollView).last, const Offset(0, -110));
            await wait(tester, 2);
          }
          await tester.tap(find.text(tab).first);
          await wait(tester, 2);
          expect(tester.takeException(), isNull, reason: tab);
          await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
          await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        }
        await away(tester);
      }
      sem.dispose();
    });
  }

  group('the set', () {
    testWidgets('says what is here, loads what is missing, and shows how far it is', (tester) async {
      var loads = _loading();
      listen({
        'dj_set': (_) => _set(),
        'dj_mix_getting': (_) => loads,
        'dj_mix_get': (_) => loads = _loading(on: true, says: 'Loading 1 of 2', all: 2, now: ['s1', .43]),
        'dj_mix_stop': (_) => loads = _loading(),
      });
      await show(tester, const SetScreen());
      expect(find.textContaining('124 BPM · 8A'), findsOneWidget);
      expect(find.textContaining('not on this phone'), findsWidgets);
      expect(find.textContaining('never mixed'), findsOneWidget);
      final quiet = _told('dj_mix_getting').length;
      await wait(tester, 20);
      expect(_told('dj_mix_getting').length, quiet, reason: 'nothing loads, so nothing is asked');
      await tester.tap(find.text('Load 2 missing songs'));
      await wait(tester);
      expect([for (final s in _told('dj_mix_get').single['tracks'] as List) (s as Map)['id']], ['s1', 's2']);
      expect(find.text('Loading 1 of 2'), findsOneWidget);
      expect(find.textContaining('loading, 43 %'), findsOneWidget);
      final before = _told('dj_mix_getting').length;
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 1));
      expect(_told('dj_mix_getting').length - before, inInclusiveRange(1, 9), reason: 'four times a second at most');
      await tester.tap(find.text('Stop'));
      await wait(tester);
      expect(find.text('Load 2 missing songs'), findsOneWidget);
      await away(tester);
      final after = said.length;
      await tester.pump(const Duration(seconds: 3));
      expect(said.length, after, reason: 'nothing is asked once it is closed');
    });

    testWidgets('what failed can be tried again, and why it may not load is said', (tester) async {
      listen({
        'dj_set': (_) => _set(held: 'Songs are loaded only over Wi-Fi. That is in Settings.'),
        'dj_mix_getting': (_) => _loading(says: 'One of 2 songs could not be loaded.', all: 2, done: 1, left: 1, wanted: ['s2']),
        'dj_mix_get': (_) => _loading(on: true, says: 'Loading 1 of 1', all: 1),
      });
      await show(tester, const SetScreen());
      await wait(tester, 2);
      expect(find.text('One of 2 songs could not be loaded.'), findsOneWidget);
      await tester.tap(find.text('Try again'));
      await wait(tester, 3);
      expect([for (final s in _told('dj_mix_get').single['tracks'] as List) (s as Map)['id']], ['s2']);
      await away(tester);
      listen({'dj_set': (_) => _set(held: 'Songs are loaded only over Wi-Fi. That is in Settings.'), 'dj_mix_getting': (_) => _loading()});
      Loads.it.told = const {};
      await show(tester, const SetScreen());
      expect(find.textContaining('only over Wi-Fi'), findsOneWidget);
      await away(tester);
    });

    testWidgets('songs are chosen, discarded and put back, and nothing of them is deleted', (tester) async {
      var told = _set();
      listen({
        'dj_set': (_) => told,
        'dj_mix_getting': (_) => _loading(),
        'dj_set_out': (m) => told = _set(songs: [for (final s in told['songs'] as List<Map>) if (!(m['ids'] as List).contains((s['track'] as Map)['id'])) s], aside: [for (final id in m['ids'] as List) song(int.parse('$id'.substring(1)))]),
        'dj_set_back': (_) => told = _set(),
      });
      await show(tester, const SetScreen(), size: const Size(390, 1400));
      await tester.longPress(find.text('An invented song, number 1'));
      await wait(tester, 3);
      await tester.tap(find.text('An invented song, number 2'));
      await wait(tester, 3);
      expect(find.text('2 chosen'), findsOneWidget);
      await tester.tap(find.text('Discard'));
      await wait(tester);
      expect(_told('dj_set_out').single['ids'], unorderedEquals(['s1', 's2']));
      expect(find.text('Discarded 2'), findsOneWidget);
      expect(find.textContaining('No file is deleted'), findsOneWidget);
      expect(App.it.message.value, isNotNull, reason: 'with an Undo');
      await tester.tap(find.text('Put back').first);
      await wait(tester);
      expect(_told('dj_set_back'), hasLength(1));
      expect(find.textContaining('Discarded'), findsNothing);
      expect(said.any((s) => s.$1.contains('delete') || s.$1.startsWith('playlist')), isFalse);
      await away(tester);
    });

    testWidgets('it is one press from the mix', (tester) async {
      listen({'dj_mix': (_) => {'on': false, 'why': 'Automix is off.'}, 'dj_set': (_) => _set(), 'dj_mix_getting': (_) => _loading()});
      await show(tester, const MixScreen());
      expect(tester.takeException(), isNull);
      await away(tester);
    });
  });

  testWidgets('mixes of a genre have a shelf once there are two', (tester) async {
    Map mix(String key, String title) => {'key': key, 'title': title, 'why': 'Because', 'note': '', 'fresh': 0, 'tracks': [song(1), song(2)]};
    for (final many in [1, 2]) {
      listen({'mixes': (_) => [mix('mix-1', 'Mix 1'), mix('genre-hip-hop', 'Hip-hop mix'), if (many == 2) mix('genre-techno', 'Techno mix')]});
      await show(tester, HomeScreen(key: UniqueKey()), size: const Size(390, 2600));
      await wait(tester);
      expect(find.text('By genre'), many == 2 ? findsOneWidget : findsNothing);
      expect(find.text('Hip-hop mix'), findsWidgets);
      await away(tester);
    }
  });

  group('the decks', () {
    testWidgets('play, step, fade, mix and take off are asked of the right side', (tester) async {
      final sem = tester.ensureSemantics();
      _decks();
      await _open(tester);
      expect(find.text('124.0 · 8A'), findsNWidgets(2));
      expect(find.text('Bass swap over 16 beats'), findsOneWidget);
      await tester.tap(find.bySemanticsLabel('Play An invented song, number 2 on the right deck'));
      await wait(tester, 2);
      expect(_asks('play').single['side'], 1);
      await tester.tap(find.bySemanticsLabel('Bring the left deck in step'));
      await wait(tester, 2);
      expect(_asks('step').single, {'ask': 'step', 'side': 0, 'on': true});
      await tester.tap(find.text('Mix it for me'));
      await wait(tester, 2);
      expect(_asks('mix'), hasLength(1));
      await tester.tap(find.bySemanticsLabel('Take An invented song, number 1 off the left deck'));
      await wait(tester, 2);
      expect(_asks('off').single['side'], 0);
      final fader = find.bySemanticsLabel('Fader between the two songs');
      final real = Stopwatch()..start();
      await tester.timedDrag(fader, const Offset(120, 0), const Duration(seconds: 1));
      await wait(tester, 3);
      // Of the drag's own second, and of the clock on the wall, which the limit goes by.
      expect(_asks('fade').length, inInclusiveRange(2, 24 + real.elapsedMilliseconds ~/ 50), reason: 'twenty a second at most');
      sem.dispose();
      await away(tester);
      expect(said.last.$1, 'decks_close');
    });

    testWidgets('nothing is asked while nothing moves, and five times a second while something does', (tester) async {
      _decks();
      await _open(tester);
      final quiet = said.length;
      await wait(tester, 30);
      expect(said.length, quiet);
      expect(tester.binding.hasScheduledFrame, isFalse, reason: 'and nothing is drawn');
      table = _desk(left: _side(1, {'playing': true}));
      Desk.it.look();
      await wait(tester, 2);
      final before = _told('decks_state').length;
      for (var i = 0; i < 40; i++) {
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(_told('decks_state').length - before, inInclusiveRange(5, 11));
      expect(_told('decks_state').last['seen'], ['shape 1', 'shape 2'], reason: 'what is drawn is sent once');
      await away(tester);
    });

    testWidgets('a wave is pulled to another place, and a screen reader goes by bars', (tester) async {
      final sem = tester.ensureSemantics();
      _decks();
      await _open(tester);
      final wave = find.bySemanticsLabel('Place in the song on the left deck');
      await tester.drag(wave, const Offset(-90, 0));
      await wait(tester, 2);
      final to = _asks('seek').single;
      expect(to['side'], 0);
      expect(to['v'], greaterThan(30.5));
      tester.semantics.increase(find.semantics.byLabel('Place in the song on the left deck'));
      await wait(tester, 2);
      expect(_asks('nudge').single, {'ask': 'nudge', 'side': 0, 'n': 1});
      sem.dispose();
      await away(tester);
    });

    testWidgets('songs are loaded, looked for and discarded', (tester) async {
      _decks();
      await _open(tester, size: const Size(390, 1500));
      expect(find.text('What fits An invented song, number 1'), findsOneWidget);
      expect(find.textContaining('never mixed'), findsOneWidget);
      await tester.tap(find.text('Load'));
      await wait(tester, 2);
      expect(_told('decks_load').single['track']['id'], 's5');
      await tester.tap(find.text('Get and load'));
      await wait(tester, 2);
      expect(_told('decks_load').last['track']['id'], 's6');
      await tester.tap(find.text('An invented song, number 5'));
      await wait(tester);
      await tester.tap(find.text('On the left deck'));
      await wait(tester);
      expect(_told('decks_load').last['side'], 0);
      await tester.tap(find.bySemanticsLabel('Discard An invented song, number 5'));
      await wait(tester, 2);
      expect(_told('decks_out').single['tracks'][0]['id'], 's5');
      await tester.enterText(find.byType(EditableText), 'night');
      await wait(tester, 5);
      expect(_told('decks_songs').last['query'], 'night');
      await away(tester);
    });

    testWidgets('a line goes back to its middle when it is pressed twice', (tester) async {
      final sem = tester.ensureSemantics();
      _decks(_desk(left: _side(1, {'bands': [0.0, 0.0, -.6]})));
      await _open(tester, size: const Size(390, 1500));
      await tester.tap(find.text('Sound'));
      await wait(tester, 2);
      expect(find.text('Down 60 %'), findsOneWidget);
      final bass = find.bySemanticsLabel('Bass, left deck');
      await tester.tap(bass);
      await tester.pump(const Duration(milliseconds: 80));
      await tester.tap(bass);
      await wait(tester, 4);
      expect(_asks('band').last, {'ask': 'band', 'side': 0, 'v': 0.0, 'n': 2});
      sem.dispose();
      await away(tester);
    });

    testWidgets('marks are gone to, set and removed', (tester) async {
      _decks();
      await _open(tester, size: const Size(390, 1500));
      await tester.tap(find.text('Marks'));
      await wait(tester, 2);
      await tester.tap(find.text('Drop').first);
      await wait(tester, 2);
      expect(_asks('cue').single, {'ask': 'cue', 'side': 0, 'n': 0});
      await tester.tap(find.text('Set a mark').last);
      await wait(tester, 2);
      expect(_asks('mark').single['side'], 1);
      await tester.tap(find.bySemanticsLabel('Remove Mark 1 from the right deck'));
      await wait(tester, 2);
      expect(_asks('unmark').single, {'ask': 'unmark', 'side': 1, 'n': 1});
      await away(tester);
    });

    testWidgets('what lay on a side is put back, and what cannot sound is said', (tester) async {
      _decks(_desk(left: _side(null, {'back': 'Quiet Harbour'}), more: {'trouble': 'There is no sound output.', 'open': false}));
      await _open(tester);
      expect(find.text('There is no sound output.'), findsOneWidget);
      await tester.tap(find.text('Put it back'));
      await wait(tester, 2);
      expect(_asks('back').single['side'], 0);
      await tester.tap(find.text('Try again'));
      await wait(tester, 2);
      expect(_told('decks_open'), hasLength(1));
      await away(tester);
    });

    testWidgets('it asks before the music is stopped, and goes by itself when something else plays', (tester) async {
      _decks(_desk(left: _side(1, {'playing': true})));
      await over(tester, openDecks);
      await wait(tester);
      expect(find.byType(DecksScreen), findsOneWidget);
      await tester.tap(find.bySemanticsLabel('Back'));
      await wait(tester);
      expect(find.text('Leave the decks?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await wait(tester);
      expect(_told('decks_close'), isEmpty);
      await tester.tap(find.bySemanticsLabel('Back'));
      await wait(tester);
      await tester.tap(find.text('Leave'));
      await wait(tester, 12);
      expect(_told('decks_close'), hasLength(1));
      expect(find.byType(DecksScreen), findsNothing);

      _decks();
      openDecks(tester.element(find.byType(SizedBox).first));
      await wait(tester);
      expect(find.byType(DecksScreen), findsOneWidget);
      table = {..._desk(), 'on': false};
      Desk.it.look();
      await wait(tester, 12);
      expect(find.byType(DecksScreen), findsNothing);
      await away(tester);
    });

    testWidgets('it is found from home, the library, a song, the player, Sound Lab and the settings', (tester) async {
      for (final Widget at in [const HomeScreen(), const LibraryScreen()]) {
        _decks();
        await show(tester, at);
        await wait(tester);
        await tester.tap(find.bySemanticsLabel('Decks').first);
        await wait(tester);
        expect(find.byType(DecksScreen), findsOneWidget, reason: '$at');
        await away(tester);
      }
      _decks();
      await over(tester, (c) => songMenu(c, song(3)), size: const Size(390, 1600));
      await tester.tap(find.text('Load on a deck'));
      await wait(tester);
      expect(_told('decks_open').last['track']['id'], 's3');
      await away(tester);
      _decks();
      App.it.playing.take(on());
      await over(tester, (c) => songMenu(c, App.it.playing.track!, playing: true), size: const Size(390, 1600));
      await tester.tap(find.text('Play on a deck'));
      await wait(tester);
      expect(_told('decks_open').last, {'with': true});
      await away(tester);
      _decks();
      await over(tester, (c) => songMenu(c, {...song(3), 'source': 'TIDAL'}), size: const Size(390, 1600));
      expect(find.textContaining('on a deck'), findsNothing);
      await away(tester);
      _decks();
      App.it.settings = {'automix': true, 'eq': List.filled(10, 0.0)};
      await over(tester, soundSheet, size: const Size(390, 1600));
      expect(find.bySemanticsLabel('Decks, mix two songs by hand'), findsOneWidget);
      await away(tester);
      for (final word in ['decks', 'dj', 'mix']) {
        _decks();
        await show(tester, const SettingsScreen());
        await tester.tap(find.bySemanticsLabel('Find a setting'));
        await wait(tester, 3);
        await tester.enterText(find.byType(EditableText), word);
        await wait(tester, 3);
        expect(find.text('Decks'), findsOneWidget, reason: word);
        if (word == 'dj') {
          await tester.tap(find.text('Decks'));
          await wait(tester);
          expect(find.byType(DecksScreen), findsOneWidget);
        }
        await away(tester);
      }
      expect(filled('settings', const {}), isNull);
    });
  });
}
