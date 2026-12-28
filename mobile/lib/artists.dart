/// The way from a song to whoever made it: the artists' names under its own are pressed to go
/// there. Of several, one is picked first.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'pages.dart';
import 'parts.dart';
import 'tone.dart';

/// To the page of whoever a song is by.
Future<void> openArtist(BuildContext context, Track s) async {
  final by = s.credits;
  if (by.isEmpty) return;
  FocusManager.instance.primaryFocus?.unfocus();
  if (by.length == 1) return App.it.open(Place.by(by.first));
  await sheet<void>(context, title: 'Go to an artist', (_) => acts([for (final a in by) Act('artist', a.name, () => App.it.open(Place.by(a)))]));
}

/// The same for whoever does not see the names: an action for each of them.
Map<CustomSemanticsAction, VoidCallback> goTo(Track s) => {for (final a in s.credits) CustomSemanticsAction(label: 'Go to ${a.name}'): () => App.it.open(Place.by(a))};

/// Where the artists' names stand in a row, for the row to know.
class Spot {
  _MarkedBox? _box;
}

/// The artists of a song, pressed to go to them, and the [facts] said of it behind them, which
/// are not. It is one line high: the row it stands in
/// lends it the room around it, through a [Reach] with the same [spot].
class ByLine extends StatefulWidget {
  const ByLine(this.song, {super.key, required this.spot, this.facts = '', this.style, this.align, this.scaler, this.lit});
  final Track song;
  final Spot spot;
  final String facts;
  final TextStyle? style;

  /// Its colour while it is pressed.
  final Color? lit;
  final TextAlign? align;
  final TextScaler? scaler;
  @override
  State<ByLine> createState() => _ByLineState();
}

class _ByLineState extends State<ByLine> {
  bool down = false;
  void set(bool v) => mounted && v != down ? setState(() => down = v) : null;
  @override
  Widget build(BuildContext context) {
    final t = context.tone, style = widget.style ?? t.t2;
    final names = widget.song.artist, ink = down ? style.copyWith(color: widget.lit ?? t.lit) : style;
    return GestureDetector(
      // A line this low is no button of its own for a screen reader: its row has the way there
      // among its actions.
      excludeFromSemantics: true,
      onTapDown: (_) => set(true),
      onTapUp: (_) => set(false),
      onTapCancel: () => set(false),
      onTap: () => openArtist(context, widget.song),
      child: _Marked(
        widget.spot,
        names.length,
        child: Text.rich(TextSpan(children: [TextSpan(text: names, style: ink), if (widget.facts.isNotEmpty) TextSpan(text: ' · ${widget.facts}', style: t.digits)]), maxLines: 1, overflow: TextOverflow.ellipsis, textAlign: widget.align, textScaler: widget.scaler, style: style),
      ),
    );
  }
}

class _Marked extends SingleChildRenderObjectWidget {
  const _Marked(this.spot, this.letters, {super.child});
  final Spot spot;

  /// How much of the line the names are.
  final int letters;
  @override
  RenderObject createRenderObject(BuildContext context) => _MarkedBox(spot, letters);
  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) => (renderObject as _MarkedBox)
    ..spot = spot
    ..letters = letters;
}

class _MarkedBox extends RenderProxyBox {
  _MarkedBox(this._spot, this.letters);
  Spot _spot;
  int letters;

  /// Where the names are drawn: neither what is said behind them nor the room beside them.
  Rect get names {
    RenderObject? at = child;
    while (at != null && at is! RenderParagraph) {
      RenderObject? next;
      at.visitChildren((c) => next = c);
      at = next;
    }
    final all = Offset.zero & size;
    if (at is! RenderParagraph) return all;
    final boxes = at.getBoxesForSelection(TextSelection(baseOffset: 0, extentOffset: letters));
    if (boxes.isEmpty) return all;
    final drawn = boxes.map((b) => b.toRect()).reduce((a, b) => a.expandToInclude(b)).intersect(all);
    return drawn.isEmpty ? all : Rect.fromLTRB(drawn.left, 0, drawn.right, size.height);
  }

  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) {
    if (!names.contains(position)) return false;
    result.add(BoxHitTestEntry(this, position));
    return true;
  }

  set spot(Spot to) {
    if (identical(to, _spot)) return;
    if (identical(_spot._box, this)) _spot._box = null;
    _spot = to;
    if (attached) to._box = this;
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _spot._box = this;
  }

  @override
  void detach() {
    if (identical(_spot._box, this)) _spot._box = null;
    super.detach();
  }
}

/// A row that hands its artists' names the presses just around them: as wide as the names, and
/// from right under the song's own name down to the end of the row. Nothing is drawn or laid
/// out differently for it, and everything else in the row stays the row's.
class Reach extends SingleChildRenderObjectWidget {
  const Reach({super.key, required this.spot, this.below = 16, super.child});
  final Spot spot;

  /// How far under the names they are still pressed.
  final double below;

  /// What is pressed for names that stand [at] here in a row this large.
  static Rect around(Rect at, Size row, [double below = 16]) => Rect.fromLTRB(math.max(0, at.left - 6), math.max(0, at.top - 3), math.max(at.right, at.left + 38), math.min(row.height, at.bottom + below));

  @override
  RenderObject createRenderObject(BuildContext context) => _ReachBox(spot, below);
  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) => (renderObject as _ReachBox)
    ..spot = spot
    ..below = below;
}

class _ReachBox extends RenderProxyBox {
  _ReachBox(this.spot, this.below);
  Spot spot;
  double below;
  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) {
    final box = spot._box;
    if (box != null && box.attached && box.hasSize && !box.size.isEmpty) {
      final at = MatrixUtils.transformRect(box.getTransformTo(this), box.names);
      if (!at.contains(position) && Reach.around(at, size, below).contains(position)) {
        final inside = at.deflate(.5);
        return super.hitTest(result, position: Offset(position.dx.clamp(inside.left, inside.right), position.dy.clamp(inside.top, inside.bottom)));
      }
    }
    return super.hitTest(result, position: position);
  }
}

/// A song's name over whoever it is by, where neither is in a row that does something else: the
/// artists' line alone is too low for a finger, so the name of the song above it leads there too.
class SongNames extends StatelessWidget {
  const SongNames(this.song, {super.key, required this.title, required this.by, this.above, this.lines = 1, this.says = ''});
  final Track song;
  final TextStyle title, by;
  final Widget? above;

  /// How many lines the song's name may have, and what is said before it to whoever does not see it.
  final int lines;
  final String says;
  @override
  Widget build(BuildContext context) {
    final credits = song.credits;
    return Press(
      onTap: credits.isEmpty ? null : () => openArtist(context, song),
      label: credits.isEmpty ? null : '$says${song.title}, ${song.artist}. ${credits.length == 1 ? 'Go to ${credits.first.name}' : 'Go to an artist'}',
      small: .985,
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: finger),
        child: Column(mainAxisSize: MainAxisSize.min, mainAxisAlignment: MainAxisAlignment.center, crossAxisAlignment: CrossAxisAlignment.start, children: [
          ?above,
          Text(song.title, maxLines: lines, overflow: TextOverflow.ellipsis, style: title),
          Text(song.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: by),
        ]),
      ),
    );
  }
}
