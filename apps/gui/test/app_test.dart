import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/board_screen.dart';
import 'package:plumage_gui/main.dart';

const board = BoardDto(
  columns: [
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
  ],
);

void main() {
  test('uses the server it is started with', () {
    expect(serverIn([]), defaultServer);
    expect(serverIn(['-psn_0_1']), defaultServer);
    expect(serverIn(['--server=http://127.0.0.1:1']), 'http://127.0.0.1:1');
  });

  for (final width in [800.0, 1440.0]) {
    testWidgets('fits a ${width.toInt()} px window', (tester) async {
      tester.view.physicalSize = Size(width, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        const PlumageApp(
          home: BoardScreen(
            server: 'http://127.0.0.1:7457',
            board: board,
            failure: null,
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('renders every column and card', (tester) async {
    await tester.pumpWidget(
      const PlumageApp(
        home: BoardScreen(
          server: 'http://127.0.0.1:7457',
          board: board,
          failure: null,
        ),
      ),
    );

    expect(find.text('In progress'), findsOneWidget);
    expect(find.text('Done in the last day'), findsOneWidget);
    expect(find.text('token-rotation'), findsOneWidget);
    expect(find.text('ethan-tawny'), findsOneWidget);
    expect(find.text('Checks token-rotation'), findsOneWidget);
    expect(find.text('unclaimed'), findsOneWidget);
    expect(
      find.byWidgetPredicate(
        (widget) =>
            widget is KindMark &&
            widget.shape == MarkShape.openSquare &&
            widget.label == 'Verification item',
      ),
      findsOneWidget,
    );
  });

  testWidgets('keeps the last board when the server is unreachable', (
    tester,
  ) async {
    await tester.pumpWidget(
      const PlumageApp(
        home: BoardScreen(
          server: 'http://127.0.0.1:7457',
          board: board,
          failure: BoardFailure.serverUnreachable,
        ),
      ),
    );

    expect(
      find.text(failureMessage(BoardFailure.serverUnreachable)),
      findsOneWidget,
    );
    expect(find.text('token-rotation'), findsOneWidget);
  });

  test('explains every failure', () {
    for (final failure in BoardFailure.values) {
      expect(failureMessage(failure), isNotEmpty);
    }
  });
}
