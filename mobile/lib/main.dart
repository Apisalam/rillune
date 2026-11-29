import 'package:audio_service/audio_service.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:path_provider/path_provider.dart';

import 'app_state.dart';
import 'playing.dart';
import 'screens.dart';
import 'widgets.dart';

void main() async {
  WidgetsFlutterBinding.ensureInitialized();
  SystemChrome.setSystemUIOverlayStyle(const SystemUiOverlayStyle(statusBarColor: Colors.transparent, systemNavigationBarColor: Tone.ground, statusBarIconBrightness: Brightness.light));
  // Covers are decoded at the size they are drawn; this many of them is plenty.
  PaintingBinding.instance.imageCache
    ..maximumSizeBytes = 24 << 20
    ..maximumSize = 200;
  String? failed;
  try {
    final dir = await getApplicationSupportDirectory();
    await App.it.start('${dir.path}/rillune');
    await AudioService.init(
      builder: Controls.new,
      config: const AudioServiceConfig(androidNotificationChannelId: 'app.rillune.player.playing', androidNotificationChannelName: 'Playing', androidStopForegroundOnPause: true),
    );
  } catch (e) {
    failed = '$e';
  }
  runApp(MaterialApp(
    title: 'Rillune',
    theme: theme(),
    debugShowCheckedModeBanner: false,
    home: failed == null ? const Shell() : Scaffold(body: Nothing(Icons.error_outline, 'Rillune could not start', failed)),
  ));
}

/// The three places, each with its own way back, under what plays.
class Shell extends StatefulWidget {
  const Shell({super.key});
  @override
  State<Shell> createState() => _ShellState();
}

class _ShellState extends State<Shell> with WidgetsBindingObserver {
  int tab = 0;
  final keys = [for (var i = 0; i < 3; i++) GlobalKey<NavigatorState>()];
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
  }

  void say() {
    final text = App.it.message.value;
    if (text == null || !mounted) return;
    App.it.message.value = null;
    ScaffoldMessenger.of(context)
      ..clearSnackBars()
      ..showSnackBar(SnackBar(content: Text(text), duration: const Duration(seconds: 3)));
  }

  @override
  Widget build(BuildContext context) => PopScope(
        canPop: false,
        onPopInvokedWithResult: (popped, _) async {
          if (popped) return;
          if (await keys[tab].currentState!.maybePop()) return;
          if (tab != 0) return setState(() => tab = 0);
          SystemNavigator.pop();
        },
        child: Scaffold(
          body: IndexedStack(index: tab, children: [
            for (final (i, screen) in const [HomeScreen(), SearchScreen(), LibraryScreen()].indexed)
              opened.contains(i) ? Navigator(key: keys[i], onGenerateRoute: (_) => MaterialPageRoute(builder: (_) => Scaffold(body: screen))) : const SizedBox(),
          ]),
          bottomNavigationBar: Column(mainAxisSize: MainAxisSize.min, children: [
            const MiniPlayer(),
            NavigationBar(
              height: 64,
              backgroundColor: Tone.ground,
              indicatorColor: Tone.chosen,
              selectedIndex: tab,
              onDestinationSelected: (i) {
                // A second press on the tab you are on goes back to its first page.
                if (i == tab) keys[i].currentState?.popUntil((r) => r.isFirst);
                setState(() {
                  opened.add(i);
                  tab = i;
                });
              },
              destinations: const [
                NavigationDestination(icon: Icon(Icons.home_outlined), selectedIcon: Icon(Icons.home), label: 'Home'),
                NavigationDestination(icon: Icon(Icons.search), label: 'Search'),
                NavigationDestination(icon: Icon(Icons.library_music_outlined), selectedIcon: Icon(Icons.library_music), label: 'Your Library'),
              ],
            ),
          ]),
        ),
      );
}
