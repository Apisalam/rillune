import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'parts.dart';
import 'tone.dart';

/// A list that is read part by part: what is here of it, how much of that is shown, and where
/// the rest is. A part may begin with what is here already, which is left out.
class Growing<T extends Map> {
  Growing(Iterable<T> first, Map? rest, {required this.of, this.shown = everything}) : _rest = _onward(rest) {
    _add(first);
  }

  /// What the list is made of, in an answer of the core.
  final List<T> Function(Map part) of;
  final all = <T>[];
  final _here = <String>{};
  Map? _rest;

  /// How many are to be shown; there may be fewer.
  int shown;
  static const everything = 1 << 30;
  bool busy = false;

  /// Why the last part did not come. It is asked for again by the same press.
  String error = '';

  static Map? _onward(dynamic more) => more is Map && ('${more['id'] ?? ''}'.isNotEmpty || '${more['token'] ?? ''}'.isNotEmpty) ? more : null;

  /// All of it has been read.
  bool get whole => _rest == null;
  int get seen => math.min(shown, all.length);

  /// Whether there is anything beyond what is shown.
  bool get more => !whole || seen < all.length;

  bool _add(Iterable<T> part) {
    final before = all.length;
    for (final x in part) {
      final id = '${x['id'] ?? ''}';
      if (id.isEmpty || _here.add(id)) all.add(x);
    }
    return all.length > before;
  }

  /// Shows [by] more, and has [ask] read them where they are not here. [changed] is told when
  /// there is something to draw.
  Future<void> grow(int by, Future<dynamic> Function(Map rest) ask, void Function() changed) async {
    if (busy || !more) return;
    final want = seen + by;
    error = '';
    if (all.length < want && !whole) {
      busy = true;
      changed();
      try {
        // A part can hold nothing new. After a few of those there is nothing more to come.
        for (var idle = 0; all.length < want && !whole;) {
          final part = await ask(_rest!) as Map;
          _rest = _onward(part['more']);
          if (!_add(of(part)) && ++idle == 3) _rest = null;
        }
      } catch (e) {
        error = '$e';
      }
      busy = false;
    }
    if (shown != everything) shown = error.isEmpty ? want : math.min(want, math.max(seen, all.length));
    changed();
  }

  void less(int to) {
    shown = to;
    error = '';
  }
}

/// Asks the core for the next part of a list of a page.
Future<dynamic> restOf(Map more) => App.it.ask('rest', {'more': more});

/// What stands under a list that goes on: that it is being read, or why it was not, and the
/// way to more of it. With [seen] it goes on by itself as soon as it is scrolled to.
class Onward extends StatelessWidget {
  const Onward(this.list, this.more, {super.key, this.less, this.seen = false});
  final Growing list;
  final VoidCallback more;
  final VoidCallback? less;
  final bool seen;
  @override
  Widget build(BuildContext context) {
    final t = context.tone;
    if (!list.more && less == null && list.error.isEmpty) return const SizedBox();
    final button = list.error.isNotEmpty ? 'Try again' : 'Show more';
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 4, 16, 4),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        if (list.error.isNotEmpty) Semantics(liveRegion: true, child: Padding(padding: const EdgeInsets.fromLTRB(0, 6, 0, 2), child: Text(list.error, style: t.t2.copyWith(color: t.danger)))),
        Wrap(spacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: [
          if (list.busy)
            const SizedBox(height: finger, child: Padding(padding: EdgeInsets.symmetric(horizontal: 15), child: Center(widthFactor: 1, child: Phases(size: 12, many: 3))))
          else if (list.more)
            _Seen(key: ValueKey('${list.all.length} ${list.seen}'), seen && list.error.isEmpty ? more : null, child: Choice(button, onTap: more)),
          if (less != null) Choice('Show less', onTap: less),
        ]),
      ]),
    );
  }
}

/// Says once that it is there: in a lazy list, that the list was scrolled to its end.
class _Seen extends StatefulWidget {
  const _Seen(this.told, {super.key, required this.child});
  final VoidCallback? told;
  final Widget child;
  @override
  State<_Seen> createState() => _SeenState();
}

class _SeenState extends State<_Seen> {
  @override
  void initState() {
    super.initState();
    if (widget.told != null) WidgetsBinding.instance.addPostFrameCallback((_) => mounted ? widget.told!() : null);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
