import 'dart:async';

import 'package:audio_service/audio_service.dart';
import 'package:audio_session/audio_session.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'core.dart';

typedef Track = Map<String, dynamic>;

extension TrackWords on Track {
  String get id => '${this['id'] ?? ''}';
  String get title => '${this['title'] ?? ''}';
  String get artist => '${this['artist'] ?? ''}';
  String get album => '${this['album'] ?? ''}';

  /// A song's picture: from the service, or the one inside the file.
  String get art {
    final online = '${this['thumbnail'] ?? ''}';
    return online.isNotEmpty ? online : '${this['cover'] ?? ''}';
  }
  bool get liked => this['liked'] == true;
  double get seconds => (this['duration'] as num? ?? 0).toDouble();

  /// What the sound is: "FLAC 24/96", "AAC 131".
  String get quality {
    final codec = '${this['codec'] ?? ''}';
    if (codec.isEmpty) return '';
    final bits = (this['bit_depth'] as num? ?? 0).toInt(), rate = (this['sample_rate'] as num? ?? 0) / 1000;
    if (bits > 0 && rate > 0) return '$codec $bits/${rate % 1 == 0 ? rate.toInt() : rate}';
    final kbps = (this['bitrate'] as num? ?? 0).toInt();
    return kbps > 0 ? '$codec $kbps' : codec;
  }
}

List<Track> tracksOf(dynamic list) => [for (final t in (list as List? ?? const [])) (t as Map).cast<String, dynamic>()];

String clock(num seconds) {
  final s = seconds < 0 ? 0 : seconds.floor();
  final h = s ~/ 3600, m = s ~/ 60 % 60, r = '${s % 60}'.padLeft(2, '0');
  return h > 0 ? '$h:${'$m'.padLeft(2, '0')}:$r' : '$m:$r';
}

String plural(int n, String one) => n == 1 ? '1 $one' : '$n ${one}s';

/// What plays, as the core last said it, and where the song is by now.
class Playing extends ChangeNotifier {
  Map<String, dynamic> _s = const {};
  DateTime _at = DateTime.now();

  Track? get track => (_s['track'] as Map?)?.cast<String, dynamic>();
  bool get playing => _s['playing'] == true;
  bool get loading => _s['loading'] == true;
  bool get shuffle => _s['shuffle'] == true;
  bool get smart => _s['smart'] == true;
  int get repeat => (_s['repeat'] as num? ?? 0).toInt();
  int get index => (_s['index'] as num? ?? -1).toInt();
  double get duration => (_s['duration'] as num? ?? 0).toDouble();
  String get sleep => '${_s['sleep'] ?? ''}';
  int? get sleepLeft => (_s['sleep_left'] as num?)?.toInt();
  int? get sleepWhole => (_s['sleep_whole'] as num?)?.toInt();
  String get status => '${_s['status'] ?? ''}';
  double get position {
    final base = (_s['position'] as num? ?? 0).toDouble();
    final now = playing ? base + DateTime.now().difference(_at).inMilliseconds / 1000 : base;
    return duration > 0 ? now.clamp(0, duration) : now;
  }

  void take(Map<String, dynamic> s) {
    _s = s;
    _at = DateTime.now();
    notifyListeners();
  }
}

/// The app's one set of hands: every screen acts through this.
class App extends ChangeNotifier {
  App._();
  static final App it = App._();

  final playing = Playing();
  final message = ValueNotifier<String?>(null);

  /// Opens a page in the tab on show, under the mini player.
  void Function(Widget page) open = (_) {};
  Map<String, dynamic> settings = {};

  /// Raised when the library changed, so lists on show read it again.
  int libraryVersion = 0;

  Future<void> start(String dir) async {
    await Core.it.start(dir);
    Core.it.states.listen(playing.take);
    settings = (await Core.it.call('settings') as Map).cast<String, dynamic>();
    // What was bought or copied since the last time comes in by itself.
    unawaited(Core.it.call('scan').then((got) => got['added'] as int > 0 ? changed() : null, onError: (_) {}));
    final session = await AudioSession.instance;
    await session.configure(const AudioSessionConfiguration.music());
    var paused = false;
    session.interruptionEventStream.listen((e) {
      if (e.begin) {
        // A call or another player: step aside, and come back when it was only a call.
        paused = playing.playing;
        if (paused) act('pause');
      } else if (paused && e.type != AudioInterruptionType.unknown) {
        paused = false;
        act('resume');
      }
    });
    session.becomingNoisyEventStream.listen((_) => act('pause'));
    var was = false;
    playing.addListener(() {
      if (playing.playing && !was) session.setActive(true);
      was = playing.playing;
    });
  }

  Future<dynamic> ask(String what, [Map<String, dynamic> more = const {}]) => Core.it.call(what, more);

  /// Do something whose only answer worth telling is that it failed.
  Future<dynamic> act(String what, [Map<String, dynamic> more = const {}]) async {
    try {
      return await Core.it.call(what, more);
    } catch (e) {
      message.value = '$e';
      return null;
    }
  }

  Future<void> play(List<Track> tracks, [int index = 0]) => act('play', {'tracks': tracks, 'index': index});

  Future<void> like(Track t) async {
    final liked = await act('like', {'track': t});
    if (liked is bool) {
      t['liked'] = liked;
      say(liked ? 'Added to Liked Songs' : 'Removed from Liked Songs');
      changed();
    }
  }

  Future<void> set(String key, Object value) async {
    if (await act('set', {'values': {key: value}}) != null) {
      settings[key] = value;
      notifyListeners();
    }
  }

  final _covers = <String, Future<String?>>{};

  /// A cover that only the player can fetch (a music server asks for a sign-in), as a file.
  Future<String?> cover(String art) =>
      _covers[art] ??= ask('cover', {'art': art}).then((path) => path as String?, onError: (_) => null);

  static const _phone = MethodChannel('rillune');

  /// A page, in the listener's browser.
  Future<void> browse(String link) async {
    if (link.startsWith('https://') && await _phone.invokeMethod('open', link) != true) say('Nothing on this phone opens links.');
  }

  Future<bool> mayReadMusic() async => await _phone.invokeMethod('music') == true;
  Future<bool> install(String file) async => await _phone.invokeMethod('install', file) == true;

  void changed() {
    libraryVersion++;
    notifyListeners();
  }

  void say(String text) => message.value = text;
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
    final now = '${t.id} ${p.duration.round()} ${t.liked}';
    if (now != _last) {
      _last = now;
      mediaItem.add(MediaItem(
        id: t.id,
        title: t.title,
        artist: t.artist,
        album: t.album,
        duration: Duration(milliseconds: (p.duration * 1000).round()),
        artUri: t.art.startsWith('http') ? Uri.tryParse(t.art) : t.art.startsWith('/') ? Uri.file(t.art) : null,
      ));
    }
    // Android counts the seconds itself; it is told when something else changed.
    final state = '${p.playing} ${p.loading} $now';
    final expected = _at == null ? -9.0 : _pos + (_ran ? DateTime.now().difference(_at!).inMilliseconds / 1000 : 0);
    if (state == _state && (p.position - expected).abs() < 1.5) return;
    _state = state;
    _ran = p.playing;
    _at = DateTime.now();
    _pos = p.position;
    playbackState.add(PlaybackState(
      controls: [MediaControl.skipToPrevious, p.playing ? MediaControl.pause : MediaControl.play, MediaControl.skipToNext],
      systemActions: const {MediaAction.seek},
      androidCompactActionIndices: const [0, 1, 2],
      processingState: p.loading ? AudioProcessingState.buffering : AudioProcessingState.ready,
      playing: p.playing,
      updatePosition: Duration(milliseconds: (p.position * 1000).round()),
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
