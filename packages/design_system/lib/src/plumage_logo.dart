import 'package:flutter/widgets.dart';

class PlumageLogo extends StatelessWidget {
  const PlumageLogo({super.key, this.size = 30});

  final double size;

  @override
  Widget build(BuildContext context) => Image.asset(
    'assets/logo.png',
    package: 'design_system',
    width: size,
    height: size,
    filterQuality: FilterQuality.medium,
    semanticLabel: 'Plumage',
  );
}
