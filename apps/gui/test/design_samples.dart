import 'dart:math' as math;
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

const _projectSizes = {
  'Plumage': 23,
  'Ninox': 18,
  'Murmur': 11,
  'Website': 6,
  'Homebrew tap': 4,
};

const _activityNow = 168.0;

class _Span {
  _Span(this.kind, this.from, this.to);

  final StepKindDto kind;
  final double from;
  double to;
}

Map<String, List<List<_Span>>> _designSpansByProject() {
  var seed = 11;
  double next() {
    seed = (seed * 48271) % 2147483647;
    return seed / 2147483647;
  }

  final byProject = <String, List<List<_Span>>>{};
  _projectSizes.forEach((project, size) {
    final features = <List<_Span>>[];
    for (var one = 0; one < size; one++) {
      var at = (math.pow(next(), 1.5) * 130).toDouble();
      final spans = <_Span>[];
      void add(StepKindDto kind, double length) {
        final end = math.min(_activityNow, at + length);
        if (end > at) {
          spans.add(_Span(kind, at, end));
        }
        at = end;
      }

      add(_worked, 1 + next() * 5);
      var done = 0;
      final stalls = next() < 0.22;
      while (at < _activityNow - 0.1 && !(stalls && done > 1 && at < 140)) {
        add(_quiet, 1 + next() * 9);
        add(_built, 2 + next() * 6);
        add(_checked, 1 + next() * 2);
        if (next() < 0.3) {
          add(StepKindDto.fixed, 1 + next() * 4);
          add(_checked, 1 + next() * 2);
        }
        if (at < _activityNow) {
          done++;
          spans.add(_Span(StepKindDto.merged, at, at + 0.9));
          at += 0.9;
        }
      }
      if (at < _activityNow) {
        add(_quiet, 200);
      }
      next();
      features.add(spans);
    }
    byProject[project] = features;
  });
  byProject['Plumage']![0] = _forced(120, [
    [_worked, 52, 56],
    [_quiet, 56, 61],
    [_built, 61, 68],
    [_checked, 68, 71],
    [StepKindDto.merged, 71, 72],
    [_quiet, 72, 80],
    [_built, 80, 89],
    [_checked, 89, 92],
    [StepKindDto.merged, 92, 93],
    [_quiet, 93, 112],
    [_checked, 112, 120],
  ]);
  byProject['Plumage']![1] = _forced(127, [
    [_worked, 20, 23],
    [_quiet, 23, 30],
    [_built, 30, 41],
    [_checked, 41, 44],
    [StepKindDto.merged, 44, 45],
    [_built, 47, 60],
    [_checked, 60, 63],
    [StepKindDto.merged, 63, 64],
    [_quiet, 64, 78],
    [_built, 78, 88],
    [_checked, 88, 90],
    [StepKindDto.fixed, 90, 98],
    [_checked, 98, 101],
    [StepKindDto.merged, 101, 102],
    [_checked, 104, 107],
    [StepKindDto.fixed, 107, 114],
    [_checked, 114, 117],
    [StepKindDto.fixed, 117, 124],
    [_checked, 124, 127],
  ]);
  byProject['Plumage']![4] = _forced(148, [
    [_worked, 78, 81],
    [_quiet, 81, 86],
    [_built, 86, 95],
    [_checked, 95, 97],
    [StepKindDto.merged, 97, 98],
    [_quiet, 98, 109],
    [_built, 109, 118],
    [_checked, 118, 120],
    [StepKindDto.merged, 120, 121],
    [_quiet, 121, 134],
    [_built, 134, 144],
    [_checked, 144, 148],
  ]);
  byProject['Plumage']![3] = _spans([
    [_worked, 91, 95],
    [_quiet, 95, 97],
    [_built, 97, 105],
    [_checked, 105, 107],
    [StepKindDto.merged, 107, 108],
    [_quiet, 108, 116],
    [_built, 116, 123],
    [_checked, 123, 125],
    [StepKindDto.fixed, 125, 129],
    [_checked, 129, 131],
    [StepKindDto.merged, 131, 132],
    [_quiet, 132, 144],
    [_built, 144, 152],
    [_checked, 152, 154],
    [StepKindDto.merged, 154, 155],
    [_quiet, 155, 160],
    [_built, 160, 165],
    [_checked, 165, 168],
  ]);
  final splitPanes = byProject['Ninox']![1];
  final kept = splitPanes.where((one) => one.to <= 155).toList();
  final last = kept.isEmpty ? 0.0 : kept.last.to;
  if (last < 155) {
    kept.add(_Span(_quiet, last, 155));
  }
  kept.add(_Span(_yours, 155, _activityNow));
  byProject['Ninox']![1] = kept;
  return byProject;
}

final _designSpans = _designSpansByProject();

Map<String, Uint32List> _designActivities() => {
  for (final entry in _designSpans.entries)
    entry.key: _binned(entry.value.length, entry.value),
};

List<StretchDto> _designStretches(int index) => [
  for (final span in _designSpans['Plumage']![index])
    StretchDto(
      kind: span.kind,
      from: (span.from / _activityNow * 10000).round(),
      to: (span.to / _activityNow * 10000).round(),
    ),
];

Uint32List _planChanges(int index) => Uint32List.fromList([
  for (final span in _designSpans['Plumage']![index])
    if (span.kind == StepKindDto.fixed)
      (span.from / _activityNow * 10000).round(),
]);

List<_Span> _spans(List<List<Object>> parts) => [
  for (final part in parts)
    _Span(
      part[0] as StepKindDto,
      (part[1] as int).toDouble(),
      (part[2] as int).toDouble(),
    ),
];

List<_Span> _forced(int from, List<List<Object>> before) => [
  ..._spans(before),
  _Span(_yours, from.toDouble(), _activityNow),
];

Uint32List _binned(int features, List<List<_Span>> all) {
  final activity = Uint32List(activityBuckets * 7);
  for (var bucket = 0; bucket < activityBuckets; bucket++) {
    final at = bucket * 2 + 1;
    for (final spans in all) {
      for (final span in spans) {
        if (span.from <= at && span.to > at) {
          activity[bucket * 7 + span.kind.index] += 1;
          break;
        }
      }
    }
  }
  return activity;
}

final _designActivity = _designActivities();

const _gateOf = GateStopDto(
  place: 3,
  title: 'Matches its spec',
  words: 'spec check',
  waitsForYou: true,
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
  int pieces = 1,
  int merged = 0,
  int? plan,
}) => FeatureDto(
  failedTries: 0,
  pieces: pieces,
  piecesMerged: merged,
  name: title.toLowerCase().replaceAll(' ', '-'),
  title: title,
  priority: priority,
  attention: attention,
  waited: waited,
  gate: gate,
  specChanges: plan == null ? Uint32List.fromList(changes) : _planChanges(plan),
  stretches: plan == null
      ? _rounds(start, rounds: rounds)
      : _designStretches(plan),
);

GateStopDto _at(int place, String title, String words, {bool you = false}) =>
    GateStopDto(place: place, title: title, words: words, waitsForYou: you);

final _plumageFeatures = [
  FeatureDto(
    pieces: 1,
    piecesMerged: 0,
    failedTries: 0,
    name: 'withdrawn-section',
    title: 'Withdrawn section on the board',
    priority: false,
    attention: AttentionDto.needsYou,
    reason:
        'Should withdrawn items that a plume once claimed also have a Remove '
        'button?',
    waited: '2 d',
    gate: _gateOf,
    specChanges: _planChanges(0),
    stretches: _designStretches(0),
  ),
  FeatureDto(
    pieces: 1,
    piecesMerged: 0,
    name: 'work-put-off',
    title: 'Work put off when files overlap',
    priority: false,
    attention: AttentionDto.needsYou,
    reason:
        'It has failed its checks three times. What should the next try do '
        'differently?',
    waited: '3 d',
    failedTries: 3,
    gate: _gateOf,
    specChanges: _planChanges(1),
    stretches: _designStretches(1),
  ),
  FeatureDto(
    pieces: 1,
    piecesMerged: 0,
    failedTries: 0,
    name: 'set-number-of-plumes',
    title: 'Set the number of plumes',
    priority: false,
    attention: AttentionDto.needsYou,
    reason: 'It adds a screen you have not signed off. It merges as soon as you do.',
    waited: '20 h',
    gate: _at(4, 'Design sign-off', 'design sign-off', you: true),
    signOff: const SignOffDto(
      project: 'plumage',
      name: 'set-number-of-plumes',
      version: 2,
    ),
    specChanges: _planChanges(4),
    stretches: _designStretches(4),
  ),
  _moving(
    'Designs drawn in the chat',
    priority: true,
    pieces: 8,
    merged: 3,
    gate: _at(3, 'Matches its spec', 'spec check'),
    plan: 3,
  ),
  FeatureDto(
    failedTries: 0,
    name: 'updates-on-finished-work',
    title: 'Updates on finished work',
    priority: false,
    attention: AttentionDto.waiting,
    waited: '3 d',
    pieces: 5,
    piecesMerged: 2,
    specChanges: _planChanges(9),
    stretches: _designStretches(9),
  ),
  _moving(
    'Limits per harness',
    pieces: 8,
    merged: 7,
    gate: _at(2, 'Checks are green', 'checks running'),
    plan: 14,
  ),
  _moving(
    'Tray on macOS',
    pieces: 3,
    merged: 2,
    gate: _at(3, 'Matches its spec', 'spec check'),
    plan: 16,
  ),
  _moving(
    'Prices per model',
    pieces: 5,
    merged: 3,
    attention: AttentionDto.waiting,
    plan: 13,
  ),
  _moving(
    'Collapsible threads',
    pieces: 8,
    merged: 6,
    gate: _at(3, 'Matches its spec', 'spec check'),
    plan: 6,
  ),
  _moving(
    'Idle tickets on the board',
    pieces: 13,
    merged: 10,
    attention: AttentionDto.waiting,
    plan: 8,
  ),
  for (var one = 0; one < 13; one++)
    _moving('Plumage feature ${one + 1}', start: 4000 + one * 300),
];

FeatureDto _other(
  String project,
  int index, {
  required AttentionDto attention,
}) => FeatureDto(
  pieces: 1,
  piecesMerged: 0,
  failedTries: 0,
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
    aerie: null,
    needingYou: attention == AttentionDto.needsYou ? count : 0,
    waiting: attention == AttentionDto.waiting ? count : 0,
    activity: _designActivity[title]!,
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
      aerie: null,
      needingYou: 3,
      waiting: 1,
      activity: _designActivity['Plumage']!,
      suspendedAt: null,
    ),
    _closed('Ninox', 18, AttentionDto.needsYou, 1),
    _closed('Murmur', 11, AttentionDto.waiting, 9),
    _closed('Website', 6, AttentionDto.waiting, 3),
    _closed('Homebrew tap', 4, AttentionDto.waiting, 1),
  ],
  features: 62,
  needingYou: 4,
  workingNow: 3,
);

final underWayQuiet = UnderWayDto(
  projects: [
    ...underWayDesign.projects,
    ProjectFeaturesDto(
      id: 'ledger',
      title: 'Ledger',
      features: const [],
      gates: standardGates,
      addableGates: const [],
      aerie: null,
      needingYou: 0,
      waiting: 0,
      activity: emptyActivity(),
      suspendedAt: null,
      planned: 3,
      lastFinished: DateTime(2026, 12, 24, 12).millisecondsSinceEpoch,
    ),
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

const _hour = 3600000;
const _designNow = 77;
const _asked = StepKindDto.workedOut;
const _merged = StepKindDto.merged;

int _place(num hours) => (hours / _designNow * 10000).round();

typedef _Bar = (StepKindDto, num, num, String?);

String _hours(num hours) =>
    hours == hours.roundToDouble() ? '${hours.round()}' : '$hours';

PieceRowDto _designRow(
  String name,
  String title,
  List<_Bar> bars,
  String state,
) {
  return PieceRowDto(
    name: name,
    title: title,
    spans: [
      for (final (kind, from, to, who) in bars)
        PieceSpanDto(
          stretch: StretchDto(kind: kind, from: _place(from), to: _place(to)),
          who: who,
          words:
              '${who == null ? '' : '$who, '}${stepWords(kind)}, '
              '${_hours(to - from)} h',
        ),
    ],
    state: state,
    merged: state.startsWith('merged'),
    atWork: state.startsWith('being'),
  );
}

final _designBars = <(String, String, List<_Bar>, String)>[
  (
    'draw',
    'Designers can draw a design',
    [
      (_quiet, 4, 6, null),
      (_built, 6, 13, 'kite'),
      (_checked, 13, 15, 'wren'),
      (_merged, 15, 16, null),
    ],
    'merged Fri 23:00',
  ),
  (
    'kept',
    'Designs are kept with the thread',
    [
      (_quiet, 4, 25, null),
      (_built, 25, 31, 'finch'),
      (_checked, 31, 33, 'kite'),
      (_fixed, 33, 37, 'wren'),
      (_checked, 37, 39, 'kite'),
      (_merged, 39, 40, null),
    ],
    'merged Sat 23:00',
  ),
  (
    'pictures',
    'Plumage draws a picture of each design',
    [
      (_quiet, 4, 53, null),
      (_built, 53, 57, 'kite'),
      (_checked, 57, 58.5, 'wren'),
      (_quiet, 58.5, 59, null),
      (_fixed, 59, 61, 'finch'),
      (_checked, 61, 62.5, 'wren'),
      (_merged, 62.5, 63.5, null),
    ],
    'merged Sun 22:30',
  ),
  (
    'appear',
    'Designs appear as pictures in the thread',
    [
      (_quiet, 4, 63.5, null),
      (_quiet, 63.5, 69, null),
      (_built, 69, 74, 'finch'),
      (_checked, 74, 77, 'wren'),
    ],
    'being checked, 4 of 5 passed',
  ),
  (
    'signoff',
    'A person signs off a design',
    [(_quiet, 4, 72, null), (_built, 72, 77, 'kite')],
    'being built, 5 h',
  ),
  (
    'wait',
    'An item can wait for a design',
    [(_quiet, 4, 77, null)],
    'waits on signing off',
  ),
  (
    'reaches',
    'The signed-off design reaches the implementer',
    [(_quiet, 4, 77, null)],
    'waits on signing off',
  ),
  (
    'changed',
    'A changed design needs a new sign-off',
    [(_quiet, 4, 77, null)],
    'waits on signing off',
  ),
];

TimeShareDto _share(StepKindDto kind, String name) {
  var hours = 0.0;
  for (final (_, _, bars, _) in _designBars) {
    for (final (one, from, to, _) in bars) {
      if (one == kind) {
        hours += to - from;
      }
    }
  }
  return TimeShareDto(
    kind: kind,
    words: '${hours.round()} h $name',
    millis: (hours * _hour).round(),
  );
}

final featurePiecesDesign = FeaturePiecesDto(
  name: 'designs',
  title: 'Designs drawn in the chat',
  project: 'Plumage',
  summary:
      "Three of eight pieces are in. Three can't start until a person can "
      'sign off a design, which is being built now.',
  rows: [
    for (final (name, title, bars, state) in _designBars)
      _designRow(name, title, bars, state),
  ],
  whereTime: [
    _share(_built, 'built'),
    _share(_checked, 'checked'),
    _share(_fixed, 'fixed again'),
    _share(_quiet, 'waiting'),
  ],
  ticks: [
    PieceTickDto(label: 'Fri 07:00', place: 0),
    PieceTickDto(label: 'Sat', place: _place(17)),
    PieceTickDto(label: 'Sun', place: _place(41)),
    PieceTickDto(label: 'Today', place: _place(65)),
  ],
  said: [
    PieceSaidDto(
      place: 0,
      text: 'You asked for designs you can see and change in the chat',
    ),
    PieceSaidDto(
      place: _place(26),
      text: 'Agreed: nothing is built until you sign it off',
    ),
    PieceSaidDto(
      place: _place(54),
      text: 'You asked for a new sign-off after a change',
    ),
  ],
  nowAt: 'Today 12:00',
);

const pieceDesign = PieceDto(
  name: 'pictures',
  title: 'Plumage draws a picture of each design',
  feature: 'designs',
  project: 'Plumage',
  summary:
      'Merged Sunday 22:30. It went through three plumes and was sent back '
      'once.',
  steps: [
    PieceStepDto(
      kind: _asked,
      when: 'Fri 11:00',
      title: 'Agreed in the chat',
      who: 'you and Aerie',
      took: '',
      say: 'Every design shows as a picture.',
      log: [],
      sessions: [],
    ),
    PieceStepDto(
      kind: _quiet,
      when: 'Fri 12:00',
      title: 'Waited for a plume',
      who: 'two other pieces came first',
      took: '49 h',
      say: 'It waited for a plume to take it.',
      log: [],
      sessions: [],
    ),
    PieceStepDto(
      kind: _built,
      when: 'Sun 12:00',
      title: 'Built',
      who: 'kite, on codex',
      took: r'4 h, $0.84',
      say: 'Added the picture step.',
      log: [
        PieceLogDto(at: '14:10', text: 'First picture drawn', failed: false),
      ],
      sessions: [SessionRefDto(plume: 'kite', began: 1000)],
    ),
    PieceStepDto(
      kind: _checked,
      when: 'Sun 16:00',
      title: 'Checked, and sent back',
      who: 'wren, on claude sonnet',
      took: r'1 h 30, $0.21',
      say:
          'One of three checks failed. The picture was blank when a design '
          'loads its own font.',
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
        PieceLogDto(
          at: '17:20',
          text: 'Redrawn on change: passed',
          failed: false,
        ),
        PieceLogDto(
          at: '17:30',
          text: 'Sent back with the two blank pictures',
          failed: false,
        ),
      ],
      sessions: [SessionRefDto(plume: 'wren', began: 2000)],
    ),
    PieceStepDto(
      kind: _quiet,
      when: 'Sun 17:30',
      title: 'Waited for a plume',
      who: '',
      took: '30 min',
      say: 'It waited for a plume to take it.',
      log: [],
      sessions: [],
    ),
    PieceStepDto(
      kind: _fixed,
      when: 'Sun 18:00',
      title: 'Fixed',
      who: 'finch, on claude sonnet',
      took: r'2 h, $0.37',
      say: 'Redrew the two blank pictures.',
      log: [],
      sessions: [SessionRefDto(plume: 'finch', began: 3000)],
    ),
    PieceStepDto(
      kind: _checked,
      when: 'Sun 20:00',
      title: 'Checked, and passed',
      who: 'wren, on claude sonnet',
      took: r'1 h 30, $0.18',
      say: 'All three checks passed.',
      log: [],
      sessions: [SessionRefDto(plume: 'wren', began: 4000)],
    ),
    PieceStepDto(
      kind: _merged,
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

enum TalkState { asked, talking, settled, givenBack, approval, quiet }

const _talkQuestion =
    'Should tickets with no repo, or a repo no computer has, give a reason '
    'too?';

List<StretchDto> _talkSpans(List<(StepKindDto, int, int)> spans) => [
  for (final (kind, from, to) in spans)
    StretchDto(kind: kind, from: from * 100, to: to * 100),
];

const _tBuilt = StepKindDto.built;
const _tGap = StepKindDto.waiting;
const _tChecked = StepKindDto.checked;
const _tFixed = StepKindDto.fixed;
const _tYou = StepKindDto.waitingForPerson;

final _tIdleSpans = [
  (_tBuilt, 0, 8),
  (_tGap, 8, 36),
  (_tBuilt, 36, 42),
  (_tChecked, 42, 44),
  (_tGap, 44, 52),
  (_tFixed, 52, 57),
  (_tChecked, 57, 58),
];

FeatureLineDto _tLine(String text, String origin, {bool fresh = false}) =>
    FeatureLineDto(
      first: text,
      now: text,
      agreedAtStart: origin == 'in the first spec',
      causedBy: Uint32List(0),
      origin: origin,
      fresh: fresh,
    );

final _tIdleSpec = [
  _tLine(
    'Withdrawn work is not listed as open. You can still see it when you ask '
        'for it.',
    'in the first spec',
  ),
  _tLine(
    'Work that waits on something withdrawn says so, and asks you what to do.',
    'in the first spec',
  ),
  _tLine(
    'Every open ticket that nobody can take shows its reason, in the app and '
        'the terminal.',
    'in the first spec',
  ),
  _tLine(
    'Waiting on work that is built but not checked: "built, not verified '
        'yet".',
    'from a failed check',
  ),
];

const _tIdleCame = [
  HappenedDto(
    title: 'The first check sent it back',
    when: 'Fri 22:31, added one line',
  ),
  HappenedDto(
    title: 'You asked, and it was agreed',
    when: 'Fri 11:47, first spec',
  ),
];

TalkLineDto _tSaid(
  SpeakerDto speaker,
  String clock,
  List<String> paragraphs, {
  String? day,
  String? told,
  String? name,
}) => TalkLineDto(
  speaker: speaker,
  name:
      name ??
      switch (speaker) {
        SpeakerDto.person => 'You',
        SpeakerDto.aerie => 'Aerie',
        SpeakerDto.plume => 'wren',
      },
  clock: clock,
  day: day,
  paragraphs: paragraphs,
  told: told,
);

final _tAsked = [
  _tSaid(SpeakerDto.plume, '03:02', [
    'The goal names only withdrawn work, but the points to check say every '
        'ticket. These two kinds still show nothing. Should they?',
  ], day: 'Today'),
  _tSaid(SpeakerDto.aerie, '03:03', [
    'Both kinds of ticket sit on the board today without a word. We can pass '
        'this as it is and do them separately, or add them before it merges.',
    'I would add them now, as it is the same part of the board. wren has '
        'stopped until we agree.',
  ]),
];

final _tTalking = [
  ..._tAsked,
  _tSaid(SpeakerDto.person, '09:10', ['How often does that happen?']),
  _tSaid(SpeakerDto.aerie, '09:11', [
    'A ticket without a repo: twice in the last month. A repo that no '
        'computer has: once.',
  ]),
  _tSaid(SpeakerDto.person, '09:14', [
    'Then only do the first. The other can wait.',
  ]),
  _tSaid(SpeakerDto.aerie, '09:15', [
    'We can. But the other is the ticket that sat for 4 days, the one you '
        'asked me about. Without it, that exact case stays silent. Leave it '
        'out anyway?',
  ]),
  _tSaid(SpeakerDto.person, '09:17', [
    'Ah. No, then I want both. What would the ticket say?',
  ]),
  _tSaid(SpeakerDto.aerie, '09:18', [
    '"It names no repo yet, so nobody can start", and "No machine has this '
        'repo yet" with a link to add it.',
    'Shall I ask wren to add both, with those words?',
  ]),
];

final _tSettled = [
  ..._tTalking,
  _tSaid(SpeakerDto.person, '09:20', ['Yes, but say computer, not machine.']),
  _tSaid(
    SpeakerDto.aerie,
    '09:20',
    ['wren is carrying on. If I got something wrong, say so here.'],
    told:
        'Both kinds of ticket give a reason, because the second is the one '
        'that sat silent for 4 days. They say "It names no repo yet, so '
        'nobody can start" and "No computer has this repo yet", with a link '
        'to add it.',
  ),
];

PinDto _tNeedsYou(String title, String said) => PinDto(
  kind: PinKindDto.needsYou,
  heading: 'Needs you',
  title: title,
  said: said,
);

FeaturePageDto _tIdle({
  required List<StretchDto> stretches,
  required PinDto pin,
  required List<TalkLineDto> talk,
  List<FeatureLineDto>? lines,
  List<HappenedDto>? happened,
}) => FeaturePageDto(
  name: 'idle-tickets',
  title: 'Idle tickets on the board',
  project: 'Plumage',
  what:
      'The board lists only work that is really open, and every ticket nobody '
      'can take says why.',
  why:
      'You asked: "There are a few plumage tickets in the board but not being '
      'worked on, why is that?"',
  stretches: stretches,
  began: 'Fri 11:47',
  events: const [],
  lines: lines ?? _tIdleSpec,
  leftOut: const [],
  days: const [],
  hasSpec: true,
  judged: const [],
  judgedWhy: 'It was started before specs were kept',
  happened: happened ?? _tIdleCame,
  pin: pin,
  talk: talk,
  thread: const ThreadDto(
    project: 'plumage',
    work: 'idle-tickets',
    title: 'Idle tickets on the board',
  ),
  hint: pin.kind == PinKindDto.needsYou
      ? 'Ask, disagree or decide'
      : 'Ask about this work, or change something',
);

FeaturePageDto featureTalkDesign(TalkState state) => switch (state) {
  TalkState.asked => _tIdle(
    stretches: _talkSpans([..._tIdleSpans, (_tYou, 58, 100)]),
    pin: _tNeedsYou(
      _talkQuestion,
      'Asked at 03:02. The work has stopped until this is decided.',
    ),
    talk: _tAsked,
  ),
  TalkState.talking => _tIdle(
    stretches: _talkSpans([..._tIdleSpans, (_tYou, 58, 100)]),
    pin: _tNeedsYou(
      _talkQuestion,
      'Still open. Nothing is decided until you say so.',
    ),
    talk: _tTalking,
  ),
  TalkState.settled => _tIdle(
    stretches: _talkSpans([
      ..._tIdleSpans,
      (_tYou, 58, 89),
      (_tBuilt, 89, 100),
    ]),
    pin: const PinDto(
      kind: PinKindDto.decided,
      heading: 'Decided at 09:20',
      title: 'Both kinds of ticket give a reason',
      said: 'The work is carrying on. Write here to change it.',
    ),
    talk: _tSettled,
    lines: [
      ..._tIdleSpec,
      _tLine(
        'A ticket with no repo says: "It names no repo yet, so nobody can '
            'start".',
        'new, from this conversation',
        fresh: true,
      ),
      _tLine(
        'A ticket whose repo nobody has says: "No computer has this repo '
            'yet", with a link to add it.',
        'new, from this conversation',
        fresh: true,
      ),
    ],
    happened: [
      const HappenedDto(
        title: 'You decided both kinds of ticket give a reason',
        when: 'Today 09:20, added two lines',
      ),
      ..._tIdleCame,
    ],
  ),
  TalkState.quiet => _tIdle(
    stretches: _talkSpans([..._tIdleSpans, (_tBuilt, 58, 100)]),
    pin: const PinDto(
      kind: PinKindDto.calm,
      heading: '',
      title: 'Talk about this work',
      said: 'Nothing waits for you here.',
    ),
    talk: [
      _tSaid(SpeakerDto.aerie, 'Fri 11:52', [
        'It is agreed and on the board. I will write here if something comes '
            'up.',
      ], day: 'Friday'),
    ],
  ),
  TalkState.givenBack => FeaturePageDto(
    name: 'notes-go',
    title: 'Notes go away once they no longer hold',
    project: 'Plumage',
    what:
        'Notes about finished or withdrawn work go away, and notes that still '
        'hold stay.',
    why:
        'Finished work is listed as stuck, so you look for a problem that is '
        'not there.',
    stretches: _talkSpans([
      (_tBuilt, 0, 10),
      (_tGap, 10, 46),
      (_tBuilt, 46, 56),
      (_tChecked, 56, 58),
      (_tYou, 58, 100),
    ]),
    began: 'Today 00:39',
    events: const [],
    lines: const [],
    leftOut: const [],
    days: const [],
    hasSpec: false,
    judged: const [
      'A note about a piece goes once it landed or was withdrawn.',
      'A note about a failed clean-up goes once a later one went through.',
      'Notes that say where unsaved work is kept always stay.',
    ],
    judgedWhy: 'It was put on the board without a spec',
    happened: const [
      HappenedDto(
        title: 'Given back a second time: newer main could not be fetched',
        when: 'Today 13:18',
      ),
      HappenedDto(
        title: 'Given back: a test failed that this work had not touched',
        when: 'Today 01:31',
      ),
      HappenedDto(title: 'Put on the board', when: 'Today 00:39'),
    ],
    pin: _tNeedsYou(
      'Two builders gave this back. How should it go on?',
      'Stopped at 13:18. Nobody starts it again until this is decided.',
    ),
    talk: [
      _tSaid(SpeakerDto.aerie, '13:18', [
        'The work itself is finished and its checks passed. It cannot merge, '
            'because main has moved and the builders could not fetch the newer '
            'version.',
        'That is a fault in Plumage, not in this work. Its fix is being '
            'checked now. We can wait for it, or I can have the work redone '
            'from the newer main.',
      ], day: 'Today'),
      _tSaid(SpeakerDto.person, '13:24', ['Do we lose anything by waiting?']),
      _tSaid(SpeakerDto.aerie, '13:24', [
        'No. The finished work is saved, and nothing else waits for it. '
            'Redoing it would cost more and give the same result.',
      ]),
      _tSaid(SpeakerDto.person, '13:26', [
        'And do you need me again after the fix?',
      ]),
      _tSaid(SpeakerDto.aerie, '13:26', [
        'No. I would start it again once the fix is installed, and tell you '
            'here when it has merged. Shall we do that?',
      ]),
    ],
    thread: const ThreadDto(
      project: 'plumage',
      work: 'notes-go',
      title: 'Notes go away once they no longer hold',
    ),
    hint: 'Ask, disagree or decide',
  ),
  TalkState.approval => FeaturePageDto(
    name: 'release-trial',
    title: 'The release is tried before it goes out',
    project: 'Plumage',
    what:
        'Every release is installed and started on a clean computer before '
        'anyone gets it.',
    why: 'Two releases this week installed but did not start.',
    stretches: _talkSpans([
      (_tBuilt, 0, 30),
      (_tChecked, 30, 36),
      (_tFixed, 36, 46),
      (_tChecked, 46, 50),
      (_tYou, 50, 100),
    ]),
    began: 'Today 08:12',
    events: const [],
    lines: [
      _tLine(
        'A release is installed on a clean computer and started there.',
        'in the first spec',
      ),
      _tLine(
        'A release that does not start is not published, and the chat says '
            'so.',
        'in the first spec',
      ),
    ],
    leftOut: const [],
    days: const [],
    hasSpec: true,
    judged: const [],
    judgedWhy: 'It was started before specs were kept',
    happened: const [
      HappenedDto(title: 'The second check passed', when: 'Today 10:48'),
      HappenedDto(title: 'The first check sent it back', when: 'Today 10:02'),
      HappenedDto(
        title: 'You asked, and it was agreed',
        when: 'Today 08:12, first spec',
      ),
    ],
    pin: const PinDto(
      kind: PinKindDto.needsYou,
      heading: 'Needs you',
      title: 'Approve this before it merges?',
      said:
          'It is built and checked. It changes the release steps, and you '
          'approve those yourself.',
      link: LinkDto(
        label: 'Read pull request 412',
        url: 'https://github.com/made-by-moonlight/plumage/pull/412',
      ),
    ),
    talk: [
      _tSaid(SpeakerDto.aerie, '10:49', [
        'This is ready. It adds one step that installs the release and starts '
            'it. If that fails, nothing is published.',
        'It makes each release about 4 minutes slower.',
      ], day: 'Today'),
      _tSaid(SpeakerDto.person, '11:05', [
        'What happens if the trial itself breaks?',
      ]),
      _tSaid(SpeakerDto.aerie, '11:06', [
        'Then the release waits, and I say so in the chat. You can still run '
            'it again from GitHub.',
        'You approve it on the pull request. If you want it changed first, '
            'tell me here.',
      ]),
    ],
    thread: const ThreadDto(
      project: 'plumage',
      work: 'release-trial',
      title: 'The release is tried before it goes out',
    ),
    hint: 'Ask, disagree or decide',
  ),
};

FakeBoardDesk designPiecesDesk() =>
    FakeBoardDesk(pieceList: featurePiecesDesign, onePiece: pieceDesign);
typedef _Idea = (String, String, String, String);

const _plumage = 'Plumage';
const _murmur = 'Murmur';

const _planned = <String, (String, String, String, List<String>, String?)>{
  'designs': (
    'Designs drawn in the chat',
    _plumage,
    'You see and change a design in the chat, and nothing is built until you sign it off.',
    [],
    '3 of 8 in',
  ),
  'overlap': (
    'Work put off when files overlap',
    _plumage,
    'Work put aside because it touches the same files starts again by itself.',
    [],
    'needs you',
  ),
  'asks': (
    'Questions answered in the app',
    _plumage,
    'Waiting questions can be found and answered in the app.',
    [],
    'being built',
  ),
  'missing': (
    'Missing repos',
    _murmur,
    'Finds the repos Murmur needs, and offers to add the ones that are not there.',
    [],
    'last check',
  ),
  'history': (
    'Record every step',
    _plumage,
    'Keeps when each step of a piece of work began and ended, and who did it.',
    [],
    null,
  ),
  'ci': (
    'Watch checks on GitHub and GitLab',
    _plumage,
    'Plumage sees whether a pull request is green and can merge, without spending tokens.',
    [],
    null,
  ),
  'chain': (
    'Any harness, any model',
    _plumage,
    'Each piece of work runs on the first harness and model in its list that has room.',
    [],
    null,
  ),
  'tray': (
    'Tray on macOS',
    _plumage,
    'The tray icon works on a Mac.',
    [],
    null,
  ),
  'sandbox': (
    'Agents run in a sandbox',
    _plumage,
    'Sessions and checks can only touch what their work needs.',
    [],
    null,
  ),
  'repo': (
    'Shared design repo',
    _plumage,
    'Every plume can read and write the designs.',
    [],
    null,
  ),
  'spec': (
    'Answers rewrite the spec',
    _plumage,
    'When an answer changes what is being built, the spec changes with it and says why.',
    ['asks'],
    null,
  ),
  'timeline': (
    'Work timeline',
    _plumage,
    'One row per feature, showing what it has been through.',
    ['history', 'designs'],
    null,
  ),
  'reply': (
    'Redesign the reply view',
    _plumage,
    'An easier way to answer from the chat.',
    ['designs'],
    null,
  ),
  'green': (
    'Green before it is checked',
    _plumage,
    'A pull request is green and can merge before anyone verifies it.',
    ['ci'],
    null,
  ),
  'issues': (
    'Read linked issues',
    _plumage,
    'Work linked to an issue always reads the latest version of it.',
    ['ci'],
    null,
  ),
  'who': (
    'Record who did what',
    _plumage,
    'Keeps the harness and model behind each piece of work.',
    ['chain'],
    null,
  ),
  'together': (
    'Overlapping work coordinates',
    _plumage,
    'Plumes changing the same code hear about each other.',
    ['overlap'],
    null,
  ),
  'mactray': (
    'Ship the tray in the Mac release',
    _plumage,
    'The Mac download includes the tray.',
    ['tray'],
    null,
  ),
  'start': (
    'Start Murmur work',
    _murmur,
    'Agree what the first version of Murmur does.',
    ['missing'],
    null,
  ),
  'page': (
    'Spec page',
    _plumage,
    'What a feature is, how that changed, and what changed it.',
    ['spec', 'timeline'],
    null,
  ),
  'cost': (
    'Count the cost of each feature',
    _plumage,
    'What a feature cost, across every session.',
    ['who', 'history'],
    null,
  ),
  'main': (
    'Never break main',
    _plumage,
    'Nothing merges unless it passed on top of the latest main.',
    ['green'],
    null,
  ),
  'threads': (
    'Threads in the main chat',
    _plumage,
    'Talk about one thing without losing the main chat.',
    ['reply'],
    null,
  ),
  'screens': (
    'Murmur screens',
    _murmur,
    'Draw the first screens and sign them off.',
    ['start', 'designs'],
    null,
  ),
  'step': (
    'Step by step page',
    _plumage,
    'Everything one piece went through, down to the session.',
    ['page'],
    null,
  ),
  'first': (
    'Murmur first version',
    _murmur,
    'The first version you can use every day.',
    ['screens'],
    null,
  ),
};

const _alone = [
  'Tests leave temp folders behind',
  'Handing in work with no changes is accepted',
  'Drafts with no checks are refused',
  'A second proposal replaces drafts with the same name',
  'Codex sessions end without handing in',
  'Antigravity limits are not recognised',
  'Change a repo address in place',
  'Show clearly that everything is paused',
];

const List<_Idea> _ideas = [
  (
    'Always have a designer around',
    _plumage,
    'GitHub #122',
    'https://github.com/Made-by-Moonlight/plumage/issues/122',
  ),
  (
    'Build output is cleaned up',
    _plumage,
    'GitHub #162',
    'https://github.com/Made-by-Moonlight/plumage/issues/162',
  ),
  (
    'Find old messages by what they were about',
    _murmur,
    'Linear, example',
    'https://linear.app',
  ),
  (
    'A page for each release',
    'Website',
    'GitLab, example',
    'https://gitlab.com',
  ),
];

const _ideaLevels = [
  IdeaLevelDto.workItOut,
  IdeaLevelDto.buildIt,
  IdeaLevelDto.workItOut,
  IdeaLevelDto.keep,
];

PlannedDto designPlanned() {
  final ids = _planned.keys.toList();
  List<String> needsOf(String id) => _planned[id]!.$4;
  final up = <String, Set<String>>{};
  Set<String> reach(String id) => up.putIfAbsent(id, () {
    final found = <String>{};
    for (final need in needsOf(id)) {
      found
        ..add(need)
        ..addAll(reach(need));
    }
    return found;
  });
  final down = {
    for (final id in ids)
      id: ids.where((one) => reach(one).contains(id)).toList(),
  };
  final depths = <String, int>{};
  int depth(String id) {
    if (_planned[id]!.$5 != null) {
      return 0;
    }
    final needs = needsOf(id);
    return depths[id] ??= needs.isEmpty
        ? 1
        : math.max(2, 1 + needs.map(depth).reduce(math.max));
  }

  ids.forEach(depth);
  final rows = <String, int>{};
  final columns = <String, int>{};
  for (var column = 0; column < 5; column++) {
    final members = ids.where((id) => depth(id).clamp(0, 4) == column).toList();
    double mean(String id) {
      final placed = needsOf(id).where(rows.containsKey).toList();
      return placed.fold<int>(0, (sum, one) => sum + rows[one]!) /
          (placed.isEmpty ? 1 : placed.length);
    }

    members.sort((a, b) {
      final order = column < 2
          ? down[b]!.length.compareTo(down[a]!.length)
          : mean(a).compareTo(mean(b));
      return order != 0 ? order : ids.indexOf(a).compareTo(ids.indexOf(b));
    });
    for (var row = 0; row < members.length; row++) {
      rows[members[row]] = row;
      columns[members[row]] = column;
    }
  }
  PlannedStandingDto standing(String id) {
    final note = _planned[id]!.$5;
    if (note == 'needs you') {
      return PlannedStandingDto.needsYou;
    }
    if (note != null) {
      return PlannedStandingDto.underWay;
    }
    return depth(id) == 1
        ? PlannedStandingDto.canStart
        : PlannedStandingDto.waiting;
  }

  String note(String id) =>
      _planned[id]!.$5 ??
      (standing(id) == PlannedStandingDto.canStart
          ? 'can start now'
          : 'waiting');
  RelatedDto relation(String id, String home) => related(
    id,
    _planned[id]!.$1,
    project: _planned[id]!.$2 == home ? null : _planned[id]!.$2,
    standing: standing(id),
    note: note(id),
  );
  final features = [
    for (final id in ids)
      PlannedFeatureDto(
        name: id,
        title: _planned[id]!.$1,
        project: _planned[id]!.$2,
        what: _planned[id]!.$3,
        standing: standing(id),
        note: note(id),
        held: false,
        column: columns[id]!,
        row: rows[id]!,
        needs: needsOf(id),
        first: [
          for (final one
              in reach(id).toList()..sort((a, b) {
                final order = depth(a).compareTo(depth(b));
                return order != 0
                    ? order
                    : down[b]!.length.compareTo(down[a]!.length);
              }))
            relation(one, _planned[id]!.$2),
        ],
        frees: [
          for (final one
              in down[id]!.toList()
                ..sort((a, b) => depth(a).compareTo(depth(b))))
            relation(one, _planned[id]!.$2),
        ],
        freesCount: down[id]!.length,
      ),
  ];
  final planned = ids.where((id) => depth(id) > 0).length;
  final ready = ids.where((id) => depth(id) == 1).length;
  return plannedOf(
    features,
    head: '$planned features planned, $ready can start now',
    projects: const [_plumage, _murmur],
    onTheirOwn: [
      for (final title in _alone)
        AloneDto(name: title.toLowerCase().replaceAll(' ', '-'), title: title),
    ],
    ideas: [
      for (var one = 0; one < _ideas.length; one++)
        PlannedIdeaDto(
          project: _ideas[one].$2,
          projectId: _ideas[one].$2.toLowerCase(),
          number: one + 1,
          title: _ideas[one].$1,
          level: _ideaLevels[one],
          url: _ideas[one].$4,
          source: _ideas[one].$3,
        ),
    ],
  );
}
