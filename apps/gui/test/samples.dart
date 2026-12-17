import 'package:core_bridge/core_bridge.dart';
import 'package:plumage_gui/app_shell.dart';
import 'package:plumage_gui/failures.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/questions_screen.dart';

const waitingCard = CardDto(
  name: 'greeting',
  subtitle: 'Paused on: Hello or hi?',
  kind: CardKind.work,
  status: CardStatus.waiting,
  when: 'tawny asked 3 min ago',
  tags: [],
  questionId: 'greeting-q1',
);

const columns = [
  ColumnDto(
    id: ColumnId.inProgress,
    heading: 'In progress',
    cards: [
      CardDto(
        name: 'token-rotation',
        subtitle: 'Rotate plume tokens daily',
        kind: CardKind.work,
        status: CardStatus.inProgress,
        holder: 'ethan-tawny',
        when: 'renewed 20 s ago',
        tags: ['auth', 'sessions'],
      ),
    ],
  ),
  ColumnDto(
    id: ColumnId.open,
    heading: 'Open',
    cards: [
      CardDto(
        name: 'verify-token-rotation',
        subtitle: 'Checks token-rotation',
        kind: CardKind.verification,
        status: CardStatus.open,
        when: 'added 2 min ago',
        tags: ['auth'],
      ),
    ],
  ),
  ColumnDto(
    id: ColumnId.doneRecently,
    heading: 'Done in the last day',
    cards: [],
  ),
];

BoardDto boardWith(List<CardDto> waiting) => BoardDto(
  waiting: ColumnDto(
    id: ColumnId.waiting,
    heading: 'Waiting on a design decision',
    cards: waiting,
  ),
  columns: columns,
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
  String? awaitedPlume,
}) {
  final asked = statement(text, choices: choices);
  final turns = [turn(TurnKind.asked, 'tawny', statement: asked), ...later];
  final latest = turns.lastWhere((turn) => turn.statement != null);
  return QuestionDto(
    id: id,
    item: 'greeting',
    itemTitle: 'Greet the reader',
    outcome: 'The page greets whoever opens it.',
    plume: 'tawny',
    age: '3 min ago',
    stage: stage,
    awaitedPlume: awaitedPlume,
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
  awaitedPlume: 'Waiting for tawny to explain',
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

PlumageApp app({
  BoardDto? board,
  BoardFailure? boardFailure,
  List<QuestionDto> open = const [],
  List<QuestionDto> unclear = const [],
  List<QuestionDto> settled = const [],
  BoardFailure? questionsFailure,
  ServerHere server = ServerHere.unknown,
  bool isStarting = false,
  String? startFailure,
  void Function()? onStart,
  Reactor? onReact,
}) => PlumageApp(
  home: AppShell(
    server: 'http://127.0.0.1:7457',
    board: board ?? boardWith(const []),
    boardFailure: boardFailure,
    questions: QuestionsDto(open: open, unclear: unclear, settled: settled),
    questionsFailure: questionsFailure,
    offer: StartOffer(
      server: server,
      isStarting: isStarting,
      failure: startFailure,
      onStart: onStart ?? () {},
    ),
    onReact: onReact ?? (_, _, _) async => null,
  ),
);

final longQuestion = question(
  'greeting-q2',
  'Which of these words should it say? ' * 6,
  choices: choices,
);
