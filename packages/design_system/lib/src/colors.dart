import 'package:flutter/widgets.dart';

@immutable
class PlumageColors {
  const PlumageColors({
    required this.bg,
    required this.panel,
    required this.raised,
    required this.line,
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
    required this.done,
    required this.waiting,
    required this.markLeft,
    required this.markRight,
    required this.markMiddle,
  });

  static const night = PlumageColors(
    bg: Color(0xFF13111E),
    panel: Color(0xFF1B1829),
    raised: Color(0xFF25213A),
    line: Color(0xFF2F2A45),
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
    done: Color(0xFF6FD6A6),
    waiting: Color(0xFFE08F6E),
    markLeft: Color(0xFF5CC8E0),
    markRight: Color(0xFFE5B06A),
    markMiddle: Color(0xFFA08CFF),
  );

  final Color bg;
  final Color panel;
  final Color raised;
  final Color line;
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
  final Color done;
  final Color waiting;
  final Color markLeft;
  final Color markRight;
  final Color markMiddle;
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
