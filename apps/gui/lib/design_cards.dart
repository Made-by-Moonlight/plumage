import 'dart:typed_data';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

const double designCardWidth = 240;
const double designCardPictureHeight = 150;

String designLabel(DesignPictureDto design) =>
    '${design.name} · version ${design.version}';

class DesignCard extends StatelessWidget {
  const DesignCard({super.key, required this.design, required this.cardKey});

  final ChatDesignDto design;
  final String cardKey;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = design.shown;
    final picture = shown.picture;
    return InkWell(
      key: Key(cardKey),
      borderRadius: BorderRadius.circular(8),
      onTap: () => showDialog<void>(
        context: context,
        builder: (context) => DesignViewer(design: design),
      ),
      child: Container(
        width: designCardWidth,
        decoration: BoxDecoration(
          color: colors.raised,
          borderRadius: BorderRadius.circular(8),
        ),
        clipBehavior: Clip.antiAlias,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SizedBox(
              height: designCardPictureHeight,
              width: designCardWidth,
              child: picture == null
                  ? MissingPicture(design: shown)
                  : Image.memory(
                      Uint8List.fromList(picture.bytes),
                      fit: BoxFit.cover,
                      alignment: Alignment.topCenter,
                      semanticLabel: designLabel(shown),
                      errorBuilder: (context, error, stack) =>
                          MissingPicture(design: shown),
                    ),
            ),
            Padding(
              padding: const EdgeInsets.all(8),
              child: Text(
                designLabel(shown),
                key: Key('$cardKey-label'),
                style: TextStyle(color: colors.text, fontSize: 13),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class MissingPicture extends StatelessWidget {
  const MissingPicture({super.key, required this.design});

  final DesignPictureDto design;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.all(10),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.center,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'No picture',
            style: TextStyle(
              color: colors.text,
              fontSize: 13,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 4),
          Text(
            design.missingReason ?? 'The picture could not be shown.',
            key: const Key('design-missing-reason'),
            maxLines: 5,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(color: colors.text, fontSize: 12),
          ),
        ],
      ),
    );
  }
}

class DesignViewer extends StatefulWidget {
  const DesignViewer({super.key, required this.design});

  final ChatDesignDto design;

  @override
  State<DesignViewer> createState() => _DesignViewerState();
}

class _DesignViewerState extends State<DesignViewer> {
  late DesignPictureDto showing = widget.design.shown;

  List<DesignPictureDto> get versions => [
    ...widget.design.earlier,
    widget.design.shown,
  ];

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final picture = showing.picture;
    return Dialog(
      key: const Key('design-viewer'),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    designLabel(showing),
                    key: const Key('design-viewer-title'),
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 16,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                IconButton(
                  key: const Key('design-viewer-close'),
                  tooltip: 'Close',
                  icon: const Icon(Icons.close),
                  onPressed: () => Navigator.of(context).pop(),
                ),
              ],
            ),
            if (versions.length > 1)
              Wrap(
                spacing: 8,
                children: [
                  for (final version in versions)
                    ChoiceChip(
                      key: Key('design-version-${version.version}'),
                      label: Text('Version ${version.version}'),
                      selected: version.version == showing.version,
                      onSelected: (_) => setState(() => showing = version),
                    ),
                ],
              ),
            const SizedBox(height: 12),
            Flexible(
              child: picture == null
                  ? Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        MissingPicture(design: showing),
                        SelectableText(
                          showing.link,
                          key: const Key('design-viewer-link'),
                          style: TextStyle(color: colors.text, fontSize: 12),
                        ),
                      ],
                    )
                  : SingleChildScrollView(
                      child: SingleChildScrollView(
                        scrollDirection: Axis.horizontal,
                        child: Image.memory(
                          Uint8List.fromList(picture.bytes),
                          key: const Key('design-viewer-picture'),
                          semanticLabel: designLabel(showing),
                          errorBuilder: (context, error, stack) =>
                              MissingPicture(design: showing),
                        ),
                      ),
                    ),
            ),
          ],
        ),
      ),
    );
  }
}
