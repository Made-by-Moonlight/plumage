import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'piece_pages.dart' show linkStyle;
import 'work_screen.dart';

typedef FeatureOpened = ({FeaturePageDto? page, FeaturePageFailure? failure});

enum SpecView {
  changed('What changed'),
  now('As it is now'),
  first('As first agreed');

  const SpecView(this.label);

  final String label;
}

String featureFailureMessage(FeaturePageProblem problem) => switch (problem) {
  FeaturePageProblem.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  FeaturePageProblem.serverUnreachable => 'Cannot reach the server.',
  FeaturePageProblem.boardUnavailable =>
    'The server is up but cannot reach its board database.',
  FeaturePageProblem.serverMisbehaved =>
    'The server answered in a way this app does not understand.',
  FeaturePageProblem.noSuchFeature => 'There is no feature of that name.',
};

int? causeOf(FeatureLineDto line, SpecView view) {
  if (view == SpecView.first) {
    return line.causedBy.firstOrNull;
  }
  return line.changedBy ?? line.addedBy ?? line.causedBy.firstOrNull;
}

String originWords(FeatureLineDto line, SpecView view) {
  if (view == SpecView.first && line.agreedAtStart) {
    return 'agreed at the start';
  }
  final added = line.addedBy;
  final changed = line.changedBy;
  return switch ((added, changed)) {
    (final int added?, final int changed?) =>
      'added by $added, widened by $changed',
    (final int added?, null) => 'added by $added',
    (null, final int changed?) => 'changed by $changed',
    (null, null) => 'agreed at the start',
  };
}

bool isNew(FeatureLineDto line) =>
    !line.agreedAtStart || line.changedBy != null;

List<FeatureLineDto> shownLines(List<FeatureLineDto> lines, SpecView view) =>
    view == SpecView.first
    ? [
        for (final line in lines)
          if (line.agreedAtStart) line,
      ]
    : lines;

int firstSelected(FeaturePageDto page) =>
    page.events
        .where((event) => event.kind == EventKindDto.question)
        .firstOrNull
        ?.number ??
    page.events.firstOrNull?.number ??
    0;

class FeaturePageScreen extends StatefulWidget {
  const FeaturePageScreen({
    super.key,
    required this.open,
    required this.onClose,
    this.onPieces,
  });

  final Future<FeatureOpened> Function() open;
  final VoidCallback onClose;
  final VoidCallback? onPieces;

  @override
  State<FeaturePageScreen> createState() => _FeaturePageScreenState();
}

class _FeaturePageScreenState extends State<FeaturePageScreen> {
  FeaturePageDto? page;
  FeaturePageFailure? failure;
  SpecView view = SpecView.changed;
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
      final loaded = opened.page;
      if (loaded != null) {
        page = loaded;
        selected = firstSelected(loaded);
      }
      failure = opened.failure;
    });
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = page;
    final problem = failure;
    if (shown == null) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(28, 22, 28, 0),
            child: Breadcrumb(project: null, onClose: widget.onClose),
          ),
          Expanded(
            child: Center(
              child: Text(
                problem == null
                    ? 'Loading the feature'
                    : featureFailureMessage(problem.problem),
                style: TextStyle(color: colors.textMuted),
              ),
            ),
          ),
        ],
      );
    }
    return FeatureBody(
      page: shown,
      view: view,
      selected: selected,
      onClose: widget.onClose,
      onPieces: widget.onPieces,
      onView: (next) => setState(() => view = next),
      onSelect: (number) => setState(() => selected = number),
    );
  }
}

class FeatureBody extends StatelessWidget {
  const FeatureBody({
    super.key,
    required this.page,
    required this.view,
    required this.selected,
    required this.onClose,
    required this.onView,
    required this.onSelect,
    this.onPieces,
  });

  final FeaturePageDto page;
  final SpecView view;
  final int selected;
  final VoidCallback onClose;
  final VoidCallback? onPieces;
  final ValueChanged<SpecView> onView;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final why = page.why;
    final what = page.what;
    final heading = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(
          header: true,
          child: Text(
            page.title,
            style: TextStyle(
              color: colors.text,
              fontSize: 30,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
        if (what != null) ...[
          const SizedBox(height: 8),
          Text(what, style: TextStyle(color: colors.text, fontSize: 18)),
        ],
      ],
    );
    final reason = why == null
        ? null
        : Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Text(
              why,
              style: TextStyle(color: colors.text2, fontSize: 14),
            ),
          );
    final spec = SpecPanel(
      page: page,
      view: view,
      selected: selected,
      onView: onView,
      onSelect: onSelect,
    );
    final events = EventsPanel(
      page: page,
      selected: selected,
      onSelect: onSelect,
    );
    return LayoutBuilder(
      builder: (context, box) {
        final wide = box.maxWidth >= 900;
        final room = box.maxWidth - _pagePadding * 2 - _columnGap;
        final specWidth =
            _specBasis +
            (room - _specBasis - _eventsBasis) *
                _specGrow /
                (_specGrow + _eventsGrow);
        return ListView(
          padding: const EdgeInsets.fromLTRB(
            _pagePadding,
            22,
            _pagePadding,
            32,
          ),
          children: [
            Breadcrumb(
              project: page.project ?? otherWork,
              onClose: onClose,
              trailing: switch (onPieces) {
                final VoidCallback open => TextButton(
                  key: const Key('see-pieces'),
                  onPressed: open,
                  style: linkStyle(context, PlumageTheme.of(context)),
                  child: const Text('See its pieces'),
                ),
                null => null,
              },
            ),
            const SizedBox(height: 16),
            if (wide && reason != null)
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(flex: 2, child: heading),
                  const SizedBox(width: 48),
                  Expanded(child: reason),
                ],
              )
            else ...[
              heading,
              ?reason,
            ],
            const SizedBox(height: 24),
            FeatureTimeline(page: page, selected: selected, onSelect: onSelect),
            const SizedBox(height: 24),
            if (wide)
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(width: specWidth, child: spec),
                  const SizedBox(width: _columnGap),
                  Expanded(child: events),
                ],
              )
            else ...[
              spec,
              const SizedBox(height: 32),
              events,
            ],
          ],
        );
      },
    );
  }
}

typedef Crumb = ({String label, VoidCallback? onTap});

const _pagePadding = 28.0;
const _columnGap = 48.0;
const _specBasis = 520.0;
const _eventsBasis = 400.0;
const _specGrow = 3.0;
const _eventsGrow = 2.0;

TextStyle linkText(PlumageColors colors) => TextStyle(
  color: colors.accent,
  fontSize: 13.5,
  decoration: TextDecoration.underline,
  decorationColor: colors.accent,
);

class Breadcrumb extends StatelessWidget {
  const Breadcrumb({
    super.key,
    required this.project,
    required this.onClose,
    this.trail = const [],
    this.trailing,
  });

  final String? project;
  final VoidCallback onClose;
  final List<Crumb> trail;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final where = project;
    return Row(
      children: [
        Semantics(
          button: true,
          label: 'All work',
          excludeSemantics: true,
          onTap: onClose,
          child: InkWell(
            onTap: onClose,
            focusColor: colors.accent.withValues(alpha: 0.25),
            child: Container(
              constraints: const BoxConstraints(minHeight: 44),
              alignment: Alignment.center,
              child: Text('All work', style: linkText(colors)),
            ),
          ),
        ),
        if (where != null) ...[
          const SizedBox(width: 8),
          Text('/', style: TextStyle(color: colors.textMuted, fontSize: 13.5)),
          const SizedBox(width: 8),
          Text(
            where,
            style: TextStyle(color: colors.textMuted, fontSize: 13.5),
          ),
        ],
        for (final crumb in trail) ...[
          const SizedBox(width: 8),
          Text('/', style: TextStyle(color: colors.textMuted, fontSize: 13.5)),
          const SizedBox(width: 8),
          if (crumb.onTap case final VoidCallback onTap)
            Semantics(
              button: true,
              label: crumb.label,
              excludeSemantics: true,
              onTap: onTap,
              child: InkWell(
                onTap: onTap,
                focusColor: colors.accent.withValues(alpha: 0.25),
                child: Container(
                  constraints: const BoxConstraints(minHeight: 44),
                  alignment: Alignment.center,
                  child: Text(crumb.label, style: linkText(colors)),
                ),
              ),
            )
          else
            Text(
              crumb.label,
              style: TextStyle(color: colors.textMuted, fontSize: 13.5),
            ),
        ],
        if (trailing case final Widget end) ...[const Spacer(), end],
      ],
    );
  }
}

class NumberMark extends StatelessWidget {
  const NumberMark({super.key, required this.number, required this.isSelected});

  final int number;
  final bool isSelected;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      width: 26,
      height: 26,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: isSelected ? colors.accent : colors.raised,
        border: Border.all(color: isSelected ? colors.accent : colors.edge),
      ),
      child: Text(
        '$number',
        style: TextStyle(
          color: isSelected ? colors.onAccent : colors.text,
          fontSize: 13,
          fontWeight: FontWeight.w600,
        ),
      ),
    );
  }
}

class FeatureTimeline extends StatelessWidget {
  const FeatureTimeline({
    super.key,
    required this.page,
    required this.selected,
    required this.onSelect,
  });

  final FeaturePageDto page;
  final int selected;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final waited = page.waited;
    final ended = page.ended;
    final waitingFrom =
        page.stretches
            .where((stretch) => stretch.kind == StepKindDto.waitingForPerson)
            .map((stretch) => stretch.from)
            .firstOrNull ??
        0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LayoutBuilder(
          builder: (context, box) {
            final width = box.maxWidth > 760 ? box.maxWidth : 760.0;
            return SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: SizedBox(
                width: width,
                height: 96,
                child: Stack(
                  children: [
                    Positioned.fill(
                      child: ExcludeSemantics(
                        child: CustomPaint(
                          painter: FeatureStepsPainter(
                            stretches: page.stretches,
                            colors: [
                              for (final kind in StepKindDto.values)
                                stepColor(colors, kind),
                            ],
                          ),
                        ),
                      ),
                    ),
                    for (final stretch in page.stretches)
                      Positioned(
                        left: stretch.from / wholeWeek * width,
                        top: 46,
                        width: ((stretch.to - stretch.from) / wholeWeek * width)
                            .clamp(3.0, width),
                        height: 13,
                        child: Tooltip(
                          message: stepWords(stretch.kind),
                          child: const SizedBox.expand(),
                        ),
                      ),
                    for (final event in page.events)
                      Positioned(
                        left: ((event.place / wholeWeek) * width - 22).clamp(
                          0.0,
                          width - 44,
                        ),
                        top: 0,
                        child: Semantics(
                          button: true,
                          selected: event.number == selected,
                          label: '${event.number}: ${event.title}',
                          excludeSemantics: true,
                          onTap: () => onSelect(event.number),
                          child: InkWell(
                            customBorder: const CircleBorder(),
                            focusColor: colors.accent.withValues(alpha: 0.25),
                            onTap: () => onSelect(event.number),
                            child: SizedBox(
                              width: 44,
                              height: 44,
                              child: Center(
                                child: NumberMark(
                                  number: event.number,
                                  isSelected: event.number == selected,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    Positioned(
                      left: 0,
                      top: 70,
                      child: Text(
                        page.began,
                        style: TextStyle(
                          color: colors.textMuted,
                          fontSize: 12.5,
                        ),
                      ),
                    ),
                    for (final day in page.days)
                      Positioned(
                        left: day.place / wholeWeek * width,
                        top: 70,
                        child: Text(
                          day.label,
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 12.5,
                          ),
                        ),
                      ),
                    if (waited != null)
                      Positioned(
                        left: waitingFrom / wholeWeek * width,
                        top: 70,
                        child: Text(
                          waited,
                          style: TextStyle(
                            color: colors.attention,
                            fontSize: 12.5,
                          ),
                        ),
                      ),
                    if (ended != null)
                      Positioned(
                        right: 0,
                        top: 70,
                        child: Text(
                          ended,
                          style: TextStyle(color: colors.done, fontSize: 12.5),
                        ),
                      ),
                  ],
                ),
              ),
            );
          },
        ),
      ],
    );
  }
}

class FeatureStepsPainter extends CustomPainter {
  const FeatureStepsPainter({required this.stretches, required this.colors});

  final List<StretchDto> stretches;
  final List<Color> colors;

  @override
  void paint(Canvas canvas, Size size) {
    for (final stretch in stretches) {
      final waits = stretch.kind == StepKindDto.waiting;
      final left = stretch.from / wholeWeek * size.width;
      final width = ((stretch.to - stretch.from) / wholeWeek * size.width)
          .clamp(3.0, size.width);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(left, waits ? 51 : 46, width, waits ? 3 : 13),
          const Radius.circular(2),
        ),
        Paint()..color = colors[stretch.kind.index],
      );
    }
  }

  @override
  bool shouldRepaint(FeatureStepsPainter old) =>
      old.stretches != stretches || old.colors != colors;
}

class SpecPanel extends StatelessWidget {
  const SpecPanel({
    super.key,
    required this.page,
    required this.view,
    required this.selected,
    required this.onView,
    required this.onSelect,
  });

  final FeaturePageDto page;
  final SpecView view;
  final int selected;
  final ValueChanged<SpecView> onView;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final lines = shownLines(page.lines, view);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 8,
          children: [
            Semantics(
              header: true,
              child: Text(
                'The spec',
                style: TextStyle(
                  color: colors.text,
                  fontSize: 20,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            Wrap(
              spacing: 4,
              children: [
                for (final choice in SpecView.values)
                  ViewTab(
                    label: choice.label,
                    isSelected: choice == view,
                    onTap: () => onView(choice),
                  ),
              ],
            ),
          ],
        ),
        const SizedBox(height: 8),
        if (!page.hasSpec)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 16),
            child: Text(
              'This work was started before specs were kept, so it has no '
              'lines to show.',
              style: TextStyle(color: colors.textMuted),
            ),
          ),
        for (final line in lines)
          SpecLineRow(
            line: line,
            view: view,
            isSelected: line.causedBy.contains(selected),
            onTap: () {
              final cause = causeOf(line, view);
              if (cause != null) {
                onSelect(cause);
              }
            },
          ),
        if (view != SpecView.first && page.leftOut.isNotEmpty) ...[
          const SizedBox(height: 24),
          Text(
            'Left out on purpose',
            style: TextStyle(
              color: colors.text,
              fontSize: 15,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 8),
          for (final out in page.leftOut)
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
              decoration: BoxDecoration(
                border: Border(top: BorderSide(color: colors.line)),
              ),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: Text(
                      out.text,
                      style: TextStyle(color: colors.text2, fontSize: 15),
                    ),
                  ),
                  const SizedBox(width: 20),
                  SizedBox(
                    width: 150,
                    child: Text(switch (out.decidedIn) {
                      final int number => 'decided in $number',
                      null => '',
                    }, style: TextStyle(color: colors.textMuted, fontSize: 13)),
                  ),
                ],
              ),
            ),
        ],
      ],
    );
  }
}

class SpecLineRow extends StatelessWidget {
  const SpecLineRow({
    super.key,
    required this.line,
    required this.view,
    required this.isSelected,
    required this.onTap,
  });

  final FeatureLineDto line;
  final SpecView view;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final changes = view == SpecView.changed;
    final was = changes ? line.was : null;
    final flag = view == SpecView.first ? null : line.flag;
    final text = view == SpecView.first ? line.first : line.now;
    final green = changes && isNew(line);
    final origin = originWords(line, view);
    return Semantics(
      button: true,
      selected: isSelected,
      label:
          '${was == null ? '' : 'was: $was. '}$text. $origin'
          '${flag == null ? '' : '. $flag'}',
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        onTap: onTap,
        focusColor: colors.accent.withValues(alpha: 0.25),
        child: Container(
          padding: EdgeInsets.fromLTRB(
            line.agreedAtStart ? 12 : 36,
            12,
            12,
            12,
          ),
          decoration: BoxDecoration(
            color: isSelected && view != SpecView.first
                ? colors.raised
                : Colors.transparent,
            border: Border(top: BorderSide(color: colors.line)),
          ),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (was != null)
                      Text(
                        was,
                        style: TextStyle(
                          color: colors.textMuted,
                          fontSize: 16,
                          decoration: TextDecoration.lineThrough,
                        ),
                      ),
                    Text(
                      text,
                      style: TextStyle(
                        color: green ? colors.done : colors.text,
                        fontSize: 16,
                      ),
                    ),
                    if (flag != null)
                      Padding(
                        padding: const EdgeInsets.only(top: 6),
                        child: Text(
                          flag,
                          style: TextStyle(
                            color: colors.attention,
                            fontSize: 14,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: 20),
              SizedBox(
                width: 150,
                child: Text(
                  origin,
                  style: TextStyle(
                    color: green ? colors.text2 : colors.textMuted,
                    fontSize: 13,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class EventsPanel extends StatelessWidget {
  const EventsPanel({
    super.key,
    required this.page,
    required this.selected,
    required this.onSelect,
  });

  final FeaturePageDto page;
  final int selected;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Semantics(
          header: true,
          child: Container(
            constraints: const BoxConstraints(minHeight: 44),
            alignment: Alignment.centerLeft,
            child: Text(
              'What changed it',
              style: TextStyle(
                color: colors.text,
                fontSize: 20,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
        ),
        const SizedBox(height: 8),
        for (final event in page.events)
          EventCard(
            event: event,
            isOpen: event.number == selected,
            onTap: () => onSelect(event.number),
          ),
      ],
    );
  }
}

class EventCard extends StatelessWidget {
  const EventCard({
    super.key,
    required this.event,
    required this.isOpen,
    required this.onTap,
  });

  final FeatureEventDto event;
  final bool isOpen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final answer = event.answer;
    return Container(
      decoration: BoxDecoration(
        color: isOpen ? colors.panel : Colors.transparent,
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            button: true,
            expanded: isOpen,
            label: '${event.number}: ${event.title}. ${event.when}',
            excludeSemantics: true,
            onTap: onTap,
            child: InkWell(
              onTap: onTap,
              focusColor: colors.accent.withValues(alpha: 0.25),
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    NumberMark(number: event.number, isSelected: isOpen),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            event.title,
                            style: TextStyle(
                              color: colors.text,
                              fontSize: 15,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          Text(
                            event.when,
                            style: TextStyle(
                              color: colors.textMuted,
                              fontSize: 13,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          if (isOpen)
            Padding(
              padding: const EdgeInsets.fromLTRB(50, 0, 12, 16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    event.body,
                    style: TextStyle(color: colors.text, fontSize: 15),
                  ),
                  for (final choice in event.choices)
                    Padding(
                      padding: const EdgeInsets.only(top: 12),
                      child: ChoiceRow(choice: choice),
                    ),
                  if (answer != null) ...[
                    const SizedBox(height: 12),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 14,
                        vertical: 12,
                      ),
                      decoration: BoxDecoration(
                        color: colors.raised,
                        borderRadius: BorderRadius.circular(10),
                      ),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            answer.byAgent
                                ? '${answer.by}, not the person'
                                : answer.by,
                            style: TextStyle(
                              color: colors.textMuted,
                              fontSize: 13,
                            ),
                          ),
                          const SizedBox(height: 3),
                          Text(
                            answer.text,
                            style: TextStyle(color: colors.text, fontSize: 15),
                          ),
                        ],
                      ),
                    ),
                  ],
                  const SizedBox(height: 12),
                  Text(
                    event.did,
                    style: TextStyle(color: colors.done, fontSize: 14),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class ChoiceRow extends StatelessWidget {
  const ChoiceRow({super.key, required this.choice});

  final EventChoiceDto choice;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      label: choice.chosen ? 'Chosen: ${choice.text}' : choice.text,
      excludeSemantics: true,
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 12,
            height: 12,
            margin: const EdgeInsets.only(top: 4, right: 10),
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: choice.chosen ? colors.done : Colors.transparent,
              border: Border.all(
                color: choice.chosen ? colors.done : colors.lost,
                width: 2,
              ),
            ),
          ),
          Expanded(
            child: Text(
              choice.text,
              style: TextStyle(
                color: choice.chosen ? colors.text : colors.textMuted,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
