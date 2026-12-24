import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

class ThemeChoice extends InheritedWidget {
  const ThemeChoice({
    super.key,
    required this.palette,
    required this.onSelect,
    required super.child,
  });

  final PlumagePalette palette;
  final ValueChanged<PlumagePalette> onSelect;

  static ThemeChoice? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ThemeChoice>();

  @override
  bool updateShouldNotify(ThemeChoice oldWidget) =>
      palette != oldWidget.palette;
}
