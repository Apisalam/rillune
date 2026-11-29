import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'collection.dart';
import 'playing.dart';
import 'screens.dart';
import 'widgets.dart';

class SettingsScreen extends StatefulWidget {
  const SettingsScreen({super.key});
  @override
  State<SettingsScreen> createState() => _SettingsState();
}

class _SettingsState extends State<SettingsScreen> {
  Map accounts = const {};
  Map? update;
  String looked = '';
  double? fetching;
  Timer? again;

  @override
  void initState() {
    super.initState();
    read();
  }

  @override
  void dispose() {
    again?.cancel();
    super.dispose();
  }

  Future<void> read() async {
    final all = await App.it.act('accounts');
    if (mounted && all is Map) setState(() => accounts = all);
  }

  /// A form of a few lines; [send] throws what went wrong.
  Future<void> form(String title, List<String> names, Future<void> Function(List<String>) send, {List<String> start = const [], String? note, bool hidden = true}) async {
    final fields = [for (final (i, _) in names.indexed) TextEditingController(text: i < start.length ? start[i] : '')];
    var error = '', busy = false;
    await showDialog<void>(
      context: context,
      builder: (c) => StatefulBuilder(
        builder: (c, set) => AlertDialog(
          backgroundColor: Tone.raised,
          title: Text(title),
          scrollable: true,
          content: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, spacing: 10, children: [
            if (note != null) Text(note, style: subStyle),
            for (final (i, label) in names.indexed)
              TextField(controller: fields[i], obscureText: hidden && i == names.length - 1, autocorrect: false, enableSuggestions: false, decoration: InputDecoration(labelText: label)),
            if (error.isNotEmpty) Text(error, style: const TextStyle(color: Color(0xffffb4ab))),
          ]),
          actions: [
            TextButton(onPressed: () => Navigator.pop(c), child: const Text('Cancel')),
            FilledButton(
                onPressed: busy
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
                      },
                child: Text(busy ? 'Connecting' : 'Connect')),
          ],
        ),
      ),
    );
    await read();
    App.it.changed();
  }

  Future<void> server() => form('Your music server', ['Address', 'Name', 'Password'],
      (f) => App.it.ask('server', {'server': f[0], 'user': f[1], 'password': f[2]}));

  Future<void> lastfm() => form('Last.fm', ['API key', 'Shared secret'], (f) async {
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
      }, note: 'From your own API account at last.fm/api. They stay on this phone.', start: ['${App.it.settings['lastfm_key'] ?? ''}']);

  Future<void> tidal() => form('TIDAL', ['Client ID', 'Client secret'], (f) async {
        await App.it.ask('set', {
          'values': {'tidal_client': f[0], 'tidal_secret': f[1]}
        });
        App.it.settings['tidal_client'] = f[0];
        final code = await App.it.ask('tidal') as Map;
        await App.it.browse('${code['link']}');
        final every = Duration(seconds: (code['every'] as num).toInt());
        for (var i = 0; i < 150; i++) {
          await Future<void>.delayed(every);
          if (await App.it.ask('tidal_check', {'code': code['code']}) != null) return;
          if (!mounted) return;
        }
        throw 'TIDAL did not hear a yes. Try again.';
      }, note: 'The client TIDAL issued to you. You sign in on TIDAL\'s own page.', start: ['${App.it.settings['tidal_client'] ?? ''}']);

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
    if (update!['file'] != true) return App.it.browse('${update!['page']}');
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

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: App.it,
        builder: (context, _) {
          Widget head(String t) => Padding(padding: const EdgeInsets.fromLTRB(16, 24, 16, 4), child: Text(t, style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w700)));
          Widget flag(String key, String label, [String? note]) => SwitchListTile(
              value: App.it.settings[key] == true, onChanged: (v) => App.it.set(key, v), title: Text(label, style: titleStyle), subtitle: note == null ? null : Text(note, style: subStyle));
          Widget go(String label, String? note, VoidCallback tap) => ListTile(
              title: Text(label, style: titleStyle), subtitle: note == null ? null : Text(note, style: subStyle), trailing: const Icon(Icons.chevron_right, color: Tone.muted), onTap: tap);
          Widget account(String label, String note, bool on, VoidCallback connect, String out) => ListTile(
                title: Text(label, style: titleStyle),
                subtitle: Text(note, style: subStyle),
                trailing: TextButton(
                    onPressed: on
                        ? () async {
                            await App.it.act(out);
                            await read();
                            App.it.changed();
                          }
                        : connect,
                    child: Text(on ? 'Disconnect' : 'Connect')),
              );
          final server = accounts['server'] as Map?, fm = accounts['lastfm'] as Map? ?? const {};
          return Scaffold(
            appBar: AppBar(backgroundColor: Tone.ground, title: const Text('Settings')),
            body: ListView(padding: const EdgeInsets.only(bottom: 24), children: [
              head('Playing'),
              flag('autoplay', 'Keep playing similar songs'),
              flag('normalize', 'Even loudness'),
              flag('best_copy', 'Play the best copy', 'Your own files, your server or TIDAL first'),
              flag('offline', 'Work offline', 'Only what is already on this phone'),
              go('Sound', 'Equaliser, speed and effects', () => soundSheet(context)),
              head('Music on this phone'),
              go('Find music', 'Reads the Music and Download folders', findMusic),
              go('Choose a folder', null, () async {
                if (!await App.it.mayReadMusic()) return App.it.say('Android has not let Rillune read the music on this phone.');
                final folder = await FilePicker.platform.getDirectoryPath();
                if (folder != null) findMusic(folder);
              }),
              go('Import a playlist', 'A link or a playlist file', () => Navigator.push(context, page(const ImportScreen()))),
              head('Accounts'),
              account('Your music server', server == null ? 'Lossless from Navidrome, Jellyfin or any Subsonic server' : '${server['user']} on ${server['server']}', server != null, this.server, 'server_out'),
              account('TIDAL', accounts['tidal'] == null ? 'With the client TIDAL issued to you' : '${accounts['tidal']}', accounts['tidal'] != null, tidal, 'tidal_out'),
              account('Last.fm', fm['user'] == null ? 'Scrobbles what you listen to' : '${fm['user']}${'${fm['note']}'.isEmpty ? '' : '\n${fm['note']}'}', fm['user'] != null, lastfm, 'lastfm_out'),
              if (fm['user'] != null) flag('lastfm_scrobble', 'Scrobble'),
              head('About'),
              go('Stats', 'What you played most', () => Navigator.push(context, page(const StatsScreen()))),
              flag('auto_update', 'Look for updates', 'Asks GitHub twice a day'),
              ListTile(
                title: Text(update == null ? 'Check for updates' : 'Update to ${update!['version']}', style: titleStyle),
                subtitle: fetching != null ? LinearProgressIndicator(value: fetching) : (looked.isEmpty ? null : Text(looked, style: subStyle)),
                trailing: update == null ? null : FilledButton(onPressed: fetching != null ? null : fetch, child: Text(update!['file'] == true ? 'Install' : 'Open')),
                onTap: update == null ? look : null,
              ),
              ListTile(title: const Text('Rillune', style: titleStyle), subtitle: const Text('By apisalam. Built on Riff by rootscripts.\nOpen-source licences', style: subStyle), onTap: () => showLicensePage(context: context, applicationName: 'Rillune')),
            ]),
          );
        },
      );
}

class StatsScreen extends StatefulWidget {
  const StatsScreen({super.key});
  @override
  State<StatsScreen> createState() => _StatsState();
}

class _StatsState extends State<StatsScreen> {
  String range = '4 weeks';
  Map? report;

  @override
  void initState() {
    super.initState();
    read();
  }

  Future<void> read() async {
    final asked = range;
    final got = await App.it.act('stats', {'range': asked});
    if (mounted && asked == range && got is Map) setState(() => report = got);
  }

  @override
  Widget build(BuildContext context) {
    final r = report;
    final songs = [for (final s in (r?['songs'] as List? ?? const [])) ((s['track'] as Map).cast<String, dynamic>(), (s['plays'] as num).toInt())];
    final tracks = [for (final s in songs) s.$1];
    final artists = (r?['artists'] as List? ?? const []).cast<Map>();
    final minutes = ((r?['seconds'] as num? ?? 0) / 60).round();
    Widget count(String n, String what) => Expanded(
          child: Container(
            padding: const EdgeInsets.all(14),
            decoration: BoxDecoration(color: Tone.raised, borderRadius: BorderRadius.circular(12)),
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(n, style: const TextStyle(fontSize: 22, fontWeight: FontWeight.w700)), Text(what, style: subStyle)]),
          ),
        );
    return Scaffold(
      appBar: AppBar(backgroundColor: Tone.ground, title: const Text('Stats')),
      body: ListView(padding: const EdgeInsets.only(bottom: 24), children: [
        pills(const ['4 weeks', '6 months', 'All time'], range, (v) {
          setState(() => range = v);
          read();
        }),
        if (r == null)
          const Waiting()
        else if (songs.isEmpty)
          const Nothing(Icons.bar_chart, 'Nothing played yet', 'What you listen to is counted on this phone only.')
        else ...[
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 0),
            child: Row(spacing: 8, children: [count('${r['plays']}', 'plays'), count('$minutes', 'minutes'), count('${r['song_count']}', 'songs')]),
          ),
          Shelf('Top artists', [
            for (final a in artists) (art: '${a['thumbnail']}', name: '${a['name']}', sub: plural((a['plays'] as num).toInt(), 'play'), round: true, tap: () => App.it.open(CollectionScreen.lookup('Artist', '${a['name']}'.split(', ').first, '${a['name']}')))
          ]),
          const Padding(padding: EdgeInsets.fromLTRB(16, 16, 16, 4), child: Text('Top songs', style: TextStyle(fontSize: 19, fontWeight: FontWeight.w700))),
          for (final (i, s) in songs.indexed) TrackTile({...s.$1, 'artist': [if (s.$1.artist.isNotEmpty) s.$1.artist, plural(s.$2, 'play')].join(' · ')}, tap: () => App.it.play(tracks, i)),
        ],
      ]),
    );
  }
}
