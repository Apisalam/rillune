// The phone as a remote for a computer with Rillune on the same network: finding it, pairing
// it once with the code it shows, and the screen that steers it.
import 'dart:async';
import 'dart:io';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'app_state.dart';
import 'parts.dart';
import 'tone.dart';

/// The computer this phone steers now, if any: what is chosen on the phone plays there.
final ValueNotifier<Map?> steering = ValueNotifier(null);

String _phoneName() => Platform.isIOS ? 'iPhone' : 'Android phone';

/// Reach a computer; pair it with its code the first time; then open the screen that steers it.
Future<void> steerTo(BuildContext context, Map computer) async {
  final nav = Navigator.of(context);
  final answer = await App.it.ask('steer_open', {'address': '${computer['address']}', 'port': computer['port'], 'name': '${computer['name']}', 'phone': _phoneName()}).catchError((Object e) {
    App.it.say('$e');
    return null;
  });
  if (answer == null) return;
  if (answer == 'code') {
    if (!context.mounted) return;
    final ok = await _codeSheet(context, '${computer['name']}');
    if (ok != true) {
      await App.it.act('steer_close');
      return;
    }
  }
  steering.value = computer;
  HapticFeedback.mediumImpact();
  await nav.push(page(const SteerScreen()));
}

/// The code the computer shows, typed here. Wrong ones may be typed again a few times.
Future<bool?> _codeSheet(BuildContext context, String name) {
  final field = TextEditingController();
  var note = 'Rillune on $name shows six digits now.';
  // The box for the code goes when its sheet does, and is not left behind.
  return sheet<bool>(
    context,
    title: 'Pair with $name',
    (c) => StatefulBuilder(builder: (c, set) {
      Future<void> send() async {
        final code = field.text.replaceAll(RegExp(r'\D'), '');
        if (code.length != 6) return set(() => note = 'The code has six digits.');
        try {
          final got = await App.it.ask('steer_code', {'code': code});
          if (!c.mounted) return;
          if (got == 'steering') return Navigator.pop(c, true);
          if (got is Map) set(() => note = 'That was not it. ${got['wrong']} more tries.');
        } catch (e) {
          if (c.mounted) set(() => note = '$e');
        }
      }

      return Padding(
        padding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
        child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 12, children: [
          Text(note, style: c.tone.t2),
          Field(field, auto: true, onDone: (_) => send(), hint: '000 000', type: TextInputType.number),
          Big('Pair', send, on: true),
        ]),
      );
    }),
  ).whenComplete(field.dispose);
}

/// A computer typed in by its address, for a phone that cannot hear the network (an iPhone).
Future<void> steerByAddress(BuildContext context) async {
  final typed = await askName(context, 'The computer’s address', '', button: 'Connect');
  if (typed == null || !context.mounted) return;
  final parts = typed.trim().split(':');
  final port = parts.length > 1 ? int.tryParse(parts[1]) : null;
  if (port == null) return App.it.say('Type it as the computer shows it, with the number after the colon.');
  await steerTo(context, {'name': parts[0], 'address': parts[0], 'port': port});
}

/// The computers in Play on: those that said they are here, and those paired before.
class Computers extends StatefulWidget {
  const Computers({super.key});
  @override
  State<Computers> createState() => _ComputersState();
}

class _ComputersState extends State<Computers> {
  List<Map> found = [], known = [];
  bool looking = true;
  @override
  void initState() {
    super.initState();
    look();
  }

  Future<void> look() async {
    try {
      final got = await App.it.ask('computers', {'wait': 2500}) as Map;
      if (!mounted) return;
      setState(() {
        found = mapsOf(got['found']);
        known = mapsOf(got['known']).where((k) => !found.any((f) => f['address'] == k['address'])).toList();
        looking = false;
      });
    } catch (_) {
      if (mounted) setState(() => looking = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    Widget one(Map c, String note) => Entry('${c['name']}', note: note, lead: const Plate('computer', soft: false), onTap: () => steerTo(context, c));
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(22, 12, 22, 2),
        child: Row(children: [Expanded(child: Text('Your computers', style: t.h3)), if (looking) Text('Looking', style: t.t2)]),
      ),
      for (final c in found) one(c, 'Rillune ${c['version']} · steer it from here'),
      for (final c in known) one(c, 'Paired before'),
      if (!looking && found.isEmpty && known.isEmpty)
        Padding(
          padding: const EdgeInsets.fromLTRB(22, 6, 22, 4),
          child: Text('None found. In Rillune on the computer: Settings, Playing, “Your phone may steer this computer”.', style: t.t2),
        ),
      Entry('Add a computer by its address', note: 'As Rillune shows it in that setting', lead: const Plate('add', soft: false), onTap: () => steerByAddress(context)),
    ]);
  }
}

/// The phone steering the computer: what it plays, live, and its buttons.
class SteerScreen extends StatefulWidget {
  const SteerScreen({super.key});
  @override
  State<SteerScreen> createState() => _SteerState();
}

class _SteerState extends State<SteerScreen> {
  Map now = const {};
  Beat? every;
  double? dragging;

  @override
  void initState() {
    super.initState();
    read();
    every = Beat(const Duration(milliseconds: 500), read);
  }

  @override
  void dispose() {
    every?.end();
    super.dispose();
  }

  Future<void> read() async {
    final got = await App.it.ask('steer_now').catchError((_) => null);
    if (!mounted) return;
    if (got is Map && got['gone'] == true) {
      steering.value = null;
      App.it.say('The computer went away.');
      Navigator.maybePop(context);
      return;
    }
    if (got is Map) setState(() => now = got);
  }

  void ask(String what, [Map<String, dynamic> more = const {}]) {
    HapticFeedback.selectionClick();
    App.it.act('steer_do', {'ask': {'do': what, ...more}});
  }

  Future<void> leave() async {
    steering.value = null;
    await App.it.act('steer_close');
    if (mounted) Navigator.pop(context);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final size = MediaQuery.sizeOf(context);
    final art = math(math(size.width - 64, 320), size.height * .5);
    final duration = (now['duration'] as num? ?? 0).toDouble(), position = (now['position'] as num? ?? 0).toDouble();
    final playing = now['playing'] == true, name = '${steering.value?['name'] ?? now['host'] ?? 'the computer'}';
    final next = tracksOf(now['next']);
    return Material(
      color: t.page,
      child: SafeArea(
        child: ListView(padding: const EdgeInsets.fromLTRB(22, 8, 22, 24), children: [
          Row(children: [
            Tap('chevron-down', 'Close', () => Navigator.pop(context), size: 26),
            Expanded(child: Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 8, children: [Glyph('computer', size: 16, color: t.lit), Flexible(child: Text('Playing on $name', maxLines: 2, textAlign: TextAlign.center, textWidthBasis: TextWidthBasis.longestLine, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 14)))])),
            const SizedBox(width: 46),
          ]),
          const SizedBox(height: 14),
          Center(child: Cover('${now['thumbnail'] ?? ''}', size: art, radius: 28)),
          const SizedBox(height: 18),
          Text('${now['title'] ?? ''}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.big(26)),
          Text('${now['artist'] ?? ''}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.body.copyWith(color: t.muted, fontSize: 16)),
          const SizedBox(height: 14),
          Line(duration <= 0 ? 0 : ((dragging ?? position) / duration).clamp(0, 1).toDouble(), label: 'Place in the song', onChanged: (v) => setState(() => dragging = v * duration), onEnd: (v) {
            ask('seek', {'to': v * duration});
            setState(() => dragging = null);
          }),
          Row(children: [Text(clock(dragging ?? position), style: t.t2.merge(t.digits)), const Spacer(), Text(clock(duration), style: t.t2.merge(t.digits))]),
          const SizedBox(height: 8),
          Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
            Tap('shuffle', 'Shuffle', () => ask('shuffle'), size: 24, on: now['shuffle'] == true),
            Tap('previous', 'Previous', () => ask('previous'), size: 32, box: 60),
            Go(playing ? 'pause' : 'play-solid', playing ? 'Pause' : 'Play', () => ask('toggle'), box: 78, size: 34),
            Tap('next', 'Next', () => ask('next'), size: 32, box: 60),
            Tap('repeat', 'Repeat', () => ask('repeat'), size: 24, on: (now['repeat'] as num? ?? 0) > 0),
          ]),
          const SizedBox(height: 10),
          Row(spacing: 12, children: [
            Glyph('volume-low', size: 19, color: t.muted),
            Expanded(child: Line((now['volume'] as num? ?? .6).toDouble(), label: 'Volume of $name', onChanged: (v) => setState(() => now = {...now, 'volume': v}), onEnd: (v) => ask('volume', {'to': v}))),
            Glyph('volume', size: 19, color: t.muted),
          ]),
          const SizedBox(height: 14),
          Big('Play here instead', leave),
          if (next.isNotEmpty) ...[
            const SizedBox(height: 18),
            Text('Next there', style: t.h3),
            for (final s in next) Padding(padding: const EdgeInsets.symmetric(vertical: 6), child: Row(spacing: 12, children: [Cover(s.art, size: 44, radius: 10), Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1), Text(s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)]))])),
          ],
        ]),
      ),
    );
  }

  double math(double a, double b) => a < b ? a : b;
}
