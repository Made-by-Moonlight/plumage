import 'package:flutter/widgets.dart';

import 'colors.dart';

enum QuestionLook { awaitsPerson, awaitsPlume, settled }

class QuestionMark extends StatelessWidget {
  const QuestionMark({
    super.key,
    required this.label,
    this.look = QuestionLook.awaitsPerson,
  });

  final String label;
  final QuestionLook look;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      container: true,
      label: label,
      child: CustomPaint(
        size: const Size.square(14),
        painter: _DiamondPainter(
          color: switch (look) {
            QuestionLook.awaitsPerson => colors.attention,
            QuestionLook.awaitsPlume => colors.work,
            QuestionLook.settled => colors.done,
          },
          isDashed: look != QuestionLook.settled,
        ),
      ),
    );
  }
}

class _DiamondPainter extends CustomPainter {
  const _DiamondPainter({required this.color, required this.isDashed});

  final Color color;
  final bool isDashed;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 12);
    final diamond = Path()
      ..moveTo(6, 1)
      ..lineTo(11, 6)
      ..lineTo(6, 11)
      ..lineTo(1, 6)
      ..close();
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.4;
    if (!isDashed) {
      canvas.drawPath(diamond, stroke);
      return;
    }
    for (final side in diamond.computeMetrics()) {
      for (var at = 0.0; at < side.length; at += 4) {
        canvas.drawPath(side.extractPath(at, at + 2), stroke);
      }
    }
  }

  @override
  bool shouldRepaint(_DiamondPainter old) =>
      old.color != color || old.isDashed != isDashed;
}

class DecisionMark extends StatelessWidget {
  const DecisionMark({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      container: true,
      label: label,
      child: CustomPaint(
        size: const Size.square(14),
        painter: _FilledDiamondPainter(color: colors.decision),
      ),
    );
  }
}

class _FilledDiamondPainter extends CustomPainter {
  const _FilledDiamondPainter({required this.color});

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 12);
    final diamond = Path()
      ..moveTo(6, 1)
      ..lineTo(11, 6)
      ..lineTo(6, 11)
      ..lineTo(1, 6)
      ..close();
    canvas.drawPath(diamond, Paint()..color = color);
  }

  @override
  bool shouldRepaint(_FilledDiamondPainter old) => old.color != color;
}

class ProposalMark extends StatelessWidget {
  const ProposalMark({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      container: true,
      label: label,
      child: CustomPaint(
        size: const Size.square(14),
        painter: _DiamondPainter(color: colors.decision, isDashed: true),
      ),
    );
  }
}
