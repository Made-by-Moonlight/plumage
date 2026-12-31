import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'item_sheet.dart';
import 'markdown_text.dart';
import 'project_screen.dart';

const columnWidth = 220.0;
const columnStep = 270.0;
const nodeHeight = 58.0;
const rowStep = 68.0;
const mapTop = 58.0;
const mapWidth = 1300.0;
const aloneShown = 4;
const columnHeads = [
  ('Under way', 'other work waits on these'),
  ('Can start now', 'the number is how many it frees'),
  ('Then', 'waits on one step'),
  ('After that', 'waits on two'),
  ('Later', 'waits on three or more'),
];

String plannedFailureMessage(PlannedProblem problem) => switch (problem) {
  PlannedProblem.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  PlannedProblem.serverUnreachable => 'Cannot reach the server.',
  PlannedProblem.boardUnavailable =>
    'The server is up but cannot reach its board database.',
  PlannedProblem.serverMisbehaved =>
    'The server answered in a way this app does not understand.',
};

String levelWords(IdeaLevelDto level) => switch (level) {
  IdeaLevelDto.keep => 'Keep',
  IdeaLevelDto.workItOut => 'Work it out',
  IdeaLevelDto.buildIt => 'Build it',
};

Color noteColor(PlumageColors colors, PlannedStandingDto standing) =>
    switch (standing) {
      PlannedStandingDto.needsYou => colors.attention,
      PlannedStandingDto.canStart => colors.work,
      PlannedStandingDto.underWay => colors.textMuted,
      PlannedStandingDto.waiting => colors.textMuted,
    };

String aimWords(PlannedFeatureDto feature, bool aiming) {
  if (aiming) {
    return 'Stop aiming for this';
  }
  return switch (feature.standing) {
    PlannedStandingDto.underWay ||
    PlannedStandingDto.needsYou => 'Finish this first',
    PlannedStandingDto.canStart || PlannedStandingDto.waiting => 'Aim for this',
  };
}

String whereWords(PlannedFeatureDto feature) {
  final project = feature.project;
  return project == null ? feature.note : '$project, ${feature.note}';
}

Offset nodeAt(PlannedFeatureDto feature) =>
    Offset(feature.column * columnStep, mapTop + feature.row * rowStep);

enum EdgeKind { cold, needed, freed }

class Edge {
  const Edge(this.from, this.to, this.kind);

  final PlannedFeatureDto from;
  final PlannedFeatureDto to;
  final EdgeKind kind;
}

List<Edge> edgesOf(PlannedDto planned, PlannedFeatureDto? chosen) {
  final byName = {for (final one in planned.features) one.name: one};
  final before = {for (final one in chosen?.first ?? <RelatedDto>[]) one.name};
  final after = {for (final one in chosen?.frees ?? <RelatedDto>[]) one.name};
  final edges = <Edge>[];
  for (final to in planned.features) {
    for (final name in to.needs) {
      final from = byName[name];
      if (from == null) {
        continue;
      }
      final needed =
          chosen != null &&
          (to.name == chosen.name || before.contains(to.name)) &&
          before.contains(from.name);
      final freed =
          chosen != null &&
          after.contains(to.name) &&
          (from.name == chosen.name || after.contains(from.name));
      edges.add(
        Edge(
          from,
          to,
          needed
              ? EdgeKind.needed
              : freed
              ? EdgeKind.freed
              : EdgeKind.cold,
        ),
      );
    }
  }
  return edges;
}

Path edgePath(Edge edge) {
  final a = nodeAt(edge.from);
  final b = nodeAt(edge.to);
  final x1 = a.dx + columnWidth;
  final y1 = a.dy + nodeHeight / 2;
  final y2 = b.dy + nodeHeight / 2;
  final path = Path()..moveTo(x1, y1);
  if (b.dx - a.dx < 300) {
    path.cubicTo(x1 + 25, y1, b.dx - 25, y2, b.dx, y2);
  } else {
    final under = b.dy + nodeHeight + 5;
    path
      ..cubicTo(x1 + 25, y1, x1 + 25, under, x1 + 50, under)
      ..lineTo(b.dx - 50, under)
      ..cubicTo(b.dx - 25, under, b.dx - 25, y2, b.dx, y2);
  }
  return path;
}

class PlannedView extends StatefulWidget {
  const PlannedView({
    super.key,
    required this.desk,
    required this.refresh,
    this.isPaused = false,
  });

  final BoardDesk desk;
  final Object? refresh;
  final bool isPaused;

  @override
  State<PlannedView> createState() => _PlannedViewState();
}

class _PlannedViewState extends State<PlannedView> {
  PlannedDto? planned;
  PlannedFailure? failure;
  String? only;
  String? aim;
  String? chosen;
  String? message;
  bool showAllAlone = false;
  int loads = 0;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  @override
  void didUpdateWidget(PlannedView old) {
    super.didUpdateWidget(old);
    if (!identical(old.refresh, widget.refresh)) {
      unawaited(load());
    }
  }

  Future<void> load() async {
    final turn = ++loads;
    final opened = await widget.desk.openPlanned(only, aim);
    if (!mounted || turn != loads) {
      return;
    }
    setState(() {
      planned = opened.planned ?? planned;
      failure = opened.failure;
      final kept = opened.planned;
      if (kept != null) {
        only = kept.only;
        if (aim != kept.aiming) {
          final left = aim;
          aim = kept.aiming;
          if (left != null) {
            unawaited(widget.desk.aimFor(left, false));
          }
        }
      }
      if (kept != null && !kept.features.any((one) => one.name == chosen)) {
        chosen = kept.features.firstOrNull?.name;
      }
    });
  }

  Future<void> pick(String name) async {
    final onMap = planned?.features.any((one) => one.name == name) ?? false;
    if (onMap) {
      setState(() => chosen = name);
      return;
    }
    await stopAiming();
    only = _suspendedProjectOf(name);
    message = null;
    chosen = name;
    await load();
  }

  String? _suspendedProjectOf(String name) {
    for (final feature in planned?.features ?? const <PlannedFeatureDto>[]) {
      for (final one in [...feature.first, ...feature.frees]) {
        if (one.name == name && one.suspended) {
          return one.project ?? feature.project;
        }
      }
    }
    return null;
  }

  Future<void> stopAiming() async {
    final aimed = aim;
    if (aimed == null) {
      return;
    }
    aim = null;
    await widget.desk.aimFor(aimed, false);
  }

  Future<void> filterBy(String? project) async {
    await stopAiming();
    only = project;
    chosen = null;
    message = null;
    await load();
  }

  Future<void> toggleAim(PlannedFeatureDto feature) async {
    final stopping = aim == feature.name;
    if (!stopping) {
      await stopAiming();
    }
    final refused = await widget.desk.aimFor(feature.name, !stopping);
    if (!mounted) {
      return;
    }
    if (refused != null) {
      setState(() => message = refused.reason);
      return;
    }
    message = null;
    aim = stopping ? null : feature.name;
    await load();
  }

  Future<void> setLevel(PlannedIdeaDto idea, IdeaLevelDto level) async {
    final refused = await widget.desk.setIdeaLevel(
      idea.projectId,
      idea.number,
      level,
    );
    if (!mounted) {
      return;
    }
    if (refused != null) {
      setState(() => message = projectFailureMessage(refused));
      return;
    }
    await load();
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = planned;
    if (shown == null) {
      final problem = failure;
      return Center(
        child: Text(
          problem == null
              ? 'Loading what is planned…'
              : plannedFailureMessage(problem.problem),
          style: TextStyle(color: colors.textMuted),
        ),
      );
    }
    final current = shown.features
        .where((one) => one.name == chosen)
        .firstOrNull;
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(28, 22, 28, 32),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _head(colors, shown),
          const SizedBox(height: 20),
          if (current != null) ...[
            _Chosen(
              feature: current,
              aiming: aim == current.name,
              message: message,
              onAim: () => toggleAim(current),
              onPick: pick,
            ),
            const SizedBox(height: 20),
            _Map(planned: shown, chosen: current, onPick: pick),
          ] else
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 24),
              child: Text(
                'Nothing is planned.',
                style: TextStyle(color: colors.textMuted),
              ),
            ),
          if (current == null && message != null)
            Text(message!, style: TextStyle(color: colors.attention)),
          const SizedBox(height: 20),
          Container(
            decoration: BoxDecoration(
              border: Border(top: BorderSide(color: colors.line)),
            ),
            padding: const EdgeInsets.only(top: 20),
            child: _Split(
              spacing: 56,
              runSpacing: 28,
              parts: [
                _Part(flex: 1, minWidth: 280, child: _alone(colors, shown)),
                _Part(flex: 2, minWidth: 300, child: _ideas(colors, shown)),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _head(PlumageColors colors, PlannedDto shown) => Wrap(
    alignment: WrapAlignment.spaceBetween,
    crossAxisAlignment: WrapCrossAlignment.center,
    spacing: 24,
    runSpacing: 12,
    children: [
      Semantics(
        header: true,
        child: Text(
          shown.head,
          style: TextStyle(
            color: colors.text,
            fontSize: 24,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
      if (shown.projects.length > 1 ||
          only != null ||
          shown.hasSuspended ||
          (shown.projects.isNotEmpty &&
              shown.features.isEmpty &&
              shown.onTheirOwn.isEmpty &&
              shown.ideas.isEmpty))
        Wrap(
          spacing: 4,
          children: [
            _Choice(
              label: 'All projects',
              isSelected: only == null,
              onTap: () => filterBy(null),
            ),
            for (final project in shown.projects)
              _Choice(
                label: project,
                isSelected: only == project,
                onTap: () => filterBy(project),
              ),
          ],
        ),
    ],
  );

  Widget _alone(PlumageColors colors, PlannedDto shown) {
    final all = shown.onTheirOwn;
    final listed = showAllAlone ? all : all.take(aloneShown).toList();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(
          header: true,
          child: Text(
            'On their own',
            style: TextStyle(
              color: colors.text,
              fontSize: 16,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
        Padding(
          padding: const EdgeInsets.only(bottom: 6),
          child: Text(
            'Small fixes. Nothing waits on them, so a free plume takes the '
            'next one.',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
        ),
        if (all.isEmpty)
          Text(
            'No small fixes are waiting.',
            style: TextStyle(color: colors.textMuted, fontSize: 14),
          ),
        for (final one in listed)
          _Line(
            label: one.title,
            onTap: () => showItem(
              context,
              widget.desk,
              one.name,
              isPaused: widget.isPaused,
            ),
          ),
        if (all.length > aloneShown)
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton(
              style: TextButton.styleFrom(
                padding: const EdgeInsets.symmetric(vertical: 8),
              ),
              onPressed: () => setState(() => showAllAlone = !showAllAlone),
              child: Text(
                showAllAlone
                    ? 'Show fewer'
                    : 'Show ${all.length - aloneShown} more',
              ),
            ),
          ),
      ],
    );
  }

  Widget _ideas(PlumageColors colors, PlannedDto shown) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Semantics(
        header: true,
        child: Text(
          'Ideas',
          style: TextStyle(
            color: colors.text,
            fontSize: 16,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
      Padding(
        padding: const EdgeInsets.only(bottom: 6),
        child: Text(
          'Pulled from each project’s own tracker. The choice on the right '
          'is how far an idea goes without you.',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
      ),
      if (shown.ideas.isEmpty)
        Text(
          'No project has ideas coming in.',
          style: TextStyle(color: colors.textMuted, fontSize: 14),
        ),
      for (final idea in shown.ideas)
        _Idea(idea: idea, onLevel: (level) => setLevel(idea, level)),
    ],
  );
}

class _Part {
  const _Part({
    required this.flex,
    required this.minWidth,
    required this.child,
  });

  final int flex;
  final double minWidth;
  final Widget child;
}

class _Split extends StatelessWidget {
  const _Split({
    required this.parts,
    required this.spacing,
    required this.runSpacing,
  });

  final List<_Part> parts;
  final double spacing;
  final double runSpacing;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final needed =
          parts.fold<double>(0, (sum, part) => sum + part.minWidth) +
          spacing * (parts.length - 1);
      if (box.maxWidth >= needed) {
        final free = box.maxWidth - needed;
        final grow = parts.fold<int>(0, (sum, part) => sum + part.flex);
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final (index, part) in parts.indexed) ...[
              if (index > 0) SizedBox(width: spacing),
              SizedBox(
                width: part.minWidth + free * part.flex / grow,
                child: part.child,
              ),
            ],
          ],
        );
      }
      return Wrap(
        spacing: spacing,
        runSpacing: runSpacing,
        children: [
          for (final part in parts)
            SizedBox(
              width: box.maxWidth < part.minWidth
                  ? box.maxWidth
                  : box.maxWidth.clamp(part.minWidth, 620.0),
              child: part.child,
            ),
        ],
      );
    },
  );
}

class _Choice extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.isSelected,
    required this.onTap,
  });

  final String label;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: isSelected,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: isSelected ? colors.raised : Colors.transparent,
        borderRadius: BorderRadius.circular(10),
        child: InkWell(
          borderRadius: BorderRadius.circular(10),
          onTap: onTap,
          child: Container(
            constraints: const BoxConstraints(minHeight: 44),
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Center(
              widthFactor: 1,
              child: Text(
                label,
                style: TextStyle(
                  color: colors.text,
                  fontSize: 14,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Line extends StatelessWidget {
  const _Line({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return InkWell(
      onTap: onTap,
      child: Container(
        width: double.infinity,
        constraints: const BoxConstraints(minHeight: 36),
        alignment: Alignment.centerLeft,
        decoration: BoxDecoration(
          border: Border(top: BorderSide(color: colors.line)),
        ),
        child: Text(label, style: TextStyle(color: colors.text, fontSize: 14)),
      ),
    );
  }
}

class _Idea extends StatelessWidget {
  const _Idea({required this.idea, required this.onLevel});

  final PlannedIdeaDto idea;
  final ValueChanged<IdeaLevelDto> onLevel;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final open = LinkOpener.maybeOf(context);
    return Container(
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.line)),
      ),
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Wrap(
        alignment: WrapAlignment.spaceBetween,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 20,
        children: [
          ConstrainedBox(
            constraints: const BoxConstraints(minWidth: 220, maxWidth: 420),
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    idea.title,
                    style: TextStyle(color: colors.text, fontSize: 14),
                  ),
                  Wrap(
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        '${idea.project}, ',
                        style: TextStyle(color: colors.textMuted, fontSize: 13),
                      ),
                      Semantics(
                        link: true,
                        label: 'Open ${idea.source}',
                        excludeSemantics: true,
                        onTap: open == null ? null : () => open(idea.url),
                        child: InkWell(
                          onTap: open == null ? null : () => open(idea.url),
                          child: Text(
                            idea.source,
                            style: TextStyle(
                              color: colors.accent,
                              fontSize: 13,
                              decoration: TextDecoration.underline,
                              decorationColor: colors.accent,
                            ),
                          ),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
          Semantics(
            container: true,
            label: 'How far it goes',
            child: Wrap(
              children: [
                for (final level in IdeaLevelDto.values)
                  _LevelButton(
                    label: levelWords(level),
                    isSelected: level == idea.level,
                    onTap: () => onLevel(level),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _LevelButton extends StatelessWidget {
  const _LevelButton({
    required this.label,
    required this.isSelected,
    required this.onTap,
  });

  final String label;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: isSelected,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: isSelected ? colors.raised : Colors.transparent,
        borderRadius: BorderRadius.circular(10),
        child: InkWell(
          borderRadius: BorderRadius.circular(10),
          onTap: onTap,
          child: Container(
            constraints: const BoxConstraints(minHeight: 44),
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Center(
              widthFactor: 1,
              child: Text(
                label,
                style: TextStyle(
                  color: isSelected ? colors.text : colors.textMuted,
                  fontSize: 13,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Chosen extends StatelessWidget {
  const _Chosen({
    required this.feature,
    required this.aiming,
    required this.message,
    required this.onAim,
    required this.onPick,
  });

  final PlannedFeatureDto feature;
  final bool aiming;
  final String? message;
  final VoidCallback onAim;
  final ValueChanged<String> onPick;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final what = feature.what;
    final problem = message;
    return Container(
      constraints: const BoxConstraints(minHeight: 176),
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 20),
      decoration: BoxDecoration(
        color: colors.panel,
        borderRadius: BorderRadius.circular(16),
      ),
      child: _Split(
        spacing: 40,
        runSpacing: 20,
        parts: [
          _Part(
            flex: 2,
            minWidth: 340,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  whereWords(feature),
                  style: TextStyle(color: colors.textMuted, fontSize: 13),
                ),
                const SizedBox(height: 8),
                Semantics(
                  header: true,
                  child: Text(
                    feature.title,
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 21,
                      height: 1.25,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                if (what.isNotEmpty) ...[
                  const SizedBox(height: 8),
                  Text(
                    what,
                    style: TextStyle(color: colors.text2, fontSize: 15),
                  ),
                ],
                const SizedBox(height: 12),
                Material(
                  color: aiming ? colors.raised : colors.accent,
                  borderRadius: BorderRadius.circular(10),
                  child: InkWell(
                    borderRadius: BorderRadius.circular(10),
                    onTap: onAim,
                    child: Container(
                      constraints: const BoxConstraints(minHeight: 44),
                      padding: const EdgeInsets.symmetric(horizontal: 18),
                      child: Center(
                        widthFactor: 1,
                        child: Text(
                          aimWords(feature, aiming),
                          style: TextStyle(
                            color: aiming ? colors.text : colors.onAccent,
                            fontSize: 13.333,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
                if (problem != null)
                  Padding(
                    padding: const EdgeInsets.only(top: 8),
                    child: Text(
                      problem,
                      style: TextStyle(color: colors.attention, fontSize: 13),
                    ),
                  ),
              ],
            ),
          ),
          _Part(
            flex: 1,
            minWidth: 260,
            child: _Related(
              heading: feature.first.isEmpty
                  ? 'Nothing has to happen first'
                  : 'What has to happen first',
              items: feature.first,
              numbered: true,
              from: feature.project,
              onPick: onPick,
            ),
          ),
          _Part(
            flex: 1,
            minWidth: 260,
            child: _Related(
              heading: feature.frees.isEmpty
                  ? 'Nothing waits on it'
                  : 'What it frees',
              items: feature.frees,
              numbered: false,
              from: feature.project,
              onPick: onPick,
            ),
          ),
        ],
      ),
    );
  }
}

class _Related extends StatelessWidget {
  const _Related({
    required this.heading,
    required this.items,
    required this.numbered,
    required this.from,
    required this.onPick,
  });

  final String heading;
  final List<RelatedDto> items;
  final bool numbered;
  final String? from;
  final ValueChanged<String> onPick;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(
          header: true,
          child: Text(
            heading,
            style: TextStyle(
              color: colors.text,
              fontSize: 14,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
        const SizedBox(height: 6),
        for (final (index, item) in items.indexed)
          Semantics(
            button: true,
            label:
                '${numbered ? '${index + 1}. ' : ''}${item.title}, '
                '${numbered ? item.note : item.project ?? item.note}',
            excludeSemantics: true,
            onTap: () => onPick(item.name),
            child: InkWell(
              onTap: () => onPick(item.name),
              child: Container(
                constraints: const BoxConstraints(minHeight: 32),
                padding: const EdgeInsets.symmetric(vertical: 5),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (numbered)
                      SizedBox(
                        width: 28,
                        child: Text(
                          '${index + 1}',
                          style: TextStyle(color: colors.textMuted),
                        ),
                      ),
                    Expanded(
                      child: Text.rich(
                        TextSpan(
                          children: [
                            TextSpan(text: item.title),
                            TextSpan(
                              text: numbered
                                  ? ' ${item.note}'
                                  : item.project != null && item.project != from
                                  ? ' ${item.project}'
                                  : '',
                              style: TextStyle(
                                color: numbered
                                    ? noteColor(colors, item.standing)
                                    : colors.textMuted,
                                fontSize: 13,
                              ),
                            ),
                          ],
                        ),
                        style: TextStyle(color: colors.text, fontSize: 14),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
      ],
    );
  }
}

class _Map extends StatelessWidget {
  const _Map({
    required this.planned,
    required this.chosen,
    required this.onPick,
  });

  final PlannedDto planned;
  final PlannedFeatureDto chosen;
  final ValueChanged<String> onPick;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final height = mapTop + planned.rows * rowStep;
    final before = {for (final one in chosen.first) one.name};
    final after = {for (final one in chosen.frees) one.name};
    final aiming = planned.aiming != null;
    return Semantics(
      container: true,
      label: 'What comes before what',
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: SizedBox(
          width: mapWidth,
          height: height,
          child: Stack(
            children: [
              Positioned.fill(
                child: ExcludeSemantics(
                  child: CustomPaint(
                    painter: _EdgePainter(
                      edges: edgesOf(planned, chosen),
                      cold: colors.edge,
                      needed: colors.attention,
                      freed: colors.work,
                    ),
                  ),
                ),
              ),
              for (final (index, head) in columnHeads.indexed)
                Positioned(
                  left: index * columnStep,
                  top: 0,
                  width: columnWidth,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        head.$1,
                        style: TextStyle(
                          color: colors.text,
                          fontSize: 15,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Text(
                        head.$2,
                        style: TextStyle(color: colors.textMuted, fontSize: 13),
                      ),
                    ],
                  ),
                ),
              for (final feature in planned.features)
                Positioned(
                  left: nodeAt(feature).dx,
                  top: nodeAt(feature).dy,
                  width: columnWidth,
                  height: nodeHeight,
                  child: _Node(
                    feature: feature,
                    total: planned.features.length,
                    isChosen: feature.name == chosen.name,
                    relation: feature.name == chosen.name
                        ? null
                        : before.contains(feature.name)
                        ? 'waited on by the chosen feature'
                        : after.contains(feature.name)
                        ? 'freed by the chosen feature'
                        : null,
                    inChain:
                        feature.name == chosen.name ||
                        before.contains(feature.name) ||
                        after.contains(feature.name),
                    border: feature.name == chosen.name
                        ? colors.accent
                        : before.contains(feature.name)
                        ? colors.attention
                        : after.contains(feature.name)
                        ? colors.work
                        : colors.line,
                    aiming: aiming,
                    onTap: () => onPick(feature.name),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Node extends StatelessWidget {
  const _Node({
    required this.feature,
    required this.total,
    required this.isChosen,
    required this.relation,
    required this.inChain,
    required this.border,
    required this.aiming,
    required this.onTap,
  });

  final PlannedFeatureDto feature;
  final int total;
  final bool isChosen;
  final String? relation;
  final bool inChain;
  final Color border;
  final bool aiming;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final place = feature.place;
    final subtitle = place != null
        ? 'place $place of $total'
        : feature.column == 0
        ? feature.note
        : feature.held
        ? feature.note
        : feature.project ?? '';
    final frees = feature.freesCount;
    final subtitleColor = feature.standing == PlannedStandingDto.needsYou
        ? colors.attention
        : place != null
        ? colors.accent
        : colors.textMuted;
    return Semantics(
      button: true,
      selected: isChosen,
      label:
          '${feature.title}, ${whereWords(feature)}'
          '${place == null ? '' : ', place $place of $total'}'
          '${frees == 0 ? '' : ', frees $frees'}'
          '${relation == null ? '' : ', $relation'}',
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: isChosen
            ? colors.edge
            : inChain
            ? colors.raised
            : colors.canvas,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(10),
          side: BorderSide(color: border),
        ),
        child: InkWell(
          borderRadius: BorderRadius.circular(10),
          focusColor: colors.accent.withValues(alpha: 0.3),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        feature.title,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: colors.text,
                          fontSize: 13.5,
                          fontWeight: FontWeight.w600,
                          height: 1.2,
                        ),
                      ),
                      Text(
                        subtitle,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: subtitleColor,
                          fontSize: 12,
                          height: 1.35,
                        ),
                      ),
                    ],
                  ),
                ),
                if (frees > 0) ...[
                  const SizedBox(width: 10),
                  Text(
                    '$frees',
                    style: TextStyle(
                      color: feature.column < 2
                          ? colors.work
                          : colors.textMuted,
                      fontSize: 17,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _EdgePainter extends CustomPainter {
  const _EdgePainter({
    required this.edges,
    required this.cold,
    required this.needed,
    required this.freed,
  });

  final List<Edge> edges;
  final Color cold;
  final Color needed;
  final Color freed;

  @override
  void paint(Canvas canvas, Size size) {
    for (final kind in EdgeKind.values) {
      final paint = Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = kind == EdgeKind.cold ? 1.5 : 2.5
        ..color = switch (kind) {
          EdgeKind.cold => cold,
          EdgeKind.needed => needed,
          EdgeKind.freed => freed,
        };
      for (final edge in edges.where((one) => one.kind == kind)) {
        canvas.drawPath(edgePath(edge), paint);
      }
    }
  }

  @override
  bool shouldRepaint(_EdgePainter old) =>
      old.edges != edges ||
      old.cold != cold ||
      old.needed != needed ||
      old.freed != freed;
}
