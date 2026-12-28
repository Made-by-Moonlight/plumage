import 'dart:async';

import 'package:flutter/services.dart';
import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';
import 'image_sources.dart';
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
  Future<ProjectFailure?> say(
    String project,
    String? work,
    String text,
    List<ImageDto> images, {
    String? question,
  });
  Future<ProjectFailure?> checkImage(ImageDto image);
  Future<ProjectFailure?> removeWork(String project, String work);
  Future<ProjectFailure?> acceptProposal(String project, String proposal);
  Future<ProjectFailure?> discardProposal(String project, String proposal);
  Future<ProjectFailure?> removeProject(String project);
  Future<Set<String>> folded(String project);
  Future<void> fold(String project, String work, {required bool isFolded});
}

String projectFailureMessage(ProjectFailure failure) =>
    switch (failure.problem) {
      ProjectProblem.runtimeUnavailable =>
        'Plumage could not start its network runtime.',
      ProjectProblem.badInput =>
        'Not sent: the text is empty, too long or holds characters that '
            'cannot be kept.',
      ProjectProblem.notAnImage =>
        'Only PNG, JPEG, GIF and WebP pictures can be attached.',
      ProjectProblem.emptyImage => 'That picture file is empty.',
      ProjectProblem.imageTooLarge =>
        'That picture is too large: attach one of at most 5 MB.',
      ProjectProblem.tooManyImages => 'A message holds at most 4 pictures.',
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
      ProjectProblem.proposalGone =>
        'The designer no longer has this proposal; it may have been replaced.',
      ProjectProblem.proposalHandled =>
        'Someone already took this proposal or put it aside.',
      ProjectProblem.proposalRefused =>
        'The board refused the proposal: a name on it is taken or a repo is '
            'missing. Ask the designer to propose again.',
      ProjectProblem.serverMisbehaved =>
        'The server answered in a way this app does not understand.',
    };

const double threadBesideChat = 900;
const maxPictures = 4;
const picturesOnly = '(attached pictures)';

class Attachments {
  const Attachments({
    required this.images,
    required this.onAttach,
    required this.onPaste,
    required this.onDetach,
  });

  final List<ImageDto> images;
  final VoidCallback onAttach;
  final VoidCallback onPaste;
  final void Function(int index) onDetach;
}

const String otherQuestionsWork = 'other-questions';

class ProjectScreen extends StatefulWidget {
  const ProjectScreen({
    super.key,
    required this.desk,
    required this.revision,
    required this.failure,
    this.refresh,
    this.question,
    this.imageSources = const SystemImageSources(),
  });

  final ImageSources imageSources;
  final Duration? refresh;
  final String? question;
  final ProjectDesk desk;
  final int revision;
  final BoardFailure? failure;

  @override
  State<ProjectScreen> createState() => _ProjectScreenState();
}

List<String> threadRoots(ProjectDto chat) => [
  ...{for (final message in chat.messages) message.work},
];

WorkDto? threadOf(ProjectDto chat, String id) {
  for (final open in chat.open) {
    if (open.id == id) {
      return open;
    }
  }
  final said = [
    for (final message in chat.messages)
      if (message.work == id) message,
  ];
  if (said.isEmpty) {
    return null;
  }
  final last = said.last;
  return WorkDto(
    id: id,
    label: id,
    archived: false,
    waiting: const [],
    replies: said.length - 1,
    latestReply: said.length > 1
        ? LatestReplyDto(
            by: last.by,
            isMe: last.isMe,
            ago: last.ago,
            text: last.text,
          )
        : null,
  );
}

class _ProjectScreenState extends State<ProjectScreen> {
  final TextEditingController typed = TextEditingController();
  final Map<(String, String), TextEditingController> drafts = {};
  final Map<(String, String), String> openings = {};
  final Map<String, Set<String>> knownRoots = {};
  final Map<String, Set<String>> foldedThreads = {};
  String? openedAs;
  Map<String, int>? seen;
  List<ProjectSummaryDto> projects = const [];
  ProjectDto? chat;
  String? projectId;
  String? thread;
  bool showArchived = false;
  bool isPicking = false;
  Set<String> picked = {};
  List<String> asking = const [];
  bool isStarting = false;
  final Map<(String, String), List<ImageDto>> pictures = {};
  bool isBusy = false;
  ProjectFailure? refused;
  Timer? polling;
  String? seeking;
  String? focusedQuestion;

  @override
  void initState() {
    super.initState();
    seeking = widget.question;
    unawaited(refresh());
    final every = widget.refresh;
    if (every != null) {
      polling = Timer.periodic(every, (_) => unawaited(refresh()));
    }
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
    polling?.cancel();
    typed.dispose();
    for (final draft in drafts.values) {
      draft.dispose();
    }
    super.dispose();
  }

  (String, String) pictureKey({required bool inThread}) =>
      (shown?.id ?? '', inThread ? openWork?.id ?? '' : '');

  List<ImageDto> picturesIn({required bool inThread}) =>
      pictures[pictureKey(inThread: inThread)] ?? const [];

  void keepPictures(List<ImageDto> kept, {required bool inThread}) {
    final key = pictureKey(inThread: inThread);
    if (kept.isEmpty) {
      pictures.remove(key);
    } else {
      pictures[key] = kept;
    }
  }

  TextEditingController draftFor(String work) =>
      drafts.putIfAbsent((shown?.id ?? '', work), TextEditingController.new);

  String? openingOf(ProjectDto read, String work) {
    for (final message in read.messages) {
      if (message.work == work) {
        return message.text;
      }
    }
    return null;
  }

  void followThread(ProjectDto read) {
    final project = shown?.id ?? '';
    final roots = threadRoots(read);
    final present = {...roots, for (final work in read.open) work.id};
    final known = knownRoots[project] ?? const <String>{};
    final claimed = <String>{};
    for (final entry in [...openings.entries]) {
      final (owner, id) = entry.key;
      if (owner != project || present.contains(id)) {
        continue;
      }
      final renamed = roots
          .where(
            (root) =>
                !known.contains(root) &&
                !claimed.contains(root) &&
                openingOf(read, root) == entry.value,
          )
          .firstOrNull;
      if (renamed == null) {
        continue;
      }
      claimed.add(renamed);
      openings.remove(entry.key);
      final carried = pictures.remove(entry.key);
      if (carried != null) {
        pictures[(project, renamed)] = carried;
      }
      final draft = drafts.remove(entry.key);
      if (draft != null) {
        drafts[(project, renamed)]?.dispose();
        drafts[(project, renamed)] = draft;
      }
      if (thread == id) {
        thread = renamed;
      }
    }
    openings.removeWhere(
      (key, _) => key.$1 == project && !present.contains(key.$2),
    );
    for (final root in roots) {
      if (root.startsWith('unfiled-')) {
        openings[(project, root)] = openingOf(read, root) ?? '';
      }
    }
    knownRoots[project] = roots.toSet();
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
      final target = seeking;
      seeking = null;
      if (target != null) {
        gotoQuestion(all, target);
      }
    });
    final current = shown;
    if (current == null) {
      setState(() => chat = null);
      return;
    }
    final read = await widget.desk.read(current.id, archived: showArchived);
    if (!foldedThreads.containsKey(current.id)) {
      final kept = await widget.desk.folded(current.id);
      foldedThreads.putIfAbsent(current.id, () => kept);
    }
    if (mounted && current.id == shown?.id) {
      setState(() {
        chat = read.project;
        refused = read.failure;
        if (read.project != null) {
          followThread(read.project!);
        }
        noteSeen(read.project);
      });
    }
  }

  void gotoQuestion(List<ProjectSummaryDto> all, String question) {
    for (final project in all) {
      for (final work in project.open) {
        if (work.waiting.any((waiting) => waiting.questionId == question)) {
          projectId = project.id;
          thread = work.id;
          openedAs = work.id;
          focusedQuestion = question;
          isStarting = false;
          return;
        }
      }
    }
  }

  Set<String> get folded => foldedThreads[shown?.id] ?? const {};

  void foldThread(String work) {
    final project = shown?.id;
    if (project == null) {
      return;
    }
    final isFolded = !folded.contains(work);
    setState(() {
      final now = {...folded};
      if (isFolded) {
        now.add(work);
      } else {
        now.remove(work);
      }
      foldedThreads[project] = now;
    });
    unawaited(widget.desk.fold(project, work, isFolded: isFolded));
  }

  void noteSeen(ProjectDto? read) {
    if (read == null) {
      return;
    }
    final known = seen;
    final next = <String, int>{
      for (final work in read.open)
        work.id: work.id == thread
            ? work.replies
            : known?[work.id] ??
                  (known == null || work.archived ? work.replies : 0),
    };
    seen = next;
  }

  Map<String, int> get unseen {
    final known = seen;
    final current = chat;
    if (known == null || current == null) {
      return const {};
    }
    return {
      for (final work in current.open)
        if (work.replies > (known[work.id] ?? work.replies))
          work.id: work.replies - (known[work.id] ?? work.replies),
    };
  }

  WorkDto? get openWork {
    final current = chat;
    if (current == null) {
      return null;
    }
    final id = thread;
    return id == null ? null : threadOf(current, id);
  }

  Future<void> choose(String project, {String? work}) async {
    final sameProject = project == shown?.id && !isStarting;
    setState(() {
      projectId = project;
      thread = work;
      openedAs = work;
      focusedQuestion = null;
      seen = sameProject ? seen : null;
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
      thread = null;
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
    thread = null;
    seen = null;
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

  Future<void> reply(String work) async {
    setState(() {
      thread = work;
      openedAs = work;
      focusedQuestion = null;
      refused = null;
      asking = const [];
      seen = {...?seen, work: openReplies(work)};
    });
  }

  int openReplies(String work) {
    final current = chat;
    return current == null ? 0 : threadOf(current, work)?.replies ?? 0;
  }

  void closeThread() => setState(() {
    thread = null;
    openedAs = null;
    focusedQuestion = null;
    refused = null;
    asking = const [];
  });

  Future<void> send() async {
    final text = typed.text.trim();
    final toSend = isStarting
        ? const <ImageDto>[]
        : picturesIn(inThread: false);
    if ((text.isEmpty && toSend.isEmpty) || isBusy) {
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
    if (current == null) {
      return;
    }
    await run(() => widget.desk.say(current.id, null, text, toSend));
    if (refused == null && mounted) {
      typed.clear();
      setState(() => keepPictures(const [], inThread: false));
    }
  }

  Future<void> attach(
    Future<List<ImageDto>> Function() find, {
    required bool inThread,
  }) async {
    final found = await find();
    if (!mounted || found.isEmpty) {
      return;
    }
    ProjectFailure? failure;
    final kept = [...picturesIn(inThread: inThread)];
    for (final image in found) {
      failure = await widget.desk.checkImage(image);
      if (failure != null) {
        break;
      }
      if (kept.length >= maxPictures) {
        failure = const ProjectFailure(problem: ProjectProblem.tooManyImages);
        break;
      }
      kept.add(image);
    }
    if (!mounted) {
      return;
    }
    setState(() {
      keepPictures(kept, inThread: inThread);
      refused = failure;
    });
  }

  void detach(int index, {required bool inThread}) => setState(() {
    final from = picturesIn(inThread: inThread);
    final kept = [
      for (var i = 0; i < from.length; i++)
        if (i != index) from[i],
    ];
    keepPictures(kept, inThread: inThread);
    refused = null;
  });

  Attachments attachments({required bool inThread}) => Attachments(
    images: picturesIn(inThread: inThread),
    onAttach: () =>
        unawaited(attach(widget.imageSources.pick, inThread: inThread)),
    onPaste: () =>
        unawaited(attach(widget.imageSources.paste, inThread: inThread)),
    onDetach: (index) => detach(index, inThread: inThread),
  );

  Future<void> sendInThread() async {
    final current = chat;
    final work = openWork;
    if (current == null || work == null) {
      return;
    }
    final draft = draftFor(work.id);
    final text = draft.text.trim();
    final toSend = picturesIn(inThread: true);
    if ((text.isEmpty && toSend.isEmpty) || isBusy) {
      return;
    }
    await run(
      () => widget.desk.say(
        current.id,
        work.id,
        text,
        toSend,
        question: work.waiting.any((q) => q.questionId == focusedQuestion)
            ? focusedQuestion
            : null,
      ),
    );
    if (refused == null && mounted) {
      draft.clear();
      setState(() => keepPictures(const [], inThread: true));
    }
  }

  Future<void> acceptProposal(ProjectDto current, String proposal) =>
      run(() => widget.desk.acceptProposal(current.id, proposal));

  Future<void> discardProposal(ProjectDto current, String proposal) =>
      run(() => widget.desk.discardProposal(current.id, proposal));

  Future<void> removeWork(ProjectDto current, String work) async {
    final failure = await removeThen(
      () => widget.desk.removeWork(current.id, work),
      () {
        thread = null;
        asking = const [];
      },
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
        thread = null;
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
        thread = null;
        chat = null;
        asking = const [];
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

  final GlobalKey chatKey = GlobalKey();

  Widget chatPane() => KeyedSubtree(
    key: chatKey,
    child: ChatPane(
      chat: chat,
      isStarting: isStarting,
      openThread: thread,
      refused: refused,
      failure: widget.failure,
      isBusy: isBusy,
      typed: typed,
      attachments: isStarting ? null : attachments(inThread: false),
      unseen: unseen,
      showArchived: showArchived,
      isPicking: isPicking,
      picked: picked,
      asking: asking,
      onToggleArchived: () => unawaited(toggleArchived()),
      onTogglePicking: togglePicking,
      onArchive: (work) => unawaited(archive(chat!, work)),
      onArchiveAnyway: (work) => unawaited(archive(chat!, work, anyway: true)),
      onKeep: () => setState(() => asking = const []),
      onRestore: (work) => unawaited(restore(chat!, work)),
      onReply: (work) => unawaited(reply(work)),
      folded: folded,
      onFold: foldThread,
      onRemoveProject: () => unawaited(removeProject(chat!)),
      onSend: () => unawaited(send()),
    ),
  );

  Widget threadPane(ProjectDto current, WorkDto work, {required bool alone}) =>
      ThreadPane(
        key: ValueKey<String>(openedAs ?? work.id),
        chat: current,
        work: work,
        isBusy: isBusy,
        typed: draftFor(work.id),
        attachments: attachments(inThread: true),
        refused: alone ? refused : null,
        asking: isPicking ? const [] : asking,
        onKeep: () => setState(() => asking = const []),
        onArchiveAnyway: () =>
            unawaited(archive(current, [work.id], anyway: true)),
        onBack: closeThread,
        onArchive: () => unawaited(archive(current, [work.id])),
        onRestore: () => unawaited(restore(current, [work.id])),
        onRemove: () => unawaited(removeWork(current, work.id)),
        onSend: () => unawaited(sendInThread()),
        onAcceptProposal: (proposal) =>
            unawaited(acceptProposal(current, proposal)),
        onDiscardProposal: (proposal) =>
            unawaited(discardProposal(current, proposal)),
        onWork: (work) => unawaited(reply(work)),
        focused: focusedQuestion,
      );

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ProjectsList(
          projects: projects,
          selected: isStarting ? null : shown?.id,
          only: thread,
          isStarting: isStarting,
          isPicking: isPicking,
          picked: picked,
          onNew: beginNew,
          onChoose: choose,
          onPick: pick,
        ),
        VerticalDivider(width: 1, color: colors.line),
        Expanded(
          child: LayoutBuilder(
            builder: (context, box) {
              final current = chat;
              final work = openWork;
              if (current == null || work == null) {
                return chatPane();
              }
              if (box.maxWidth < threadBesideChat) {
                return threadPane(current, work, alone: true);
              }
              return Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: chatPane()),
                  VerticalDivider(width: 1, color: colors.line),
                  SizedBox(
                    width: 420,
                    child: threadPane(current, work, alone: false),
                  ),
                ],
              );
            },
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
                onTap: () =>
                    isPicking &&
                        project.id == selected &&
                        work.id != otherQuestionsWork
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
                      if (isPicking &&
                          project.id == selected &&
                          work.id != otherQuestionsWork)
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
                      if (work.waiting.isNotEmpty)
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
    required this.openThread,
    required this.refused,
    required this.failure,
    required this.isBusy,
    required this.typed,
    required this.attachments,
    required this.unseen,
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
    required this.onReply,
    required this.folded,
    required this.onFold,
    required this.onRemoveProject,
    required this.onSend,
  });

  final ProjectDto? chat;
  final bool isStarting;
  final String? openThread;
  final ProjectFailure? refused;
  final BoardFailure? failure;
  final bool isBusy;
  final TextEditingController typed;
  final Attachments? attachments;
  final Map<String, int> unseen;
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
  final void Function(String work) onReply;
  final Set<String> folded;
  final void Function(String work) onFold;
  final VoidCallback onRemoveProject;
  final VoidCallback onSend;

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
                  current.title,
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
              : Threads(
                  chat: current,
                  openThread: openThread,
                  unseen: unseen,
                  folded: folded,
                  onFold: onFold,
                  onReply: onReply,
                ),
        ),
        if (current != null &&
            asking.isNotEmpty &&
            (openThread == null || isPicking))
          ArchiveWarning(
            asking: asking,
            labels: {for (final open in current.open) open.id: open.label},
            onArchiveAnyway: () => onArchiveAnyway(
              isPicking ? picked.toList() : [openThread ?? asking.first],
            ),
            onKeep: onKeep,
          ),
        if (current != null)
          for (final work in current.open)
            if (!work.archived && work.id != openThread)
              for (final waiting in work.waiting)
                AskLine(work: work, waiting: waiting),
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
          attachments: attachments,
          isBusy: isBusy,
          enabled: true,
          hint: isStarting
              ? 'Say what the work is'
              : 'New thread: what you write here starts a new thread',
          onSend: onSend,
        ),
      ],
    );
  }
}

class Threads extends StatelessWidget {
  const Threads({
    super.key,
    required this.chat,
    required this.openThread,
    required this.unseen,
    required this.folded,
    required this.onFold,
    required this.onReply,
  });

  final ProjectDto chat;
  final String? openThread;
  final Map<String, int> unseen;
  final Set<String> folded;
  final void Function(String work) onFold;
  final void Function(String work) onReply;

  WorkDto? workOf(String id) => threadOf(chat, id);

  bool needsYou(WorkDto? work, String id) =>
      (work?.waiting.isNotEmpty ?? false) ||
      chat.messages.any(
        (message) => message.work == id && message.proposals.isNotEmpty,
      );

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final started = <String>{};
    return NoticeAbove(
      notice: chat.notice,
      child: NewestInView(
        count: chat.messages.length,
        builder: (controller) => ListView(
          controller: controller,
          padding: const EdgeInsets.all(20),
          children: [
            for (final message in chat.messages)
              if (started.add(message.work))
                ThreadCard(
                  message: message,
                  work: workOf(message.work),
                  isOpen: openThread == message.work,
                  isFolded: folded.contains(message.work),
                  count: chat.messages
                      .where((other) => other.work == message.work)
                      .length,
                  onFold: () => onFold(message.work),
                  isNew: unseen[message.work] ?? 0,
                  needsYou: needsYou(workOf(message.work), message.work),
                  colors: colors,
                  onReply: () => onReply(message.work),
                ),
          ],
        ),
      ),
    );
  }
}

class ThreadCard extends StatelessWidget {
  const ThreadCard({
    super.key,
    required this.message,
    required this.work,
    required this.isOpen,
    required this.isFolded,
    required this.count,
    required this.onFold,
    required this.isNew,
    required this.needsYou,
    required this.colors,
    required this.onReply,
  });

  final ChatMessageDto message;
  final WorkDto? work;
  final bool isOpen;
  final bool isFolded;
  final int count;
  final VoidCallback onFold;
  final int isNew;
  final bool needsYou;
  final PlumageColors colors;
  final VoidCallback onReply;

  @override
  Widget build(BuildContext context) {
    final id = message.work;
    final replies = work?.replies ?? 0;
    final latest = work?.latestReply;
    final caption = TextStyle(
      color: colors.textMuted,
      fontSize: 12,
      fontWeight: FontWeight.w600,
    );
    return Padding(
      padding: const EdgeInsets.only(bottom: 14),
      child: Container(
        key: Key('thread-$id'),
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
          color: isOpen ? colors.raised : null,
          border: Border.all(
            color: needsYou ? colors.attention : colors.line,
            width: needsYou ? 2 : 1,
          ),
          borderRadius: BorderRadius.circular(12),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                IconButton(
                  key: Key('thread-fold-$id'),
                  tooltip: isFolded ? 'Expand thread' : 'Collapse thread',
                  visualDensity: VisualDensity.compact,
                  icon: Icon(
                    isFolded ? Icons.chevron_right : Icons.expand_more,
                    size: 20,
                  ),
                  onPressed: onFold,
                ),
                Expanded(
                  child: Wrap(
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        work?.label ?? id,
                        key: Key('thread-title-$id'),
                        style: TextStyle(
                          color: colors.accent,
                          fontSize: 14,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      Text(
                        isFolded
                            ? ' · ${count == 1 ? '1 message' : '$count messages'}'
                            : ' · ${message.isMe ? '' : '${message.by} · '}'
                                  '${message.ago}',
                        key: Key('thread-count-$id'),
                        style: caption,
                      ),
                    ],
                  ),
                ),
              ],
            ),
            if (work?.designer case final designer?)
              TypingIndicator(
                key: Key('thread-typing-$id'),
                designer: designer,
                colors: colors,
              ),
            if (!isFolded) ...[
              const SizedBox(height: 4),
              if (message.images.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(bottom: 6),
                  child: Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (var i = 0; i < message.images.length; i++)
                        PictureView(
                          key: Key('thread-picture-$id-$i'),
                          image: message.images[i],
                          size: 200,
                        ),
                    ],
                  ),
                ),
              if (message.text != picturesOnly)
                MarkdownText(
                  message.text,
                  style: TextStyle(
                    color: colors.text2,
                    fontSize: 15,
                    height: 1.5,
                  ),
                ),
              const SizedBox(height: 8),
              Wrap(
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: 8,
                children: [
                  Text(
                    replies == 1 ? '1 reply' : '$replies replies',
                    key: Key('thread-replies-$id'),
                    style: caption,
                  ),
                  if (isNew > 0)
                    Text(
                      '$isNew new',
                      key: Key('thread-new-$id'),
                      style: TextStyle(
                        color: colors.accent,
                        fontSize: 12,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  if (needsYou)
                    Text(
                      (work?.waiting.isNotEmpty ?? false)
                          ? 'Question waits for you'
                          : 'Proposal waits for you',
                      key: Key('thread-attention-$id'),
                      style: TextStyle(
                        color: colors.attention,
                        fontSize: 12,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  TextButton(
                    key: Key('reply-$id'),
                    onPressed: onReply,
                    child: const Text('Reply'),
                  ),
                ],
              ),
              if (latest != null)
                Text(
                  'Latest: ${latest.isMe ? 'you' : latest.by} · ${latest.ago}: '
                  '${latest.text.replaceAll('\n', ' ')}',
                  key: Key('thread-latest-$id'),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: colors.text2, fontSize: 13),
                ),
            ],
          ],
        ),
      ),
    );
  }
}

class TypingIndicator extends StatelessWidget {
  const TypingIndicator({
    super.key,
    required this.designer,
    required this.colors,
  });

  final String designer;
  final PlumageColors colors;

  @override
  Widget build(BuildContext context) {
    return Text(
      '$designer is typing…',
      style: TextStyle(
        color: colors.textMuted,
        fontSize: 12,
        fontStyle: FontStyle.italic,
      ),
    );
  }
}

class ThreadPane extends StatelessWidget {
  const ThreadPane({
    super.key,
    required this.chat,
    required this.work,
    required this.isBusy,
    required this.typed,
    required this.attachments,
    required this.refused,
    required this.asking,
    required this.onKeep,
    required this.onArchiveAnyway,
    required this.onBack,
    required this.onArchive,
    required this.onRestore,
    required this.onRemove,
    required this.onSend,
    required this.onAcceptProposal,
    required this.onDiscardProposal,
    required this.onWork,
    required this.focused,
  });

  final ProjectDto chat;
  final WorkDto work;
  final String? focused;
  final bool isBusy;
  final TextEditingController typed;
  final Attachments attachments;
  final ProjectFailure? refused;
  final List<String> asking;
  final VoidCallback onKeep;
  final VoidCallback onArchiveAnyway;
  final VoidCallback onBack;
  final VoidCallback onArchive;
  final VoidCallback onRestore;
  final VoidCallback onRemove;
  final VoidCallback onSend;
  final void Function(String proposal) onAcceptProposal;
  final void Function(String proposal) onDiscardProposal;
  final void Function(String work) onWork;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final thread = ProjectDto(
      id: chat.id,
      title: chat.title,
      open: chat.open,
      messages: [
        for (final message in chat.messages)
          if (message.work == work.id) message,
      ],
    );
    return Column(
      key: const Key('thread-pane'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: colors.line)),
          ),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            alignment: WrapAlignment.spaceBetween,
            children: [
              TextButton(
                key: const Key('thread-back'),
                onPressed: onBack,
                child: const Text('← Back to chat'),
              ),
              Text(
                work.label,
                style: TextStyle(color: colors.text, fontSize: 14),
              ),
              Wrap(
                children: [
                  if (work.id == otherQuestionsWork)
                    const SizedBox.shrink()
                  else if (work.archived)
                    TextButton(
                      key: const Key('restore-work'),
                      onPressed: onRestore,
                      child: const Text('Bring back'),
                    )
                  else
                    TextButton(
                      key: const Key('archive-work'),
                      onPressed: onArchive,
                      child: const Text('Archive'),
                    ),
                  if (work.id != otherQuestionsWork)
                    TextButton(
                      onPressed: onRemove,
                      child: const Text('Remove'),
                    ),
                ],
              ),
            ],
          ),
        ),
        Expanded(
          child: Messages(
            chat: thread,
            waiting: work.waiting,
            focused: focused,
            onWork: onWork,
            isBusy: isBusy,
            onAcceptProposal: onAcceptProposal,
            onDiscardProposal: onDiscardProposal,
          ),
        ),
        if (asking.isNotEmpty)
          ArchiveWarning(
            asking: asking,
            labels: {work.id: work.label},
            onArchiveAnyway: onArchiveAnyway,
            onKeep: onKeep,
          ),
        if (work.designer case final designer?)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
            child: TypingIndicator(
              key: const Key('thread-pane-typing'),
              designer: designer,
              colors: colors,
            ),
          ),
        if (refused case final problem?)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
            child: Text(
              projectFailureMessage(problem),
              key: const Key('thread-refused'),
              style: TextStyle(color: colors.attention, fontSize: 13),
            ),
          ),
        Composer(
          fieldKey: const Key('thread-message'),
          sendKey: const Key('thread-send'),
          attachKey: const Key('thread-attach'),
          typed: typed,
          attachments: attachments,
          isBusy: isBusy,
          enabled: !work.archived,
          hint: work.archived
              ? 'Archived work: bring it back to write in it'
              : work.waiting.isNotEmpty
              ? 'Reply to answer the question'
              : 'Reply in ${work.label}',
          onSend: onSend,
        ),
      ],
    );
  }
}

class Messages extends StatelessWidget {
  const Messages({
    super.key,
    required this.chat,
    required this.waiting,
    required this.focused,
    required this.onWork,
    required this.isBusy,
    required this.onAcceptProposal,
    required this.onDiscardProposal,
  });

  final ProjectDto chat;
  final List<WaitingDto> waiting;
  final String? focused;
  final void Function(String work) onWork;
  final bool isBusy;
  final void Function(String proposal) onAcceptProposal;
  final void Function(String proposal) onDiscardProposal;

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
    return NoticeAbove(
      notice: chat.notice,
      child: NewestInView(
        count: chat.messages.length + waiting.length,
        builder: (controller) => ListView(
          controller: controller,
          padding: const EdgeInsets.all(20),
          children: [
            for (final message in chat.messages) ...[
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
                          ? const EdgeInsets.symmetric(
                              horizontal: 12,
                              vertical: 8,
                            )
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
                          if (message.images.isNotEmpty)
                            Padding(
                              padding: const EdgeInsets.only(bottom: 6),
                              child: Wrap(
                                spacing: 8,
                                runSpacing: 8,
                                children: [
                                  for (
                                    var i = 0;
                                    i < message.images.length;
                                    i++
                                  )
                                    PictureView(
                                      key: Key('message-picture-$i'),
                                      image: message.images[i],
                                      size: 200,
                                    ),
                                ],
                              ),
                            ),
                          if (message.text != picturesOnly)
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
              for (final proposal in message.proposals)
                ProposalCard(
                  proposal: proposal,
                  isBusy: isBusy,
                  onAccept: () => onAcceptProposal(proposal.id),
                  onDiscard: () => onDiscardProposal(proposal.id),
                ),
              for (final sent in message.sent)
                SentLine(sent: sent, label: labelOf(sent.work), onWork: onWork),
            ],
            for (final question in waiting)
              QuestionMessage(
                question: question,
                isFocused: question.questionId == focused,
              ),
          ],
        ),
      ),
    );
  }
}

class ProposalCard extends StatelessWidget {
  const ProposalCard({
    super.key,
    required this.proposal,
    required this.isBusy,
    required this.onAccept,
    required this.onDiscard,
  });

  final ChatProposalDto proposal;
  final bool isBusy;
  final VoidCallback onAccept;
  final VoidCallback onDiscard;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final decided = proposal.decided;
    final why = proposal.why;
    final count = proposal.drafts.length;
    return Padding(
      padding: const EdgeInsets.only(bottom: 14),
      child: Align(
        alignment: Alignment.centerLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 560),
          child: Container(
            key: Key('proposal-${proposal.id}'),
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: colors.raised,
              borderRadius: BorderRadius.circular(12),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Proposed',
                  style: TextStyle(
                    color: colors.textMuted,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                if (decided != null) ...[
                  const SizedBox(height: 4),
                  Text(
                    'Decision: $decided',
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 15,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  if (why != null)
                    MarkdownText(
                      why,
                      style: TextStyle(
                        color: colors.text2,
                        fontSize: 14,
                        height: 1.5,
                      ),
                    ),
                  for (final other in proposal.considered)
                    Text(
                      'Not taken: $other',
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                ],
                for (final draft in proposal.drafts) ...[
                  Padding(
                    padding: const EdgeInsets.only(top: 4),
                    child: Text(
                      '${draft.name} · ${draft.title}',
                      key: Key('draft-${draft.name}'),
                      style: TextStyle(color: colors.text2, fontSize: 14),
                    ),
                  ),
                  for (final (index, point) in draft.judge.indexed)
                    Text(
                      'Judge: $point',
                      key: Key('judge-${draft.name}-$index'),
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                ],
                const SizedBox(height: 8),
                Wrap(
                  spacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    FilledButton(
                      key: Key('accept-${proposal.id}'),
                      onPressed: isBusy ? null : onAccept,
                      child: Text(
                        count == 0 ? 'Record decision' : 'Send to the board',
                      ),
                    ),
                    TextButton(
                      key: Key('discard-${proposal.id}'),
                      onPressed: isBusy ? null : onDiscard,
                      child: const Text('Put aside'),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class SentLine extends StatelessWidget {
  const SentLine({
    super.key,
    required this.sent,
    required this.label,
    required this.onWork,
  });

  final ChatSentDto sent;
  final String label;
  final void Function(String work) onWork;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Wrap(
        children: [
          Text(
            'On the board: ${sent.name} · ${sent.title} · from ',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
          InkWell(
            key: Key('sent-work-${sent.name}'),
            onTap: () => onWork(sent.work),
            child: Text(
              label,
              style: TextStyle(color: colors.accent, fontSize: 13),
            ),
          ),
        ],
      ),
    );
  }
}

class ArchiveWarning extends StatelessWidget {
  const ArchiveWarning({
    super.key,
    required this.asking,
    required this.labels,
    required this.onArchiveAnyway,
    required this.onKeep,
  });

  final List<String> asking;
  final Map<String, String> labels;
  final VoidCallback onArchiveAnyway;
  final VoidCallback onKeep;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      key: const Key('archive-warning'),
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
      child: Wrap(
        crossAxisAlignment: WrapCrossAlignment.center,
        alignment: WrapAlignment.spaceBetween,
        children: [
          Text(
            'A plume waits on you for '
            '${asking.map((work) => labels[work] ?? work).join(', ')}. '
            'Archive it anyway?',
            style: TextStyle(color: colors.attention, fontSize: 13),
          ),
          TextButton(
            key: const Key('archive-anyway'),
            onPressed: onArchiveAnyway,
            child: const Text('Archive anyway'),
          ),
          TextButton(
            key: const Key('keep-work'),
            onPressed: onKeep,
            child: const Text('Keep it'),
          ),
        ],
      ),
    );
  }
}

class AskLine extends StatefulWidget {
  const AskLine({super.key, required this.work, required this.waiting});

  final WorkDto work;
  final WaitingDto waiting;

  @override
  State<AskLine> createState() => _AskLineState();
}

class _AskLineState extends State<AskLine> {
  bool isUnfolded = false;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final work = widget.work;
    final id = widget.waiting.questionId;
    final statement = widget.waiting.statement;
    return Container(
      key: Key('ask-$id'),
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
                key: Key('ask-more-$id'),
                onPressed: () => setState(() => isUnfolded = !isUnfolded),
                child: Text(isUnfolded ? 'Less' : 'More'),
              ),
            ],
          ),
          if (isUnfolded) StatementDetails(statement: statement),
        ],
      ),
    );
  }
}

class StatementDetails extends StatelessWidget {
  const StatementDetails({super.key, required this.statement});

  final StatementDto statement;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final style = TextStyle(color: colors.text2, fontSize: 13);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(statement.whyItMatters, style: style),
        if (statement.facts.isNotEmpty) Text(statement.facts, style: style),
        for (final choice in statement.choices)
          Text('${choice.text} → ${choice.leadsTo}', style: style),
      ],
    );
  }
}

class QuestionMessage extends StatelessWidget {
  const QuestionMessage({
    super.key,
    required this.question,
    required this.isFocused,
  });

  final WaitingDto question;
  final bool isFocused;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 14),
      child: Align(
        alignment: Alignment.centerLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 560),
          child: Container(
            key: Key('question-${question.questionId}'),
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              border: Border.all(
                color: isFocused ? colors.accent : colors.attention,
                width: isFocused ? 2 : 1,
              ),
              borderRadius: BorderRadius.circular(12),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  '${question.itemTitle} · waits for your answer',
                  style: TextStyle(
                    color: colors.textMuted,
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  question.statement.question,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 15,
                    height: 1.5,
                  ),
                ),
                StatementDetails(statement: question.statement),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class Composer extends StatelessWidget {
  const Composer({
    super.key,
    required this.typed,
    required this.attachments,
    required this.isBusy,
    required this.enabled,
    required this.hint,
    required this.onSend,
    this.fieldKey = const Key('project-message'),
    this.sendKey = const Key('project-send'),
    this.attachKey = const Key('project-attach'),
  });

  final Key attachKey;
  final Key fieldKey;
  final Key sendKey;
  final TextEditingController typed;
  final Attachments? attachments;
  final bool isBusy;
  final bool enabled;
  final String hint;
  final VoidCallback onSend;

  KeyEventResult watchForPaste(FocusNode node, KeyEvent event) {
    final pasting =
        event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.keyV &&
        (HardwareKeyboard.instance.isControlPressed ||
            HardwareKeyboard.instance.isMetaPressed);
    if (pasting) {
      attachments?.onPaste();
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final attached = attachments?.images ?? const <ImageDto>[];
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (attached.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (var i = 0; i < attached.length; i++)
                    Stack(
                      key: Key('attachment-$i'),
                      children: [
                        PictureView(image: attached[i], size: 72),
                        Positioned(
                          top: 0,
                          right: 0,
                          child: InkWell(
                            key: Key('attachment-remove-$i'),
                            onTap: () => attachments?.onDetach(i),
                            child: Container(
                              decoration: BoxDecoration(
                                color: colors.panel,
                                shape: BoxShape.circle,
                              ),
                              child: Icon(
                                Icons.close,
                                size: 16,
                                color: colors.text,
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                ],
              ),
            ),
          Row(
            children: [
              if (attachments case final pictures?)
                IconButton(
                  key: attachKey,
                  tooltip: 'Attach pictures',
                  onPressed: enabled && !isBusy ? pictures.onAttach : null,
                  icon: const Icon(Icons.attach_file),
                ),
              Expanded(
                child: Focus(
                  canRequestFocus: false,
                  onKeyEvent: watchForPaste,
                  child: TextField(
                    key: fieldKey,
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
              ),
              const SizedBox(width: 8),
              FilledButton(
                key: sendKey,
                onPressed: enabled && !isBusy ? onSend : null,
                child: const Text('Send'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class PictureView extends StatelessWidget {
  const PictureView({super.key, required this.image, required this.size});

  final ImageDto image;
  final double size;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return ClipRRect(
      borderRadius: BorderRadius.circular(8),
      child: Image.memory(
        Uint8List.fromList(image.bytes),
        width: size,
        height: size,
        fit: BoxFit.cover,
        semanticLabel: image.name,
        errorBuilder: (context, error, stack) => Container(
          width: size,
          height: size,
          color: colors.raised,
          alignment: Alignment.center,
          child: Text(image.name, style: const TextStyle(fontSize: 11)),
        ),
      ),
    );
  }
}

class NewestInView extends StatefulWidget {
  const NewestInView({super.key, required this.count, required this.builder});

  final int count;
  final Widget Function(ScrollController controller) builder;

  @override
  State<NewestInView> createState() => _NewestInViewState();
}

class _NewestInViewState extends State<NewestInView> {
  final ScrollController controller = ScrollController();

  @override
  void initState() {
    super.initState();
    showNewest();
  }

  @override
  void didUpdateWidget(NewestInView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.count != widget.count && isAtNewest) {
      showNewest();
    }
  }

  @override
  void dispose() {
    controller.dispose();
    super.dispose();
  }

  bool get isAtNewest =>
      !controller.hasClients ||
      controller.position.pixels >= controller.position.maxScrollExtent - 24;

  void showNewest({double? settledAt, int attempts = 0}) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !controller.hasClients) {
        return;
      }
      final end = controller.position.maxScrollExtent;
      controller.jumpTo(end);
      if (end != settledAt && attempts < 30) {
        showNewest(settledAt: end, attempts: attempts + 1);
      }
    });
  }

  @override
  Widget build(BuildContext context) => widget.builder(controller);
}

class NoticeAbove extends StatelessWidget {
  const NoticeAbove({super.key, required this.notice, required this.child});

  final String? notice;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final line = notice;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (line != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 20, 20, 0),
            child: Text(
              line,
              key: const Key('chat-notice'),
              style: TextStyle(color: colors.textMuted, fontSize: 13),
            ),
          ),
        Expanded(child: child),
      ],
    );
  }
}
