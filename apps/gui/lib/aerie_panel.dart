import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

typedef SetAerieAllowed = Future<ProjectFailure?> Function(
  String project,
  String kind,
  bool allowed,
);

class AerieLine extends StatefulWidget {
  const AerieLine({
    super.key,
    required this.project,
    required this.aerie,
    required this.onSet,
  });

  final ProjectFeaturesDto project;
  final AerieDto aerie;
  final void Function(String kind, bool allowed) onSet;

  @override
  State<AerieLine> createState() => _AerieLineState();
}

class _AerieLineState extends State<AerieLine> {
  bool showsActs = false;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final aerie = widget.aerie;
    final name = widget.project.title ?? '';
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 0, 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 14,
            children: [
              Text(
                'Aerie by itself',
                style: TextStyle(color: colors.textMuted, fontSize: 13.5),
              ),
              for (final switchDto in aerie.switches)
                Semantics(
                  toggled: switchDto.allowed,
                  label:
                      '${switchDto.title} for $name: '
                      '${switchDto.allowed ? 'on' : 'turned off'}',
                  excludeSemantics: true,
                  onTap: () => widget.onSet(switchDto.kind, !switchDto.allowed),
                  child: FilterChip(
                    label: Text(switchDto.title),
                    selected: switchDto.allowed,
                    onSelected: (allowed) =>
                        widget.onSet(switchDto.kind, allowed),
                  ),
                ),
              TextButton(
                onPressed: () => setState(() => showsActs = !showsActs),
                child: Text(
                  showsActs
                      ? 'Hide what it did'
                      : 'What it did (${aerie.rows.length})',
                ),
              ),
            ],
          ),
          if (showsActs)
            if (aerie.rows.isEmpty)
              Text(
                'Aerie has done nothing by itself yet.',
                style: TextStyle(color: colors.textMuted, fontSize: 13.5),
              )
            else
              for (final row in aerie.rows)
                Padding(
                  padding: const EdgeInsets.only(bottom: 4),
                  child: Text(
                    '${row.when} ago · ${row.title} · woken by: '
                    '${row.wokenBy} · did: ${row.did} · why: ${row.why}',
                    style: TextStyle(color: colors.text2, fontSize: 13.5),
                  ),
                ),
        ],
      ),
    );
  }
}
