import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'item_sheet.dart';

class WithdrawnSection extends StatefulWidget {
  const WithdrawnSection({
    super.key,
    required this.cards,
    required this.desk,
    this.isPaused = false,
  });

  final List<CardDto> cards;
  final BoardDesk desk;
  final bool isPaused;

  @override
  State<WithdrawnSection> createState() => _WithdrawnSectionState();
}

class _WithdrawnSectionState extends State<WithdrawnSection> {
  bool isOpen = false;
  String? removing;
  String? refusal;

  Future<void> remove(CardDto card) async {
    setState(() {
      removing = card.name;
      refusal = null;
    });
    final refused = await widget.desk.delete([card.name]);
    if (!mounted) {
      return;
    }
    setState(() {
      removing = null;
      refusal = refused?.reason;
    });
  }

  @override
  Widget build(BuildContext context) {
    if (widget.cards.isEmpty) {
      return const SizedBox.shrink();
    }
    final colors = PlumageTheme.of(context);
    return Container(
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.line)),
      ),
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton(
              onPressed: () => setState(() => isOpen = !isOpen),
              child: Text(
                'Withdrawn (${widget.cards.length})',
                style: TextStyle(color: colors.textMuted),
              ),
            ),
          ),
          if (isOpen) ...[
            if (refusal case final reason?)
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Text(reason, style: TextStyle(color: colors.attention)),
              ),
            ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 220),
              child: ListView(
                shrinkWrap: true,
                children: [
                  for (final card in widget.cards)
                    ListTile(
                      dense: true,
                      title: Text(
                        card.title,
                        style: TextStyle(color: colors.text),
                      ),
                      subtitle: Text(
                        card.when,
                        style: TextStyle(color: colors.textMuted),
                      ),
                      onTap: () => unawaited(
                        showItem(
                          context,
                          widget.desk,
                          card.name,
                          isPaused: widget.isPaused,
                        ),
                      ),
                      trailing: card.canDelete
                          ? OutlinedButton(
                              onPressed: removing == null
                                  ? () => unawaited(remove(card))
                                  : null,
                              child: const Text('Remove'),
                            )
                          : null,
                    ),
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }
}
