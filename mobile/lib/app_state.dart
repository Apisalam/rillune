import 'dart:async';
import 'dart:convert';

import 'package:audio_service/audio_service.dart';
import 'package:audio_session/audio_session.dart';
import 'steer.dart';
import 'dart:io' show Platform;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'car.dart';
import 'core.dart';
import 'tone.dart';

typedef Track = Map<String, dynamic>;

/// Somebody a song is by, and the service's id of their page: empty where they have none, or
/// none that is known, and are looked for by name.
typedef Credit = ({String name, String id});

extension TrackWords on Track {
  String get id => '${this['id'] ?? ''}';
  String get title => '${this['title'] ?? ''}';
  String get artist => '${this['artist'] ?? ''}';
  String get album => '${this['album'] ?? ''}';
  String get source => '${this['source'] ?? ''}';

  /// TIDAL's own page of the song's record, for a song of TIDAL's.
  String get albumPage => '${this['album_id'] ?? ''}'.startsWith('tidal:') ? '${this['album_id']}' : '';

  /// Everybody the song is by, in order. A song with one line of names is not cut at its
  /// commas: "Tyler, The Creator" is one.
  List<Credit> get credits {
    // An artist's page at YouTube Music, or at TIDAL.
    String page(dynamic id) => '$id'.startsWith('UC') || '$id'.startsWith('tidal:') ? '$id' : '';
    final several = [for (final c in this['credits'] as List? ?? const []) if ('${(c as Map)['name'] ?? ''}'.trim().isNotEmpty) (name: '${c['name']}', id: page(c['id']))];
    if (several.isNotEmpty) return several;
    return artist.trim().isEmpty ? const [] : [(name: artist, id: page(this['artist_id']))];
  }

  /// The page of the first of them.
  String get artistPage => credits.firstOrNull?.id ?? '';

  /// A song's picture: from the service, or the one inside the file.
  String get art {
    final online = '${this['thumbnail'] ?? ''}';
    return online.isNotEmpty ? online : '${this['cover'] ?? ''}';
  }

  bool get liked => this['liked'] == true;
  bool get local => source == 'Local';
  double get seconds => (this['duration'] as num? ?? 0).toDouble();

  /// What the sound is, as the computer says it: "FLAC 16/44.1 · 1411 kbps", "AAC 131 kbps".
  /// A TIDAL song not played yet says what TIDAL has it in.
  String get quality {
    final codec = '${this['codec'] ?? ''}'.toUpperCase();
    if (codec.isEmpty) {
      final tags = '${this['quality'] ?? ''}'.toUpperCase();
      if (source != 'TIDAL') return '';
      return tags.contains('HIRES') ? 'HiRes' : tags.contains('LOSSLESS') ? 'Lossless' : '';
    }
    var kbps = (this['bitrate'] as num? ?? 0).toInt();
    if (kbps >= 10000) kbps ~/= 1000;
    final bits = (this['bit_depth'] as num? ?? 0).toInt(), rate = (this['sample_rate'] as num? ?? 0) / 1000;
    if (bits > 0 && rate > 0) {
      final khz = (rate - rate.round()).abs() < 0.05 ? '${rate.round()}' : rate.toStringAsFixed(1);
      return '$codec $bits/$khz${kbps > 0 ? ' · $kbps kbps' : ''}';
    }
    return kbps > 0 ? '$codec $kbps kbps' : codec;
  }

  /// How TIDAL has the song, in TIDAL's own words, for the badge on a TIDAL row:
  /// "HI-RES", "LOSSLESS" or "HIGH"; blank for anything that is not a TIDAL song.
  String get tidalBadge {
    if (source != 'TIDAL') return '';
    final tags = '${this['quality'] ?? ''}'.toUpperCase();
    if (tags.contains('HIRES') || tags.contains('ATMOS') || tags.contains('MAX')) return 'HI-RES';
    if (tags.contains('LOSSLESS')) return 'LOSSLESS';
    if (tags.contains('HIGH')) return 'HIGH';
    return '';
  }

  /// Where it plays from, as a listener names it.
  /// TIDAL gives Rillune's app 30-second previews until it opens whole songs to it.
  bool get preview => '${this['quality'] ?? ''}' == 'PREVIEW';

  /// TIDAL's own songs are played, and not downloaded or kept here (only previews come yet).
  bool get ofTidal => source == 'TIDAL';

  /// What can be saved on the phone: not a file of its own, and not TIDAL's.
  bool get savable => !local && !ofTidal;

  String get place {
    if (preview) return 'TIDAL · 30-second preview';
    final from = '${this['plays_from'] ?? ''}';
    final s = from.isEmpty ? source : from;
    return s == 'Local' ? 'On this phone' : s.isEmpty ? 'Rillune' : s;
  }
}

List<Track> tracksOf(dynamic list) => [for (final t in (list as List? ?? const [])) (t as Map).cast<String, dynamic>()];
List<Map> mapsOf(dynamic list) => (list as List? ?? const []).cast<Map>();
String firstArt(Iterable<Track> list) => list.map((t) => t.art).firstWhere((a) => a.isNotEmpty, orElse: () => '');

String clock(num seconds) {
  final s = seconds < 0 || !seconds.isFinite ? 0 : seconds.floor();
  final h = s ~/ 3600, m = s ~/ 60 % 60, r = '${s % 60}'.padLeft(2, '0');
  return h > 0 ? '$h:${'$m'.padLeft(2, '0')}:$r' : '$m:$r';
}

/// "2 hr 50 min", "41 min".
String long(num seconds) {
  final m = (seconds / 60).round();
  return m < 60 ? '$m min' : '${m ~/ 60} hr${m % 60 == 0 ? '' : ' ${m % 60} min'}';
}

String plural(int n, String one) => n == 1 ? '1 $one' : '$n ${one}s';

/// A song that is not of its list any more, in the order of a [List].
extension Without<T> on List<T> {
  List<T> without(Iterable<int> places) {
    final gone = places.toSet();
    return [for (final (i, x) in indexed) if (!gone.contains(i)) x];
  }
}

/// What plays, as the core last said it, and where the song is by now.
class Playing extends ChangeNotifier {
  Map<String, dynamic> _s = const {};
  DateTime _at = DateTime.now();

  /// Raised when something other than the time moved: the song, what is pressed, where it
  /// plays. Whoever draws no time listens to this and not to the player itself, which speaks
  /// every second.
  final turned = ValueNotifier<int>(0);

  Track? get track => (_s['track'] as Map?)?.cast<String, dynamic>();
  bool get playing => _s['playing'] == true;
  bool get loading => _s['loading'] == true;

  /// Whether what plays are the decks.
  bool get decks => _s['decks'] == true;
  bool get shuffle => _s['shuffle'] == true;
  bool get smart => _s['smart'] == true;
  int get repeat => (_s['repeat'] as num? ?? 0).toInt();
  int get index => (_s['index'] as num? ?? -1).toInt();
  int get length => (_s['length'] as num? ?? 0).toInt();
  int get version => (_s['version'] as num? ?? 0).toInt();
  double get duration => (_s['duration'] as num? ?? 0).toDouble();
  String get sleep => '${_s['sleep'] ?? ''}';
  int? get sleepLeft => (_s['sleep_left'] as num?)?.toInt();
  int? get sleepWhole => (_s['sleep_whole'] as num?)?.toInt();
  String get status => '${_s['status'] ?? ''}';
  int get djSaid => (_s['dj_said'] as num? ?? 0).toInt();
  String get djLine => '${_s['dj_line'] ?? ''}';
  /// The song this one is about to go over into, or is going into, while Automix is on.
  Map? get mix => _s['mix'] as Map?;
  Map? get elsewhere => _s['elsewhere'] as Map?;

  /// Downloads that run or wait, and how much of them is done.
  (int, double) get underWay {
    final u = _s['under_way'] as List? ?? const [0, 0];
    return ((u[0] as num).toInt(), (u[1] as num).toDouble());
  }

  /// How fast the song goes by: its seconds are shorter than the clock's when it is sped up.
  double get speed {
    final s = (_s['speed'] as num? ?? 1).toDouble();
    return s > 0 ? s : 1;
  }

  double get position {
    final base = (_s['position'] as num? ?? 0).toDouble();
    final now = playing && !loading ? base + DateTime.now().difference(_at).inMilliseconds / 1000 * speed : base;
    return duration > 0 ? now.clamp(0, duration) : now;
  }

  double get share => duration > 0 ? (position / duration).clamp(0, 1) : 0;

  /// What goes on by itself, and is no change.
  static const _moves = {'version', 'position', 'sleep_left', 'under_way', 'filled'};
  static bool _same(dynamic a, dynamic b) => a is Map && b is Map
      ? a.length == b.length && a.entries.every((e) => b.containsKey(e.key) && _same(e.value, b[e.key]))
      : a is List && b is List
          ? a.length == b.length && a.indexed.every((e) => _same(e.$2, b[e.$1]))
          : a == b;

  /// "14:32 left", which is another every second.
  static bool _counts(dynamic sleep) => '$sleep'.endsWith(' left');

  void take(Map<String, dynamic> s) {
    final before = _s, was = position;
    _s = s;
    _at = DateTime.now();
    // A place that was jumped to is one to draw, even while nothing plays.
    final same = before.length == s.length && s.keys.every((k) => before.containsKey(k) && (_moves.contains(k) || (k == 'sleep' && _counts(before[k]) && _counts(s[k])) || _same(before[k], s[k]))) && (position - was).abs() < (playing ? 1.5 : .05);
    notifyListeners();
    if (!same) turned.value++;
  }
}

/// The app's one set of hands: every screen acts through this.
class App extends ChangeNotifier {
  /// What is done when the app comes back to the front: Home looks for a new version.
  Future<void> Function()? onFront;
  App._();
  static final App it = App._();

  final playing = Playing();
  final message = ValueNotifier<(String, String?, VoidCallback?, double?)?>(null);
  final tone = ValueNotifier<Tone>(firstTone);

  /// Opens a page in the tab on show, under the dock.
  void Function(Widget page) open = (_) {};
  Map<String, dynamic> settings = {}, phone = {};
  bool ready = false;

  /// Raised when the library changed, so lists on show read it again.
  int libraryVersion = 0;

  /// Whether the listener is signed in to TIDAL, as the core said last.
  bool tidalIn = false;

  /// Raised when a service was signed in to or out of, so that Home and Search show what it
  /// brings, or leave it out.
  int services = 0;

  /// Reads again what the services are after a sign-in or a sign-out: signing out of TIDAL
  /// also lets Search look everywhere again.
  Future<void> readServices() async {
    try {
      final a = await ask('accounts');
      tidalIn = a is Map && (a['tidal'] as Map?)?['in'] == true;
      final p = await ask('phone');
      if (p is Map) phone = p.cast<String, dynamic>();
    } catch (_) {}
    services++;
    changed();
  }

  Future<void> start(String dir) async {
    await Core.it.start(dir);
    Core.it.states.listen(playing.take);
    // Songs whose gaps were filled in meanwhile are shown as they are now.
    var filled = 0;
    Core.it.states.listen((s) {
      final now = (s['filled'] as num? ?? 0).toInt();
      if (now == filled) return;
      filled = now;
      changed();
    });
    settings = (await ask('settings') as Map).cast<String, dynamic>();
    phone = (await ask('phone') as Map).cast<String, dynamic>();
    try {
      tidalIn = ((await ask('accounts') as Map)['tidal'] as Map?)?['in'] == true;
    } catch (_) {}
    ready = true;
    await look();
    _phone.setMethodCallHandler((call) async {
      if (call.method == 'car') return Car.it.told('${call.arguments}');
      if (call.method == 'car_play') return Car.it.asked('${call.arguments}');
      if (call.method == 'network') await network('${call.arguments}');
      // The output went away or changed (iPhone): opened anew, and paused where it went away.
      if (call.method == 'route') {
        // Only an output that went away is opened anew: a new one iOS takes by itself, and
        // each opening restarts its audio unit.
        if ('${call.arguments}' != 'gone') return true;
        if (playing.playing) await act('pause');
        _stale = false;
        await act('renew');
        return true;
      }
      if (call.method == 'open') _asked('${call.arguments}');
      if (call.method == 'do') await _pressed('${call.arguments}');
      if (call.method == 'hello') await _hello();
    });
    await _hello();
    // What was bought or copied since the last time comes in by itself.
    unawaited(ask('scan').then((got) => got['added'] as int > 0 ? changed() : null, onError: (_) {}));
    final session = await AudioSession.instance;
    await session.configure(const AudioSessionConfiguration.music());
    var paused = false;
    session.interruptionEventStream.listen((e) {
      // What plays on another device is not this phone's sound.
      if (playing.elsewhere != null) return;
      if (e.begin) {
        // A call or another player: step aside, and come back when it was only a call.
        paused = playing.playing;
        if (paused) act('pause');
        // An iPhone takes the output with it, and does not always say when it is over.
        if (Platform.isIOS) _stale = true;
      } else if (paused && e.type != AudioInterruptionType.unknown) {
        paused = false;
        // An iPhone takes the sound away for a call, and the output with it.
        if (Platform.isIOS) {
          _stale = false;
          session.setActive(true);
          act('renew');
        }
        act('resume');
      }
    });
    session.becomingNoisyEventStream.listen((_) => playing.elsewhere == null ? act('pause') : null);
    var was = false;
    playing.addListener(() {
      if (playing.playing && !was) session.setActive(true);
      if (!playing.playing && was) _quietSince = DateTime.now();
      if (playing.playing) _quietSince = null;
      was = playing.playing;
    });
    // The DJ's words: each new line said once, by the phone's own voice.
    var said = playing.djSaid;
    playing.addListener(() {
      if (playing.djSaid > said) {
        said = playing.djSaid;
        if (playing.djLine.isNotEmpty) here('speak', playing.djLine);
      }
    });
    var on = '', count = 0;
    playing.addListener(() {
      final now = playing.track?.id ?? '';
      if (now != on) {
        on = now;
        if (phone['follow'] == true) look();
        for (final t in const [2, 8]) {
          if (phone['follow'] == true) Future<void>.delayed(Duration(seconds: t), look);
        }
      }
      final n = playing.underWay.$1;
      if (n < count) unawaited(_finished());
      count = n;
      _tell();
    });
  }

  /// Where downloads go.
  String folder = '/storage/emulated/0/Music/Rillune';

  /// Where a picture goes that is saved: with the phone's own, and on an iPhone in the app's
  /// folder in Files.
  String get pictures => folder.endsWith('/Music/Rillune') ? '${folder.substring(0, folder.length - 14)}/Pictures/Rillune' : '$folder/Pictures';

  /// The system's side, which comes later when a car has started the app without its screen.
  bool _met = false;
  Future<void> _hello() async {
    if (_met) return;
    final phoneSays = await here('start') as Map?;
    folder = '${phoneSays?['folder'] ?? folder}';
    _met = phoneSays != null;
    await act('network', {'wifi': phoneSays?['wifi'] == true, 'folder': folder});
    if ('${phoneSays?['open'] ?? ''}'.isNotEmpty) _asked('${phoneSays!['open']}');
    if (_met) {
      _told = '';
      _tell();
    }
  }

  /// What was made is the phone's to know, for its other players.
  Future<void> _finished() async {
    final news = mapsOf(await act('download_news'));
    if (news.isEmpty) return;
    final made = [for (final n in news) if (n['ok'] == true) ...(n['files'] as List).map((f) => '$f')];
    if (made.isNotEmpty) await here('scan', made);
    final failed = [for (final n in news) if (n['ok'] != true) n];
    if (failed.isNotEmpty) {
      say('${failed.first['title']}: ${failed.first['error']}');
    } else if (made.isNotEmpty) {
      // Of many, only the last one says so.
      _made += made.length;
      if (playing.underWay.$1 == 0) {
        say(_made == 1 ? 'Saved ${news.first['title']}' : 'Saved ${plural(_made, 'song')}');
        _made = 0;
      }
    }
    changed();
  }

  String _told = '';
  int _made = 0;

  /// Pages that have something of their own to press where the dock is.
  final hidden = ValueNotifier<bool>(false);

  /// What the player adds to it: the outline, and the line that is sung.
  Map<String, dynamic> Function() more = () => const {};

  /// When the music stops; told again only when it is moved.
  int _sleep = 0;
  int _sleepUntil() {
    final left = playing.sleepLeft;
    if (left == null) return _sleep = 0;
    final until = DateTime.now().millisecondsSinceEpoch + left * 1000;
    return (until - _sleep).abs() > 4000 ? _sleep = until : _sleep;
  }

  /// A button outside the app: on a widget or in a notification.
  Future<void> _pressed(String what) async {
    final t = playing.track;
    switch (what) {
      case 'toggle':
        await act(playing.playing ? 'pause' : 'resume');
      case 'next' || 'previous' || 'shuffle' || 'repeat':
        await act(what);
      case 'like':
        if (t != null) await like(t);
      case 'play_mix':
        final mixes = mapsOf(await act('mixes', {'offset': DateTime.now().timeZoneOffset.inSeconds}));
        if (mixes.isNotEmpty) await play(tracksOf(mixes.first['tracks']), 0, ('mix', '${mixes.first['key']}', '${mixes.first['title']}', ''));
      case 'sleep_plus':
        await act('sleep', {'to': 'plus'});
      case 'sleep_off':
        await act('sleep', {'to': 'off'});
      case 'saving_pause':
        await act('download_turn', {'to': 'pause'});
    }
  }

  /// The widgets and tiles outside the app, when something they show has changed.
  void _tell() {
    final t = playing.track;
    final share = playing.duration > 0 ? (playing.position / playing.duration * 40).round() / 40 : 0.0;
    final now = jsonEncode({
      'title': t?.title ?? '',
      'artist': t?.artist ?? '',
      'art': t?.art ?? '',
      'liked': t?.liked ?? false,
      'playing': playing.playing,
      'share': share,
      'accent': tone.value.accent.toARGB32(),
      'on': tone.value.onAccent.toARGB32(),
      'down': playing.underWay.$1,
      'done': (playing.underWay.$2 * 20).round() / 20,
      'sleep': _sleepUntil(),
      ...more(),
    });
    if (now == _told) return;
    _told = now;
    here('outside', now);
  }

  /// What the app was opened for, kept until there is a page to show it on.
  String _wanted = '';
  void Function(String what)? _ask;
  void _asked(String what) => _ask == null ? _wanted = what : _ask!(what);
  set onAsked(void Function(String what) f) {
    _ask = f;
    final what = _wanted;
    _wanted = '';
    if (what.isNotEmpty) WidgetsBinding.instance.addPostFrameCallback((_) => f(what));
  }

  bool _lost = false;

  /// What could not be read while there was no network is read when there is one.
  Future<void> network(String now) async {
    await act('network', {'wifi': now == 'wifi'});
    if (now != 'none' && _lost) changed();
    _lost = now == 'none';
  }

  Brightness _system = Brightness.dark;
  Future<void> look([Brightness? system]) async {
    _system = system ?? _system;
    if (!ready) return;
    try {
      final m = (await ask('look', {'dark': _system == Brightness.dark}) as Map).cast<String, dynamic>();
      tone.value = Tone({...m, 'still': m['still'] == true || _noMotion});
    } catch (_) {}
  }

  bool _noMotion = false;
  void noMotion(bool on) {
    if (on != _noMotion) {
      _noMotion = on;
      look();
    }
  }

  Future<dynamic> ask(String what, [Map<String, dynamic> more = const {}]) => Core.it.call(what, more);

  /// Do something whose only answer worth telling is that it failed.
  /// The sound was taken by another app (iPhone) and may not have been given back.
  bool _stale = false;
  /// Since when nothing has been heard (iPhone).
  DateTime? _quietSince = DateTime.now();
  static const _sounding = {'toggle', 'resume', 'play', 'select', 'next', 'previous'};

  Future<dynamic> act(String what, [Map<String, dynamic> more = const {}]) async {
    try {
      if (what == 'download') await here('store');
      // Before anything is to be heard again: the session taken back, the output opened anew.
      // Without it a song stood still after a video had played in another app.
      // The same after a long pause: iOS lets the session go while nothing plays, and
      // another app may have taken it without a word, so a press on the lock screen or in
      // Control Centre found a dead output.
      final idle = Platform.isIOS && !playing.playing && _quietSince != null && DateTime.now().difference(_quietSince!) > const Duration(seconds: 20);
      // The decks have an output of their own, which wants the session as well.
      final decks = what == 'decks_open' || what == 'decks_do' && (more['ask'] == 'play' || more['ask'] == 'mix');
      if (Platform.isIOS && what == 'decks_open') await (await AudioSession.instance).setActive(true);
      if ((_stale || idle) && _sounding.contains(what) || _stale && decks) {
        _stale = false;
        _quietSince = null;
        await (await AudioSession.instance).setActive(true);
        await Core.it.call('renew', const {});
      }
      return await Core.it.call(what, more);
    } catch (e) {
      say('$e');
      return null;
    }
  }

  /// Play songs, and remember what they are played from.
  Future<void> play(List<Track> tracks, [int index = 0, (String kind, String key, String title, String art)? from]) => steering.value != null
      // A computer is steered from here: what is chosen plays there.
      ? act('steer_do', {'ask': {'do': 'play', 'tracks': tracks, 'index': index}})
      : act('play', {'tracks': tracks, 'index': index, if (from != null) 'from': {'kind': from.$1, 'key': from.$2, 'title': from.$3, 'art': from.$4}});

  Future<void> like(Track t) async {
    final liked = await act('like', {'track': t});
    if (liked is bool) {
      t['liked'] = liked;
      liked ? say('Added to Liked Songs') : say('Removed from Liked Songs', 'Undo', () => like(t));
      changed();
    }
  }

  Future<void> set(String key, Object value) => setAll({key: value});
  Future<void> setAll(Map<String, dynamic> values) async {
    if (await act('set', {'values': values}) == null) return;
    final now = await act('settings');
    if (now is Map) settings = now.cast<String, dynamic>();
    notifyListeners();
    await look();
  }

  Future<void> keep(String key, Object value) async {
    if (await act('phone_set', {'values': {key: value}}) != null) {
      phone[key] = value;
      notifyListeners();
      await look();
    }
  }

  final _covers = <String, Future<String?>>{};

  /// A cover that only the player can fetch (a music server asks for a sign-in), as a file.
  Future<String?> cover(String art) => _covers[art] ??= ask('cover', {'art': art}).then((path) => path as String?, onError: (_) => null);

  static const _phone = MethodChannel('rillune');

  /// Something of the system's.
  Future<dynamic> here(String what, [dynamic more]) async {
    try {
      return await _phone.invokeMethod(what, more);
    } catch (_) {
      return null;
    }
  }

  /// A page, in the listener's browser.
  Future<void> browse(String link) async {
    if (link.startsWith('https://') && await here('open', link) != true) say('Nothing on this phone opens links.');
  }

  Future<void> share(String text) => here('share', text);
  Future<bool> mayReadMusic() async => await here('music') == true;
  Future<bool> install(String file) async => await here('install', file) == true;

  void changed() {
    libraryVersion++;
    notifyListeners();
  }

  /// [above] is how far from the bottom it is said, where that place is needed for something else.
  void say(String text, [String? action, VoidCallback? act, double? above]) => message.value = (text, action, act, above);
}

/// The lock screen, the notification and the buttons on a headset.
class Controls extends BaseAudioHandler with SeekHandler {
  Controls() {
    App.it.playing.addListener(_show);
  }
  String _last = '', _state = '';
  DateTime? _at;
  double _pos = 0;
  bool _ran = false;

  void _show() {
    final p = App.it.playing;
    final t = p.track;
    if (t == null) return;
    final now = '${t.id} ${p.duration.round()} ${t.liked} ${t.art}';
    if (now != _last) {
      _last = now;
      mediaItem.add(MediaItem(
        id: t.id,
        title: t.title,
        artist: t.artist,
        album: t.album,
        duration: Duration(milliseconds: (p.duration * 1000).round()),
        artUri: t.art.startsWith('http') ? Uri.tryParse(t.art) : t.art.startsWith('/') ? Uri.file(t.art) : null,
        rating: Rating.newHeartRating(t.liked),
      ));
    }
    // Android counts the seconds itself; it is told when something else changed.
    final state = '${p.playing} ${p.loading} ${p.shuffle} ${p.repeat} ${p.speed} $now';
    final expected = _at == null ? -9.0 : _pos + (_ran ? DateTime.now().difference(_at!).inMilliseconds / 1000 * p.speed : 0);
    if (state == _state && (p.position - expected).abs() < 1.5) return;
    _state = state;
    _ran = p.playing && !p.loading;
    _at = DateTime.now();
    _pos = p.position;
    playbackState.add(PlaybackState(
      controls: [
        MediaControl.custom(androidIcon: t.liked ? 'drawable/ic_liked' : 'drawable/ic_like', label: t.liked ? 'Liked' : 'Like', name: 'like'),
        MediaControl.skipToPrevious,
        p.playing ? MediaControl.pause : MediaControl.play,
        MediaControl.skipToNext,
        MediaControl.custom(androidIcon: 'drawable/ic_download', label: 'Download', name: 'download'),
      ],
      systemActions: const {MediaAction.seek, MediaAction.setShuffleMode, MediaAction.setRepeatMode, MediaAction.playFromMediaId, MediaAction.playFromSearch},
      // Up to Android 12, counted without Like and Download: naming one that is not there ends the app.
      androidCompactActionIndices: const [0, 1, 2],
      processingState: p.loading ? AudioProcessingState.buffering : AudioProcessingState.ready,
      playing: p.playing,
      updatePosition: Duration(milliseconds: (p.position * 1000).round()),
      speed: p.speed,
      shuffleMode: p.shuffle ? AudioServiceShuffleMode.all : AudioServiceShuffleMode.none,
      repeatMode: const [AudioServiceRepeatMode.none, AudioServiceRepeatMode.all, AudioServiceRepeatMode.one][p.repeat.clamp(0, 2)],
    ));
  }

  @override
  Future<void> play() => App.it.act('resume');
  @override
  Future<void> pause() => App.it.act('pause');
  @override
  Future<void> skipToNext() => App.it.act('next');
  @override
  Future<void> skipToPrevious() => App.it.act('previous');
  @override
  Future<void> seek(Duration position) => App.it.act('seek', {'to': position.inMilliseconds / 1000});
  @override
  Future<void> setShuffleMode(AudioServiceShuffleMode shuffleMode) => App.it.act('shuffle');
  @override
  Future<void> setRepeatMode(AudioServiceRepeatMode repeatMode) => App.it.act('repeat');
  @override
  Future<List<MediaItem>> getChildren(String parentMediaId, [Map<String, dynamic>? options]) => Car.it.children(parentMediaId);
  @override
  Future<List<MediaItem>> search(String query, [Map<String, dynamic>? extras]) => Car.it.search(query);
  @override
  Future<void> playFromMediaId(String mediaId, [Map<String, dynamic>? extras]) => _try(() => Car.it.play(mediaId));
  @override
  Future<void> playFromSearch(String query, [Map<String, dynamic>? extras]) => _try(() => Car.it.say(query));

  /// Nobody reads the app's own messages at the wheel.
  Future<void> _try(Future<void> Function() work) async {
    try {
      await work();
    } catch (e) {
      _state = '';
      playbackState.add(playbackState.value.copyWith(processingState: AudioProcessingState.error, errorMessage: '$e', errorCode: 1));
    }
  }

  @override
  Future<dynamic> customAction(String name, [Map<String, dynamic>? extras]) async {
    final t = App.it.playing.track;
    if (t == null) return;
    if (name == 'like') await App.it.like(t);
    if (name == 'download') await App.it.act('download', {'tracks': [t]});
  }

  @override
  Future<void> stop() async {
    await App.it.act('pause');
    await App.it.act('save');
    playbackState.add(PlaybackState(processingState: AudioProcessingState.idle));
    await super.stop();
  }

  @override
  Future<void> onTaskRemoved() async {
    if (!App.it.playing.playing) await stop();
  }
}
