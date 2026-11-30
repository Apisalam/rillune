import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'widgets.dart';

/// An album, an artist, a playlist, Liked Songs, the history, or a service's page.
class CollectionScreen extends StatefulWidget {
  const CollectionScreen._(this.kind, this.name, {this.id = '', this.songs});
  factory CollectionScreen.group(String kind, String name) => CollectionScreen._(kind, name);
  factory CollectionScreen.playlist(int id, String name) => CollectionScreen._('Playlist', name, id: '$id');
  factory CollectionScreen.remote(String id, String name) => CollectionScreen._('Remote', name, id: id);

  /// The service's own page of it, or what the library has when there is none.
  factory CollectionScreen.lookup(String kind, String name, String words) => CollectionScreen._('Find $kind', name, id: words);
  factory CollectionScreen.liked() => const CollectionScreen._('Liked', 'Liked Songs');
  factory CollectionScreen.history() => const CollectionScreen._('History', 'Recently played');
  factory CollectionScreen.mix(String name, String why, List<Track> songs) => CollectionScreen._('Mix', name, id: why, songs: songs);
  final String kind, name, id;

  /// What a mix of the day is made of: it is here already.
  final List<Track>? songs;

  @override
  State<CollectionScreen> createState() => _CollectionState();
}

class _CollectionState extends State<CollectionScreen> {
  List<Track>? tracks;
  List shelves = const [];
  String name = '', detail = '', art = '', error = '';
  int version = -1;

  @override
  void initState() {
    super.initState();
    name = widget.name;
    load();
    App.it.addListener(refresh);
  }

  @override
  void dispose() {
    App.it.removeListener(refresh);
    super.dispose();
  }

  void refresh() {
    if (widget.id.isEmpty | (widget.kind == 'Playlist') && version != App.it.libraryVersion) load();
  }

  Future<void> load() async {
    version = App.it.libraryVersion;
    try {
      final got = await switch (widget.kind) {
        'Mix' => Future.value({'tracks': widget.songs, 'title': widget.name, 'detail': widget.id, 'thumbnail': '', 'shelves': const []}),
        'Liked' => App.it.ask('library', {'kind': 'Liked'}),
        'History' => App.it.ask('history'),
        'Playlist' => App.it.ask('playlist', {'id': int.parse(widget.id)}),
        'Remote' => App.it.ask('page', {'id': widget.id}),
        'Find Artist' || 'Find Album' => find(widget.kind.substring(5)),
        _ => App.it.ask('group', {'kind': widget.kind, 'name': widget.name}),
      };
      if (!mounted) return;
      setState(() {
        error = '';
        tracks = tracksOf(got is Map ? got['tracks'] : got);
        if (got is Map && got['shelves'] != null) {
          name = '${got['title']}'.isEmpty ? name : '${got['title']}';
          detail = [got['subtitle'], got['detail']].where((s) => '${s ?? ''}'.isNotEmpty).join(' · ');
          art = '${got['thumbnail']}';
          shelves = got['shelves'] as List? ?? const [];
        }
        if (art.isEmpty) art = tracks!.map((t) => t.art).firstWhere((a) => a.isNotEmpty, orElse: () => '');
      });
    } catch (e) {
      if (mounted) setState(() => error = '$e');
    }
  }

  Future<dynamic> find(String kind) async {
    try {
      final got = await App.it.ask('search', {'query': widget.id, 'source': 'YouTube Music', 'chip': '${kind}s'});
      final cards = (got['cards'] as List).cast<Map>();
      final name = widget.name.toLowerCase();
      final card = cards.firstWhere((c) => '${c['title']}'.toLowerCase() == name, orElse: () => cards.first);
      return await App.it.ask('page', {'id': card['id']});
    } catch (_) {
      return App.it.ask('group', {'kind': kind, 'name': widget.name});
    }
  }

  Future<void> menu() async {
    final id = int.parse(widget.id);
    await showModalBottomSheet<void>(
      context: context,
      useRootNavigator: true,
      builder: (c) => SafeArea(
        child: ListTile(
          leading: const Icon(Icons.delete_outline),
          title: const Text('Delete playlist', style: titleStyle),
          subtitle: const Text('The songs stay in your library.', style: subStyle),
          onTap: () async {
            Navigator.pop(c);
            await App.it.act('playlist_delete', {'id': id});
            App.it.changed();
            if (mounted) Navigator.pop(context);
          },
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final list = tracks;
    final length = list == null ? 0.0 : list.fold(0.0, (a, t) => a + t.seconds);
    final note = detail.isNotEmpty ? detail : [if (list != null) plural(list.length, 'song'), if (length > 0) clock(length)].join(' · ');
    final numbered = widget.kind.endsWith('Album');
    return Scaffold(
      body: CustomScrollView(slivers: [
        SliverAppBar(
          pinned: true,
          backgroundColor: Tone.ground,
          title: Text(name, style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w700)),
          actions: [if (widget.kind == 'Playlist') IconButton(tooltip: 'More', icon: const Icon(Icons.more_vert), onPressed: menu)],
        ),
        SliverToBoxAdapter(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 12),
            child: Row(children: [
              if (widget.kind == 'Liked')
                Container(
                    width: 120,
                    height: 120,
                    decoration: BoxDecoration(color: const Color(0xff5247d1), borderRadius: BorderRadius.circular(12)),
                    child: const Icon(Icons.favorite, size: 52))
              else
                Cover(art, size: 120, radius: 12, round: widget.kind.endsWith('Artist')),
              const SizedBox(width: 16),
              Expanded(
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 4, children: [
                  Text(name, maxLines: 3, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 22, fontWeight: FontWeight.w700, height: 1.2)),
                  Text(note, style: subStyle),
                  if (list != null && list.isNotEmpty)
                    Row(children: [
                      IconButton.filled(tooltip: 'Play', icon: const Icon(Icons.play_arrow), onPressed: () => App.it.play(list)),
                      IconButton(
                          tooltip: 'Shuffle',
                          icon: const Icon(Icons.shuffle),
                          onPressed: () async {
                            await App.it.play(list.toList()..shuffle());
                          }),
                      if (widget.kind == 'Mix')
                        TextButton(
                            onPressed: () async {
                              if (await App.it.act('playlist_save', {'name': name, 'tracks': list}) == null) return;
                              App.it.changed();
                              App.it.say('Saved as $name.');
                            },
                            child: const Text('Save')),
                    ]),
                ]),
              ),
            ]),
          ),
        ),
        if (error.isNotEmpty)
          SliverFillRemaining(hasScrollBody: false, child: Nothing(Icons.cloud_off, 'This page could not be opened', error))
        else if (list == null)
          const SliverFillRemaining(hasScrollBody: false, child: Waiting())
        else if (list.isEmpty && shelves.isEmpty)
          const SliverFillRemaining(hasScrollBody: false, child: Nothing(Icons.music_note, 'Nothing here yet', 'Songs you add show up here.'))
        else
          SliverList.builder(
            itemCount: list.length,
            itemBuilder: (_, i) => TrackTile(
              list[i],
              number: numbered ? i + 1 : null,
              tap: () => App.it.play(list, i),
              extra: widget.kind == 'Playlist'
                  ? [
                      (Icons.remove_circle_outline, 'Remove from this playlist', () async {
                        await App.it.act('playlist_remove', {'id': int.parse(widget.id), 'track': list[i].id});
                        App.it.changed();
                      })
                    ]
                  : null,
            ),
          ),
        for (final s in shelves.cast<Map>())
          SliverToBoxAdapter(
            child: Shelf('${s['title']}', [for (final c in (s['cards'] as List).cast<Map>()) cardOf(context, c, tracksOf([for (final c in s['cards'] as List) if (c['track'] != null) c['track']]))]),
          ),
        const SliverToBoxAdapter(child: SizedBox(height: 24)),
      ]),
    );
  }
}
