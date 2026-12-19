import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';

enum AtlasView {
  clusters('Clusters'),
  focus('Focus'),
  lineage('Lineage');

  const AtlasView(this.label);

  final String label;
}

typedef ClustersResult = ({ClustersDto? clusters, AtlasFailure? failure});
typedef FocusResult = ({FocusDto? focus, AtlasFailure? failure});
typedef LineageResult = ({LineageDto? lineage, AtlasFailure? failure});

abstract interface class AtlasDesk {
  Future<ClustersResult> clusters();
  Future<FocusResult> focus(String tag);
  Future<LineageResult> lineage();
}

String atlasFailureMessage(AtlasFailure failure) => switch (failure.problem) {
  AtlasProblem.unknownArea => 'No item carries that area tag.',
  AtlasProblem.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  AtlasProblem.serverUnreachable =>
    'Cannot reach the server. Showing what we saw last.',
  AtlasProblem.boardUnavailable =>
    'The server is up but cannot reach its board database.',
  AtlasProblem.serverMisbehaved =>
    'The server answered in a way this app does not understand. '
        'One of them may be a newer version.',
};

BoardFailure? boardFailureOfAtlas(AtlasProblem problem) => switch (problem) {
  AtlasProblem.unknownArea => null,
  AtlasProblem.runtimeUnavailable => BoardFailure.runtimeUnavailable,
  AtlasProblem.serverUnreachable => BoardFailure.serverUnreachable,
  AtlasProblem.boardUnavailable => BoardFailure.boardUnavailable,
  AtlasProblem.serverMisbehaved => BoardFailure.serverMisbehaved,
};

int? presentPlumeCount(List<AreaDto> areas) {
  if (areas.isEmpty) {
    return 0;
  }
  final known = areas.where((area) => area.plumes != null);
  if (known.isEmpty) {
    return null;
  }
  final names = <String>{for (final area in known) ...area.plumes!};
  return names.length;
}

String _counted(int count, String singular, String plural) =>
    count == 1 ? '1 $singular' : '$count $plural';

bool _isLineageEmpty(LineageDto lineage) =>
    lineage.decisions.isEmpty &&
    lineage.work.isEmpty &&
    lineage.verifications.isEmpty &&
    lineage.questions.isEmpty;

class AtlasScreen extends StatefulWidget {
  const AtlasScreen({
    super.key,
    required this.clusters,
    required this.failure,
    required this.offer,
    required this.view,
    required this.focusedArea,
    required this.onSelectView,
    required this.onSelectArea,
    required this.desk,
  });

  final ClustersDto? clusters;
  final BoardFailure? failure;
  final StartOffer offer;
  final AtlasView view;
  final String? focusedArea;
  final ValueChanged<AtlasView> onSelectView;
  final ValueChanged<String> onSelectArea;
  final AtlasDesk desk;

  @override
  State<AtlasScreen> createState() => _AtlasScreenState();
}

class _AtlasScreenState extends State<AtlasScreen> {
  FocusDto? _focus;
  AtlasFailure? _focusFailure;
  bool _loadingFocus = false;
  String? _loadedFocusTag;
  int _focusRequest = 0;

  LineageDto? _lineage;
  AtlasFailure? _lineageFailure;
  bool _loadingLineage = false;
  int _lineageRequest = 0;

  String? get _targetFocusTag {
    final areas = widget.clusters?.areas ?? const <AreaDto>[];
    if (areas.isEmpty) {
      return null;
    }
    final chosen = widget.focusedArea;
    if (chosen != null && areas.any((area) => area.tag == chosen)) {
      return chosen;
    }
    return areas.first.tag;
  }

  @override
  void initState() {
    super.initState();
    _syncViewData();
  }

  @override
  void didUpdateWidget(AtlasScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final areas = widget.clusters?.areas ?? const <AreaDto>[];
    if (areas.isEmpty && (_focus != null || _loadedFocusTag != null)) {
      _focus = null;
      _loadedFocusTag = null;
      _focusFailure = null;
    }
    if (oldWidget.view != widget.view ||
        oldWidget.focusedArea != widget.focusedArea ||
        oldWidget.clusters != widget.clusters) {
      _syncViewData();
    }
  }

  void _syncViewData() {
    switch (widget.view) {
      case AtlasView.clusters:
        return;
      case AtlasView.focus:
        final tag = _targetFocusTag;
        if (tag != null && tag != _loadedFocusTag && !_loadingFocus) {
          unawaited(_loadFocus(tag));
        }
      case AtlasView.lineage:
        if (_lineage == null && !_loadingLineage && _lineageFailure == null) {
          unawaited(_loadLineage());
        }
    }
  }

  Future<void> _loadFocus(String tag) async {
    final request = ++_focusRequest;
    setState(() {
      _loadingFocus = true;
      _focusFailure = null;
    });
    final result = await widget.desk.focus(tag);
    if (!mounted || request != _focusRequest) {
      return;
    }
    setState(() {
      _loadingFocus = false;
      _loadedFocusTag = tag;
      if (result.focus != null) {
        _focus = result.focus;
      }
      _focusFailure = result.failure;
    });
  }

  Future<void> _loadLineage() async {
    final request = ++_lineageRequest;
    setState(() {
      _loadingLineage = true;
      _lineageFailure = null;
    });
    final result = await widget.desk.lineage();
    if (!mounted || request != _lineageRequest) {
      return;
    }
    setState(() {
      _loadingLineage = false;
      if (result.lineage != null) {
        _lineage = result.lineage;
      }
      _lineageFailure = result.failure;
    });
  }

  void _selectView(AtlasView view) {
    widget.onSelectView(view);
    if (view == AtlasView.lineage) {
      unawaited(_loadLineage());
    } else if (view == AtlasView.focus) {
      final tag = _targetFocusTag;
      if (tag != null) {
        unawaited(_loadFocus(tag));
      }
    }
  }

  (String, String) _headerText() {
    switch (widget.view) {
      case AtlasView.clusters:
        final clusters = widget.clusters;
        if (clusters == null) {
          return (
            'Atlas',
            widget.failure == null ? 'Loading the atlas…' : 'Atlas unavailable',
          );
        }
        if (clusters.areas.isEmpty) {
          return ('Atlas', 'No items on the board yet');
        }
        final areas = _counted(clusters.areas.length, 'area', 'areas');
        final plumes = presentPlumeCount(clusters.areas);
        final subtitle = plumes == null
            ? '$areas · plume presence unavailable'
            : '${_counted(plumes, 'plume', 'plumes')} in $areas';
        return ('Atlas', subtitle);
      case AtlasView.focus:
        return (
          _targetFocusTag ?? 'Focus',
          'Everything one area touches, two steps out',
        );
      case AtlasView.lineage:
        return ('Lineage', 'From decisions to verified work');
    }
  }

  Widget _buildGraphBody(PlumageColors colors) {
    switch (widget.view) {
      case AtlasView.clusters:
        final clusters = widget.clusters;
        if (clusters == null) {
          return _LoadingCanvas(
            message: widget.failure == null ? 'Loading the atlas…' : '',
          );
        }
        if (clusters.areas.isEmpty) {
          return const AtlasEmptyState(
            heading: 'No items on the board yet',
            detail: 'Tagged items appear here as areas, linked by the tags they share.',
          );
        }
        return _ClustersCanvasSummary(
          clusters: clusters,
          onSelectArea: (tag) {
            widget.onSelectArea(tag);
            _selectView(AtlasView.focus);
          },
        );
      case AtlasView.focus:
        final clusters = widget.clusters;
        if (clusters == null) {
          return _LoadingCanvas(
            message: widget.failure == null ? 'Loading the atlas…' : '',
          );
        }
        if (clusters.areas.isEmpty) {
          return const AtlasEmptyState(
            heading: 'No areas to focus on yet',
            detail: 'Add tagged items to the board to inspect an area and its neighbours two steps out.',
          );
        }
        final focus = _focus;
        if (focus == null) {
          return _LoadingCanvas(
            message: _focusFailure == null ? 'Loading area focus…' : '',
          );
        }
        return _FocusCanvasSummary(focus: focus);
      case AtlasView.lineage:
        final lineage = _lineage;
        if (lineage == null) {
          return _LoadingCanvas(
            message: _lineageFailure == null ? 'Loading the lineage…' : '',
          );
        }
        if (_isLineageEmpty(lineage)) {
          return const AtlasEmptyState(
            heading: 'No decisions or items to trace yet',
            detail: 'Decisions, work items, verifications and questions appear here once they exist.',
          );
        }
        return _LineageCanvasSummary(lineage: lineage);
    }
  }

  Widget _buildInspectorBody(PlumageColors colors) {
    switch (widget.view) {
      case AtlasView.clusters:
        final clusters = widget.clusters;
        if (clusters == null) {
          return _EmptyInspector(
            subtitle: widget.failure == null
                ? 'Loading the atlas…'
                : 'Atlas unavailable',
          );
        }
        if (clusters.areas.isEmpty) {
          return const _EmptyInspector(subtitle: 'No items yet');
        }
        final plumes = presentPlumeCount(clusters.areas);
        return _ClustersInspector(clusters: clusters, plumes: plumes);
      case AtlasView.focus:
        final clusters = widget.clusters;
        if (clusters == null || clusters.areas.isEmpty) {
          return const _EmptyInspector(subtitle: 'No areas yet');
        }
        final focus = _focus;
        if (focus == null) {
          return _EmptyInspector(
            subtitle: _focusFailure == null
                ? 'Loading area focus…'
                : 'Area focus unavailable',
          );
        }
        return _FocusInspector(focus: focus);
      case AtlasView.lineage:
        final lineage = _lineage;
        if (lineage == null) {
          return _EmptyInspector(
            subtitle: _lineageFailure == null
                ? 'Loading the lineage…'
                : 'Lineage unavailable',
          );
        }
        if (_isLineageEmpty(lineage)) {
          return const _EmptyInspector(subtitle: 'No items yet');
        }
        return _LineageInspector(lineage: lineage);
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final viewFailure = switch (widget.view) {
      AtlasView.clusters => null,
      AtlasView.focus => _focusFailure,
      AtlasView.lineage => _lineageFailure,
    };
    final activeBoardFailure =
        widget.failure ??
        (viewFailure == null ? null : boardFailureOfAtlas(viewFailure.problem));
    final (title, subtitle) = _headerText();

    final graph = Semantics(
      container: true,
      label: 'Atlas graph',
      child: Container(
        key: const Key('atlas-graph'),
        color: colors.canvas,
        padding: AtlasSpacing.graphPadding,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AtlasHeader(
              title: title,
              subtitle: subtitle,
              view: widget.view,
              onSelectView: _selectView,
            ),
            const SizedBox(height: AtlasSpacing.graphGap),
            Expanded(child: _buildGraphBody(colors)),
          ],
        ),
      ),
    );

    final inspectorContent = _buildInspectorBody(colors);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (BoardNotice.isNeeded(activeBoardFailure, widget.offer))
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 0),
            child: BoardNotice(
              failure: activeBoardFailure,
              offer: widget.offer,
            ),
          )
        else if (viewFailure != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 0),
            child: FailureBanner(message: atlasFailureMessage(viewFailure)),
          ),
        Expanded(
          child: AtlasSplitLayout(graph: graph, sidePanel: inspectorContent),
        ),
      ],
    );
  }
}

class AtlasHeader extends StatelessWidget {
  const AtlasHeader({
    super.key,
    required this.title,
    required this.subtitle,
    required this.view,
    required this.onSelectView,
  });

  final String title;
  final String subtitle;
  final AtlasView view;
  final ValueChanged<AtlasView> onSelectView;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return SizedBox(
      width: double.infinity,
      child: Wrap(
        alignment: WrapAlignment.spaceBetween,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: AtlasSpacing.headerGap,
        runSpacing: AtlasSpacing.sectionGap,
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Semantics(
                header: true,
                child: Text(
                  title,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 26,
                    fontWeight: FontWeight.w600,
                    letterSpacing: -0.26,
                  ),
                ),
              ),
              const SizedBox(height: 2),
              Text(
                subtitle,
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
            ],
          ),
          AtlasViewSwitch(selected: view, onSelect: onSelectView),
        ],
      ),
    );
  }
}

class AtlasViewSwitch extends StatelessWidget {
  const AtlasViewSwitch({
    super.key,
    required this.selected,
    required this.onSelect,
  });

  final AtlasView selected;
  final ValueChanged<AtlasView> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      container: true,
      label: 'Graph layout',
      child: Container(
        key: const Key('atlas-view-switch'),
        padding: const EdgeInsets.all(3),
        decoration: BoxDecoration(
          color: colors.raised,
          borderRadius: BorderRadius.circular(AtlasSpacing.radius),
          border: Border.all(color: colors.line),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final view in AtlasView.values)
              _AtlasViewOption(
                view: view,
                isSelected: view == selected,
                onTap: () => onSelect(view),
              ),
          ],
        ),
      ),
    );
  }
}

class _AtlasViewOption extends StatelessWidget {
  const _AtlasViewOption({
    required this.view,
    required this.isSelected,
    required this.onTap,
  });

  final AtlasView view;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: isSelected,
      label: view.label,
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: isSelected ? colors.panel : Colors.transparent,
        borderRadius: BorderRadius.circular(AtlasSpacing.segmentRadius),
        child: InkWell(
          borderRadius: BorderRadius.circular(AtlasSpacing.segmentRadius),
          focusColor: colors.focus.withValues(alpha: 0.3),
          hoverColor: colors.panel.withValues(alpha: 0.5),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
            child: Text(
              view.label,
              style: TextStyle(
                color: isSelected ? colors.text : colors.textMuted,
                fontSize: 13,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class AtlasSplitLayout extends StatelessWidget {
  const AtlasSplitLayout({
    super.key,
    required this.graph,
    required this.sidePanel,
  });

  final Widget graph;
  final Widget sidePanel;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return LayoutBuilder(
      builder: (context, space) {
        final isWide = space.maxWidth >= AtlasSpacing.splitWidth;
        final panel = Semantics(
          container: true,
          label: 'Inspector',
          child: Container(
            key: const Key('atlas-side-panel'),
            decoration: BoxDecoration(
              color: colors.panel,
              border: isWide
                  ? Border(left: BorderSide(color: colors.line))
                  : Border(top: BorderSide(color: colors.line)),
            ),
            padding: AtlasSpacing.inspectorPadding,
            child: isWide ? SingleChildScrollView(child: sidePanel) : sidePanel,
          ),
        );
        if (isWide) {
          return Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(child: graph),
              SizedBox(width: AtlasSpacing.inspectorWidth, child: panel),
            ],
          );
        }
        final graphHeight = (space.maxHeight * 0.6).clamp(320.0, 520.0);
        return SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SizedBox(height: graphHeight, child: graph),
              panel,
            ],
          ),
        );
      },
    );
  }
}

class AtlasEmptyState extends StatelessWidget {
  const AtlasEmptyState({
    super.key,
    required this.heading,
    required this.detail,
  });

  final String heading;
  final String detail;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 420),
        child: Container(
          padding: const EdgeInsets.all(24),
          decoration: BoxDecoration(
            color: colors.panel,
            borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
            border: Border.all(color: colors.line),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                heading,
                textAlign: TextAlign.center,
                style: TextStyle(
                  color: colors.text,
                  fontSize: 16,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 8),
              Text(
                detail,
                textAlign: TextAlign.center,
                style: TextStyle(
                  color: colors.textMuted,
                  fontSize: 13,
                  height: 1.45,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _LoadingCanvas extends StatelessWidget {
  const _LoadingCanvas({required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Center(
      child: Text(message, style: TextStyle(color: colors.textMuted)),
    );
  }
}

class _EmptyInspector extends StatelessWidget {
  const _EmptyInspector({required this.subtitle});

  final String subtitle;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'Inspector',
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(subtitle, style: TextStyle(color: colors.textMuted, fontSize: 13)),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Text(
          'When the board has items, selecting an area, item or decision shows its details here.',
          style: TextStyle(color: colors.text2, fontSize: 14, height: 1.5),
        ),
      ],
    );
  }
}

class _MetricTile extends StatelessWidget {
  const _MetricTile({required this.value, required this.label});

  final String value;
  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: colors.raised,
        borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            value,
            style: TextStyle(
              color: colors.text,
              fontSize: 20,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 2),
          Text(label, style: TextStyle(color: colors.textMuted, fontSize: 12)),
        ],
      ),
    );
  }
}

class _ClustersCanvasSummary extends StatelessWidget {
  const _ClustersCanvasSummary({
    required this.clusters,
    required this.onSelectArea,
  });

  final ClustersDto clusters;
  final ValueChanged<String> onSelectArea;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Center(
      child: SingleChildScrollView(
        child: Wrap(
          spacing: AtlasSpacing.sectionGap,
          runSpacing: AtlasSpacing.sectionGap,
          alignment: WrapAlignment.center,
          children: [
            for (final (index, area) in clusters.areas.indexed)
              _AreaPill(
                area: area,
                color: colors.areaColor(index),
                onTap: () => onSelectArea(area.tag),
              ),
          ],
        ),
      ),
    );
  }
}

class _AreaPill extends StatelessWidget {
  const _AreaPill({
    required this.area,
    required this.color,
    required this.onTap,
  });

  final AreaDto area;
  final Color color;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final plumes = area.plumes;
    final plumeText = plumes == null
        ? 'plumes unavailable'
        : _counted(plumes.length, 'plume', 'plumes');
    return Material(
      color: colors.panel,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
        side: BorderSide(color: colors.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        focusColor: colors.focus.withValues(alpha: 0.3),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 10,
                height: 10,
                decoration: BoxDecoration(color: color, shape: BoxShape.circle),
              ),
              const SizedBox(width: 10),
              Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    area.tag,
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  Text(
                    '${_counted(area.items, 'item', 'items')} · $plumeText',
                    style: TextStyle(color: colors.textMuted, fontSize: 12),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _FocusCanvasSummary extends StatelessWidget {
  const _FocusCanvasSummary({required this.focus});

  final FocusDto focus;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final neighbours = focus.neighbours;
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 460),
        child: Container(
          padding: const EdgeInsets.all(24),
          decoration: BoxDecoration(
            color: colors.panel,
            borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
            border: Border.all(color: colors.line),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                focus.area.tag,
                style: TextStyle(
                  color: colors.text,
                  fontSize: 18,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 8),
              Text(
                neighbours.isEmpty
                    ? 'No neighbouring areas share tags with ${focus.area.tag}.'
                    : '${_counted(neighbours.length, 'neighbouring area', 'neighbouring areas')} within two steps.',
                textAlign: TextAlign.center,
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _LineageCanvasSummary extends StatelessWidget {
  const _LineageCanvasSummary({required this.lineage});

  final LineageDto lineage;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 460),
        child: Container(
          padding: const EdgeInsets.all(24),
          decoration: BoxDecoration(
            color: colors.panel,
            borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
            border: Border.all(color: colors.line),
          ),
          child: Text(
            '${_counted(lineage.decisions.length, 'decision', 'decisions')}, '
            '${_counted(lineage.work.length, 'work item', 'work items')}, '
            '${_counted(lineage.verifications.length, 'verification', 'verifications')}',
            textAlign: TextAlign.center,
            style: TextStyle(color: colors.text2, fontSize: 14),
          ),
        ),
      ),
    );
  }
}

class _ClustersInspector extends StatelessWidget {
  const _ClustersInspector({required this.clusters, required this.plumes});

  final ClustersDto clusters;
  final int? plumes;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final plumeValue = plumes == null ? 'Not available' : '$plumes';
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'Areas',
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          'Board work grouped by tag',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Row(
          children: [
            Expanded(
              child: _MetricTile(
                value: '${clusters.areas.length}',
                label: 'areas',
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _MetricTile(
                value: '${clusters.links.length}',
                label: 'links',
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        _MetricTile(value: plumeValue, label: 'plumes present'),
      ],
    );
  }
}

class _FocusInspector extends StatelessWidget {
  const _FocusInspector({required this.focus});

  final FocusDto focus;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final area = focus.area;
    final plumes = area.plumes;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          area.tag,
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          _counted(area.items, 'item', 'items'),
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Row(
          children: [
            Expanded(
              child: _MetricTile(value: '${area.open}', label: 'open'),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _MetricTile(value: '${area.waiting}', label: 'waiting'),
            ),
          ],
        ),
        const SizedBox(height: 10),
        _MetricTile(
          value: plumes == null ? 'Not available' : '${plumes.length}',
          label: 'plumes present',
        ),
      ],
    );
  }
}

class _LineageInspector extends StatelessWidget {
  const _LineageInspector({required this.lineage});

  final LineageDto lineage;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'Lineage',
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          'Decisions, work and verification',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Row(
          children: [
            Expanded(
              child: _MetricTile(
                value: '${lineage.decisions.length}',
                label: 'decisions',
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _MetricTile(
                value: '${lineage.work.length}',
                label: 'work',
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            Expanded(
              child: _MetricTile(
                value: '${lineage.verifications.length}',
                label: 'verifications',
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _MetricTile(
                value: '${lineage.questions.length}',
                label: 'questions',
              ),
            ),
          ],
        ),
      ],
    );
  }
}
