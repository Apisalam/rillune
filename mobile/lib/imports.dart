import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'artists.dart';
import 'pages.dart';
import 'parts.dart';
import 'tone.dart';

class ImportScreen extends StatefulWidget {
  const ImportScreen({super.key, this.link = ''});
  final String link;
  @override
  State<ImportScreen> createState() => _ImportState();
}

class _ImportState extends State<ImportScreen> {
  late final link = TextEditingController(text: widget.link);
  String name = '', error = '';
  List<Track>? found;
  bool busy = false;
  final left = <int>{};

  @override
  void initState() {
    super.initState();
    if (widget.link.isNotEmpty) read({'link': widget.link});
  }

  @override
  void dispose() {
    link.dispose();
    super.dispose();
  }

  Future<void> read(Map<String, dynamic> what) async {
    FocusManager.instance.primaryFocus?.unfocus();
    setState(() {
      busy = true;
      error = '';
      found = null;
      left.clear();
    });
    try {
      final got = await App.it.ask('import', what);
      if (!mounted) return;
      setState(() {
        busy = false;
        name = '${got['name']}';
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

  Future<void> paste() async {
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text?.trim() ?? '';
    final url = RegExp(r'https?://\S+').firstMatch(text)?.group(0);
    if (url == null) return App.it.say('There is no link on the clipboard.');
    link.text = url;
    await read({'link': url});
  }

  Future<void> save() async {
    final songs = found!.without(left);
    final id = await App.it.act('playlist_save', {'name': name, 'tracks': songs});
    if (id is! int || !mounted) return;
    App.it.changed();
    App.it.say('Imported ${plural(songs.length, 'song')}');
    Navigator.of(context).pushReplacement(page(Place.playlist(id, name)));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.tone, list = found;
    return Sheet(slivers: [
      one(const Head('Import')),
      one(Padding(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
        child: Field(link, icon: 'link', hint: 'Link to a playlist', type: TextInputType.url, action: TextInputAction.go, onChanged: (_) => setState(() {}), onDone: (v) => v.trim().isEmpty ? null : read({'link': v.trim()}), end: Choice(link.text.trim().isEmpty ? 'Paste' : 'Look', on: true, height: 44, onTap: busy ? null : () => link.text.trim().isEmpty ? paste() : read({'link': link.text.trim()}))),
      )),
      one(Padding(padding: const EdgeInsets.fromLTRB(22, 8, 22, 12), child: Text('Spotify, YouTube, SoundCloud, Apple Music or Deezer. Only public links: nothing is signed in to.', style: t.t2))),
      if (busy) one(Column(children: [const Waiting(), Text('Reading the list, and finding its songs', textAlign: TextAlign.center, style: t.t2)])),
      if (error.isNotEmpty) one(Nothing('That did not work', error, icon: 'alert', small: true)),
      if (!busy && list == null) ...[
        one(Group([
          Entry('Choose a playlist file', icon: 'files', note: 'M3U, PLS, XSPF, CSV or JSON', onTap: () async {
            final picked = await FilePicker.platform.pickFiles();
            final path = picked?.files.single.path;
            if (path != null) await read({'file': path});
          }),
        ])),
      ],
      if (list != null && list.isEmpty) one(const Nothing('Nothing in it', 'The list is empty, or it is private.', icon: 'playlists', small: true)),
      if (list != null && list.isNotEmpty) ...[
        one(Container(
          height: 146,
          margin: const EdgeInsets.symmetric(horizontal: 16),
          decoration: BoxDecoration(color: t.box, borderRadius: BorderRadius.vertical(top: t.r(28).topLeft)),
          clipBehavior: Clip.antiAlias,
          child: Stack(clipBehavior: Clip.hardEdge, children: [
            Positioned(
              right: -14,
              top: -18,
              child: Transform.rotate(angle: .15, child: SizedBox(width: 206, child: Wrap(spacing: 6, runSpacing: 6, children: [for (final c in MixArt.of(list, 9)) Cover(c, size: 64, radius: 14)]))),
            ),
            Positioned.fill(child: DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(colors: [t.box, t.box, t.box.withValues(alpha: 0)], stops: const [0, .4, .96])))),
            Positioned(
              left: 18,
              right: 18,
              bottom: 16,
              child: Press(
                small: .985,
                label: 'Name: $name',
                onTap: () async {
                  final to = await askName(context, 'Name', name);
                  if (to != null && mounted) setState(() => name = to);
                },
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                  Row(spacing: 8, children: [Flexible(child: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.big(27).copyWith(color: t.onBox))), Glyph('rename', size: 17, color: t.onBox)]),
                  Text('${plural(list.length, 'song')} found', style: t.t2.copyWith(color: t.onBox.withValues(alpha: .88))),
                ]),
              ),
            ),
          ]),
        )),
        one(Padding(padding: const EdgeInsets.fromLTRB(16, 12, 16, 8), child: Big('Import ${plural(list.length - left.length, 'song')}', left.length == list.length ? null : save, on: true, height: 56))),
        SliverList.builder(
          itemCount: list.length,
          itemBuilder: (_, i) {
            final s = list[i], out = left.contains(i), spot = Spot();
            return Press(
              small: .985,
              onTap: () => setState(() => out ? left.remove(i) : left.add(i)),
              also: goTo(s),
              child: Reach(spot: spot, child: Opacity(
                opacity: out ? .45 : 1,
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 7),
                  child: Row(spacing: 13, children: [
                    Cover(s.art, size: 44),
                    Expanded(child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t1), s.credits.isEmpty ? Text(s.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: t.t2) : ByLine(s, spot: spot)])),
                    Glyph(out ? 'close' : 'check', size: 20, color: out ? t.faint : t.lit),
                  ]),
                ),
              )),
            );
          },
        ),
      ],
    ]);
  }
}
