import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'decks.dart';
import 'home.dart';
import 'imports.dart';
import 'parts.dart';
import 'player.dart';
import 'saving.dart';
import 'sound.dart';
import 'stats.dart';
import 'tone.dart';
import 'welcome.dart';

bool on(String key) => App.it.settings[key] == true;
bool kept(String key) => App.it.phone[key] == true;

/// A page of settings, drawn again when one of them changes.
class _Page extends StatelessWidget {
  const _Page(this.title, this.build_, {this.actions = const []});
  final String title;
  final List<Widget> Function(BuildContext, Tone) build_;
  final List<Widget> actions;
  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it,
        builder: (context, _) => Sheet(slivers: [
          one(Padding(padding: const EdgeInsets.only(bottom: 6), child: Head(title, actions: actions))),
          SliverList.list(children: [for (final (i, w) in build_(context, context.tone).indexed) Arrive(i, child: w)]),
        ]),
      );
}

Widget flag(String key, String title, [String note = '', bool phone = false]) {
  final v = phone ? kept(key) : on(key);
  void flip() => phone ? App.it.keep(key, !v) : App.it.set(key, !v);
  return MergeSemantics(child: Semantics(toggled: v, child: Entry(title, note: note, end: Flip(v, flip), onTap: flip)));
}

const gap = SizedBox(height: 12);
Widget small(BuildContext context, String text) => Padding(padding: const EdgeInsets.fromLTRB(22, 14, 22, 8), child: Semantics(header: true, child: Text(text, style: context.tone.h3)));
Widget words(BuildContext context, String text) => Padding(padding: const EdgeInsets.fromLTRB(22, 8, 22, 0), child: Text(text, style: context.tone.t2));
void go(BuildContext context, Widget to) => Navigator.of(context).push(page(to));

/// So that wifi finds Wi-Fi.
String plainWords(String s) => s.toLowerCase().replaceAll(RegExp(r'[^a-z0-9]'), '');

class SettingsScreen extends StatefulWidget {
  const SettingsScreen({super.key});
  @override
  State<SettingsScreen> createState() => _SettingsState();
}

class _SettingsState extends State<SettingsScreen> {
  final field = TextEditingController();
  bool finding = false;

  /// Everything there is, by the words it may be looked for with.
  static final all = <(String, String, Widget Function())>[
    ('Colour mode', 'Look, dark, light, theme', () => const LookScreen()),
    ('Accent', 'Look, colour', () => const LookScreen()),
    ('Songs may change the accent', 'Look, colour, cover', () => const LookScreen()),
    ('Performance mode', 'Look, battery, animations, motion', () => const LookScreen()),
    ('Corners and rows', 'Look, density, round', () => const LookScreen()),
    ('Size of everything', 'Look, text, font', () => const LookScreen()),
    ('Home', 'Order and what is shown', () => const HomeSettings()),
    ('Crossfade', 'Sound and playing', () => const PlayingSettings()),
    ('Automix', 'Sound and playing, mix, DJ, crossfade, beat', () => const PlayingSettings()),
    ('Decks', 'Mix by hand, DJ, two songs, beat, fader', () => const DecksScreen()),
    ('Even loudness', 'Sound and playing, normalise', () => const PlayingSettings()),
    ('Equaliser', 'Sound Lab, speed, pitch, reverb, echo', () => const PlayingSettings()),
    ('Keep playing similar songs', 'Autoplay', () => const PlayingSettings()),
    ('Work offline', 'Sound and playing', () => const PlayingSettings()),
    ('Lyrics size and typeface', 'Lyrics', () => const LyricsSettings()),
    ('Translation', 'Lyrics, language', () => const LyricsSettings()),
    ('Bars under the words', 'Lyrics, karaoke, visualizer', () => const LyricsSettings()),
    ('Music server', 'Navidrome, Jellyfin, Subsonic', () => const ServicesScreen()),
    ('Last.fm', 'Scrobble', () => const ServicesScreen()),
    ('Play the best copy', 'Music and services', () => const ServicesScreen()),
    ('Fill in what files leave out', 'Music and services, MusicBrainz, artist, album, cover', () => const ServicesScreen()),
    ('Music on this phone', 'Files, folders, scan', () => const FilesScreen()),
    ('Import a playlist', 'Spotify, YouTube, SoundCloud, Apple Music, Deezer, file', () => const ImportScreen()),
    ('Downloads', 'Quality, format, Wi-Fi', () => const StorageScreen()),
    ('Only over Wi-Fi', 'Downloads, mobile data', () => const StorageScreen()),
    ('With my sound', 'Downloads, Sound Lab', () => const StorageScreen()),
    ('Storage', 'Cache, clear', () => const StorageScreen()),
    ('Updates', 'About, version', () => const AboutScreen()),
    ('Look for updates', 'About, GitHub', () => const AboutScreen()),
    ('Open-source licences', 'About', () => const AboutScreen()),
    ('First steps again', 'Welcome, setup', () => const AboutScreen()),
    ('Stats', 'What you played', () => const StatsScreen()),
  ];

  @override
  void dispose() {
    field.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final find = field.text;
    return _Page(finding ? 'Find a setting' : 'Settings', actions: [Tap('search', 'Find a setting', () => setState(() => finding = !finding))], (context, t) {
      final s = App.it.settings;
      if (finding) {
        final found = [for (final a in all) if (plainWords('${a.$1} ${a.$2}').contains(plainWords(find))) a];
        return [
          Padding(padding: const EdgeInsets.fromLTRB(16, 0, 16, 12), child: Field(field, icon: 'search', auto: true, hint: 'Accent, crossfade, Wi-Fi…', onChanged: (_) => setState(() {}))),
          if (found.isEmpty) const Nothing('Nothing found', 'No setting has these words.', icon: 'search', small: true) else Group([for (final f in found) Entry(f.$1, note: f.$2, onTap: () => f.$1 == 'Decks' ? openDecks(context) : go(context, f.$3()))]),
        ];
      }
      final fade = (s['crossfade'] as num? ?? 0).toDouble();
      final mode = '${s['color_mode']}' == 'Light' ? 'Light' : '${s['color_mode']}' == 'Dark' ? 'Dark' : 'As the phone';
      return [
        Press(
          small: .985,
          onTap: () => go(context, const AboutScreen()),
          child: Container(
            height: 92,
            margin: const EdgeInsets.symmetric(horizontal: 16),
            decoration: BoxDecoration(color: t.box, borderRadius: t.r(30)),
            clipBehavior: Clip.antiAlias,
            child: Stack(clipBehavior: Clip.hardEdge, children: [
              const Positioned(right: -44, top: -50, child: Moon(196, .26)),
              Positioned.fill(
                left: 18,
                child: Row(spacing: 14, children: [
                  const Mark(size: 54),
                  Column(mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, children: [Text('Rillune', style: t.h2.copyWith(fontSize: 21, color: t.onBox)), Text('Version $version', style: t.t2.copyWith(color: t.onBox.withValues(alpha: .88)))]),
                ]),
              ),
            ]),
          ),
        ),
        gap,
        Group([
          Entry('Look', icon: 'palette', note: '$mode, ${'${s['corner_style']}'.toLowerCase()} corners', onTap: () => go(context, const LookScreen())),
          Entry('Home', icon: 'home', note: 'Order, and what is shown', onTap: () => go(context, const HomeSettings())),
          Entry('Sound and playing', icon: 'equalizer', note: [fade < .25 ? 'No crossfade' : 'Crossfade ${fade.toStringAsFixed(fade % 1 == 0 ? 0 : 1)} s', if (on('normalize')) 'even loudness'].join(', '), onTap: () => go(context, const PlayingSettings())),
          Entry('Artists you listen to', icon: 'artist', note: 'Your mixes begin with them', onTap: () => Navigator.of(context, rootNavigator: true).push(page(const WelcomeScreen(only: true)))),
          Entry('Lyrics', icon: 'lyrics', note: 'Size, typeface, translation', onTap: () => go(context, const LyricsSettings())),
        ]),
        gap,
        Group([
          Entry('Music and services', icon: 'link', note: 'Music server, Last.fm, best copy', onTap: () => go(context, const ServicesScreen())),
          Entry('Music on this phone', icon: 'files', note: 'Folders and imports', onTap: () => go(context, const FilesScreen())),
          Entry('Downloads and storage', icon: 'download', note: kept('wifi_only') ? 'Only over Wi-Fi' : 'Over any network', onTap: () => go(context, const StorageScreen())),
        ]),
        gap,
        Group([
          Entry('Stats', icon: 'stats', note: 'What you played most', onTap: () => go(context, const StatsScreen())),
          Entry('About', icon: 'info', note: 'Updates, licences', onTap: () => go(context, const AboutScreen())),
        ]),
      ];
    });
  }
}

String version = '';

// ----------------------------------------------------------------------------- look

const accents = ['#5247D1', '#7AA7FF', '#56C5C5', '#6DD58C', '#F5B83D', '#F28B82', '#F48FB1'];

class Preview extends StatelessWidget {
  const Preview(this.name, this.light, this.on, this.onTap, {super.key});
  final String name;
  final bool? light;
  final bool on;
  final VoidCallback onTap;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    final bright = light ?? MediaQuery.platformBrightnessOf(context) == Brightness.light;
    return Expanded(
      child: Press(
        on: on,
        pick: true,
        label: name,
        onTap: onTap,
        child: Column(spacing: 9, children: [
          AnimatedContainer(
            duration: t.quick,
            padding: const EdgeInsets.all(3),
            decoration: BoxDecoration(borderRadius: t.r(26), border: Border.all(color: on ? t.accent : t.edge, width: 2.5)),
            child: FutureBuilder(
              future: App.it.ask('look', {'dark': !bright, 'mode': bright ? 'Light' : 'Dark'}),
              builder: (context, got) {
                final m = got.data as Map?;
                final p = m == null ? t : Tone(m.cast<String, dynamic>());
                return Container(
                  height: 142,
                  padding: const EdgeInsets.fromLTRB(11, 13, 11, 9),
                  decoration: BoxDecoration(borderRadius: t.r(22), gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [p.wash, p.page], stops: const [0, .62])),
                  child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                    Container(height: 9, width: 48, decoration: BoxDecoration(color: p.text, borderRadius: BorderRadius.circular(5))),
                    const SizedBox(height: 9),
                    // On a wide screen they grow no higher than there is room for.
                    ConstrainedBox(constraints: const BoxConstraints(maxHeight: 62), child: Row(spacing: 5, children: [for (final c in [p.box, p.accent]) Expanded(child: AspectRatio(aspectRatio: 1, child: DecoratedBox(decoration: BoxDecoration(color: c, borderRadius: t.r(9)))))])),
                    const Spacer(),
                    Container(
                      height: 26,
                      padding: const EdgeInsets.symmetric(horizontal: 4),
                      decoration: BoxDecoration(gradient: p.barFill, borderRadius: BorderRadius.circular(13), border: Border.all(color: p.edge)),
                      child: Row(spacing: 4, children: [
                        Container(width: 18, height: 18, decoration: BoxDecoration(color: p.high, shape: BoxShape.circle)),
                        Expanded(child: Container(height: 5, decoration: BoxDecoration(color: p.rest, borderRadius: BorderRadius.circular(3)))),
                        Container(width: 18, height: 18, decoration: BoxDecoration(color: p.accent, shape: BoxShape.circle)),
                      ]),
                    ),
                  ]),
                );
              },
            ),
          ),
          Text(name, maxLines: 2, textAlign: TextAlign.center, style: t.t1.copyWith(fontSize: 13.5)),
        ]),
      ),
    );
  }
}

/// The accent, as dots and as one of one's own.
class AccentRow extends StatelessWidget {
  const AccentRow({super.key});
  @override
  Widget build(BuildContext context) {
    final t = context.tone, now = '${App.it.settings['accent']}'.toUpperCase();
    Color of(String hex) => Color(0xff000000 | (int.tryParse(hex.replaceFirst('#', ''), radix: 16) ?? 0));
    Widget dot(double each, double size, Color c, bool on, String label, VoidCallback tap, [Widget? child]) => Press(
          on: on,
          pick: true,
          label: label,
          haptic: true,
          onTap: tap,
          // As high as a finger wants it, and pressed up to the next one.
          child: SizedBox(width: each, height: finger, child: Center(child: AnimatedContainer(
            duration: t.quick,
            width: size,
            height: size,
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(shape: BoxShape.circle, border: Border.all(color: on ? c : c.withValues(alpha: 0), width: 2.5)),
            child: Container(decoration: BoxDecoration(color: child == null ? c : null, shape: BoxShape.circle, border: child == null ? null : Border.all(color: t.faint, width: 1.5)), alignment: Alignment.center, child: child),
          ))),
        );
    final first = t.light ? const Color(0xffd49c83) : const Color(0xffa49fe0);
    final own = !accents.contains(now);
    return LayoutBuilder(builder: (_, box) {
      // Eight in a line where every one is wide enough for a finger, and else four above four.
      final line = box.maxWidth / 8 >= 44, each = math.min(box.maxWidth / (line ? 8 : 4), 68.0).floorToDouble(), size = math.min(each - 4, 44.0);
      return Wrap(children: [
      dot(each, size, now == accents.first ? t.accent : first, now == accents.first, t.light ? 'Peach' : 'Lavender', () => App.it.set('accent', accents.first)),
      for (final (i, a) in accents.skip(1).indexed) dot(each, size, of(a), now == a, const ['Blue', 'Teal', 'Green', 'Amber', 'Coral', 'Pink'][i], () => App.it.set('accent', a)),
      dot(each, size, own ? t.accent : t.faint, own, 'Your own', () => ownAccent(context), Glyph('add', size: 17, color: t.muted)),
      ]);
    });
  }
}

Future<void> ownAccent(BuildContext context) async {
  final start = HSVColor.fromColor(context.tone.accent);
  var hue = start.hue, sat = start.saturation.clamp(.12, .9);
  Timer? settle;
  await sheet<void>(
    context,
    title: 'Your own accent',
    (c) => StatefulBuilder(builder: (c, set) {
      final t = c.tone, color = HSVColor.fromAHSV(1, hue, sat, .95).toColor();
      void put() {
        set(() {});
        settle?.cancel();
        settle = Timer(const Duration(milliseconds: 120), () => App.it.set('accent', '#${(color.toARGB32() & 0xffffff).toRadixString(16).padLeft(6, '0').toUpperCase()}'));
      }

      String share(double v) => '${(v.clamp(0, 1) * 100).round()}%';
      Widget band(List<Color> colors, double at, void Function(double) to, String label) => LayoutBuilder(
              builder: (_, box) => Semantics(
                slider: true,
                label: label,
                value: share(at),
                increasedValue: share(at + .05),
                decreasedValue: share(at - .05),
                onIncrease: () => to((at + .05).clamp(0, 1)),
                onDecrease: () => to((at - .05).clamp(0, 1)),
                child: Grab(
                down: (o) => to((o.dx / box.maxWidth).clamp(0, 1)),
                move: (o, _) => to((o.dx / box.maxWidth).clamp(0, 1)),
                end: (_) {},
                child: SizedBox(
                  height: 48,
                  child: Stack(alignment: Alignment.centerLeft, children: [
                    Container(height: 26, decoration: BoxDecoration(borderRadius: BorderRadius.circular(13), gradient: LinearGradient(colors: colors))),
                    Positioned(left: at * (box.maxWidth - 32), child: Container(width: 32, height: 32, decoration: BoxDecoration(color: color, shape: BoxShape.circle, border: Border.all(color: Colors.white, width: 3), boxShadow: t.shadow(.4)))),
                  ]),
                ),
              )),
          );
      return Padding(
        padding: const EdgeInsets.fromLTRB(22, 4, 22, 20),
        child: Column(mainAxisSize: MainAxisSize.min, spacing: 10, children: [
          band([for (var h = 0; h <= 360; h += 30) HSVColor.fromAHSV(1, h.toDouble(), .5, .95).toColor()], hue / 360, (v) {
            hue = v * 360;
            put();
          }, 'Hue'),
          band([HSVColor.fromAHSV(1, hue, .12, .95).toColor(), HSVColor.fromAHSV(1, hue, .9, .95).toColor()], (sat - .12) / .78, (v) {
            sat = .12 + v * .78;
            put();
          }, 'Strength'),
          Text('The whole app takes it as you move, and keeps it readable.', style: t.t2),
        ]),
      );
    }),
  );
}

class LookScreen extends StatelessWidget {
  const LookScreen({super.key});
  @override
  Widget build(BuildContext context) => _Page('Look', (context, t) {
        final s = App.it.settings, mode = '${s['color_mode']}';
        final size = (App.it.phone['text_size'] as num? ?? 1).toDouble();
        return [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Row(crossAxisAlignment: CrossAxisAlignment.start, spacing: 12, children: [
              Preview('Light', true, mode == 'Light', () => App.it.set('color_mode', 'Light')),
              Preview('Dark', false, mode == 'Dark', () => App.it.set('color_mode', 'Dark')),
              Preview('As the phone', null, mode != 'Light' && mode != 'Dark', () => App.it.set('color_mode', 'System')),
            ]),
          ),
          gap,
          const Group([AccentRow()], pad: EdgeInsets.symmetric(horizontal: 12, vertical: 7)),
          gap,
          Group([
            flag('follow', 'Songs may change the accent', 'The whole app, and never a part of it', true),
            flag('plain', 'Performance mode', 'No light, shadows or motion', true),
          ]),
          gap,
          Group(pad: const EdgeInsets.fromLTRB(16, 10, 16, 12), [
            for (final (name, key, options, shown) in const [
              ('Corners', 'corner_style', ['Sharp', 'Soft', 'Round'], ['Sharp', 'Soft', 'Round']),
              ('Rows', 'density', ['Compact', 'Comfortable', 'Spacious'], ['Tight', 'Normal', 'Wide']),
            ])
              Pick(name, Segments(shown, shown[options.indexOf('${s[key]}').clamp(0, 2)], (v) => App.it.set(key, options[shown.indexOf(v)]))),
            Pick('Size', Segments(const ['Small', 'Normal', 'Large'], size < .95 ? 'Small' : size > 1.05 ? 'Large' : 'Normal', (v) => App.it.keep('text_size', v == 'Small' ? .9 : v == 'Large' ? 1.14 : 1.0))),
          ]),
        ];
      });
}

class HomeSettings extends StatelessWidget {
  const HomeSettings({super.key});
  @override
  Widget build(BuildContext context) => _Page('Home', (context, t) {
        final order = homeOrder(), hidden = ((App.it.phone['hidden'] as List?) ?? const []).map((e) => '$e').toSet();
        String name(String k) => homeParts.firstWhere((p) => p.$1 == k).$2;
        return [
          words(context, 'Pull them into the order you want. What is switched off is not shown.'),
          gap,
          Container(
            margin: const EdgeInsets.symmetric(horizontal: 16),
            decoration: BoxDecoration(color: t.panel, borderRadius: t.r(24)),
            clipBehavior: Clip.antiAlias,
            child: ReorderableListView(
              shrinkWrap: true,
              physics: const NeverScrollableScrollPhysics(),
              buildDefaultDragHandles: false,
              proxyDecorator: (child, _, _) => Material(color: t.raised, borderRadius: t.r(20), child: child),
              onReorderItem: (from, to) {
                final next = [...order];
                next.insert(to, next.removeAt(from));
                App.it.keep('order', next);
              },
              children: [
                for (final (i, k) in order.indexed)
                  Entry(
                    name(k),
                    key: ValueKey(k),
                    lead: ReorderableDragStartListener(index: i, child: Semantics(label: 'Move', child: SizedBox(width: 34, height: 44, child: Center(child: Glyph('drag', size: 20, color: t.faint))))),
                    end: Flip(!hidden.contains(k), () => App.it.keep('hidden', hidden.contains(k) ? [...hidden.where((h) => h != k)] : [...hidden, k]), label: 'Shown'),
                    onTap: () => App.it.keep('hidden', hidden.contains(k) ? [...hidden.where((h) => h != k)] : [...hidden, k]),
                  ),
              ],
            ),
          ),
        ];
      });
}

// -------------------------------------------------------------------------- playing

class PlayingSettings extends StatefulWidget {
  const PlayingSettings({super.key});
  @override
  State<PlayingSettings> createState() => _PlayingState();
}

class _PlayingState extends State<PlayingSettings> {
  double? fade;
  @override
  Widget build(BuildContext context) => _Page('Sound and playing', (context, t) {
        final v = fade ?? (App.it.settings['crossfade'] as num? ?? 0).toDouble();
        return [
          Group([
            Entry('Sound Lab', icon: 'equalizer', note: 'Equaliser, speed, reverb, presets', onTap: () => soundSheet(context)),
            Entry('Decks', icon: 'decks', note: 'Mix two songs by hand', onTap: () => openDecks(context)),
            Entry('Sleep timer', icon: 'moon', note: App.it.playing.sleep.isEmpty ? 'Off' : App.it.playing.sleep, onTap: () => go(context, const SleepScreen())),
            Entry('Play on', icon: 'devices', note: 'Bluetooth, televisions, speakers', onTap: () => playOnSheet(context)),
          ]),
          gap,
          Group([
            Padding(padding: const EdgeInsets.fromLTRB(16, 12, 16, 0), child: Row(children: [Expanded(child: Text('Crossfade', style: t.t1)), Text(v < .25 ? 'Off' : '${v.toStringAsFixed(1)} s', style: t.t2.merge(t.digits))])),
            Padding(padding: const EdgeInsets.symmetric(horizontal: 16), child: Line(v, low: 0, high: 12, label: 'Crossfade', say: (x) => x < .25 ? 'Off' : '${x.toStringAsFixed(1)} seconds', onChanged: (x) => setState(() => fade = (x * 2).round() / 2), onEnd: (x) async {
              await App.it.set('crossfade', (x * 2).round() / 2);
              if (mounted) setState(() => fade = null);
            })),
            flag('automix', 'Automix', 'Where two songs fit, the beat of one runs into the beat of the next. Records stay as they were made.'),
          ]),
          words(context, 'Rillune listens to your songs for Automix on this phone itself. TIDAL\'s are never analysed, mixed or kept: they play as they are.'),
          gap,
          Group([
            flag('normalize', 'Even loudness', 'Songs are as loud as each other'),
            flag('autoplay', 'Keep playing similar songs', 'When the queue ends'),
            flag('best_copy', 'Play the best copy', 'Your own file or server first'),
            flag('offline', 'Work offline', 'Only what is on this phone'),
          ]),
        ];
      });
}

// --------------------------------------------------------------------------- lyrics

class LyricsSettings extends StatelessWidget {
  const LyricsSettings({super.key});
  static const languages = [('en', 'English'), ('de', 'Deutsch'), ('hr', 'Hrvatski'), ('bs', 'Bosanski'), ('sr', 'Srpski'), ('sl', 'Slovenščina'), ('es', 'Español'), ('fr', 'Français'), ('it', 'Italiano'), ('pt', 'Português'), ('nl', 'Nederlands'), ('pl', 'Polski'), ('cs', 'Čeština'), ('hu', 'Magyar'), ('tr', 'Türkçe'), ('ru', 'Русский'), ('uk', 'Українська'), ('ar', 'العربية'), ('ja', '日本語'), ('ko', '한국어'), ('zh', '中文')];
  @override
  Widget build(BuildContext context) => _Page('Lyrics', (context, t) {
        final size = (App.it.phone['words_size'] as num? ?? 1).toDouble(), font = '${App.it.phone['words_font'] ?? 'Sans'}';
        final to = '${App.it.settings['translate_to'] ?? 'en'}';
        final name = languages.firstWhere((l) => l.$1 == to, orElse: () => (to, to)).$2;
        return [
          Container(
            margin: const EdgeInsets.symmetric(horizontal: 16),
            padding: const EdgeInsets.all(20),
            decoration: BoxDecoration(color: t.box, borderRadius: t.r(28)),
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 8, children: [
              for (final (text, a) in const [('The road goes on without me', .45), ('And every window has a light', 1.0), ('Somebody leaves it on for you', .45)])
                Text(text, style: t.big(26 * size).copyWith(fontFamily: switch (font) { 'Serif' => 'serif', 'Mono' => 'monospace', _ => 'Inter' }, color: t.onBox.withValues(alpha: a), height: 1.2)),
            ]),
          ),
          gap,
          Group(pad: const EdgeInsets.fromLTRB(16, 10, 16, 12), [
            Pick('Size', width: 92, Segments(const ['Small', 'Normal', 'Large', 'Huge'], size < .9 ? 'Small' : size > 1.3 ? 'Huge' : size > 1.1 ? 'Large' : 'Normal', (v) => App.it.keep('words_size', switch (v) { 'Small' => .82, 'Large' => 1.18, 'Huge' => 1.4, _ => 1.0 }))),
            Pick('Typeface', width: 92, Segments(const ['Sans', 'Serif', 'Mono'], font, (v) => App.it.keep('words_font', v))),
          ]),
          gap,
          Group([
            Semantics(
                toggled: kept('translated'),
                child: Entry('Translate', note: 'The translation stands under each line', end: Flip(kept('translated'), () => translate()), onTap: () => translate())),
            Entry('Into', end: Text(name, style: t.t2.copyWith(color: t.lit, fontWeight: FontWeight.w600)), onTap: () => sheet<void>(context, title: 'Translate into', height: .7, (c) => ListView(children: [for (final l in languages) Act('translate', l.$2, () => App.it.set('translate_to', l.$1), note: l.$1 == to ? 'Now' : '')]))),
            flag('karaoke_visualizer', 'Bars under the words', 'They follow the music'),
          ]),
        ];
      });

  Future<void> translate() async {
    final now = kept('translated');
    await App.it.keep('translated', !now);
    if (!now) await Now.it.translate();
  }
}

// ------------------------------------------------------------------------- services

class ServicesScreen extends StatefulWidget {
  const ServicesScreen({super.key});
  @override
  State<ServicesScreen> createState() => _ServicesState();
}

class _ServicesState extends State<ServicesScreen> {
  Map accounts = const {};

  @override
  void initState() {
    super.initState();
    read();
  }

  Future<void> read() async {
    final all = await App.it.act('accounts');
    if (mounted && all is Map) setState(() => accounts = all);
  }

  Future<void> out(String what, [String said = '']) async {
    if (await App.it.act(what) == null) return;
    if (said.isNotEmpty) App.it.say(said);
    await read();
    await App.it.readServices();
  }

  Future<void> server() => _form(context, 'Your music server', const [('Address', 'https://music.example.org'), ('Name', ''), ('Password', '')], 'Navidrome, Jellyfin with the Subsonic plugin, Airsonic and others. The password stays on this phone.', (f) => App.it.ask('server', {'server': f[0], 'user': f[1], 'password': f[2]})).then((_) async {
        await read();
        App.it.changed();
      });

  /// The client ID a sign-in to TIDAL uses. Another one than was in use signs out of TIDAL, and
  /// an empty one is the default of this build again.
  Future<void> tidalClient() async {
    await _form(context, 'TIDAL client ID', const [('Client ID', '')], 'From developer.tidal.com, for a build of your own. There is no secret. Leave it empty for the default of this build. Another one signs you out of TIDAL.', start: ['${App.it.settings['tidal_client'] ?? ''}'], (f) => App.it.ask('set', {'values': {'tidal_client': f[0].trim()}}), go: 'Save');
    await read();
    await App.it.readServices();
  }

  /// TIDAL's own page, in the browser. The browser brings the listener back to the app when it
  /// can, and very often it cannot: TIDAL sends it to an address with no page behind it, so it
  /// stands on one that cannot be found with the answer still in the bar. So the box for pasting
  /// that address is open right away, and the sign-in finishes from either of the two — whichever
  /// comes first, since TIDAL lets the address be used once. A sign-in that still waits is gone
  /// on with rather than started again.
  Future<void> tidalIn() async {
    if (accounts['tidal']?['ready'] != true) {
      await tidalClient();
      if (accounts['tidal']?['ready'] != true) return;
    }
    if (((accounts['tidal']?['left'] as num?) ?? 0) <= 0) {
      // What went wrong is said: a sign-in that cannot start is not a button that does nothing.
      final url = await App.it.act('tidal');
      if (url is! String || url.isEmpty) return;
      await App.it.browse(url);
    }
    if (!mounted) return;
    final pasted = await sheet<bool>(context, title: 'Finish signing in to TIDAL', (c) => const TidalSignIn());
    // Brought back by the browser instead, the app has said so already.
    if (pasted == true) App.it.say('Signed in to TIDAL.');
    await read();
    await App.it.readServices();
  }

  Future<void> lastfm() => _form(context, 'Last.fm', const [('API key', ''), ('Shared secret', '')], 'From your own API account at last.fm/api. They stay on this phone.', start: ['${App.it.settings['lastfm_key'] ?? ''}'], (f) async {
        await App.it.ask('set', {
          'values': {'lastfm_key': f[0], 'lastfm_secret': f[1]}
        });
        await App.it.ask('lastfm');
        var opened = false;
        // Last.fm gives two minutes or so to approve it.
        for (var i = 0; i < 120; i++) {
          await Future<void>.delayed(const Duration(seconds: 1));
          final now = (await App.it.ask('accounts'))['lastfm'] as Map;
          if (now['user'] != null) return;
          final link = '${now['link']}';
          if (link.isNotEmpty && !opened) {
            opened = true;
            await App.it.browse(link);
          }
          if (link.isEmpty && !'${now['note']}'.startsWith('Asking')) throw '${now['note']}';
        }
        throw 'Last.fm did not hear a yes. Try again.';
      }).then((_) => read());

  @override
  Widget build(BuildContext context) => _Page('Music and services', (context, t) {
        final server_ = accounts['server'] as Map?, fm = accounts['lastfm'] as Map? ?? const {}, tidal = accounts['tidal'] as Map? ?? const {};
        Widget button(String label, bool strong, VoidCallback tap) => Choice(label, on: strong, onTap: tap, height: 40);
        // A sign-in that waits for the browser goes on from where it was.
        final waiting = tidal['in'] != true && ((tidal['left'] as num?) ?? 0) > 0;
        return [
          Group([
            if (tidal['offered'] == true)
              Entry('TIDAL',
                  icon: 'server',
                  note: '${tidal['trouble'] ?? ''}'.isNotEmpty && !waiting
                      ? '${tidal['trouble']}'
                      : tidal['in'] == true
                      ? '${tidal['about']}'
                      : waiting
                          ? 'Waiting for TIDAL\'s page in your browser'
                          : tidal['ready'] == true
                              ? '30-second previews; whole songs play in TIDAL\'s own app'
                              : 'Needs a client ID from developer.tidal.com',
                  end: button(tidal['in'] == true ? 'Sign out' : waiting ? 'Finish' : 'Sign in', tidal['in'] != true, tidal['in'] == true ? () => out('tidal_out', 'Signed out of TIDAL.') : tidalIn)),
            if (tidal['offered'] == true)
              Entry('TIDAL client ID',
                  icon: 'link',
                  note: tidal['client'] == null ? 'None yet' : '${tidal['client']} · ${tidal['own'] == true ? 'set by you' : 'the default of this build'}',
                  end: button('Change', false, tidalClient)),
            Entry('Music server', icon: 'server', note: server_ == null ? 'Navidrome, Jellyfin, Subsonic' : '${server_['user']} on ${server_['server']}', end: button(server_ == null ? 'Sign in' : 'Sign out', server_ == null, server_ == null ? server : () => out('server_out'))),
            Entry('Last.fm', icon: 'stats', note: fm['user'] == null ? ('${fm['note'] ?? ''}'.isEmpty ? 'Counts what you listen to' : '${fm['note']}') : '${fm['user']}', end: button(fm['user'] == null ? 'Connect' : 'Disconnect', fm['user'] == null, fm['user'] == null ? lastfm : () => out('lastfm_out'))),
            if (fm['user'] != null) flag('lastfm_scrobble', 'Scrobble', 'Tell Last.fm what plays'),
          ]),
          small(context, 'Where music comes from'),
          Group([
            const Entry('YouTube Music', icon: 'globe', note: 'Search, pages, mixes, radio', end: SizedBox()),
            const Entry('SoundCloud', icon: 'globe', note: 'What is there for everybody: Search, SoundCloud', end: SizedBox()),
            const Entry('Internet Archive', icon: 'audio', note: 'Concerts in FLAC: Search, Archive', end: SizedBox()),
            const Entry('On this phone', icon: 'phone', note: 'Your files, and what you downloaded', end: SizedBox()),
            flag('best_copy', 'Play the best copy', 'Your own file first, then your server, then the stream'),
            flag('look_up', 'Fill in what files leave out', 'Artist, album and cover, from MusicBrainz'),
          ]),
          gap,
          Group([
            Entry('Import a playlist', icon: 'link', note: 'Spotify, YouTube, SoundCloud, Apple Music, Deezer', onTap: () => go(context, const ImportScreen())),
          ]),
        ];
      });
}

Future<void> _form(BuildContext context, String title, List<(String, String)> names, String note, Future<void> Function(List<String>) send, {List<String> start = const [], String go = 'Connect'}) async {
  final fields = [for (var i = 0; i < names.length; i++) TextEditingController(text: i < start.length ? start[i] : '')];
  var error = '', busy = false;
  try {
    await sheet<void>(
    context,
    title: title,
    (c) => StatefulBuilder(
      builder: (c, set) => SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 18),
        child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [
          Padding(padding: const EdgeInsets.symmetric(horizontal: 6), child: Text(note, style: c.tone.t2)),
          for (final (i, n) in names.indexed) Field(fields[i], hint: n.$2.isEmpty ? n.$1 : '${n.$1}: ${n.$2}', hidden: n.$1 == 'Password' || n.$1 == 'Shared secret', auto: i == 0, type: i == 0 && n.$1 == 'Address' ? TextInputType.url : null),
          if (error.isNotEmpty) Padding(padding: const EdgeInsets.symmetric(horizontal: 6), child: Text(error, style: c.tone.t2.copyWith(color: c.tone.danger))),
          Big(busy ? 'Connecting' : go, busy
              ? null
              : () async {
                  set(() {
                    busy = true;
                    error = '';
                  });
                  try {
                    await send([for (final f in fields) f.text.trim()]);
                    if (c.mounted) Navigator.pop(c);
                  } catch (e) {
                    if (c.mounted) {
                      set(() {
                        busy = false;
                        error = '$e';
                      });
                    }
                  }
                }, on: true),
        ]),
      ),
    ),
    );
  } finally {
    // The boxes go with their sheet, and are not left behind.
    for (final f in fields) {
      f.dispose();
    }
  }
}

/// A TIDAL sign-in that waits for the browser, as the window's row has it: the time it has
/// left, the box for the address the browser ended on, TIDAL's page again for a browser that
/// did not open, and a new sign-in when TIDAL wants a new code. It goes by itself once the
/// browser brought the answer back to the app; what was pasted and refused stays in the box.
class TidalSignIn extends StatefulWidget {
  const TidalSignIn({super.key});
  @override
  State<TidalSignIn> createState() => _TidalSignInState();
}

class _TidalSignInState extends State<TidalSignIn> {
  final address = TextEditingController();
  Timer? every;
  int? left;
  String page = '', error = '';
  bool busy = false, read = false, done = false;

  @override
  void initState() {
    super.initState();
    look();
    every = Timer.periodic(const Duration(seconds: 1), (_) => look());
  }

  @override
  void dispose() {
    every?.cancel();
    address.dispose();
    super.dispose();
  }

  /// Leaves once, whichever way the sign-in finished.
  void leave(bool pasted) {
    if (done || !mounted) return;
    done = true;
    Navigator.pop(context, pasted);
  }

  Future<void> look() async {
    try {
      final tidal = ((await App.it.ask('accounts')) as Map)['tidal'] as Map? ?? const {};
      if (!mounted || done) return;
      if (tidal['in'] == true) return leave(false);
      setState(() {
        read = true;
        left = (tidal['left'] as num?)?.toInt();
        page = '${tidal['page'] ?? ''}';
      });
    } catch (_) {}
  }

  Future<void> finish() async {
    if (busy || address.text.trim().isEmpty) return;
    setState(() {
      busy = true;
      error = '';
    });
    try {
      await App.it.ask('tidal_finish', {'link': address.text.trim()});
      leave(true);
    } catch (e) {
      if (mounted) {
        setState(() {
          busy = false;
          error = '$e';
        });
      }
    }
  }

  /// A new sign-in, and so a new code: the old one is given up.
  Future<void> again() async {
    try {
      final url = await App.it.ask('tidal');
      if (url is String && url.isNotEmpty) await App.it.browse(url);
      address.clear();
      if (mounted) setState(() => error = '');
      await look();
    } catch (e) {
      if (mounted) setState(() => error = '$e');
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, waits = (left ?? 0) > 0;
    final said = !read
        ? ''
        : left == null
            ? 'That sign-in is over. Start again for a new one.'
            : !waits
                ? 'That sign-in waited too long for the browser. Start again.'
                : 'Waiting for TIDAL, ${clock(left!)} left. Its page very often ends on one that cannot be found, which is nothing wrong: copy the whole address from the browser\'s bar and paste it here. If the browser brings you back to Rillune instead, this closes by itself.';
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(16, 0, 16, 18),
      child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 10, children: [
        if (error.isNotEmpty) Padding(padding: const EdgeInsets.symmetric(horizontal: 6), child: Semantics(liveRegion: true, child: Text(error, style: t.t2.copyWith(color: t.danger)))),
        Padding(padding: const EdgeInsets.symmetric(horizontal: 6), child: Text(said, style: t.t2)),
        Field(address, hint: 'Address from the browser', auto: true, type: TextInputType.url, action: TextInputAction.done, onDone: (_) => finish()),
        Big(busy ? 'Signing in' : 'Finish signing in', busy || !waits ? null : finish, on: true),
        Row(spacing: 8, children: [
          Expanded(child: Big('The page again', page.isEmpty || !waits ? null : () => App.it.browse(page), icon: 'globe', height: 48)),
          Expanded(child: Big('Start again', busy ? null : again, icon: 'reset', height: 48)),
        ]),
      ]),
    );
  }
}

// ----------------------------------------------------------------- files on the phone

/// Reads the phone's music folders, or one the listener chooses.
Future<bool> findMusic([String? folder]) async {
  if (!await App.it.mayReadMusic()) {
    App.it.say('This phone has not let Rillune read the music on it.');
    return false;
  }
  const root = '/storage/emulated/0';
  final got = await App.it.act('scan', {
    'paths': folder != null ? [folder] : Platform.isIOS ? [App.it.folder] : ['$root/Music', '$root/Download', '$root/Audiobooks', '$root/Recordings']
  });
  if (got == null) return false;
  final n = (got['count'] as num).toInt();
  App.it.say(n == 0 ? 'No music was found.' : '${plural(n, 'song')} on this phone');
  App.it.changed();
  return true;
}

class FilesScreen extends StatefulWidget {
  const FilesScreen({super.key});
  @override
  State<FilesScreen> createState() => _FilesState();
}

class _FilesState extends State<FilesScreen> {
  bool busy = false;
  int? count;
  @override
  void initState() {
    super.initState();
    read();
  }

  Future<void> read() async {
    final got = await App.it.act('library', {'kind': 'Local'});
    if (mounted && got is Map) setState(() => count = (got['count'] as num).toInt());
  }

  Future<void> find([String? folder]) async {
    setState(() => busy = true);
    await findMusic(folder);
    await read();
    if (mounted) setState(() => busy = false);
  }

  @override
  Widget build(BuildContext context) => _Page('Music on this phone', (context, t) {
        final folders = ((App.it.settings['watched'] as List?) ?? const []).map((e) => '$e').toList();
        return [
          if (count != null) Padding(padding: const EdgeInsets.fromLTRB(20, 4, 20, 14), child: Text(plural(count!, 'song'), style: t.big(34))),
          Group([
            Entry('Find music', icon: 'search', note: 'Reads Music, Download, Audiobooks and Recordings', end: busy ? const Phases(size: 12, many: 3) : null, onTap: busy ? null : find),
            Entry('Choose a folder', icon: 'files', note: 'What is in it comes in, and what is added later', onTap: busy
                ? null
                : () async {
                    if (!await App.it.mayReadMusic()) return App.it.say('This phone has not let Rillune read the music on it.');
                    final folder = await FilePicker.platform.getDirectoryPath();
                    if (folder != null) await find(folder);
                  }),
            Entry('Import a playlist', icon: 'link', note: 'A link, or an M3U, PLS, XSPF, CSV or JSON file', onTap: () => go(context, const ImportScreen())),
          ]),
          if (folders.isNotEmpty) ...[
            small(context, 'Folders that are looked through'),
            Group([for (final f in folders) Entry(f.split('/').last, note: f, icon: 'files', end: const SizedBox())]),
          ],
        ];
      });
}

// -------------------------------------------------------------- downloads and storage

class StorageScreen extends StatefulWidget {
  const StorageScreen({super.key});
  @override
  State<StorageScreen> createState() => _StorageState();
}

class _StorageState extends State<StorageScreen> {
  List<Map> used = const [];
  @override
  void initState() {
    super.initState();
    read();
  }

  Future<void> read() async {
    final got = await App.it.act('storage');
    if (mounted) setState(() => used = mapsOf(got));
  }

  Future<void> clear(String name) async {
    final freed = await App.it.act('clear', {'name': name});
    if (freed != null) App.it.say('$freed cleared');
    await read();
  }

  @override
  Widget build(BuildContext context) => _Page('Downloads and storage', (context, t) {
        final o = (App.it.phone['download'] as Map? ?? const {}), format = '${o['format'] ?? 'same'}';
        const shown = {'same': 'As it is', 'flac': 'FLAC', 'wav': 'WAV'};
        final all = used.fold(0, (a, u) => a + (u['bytes'] as num).toInt());
        return [
          Group([
            Entry('Downloads', icon: 'downloaded', note: 'What is under way and what is here', onTap: () => go(context, const DownloadsScreen())),
            flag('wifi_only', 'Only over Wi-Fi', 'Downloads wait for it', true),
            flag('with_sound', 'With my sound', 'The Sound Lab goes into the file', true),
          ]),
          gap,
          Group(pad: const EdgeInsets.fromLTRB(16, 12, 16, 14), [
            Text('Save as', style: t.t1),
            const SizedBox(height: 8),
            Segments(shown.values.toList(), shown[format] ?? 'As it is', (v) => App.it.keep('download', {...o, 'format': shown.entries.firstWhere((e) => e.value == v).key})),
          ]),
          small(context, 'What Rillune keeps to be quick. It clears itself, the oldest first: songs at ${App.it.settings['cache_mib'] ?? 512} MB, covers at about 128 MB.'),
          Group([
            for (final u in used) Entry('${u['name']}', note: '${u['size']}', end: Choice('Clear', onTap: (u['bytes'] as num) == 0 ? null : () => clear('${u['name']}'), height: 38)),
            if (all > 0) Entry('Everything that can be cleared', note: 'Downloads and your library stay', end: Choice('Clear', onTap: () => clear(''), height: 38)),
          ]),
        ];
      });
}

// ---------------------------------------------------------------------------- about

class AboutScreen extends StatefulWidget {
  const AboutScreen({super.key});
  @override
  State<AboutScreen> createState() => _AboutState();
}

class _AboutState extends State<AboutScreen> {
  Map? update;
  String looked = '';
  double? fetching;
  Timer? again;

  @override
  void initState() {
    super.initState();
    look();
  }

  @override
  void dispose() {
    again?.cancel();
    super.dispose();
  }

  Future<void> look() async {
    setState(() => looked = 'Looking…');
    try {
      final got = await App.it.ask('update') as Map;
      if (!mounted) return;
      setState(() {
        update = got['found'] as Map?;
        looked = update == null ? 'Up to date' : 'Rillune ${update!['version']} is out';
      });
    } catch (e) {
      if (mounted) setState(() => looked = '$e');
    }
  }

  Future<void> fetch() async {
    if (Platform.isIOS) return onIphone();
    if (update!['file'] != true) return App.it.say('Its package for phones is still being made. Try again in half an hour.');
    setState(() => fetching = 0);
    again = Timer.periodic(const Duration(milliseconds: 400), (_) async {
      final so = await App.it.ask('update_progress');
      if (mounted && fetching != null) setState(() => fetching = (so as num).toDouble());
    });
    final file = await App.it.act('update_get');
    again?.cancel();
    if (mounted) setState(() => fetching = null);
    if (file is String && !await App.it.install(file)) App.it.say('Android did not open the update.');
  }

  /// An iPhone installs nothing by itself: the new package goes to AltStore or SideStore,
  /// which put it over this one with everything in it kept. Without either, the release page.
  Future<void> onIphone() async {
    final url = '${update!['url'] ?? ''}', page = '${update!['page'] ?? ''}';
    if (update!['file'] == true && url.isNotEmpty) {
      final at = Uri.encodeComponent(url);
      for (final store in ['altstore', 'sidestore']) {
        if (await App.it.here('open', '$store://install?url=$at') == true) return;
      }
    }
    if (page.isNotEmpty && await App.it.here('open', page) == true) return App.it.say('Install it with AltStore or SideStore, as the first time.');
    App.it.say('Rillune ${update!['version']} is on GitHub, under Releases.');
  }

  @override
  Widget build(BuildContext context) => _Page('', (context, t) => [
        Column(children: [
          const Stack(alignment: Alignment.center, children: [Moon(230, .86), Mark(size: 84)]),
          Text('Rillune', style: t.big(40)),
          Text('Version $version', style: t.body.copyWith(color: t.muted)),
        ]),
        const SizedBox(height: 18),
        Group([
          Entry(update == null ? 'Updates' : 'Update to ${update!['version']}', icon: 'sync', note: looked, end: fetching != null ? Ring(fetching!, size: 34, width: 4) : update == null ? null : Choice('Update', on: true, onTap: fetch, height: 40), onTap: update == null ? look : null),
          flag('auto_update', 'Look for updates', 'Asks GitHub twice a day, and nothing else'),
        ]),
        if (update != null && '${update!['notes']}'.isNotEmpty) ...[
          small(context, 'What is in it'),
          Group(pad: const EdgeInsets.all(18), [Text('${update!['notes']}'.replaceAll('**', '').replaceAll(RegExp(r'^#+ ', multiLine: true), ''), style: t.t2.copyWith(height: 1.45))]),
        ],
        gap,
        Group([
          Entry('First steps again', icon: 'spark', onTap: () => Navigator.of(context, rootNavigator: true).push(page(const WelcomeScreen()))),
          Entry('What is new', icon: 'info', onTap: () => whatIsNew(context)),
          Entry('Source code', icon: 'globe', note: 'github.com/Apisalam/rillune', onTap: () => App.it.browse('https://github.com/Apisalam/rillune')),
          Entry('Open-source licences', icon: 'files', onTap: () => showLicensePage(context: context, applicationName: 'Rillune', applicationVersion: version, applicationLegalese: 'A music player by apisalam. MIT licence.')),
        ]),
      ]);
}
