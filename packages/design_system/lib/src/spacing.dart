import 'package:flutter/widgets.dart';

abstract final class AtlasSpacing {
  static const graphPadding = EdgeInsets.fromLTRB(24, 20, 24, 22);
  static const inspectorPadding = EdgeInsets.symmetric(
    horizontal: 24,
    vertical: 28,
  );
  static const graphMinWidth = 560.0;
  static const inspectorWidth = 320.0;
  static const splitWidth = graphMinWidth + inspectorWidth;
  static const headerGap = 16.0;
  static const graphGap = 8.0;
  static const inspectorGap = 24.0;
  static const sectionGap = 12.0;
  static const radius = 12.0;
  static const segmentRadius = 9.0;
  static const cardRadius = 14.0;
}
