/// The app, walked through by itself: for a machine nobody sits at. It says what it sees on
/// lines that begin with LOOK, and "LOOK shot name" where a picture is wanted.
///
///     flutter build ios --simulator --debug -t tool/look.dart
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rillune/app_state.dart';
import 'package:rillune/car.dart';
import 'package:rillune/main.dart' as app;

void say(String what) => stdout.writeln('LOOK $what');
Future<void> rest(num seconds) => Future<void>.delayed(Duration(milliseconds: (seconds * 1000).round()));

Future<void> shot(String name) async {
  say('shot $name');
  await rest(4);
}

int _finger = 900;
Future<void> touch(Offset from, [Offset? to]) async {
  final p = ++_finger, b = GestureBinding.instance;
  final end = to ?? from;
  b.handlePointerEvent(PointerAddedEvent(pointer: p, position: from));
  b.handlePointerEvent(PointerDownEvent(pointer: p, position: from));
  var at = from;
  for (var i = 1; i <= 12 && to != null; i++) {
    await rest(.016);
    final next = Offset.lerp(from, end, i / 12)!;
    b.handlePointerEvent(PointerMoveEvent(pointer: p, position: next, delta: next - at));
    at = next;
  }
  await rest(.06);
  b.handlePointerEvent(PointerUpEvent(pointer: p, position: end));
  await rest(1.2);
}

/// The middle of the first widget on the screen that says this.
Offset? find(bool Function(Widget) is_) {
  Offset? found;
  void look(Element e) {
    if (found != null) return;
    if (is_(e.widget)) {
      final box = e.renderObject;
      if (box is RenderBox && box.hasSize && box.attached) {
        final at = box.localToGlobal(box.size.center(Offset.zero));
        final view = WidgetsBinding.instance.platformDispatcher.views.first;
        final size = view.physicalSize / view.devicePixelRatio;
        if (at.dx > 0 && at.dy > 0 && at.dx < size.width && at.dy < size.height) {
          found = at;
          return;
        }
      }
    }
    e.visitChildren(look);
  }

  WidgetsBinding.instance.rootElement?.visitChildren(look);
  return found;
}

Future<bool> press(String text) async {
  final at = find((w) => w is Text && w.data == text || w is Semantics && w.properties.label == text);
  say(at == null ? 'nothing says "$text"' : 'press "$text" at ${at.dx.round()},${at.dy.round()}');
  if (at != null) await touch(at);
  return at != null;
}

Future<void> playing(String what) async {
  final a = App.it.playing.position;
  await rest(4);
  final p = App.it.playing;
  say('$what: "${p.track?.title}" ${p.track?['codec']} from ${a.toStringAsFixed(2)} to ${p.position.toStringAsFixed(2)} of ${p.duration.toStringAsFixed(1)}, playing ${p.playing}, loading ${p.loading}, "${p.status}"');
}

Future<void> walk() async {
  await rest(12);
  final view = WidgetsBinding.instance.platformDispatcher.views.first;
  say('screen ${view.physicalSize / view.devicePixelRatio} x${view.devicePixelRatio}, insets ${view.padding.top / view.devicePixelRatio} ${view.padding.bottom / view.devicePixelRatio}');
  say('phone says ${await App.it.here('output')}');
  await shot('1-welcome');
  await press('Skip');
  await rest(6);
  await shot('2-home');
  final here = await App.it.here('start') as Map?;
  say('folder ${here?['folder']} wifi ${here?['wifi']}');
  say('scan ${await App.it.ask('scan', {'paths': ['${here?['folder']}']})}');
  App.it.changed();
  await press('Library');
  await rest(1);
  await shot('3-library');
  final songs = tracksOf(await App.it.ask('songs_of', {'kind': 'local', 'key': ''}));
  say('songs ${songs.map((s) => '${s.title} (${s['codec']})').join(', ')}');
  for (final s in songs) {
    await App.it.ask('play', {'tracks': [s], 'index': 0});
    await rest(1.5);
    await playing('own');
  }
  await App.it.ask('seek', {'to': 12.0});
  await playing('after a jump to 12');
  final found = tracksOf(((await App.it.ask('find_whole', {'query': 'kevin macleod carefree', 'filter': 'All'})) as Map)['tracks']);
  say('found ${found.length}');
  if (found.isNotEmpty) {
    await App.it.ask('play', {'tracks': [found.first], 'index': 0});
    await rest(8);
    await playing('streamed');
  }
  await shot('4-playing');
  final size = view.physicalSize / view.devicePixelRatio;
  await touch(Offset(size.width * .35, size.height - view.padding.bottom / view.devicePixelRatio - 106));
  await rest(2);
  await shot('5-player');

  // An output that was taken away by a call is opened anew, and the song goes on.
  await App.it.act('renew');
  await playing('after renew');
  // What a car is told, and what it plays.
  for (final e in await Car.it.told('')) {
    final under = await Car.it.told('${e['id']}');
    say('car "${e['title']}" has ${under.length}: ${under.take(3).map((u) => '${u['title']}${u['plays'] == true ? '' : ' >'}').join(', ')}');
  }
  final first = (await Car.it.told(jsonEncode(const ['songs', 'local', '']))).where((e) => '${e['title']}' != 'Shuffle').firstOrNull;
  if (first != null) {
    say('car plays "${await Car.it.asked('${first['id']}')}"');
    await playing('from the car');
  }
  say('car now');
  await rest(100);
  say('done');
}

void main() {
  unawaited(app.main().catchError((Object e) => say('failed $e')));
  FlutterError.onError = (d) => say('error ${d.exceptionAsString().split('\n').first}');
  unawaited(walk().catchError((Object e, StackTrace s) => say('broken $e ${'$s'.split('\n').take(3).join(' | ')}')));
}
