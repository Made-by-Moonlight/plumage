import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

typedef ChangeGates = Future<ProjectFailure?> Function(
  String project,
  GateOperation operation,
  String gate,
  int place,
);

String whoWords(GateWho who) => switch (who) {
  GateWho.plumage => 'by Plumage',
  GateWho.aPlume => 'by a plume',
  GateWho.you => 'you',
};

Color gateColor(PlumageColors colors, GateWho who) =>
    who == GateWho.you ? colors.attention : colors.text2;

String gatePlace(GateStopDto stop, int of) =>
    'At gate ${stop.place} of $of, ${stop.title}';

class GatesLine extends StatelessWidget {
  const GatesLine({
    super.key,
    required this.project,
    required this.isEditing,
    required this.onEdit,
  });

  final ProjectFeaturesDto project;
  final bool isEditing;
  final VoidCallback onEdit;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final name = project.title ?? '';
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 0, 10),
      child: Wrap(
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 14,
        children: [
          Text(
            'Merge gates',
            style: TextStyle(color: colors.textMuted, fontSize: 13.5),
          ),
          for (final (index, gate) in project.gates.indexed)
            Text.rich(
              TextSpan(
                children: [
                  TextSpan(
                    text: '${index + 1} ',
                    style: TextStyle(color: colors.textMuted),
                  ),
                  TextSpan(
                    text: gate.title,
                    style: TextStyle(color: gateColor(colors, gate.who)),
                  ),
                ],
              ),
              style: const TextStyle(fontSize: 13.5),
            ),
          Semantics(
            button: true,
            expanded: isEditing,
            label:
                '${isEditing ? 'Done changing' : 'Change'} merge gates for '
                '$name',
            excludeSemantics: true,
            onTap: onEdit,
            child: TextButton(
              onPressed: onEdit,
              style: TextButton.styleFrom(
                foregroundColor: colors.accent,
                minimumSize: const Size(0, 44),
                textStyle: Theme.of(context).textTheme.labelLarge
                    ?.copyWith(fontWeight: FontWeight.w500),
              ),
              child: Text(isEditing ? 'Done' : 'Change'),
            ),
          ),
        ],
      ),
    );
  }
}

class GatesEditor extends StatelessWidget {
  const GatesEditor({super.key, required this.project, required this.onChange});

  final ProjectFeaturesDto project;
  final void Function(GateOperation operation, String gate, int place) onChange;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    Widget action(String words, String label, VoidCallback onTap) => Semantics(
      button: true,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: TextButton(
        onPressed: onTap,
        style: TextButton.styleFrom(
          foregroundColor: colors.text2,
          minimumSize: const Size(0, 44),
          padding: const EdgeInsets.symmetric(horizontal: 8),
          textStyle: Theme.of(context).textTheme.labelLarge
              ?.copyWith(fontSize: 13, fontWeight: FontWeight.w500),
        ),
        child: Text(words),
      ),
    );
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 0, 8),
      child: Align(
        alignment: Alignment.centerLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 860),
          child: Container(
            padding: const EdgeInsets.fromLTRB(20, 8, 20, 16),
            decoration: BoxDecoration(
              color: colors.panel,
              borderRadius: BorderRadius.circular(14),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final (index, gate) in project.gates.indexed)
                  Container(
                    constraints: const BoxConstraints(minHeight: 52),
                    decoration: BoxDecoration(
                      border: Border(bottom: BorderSide(color: colors.line)),
                    ),
                    child: Row(
                      children: [
                        SizedBox(
                          width: 34,
                          child: Text(
                            '${index + 1}',
                            style: TextStyle(color: colors.textMuted),
                          ),
                        ),
                        Expanded(
                          child: Padding(
                            padding: const EdgeInsets.symmetric(vertical: 6),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  gate.title,
                                  style: TextStyle(
                                    color: colors.text,
                                    fontSize: 15,
                                    fontWeight: FontWeight.w500,
                                  ),
                                ),
                                Text(
                                  gate.detail,
                                  style: TextStyle(
                                    color: colors.textMuted,
                                    fontSize: 13,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                        const SizedBox(width: 14),
                        SizedBox(
                          width: 90,
                          child: Text(
                            whoWords(gate.who),
                            style: TextStyle(
                              color: gate.who == GateWho.you
                                  ? colors.attention
                                  : colors.textMuted,
                              fontSize: 13,
                            ),
                          ),
                        ),
                        SizedBox(
                          width: 280,
                          child: Wrap(
                            alignment: WrapAlignment.end,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              if (!gate.canRemove)
                                Text(
                                  'in every project',
                                  style: TextStyle(
                                    color: colors.textMuted,
                                    fontSize: 13,
                                  ),
                                ),
                              if (gate.canMoveEarlier)
                                action(
                                  'Earlier',
                                  'Move ${gate.title} earlier',
                                  () => onChange(
                                    GateOperation.move,
                                    gate.slug,
                                    index,
                                  ),
                                ),
                              if (gate.canMoveLater)
                                action(
                                  'Later',
                                  'Move ${gate.title} later',
                                  () => onChange(
                                    GateOperation.move,
                                    gate.slug,
                                    index + 2,
                                  ),
                                ),
                              if (gate.switch_ case final switched?)
                                action(
                                  switched.words,
                                  '${switched.words} at ${gate.title}',
                                  () => onChange(
                                    GateOperation.choose,
                                    switched.gate,
                                    0,
                                  ),
                                ),
                              if (gate.canRemove)
                                action(
                                  'Remove',
                                  'Remove ${gate.title}',
                                  () => onChange(
                                    GateOperation.remove,
                                    gate.slug,
                                    0,
                                  ),
                                ),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                if (project.addableGates.isNotEmpty)
                  Padding(
                    padding: const EdgeInsets.only(top: 14),
                    child: Wrap(
                      crossAxisAlignment: WrapCrossAlignment.center,
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        Text(
                          'Add a gate',
                          style: TextStyle(
                            color: colors.text,
                            fontSize: 14,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        for (final gate in project.addableGates)
                          OutlinedButton(
                            onPressed: () =>
                                onChange(GateOperation.add, gate.slug, 0),
                            style: OutlinedButton.styleFrom(
                              foregroundColor: colors.text,
                              minimumSize: const Size(0, 44),
                              side: BorderSide(color: colors.edge),
                              shape: RoundedRectangleBorder(
                                borderRadius: BorderRadius.circular(10),
                              ),
                            ),
                            child: Text(gate.title),
                          ),
                      ],
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class GateDots extends StatelessWidget {
  const GateDots({super.key, required this.stop, required this.of});

  final GateStopDto stop;
  final int of;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final here = stop.waitsForYou ? colors.attention : colors.decision;
    return Semantics(
      label: gatePlace(stop, of),
      excludeSemantics: true,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var place = 1; place <= of; place++)
            Container(
              width: 8,
              height: 8,
              margin: const EdgeInsets.only(right: 4),
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: place < stop.place
                    ? colors.done
                    : place == stop.place
                    ? here
                    : Colors.transparent,
                border: Border.all(
                  color: place < stop.place
                      ? colors.done
                      : place == stop.place
                      ? here
                      : colors.lost,
                  width: 1.5,
                ),
              ),
            ),
        ],
      ),
    );
  }
}
