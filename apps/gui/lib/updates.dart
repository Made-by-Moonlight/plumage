import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

typedef UpdatesState = ({UpdatesDto? updates, String? failure});

abstract interface class UpdatesDesk {
  Future<UpdatesState> updates();

  Future<String?> turn({required bool isOn});

  Future<String?> restart();
}

class RestartLine extends StatefulWidget {
  const RestartLine({super.key, required this.words, required this.desk});

  final String words;
  final UpdatesDesk desk;

  @override
  State<RestartLine> createState() => _RestartLineState();
}

class _RestartLineState extends State<RestartLine> {
  bool isRestarting = false;
  String? failure;

  Future<void> restart() async {
    setState(() {
      isRestarting = true;
      failure = null;
    });
    final refused = await widget.desk.restart();
    if (!mounted) {
      return;
    }
    setState(() {
      isRestarting = false;
      failure = refused;
    });
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final refused = failure;
    return Container(
      key: const Key('restart-line'),
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Expanded(
            child: Text(
              refused == null ? widget.words : '${widget.words} $refused',
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: refused == null ? colors.textMuted : colors.attention,
                fontSize: 12,
              ),
            ),
          ),
          TextButton(
            key: const Key('restart-app'),
            onPressed: isRestarting ? null : () => unawaited(restart()),
            child: Text(isRestarting ? 'Restarting…' : 'Restart'),
          ),
        ],
      ),
    );
  }
}

class UpdatesPart extends StatefulWidget {
  const UpdatesPart({super.key, required this.desk});

  final UpdatesDesk desk;

  @override
  State<UpdatesPart> createState() => _UpdatesPartState();
}

class _UpdatesPartState extends State<UpdatesPart> {
  UpdatesDto? shown;
  String? failure;

  @override
  void initState() {
    super.initState();
    unawaited(load());
  }

  Future<void> load() async {
    final state = await widget.desk.updates();
    if (!mounted) {
      return;
    }
    setState(() {
      shown = state.updates ?? shown;
      failure = state.failure;
    });
  }

  Future<void> turn(bool isOn) async {
    final refused = await widget.desk.turn(isOn: isOn);
    if (!mounted) {
      return;
    }
    if (refused != null) {
      setState(() => failure = refused);
      return;
    }
    await load();
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final updates = shown;
    final last = updates?.last;
    return SingleChildScrollView(
      padding: const EdgeInsets.symmetric(horizontal: 28, vertical: 24),
      child: Align(
        alignment: Alignment.topLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 720),
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 16),
            decoration: BoxDecoration(
              color: colors.panel,
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: colors.line),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Semantics(
                  header: true,
                  child: Text(
                    'Updates',
                    style: TextStyle(
                      color: colors.textMuted,
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                const SizedBox(height: 6),
                Text(
                  'When a new release is out, Plumage waits until no session '
                  'or check runs, backs up its board, installs the release and '
                  'starts again. If the new version does not come up, the old '
                  'one comes back with that backup. This window stays open and '
                  'offers to restart.',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
                const SizedBox(height: 12),
                if (updates == null && failure == null)
                  Text(
                    'Loading…',
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  )
                else if (updates != null)
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Install updates by itself',
                          style: TextStyle(color: colors.text, fontSize: 14),
                        ),
                      ),
                      Switch(
                        key: const Key('updates-switch'),
                        value: updates.isOn,
                        onChanged: (isOn) => unawaited(turn(isOn)),
                      ),
                    ],
                  ),
                if (last != null) ...[
                  const SizedBox(height: 8),
                  Text(
                    last,
                    key: const Key('last-update'),
                    style: TextStyle(color: colors.text2, fontSize: 12),
                  ),
                ],
                if (failure != null) ...[
                  const SizedBox(height: 8),
                  Text(
                    failure!,
                    key: const Key('updates-failure'),
                    style: TextStyle(color: colors.attention, fontSize: 13),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}
