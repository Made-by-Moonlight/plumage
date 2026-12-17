import 'package:core_bridge/core_bridge.dart';
import 'package:plumage_gui/app_shell.dart';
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

QuestionDto question(
  String id,
  String text, {
  List<String> choices = const [],
  AnswerDto? answer,
}) => QuestionDto(
  id: id,
  item: 'greeting',
  itemTitle: 'Greet the reader',
  outcome: 'The page greets whoever opens it.',
  plume: 'tawny',
  age: '3 min ago',
  question: text,
  considered: 'The readme uses both words.',
  choices: choices,
  answer: answer,
);

final first = question('greeting-q1', 'Hello or hi?', choices: ['Hello', 'Hi']);
final second = question('footer-q1', 'Is a footer wanted?');
final answered = question(
  'title-q1',
  'Which title?',
  answer: const AnswerDto(text: 'The short one.', given: 'barn, 2 h ago'),
);

PlumageApp app({
  BoardDto? board,
  BoardFailure? boardFailure,
  List<QuestionDto> open = const [],
  List<QuestionDto> closed = const [],
  BoardFailure? questionsFailure,
  AnswerSender? onAnswer,
}) => PlumageApp(
  home: AppShell(
    server: 'http://127.0.0.1:7457',
    board: board ?? boardWith(const []),
    boardFailure: boardFailure,
    questions: QuestionsDto(open: open, answered: closed),
    questionsFailure: questionsFailure,
    onAnswer: onAnswer ?? (_, _) async => null,
  ),
);
