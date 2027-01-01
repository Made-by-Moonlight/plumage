import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:plumage_gui/app_shell.dart';
import 'package:plumage_gui/atlas_screen.dart';
import 'package:plumage_gui/brain_desk.dart';
import 'package:plumage_gui/feature_page.dart';
import 'package:plumage_gui/image_sources.dart';
import 'package:plumage_gui/plume_watch_screen.dart';
import 'package:plumage_gui/project_screen.dart';
import 'package:plumage_gui/failures.dart';
import 'package:plumage_gui/item_sheet.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/markdown_text.dart';
import 'package:plumage_gui/piece_pages.dart';
import 'package:plumage_gui/plumes_screen.dart';
import 'package:plumage_gui/settings_screen.dart';
import 'package:plumage_gui/updates.dart';
import 'package:plumage_gui/work_screen.dart';

const waitingCard = CardDto(
  name: 'greeting',
  title: 'Greeting',
  subtitle: 'Paused on: Hello or hi?',
  kind: CardKind.work,
  level: CardLevel.standard,
  priority: false,
  status: CardStatus.waiting,
  when: 'waits for your answer, asked 3 min ago',
  tags: [],
  questionId: 'greeting-q1',
  withdrawn: false,
  canDelete: false,
  projectSuspended: false,
  linkLines: [],
  chain: [],
);

const mergeCard = CardDto(
  name: 'token-rotation',
  title: 'Rotate plume tokens daily',
  subtitle: 'unused',
  kind: CardKind.work,
  level: CardLevel.standard,
  priority: false,
  status: CardStatus.done,
  when: 'verified 1 min ago',
  tags: [],
  mergeWhy: 'It changes tools/rules.toml.',
  mergeGate: 'Your approval',
  mergePullRequest: 'https://forge.test/pull/1',
  withdrawn: false,
  canDelete: false,
  projectSuspended: false,
  linkLines: [],
  chain: [],
);

const columns = [
  ColumnDto(
    id: ColumnId.inProgress,
    heading: 'In progress',
    cards: [
      CardDto(
        name: 'token-rotation',
        title: 'Rotate plume tokens daily',
        subtitle: 'Rotate plume tokens daily',
        kind: CardKind.work,
        level: CardLevel.standard,
        priority: false,
        status: CardStatus.inProgress,
        holder: 'ethan-tawny',
        when: 'renewed 20 s ago',
        tags: ['auth', 'sessions'],
        withdrawn: false,
        canDelete: false,
        projectSuspended: false,
        linkLines: [],
        chain: [],
      ),
    ],
  ),
  ColumnDto(
    id: ColumnId.open,
    heading: 'Open',
    cards: [
      CardDto(
        name: 'verify-token-rotation',
        title: 'Checks token-rotation',
        subtitle: 'Checks token-rotation',
        kind: CardKind.verification,
        level: CardLevel.standard,
        priority: false,
        status: CardStatus.open,
        when: 'added 2 min ago',
        tags: ['auth'],
        withdrawn: false,
        canDelete: false,
        projectSuspended: false,
        linkLines: [],
        chain: [],
      ),
    ],
  ),
  ColumnDto(
    id: ColumnId.doneRecently,
    heading: 'Done in the last day',
    cards: [],
  ),
];

BoardDto boardWith(
  List<CardDto> waiting, {
  List<CardDto> withdrawn = const [],
}) => BoardDto(
  waiting: ColumnDto(
    id: ColumnId.waiting,
    heading: 'Waiting on a design decision',
    cards: waiting,
  ),
  columns: columns,
  withdrawn: ColumnDto(
    id: ColumnId.withdrawn,
    heading: 'Withdrawn',
    cards: withdrawn,
  ),
  decisions: [],
);

StatementDto statement(String text, {List<ChoiceDto> choices = const []}) =>
    StatementDto(
      question: text,
      whyItMatters: 'It is the first word a reader sees.',
      facts: 'The readme uses both words.',
      choices: choices,
    );

TurnDto turn(
  TurnKind kind,
  String by, {
  String? words,
  StatementDto? statement,
}) => TurnDto(
  kind: kind,
  by: by,
  age: '3 min ago',
  words: words,
  statement: statement,
);

QuestionDto question(
  String id,
  String text, {
  List<ChoiceDto> choices = const [],
  List<TurnDto> later = const [],
  QuestionStage stage = QuestionStage.awaitsPerson,
  String? awaitedContext,
}) {
  final asked = statement(text, choices: choices);
  final turns = [turn(TurnKind.asked, 'tawny', statement: asked), ...later];
  final latest = turns.lastWhere((turn) => turn.statement != null);
  return QuestionDto(
    id: id,
    item: 'greeting',
    itemTitle: 'Greet the reader',
    outcome: 'The page greets whoever opens it.',
    age: '3 min ago',
    stage: stage,
    awaitedContext: awaitedContext,
    statement: latest.statement!,
    turns: turns,
  );
}

const choices = [
  ChoiceDto(text: 'Hello', leadsTo: 'A formal page.'),
  ChoiceDto(text: 'Hi', leadsTo: 'A casual page.'),
];
final first = question('greeting-q1', 'Hello or hi?', choices: choices);
final second = question('footer-q1', 'Is a footer wanted?');
final wanted = turn(TurnKind.moreWanted, 'barn', words: 'Who reads it?');
final unclear = question(
  'greeting-q1',
  'Hello or hi?',
  choices: choices,
  later: [wanted],
  stage: QuestionStage.awaitsPlume,
  awaitedContext: 'Rotate tokens: waiting for more context on its question, nothing for you to do yet',
);
final explained = question(
  'greeting-q1',
  'Hello or hi?',
  choices: choices,
  later: [
    wanted,
    turn(
      TurnKind.explained,
      'snowy',
      statement: statement('Which word greets children?'),
    ),
  ],
);
final answered = question(
  'title-q1',
  'Which title?',
  later: [turn(TurnKind.answered, 'barn', words: 'The short one.')],
  stage: QuestionStage.settled,
);

Finder get designPage => find.byKey(const Key('new-project'));

PlumageApp app({
  BoardDto? board,
  BoardFailure? boardFailure,
  UnderWayDto? underWay,
  BoardFailure? underWayFailure,
  WorkView workView = WorkView.planned,
  DateTime? today,
  QuestionsDto? questions,
  int designSignOffs = 0,
  BoardFailure? designFailure,
  ClustersDto? clusters,
  BoardFailure? atlasFailure,
  PlumesDto? plumes,
  BoardFailure? plumesFailure,
  ProjectDesk? projectDesk,
  BoardDesk? boardDesk,
  AtlasDesk? atlasDesk,
  PricesDesk? pricesDesk,
  PlumeLimitDesk? limitDesk,
  PlumeWatchDesk? watchDesk,
  BrainDesk? brainDesk,
  UpdatesDesk? updatesDesk,
  PlumageColors colors = PlumageColors.night,
  ServerHere server = ServerHere.unknown,
  bool isStarting = false,
  String? startFailure,
  void Function()? onStart,
  bool opensOnQuestions = false,
  String? opensOnQuestion,
  Duration? projectRefresh,
  ImageSources? imageSources,
  int revision = 0,
  OpenLink? linkOpener,
  Future<String?> Function()? onResume,
}) => PlumageApp(
  colors: colors,
  linkOpener: linkOpener ?? (_) async {},
  home: AppShell(
    revision: revision,
    server: 'http://127.0.0.1:7457',
    board: board ?? boardWith(const []),
    boardFailure: boardFailure,
    underWay: underWay,
    underWayFailure: underWayFailure,
    workView: workView,
    today: today,
    questions: questions,
    designSignOffs: designSignOffs,
    designFailure: designFailure,
    clusters: clusters,
    atlasFailure: atlasFailure,
    plumes: plumes,
    plumesFailure: plumesFailure,
    projectDesk: projectDesk ?? FakeProjectDesk(),
    boardDesk: boardDesk ?? FakeBoardDesk(),
    atlasDesk: atlasDesk ?? FakeAtlasDesk(),
    pricesDesk: pricesDesk ?? FakePricesDesk(),
    limitDesk: limitDesk ?? FakePlumeLimitDesk(),
    watchDesk: watchDesk ?? FakePlumeWatchDesk(),
    brainDesk: brainDesk ?? FakeBrainDesk(),
    updatesDesk: updatesDesk,
    onResume: onResume,
    offer: StartOffer(
      server: server,
      isStarting: isStarting,
      failure: startFailure,
      onStart: onStart ?? () {},
    ),
    opensOnQuestions: opensOnQuestions,
    opensOnQuestion: opensOnQuestion,
    projectRefresh: projectRefresh,
    imageSources: imageSources ?? FakeImageSources(),
  ),
);

final longQuestion = question(
  'greeting-q2',
  'Which of these words should it say? ' * 6,
  choices: choices,
);

const workSample = WorkDto(
  id: 'plume-status',
  label: 'plume status',
  awaitingSignOff: [],
  archived: false,
  replies: 0,
  waiting: [
    WaitingDto(
      questionId: 'plume-status-q1',
      itemTitle: 'Plume status',
      by: 'wren',
      clock: '14:02',
      atMillis: 0,
      statement: StatementDto(
        question: 'Should a plume with no status yet show a blank line?',
        whyItMatters: 'Every plume row shows it.',
        facts: 'Both ways are used today.',
        choices: [
          ChoiceDto(text: 'Blank line', leadsTo: 'The row stays quiet.'),
        ],
      ),
    ),
  ],
);

const quietWork = WorkDto(
  id: 'tray-on-mac',
  label: 'tray on Mac',
  awaitingSignOff: [],
  archived: false,
  waiting: [],
  replies: 0,
);

const summarySample = ProjectSummaryDto(
  id: 'plumage',
  title: 'Plumage',
  open: [workSample, quietWork],
);

const chatSample = ProjectDto(
  id: 'plumage',
  title: 'Plumage',
  open: [workSample, quietWork],
  messages: [
    ChatMessageDto(
      work: 'plume-status',
      by: 'ana',
      isMe: true,
      ago: '3 h ago',
      clock: '10:00',
      atMillis: 0,
      day: 'Today',
      text: 'What should a plume with no status show?',
      images: [],
      designs: [],
      proposals: [],
      sent: [],
    ),
    ChatMessageDto(
      work: 'tray-on-mac',
      by: 'ana',
      isMe: true,
      ago: '2 h ago',
      clock: '10:00',
      atMillis: 0,
      day: 'Today',
      text: 'The tray needs to work on a Mac.',
      images: [],
      designs: [],
      proposals: [],
      sent: [],
    ),
    ChatMessageDto(
      work: 'plume-status',
      by: 'heron',
      isMe: false,
      ago: '1 h ago',
      clock: '14:02',
      atMillis: 0,
      day: 'Today',
      text: 'Decided: keep two status lines per item.',
      images: [],
      designs: [],
      proposals: [
        ChatProposalDto(
          id: 'plume-status-p1',
          decided: 'Keep two status lines per item',
          why: 'One line hides what a plume is doing.',
          considered: ['One line'],
          drafts: [
            ChatDraftDto(
              name: 'two-status-lines',
              title: 'Two status lines',
              outcome: 'Items show two status lines.',
              judge: [
                'Both lines read well at a glance.',
                'The second line stays short.',
              ],
            ),
          ],
        ),
      ],
      sent: [
        ChatSentDto(
          name: 'status-earlier',
          title: 'Earlier status',
          work: 'plume-status',
        ),
      ],
    ),
  ],
);

class FakeProjectDesk implements ProjectDesk {
  FakeProjectDesk({
    List<ProjectSummaryDto>? projects,
    this.chat = chatSample,
    this.failure,
  }) : projects = projects ?? [summarySample];

  List<ProjectSummaryDto> projects;
  ProjectDto chat;
  ProjectFailure? failure;
  final List<String> calls = [];
  final Set<String> archivedWork = {};
  final Map<String, Set<String>> kept = {};

  @override
  Future<Set<String>> folded(String project) async => {...?kept[project]};

  @override
  Future<void> fold(
    String project,
    String work, {
    required bool isFolded,
  }) async {
    final now = kept.putIfAbsent(project, () => {});
    if (isFolded) {
      now.add(work);
    } else {
      now.remove(work);
    }
  }

  WorkDto marked(WorkDto work) {
    final thread = [
      for (final message in chat.messages)
        if (message.work == work.id) message,
    ];
    final latest = thread.length > 1 ? thread.last : null;
    return WorkDto(
      id: work.id,
      label: work.label,
      awaitingSignOff: const [],
      archived: archivedWork.contains(work.id),
      waiting: work.waiting,
      designer: work.designer,
      replies: thread.isEmpty ? 0 : thread.length - 1,
      latestReply: latest == null
          ? null
          : LatestReplyDto(
              by: latest.by,
              isMe: latest.isMe,
              clock: latest.clock,
              text: latest.text,
            ),
    );
  }

  void arrives(String work, String text, {bool proposing = false}) {
    chat = ProjectDto(
      id: chat.id,
      title: chat.title,
      open: chat.open,
      messages: [
        ...chat.messages,
        ChatMessageDto(
          work: work,
          by: 'heron',
          isMe: false,
          ago: 'just now',
          clock: '10:00',
          atMillis: 0,
          day: 'Today',
          text: text,
          images: const [],
          designs: const [],
          proposals: [
            if (proposing)
              const ChatProposalDto(
                id: 'late-proposal',
                considered: [],
                drafts: [],
                decided: 'Keep it as it is',
              ),
          ],
          sent: [],
        ),
      ],
    );
  }

  void titles(String from, String to, String label, String answer) {
    arrives(from, answer);
    chat = ProjectDto(
      id: chat.id,
      title: chat.title,
      open: [
        ...chat.open,
        WorkDto(
          id: to,
          label: label,
          awaitingSignOff: const [],
          archived: false,
          waiting: const [],
          replies: 0,
        ),
      ],
      messages: [
        for (final message in chat.messages)
          message.work == from
              ? ChatMessageDto(
                  work: to,
                  by: message.by,
                  isMe: message.isMe,
                  ago: message.ago,
                  clock: message.clock,
                  atMillis: message.atMillis,
                  day: message.day,
                  text: message.text,
                  images: message.images,
                  designs: message.designs,
                  proposals: message.proposals,
                  sent: message.sent,
                )
              : message,
      ],
    );
  }

  List<WorkDto> shown(List<WorkDto> all, bool archived) => [
    for (final work in all)
      if (archived || !archivedWork.contains(work.id)) marked(work),
  ];

  Future<ProjectFailure?> did(String call) async {
    calls.add(call);
    return failure;
  }

  @override
  Future<ProjectList> list({bool archived = false}) async {
    calls.add('list ${archived ? 'with archived' : 'open'}');
    return (
      projects: [
        for (final listed in projects)
          ProjectSummaryDto(
            id: listed.id,
            title: listed.title,
            open: shown(listed.open, archived),
          ),
      ],
      failure: null,
    );
  }

  @override
  Future<ProjectRead> read(
    String project, {
    String? only,
    bool archived = false,
  }) async {
    calls.add('read $project ${only ?? 'all'}');
    if (only != null && !chat.open.any((work) => work.id == only)) {
      return (
        project: null,
        failure: const ProjectFailure(problem: ProjectProblem.unknownWork),
      );
    }
    final kept = [
      for (final message in chat.messages)
        if (only == null
            ? archived || !archivedWork.contains(message.work)
            : message.work == only)
          message,
    ];
    return (
      project: ProjectDto(
        id: chat.id,
        title: chat.title,
        open: shown(chat.open, archived || only != null),
        messages: kept,
        notice: chat.notice,
      ),
      failure: null,
    );
  }

  @override
  Future<ProjectStarted> start(String title) async {
    final refused = await did('start $title');
    return (
      project: refused == null
          ? ProjectSummaryDto(id: 'bill-splitter', title: title, open: const [])
          : null,
      failure: refused,
    );
  }

  @override
  Future<ProjectFailure?> checkImage(ImageDto image) async {
    calls.add('check ${image.name}');
    return image.name.endsWith('.txt')
        ? const ProjectFailure(problem: ProjectProblem.notAnImage)
        : null;
  }

  @override
  Future<ProjectFailure?> say(
    String project,
    String? work,
    String text,
    List<ImageDto> images, {
    String? question,
  }) async {
    final refused = await did(
      'say $project ${work ?? 'unnamed'} ${question == null ? '' : '[$question] '}$text'
      '${images.isEmpty ? '' : ' with ${images.map((image) => image.name).join(', ')}'}',
    );
    if (refused == null && work != null) {
      chat = ProjectDto(
        id: chat.id,
        title: chat.title,
        open: chat.open,
        messages: [
          ...chat.messages,
          ChatMessageDto(
            work: work,
            by: 'ana',
            isMe: true,
            ago: 'just now',
            clock: '10:00',
            atMillis: 0,
            day: 'Today',
            text: text,
            images: images,
            designs: const [],
            proposals: const [],
            sent: const [],
          ),
        ],
      );
    }
    return refused;
  }

  @override
  Future<ProjectArchived> archive(
    String project,
    List<String> work, {
    bool anyway = false,
  }) async {
    final refused = await did(
      'archive $project ${work.join(',')}${anyway ? ' anyway' : ''}',
    );
    if (refused != null) {
      return (waiting: const <String>[], failure: refused);
    }
    final waiting = [
      for (final open in chat.open)
        if (work.contains(open.id) && open.waiting.isNotEmpty) open.id,
    ];
    if (waiting.isNotEmpty && !anyway) {
      return (waiting: waiting, failure: null);
    }
    archivedWork.addAll(work);
    return (waiting: const <String>[], failure: null);
  }

  @override
  Future<ProjectFailure?> restore(String project, List<String> work) async {
    final refused = await did('restore $project ${work.join(',')}');
    if (refused == null) {
      archivedWork.removeAll(work);
    }
    return refused;
  }

  @override
  Future<ProjectFailure?> signOffDesign(
    String project,
    String name,
    int version,
  ) => did('sign off $project $name $version');

  @override
  Future<ProjectFailure?> changeMergeGates(
    String project,
    GateOperation operation,
    String gate,
    int place,
  ) => did('gates $project ${operation.name} $gate $place');

  @override
  Future<ProjectFailure?> setAerieAllowed(
    String project,
    String kind,
    bool allowed,
  ) => did('aerie $project $kind $allowed');

  @override
  Future<ProjectFailure?> suspendProject(
    String project, {
    required bool suspend,
  }) => did('${suspend ? 'suspend' : 'resume'} $project');

  @override
  Future<ProjectFailure?> acceptProposal(String project, String proposal) =>
      did('accept $project $proposal');

  @override
  Future<ProjectFailure?> discardProposal(String project, String proposal) =>
      did('discard $project $proposal');

  @override
  Future<ProjectFailure?> removeWork(String project, String work) async {
    final refused = await did('remove work $project $work');
    if (refused == null) {
      projects = [
        for (final listed in projects)
          ProjectSummaryDto(
            id: listed.id,
            title: listed.title,
            open: [
              for (final open in listed.open)
                if (open.id != work) open,
            ],
          ),
      ];
      chat = ProjectDto(
        id: chat.id,
        title: chat.title,
        open: [
          for (final open in chat.open)
            if (open.id != work) open,
        ],
        messages: [
          for (final message in chat.messages)
            if (message.work != work) message,
        ],
      );
    }
    return refused;
  }

  @override
  Future<ProjectFailure?> removeProject(String project) =>
      did('remove project $project');
}

QuestionsDto waitingOn(List<QuestionDto> asked) =>
    QuestionsDto(open: asked, unclear: const [], settled: const []);

const sampleItem = ItemDto(
  name: 'verify-token-rotation',
  title: 'Rotate plume tokens daily',
  kind: CardKind.work,
  level: CardLevel.standard,
  state: 'unclaimed, added 2 min ago',
  canChange: true,
  canDelete: true,
  isHeld: false,
  current: EditInput(
    outcome: 'No token lives longer than a day.',
    checks: 'just test',
    needs: '',
    paths: '',
    outOfScope: '',
    tags: 'auth',
    reads: 'design',
    repo: 'plumage',
    level: CardLevel.standard,
    giveBack: false,
  ),
  repo: 'plumage',
  reads: ['design'],
  tags: ['auth'],
  sections: [
    SectionDto(
      heading: 'Goal',
      rows: [
        RowDto(label: 'outcome', value: 'No token lives longer than a day.'),
      ],
    ),
    SectionDto(
      heading: 'Done when',
      rows: [RowDto(label: 'checks', value: 'just test')],
    ),
    SectionDto(
      heading: 'Edits',
      rows: [RowDto(label: 'kit', value: 'changed it 1 min ago')],
    ),
  ],
);

final sampleFeaturePage = FeaturePageDto(
  name: 'tickets',
  title: 'Idle tickets on the board',
  project: 'Plumage',
  what: 'The board lists only work that is really open.',
  why: 'Half of the 17 open tickets were withdrawn.',
  stretches: const [
    StretchDto(kind: StepKindDto.built, from: 0, to: 800),
    StretchDto(kind: StepKindDto.waiting, from: 800, to: 5000),
    StretchDto(kind: StepKindDto.waitingForPerson, from: 5000, to: 9000),
    StretchDto(kind: StepKindDto.merged, from: 9000, to: 10000),
  ],
  began: '2026-12-25 11:47',
  waited: null,
  ended: 'passed 2026-12-26 16:55',
  events: const [
    FeatureEventDto(
      number: 1,
      kind: EventKindDto.agreed,
      place: 0,
      title: 'You asked, and it was agreed',
      when: '2026-12-25 11:47, in the chat',
      body: 'Withdrawn work leaves the open list.',
      choices: [],
      did: 'Added 2 lines',
    ),
    FeatureEventDto(
      number: 2,
      kind: EventKindDto.question,
      place: 5000,
      title: 'Should tickets with no repo give a reason too?',
      when: '2026-12-26 03:02, asked by wren',
      body: 'Two cases still show nothing.',
      choices: [
        EventChoiceDto(text: 'Pass it as it is', chosen: false),
        EventChoiceDto(text: 'Require both', chosen: true),
      ],
      answer: EventAnswerDto(
        by: 'Answered by claude, an agent, for tawny, 12 h later',
        text: 'Require both.',
        byAgent: true,
      ),
      did: 'Added 1 line, changed 1 line',
    ),
    FeatureEventDto(
      number: 3,
      kind: EventKindDto.merged,
      place: 10000,
      title: 'It merged',
      when: '2026-12-26 16:55',
      body: 'Every check passed.',
      choices: [],
      did: 'No change to the spec',
    ),
  ],
  lines: [
    FeatureLineDto(
      first: 'Withdrawn work is not open.',
      now: 'Withdrawn work is not listed.',
      was: 'Withdrawn work is not open.',
      flag: 'Built differently: it shows a line but asks nothing.',
      agreedAtStart: true,
      changedBy: 2,
      causedBy: Uint32List.fromList([1, 2]),
      origin: 'changed by an answer you gave',
      fresh: false,
    ),
    FeatureLineDto(
      first: 'Work with no repo says so.',
      now: 'Work with no repo says so.',
      agreedAtStart: false,
      addedBy: 2,
      causedBy: Uint32List.fromList([2]),
      origin: 'new, from this conversation',
      fresh: true,
    ),
    FeatureLineDto(
      first: 'Every ticket gives its reason.',
      now: 'Every ticket gives its reason.',
      agreedAtStart: true,
      causedBy: Uint32List.fromList([1]),
      origin: 'in the first spec',
      fresh: false,
    ),
  ],
  leftOut: const [LeftOutDto(text: 'The live terminal', decidedIn: 2)],
  days: const [],
  hasSpec: true,
  judged: const [],
  judgedWhy: 'It was started before specs were kept',
  happened: const [
    HappenedDto(title: 'It merged', when: 'Sat 16:55'),
    HappenedDto(
      title: 'You decided both give a reason',
      when: 'Sat 15:02, added one line, changed one',
    ),
    HappenedDto(
      title: 'You asked, and it was agreed',
      when: 'Fri 11:47, first spec',
    ),
  ],
  pin: const PinDto(
    kind: PinKindDto.calm,
    heading: '',
    title: 'Talk about this work',
    said: 'Nothing waits for you here.',
  ),
  talk: const [
    TalkLineDto(
      speaker: SpeakerDto.plume,
      name: 'wren',
      clock: '03:02',
      day: 'Fri 25 Dec',
      paragraphs: ['Should tickets with no repo give a reason too?'],
    ),
    TalkLineDto(
      speaker: SpeakerDto.person,
      name: 'You',
      clock: '15:01',
      paragraphs: ['Require both.'],
    ),
    TalkLineDto(
      speaker: SpeakerDto.aerie,
      name: 'Aerie',
      clock: '15:02',
      paragraphs: ['wren is carrying on.'],
      told: 'Both kinds of ticket give a reason.',
    ),
  ],
  thread: const ThreadDto(
    project: 'plumage',
    work: 'tickets',
    title: 'Idle tickets on the board',
  ),
  hint: 'Ask about this work, or change something',
);

const samplePiece = PieceDto(
  name: 'pictures',
  title: 'Plumage draws a picture of each design',
  feature: 'tickets',
  project: 'Plumage',
  summary: 'Merged Sunday 22:30. It went through three plumes and was sent back once.',
  steps: [
    PieceStepDto(
      kind: StepKindDto.workedOut,
      when: 'Fri 11:00',
      title: 'Agreed in the chat',
      who: 'you and Aerie',
      took: '1 h',
      say: 'Every design shows as a picture.',
      log: [],
      sessions: [],
    ),
    PieceStepDto(
      kind: StepKindDto.waiting,
      when: 'Fri 12:00',
      title: 'Waited for a plume',
      who: '',
      took: '49 h',
      say: 'It waited for a plume to take it.',
      log: [],
      sessions: [],
    ),
    PieceStepDto(
      kind: StepKindDto.built,
      when: 'Sun 12:00',
      title: 'Built',
      who: 'kite, on codex',
      took: '4 h, \$0.84',
      say: 'Added the picture step.',
      log: [
        PieceLogDto(at: '12:40', text: 'First picture drawn', failed: false),
      ],
      sessions: [SessionRefDto(plume: 'kite', began: 1000)],
    ),
    PieceStepDto(
      kind: StepKindDto.checked,
      when: 'Sun 16:00',
      title: 'Checked, and sent back',
      who: 'wren, on claude sonnet',
      took: '1 h 30, \$0.21',
      say: 'One of three checks failed.',
      log: [
        PieceLogDto(
          at: '16:12',
          text: 'A picture for each design: passed',
          failed: false,
        ),
        PieceLogDto(
          at: '16:48',
          text: 'None blank: failed on 2 of 9 designs',
          failed: true,
        ),
      ],
      sessions: [SessionRefDto(plume: 'wren', began: 2000)],
    ),
    PieceStepDto(
      kind: StepKindDto.merged,
      when: 'Sun 21:30',
      title: 'Merged',
      who: 'Plumage',
      took: '1 h',
      say: 'Plumage merged it.',
      log: [],
      sessions: [],
    ),
  ],
);

const sampleFeaturePieces = FeaturePiecesDto(
  name: 'tickets',
  title: 'Idle tickets on the board',
  project: 'Plumage',
  summary: 'One of three pieces is in.',
  rows: [
    PieceRowDto(
      name: 'pictures',
      title: 'Plumage draws a picture of each design',
      spans: [
        PieceSpanDto(
          stretch: StretchDto(kind: StepKindDto.waiting, from: 0, to: 4000),
          words: 'waiting, 49 h',
        ),
        PieceSpanDto(
          stretch: StretchDto(kind: StepKindDto.built, from: 4000, to: 6500),
          who: 'kite',
          words: 'kite, built, 4 h',
        ),
        PieceSpanDto(
          stretch: StretchDto(kind: StepKindDto.merged, from: 6500, to: 7000),
          words: 'merged, 1 h',
        ),
      ],
      state: 'merged Sun 22:30',
      merged: true,
      atWork: false,
    ),
    PieceRowDto(
      name: 'signoff',
      title: 'A person signs off a design',
      spans: [
        PieceSpanDto(
          stretch: StretchDto(kind: StepKindDto.waiting, from: 0, to: 7000),
          words: 'waiting, 70 h',
        ),
        PieceSpanDto(
          stretch: StretchDto(kind: StepKindDto.built, from: 7000, to: 10000),
          who: 'finch',
          words: 'finch, built, 5 h',
        ),
      ],
      state: 'being built, 5 h',
      merged: false,
      atWork: true,
    ),
    PieceRowDto(
      name: 'later',
      title: 'A changed design needs a new sign-off',
      spans: [
        PieceSpanDto(
          stretch: StretchDto(kind: StepKindDto.waiting, from: 0, to: 10000),
          words: 'waiting, 77 h',
        ),
      ],
      state: 'waiting, 77 h',
      merged: false,
      atWork: false,
    ),
  ],
  whereTime: [
    TimeShareDto(
      kind: StepKindDto.built,
      words: '9 h built',
      millis: 9 * 3600000,
    ),
    TimeShareDto(
      kind: StepKindDto.waiting,
      words: '196 h waiting',
      millis: 196 * 3600000,
    ),
  ],
  ticks: [
    PieceTickDto(label: 'Fri 11:00', place: 0),
    PieceTickDto(label: 'Sat', place: 3500),
  ],
  said: [
    PieceSaidDto(
      place: 0,
      text: 'You asked for designs you can see and change in the chat',
    ),
  ],
  nowAt: 'Today 12:00',
);

WatchDto sampleSession({
  WatchPulseDto pulse = WatchPulseDto.over,
  String live = 'This session has ended. What is shown is where it ended.',
  List<WatchLineDto> lines = const [
    WatchLineDto(
      at: 0,
      kind: WatchKindDto.said,
      text: 'Reading how designs are stored.',
      output: '',
      result: '',
    ),
  ],
}) => WatchDto(
  plume: 'kite',
  title: 'Built',
  sub: "kite's session that began 2026-12-27",
  lines: lines,
  pulse: pulse,
  live: live,
);

RelatedDto related(
  String name,
  String title, {
  String? project = 'Plumage',
  PlannedStandingDto standing = PlannedStandingDto.waiting,
  String note = 'waiting',
  bool suspended = false,
}) => RelatedDto(
  name: name,
  title: title,
  project: project,
  standing: standing,
  note: note,
  suspended: suspended,
);

PlannedFeatureDto plannedFeature(
  String name,
  String title, {
  String? project = 'Plumage',
  String what = '',
  PlannedStandingDto standing = PlannedStandingDto.waiting,
  String note = 'waiting',
  bool held = false,
  required int column,
  required int row,
  List<String> needs = const [],
  List<RelatedDto> first = const [],
  List<RelatedDto> frees = const [],
  int? place,
}) => PlannedFeatureDto(
  name: name,
  title: title,
  project: project,
  what: what,
  standing: standing,
  note: note,
  held: held,
  column: column,
  row: row,
  needs: needs,
  first: first,
  frees: frees,
  freesCount: frees.length,
  place: place,
);

PlannedDto plannedOf(
  List<PlannedFeatureDto> features, {
  String head = '4 features planned, 1 can start now',
  String? aiming,
  List<AloneDto> onTheirOwn = const [],
  List<PlannedIdeaDto> ideas = const [],
  List<String> projects = const ['Murmur', 'Plumage'],
  String? only,
  bool hasSuspended = false,
}) => PlannedDto(
  features: features,
  onTheirOwn: onTheirOwn,
  ideas: ideas,
  projects: projects,
  hasSuspended: hasSuspended,
  only: only,
  aiming: aiming,
  head: head,
  rows: features.fold(
    0,
    (rows, one) => one.row + 1 > rows ? one.row + 1 : rows,
  ),
);

final samplePlanned = plannedOf(
  [
    plannedFeature(
      'designs',
      'Designs drawn in the chat',
      standing: PlannedStandingDto.underWay,
      note: 'being built',
      column: 0,
      row: 0,
      frees: [
        related('timeline', 'Work timeline'),
        related('page', 'Spec page'),
      ],
    ),
    plannedFeature(
      'history',
      'Record every step',
      what: 'Keeps when each step began and ended.',
      standing: PlannedStandingDto.canStart,
      note: 'can start now',
      column: 1,
      row: 0,
      frees: [
        related('timeline', 'Work timeline'),
        related('page', 'Spec page'),
      ],
    ),
    plannedFeature(
      'timeline',
      'Work timeline',
      what: 'One row per feature.',
      column: 2,
      row: 0,
      needs: ['designs', 'history'],
      first: [
        related(
          'designs',
          'Designs drawn in the chat',
          standing: PlannedStandingDto.underWay,
          note: 'being built',
        ),
        related(
          'history',
          'Record every step',
          standing: PlannedStandingDto.canStart,
          note: 'can start now',
        ),
      ],
      frees: [related('page', 'Spec page')],
    ),
    plannedFeature(
      'page',
      'Spec page',
      what: 'What a feature is, how that changed, and what changed it.',
      column: 3,
      row: 0,
      needs: ['timeline'],
      first: [
        related(
          'designs',
          'Designs drawn in the chat',
          standing: PlannedStandingDto.underWay,
          note: 'being built',
        ),
        related(
          'history',
          'Record every step',
          standing: PlannedStandingDto.canStart,
          note: 'can start now',
        ),
        related('timeline', 'Work timeline'),
      ],
      frees: [related('first', 'Murmur first version', project: 'Murmur')],
    ),
  ],
  onTheirOwn: [
    for (final title in [
      'Checks token-rotation',
      'Tests leave temp folders behind',
      'Drafts with no checks are refused',
      'Codex sessions end without handing in',
      'Change a repo address in place',
      'Show clearly that everything is paused',
    ])
      AloneDto(
        name: title == 'Checks token-rotation'
            ? 'verify-token-rotation'
            : title.toLowerCase().replaceAll(' ', '-'),
        title: title,
      ),
  ],
  ideas: [
    PlannedIdeaDto(
      project: 'Plumage',
      projectId: 'plumage',
      number: 122,
      title: 'Always have a designer around',
      level: IdeaLevelDto.workItOut,
      url: 'https://github.com/made/plumage/issues/122',
      source: 'GitHub #122',
    ),
    PlannedIdeaDto(
      project: 'Plumage',
      projectId: 'plumage',
      number: 162,
      title: 'Build output is cleaned up',
      level: IdeaLevelDto.buildIt,
      url: 'https://github.com/made/plumage/issues/162',
      source: 'GitHub #162',
    ),
  ],
);

class FakeBoardDesk implements BoardDesk {
  FakeBoardDesk({
    this.item = sampleItem,
    this.failure,
    this.featurePage,
    this.session,
    this.pieceList,
    this.onePiece,
    this.planned,
    this.plannedFailure,
  });

  WatchDto? session;
  FeaturePiecesDto? pieceList;
  PieceDto? onePiece;
  PlannedDto? planned;
  PlannedFailure? plannedFailure;

  FeaturePageDto? featurePage;
  ItemDto item;
  CurateFailure? failure;
  final List<String> calls = [];
  final List<EditInput> edits = [];

  Future<CurateFailure?> did(String call) async {
    calls.add(call);
    final refused = failure;
    failure = null;
    return refused;
  }

  @override
  Future<Opened> open(String name) async {
    calls.add('open $name');
    return (item: item, failure: null);
  }

  @override
  Future<FeatureOpened> openFeature(String name) async {
    calls.add('openFeature $name');
    return (page: featurePage ?? sampleFeaturePage, failure: null);
  }

  @override
  Future<PiecesOpened> openPieces(String feature) async {
    calls.add('openPieces $feature');
    return (pieces: pieceList ?? sampleFeaturePieces, failure: null);
  }

  @override
  Future<PieceOpened> openPiece(String piece, String feature) async {
    calls.add('openPiece $piece $feature');
    return (piece: onePiece ?? samplePiece, failure: null);
  }

  @override
  Future<SessionOpened> readSession(
    String plume,
    int began,
    String title,
  ) async {
    calls.add('readSession $plume $began');
    final shown = session ?? sampleSession();
    return (watched: shown, failed: false);
  }

  @override
  Future<PlannedOpened> openPlanned(String? only, String? aim) async {
    calls.add('openPlanned ${only ?? '-'} ${aim ?? '-'}');
    return (planned: planned ?? samplePlanned, failure: plannedFailure);
  }

  @override
  Future<CurateFailure?> aimFor(String name, bool on) =>
      did('aimFor $name $on');

  @override
  Future<ProjectFailure?> setIdeaLevel(
    String project,
    int number,
    IdeaLevelDto level,
  ) async {
    calls.add('setIdeaLevel $project $number ${level.name}');
    return null;
  }

  @override
  Future<CurateFailure?> withdraw(String name, String reason) async {
    final refused = await did('withdraw $name $reason');
    if (refused == null) {
      item = ItemDto(
        name: item.name,
        title: item.title,
        kind: item.kind,
        level: item.level,
        state: 'unclaimed, withdrawn by kit 0 s ago',
        withdrawn: WithdrawnDto(by: 'kit', age: '0 s ago', reason: reason),
        canChange: false,
        canDelete: item.canDelete,
        current: item.current,
        isHeld: false,
        sections: item.sections,
        repo: item.repo,
        reads: item.reads,
        tags: item.tags,
      );
    }
    return refused;
  }

  @override
  Future<CurateFailure?> edit(String name, EditInput changes) {
    edits.add(changes);
    if (changes.level case final level?) {
      item = ItemDto(
        name: item.name,
        title: item.title,
        kind: item.kind,
        level: level,
        state: item.state,
        withdrawn: item.withdrawn,
        canChange: item.canChange,
        canDelete: item.canDelete,
        isHeld: item.isHeld,
        current: item.current,
        sections: item.sections,
        repo: item.repo,
        reads: item.reads,
        tags: item.tags,
      );
    }
    return did('edit $name');
  }

  @override
  Future<CurateFailure?> delete(List<String> names) =>
      did('delete ${names.join(' ')}');
}

const emptyClusters = ClustersDto(areas: [], links: []);

const sampleClusters = ClustersDto(
  areas: [
    AreaDto(
      tag: 'auth',
      items: 3,
      open: 1,
      waiting: 1,
      plumes: ['ethan-tawny', 'ci-pygmy'],
    ),
    AreaDto(
      tag: 'sessions',
      items: 2,
      open: 1,
      waiting: 0,
      plumes: ['ci-pygmy'],
    ),
  ],
  links: [AreaLinkDto(first: 'auth', second: 'sessions', shared: 1)],
);

const unavailablePlumesClusters = ClustersDto(
  areas: [AreaDto(tag: 'auth', items: 2, open: 1, waiting: 0)],
  links: [],
);

const zeroPlumesClusters = ClustersDto(
  areas: [
    AreaDto(tag: 'auth', items: 4, open: 2, waiting: 0, plumes: []),
    AreaDto(tag: 'docs', items: 1, open: 1, waiting: 0, plumes: []),
  ],
  links: [AreaLinkDto(first: 'auth', second: 'docs', shared: 1)],
);

const richClusters = ClustersDto(
  areas: [
    AreaDto(
      tag: 'auth',
      items: 18,
      open: 5,
      waiting: 0,
      plumes: ['ethan-tawny', 'wren'],
    ),
    AreaDto(tag: 'board', items: 9, open: 3, waiting: 0, plumes: ['ci-pygmy']),
    AreaDto(
      tag: 'sessions',
      items: 4,
      open: 2,
      waiting: 0,
      plumes: ['ethan-tawny'],
    ),
    AreaDto(tag: 'presence', items: 6, open: 1, waiting: 2, plumes: ['barn']),
    AreaDto(tag: 'docs', items: 1, open: 1, waiting: 0, plumes: []),
  ],
  links: [
    AreaLinkDto(first: 'auth', second: 'sessions', shared: 6),
    AreaLinkDto(first: 'auth', second: 'board', shared: 3),
    AreaLinkDto(first: 'board', second: 'presence', shared: 2),
    AreaLinkDto(first: 'board', second: 'docs', shared: 1),
  ],
);

const craftedFocus = FocusDto(
  area: AreaDto(
    tag: 'auth',
    items: 3,
    open: 1,
    waiting: 1,
    plumes: ['ethan-tawny', 'ci-pygmy'],
    plumeCrafts: [
      PlumeCraftDto(plume: 'ethan-tawny', craft: 'claude opus (high)'),
    ],
  ),
  neighbours: [],
  links: [],
);

const sampleFocus = FocusDto(
  area: AreaDto(
    tag: 'auth',
    items: 3,
    open: 1,
    waiting: 1,
    plumes: ['ethan-tawny', 'ci-pygmy'],
  ),
  neighbours: [
    NeighbourDto(
      area: AreaDto(
        tag: 'sessions',
        items: 2,
        open: 1,
        waiting: 0,
        plumes: ['ci-pygmy'],
      ),
      steps: 1,
    ),
  ],
  links: [AreaLinkDto(first: 'auth', second: 'sessions', shared: 1)],
);

const emptyLineage = LineageDto(
  decisions: [],
  work: [],
  verifications: [],
  questions: [],
  reworks: [],
);

const sampleLineage = LineageDto(
  decisions: [
    LineageDecisionDto(
      id: 'plume-identity-d1',
      decided: 'Rotate plume tokens daily',
      work: ['token-rotation'],
      ruling: null,
    ),
  ],
  work: [
    LineageItemDto(
      name: 'token-rotation',
      title: 'Rotate plume tokens daily',
      status: CardStatus.inProgress,
      decision: 'plume-identity-d1',
      verifications: ['verify-token-rotation'],
      questions: [],
    ),
  ],
  verifications: [
    LineageItemDto(
      name: 'verify-token-rotation',
      title: 'Checks token-rotation',
      status: CardStatus.open,
      verifies: 'token-rotation',
      verifications: [],
      questions: [],
    ),
  ],
  questions: [],
  reworks: [],
);

const reworkLineage = LineageDto(
  decisions: [
    LineageDecisionDto(
      id: 'plume-identity-d1',
      decided: 'Rotate plume tokens daily',
      work: ['token-rotation', 'token-rotation-rework-1'],
      ruling: LineageRulingDto(
        why: 'it limits a leaked token to a day.',
        considered: ['Hourly rotation', 'Lifetime tokens'],
        author: 'Worded by ana, 2 min ago (first by ana, 5 min ago)',
      ),
    ),
    LineageDecisionDto(
      id: 'brains-d1',
      decided: 'Store brains in SQLite locally',
      work: ['brain-export'],
      ruling: LineageRulingDto(
        why: 'Local storage keeps every plume fast offline.',
        considered: ['Remote object store'],
        author: 'Decided by bob, 1 min ago',
      ),
    ),
  ],
  work: [
    LineageItemDto(
      name: 'token-rotation',
      title: 'Rotate plume tokens daily',
      status: CardStatus.done,
      decision: 'plume-identity-d1',
      verifications: ['verify-token-rotation'],
      questions: [],
    ),
    LineageItemDto(
      name: 'token-rotation-rework-1',
      title: 'Fix token rotation on rejoin',
      status: CardStatus.waiting,
      decision: 'plume-identity-d1',
      reworks: 'token-rotation',
      verifications: ['verify-token-rotation-rework-1'],
      questions: ['greeting-q1'],
      waitingOn: 'greeting-q1',
    ),
    LineageItemDto(
      name: 'brain-export',
      title: 'Export local brains',
      status: CardStatus.inProgress,
      decision: 'brains-d1',
      verifications: ['verify-brain-export'],
      questions: [],
    ),
  ],
  verifications: [
    LineageItemDto(
      name: 'verify-token-rotation',
      title: 'Checks token-rotation',
      status: CardStatus.done,
      verifies: 'token-rotation',
      verifications: [],
      questions: [],
    ),
    LineageItemDto(
      name: 'verify-token-rotation-rework-1',
      title: 'Checks token-rotation-rework-1',
      status: CardStatus.open,
      verifies: 'token-rotation-rework-1',
      verifications: [],
      questions: [],
    ),
    LineageItemDto(
      name: 'verify-brain-export',
      title: 'Checks brain-export',
      status: CardStatus.open,
      verifies: 'brain-export',
      verifications: [],
      questions: [],
    ),
  ],
  questions: [
    LineageQuestionDto(
      id: 'greeting-q1',
      item: 'token-rotation-rework-1',
      asked: 'Should a rejoining plume keep a rotated token?',
    ),
  ],
  reworks: [
    ReworkDto(work: 'token-rotation', rework: 'token-rotation-rework-1'),
  ],
);

class FakeAtlasDesk implements AtlasDesk {
  FakeAtlasDesk({
    this.clustersData = emptyClusters,
    this.focusData = sampleFocus,
    this.focusByTag = const {},
    this.lineageData = emptyLineage,
    this.failure,
  });

  ClustersDto clustersData;
  FocusDto focusData;
  Map<String, FocusDto> focusByTag;
  LineageDto lineageData;
  AtlasFailure? failure;
  final List<String> calls = [];

  @override
  Future<ClustersResult> clusters() async {
    calls.add('clusters');
    if (failure != null) {
      return (clusters: null, failure: failure);
    }
    return (clusters: clustersData, failure: null);
  }

  @override
  Future<FocusResult> focus(String tag) async {
    calls.add('focus $tag');
    if (failure != null) {
      return (focus: null, failure: failure);
    }
    return (focus: focusByTag[tag] ?? focusData, failure: null);
  }

  @override
  Future<LineageResult> lineage() async {
    calls.add('lineage');
    if (failure != null) {
      return (lineage: null, failure: failure);
    }
    return (lineage: lineageData, failure: null);
  }
}

const twoStepFocus = FocusDto(
  area: AreaDto(
    tag: 'auth',
    items: 18,
    open: 5,
    waiting: 1,
    plumes: ['ethan-tawny'],
  ),
  neighbours: [
    NeighbourDto(
      area: AreaDto(tag: 'sessions', items: 4, open: 2, waiting: 0, plumes: []),
      steps: 1,
    ),
    NeighbourDto(
      area: AreaDto(tag: 'board', items: 9, open: 3, waiting: 0, plumes: []),
      steps: 1,
    ),
    NeighbourDto(
      area: AreaDto(tag: 'deploy', items: 3, open: 1, waiting: 0, plumes: []),
      steps: 1,
    ),
    NeighbourDto(
      area: AreaDto(tag: 'presence', items: 6, open: 1, waiting: 0, plumes: []),
      steps: 2,
    ),
  ],
  links: [
    AreaLinkDto(first: 'auth', second: 'sessions', shared: 6),
    AreaLinkDto(first: 'auth', second: 'board', shared: 4),
    AreaLinkDto(first: 'auth', second: 'deploy', shared: 3),
    AreaLinkDto(first: 'board', second: 'presence', shared: 2),
  ],
);

const boardFocus = FocusDto(
  area: AreaDto(tag: 'board', items: 9, open: 3, waiting: 0, plumes: null),
  neighbours: [],
  links: [],
);

class FakePlumeWatchDesk implements PlumeWatchDesk {
  FakePlumeWatchDesk({this.entries = const [], Map<String, WatchDto>? sessions})
    : sessions = sessions ?? {};

  List<WatchEntryDto>? entries;
  final Map<String, WatchDto> sessions;
  final List<String> opened = [];
  final List<String> paused = [];
  final List<String> resumed = [];
  String? refusal;

  @override
  Future<List<WatchEntryDto>?> list() async => entries;

  @override
  Future<String?> pause(String plume) async {
    paused.add(plume);
    return refusal;
  }

  @override
  Future<String?> resume(String plume) async {
    resumed.add(plume);
    return refusal;
  }

  @override
  Future<WatchDto?> open(String plume) async {
    opened.add(plume);
    return sessions[plume];
  }
}

class FakePlumeLimitDesk implements PlumeLimitDesk {
  FakePlumeLimitDesk({this.failure});

  final LimitFailure? failure;
  final List<int?> sent = [];

  @override
  Future<LimitFailure?> setLimit(int? limit) async {
    sent.add(limit);
    return failure;
  }
}

class FakePricesDesk implements PricesDesk {
  FakePricesDesk({List<PriceDto>? prices, this.failure})
    : table = prices ?? [sonnet];

  static const sonnet = PriceDto(
    model: 'claude-sonnet-5-5',
    input: '2.00',
    output: '10.00',
    cacheRead: '0.10',
    setOn: '2026-11-03',
  );

  List<PriceDto> table;
  PriceFailure? failure;
  final List<PriceInput> sent = [];

  @override
  Future<PriceTable> prices() async {
    final refused = failure;
    if (refused != null) {
      return (prices: null, failure: refused);
    }
    return (prices: List.of(table), failure: null);
  }

  @override
  Future<PriceSet> setPrice(PriceInput input) async {
    sent.add(input);
    final refused = failure;
    if (refused != null) {
      return (price: null, failure: refused);
    }
    final kept = PriceDto(
      model: input.model,
      input: input.input,
      output: input.output,
      cacheRead: input.cacheRead.isEmpty ? null : input.cacheRead,
      cacheWrite: input.cacheWrite.isEmpty ? null : input.cacheWrite,
      setOn: '2026-12-20',
    );
    table = [
      for (final price in table)
        if (price.model != kept.model) price,
      kept,
    ];
    return (price: kept, failure: null);
  }
}

BrainEntryDto brainEntry(
  String name, {
  BrainKind kind = BrainKind.lesson,
  String text = 'Something worth knowing.',
  List<String> repos = const ['plumage'],
  List<String> paths = const [],
  List<String> tags = const ['roost'],
  List<String> links = const [],
  bool stale = false,
  String? flag,
}) => BrainEntryDto(
  name: name,
  title: '${name[0].toUpperCase()}${name.substring(1).replaceAll('-', ' ')}',
  kind: kind,
  text: text,
  size: text.length,
  repos: repos,
  paths: paths,
  tags: tags,
  links: [
    for (final link in links)
      BrainLinkDto(
        name: link,
        title: '${link[0].toUpperCase()}${link.substring(1)}',
        held: true,
      ),
  ],
  confirmedAt: '0d5e4ee',
  stale: stale,
  flag: flag,
);

BrainDto brainOf(
  List<BrainEntryDto> entries, {
  List<BrokenPageDto> broken = const [],
  bool changed = true,
}) {
  int count(bool Function(BrainEntryDto) test) => entries.where(test).length;
  final stale = count((one) => one.stale);
  final flagged = count((one) => one.flag != null) + broken.length;
  int kinds(BrainKind kind) => count((one) => one.kind == kind);
  return BrainDto(
    entries: entries,
    broken: broken,
    counts: [
      BrainCountDto(
        filter: BrainFilterChoice.all,
        count: entries.length + broken.length,
      ),
      BrainCountDto(
        filter: BrainFilterChoice.decisions,
        count: kinds(BrainKind.decision),
      ),
      BrainCountDto(
        filter: BrainFilterChoice.features,
        count: kinds(BrainKind.feature),
      ),
      BrainCountDto(
        filter: BrainFilterChoice.lessons,
        count: kinds(BrainKind.lesson),
      ),
      BrainCountDto(
        filter: BrainFilterChoice.repos,
        count: kinds(BrainKind.repo),
      ),
      BrainCountDto(filter: BrainFilterChoice.stale, count: stale),
      BrainCountDto(filter: BrainFilterChoice.flagged, count: flagged),
    ],
    repos: kinds(BrainKind.repo),
    stale: stale,
    flagged: flagged,
    freshness: 'synced 2 min ago',
    limit: 600,
    changed: changed,
  );
}

final sampleBrain = brainOf(
  [
    brainEntry(
      'ci-identity',
      text: 'The roost refuses to work without a git identity.',
      paths: ['crates/simulation/tests/roost.rs'],
      links: ['identity', 'try-every-pr'],
    ),
    brainEntry(
      'identity',
      kind: BrainKind.decision,
      text: 'Roosts commit as the machine git identity.',
      links: ['ci-identity'],
    ),
    brainEntry(
      'try-every-pr',
      kind: BrainKind.decision,
      text: 'The install trial runs on every PR.',
      repos: ['plumage', 'homebrew-tap'],
      links: ['ci-identity'],
    ),
    brainEntry(
      'linear',
      kind: BrainKind.decision,
      text: 'Main stays linear.',
      paths: ['crates/backend/app/src/merging.rs'],
      stale: true,
    ),
    brainEntry(
      'atlas',
      kind: BrainKind.feature,
      text: 'Clusters, focus and lineage views.',
    ),
    brainEntry(
      'pg-tls',
      text: 'Postgres over TLS uses rustls.',
      flag: 'over the limit: 812 of 600',
    ),
    brainEntry(
      'plumage',
      kind: BrainKind.repo,
      text: 'The server, roost, CLI, TUI and desktop app.',
      repos: ['plumage'],
    ),
  ],
  broken: [
    const BrokenPageDto(
      name: 'hand-edited',
      title: 'Hand edited',
      problem: 'the front matter is never closed',
    ),
  ],
);

GraphDto graphOf(
  List<BrainEntryDto> entries, {
  GraphScope scope = GraphScope.everything,
  String? focus,
}) {
  final nodes = [
    for (final entry in entries)
      if (scope != GraphScope.neighbourhood ||
          focus == null ||
          entry.name == focus ||
          entry.links.any((link) => link.name == focus) ||
          entries
              .firstWhere((one) => one.name == focus)
              .links
              .any((link) => link.name == entry.name))
        entry,
  ];
  final index = {for (final (at, node) in nodes.indexed) node.name: at};
  return GraphDto(
    nodes: [
      for (final node in nodes)
        GraphNodeDto(
          name: node.name,
          title: node.title,
          kind: node.kind,
          radius: node.kind == BrainKind.repo
              ? 12
              : 6 + node.links.length * 1.3,
          links: node.links.length,
          group: scope == GraphScope.clusters ? 0 : null,
        ),
    ],
    edges: [
      for (final node in nodes)
        for (final link in node.links)
          if (index.containsKey(link.name) &&
              index[node.name]! < index[link.name]!)
            GraphEdgeDto(
              from: index[node.name]!,
              to: index[link.name]!,
              shared: false,
            ),
    ],
    groups: scope == GraphScope.clusters ? ['plumage'] : const [],
    width: 600,
    height: 560,
    positions: Float32List.fromList([
      for (final (at, _) in nodes.indexed) ...[
        60.0 + (at % 10) * 50,
        60.0 + (at ~/ 10) * 50,
      ],
    ]),
  );
}

class FakeBrainDesk implements BrainDesk {
  FakeBrainDesk({BrainDto? brain, this.failure, this.settleAfter = 3})
    : brain = brain ?? sampleBrain;

  BrainDto brain;
  BrainFailure? failure;
  int settleAfter;
  final List<String> calls = [];
  final List<String> searches = [];
  final List<({int index, double x, double y})> pins = [];
  final List<({GraphScope scope, GraphClusterBy by, String? focus, int hops})>
  graphs = [];
  int steps = 0;
  GraphDto? built;

  @override
  Future<BrainResult> load() async {
    calls.add('load');
    final problem = failure;
    return problem == null
        ? (brain: brain, failure: null)
        : (brain: null, failure: problem);
  }

  @override
  Future<ListResult> list(BrainFilterChoice filter, String query) async {
    calls.add('list ${filter.name} $query');
    if (query.isNotEmpty) {
      searches.add(query);
    }
    bool passes(BrainEntryDto entry) => switch (filter) {
      BrainFilterChoice.all => true,
      BrainFilterChoice.decisions => entry.kind == BrainKind.decision,
      BrainFilterChoice.features => entry.kind == BrainKind.feature,
      BrainFilterChoice.lessons => entry.kind == BrainKind.lesson,
      BrainFilterChoice.repos => entry.kind == BrainKind.repo,
      BrainFilterChoice.stale => entry.stale,
      BrainFilterChoice.flagged => entry.flag != null,
    };
    final words = query.toLowerCase();
    final rows = [
      for (final entry in brain.entries)
        if (passes(entry) &&
            (words.isEmpty ||
                entry.title.toLowerCase().contains(words) ||
                entry.text.toLowerCase().contains(words)))
          BrainRowDto(
            name: entry.name,
            how: words.isEmpty ? null : RowHow.related,
            broken: false,
          ),
      if (words.isEmpty &&
          (filter == BrainFilterChoice.all ||
              filter == BrainFilterChoice.flagged))
        for (final page in brain.broken)
          BrainRowDto(name: page.name, how: null, broken: true),
    ];
    return (list: BrainListDto(rows: rows, byMeaning: false), failure: null);
  }

  @override
  Future<GraphDto> graph(
    GraphScope scope,
    GraphClusterBy by,
    String? focus,
    int hops,
  ) async {
    graphs.add((scope: scope, by: by, focus: focus, hops: hops));
    steps = 0;
    return built = graphOf(brain.entries, scope: scope, focus: focus);
  }

  @override
  Future<GraphFrameDto> step() async {
    steps++;
    final at = built?.positions ?? Float32List(0);
    return GraphFrameDto(positions: at, settled: steps >= settleAfter);
  }

  @override
  Future<void> pin(int index, double x, double y) async {
    pins.add((index: index, x: x, y: y));
  }

  @override
  Future<void> release() async => calls.add('release');

  @override
  Future<void> reheat() async {
    calls.add('reheat');
    steps = 0;
  }
}

const _showcaseNames = [
  'ethan-tawny',
  'ci-pygmy',
  'priya-elf',
  'sam-hawk',
  'ethan-barn',
  'ethan-snowy',
  'ci-boobook',
  'wren',
  'kite',
  'heron',
  'finch',
  'plover',
  'tern',
  'swift',
  'lark',
  'rook',
  'dunlin',
  'avocet',
  'siskin',
  'twite',
  'merlin',
  'osprey',
  'pipit',
  'linnet',
  'bunting',
  'crake',
  'smew',
  'teal',
  'knot',
  'ruff',
  'snipe',
  'stint',
  'veery',
  'whinchat',
  'yellowhammer',
  'nightjar',
  'dipper',
  'redpoll',
  'brambling',
  'fieldfare',
];

List<String> _showcasePlumes(int from, int count) => [
  for (var at = from; at < from + count; at++)
    at < _showcaseNames.length
        ? _showcaseNames[at]
        : '${_showcaseNames[at % _showcaseNames.length]}-${at ~/ _showcaseNames.length + 1}',
];

final showcaseClusters = ClustersDto(
  areas: [
    AreaDto(
      tag: 'auth',
      items: 48,
      open: 61,
      waiting: 0,
      plumes: ['ethan-tawny', ..._showcasePlumes(1, 47)],
    ),
    AreaDto(
      tag: 'deploy',
      items: 26,
      open: 12,
      waiting: 0,
      plumes: _showcasePlumes(48, 26),
    ),
    AreaDto(
      tag: 'sessions',
      items: 21,
      open: 9,
      waiting: 0,
      plumes: ['ethan-tawny', ..._showcasePlumes(74, 20)],
    ),
    AreaDto(
      tag: 'atlas',
      items: 12,
      open: 5,
      waiting: 0,
      plumes: _showcasePlumes(94, 12),
    ),
    AreaDto(
      tag: 'board',
      items: 30,
      open: 14,
      waiting: 0,
      plumes: _showcasePlumes(106, 30),
    ),
    AreaDto(
      tag: 'presence',
      items: 17,
      open: 6,
      waiting: 2,
      plumes: _showcasePlumes(136, 17),
    ),
    AreaDto(
      tag: 'docs',
      items: 5,
      open: 2,
      waiting: 0,
      plumes: _showcasePlumes(153, 5),
    ),
    AreaDto(
      tag: 'brains',
      items: 9,
      open: 3,
      waiting: 0,
      plumes: _showcasePlumes(158, 9),
    ),
    AreaDto(
      tag: 'billing',
      items: 6,
      open: 2,
      waiting: 0,
      plumes: _showcasePlumes(167, 6),
    ),
    AreaDto(tag: 'ui', items: 0, open: 1, waiting: 0, plumes: []),
  ],
  links: [
    AreaLinkDto(first: 'auth', second: 'sessions', shared: 6),
    AreaLinkDto(first: 'auth', second: 'board', shared: 4),
    AreaLinkDto(first: 'auth', second: 'deploy', shared: 3),
    AreaLinkDto(first: 'auth', second: 'atlas', shared: 2),
    AreaLinkDto(first: 'auth', second: 'brains', shared: 2),
    AreaLinkDto(first: 'auth', second: 'presence', shared: 2),
    AreaLinkDto(first: 'board', second: 'presence', shared: 3),
    AreaLinkDto(first: 'board', second: 'atlas', shared: 3),
    AreaLinkDto(first: 'board', second: 'billing', shared: 1),
    AreaLinkDto(first: 'sessions', second: 'atlas', shared: 1),
    AreaLinkDto(first: 'brains', second: 'docs', shared: 1),
  ],
);

final showcaseFocus = FocusDto(
  area: showcaseClusters.areas.first,
  neighbours: [
    for (final tag in ['deploy', 'sessions', 'brains'])
      NeighbourDto(
        area: showcaseClusters.areas.firstWhere((area) => area.tag == tag),
        steps: 1,
      ),
    NeighbourDto(
      area: showcaseClusters.areas.firstWhere((area) => area.tag == 'presence'),
      steps: 2,
    ),
  ],
  links: [
    AreaLinkDto(first: 'auth', second: 'sessions', shared: 6),
    AreaLinkDto(first: 'auth', second: 'board', shared: 4),
    AreaLinkDto(first: 'auth', second: 'deploy', shared: 3),
  ],
);

LineageItemDto _work(
  String name,
  String decision,
  CardStatus status,
  List<String> checks,
) => LineageItemDto(
  name: name,
  title: name,
  status: status,
  decision: decision,
  verifications: checks,
  questions: const [],
);

LineageItemDto _check(String name, String of, CardStatus status) =>
    LineageItemDto(
      name: name,
      title: name,
      status: status,
      verifies: of,
      verifications: const [],
      questions: const [],
    );

final showcaseLineage = LineageDto(
  decisions: const [
    LineageDecisionDto(
      id: 'rotate-plume-tokens-daily',
      decided: 'Rotate plume tokens daily',
      work: ['token-rotation', 'token-renewal-frame'],
      ruling: LineageRulingDto(
        why: 'Plume tokens expire after 24 hours and are renewed over the live connection, so a leaked token is useful for a day at most.',
        considered: ['Rotate weekly'],
        author: 'Decided by Ethan, with the design agent, today at 15:12',
      ),
    ),
    LineageDecisionDto(
      id: 'claims-expire-quickly',
      decided: 'Claims expire quickly',
      work: ['claim-sweeper', 'atomic-claims', 'rejoin-replay'],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'invitations-are-scoped',
      decided: 'Invitations are scoped',
      work: ['scoped-invitations', 'sso-invitations'],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'plume-identity-is-token',
      decided: 'A plume is its token',
      work: ['audit-log-auth'],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'token-revocation-on-rejoin',
      decided: 'A rejoining plume keeps or loses a rotated token',
      work: [],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'brains-local-or-db',
      decided: 'Brains live in a local database',
      work: ['brain-export-import'],
      ruling: null,
    ),
  ],
  work: [
    _work(
      'token-rotation',
      'rotate-plume-tokens-daily',
      CardStatus.inProgress,
      ['verify-token-rotation'],
    ),
    _work('token-renewal-frame', 'rotate-plume-tokens-daily', CardStatus.open, [
      'verify-renewal-under-load',
    ]),
    _work('claim-sweeper', 'claims-expire-quickly', CardStatus.inProgress, [
      'verify-claim-expiry',
    ]),
    _work('atomic-claims', 'claims-expire-quickly', CardStatus.done, [
      'verify-atomic-claims',
    ]),
    LineageItemDto(
      name: 'rejoin-replay',
      title: 'rejoin-replay',
      status: CardStatus.waiting,
      decision: 'claims-expire-quickly',
      verifications: const [],
      questions: const ['rejoin-q1'],
      waitingOn: 'rejoin-q1',
    ),
    _work(
      'scoped-invitations',
      'invitations-are-scoped',
      CardStatus.inProgress,
      ['verify-scoped-invitations'],
    ),
    _work('sso-invitations', 'invitations-are-scoped', CardStatus.open, []),
    _work('audit-log-auth', 'plume-identity-is-token', CardStatus.open, []),
    _work('brain-export-import', 'brains-local-or-db', CardStatus.inProgress, [
      'verify-brain-export',
    ]),
  ],
  verifications: [
    _check('verify-token-rotation', 'token-rotation', CardStatus.done),
    _check('verify-renewal-under-load', 'token-renewal-frame', CardStatus.open),
    _check('verify-claim-expiry', 'claim-sweeper', CardStatus.inProgress),
    _check('verify-atomic-claims', 'atomic-claims', CardStatus.done),
    _check('verify-scoped-invitations', 'scoped-invitations', CardStatus.open),
    _check('verify-brain-export', 'brain-export-import', CardStatus.open),
  ],
  questions: const [
    LineageQuestionDto(
      id: 'rejoin-q1',
      item: 'rejoin-replay',
      asked: 'Should a rejoining plume keep a token that rotated while it was lost?',
      answeredBy: 'token-revocation-on-rejoin',
    ),
  ],
  reworks: const [],
);

CardDto _showcaseCard(
  String name,
  String subtitle,
  CardStatus status,
  List<String> tags, {
  String? holder,
  String when = 'added 2 min ago',
  CardKind kind = CardKind.work,
  String? questionId,
}) => CardDto(
  name: name,
  title: subtitle,
  subtitle: subtitle,
  kind: kind,
  level: CardLevel.standard,
  priority: false,
  status: status,
  holder: holder,
  when: when,
  tags: tags,
  questionId: questionId,
  withdrawn: false,
  canDelete: false,
  projectSuspended: false,
  linkLines: const [],
  chain: const [],
);

final showcaseBoard = BoardDto(
  waiting: ColumnDto(
    id: ColumnId.waiting,
    heading: 'Waiting on a design decision',
    cards: [
      _showcaseCard(
        'rejoin-replay',
        'Should a rejoining plume keep a token that rotated while it was lost? Raised by ethan-barn.',
        CardStatus.waiting,
        const ['auth', 'presence'],
        holder: 'ethan-barn',
        when: 'asked 4 min ago',
        questionId: 'rejoin-q1',
      ),
    ],
  ),
  columns: [
    ColumnDto(
      id: ColumnId.inProgress,
      heading: 'In progress',
      cards: [
        _showcaseCard(
          'token-rotation',
          'the decision to rotate plume tokens daily',
          CardStatus.inProgress,
          const ['auth', 'sessions'],
          holder: 'ethan-tawny',
          when: 'renewed 20 s ago',
        ),
        _showcaseCard(
          'claim-sweeper',
          'Sweep expired claims',
          CardStatus.inProgress,
          const ['sessions'],
          holder: 'ethan-snowy',
          when: 'renewed 1 min ago',
        ),
        _showcaseCard(
          'scoped-invitations',
          'Scope invitations to one repo',
          CardStatus.inProgress,
          const ['auth'],
          holder: 'sam-hawk',
          when: 'renewed 3 min ago',
        ),
        _showcaseCard(
          'brain-export-import',
          'Export and import a brain',
          CardStatus.inProgress,
          const ['brains'],
          holder: 'ci-boobook',
          when: 'renewed 2 min ago',
        ),
      ],
    ),
    ColumnDto(
      id: ColumnId.open,
      heading: 'Open',
      cards: [
        _showcaseCard(
          'token-renewal-frame',
          'Renew tokens over the live connection',
          CardStatus.open,
          const ['auth'],
          holder: 'ci-pygmy',
        ),
        _showcaseCard(
          'audit-log-auth',
          'Log every token use',
          CardStatus.open,
          const ['auth'],
          holder: 'priya-elf',
        ),
        _showcaseCard(
          'sso-invitations',
          'Accept single sign-on invitations',
          CardStatus.open,
          const ['auth'],
        ),
        _showcaseCard(
          'verify-token-rotation',
          'Checks token-rotation',
          CardStatus.open,
          const ['auth'],
          kind: CardKind.verification,
        ),
      ],
    ),
    ColumnDto(
      id: ColumnId.doneRecently,
      heading: 'Done in the last day',
      cards: [
        _showcaseCard(
          'verification-item-token-rotation',
          'Added a verification item for token-rotation',
          CardStatus.done,
          const ['auth'],
          holder: 'ethan-tawny',
          when: '2 min ago',
        ),
        _showcaseCard(
          'brain-entry-token-storage',
          'Wrote a brain entry on token storage',
          CardStatus.done,
          const ['auth', 'brains'],
          holder: 'ethan-tawny',
          when: '31 min ago',
        ),
        _showcaseCard(
          'atomic-claims',
          'Claim work atomically',
          CardStatus.done,
          const ['sessions'],
          when: '1 h ago',
        ),
      ],
    ),
  ],
  withdrawn: ColumnDto(id: ColumnId.withdrawn, heading: 'Withdrawn', cards: []),
  decisions: const [],
);

class FakeUpdatesDesk implements UpdatesDesk {
  FakeUpdatesDesk({this.isOn = true, this.last, this.restartWords});

  bool isOn;
  String? last;
  String? restartWords;
  String? refusal;
  int restarts = 0;

  @override
  Future<UpdatesState> updates() async => (
    updates: UpdatesDto(isOn: isOn, last: last, restart: restartWords),
    failure: null,
  );

  @override
  Future<String?> turn({required bool isOn}) async {
    if (refusal != null) {
      return refusal;
    }
    this.isOn = isOn;
    return null;
  }

  @override
  Future<String?> restart() async {
    restarts += 1;
    return refusal;
  }
}

final pixel = Uint8List.fromList(const [
  0x89,
  0x50,
  0x4e,
  0x47,
  0x0d,
  0x0a,
  0x1a,
  0x0a,
  0x00,
  0x00,
  0x00,
  0x0d,
  0x49,
  0x48,
  0x44,
  0x52,
  0x00,
  0x00,
  0x00,
  0x01,
  0x00,
  0x00,
  0x00,
  0x01,
  0x08,
  0x06,
  0x00,
  0x00,
  0x00,
  0x1f,
  0x15,
  0xc4,
  0x89,
  0x00,
  0x00,
  0x00,
  0x0d,
  0x49,
  0x44,
  0x41,
  0x54,
  0x78,
  0x9c,
  0x63,
  0xf8,
  0xcf,
  0xc0,
  0xf0,
  0x1f,
  0x00,
  0x05,
  0x00,
  0x01,
  0xff,
  0x89,
  0x99,
  0x3d,
  0x1d,
  0x00,
  0x00,
  0x00,
  0x00,
  0x49,
  0x45,
  0x4e,
  0x44,
  0xae,
  0x42,
  0x60,
  0x82,
]);

class FakeImageSources implements ImageSources {
  FakeImageSources({this.picked = const [], this.pasted = const []});

  List<ImageDto> picked;
  List<ImageDto> pasted;

  @override
  Future<List<ImageDto>> pick() async => picked;

  @override
  Future<List<ImageDto>> paste() async => pasted;
}

Uint32List emptyActivity() => Uint32List(activityBuckets * 7);

FeatureDto feature(
  String name, {
  AttentionDto attention = AttentionDto.moving,
  String? reason,
  bool priority = false,
  String waited = '3 h',
  List<StretchDto>? stretches,
  List<int> specChanges = const [],
  SignOffDto? signOff,
  GateStopDto? gate,
  int pieces = 1,
  int piecesMerged = 0,
  int failedTries = 0,
}) => FeatureDto(
  name: name,
  pieces: pieces,
  piecesMerged: piecesMerged,
  failedTries: failedTries,
  title: 'Title of $name',
  priority: priority,
  attention: attention,
  reason: reason,
  waited: waited,
  signOff: signOff,
  gate: gate,
  specChanges: Uint32List.fromList(specChanges),
  stretches:
      stretches ??
      const [
        StretchDto(kind: StepKindDto.built, from: 5000, to: 8000),
        StretchDto(kind: StepKindDto.checked, from: 8000, to: 10000),
      ],
);

ProjectFeaturesDto project(
  String? title,
  List<FeatureDto> features, {
  Uint32List? activity,
  List<GateDto> gates = const [],
  List<GateAddDto> addable = const [],
  AerieDto? aerie,
  int? suspendedAt,
  int? planned,
  int? lastFinished,
}) => ProjectFeaturesDto(
  id: title?.toLowerCase(),
  title: title,
  features: features,
  gates: gates,
  addableGates: addable,
  aerie: aerie,
  suspendedAt: suspendedAt,
  planned: planned,
  lastFinished: lastFinished,
  needingYou: suspendedAt != null
      ? 0
      : features.where((one) => one.attention == AttentionDto.needsYou).length,
  waiting: features
      .where((one) => one.attention == AttentionDto.waiting)
      .length,
  activity: activity ?? emptyActivity(),
);

UnderWayDto underWayOf(List<ProjectFeaturesDto> projects, {int working = 0}) =>
    UnderWayDto(
      projects: projects,
      features: projects.fold(0, (sum, one) => sum + one.features.length),
      needingYou: projects.fold(0, (sum, one) => sum + one.needingYou),
      workingNow: working,
    );

GateDto gateOf(
  String slug,
  String title,
  GateWho who, {
  bool earlier = false,
  bool later = false,
  bool removable = false,
  GateSwitchDto? switched,
}) => GateDto(
  slug: slug,
  title: title,
  detail: 'About $title',
  who: who,
  canMoveEarlier: earlier,
  canMoveLater: later,
  canRemove: removable,
  switch_: switched,
);

final standardGates = [
  gateOf('fits-on-main', 'Fits onto main', GateWho.plumage),
  gateOf('checks-are-green', 'Checks are green', GateWho.plumage),
  gateOf('matches-its-spec', 'Matches its spec', GateWho.aPlume),
  gateOf(
    'design-sign-off',
    'Design sign-off',
    GateWho.you,
    later: true,
    removable: true,
  ),
  gateOf(
    'your-approval',
    'Your approval (protected files)',
    GateWho.you,
    earlier: true,
    removable: true,
    switched: const GateSwitchDto(
      gate: 'your-approval:everything',
      words: 'Hold everything',
    ),
  ),
];
