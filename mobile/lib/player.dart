import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'dj_mix.dart';
import 'lyrics.dart';
import 'pages.dart';
import 'parts.dart';
import 'queue.dart';
import 'saving.dart';
import 'songs.dart';
import 'sound.dart';
import 'tone.dart';

/// What belongs to the song that plays: its outline and its words, asked for once.
class Now extends ChangeNotifier {
  Now._() {
    App.it.playing.addListener(_follow);
    App.it.more = () {
      final l = outline, w = words, at = w.synced ? w.at(App.it.playing.position) : -1;
      String line(int i) => i >= 0 && i < w.lines.length ? w.lines[i].$2 : '';
      return {
        if (l != null) 'tide': [for (var i = 0; i < 34; i++) l[i * l.length ~/ 34]],
        if (w.synced) ...{'before': line(at - 1), 'line': at < 0 ? '' : line(at), 'after': line(at + 1)},
      };
    };
  }
  static final it = Now._();
  String id = '';
  List<int>? outline;
  Words words = Words.none;
  Timer? _again;

  void _follow() {
    final t = App.it.playing.track;
    if (t == null) {
      id = '';
      _again?.cancel();
      return;
    }
    if (t.id == id) return;
    id = t.id;
    outline = null;
    words = Words.waiting;
    notifyListeners();
    _outline(t, 0);
    _words(t);
  }

  Future<void> _outline(Track t, int n) async {
    _again?.cancel();
    try {
      final got = await App.it.ask('outline', {'track': t});
      if (id != t.id) return;
      if (got is List) {
        outline = got.cast<int>();
        return notifyListeners();
      }
    } catch (_) {}
    // It is drawn when all of the song has arrived.
    if (id == t.id && n < 40) _again = Timer(Duration(seconds: n < 6 ? 2 : 6), () => _outline(t, n + 1));
  }

  void wordsAgain() {
    final t = App.it.playing.track;
    if (t == null || t.id != id) return;
    words = Words.waiting;
    notifyListeners();
    _words(t);
  }

  Future<void> _words(Track t) async {
    try {
      final got = Words.of(await App.it.ask('lyrics', {'track': t}) as Map);
      if (id != t.id) return;
      words = got;
    } catch (e) {
      if (id != t.id) return;
      // The core says both in words: that nobody has them, and that nobody could be reached.
      final none = '$e'.startsWith('No lyrics were found') || '$e'.contains('LRC file') || '$e' == 'Canceled';
      words = none ? Words.nothing : Words(const [], state: 'none', why: '$e');
    }
    notifyListeners();
    if (App.it.phone['translated'] == true) await translate();
  }

  Future<void> translate() async {
    final t = App.it.playing.track;
    if (t == null || words.lines.isEmpty || words.second != null) return;
    try {
      final got = await App.it.ask('translate', {'track': t});
      if (id != t.id) return;
      words = words.with_([for (final l in got as List) '$l']);
      notifyListeners();
    } catch (e) {
      if (id == t.id && App.it.phone['translated'] == true) {
        await App.it.keep('translated', false);
        App.it.say('$e');
      }
    }
  }

  Future<void> nudge(double by) async {
    final to = await App.it.act('nudge', {'id': id, 'by': by});
    if (to is num) {
      words = words.moved(to.toDouble());
      notifyListeners();
    }
  }
}

/// Redraws while a song plays, no more often than is seen.
class Moving extends StatelessWidget {
  Moving(Widget Function(BuildContext) builder, {super.key, this.fps = 20}) : builder = ((_, tick) => ListenableBuilder(listenable: tick, builder: (context, _) => builder(context)));

  /// For what can draw itself again when it is told to, without being built again.
  const Moving.drawn(this.builder, {super.key, this.fps = 20});
  final Widget Function(BuildContext, ValueListenable<int> tick) builder;
  final int fps;
  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it.playing.turned,
        builder: (context, _) => Pace(on: App.it.playing.playing, fps: context.tone.moves ? fps : 3, builder: builder),
      );
}

/// Where the song is, in minutes and seconds. It is built again when the second changes, in a
/// place as wide as its longest time, so nothing round it has to move or be laid out again.
class Clock extends StatefulWidget {
  const Clock(this.tick, {super.key});
  final Listenable tick;
  @override
  State<Clock> createState() => _ClockState();
}

class _ClockState extends State<Clock> {
  String get now => clock(App.it.playing.position);
  late String shown = now;
  void check() => now == shown ? null : setState(() => shown = now);
  @override
  void initState() {
    super.initState();
    widget.tick.addListener(check);
  }

  @override
  void didUpdateWidget(Clock old) {
    super.didUpdateWidget(old);
    shown = now;
    if (old.tick == widget.tick) return;
    old.tick.removeListener(check);
    widget.tick.addListener(check);
  }

  @override
  void dispose() {
    widget.tick.removeListener(check);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, style = t.t2.merge(t.digits), whole = clock(App.it.playing.duration);
    return Stack(children: [
      ExcludeSemantics(child: Opacity(opacity: 0, child: Text((whole.length < shown.length ? shown : whole).replaceAll(RegExp(r'\d'), '0'), maxLines: 1, style: style))),
      Positioned.fill(child: Text(shown, maxLines: 1, softWrap: false, overflow: TextOverflow.visible, style: style)),
    ]);
  }
}

void openPlayer(BuildContext context, {bool words = false}) => Navigator.of(context, rootNavigator: true).push(PlayerRoute(words: words));

/// Comes up from the dock, and goes down with the finger.
class PlayerRoute extends PageRoute<void> {
  PlayerRoute({this.words = false}) : super(settings: const RouteSettings(name: 'player'));
  final bool words;
  @override
  Color? get barrierColor => null;
  @override
  String? get barrierLabel => null;
  @override
  bool get maintainState => true;
  @override
  bool get opaque => true;
  @override
  Duration get transitionDuration => Duration(milliseconds: App.it.tone.value.moves ? 420 : 0);
  @override
  Duration get reverseTransitionDuration => Duration(milliseconds: App.it.tone.value.moves ? 320 : 0);
  @override
  Widget buildPage(BuildContext context, Animation<double> a, Animation<double> b) => PlayerScreen(words: words, route: this);
  @override
  Widget buildTransitions(BuildContext context, Animation<double> animation, Animation<double> secondaryAnimation, Widget child) => AnimatedBuilder(
        animation: animation,
        child: child,
        builder: (_, child) {
          final v = _held ? animation.value : Tone.ease.transform(animation.value);
          return FractionalTranslation(translation: Offset(0, 1 - v), child: ClipRRect(borderRadius: BorderRadius.circular(v > .995 ? 0 : 40), child: child));
        },
      );
  bool _held = false;
  double get up => controller?.value ?? 1;
  void pull(double by, double height) {
    _held = true;
    controller!.value -= by / height;
  }

  void let(double speed) {
    if (controller!.value < .78 || speed > 900) {
      navigator?.pop();
    } else {
      controller!.animateTo(1, duration: const Duration(milliseconds: 220), curve: Curves.easeOut).then((_) => _held = false);
    }
  }
}

class PlayerScreen extends StatefulWidget {
  const PlayerScreen({super.key, this.words = false, this.route});
  final bool words;
  final PlayerRoute? route;
  @override
  State<PlayerScreen> createState() => _PlayerState();
}

class _PlayerState extends State<PlayerScreen> {
  final p = App.it.playing;
  late bool words = widget.words;
  PageController covers = PageController();
  List<Track> queue = const [];
  String order = '';
  bool mine = false;

  @override
  void initState() {
    super.initState();
    p.turned.addListener(follow);
    Now.it.addListener(redraw);
    follow();
  }

  @override
  void dispose() {
    p.turned.removeListener(follow);
    Now.it.removeListener(redraw);
    covers.dispose();
    super.dispose();
  }

  void redraw() => mounted ? setState(() {}) : null;

  Future<void> follow() async {
    final now = '${p.track?.id} ${p.index} ${p.length} ${p.shuffle}';
    if (now != order) {
      order = now;
      final got = tracksOf(await App.it.act('queue'));
      if (!mounted) return;
      setState(() => queue = got);
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!covers.hasClients || p.index < 0) return;
        mine = true;
        final far = (covers.page ?? 0) - p.index;
        if (far.abs() > 1.5 || !App.it.tone.value.moves || far == 0) {
          covers.jumpToPage(p.index);
          mine = false;
        } else {
          covers.animateToPage(p.index, duration: const Duration(milliseconds: 420), curve: Tone.ease).then((_) => mine = false);
        }
      });
    } else if (mounted) {
      setState(() {});
    }
  }

  /// The words, or the covers: these begin with the song that is on, and not with the first.
  void turn(bool to) => setState(() {
        if (!to) {
          final old = covers;
          covers = PageController(initialPage: p.index < 0 ? 0 : p.index);
          // What fades out still holds on to it.
          Future<void>.delayed(const Duration(seconds: 2), old.dispose);
        }
        words = to;
      });

  /// A cover that was swiped away is a song that was.
  void swiped(int i) {
    if (mine || i == p.index || queue.isEmpty) return;
    HapticFeedback.selectionClick();
    App.it.act(i == p.index + 1 ? 'next' : 'select', {'index': i});
  }

  bool? lay;

  Widget _covers(Tone t, double s) => SizedBox(
        height: s + 12,
        child: Stack(alignment: Alignment.center, clipBehavior: Clip.none, children: [
          IgnorePointer(
            child: AnimatedScale(
              scale: p.playing ? 1.05 : .92,
              duration: t.moves ? const Duration(milliseconds: 1200) : Duration.zero,
              curve: Curves.easeInOut,
              child: SizedBox.square(dimension: s, child: Halo(p.track?.art ?? '', size: s * .96, strength: .62)),
            ),
          ),
          AnimatedScale(
            scale: p.playing ? 1 : .94,
            duration: t.moves ? const Duration(milliseconds: 500) : Duration.zero,
            curve: Tone.ease,
            child: queue.isEmpty
                ? _one(t, p.track?.art ?? '', s)
                : PageView.builder(
                    controller: covers,
                    clipBehavior: Clip.none,
                    itemCount: queue.length,
                    onPageChanged: swiped,
                    itemBuilder: (_, i) => Center(child: Press(onTap: () => turn(true), label: 'Cover. Press for the words.', child: _one(t, i == p.index ? (p.track?.art ?? '') : queue[i].art, s))),
                  ),
          ),
        ]),
      );
  Widget _one(Tone t, String art, double s) => DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(34), boxShadow: t.shadow()), child: Cover(large(art), size: s, radius: 34));

  Widget _tide() => ListenableBuilder(
        listenable: Now.it,
        builder: (context, _) => Moving.drawn((context, tick) {
          final t = context.tone;
          return Column(mainAxisSize: MainAxisSize.min, spacing: 6, children: [
            Tide(levels: Now.it.outline, share: () => p.share, tick: tick, height: 54, live: p.playing && !p.loading, onSeek: (v) => App.it.act('seek', {'to': v * p.duration}), label: (v) => clock(v * p.duration)),
            Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 8, children: [
              Clock(tick),
              // Said in full: half a sentence helps nobody.
              Expanded(child: Text(p.status.isNotEmpty && !p.playing ? p.status : '', textAlign: TextAlign.center, maxLines: 4, overflow: TextOverflow.ellipsis, style: t.t2)),
              Text(clock(p.duration), style: t.t2.merge(t.digits)),
            ]),
          ]);
        }),
      );

  Widget _transport(Tone t) => LayoutBuilder(builder: (_, box) => FittedBox(fit: BoxFit.scaleDown, child: SizedBox(width: math.max(box.maxWidth, 296), child: _buttons(t))));

  Widget _buttons(Tone t) => Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
        Tap(p.smart ? 'smart-shuffle' : 'shuffle', p.smart ? 'Smart Shuffle' : 'Shuffle', () {
          HapticFeedback.selectionClick();
          App.it.act('shuffle');
        }, size: 24, on: p.shuffle),
        Tap('previous', 'Previous', () => App.it.act('previous'), size: 32, box: 60),
        Go(p.playing ? 'pause' : 'play-solid', p.playing ? 'Pause' : 'Play', () => App.it.act('toggle'), box: 78, size: 34, child: p.loading ? IgnorePointer(child: _Dots(color: t.onAccent)) : AnimatedSwitcher(duration: t.quick, transitionBuilder: (c, a) => ScaleTransition(scale: a, child: c), child: Glyph(p.playing ? 'pause' : 'play-solid', key: ValueKey(p.playing), size: 34, color: t.onAccent))),
        Tap('next', 'Next', () => App.it.act('next'), size: 32, box: 60),
        Tap(p.repeat == 2 ? 'repeat-one' : 'repeat', const ['Repeat', 'Repeat the queue', 'Repeat the song'][p.repeat.clamp(0, 2)], () {
          HapticFeedback.selectionClick();
          App.it.act('repeat');
        }, size: 24, on: p.repeat > 0),
      ]);

  Widget _tools(Tone t) {
    final there = p.elsewhere;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      decoration: BoxDecoration(gradient: t.barFill, borderRadius: BorderRadius.circular(30), border: Border.all(color: t.edge)),
      child: Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
        if (there != null)
          Flexible(child: Choice('${there['name']}', icon: 'speaker', on: true, soft: true, height: 44, onTap: () => playOnSheet(context)))
        else
          Tap('devices', 'Play on', () => playOnSheet(context), size: 23),
        Tap('equalizer', 'Sound', () => soundSheet(context), size: 23),
        Tap('moon', p.sleep.isEmpty ? 'Sleep timer' : 'Sleep timer, ${p.sleep}', () => Navigator.of(context).push(page(const SleepScreen())), on: p.sleep.isNotEmpty),
        Tap('lyrics', 'Lyrics', () => turn(!words), size: 23, on: words),
        Tap('queue', 'Queue', () => queueSheet(context), size: 23),
      ]),
    );
  }

  Widget _there(Tone t, Map there) => Row(spacing: 12, children: [
        Glyph('volume-low', size: 19, color: t.muted),
        Expanded(child: Line((there['volume'] as num? ?? .4).toDouble(), onChanged: (v) => App.it.act('volume_there', {'to': v}), label: 'Volume of ${there['name']}')),
        Glyph('volume', size: 19, color: t.muted),
      ]);

  Widget _words(Tone t) => GestureDetector(
        onTap: () => Navigator.of(context).push(page(const LyricsScreen())),
        behavior: HitTestBehavior.translucent,
        child: LyricsView(compact: true, onFull: () => Navigator.of(context).push(page(const LyricsScreen()))),
      );

  Widget _title(Tone t, Track s) => Row(children: [
        Expanded(
          // The artist's line alone is too low for a finger: the name of the song above it leads there too.
          child: Press(
            onTap: s.artist.isEmpty ? null : () => App.it.open(Place.artist(s.artist.split(', ').first)),
            small: .985,
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.big(27).copyWith(height: 1.2)),
              Text(s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.body.copyWith(fontSize: 16, color: t.muted)),
            ]),
          ),
        ),
        if (s.savable) Tap('download', 'Download', () => saveSheet(context, s), size: 23),
        Heart(s, size: 25),
      ]);

  /// The line that is sung, below everything.
  Widget _line(Tone t) => Press(
        onTap: () => Navigator.of(context).push(page(const LyricsScreen())),
        label: 'Lyrics, full screen',
        small: .98,
        child: Column(mainAxisAlignment: MainAxisAlignment.center, children: [
          Container(width: 34, height: 4, decoration: BoxDecoration(color: t.high, borderRadius: BorderRadius.circular(2))),
          const SizedBox(height: 8),
          SizedBox(height: 28, width: double.infinity, child: Moving((_) => SungLine(), fps: 8)),
        ]),
      );

  @override
  Widget build(BuildContext context) {
    final t = context.tone, s = p.track;
    if (s == null) return Material(color: t.page, child: SafeArea(child: Column(children: [Head('', icon: 'chevron-down'), const Expanded(child: Nothing('Nothing plays', 'Pick a song, and it stands here.', moon: .1))])));
    final media = MediaQuery.of(context), size = media.size, lying = size.width > size.height;
    // Turned the other way, the covers are another list, and begin at the first one again.
    if (lying != lay) {
      lay = lying;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!covers.hasClients || p.index < 0 || covers.page?.round() == p.index) return;
        mine = true;
        covers.jumpToPage(p.index);
        mine = false;
      });
    }
    final there = p.elsewhere, lost = there != null && there['stage'] == 'lost';
    final head = Row(children: [
      Tap('chevron-down', 'Close', () => Navigator.pop(context), size: 26),
      if (p.mix case final Map mix)
        // The next song is near: it says so where the source stands, and leads to the mix.
        Expanded(
          child: Press(
            label: '${mix['running'] == true ? 'Going' : 'Goes'} into ${mix['new']}. The mix',
            onTap: () => openMix(context),
            child: SizedBox(
              height: finger,
              child: Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 8, children: [
                Glyph('spark', size: 16, color: t.lit),
                Flexible(child: Text('${mix['running'] == true ? 'Going' : 'Goes'} into ${mix['new']}', maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 14, color: t.lit))),
              ]),
            ),
          ),
        )
      else Expanded(
        child: Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 8, children: [
          if (s.source == 'TIDAL') Glyph('tidal', size: 16, color: tidalInk(t)) else Container(width: 8, height: 8, decoration: BoxDecoration(color: t.accent, shape: BoxShape.circle)),
          Flexible(child: Text(s.place, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1.copyWith(fontSize: 14))),
          if (s.quality.isNotEmpty)
            Container(padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 2), decoration: BoxDecoration(color: t.box, borderRadius: BorderRadius.circular(10)), child: Text(s.quality, textScaler: TextScaler.noScaling, style: t.h3.copyWith(fontSize: 11, height: 1.3, fontWeight: FontWeight.w700, color: t.onBox))),
        ]),
      ),
      Tap('more', 'More', () => songMenu(context, s, playing: true)),
    ]);
    final route = widget.route;
    Widget pulled(Widget child) => route == null || !t.moves
        ? child
        : GestureDetector(
            behavior: HitTestBehavior.translucent,
            onVerticalDragUpdate: (d) => route.pull(d.delta.dy, size.height),
            onVerticalDragEnd: (d) {
              if (d.velocity.pixelsPerSecond.dy < -700 && route.up > .97) {
                Navigator.of(context).push(page(const LyricsScreen()));
              }
              route.let(d.velocity.pixelsPerSecond.dy);
            },
            child: child,
          );
    final body = lying
        ? Padding(
            padding: const EdgeInsets.fromLTRB(26, 10, 26, 12),
            child: Row(spacing: 32, children: [
              SizedBox(width: math.min(size.height - media.padding.vertical - 40, size.width * .42), child: LayoutBuilder(builder: (_, box) => _covers(t, math.min(box.maxWidth - 8, box.maxHeight - 24)))),
              Expanded(
                // Where it plays from (TIDAL's preview says so) and More, turned on its side too.
                child: Column(children: [
                  head,
                  _title(t, s),
                  const SizedBox(height: 8),
                  Expanded(child: LyricsView(compact: true, size: 21)),
                  _tide(),
                  SizedBox(height: 70, child: FittedBox(fit: BoxFit.scaleDown, child: SizedBox(width: 420, child: _transport(t)))),
                ]),
              ),
            ]),
          )
        // Worked out from the screen, which it always fills. In a LayoutBuilder every word that is
        // lit would have the whole player laid out and drawn again.
        : Builder(builder: (_) {
            final box = Size(size.width - media.padding.horizontal, size.height - media.padding.vertical);
            // What is below the cover has its own height; the cover takes the rest.
            final scale = media.textScaler.scale(14) / 14;
            final below = 48 + 60 * scale + 84 + 78 + 60 + (there != null ? 48 : 0) + 6 * 14;
            final room = box.height - below;
            final line = room > 330 && Now.it.words.synced;
            final s_ = math.min(box.width - 48, room - (line ? 76 : 20)).clamp(90.0, 560.0);
            return Padding(
              padding: const EdgeInsets.fromLTRB(24, 6, 24, 10),
              child: Column(children: [
                Padding(padding: EdgeInsets.zero, child: Transform.translate(offset: Offset.zero, child: head)),
                const Spacer(),
                SizedBox(
                  height: s_ + 12,
                  child: AnimatedSwitcher(duration: t.calm, child: words ? KeyedSubtree(key: const ValueKey('words'), child: _words(t)) : KeyedSubtree(key: const ValueKey('cover'), child: _covers(t, s_))),
                ),
                const Spacer(),
                _title(t, s),
                const SizedBox(height: 12),
                _tide(),
                const SizedBox(height: 8),
                _transport(t),
                if (there != null && !lost) _there(t, there),
                const SizedBox(height: 10),
                _tools(t),
                if (line) SizedBox(height: 62, child: _line(t)) else const SizedBox(height: 4),
              ]),
            );
          });
    return Material(
      color: t.page,
      child: Stack(children: [
        Positioned(left: 0, right: 0, top: 0, child: Sky(height: math.min(size.height, 660))),
        SafeArea(child: pulled(body)),
      ]),
    );
  }
}

/// A heart that fills.
class Heart extends StatelessWidget {
  const Heart(this.song, {super.key, this.size = 22, this.box = finger});
  final Track song;
  final double size, box;
  @override
  Widget build(BuildContext context) {
    final t = context.tone, on = song.liked;
    return Press(
      label: on ? 'Liked' : 'Like',
      on: on,
      small: .8,
      haptic: true,
      onTap: () => App.it.like(song),
      child: SizedBox.square(
        dimension: box,
        child: Center(
          child: AnimatedSwitcher(
            duration: t.calm,
            switchInCurve: Curves.elasticOut,
            switchOutCurve: Curves.easeIn,
            transitionBuilder: (c, a) => ScaleTransition(scale: a, child: c),
            child: Glyph(on ? 'liked' : 'like', key: ValueKey(on), size: size, color: on ? t.lit : t.text),
          ),
        ),
      ),
    );
  }
}

class _Dots extends StatefulWidget {
  const _Dots({required this.color});
  final Color color;
  @override
  State<_Dots> createState() => _DotsState();
}

class _DotsState extends State<_Dots> with SingleTickerProviderStateMixin {
  late final a = AnimationController(vsync: this, duration: const Duration(milliseconds: 900));
  @override
  void dispose() {
    a.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final moves = context.tone.moves;
    moves ? (a.isAnimating ? null : a.repeat()) : a.stop();
    return AnimatedBuilder(
      animation: a,
      builder: (_, _) => Row(mainAxisSize: MainAxisSize.min, spacing: 5, children: [
        for (var i = 0; i < 3; i++) Opacity(opacity: moves ? .35 + .65 * math.max(0, math.sin((a.value - i * .16) * 2 * math.pi)) : .8, child: Container(width: 8, height: 8, decoration: BoxDecoration(color: widget.color, shape: BoxShape.circle))),
      ]),
    );
  }
}

// ------------------------------------------------------------------------ the dock

/// What plays and the three places: one object that floats over the pages.
class Dock extends StatelessWidget {
  const Dock({super.key, required this.tab, required this.onTab});
  final int tab;
  final void Function(int) onTab;
  static const places = [('home', 'Home'), ('search', 'Search'), ('library', 'Library')];

  @override
  Widget build(BuildContext context) {
    final t = context.tone, big = wide(context);
    final media = MediaQuery.of(context);
    Widget place(int i) {
      final on = i == tab, ink = on ? t.onBox : t.muted;
      return Press(
        label: places[i].$2,
        on: on,
        pick: true,
        onTap: () {
          if (!on) HapticFeedback.selectionClick();
          onTap(i);
        },
        child: AnimatedContainer(
          duration: t.calm,
          curve: Tone.ease,
          height: finger,
          alignment: Alignment.center,
          decoration: BoxDecoration(color: on ? t.box : t.box.withValues(alpha: 0), borderRadius: BorderRadius.circular(finger / 2)),
          child: Row(mainAxisAlignment: MainAxisAlignment.center, children: [
            Glyph(places[i].$1, size: 22, color: ink),
            AnimatedSize(duration: t.calm, curve: Tone.ease, child: on ? Padding(padding: const EdgeInsets.only(left: 9), child: Text(places[i].$2, maxLines: 1, textScaler: media.textScaler.clamp(maxScaleFactor: 1.2), style: t.t1.copyWith(fontSize: 14, color: ink))) : const SizedBox()),
          ]),
        ),
      );
    }

    return Stack(alignment: Alignment.bottomCenter, children: [
      IgnorePointer(child: Container(height: dockRoom(context) + 46, decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.page.withValues(alpha: 0), t.page.withValues(alpha: .86), t.page], stops: const [0, .52, 1])))),
      Container(
        margin: EdgeInsets.fromLTRB(10, 0, 10, math.max(media.viewPadding.bottom, 12)),
        constraints: BoxConstraints(maxWidth: big ? double.infinity : 560),
        padding: const EdgeInsets.all(6),
        decoration: BoxDecoration(color: t.barEnd, gradient: t.barFill, borderRadius: t.r(32), border: Border.all(color: t.edge), boxShadow: t.shadow()),
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          const _Mini(),
          if (!big)
            Padding(
              padding: const EdgeInsets.fromLTRB(2, 2, 2, 0),
              child: LayoutBuilder(builder: (_, box) {
                final one = box.maxWidth / 3.6;
                return Row(children: [for (var i = 0; i < 3; i++) AnimatedContainer(duration: t.calm, curve: Tone.ease, width: i == tab ? one * 1.6 : one, child: place(i))]);
              }),
            ),
        ]),
      ),
    ]);
  }

  void onTap(int i) => onTab(i);
}

class _Mini extends StatefulWidget {
  const _Mini();
  @override
  State<_Mini> createState() => _MiniState();
}

class _MiniState extends State<_Mini> {
  double pulled = 0;
  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it.playing.turned,
        builder: (context, _) {
          final t = context.tone, p = App.it.playing, s = p.track, big = wide(context);
          if (s == null) return const SizedBox.shrink();
          final there = p.elsewhere;
          final scaler = MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.2);
          final about = Column(mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, children: [
            Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: scaler, style: t.t1),
            if (there != null)
              Row(spacing: 5, children: [Glyph('speaker', size: 13, color: t.lit), Flexible(child: Text(there['stage'] == 'starting' ? 'Connecting to ${there['name']}' : '${there['name']}', maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: scaler, style: t.t2.copyWith(color: t.lit, fontWeight: FontWeight.w600)))])
            else
              Text(p.status.isNotEmpty && !p.playing ? p.status : s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, textScaler: scaler, style: t.t2),
          ]);
          // A swipe to the next song is not there for whoever listens to the screen: the same, as actions.
          return Semantics(
            customSemanticsActions: {
              const CustomSemanticsAction(label: 'Next song'): () => App.it.act('next'),
              const CustomSemanticsAction(label: 'Previous song'): () => App.it.act('previous'),
            },
            child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: () => openPlayer(context),
            onHorizontalDragUpdate: (d) => setState(() => pulled = (pulled + d.delta.dx).clamp(-110, 110)),
            onHorizontalDragEnd: (d) {
              final far = pulled, fast = d.velocity.pixelsPerSecond.dx;
              if (far < -46 || fast < -700) {
                HapticFeedback.lightImpact();
                App.it.act('next');
              } else if (far > 46 || fast > 700) {
                HapticFeedback.lightImpact();
                App.it.act('previous');
              }
              setState(() => pulled = 0);
            },
            onVerticalDragEnd: (d) => d.velocity.pixelsPerSecond.dy < -300 ? openPlayer(context) : null,
            child: SizedBox(
              height: 64,
              child: Row(children: [
                const SizedBox(width: 4),
                Moving((_) => Ring(p.share, size: 54, child: Cover(s.art, size: 44, round: true)), fps: 4),
                const SizedBox(width: 12),
                Expanded(
                  flex: 3,
                  child: ClipRect(
                    child: AnimatedSlide(
                      offset: Offset(pulled / 300, 0),
                      duration: pulled == 0 ? t.quick : Duration.zero,
                      child: Opacity(opacity: (1 - pulled.abs() / 150).clamp(0, 1), child: AnimatedSwitcher(duration: t.quick, layoutBuilder: (c, p) => Stack(alignment: Alignment.centerLeft, children: [...p, ?c]), child: KeyedSubtree(key: ValueKey(s.id), child: about))),
                    ),
                  ),
                ),
                if (big) ...[
                  Tap('shuffle', 'Shuffle', () => App.it.act('shuffle'), on: p.shuffle),
                  Tap('previous', 'Previous', () => App.it.act('previous'), size: 26),
                ] else
                  Heart(s, size: 21),
                Go(p.playing ? 'pause' : 'play-solid', p.playing ? 'Pause' : 'Play', () => App.it.act('toggle'), box: big ? 54 : 46, size: big ? 24 : 20, shadow: false, child: p.loading ? Transform.scale(scale: .62, child: _Dots(color: t.onAccent)) : null),
                if (big) ...[
                  Tap('next', 'Next', () => App.it.act('next'), size: 26),
                  Tap(p.repeat == 2 ? 'repeat-one' : 'repeat', 'Repeat', () => App.it.act('repeat'), on: p.repeat > 0),
                  const SizedBox(width: 8),
                  Expanded(
                    flex: 4,
                    child: ListenableBuilder(
                      listenable: Now.it,
                      builder: (_, _) => Moving.drawn((context, tick) => Row(spacing: 10, children: [
                            Clock(tick),
                            Expanded(child: Tide(levels: Now.it.outline, share: () => p.share, tick: tick, height: 40, onSeek: (v) => App.it.act('seek', {'to': v * p.duration}), live: p.playing, label: (v) => clock(v * p.duration))),
                            Text(clock(p.duration), style: t.t2.merge(t.digits)),
                          ])),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Heart(s, size: 22),
                  Tap('queue', 'Queue', () => queueSheet(context)),
                  Tap('equalizer', 'Sound', () => soundSheet(context)),
                  Tap('devices', 'Play on', () => playOnSheet(context)),
                ],
                const SizedBox(width: 6),
              ]),
            ),
          ),
          );
        },
      );
}
