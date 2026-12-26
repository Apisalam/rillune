import 'dart:async';
import 'dart:io' show Platform;
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'find.dart';
import 'imports.dart';
import 'parts.dart';
import 'settings.dart';
import 'sound.dart';
import 'tone.dart';

/// The first steps: four of them, each of which can wait.
class WelcomeScreen extends StatefulWidget {
  const WelcomeScreen({super.key, this.only = false});

  /// Only which artists they listen to, which can be told at any time.
  final bool only;
  @override
  State<WelcomeScreen> createState() => _WelcomeState();
}

class _WelcomeState extends State<WelcomeScreen> {
  int step = 0;
  final pages = PageController();
  int? local;
  bool looking = false;
  Map? server;
  List<Map> artists = [];
  final picked = <String>{};
  final words = TextEditingController();
  Timer? settle;
  int asked = 0;

  /// Why there are no artists to show: nothing yet, nothing found, or no way to them.
  bool looked = false, failed = false;

  @override
  void initState() {
    super.initState();
    read();
    find('');
  }

  @override
  void dispose() {
    settle?.cancel();
    pages.dispose();
    words.dispose();
    super.dispose();
  }

  Future<void> read() async {
    try {
      final got = await App.it.ask('library', {'kind': 'Local'});
      final accounts = await App.it.ask('accounts');
      if (mounted) {
        setState(() {
          local = (got['count'] as num).toInt();
          server = accounts['server'] as Map?;
        });
      }
    } catch (_) {}
  }

  Future<void> find(String text) async {
    final mine = ++asked;
    setState(() => failed = looked = false);
    try {
      final got = await App.it.ask('taste', {'query': text, 'country': country}) as Map;
      if (!mounted || mine != asked) return;
      setState(() {
        artists = mapsOf(got['cards']);
        looked = true;
        if (text.isEmpty && picked.isEmpty) picked.addAll((got['picked'] as List).map((e) => '$e'));
        // Whoever was picked before is there to be taken back.
        if (text.isEmpty) artists = [for (final p in picked) if (!artists.any((a) => a['title'] == p)) {'title': p, 'thumbnail': ''}, ...artists];
      });
    } catch (_) {
      if (mounted && mine == asked) setState(() => failed = looked = true);
    }
  }

  void to(int i) {
    setState(() => step = i);
    context.tone.moves ? pages.animateToPage(i, duration: const Duration(milliseconds: 460), curve: Tone.ease) : pages.jumpToPage(i);
  }

  Future<void> end() async {
    await App.it.act('taste_set', {'names': picked.toList()});
    if (widget.only) {
      if (mounted) Navigator.of(context).pop();
      App.it.changed();
      return;
    }
    await App.it.act('phone_set', {'values': {'welcomed': true, 'seen': version}});
    App.it.phone['welcomed'] = true;
    App.it.phone['seen'] = version;
    if (mounted) Navigator.of(context).pop();
    App.it.changed();
  }

  Widget _frame(Tone t, int n, String title, String note, Widget body, String next, VoidCallback tap) {
    // On its side a phone has room for the words in one line, and for what they are about.
    final flat = low(context);
    return Padding(
        padding: EdgeInsets.fromLTRB(24, flat ? 4 : 10, 24, flat ? 8 : 20),
        child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
          ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 48),
            child: Row(children: [
              if (!widget.only) for (var i = 0; i < 4; i++) Padding(padding: const EdgeInsets.only(right: 10), child: Opacity(opacity: i <= n ? 1 : .45, child: Moon(24, const [.3, .55, .8, .97][i], craters: false, glow: i == n))),
              const Spacer(),
              Press(onTap: widget.only ? () => Navigator.of(context).pop() : end, child: Padding(padding: const EdgeInsets.all(12), child: Text(widget.only ? 'Close' : 'Skip', style: t.t1.copyWith(color: t.muted)))),
            ]),
          ),
          SizedBox(height: flat ? 0 : 14),
          Semantics(header: true, child: flat ? Text(title.replaceAll('\n', ' '), maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: TextScaler.noScaling, style: t.big(24)) : Text(title, textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.15), style: t.big(40))),
          SizedBox(height: flat ? 0 : 6),
          Text(note, maxLines: flat ? 1 : null, overflow: flat ? TextOverflow.ellipsis : null, style: t.body.copyWith(fontSize: flat ? 14 : 16, color: t.muted)),
          SizedBox(height: flat ? 8 : 18),
          Expanded(child: body),
          SizedBox(height: flat ? 6 : 10),
          Big(next, tap, on: true, height: flat ? 48 : 58),
        ]),
      );
  }

  Widget _first(Tone t) {
    final size = MediaQuery.sizeOf(context), flat = low(context) && size.width > 560;
    final moon = LayoutBuilder(builder: (_, box) => Center(child: _Rise(child: Moon(math.min(box.maxHeight, box.maxWidth) * .95, .97))));
    final said = [
      // The two lines stay two, on the narrowest phone as well.
      FittedBox(fit: BoxFit.scaleDown, alignment: Alignment.centerLeft, child: Semantics(header: true, child: Text('Music, the\nway you like it', textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.1), style: t.big(flat ? 40 : 50).copyWith(color: Colors.white, height: 1.06)))),
      const SizedBox(height: 10),
      Text('Four short steps. Everything can be changed later.', style: t.body.copyWith(fontSize: 16, color: const Color(0xffd5d2e6))),
      SizedBox(height: flat ? 14 : 22),
      Big('Set it up', () => to(1), on: true, height: flat ? 52 : 60),
      Press(onTap: end, child: Padding(padding: const EdgeInsets.all(15), child: Text('Skip', textAlign: TextAlign.center, style: t.t1.copyWith(color: const Color(0xffd5d2e6))))),
    ];
    return Stack(children: [
        const Positioned.fill(child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [Color(0xff0a0a0f), Color(0xff1d1b2a), Color(0xff23222f), Color(0xff0b0b0c)], stops: [0, .52, .56, 1])))),
        const Positioned.fill(child: Stars(many: 60, until: .5)),
        // The moon's light on the water lies under the moon, and is left out where words stand there.
        Positioned.fill(child: Rill(light: size.height >= 760)),
        SafeArea(
          child: Padding(
            padding: EdgeInsets.fromLTRB(24, 14, 24, flat ? 6 : 20),
            child: flat ? Row(spacing: 24, children: [Expanded(child: moon), Expanded(child: Center(child: SingleChildScrollView(child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: said))))]) : Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
              Row(spacing: 12, children: [const Mark(size: 40), Text('Rillune', style: t.h2.copyWith(color: Colors.white))]),
              Expanded(child: moon),
              ...said,
            ]),
          ),
        ),
      ]);
  }

  Widget _look(Tone t) {
    final mode = '${App.it.settings['color_mode']}';
    return _frame(
        t,
        1,
        'Make it\nyours',
        'One accent for everything. It changes as you choose.',
        ListView(padding: EdgeInsets.zero, children: [
          Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 12, children: [
            Preview('Light', true, mode == 'Light', () => App.it.set('color_mode', 'Light')),
            Preview('Dark', false, mode == 'Dark', () => App.it.set('color_mode', 'Dark')),
            Preview('As the phone', null, mode != 'Light' && mode != 'Dark', () => App.it.set('color_mode', 'System')),
          ]),
          const SizedBox(height: 20),
          const AccentRow(),
          const SizedBox(height: 18),
          Container(
              decoration: BoxDecoration(color: t.tile, borderRadius: t.r(24)),
              child: Semantics(toggled: !kept('plain'), child: Entry('All the details', note: 'Light, shadows and motion', end: Flip(!kept('plain'), () => App.it.keep('plain', !kept('plain'))), onTap: () => App.it.keep('plain', !kept('plain'))))),
        ]),
        'Next',
        () => to(2));
  }

  Widget _music(Tone t) {
    Widget row(String icon, String name, String note, String act, bool done, VoidCallback tap) => Container(
          margin: const EdgeInsets.only(bottom: 9),
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(color: done ? t.box : t.tile, borderRadius: t.r(26)),
          child: Row(spacing: 14, children: [
            Plate(done ? 'check' : icon, size: 48, on: done),
            Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(name, style: t.t1.copyWith(color: done ? t.onBox : null)), Text(note, style: t.t2.copyWith(color: done ? t.onBox : null))])),
            Choice(act, onTap: tap, height: 42),
          ]),
        );
    return _frame(
        t,
        2,
        'Where is\nyour music?',
        'Each of these can wait. Searching and streaming work without any.',
        ListView(padding: EdgeInsets.zero, children: [
          row('phone', 'On this phone', looking ? 'Looking…' : (local ?? 0) > 0 ? '${plural(local!, 'song')} found' : 'Your own files', (local ?? 0) > 0 ? 'Again' : 'Find', (local ?? 0) > 0, () async {
            setState(() => looking = true);
            await findMusic();
            await read();
            if (mounted) setState(() => looking = false);
          }),
          row('link', 'A playlist link', 'Spotify, YouTube and others', 'Paste', false, () => Navigator.of(context).push(page(const ImportScreen()))),
          row('server', 'Your music server', server == null ? 'Navidrome, Jellyfin' : '${server!['user']}', server == null ? 'Sign in' : 'Change', server != null, () async {
            await Navigator.of(context).push(page<void>(const ServicesScreen()));
            await read();
          }),
        ]),
        'Next',
        () => to(3));
  }

  Widget _taste(Tone t) => _frame(
      t,
      3,
      'Who do you\nlisten to?',
      picked.isEmpty ? 'Pick a few, and your first mixes are ready.' : '${plural(picked.length, 'artist')} picked',
      Column(children: [
        Field(words, icon: 'search', hint: 'Find an artist', onChanged: (v) {
          settle?.cancel();
          settle = Timer(const Duration(milliseconds: 350), () => find(v.trim()));
        }),
        SizedBox(height: low(context) ? 8 : 14),
        Expanded(
          child: failed
              ? Nothing('The artists could not be fetched', 'Check the connection. You can also do this later, in Settings.', moon: .12, action: 'Try again', onTap: () => find(words.text.trim()))
              : looked && artists.isEmpty
              ? Nothing('Nobody of that name', 'Try it another way, or with fewer letters.', moon: .12)
              : artists.isEmpty
              ? const Waiting()
              : LayoutBuilder(builder: (_, box) {
                  final n = (box.maxWidth / 116).floor().clamp(3, 6), s = math.min((box.maxWidth - 12 * (n - 1)) / n - 14, 116.0);
                  return GridView.builder(
                    padding: const EdgeInsets.only(top: 6, bottom: 10),
                    gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(crossAxisCount: n, mainAxisExtent: s + 22 + 22 * math.max(1, MediaQuery.textScalerOf(context).scale(13) / 13), crossAxisSpacing: 12),
                    itemCount: artists.length,
                    itemBuilder: (_, i) {
                      final a = artists[i], name = '${a['title']}', on = picked.contains(name);
                      // A little up and down, as they would be thrown on a table.
                      final lift = const [0.0, 9.0, 3.0, 11.0, 1.0, 7.0][i % 6];
                      return Padding(
                        padding: EdgeInsets.only(top: lift),
                        child: Press(
                          on: on,
                          label: name,
                          haptic: true,
                          onTap: () => setState(() => on ? picked.remove(name) : picked.add(name)),
                          child: Column(children: [
                            Stack(clipBehavior: Clip.none, children: [
                              AnimatedContainer(duration: t.quick, padding: const EdgeInsets.all(3), decoration: BoxDecoration(shape: BoxShape.circle, border: Border.all(color: on ? t.accent : t.accent.withValues(alpha: 0), width: 3)), child: Cover('${a['thumbnail']}', size: s - 12, round: true, icon: 'artist')),
                              if (on) Positioned(right: 0, bottom: 0, child: Container(width: 30, height: 30, alignment: Alignment.center, decoration: BoxDecoration(color: t.accent, shape: BoxShape.circle), child: Glyph('check', size: 17, color: t.onAccent))),
                            ]),
                            const SizedBox(height: 5),
                            Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 13)),
                          ]),
                        ),
                      );
                    },
                  );
                }),
        ),
      ]),
      widget.only ? 'Done' : 'Start listening',
      end);

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it,
        builder: (context, _) {
          final t = context.tone;
          if (widget.only) return Material(color: t.page, child: Stack(children: [const Positioned(left: 0, right: 0, top: 0, child: Sky(height: 620)), SafeArea(child: _taste(t))]));
          return PopScope(
            canPop: step == 0,
            onPopInvokedWithResult: (popped, _) => popped ? null : to(step - 1),
            child: Material(
              color: step == 0 ? const Color(0xff0b0b0c) : t.page,
              child: PageView(
                controller: pages,
                physics: const NeverScrollableScrollPhysics(),
                children: [
                  _first(t),
                  for (final b in [_look, _music, _taste])
                    Stack(children: [
                      Positioned.fill(child: ColoredBox(color: t.page)),
                      const Positioned(left: 0, right: 0, top: 0, child: Sky(height: 620)),
                      SafeArea(child: b(t)),
                    ]),
                ],
              ),
            ),
          );
        },
      );
}

/// The moon comes up.
class _Rise extends StatelessWidget {
  const _Rise({required this.child});
  final Widget child;
  @override
  Widget build(BuildContext context) => !context.tone.moves
      ? child
      : TweenAnimationBuilder(
          tween: Tween(begin: 0.0, end: 1.0),
          duration: const Duration(milliseconds: 1700),
          curve: Curves.easeOutCubic,
          builder: (_, v, child) => Opacity(opacity: v, child: Transform.translate(offset: Offset(0, (1 - v) * 220), child: Transform.scale(scale: .86 + .14 * v, child: child))),
          child: child,
        );
}

/// The water under the moon.
class Rill extends StatefulWidget {
  const Rill({super.key, this.light = true});
  final bool light;
  @override
  State<Rill> createState() => _RillState();
}

class _RillState extends State<Rill> with SingleTickerProviderStateMixin {
  late final flow = AnimationController(vsync: this, duration: const Duration(seconds: 14));
  @override
  void dispose() {
    flow.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    t.moves ? (flow.isAnimating ? null : flow.repeat()) : flow.stop();
    return RepaintBoundary(child: CustomPaint(painter: _RillPainter(flow, t.accent, widget.light), size: Size.infinite));
  }
}

class _RillPainter extends CustomPainter {
  _RillPainter(this.flow, this.accent, this.light) : super(repaint: flow);
  final Animation<double> flow;
  final bool light;
  final Color accent;
  @override
  void paint(Canvas canvas, Size size) {
    final top = size.height * .53;
    for (var k = 0; k < 7; k++) {
      final y = top + 20 + k * k * size.height * .0064, a = 4.0 + k * 2, w = size.width / (1 + .25 * k), shift = (flow.value + k * .13) * 2 * math.pi * (k.isEven ? 1 : -1);
      final path = Path()..moveTo(0, size.height);
      for (var x = 0.0; x < size.width + 8; x += 8) {
        path.lineTo(x, y + a * math.sin(x / w * 2 * math.pi + shift));
      }
      path
        ..lineTo(size.width, size.height)
        ..close();
      canvas.drawPath(path, Paint()..color = accent.withValues(alpha: .045 + .006 * k));
    }
    if (!light) return;
    for (final (i, w) in const [128.0, 96.0, 64.0, 34.0].indexed) {
      final s = math.sin(flow.value * 2 * math.pi * 2 + i) * 8;
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromCenter(center: Offset(size.width / 2 + s, top + 12 + i * 16), width: w, height: 4), const Radius.circular(2)), Paint()..color = const Color(0xfff1ecff).withValues(alpha: .45 - i * .08));
    }
  }

  @override
  bool shouldRepaint(_RillPainter old) => old.accent != accent || old.light != light;
}

/// What is new, once after an update.
Future<void> whatIsNew(BuildContext context) => sheet<void>(context, (c) {
      final t = c.tone;
      Widget item(String icon, String name, String note) => Row(spacing: 14, children: [
            Plate(icon, size: 46),
            Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(name, style: t.t1), Text(note, style: t.t2)])),
          ]);
      return SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(22, 0, 22, 18),
        child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 14, children: [
          const Center(child: Moon(168, .92)),
          Column(children: [Text('Rillune $version', style: t.t2), Text('What is new', style: t.h1)]),
          if (App.it.phone['tidal_offered'] == true) item('tidal', 'TIDAL, with your subscription', 'Its artists, albums and playlists, and the whole song in TIDAL\'s app.'),
          item('equalizer', 'Automix', 'One song runs into the next in time, where the two fit. Turn it on in Settings.'),
          item('stats', 'The story of your month', 'What you played, card by card, and a playlist made of it.'),
          item('lyrics', 'Share the words', 'Choose lines of a song and keep them as a picture.'),
          if (Platform.isIOS) item('sync', 'Updates from the app', 'AltStore or SideStore puts the new version in place.'),
          item('offline', 'Rests when you pause', 'And keeps your place.'),
          const SizedBox(height: 2),
          Big('Start listening', () => Navigator.pop(c), on: true, height: 56),
        ]),
      );
    });
