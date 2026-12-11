import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../src/site_directory.dart';
import 'site_layer.dart' show networkName;

/// Below this width the chooser is a full-height bottom sheet.
const kChooserSheetWidth = 520.0;

const _accent = Color(0xFF00D8FF);
const _text = Color(0xFFD0D4D8);
const _dim = Color(0xFF8A9198);

/// One selectable row.
class ChooserRow {
  const ChooserRow({required this.site, required this.detail, this.title});

  final RadarSiteInfo site;

  /// After the place: `12 km`, `9 km from 33612`.
  final String detail;

  /// Replaces the usual `KTBW · Tampa, FL` (city rows).
  final String? title;

  String get label =>
      title ??
      '${site.icao} · ${_place(site)}${detail.isEmpty ? '' : ' · $detail'}';
}

String _place(RadarSiteInfo s) =>
    s.state.isEmpty ? s.name : '${s.name}, ${s.state}';

String _km(double? km) => km == null ? '' : '${km.round()} km';

/// `167k`, `1.2M`.
String _population(int n) => n >= 1000000
    ? '${(n / 1e6).toStringAsFixed(1)}M'
    : n >= 1000
    ? '${(n / 1000).round()}k'
    : '$n';

/// Picks a radar: a search field (ICAO, city, state or ZIP code) over the
/// sections Recent and Near you (empty query), or Matches and Cities.
/// Arrow keys move, Enter picks, Esc closes when [dismissible].
class RadarChooserPanel extends StatefulWidget {
  const RadarChooserPanel({
    super.key,
    required this.directory,
    required this.onSelected,
    this.recentSites = const [],
    this.near,
    this.dismissible = true,
    this.onClose,
    this.debounce = const Duration(milliseconds: 100),
  });

  final SiteDirectory directory;
  final ValueChanged<String> onSelected;

  /// ICAOs, most recent first.
  final List<String> recentSites;

  /// The user's location, when known.
  final GeoPoint? near;
  final bool dismissible;
  final VoidCallback? onClose;
  final Duration debounce;

  @override
  State<RadarChooserPanel> createState() => RadarChooserPanelState();
}

class RadarChooserPanelState extends State<RadarChooserPanel> {
  final _query = TextEditingController();
  final _focus = FocusNode();
  Timer? _debounce;
  int _generation = 0;

  /// (section title, rows), in order.
  List<(String, List<ChooserRow>)> sections = const [];
  int _highlight = 0;
  String _searched = '';

  List<ChooserRow> get _rows => [for (final (_, rows) in sections) ...rows];

  /// The highlighted row's index across all sections.
  int get highlight => _highlight;

  @override
  void initState() {
    super.initState();
    _update('');
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _query.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _onChanged(String text) {
    _debounce?.cancel();
    _debounce = Timer(widget.debounce, () => _update(text));
  }

  Future<void> _update(String text) async {
    final generation = ++_generation;
    final query = text.trim();
    final directory = widget.directory;
    final near = widget.near;
    final next = <(String, List<ChooserRow>)>[];
    if (query.isEmpty) {
      final recent = [
        for (final icao in widget.recentSites)
          if (directory.byIcao(icao) case final site?)
            ChooserRow(
              site: site,
              detail: near == null
                  ? ''
                  : _km(
                      distanceKm(
                        near.latDeg,
                        near.lonDeg,
                        site.latDeg,
                        site.lonDeg,
                      ),
                    ),
            ),
      ];
      if (recent.isNotEmpty) next.add(('Recent', recent));
      if (near != null) {
        final nearby = directory.search('', near: near, limit: 8);
        next.add(('Near you', [for (final m in nearby) _row(m)]));
      }
    } else {
      final matches = directory.search(query, near: near, limit: 20);
      if (matches.isNotEmpty)
        next.add(('Matches', [for (final m in matches) _row(m)]));
    }
    _apply(generation, query, next);
    if (query.length >= 3 && !RegExp(r'^\d+$').hasMatch(query)) {
      final cities = await directory.findCities(query);
      if (!mounted || generation != _generation || cities.isEmpty) return;
      final rows = <ChooserRow>[
        for (final c in cities)
          if (directory.nearest(c.latDeg, c.lonDeg) case final site?)
            ChooserRow(
              site: site,
              detail: '',
              title:
                  '${c.name} (pop. ${_population(c.population)}) → ${site.icao} · '
                  '${_km(distanceKm(c.latDeg, c.lonDeg, site.latDeg, site.lonDeg))}',
            ),
      ];
      _apply(generation, query, [...next, ('Cities', rows)]);
    }
  }

  void _apply(
    int generation,
    String query,
    List<(String, List<ChooserRow>)> next,
  ) {
    if (!mounted || generation != _generation) return;
    setState(() {
      sections = next;
      _searched = query;
      _highlight = 0;
    });
  }

  ChooserRow _row(SiteMatchInfo m) {
    final site = widget.directory.sites[m.index];
    final km = _km(m.distanceKm);
    final detail = m.reason == SiteMatchReason.zip && km.isNotEmpty
        ? '$km from ${m.detail}'
        : km;
    return ChooserRow(site: site, detail: detail);
  }

  void _pick(ChooserRow row) => widget.onSelected(row.site.icao);

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent)
      return KeyEventResult.ignored;
    final rows = _rows;
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowDown when rows.isNotEmpty:
        setState(() => _highlight = (_highlight + 1).clamp(0, rows.length - 1));
      case LogicalKeyboardKey.arrowUp when rows.isNotEmpty:
        setState(() => _highlight = (_highlight - 1).clamp(0, rows.length - 1));
      case LogicalKeyboardKey.enter || LogicalKeyboardKey.numpadEnter
          when rows.isNotEmpty:
        _pick(rows[_highlight.clamp(0, rows.length - 1)]);
      case LogicalKeyboardKey.escape:
        if (widget.dismissible) widget.onClose?.call();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    var i = 0;
    final empty = sections.isEmpty && _searched.isNotEmpty;
    return Focus(
      onKeyEvent: _onKey,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
            child: TextField(
              key: const Key('chooserSearch'),
              controller: _query,
              focusNode: _focus,
              autofocus: true,
              onChanged: _onChanged,
              style: const TextStyle(color: _text),
              decoration: const InputDecoration(
                hintText: 'ICAO, city, state or ZIP code',
                hintStyle: TextStyle(color: _dim),
                prefixIcon: Icon(Icons.search, color: _dim),
              ),
            ),
          ),
          Flexible(
            child: empty
                ? Padding(
                    padding: const EdgeInsets.all(16),
                    child: Text(
                      "No radar matches '$_searched'. Try a ZIP code or a state like FL",
                      key: const Key('chooserEmpty'),
                      style: const TextStyle(color: _dim),
                    ),
                  )
                : ListView(
                    shrinkWrap: true,
                    children: [
                      for (final (title, rows) in sections) ...[
                        Padding(
                          padding: const EdgeInsets.fromLTRB(16, 10, 16, 4),
                          child: Text(
                            title,
                            style: const TextStyle(
                              color: _dim,
                              fontSize: 11.5,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ),
                        for (final row in rows) _tile(row, i++),
                      ],
                    ],
                  ),
          ),
        ],
      ),
    );
  }

  Widget _tile(ChooserRow row, int index) {
    final selected = index == _highlight;
    return Material(
      color: selected ? const Color(0x2200D8FF) : Colors.transparent,
      child: InkWell(
        key: ValueKey('chooserRow-$index'),
        onTap: () => _pick(row),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 9),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  row.label,
                  style: const TextStyle(color: _text, fontSize: 13.5),
                ),
              ),
              const SizedBox(width: 8),
              _NetworkBadge(network: row.site.network),
            ],
          ),
        ),
      ),
    );
  }
}

class _NetworkBadge extends StatelessWidget {
  const _NetworkBadge({required this.network});

  final SiteNetwork network;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      decoration: BoxDecoration(
        border: Border.all(color: network == SiteNetwork.tdwr ? _dim : _accent),
        borderRadius: BorderRadius.circular(3),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
        child: Text(
          networkName(network),
          style: TextStyle(
            fontSize: 10.5,
            color: network == SiteNetwork.tdwr ? _dim : _accent,
          ),
        ),
      ),
    );
  }
}

/// Opens the chooser as a dialog, or a full-height bottom sheet on narrow
/// screens. Completes with the chosen ICAO, or `null` when closed.
Future<String?> showRadarChooser(
  BuildContext context, {
  required SiteDirectory directory,
  List<String> recentSites = const [],
  GeoPoint? near,
  bool dismissible = true,
}) {
  Widget panel(BuildContext context) => RadarChooserPanel(
    directory: directory,
    recentSites: recentSites,
    near: near,
    dismissible: dismissible,
    onSelected: (icao) => Navigator.of(context).pop(icao),
    onClose: () => Navigator.of(context).pop(),
  );
  final theme = ThemeData.dark();
  if (MediaQuery.sizeOf(context).width < kChooserSheetWidth) {
    return showModalBottomSheet<String>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      isDismissible: dismissible,
      enableDrag: dismissible,
      backgroundColor: const Color(0xFF181C20),
      builder: (context) {
        // The keyboard (the search field) pushes the sheet up and shortens
        // it, so the list's end stays reachable.
        final keyboard = MediaQuery.viewInsetsOf(context).bottom;
        final height = MediaQuery.sizeOf(context).height * 0.9 - keyboard;
        return Theme(
          data: theme,
          child: Padding(
            padding: EdgeInsets.only(bottom: keyboard),
            child: SizedBox(
              height: math.max(height, 160),
              child: panel(context),
            ),
          ),
        );
      },
    );
  }
  return showDialog<String>(
    context: context,
    barrierDismissible: dismissible,
    builder: (context) => Theme(
      data: theme,
      child: Dialog(
        backgroundColor: const Color(0xFF181C20),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 480, maxHeight: 560),
          child: panel(context),
        ),
      ),
    ),
  );
}
