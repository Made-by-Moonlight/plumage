import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/piece_pages.dart';
import 'package:plumage_gui/work_screen.dart';

import 'samples.dart';
import 'under_way_test.dart' as under_way;

const themes = [
  PlumageColors.night,
  PlumageColors.daylight,
  PlumageColors.tawny,
  PlumageColors.snowy,
  PlumageColors.kingfisher,
];

Future<void> draw(
  WidgetTester tester,
  Widget screen, {
  PlumageColors colors = PlumageColors.night,
}) async {
  tester.view.physicalSize = const Size(1440, 1200);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    PlumageTheme(
      colors: colors,
      child: MaterialApp(
        theme: ThemeData(brightness: colors.brightness),
        home: Scaffold(body: screen),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Widget piecesScreen({
  void Function(PieceRowDto)? onPiece,
  VoidCallback? onFeature,
  VoidCallback? onChat,
}) => FeaturePiecesScreen(
  open: () async => (pieces: sampleFeaturePieces, failure: null),
  onAllWork: () {},
  onFeature: onFeature ?? () {},
  onPiece: onPiece ?? (_) {},
  onChat: onChat ?? () {},
);

Widget pieceScreen({
  void Function(PieceStepDto, SessionRefDto, String)? onReadSession,
  PieceDto piece = samplePiece,
}) => PieceScreen(
  open: () async => (piece: piece, failure: null),
  featureTitle: 'Idle tickets on the board',
  onAllWork: () {},
  onPieces: () {},
  onReadSession: onReadSession ?? (_, _, _) {},
);

void main() {
  testWidgets('the pieces of a feature are one row each on one timeline', (
    tester,
  ) async {
    await draw(tester, piecesScreen());

    expect(find.text('Idle tickets on the board'), findsOneWidget);
    expect(find.text('One of three pieces is in.'), findsOneWidget);
    expect(find.text('Plumage draws a picture of each design'), findsOneWidget);
    expect(find.text('merged Sun 22:30'), findsOneWidget);
    expect(find.text('being built, 5 h'), findsOneWidget);
    expect(find.text('waiting, 77 h'), findsOneWidget);
    expect(find.text('In the chat'), findsOneWidget);
    expect(find.text('9 h built'), findsOneWidget);
    expect(find.text('kite'), findsOneWidget);
    expect(
      find.text('The name in a bar is the plume that did that step.'),
      findsOneWidget,
    );
    for (final kind in StepKindDto.values) {
      expect(find.text(capitalized(stepWords(kind))), findsWidgets);
    }
  });

  testWidgets('each bar says its step in words', (tester) async {
    final semantics = tester.ensureSemantics();
    await draw(tester, piecesScreen());

    expect(find.bySemanticsLabel(RegExp('kite, built, 4 h')), findsOneWidget);
    expect(find.bySemanticsLabel(RegExp('finch, built, 5 h')), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('a piece opens from its name, with the keyboard too', (
    tester,
  ) async {
    final opened = <String>[];
    await draw(tester, piecesScreen(onPiece: (row) => opened.add(row.name)));

    await tester.tap(find.text('A person signs off a design'));
    expect(opened, ['signoff']);

    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(opened.length, greaterThan(1));
  });

  testWidgets('the pieces go back to the feature', (tester) async {
    var back = 0;
    await draw(tester, piecesScreen(onFeature: () => back += 1));

    await tester.tap(find.byKey(const Key('back-to-feature')));
    expect(back, 1);
  });

  testWidgets('a piece lists every step and opens the step that failed', (
    tester,
  ) async {
    await draw(tester, pieceScreen());

    expect(find.text('Plumage draws a picture of each design'), findsOneWidget);
    expect(find.textContaining('sent back once'), findsOneWidget);
    expect(find.text('Agreed in the chat'), findsOneWidget);
    expect(find.text('Waited for a plume'), findsOneWidget);
    expect(find.text('Built'), findsOneWidget);
    expect(find.text('Merged'), findsOneWidget);
    expect(find.text('Checked, and sent back'), findsWidgets);
    expect(find.text('None blank: failed on 2 of 9 designs'), findsOne);
    expect(find.text('wren, on claude sonnet'), findsWidgets);
  });

  testWidgets('choosing another step opens its own detail', (tester) async {
    await draw(tester, pieceScreen());

    await tester.tap(find.byKey(const Key('step-Sun 12:00-Built')));
    await tester.pumpAndSettle();

    expect(find.text('Added the picture step.'), findsOneWidget);
    expect(find.text('First picture drawn'), findsOneWidget);
    expect(find.text('None blank: failed on 2 of 9 designs'), findsNothing);
  });

  testWidgets('a step with a session can be read, and says where', (
    tester,
  ) async {
    final read = <String>[];
    await draw(
      tester,
      pieceScreen(
        onReadSession: (step, session, piece) =>
            read.add('${session.plume} ${session.began} $piece'),
      ),
    );

    await tester.tap(find.text('Read the whole session'));
    expect(read, ['wren 2000 Plumage draws a picture of each design']);
  });

  testWidgets('a step with no session says none was recorded', (tester) async {
    const bare = PieceDto(
      name: 'pictures',
      title: 'Plumage draws a picture of each design',
      summary: 'Under way.',
      steps: [
        PieceStepDto(
          kind: StepKindDto.built,
          when: 'Sun 12:00',
          title: 'Built',
          who: '',
          took: '4 h',
          say: 'The plume did not write down what it did.',
          log: [],
          sessions: [],
        ),
      ],
    );
    await draw(tester, pieceScreen(piece: bare));

    expect(find.byKey(const Key('session-none')), findsOneWidget);
    expect(find.text('Read the whole session'), findsNothing);
  });

  testWidgets('a piece with several sessions names each plume', (tester) async {
    const two = PieceDto(
      name: 'pictures',
      title: 'Plumage draws a picture of each design',
      summary: 'Under way.',
      steps: [
        PieceStepDto(
          kind: StepKindDto.built,
          when: 'Sun 12:00',
          title: 'Built',
          who: 'kite, on codex; finch, on codex',
          took: '4 h',
          say: 'Built it.',
          log: [],
          sessions: [
            SessionRefDto(plume: 'kite', began: 1),
            SessionRefDto(plume: 'finch', began: 2),
          ],
        ),
      ],
    );
    await draw(tester, pieceScreen(piece: two));

    expect(find.text('Read the session of kite'), findsOneWidget);
    expect(find.text('Read the session of finch'), findsOneWidget);
  });

  testWidgets('a session that ended is read lines and all, and says it ended', (
    tester,
  ) async {
    await draw(
      tester,
      SessionReadScreen(
        open: () async => (watched: sampleSession(), failed: false),
        onClose: () {},
      ),
    );

    expect(find.text('Reading how designs are stored.'), findsOneWidget);
    expect(
      find.text('This session has ended. What is shown is where it ended.'),
      findsOneWidget,
    );
  });

  testWidgets('a session from another machine says it can only be read there', (
    tester,
  ) async {
    const words =
        'wren ran this session on another machine. What a session prints stays on '
        'the machine that ran it, so it can only be read there.';
    await draw(
      tester,
      SessionReadScreen(
        open: () async => (
          watched: sampleSession(
            pulse: WatchPulseDto.elsewhere,
            live: words,
            lines: const [],
          ),
          failed: false,
        ),
        onClose: () {},
      ),
    );

    expect(find.text(words), findsOneWidget);
  });

  testWidgets('a session read from a piece can be narrowed to the terminal', (
    tester,
  ) async {
    await draw(
      tester,
      SessionReadScreen(
        open: () async => (watched: sampleSession(), failed: false),
        onClose: () {},
      ),
    );
    expect(find.text('Reading how designs are stored.'), findsOneWidget);

    await tester.tap(find.byKey(const Key('session-terminal')));
    await tester.pump();
    expect(find.text('Reading how designs are stored.'), findsNothing);

    await tester.tap(find.byKey(const Key('session-everything')));
    await tester.pump();
    expect(find.text('Reading how designs are stored.'), findsOneWidget);
  });

  testWidgets('a session from another machine says so in the body', (
    tester,
  ) async {
    const words = 'wren ran this on another machine.';
    await draw(
      tester,
      SessionReadScreen(
        open: () async => (
          watched: sampleSession(
            pulse: WatchPulseDto.elsewhere,
            live: words,
            lines: const [],
          ),
          failed: false,
        ),
        onClose: () {},
      ),
    );
    expect(
      tester.widget<Text>(find.byKey(const Key('session-explained'))).data,
      words,
    );
  });

  testWidgets('a session this machine no longer has says so in the body', (
    tester,
  ) async {
    const words = 'This machine ran wren\'s session but no longer has it.';
    await draw(
      tester,
      SessionReadScreen(
        open: () async => (
          watched: sampleSession(live: words, lines: const []),
          failed: false,
        ),
        onClose: () {},
      ),
    );

    expect(
      tester.widget<Text>(find.byKey(const Key('session-explained'))).data,
      words,
    );
    expect(find.text(words), findsOneWidget);
    expect(tester.widget<Text>(find.byKey(const Key('session-live'))).data, '');
  });

  testWidgets('a piece does not say where sessions can be read', (
    tester,
  ) async {
    await draw(tester, pieceScreen());
    expect(find.textContaining('only on the machine'), findsNothing);
    expect(find.text('Read the whole session'), findsOneWidget);
  });

  testWidgets('a step with no duration shows no stray comma', (tester) async {
    const agreed = PieceDto(
      name: 'pictures',
      title: 'Plumage draws a picture of each design',
      summary: 'Under way.',
      steps: [
        PieceStepDto(
          kind: StepKindDto.workedOut,
          when: 'Fri 11:00',
          title: 'Agreed in the chat',
          who: 'you and Aerie',
          took: '',
          say: 'Every design shows as a picture.',
          log: [],
          sessions: [],
        ),
      ],
    );
    await draw(tester, pieceScreen(piece: agreed));
    expect(find.text('Fri 11:00'), findsWidgets);
    expect(find.text('Fri 11:00,'), findsNothing);
    expect(find.textContaining(', '), findsNothing);
  });

  testWidgets('the links in the pieces are in the accent colour', (
    tester,
  ) async {
    for (final colors in themes) {
      await draw(tester, piecesScreen(), colors: colors);
      for (final key in ['open-the-chat', 'back-to-feature']) {
        final style = tester
            .widget<TextButton>(find.byKey(Key(key)))
            .style!
            .foregroundColor!
            .resolve({});
        expect(style, colors.accent);
      }
    }
  });

  testWidgets('See its pieces on the feature is in the accent colour', (
    tester,
  ) async {
    for (final colors in themes) {
      await tester.pumpWidget(const SizedBox.shrink());
      await under_way.shown(
        tester,
        underWayOf([
          project('Plumage', [under_way.moving]),
        ]),
        colors: colors,
      );
      await tester.tap(find.byType(FeatureRow));
      await tester.pumpAndSettle();
      final button = tester.widget<TextButton>(
        find.byKey(const Key('see-pieces')),
      );
      expect(button.style!.foregroundColor!.resolve({}), colors.accent);
      expect(button.style!.textStyle!.resolve({})!.fontSize, 13);
    }
  });

  testWidgets('where the time went is drawn by hours, not all equal', (
    tester,
  ) async {
    await draw(tester, piecesScreen());
    final flexes = tester
        .widgetList<Expanded>(
          find.descendant(
            of: find.byType(WhereTheTimeWent),
            matching: find.byType(Expanded),
          ),
        )
        .map((one) => one.flex)
        .toList();
    expect(flexes.length, 2);
    expect(flexes[1], greaterThan(flexes[0] * 10));
  });

  testWidgets('the legend names each step with a capital', (tester) async {
    await draw(tester, piecesScreen());
    expect(find.text('Worked out'), findsOneWidget);
    expect(find.text('Built'), findsOneWidget);
  });

  testWidgets('the chat can be opened from the pieces', (tester) async {
    var opened = 0;
    await draw(tester, piecesScreen(onChat: () => opened += 1));
    await tester.tap(find.byKey(const Key('open-the-chat')));
    expect(opened, 1);
  });

  testWidgets('a session that cannot be read says so', (tester) async {
    await draw(
      tester,
      SessionReadScreen(
        open: () async => (watched: null, failed: true),
        onClose: () {},
      ),
    );

    expect(find.text('This session cannot be read now.'), findsOneWidget);
  });

  testWidgets('every page draws in all five themes without overflowing', (
    tester,
  ) async {
    for (final colors in themes) {
      await draw(tester, piecesScreen(), colors: colors);
      expect(tester.takeException(), isNull);
      await draw(tester, pieceScreen(), colors: colors);
      expect(tester.takeException(), isNull);
      await draw(
        tester,
        SessionReadScreen(
          open: () async => (watched: sampleSession(), failed: false),
          onClose: () {},
        ),
        colors: colors,
      );
      expect(tester.takeException(), isNull);
    }
  });

  testWidgets('a feature opens into its pieces, a piece, and its session', (
    tester,
  ) async {
    await under_way.shown(
      tester,
      underWayOf([
        project('Plumage', [under_way.moving]),
      ]),
    );

    await tester.tap(find.byType(FeatureRow));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('see-pieces')));
    await tester.pumpAndSettle();
    expect(find.text('One of three pieces is in.'), findsOneWidget);

    await tester.tap(find.byKey(const Key('piece-pictures')));
    await tester.pumpAndSettle();
    expect(find.text('Read the whole session'), findsOneWidget);

    await tester.tap(find.text('Read the whole session'));
    await tester.pumpAndSettle();
    expect(find.text('Reading how designs are stored.'), findsOneWidget);

    await tester.tap(find.byKey(const Key('session-close')));
    await tester.pumpAndSettle();
    expect(find.text('Read the whole session'), findsOneWidget);

    await tester.tap(find.text('All work'));
    await tester.pumpAndSettle();
    expect(find.text('1 feature under way, 0 need you'), findsOneWidget);
  });
}
