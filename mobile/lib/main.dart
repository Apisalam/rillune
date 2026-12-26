import 'dart:async';

import 'package:audio_service/audio_service.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import 'app_state.dart';
import 'car.dart';
import 'find.dart';
import 'home.dart';
import 'imports.dart';
import 'library.dart';
import 'lyrics.dart';
import 'pages.dart';
import 'parts.dart';
import 'player.dart';
import 'saving.dart';
import 'settings.dart';
import 'sound.dart';
import 'tone.dart';
import 'welcome.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  // Decoded covers do not pile up: what is on the screen, and a little around it.
  PaintingBinding.instance.imageCache.maximumSizeBytes = 48 << 20;
  PaintingBinding.instance.imageCache.maximumSize = 260;
  SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  LicenseRegistry.addLicense(() async* {
    final own = rootBundle.loadString;
    yield LicenseEntryWithLineBreaks(const ['FFmpeg', 'LAME'], await own('assets/FFmpeg.txt') + await own('assets/LGPL-2.1.txt'));
    yield LicenseEntryWithLineBreaks(const ['Opus'], await own('assets/Opus.txt'));
  });
  String? failed;
  try {
    App.it.look(PlatformDispatcherBrightness.now);
    final dir = await getApplicationSupportDirectory();
    await App.it.start('${dir.path}/rillune');
    version = '${((await App.it.here('version')) ?? '')}';
    await AudioService.init(
      builder: Controls.new,
      config: const AudioServiceConfig(androidNotificationChannelId: 'app.rillune.player.playing', androidNotificationChannelName: 'Playing', androidNotificationIcon: 'drawable/ic_rillune', androidStopForegroundOnPause: true, androidBrowsableRootExtras: {AndroidContentStyle.supportedKey: true, AndroidContentStyle.browsableHintKey: AndroidContentStyle.listItemHintValue, AndroidContentStyle.playableHintKey: AndroidContentStyle.listItemHintValue, 'android.media.browse.SEARCH_SUPPORTED': true}),
    );
    Now.it;
  } catch (e) {
    failed = '$e';
  }
  runApp(Rillune(failed: failed));
}

class PlatformDispatcherBrightness {
  static Brightness get now => WidgetsBinding.instance.platformDispatcher.platformBrightness;
}

class Rillune extends StatefulWidget {
  const Rillune({super.key, this.failed, this.home});
  final String? failed;
  final Widget? home;
  @override
  State<Rillune> createState() => _RilluneState();
}

class _RilluneState extends State<Rillune> with WidgetsBindingObserver {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    didChangeAccessibilityFeatures();
    App.it.look(PlatformDispatcherBrightness.now);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangePlatformBrightness() => App.it.look(PlatformDispatcherBrightness.now);
  @override
  void didChangeAccessibilityFeatures() => App.it.noMotion(WidgetsBinding.instance.platformDispatcher.accessibilityFeatures.disableAnimations);
  @override
  void didHaveMemoryPressure() => PaintingBinding.instance.imageCache.clear();

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
        valueListenable: App.it.tone,
        builder: (context, tone, _) {
          final bars = (tone.light ? SystemUiOverlayStyle.dark : SystemUiOverlayStyle.light).copyWith(statusBarColor: Colors.transparent, systemNavigationBarColor: Colors.transparent, systemNavigationBarContrastEnforced: false, systemNavigationBarIconBrightness: tone.light ? Brightness.dark : Brightness.light);
          return Look(
            tone: tone,
            child: MaterialApp(
              title: 'Rillune',
              theme: tone.theme,
              themeAnimationDuration: tone.moves ? const Duration(milliseconds: 260) : Duration.zero,
              debugShowCheckedModeBanner: false,
              builder: (context, child) {
                final media = MediaQuery.of(context);
                return AnnotatedRegion(
                  value: bars,
                  child: MediaQuery(
                    data: media.copyWith(textScaler: Sized((media.textScaler.scale(14) / 14 * tone.size).clamp(.8, 1.7))),
                    // Round the pages and not in one of them: what the app says is then seen above
                    // the player and every sheet too, with its way back.
                    child: Scaffold(backgroundColor: Colors.transparent, resizeToAvoidBottomInset: false, body: DefaultTextStyle(style: tone.body, child: child!)),
                  ),
                );
              },
              home: widget.home ?? (widget.failed == null ? const Shell() : Material(color: tone.page, child: Nothing('Rillune could not start', widget.failed!, icon: 'alert'))),
            ),
          );
        },
      );
}

/// Small text grows as much as was asked for, and what is large already grows less.
class Sized extends TextScaler {
  const Sized(this.by);
  final double by;
  @override
  double scale(double fontSize) => fontSize * (by <= 1 ? by : 1 + (by - 1) * ((36 - fontSize) / 18).clamp(.1, 1));
  @override
  double get textScaleFactor => by;
  @override
  bool operator ==(Object other) => other is Sized && other.by == by;
  @override
  int get hashCode => by.hashCode;
}

/// The three places, each with its own way back, under the dock.
class Shell extends StatefulWidget {
  const Shell({super.key});
  @override
  State<Shell> createState() => _ShellState();
}

class _ShellState extends State<Shell> with WidgetsBindingObserver {
  int tab = 0;
  final keys = [for (var i = 0; i < 3; i++) GlobalKey<NavigatorState>()], roots = [for (var i = 0; i < 3; i++) GlobalKey()];
  final messenger = GlobalKey<ScaffoldMessengerState>();
  final opened = {0};

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    App.it.message.addListener(say);
    App.it.open = (Widget child) {
      Navigator.of(context).popUntil((r) => r.isFirst);
      keys[tab].currentState?.push(page(child));
    };
    App.it.onAsked = asked;
    WidgetsBinding.instance.addPostFrameCallback((_) => greet());
  }

  /// The first steps once, and what is new once after an update.
  Future<void> greet() async {
    if (!App.it.ready) return;
    if (App.it.phone['welcomed'] != true) {
      await Navigator.of(context).push(page<void>(const WelcomeScreen()));
    } else if (version.isNotEmpty && '${App.it.phone['seen']}'.split('.').take(2).join('.') != version.split('.').take(2).join('.')) {
      await App.it.act('phone_set', {'values': {'seen': version}});
      App.it.phone['seen'] = version;
      if (mounted) await whatIsNew(context);
    }
  }

  /// What was asked for from outside: a shortcut, a widget, a link that was shared.
  Future<void> asked(String what) async {
    if (!mounted) return;
    if (what.startsWith('http')) return App.it.open(ImportScreen(link: what));
    // TIDAL's page sent the listener back: the sign-in is finished here.
    if (what.startsWith('rillune://tidal')) {
      try {
        await App.it.ask('tidal_finish', {'link': what});
        App.it.say('Signed in to TIDAL.');
      } catch (e) {
        // The address pasted a moment before finished it already: that said so, and this
        // address, spent by then, has nothing to add.
        final now = await App.it.ask('accounts').catchError((_) => null);
        if (!(now is Map && (now['tidal'] as Map?)?['in'] == true)) App.it.say('$e');
      }
      await App.it.readServices();
      return;
    }
    if (what.startsWith('say ')) {
      try {
        await Car.it.say(what.substring(4));
      } catch (e) {
        App.it.say('$e');
      }
      return;
    }
    switch (what) {
      case 'search':
        go(1);
        WidgetsBinding.instance.addPostFrameCallback((_) => keys[1].currentState?.push(page(const SearchScreen(opened: true))));
      case 'liked':
        App.it.open(Place.liked());
      case 'downloads':
        App.it.open(const DownloadsScreen());
      case 'player':
        openPlayer(context);
      case 'words':
        openPlayer(context, words: true);
      case 'mix':
        final mixes = mapsOf(await App.it.act('mixes', {'offset': DateTime.now().timeZoneOffset.inSeconds}));
        if (mixes.isNotEmpty) App.it.open(Place.mix(mixes.first.cast<String, dynamic>()));
      case 'sleep':
        await Navigator.of(context).push(page<void>(const SleepScreen()));
      case 'play_liked':
        final songs = tracksOf(await App.it.act('songs_of', {'kind': 'liked'}));
        if (songs.isNotEmpty) await App.it.play(songs..shuffle(), 0, ('liked', '', 'Liked Songs', ''));
      case 'play_mix':
        final mixes = mapsOf(await App.it.act('mixes', {'offset': DateTime.now().timeZoneOffset.inSeconds}));
        if (mixes.isNotEmpty) await App.it.play(tracksOf(mixes.first['tracks']), 0, ('mix', '${mixes.first['key']}', '${mixes.first['title']}', ''));
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    App.it.message.removeListener(say);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused) App.it.act('save');
    if (state == AppLifecycleState.resumed) App.it.onFront?.call();
  }

  void say() {
    final m = App.it.message.value;
    if (m == null || !mounted) return;
    App.it.message.value = null;
    // Above the dock, or near the edge where a page or a sheet lies over it.
    final bottom = m.$4 ?? (Navigator.of(context).canPop() ? 10.0 : dockRoom(context) - MediaQuery.viewPaddingOf(context).bottom + 4);
    ScaffoldMessenger.of(context)
      ..clearSnackBars()
      ..showSnackBar(SnackBar(
        content: Text(m.$1),
        duration: Duration(seconds: m.$2 == null ? 3 : 5),
        margin: EdgeInsets.fromLTRB(14, 0, 14, bottom),
        action: m.$2 == null ? null : SnackBarAction(label: m.$2!, onPressed: m.$3!),
        persist: false,
      ));
  }

  /// Scrolls the page to its top, and says whether there was any way to go.
  bool _toTop(BuildContext? of) {
    ScrollableState? found;
    void look(Element e) {
      if (found != null) return;
      if (e is StatefulElement && e.state is ScrollableState && (e.state as ScrollableState).position.axis == Axis.vertical) {
        found = e.state as ScrollableState;
      } else {
        e.visitChildren(look);
      }
    }

    of?.visitChildElements(look);
    final at = found?.position;
    if (at == null || at.pixels <= 0) return false;
    context.tone.moves ? at.animateTo(0, duration: const Duration(milliseconds: 360), curve: Tone.ease) : at.jumpTo(0);
    return true;
  }

  void go(int i) {
    // A second press on the tab you are on goes back to its first page, then to the top of it.
    if (i == tab) {
      final way = keys[i].currentState;
      if (way?.canPop() == true) {
        way!.popUntil((r) => r.isFirst);
      } else if (!_toTop(roots[i].currentContext) && i == 1) {
        // Search is at its top already: whoever presses it again wants to write.
        way?.push(page(const SearchScreen(opened: true)));
      }
    }
    setState(() {
      opened.add(i);
      tab = i;
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, big = wide(context), low = MediaQuery.sizeOf(context).height < 560;
    final places = IndexedStack(
      index: tab,
      children: [
        for (final (i, screen) in const [HomeScreen(), SearchScreen(), LibraryScreen()].indexed)
          opened.contains(i) ? TickerMode(enabled: i == tab, child: Navigator(key: keys[i], onGenerateRoute: (_) => MaterialPageRoute(builder: (_) => KeyedSubtree(key: roots[i], child: screen)))) : const SizedBox(),
      ],
    );
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (popped, _) async {
        if (popped) return;
        if (await keys[tab].currentState!.maybePop()) return;
        if (tab != 0) return setState(() => tab = 0);
        SystemNavigator.pop();
      },
      child: Scaffold(
        resizeToAvoidBottomInset: false,
        backgroundColor: big ? t.ground : t.page,
        body: Stack(children: [
          if (!big)
            Positioned.fill(child: places)
          else
            Positioned.fill(
              child: SafeArea(
                bottom: false,
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(0, 10, 10, 0),
                  child: Row(children: [
                    SizedBox(
                      width: 84,
                      child: Column(children: [
                        SizedBox(height: low ? 2 : 8),
                        if (!low) ...const [Mark(size: 46), SizedBox(height: 22)],
                        for (final (i, (icon, name)) in Dock.places.indexed)
                          Press(
                            label: name,
                            on: i == tab,
                            pick: true,
                            onTap: () => go(i),
                            child: Padding(
                              padding: EdgeInsets.only(bottom: low ? 8 : 18),
                              child: Column(spacing: 4, children: [
                                AnimatedContainer(duration: t.quick, width: 58, height: 40, alignment: Alignment.center, decoration: BoxDecoration(color: i == tab ? t.box : t.box.withValues(alpha: 0), borderRadius: BorderRadius.circular(20)), child: Glyph(icon, size: 23, color: i == tab ? t.onBox : t.muted)),
                                if (!low) Text(name, textScaler: TextScaler.noScaling, style: t.h3.copyWith(color: i == tab ? t.onBox : t.muted)),
                              ]),
                            ),
                          ),
                        if (!low) const Spacer(),
                        if (!low) Press(label: 'Downloads', onTap: () => App.it.open(const DownloadsScreen()), child: Padding(padding: const EdgeInsets.only(bottom: 130), child: Glyph('downloaded', size: 24, color: t.muted))),
                      ]),
                    ),
                    Expanded(child: ClipRRect(borderRadius: t.r(34), child: MediaQuery.removePadding(context: context, removeTop: true, child: places))),
                    if (MediaQuery.sizeOf(context).width >= 1080) const _Side(),
                  ]),
                ),
              ),
            ),
          if (MediaQuery.viewInsetsOf(context).bottom < 80) Positioned(left: 0, right: 0, bottom: 0, child: ValueListenableBuilder(valueListenable: App.it.hidden, builder: (_, off, dock) => IgnorePointer(ignoring: off, child: AnimatedSlide(offset: Offset(0, off ? 1.2 : 0), duration: t.calm, curve: Tone.ease, child: dock)), child: Dock(tab: tab, onTab: go))),
        ]),
      ),
    );
  }
}

/// On a tablet, what plays stands at the right, as in the window.
class _Side extends StatelessWidget {
  const _Side();
  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it.playing.turned,
        builder: (context, _) {
          final t = context.tone, s = App.it.playing.track;
          if (s == null) return const SizedBox();
          return Container(
            width: 320,
            margin: const EdgeInsets.only(left: 10, bottom: 112),
            padding: const EdgeInsets.all(22),
            decoration: BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [t.washPanel, t.washFoot]), borderRadius: t.r(34)),
            clipBehavior: Clip.antiAlias,
            child: Column(children: [
              SizedBox(
                height: 284,
                child: Stack(alignment: Alignment.center, clipBehavior: Clip.none, children: [
                  SizedBox.square(dimension: 276, child: Halo(s.art, size: 270)),
                  Press(onTap: () => openPlayer(context), label: 'Open the player', child: DecoratedBox(decoration: BoxDecoration(borderRadius: t.r(30), boxShadow: t.shadow()), child: Cover(large(s.art), size: 276, radius: 30))),
                ]),
              ),
              const SizedBox(height: 14),
              Row(children: [
                Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.h2), Text(s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2)])),
                Heart(s, size: 24),
              ]),
              const SizedBox(height: 6),
              const Expanded(child: LyricsView(compact: true, size: 20)),
            ]),
          );
        },
      );
}
