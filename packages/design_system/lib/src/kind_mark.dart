import 'package:flutter/widgets.dart';

import 'colors.dart';

enum MarkShape { filledSquare, openSquare }

class KindMark extends StatelessWidget {
  const KindMark({super.key, required this.shape, required this.label});

  final MarkShape shape;
  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final color = switch (shape) {
      MarkShape.filledSquare => colors.work,
      MarkShape.openSquare => colors.verification,
    };
    return Semantics(
      container: true,
      label: label,
      child: Container(
        width: 10,
        height: 10,
        decoration: BoxDecoration(
          color: switch (shape) {
            MarkShape.filledSquare => color,
            MarkShape.openSquare => null,
          },
          border: Border.all(color: color, width: 1.5),
          borderRadius: BorderRadius.circular(2),
        ),
      ),
    );
  }
}
