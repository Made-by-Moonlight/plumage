import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'home_page.dart';
import 'markdown_text.dart';
import 'theme_choice.dart';

const defaultServer = String.fromEnvironment(
  'PLUMAGE_SERVER',
  defaultValue: 'http://127.0.0.1:7457',
);
const serverOption = '--server=';
const questionsOption = '--design-questions';
const questionOption = '--design-question=';

String serverIn(List<String> arguments) {
  final named = arguments.where((one) => one.startsWith(serverOption));
  return named.isEmpty
      ? defaultServer
      : named.last.substring(serverOption.length);
}

bool opensOnQuestions(List<String> arguments) =>
    arguments.contains(questionsOption);

String? questionIn(List<String> arguments) {
  final named = arguments.where((one) => one.startsWith(questionOption));
  return named.isEmpty ? null : named.last.substring(questionOption.length);
}

Future<void> openInBrowser(String url) async {
  try {
    await openLink(url: url);
  } on LinkFailure catch (failure) {
    debugPrint('The link did not open: ${failure.reason}');
  }
}

Future<void> main(List<String> arguments) async {
  await loadCore();
  runApp(
    PlumageApp(
      home: HomePage(
        server: serverIn(arguments),
        opensOnQuestions:
            opensOnQuestions(arguments) || questionIn(arguments) != null,
        opensOnQuestion: questionIn(arguments),
      ),
    ),
  );
}

class PlumageApp extends StatefulWidget {
  const PlumageApp({
    super.key,
    required this.home,
    this.colors = PlumageColors.night,
    this.linkOpener = openInBrowser,
  });

  final Widget home;
  final PlumageColors colors;
  final OpenLink linkOpener;

  @override
  State<PlumageApp> createState() => _PlumageAppState();
}

class _PlumageAppState extends State<PlumageApp> {
  late PlumageColors colors = widget.colors;

  @override
  Widget build(BuildContext context) {
    final palette = PlumagePalette.values.firstWhere(
      (one) => one.colors == colors,
      orElse: () => PlumagePalette.night,
    );
    return PlumageTheme(
      colors: colors,
      child: ThemeChoice(
        palette: palette,
        onSelect: (chosen) => setState(() => colors = chosen.colors),
        child: LinkOpener(
          open: widget.linkOpener,
          child: MaterialApp(
            title: 'Plumage',
            debugShowCheckedModeBanner: false,
            theme: ThemeData(
              brightness: colors.brightness,
              scaffoldBackgroundColor: colors.bg,
              colorScheme: ColorScheme.fromSeed(
                seedColor: colors.accent,
                brightness: colors.brightness,
              ),
            ),
            home: widget.home,
          ),
        ),
      ),
    );
  }
}
