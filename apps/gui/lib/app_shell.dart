import 'image_sources.dart';

import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'arrivals.dart';
import 'atlas_screen.dart';
import 'brain_desk.dart';
import 'brain_screen.dart';
import 'failures.dart';
import 'item_sheet.dart';
import 'plume_watch_screen.dart';
import 'plumes_screen.dart';
import 'project_screen.dart';
import 'rail.dart';
import 'settings_screen.dart';
import 'updates.dart';
import 'work_screen.dart';

class AppShell extends StatefulWidget {
  const AppShell({
    super.key,
    required this.server,
    required this.board,
    required this.boardFailure,
    this.underWay,
    this.underWayFailure,
    this.workView = WorkView.underWay,
    this.today,
    required this.questions,
    this.designSignOffs = 0,
    required this.designFailure,
    required this.clusters,
    required this.atlasFailure,
    this.plumes,
    this.plumesFailure,
    required this.projectDesk,
    this.revision = 0,
    required this.boardDesk,
    required this.atlasDesk,
    required this.pricesDesk,
    required this.limitDesk,
    required this.watchDesk,
    required this.brainDesk,
    required this.offer,
    this.opensOnQuestions = false,
    this.opensOnQuestion,
    this.brainRefresh,
    this.projectRefresh,
    this.talkRefresh,
    this.updatesDesk,
    this.onResume,
    this.updatesRefresh = const Duration(minutes: 5),
    this.imageSources = const SystemImageSources(),
  });

  final String server;
  final BoardDto? board;
  final BoardFailure? boardFailure;
  final UnderWayDto? underWay;
  final BoardFailure? underWayFailure;
  final WorkView workView;
  final DateTime? today;
  final QuestionsDto? questions;
  final int designSignOffs;
  final BoardFailure? designFailure;
  final ClustersDto? clusters;
  final BoardFailure? atlasFailure;
  final PlumesDto? plumes;
  final BoardFailure? plumesFailure;
  final ProjectDesk projectDesk;
  final int revision;
  final BoardDesk boardDesk;
  final AtlasDesk atlasDesk;
  final PricesDesk pricesDesk;
  final PlumeLimitDesk limitDesk;
  final PlumeWatchDesk watchDesk;
  final BrainDesk brainDesk;
  final StartOffer offer;
  final bool opensOnQuestions;
  final String? opensOnQuestion;
  final Duration? brainRefresh;
  final Duration? projectRefresh;
  final Duration? talkRefresh;
  final UpdatesDesk? updatesDesk;
  final Future<String?> Function()? onResume;
  final Duration updatesRefresh;
  final ImageSources imageSources;

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> {
  Section section = Section.work;
  bool showsPlumes = false;
  String? watching;
  AtlasView atlasView = AtlasView.clusters;
  String? focusedArea;
  Set<String>? seenQuestions;
  List<QuestionDto> arrived = [];
  String? openedQuestion;
  String? openedWork;
  String? openedFeature;
  late WorkView workTab = widget.workView;
  int openings = 0;
  bool awaitsQuestions = false;
  String? restartWords;
  String? resumeFailure;
  bool isResuming = false;
  Timer? updatesTimer;

  @override
  void initState() {
    super.initState();
    noticeArrivals();
    if (widget.opensOnQuestions) {
      section = Section.design;
      awaitsQuestions = widget.questions == null;
      showWantedQuestion();
    }
    if (widget.updatesDesk != null) {
      unawaited(lookForRestart());
      updatesTimer = Timer.periodic(
        widget.updatesRefresh,
        (_) => unawaited(lookForRestart()),
      );
    }
  }

  @override
  void dispose() {
    updatesTimer?.cancel();
    super.dispose();
  }

  Future<void> lookForRestart() async {
    final desk = widget.updatesDesk;
    if (desk == null) {
      return;
    }
    final state = await desk.updates();
    if (!mounted) {
      return;
    }
    setState(() => restartWords = state.updates?.restart);
  }

  @override
  void didUpdateWidget(AppShell oldWidget) {
    super.didUpdateWidget(oldWidget);
    noticeArrivals();
    if (awaitsQuestions && widget.questions != null) {
      awaitsQuestions = false;
      showWantedQuestion();
    }
  }

  Future<void> resume() async {
    final onResume = widget.onResume;
    if (onResume == null || isResuming) {
      return;
    }
    setState(() {
      isResuming = true;
      resumeFailure = null;
    });
    final failure = await onResume();
    if (mounted) {
      setState(() {
        isResuming = false;
        resumeFailure = failure;
      });
    }
  }

  void showQuestion(String? id) {
    openedQuestion = id;
    openedWork = null;
    if (id != null) {
      openings++;
    }
  }

  void showWantedQuestion() {
    final questions = widget.questions;
    final wanted = widget.opensOnQuestion;
    if (questions != null &&
        wanted != null &&
        waitingQuestionIds(questions).contains(wanted)) {
      showQuestion(wanted);
    } else {
      showOldestQuestion();
    }
  }

  void showOldestQuestion() {
    final questions = widget.questions;
    showQuestion(
      questions == null ? null : awaitingPerson(questions).firstOrNull?.id,
    );
  }

  void noticeArrivals() {
    final questions = widget.questions;
    if (questions == null) {
      return;
    }
    final fresh = newlyArrived(seenQuestions, questions);
    final waiting = waitingQuestionIds(questions);
    seenQuestions = waiting;
    final kept = {
      for (final question in arrived)
        if (waiting.contains(question.id)) question.id: question,
    };
    if (section != Section.design) {
      for (final question in fresh) {
        kept[question.id] = question;
      }
    }
    arrived = kept.values.toList();
  }

  void discuss(String tag) => setState(() {
    section = Section.design;
    openedQuestion = null;
    openedWork = null;
    arrived = [];
  });

  void openQuestion(String id) => setState(() {
    section = Section.design;
    showQuestion(id);
    arrived = [];
  });

  void openDesign(String id) => setState(() {
    section = Section.design;
    openedQuestion = null;
    openedWork = null;
    arrived = [];
  });

  void watchPlume(String plume) => setState(() {
    section = Section.settings;
    showsPlumes = true;
    watching = plume;
    arrived = [];
  });

  void openThread(String work) => setState(() {
    section = Section.design;
    openedQuestion = null;
    openedWork = work;
    openings++;
    arrived = [];
  });

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Scaffold(
      backgroundColor: colors.bg,
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Rail(
            selected: section,
            designQuestions:
                switch (widget.questions) {
                  final questions? => waitingQuestionIds(questions).length,
                  null => 0,
                } +
                widget.designSignOffs,
            onSelect: (chosen) => setState(() {
              section = chosen;
              openedFeature = null;
              showsPlumes = false;
              watching = null;
              openedWork = null;
              if (chosen == Section.design) {
                showOldestQuestion();
                arrived = [];
              }
            }),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                HeaderBar(
                  project: 'Plumage',
                  title: switch (section) {
                    Section.settings => showsPlumes ? 'Plumes' : 'Settings',
                    Section.atlas ||
                    Section.design ||
                    Section.work ||
                    Section.brain => section.label,
                  },
                  plumesPresent: presentPlumeCount(
                    widget.clusters?.areas ?? const [],
                  ),
                  pausedWords: widget.plumes?.paused,
                  resumeFailure: resumeFailure,
                  isResuming: isResuming,
                  onResume: widget.onResume == null ? null : resume,
                  views: section == Section.work && openedFeature == null
                      ? WorkTabs(
                          view: workTab,
                          onView: (chosen) => setState(() => workTab = chosen),
                          working: widget.underWay?.workingNow ?? 0,
                          onWorking: () => setState(() {
                            section = Section.settings;
                            showsPlumes = true;
                          }),
                        )
                      : null,
                ),
                if (restartWords case final words?)
                  RestartLine(words: words, desk: widget.updatesDesk!),
                if (section != Section.design && arrived.isNotEmpty)
                  NewQuestionLine(
                    arrived: arrived,
                    onOpen: () => openQuestion(arrived.first.id),
                    onDismiss: () => setState(() => arrived = []),
                  ),
                Expanded(
                  child: switch (section) {
                    Section.atlas => AtlasScreen(
                      clusters: widget.clusters,
                      failure: widget.atlasFailure,
                      offer: widget.offer,
                      view: atlasView,
                      focusedArea: focusedArea,
                      onSelectView: (chosen) =>
                          setState(() => atlasView = chosen),
                      onSelectArea: (tag) => setState(() => focusedArea = tag),
                      board: widget.board,
                      onDiscuss: discuss,
                      onShowItems: () => setState(() {
                        section = Section.work;
                        openedFeature = null;
                      }),
                      desk: widget.atlasDesk,
                      onOpenDesign: openDesign,
                      onOpenQuestion: openQuestion,
                      isPaused: widget.plumes?.paused != null,
                    ),
                    Section.design => ProjectScreen(
                      key: ValueKey<int>(openings),
                      desk: widget.projectDesk,
                      imageSources: widget.imageSources,
                      revision: widget.revision,
                      failure: widget.designFailure,
                      refresh: widget.projectRefresh,
                      question: openedQuestion,
                      work: openedWork,
                      watchDesk: widget.watchDesk,
                      onWatch: watchPlume,
                    ),
                    Section.settings =>
                      watching != null
                          ? PlumeWatchScreen(
                              desk: widget.watchDesk,
                              plume: watching!,
                              onClose: () => setState(() => watching = null),
                              onOpenThread: (work) {
                                setState(() {
                                  watching = null;
                                  showsPlumes = false;
                                });
                                if (work == null) {
                                  openDesign('');
                                } else {
                                  openThread(work);
                                }
                              },
                            )
                          : showsPlumes
                          ? PlumesScreen(
                              plumes: widget.plumes,
                              failure: widget.plumesFailure,
                              offer: widget.offer,
                              limitDesk: widget.limitDesk,
                              onWatch: (plume) =>
                                  setState(() => watching = plume),
                            )
                          : SettingsScreen(
                              desk: widget.pricesDesk,
                              updatesDesk: widget.updatesDesk,
                              onOpenPlumes: () =>
                                  setState(() => showsPlumes = true),
                            ),
                    Section.brain => BrainScreen(
                      desk: widget.brainDesk,
                      refresh: widget.brainRefresh,
                    ),
                    Section.work => WorkScreen(
                      view: workTab,
                      feature: openedFeature,
                      onOpenFeature: (name) =>
                          setState(() => openedFeature = name),
                      onCloseFeature: () =>
                          setState(() => openedFeature = null),
                      today: widget.today,
                      underWay: widget.underWay,
                      underWayFailure: widget.underWayFailure,
                      board: widget.board,
                      boardFailure: widget.boardFailure,
                      offer: widget.offer,
                      desk: widget.boardDesk,
                      onSignOff: widget.projectDesk.signOffDesign,
                      onChangeGates: widget.projectDesk.changeMergeGates,
                      onSetAerieAllowed: widget.projectDesk.setAerieAllowed,
                      onSuspend: widget.projectDesk.suspendProject,
                      onOpenChat: () => openDesign(''),
                      onSay: (project, work, text) =>
                          widget.projectDesk.say(project, work, text, const []),
                      onOpenThread: (thread) => openThread(thread.work),
                      talkRefresh: widget.talkRefresh,
                      isPaused: widget.plumes?.paused != null,
                    ),
                  },
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class HeaderBar extends StatelessWidget {
  const HeaderBar({
    super.key,
    required this.project,
    required this.title,
    required this.plumesPresent,
    this.pausedWords,
    this.resumeFailure,
    this.isResuming = false,
    this.onResume,
    this.views,
  });

  final String project;
  final String title;
  final int? plumesPresent;
  final String? pausedWords;
  final String? resumeFailure;
  final bool isResuming;
  final VoidCallback? onResume;
  final Widget? views;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final words = pausedWords;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [_bar(colors), if (words != null) _pausedBand(colors, words)],
    );
  }

  Widget _pausedBand(PlumageColors colors, String words) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Flexible(
            child: Text(
              resumeFailure ?? 'Everything is paused. $words',
              key: const Key('paused-header'),
              style: TextStyle(
                color: colors.attention,
                fontSize: 13,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
          if (onResume != null)
            TextButton(
              key: const Key('resume-all'),
              onPressed: isResuming ? null : onResume,
              child: Text(isResuming ? 'Resuming…' : 'Resume'),
            ),
        ],
      ),
    );
  }

  Widget _bar(PlumageColors colors) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 7.5),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Container(
            width: 8,
            height: 8,
            margin: const EdgeInsets.only(left: 8, right: 8),
            decoration: BoxDecoration(
              color: pausedWords == null ? colors.working : colors.attention,
              shape: BoxShape.circle,
            ),
          ),
          Text(
            project,
            style: TextStyle(
              color: colors.text,
              fontSize: 14,
              fontWeight: FontWeight.w500,
            ),
          ),
          const SizedBox(width: 12),
          Text('/', style: TextStyle(color: colors.line, fontSize: 18)),
          const SizedBox(width: 12),
          Semantics(
            header: true,
            child: Text(
              title,
              style: TextStyle(
                color: colors.text,
                fontSize: 14,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: LayoutBuilder(
              builder: (context, box) => Row(
                children: [
                  Expanded(
                    child: Align(
                      alignment: Alignment.centerRight,
                      child: LayoutBuilder(
                        builder: (context, search) =>
                            search.maxWidth < _searchMinWidth
                            ? const SizedBox.shrink()
                            : ConstrainedBox(
                                constraints: const BoxConstraints(
                                  maxWidth: 380,
                                ),
                                child: _SearchField(colors: colors),
                              ),
                      ),
                    ),
                  ),
                  ConstrainedBox(
                    constraints: BoxConstraints(maxWidth: box.maxWidth),
                    child: Padding(
                      padding: const EdgeInsets.only(left: 12),
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        alignment: Alignment.centerRight,
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            if (views case final tabs?) ...[
                              tabs,
                              const SizedBox(width: 12),
                            ],
                            if (plumesPresent != null) ...[
                              Container(
                                width: 8,
                                height: 8,
                                decoration: BoxDecoration(
                                  color: pausedWords == null
                                      ? colors.working
                                      : colors.attention,
                                  shape: BoxShape.circle,
                                ),
                              ),
                              const SizedBox(width: 6),
                              Text(
                                pausedWords == null
                                    ? '$plumesPresent ${plumesPresent == 1 ? 'plume' : 'plumes'} present'
                                    : '$plumesPresent ${plumesPresent == 1 ? 'plume' : 'plumes'} paused',
                                maxLines: 1,
                                style: TextStyle(
                                  color: colors.text2,
                                  fontSize: 13,
                                ),
                              ),
                            ],
                          ],
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

const _searchMinWidth = 52.0;

class _SearchField extends StatelessWidget {
  const _SearchField({required this.colors});

  final PlumageColors colors;

  @override
  Widget build(BuildContext context) {
    return Container(
      height: 36,
      padding: const EdgeInsets.symmetric(horizontal: 12),
      decoration: BoxDecoration(
        color: colors.raised,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: colors.line),
      ),
      child: Row(
        children: [
          CustomPaint(
            size: const Size.square(16),
            painter: _SearchIconPainter(colors.textMuted),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              'Find a plume, item or decision',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: colors.textMuted, fontSize: 13),
            ),
          ),
        ],
      ),
    );
  }
}

class NewQuestionLine extends StatelessWidget {
  const NewQuestionLine({
    super.key,
    required this.arrived,
    required this.onOpen,
    required this.onDismiss,
  });

  final List<QuestionDto> arrived;
  final VoidCallback onOpen;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final titles = arrived.map((one) => one.itemTitle).toSet().join(', ');
    final words = arrived.length == 1
        ? '${arrived.first.itemTitle} waits for your answer: ${arrived.first.statement.question}'
        : '${arrived.length} new questions wait for your answer, on: $titles';
    return Container(
      key: const Key('new-question-line'),
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Expanded(
            child: Text(
              words,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ),
          TextButton(onPressed: onOpen, child: const Text('Open')),
          IconButton(
            tooltip: 'Dismiss',
            onPressed: onDismiss,
            icon: const Icon(Icons.close, size: 16),
          ),
        ],
      ),
    );
  }
}

class _SearchIconPainter extends CustomPainter {
  const _SearchIconPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 24);
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.8
      ..strokeCap = StrokeCap.round;
    canvas.drawCircle(const Offset(11, 11), 6.5, stroke);
    canvas.drawLine(const Offset(16, 16), const Offset(20, 20), stroke);
  }

  @override
  bool shouldRepaint(_SearchIconPainter old) => old.color != color;
}
