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
