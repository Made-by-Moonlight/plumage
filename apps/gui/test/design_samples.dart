import 'dart:typed_data';

import 'package:core_bridge/core_bridge.dart';

import 'package:plumage_gui/work_screen.dart';

import 'samples.dart';

const _built = StepKindDto.built;
const _checked = StepKindDto.checked;
const _fixed = StepKindDto.fixed;
const _worked = StepKindDto.workedOut;
const _quiet = StepKindDto.waiting;
const _yours = StepKindDto.waitingForPerson;

StretchDto _stretch(StepKindDto kind, int from, int to) =>
    StretchDto(kind: kind, from: from, to: to);

List<StretchDto> _rounds(int start, {int rounds = 3, int round = 1500}) {
  final stretches = <StretchDto>[_stretch(_worked, start, start + 250)];
  var at = start + 600;
  for (var one = 0; one < rounds; one++) {
    stretches
      ..add(_stretch(_built, at, at + round))
      ..add(_stretch(_checked, at + round, at + round + 250));
    at += round + 600;
  }
  return stretches.where((one) => one.to <= 10000).toList();
}

Uint32List designActivity(int from, int busiest) {
  final activity = Uint32List(activityBuckets * 7);
  for (var bucket = from; bucket < activityBuckets; bucket++) {
    final height = 1 + (bucket - from) * busiest ~/ (activityBuckets - from);
    activity[bucket * 7 + StepKindDto.built.index] = height * 4 ~/ 10 + 1;
    activity[bucket * 7 + StepKindDto.checked.index] = height * 2 ~/ 10;
    activity[bucket * 7 + StepKindDto.fixed.index] = height ~/ 10;
    activity[bucket * 7 + StepKindDto.merged.index] = height * 2 ~/ 10;
    activity[bucket * 7 + StepKindDto.waiting.index] = height ~/ 10;
  }
  return activity;
}

const _gateOf = GateStopDto(
  place: 3,
  title: 'Matches its spec',
  waitsForYou: false,
);

FeatureDto _moving(
  String title, {
  bool priority = false,
  int start = 3000,
  int rounds = 3,
  List<int> changes = const [],
  GateStopDto? gate,
  String waited = '1 h',
  AttentionDto attention = AttentionDto.moving,
}) => FeatureDto(
  name: title.toLowerCase().replaceAll(' ', '-'),
  title: title,
  priority: priority,
  attention: attention,
  waited: waited,
  gate: gate,
  specChanges: Uint32List.fromList(changes),
  stretches: _rounds(start, rounds: rounds),
);

GateStopDto _at(int place, String title, {bool you = false}) =>
    GateStopDto(place: place, title: title, waitsForYou: you);

final _plumageFeatures = [
  FeatureDto(
    name: 'withdrawn-section',
    title: 'Withdrawn section on the board',
    priority: false,
    attention: AttentionDto.needsYou,
    reason:
        'Should withdrawn items that a plume once claimed also have a Remove '
        'button?',
    waited: '2 d',
    gate: _gateOf,
    specChanges: Uint32List(0),
    stretches: [
      _stretch(_built, 4500, 5800),
      _stretch(_checked, 5800, 6000),
      _stretch(_quiet, 6000, 7600),
      _stretch(_built, 7600, 8400),
      _stretch(_checked, 8400, 8600),
      _stretch(_yours, 8600, 10000),
    ],
  ),
  FeatureDto(
    name: 'work-put-off',
    title: 'Work put off when files overlap',
    priority: false,
    attention: AttentionDto.needsYou,
    reason:
        'It has failed its checks three times. What should the next try do '
        'differently?',
    waited: '3 times',
    gate: _gateOf,
    specChanges: Uint32List.fromList(const [2200, 3800, 5200]),
    stretches: [
      _stretch(_worked, 1800, 2000),
      _stretch(_built, 2200, 3600),
      _stretch(_checked, 3600, 3800),
      _stretch(_quiet, 3800, 5000),
      _stretch(_built, 5000, 6000),
      _stretch(_fixed, 6000, 6800),
      _stretch(_checked, 6800, 7000),
      _stretch(_fixed, 7000, 7800),
      _stretch(_yours, 7800, 10000),
    ],
  ),
  FeatureDto(
    name: 'set-number-of-plumes',
    title: 'Set the number of plumes',
    priority: false,
    attention: AttentionDto.needsYou,
    reason: 'It adds a screen you have not signed off. It merges as soon as you do.',
    waited: '20 h',
    gate: _at(4, 'Design sign-off', you: true),
    signOff: const SignOffDto(
      project: 'plumage',
      name: 'set-number-of-plumes',
      version: 2,
    ),
    specChanges: Uint32List(0),
    stretches: [
      _stretch(_worked, 5800, 6000),
      _stretch(_built, 6200, 7200),
      _stretch(_checked, 7200, 7400),
      _stretch(_built, 7800, 8600),
      _stretch(_checked, 8600, 8800),
      _stretch(_yours, 8800, 10000),
    ],
  ),
  _moving(
    'Designs drawn in the chat',
    priority: true,
    start: 6200,
    changes: const [7000, 8800],
    gate: _at(3, 'spec check'),
  ),
  FeatureDto(
    name: 'updates-on-finished-work',
    title: 'Updates on finished work',
    priority: false,
    attention: AttentionDto.waiting,
    waited: '3 d',
    specChanges: Uint32List(0),
    stretches: [
      _stretch(_worked, 5600, 5800),
      _stretch(_built, 6000, 6600),
      _stretch(_checked, 6600, 6800),
      _stretch(_quiet, 6800, 8400),
    ],
  ),
  _moving(
    'Limits per harness',
    start: 3000,
    rounds: 5,
    changes: const [3800, 5000],
  ),
  _moving('Tray on macOS', start: 7000, rounds: 2),
  _moving('Prices per model', start: 7600, rounds: 2, changes: const [8200]),
  _moving('Collapsible threads', start: 5800, rounds: 4, changes: const [6900]),
  _moving(
    'Idle tickets on the board',
    start: 1000,
    rounds: 7,
    changes: const [3000, 5200, 8000],
  ),
  for (var one = 0; one < 13; one++)
    _moving('Plumage feature ${one + 1}', start: 4000 + one * 300),
];

FeatureDto _other(
  String project,
  int index, {
  required AttentionDto attention,
}) => FeatureDto(
  name: '$project-$index',
  title: '$project feature $index',
  priority: false,
  attention: attention,
  reason: attention == AttentionDto.needsYou ? 'A person is asked.' : null,
  waited: '1 h',
  specChanges: Uint32List(0),
  stretches: attention == AttentionDto.waiting
      ? [_stretch(_quiet, 3000, 10000)]
      : _rounds(4000),
);

ProjectFeaturesDto _closed(
  String title,
  int features,
  AttentionDto attention,
  int count,
  int busiest,
  int from,
) {
  final rows = [
    for (var one = 0; one < features; one++)
      _other(
        title,
        one + 1,
        attention: one < count ? attention : AttentionDto.moving,
      ),
  ];
  return ProjectFeaturesDto(
    id: title.toLowerCase().replaceAll(' ', '-'),
    title: title,
    features: rows,
    gates: standardGates,
    addableGates: const [],
    needingYou: attention == AttentionDto.needsYou ? count : 0,
    waiting: attention == AttentionDto.waiting ? count : 0,
    activity: designActivity(from, busiest),
    suspendedAt: null,
  );
}

final underWayDesign = UnderWayDto(
  projects: [
    ProjectFeaturesDto(
      id: 'plumage',
      title: 'Plumage',
      features: _plumageFeatures,
      gates: standardGates,
      addableGates: const [],
      needingYou: 3,
      waiting: 1,
      activity: designActivity(4, 34),
      suspendedAt: null,
    ),
    _closed('Ninox', 18, AttentionDto.needsYou, 1, 30, 4),
    _closed('Murmur', 11, AttentionDto.waiting, 9, 24, 2),
    _closed('Website', 6, AttentionDto.waiting, 3, 12, 2),
    _closed('Homebrew tap', 4, AttentionDto.waiting, 1, 8, 24),
  ],
  features: 62,
  needingYou: 4,
  workingNow: 3,
);

ChatMessageDto _said(
  String work,
  String by,
  String clock,
  String text, {
  bool me = false,
  int at = 0,
}) => ChatMessageDto(
  work: work,
  by: by,
  isMe: me,
  ago: '',
  clock: clock,
  atMillis: at,
  day: 'Today',
  text: text,
  images: const [],
  designs: const [],
  proposals: const [],
  sent: const [],
);

WorkDto _thread(
  String id,
  String label,
  int replies,
  String by,
  String clock,
  String latest, {
  List<WaitingDto> waiting = const [],
}) => WorkDto(
  id: id,
  label: label,
  awaitingSignOff: const [],
  archived: false,
  waiting: waiting,
  replies: replies,
  latestReply: LatestReplyDto(
    by: by,
    isMe: by == 'you',
    clock: clock,
    text: latest,
  ),
);

WaitingDto _asks(
  String id,
  String title,
  String by,
  String clock,
  String ask,
) => WaitingDto(
  questionId: id,
  itemTitle: title,
  by: by,
  clock: clock,
  atMillis: 140200,
  statement: StatementDto(
    question: ask,
    whyItMatters:
        'A new plume has nothing to say for its first minute. A blank '
        'line keeps everything in place, and nothing makes the list '
        'shorter.',
    facts: '',
    choices: const [],
  ),
);

final chatDesign = (() {
  final ask = _asks(
    'status-q1',
    'Plume status',
    'wren',
    '14:02',
    'Should a plume with no status yet show a blank line, or nothing?',
  );
  final open = [
    _thread(
      'tray-on-mac',
      'Tray on Mac',
      4,
      'aerie',
      '13:25',
      'Great. I will post the steps here when the download is ready.',
    ),
    _thread(
      'plume-status',
      'Plume status',
      4,
      'wren',
      '14:02',
      'Should a plume with no status yet show a blank line, or nothing?',
      waiting: [ask],
    ),
    _thread(
      'reply-view',
      'Reply view',
      3,
      'aerie',
      '13:52',
      'They are in order now, and the question is only highlighted.',
      waiting: [
        _asks(
          'reply-q1',
          'Reply view',
          'aerie',
          '13:52',
          'Should the answer go in the thread or the chat?',
        ),
      ],
    ),
  ];
  final messages = [
    _said(
      'tray-on-mac',
      'you',
      '10:02',
      'The tray needs to work on a Mac. Can we find out why it quits there?',
      me: true,
      at: 1,
    ),
    _said('tray-on-mac', 'aerie', '13:25', 'Great.', at: 2),
    _said(
      'plume-status',
      'you',
      '11:15',
      'Show what each plume is doing in the app: what it says, and what '
          'Plumage can see.',
      me: true,
      at: 3,
    ),
    _said(
      'plume-status',
      'aerie',
      '11:16',
      'I would keep two lines, the plume\'s own and Plumage\'s, each with '
          'how old it is. Does that work?',
      at: 4,
    ),
    _said('plume-status', 'you', '11:18', 'Yes, do that.', me: true, at: 5),
    _said(
      'plume-status',
      'aerie',
      '11:19',
      'It is in the spec, and being built.',
      at: 6,
    ),
    _said(
      'updates',
      'aerie',
      '12:40',
      'Updates on finished work is merged. Each piece now says when it '
          'landed. Nothing needed you.',
      at: 8,
    ),
    _said(
      'reply-view',
      'you',
      '13:30',
      'The reply view is hard to follow. Can you draw something simpler?',
      me: true,
      at: 9,
    ),
    _said('reply-view', 'aerie', '13:52', 'They are in order now.', at: 10),
  ];
  return FakeProjectDesk(
    projects: [
      ProjectSummaryDto(id: 'plumage', title: 'Plumage', open: open),
      const ProjectSummaryDto(
        id: 'ninox',
        title: 'Ninox',
        open: [
          WorkDto(
            id: 'panes',
            label: 'Split panes',
            awaitingSignOff: [],
            archived: false,
            waiting: [
              WaitingDto(
                questionId: 'panes-q1',
                itemTitle: 'Split panes',
                by: 'kite',
                clock: '10:00',
                atMillis: 1,
                statement: StatementDto(
                  question: 'Convert saved sessions?',
                  whyItMatters: 'They would otherwise be lost.',
                  facts: '',
                  choices: [],
                ),
              ),
            ],
            replies: 0,
          ),
        ],
      ),
      for (final name in ['Murmur', 'Website', 'Homebrew tap'])
        ProjectSummaryDto(id: name.toLowerCase(), title: name, open: const []),
    ],
    chat: ProjectDto(
      id: 'plumage',
      title: 'Plumage',
      open: open,
      messages: messages,
    ),
  );
})();

int _at24(int hour, int minute) =>
    DateTime(2026, 1, 1, hour, minute).millisecondsSinceEpoch;

final watchDesign = WatchDto(
  plume: 'wren',
  title: 'Show both lines in the app',
  sub: 'Being built by wren, on claude sonnet, for 14 min, \$0.31',
  pulse: WatchPulseDto.live,
  live: 'Live. Watching does not disturb it.',
  lines: [
    WatchLineDto(
      at: _at24(14, 21),
      kind: WatchKindDto.thought,
      text:
          'The person chose a blank line for a plume with no status yet. So '
          'the row keeps its height, and I should not hide it.',
      output: '',
      result: '',
    ),
    WatchLineDto(
      at: _at24(14, 21),
      kind: WatchKindDto.command,
      text: 'rg -n "StatusLine" apps/gui/lib',
      output:
          'apps/gui/lib/item_sheet.dart:212:  class StatusLine extends '
          'StatelessWidget {\napps/gui/lib/board_screen.dart:388:      '
          'StatusLine(said: item.said),',
      outcome: WatchOutcomeDto.passed,
      result: '0.1 s',
    ),
    WatchLineDto(
      at: _at24(14, 22),
      kind: WatchKindDto.said,
      text: 'Both places use the same widget, so one change covers them.',
      output: '',
      result: '',
    ),
    WatchLineDto(
      at: _at24(14, 23),
      kind: WatchKindDto.command,
      text: 'edit apps/gui/lib/item_sheet.dart',
      output: '',
      outcome: WatchOutcomeDto.passed,
      result: '+18 -4',
    ),
    WatchLineDto(
      at: _at24(14, 24),
      kind: WatchKindDto.command,
      text: 'flutter test test/status_line_test.dart',
      output:
          '00:07 +2 -1: a plume with no status keeps its row\n'
          '  Expected: height 20\n    Actual: height 0',
      outcome: WatchOutcomeDto.failed,
      result: 'failed, 9 s',
    ),
    WatchLineDto(
      at: _at24(14, 25),
      kind: WatchKindDto.thought,
      text:
          'The test is right. An empty Text has no height here, so the row '
          'collapses. I will give the row a fixed height rather than put a '
          'space in the text, because a screen reader would read the space '
          'out.',
      output: '',
      result: '',
    ),
    WatchLineDto(
      at: _at24(14, 26),
      kind: WatchKindDto.command,
      text: 'edit apps/gui/lib/item_sheet.dart',
      output: '',
      outcome: WatchOutcomeDto.passed,
      result: '+3 -1',
    ),
    WatchLineDto(
      at: _at24(14, 27),
      kind: WatchKindDto.command,
      text: 'flutter test',
      output:
          '00:11 +148: all rows keep their height\n'
          '00:12 +149: a long status is cut off with a full version on hover',
      outcome: WatchOutcomeDto.running,
      result: 'running',
    ),
  ],
);
