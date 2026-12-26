import 'dart:ui' show Tristate;

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/core.dart';
import 'package:rillune/find.dart';
import 'package:rillune/home.dart';
import 'package:rillune/library.dart';
import 'package:rillune/main.dart';
import 'package:rillune/pages.dart';
import 'package:rillune/parts.dart';
import 'package:rillune/player.dart';
import 'package:rillune/queue.dart';
import 'package:rillune/saving.dart';
import 'package:rillune/settings.dart' hide on;
import 'package:rillune/sound.dart';
import 'package:rillune/tone.dart';
import 'package:rillune/welcome.dart';

import 'pages_test.dart' show asked, away, core, empty, filled, on, phoneSize, show, song;

/// What the core was asked for, with what was given along.
final said = <(String, Map<String, dynamic>)>[];

/// The core's answers, and what it was asked kept.
void listen([Map<String, dynamic Function(Map<String, dynamic>)> own = const {}]) {
  core(filled);
  said.clear();
  Core.it.instead = (what, more) async {
    said.add((what, more));
    asked.add(what);
    return own[what] != null ? own[what]!(more) : more_(what, more);
  };
}

/// What the sheets ask for beyond the pages.
dynamic more_(String what, Map<String, dynamic> more) => switch (what) {
      'presets' => [for (final (i, n) in ['Flat', 'Mine'].indexed) {'name': n, 'on': i == 0, 'preset': {'name': n, 'eq': List.filled(10, 0.0)}}],
      'settings' => App.it.settings,
      'set' || 'phone_set' || 'queue_clear' || 'play' || 'pause' => true,
      'taste' => {'cards': [for (var i = 0; i < 12; i++) {'title': 'A singer with a long name $i', 'thumbnail': ''}], 'picked': []},
      'download_about' => {
          'formats': [for (final n in ['AAC', 'MP3', 'FLAC']) {'key': n, 'name': n, 'note': 'Plays everywhere', 'bytes': 4100000}],
          'sound': 'Warm', 'speed': 1.0, 'have': null,
        },
      'look' => null,
      _ => filled(what, more),
    };

const small = Size(360, 640), sideways = Size(844, 390);

Future<void> wait(WidgetTester tester, [int n = 8]) async {
  for (var i = 0; i < n; i++) {
    await tester.pump(const Duration(milliseconds: 120));
  }
}

/// Opens a sheet over a page that has nothing else on it.
Future<void> over(WidgetTester tester, void Function(BuildContext) open, {Size size = phoneSize, double text = 1, Tone? tone}) async {
  await show(tester, const Material(child: SizedBox.expand()), size: size, text: text, tone: tone);
  open(tester.element(find.byType(SizedBox).first));
  await wait(tester);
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
    App.it.settings = {'accent': '#5247D1', 'color_mode': 'Dark', 'corner_style': 'Soft', 'density': 'Comfortable', 'eq': List.filled(10, 0.0), 'speed': 1.0, 'pitch': 0.0, 'linked': true, 'echo': .2, 'reverb': .3, 'presets': [{'name': 'Mine', 'eq': List.filled(10, 0.0)}]};
    App.it.phone = {};
    App.it.playing.take(on());
    App.it.message.value = null;
  });
  tearDown(() {
    Core.it.instead = null;
    App.it.settings = {};
    App.it.phone = {};
  });

  // ------------------------------------------------------------------ nothing is cut off

  final sheets = <(String, void Function(BuildContext))>[
    ('the queue', queueSheet),
    ('the Sound Lab', soundSheet),
    ('where songs play from', (c) => playFromSheet(c, tidal: true, chose: (_) {})),
    ('what a song is saved as', (c) => saveSheet(c, song(1))),
  ];
  for (final (where, size, text) in const [('a small phone', small, 1.0), ('a small phone with large text', small, 1.6), ('a phone held sideways', sideways, 1.0), ('a phone held sideways with large text', sideways, 1.6)]) {
    for (final (name, open) in sheets) {
      testWidgets('$name fits $where, for the eye and for the ear', (tester) async {
        final names = tester.ensureSemantics();
        listen();
        await over(tester, open, size: size, text: text);
        await wait(tester);
        expect(tester.takeException(), isNull);
        names.dispose();
        await away(tester);
      });
    }
    for (final (name, page) in <(String, Widget Function())>[
      ('the first page', () => const WelcomeScreen()),
      ('the artists to pick', () => const WelcomeScreen(only: true)),
      ('an artist', () => Place.group('Artist', 'A singer')),
      ('a mix', () => Place.mix({'key': 'm', 'title': 'Slow Evening', 'why': 'From a singer', 'tracks': [for (var i = 0; i < 9; i++) song(i)]})),
      ('what was found', () => const SearchScreen(opened: true)),
    ]) {
      testWidgets('$name fits $where', (tester) async {
        listen();
        await show(tester, page(), size: size, text: text);
        if (name == 'what was found') {
          await tester.enterText(find.byType(TextField), 'song');
          await wait(tester);
          expect(find.text('Best match'), findsOneWidget);
        }
        expect(tester.takeException(), isNull);
        await away(tester);
      });
    }
    testWidgets('the sleep timer shows its moon, its time and its buttons on $where', (tester) async {
      listen();
      await show(tester, const SleepScreen(), size: size, text: text);
      expect(tester.takeException(), isNull);
      for (final what in [find.byType(Moon), find.text('Off'), find.text('Pull round the moon, or choose'), find.text('15')]) {
        final r = tester.getRect(what);
        expect(r.top >= 0 && r.bottom <= size.height && r.left >= 0 && r.right <= size.width, isTrue, reason: '$what is at $r');
      }
      expect(tester.getRect(find.text('Pull round the moon, or choose')).overlaps(tester.getRect(find.text('15'))), isFalse);
      await away(tester);
    });
  }

  testWidgets('a phone held sideways still shows songs under the name of an artist and a mix', (tester) async {
    for (final page in [Place.group('Artist', 'A singer'), Place.mix({'key': 'm', 'title': 'Slow Evening', 'why': 'From a singer', 'tracks': [for (var i = 0; i < 9; i++) song(i)]})]) {
      listen();
      await show(tester, page, size: sideways);
      expect(tester.getRect(find.byType(Go).first).bottom, lessThan(sideways.height));
      await away(tester);
    }
  });

  testWidgets('the words of a choice are all of one size', (tester) async {
    await show(tester, Material(child: Center(child: SizedBox(width: 190, child: Segments(const ['Small', 'Normal', 'Large', 'Huge'], 'Normal', (_) {})))));
    final sizes = {for (final t in tester.widgetList<Text>(find.descendant(of: find.byType(Segments), matching: find.byType(Text)))) t.style!.fontSize};
    expect(sizes, hasLength(1));
    for (final n in ['Small', 'Normal', 'Large', 'Huge']) {
      expect(tester.getSize(find.ancestor(of: find.text(n), matching: find.byType(FittedBox))).width, closeTo(tester.getSize(find.text(n)).width, .5), reason: '$n is not drawn smaller than the others');
    }
  });

  testWidgets('every accent is wide enough for a finger', (tester) async {
    for (final width in [320.0, 360.0, 390.0, 412.0, 820.0]) {
      listen();
      await show(tester, const Material(child: Group([AccentRow()], pad: EdgeInsets.symmetric(horizontal: 12, vertical: 7))), size: Size(width, 700));
      final dots = find.descendant(of: find.byType(AccentRow), matching: find.byType(Press));
      expect(dots, findsNWidgets(8));
      for (var i = 0; i < 8; i++) {
        final s = tester.getSize(dots.at(i));
        expect(s.width >= 44 && s.height >= 44, isTrue, reason: '$i at $width is $s');
      }
      await away(tester);
    }
  });

  // ------------------------------------------------------------------ what was done can be undone

  testWidgets('a queue that was cleared comes back, resting as it was', (tester) async {
    listen();
    await over(tester, queueSheet);
    await tester.tap(find.byWidgetPredicate((w) => w is Tap && w.label == 'More'));
    await wait(tester);
    await tester.tap(find.text('Clear the queue'));
    await wait(tester);
    expect(said.map((s) => s.$1), contains('queue_clear'));
    final m = App.it.message.value!;
    expect(m.$2, 'Undo');
    said.clear();
    m.$3!();
    await wait(tester);
    final back = said.firstWhere((s) => s.$1 == 'play').$2;
    expect([(back['tracks'] as List).length, back['index']], [20, 1]);
    expect(said.map((s) => s.$1), contains('pause'));
    await away(tester);
  });

  testWidgets('a song that is no longer liked can be liked again', (tester) async {
    var liked = true;
    listen({'like': (_) => liked = !liked});
    final t = song(1);
    await App.it.like(t);
    expect([liked, App.it.message.value!.$2], [false, 'Undo']);
    App.it.message.value!.$3!();
    await tester.pump(const Duration(milliseconds: 10));
    expect([liked, t['liked']], [true, true]);
  });

  testWidgets('what was last looked for comes back', (tester) async {
    listen();
    App.it.phone = {'searched': [{'kind': 'Artist', 'id': 'x', 'title': 'A singer', 'art': ''}]};
    await show(tester, const SearchScreen());
    await tester.tap(find.text('Clear'));
    await wait(tester);
    expect(find.text('A singer'), findsNothing);
    App.it.message.value!.$3!();
    await wait(tester);
    expect(find.text('A singer'), findsOneWidget);
    await away(tester);
  });

  testWidgets('a preset of one\'s own that was deleted comes back', (tester) async {
    listen();
    await over(tester, soundSheet);
    await tester.longPress(find.text('Mine'));
    await wait(tester);
    await tester.tap(find.text('Delete this preset'));
    await wait(tester);
    Iterable<Object?> put() => said.where((s) => s.$1 == 'set').map((s) => (s.$2['values'] as Map)['presets']);
    expect(put().last, isEmpty);
    expect(App.it.message.value!.$2, 'Undo');
    App.it.message.value!.$3!();
    await wait(tester);
    expect(put().last, hasLength(1));
    await away(tester);
  });

  testWidgets('the list of downloads is not emptied without being asked', (tester) async {
    listen();
    await show(tester, const DownloadsScreen());
    await tester.tap(find.byWidgetPredicate((w) => w is Tap && w.label == 'More').first);
    await wait(tester);
    await tester.tap(find.text('Empty the list of finished ones'));
    await wait(tester);
    expect(said.map((s) => s.$1), isNot(contains('download_turn')));
    await tester.tap(find.text('Empty'));
    await wait(tester);
    expect(said.where((s) => s.$1 == 'download_turn').single.$2['to'], 'forget');
    await away(tester);
  });

  // ------------------------------------------------------------------ states say what is so

  testWidgets('offline, the way out is there', (tester) async {
    listen();
    App.it.settings['offline'] = true;
    var again = 0;
    await show(tester, Material(child: Failed('No way there.', () => again++)));
    await tester.tap(find.text('Go online'));
    await wait(tester);
    expect(said.firstWhere((s) => s.$1 == 'set').$2['values'], {'offline': false});
    expect(again, 1);
  });

  testWidgets('nothing is counted before it was read, and nothing is offered to play', (tester) async {
    core(null);
    await show(tester, Place.playlist(1, 'Evening'));
    expect(find.textContaining('0 songs'), findsNothing);
    core(empty);
    await show(tester, Place.liked());
    await away(tester);
  });

  testWidgets('no lyrics and no way to the lyrics are two things', (tester) async {
    for (final (why, title) in [('No lyrics were found for this song. You can import an LRC file.', 'No lyrics'), ('No lyrics service could be reached. Check the connection and try again.', 'The lyrics did not come')]) {
      var works = false;
      listen({'lyrics': (more) => works ? filled('lyrics', more) : throw CoreError(why)});
      Now.it.id = ''; // It listens from here on.
      App.it.playing.take({...on(), 'track': {...song(1), 'id': why}});
      await show(tester, const PlayerScreen(words: true));
      await wait(tester);
      expect(find.text(title), findsWidgets, reason: why);
      if (title != 'No lyrics') {
        works = true;
        await tester.tap(find.text('Try again').first);
        await wait(tester);
        expect(find.text(title), findsNothing);
      }
      await away(tester);
    }
  });

  // ------------------------------------------------------------------ for whoever listens to the screen

  testWidgets('one of a few is told as chosen, a switch as on', (tester) async {
    final names = tester.ensureSemantics();
    await show(tester, Material(child: Column(children: [Segments(const ['Soft', 'Round'], 'Soft', (_) {}), Choice('Follow', on: true, onTap: () {}), const Press(child: Text('Only words'))])));
    final soft = tester.getSemantics(find.bySemanticsLabel('Soft')).flagsCollection, follow = tester.getSemantics(find.bySemanticsLabel('Follow')).flagsCollection;
    expect([soft.isSelected == Tristate.isTrue, soft.isToggled, soft.isInMutuallyExclusiveGroup], [true, Tristate.none, true]);
    expect(follow.isToggled, Tristate.isTrue);
    expect(tester.getSemantics(find.text('Only words')).flagsCollection.isButton, isFalse);
    names.dispose();
  });

  testWidgets('a slider says where it stands while the page around it changes', (tester) async {
    final names = tester.ensureSemantics();
    final n = ValueNotifier(.4);
    await show(tester, Material(child: ValueListenableBuilder(valueListenable: n, builder: (_, v, _) => Line(v, label: 'Volume', onChanged: (_) {}))));
    for (final v in [.5, .6]) {
      n.value = v;
      await wait(tester, 2);
    }
    expect(tester.takeException(), isNull);
    final node = tester.getSemantics(find.bySemanticsLabel('Volume'));
    expect([node.value, node.increasedValue, node.decreasedValue], ['60%', '65%', '55%']);
    names.dispose();
  });

  testWidgets('every band, the room and both ends of a cut can be set without seeing them', (tester) async {
    final names = tester.ensureSemantics();
    listen();
    await over(tester, soundSheet, size: const Size(412, 1400));
    void act(String label, SemanticsAction what, [Object? with_]) {
      final node = find.semantics.byLabel(label).evaluate().single;
      tester.binding.performSemanticsAction(SemanticsActionEvent(type: what, viewId: tester.view.viewId, nodeId: node.id, arguments: with_));
    }

    act('1 kilohertz', SemanticsAction.increase);
    await wait(tester);
    expect((said.lastWhere((s) => s.$1 == 'set').$2['values'] as Map)['eq'], [0, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    act('Space', SemanticsAction.customAction, CustomSemanticsAction.getIdentifier(const CustomSemanticsAction(label: 'More echo')));
    await wait(tester);
    expect((said.lastWhere((s) => s.$1 == 'set').$2['values'] as Map)['echo'], closeTo(.3, .001));
    await away(tester);

    listen();
    await over(tester, (c) => saveSheet(c, song(1)), size: const Size(412, 1400));
    act('End of the cut', SemanticsAction.decrease);
    await wait(tester);
    expect(find.semantics.byLabel('End of the cut').evaluate().single.value, '99%');
    expect(find.semantics.byLabel('Beginning of the cut').evaluate().single.value, '0%');
    expect(tester.takeException(), isNull);
    names.dispose();
    await away(tester);
  });

  // ------------------------------------------------------------------ under the finger

  testWidgets('the tide lets go of a finger that goes down the page instead', (tester) async {
    var sought = 0;
    await show(tester, Material(child: ListView(children: [const SizedBox(height: 300), Tide(levels: null, share: () => .3, onSeek: (_) => sought++, label: (v) => '$v'), const SizedBox(height: 2000)])));
    dynamic painter() => tester.widgetList<CustomPaint>(find.descendant(of: find.byType(Tide), matching: find.byType(CustomPaint))).firstWhere((p) => '${p.painter.runtimeType}' == '_TidePainter').painter;
    final finger = await tester.startGesture(tester.getCenter(find.byType(Tide)));
    await tester.pump(const Duration(milliseconds: 200));
    expect(painter().held, isTrue);
    await finger.moveBy(const Offset(0, -60));
    await finger.moveBy(const Offset(0, -60));
    await tester.pump(const Duration(milliseconds: 50));
    await finger.up();
    await wait(tester);
    expect(painter().held, isFalse);
    expect(sought, 0);
  });

  testWidgets('a second press on a place goes to its top, and in Search it opens the keyboard', (tester) async {
    listen();
    App.it.ready = false;
    await show(tester, const Shell());
    Finder place(String name) => find.byWidgetPredicate((w) => w is Press && w.label == name).last;
    ScrollPosition at(Type page) => tester.state<ScrollableState>(find.descendant(of: find.byType(page), matching: find.byWidgetPredicate((w) => w is Scrollable && w.axis == Axis.vertical)).first).position;
    at(HomeScreen).jumpTo(300);
    await tester.pump();
    await tester.tap(place('Home'));
    await wait(tester);
    expect(at(HomeScreen).pixels, 0);
    await tester.tap(place('Search'));
    await wait(tester);
    expect(find.byType(TextField), findsNothing);
    await tester.tap(place('Search'));
    await wait(tester);
    expect(find.byType(TextField), findsOneWidget);
    await away(tester);
  });

  testWidgets('what the app says is seen above the player, a page over it and a sheet, with its way back', (tester) async {
    listen();
    App.it.ready = false;
    tester.view.physicalSize = phoneSize;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(const Rillune());
    await wait(tester);
    var back = 0;
    Future<double> says(String where) async {
      App.it.say('Removed $where', 'Undo', () => back++);
      await wait(tester, 5);
      expect(find.text('Removed $where').hitTestable(), findsOneWidget, reason: where);
      final low = tester.getBottomLeft(find.text('Removed $where')).dy, before = back;
      await tester.tap(find.text('Undo'));
      await wait(tester, 5);
      expect(back, before + 1, reason: where);
      return low;
    }

    BuildContext top(Type t) => tester.element(find.byType(t).last);
    final shell = await says('from the library');
    openPlayer(top(HomeScreen));
    await wait(tester);
    expect(await says('over the player'), greaterThan(shell), reason: 'there is no dock to stay above');
    Navigator.of(top(PlayerScreen)).push(page<void>(const Material(child: Placeholder())));
    await wait(tester);
    await says('over a page');
    sheet<void>(top(Placeholder), title: 'Queue', (_) => const SizedBox(height: 700));
    await wait(tester);
    await says('over a sheet');
    await away(tester);
  });

  testWidgets('a back gesture closes what is in front, and nothing under it or in another tab', (tester) async {
    listen();
    App.it.ready = false;
    tester.view.physicalSize = phoneSize;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(const Rillune());
    await wait(tester);
    Future<void> gesture() async {
      final edge = {'touchOffset': [2.0, 400.0], 'progress': 0.0, 'swipeEdge': 0};
      for (final (what, more) in [('startBackGesture', edge), ('updateBackGestureProgress', {...edge, 'progress': .6}), ('commitBackGesture', null)]) {
        await tester.binding.defaultBinaryMessenger.handlePlatformMessage('flutter/backgesture', const StandardMethodCodec().encodeMethodCall(MethodCall(what, more)), (_) {});
        await tester.pump(const Duration(milliseconds: 60));
      }
      await wait(tester);
    }

    Finder place(String name) => find.byWidgetPredicate((w) => w is Press && w.label == name).last;
    Finder has(String name) => find.text(name, skipOffstage: false);
    void go(Type from, String name) => Navigator.of(tester.element(find.byType(from).last)).push(page<void>(Material(child: Text(name))));
    go(HomeScreen, 'an album');
    await wait(tester);
    await tester.tap(place('Library'));
    await wait(tester);
    go(LibraryScreen, 'an artist');
    await wait(tester);
    Navigator.of(tester.element(has('an artist')), rootNavigator: true).push(page<void>(const Material(child: Text('a story'))));
    await wait(tester);
    sheet<void>(tester.element(has('a story')), (_) => const Text('a sheet'));
    await wait(tester);
    for (final (gone, left) in [('a sheet', ['a story', 'an artist', 'an album']), ('a story', ['an artist', 'an album']), ('an artist', ['an album'])]) {
      expect(has(gone), findsOneWidget);
      await gesture();
      expect(has(gone), findsNothing, reason: gone);
      for (final l in left) {
        expect(has(l), findsOneWidget, reason: '$l, after $gone');
      }
    }
    await tester.tap(place('Home'));
    await wait(tester);
    openPlayer(tester.element(has('an album')));
    await wait(tester);
    await gesture();
    expect(find.byType(PlayerScreen), findsNothing);
    expect(has('an album'), findsOneWidget);
    await gesture();
    expect(has('an album'), findsNothing);
    await away(tester);
  });

  // ------------------------------------------------------------------ no more pictures than are seen

  testWidgets('a beat is passed on only when what is seen is another', (tester) async {
    final beat = ValueNotifier(0);
    var place = .1, told = 0;
    void hear() => told++;
    final changed = Changed(beat, () => (place * 10).round())..addListener(hear);
    for (var i = 0; i < 5; i++) {
      beat.value++;
    }
    expect(told, 0);
    place = .2;
    beat.value++;
    beat.value++;
    expect(told, 1);
    changed.removeListener(hear);
    place = .9;
    beat.value++;
    expect(told, 1);
  });

  testWidgets('what moves asks for as many pictures as it shows, and for none when nobody sees it', (tester) async {
    var built = 0;
    final seen = ValueNotifier(true);
    await show(tester, ValueListenableBuilder(valueListenable: seen, builder: (_, v, child) => TickerMode(enabled: v, child: child!), child: Pace(on: true, fps: 30, builder: (_, tick) => ValueListenableBuilder(valueListenable: tick, builder: (_, _, _) {
      built++;
      return const SizedBox();
    }))));
    built = 0;
    for (var i = 0; i < 120; i++) {
      await tester.pump(const Duration(microseconds: 8333));
    }
    expect(built, inInclusiveRange(25, 32));
    expect(tester.binding.transientCallbackCount, 0, reason: 'nothing asks for every picture of the screen');
    seen.value = false;
    await tester.pump();
    built = 0;
    await tester.pump(const Duration(seconds: 1));
    expect(built, 0);
    await tester.pumpWidget(const SizedBox());
  });
}
