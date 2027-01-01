import 'package:core_bridge/core_bridge.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:plumage_gui/rail.dart';
import 'package:plumage_gui/work_screen.dart';

import 'design_samples.dart';
import 'pictures.dart';
import 'samples.dart';

void main() {
  screen('UnderWay', const Size(1440, 1000), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayDesign,
        workView: WorkView.underWay,
        today: DateTime(2026, 12, 28),
        designSignOffs: 1,
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
  });

  screen('UnderWayQuiet', const Size(1440, 1140), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayQuiet,
        workView: WorkView.underWay,
        today: DateTime(2026, 12, 28),
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
  });

  screen('Planned', const Size(1440, 1421), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayDesign,
        boardDesk: FakeBoardDesk(planned: designPlanned()),
        designSignOffs: 1,
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Spec page').first);
    await tester.pumpAndSettle();
  });

  for (final (name, state) in [
    ('FeatureTalk', TalkState.talking),
    ('FeatureTalk-just-asked', TalkState.asked),
    ('FeatureTalk-decided', TalkState.settled),
    ('FeatureTalk-given-back', TalkState.givenBack),
    ('FeatureTalk-approval', TalkState.approval),
    ('FeatureTalk-nothing-waiting', TalkState.quiet),
  ]) {
    screen(name, const Size(1440, 900), (tester, colors) async {
      await tester.pumpWidget(
        app(
          designSignOffs: 1,
          underWay: underWayDesign,
          workView: WorkView.underWay,
          boardDesk: FakeBoardDesk(featurePage: featureTalkDesign(state)),
          colors: colors,
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Withdrawn section on the board'));
      await tester.pumpAndSettle();
    });
  }

  screen('FeaturePieces', const Size(1440, 900), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayDesign,
        workView: WorkView.underWay,
        boardDesk: designPiecesDesk(),
        designSignOffs: 1,
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('Designs drawn in the chat'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('see-pieces')));
    await tester.pumpAndSettle();
  });

  screen('Piece', const Size(1440, 900), (tester, colors) async {
    await tester.pumpWidget(
      app(
        underWay: underWayDesign,
        workView: WorkView.underWay,
        boardDesk: designPiecesDesk(),
        designSignOffs: 1,
        colors: colors,
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('Designs drawn in the chat'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('see-pieces')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('piece-pictures')));
    await tester.pumpAndSettle();
  });

  screen('Chat', const Size(1440, 900), (tester, colors) async {
    await tester.pumpWidget(app(projectDesk: chatDesign, colors: colors));
    await tester.tap(
      find.byWidgetPredicate(
        (one) => one is RailLink && one.section == Section.design,
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('project-plumage')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('3 replies'));
    await tester.pumpAndSettle();
  });

  screen('PlumeWatch', const Size(1440, 900), (tester, colors) async {
    final desk = FakePlumeWatchDesk(
      entries: const [
        WatchEntryDto(
          plume: 'wren',
          title: 'Show both lines in the app',
          doing: 'Running the tests',
          isQuiet: false,
          isPaused: false,
          here: true,
        ),
        WatchEntryDto(
          plume: 'kite',
          title: 'Package the tray for macOS',
          doing: 'Thinking',
          isQuiet: false,
          isPaused: false,
          here: true,
        ),
        WatchEntryDto(
          plume: 'finch',
          title: 'Search the brain',
          doing: 'Quiet for 34 min',
          isQuiet: true,
          isPaused: false,
          here: true,
        ),
      ],
      sessions: {'wren': watchDesign},
    );
    await tester.pumpWidget(
      app(
        plumes: const PlumesDto(
          here: true,
          plumes: [
            PlumeRowDto(
              plume: 'wren',
              activity: PlumeActivityDto.working,
              doing: 'working on token-rotation',
              runningOn: 'claude',
              today: r'$3.40',
            ),
          ],
        ),
        watchDesk: desk,
        colors: colors,
      ),
    );
    await tester.tap(
      find.byWidgetPredicate(
        (one) => one is RailLink && one.section == Section.settings,
      ),
    );
    await tester.pump();
    await tester.tap(find.text('Plumes on this computer'));
    await tester.pump();
    await tester.tap(find.byKey(const Key('watch-wren')));
    await tester.pumpAndSettle();
  });
}
