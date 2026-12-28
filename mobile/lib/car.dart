import 'dart:convert';
import 'dart:io' show Platform;

import 'package:audio_service/audio_service.dart';

import 'app_state.dart';

/// What a car's screen shows of the library: four lists, and what is in them. An entry's
/// id says all that is needed to play it, so it is still good after the app was closed.
class Car {
  Car._();
  static final it = Car._();

  static const _most = 100;

  /// What a search found, for when one of it is chosen.
  Map<String, Track> _found = {};

  static int get _offset => DateTime.now().timeZoneOffset.inSeconds;

  static String _id(List<String> parts) => jsonEncode(parts);
  static List<String> _parts(String id) {
    try {
      return [for (final p in jsonDecode(id) as List) '$p'];
    } catch (_) {
      return const [];
    }
  }

  /// A cover as the car can ask for it: it reads nothing but this app's own door.
  static Uri? art(String art) => Platform.isIOS ? (art.startsWith('https://') ? Uri.tryParse(art) : art.startsWith('/') ? Uri.file(art) : null) : art.startsWith('https://') || art.startsWith('/') ? Uri(scheme: 'content', host: 'app.rillune.player.art', path: '/cover', queryParameters: {'of': art}) : null;

  MediaItem _list(String title, List<String> id, {String note = '', String cover = '', bool playable = false}) => MediaItem(id: _id(id), title: title, artist: note.isEmpty ? null : note, artUri: art(cover), playable: playable);

  MediaItem _song(Track t, List<String> id) => MediaItem(id: _id(id), title: t.title, artist: t.artist, artUri: art(t.art), playable: true);

  Future<List<MediaItem>> children(String parent) async {
    try {
      if (parent == AudioService.recentRootId) {
        final t = App.it.playing.track;
        return t == null ? const [] : [_song(t, const ['on'])];
      }
      if (parent == AudioService.browsableRootId) {
        return [_list('Home', const ['home']), _list('Mixes', const ['mixes']), _list('Library', const ['library']), _list('On this phone', const ['songs', 'local', ''])];
      }
      final p = _parts(parent);
      switch (p.firstOrNull) {
        case 'home':
          final got = await App.it.ask('front') as Map;
          final jump = mapsOf(got['jump']);
          final mixes = jump.any((j) => j['kind'] == 'mix') ? await _mixes() : const <Map>[];
          return [
            for (final j in jump)
              _list('${j['title']}', ['back', '${j['kind']}', '${j['key']}'],
                  note: j['kind'] == 'song' ? '${j['artist']}' : '${j['song_title']}', cover: '${j['art']}'.isNotEmpty ? '${j['art']}' : firstArt(tracksOf(mixes.where((m) => m['key'] == j['key']).firstOrNull?['tracks'])), playable: true),
          ];
        case 'mixes':
          return [for (final m in await _mixes()) _list('${m['title']}', ['all', 'mix', '${m['key']}'], note: '${m['note']}', cover: firstArt(tracksOf(m['tracks'])), playable: true)];
        case 'library':
          final got = await App.it.ask('playlists') as Map;
          final n = (got['liked'] as num? ?? 0).toInt();
          return [
            if (n > 0) _list('Liked Songs', const ['songs', 'liked', ''], note: plural(n, 'song')),
            for (final l in mapsOf(got['playlists'])) _list('${l['name']}', ['songs', 'playlist', '${l['id']}'], note: plural((l['count'] as num? ?? 0).toInt(), 'song'), cover: '${l['thumbnail']}'),
          ];
        case 'songs' when p.length == 3:
          final songs = await _songs(p[1], p[2]);
          return [
            if (songs.length > 1) _list('Shuffle', ['mixed', p[1], p[2]], note: plural(songs.length, 'song'), cover: firstArt(songs), playable: true),
            for (final t in songs.take(_most)) _song(t, ['one', p[1], p[2], t.id]),
          ];
      }
    } catch (_) {}
    return const [];
  }

  /// The same for CarPlay: what is under an entry, the four lists under nothing.
  Future<List<Map<String, Object>>> told(String parent) async => [
        for (final m in await children(parent.isEmpty ? AudioService.browsableRootId : parent))
          {'id': m.id, 'title': m.title, 'note': m.artist ?? '', 'art': m.artUri == null ? '' : m.artUri!.isScheme('file') ? m.artUri!.toFilePath() : '${m.artUri}', 'plays': m.playable ?? false},
      ];

  /// Plays an entry for CarPlay. Empty, or why it does not.
  Future<String> asked(String id) async {
    try {
      await play(id);
      return '';
    } catch (e) {
      return '$e';
    }
  }

  Future<List<Map>> _mixes() async => mapsOf(await App.it.ask('mixes', {'offset': _offset}));
  Future<List<Track>> _songs(String kind, String key) async => tracksOf(await App.it.ask('songs_of', {'kind': kind, 'key': key}));

  /// Plays an entry. What cannot be played says why, for the car to show.
  Future<void> play(String id) async {
    final p = _parts(id);
    switch (p.firstOrNull) {
      case 'on':
        await App.it.ask('resume');
      case 'back' when p.length == 3:
        await App.it.ask('come_back', {'kind': p[1], 'key': p[2]});
      case 'all' || 'mixed' || 'one' when p.length >= 3:
        final songs = await _songs(p[1], p[2]);
        if (songs.isEmpty) throw 'There is nothing to play.';
        if (p.first == 'mixed') songs.shuffle();
        final at = p.first == 'one' && p.length == 4 ? songs.indexWhere((t) => t.id == p[3]) : 0;
        final name = p[1] == 'liked' ? 'Liked Songs' : p[1] == 'local' ? 'On this phone' : await _name(p[1], p[2]);
        await App.it.ask('play', {
          'tracks': songs,
          'index': at < 0 ? 0 : at,
          'from': {'kind': p[1], 'key': p[2], 'title': name, 'art': ''}
        });
      case 'found' when p.length == 2 && _found[p[1]] != null:
        final songs = _found.values.toList();
        final t = _found[p[1]]!;
        await App.it.ask('play', App.it.settings['autoplay'] == false ? {'tracks': songs, 'index': songs.indexOf(t)} : {'tracks': [t], 'index': 0});
      default:
        throw 'That is not here any more.';
    }
  }

  Future<String> _name(String kind, String key) async {
    if (kind == 'mix') return '${(await _mixes()).where((m) => m['key'] == key).firstOrNull?['title'] ?? 'Mix'}';
    final got = await App.it.ask('playlists') as Map;
    return '${mapsOf(got['playlists']).where((l) => '${l['id']}' == key).firstOrNull?['name'] ?? 'Playlist'}';
  }

  Future<List<Track>> _look(String words) async {
    final got = await App.it.ask('find_whole', {'query': words, 'filter': 'All'}) as Map;
    final best = (got['best'] as Map?)?['track'];
    final all = [if (best is Map) best.cast<String, dynamic>(), ...tracksOf(got['mine']), ...tracksOf(got['tracks'])];
    final seen = <String>{};
    return [for (final t in all) if (seen.add(t.id)) t];
  }

  Future<List<MediaItem>> search(String words) async {
    try {
      final songs = (await _look(words)).take(30).toList();
      _found = {for (final t in songs) t.id: t};
      return [for (final t in songs) _song(t, ['found', t.id])];
    } catch (_) {
      return const [];
    }
  }

  /// "Play ..." by voice. Without words it is what was on.
  Future<void> say(String words) async {
    if (words.trim().isEmpty) {
      await App.it.ask('resume');
      return;
    }
    final low = words.trim().toLowerCase();
    for (final m in await _mixes()) {
      if ('${m['title']}'.toLowerCase() == low) return play(_id(['all', 'mix', '${m['key']}']));
    }
    final lists = await App.it.ask('playlists') as Map;
    if (low == 'liked songs') return play(_id(const ['mixed', 'liked', '']));
    for (final l in mapsOf(lists['playlists'])) {
      if ('${l['name']}'.toLowerCase() == low) return play(_id(['all', 'playlist', '${l['id']}']));
    }
    final songs = (await _look(words)).take(30).toList();
    if (songs.isEmpty) throw 'Nothing was found for $words.';
    await App.it.ask('play', {'tracks': App.it.settings['autoplay'] == false ? songs : [songs.first], 'index': 0});
  }
}
