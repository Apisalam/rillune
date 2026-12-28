/// The player core: four C functions that speak JSON (crates/rillune-mobile). Every call
/// is made on an isolate of its own, so nothing the network does can hold up a frame.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:ffi/ffi.dart';
import 'package:flutter/foundation.dart';

typedef _TextC = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _WaitC = Pointer<Utf8> Function(Uint64);
typedef _Wait = Pointer<Utf8> Function(int);
typedef _FreeC = Void Function(Pointer<Utf8>);
typedef _Free = void Function(Pointer<Utf8>);

/// What the core said went wrong, in words a listener can read.
class CoreError implements Exception {
  CoreError(this.message);
  final String message;
  @override
  String toString() => message;
}

class _Library {
  /// On an iPhone the core is part of the program itself.
  _Library() : _lib = Platform.isIOS ? DynamicLibrary.process() : DynamicLibrary.open('librillune_mobile.so');
  final DynamicLibrary _lib;
  late final _start = _lib.lookupFunction<_TextC, _TextC>('rl_start');
  late final _call = _lib.lookupFunction<_TextC, _TextC>('rl_call');
  late final _wait = _lib.lookupFunction<_WaitC, _Wait>('rl_wait');
  late final _free = _lib.lookupFunction<_FreeC, _Free>('rl_free');

  dynamic _taken(Pointer<Utf8> text) {
    if (text == nullptr) return null;
    final value = jsonDecode(text.toDartString());
    _free(text);
    return value;
  }

  dynamic _asked(_TextC function, String text) {
    final given = text.toNativeUtf8();
    final answer = _taken(function(given));
    calloc.free(given);
    if (answer is Map && answer['error'] != null) throw CoreError('${answer['error']}');
    return answer is Map ? answer['ok'] : null;
  }

  dynamic start(String dir) => _asked(_start, dir);
  dynamic call(String request) => _asked(_call, request);
  dynamic wait(int since) => _taken(_wait(since));
}

/// The work the core does for the app, on an isolate kept for it.
Future<void> _serve(SendPort out) async {
  final lib = _Library();
  final asked = ReceivePort();
  out.send(asked.sendPort);
  await for (final message in asked) {
    final (int id, String kind, String text) = message as (int, String, String);
    try {
      out.send((id, kind == 'start' ? lib.start(text) : lib.call(text), null));
    } catch (e) {
      out.send((id, null, '$e'));
    }
  }
}

/// What plays, pushed whenever it changes.
Future<void> _watch(SendPort out) async {
  final lib = _Library();
  var since = 0;
  while (true) {
    final state = lib.wait(since);
    if (state is Map) {
      final now = (state['version'] as num).toInt();
      // Nothing moves while a song is paused, so nothing needs drawing again.
      if (now != since || state['playing'] == true) out.send(state);
      since = now;
    } else {
      await Future<void>.delayed(const Duration(milliseconds: 200));
    }
  }
}

/// One line of isolates: quick things never wait behind the network.
class _Lane {
  SendPort? _to;
  final _waiting = <int, Completer<dynamic>>{};
  var _next = 0;
  int get busy => _waiting.length;

  Future<void> open() async {
    final from = ReceivePort();
    final ready = Completer<void>();
    from.listen((message) {
      if (message is SendPort) {
        _to = message;
        ready.complete();
      } else {
        final (int id, dynamic value, String? error) = message as (int, dynamic, String?);
        final waiter = _waiting.remove(id);
        error == null ? waiter?.complete(value) : waiter?.completeError(CoreError(error));
      }
    });
    await Isolate.spawn(_serve, from.sendPort);
    await ready.future;
  }

  Future<dynamic> ask(String kind, String text) {
    final to = _to;
    // Nothing is left waiting for an answer that cannot come: a lane counted busy for good
    // would never be chosen again.
    if (to == null) return Future.error(CoreError('Rillune has not started.'));
    final id = _next++;
    final answer = Completer<dynamic>();
    _waiting[id] = answer;
    to.send((id, kind, text));
    return answer.future;
  }
}

class Core {
  Core._();
  static final Core it = Core._();

  final _quick = _Lane();

  /// The searches stand in a line of their own. Each newer one ends the one before it, which
  /// is said past the line (`find_turn`), so that nothing ever waits there for an older one.
  final _finds = _Lane();
  static const _finding = {'find', 'find_more', 'find_page'};

  /// The words of a song do not wait for Home.
  final _slow = [_Lane(), _Lane(), _Lane()];
  final _states = StreamController<Map<String, dynamic>>.broadcast();
  Stream<Map<String, dynamic>> get states => _states.stream;

  static const _network = {'search', 'find_whole', 'rest', 'around', 'home', 'mixes', 'taste', 'page', 'radio', 'lyrics', 'translate', 'import', 'server', 'scan', 'stats', 'recap', 'recap_periods', 'recap_keep', 'words_card', 'dj_mix_rows', 'dj_set', 'dj_set_out', 'dj_set_back', 'decks_songs', 'update', 'update_get', 'cover', 'storage', 'clear', 'outline', 'playlist_ideas', 'come_back', 'front', 'songs_of', 'groups', 'computers', 'steer_open', 'steer_code', 'tidal_finish'};

  Future<void> start(String dir) async {
    await Future.wait([_quick.open(), _finds.open(), for (final lane in _slow) lane.open()]);
    await _quick.ask('start', dir);
    final from = ReceivePort();
    from.listen((state) => _states.add((state as Map).cast<String, dynamic>()));
    await Isolate.spawn(_watch, from.sendPort);
  }

  /// Answers in the core's place, in a test of the pages.
  @visibleForTesting
  Future<dynamic> Function(String what, Map<String, dynamic> more)? instead;

  Future<dynamic> call(String what, [Map<String, dynamic> more = const {}]) =>
      instead?.call(what, more) ??
      (_finding.contains(what) ? _finds : _network.contains(what) ? _slow.reduce((a, b) => b.busy < a.busy ? b : a) : _quick).ask('call', jsonEncode({'do': what, ...more}));
}
