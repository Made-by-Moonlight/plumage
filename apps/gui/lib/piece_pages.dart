import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'feature_page.dart';
import 'plume_watch_screen.dart';
import 'work_screen.dart';

typedef PiecesOpened = ({
  FeaturePiecesDto? pieces,
  FeaturePageFailure? failure,
});
typedef PieceOpened = ({PieceDto? piece, FeaturePageFailure? failure});
typedef SessionOpened = ({WatchDto? watched, bool failed});

ButtonStyle linkStyle(BuildContext context, PlumageColors colors) =>
    TextButton.styleFrom(
      minimumSize: const Size(0, 44),
      padding: EdgeInsets.zero,
      foregroundColor: colors.accent,
      textStyle: Theme.of(context).textTheme.labelLarge?.copyWith(
        fontSize: 13,
        fontWeight: FontWeight.w400,
        decoration: TextDecoration.underline,
      ),
      alignment: Alignment.centerLeft,
    );

String joined(Iterable<String> parts) =>
    parts.where((part) => part.isNotEmpty).join(', ');

int firstStep(PieceDto piece) {
  final failed = piece.steps.indexWhere(
    (step) => step.log.any((line) => line.failed),
  );
  return failed >= 0 ? failed : (piece.steps.length - 1).clamp(0, 1 << 20);
}

String capitalized(String words) =>
    words.isEmpty ? words : words[0].toUpperCase() + words.substring(1);

String sessionButtonLabel(PieceStepDto step, SessionRefDto session) =>
    step.sessions.length == 1
    ? 'Read the whole session'
    : 'Read the session of ${session.plume}';

class _Loading extends StatelessWidget {
  const _Loading({required this.words, required this.crumbs});

  final String words;
  final Widget crumbs;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(28, 22, 28, 0),
          child: crumbs,
        ),
        Expanded(
          child: Center(
            child: Text(words, style: TextStyle(color: colors.textMuted)),
          ),
        ),
      ],
    );
  }
}

class FeaturePiecesScreen extends StatefulWidget {
  const FeaturePiecesScreen({
    super.key,
    required this.open,
    required this.onAllWork,
    required this.onFeature,
    required this.onPiece,
    required this.onChat,
  });

  final Future<PiecesOpened> Function() open;
  final VoidCallback onAllWork;
  final VoidCallback onFeature;
  final ValueChanged<PieceRowDto> onPiece;
  final VoidCallback onChat;

  @override
  State<FeaturePiecesScreen> createState() => _FeaturePiecesScreenState();
}

class _FeaturePiecesScreenState extends State<FeaturePiecesScreen> {
  FeaturePiecesDto? pieces;
  FeaturePageFailure? failure;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  Future<void> load() async {
    final opened = await widget.open();
    if (!mounted) {
      return;
    }
    setState(() {
      pieces = opened.pieces ?? pieces;
      failure = opened.failure;
    });
  }

  @override
  Widget build(BuildContext context) {
    final shown = pieces;
    if (shown == null) {
      final problem = failure;
      return _Loading(
        words: problem == null
            ? 'Loading the pieces'
            : featureFailureMessage(problem.problem),
        crumbs: Breadcrumb(project: null, onClose: widget.onAllWork),
      );
    }
    return PiecesBody(
      pieces: shown,
      onAllWork: widget.onAllWork,
      onFeature: widget.onFeature,
      onPiece: widget.onPiece,
      onChat: widget.onChat,
    );
  }
}

class PiecesBody extends StatelessWidget {
  const PiecesBody({
    super.key,
    required this.pieces,
    required this.onAllWork,
    required this.onFeature,
    required this.onPiece,
    required this.onChat,
  });

  final FeaturePiecesDto pieces;
  final VoidCallback onAllWork;
  final VoidCallback onFeature;
  final ValueChanged<PieceRowDto> onPiece;
  final VoidCallback onChat;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final heading = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(
          header: true,
          child: Text(
            pieces.title,
            style: TextStyle(
              color: colors.text,
              fontSize: 28,
              fontWeight: FontWeight.w600,
              height: 1.2,
            ),
          ),
        ),
        const SizedBox(height: 6),
        Text(
          pieces.summary,
          style: TextStyle(color: colors.text2, fontSize: 16),
        ),
      ],
    );
    return LayoutBuilder(
      builder: (context, box) {
        final wide = box.maxWidth >= 900;
        return ListView(
          padding: const EdgeInsets.fromLTRB(28, 7, 28, 28),
          children: [
            Breadcrumb(
              project: pieces.project ?? otherWork,
              onClose: onAllWork,
              trailing: TextButton(
                key: const Key('back-to-feature'),
                onPressed: onFeature,
                style: linkStyle(context, colors),
                child: const Text('Back to the feature'),
              ),
            ),
            const SizedBox(height: 7),
            if (wide)
              Row(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  Expanded(child: heading),
                  const SizedBox(width: 40),
                  Expanded(child: WhereTheTimeWent(pieces: pieces)),
                ],
              )
            else ...[
              heading,
              const SizedBox(height: 16),
              WhereTheTimeWent(pieces: pieces),
            ],
            const SizedBox(height: 20),
            PiecesTimeline(pieces: pieces, onPiece: onPiece, onChat: onChat),
            const SizedBox(height: 14),
            Wrap(
              alignment: WrapAlignment.spaceBetween,
              runSpacing: 10,
              children: [
                Wrap(
                  spacing: 18,
                  runSpacing: 6,
                  children: [
                    for (final kind in StepKindDto.values)
                      Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Container(
                            width: 18,
                            height: kind == StepKindDto.waiting ? 3 : 10,
                            decoration: BoxDecoration(
                              color: stepColor(colors, kind),
                              borderRadius: BorderRadius.circular(2),
                            ),
                          ),
                          const SizedBox(width: 7),
                          Text(
                            capitalized(stepWords(kind)),
                            style: TextStyle(color: colors.text2, fontSize: 13),
                          ),
                        ],
                      ),
                  ],
                ),
                Text(
                  'The name in a bar is the plume that did that step.',
                  style: TextStyle(color: colors.textMuted, fontSize: 13),
                ),
              ],
            ),
          ],
        );
      },
    );
  }
}

class WhereTheTimeWent extends StatelessWidget {
  const WhereTheTimeWent({super.key, required this.pieces});

  final FeaturePiecesDto pieces;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shares = [
      for (final share in pieces.whereTime)
        if (share.millis > 0) share,
    ];
    if (shares.isEmpty) {
      return const SizedBox.shrink();
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'Where the time went, all pieces together',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        const SizedBox(height: 6),
        ExcludeSemantics(
          child: SizedBox(
            height: 14,
            child: Row(
              children: [
                for (final share in shares)
                  Expanded(
                    flex: (share.millis ~/ 1000).clamp(1, 1 << 30).toInt(),
                    child: Container(
                      margin: const EdgeInsets.only(right: 2),
                      decoration: BoxDecoration(
                        color: stepColor(colors, share.kind),
                        borderRadius: BorderRadius.circular(2),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 7),
        Wrap(
          spacing: 16,
          runSpacing: 4,
          children: [
            for (final share in shares)
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Container(
                    width: 9,
                    height: 9,
                    decoration: BoxDecoration(
                      color: stepColor(colors, share.kind),
                      borderRadius: BorderRadius.circular(2),
                    ),
                  ),
                  const SizedBox(width: 6),
                  Text(
                    share.words,
                    style: TextStyle(color: colors.text, fontSize: 13),
                  ),
                ],
              ),
          ],
        ),
      ],
    );
  }
}

class PiecesTimeline extends StatelessWidget {
  const PiecesTimeline({
    super.key,
    required this.pieces,
    required this.onPiece,
    required this.onChat,
  });

  final FeaturePiecesDto pieces;
  final ValueChanged<PieceRowDto> onPiece;
  final VoidCallback onChat;

  static const nameColumn = 300.0;
  static const stateColumn = 170.0;
  static const gap = 16.0;
  static const saidWidth = 215.0;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return LayoutBuilder(
      builder: (context, box) {
        final width = box.maxWidth > 980 ? box.maxWidth : 980.0;
        final lane = width - nameColumn - stateColumn - gap * 2;
        return SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: SizedBox(
            width: width,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _row(
                  height: 24,
                  border: false,
                  name: const SizedBox.shrink(),
                  lane: SizedBox(
                    height: 22,
                    child: Stack(
                      children: [
                        for (final tick in pieces.ticks)
                          Positioned(
                            left: tick.place / wholeWeek * lane,
                            child: Container(
                              padding: const EdgeInsets.only(left: 6),
                              decoration: BoxDecoration(
                                border: Border(
                                  left: BorderSide(color: colors.edge),
                                ),
                              ),
                              child: Text(
                                tick.label,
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
                  state: Text(
                    'Now',
                    style: TextStyle(color: colors.textMuted, fontSize: 12.5),
                  ),
                ),
                _row(
                  height: 58,
                  name: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      Text(
                        'In the chat',
                        style: TextStyle(
                          color: colors.text,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Text(
                        'you and Aerie',
                        style: TextStyle(
                          color: colors.textMuted,
                          fontSize: 12.5,
                        ),
                      ),
                    ],
                  ),
                  lane: SizedBox(
                    height: 46,
                    child: Stack(
                      children: [
                        for (final said in pieces.said)
                          Positioned(
                            left: (said.place / wholeWeek * lane).clamp(
                              0.0,
                              (lane - saidWidth).clamp(0.0, lane),
                            ),
                            top: 6,
                            width: saidWidth.clamp(0.0, lane),
                            child: Container(
                              padding: const EdgeInsets.only(left: 8),
                              decoration: BoxDecoration(
                                border: Border(
                                  left: BorderSide(
                                    color: colors.areas[6],
                                    width: 3,
                                  ),
                                ),
                              ),
                              child: Text(
                                said.text,
                                maxLines: 2,
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                  color: colors.text,
                                  fontSize: 12.5,
                                ),
                              ),
                            ),
                          ),
                      ],
                    ),
                  ),
                  state: Align(
                    alignment: Alignment.centerLeft,
                    child: TextButton(
                      key: const Key('open-the-chat'),
                      onPressed: onChat,
                      style: linkStyle(context, colors),
                      child: const Text('Open the chat'),
                    ),
                  ),
                ),
                for (final row in pieces.rows)
                  _row(
                    height: 58,
                    name: Semantics(
                      button: true,
                      label: 'Open the piece ${row.title}',
                      excludeSemantics: true,
                      onTap: () => onPiece(row),
                      child: InkWell(
                        key: Key('piece-${row.name}'),
                        onTap: () => onPiece(row),
                        focusColor: colors.accent.withValues(alpha: 0.25),
                        child: Container(
                          constraints: const BoxConstraints(minHeight: 44),
                          alignment: Alignment.centerLeft,
                          child: Text(
                            row.title,
                            style: TextStyle(
                              color: colors.text,
                              fontWeight: FontWeight.w500,
                              height: 1.3,
                            ),
                          ),
                        ),
                      ),
                    ),
                    lane: PieceBars(row: row, lane: lane),
                    state: Text(
                      row.state,
                      style: TextStyle(
                        color: row.merged
                            ? colors.done
                            : (row.atWork ? colors.text : colors.textMuted),
                        fontSize: 13,
                        height: 1.3,
                      ),
                    ),
                  ),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _row({
    required double height,
    required Widget name,
    required Widget lane,
    required Widget state,
    bool border = true,
  }) => Builder(
    builder: (context) {
      final colors = PlumageTheme.of(context);
      return Container(
        constraints: BoxConstraints(minHeight: height),
        decoration: BoxDecoration(
          border: border ? Border(top: BorderSide(color: colors.line)) : null,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.center,
          children: [
            SizedBox(width: nameColumn, child: name),
            const SizedBox(width: gap),
            Expanded(child: lane),
            const SizedBox(width: gap),
            SizedBox(width: stateColumn, child: state),
          ],
        ),
      );
    },
  );
}

class PieceBars extends StatelessWidget {
  const PieceBars({super.key, required this.row, required this.lane});

  final PieceRowDto row;
  final double lane;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return SizedBox(
      height: 40,
      child: Stack(
        children: [
          for (final span in row.spans)
            Builder(
              builder: (context) {
                final waits = span.stretch.kind == StepKindDto.waiting;
                final left = span.stretch.from / wholeWeek * lane;
                final width =
                    ((span.stretch.to - span.stretch.from) / wholeWeek * lane -
                            2)
                        .clamp(3.0, lane);
                final who = span.who;
                return Positioned(
                  left: left,
                  top: waits ? 18 : 7,
                  width: width,
                  height: waits ? 3 : 26,
                  child: Tooltip(
                    message: span.words,
                    child: Semantics(
                      label: span.words,
                      child: Container(
                        padding: EdgeInsets.symmetric(
                          horizontal: width >= 36 && who != null
                              ? (width >= 48 ? 7 : 4)
                              : 0,
                        ),
                        alignment: Alignment.centerLeft,
                        decoration: BoxDecoration(
                          color: stepColor(colors, span.stretch.kind),
                          borderRadius: BorderRadius.circular(3),
                        ),
                        child: !waits && width >= 36 && who != null
                            ? Text(
                                who,
                                maxLines: 1,
                                overflow: TextOverflow.clip,
                                style: TextStyle(
                                  color: colors.onAccent,
                                  fontSize: 12,
                                  fontWeight: FontWeight.w600,
                                ),
                              )
                            : null,
                      ),
                    ),
                  ),
                );
              },
            ),
        ],
      ),
    );
  }
}

class PieceScreen extends StatefulWidget {
  const PieceScreen({
    super.key,
    required this.open,
    required this.featureTitle,
    required this.onAllWork,
    required this.onPieces,
    required this.onReadSession,
  });

  final Future<PieceOpened> Function() open;
  final String featureTitle;
  final VoidCallback onAllWork;
  final VoidCallback onPieces;
  final void Function(PieceStepDto step, SessionRefDto session, String piece)
  onReadSession;

  @override
  State<PieceScreen> createState() => _PieceScreenState();
}

class _PieceScreenState extends State<PieceScreen> {
  PieceDto? piece;
  FeaturePageFailure? failure;
  int selected = 0;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  Future<void> load() async {
    final opened = await widget.open();
    if (!mounted) {
      return;
    }
    setState(() {
      final loaded = opened.piece;
      if (loaded != null) {
        piece = loaded;
        selected = firstStep(loaded);
      }
      failure = opened.failure;
    });
  }

  @override
  Widget build(BuildContext context) {
    final shown = piece;
    if (shown == null) {
      final problem = failure;
      return _Loading(
        words: problem == null
            ? 'Loading the piece'
            : featureFailureMessage(problem.problem),
        crumbs: Breadcrumb(project: null, onClose: widget.onAllWork),
      );
    }
    return PieceBody(
      piece: shown,
      featureTitle: widget.featureTitle,
      selected: selected,
      onSelect: (at) => setState(() => selected = at),
      onAllWork: widget.onAllWork,
      onPieces: widget.onPieces,
      onReadSession: (step, session) =>
          widget.onReadSession(step, session, shown.title),
    );
  }
}

class PieceBody extends StatelessWidget {
  const PieceBody({
    super.key,
    required this.piece,
    required this.featureTitle,
    required this.selected,
    required this.onSelect,
    required this.onAllWork,
    required this.onPieces,
    required this.onReadSession,
  });

  final PieceDto piece;
  final String featureTitle;
  final int selected;
  final ValueChanged<int> onSelect;
  final VoidCallback onAllWork;
  final VoidCallback onPieces;
  final void Function(PieceStepDto step, SessionRefDto session) onReadSession;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final steps = piece.steps;
    final chosen = steps.isEmpty
        ? null
        : steps[selected.clamp(0, steps.length - 1)];
    final list = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Breadcrumb(
          project: piece.project ?? otherWork,
          onClose: onAllWork,
          trail: [(label: featureTitle, onTap: onPieces)],
        ),
        const SizedBox(height: 0),
        Semantics(
          header: true,
          child: Text(
            piece.title,
            style: TextStyle(
              color: colors.text,
              fontSize: 28,
              fontWeight: FontWeight.w600,
              height: 1.2,
            ),
          ),
        ),
        const SizedBox(height: 6),
        Text(
          piece.summary,
          style: TextStyle(color: colors.text2, fontSize: 16),
        ),
        const SizedBox(height: 18),
        if (steps.isEmpty)
          Text(
            'Nothing of this piece has happened yet.',
            style: TextStyle(color: colors.textMuted),
          ),
        for (var at = 0; at < steps.length; at++)
          StepRow(
            step: steps[at],
            isChosen: at == selected,
            onTap: () => onSelect(at),
          ),
      ],
    );
    return LayoutBuilder(
      builder: (context, box) {
        final wide = box.maxWidth >= 900;
        final aside = chosen == null
            ? const SizedBox.shrink()
            : StepDetail(step: chosen, onReadSession: onReadSession);
        if (wide) {
          return Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                flex: 3,
                child: ListView(
                  padding: const EdgeInsets.fromLTRB(28, 22, 28, 28),
                  children: [list],
                ),
              ),
              Container(
                width: 420,
                decoration: BoxDecoration(
                  color: colors.panel,
                  border: Border(left: BorderSide(color: colors.line)),
                ),
                child: ListView(
                  padding: const EdgeInsets.all(26),
                  children: [aside],
                ),
              ),
            ],
          );
        }
        return ListView(
          padding: const EdgeInsets.fromLTRB(28, 22, 28, 28),
          children: [list, const SizedBox(height: 24), aside],
        );
      },
    );
  }
}

class StepRow extends StatelessWidget {
  const StepRow({
    super.key,
    required this.step,
    required this.isChosen,
    required this.onTap,
  });

  final PieceStepDto step;
  final bool isChosen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final waits = step.kind == StepKindDto.waiting;
    final took = step.took;
    return Semantics(
      button: true,
      selected: isChosen,
      label: joined([step.title, step.who, took]),
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        key: Key('step-${step.when}-${step.title}'),
        onTap: onTap,
        borderRadius: BorderRadius.circular(10),
        focusColor: colors.accent.withValues(alpha: 0.25),
        child: Container(
          constraints: const BoxConstraints(minHeight: 60),
          padding: const EdgeInsets.fromLTRB(8, 0, 14, 0),
          decoration: BoxDecoration(
            color: isChosen ? colors.raised : null,
            borderRadius: BorderRadius.circular(10),
          ),
          child: IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                SizedBox(
                  width: 124,
                  child: Padding(
                    padding: const EdgeInsets.only(top: 12),
                    child: Text(
                      waits ? '' : step.when,
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                  ),
                ),
                SizedBox(
                  width: 14,
                  child: Center(
                    child: Container(
                      width: waits ? 3 : 12,
                      margin: EdgeInsets.symmetric(vertical: waits ? 0 : 2),
                      decoration: BoxDecoration(
                        color: stepColor(colors, step.kind),
                        borderRadius: BorderRadius.circular(3),
                      ),
                    ),
                  ),
                ),
                const SizedBox(width: 14),
                Expanded(
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 10),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          step.title,
                          style: TextStyle(
                            color: waits ? colors.textMuted : colors.text,
                            fontSize: 15,
                            fontWeight: waits
                                ? FontWeight.w400
                                : FontWeight.w600,
                          ),
                        ),
                        if (step.who.isNotEmpty)
                          Text(
                            step.who,
                            style: TextStyle(
                              color: colors.textMuted,
                              fontSize: 13,
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
                Padding(
                  padding: const EdgeInsets.only(top: 12),
                  child: Text(
                    took,
                    style: TextStyle(color: colors.text2, fontSize: 13),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class StepDetail extends StatelessWidget {
  const StepDetail({
    super.key,
    required this.step,
    required this.onReadSession,
  });

  final PieceStepDto step;
  final void Function(PieceStepDto step, SessionRefDto session) onReadSession;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final ran =
        step.kind == StepKindDto.built ||
        step.kind == StepKindDto.checked ||
        step.kind == StepKindDto.fixed;
    return Column(
      key: const Key('step-detail'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          joined([step.when, step.took]),
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        const SizedBox(height: 4),
        Semantics(
          header: true,
          child: Text(
            step.title,
            style: TextStyle(
              color: colors.text,
              fontSize: 21,
              fontWeight: FontWeight.w600,
              height: 1.25,
            ),
          ),
        ),
        if (step.who.isNotEmpty) ...[
          const SizedBox(height: 6),
          Text(step.who, style: TextStyle(color: colors.text2)),
        ],
        const SizedBox(height: 18),
        Text(
          step.say,
          style: TextStyle(color: colors.text, fontSize: 16, height: 1.5),
        ),
        const SizedBox(height: 18),
        for (final line in step.log)
          Container(
            padding: const EdgeInsets.symmetric(vertical: 9),
            decoration: BoxDecoration(
              border: Border(top: BorderSide(color: colors.line)),
            ),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(
                  width: 52,
                  child: Text(
                    line.at,
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(
                    line.text,
                    style: TextStyle(
                      color: line.failed ? colors.areas[3] : colors.text,
                    ),
                  ),
                ),
              ],
            ),
          ),
        const SizedBox(height: 18),
        for (final session in step.sessions)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: Align(
              alignment: Alignment.centerLeft,
              child: OutlinedButton(
                key: Key('read-session-${session.plume}-${session.began}'),
                style: OutlinedButton.styleFrom(
                  minimumSize: const Size(0, 44),
                  foregroundColor: colors.text,
                  side: BorderSide(color: colors.edge),
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(10),
                  ),
                ),
                onPressed: () => onReadSession(step, session),
                child: Text(sessionButtonLabel(step, session)),
              ),
            ),
          ),
        if (step.sessions.isEmpty && ran)
          Text(
            'No session was recorded for this step.',
            key: const Key('session-none'),
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
      ],
    );
  }
}

class SessionReadScreen extends StatefulWidget {
  const SessionReadScreen({
    super.key,
    required this.open,
    required this.onClose,
  });

  final Future<SessionOpened> Function() open;
  final VoidCallback onClose;

  @override
  State<SessionReadScreen> createState() => _SessionReadScreenState();
}

class _SessionReadScreenState extends State<SessionReadScreen> {
  WatchDto? watched;
  bool failed = false;
  bool onlyTerminal = false;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  Future<void> load() async {
    final opened = await widget.open();
    if (!mounted) {
      return;
    }
    setState(() {
      watched = opened.watched;
      failed = opened.failed;
    });
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = watched;
    final lines = [
      for (final line in shown?.lines ?? const <WatchLineDto>[])
        if (!onlyTerminal || line.kind == WatchKindDto.command) line,
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 14),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: colors.line)),
          ),
          child: Row(
            children: [
              IconButton(
                key: const Key('session-close'),
                tooltip: 'Back to the piece',
                onPressed: widget.onClose,
                icon: const Icon(Icons.arrow_back, size: 18),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      shown?.title ?? 'A session',
                      style: TextStyle(
                        color: colors.text,
                        fontSize: 19,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    if (shown != null)
                      Text(
                        shown.sub,
                        style: TextStyle(
                          color: colors.textMuted,
                          fontSize: 13.5,
                        ),
                      ),
                  ],
                ),
              ),
              ViewChoice(
                keyName: 'session-everything',
                label: 'Everything',
                isOn: !onlyTerminal,
                onTap: () => setState(() => onlyTerminal = false),
              ),
              const SizedBox(width: 4),
              ViewChoice(
                keyName: 'session-terminal',
                label: 'Only the terminal',
                isOn: onlyTerminal,
                onTap: () => setState(() => onlyTerminal = true),
              ),
            ],
          ),
        ),
        Expanded(
          child: shown == null
              ? Center(
                  child: Text(
                    failed ? 'This session cannot be read now.' : 'Looking in…',
                    style: TextStyle(color: colors.textMuted),
                  ),
                )
              : shown.lines.isEmpty
              ? Padding(
                  padding: const EdgeInsets.all(24),
                  child: Text(
                    shown.live,
                    key: const Key('session-explained'),
                    style: TextStyle(
                      color: colors.text2,
                      fontSize: 15,
                      height: 1.55,
                    ),
                  ),
                )
              : ListView.separated(
                  key: const Key('session-lines'),
                  padding: const EdgeInsets.fromLTRB(24, 18, 24, 22),
                  itemCount: lines.length,
                  separatorBuilder: (_, _) => const SizedBox(height: 14),
                  itemBuilder: (_, at) => WatchLineView(line: lines[at]),
                ),
        ),
        Container(
          constraints: const BoxConstraints(minHeight: 60),
          padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 8),
          alignment: Alignment.centerLeft,
          decoration: BoxDecoration(
            border: Border(top: BorderSide(color: colors.line)),
          ),
          child: Text(
            shown == null || shown.lines.isEmpty ? '' : shown.live,
            key: const Key('session-live'),
            style: TextStyle(color: colors.text2, fontSize: 13.5),
          ),
        ),
      ],
    );
  }
}
