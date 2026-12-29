import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/project_screen.dart';
import 'package:plumage_gui/rail.dart';

import 'samples.dart';

WaitingDto asking(String id, String by, int at, String text) => WaitingDto(
  questionId: id,
  itemTitle: id,
  by: by,
  clock: '10:0${at % 10}',
  atMillis: at,
  statement: StatementDto(
    question: text,
    whyItMatters: 'It matters.',
    facts: '',
    choices: const [],
  ),
);

WorkDto threadOn(String id, String label, List<WaitingDto> waiting) => WorkDto(
  id: id,
  label: label,
  awaitingSignOff: const [],
  archived: false,
  waiting: waiting,
  replies: 0,
);

ChatMessageDto proposing(String work, int at) => ChatMessageDto(
  work: work,
  by: 'aerie',
  isMe: false,
  ago: '1h ago',
  clock: '10:0${at % 10}',
  atMillis: at,
  day: 'Today',
  text: 'Shall I put this on the board?',
  images: const [],
  designs: const [],
  proposals: const [ChatProposalDto(id: 'p1', considered: [], drafts: [])],
  sent: const [],
);

class TwoProjects extends FakeProjectDesk {
  TwoProjects() : super(projects: const []) {
    projects = [for (final id in order) summary(id)];
  }

  static const order = ['ninox', 'plumage'];
  final Map<String, List<WorkDto>> works = {
    'plumage': [
      threadOn('plume-status', 'Plume status', [
        asking('status-q1', 'wren', 30, 'Blank line or nothing?'),
      ]),
      threadOn('reply-view', 'Reply view', []),
    ],
    'ninox': [
      threadOn('split-panes', 'Split panes', [
        asking('panes-q1', 'kite', 10, 'Convert saved sessions?'),
        asking('panes-q2', 'kite', 40, 'Keep the old format too?'),
      ]),
    ],
  };

  ProjectSummaryDto summary(String id) => ProjectSummaryDto(
    id: id,
    title: id == 'ninox' ? 'Ninox' : 'Plumage',
    open: works[id]!,
  );

  @override
  Future<ProjectList> list({bool archived = false}) async =>
      (projects: [for (final id in order) summary(id)], failure: null);

  Completer<void>? holdReads;

  @override
  Future<ProjectRead> read(
    String project, {
    String? only,
    bool archived = false,
  }) async {
    await holdReads?.future;
    return readNow(project);
  }

  ProjectRead readNow(String project) => (
    project: ProjectDto(
      id: project,
      title: summary(project).title,
      open: works[project]!,
      messages: project == 'plumage' ? [proposing('reply-view', 20)] : [],
    ),
    failure: null,
  );

  @override
  Future<ProjectFailure?> say(
    String project,
    String? work,
    String text,
    List<ImageDto> images, {
    String? question,
  }) async {
    calls.add('say $project $work [$question] $text');
    works[project] = [
      for (final open in works[project]!)
        threadOn(open.id, open.label, [
          for (final waiting in open.waiting)
            if (waiting.questionId != question) waiting,
        ]),
    ];
    return null;
  }
}

WorkDto designedThread(List<AwaitingDesignDto> awaiting) => WorkDto(
  id: 'login',
  label: 'Login',
  awaitingSignOff: awaiting,
  archived: false,
  waiting: const [],
  replies: 0,
);

const loginV2 = AwaitingDesignDto(
  name: 'login',
  version: 2,
  by: 'wren-for-sam',
  clock: '10:05',
  atMillis: 5,
);

void main() {
  Finder rail(Section section) => find.byWidgetPredicate(
    (one) => one is RailLink && one.section == section,
  );

  Future<void> opened(WidgetTester tester, TwoProjects desk) async {
    tester.view.physicalSize = const Size(1440, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(projectDesk: desk));
    await tester.tap(rail(Section.design));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('needs-you')));
    await tester.pumpAndSettle();
  }

  testWidgets('a question from a plume working here links to its watch view '
      'in Needs you', (tester) async {
    tester.view.physicalSize = const Size(1440, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final watch = FakePlumeWatchDesk(
      entries: const [
        WatchEntryDto(
          plume: 'wren',
          title: 'plume-status',
          doing: 'Thinking',
          isQuiet: false,
          isPaused: false,
          here: true,
        ),
      ],
    );
    await tester.pumpWidget(app(projectDesk: TwoProjects(), watchDesk: watch));
    await tester.tap(rail(Section.design));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('needs-you')));
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('needs-watch-status-q1')), findsOneWidget);
    expect(find.byKey(const Key('needs-watch-panes-q1')), findsNothing);
    await tester.tap(find.byKey(const Key('needs-watch-status-q1')));
    await tester.pumpAndSettle();

    expect(watch.opened, contains('wren'));
  });

  double top(WidgetTester tester, String key) =>
      tester.getTopLeft(find.byKey(Key(key))).dy;

  testWidgets('questions and proposals from every project are one list, '
      'oldest first, with counts', (tester) async {
    await opened(tester, TwoProjects());

    expect(find.text('From every project, oldest first'), findsOneWidget);
    final order = [
      top(tester, 'needs-panes-q1'),
      top(tester, 'needs-proposal-reply-view-20'),
      top(tester, 'needs-status-q1'),
      top(tester, 'needs-panes-q2'),
    ];
    expect([...order]..sort(), order);
    expect(
      find.descendant(
        of: find.byKey(const Key('needs-you')),
        matching: find.text('4'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('needs-count-ninox')),
        matching: find.text('2'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('needs-count-plumage')),
        matching: find.text('2'),
      ),
      findsOneWidget,
    );
    expect(find.text('Ninox, Split panes'), findsNWidgets(2));
    expect(find.text('Plumage, Plume status'), findsOneWidget);
  });

  testWidgets('choosing one opens its thread and answering it clears it', (
    tester,
  ) async {
    final desk = TwoProjects();
    await opened(tester, desk);

    await tester.tap(find.byKey(const Key('needs-open-status-q1')));
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('thread-pane')), findsOneWidget);
    expect(find.byKey(const Key('needs-status-q1')), findsOneWidget);

    await tester.enterText(
      find.descendant(
        of: find.byKey(const Key('thread-pane')),
        matching: find.byType(TextField),
      ),
      'Nothing.',
    );
    await tester.testTextInput.receiveAction(TextInputAction.send);
    await tester.pumpAndSettle();

    expect(
      desk.calls,
      contains('say plumage plume-status [status-q1] Nothing.'),
    );
    expect(find.byKey(const Key('needs-status-q1')), findsNothing);
    expect(find.byKey(const Key('needs-panes-q1')), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('needs-you')),
        matching: find.text('3'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('Needs you stays on screen while a chosen thread loads', (
    tester,
  ) async {
    final desk = TwoProjects();
    await opened(tester, desk);
    desk.holdReads = Completer<void>();

    await tester.tap(find.byKey(const Key('needs-open-status-q1')));
    await tester.pump();

    expect(find.byKey(const Key('needs-you-empty')), findsNothing);
    expect(find.byKey(const Key('needs-status-q1')), findsOneWidget);
    expect(find.byKey(const Key('chat-title')), findsNothing);

    desk.holdReads!.complete();
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('thread-pane')), findsOneWidget);
    expect(find.byKey(const Key('needs-status-q1')), findsOneWidget);
  });

  testWidgets('a design awaiting sign-off is counted, listed and said in its '
      'thread, and clears once signed off', (tester) async {
    final desk = TwoProjects();
    desk.works['plumage'] = [
      designedThread([loginV2]),
    ];
    desk.works['ninox'] = [];
    await opened(tester, desk);

    expect(find.byKey(const Key('needs-count-plumage')), findsOneWidget);
    expect(
      find.byKey(const Key('needs-open-design-login-login-2')),
      findsOneWidget,
    );
    expect(find.text('Sign off in thread'), findsOneWidget);

    await tester.tap(find.byKey(const Key('needs-open-design-login-login-2')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('awaiting-sign-off-login')), findsOneWidget);
    expect(find.byKey(const Key('awaits-sign-off-login')), findsOneWidget);

    desk.works['plumage'] = [designedThread(const [])];
    await tester.pumpWidget(app(projectDesk: desk, revision: 1));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('awaiting-sign-off-login')), findsNothing);
    expect(find.byKey(const Key('awaits-sign-off-login')), findsNothing);
  });
}
