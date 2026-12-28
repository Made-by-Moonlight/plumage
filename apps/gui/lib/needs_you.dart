import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'chat_messages.dart';

class NeedsItem {
  const NeedsItem({
    required this.project,
    required this.projectTitle,
    required this.work,
    required this.workLabel,
    required this.by,
    required this.clock,
    required this.atMillis,
    required this.text,
    required this.questionId,
    this.design,
  });

  final String project;
  final String projectTitle;
  final String work;
  final String workLabel;
  final String by;
  final String clock;
  final int atMillis;
  final String text;
  final String? questionId;
  final String? design;

  bool get isQuestion => questionId != null;
}

List<NeedsItem> gatherNeeds(
  List<ProjectSummaryDto> projects,
  Map<String, ProjectDto> chats,
) {
  final items = <NeedsItem>[];
  for (final project in projects) {
    String labelOf(String work) =>
        [
          for (final open in project.open)
            if (open.id == work) open.label,
        ].firstOrNull ??
        work;
    for (final work in project.open) {
      if (work.archived) {
        continue;
      }
      for (final waiting in work.waiting) {
        items.add(
          NeedsItem(
            project: project.id,
            projectTitle: project.title,
            work: work.id,
            workLabel: work.label,
            by: waiting.by,
            clock: waiting.clock,
            atMillis: waiting.atMillis,
            text: waiting.statement.question,
            questionId: waiting.questionId,
          ),
        );
      }
    }
    for (final work in project.open) {
      if (work.archived) {
        continue;
      }
      for (final awaiting in work.awaitingSignOff) {
        items.add(
          NeedsItem(
            project: project.id,
            projectTitle: project.title,
            work: work.id,
            workLabel: work.label,
            by: awaiting.by,
            clock: awaiting.clock,
            atMillis: awaiting.atMillis,
            text:
                'Design ${awaiting.name}, version ${awaiting.version}, '
                'waits for your sign-off.',
            questionId: null,
            design: '${awaiting.name}-${awaiting.version}',
          ),
        );
      }
    }
    final messages = chats[project.id]?.messages ?? <ChatMessageDto>[];
    for (final message in messages) {
      if (message.proposals.isNotEmpty) {
        items.add(
          NeedsItem(
            project: project.id,
            projectTitle: project.title,
            work: message.work,
            workLabel: labelOf(message.work),
            by: message.by,
            clock: message.clock,
            atMillis: message.atMillis,
            text: message.text,
            questionId: null,
          ),
        );
      }
    }
  }
  items.sort((a, b) => a.atMillis.compareTo(b.atMillis));
  return items;
}

int needsIn(List<NeedsItem> items, String project) =>
    items.where((item) => item.project == project).length;

class NeedsYouPane extends StatelessWidget {
  const NeedsYouPane({
    super.key,
    required this.items,
    required this.openQuestion,
    required this.openThread,
    required this.onOpen,
    this.watch,
  });

  final List<NeedsItem> items;
  final String? openQuestion;
  final (String, String)? openThread;
  final void Function(NeedsItem item) onOpen;
  final WatchLinks? watch;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          constraints: const BoxConstraints(minHeight: 56),
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: colors.line)),
          ),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            alignment: WrapAlignment.spaceBetween,
            children: [
              Text(
                'Needs you',
                style: TextStyle(
                  color: colors.text,
                  fontSize: 16,
                  fontWeight: FontWeight.w700,
                ),
              ),
              Text(
                'From every project, oldest first',
                style: TextStyle(color: colors.textMuted, fontSize: 12.5),
              ),
            ],
          ),
        ),
        Expanded(
          child: items.isEmpty
              ? Center(
                  child: Text(
                    'Nothing waits for you.',
                    key: const Key('needs-you-empty'),
                    style: TextStyle(color: colors.textMuted, fontSize: 14),
                  ),
                )
              : ListView(
                  children: [
                    for (final item in items)
                      NeedsRow(
                        item: item,
                        isOpen:
                            openThread == (item.project, item.work) &&
                            (item.questionId == null ||
                                item.questionId == openQuestion),
                        onOpen: () => onOpen(item),
                        onWatch: item.isQuestion
                            ? watch?.linkFor(item.by)
                            : null,
                      ),
                  ],
                ),
        ),
      ],
    );
  }
}

class NeedsRow extends StatelessWidget {
  const NeedsRow({
    super.key,
    required this.item,
    required this.isOpen,
    required this.onOpen,
    this.onWatch,
  });

  final NeedsItem item;
  final bool isOpen;
  final VoidCallback onOpen;
  final VoidCallback? onWatch;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final speaker = item.isQuestion ? Speaker.plume : Speaker.aerie;
    final name = item.isQuestion ? item.by : aerieName;
    final design = item.design;
    final id =
        item.questionId ??
        (design == null
            ? 'proposal-${item.work}-${item.atMillis}'
            : 'design-${item.work}-$design');
    return Container(
      key: Key('needs-$id'),
      decoration: BoxDecoration(
        color: colors.attention.withValues(alpha: 0.08),
        border: Border(left: BorderSide(color: colors.attention, width: 3)),
      ),
      padding: const EdgeInsets.fromLTRB(17, 10, 20, 10),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Face(speaker: speaker, plume: name),
          const SizedBox(width: faceGap),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      name,
                      style: TextStyle(
                        color: colors.text,
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    Text(
                      item.clock,
                      style: TextStyle(color: colors.textMuted, fontSize: 12),
                    ),
                    Text(
                      '${item.projectTitle}, ${item.workLabel}',
                      key: Key('needs-where-$id'),
                      style: TextStyle(
                        color: colors.attention,
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    switch (onWatch) {
                      final watch? => WatchItLink(
                        key: Key('needs-watch-$id'),
                        onTap: watch,
                      ),
                      _ => const SizedBox.shrink(),
                    },
                  ],
                ),
                const SizedBox(height: 2),
                Text(
                  item.text,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 15,
                    height: 1.45,
                  ),
                ),
                const SizedBox(height: 4),
                InkWell(
                  key: Key('needs-open-$id'),
                  focusColor: colors.focus.withValues(alpha: 0.25),
                  borderRadius: BorderRadius.circular(6),
                  onTap: onOpen,
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 4,
                    ),
                    decoration: BoxDecoration(
                      color: isOpen ? colors.raised : null,
                      borderRadius: BorderRadius.circular(6),
                    ),
                    child: Wrap(
                      spacing: 10,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        Text(
                          item.isQuestion
                              ? 'Answer in thread'
                              : item.design != null
                              ? 'Sign off in thread'
                              : 'Review in thread',
                          style: TextStyle(
                            color: colors.accent,
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        Text(
                          item.workLabel,
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 13,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
