import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'widgets.dart';

/// The strip over the tabs: what plays, and the way to the rest of it.
class MiniPlayer extends StatelessWidget {
  const MiniPlayer({super.key});
  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it.playing,
        builder: (context, _) {
          final p = App.it.playing, t = p.track;
          if (t == null) return const SizedBox.shrink();
          return Padding(
            padding: const EdgeInsets.fromLTRB(8, 0, 8, 4),
            child: Material(
              color: Tone.mini,
              borderRadius: BorderRadius.circular(12),
              clipBehavior: Clip.antiAlias,
              child: InkWell(
                onTap: () => openPlaying(context),
                child: SizedBox(
                  height: 60,
                  child: Stack(children: [
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 8),
                      child: Row(children: [
                        Cover(t.art, size: 44),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Column(mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, children: [
                            Text(t.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600)),
                            Text(p.status.isNotEmpty && !p.playing ? p.status : t.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: subStyle),
                          ]),
                        ),
                        IconButton(tooltip: t.liked ? 'Unlike' : 'Like', icon: Icon(t.liked ? Icons.favorite : Icons.favorite_border, color: t.liked ? Tone.accent : Tone.text), onPressed: () => App.it.like(t)),
                        IconButton(
                            tooltip: p.playing ? 'Pause' : 'Play',
                            icon: p.loading ? const SizedBox.square(dimension: 20, child: CircularProgressIndicator(strokeWidth: 2)) : Icon(p.playing ? Icons.pause : Icons.play_arrow, size: 30),
                            onPressed: () => App.it.act('toggle')),
                      ]),
                    ),
                    Positioned(
                        left: 8,
                        right: 8,
                        bottom: 0,
                        child: LinearProgressIndicator(minHeight: 2, value: p.duration > 0 ? p.position / p.duration : 0, backgroundColor: Colors.white24, color: Tone.text)),
                  ]),
                ),
              ),
            ),
          );
        },
      );
}

void openPlaying(BuildContext context) => Navigator.of(context, rootNavigator: true).push(PageRouteBuilder(
      pageBuilder: (_, _, _) => const PlayingScreen(),
      transitionsBuilder: (_, a, _, child) => SlideTransition(position: Tween(begin: const Offset(0, 1), end: Offset.zero).animate(CurvedAnimation(parent: a, curve: Curves.easeOutCubic)), child: child),
    ));

class PlayingScreen extends StatefulWidget {
  const PlayingScreen({super.key});
  @override
  State<PlayingScreen> createState() => _PlayingState();
}

class _PlayingState extends State<PlayingScreen> {
  final p = App.it.playing;
  Color tint = Tone.mini;
  String tinted = '', sung = '';
  List<(double, String)> lines = [];
  double offset = 0;
  bool words = false, none = false;
  double? held;
  Timer? ticker;

  @override
  void initState() {
    super.initState();
    p.addListener(follow);
    // The clock and the words move between what the core says, four times a second.
    ticker = Timer.periodic(const Duration(milliseconds: 250), (_) {
      if (mounted && p.playing) setState(() {});
    });
    follow();
  }

  @override
  void dispose() {
    ticker?.cancel();
    p.removeListener(follow);
    super.dispose();
  }

  void follow() {
    final t = p.track;
    if (t == null) return;
    if (tinted != t.art && (t.art.startsWith('/') || t.art.startsWith('http'))) {
      tinted = t.art;
      ColorScheme.fromImageProvider(provider: ResizeImage(t.art.startsWith('/') ? FileImage(File(t.art)) as ImageProvider : NetworkImage(t.art), width: 48, height: 48), brightness: Brightness.dark).then((c) {
        if (mounted && tinted == t.art) setState(() => tint = c.primaryContainer);
      }, onError: (_) {});
    }
    if (sung != t.id) {
      sung = t.id;
      lines = [];
      none = false;
      App.it.ask('lyrics', {'track': t}).then((got) {
        if (!mounted || sung != t.id) return;
        setState(() {
          lines = [for (final l in got['lines'] as List) ((l[0] as num).toDouble(), '${l[1]}'.trim())];
          offset = (got['offset'] as num? ?? 0).toDouble();
          none = lines.isEmpty;
        });
      }, onError: (_) {
        if (mounted && sung == t.id) setState(() => none = true);
      });
    }
    if (mounted) setState(() {});
  }

  /// Words that come early or late at the source are moved for this song, for good.
  Future<void> nudge(double by) async {
    final to = await App.it.act('nudge', {'id': p.track?.id, 'by': by});
    if (to is num && mounted) setState(() => offset = to.toDouble());
  }

  int get line => lines.lastIndexWhere((l) => l.$1 <= p.position + offset);

  @override
  Widget build(BuildContext context) {
    final t = p.track;
    if (t == null) return const Scaffold(body: Nothing(Icons.music_note, 'Nothing playing', ''));
    final at = held ?? p.position;
    return Scaffold(
      body: AnimatedContainer(
        duration: const Duration(milliseconds: 400),
        decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [tint, Tone.ground], stops: const [0, .72])),
        child: SafeArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(24, 4, 24, 12),
            child: LayoutBuilder(builder: (context, box) {
              // Held sideways, the cover stands beside the rest instead of over it.
              final wide = box.maxWidth > box.maxHeight;
              final art = wide ? math.min(box.maxHeight, box.maxWidth / 2 - 12) : (box.maxHeight - 360).clamp(80.0, box.maxWidth);
              final header = Row(children: [
                  IconButton(tooltip: 'Close', icon: const Icon(Icons.keyboard_arrow_down, size: 30), onPressed: () => Navigator.pop(context)),
                  Expanded(child: Text(t.album.isEmpty ? 'Now playing' : t.album, textAlign: TextAlign.center, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600))),
                  IconButton(tooltip: 'More', icon: const Icon(Icons.more_vert), onPressed: () => trackSheet(context, t)),
                ]);
              final middle = words
                      ? _Lines(lines, line, none, nudge, (i) => App.it.act('seek', {'to': (lines[i].$1 - offset).clamp(0, double.infinity)}))
                      : Center(child: GestureDetector(onTap: () => setState(() => words = true), child: Cover(t.art, size: art, radius: 16)));
              final rest = [
                const SizedBox(height: 12),
                Row(children: [
                  Expanded(
                    child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 2, children: [
                      Text(t.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 22, fontWeight: FontWeight.w700)),
                      Row(spacing: 8, children: [
                        Flexible(child: Text(t.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 15, color: Tone.muted))),
                        if (t.quality.isNotEmpty)
                          Container(
                              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                              decoration: BoxDecoration(color: Tone.chosen, borderRadius: BorderRadius.circular(4)),
                              child: Text(t.quality, style: const TextStyle(fontSize: 10, fontWeight: FontWeight.w700, color: Tone.onChosen))),
                      ]),
                    ]),
                  ),
                  IconButton(tooltip: t.liked ? 'Unlike' : 'Like', icon: Icon(t.liked ? Icons.favorite : Icons.favorite_border, color: t.liked ? Tone.accent : Tone.text), onPressed: () => App.it.like(t)),
                ]),
                SliderTheme(
                  data: SliderTheme.of(context).copyWith(activeTrackColor: Colors.white, thumbColor: Colors.white, inactiveTrackColor: Colors.white24, overlayShape: SliderComponentShape.noOverlay, thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6)),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 12),
                    child: Slider(
                      value: p.duration > 0 ? (at / p.duration).clamp(0, 1) : 0,
                      semanticFormatterCallback: (_) => clock(at),
                      onChanged: (v) => setState(() => held = v * p.duration),
                      onChangeEnd: (v) async {
                        await App.it.act('seek', {'to': v * p.duration});
                        setState(() => held = null);
                      },
                    ),
                  ),
                ),
                Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
                  Text(clock(at), style: subStyle.copyWith(fontSize: 12)),
                  Text(p.status.isNotEmpty && !p.playing ? p.status : '', style: subStyle.copyWith(fontSize: 12)),
                  Text('-${clock(p.duration - at)}', style: subStyle.copyWith(fontSize: 12)),
                ]),
                Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
                  _Toggle(p.smart ? Icons.auto_awesome : Icons.shuffle, p.smart ? 'Smart Shuffle' : 'Shuffle', p.shuffle, () => App.it.act('shuffle')),
                  IconButton(tooltip: 'Previous', iconSize: 38, icon: const Icon(Icons.skip_previous), onPressed: () => App.it.act('previous')),
                  SizedBox.square(
                    dimension: 68,
                    child: IconButton.filled(
                        style: IconButton.styleFrom(backgroundColor: Colors.white, foregroundColor: Tone.ground),
                        tooltip: p.playing ? 'Pause' : 'Play',
                        iconSize: 36,
                        icon: p.loading ? const CircularProgressIndicator(strokeWidth: 3, color: Tone.ground) : Icon(p.playing ? Icons.pause : Icons.play_arrow),
                        onPressed: () => App.it.act('toggle')),
                  ),
                  IconButton(tooltip: 'Next', iconSize: 38, icon: const Icon(Icons.skip_next), onPressed: () => App.it.act('next')),
                  _Toggle(p.repeat == 2 ? Icons.repeat_one : Icons.repeat, 'Repeat', p.repeat > 0, () => App.it.act('repeat')),
                ]),
                Row(mainAxisAlignment: MainAxisAlignment.spaceBetween, children: [
                  _Toggle(Icons.lyrics_outlined, 'Lyrics', words, () => setState(() => words = !words)),
                  _Toggle(Icons.tune, 'Sound', false, () => soundSheet(context)),
                  _Toggle(Icons.bedtime_outlined, p.sleep.isEmpty ? 'Sleep timer' : 'Sleep timer, ${p.sleep}', p.sleep.isNotEmpty, () => sleepSheet(context)),
                  _Toggle(Icons.queue_music, 'Queue', false, () => queueSheet(context)),
                ]),
              ];
              if (wide) {
                return Row(children: [
                  Expanded(child: middle),
                  const SizedBox(width: 24),
                  Expanded(child: SingleChildScrollView(child: Column(children: [header, ...rest]))),
                ]);
              }
              return Column(children: [header, Expanded(child: middle), ...rest]);
            }),
          ),
        ),
      ),
    );
  }
}

class _Toggle extends StatelessWidget {
  const _Toggle(this.icon, this.label, this.on, this.tap);
  final IconData icon;
  final String label;
  final bool on;
  final VoidCallback tap;
  @override
  Widget build(BuildContext context) => Semantics(
        toggled: on,
        child: IconButton(
          tooltip: label,
          onPressed: tap,
          icon: Column(mainAxisSize: MainAxisSize.min, children: [
            Icon(icon, color: on ? Tone.accent : Tone.muted),
            const SizedBox(height: 2),
            Container(width: 4, height: 4, decoration: BoxDecoration(color: on ? Tone.accent : Colors.transparent, shape: BoxShape.circle)),
          ]),
        ),
      );
}

/// The words, the one being sung kept in the middle until the listener scrolls.
class _Lines extends StatefulWidget {
  const _Lines(this.lines, this.at, this.none, this.nudge, this.tap);
  final List<(double, String)> lines;
  final int at;
  final bool none;
  final void Function(double) nudge;
  final void Function(int) tap;
  @override
  State<_Lines> createState() => _LinesState();
}

class _LinesState extends State<_Lines> {
  final keys = <int, GlobalKey>{};
  bool mine = false;

  @override
  void didUpdateWidget(_Lines old) {
    super.didUpdateWidget(old);
    if (old.lines != widget.lines) {
      keys.clear();
      mine = false;
    }
    if (old.at != widget.at && !mine) centre();
  }

  void centre() => WidgetsBinding.instance.addPostFrameCallback((_) {
        final c = keys[widget.at]?.currentContext;
        if (c != null) Scrollable.ensureVisible(c, alignment: .4, duration: const Duration(milliseconds: 300), curve: Curves.easeOut);
      });

  @override
  Widget build(BuildContext context) {
    if (widget.lines.isEmpty) {
      return widget.none ? const Nothing(Icons.lyrics_outlined, 'No lyrics', 'None of the services has the words of this song.') : const Waiting();
    }
    return Stack(children: [
      NotificationListener<UserScrollNotification>(
        onNotification: (_) {
          if (!mine) setState(() => mine = true);
          return false;
        },
        child: SingleChildScrollView(
          padding: const EdgeInsets.symmetric(vertical: 80),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            for (final (i, l) in widget.lines.indexed)
              GestureDetector(
                key: keys.putIfAbsent(i, GlobalKey.new),
                onTap: () {
                  setState(() => mine = false);
                  widget.tap(i);
                },
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  child: Text(l.$2, style: TextStyle(fontSize: 24, height: 1.25, fontWeight: FontWeight.w700, color: i == widget.at ? Colors.white : Colors.white.withValues(alpha: .4))),
                ),
              ),
          ]),
        ),
      ),
      Align(
        alignment: Alignment.topRight,
        child: Row(mainAxisSize: MainAxisSize.min, children: [
          IconButton(tooltip: 'Words later', icon: const Icon(Icons.remove, size: 18, color: Colors.white54), onPressed: () => widget.nudge(-.2)),
          IconButton(tooltip: 'Words earlier', icon: const Icon(Icons.add, size: 18, color: Colors.white54), onPressed: () => widget.nudge(.2)),
        ]),
      ),
      if (mine)
        Align(
          alignment: Alignment.bottomCenter,
          child: FilledButton.tonal(
              onPressed: () {
                setState(() => mine = false);
                centre();
              },
              child: const Text('Back to the current line')),
        ),
    ]);
  }
}

Future<void> sleepSheet(BuildContext context) => showModalBottomSheet<void>(
      context: context,
      useRootNavigator: true,
      builder: (c) => SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
          child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 12, children: [
            Text(App.it.playing.sleep.isEmpty ? 'Sleep timer' : 'Sleep timer: ${App.it.playing.sleep}', style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w700)),
            Wrap(spacing: 8, runSpacing: 8, children: [
              for (final (label, to) in const [('15 min', '15'), ('30 min', '30'), ('45 min', '45'), ('1 hour', '60'), ('End of song', 'end'), ('+5 min', 'plus'), ('Off', 'off')])
                Pill(label, on: false, tap: () {
                  App.it.act('sleep', {'to': to});
                  Navigator.pop(c);
                }),
            ]),
          ]),
        ),
      ),
    );

Future<void> queueSheet(BuildContext context) async {
  var list = tracksOf(await App.it.act('queue'));
  if (!context.mounted) return;
  // It opens at the song that plays, one row of what came before above it.
  final scroll = ScrollController(initialScrollOffset: ((App.it.playing.index - 1).clamp(0, 1 << 20)) * 68.0);
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useRootNavigator: true,
    builder: (c) => StatefulBuilder(
      builder: (c, set) => FractionallySizedBox(
        heightFactor: .85,
        child: Column(children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 8, 8),
            child: Row(children: [
              const Expanded(child: Text('Queue', style: TextStyle(fontSize: 17, fontWeight: FontWeight.w700))),
              TextButton(
                  onPressed: () async {
                    await App.it.act('queue_clear');
                    if (c.mounted) Navigator.pop(c);
                  },
                  child: const Text('Clear')),
            ]),
          ),
          Expanded(
            child: ReorderableListView.builder(
              scrollController: scroll,
              itemExtent: 68,
              buildDefaultDragHandles: false,
              padding: EdgeInsets.only(bottom: MediaQuery.paddingOf(c).bottom),
              itemCount: list.length,
              onReorderItem: (from, to) async {
                set(() => list.insert(to, list.removeAt(from)));
                await App.it.act('queue_move', {'from': from, 'to': to});
              },
              itemBuilder: (_, i) => Dismissible(
                key: ValueKey('$i ${list[i].id}'),
                background: Container(color: const Color(0xff5c2b2b)),
                onDismissed: (_) {
                  set(() => list.removeAt(i));
                  App.it.act('queue_remove', {'index': i});
                },
                child: ListTile(
                  leading: Cover(list[i].art, size: 44),
                  title: Text(list[i].title, maxLines: 1, overflow: TextOverflow.ellipsis, style: titleStyle.copyWith(color: i == App.it.playing.index ? Tone.accent : Tone.text)),
                  subtitle: Text(list[i].artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: subStyle),
                  trailing: ReorderableDragStartListener(index: i, child: const Icon(Icons.drag_handle, color: Tone.muted)),
                  onTap: () => App.it.act('select', {'index': i}),
                ),
              ),
            ),
          ),
        ]),
      ),
    ),
  );
}

Future<void> soundSheet(BuildContext context) async {
  final presets = ((await App.it.act('presets')) as List? ?? const []).cast<Map>();
  if (!context.mounted) return;
  final s = App.it.settings;
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useRootNavigator: true,
    builder: (c) => StatefulBuilder(builder: (c, set) {
      double of(String k) => (s[k] as num? ?? 0).toDouble();
      final eq = [for (final g in s['eq'] as List) (g as num).toDouble()];
      Future<void> put(Map<String, dynamic> values) async {
        set(() => s.addAll(values));
        await App.it.act('set', {'values': values});
      }

      Widget knob(String label, String key, double low, double high, String Function(double) shown) => Row(children: [
            SizedBox(width: 84, child: Text(label)),
            Expanded(child: Slider(value: of(key).clamp(low, high), min: low, max: high, onChanged: (v) => set(() => s[key] = v), onChangeEnd: (v) => put({key: v}))),
            SizedBox(width: 56, child: Text(shown(of(key)), textAlign: TextAlign.right, style: subStyle)),
          ]);
      String percent(double v) => v < .005 ? 'Off' : '${(v * 100).round()}%';
      return SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [
            const Text('Sound', style: TextStyle(fontSize: 17, fontWeight: FontWeight.w700)),
            Wrap(spacing: 8, runSpacing: 8, children: [
              for (final p in presets)
                Pill('${p['name']}',
                    on: ['speed', 'pitch', 'reverb', 'echo', 'distortion'].every((k) => (of(k) - (p[k] as num)).abs() < .001) && '${p['eq']}' == '${s['eq']}',
                    tap: () => put({for (final k in ['speed', 'pitch', 'reverb', 'echo', 'distortion', 'eq']) k: p[k], 'link_pitch': false})),
            ]),
            SizedBox(
              height: 150,
              child: Row(children: [
                for (final (i, name) in const ['31', '62', '125', '250', '500', '1k', '2k', '4k', '8k', '16k'].indexed)
                  Expanded(
                    child: Column(children: [
                      Expanded(
                        child: RotatedBox(
                          quarterTurns: 3,
                          child: Slider(
                              value: eq[i].clamp(-12, 12),
                              min: -12,
                              max: 12,
                              onChanged: (v) => set(() => s['eq'] = [for (final (j, g) in eq.indexed) j == i ? v.roundToDouble() : g]),
                              onChangeEnd: (_) => put({'eq': s['eq']})),
                        ),
                      ),
                      Text(name, style: const TextStyle(fontSize: 10, color: Tone.muted)),
                    ]),
                  ),
              ]),
            ),
            knob('Speed', 'speed', .5, 1.75, (v) => '${v.toStringAsFixed(2)}×'),
            knob('Pitch', 'pitch', -12, 12, (v) => '${v.toStringAsFixed(1)} st'),
            SwitchListTile(contentPadding: EdgeInsets.zero, value: s['link_pitch'] == true, onChanged: (v) => put({'link_pitch': v, if (!v) 'pitch': 0.0}), title: const Text('Keep speed and pitch together', style: TextStyle(fontSize: 14))),
            knob('Reverb', 'reverb', 0, 1, percent),
            knob('Echo', 'echo', 0, 1, percent),
            knob('Crossfade', 'crossfade', 0, 12, (v) => '${v.round()} s'),
          ]),
        ),
      );
    }),
  );
}
