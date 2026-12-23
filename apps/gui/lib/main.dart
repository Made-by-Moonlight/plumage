import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'home_page.dart';
import 'markdown_text.dart';

const defaultServer = String.fromEnvironment(
  'PLUMAGE_SERVER',
  defaultValue: 'http://127.0.0.1:7457',
);
const serverOption = '--server=';
const questionsOption = '--design-questions';

String serverIn(List<String> arguments) {
  final named = arguments.where((one) => one.startsWith(serverOption));
  return named.isEmpty
      ? defaultServer
      : named.last.substring(serverOption.length);
}

bool opensOnQuestions(List<String> arguments) =>
    arguments.contains(questionsOption);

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
        opensOnQuestions: opensOnQuestions(arguments),
      ),
    ),
  );
}

class PlumageApp extends StatelessWidget {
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
  Widget build(BuildContext context) {
    return PlumageTheme(
      colors: colors,
      child: LinkOpener(
        open: linkOpener,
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
          home: home,
        ),
      ),
    );
  }
}
