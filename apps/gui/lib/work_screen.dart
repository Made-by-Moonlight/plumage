import 'dart:async';
import 'dart:typed_data';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'aerie_panel.dart';
import 'failures.dart';
import 'feature_page.dart';
import 'gates_panel.dart';
import 'item_sheet.dart';
import 'piece_pages.dart';
import 'planned_screen.dart';
import 'project_screen.dart';
import 'withdrawn_section.dart';

enum WorkView { planned, underWay }

enum WorkFilter {
  all('All work'),
  needsYou('Needs you'),
  waiting('Waiting');

  const WorkFilter(this.label);

  final String label;
}

const shownFirst = 10;
const otherWork = 'Other work';
const activityBuckets = 84;
const wholeWeek = 10000;
const stackOrder = [6, 2, 3, 4, 5, 0, 1];

Color stepColor(PlumageColors colors, StepKindDto kind) => switch (kind) {
  StepKindDto.workedOut => colors.areas[6],
  StepKindDto.waiting => colors.edge,
  StepKindDto.built => colors.work,
  StepKindDto.checked => colors.decision,
  StepKindDto.fixed => colors.areas[3],
  StepKindDto.waitingForPerson => colors.attention,
  StepKindDto.merged => colors.done,
};

String stepWords(StepKindDto kind) => switch (kind) {
  StepKindDto.workedOut => 'worked out',
  StepKindDto.waiting => 'waiting',
  StepKindDto.built => 'built',
  StepKindDto.checked => 'checked',
  StepKindDto.fixed => 'fixed again',
  StepKindDto.waitingForPerson => 'waiting for you',
  StepKindDto.merged => 'merged',
};

String doingWords(StepKindDto kind) => switch (kind) {
  StepKindDto.workedOut => 'being worked out',
  StepKindDto.waiting => 'waiting',
  StepKindDto.built => 'being built',
  StepKindDto.checked => 'being checked',
  StepKindDto.fixed => 'being fixed',
  StepKindDto.waitingForPerson => 'waiting for you',
  StepKindDto.merged => 'just merged',
};

String featuresWords(int count) => count == 1 ? '1 feature' : '$count features';

String headline(UnderWayDto shown) {
  if (shown.features == 0) {
    return 'Nothing is under way';
  }
  final need = shown.needingYou;
  final needs = need == 1 ? '1 needs you' : '$need need you';
  return '${featuresWords(shown.features)} under way, $needs';
}

String triesWords(int tries) => tries == 1 ? '1 time' : '$tries times';

String piecesWords(FeatureDto feature) =>
    feature.pieces > 1 ? '${feature.piecesMerged} of ${feature.pieces}, ' : '';

String stateWords(FeatureDto feature) {
  final gate = feature.gate;
  final at = gate?.words;
  if (feature.attention == AttentionDto.needsYou) {
    final asks = feature.signOff != null ? null : 'asks you';
    final what = feature.failedTries > 0
        ? 'failed ${triesWords(feature.failedTries)}'
        : asks;
    final since = feature.failedTries > 0 ? null : feature.waited;
    return [at, what, since].nonNulls.join(', ');
  }
  final last = feature.stretches.lastOrNull;
  final lead = piecesWords(feature);
  final idle = last != null && last.kind == StepKindDto.waiting;
  if (idle || feature.attention == AttentionDto.waiting) {
    return '${lead}waiting ${feature.waited}';
  }
  if (at != null) {
    return '$lead$at';
  }
  return '$lead${last == null ? 'moving' : doingWords(last.kind)}';
}

bool keeps(WorkFilter filter, FeatureDto feature) => switch (filter) {
  WorkFilter.all => true,
  WorkFilter.needsYou => feature.attention == AttentionDto.needsYou,
  WorkFilter.waiting => feature.attention == AttentionDto.waiting,
};

String hiddenWords(List<FeatureDto> hidden) {
  int count(AttentionDto kind) =>
      hidden.where((one) => one.attention == kind).length;
  final need = count(AttentionDto.needsYou);
  final waiting = count(AttentionDto.waiting);
  final moving = count(AttentionDto.moving);
  if (need == 0 && waiting == 0) {
    return 'all moving';
  }
  if (need == 0 && moving == 0) {
    return 'all waiting';
  }
  return [
    if (need > 0) '$need need you',
    if (moving > 0) '$moving moving',
    if (waiting > 0) '$waiting waiting',
  ].join(', ');
}

String projectKey(ProjectFeaturesDto project) => project.id ?? '';

String projectName(ProjectFeaturesDto project) => project.title ?? otherWork;

const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

String dayAndMonth(int at) {
  final day = DateTime.fromMillisecondsSinceEpoch(at);
  return '${day.day} ${_months[day.month - 1]}';
}

String suspendedSince(int at) => 'Suspended since ${dayAndMonth(at)}';

String projectCount(ProjectFeaturesDto project) => project.features.isEmpty
    ? 'Nothing under way'
    : featuresWords(project.features.length);

String? lastFinishedNote(ProjectFeaturesDto project) {
  final finished = project.lastFinished;
  if (finished == null || project.features.isNotEmpty) {
    return null;
  }
  return 'last finished ${dayAndMonth(finished.toInt())}';
}

String idleNote(ProjectFeaturesDto project) {
  final planned = project.planned;
  if (planned == null) {
    return '';
  }
  return planned == 1 ? '1 planned' : '$planned planned';
}

String projectNote(ProjectFeaturesDto project) {
  final suspended = project.suspendedAt;
  if (suspended != null) {
    return suspendedSince(suspended);
  }
  final need = project.needingYou;
  if (need > 0) {
    return need == 1 ? '1 needs you' : '$need need you';
  }
  if (project.features.isEmpty) {
    return idleNote(project);
  }
  return '${project.waiting} waiting';
}

typedef SignOffDesign = Future<ProjectFailure?> Function(
  String project,
  String name,
  int version,
);

typedef SuspendProject = Future<ProjectFailure?> Function(
  String project, {
  required bool suspend,
});

enum WorkStageKind { feature, pieces, piece, session }

class WorkStage {
  const WorkStage(this.kind, {this.piece, this.session, this.title = ''});

  final WorkStageKind kind;
  final String? piece;
  final SessionRefDto? session;
  final String title;
}

class FeatureStages extends StatefulWidget {
  const FeatureStages({
    super.key,
    required this.feature,
    required this.title,
    required this.desk,
    required this.onClose,
    required this.onOpenChat,
    this.onSay,
    this.onOpenThread,
    this.talkRefresh,
  });

  final String feature;
  final String title;
  final BoardDesk desk;
  final VoidCallback onClose;
  final VoidCallback onOpenChat;
  final SayInThread? onSay;
  final ValueChanged<ThreadDto>? onOpenThread;
  final Duration? talkRefresh;

  @override
  State<FeatureStages> createState() => _FeatureStagesState();
}

class _FeatureStagesState extends State<FeatureStages> {
  final List<WorkStage> stages = [const WorkStage(WorkStageKind.feature)];

  void push(WorkStage stage) => setState(() => stages.add(stage));

  void backTo(int depth) =>
      setState(() => stages.removeRange(depth, stages.length));

  @override
  Widget build(BuildContext context) {
    final stage = stages.last;
    final depth = stages.length;
    final feature = widget.feature;
    return switch (stage.kind) {
      WorkStageKind.feature => FeaturePageScreen(
        key: ValueKey<String>('feature $feature'),
        open: () => widget.desk.openFeature(feature),
        onClose: widget.onClose,
        onPieces: () => push(const WorkStage(WorkStageKind.pieces)),
        onSay: widget.onSay,
        onOpenThread: widget.onOpenThread,
        refresh: widget.talkRefresh,
      ),
      WorkStageKind.pieces => FeaturePiecesScreen(
        key: ValueKey<String>('pieces $feature'),
        open: () => widget.desk.openPieces(feature),
        onAllWork: widget.onClose,
        onFeature: () => backTo(depth - 1),
        onChat: widget.onOpenChat,
        onPiece: (row) => push(WorkStage(WorkStageKind.piece, piece: row.name)),
      ),
      WorkStageKind.piece => PieceScreen(
        key: ValueKey<String>('piece ${stage.piece}'),
        open: () => widget.desk.openPiece(stage.piece ?? feature, feature),
        featureTitle: widget.title,
        onAllWork: widget.onClose,
        onPieces: () => backTo(depth - 1),
        onReadSession: (step, session, piece) => push(
          WorkStage(
            WorkStageKind.session,
            piece: stage.piece,
            session: session,
            title: piece,
          ),
        ),
      ),
      WorkStageKind.session => SessionReadScreen(
        key: ValueKey<String>(
          'session ${stage.session?.plume} ${stage.session?.began}',
        ),
        open: () => widget.desk.readSession(
          stage.session?.plume ?? '',
          stage.session?.began ?? 0,
          stage.title,
        ),
        onClose: () => backTo(depth - 1),
      ),
    };
  }
}

class WorkScreen extends StatelessWidget {
  const WorkScreen({
    super.key,
    required this.view,
    required this.feature,
    required this.onOpenFeature,
    required this.onCloseFeature,
    required this.underWay,
    required this.underWayFailure,
    required this.board,
    required this.boardFailure,
    required this.offer,
    required this.desk,
    required this.onSignOff,
    required this.onChangeGates,
    required this.onSetAerieAllowed,
    required this.onSuspend,
    required this.onOpenChat,
    this.onSay,
    this.onOpenThread,
    this.talkRefresh,
    this.isPaused = false,
    this.today,
  });

  final SayInThread? onSay;
  final ValueChanged<ThreadDto>? onOpenThread;
  final Duration? talkRefresh;
  final WorkView view;
  final String? feature;
  final ValueChanged<String> onOpenFeature;
  final VoidCallback onCloseFeature;
  final UnderWayDto? underWay;
  final BoardFailure? underWayFailure;
  final BoardDto? board;
  final BoardFailure? boardFailure;
  final StartOffer offer;
  final BoardDesk desk;
  final SignOffDesign onSignOff;
  final ChangeGates onChangeGates;
  final SetAerieAllowed onSetAerieAllowed;
  final SuspendProject onSuspend;
  final VoidCallback onOpenChat;
  final bool isPaused;
  final DateTime? today;

  @override
  Widget build(BuildContext context) {
    final opened = feature;
    return Stack(
      fit: StackFit.expand,
      children: [
        Visibility(
          visible: opened == null,
          maintainState: true,
          child: Column(
            children: [
              Expanded(child: _views()),
              WithdrawnSection(
                cards: board?.withdrawn.cards ?? const [],
                desk: desk,
                isPaused: isPaused,
              ),
            ],
          ),
        ),
        if (opened != null)
          FeatureStages(
            key: ValueKey<String>(opened),
            feature: opened,
            title: _titleOf(opened),
            desk: desk,
            onClose: onCloseFeature,
            onOpenChat: onOpenChat,
            onSay: onSay,
            onOpenThread: onOpenThread,
            talkRefresh: talkRefresh,
          ),
      ],
    );
  }

  String _titleOf(String name) {
    for (final project in underWay?.projects ?? const <ProjectFeaturesDto>[]) {
      for (final one in project.features) {
        if (one.name == name) {
          return one.title;
        }
      }
    }
    return name;
  }

  Widget _views() => switch (view) {
    WorkView.planned => PlannedView(
      desk: desk,
      refresh: board,
      isPaused: isPaused,
    ),
    WorkView.underWay => UnderWayView(
      shown: underWay,
      failure: underWayFailure,
      offer: offer,
      desk: desk,
      onSignOff: onSignOff,
      onChangeGates: onChangeGates,
      onSetAerieAllowed: onSetAerieAllowed,
      onSuspend: onSuspend,
      onOpenFeature: onOpenFeature,
      isPaused: isPaused,
      today: today,
    ),
  };
}

class WorkTabs extends StatelessWidget {
  const WorkTabs({
    super.key,
    required this.view,
    required this.onView,
    required this.working,
    required this.onWorking,
  });

  final WorkView view;
  final ValueChanged<WorkView> onView;
  final int working;
  final VoidCallback onWorking;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (working > 0) ...[
          TextButton(
            style: TextButton.styleFrom(
              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
            ),
            onPressed: onWorking,
            child: Text(
              '$working working now',
              style: const TextStyle(decoration: TextDecoration.underline),
            ),
          ),
          const SizedBox(width: 4),
        ],
        for (final choice in WorkView.values) ...[
          ViewTab(
            label: choice == WorkView.planned ? 'Planned' : 'Under way',
            isSelected: choice == view,
            onTap: () => onView(choice),
          ),
          if (choice != WorkView.values.last) const SizedBox(width: 4),
        ],
      ],
    );
  }
}

class ViewTab extends StatelessWidget {
  const ViewTab({
    super.key,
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
          child: SizedBox(
            height: 44,
            child: Center(
              widthFactor: 1,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16),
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
      ),
    );
  }
}

class UnderWayView extends StatefulWidget {
  const UnderWayView({
    super.key,
    required this.shown,
    required this.failure,
    required this.offer,
    required this.desk,
    required this.onSignOff,
    required this.onChangeGates,
    required this.onSetAerieAllowed,
    required this.onSuspend,
    required this.onOpenFeature,
    this.isPaused = false,
    this.today,
  });

  final UnderWayDto? shown;
  final BoardFailure? failure;
  final StartOffer offer;
  final BoardDesk desk;
  final SignOffDesign onSignOff;
  final ChangeGates onChangeGates;
  final SetAerieAllowed onSetAerieAllowed;
  final SuspendProject onSuspend;
  final ValueChanged<String> onOpenFeature;
  final bool isPaused;
  final DateTime? today;

  @override
  State<UnderWayView> createState() => _UnderWayViewState();
}

class _UnderWayViewState extends State<UnderWayView> {
  WorkFilter filter = WorkFilter.all;
  final Set<String> opened = {};
  final Set<String> closed = {};
  final Set<String> everything = {};
  final Set<String> editing = {};

  bool isOpen(String key, int index, int matching, {required bool suspended}) {
    if (filter != WorkFilter.all && !suspended) {
      return matching > 0;
    }
    if (suspended) {
      return opened.contains(key);
    }
    return opened.contains(key) || (index == 0 && !closed.contains(key));
  }

  void toggle(String key, bool wasOpen) => setState(() {
    if (wasOpen) {
      opened.remove(key);
      closed.add(key);
    } else {
      closed.remove(key);
      opened.add(key);
    }
  });

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = widget.shown;
    final problem = widget.failure;
    return Padding(
      padding: const EdgeInsets.fromLTRB(28, 22, 28, 0),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (BoardNotice.isNeeded(problem, widget.offer)) ...[
            BoardNotice(failure: problem, offer: widget.offer),
            const SizedBox(height: 16),
          ],
          if (shown == null)
            Expanded(
              child: Center(
                child: Text(
                  problem == null ? 'Loading what is under way…' : '',
                  style: TextStyle(color: colors.textMuted),
                ),
              ),
            )
          else ...[
            SizedBox(
              width: double.infinity,
              child: Wrap(
                alignment: WrapAlignment.spaceBetween,
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: 24,
                runSpacing: 12,
                children: [
                  Semantics(
                    header: true,
                    child: Text(
                      headline(shown),
                      style: TextStyle(
                        color: colors.text,
                        fontSize: 24,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  Wrap(
                    spacing: 4,
                    children: [
                      for (final choice in WorkFilter.values)
                        ViewTab(
                          label: choice.label,
                          isSelected: choice == filter,
                          onTap: () => setState(() => filter = choice),
                        ),
                    ],
                  ),
                ],
              ),
            ),
            const SizedBox(height: 16),
            const KindLegend(),
            const SizedBox(height: 16),
            Expanded(
              child: LayoutBuilder(
                builder: (context, box) {
                  final compact = box.maxWidth < 900;
                  final width = compact ? 900.0 : box.maxWidth;
                  return SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: SizedBox(
                      width: width,
                      child: _projects(shown, compact),
                    ),
                  );
                },
              ),
            ),
          ],
        ],
      ),
    );
  }

  Future<void> signOff(SignOffDto sign) async {
    final failure = await widget.onSignOff(
      sign.project,
      sign.name,
      sign.version,
    );
    if (failure != null && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(projectFailureMessage(failure))));
    }
  }

  Future<void> changeGates(
    String project,
    GateOperation operation,
    String gate,
    int place,
  ) async {
    final failure = await widget.onChangeGates(project, operation, gate, place);
    if (failure != null && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(projectFailureMessage(failure))));
    }
  }

  Future<void> setAerieAllowed(
    String project,
    String kind,
    bool allowed,
  ) async {
    final failure = await widget.onSetAerieAllowed(project, kind, allowed);
    if (failure != null && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(projectFailureMessage(failure))));
    }
  }

  Future<void> suspend(String project, {required bool suspend}) async {
    final failure = await widget.onSuspend(project, suspend: suspend);
    if (failure != null && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(projectFailureMessage(failure))));
    }
  }

  Widget _projects(UnderWayDto shown, bool compact) {
    final busiest = shown.projects.fold<int>(
      0,
      (most, one) => one.features.length > most ? one.features.length : most,
    );
    final sections = <Widget>[];
    for (var index = 0; index < shown.projects.length; index++) {
      final project = shown.projects[index];
      final key = projectKey(project);
      final matching = [
        for (final feature in project.features)
          if (keeps(filter, feature)) feature,
      ];
      if (filter != WorkFilter.all && matching.isEmpty) {
        continue;
      }
      if (filter == WorkFilter.needsYou && project.suspendedAt != null) {
        continue;
      }
      final open = isOpen(
        key,
        index,
        matching.length,
        suspended: project.suspendedAt != null,
      );
      sections.add(
        ProjectSection(
          project: project,
          busiest: busiest,
          rows: matching,
          isOpen: open,
          showsAll: filter != WorkFilter.all || everything.contains(key),
          onToggle: () => toggle(key, open),
          onSuspend: (value) => unawaited(suspend(key, suspend: value)),
          onShowAll: () => setState(() => everything.add(key)),
          onSignOff: (sign) => unawaited(signOff(sign)),
          isEditingGates: editing.contains(key),
          onEditGates: () => setState(() {
            if (!editing.remove(key)) {
              editing.add(key);
            }
          }),
          onChangeGates: (operation, gate, place) =>
              unawaited(changeGates(key, operation, gate, place)),
          onSetAerie: (kind, allowed) =>
              unawaited(setAerieAllowed(key, kind, allowed)),
          onOpen: widget.onOpenFeature,
        ),
      );
    }
    return ListView(
      children: [
        DayAxis(today: widget.today),
        ...sections,
        const SizedBox(height: 24),
      ],
    );
  }
}

class KindLegend extends StatelessWidget {
  const KindLegend({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    Widget key(
      String words,
      Color color, {
      double height = 10,
      double width = 18,
    }) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: width,
          height: height,
          decoration: BoxDecoration(
            color: color,
            borderRadius: BorderRadius.circular(2),
          ),
        ),
        const SizedBox(width: 7),
        Text(words, style: TextStyle(color: colors.text2, fontSize: 13)),
      ],
    );
    return Wrap(
      spacing: 18,
      runSpacing: 6,
      children: [
        for (final kind in StepKindDto.values)
          key(
            stepWords(kind)[0].toUpperCase() + stepWords(kind).substring(1),
            stepColor(colors, kind),
            height: kind == StepKindDto.waiting ? 3 : 10,
          ),
        key('Spec changed', colors.text, height: 6, width: 6),
      ],
    );
  }
}

class DayAxis extends StatelessWidget {
  const DayAxis({super.key, this.today});

  final DateTime? today;

  static const weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final now = today ?? DateTime.now();
    final labels = <(double, String)>[];
    for (var back = 6; back >= 0; back--) {
      final day = DateTime(now.year, now.month, now.day - back);
      final place = (12 + (6 - back) * 24) / 168;
      labels.add((place, back == 0 ? 'Today' : weekdays[day.weekday - 1]));
    }
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Row(
        children: [
          const SizedBox(width: 270 + 16),
          Expanded(
            child: SizedBox(
              height: 18,
              child: LayoutBuilder(
                builder: (context, box) => Stack(
                  children: [
                    for (final (place, label) in labels)
                      Positioned(
                        left: place * box.maxWidth,
                        child: Container(
                          padding: const EdgeInsets.only(left: 6),
                          decoration: BoxDecoration(
                            border: Border(
                              left: BorderSide(color: colors.edge),
                            ),
                          ),
                          child: Text(
                            label,
                            style: TextStyle(
                              color: colors.textMuted,
                              fontSize: 12.5,
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(width: 16),
          SizedBox(
            width: 236,
            child: Text(
              'Now',
              style: TextStyle(color: colors.textMuted, fontSize: 12.5),
            ),
          ),
        ],
      ),
    );
  }
}

class ProjectSection extends StatelessWidget {
  const ProjectSection({
    super.key,
    required this.project,
    required this.busiest,
    required this.rows,
    required this.isOpen,
    required this.showsAll,
    required this.onToggle,
    required this.onSuspend,
    required this.onShowAll,
    required this.onSignOff,
    required this.isEditingGates,
    required this.onEditGates,
    required this.onChangeGates,
    required this.onSetAerie,
    required this.onOpen,
  });

  final ProjectFeaturesDto project;
  final int busiest;
  final List<FeatureDto> rows;
  final bool isOpen;
  final bool showsAll;
  final VoidCallback onToggle;
  final ValueChanged<bool> onSuspend;
  final VoidCallback onShowAll;
  final ValueChanged<SignOffDto> onSignOff;
  final bool isEditingGates;
  final VoidCallback onEditGates;
  final void Function(GateOperation operation, String gate, int place)
  onChangeGates;
  final void Function(String kind, bool allowed) onSetAerie;
  final ValueChanged<String> onOpen;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final cap = showsAll ? rows.length : shownFirst;
    final listed = rows.take(cap).toList();
    final hidden = rows.length - listed.length;
    final hiddenRows = rows.skip(listed.length).toList();
    final name = projectName(project);
    final needs = project.needingYou > 0;
    final suspended = project.suspendedAt != null;
    final finishedNote = lastFinishedNote(project);
    return Container(
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Stack(
            children: [
              Semantics(
                button: true,
                focusable: true,
                expanded: isOpen,
                label:
                    '$name, ${projectCount(project)}, '
                    '${projectNote(project)}',
                excludeSemantics: true,
                onTap: onToggle,
                child: InkWell(
                  onTap: onToggle,
                  focusColor: colors.accent.withValues(alpha: 0.3),
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(minHeight: 52),
                    child: Row(
                      children: [
                        SizedBox(
                          width: 270,
                          child: Row(
                            children: [
                              SizedBox(
                                width: 20,
                                child: Icon(
                                  isOpen
                                      ? Icons.arrow_drop_down
                                      : Icons.arrow_right,
                                  size: 20,
                                  color: colors.textMuted,
                                ),
                              ),
                              Flexible(
                                child: Text(
                                  name,
                                  overflow: TextOverflow.ellipsis,
                                  style: TextStyle(
                                    color: colors.text,
                                    fontSize: 17,
                                    fontWeight: FontWeight.w600,
                                  ),
                                ),
                              ),
                              const SizedBox(width: 10),
                              Text(
                                projectCount(project),
                                style: TextStyle(
                                  color: colors.textMuted,
                                  fontSize: 13,
                                ),
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(width: 16),
                        Expanded(
                          child: finishedNote == null
                              ? ActivityBars(
                                  activity: project.activity,
                                  scale: busiest,
                                )
                              : Text(
                                  finishedNote,
                                  style: TextStyle(
                                    color: colors.textMuted,
                                    fontSize: 13,
                                  ),
                                ),
                        ),
                        const SizedBox(width: 16),
                        SizedBox(
                          width: 236,
                          child: Padding(
                            padding: EdgeInsets.only(
                              right: project.id != null ? 96 : 0,
                            ),
                            child: Text(
                              projectNote(project),
                              style: TextStyle(
                                color: needs
                                    ? colors.attention
                                    : colors.textMuted,
                                fontSize: 13,
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              if (project.id != null)
                Positioned(
                  right: 0,
                  top: 0,
                  bottom: 0,
                  child: Center(
                    child: SizedBox(
                      width: 96,
                      child: TextButton(
                        onPressed: () => onSuspend(!suspended),
                        child: Text(suspended ? 'Resume' : 'Suspend'),
                      ),
                    ),
                  ),
                ),
            ],
          ),
          if (isOpen) ...[
            if (project.gates.isNotEmpty)
              GatesLine(
                project: project,
                isEditing: isEditingGates,
                onEdit: onEditGates,
              ),
            if (project.gates.isNotEmpty && isEditingGates)
              GatesEditor(project: project, onChange: onChangeGates),
            if (project.aerie != null)
              AerieLine(
                project: project,
                aerie: project.aerie!,
                onSet: onSetAerie,
              ),
            for (final feature in listed)
              FeatureRow(
                feature: feature,
                gates: project.gates.length,
                onOpen: () => onOpen(feature.name),
                onSignOff: onSignOff,
              ),
            if (hidden > 0)
              Align(
                alignment: Alignment.centerLeft,
                child: TextButton(
                  onPressed: onShowAll,
                  style: TextButton.styleFrom(
                    padding: const EdgeInsets.symmetric(horizontal: 20),
                  ),
                  child: Text('Show $hidden more, ${hiddenWords(hiddenRows)}'),
                ),
              ),
            const SizedBox(height: 10),
          ],
        ],
      ),
    );
  }
}

class ActivityBars extends StatelessWidget {
  const ActivityBars({super.key, required this.activity, required this.scale});

  final List<int> activity;
  final int scale;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return ExcludeSemantics(
      child: SizedBox(
        height: 36,
        child: CustomPaint(
          painter: _ActivityPainter(
            activity: activity,
            scale: scale,
            colors: [
              for (final kind in StepKindDto.values) stepColor(colors, kind),
            ],
          ),
          size: Size.infinite,
        ),
      ),
    );
  }
}

class _ActivityPainter extends CustomPainter {
  const _ActivityPainter({
    required this.activity,
    required this.scale,
    required this.colors,
  });

  final List<int> activity;
  final int scale;
  final List<Color> colors;

  @override
  void paint(Canvas canvas, Size size) {
    if (scale == 0 || activity.length < activityBuckets * 7) {
      return;
    }
    final slot = size.width / activityBuckets;
    for (var bucket = 0; bucket < activityBuckets; bucket++) {
      var floor = size.height;
      for (final kind in stackOrder) {
        final count = activity[bucket * 7 + kind];
        if (count == 0) {
          continue;
        }
        final height = (count / scale).clamp(0.0, 1.0) * size.height;
        canvas.drawRect(
          Rect.fromLTWH(bucket * slot, floor - height, slot - 1, height),
          Paint()..color = colors[kind],
        );
        floor -= height;
      }
    }
  }

  @override
  bool shouldRepaint(_ActivityPainter old) =>
      old.activity != activity || old.scale != scale || old.colors != colors;
}

class FeatureRow extends StatelessWidget {
  const FeatureRow({
    super.key,
    required this.feature,
    required this.gates,
    required this.onOpen,
    required this.onSignOff,
  });

  final FeatureDto feature;
  final int gates;
  final VoidCallback onOpen;
  final ValueChanged<SignOffDto> onSignOff;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final needs = feature.attention == AttentionDto.needsYou;
    final reason = feature.reason;
    final state = stateWords(feature);
    final sign = feature.signOff;
    final stop = feature.gate;
    final row = Semantics(
      button: true,
      label:
          '${feature.title}, $state'
          '${stop == null ? '' : ', ${gatePlace(stop, gates)}'}'
          '${feature.priority ? ', priority' : ''}'
          '${reason == null ? '' : '. $reason'}',
      excludeSemantics: true,
      onTap: onOpen,
      child: InkWell(
        onTap: onOpen,
        focusColor: colors.accent.withValues(alpha: 0.3),
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 26),
          child: Row(
            children: [
              SizedBox(
                width: 270,
                child: Padding(
                  padding: const EdgeInsets.only(left: 20),
                  child: Text.rich(
                    TextSpan(
                      children: [
                        TextSpan(text: feature.title),
                        if (feature.priority)
                          TextSpan(
                            text: ' priority',
                            style: TextStyle(
                              color: colors.accent,
                              fontSize: 12,
                            ),
                          ),
                      ],
                    ),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: needs ? colors.attention : colors.text,
                      fontSize: 13.5,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 16),
              Expanded(
                child: ExcludeSemantics(
                  child: SizedBox(
                    height: 26,
                    child: CustomPaint(
                      painter: _TimelinePainter(
                        stretches: feature.stretches,
                        specChanges: feature.specChanges,
                        markColor: colors.text,
                        colors: [
                          for (final kind in StepKindDto.values)
                            stepColor(colors, kind),
                        ],
                      ),
                      size: Size.infinite,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 16),
              SizedBox(
                width: 236,
                child: Row(
                  children: [
                    SizedBox(
                      width: 66,
                      child: stop == null
                          ? null
                          : GateDots(stop: stop, of: gates),
                    ),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Text(
                        state,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: needs ? colors.attention : colors.textMuted,
                          fontSize: 12.5,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
    if (reason == null) {
      return row;
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        row,
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 0, 0, 8),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 16,
            children: [
              ExcludeSemantics(
                child: Text(
                  reason,
                  style: TextStyle(color: colors.text, fontSize: 14),
                ),
              ),
              if (sign != null)
                TextButton(
                  onPressed: () => onSignOff(sign),
                  style: TextButton.styleFrom(
                    foregroundColor: colors.accent,
                    minimumSize: const Size(0, 44),
                    textStyle: Theme.of(context).textTheme.labelLarge
                        ?.copyWith(fontWeight: FontWeight.w600),
                  ),
                  child: const Text('Sign it off'),
                ),
            ],
          ),
        ),
      ],
    );
  }
}

class _TimelinePainter extends CustomPainter {
  const _TimelinePainter({
    required this.stretches,
    required this.specChanges,
    required this.markColor,
    required this.colors,
  });

  final List<StretchDto> stretches;
  final Uint32List specChanges;
  final Color markColor;
  final List<Color> colors;

  @override
  void paint(Canvas canvas, Size size) {
    for (final stretch in stretches) {
      final waits = stretch.kind == StepKindDto.waiting;
      final left = stretch.from / wholeWeek * size.width;
      final width = ((stretch.to - stretch.from) / wholeWeek * size.width)
          .clamp(2.0, size.width);
      final top = waits ? 12.0 : 6.0;
      final height = waits ? 3.0 : 14.0;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(left, top, width, height),
          const Radius.circular(2),
        ),
        Paint()..color = colors[stretch.kind.index],
      );
    }
    for (final change in specChanges) {
      final centre = change / wholeWeek * size.width;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(centre - 3, 0, 6, 6),
          const Radius.circular(2),
        ),
        Paint()..color = markColor,
      );
    }
  }

  @override
  bool shouldRepaint(_TimelinePainter old) =>
      old.stretches != stretches ||
      old.specChanges != specChanges ||
      old.markColor != markColor ||
      old.colors != colors;
}
