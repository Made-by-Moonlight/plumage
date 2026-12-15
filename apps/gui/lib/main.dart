import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'board_page.dart';

const server = String.fromEnvironment(
  'PLUMAGE_SERVER',
  defaultValue: 'http://127.0.0.1:7457',
);

Future<void> main() async {
  await RustLib.init();
  runApp(const PlumageApp(home: BoardPage(server: server)));
}

class PlumageApp extends StatelessWidget {
  const PlumageApp({super.key, required this.home});

  final Widget home;

  @override
  Widget build(BuildContext context) {
    const colors = PlumageColors.night;
    return PlumageTheme(
      colors: colors,
      child: MaterialApp(
        title: 'Plumage',
        theme: ThemeData(
          brightness: Brightness.dark,
          scaffoldBackgroundColor: colors.bg,
          colorScheme: ColorScheme.fromSeed(
            seedColor: colors.accent,
            brightness: Brightness.dark,
          ),
        ),
        home: home,
      ),
    );
  }
}
