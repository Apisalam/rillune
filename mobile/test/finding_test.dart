import 'dart:async';

import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/artists.dart';
import 'package:rillune/core.dart';
import 'package:rillune/find.dart';
import 'package:rillune/growing.dart';
import 'package:rillune/pages.dart';
import 'package:rillune/parts.dart';
import 'package:rillune/player.dart';
import 'package:rillune/songs.dart';

import 'pages_test.dart' show away, show;

Track song(int i, {String artist = 'Ada', String id = 'UCada', List<Map>? credits}) => {'id': 's$i', 'title': 'Song $i', 'artist': artist, 'artist_id': id, 'credits': ?credits, 'source': 'YouTube Music', 'duration': 200};
List<Track> songsUpTo(int n, [int from = 0]) => [for (var i = from; i < n; i++) song(i)];
Map card(String kind, String title) => {'kind': kind, 'id': 'c $title', 'title': title, 'subtitle': '', 'thumbnail': '', 'track': null};

/// An answer of a search, with nothing in it but what is given.
Map<String, dynamic> answer([Map<String, dynamic> more = const {}]) => {'turn': 1, 'waiting': [], 'failed': [], 'best': null, 'tracks': [], 'next': '', 'cloud': [], 'mine': [], 'lists': [], 'albums': [], 'artists': [], 'playlists': [], ...more};

final said = <(String, Map<String, dynamic>)>[];
Iterable<Map<String, dynamic>> told(String what) => said.where((s) => s.$1 == what).map((s) => s.$2);

/// The core answers as this does; what it throws is an error of the core's.
void core(FutureOr<dynamic> Function(String what, Map<String, dynamic> more) answers) {
  said.clear();
  Core.it.instead = (what, more) async {
    said.add((what, more));
    return await answers(what, more);
  };
}

Future<void> settle(WidgetTester tester, [int ms = 1200]) async {
  for (var i = 0; i < ms ~/ 60; i++) {
    await tester.pump(const Duration(milliseconds: 60));
  }
}

void main() {
  final opened = <Place>[];
  setUp(() {
    opened.clear();
    App.it.settings = {};
    App.it.open = (p) => opened.add(p as Place);
  });
  tearDown(() {
    Core.it.instead = null;
    App.it.open = (_) {};
  });

  group('who a song is by', () {
    test('a name with a comma is one artist', () {
      expect(song(1, artist: 'Tyler, The Creator', id: 'UCt').credits, [(name: 'Tyler, The Creator', id: 'UCt')]);
    });
    test('several are told apart, and only a page that can be opened is one', () {
      final s = song(1, artist: 'Ada, Bo & Cy', credits: [{'name': 'Ada', 'id': 'UCada'}, {'name': 'Bo', 'id': 'tidal:artist:5'}, {'name': 'Cy', 'id': ''}, {'name': 'Di', 'id': 'MPLA9'}, {'name': ' '}]);
      expect(s.credits, [(name: 'Ada', id: 'UCada'), (name: 'Bo', id: 'tidal:artist:5'), (name: 'Cy', id: ''), (name: 'Di', id: '')]);
      expect(s.artistPage, 'UCada');
    });
    test('nobody is nobody', () => expect(song(1, artist: ' ').credits, isEmpty));
    test('a page is opened by its id, and looked for by name without one or offline', () {
      expect((Place.by((name: 'Ada', id: 'UCada')).kind, Place.by((name: 'Ada', id: 'UCada')).id), ('remote', 'UCada'));
      expect(Place.by((name: 'Ada', id: '')).kind, 'find artist');
      App.it.settings = {'offline': true};
      expect(Place.by((name: 'Ada', id: 'UCada')).kind, 'find artist');
    });
  });

  group('a list that is read part by part', () {
    Growing<Track> list(int n, Map? rest, {int shown = 5}) => Growing(songsUpTo(n), rest, of: (p) => tracksOf(p['tracks']), shown: shown);
    test('what is here is shown before anything is asked for', () async {
      final l = list(60, {'token': 'a'});
      await l.grow(50, (_) => fail('it is all here'), () {});
      expect((l.seen, l.more), (55, true));
    });
    test('a part that begins with what is here adds only what is new', () async {
      final l = list(5, {'id': 'p', 'params': 'x', 'token': ''});
      final asked = <Map>[];
      await l.grow(50, (rest) async {
        asked.add(rest);
        return {'tracks': songsUpTo(30), 'more': {'id': '', 'params': '', 'token': ''}};
      }, () {});
      expect(asked.single['id'], 'p');
      expect((l.all.length, l.seen, l.more), (30, 30, false));
    });
    test('an error leaves what is there, and the same press asks again', () async {
      final l = list(5, {'token': 'a'});
      await l.grow(50, (_) async => throw 'No answer.', () {});
      expect((l.error, l.seen, l.more, l.busy), ('No answer.', 5, true, false));
      await l.grow(50, (_) async => {'tracks': songsUpTo(20, 5), 'more': null}, () {});
      expect((l.error, l.seen, l.more), ('', 20, false));
    });
    test('parts with nothing new come to an end', () async {
      var n = 0;
      final l = list(5, {'token': 'a'});
      await l.grow(50, (_) async {
        n++;
        return {'tracks': songsUpTo(5), 'more': {'token': 'a'}};
      }, () {});
      expect((n, l.more), (3, false));
    });
    test('it is asked for once at a time', () async {
      final l = list(5, {'token': 'a'}), wait = Completer<dynamic>();
      var n = 0;
      Future<dynamic> ask(Map _) {
        n++;
        return wait.future;
      }

      final first = l.grow(50, ask, () {});
      await l.grow(50, ask, () {});
      wait.complete({'tracks': songsUpTo(9), 'more': null});
      await first;
      expect((n, l.seen), (1, 9));
    });
  });

  test('what suits another filter is carried over to it, and nothing else', () {
    final all = answer({'best': {'track': song(1)}, 'tracks': [song(1)], 'cloud': [song(2)], 'albums': [card('Album', 'A')]});
    expect(carried(all, 'All', 'Songs'), {'tracks': [song(1)]});
    expect(carried(all, 'All', 'SoundCloud'), {'tracks': [song(2)]});
    expect(carried(all, 'All', 'Artists'), isNull);
    expect(carried(all, 'All', 'TIDAL'), isNull);
    expect(carried(all, 'Songs', 'Albums'), isNull);
    expect(carried(answer({'tracks': [song(2)]}), 'SoundCloud', 'All'), {'cloud': [song(2)]});
    expect(onto({'tracks': [song(1)]}, answer({'mine': [song(3)]})), allOf(containsPair('tracks', [song(1)]), containsPair('mine', [song(3)])));
  });

  test('the shelves of an artist stand in one order', () {
    Map shelf(String title, [String kind = 'Album']) => {'title': title, 'cards': [card(kind, title)]};
    final got = inOrder([shelf('Fans might also like', 'Artist'), shelf('Featured on', 'Playlist'), shelf('Videos', 'Video'), shelf('Singles & EPs', 'Single'), shelf('Something new'), shelf('Albums'), shelf('Playlists by Ada', 'Playlist')]);
    expect([for (final s in got) s['title']], ['Albums', 'Singles & EPs', 'Videos', 'Something new', 'Playlists by Ada', 'Featured on', 'Fans might also like']);
  });

  group('the artists under a song', () {
    var played = 0, held = 0;
    Future<void> row(WidgetTester tester, Track s, {bool? ticked, String facts = ''}) async {
      played = held = 0;
      core((_, _) => null);
      await show(tester, Material(child: ListView(children: [SongRow(s, facts: facts, ticked: ticked, onTap: () => played++, onHold: () => held++)])));
    }

    testWidgets('lead to their page, and the rest of the row plays', (tester) async {
      await row(tester, song(1), facts: '122 BPM');
      final line = tester.getRect(find.text('Ada · 122 BPM')), at = tester.getRect(find.byType(SongRow));
      await tester.tapAt(line.centerLeft + const Offset(6, 0));
      // A little under the name, down to the end of the row, is still the name.
      await tester.tapAt(Offset(line.left + 6, at.bottom - 2));
      await tester.pump();
      expect((opened.length, opened.first.kind, opened.first.id, played), (2, 'remote', 'UCada', 0));
      for (final spot in [tester.getCenter(find.text('Song 1')), line.centerRight - const Offset(4, 0), Offset(at.right - 120, line.center.dy), Offset(at.left + 30, at.center.dy)]) {
        await tester.tapAt(spot);
        await tester.pump(const Duration(milliseconds: 400));
      }
      expect((opened.length, played), (2, 4));
      await tester.longPressAt(line.centerLeft + const Offset(6, 0));
      expect((opened.length, held), (2, 1), reason: 'held, the menu opens');
      await away(tester);
    });

    testWidgets('choose the row while several are chosen', (tester) async {
      await row(tester, song(1), ticked: false);
      await tester.tap(find.text('Ada'));
      expect((opened.length, played), (0, 1));
      await away(tester);
    });

    testWidgets('are picked from when there are several', (tester) async {
      await row(tester, song(1, artist: 'Ada, Tyler, The Creator', credits: [{'name': 'Ada', 'id': 'UCada'}, {'name': 'Tyler, The Creator', 'id': ''}]));
      await tester.tap(find.byType(ByLine));
      await settle(tester);
      expect((opened.length, find.text('Ada').evaluate().length), (0, 1));
      await tester.tap(find.text('Tyler, The Creator'));
      await settle(tester);
      expect((opened.single.kind, opened.single.name), ('find artist', 'Tyler, The Creator'));
      await away(tester);
    });

    testWidgets('are said to a screen reader', (tester) async {
      final handle = tester.ensureSemantics();
      await row(tester, song(1, artist: 'Ada, Bo', credits: [{'name': 'Ada', 'id': 'UCada'}, {'name': 'Bo', 'id': 'UCbo'}]));
      final node = tester.getSemantics(find.text('Song 1'));
      final ids = node.getSemanticsData().customSemanticsActionIds ?? const [];
      expect([for (final id in ids) CustomSemanticsAction.getAction(id)!.label], containsAll(['Go to Ada', 'Go to Bo']));
      handle.dispose();
      await away(tester);
    });
  });

  testWidgets('the player leads to the artist from its title, and its dock from the name alone', (tester) async {
    core((_, _) => null);
    App.it.playing.take({'track': song(1), 'duration': 200, 'position': 5, 'playing': true, 'index': 0, 'length': 1});
    await show(tester, const PlayerScreen());
    await tester.tap(find.text('Song 1'));
    expect(opened.single.id, 'UCada');
    await show(tester, Material(child: Align(alignment: Alignment.bottomCenter, child: Dock(tab: 0, onTab: (_) {}))));
    await tester.tap(find.text('Ada'));
    await settle(tester);
    expect((opened.length, find.byType(PlayerScreen).evaluate().length), (2, 0));
    await tester.tap(find.text('Song 1'));
    await settle(tester);
    expect((opened.length, find.byType(PlayerScreen).evaluate().length), (2, 1));
    await away(tester);
  });

  group('an artist', () {
    Map page(int n, {Map? rest}) => {'title': 'Ada', 'subtitle': '', 'detail': '', 'thumbnail': '', 'kind': 'Artist', 'following': false, 'tracks': songsUpTo(n), 'rest': rest, 'shelves': [
          {'title': 'Albums', 'more': '', 'rest': {'id': 'al', 'params': 'p', 'token': ''}, 'cards': [card('Album', 'One')]},
        ]};
    Finder rows() => find.byType(SongRow, skipOffstage: false);

    testWidgets('has five songs, fifty more a press, and five again', (tester) async {
      var fails = true;
      core((what, more) => switch (what) {
            'page' => page(5, rest: {'id': 'p', 'params': 'x', 'token': ''}),
            'rest' when fails => throw CoreError('The line went dead.'),
            'rest' => {'tracks': songsUpTo(100), 'cards': [], 'more': {'id': '', 'params': '', 'token': ''}},
            _ => null,
          });
      await show(tester, Place.remote('UCada', 'Ada', round: true), size: const Size(390, 12000));
      expect((find.text('Popular').evaluate().length, rows().evaluate().length), (1, 5));
      expect(find.text('Show less'), findsNothing);
      await tester.tap(find.text('Show more'));
      await settle(tester);
      expect(find.text('The line went dead.'), findsOneWidget);
      expect(rows(), findsNWidgets(5));
      fails = false;
      await tester.tap(find.text('Try again'));
      await settle(tester);
      expect((rows().evaluate().length, told('rest').last['more']['id']), (55, 'p'));
      await tester.tap(find.text('Show more'));
      await settle(tester);
      expect((rows().evaluate().length, told('rest').length), (100, 2), reason: 'the hundred were here already');
      expect(find.text('Show more'), findsNothing);
      await tester.tap(find.text('Song 60'));
      await settle(tester);
      expect((told('play').single['tracks'] as List).length, 100, reason: 'the whole list is queued');
      await tester.tap(find.text('Show less'));
      await settle(tester);
      expect((rows().evaluate().length, find.text('Show more').evaluate().length), (5, 1));
      await away(tester);
    });

    testWidgets('has no button when that is all, and its shelf goes on', (tester) async {
      core((what, more) => switch (what) {
            'page' => page(3),
            'rest' => {'tracks': [], 'cards': [card('Album', 'One'), card('Album', 'Two')], 'more': null},
            _ => null,
          });
      await show(tester, Place.remote('UCada', 'Ada', round: true), size: const Size(390, 2400));
      expect((rows().evaluate().length, find.text('Show more').evaluate().length), (3, 0));
      await tester.tap(find.text('Show all'));
      await settle(tester);
      expect((find.byType(AllCards).evaluate().length, find.text('Two').evaluate().length, find.text('One').evaluate().length), (1, 1, 1));
      await away(tester);
    });

    testWidgets('that cannot be looked for says why, and asks again', (tester) async {
      core((what, more) => switch (what) {
            'search' when more['again'] != true => throw CoreError('YouTube Music says no.'),
            'search' => {'cards': [card('Artist', 'Ada')]},
            'songs_of' => [],
            'page' => page(5),
            _ => null,
          });
      await show(tester, Place.artist('Ada'), size: const Size(390, 2400));
      expect(find.text('YouTube Music says no.'), findsOneWidget);
      await tester.tap(find.text('Try again'));
      await settle(tester);
      expect(rows(), findsNWidgets(5));
      await away(tester);
    });
  });

  group('a search', () {
    const tall = Size(390, 2400);
    Future<void> write(WidgetTester tester, String words, {bool enter = false}) async {
      await tester.enterText(find.byType(TextField), words);
      if (enter) await tester.testTextInput.receiveAction(TextInputAction.search);
      await settle(tester, enter ? 120 : 480);
    }

    testWidgets('shows what has come, and then the rest', (tester) async {
      final rest = Completer<dynamic>();
      core((what, more) => switch (what) {
            'find_turn' => 7,
            'find' => answer({'turn': 7, 'waiting': ['songs', 'cards'], 'mine': [song(1)]}),
            'find_more' => rest.future,
            _ => null,
          });
      await show(tester, const SearchScreen(opened: true), size: tall);
      await write(tester, 'tide');
      expect((told('find').single['turn'], told('find_more').single['turn']), (7, 7));
      expect((find.text('Song 1').evaluate().length, find.byType(Ghost).evaluate().isNotEmpty, find.byType(LinearProgressIndicator).evaluate().length), (1, true, 0));
      rest.complete(answer({'turn': 7, 'mine': [song(1)], 'tracks': [song(2)], 'failed': [{'name': 'YouTube Music', 'why': 'YouTube Music says no.'}]}));
      await settle(tester);
      expect((find.text('Song 2').evaluate().length, find.byType(Ghost).evaluate().length, find.text('YouTube Music says no.').evaluate().length), (1, 0, 1));
      await tester.tap(find.text('Try again'));
      await settle(tester, 240);
      expect(told('find').last['again'], true);
      await away(tester);
    });

    testWidgets('begins at once with Enter, and once', (tester) async {
      core((what, more) => what == 'find' ? answer({'tracks': [song(1)]}) : null);
      await show(tester, const SearchScreen(opened: true), size: tall);
      await write(tester, 'tide', enter: true);
      expect(told('find').length, 1);
      await settle(tester);
      expect(told('find').length, 1, reason: 'the pause in writing asks for nothing more');
      await away(tester);
    });

    testWidgets('is over with other words, and with none', (tester) async {
      final old = Completer<dynamic>();
      core((what, more) => what != 'find' ? null : more['query'] == 'old' ? old.future : answer({'tracks': [song(2)]}));
      await show(tester, const SearchScreen(opened: true), size: tall);
      await write(tester, 'old');
      await write(tester, 'new');
      expect(find.text('Song 2'), findsOneWidget);
      old.complete(answer({'tracks': [song(1)]}));
      await settle(tester, 240);
      expect(find.text('Song 1'), findsNothing, reason: 'an answer that came late is not shown');
      await tester.enterText(find.byType(TextField), 'newe');
      await tester.pump();
      expect(find.text('Song 2'), findsNothing, reason: 'what is shown is never for other words');
      await tester.tap(find.bySemanticsLabel('Clear'));
      await settle(tester);
      expect((find.byType(Ghost).evaluate().length, find.byType(SongRow).evaluate().length, told('find').length), (0, 0, 2));
      await away(tester);
    });

    testWidgets('that fails says why, and is asked again', (tester) async {
      core((what, more) => what != 'find' ? null : more['again'] == true ? answer({'tracks': [song(1)]}) : throw CoreError('YouTube Music says no.'));
      await show(tester, const SearchScreen(opened: true), size: tall);
      await write(tester, 'tide');
      expect((find.text('YouTube Music says no.').evaluate().length, find.byType(Ghost).evaluate().length), (1, 0));
      await tester.tap(find.text('Try again'));
      await settle(tester);
      expect(find.text('Song 1'), findsOneWidget);
      await away(tester);
    });

    testWidgets('for songs goes on where it ends', (tester) async {
      core((what, more) => switch (what) {
            'find' => answer({'tracks': songsUpTo(6), 'next': more['filter'] == 'Songs' ? 'n' : ''}),
            'find_page' => {'tracks': songsUpTo(9, 4), 'next': ''},
            _ => null,
          });
      await show(tester, const SearchScreen(opened: true), size: tall);
      await write(tester, 'tide');
      await tester.tap(find.text('Songs').first);
      await settle(tester);
      expect((told('find_page').single['next'], find.byType(SongRow).evaluate().length), ('n', 9));
      expect(find.text('Show more'), findsNothing);
      await away(tester);
    });
  });
}
