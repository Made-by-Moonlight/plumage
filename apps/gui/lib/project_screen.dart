import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';
import 'markdown_text.dart';

typedef ProjectList = ({
  List<ProjectSummaryDto>? projects,
  ProjectFailure? failure,
});
typedef ProjectRead = ({ProjectDto? project, ProjectFailure? failure});
typedef ProjectStarted = ({
  ProjectSummaryDto? project,
  ProjectFailure? failure,
});

typedef ProjectArchived = ({List<String> waiting, ProjectFailure? failure});

abstract interface class ProjectDesk {
  Future<ProjectList> list({bool archived = false});
  Future<ProjectRead> read(
    String project, {
    String? only,
    bool archived = false,
  });
  Future<ProjectArchived> archive(
    String project,
    List<String> work, {
    bool anyway = false,
  });
  Future<ProjectFailure?> restore(String project, List<String> work);
  Future<ProjectStarted> start(String title);
  Future<ProjectFailure?> say(String project, String work, String text);
  Future<ProjectFailure?> removeWork(String project, String work);
  Future<ProjectFailure?> removeProject(String project);
}

String projectFailureMessage(ProjectFailure failure) =>
    switch (failure.problem) {
      ProjectProblem.runtimeUnavailable =>
        'Plumage could not start its network runtime.',
      ProjectProblem.badInput =>
        'Not sent: the text is empty, too long or holds characters that '
            'cannot be kept.',
      ProjectProblem.unknownProject => 'The server does not know this project.',
      ProjectProblem.unknownWork =>
        'The server does not know this piece of work.',
      ProjectProblem.brainRefused =>
        'Nothing was removed: the decisions could not be kept in the brain '
            'first. No repo has merged work yet.',
      ProjectProblem.serverUnreachable =>
        'The server cannot be reached; try again once it can.',
      ProjectProblem.boardUnavailable =>
        'The server cannot reach its board database; try again later.',
      ProjectProblem.serverMisbehaved =>
        'The server answered in a way this app does not understand.',
    };

class ProjectScreen extends StatefulWidget {
  const ProjectScreen({
    super.key,
    required this.desk,
    required this.revision,
    required this.failure,
  });

  final ProjectDesk desk;
  final int revision;
  final BoardFailure? failure;

  @override
  State<ProjectScreen> createState() => _ProjectScreenState();
}

class _ProjectScreenState extends State<ProjectScreen> {
  final TextEditingController typed = TextEditingController();
  List<ProjectSummaryDto> projects = const [];
  ProjectDto? chat;
  String? projectId;
  String? only;
  bool showArchived = false;
  bool isPicking = false;
  Set<String> picked = {};
  List<String> asking = const [];
  bool isStarting = false;
  bool isBusy = false;
  ProjectFailure? refused;

  @override
  void initState() {
    super.initState();
    unawaited(refresh());
  }

  @override
  void didUpdateWidget(ProjectScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.revision != widget.revision) {
      unawaited(refresh());
    }
  }

  @override
  void dispose() {
    typed.dispose();
    super.dispose();
  }

  ProjectSummaryDto? get shown {
    for (final project in projects) {
      if (project.id == projectId) {
        return project;
      }
    }
    return isStarting ? null : projects.firstOrNull;
  }

  Future<void> refresh() async {
    final listed = await widget.desk.list(archived: showArchived);
    final all = listed.projects;
    if (!mounted) {
      return;
    }
    if (all == null) {
      setState(() => refused = listed.failure);
      return;
    }
    setState(() {
      projects = all;
      refused = listed.failure;
    });
    final current = shown;
    if (current == null) {
      setState(() => chat = null);
      return;
    }
    final read = await widget.desk.read(
      current.id,
      only: only,
      archived: showArchived,
    );
    if (mounted && current.id == shown?.id) {
      setState(() {
        chat = read.project;
        refused = read.failure;
      });
    }
  }

  Future<void> choose(String project, {String? work}) async {
    setState(() {
      projectId = project;
      only = work;
      isStarting = false;
      chat = null;
      refused = null;
      asking = const [];
      picked = {};
      isPicking = false;
    });
    await refresh();
  }

  Future<void> toggleArchived() async {
    setState(() {
      showArchived = !showArchived;
      only = null;
      asking = const [];
      picked = {};
      isPicking = false;
    });
    await refresh();
  }

  void togglePicking() => setState(() {
    isPicking = !isPicking;
    picked = {};
    asking = const [];
  });

  void pick(String work) => setState(() {
    picked = picked.contains(work)
        ? ({...picked}..remove(work))
        : {...picked, work};
    asking = const [];
  });

  void beginNew() => setState(() {
    isStarting = true;
    projectId = null;
    only = null;
    chat = null;
    refused = null;
    asking = const [];
    picked = {};
    isPicking = false;
  });

  Future<void> run(Future<ProjectFailure?> Function() call) async {
    setState(() {
      isBusy = true;
      refused = null;
    });
    final failure = await call();
    if (!mounted) {
      return;
    }
    setState(() {
      isBusy = false;
      refused = failure;
    });
    if (failure == null) {
      await refresh();
    }
  }

  String? targetWork(ProjectDto current) {
    final filtered = only;
    if (filtered != null) {
      final work = current.open.where((work) => work.id == filtered);
      return work.any((work) => work.archived) ? null : filtered;
    }
    for (final message in current.messages.reversed) {
      if (writable(current).any((work) => work.id == message.work)) {
        return message.work;
      }
    }
    return writable(current).firstOrNull?.id;
  }

  Iterable<WorkDto> writable(ProjectDto current) =>
      current.open.where((work) => !work.archived);

  Future<void> send() async {
    final text = typed.text.trim();
    if (text.isEmpty || isBusy) {
      return;
    }
    if (isStarting) {
      setState(() {
        isBusy = true;
        refused = null;
      });
      final started = await widget.desk.start(text);
      if (!mounted) {
        return;
      }
      setState(() => isBusy = false);
      final project = started.project;
      if (project == null) {
        setState(() => refused = started.failure);
        return;
      }
      typed.clear();
      await choose(project.id);
      return;
    }
    final current = chat;
    final work = current == null ? null : targetWork(current);
    if (current == null || work == null) {
      return;
    }
    await run(() => widget.desk.say(current.id, work, text));
    if (refused == null && mounted) {
      typed.clear();
    }
  }

  Future<void> removeWork(ProjectDto current, String work) async {
    final failure = await removeThen(
      () => widget.desk.removeWork(current.id, work),
      () => only = null,
    );
    if (failure == null && mounted) {
      await refresh();
    }
  }

  Future<void> archive(
    ProjectDto current,
    List<String> work, {
    bool anyway = false,
  }) async {
    setState(() {
      isBusy = true;
      refused = null;
    });
    final archived = await widget.desk.archive(
      current.id,
      work,
      anyway: anyway,
    );
    if (!mounted) {
      return;
    }
    setState(() {
      isBusy = false;
      refused = archived.failure;
      asking = archived.waiting;
      if (archived.failure == null && archived.waiting.isEmpty) {
        only = null;
        isPicking = false;
        picked = {};
      }
    });
    if (archived.failure == null && archived.waiting.isEmpty) {
      await refresh();
    }
  }

  Future<void> restore(ProjectDto current, List<String> work) async {
    setState(() {
      isBusy = true;
      refused = null;
    });
    final failure = await widget.desk.restore(current.id, work);
    if (!mounted) {
      return;
    }
    setState(() {
      isBusy = false;
      refused = failure;
      if (failure == null) {
        isPicking = false;
        picked = {};
      }
    });
    if (failure == null) {
      await refresh();
    }
  }

  Future<void> removeProject(ProjectDto current) async {
    final failure = await removeThen(
      () => widget.desk.removeProject(current.id),
      () {
        projectId = null;
        only = null;
        chat = null;
      },
    );
    if (failure == null && mounted) {
      await refresh();
    }
  }

  Future<ProjectFailure?> removeThen(
    Future<ProjectFailure?> Function() call,
    void Function() afterwards,
  ) async {
    setState(() {
      isBusy = true;
      refused = null;
    });
    final failure = await call();
    if (!mounted) {
      return failure;
    }
    setState(() {
      isBusy = false;
      refused = failure;
      if (failure == null) {
        afterwards();
      }
    });
    return failure;
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ProjectsList(
          projects: projects,
          selected: isStarting ? null : shown?.id,
          only: only,
          isStarting: isStarting,
          isPicking: isPicking,
          picked: picked,
          onNew: beginNew,
          onChoose: choose,
          onPick: pick,
        ),
        VerticalDivider(width: 1, color: colors.line),
        Expanded(
          child: ChatPane(
            chat: chat,
            isStarting: isStarting,
            only: only,
            refused: refused,
            failure: widget.failure,
            isBusy: isBusy,
            typed: typed,
            target: chat == null ? null : targetWork(chat!),
            onWholeChat: () => unawaited(choose(chat!.id)),
            onWork: (work) => unawaited(choose(chat!.id, work: work)),
            showArchived: showArchived,
            isPicking: isPicking,
            picked: picked,
            asking: asking,
            onToggleArchived: () => unawaited(toggleArchived()),
            onTogglePicking: togglePicking,
            onArchive: (work) => unawaited(archive(chat!, work)),
            onArchiveAnyway: (work) =>
                unawaited(archive(chat!, work, anyway: true)),
            onKeep: () => setState(() => asking = const []),
            onRestore: (work) => unawaited(restore(chat!, work)),
            onRemoveWork: (work) => unawaited(removeWork(chat!, work)),
            onRemoveProject: () => unawaited(removeProject(chat!)),
            onSend: () => unawaited(send()),
          ),
        ),
      ],
    );
  }
}

class ProjectsList extends StatelessWidget {
  const ProjectsList({
    super.key,
    required this.projects,
    required this.selected,
    required this.only,
    required this.isStarting,
    required this.isPicking,
    required this.picked,
    required this.onNew,
    required this.onChoose,
    required this.onPick,
  });

  final List<ProjectSummaryDto> projects;
  final String? selected;
  final String? only;
  final bool isStarting;
  final bool isPicking;
  final Set<String> picked;
  final VoidCallback onNew;
  final void Function(String project, {String? work}) onChoose;
  final void Function(String work) onPick;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      width: 260,
      color: colors.panel,
      child: ListView(
        padding: const EdgeInsets.all(12),
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'Projects',
                  style: TextStyle(
                    color: colors.textMuted,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              OutlinedButton(
                key: const Key('new-project'),
                onPressed: onNew,
                child: const Text('New'),
              ),
            ],
          ),
          const SizedBox(height: 8),
          for (final project in projects) ...[
            InkWell(
              key: Key('project-${project.id}'),
              borderRadius: BorderRadius.circular(8),
              onTap: () => onChoose(project.id),
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
                decoration: BoxDecoration(
                  color: project.id == selected && only == null && !isStarting
                      ? colors.raised
                      : null,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  project.title,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ),
            for (final work in project.open)
              InkWell(
                key: Key('work-${work.id}'),
                borderRadius: BorderRadius.circular(8),
                onTap: () => isPicking && project.id == selected
                    ? onPick(work.id)
                    : onChoose(project.id, work: work.id),
                child: Container(
                  padding: const EdgeInsets.fromLTRB(20, 6, 8, 6),
                  decoration: BoxDecoration(
                    color: project.id == selected && only == work.id
                        ? colors.raised
                        : null,
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Row(
                    children: [
                      if (isPicking && project.id == selected)
                        Padding(
                          padding: const EdgeInsets.only(right: 6),
                          child: Icon(
                            picked.contains(work.id)
                                ? Icons.check_box
                                : Icons.check_box_outline_blank,
                            key: Key('pick-${work.id}'),
                            size: 16,
                            color: colors.text2,
                          ),
                        ),
                      Expanded(
                        child: Text(
                          work.archived
                              ? '${work.label} (archived)'
                              : work.label,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            color: work.archived
                                ? colors.textMuted
                                : colors.text2,
                            fontSize: 13,
                          ),
                        ),
                      ),
                      if (work.waiting != null)
                        Semantics(
                          label: 'A question waits',
                          child: Container(
                            width: 8,
                            height: 8,
                            decoration: BoxDecoration(
                              color: colors.attention,
                              shape: BoxShape.circle,
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            const SizedBox(height: 8),
          ],
        ],
      ),
    );
  }
}

class ChatPane extends StatelessWidget {
  const ChatPane({
    super.key,
    required this.chat,
    required this.isStarting,
    required this.only,
    required this.refused,
    required this.failure,
    required this.isBusy,
    required this.typed,
    required this.target,
    required this.showArchived,
    required this.isPicking,
    required this.picked,
    required this.asking,
    required this.onToggleArchived,
    required this.onTogglePicking,
    required this.onArchive,
    required this.onArchiveAnyway,
    required this.onKeep,
    required this.onRestore,
    required this.onWholeChat,
    required this.onWork,
    required this.onRemoveWork,
    required this.onRemoveProject,
    required this.onSend,
  });

  final ProjectDto? chat;
  final bool isStarting;
  final String? only;
  final ProjectFailure? refused;
  final BoardFailure? failure;
  final bool isBusy;
  final TextEditingController typed;
  final String? target;
  final bool showArchived;
  final bool isPicking;
  final Set<String> picked;
  final List<String> asking;
  final VoidCallback onToggleArchived;
  final VoidCallback onTogglePicking;
  final void Function(List<String> work) onArchive;
  final void Function(List<String> work) onArchiveAnyway;
  final VoidCallback onKeep;
  final void Function(List<String> work) onRestore;
  final VoidCallback onWholeChat;
  final void Function(String work) onWork;
  final void Function(String work) onRemoveWork;
  final VoidCallback onRemoveProject;
  final VoidCallback onSend;

  String? labelOf(ProjectDto current, String work) {
    for (final open in current.open) {
      if (open.id == work) {
        return open.label;
      }
    }
    return null;
  }

  bool isArchived(ProjectDto current, String work) =>
      current.open.any((open) => open.id == work && open.archived);

  List<Widget> headerActions(ProjectDto current) {
    if (isPicking) {
      final chosen = picked.toList();
      final back =
          chosen.isNotEmpty &&
          chosen.every((work) => isArchived(current, work));
      return [
        Text('${chosen.length} selected', style: const TextStyle(fontSize: 13)),
        TextButton(
          key: const Key('archive-picked'),
          onPressed: chosen.isEmpty
              ? null
              : () => back ? onRestore(chosen) : onArchive(chosen),
          child: Text(back ? 'Bring back' : 'Archive'),
        ),
        TextButton(
          key: const Key('stop-picking'),
          onPressed: onTogglePicking,
          child: const Text('Cancel'),
        ),
      ];
    }
    if (only case final work?) {
      return [
        if (isArchived(current, work))
          TextButton(
            key: const Key('restore-work'),
            onPressed: () => onRestore([work]),
            child: const Text('Bring back'),
          )
        else
          TextButton(
            key: const Key('archive-work'),
            onPressed: () => onArchive([work]),
            child: const Text('Archive'),
          ),
        TextButton(
          onPressed: () => onRemoveWork(work),
          child: const Text('Remove'),
        ),
        TextButton(onPressed: onWholeChat, child: const Text('Whole chat ×')),
      ];
    }
    return [
      TextButton(
        key: const Key('toggle-archived'),
        onPressed: onToggleArchived,
        child: Text(showArchived ? 'Hide archived' : 'Show archived'),
      ),
      TextButton(
        key: const Key('pick-work'),
        onPressed: current.open.isEmpty ? null : onTogglePicking,
        child: const Text('Select work'),
      ),
      TextButton(
        onPressed: onRemoveProject,
        child: const Text('Remove project'),
      ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final current = chat;
    final failed = failure;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (current != null)
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
            decoration: BoxDecoration(
              border: Border(bottom: BorderSide(color: colors.line)),
            ),
            child: Wrap(
              crossAxisAlignment: WrapCrossAlignment.center,
              alignment: WrapAlignment.spaceBetween,
              children: [
                Text(
                  only == null
                      ? current.title
                      : 'Showing ${labelOf(current, only!) ?? only} only',
                  style: TextStyle(color: colors.text, fontSize: 14),
                ),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: headerActions(current),
                ),
              ],
            ),
          ),
        if (failed != null && current == null)
          Padding(
            padding: const EdgeInsets.all(20),
            child: Text(
              failureMessage(failed),
              style: TextStyle(color: colors.textMuted),
            ),
          ),
        Expanded(
          child: isStarting
              ? Padding(
                  padding: const EdgeInsets.all(20),
                  child: Text(
                    'What are you working on? Tell me about it and the '
                    'project takes its name from your first message.',
                    style: TextStyle(color: colors.text2, fontSize: 15),
                  ),
                )
              : current == null
              ? const SizedBox.shrink()
              : Messages(chat: current, onWork: onWork),
        ),
        if (current != null && asking.isNotEmpty)
          Container(
            key: const Key('archive-warning'),
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
            child: Wrap(
              crossAxisAlignment: WrapCrossAlignment.center,
              alignment: WrapAlignment.spaceBetween,
              children: [
                Text(
                  'A plume waits on you for '
                  '${asking.map((work) => labelOf(current, work) ?? work).join(', ')}. '
                  'Archive it anyway?',
                  style: TextStyle(color: colors.attention, fontSize: 13),
                ),
                TextButton(
                  key: const Key('archive-anyway'),
                  onPressed: () => onArchiveAnyway(
                    isPicking ? picked.toList() : [only ?? asking.first],
                  ),
                  child: const Text('Archive anyway'),
                ),
                TextButton(
                  key: const Key('keep-work'),
                  onPressed: onKeep,
                  child: const Text('Keep it'),
                ),
              ],
            ),
          ),
        if (current != null)
          for (final work in current.open)
            if (work.waiting != null &&
                !work.archived &&
                (only == null || only == work.id))
              AskLine(work: work),
        if (refused case final problem?)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
            child: Text(
              projectFailureMessage(problem),
              style: TextStyle(color: colors.attention, fontSize: 13),
            ),
          ),
        Composer(
          typed: typed,
          isBusy: isBusy,
          enabled: isStarting || target != null,
          hint: isStarting
              ? 'Say what the work is'
              : target == null
              ? current != null && only != null
                    ? 'Archived work: bring it back to write in it'
                    : 'No open work to write in'
              : 'Message, filed under ${labelOf(current!, target!) ?? target}',
          onSend: onSend,
        ),
      ],
    );
  }
}

class Messages extends StatelessWidget {
  const Messages({super.key, required this.chat, required this.onWork});

  final ProjectDto chat;
  final void Function(String work) onWork;

  String labelOf(String work) {
    for (final open in chat.open) {
      if (open.id == work) {
        return open.label;
      }
    }
    return work;
  }

  TextStyle caption(PlumageColors colors) => TextStyle(
    color: colors.textMuted,
    fontSize: 12,
    fontWeight: FontWeight.w600,
  );

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return ListView(
      padding: const EdgeInsets.all(20),
      children: [
        for (final message in chat.messages)
          Padding(
            padding: const EdgeInsets.only(bottom: 14),
            child: Align(
              alignment: message.isMe
                  ? Alignment.centerRight
                  : Alignment.centerLeft,
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 560),
                child: Container(
                  key: Key('message-${message.isMe ? 'me' : 'other'}'),
                  padding: message.isMe
                      ? const EdgeInsets.symmetric(horizontal: 12, vertical: 8)
                      : EdgeInsets.zero,
                  decoration: BoxDecoration(
                    color: message.isMe ? colors.raised : null,
                    borderRadius: BorderRadius.circular(12),
                  ),
                  child: Column(
                    crossAxisAlignment: message.isMe
                        ? CrossAxisAlignment.end
                        : CrossAxisAlignment.start,
                    children: [
                      Wrap(
                        children: [
                          Text(
                            message.isMe ? '' : '${message.by} · ',
                            style: caption(colors),
                          ),
                          InkWell(
                            key: Key('message-work-${message.work}'),
                            onTap: () => onWork(message.work),
                            child: Text(
                              labelOf(message.work),
                              style: caption(colors)
                                  .copyWith(color: colors.accent),
                            ),
                          ),
                          Text(' · ${message.ago}', style: caption(colors)),
                        ],
                      ),
                      const SizedBox(height: 2),
                      MarkdownText(
                        message.text,
                        style: TextStyle(
                          color: colors.text2,
                          fontSize: 15,
                          height: 1.5,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}

class AskLine extends StatefulWidget {
  const AskLine({super.key, required this.work});

  final WorkDto work;

  @override
  State<AskLine> createState() => _AskLineState();
}

class _AskLineState extends State<AskLine> {
  bool isUnfolded = false;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final work = widget.work;
    final waiting = work.waiting;
    if (waiting == null) {
      return const SizedBox.shrink();
    }
    final statement = waiting.statement;
    return Container(
      key: Key('ask-${work.id}'),
      margin: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
      padding: const EdgeInsets.only(left: 14),
      decoration: BoxDecoration(
        border: Border(left: BorderSide(color: colors.attention, width: 2)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            '${work.label} · waits for your answer',
            style: TextStyle(
              color: colors.textMuted,
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
          Row(
            children: [
              Expanded(
                child: Text(
                  statement.question,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: colors.text2, fontSize: 14),
                ),
              ),
              TextButton(
                key: Key('ask-more-${work.id}'),
                onPressed: () => setState(() => isUnfolded = !isUnfolded),
                child: Text(isUnfolded ? 'Less' : 'More'),
              ),
            ],
          ),
          if (isUnfolded) ...[
            Text(
              statement.whyItMatters,
              style: TextStyle(color: colors.text2, fontSize: 13),
            ),
            if (statement.facts.isNotEmpty)
              Text(
                statement.facts,
                style: TextStyle(color: colors.text2, fontSize: 13),
              ),
            for (final choice in statement.choices)
              Text(
                '${choice.text} → ${choice.leadsTo}',
                style: TextStyle(color: colors.text2, fontSize: 13),
              ),
          ],
        ],
      ),
    );
  }
}

class Composer extends StatelessWidget {
  const Composer({
    super.key,
    required this.typed,
    required this.isBusy,
    required this.enabled,
    required this.hint,
    required this.onSend,
  });

  final TextEditingController typed;
  final bool isBusy;
  final bool enabled;
  final String hint;
  final VoidCallback onSend;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Expanded(
            child: TextField(
              key: const Key('project-message'),
              controller: typed,
              enabled: enabled,
              onSubmitted: (_) => onSend(),
              style: TextStyle(color: colors.text, fontSize: 14),
              decoration: InputDecoration(
                hintText: hint,
                hintStyle: TextStyle(color: colors.textMuted),
                filled: true,
                fillColor: colors.raised,
                border: const OutlineInputBorder(),
              ),
            ),
          ),
          const SizedBox(width: 8),
          FilledButton(
            key: const Key('project-send'),
            onPressed: enabled && !isBusy ? onSend : null,
            child: const Text('Send'),
          ),
        ],
      ),
    );
  }
}
