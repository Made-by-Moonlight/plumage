import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/feature_page.dart';

import 'design_samples.dart';
import 'pictures.dart';
import 'samples.dart';

int closed = 0;

typedef Said = ({String project, String work, String text});

Future<void> shown(
  WidgetTester tester,
  FeaturePageDto page, {
  PlumageColors colors = PlumageColors.night,
  Size size = const Size(1440, 900),
  List<Said>? said,
  ProjectFailure? refusal,
  List<ThreadDto>? opened,
  Future<FeatureOpened> Function()? open,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    PlumageTheme(
      colors: colors,
      child: MaterialApp(
        theme: ThemeData(brightness: colors.brightness),
        home: Scaffold(
          body: FeaturePageScreen(
            open: open ?? () async => (page: page, failure: null),
            onClose: () => closed += 1,
            onSay: (project, work, text) async {
              said?.add((project: project, work: work, text: text));
              return refusal;
            },
            onOpenThread: opened?.add,
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Finder inTalk(Finder finder) =>
    find.descendant(of: find.byType(FeatureTalkPane), matching: finder);

void main() {
  setUpAll(loadFonts);

  testWidgets('the page says what the feature is, with its spec and what '
      'happened, and its conversation beside it', (tester) async {
    await shown(tester, featureTalkDesign(TalkState.talking));

    expect(find.text('Idle tickets on the board'), findsWidgets);
    expect(find.textContaining('The board lists only work'), findsOneWidget);
    expect(find.text('The spec'), findsOneWidget);
    expect(find.text('in the first spec'), findsNWidgets(3));
    expect(find.text('from a failed check'), findsOneWidget);
    expect(find.text('What happened'), findsOneWidget);
    expect(find.text('The first check sent it back'), findsOneWidget);
    expect(find.text('Fri 22:31, added one line'), findsOneWidget);
    expect(find.text('waiting for you'), findsOneWidget);
    expect(inTalk(find.text('Needs you')), findsOneWidget);
    expect(
      inTalk(find.textContaining('Should tickets with no repo')),
      findsOneWidget,
    );
    expect(
      inTalk(find.text('Still open. Nothing is decided until you say so.')),
      findsOneWidget,
    );
    expect(inTalk(find.text('How often does that happen?')), findsOneWidget);
    expect(find.byType(FeatureTalkPane), findsOneWidget);
    expect(tester.getSize(find.byType(FeatureTalkPane)).width, talkWidth);
  });

  testWidgets('what is asked stays on top while the thread scrolls', (
    tester,
  ) async {
    await shown(
      tester,
      featureTalkDesign(TalkState.talking),
      size: const Size(1440, 700),
    );
    final pinTop = tester.getTopLeft(find.byKey(const Key('talk-pin'))).dy;

    await tester.drag(
      find.byKey(const Key('talk-lines')),
      const Offset(0, 600),
    );
    await tester.pumpAndSettle();

    expect(tester.getTopLeft(find.byKey(const Key('talk-pin'))).dy, pinTop);
  });

  testWidgets('the newest message is in view when the page opens', (
    tester,
  ) async {
    await shown(
      tester,
      featureTalkDesign(TalkState.talking),
      size: const Size(1440, 700),
    );

    final lines = tester.getRect(find.byKey(const Key('talk-lines')));
    final newest = tester.getRect(
      find.text('Shall I ask wren to add both, with those words?'),
    );
    expect(lines.contains(newest.topLeft), isTrue);
    expect(lines.contains(newest.bottomRight), isTrue);
    final oldest = find.textContaining('The goal names only withdrawn work');
    expect(
      oldest.evaluate().isEmpty ||
          !lines.contains(tester.getRect(oldest).bottomLeft),
      isTrue,
    );
  });

  testWidgets('a question just asked says when, and that the work stopped', (
    tester,
  ) async {
    await shown(tester, featureTalkDesign(TalkState.asked));

    expect(
      inTalk(
        find.text(
          'Asked at 03:02. The work has stopped until this is decided.',
        ),
      ),
      findsOneWidget,
    );
    expect(inTalk(find.text('wren')), findsOneWidget);
    expect(inTalk(find.text('Today')), findsOneWidget);
    expect(inTalk(find.text('Ask, disagree or decide')), findsWidgets);
  });

  testWidgets('once decided, Aerie says what it told the builder and the new '
      'lines show in the spec', (tester) async {
    await shown(tester, featureTalkDesign(TalkState.settled));

    expect(inTalk(find.text('Decided at 09:20')), findsOneWidget);
    expect(
      inTalk(find.text('Both kinds of ticket give a reason')),
      findsOneWidget,
    );
    expect(find.byKey(const Key('told-builder')), findsOneWidget);
    expect(inTalk(find.text('What I told the builder')), findsOneWidget);
    expect(find.text('new, from this conversation'), findsNWidgets(2));
    expect(
      find.text('You decided both kinds of ticket give a reason'),
      findsOneWidget,
    );
    expect(find.text('being built'), findsOneWidget);
    expect(inTalk(find.text('Needs you')), findsNothing);
    final fresh = tester.widget<Text>(
      find.text('new, from this conversation').first,
    );
    expect(fresh.style?.color, PlumageColors.night.done);
  });

  testWidgets('work given back asks how it should go on and shows what it is '
      'judged on instead of a spec', (tester) async {
    await shown(tester, featureTalkDesign(TalkState.givenBack));

    expect(
      inTalk(find.text('Two builders gave this back. How should it go on?')),
      findsOneWidget,
    );
    expect(find.byKey(const Key('judged-on')), findsOneWidget);
    expect(find.text('What it is judged on'), findsOneWidget);
    expect(find.text('It was put on the board without a spec'), findsOneWidget);
    expect(
      find.text('Notes that say where unsaved work is kept always stay.'),
      findsOneWidget,
    );
    expect(find.text('The spec'), findsNothing);
    expect(find.textContaining('before specs were kept'), findsNothing);
    expect(
      find.text('Given back a second time: newer main could not be fetched'),
      findsOneWidget,
    );
  });

  testWidgets('the thread starts about 28 px under the pinned box, not cut '
      'off under it when it is long', (tester) async {
    await shown(
      tester,
      featureTalkDesign(TalkState.givenBack),
      size: const Size(1440, 850),
    );

    final pin = tester.getRect(find.byKey(const Key('talk-pin')));
    final day = tester.getRect(inTalk(find.text('Today')));
    expect(day.center.dy - pin.bottom, closeTo(28, 2));
  });

  testWidgets('an approval links to its pull request', (tester) async {
    await shown(tester, featureTalkDesign(TalkState.approval));

    expect(inTalk(find.text('Approve this before it merges?')), findsOneWidget);
    expect(find.byKey(const Key('talk-pin-link')), findsOneWidget);
    expect(inTalk(find.text('Read pull request 412')), findsOneWidget);
    expect(find.text('Send'), findsOneWidget);
    expect(find.textContaining('Approve', skipOffstage: false), findsOneWidget);
  });

  testWidgets('with nothing waiting the conversation is calm and still open', (
    tester,
  ) async {
    await shown(tester, featureTalkDesign(TalkState.quiet));

    expect(inTalk(find.text('Talk about this work')), findsOneWidget);
    expect(inTalk(find.text('Nothing waits for you here.')), findsOneWidget);
    expect(
      inTalk(find.text('Ask about this work, or change something')),
      findsWidgets,
    );
    expect(inTalk(find.text('Needs you')), findsNothing);
  });

  testWidgets('what the person writes goes to the thread and the page reads '
      'it again', (tester) async {
    final said = <Said>[];
    var opens = 0;
    await shown(
      tester,
      featureTalkDesign(TalkState.talking),
      said: said,
      open: () async {
        opens += 1;
        return (page: featureTalkDesign(TalkState.talking), failure: null);
      },
    );

    await tester.enterText(
      find.byKey(const Key('talk-message')),
      'Then I want both.',
    );
    await tester.tap(find.byKey(const Key('talk-send')));
    await tester.pumpAndSettle();

    expect(said, [
      (project: 'plumage', work: 'idle-tickets', text: 'Then I want both.'),
    ]);
    expect(opens, 2);
    final field = tester.widget<TextField>(
      find.byKey(const Key('talk-message')),
    );
    expect(field.controller?.text, isEmpty);
  });

  testWidgets('control and enter sends, and a refusal is said and keeps the '
      'text', (tester) async {
    final said = <Said>[];
    await shown(
      tester,
      featureTalkDesign(TalkState.asked),
      said: said,
      refusal: const ProjectFailure(problem: ProjectProblem.serverUnreachable),
    );

    await tester.enterText(find.byKey(const Key('talk-message')), 'Both.');
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pumpAndSettle();

    expect(said.single.text, 'Both.');
    expect(
      find.text('The server cannot be reached; try again once it can.'),
      findsOneWidget,
    );
    final field = tester.widget<TextField>(
      find.byKey(const Key('talk-message')),
    );
    expect(field.controller?.text, 'Both.');
  });

  testWidgets('blank text sends nothing', (tester) async {
    final said = <Said>[];
    await shown(tester, featureTalkDesign(TalkState.asked), said: said);

    await tester.enterText(find.byKey(const Key('talk-message')), '   ');
    await tester.tap(find.byKey(const Key('talk-send')));
    await tester.pumpAndSettle();

    expect(said, isEmpty);
  });

  testWidgets('the same thread opens in the chat', (tester) async {
    final opened = <ThreadDto>[];
    await shown(tester, featureTalkDesign(TalkState.quiet), opened: opened);

    expect(find.text('Also in the chat, as the thread '), findsOneWidget);
    await tester.tap(find.byKey(const Key('open-thread')));

    expect(opened.single.work, 'idle-tickets');
    expect(opened.single.project, 'plumage');
  });

  testWidgets('while Aerie owes an answer the page says so', (tester) async {
    final page = featureTalkDesign(TalkState.asked);
    await shown(
      tester,
      FeaturePageDto(
        name: page.name,
        title: page.title,
        project: page.project,
        what: page.what,
        why: page.why,
        stretches: page.stretches,
        began: page.began,
        events: page.events,
        lines: page.lines,
        leftOut: page.leftOut,
        days: page.days,
        hasSpec: page.hasSpec,
        judged: page.judged,
        judgedWhy: page.judgedWhy,
        happened: page.happened,
        pin: page.pin,
        talk: [
          ...page.talk,
          const TalkLineDto(
            speaker: SpeakerDto.person,
            name: 'You',
            clock: '09:10',
            paragraphs: ['How often does that happen?'],
          ),
        ],
        thread: page.thread,
        hint: page.hint,
      ),
    );

    expect(find.text('Aerie is writing an answer'), findsOneWidget);
  });

  testWidgets('no wording on the page says roost, in any state', (
    tester,
  ) async {
    for (final state in TalkState.values) {
      await shown(tester, featureTalkDesign(state));
      final said = [
        for (final text in tester.widgetList<Text>(find.byType(Text)))
          text.data ?? '',
      ];
      expect(
        said.where((text) => text.toLowerCase().contains('roost')),
        isEmpty,
      );
    }
  });

  testWidgets('it draws in every theme and state without overflowing', (
    tester,
  ) async {
    for (final colors in [
      PlumageColors.night,
      PlumageColors.daylight,
      PlumageColors.tawny,
      PlumageColors.snowy,
      PlumageColors.kingfisher,
    ]) {
      for (final state in TalkState.values) {
        await shown(tester, featureTalkDesign(state), colors: colors);
        expect(tester.takeException(), isNull);
      }
    }
    await shown(tester, sampleFeaturePage, size: const Size(800, 900));
    expect(tester.takeException(), isNull);
  });

  testWidgets('a feature that cannot be loaded says why', (tester) async {
    await tester.pumpWidget(
      PlumageTheme(
        colors: PlumageColors.night,
        child: MaterialApp(
          home: Scaffold(
            body: FeaturePageScreen(
              onClose: () {},
              open: () async => (
                page: null,
                failure: const FeaturePageFailure(
                  problem: FeaturePageProblem.serverUnreachable,
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Cannot reach the server.'), findsOneWidget);
  });

  testWidgets('All work can be reached from the keyboard and goes back', (
    tester,
  ) async {
    closed = 0;
    await shown(tester, sampleFeaturePage);

    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    expect(FocusManager.instance.primaryFocus, isNotNull);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(closed, 1);
    await tester.tap(find.text('All work'));
    expect(closed, 2);
  });
}
