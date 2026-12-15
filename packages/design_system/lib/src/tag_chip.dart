import 'package:flutter/widgets.dart';

import 'colors.dart';

class TagChip extends StatelessWidget {
  const TagChip({super.key, required this.tag});

  final String tag;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: colors.raised,
        borderRadius: BorderRadius.circular(999),
      ),
      child: Text(tag, style: TextStyle(color: colors.text2, fontSize: 12)),
    );
  }
}
