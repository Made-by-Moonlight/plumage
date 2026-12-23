import 'package:flutter/widgets.dart';

enum RailGlyph {
  atlas,
  board,
  questions,
  design,
  brain,
  plumes,
  settings,
  theme,
}

class RailIcon extends StatelessWidget {
  const RailIcon({super.key, required this.glyph, required this.color});

  final RailGlyph glyph;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return CustomPaint(
      size: const Size.square(22),
      painter: _RailPainter(glyph: glyph, color: color),
    );
  }
}

class _RailPainter extends CustomPainter {
  const _RailPainter({required this.glyph, required this.color});

  final RailGlyph glyph;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 24);
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.6
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.drawPath(switch (glyph) {
      RailGlyph.atlas => _atlas(),
      RailGlyph.board => _board(),
      RailGlyph.questions => _bubble(),
      RailGlyph.design => _bubble(),
      RailGlyph.brain => _brain(),
      RailGlyph.plumes => _plumes(),
      RailGlyph.settings => _settings(),
      RailGlyph.theme => _theme(),
    }, stroke);
    if (glyph == RailGlyph.theme) {
      canvas.drawPath(
        _themeHalf(),
        Paint()
          ..color = color
          ..style = PaintingStyle.fill,
      );
    }
  }

  Path _theme() =>
      Path()..addOval(Rect.fromCircle(center: const Offset(12, 12), radius: 8));

  Path _themeHalf() => Path()
    ..moveTo(12, 4)
    ..arcToPoint(
      const Offset(12, 20),
      radius: const Radius.circular(8),
      clockwise: false,
    )
    ..close();

  Path _atlas() => Path()
    ..addOval(Rect.fromCircle(center: const Offset(6, 7), radius: 2.5))
    ..addOval(Rect.fromCircle(center: const Offset(18, 6), radius: 2.5))
    ..addOval(Rect.fromCircle(center: const Offset(12, 17), radius: 3))
    ..moveTo(8.2, 8.3)
    ..relativeLineTo(2.4, 6.3)
    ..moveTo(16.2, 7.7)
    ..relativeLineTo(-2.8, 7)
    ..moveTo(8.5, 6.8)
    ..relativeLineTo(7, -0.6);

  Path _board() => Path()
    ..moveTo(5, 6)
    ..lineTo(19, 6)
    ..moveTo(5, 12)
    ..lineTo(19, 12)
    ..moveTo(5, 18)
    ..lineTo(14, 18)
    ..addOval(Rect.fromCircle(center: const Offset(18, 18), radius: 1.5));

  Path _settings() => Path()
    ..moveTo(5, 7)
    ..lineTo(19, 7)
    ..moveTo(5, 17)
    ..lineTo(19, 17)
    ..addOval(Rect.fromCircle(center: const Offset(9, 7), radius: 2))
    ..addOval(Rect.fromCircle(center: const Offset(15, 17), radius: 2));
  Path _brain() => Path()
    ..moveTo(5, 5.5)
    ..lineTo(11, 5.5)
    ..arcToPoint(const Offset(13, 7.5), radius: const Radius.circular(2))
    ..lineTo(13, 19)
    ..arcToPoint(
      const Offset(11.4, 17.4),
      radius: const Radius.circular(1.6),
      clockwise: false,
    )
    ..lineTo(5, 17.4)
    ..close()
    ..moveTo(19, 5.5)
    ..lineTo(13, 5.5)
    ..arcToPoint(
      const Offset(11, 7.5),
      radius: const Radius.circular(2),
      clockwise: false,
    )
    ..lineTo(11, 19)
    ..arcToPoint(const Offset(12.6, 17.4), radius: const Radius.circular(1.6))
    ..lineTo(19, 17.4)
    ..close();

  Path _plumes() => Path()
    ..moveTo(19, 4)
    ..quadraticBezierTo(10, 5, 6, 13)
    ..quadraticBezierTo(5, 16, 5, 20)
    ..quadraticBezierTo(9, 20, 12, 18)
    ..quadraticBezierTo(18, 14, 19, 4)
    ..moveTo(5, 20)
    ..lineTo(15, 10);

  Path _bubble() {
    const corner = Radius.circular(2.5);
    return Path()
      ..moveTo(4, 6.5)
      ..arcToPoint(const Offset(6.5, 4), radius: corner)
      ..lineTo(17.5, 4)
      ..arcToPoint(const Offset(20, 6.5), radius: corner)
      ..lineTo(20, 13.5)
      ..arcToPoint(const Offset(17.5, 16), radius: corner)
      ..lineTo(10, 16)
      ..lineTo(5.5, 20)
      ..lineTo(5.5, 16)
      ..arcToPoint(const Offset(4, 14.5), radius: const Radius.circular(1.5))
      ..close()
      ..moveTo(8.5, 9)
      ..lineTo(15.5, 9)
      ..moveTo(8.5, 12)
      ..lineTo(12.5, 12);
  }

  @override
  bool shouldRepaint(_RailPainter old) =>
      old.glyph != glyph || old.color != color;
}
