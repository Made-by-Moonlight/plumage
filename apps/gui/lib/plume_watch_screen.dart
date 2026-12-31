import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

abstract interface class PlumeWatchDesk {
  Future<List<WatchEntryDto>?> list();
  Future<WatchDto?> open(String plume);
  Future<String?> pause(String plume);
  Future<String?> resume(String plume);
}

String clockWords(int millis) {
  final at = DateTime.fromMillisecondsSinceEpoch(millis);
  final hour = at.hour.toString().padLeft(2, '0');
  final minute = at.minute.toString().padLeft(2, '0');
  return '$hour:$minute';
}

bool canPause(WatchPulseDto pulse) =>
    pulse == WatchPulseDto.live || pulse == WatchPulseDto.quiet;

class PlumeWatchScreen extends StatefulWidget {
  const PlumeWatchScreen({
    super.key,
    required this.desk,
    required this.plume,
    required this.onClose,
    required this.onOpenThread,
    this.refresh = const Duration(seconds: 2),
  });

  final PlumeWatchDesk desk;
  final String plume;
  final VoidCallback onClose;
  final ValueChanged<String?> onOpenThread;
  final Duration refresh;

  @override
  State<PlumeWatchScreen> createState() => _PlumeWatchScreenState();
}

class _PlumeWatchScreenState extends State<PlumeWatchScreen> {
  static const nearTheEnd = 24.0;

  final scroll = ScrollController();
  late String plume = widget.plume;
  List<WatchEntryDto> entries = const [];
  WatchDto? watched;
  bool failed = false;
  bool onlyTerminal = false;
  bool follows = true;
  String? refusal;
  Timer? timer;
  int looks = 0;

  @override
  void initState() {
    super.initState();
    unawaited(look());
    timer = Timer.periodic(widget.refresh, (_) => unawaited(look()));
  }

  @override
  void dispose() {
    timer?.cancel();
    scroll.dispose();
    super.dispose();
  }

  Future<void> look() async {
    final asked = plume;
    final number = ++looks;
    final listed = await widget.desk.list();
    final opened = await widget.desk.open(asked);
    if (!mounted || number != looks || asked != plume) {
      return;
    }
    setState(() {
      failed = opened == null;
      if (listed != null) {
        entries = listed;
      }
      if (opened != null) {
        watched = opened;
      }
    });
    if (follows) {
      goToEnd();
    }
  }

  void goToEnd([int tries = 0]) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !scroll.hasClients) {
        return;
      }
      final end = scroll.position.maxScrollExtent;
      if ((scroll.position.pixels - end).abs() > 0.5) {
        scroll.jumpTo(end);
        if (tries < 8) {
          goToEnd(tries + 1);
        }
      }
    });
  }

  Future<void> hold({required bool pausing}) async {
    final refused = await (pausing
        ? widget.desk.pause(plume)
        : widget.desk.resume(plume));
    if (!mounted) {
      return;
    }
    setState(() => refusal = refused);
    await look();
  }

  void choose(String chosen) {
    setState(() {
      plume = chosen;
      refusal = null;
      watched = null;
      follows = true;
    });
    unawaited(look());
  }

  bool onScroll(ScrollNotification note) {
    if (note.depth == 0 && note is! ScrollMetricsNotification) {
      final atEnd = note.metrics.extentAfter <= nearTheEnd;
      if (atEnd != follows) {
        setState(() => follows = atEnd);
      }
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = watched;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          key: const Key('watch-list'),
          width: 264,
          padding: const EdgeInsets.fromLTRB(10, 14, 10, 14),
          decoration: BoxDecoration(
            color: colors.panel,
            border: Border(right: BorderSide(color: colors.line)),
          ),
          child: ListView(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 8, 12, 6),
                child: Text(
                  'Working now',
                  style: TextStyle(
                    color: colors.textMuted,
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              for (final entry in entries)
                _EntryTile(
                  entry: entry,
                  isChosen: entry.plume == plume,
                  onTap: () => choose(entry.plume),
                ),
              if (entries.isEmpty)
                Padding(
                  padding: const EdgeInsets.fromLTRB(12, 8, 12, 8),
                  child: Text(
                    'No plume is working now.',
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  ),
                ),
            ],
          ),
        ),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _Header(
                title: shown?.title ?? plume,
                sub: shown?.sub ?? '',
                onlyTerminal: onlyTerminal,
                onChoose: (only) {
                  setState(() => onlyTerminal = only);
                  if (follows) {
                    goToEnd();
                  }
                },
                onClose: widget.onClose,
              ),
              Expanded(child: body(colors, shown)),
              _Foot(
                watched: shown,
                failed: failed,
                refusal: refusal,
                onHold: shown == null
                    ? null
                    : (pausing) => unawaited(hold(pausing: pausing)),
                onOpenThread: () => widget.onOpenThread(shown?.thread),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget body(PlumageColors colors, WatchDto? shown) {
    if (shown == null) {
      return Center(
        child: Text(
          failed ? 'This plume cannot be watched now.' : 'Looking in…',
          style: TextStyle(color: colors.textMuted),
        ),
      );
    }
    final lines = [
      for (final line in shown.lines)
        if (!onlyTerminal || line.kind == WatchKindDto.command) line,
    ];
    if (shown.pulse == WatchPulseDto.elsewhere) {
      return Padding(
        padding: const EdgeInsets.all(24),
        child: Text(
          shown.live,
          key: const Key('watch-elsewhere'),
          style: TextStyle(color: colors.text2, fontSize: 15, height: 1.55),
        ),
      );
    }
    return Stack(
      children: [
        NotificationListener<ScrollNotification>(
          onNotification: onScroll,
          child: ListView.separated(
            key: const Key('watch-lines'),
            controller: scroll,
            padding: const EdgeInsets.fromLTRB(24, 18, 24, 22),
            itemCount: lines.length,
            separatorBuilder: (_, _) => const SizedBox(height: 14),
            itemBuilder: (_, at) => WatchLineView(line: lines[at]),
          ),
        ),
        if (!follows)
          Positioned(
            right: 24,
            bottom: 12,
            child: FilledButton(
              key: const Key('watch-to-the-end'),
              onPressed: () {
                setState(() => follows = true);
                goToEnd();
              },
              child: const Text('Back to the end'),
            ),
          ),
      ],
    );
  }
}

class _EntryTile extends StatelessWidget {
  const _EntryTile({
    required this.entry,
    required this.isChosen,
    required this.onTap,
  });

  final WatchEntryDto entry;
  final bool isChosen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: isChosen,
      child: InkWell(
        key: Key('watch-entry-${entry.plume}'),
        borderRadius: BorderRadius.circular(9),
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
          decoration: BoxDecoration(
            color: isChosen ? colors.raised : null,
            borderRadius: BorderRadius.circular(9),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                entry.title,
                style: TextStyle(
                  color: colors.text,
                  fontSize: 15,
                  fontWeight: FontWeight.w600,
                  height: 1.35,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                entry.doing,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  color: entry.isQuiet ? colors.attention : colors.textMuted,
                  fontSize: 13,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Header extends StatelessWidget {
  const _Header({
    required this.title,
    required this.sub,
    required this.onlyTerminal,
    required this.onChoose,
    required this.onClose,
  });

  final String title;
  final String sub;
  final bool onlyTerminal;
  final void Function(bool) onChoose;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 14),
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          IconButton(
            key: const Key('watch-close'),
            tooltip: 'Back to Plumes',
            onPressed: onClose,
            icon: const Icon(Icons.arrow_back, size: 18),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 19,
                    fontWeight: FontWeight.w600,
                    height: 1.3,
                  ),
                ),
                if (sub.isNotEmpty)
                  Text(
                    sub,
                    style: TextStyle(
                      color: colors.textMuted,
                      fontSize: 13.5,
                      height: 1.4,
                    ),
                  ),
              ],
            ),
          ),
          ViewChoice(
            keyName: 'watch-everything',
            label: 'Everything',
            isOn: !onlyTerminal,
            onTap: () => onChoose(false),
          ),
          const SizedBox(width: 4),
          ViewChoice(
            keyName: 'watch-terminal',
            label: 'Only the terminal',
            isOn: onlyTerminal,
            onTap: () => onChoose(true),
          ),
        ],
      ),
    );
  }
}

class ViewChoice extends StatelessWidget {
  const ViewChoice({
    super.key,
    required this.keyName,
    required this.label,
    required this.isOn,
    required this.onTap,
  });

  final String keyName;
  final String label;
  final bool isOn;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: isOn,
      child: InkWell(
        key: Key(keyName),
        borderRadius: BorderRadius.circular(9),
        onTap: onTap,
        child: Container(
          constraints: const BoxConstraints(minHeight: 40),
          padding: const EdgeInsets.symmetric(horizontal: 14),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: isOn ? colors.raised : null,
            borderRadius: BorderRadius.circular(9),
          ),
          child: Text(
            label,
            style: TextStyle(
              color: colors.text,
              fontSize: 14,
              fontWeight: FontWeight.w500,
            ),
          ),
        ),
      ),
    );
  }
}

class WatchLineView extends StatelessWidget {
  const WatchLineView({super.key, required this.line});

  final WatchLineDto line;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SizedBox(
          width: 48,
          child: Padding(
            padding: const EdgeInsets.only(top: 3),
            child: Text(
              clockWords(line.at),
              style: TextStyle(color: colors.textMuted, fontSize: 12.5),
            ),
          ),
        ),
        const SizedBox(width: 14),
        Expanded(
          child: switch (line.kind) {
            WatchKindDto.thought => Text.rich(
              TextSpan(
                children: [
                  TextSpan(
                    text: 'thinking  ',
                    style: TextStyle(
                      color: colors.accent,
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                      fontStyle: FontStyle.normal,
                    ),
                  ),
                  TextSpan(text: line.text),
                ],
              ),
              style: TextStyle(
                color: colors.text2,
                fontSize: 15,
                height: 1.55,
                fontStyle: FontStyle.italic,
              ),
            ),
            WatchKindDto.said => Text(
              line.text,
              style: TextStyle(color: colors.text, fontSize: 15, height: 1.55),
            ),
            WatchKindDto.command => _Command(line: line),
          },
        ),
      ],
    );
  }
}

class _Command extends StatelessWidget {
  const _Command({required this.line});

  final WatchLineDto line;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final mono = TextStyle(
      color: colors.text,
      fontFamily: 'monospace',
      fontSize: 13,
      height: 1.6,
    );
    final resultColor = switch (line.outcome) {
      WatchOutcomeDto.failed => colors.areaColor(3),
      WatchOutcomeDto.running || WatchOutcomeDto.paused => colors.work,
      WatchOutcomeDto.waiting => colors.textMuted,
      WatchOutcomeDto.passed || null => colors.textMuted,
    };
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: colors.panel,
        borderRadius: BorderRadius.circular(10),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Text(
                  '\$ ${line.text}',
                  style: mono.copyWith(fontWeight: FontWeight.w600),
                ),
              ),
              const SizedBox(width: 16),
              Text(
                line.result,
                key: const Key('watch-result'),
                style: mono.copyWith(color: resultColor),
              ),
            ],
          ),
          if (line.output.isNotEmpty)
            Text(
              line.output,
              style: mono.copyWith(fontSize: 12.5, color: colors.text2),
            ),
        ],
      ),
    );
  }
}

class _Foot extends StatelessWidget {
  const _Foot({
    required this.watched,
    required this.failed,
    required this.refusal,
    required this.onHold,
    required this.onOpenThread,
  });

  final WatchDto? watched;
  final bool failed;
  final String? refusal;
  final void Function(bool pausing)? onHold;
  final VoidCallback onOpenThread;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = watched;
    final dot = switch (shown?.pulse) {
      WatchPulseDto.live => colors.done,
      WatchPulseDto.quiet => colors.attention,
      WatchPulseDto.paused => colors.edge,
      WatchPulseDto.over || WatchPulseDto.elsewhere || null => colors.edge,
    };
    return Container(
      constraints: const BoxConstraints(minHeight: 60),
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 8),
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Container(
            width: 9,
            height: 9,
            decoration: BoxDecoration(color: dot, shape: BoxShape.circle),
          ),
          const SizedBox(width: 9),
          Expanded(
            child: Text(
              refusal ??
                  (failed
                      ? 'Cannot look in just now.'
                      : (shown?.pulse == WatchPulseDto.elsewhere
                            ? ''
                            : shown?.live ?? '')),
              key: const Key('watch-live'),
              style: TextStyle(color: colors.text2, fontSize: 13.5),
            ),
          ),
          TextButton(
            key: const Key('watch-thread'),
            onPressed: onOpenThread,
            child: const Text('Talk about it in its thread'),
          ),
          if (shown != null && onHold != null && canPause(shown.pulse))
            _HoldButton(
              keyName: 'watch-pause',
              label: 'Pause',
              onTap: () => onHold?.call(true),
            ),
          if (shown?.pulse == WatchPulseDto.paused)
            _HoldButton(
              keyName: 'watch-resume',
              label: 'Resume',
              onTap: () => onHold?.call(false),
            ),
        ],
      ),
    );
  }
}

class _HoldButton extends StatelessWidget {
  const _HoldButton({
    required this.keyName,
    required this.label,
    required this.onTap,
  });

  final String keyName;
  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      child: InkWell(
        key: Key(keyName),
        borderRadius: BorderRadius.circular(9),
        onTap: onTap,
        child: Container(
          constraints: const BoxConstraints(minHeight: 40),
          padding: const EdgeInsets.symmetric(horizontal: 14),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: colors.raised,
            borderRadius: BorderRadius.circular(9),
          ),
          child: Text(
            label,
            style: TextStyle(
              color: colors.text,
              fontSize: 14,
              fontWeight: FontWeight.w500,
            ),
          ),
        ),
      ),
    );
  }
}
