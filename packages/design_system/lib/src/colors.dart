import 'package:flutter/widgets.dart';

enum PlumagePalette {
  night('Nightjar', 'Plum-indigo dark. The default.', PlumageColors.night),
  daylight('Dove', 'Soft light for bright rooms.', PlumageColors.daylight),
  tawny(
    'Tawny',
    'Warm owl-brown dark with amber accents.',
    PlumageColors.tawny,
  ),
  snowy('Snowy', 'The highest-contrast light theme.', PlumageColors.snowy),
  kingfisher(
    'Kingfisher',
    'Deep teal dark with orange decisions.',
    PlumageColors.kingfisher,
  );

  const PlumagePalette(this.label, this.description, this.colors);

  final String label;
  final String description;
  final PlumageColors colors;
}

@immutable
class PlumageColors {
  const PlumageColors({
    required this.brightness,
    required this.bg,
    required this.panel,
    required this.raised,
    required this.canvas,
    required this.line,
    required this.edge,
    required this.focus,
    required this.text,
    required this.text2,
    required this.textMuted,
    required this.onAccent,
    required this.accent,
    required this.work,
    required this.verification,
    required this.attention,
    required this.decision,
    required this.working,
    required this.idle,
    required this.lost,
    required this.done,
    required this.waiting,
    required this.areas,
  });

  static const night = PlumageColors(
    brightness: Brightness.dark,
    bg: Color(0xFF13111E),
    panel: Color(0xFF1B1829),
    raised: Color(0xFF25213A),
    canvas: Color(0xFF100E1A),
    line: Color(0xFF2F2A45),
    edge: Color(0xFF3A3456),
    focus: Color(0xFFA396FF),
    text: Color(0xFFEEEBF7),
    text2: Color(0xFFC8C3DC),
    textMuted: Color(0xFF9A94B5),
    onAccent: Color(0xFF13111E),
    accent: Color(0xFFA396FF),
    work: Color(0xFF5CC8E0),
    verification: Color(0xFF6FD6A6),
    attention: Color(0xFFF5C451),
    decision: Color(0xFFA08CFF),
    working: Color(0xFF6FD6A6),
    idle: Color(0xFF9A94B5),
    lost: Color(0xFF6E6890),
    done: Color(0xFF6FD6A6),
    waiting: Color(0xFFE08F6E),
    areas: [
      Color(0xFF5CC8E0),
      Color(0xFFA08CFF),
      Color(0xFF6FD6A6),
      Color(0xFFE08F6E),
      Color(0xFFF28DAE),
      Color(0xFFD3A8F5),
      Color(0xFF8FB4FF),
      Color(0xFFD9C58F),
    ],
  );

  static const daylight = PlumageColors(
    brightness: Brightness.light,
    bg: Color(0xFFF4F3F8),
    panel: Color(0xFFFFFFFF),
    raised: Color(0xFFEEECF5),
    canvas: Color(0xFFFAF9FC),
    line: Color(0xFFE0DCEB),
    edge: Color(0xFFD3CEE2),
    focus: Color(0xFF5B46E0),
    text: Color(0xFF1B1730),
    text2: Color(0xFF3D3856),
    textMuted: Color(0xFF625D7C),
    onAccent: Color(0xFFFFFFFF),
    accent: Color(0xFF5B46E0),
    work: Color(0xFF1A88A1),
    verification: Color(0xFF1F8C5A),
    attention: Color(0xFFB7791F),
    decision: Color(0xFF6550DC),
    working: Color(0xFF1F8C5A),
    idle: Color(0xFF625D7C),
    lost: Color(0xFF9A95B0),
    done: Color(0xFF1F8C5A),
    waiting: Color(0xFFB8552F),
    areas: [
      Color(0xFF1A88A1),
      Color(0xFF6550DC),
      Color(0xFF1F8C5A),
      Color(0xFFB8552F),
      Color(0xFFBE3F69),
      Color(0xFF8C4CC4),
      Color(0xFF3A69D2),
      Color(0xFF87702C),
    ],
  );

  static const tawny = PlumageColors(
    brightness: Brightness.dark,
    bg: Color(0xFF17120E),
    panel: Color(0xFF1F1914),
    raised: Color(0xFF2A221B),
    canvas: Color(0xFF140F0B),
    line: Color(0xFF3A2F25),
    edge: Color(0xFF4A3C2F),
    focus: Color(0xFFE9A15B),
    text: Color(0xFFF3EADF),
    text2: Color(0xFFD8CBBB),
    textMuted: Color(0xFFA8977F),
    onAccent: Color(0xFF17120E),
    accent: Color(0xFFE9A15B),
    work: Color(0xFF7FC4B8),
    verification: Color(0xFFA6CF7A),
    attention: Color(0xFFF2D16B),
    decision: Color(0xFFE9A15B),
    working: Color(0xFFA6CF7A),
    idle: Color(0xFFA8977F),
    lost: Color(0xFF6F604E),
    done: Color(0xFFA6CF7A),
    waiting: Color(0xFFD9776A),
    areas: [
      Color(0xFF7FC4B8),
      Color(0xFFE9A15B),
      Color(0xFFA6CF7A),
      Color(0xFFD9776A),
      Color(0xFFC99AD6),
      Color(0xFFE6C27A),
      Color(0xFF8DB2D9),
      Color(0xFFB8A48A),
    ],
  );

  static const snowy = PlumageColors(
    brightness: Brightness.light,
    bg: Color(0xFFFFFFFF),
    panel: Color(0xFFFFFFFF),
    raised: Color(0xFFF1F3F6),
    canvas: Color(0xFFF7F8FA),
    line: Color(0xFFD5DAE1),
    edge: Color(0xFFC3CAD4),
    focus: Color(0xFF1D4ED8),
    text: Color(0xFF0B1220),
    text2: Color(0xFF253047),
    textMuted: Color(0xFF4F5B70),
    onAccent: Color(0xFFFFFFFF),
    accent: Color(0xFF1D4ED8),
    work: Color(0xFF0E7490),
    verification: Color(0xFF15803D),
    attention: Color(0xFFB45309),
    decision: Color(0xFF6D28D9),
    working: Color(0xFF15803D),
    idle: Color(0xFF4F5B70),
    lost: Color(0xFF8A94A6),
    done: Color(0xFF15803D),
    waiting: Color(0xFFC2410C),
    areas: [
      Color(0xFF0E7490),
      Color(0xFF6D28D9),
      Color(0xFF15803D),
      Color(0xFFC2410C),
      Color(0xFFBE185D),
      Color(0xFF7E22CE),
      Color(0xFF1D4ED8),
      Color(0xFF854D0E),
    ],
  );

  static const kingfisher = PlumageColors(
    brightness: Brightness.dark,
    bg: Color(0xFF0C1418),
    panel: Color(0xFF121C21),
    raised: Color(0xFF1A272D),
    canvas: Color(0xFF0A1115),
    line: Color(0xFF24343B),
    edge: Color(0xFF2E434B),
    focus: Color(0xFF3FC8E4),
    text: Color(0xFFE6F2F4),
    text2: Color(0xFFB9CDD2),
    textMuted: Color(0xFF84A0A7),
    onAccent: Color(0xFF0C1418),
    accent: Color(0xFF3FC8E4),
    work: Color(0xFF3FC8E4),
    verification: Color(0xFF7ED6A2),
    attention: Color(0xFFF7C548),
    decision: Color(0xFFF08A5D),
    working: Color(0xFF7ED6A2),
    idle: Color(0xFF84A0A7),
    lost: Color(0xFF557078),
    done: Color(0xFF7ED6A2),
    waiting: Color(0xFFE86F8E),
    areas: [
      Color(0xFF3FC8E4),
      Color(0xFFF08A5D),
      Color(0xFF7ED6A2),
      Color(0xFFE86F8E),
      Color(0xFFB79CF2),
      Color(0xFFF2D17C),
      Color(0xFF6FA8F0),
      Color(0xFF9FB8A8),
    ],
  );

  final Brightness brightness;
  final Color bg;
  final Color panel;
  final Color raised;
  final Color canvas;
  final Color line;
  final Color edge;
  final Color focus;
  final Color text;
  final Color text2;
  final Color textMuted;
  final Color onAccent;
  final Color accent;
  final Color work;
  final Color verification;
  final Color attention;
  final Color decision;
  final Color working;
  final Color idle;
  final Color lost;
  final Color done;
  final Color waiting;
  final List<Color> areas;

  Color areaColor(int index) => areas[index % areas.length];
}

class PlumageTheme extends InheritedWidget {
  const PlumageTheme({super.key, required this.colors, required super.child});

  final PlumageColors colors;

  static PlumageColors of(BuildContext context) {
    final theme = context.dependOnInheritedWidgetOfExactType<PlumageTheme>();
    return theme?.colors ?? PlumageColors.night;
  }

  @override
  bool updateShouldNotify(PlumageTheme oldWidget) => colors != oldWidget.colors;
}
