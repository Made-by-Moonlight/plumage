import 'package:core_bridge/core_bridge.dart';
import 'package:plumage_gui/chat_messages.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:plumage_gui/main.dart';
import 'package:plumage_gui/markdown_text.dart';

const reply = '''
## Folding #158 in

I propose **two** steps, *in order*:

1. Rotate tokens daily
   - keep `token.rs` as it is
   - drop the cron job
2. Ship it

| Option | Leads to |
|---|---|
| Daily | A leak lasts a day |
| Never | Leaks last forever |

```
let life = Duration::days(1);
```

See [the issue](https://github.com/Made-by-Moonlight/plumage/issues/158).

<b>raw</b> and <script>alert(1)</script>

![a diagram](https://example.com/diagram.png)
''';

Finder shown(String text) => find.text(text, findRichText: true);

bool inFixedWidth(WidgetTester tester, String code) {
  var found = false;
  for (final text in tester.widgetList<RichText>(find.byType(RichText))) {
    text.text.visitChildren((span) {
      if (span is TextSpan &&
          span.text == code &&
          span.style?.fontFamily == 'monospace') {
        found = true;
      }
      return !found;
    });
  }
  return found;
}

Future<List<String>> render(WidgetTester tester, String text) async {
  final opened = <String>[];
  await tester.pumpWidget(
    PlumageApp(
      linkOpener: (url) async => opened.add(url),
      home: Scaffold(body: SingleChildScrollView(child: MarkdownText(text))),
    ),
  );
  return opened;
}

void main() {
  testWidgets('a reply shows its heading, emphasis and nested list', (
    tester,
  ) async {
    await render(tester, reply);
    expect(shown('Folding #158 in'), findsOneWidget);
    expect(shown('I propose two steps, in order:'), findsOneWidget);
    expect(shown('Rotate tokens daily'), findsOneWidget);
    expect(shown('keep token.rs as it is'), findsOneWidget);
    expect(shown('drop the cron job'), findsOneWidget);
    expect(shown('1.'), findsOneWidget);
    expect(shown('2.'), findsOneWidget);
    expect(find.textContaining('**', findRichText: true), findsNothing);
    expect(find.textContaining('## ', findRichText: true), findsNothing);
  });

  testWidgets('a reply draws its table as a table', (tester) async {
    await render(tester, reply);
    expect(find.byType(Table), findsOneWidget);
    for (final cell in [
      'Option',
      'Leads to',
      'Daily',
      'A leak lasts a day',
      'Never',
      'Leaks last forever',
    ]) {
      expect(
        find.descendant(of: find.byType(Table), matching: shown(cell)),
        findsOneWidget,
        reason: cell,
      );
    }
    expect(find.textContaining('|---', findRichText: true), findsNothing);
  });

  testWidgets('code is set apart in a fixed-width font', (tester) async {
    await render(tester, reply);
    expect(inFixedWidth(tester, 'let life = Duration::days(1);'), isTrue);
    expect(inFixedWidth(tester, 'token.rs'), isTrue);
    expect(find.textContaining('```', findRichText: true), findsNothing);
  });

  testWidgets('a link opens in the browser', (tester) async {
    final opened = await render(tester, reply);
    await tester.tapOnText(find.textRange.ofSubstring('the issue'));
    expect(opened, ['https://github.com/Made-by-Moonlight/plumage/issues/158']);
  });

  testWidgets('raw HTML is shown as text and images are not loaded', (
    tester,
  ) async {
    await render(tester, reply);
    expect(
      find.textContaining('<b>raw</b>', findRichText: true),
      findsOneWidget,
    );
    expect(
      find.textContaining('<script>alert(1)</script>', findRichText: true),
      findsOneWidget,
    );
    expect(find.byType(Image), findsNothing);
    expect(shown('a diagram'), findsOneWidget);
  });

  testWidgets('lines a person typed stay apart', (tester) async {
    await render(tester, 'How long should a token live?\nA day seems enough.');
    expect(
      shown('How long should a token live?\nA day seems enough.'),
      findsOneWidget,
    );
  });

  testWidgets('a message in the project chat is rendered, not raw', (
    tester,
  ) async {
    await tester.pumpWidget(
      PlumageApp(
        home: Scaffold(
          body: Messages(
            waiting: const [],
            focused: null,
            onWork: (_) {},
            isBusy: false,
            onAcceptProposal: (_) {},
            onDiscardProposal: (_) {},
            chat: ProjectDto(
              id: 'plumage',
              title: 'Plumage',
              open: const [],
              messages: const [
                ChatMessageDto(
                  work: 'tray',
                  by: 'heron',
                  isMe: false,
                  ago: 'just now',
                  clock: '10:00',
                  atMillis: 0,
                  day: 'Today',
                  text: '**Folding #158 in.** Keep `token.rs`.',
                  images: [],
                  designs: const [],
                  proposals: [],
                  sent: [],
                ),
              ],
            ),
          ),
        ),
      ),
    );
    expect(shown('Folding #158 in. Keep token.rs.'), findsOneWidget);
    expect(find.byType(MarkdownText), findsOneWidget);
  });
}
