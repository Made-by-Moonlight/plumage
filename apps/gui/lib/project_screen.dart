import 'dart:async';

import 'package:flutter/services.dart';
import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'chat_messages.dart';
import 'design_cards.dart';
import 'failures.dart';
import 'image_sources.dart';
import 'needs_you.dart';
import 'plume_watch_screen.dart';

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
  Future<ProjectFailure?> signOffDesign(
    String project,
    String name,
    int version,
  );
  Future<ProjectFailure?> changeMergeGates(
    String project,
    GateOperation operation,
    String gate,
    int place,
  );
  Future<ProjectFailure?> setAerieAllowed(
    String project,
    String kind,
    bool allowed,
  );
  Future<ProjectFailure?> suspendProject(
    String project, {
    required bool suspend,
  });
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
        '$aerieName no longer has this proposal; it may have been replaced.',
      ProjectProblem.proposalHandled =>
        'Someone already took this proposal or put it aside.',
      ProjectProblem.proposalRefused =>
        'The board refused the proposal: a name on it is taken or a repo is '
            'missing. Ask $aerieName to propose again.',
      ProjectProblem.notAPerson =>
        'Only a person signs off a design; a designer or a plume cannot.',
      ProjectProblem.serverMisbehaved =>
        'The server answered in a way this app does not understand.',
    };

const double threadBesideChat = 900;
const String newProjectTitle = 'New project';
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
    this.work,
    this.imageSources = const SystemImageSources(),
    this.watchDesk,
    this.onWatch,
  });

  final ImageSources imageSources;
  final PlumeWatchDesk? watchDesk;
  final ValueChanged<String>? onWatch;
  final Duration? refresh;
  final String? question;
  final String? work;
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
    awaitingSignOff: const [],
    archived: false,
    waiting: const [],
    replies: said.length - 1,
    latestReply: said.length > 1
        ? LatestReplyDto(
            by: last.by,
            isMe: last.isMe,
            clock: last.clock,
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
  String? seekingWork;
  String? focusedQuestion;
  bool showsNeeds = false;
  List<NeedsItem> needs = const [];
  Set<String> working = const {};

  @override
  void initState() {
    super.initState();
    seeking = widget.question;
    seekingWork = widget.work;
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
      final wanted = seekingWork;
      seekingWork = null;
      if (wanted != null) {
        gotoWork(all, wanted);
      }
    });
    await gatherAll(all);
    await gatherWorking();
    if (!mounted) {
      return;
    }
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

  Future<void> gatherWorking() async {
    final entries = await widget.watchDesk?.list();
    if (mounted && entries != null) {
      setState(() {
        working = {
          for (final entry in entries)
            if (entry.here) entry.plume,
        };
      });
    }
  }

  WatchLinks? get watchLinks {
    final watch = widget.onWatch;
    return watch == null ? null : WatchLinks(working: working, onWatch: watch);
  }

  void gotoWork(List<ProjectSummaryDto> all, String id) {
    for (final project in all) {
      if (project.open.any((work) => work.id == id)) {
        projectId = project.id;
        thread = id;
        openedAs = id;
        focusedQuestion = null;
        isStarting = false;
        return;
      }
    }
  }

  Future<void> gatherAll(List<ProjectSummaryDto> all) async {
    final chats = <String, ProjectDto>{};
    for (final project in all) {
      final read = await widget.desk.read(project.id);
      final kept = read.project;
      if (kept != null) {
        chats[project.id] = kept;
      }
    }
    if (mounted) {
      setState(() => needs = gatherNeeds(all, chats));
    }
  }

  Future<void> openNeed(NeedsItem item) async {
    await choose(
      item.project,
      work: item.work,
      keepsNeeds: true,
      question: item.questionId,
    );
  }

  void openNeeds() => setState(() {
    showsNeeds = true;
    isStarting = false;
    thread = null;
    openedAs = null;
    focusedQuestion = null;
    refused = null;
    asking = const [];
    picked = {};
    isPicking = false;
  });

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

  Future<void> choose(
    String project, {
    String? work,
    bool keepsNeeds = false,
    String? question,
  }) async {
    final sameProject = project == shown?.id && !isStarting;
    setState(() {
      projectId = project;
      thread = work;
      openedAs = work;
      focusedQuestion = question;
      showsNeeds = keepsNeeds;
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
    showsNeeds = false;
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

  Future<ProjectFailure?> signOffDesign(
    ProjectDto current,
    String name,
    int version,
  ) async {
    final failure = await widget.desk.signOffDesign(current.id, name, version);
    if (failure == null && mounted) {
      await refresh();
    }
    return failure;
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
      watch: watchLinks,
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
        refused: alone || showsNeeds ? refused : null,
        asking: isPicking ? const [] : asking,
        onKeep: () => setState(() => asking = const []),
        onArchiveAnyway: () =>
            unawaited(archive(current, [work.id], anyway: true)),
        alone: alone,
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
        watch: watchLinks,
      );

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final signing = chat;
    return DesignSigner(
      sign: signing == null
          ? null
          : (name, version) => signOffDesign(signing, name, version),
      child: CallbackShortcuts(
        bindings: {
          if (thread != null)
            const SingleActivator(LogicalKeyboardKey.escape): closeThread,
        },
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ProjectsList(
              projects: projects,
              needs: needs,
              showsNeeds: showsNeeds,
              onNeeds: openNeeds,
              selected: isStarting || showsNeeds ? null : shown?.id,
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
                  final main = showsNeeds
                      ? NeedsYouPane(
                          items: needs,
                          openQuestion: focusedQuestion,
                          openThread: switch ((current, work)) {
                            (final chat?, final work?) => (chat.id, work.id),
                            _ => null,
                          },
                          onOpen: (item) => unawaited(openNeed(item)),
                          watch: watchLinks,
                        )
                      : chatPane();
                  if (current == null || work == null) {
                    return main;
                  }
                  if (box.maxWidth < threadBesideChat) {
                    return threadPane(current, work, alone: true);
                  }
                  return Row(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Expanded(child: main),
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
        ),
      ),
    );
  }
}

class ProjectsList extends StatelessWidget {
  const ProjectsList({
    super.key,
    required this.projects,
    required this.needs,
    required this.showsNeeds,
    required this.onNeeds,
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
  final List<NeedsItem> needs;
  final bool showsNeeds;
  final VoidCallback onNeeds;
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
          InkWell(
            key: const Key('needs-you'),
            focusColor: colors.focus.withValues(alpha: 0.25),
            borderRadius: BorderRadius.circular(8),
            onTap: onNeeds,
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
              decoration: BoxDecoration(
                color: showsNeeds ? colors.raised : null,
                borderRadius: BorderRadius.circular(8),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      'Needs you',
                      style: TextStyle(
                        color: colors.text,
                        fontSize: 14,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                  if (needs.isNotEmpty) CountBadge(count: needs.length),
                ],
              ),
            ),
          ),
          const SizedBox(height: 12),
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
              focusColor: colors.focus.withValues(alpha: 0.25),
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
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        project.title,
                        style: TextStyle(
                          color: colors.text,
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    if (needsIn(needs, project.id) > 0)
                      Padding(
                        key: Key('needs-count-${project.id}'),
                        padding: const EdgeInsets.symmetric(horizontal: 7),
                        child: Text(
                          '${needsIn(needs, project.id)}',
                          semanticsLabel:
                              '${needsIn(needs, project.id)} waiting',
                          style: TextStyle(
                            color: colors.attention,
                            fontSize: 12,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ),
            for (final work in project.open)
              InkWell(
                focusColor: colors.focus.withValues(alpha: 0.25),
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
                      if (work.awaitingSignOff.isNotEmpty)
                        Semantics(
                          label: 'A design awaits sign-off',
                          child: Padding(
                            padding: const EdgeInsets.only(left: 4),
                            child: Icon(
                              Icons.draw_outlined,
                              key: Key('awaits-sign-off-${work.id}'),
                              size: 14,
                              color: colors.attention,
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
    this.watch,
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
  final WatchLinks? watch;

  bool isArchived(ProjectDto current, String work) =>
      current.open.any((open) => open.id == work && open.archived);

  List<Widget> headerActions(ProjectDto current, PlumageColors colors) {
    if (isPicking) {
      final chosen = picked.toList();
      final back =
          chosen.isNotEmpty &&
          chosen.every((work) => isArchived(current, work));
      return [
        Text(
          '${chosen.length} selected',
          style: TextStyle(color: colors.text, fontSize: 13),
        ),
        TextButton(
          key: const Key('archive-picked'),
          style: TextButton.styleFrom(foregroundColor: colors.accent),
          onPressed: chosen.isEmpty
              ? null
              : () => back ? onRestore(chosen) : onArchive(chosen),
          child: Text(back ? 'Bring back' : 'Archive'),
        ),
        TextButton(
          key: const Key('stop-picking'),
          style: TextButton.styleFrom(foregroundColor: colors.accent),
          onPressed: onTogglePicking,
          child: const Text('Cancel'),
        ),
      ];
    }
    return [
      TextButton(
        key: const Key('toggle-archived'),
        style: TextButton.styleFrom(foregroundColor: colors.accent),
        onPressed: onToggleArchived,
        child: Text(showArchived ? 'Hide archived' : 'Show archived'),
      ),
      TextButton(
        key: const Key('pick-work'),
        style: TextButton.styleFrom(foregroundColor: colors.accent),
        onPressed: current.open.isEmpty ? null : onTogglePicking,
        child: const Text('Select work'),
      ),
      TextButton(
        style: TextButton.styleFrom(foregroundColor: colors.accent),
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
    final title = isStarting ? newProjectTitle : current?.title ?? '';
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (current != null || isStarting)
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
                  title,
                  key: const Key('chat-title'),
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 15,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (!isStarting && current != null) ...[
                      ...headerActions(current, colors),
                      const SizedBox(width: 12),
                    ],
                    Text(
                      '$aerieName and the plumes',
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                  ],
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
              ? ListView(
                  padding: const EdgeInsets.symmetric(vertical: 14),
                  children: [
                    const DayLine(day: 'Today'),
                    MessageRow(
                      key: const Key('new-project-message'),
                      speaker: Speaker.aerie,
                      plume: '',
                      clock: '',
                      children: [
                        Text(
                          'What are you working on? Tell me about it and the '
                          'project takes its name from your first message.',
                          style: TextStyle(
                            color: colors.text,
                            fontSize: 15,
                            height: 1.5,
                          ),
                        ),
                      ],
                    ),
                  ],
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
                  watch: watch,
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
          hint: 'Message $title',
          onSend: onSend,
        ),
      ],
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
    required this.alone,
    required this.onBack,
    required this.onArchive,
    required this.onRestore,
    required this.onRemove,
    required this.onSend,
    required this.onAcceptProposal,
    required this.onDiscardProposal,
    required this.onWork,
    required this.focused,
    this.watch,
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
  final bool alone;
  final VoidCallback onBack;
  final VoidCallback onArchive;
  final VoidCallback onRestore;
  final VoidCallback onRemove;
  final VoidCallback onSend;
  final void Function(String proposal) onAcceptProposal;
  final void Function(String proposal) onDiscardProposal;
  final void Function(String work) onWork;
  final WatchLinks? watch;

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
          constraints: const BoxConstraints(minHeight: 56),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: colors.line)),
          ),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            alignment: WrapAlignment.spaceBetween,
            children: [
              Wrap(
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (alone)
                    TextButton(
                      key: const Key('thread-back'),
                      style: TextButton.styleFrom(
                        foregroundColor: colors.accent,
                      ),
                      onPressed: onBack,
                      child: const Text('← Back to chat'),
                    ),
                  Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    child: Text(
                      work.label,
                      style: TextStyle(
                        color: colors.text,
                        fontSize: 15,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                ],
              ),
              Wrap(
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (work.id == otherQuestionsWork)
                    const SizedBox.shrink()
                  else if (work.archived)
                    TextButton(
                      key: const Key('restore-work'),
                      style: TextButton.styleFrom(
                        foregroundColor: colors.accent,
                      ),
                      onPressed: onRestore,
                      child: const Text('Bring back'),
                    )
                  else
                    TextButton(
                      key: const Key('archive-work'),
                      style: TextButton.styleFrom(
                        foregroundColor: colors.accent,
                      ),
                      onPressed: onArchive,
                      child: const Text('Archive'),
                    ),
                  if (work.id != otherQuestionsWork)
                    TextButton(
                      style: TextButton.styleFrom(
                        foregroundColor: colors.accent,
                      ),
                      onPressed: onRemove,
                      child: const Text('Remove'),
                    ),
                  if (!alone)
                    TextButton(
                      key: const Key('thread-back'),
                      style: TextButton.styleFrom(
                        foregroundColor: colors.text2,
                      ),
                      onPressed: onBack,
                      child: const Text('Close'),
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
            watch: watch,
          ),
        ),
        if (asking.isNotEmpty)
          ArchiveWarning(
            asking: asking,
            labels: {work.id: work.label},
            onArchiveAnyway: onArchiveAnyway,
            onKeep: onKeep,
          ),
        for (final awaiting in work.awaitingSignOff)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
            child: Text(
              'Design ${awaiting.name}, version ${awaiting.version}, waits '
              'for your sign-off.',
              key: Key('awaiting-sign-off-${awaiting.name}'),
              style: TextStyle(color: colors.attention, fontSize: 13),
            ),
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
          autofocus: true,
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
            style: TextButton.styleFrom(foregroundColor: colors.accent),
            onPressed: onArchiveAnyway,
            child: const Text('Archive anyway'),
          ),
          TextButton(
            key: const Key('keep-work'),
            style: TextButton.styleFrom(foregroundColor: colors.accent),
            onPressed: onKeep,
            child: const Text('Keep it'),
          ),
        ],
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
    this.autofocus = false,
    this.fieldKey = const Key('project-message'),
    this.sendKey = const Key('project-send'),
    this.attachKey = const Key('project-attach'),
  });

  final bool autofocus;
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
      margin: const EdgeInsets.fromLTRB(20, 8, 20, 18),
      padding: const EdgeInsets.all(8),
      decoration: BoxDecoration(
        color: colors.panel,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: colors.edge),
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
                  color: colors.textMuted,
                  icon: const Icon(Icons.attach_file),
                ),
              Expanded(
                child: Focus(
                  canRequestFocus: false,
                  onKeyEvent: watchForPaste,
                  child: TextField(
                    key: fieldKey,
                    controller: typed,
                    autofocus: autofocus,
                    enabled: enabled,
                    onSubmitted: (_) => onSend(),
                    style: TextStyle(color: colors.text, fontSize: 14),
                    decoration: InputDecoration(
                      hintText: hint,
                      hintStyle: TextStyle(color: colors.textMuted),
                      border: InputBorder.none,
                      contentPadding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 10,
                      ),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              TextButton(
                key: sendKey,
                style: TextButton.styleFrom(
                  backgroundColor: colors.raised,
                  foregroundColor: colors.text,
                  disabledForegroundColor: colors.textMuted,
                ),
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

class CountBadge extends StatelessWidget {
  const CountBadge({super.key, required this.count});

  final int count;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      label: '$count waiting',
      excludeSemantics: true,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 1),
        decoration: BoxDecoration(
          color: colors.attention,
          borderRadius: BorderRadius.circular(10),
        ),
        child: Text(
          '$count',
          style: TextStyle(
            color: colors.onAccent,
            fontSize: 12,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    );
  }
}
