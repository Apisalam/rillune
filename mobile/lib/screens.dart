import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'collection.dart';
import 'settings.dart';
import 'widgets.dart';

class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key});
  @override
  State<HomeScreen> createState() => _HomeState();
}

class _HomeState extends State<HomeScreen> {
  List<Track> recent = [], made = [];
  List<Map> shelves = [], mixes = [];
  bool ready = false;
  String chip = 'All';

  List<Map> cards(Map shelf) => [
        for (final c in (shelf['cards'] as List).cast<Map>())
          if (chip == 'All' || (c['track'] != null ? chip == 'Songs' : '${c['kind']}s' == chip)) c
      ];

  @override
  void initState() {
    super.initState();
    load();
  }

  Future<void> load() async {
    // What is on the phone shows at once; the services' part follows.
    final history = await App.it.act('history');
    if (mounted && history != null) setState(() => recent = tracksOf(history).take(6).toList());
    unawaited(lookForUpdate());
    unawaited(App.it.act('mixes', {'offset': DateTime.now().timeZoneOffset.inSeconds}).then((got) {
      if (mounted && got is List) setState(() => mixes = got.cast<Map>());
    }));
    final home = await App.it.act('home');
    if (!mounted) return;
    setState(() {
      ready = true;
      if (home == null) return;
      recent = tracksOf(home['recent']).take(6).toList();
      made = tracksOf(home['made']);
      shelves = (home['shelves'] as List).cast<Map>();
    });
  }

  /// Twice a day at most, and only a line at the bottom when there is one.
  Future<void> lookForUpdate() async {
    if (await App.it.act('update_due') != true) return;
    try {
      final got = await App.it.ask('update');
      if (got['found'] != null) App.it.say('Rillune ${got['found']['version']} is out. Settings has it.');
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    final hour = DateTime.now().hour;
    final greeting = hour < 5 ? 'Good night' : hour < 12 ? 'Good morning' : hour < 18 ? 'Good afternoon' : 'Good evening';
    return SafeArea(
      bottom: false,
      child: RefreshIndicator(
        onRefresh: load,
        child: ListView(padding: const EdgeInsets.only(bottom: 24), children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 8, 12),
            child: Row(children: [
              Expanded(child: Text(greeting, style: const TextStyle(fontSize: 28, fontWeight: FontWeight.w700))),
              IconButton(tooltip: 'Recently played', icon: const Icon(Icons.history), onPressed: () => Navigator.push(context, page(CollectionScreen.history()))),
              IconButton(tooltip: 'Settings', icon: const Icon(Icons.settings_outlined), onPressed: () => Navigator.push(context, page(const SettingsScreen()))),
            ]),
          ),
          pills(const ['All', 'Songs', 'Albums', 'Playlists'], chip, (c) => setState(() => chip = c)),
          const SizedBox(height: 16),
          if (recent.isNotEmpty && (chip == 'All' || chip == 'Songs'))
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: LayoutBuilder(
                builder: (_, box) => Wrap(spacing: 8, runSpacing: 8, children: [
                  for (final (i, t) in recent.indexed)
                    SizedBox(
                      width: (box.maxWidth - 8) / 2,
                      height: 56,
                      child: Material(
                        color: Tone.raised,
                        borderRadius: BorderRadius.circular(8),
                        clipBehavior: Clip.antiAlias,
                        child: InkWell(
                          onTap: () => App.it.play(recent, i),
                          child: Row(children: [
                            Cover(t.art, size: 56, radius: 0),
                            const SizedBox(width: 10),
                            Expanded(child: Text(t.title, maxLines: 2, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600, height: 1.2))),
                          ]),
                        ),
                      ),
                    ),
                ]),
              ),
            ),
          if (mixes.isNotEmpty && (chip == 'All' || chip == 'Playlists'))
            Shelf('Made for you today', [
              for (final m in mixes)
                (
                  art: tracksOf(m['tracks']).map((t) => t.art).firstWhere((a) => a.isNotEmpty, orElse: () => ''),
                  name: '${m['title']}',
                  sub: '${m['why']}',
                  round: false,
                  tap: () => Navigator.push(context, page(CollectionScreen.mix('${m['title']}', '${m['why']}', tracksOf(m['tracks'])))),
                )
            ]),
          if (made.isNotEmpty && (chip == 'All' || chip == 'Songs'))
            Shelf('Made for you', [for (final (i, t) in made.take(30).indexed) (art: t.art, name: t.title, sub: t.artist, round: false, tap: () => App.it.play(made, i))]),
          for (final s in shelves.where((s) => cards(s).isNotEmpty))
            Shelf('${s['title']}', [for (final c in cards(s)) cardOf(context, c, tracksOf([for (final c in s['cards'] as List) if (c['track'] != null) c['track']]))]),
          if (ready && chip != 'All' && recent.isNotEmpty && shelves.every((s) => cards(s).isEmpty) && !(chip == 'Songs' && made.isNotEmpty))
            Nothing(Icons.filter_list_off, 'No ${chip.toLowerCase()} on Home right now', 'Search finds them all.'),
          if (!ready) const Waiting(),
          if (ready && recent.isEmpty && shelves.isEmpty) const Nothing(Icons.headphones, 'Nothing here yet', 'Search for a song, and Home fills with what you play.'),
        ]),
      ),
    );
  }
}

class SearchScreen extends StatefulWidget {
  const SearchScreen({super.key});
  @override
  State<SearchScreen> createState() => _SearchState();
}

class _SearchState extends State<SearchScreen> {
  final field = TextEditingController();
  Timer? settle;
  String source = 'YouTube Music', chip = 'Songs', error = '';
  List<Track> tracks = [];
  List<Map> cards = [];
  bool busy = false;
  int asked = 0;
  bool server = false;

  @override
  void initState() {
    super.initState();
    accounts();
    App.it.addListener(accounts);
  }

  @override
  void dispose() {
    App.it.removeListener(accounts);
    super.dispose();
  }

  /// Only what can answer is offered.
  Future<void> accounts() async {
    final all = await App.it.act('accounts');
    if (!mounted || all == null) return;
    setState(() {
      server = all['server'] != null;
    });
  }

  void typed(String text) {
    settle?.cancel();
    settle = Timer(const Duration(milliseconds: 350), run);
  }

  Future<void> run() async {
    final query = field.text.trim();
    final mine = ++asked;
    if (query.isEmpty) {
      return setState(() {
        tracks = [];
        cards = [];
        busy = false;
      });
    }
    setState(() {
      busy = true;
      error = '';
    });
    try {
      final found = await App.it.ask('search', {'query': query, 'source': source, 'chip': chip});
      if (!mounted || mine != asked) return;
      setState(() {
        tracks = tracksOf(found['tracks']);
        cards = (found['cards'] as List).cast<Map>();
        busy = false;
      });
    } catch (e) {
      if (mounted && mine == asked) {
        setState(() {
          busy = false;
          error = '$e';
          tracks = [];
          cards = [];
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final music = source == 'YouTube Music';
    return SafeArea(
      bottom: false,
      child: Column(children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 12),
          child: TextField(
            controller: field,
            // Pressing a song puts the keyboard away, and it stays away.
            onTapOutside: (_) => FocusManager.instance.primaryFocus?.unfocus(),
            onChanged: typed,
            onSubmitted: (_) => run(),
            textInputAction: TextInputAction.search,
            decoration: InputDecoration(
              hintText: 'What do you want to play?',
              prefixIcon: const Icon(Icons.search),
              suffixIcon: field.text.isEmpty
                  ? null
                  : IconButton(
                      tooltip: 'Clear',
                      icon: const Icon(Icons.close),
                      onPressed: () {
                        field.clear();
                        run();
                      }),
              filled: true,
              fillColor: Tone.raised,
              contentPadding: EdgeInsets.zero,
              border: OutlineInputBorder(borderRadius: BorderRadius.circular(26), borderSide: BorderSide.none),
            ),
          ),
        ),
        pills(['YouTube Music', if (server) 'Music server', 'Internet Archive', 'Local'], source, (s) {
          setState(() => source = s);
          run();
        }),
        if (music) ...[
          const SizedBox(height: 8),
          pills(const ['Songs', 'Albums', 'Artists', 'Playlists', 'Videos'], chip, (s) {
            setState(() => chip = s);
            run();
          }),
        ],
        const SizedBox(height: 8),
        Expanded(
          child: busy
              ? const Waiting()
              : error.isNotEmpty
                  ? Nothing(Icons.cloud_off, 'The search did not work', error)
                  : tracks.isEmpty && cards.isEmpty
                      ? Nothing(Icons.search, field.text.isEmpty ? 'Find something to play' : 'Nothing found', field.text.isEmpty ? 'Songs, albums, artists and playlists.' : 'Try other words, or another source.')
                      : ListView(keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag, children: [
                          for (final c in cards)
                            Builder(builder: (context) {
                              final card = cardOf(context, c, tracks);
                              return ListTile(
                                leading: Cover(card.art, size: 52, round: card.round),
                                title: Text(card.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: titleStyle),
                                subtitle: Text(card.sub, maxLines: 1, overflow: TextOverflow.ellipsis, style: subStyle),
                                onTap: card.tap,
                              );
                            }),
                          for (final (i, t) in tracks.indexed) TrackTile(t, tap: () => App.it.play(tracks, i)),
                        ]),
        ),
      ]),
    );
  }
}

class LibraryScreen extends StatefulWidget {
  const LibraryScreen({super.key});
  @override
  State<LibraryScreen> createState() => _LibraryState();
}

class _LibraryState extends State<LibraryScreen> {
  String tab = 'Playlists';
  List<Map> rows = [];
  int liked = 0;

  @override
  void initState() {
    super.initState();
    load();
    App.it.addListener(load);
  }

  @override
  void dispose() {
    App.it.removeListener(load);
    super.dispose();
  }

  Future<void> load() async {
    final asked = tab;
    final got = await switch (tab) {
      'Playlists' => App.it.act('playlists'),
      'Albums' => App.it.act('groups', {'kind': 'Album'}),
      'Artists' => App.it.act('groups', {'kind': 'Artist'}),
      _ => App.it.act('library', {'kind': 'Local'}),
    };
    if (!mounted || got == null || asked != tab) return;
    setState(() {
      if (tab == 'Playlists') {
        liked = (got['liked'] as num).toInt();
        rows = (got['playlists'] as List).cast<Map>();
      } else {
        rows = ((got is Map ? got['tracks'] : got) as List).cast<Map>();
      }
    });
  }

  @override
  Widget build(BuildContext context) => SafeArea(
        bottom: false,
        child: Column(children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 8, 8),
            child: Row(children: [
              const Expanded(child: Text('Your Library', style: TextStyle(fontSize: 24, fontWeight: FontWeight.w700))),
              IconButton(tooltip: 'Import', icon: const Icon(Icons.download_outlined), onPressed: () => Navigator.push(context, page(const ImportScreen()))),
              IconButton(
                  tooltip: 'Create playlist',
                  icon: const Icon(Icons.add),
                  onPressed: () async {
                    final name = await askName(context, 'New playlist', 'My playlist');
                    if (name == null) return;
                    await App.it.act('playlist_save', {'name': name});
                    App.it.changed();
                  }),
            ]),
          ),
          pills(const ['Playlists', 'Albums', 'Artists', 'Local'], tab, (t) {
            setState(() {
              tab = t;
              rows = [];
            });
            load();
          }),
          const SizedBox(height: 8),
          Expanded(
            child: ListView(children: [
              if (tab == 'Playlists')
                ListTile(
                  leading: Container(width: 56, height: 56, decoration: BoxDecoration(color: const Color(0xff5247d1), borderRadius: BorderRadius.circular(6)), child: const Icon(Icons.favorite)),
                  title: const Text('Liked Songs', style: titleStyle),
                  subtitle: Text(plural(liked, 'song'), style: subStyle),
                  onTap: () => Navigator.push(context, page(CollectionScreen.liked())),
                ),
              if (tab == 'Local')
                for (final (i, t) in tracksOf(rows).indexed) TrackTile(t, tap: () => App.it.play(tracksOf(rows), i))
              else
                for (final r in rows)
                  ListTile(
                    leading: Cover('${r['thumbnail']}', size: 56, round: tab == 'Artists', icon: tab == 'Playlists' ? Icons.queue_music : Icons.album),
                    title: Text('${r['name']}', maxLines: 1, overflow: TextOverflow.ellipsis, style: titleStyle),
                    subtitle: Text(plural((r['count'] as num).toInt(), 'song'), style: subStyle),
                    onTap: () => Navigator.push(
                        context,
                        page(tab == 'Playlists'
                            ? CollectionScreen.playlist((r['id'] as num).toInt(), '${r['name']}')
                            : CollectionScreen.group(tab == 'Albums' ? 'Album' : 'Artist', '${r['name']}'))),
                  ),
              if (rows.isEmpty && tab != 'Playlists')
                Nothing(Icons.library_music_outlined, 'Nothing saved yet', tab == 'Local' ? 'Songs from this phone show here.' : 'Like a song, or put it in a playlist, and it shows here.'),
              if (tab == 'Local')
                Padding(
                  padding: const EdgeInsets.all(16),
                  child: OutlinedButton.icon(
                      icon: const Icon(Icons.folder_open),
                      label: Text(rows.isEmpty ? 'Find the music on this phone' : 'Look again'),
                      onPressed: () => findMusic()),
                ),
            ]),
          ),
        ]),
      );
}

/// Reads the phone's music folders, or one the listener chooses.
Future<void> findMusic([String? folder]) async {
  if (!await App.it.mayReadMusic()) return App.it.say('Android has not let Rillune read the music on this phone.');
  const root = '/storage/emulated/0';
  App.it.say('Looking for music…');
  final got = await App.it.act('scan', {
    'paths': folder != null ? [folder] : ['$root/Music', '$root/Download', '$root/Audiobooks', '$root/Recordings']
  });
  if (got == null) return;
  App.it.say(got['count'] == 0 ? 'No music was found.' : '${plural((got['count'] as num).toInt(), 'song')} on this phone');
  App.it.changed();
}

class ImportScreen extends StatefulWidget {
  const ImportScreen({super.key});
  @override
  State<ImportScreen> createState() => _ImportState();
}

class _ImportState extends State<ImportScreen> {
  final link = TextEditingController(), name = TextEditingController();
  List<Track>? found;
  bool busy = false;
  String error = '';

  Future<void> read(Map<String, dynamic> what) async {
    setState(() {
      busy = true;
      error = '';
      found = null;
    });
    try {
      final got = await App.it.ask('import', what);
      if (!mounted) return;
      setState(() {
        busy = false;
        name.text = '${got['name']}';
        found = tracksOf(got['tracks']);
      });
    } catch (e) {
      if (mounted) {
        setState(() {
          busy = false;
          error = '$e';
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final list = found;
    return Scaffold(
      appBar: AppBar(backgroundColor: Tone.ground, title: const Text('Import', style: TextStyle(fontWeight: FontWeight.w700))),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: list == null
            ? Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 12, children: [
                TextField(controller: link, keyboardType: TextInputType.url, decoration: const InputDecoration(labelText: 'Link to a playlist', border: OutlineInputBorder())),
                const Text('Spotify, YouTube, SoundCloud, Apple Music or Deezer.', style: subStyle),
                FilledButton(onPressed: busy ? null : () => read({'link': link.text.trim()}), child: Text(busy ? 'Looking' : 'Look')),
                OutlinedButton.icon(
                    icon: const Icon(Icons.file_open_outlined),
                    label: const Text('Choose a playlist file'),
                    onPressed: busy
                        ? null
                        : () async {
                            final picked = await FilePicker.platform.pickFiles();
                            final path = picked?.files.single.path;
                            if (path != null) read({'file': path});
                          }),
                if (error.isNotEmpty) Text(error, style: const TextStyle(color: Color(0xffffb4ab))),
              ])
            : Column(spacing: 12, children: [
                TextField(controller: name, decoration: const InputDecoration(labelText: 'Name', border: OutlineInputBorder())),
                Expanded(
                  child: ListView.builder(
                      itemCount: list.length,
                      itemBuilder: (_, i) => ListTile(
                          dense: true,
                          contentPadding: EdgeInsets.zero,
                          title: Text(list[i].title, maxLines: 1, overflow: TextOverflow.ellipsis),
                          subtitle: Text(list[i].artist, maxLines: 1, style: subStyle))),
                ),
                Row(spacing: 8, children: [
                  TextButton(onPressed: () => setState(() => found = null), child: const Text('Back')),
                  Expanded(
                    child: FilledButton(
                        onPressed: () async {
                          final id = await App.it.act('playlist_save', {'name': name.text.trim(), 'tracks': list});
                          if (id == null) return;
                          App.it.changed();
                          App.it.say('Imported ${plural(list.length, 'song')}');
                          if (context.mounted) Navigator.pop(context);
                        },
                        child: Text('Import ${plural(list.length, 'song')}')),
                  ),
                ]),
              ]),
      ),
    );
  }
}
