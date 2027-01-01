import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'chat_messages.dart';
import 'piece_pages.dart' show linkStyle;
import 'project_screen.dart' show projectFailureMessage;
import 'work_screen.dart';

typedef FeatureOpened = ({FeaturePageDto? page, FeaturePageFailure? failure});

typedef SayInThread = Future<ProjectFailure?> Function(
  String project,
  String work,
  String text,
);

String featureFailureMessage(FeaturePageProblem problem) => switch (problem) {
  FeaturePageProblem.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  FeaturePageProblem.serverUnreachable => 'Cannot reach the server.',
  FeaturePageProblem.boardUnavailable =>
    'The server is up but cannot reach its board database.',
  FeaturePageProblem.serverMisbehaved =>
    'The server answered in a way this app does not understand.',
  FeaturePageProblem.noSuchFeature => 'There is no feature of that name.',
};

const double talkWidth = 500;
const double _pagePadding = 32;
const double _sectionGap = 26;
const double _originWidth = 190;

String nowWords(FeaturePageDto page) {
  if (page.pin.kind == PinKindDto.needsYou) {
    return 'waiting for you';
  }
  final ended = page.ended;
  if (ended != null) {
    return ended;
  }
  final last = page.stretches.lastOrNull;
  return last == null ? 'not started yet' : doingWords(last.kind);
}

Color nowColor(PlumageColors colors, FeaturePageDto page) {
  if (page.pin.kind == PinKindDto.needsYou) {
    return colors.attention;
  }
  if (page.ended != null) {
    return colors.done;
  }
  final last = page.stretches.lastOrNull;
  return last == null ? colors.textMuted : stepColor(colors, last.kind);
}

bool awaitsAerie(FeaturePageDto page) =>
    page.talk.lastOrNull?.speaker == SpeakerDto.person;

class FeaturePageScreen extends StatefulWidget {
  const FeaturePageScreen({
    super.key,
    required this.open,
    required this.onClose,
    this.onPieces,
    this.onSay,
    this.onOpenThread,
    this.refresh,
  });

  final Future<FeatureOpened> Function() open;
  final VoidCallback onClose;
  final VoidCallback? onPieces;
  final SayInThread? onSay;
  final ValueChanged<ThreadDto>? onOpenThread;
  final Duration? refresh;

  @override
  State<FeaturePageScreen> createState() => _FeaturePageScreenState();
}

class _FeaturePageScreenState extends State<FeaturePageScreen> {
  final TextEditingController typed = TextEditingController();
  FeaturePageDto? page;
  FeaturePageFailure? failure;
  String? refused;
  bool isSending = false;
  Timer? ticker;

  @override
  void initState() {
    super.initState();
    unawaited(load());
    final every = widget.refresh;
    if (every != null) {
      ticker = Timer.periodic(every, (_) => unawaited(load()));
    }
  }

  @override
  void dispose() {
    ticker?.cancel();
    typed.dispose();
    super.dispose();
  }

  Future<void> load() async {
    final opened = await widget.open();
    if (!mounted) {
      return;
    }
    setState(() {
      final loaded = opened.page;
      if (loaded != null) {
        page = loaded;
      }
      failure = opened.failure;
    });
  }

  Future<void> send() async {
    final thread = page?.thread;
    final say = widget.onSay;
    final text = typed.text.trim();
    if (thread == null || say == null || text.isEmpty || isSending) {
      return;
    }
    setState(() {
      isSending = true;
      refused = null;
    });
    final failed = await say(thread.project, thread.work, text);
    if (!mounted) {
      return;
    }
    setState(() {
      isSending = false;
      if (failed == null) {
        typed.clear();
      } else {
        refused = projectFailureMessage(failed);
      }
    });
    if (failed == null) {
      await load();
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shown = page;
    final problem = failure;
    if (shown == null) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(28, 22, 28, 0),
            child: Breadcrumb(project: null, onClose: widget.onClose),
          ),
          Expanded(
            child: Center(
              child: Text(
                problem == null
                    ? 'Loading the feature'
                    : featureFailureMessage(problem.problem),
                style: TextStyle(color: colors.textMuted),
              ),
            ),
          ),
        ],
      );
    }
    final talk = FeatureTalkPane(
      page: shown,
      typed: typed,
      isSending: isSending,
      refused: refused,
      onSend: widget.onSay == null ? null : () => unawaited(send()),
      onOpenThread: widget.onOpenThread,
    );
    final body = FeatureBody(
      page: shown,
      onClose: widget.onClose,
      onPieces: widget.onPieces,
    );
    return LayoutBuilder(
      builder: (context, box) {
        if (box.maxWidth >= 900) {
          return Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(child: body),
              SizedBox(width: talkWidth, child: talk),
            ],
          );
        }
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(child: body),
            SizedBox(height: box.maxHeight / 2, child: talk),
          ],
        );
      },
    );
  }
}

class FeatureBody extends StatelessWidget {
  const FeatureBody({
    super.key,
    required this.page,
    required this.onClose,
    this.onPieces,
  });

  final FeaturePageDto page;
  final VoidCallback onClose;
  final VoidCallback? onPieces;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final what = page.what;
    final why = page.why;
    return ListView(
      padding: const EdgeInsets.fromLTRB(_pagePadding, 20, _pagePadding, 40),
      children: [
        Breadcrumb(
          project: page.project ?? otherWork,
          onClose: onClose,
          trailing: switch (onPieces) {
            final VoidCallback open => TextButton(
              key: const Key('see-pieces'),
              onPressed: open,
              style: linkStyle(context, colors),
              child: const Text('See its pieces'),
            ),
            null => null,
          },
        ),
        const SizedBox(height: _sectionGap - 8),
        ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 720),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Semantics(
                header: true,
                child: Text(
                  page.title,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 28,
                    fontWeight: FontWeight.w600,
                    height: 1.2,
                  ),
                ),
              ),
              if (what != null) ...[
                const SizedBox(height: 8),
                Text(
                  what,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 17,
                    height: 1.45,
                  ),
                ),
              ],
              if (why != null) ...[
                const SizedBox(height: 10),
                Text(
                  why,
                  style: TextStyle(
                    color: colors.text2,
                    fontSize: 14,
                    height: 1.45,
                  ),
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: _sectionGap),
        FeatureTimeline(page: page),
        const SizedBox(height: _sectionGap),
        if (page.hasSpec)
          PageSection(
            title: 'The spec',
            rows: [
              for (final line in page.lines)
                PageRow(
                  text: line.now,
                  side: line.origin,
                  sideColor: line.fresh ? colors.done : colors.textMuted,
                ),
            ],
          )
        else
          PageSection(
            key: const Key('judged-on'),
            title: 'What it is judged on',
            side: page.judgedWhy,
            rows: [for (final point in page.judged) PageRow(text: point)],
          ),
        const SizedBox(height: _sectionGap),
        PageSection(
          title: 'What happened',
          rows: [
            for (final row in page.happened)
              PageRow(text: row.title, side: row.when),
          ],
        ),
      ],
    );
  }
}

class Breadcrumb extends StatelessWidget {
  const Breadcrumb({
    super.key,
    required this.project,
    required this.onClose,
    this.trail = const [],
    this.trailing,
  });

  final String? project;
  final VoidCallback onClose;
  final List<({String label, VoidCallback? onTap})> trail;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final where = project;
    final muted = TextStyle(color: colors.textMuted, fontSize: 13.5);
    final link = TextStyle(
      color: colors.accent,
      fontSize: 13.5,
      decoration: TextDecoration.underline,
      decorationColor: colors.accent,
    );
    Widget crumbLink(String label, VoidCallback onTap) => Semantics(
      button: true,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        onTap: onTap,
        focusColor: colors.accent.withValues(alpha: 0.25),
        child: Container(
          constraints: const BoxConstraints(minHeight: 44),
          alignment: Alignment.center,
          child: Text(label, style: link),
        ),
      ),
    );
    return Row(
      children: [
        crumbLink('All work', onClose),
        if (where != null) ...[
          const SizedBox(width: 8),
          Text('/', style: muted),
          const SizedBox(width: 8),
          Text(where, style: muted),
        ],
        for (final crumb in trail) ...[
          const SizedBox(width: 8),
          Text('/', style: muted),
          const SizedBox(width: 8),
          if (crumb.onTap case final VoidCallback onTap)
            crumbLink(crumb.label, onTap)
          else
            Text(crumb.label, style: muted),
        ],
        if (trailing case final Widget end) ...[const Spacer(), end],
      ],
    );
  }
}

class FeatureTimeline extends StatelessWidget {
  const FeatureTimeline({super.key, required this.page});

  final FeaturePageDto page;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final now = nowWords(page);
    return Semantics(
      label: 'Timeline, from ${page.began}: $now',
      excludeSemantics: true,
      child: SizedBox(
        height: 40,
        child: Stack(
          children: [
            Positioned.fill(
              child: CustomPaint(
                painter: FeatureStepsPainter(
                  stretches: page.stretches,
                  colors: [
                    for (final kind in StepKindDto.values)
                      stepColor(colors, kind),
                  ],
                ),
              ),
            ),
            Positioned(
              left: 0,
              top: 22,
              child: Text(
                page.began,
                style: TextStyle(color: colors.textMuted, fontSize: 12.5),
              ),
            ),
            Positioned(
              right: 0,
              top: 22,
              child: Text(
                now,
                key: const Key('feature-now'),
                style: TextStyle(color: nowColor(colors, page), fontSize: 12.5),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class FeatureStepsPainter extends CustomPainter {
  const FeatureStepsPainter({required this.stretches, required this.colors});

  final List<StretchDto> stretches;
  final List<Color> colors;

  @override
  void paint(Canvas canvas, Size size) {
    for (final stretch in stretches) {
      final waits = stretch.kind == StepKindDto.waiting;
      final left = stretch.from / wholeWeek * size.width;
      final width = ((stretch.to - stretch.from) / wholeWeek * size.width)
          .clamp(3.0, size.width);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(left, waits ? 5 : 0, width, waits ? 2 : 12),
          const Radius.circular(2),
        ),
        Paint()..color = colors[stretch.kind.index],
      );
    }
  }

  @override
  bool shouldRepaint(FeatureStepsPainter old) =>
      old.stretches != stretches || old.colors != colors;
}

class PageSection extends StatelessWidget {
  const PageSection({
    super.key,
    required this.title,
    required this.rows,
    this.side,
  });

  final String title;
  final String? side;
  final List<Widget> rows;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final aside = side;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.only(bottom: 8),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Semantics(
                header: true,
                child: Text(
                  title,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 18,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              const SizedBox(width: 16),
              const Spacer(),
              if (aside != null)
                Text(
                  aside,
                  style: TextStyle(color: colors.textMuted, fontSize: 13),
                ),
            ],
          ),
        ),
        ...rows,
      ],
    );
  }
}

class PageRow extends StatelessWidget {
  const PageRow({super.key, required this.text, this.side, this.sideColor});

  final String text;
  final String? side;
  final Color? sideColor;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final aside = side;
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 11),
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: colors.line)),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(
            child: Text(
              text,
              style: TextStyle(color: colors.text, fontSize: 15, height: 1.45),
            ),
          ),
          const SizedBox(width: 24),
          SizedBox(
            width: _originWidth,
            child: aside == null
                ? null
                : Text(
                    aside,
                    style: TextStyle(
                      color: sideColor ?? colors.textMuted,
                      fontSize: 13,
                      height: 1.5,
                    ),
                  ),
          ),
        ],
      ),
    );
  }
}

class FeatureTalkPane extends StatelessWidget {
  const FeatureTalkPane({
    super.key,
    required this.page,
    required this.typed,
    required this.isSending,
    required this.refused,
    required this.onSend,
    required this.onOpenThread,
  });

  final FeaturePageDto page;
  final TextEditingController typed;
  final bool isSending;
  final String? refused;
  final VoidCallback? onSend;
  final ValueChanged<ThreadDto>? onOpenThread;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final thread = page.thread;
    final refusal = refused;
    final open = onOpenThread;
    final waiting = awaitsAerie(page) ? '$aerieName is writing an answer' : '';
    return Semantics(
      label: 'Conversation',
      container: true,
      child: Container(
        decoration: BoxDecoration(
          color: colors.canvas,
          border: Border(left: BorderSide(color: colors.line)),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AskedPin(pin: page.pin),
            Expanded(child: TalkLines(lines: page.talk)),
            Semantics(
              liveRegion: true,
              child: Container(
                constraints: BoxConstraints(
                  minHeight: refusal == null && waiting.isEmpty ? 0 : 22,
                ),
                padding: const EdgeInsets.symmetric(horizontal: 22),
                child: refusal == null && waiting.isEmpty
                    ? null
                    : Text(
                        refusal ?? waiting,
                        key: const Key('talk-status'),
                        style: TextStyle(
                          color: refusal == null
                              ? colors.textMuted
                              : colors.attention,
                          fontSize: 13,
                        ),
                      ),
              ),
            ),
            if (thread == null)
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 8, 20, 16),
                child: Text(
                  'This work belongs to no project, so it has no thread to '
                  'talk in.',
                  style: TextStyle(color: colors.textMuted, fontSize: 13),
                ),
              )
            else ...[
              AskBox(
                typed: typed,
                hint: page.hint,
                isSending: isSending,
                onSend: onSend,
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 0, 20, 14),
                child: Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      'Also in the chat, as the thread ',
                      style: TextStyle(color: colors.textMuted, fontSize: 12.5),
                    ),
                    Semantics(
                      link: true,
                      label: 'Open the thread ${thread.title} in the chat',
                      excludeSemantics: true,
                      onTap: open == null ? null : () => open(thread),
                      child: InkWell(
                        key: const Key('open-thread'),
                        onTap: open == null ? null : () => open(thread),
                        focusColor: colors.accent.withValues(alpha: 0.25),
                        child: Text(
                          thread.title,
                          style: TextStyle(
                            color: colors.accent,
                            fontSize: 12.5,
                            decoration: TextDecoration.underline,
                            decorationColor: colors.accent,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class AskedPin extends StatelessWidget {
  const AskedPin({super.key, required this.pin});

  final PinDto pin;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final why = pin.why;
    final link = pin.link;
    final mark = switch (pin.kind) {
      PinKindDto.needsYou => colors.attention,
      PinKindDto.decided => colors.done,
      PinKindDto.calm => null,
    };
    final title = Semantics(
      header: true,
      child: Text(
        pin.title,
        style: TextStyle(
          color: colors.text,
          fontSize: 16.5,
          fontWeight: FontWeight.w600,
          height: 1.35,
        ),
      ),
    );
    final bottom = Border(bottom: BorderSide(color: colors.line));
    if (mark == null) {
      return Container(
        key: const Key('talk-pin'),
        padding: const EdgeInsets.all(20).copyWith(top: 16, bottom: 16),
        decoration: BoxDecoration(border: bottom),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            title,
            const SizedBox(height: 3),
            Text(
              pin.said,
              style: TextStyle(color: colors.textMuted, fontSize: 13),
            ),
          ],
        ),
      );
    }
    return Container(
      key: const Key('talk-pin'),
      padding: const EdgeInsets.fromLTRB(17, 16, 20, 16),
      decoration: BoxDecoration(
        color: mark.withValues(alpha: 0.1),
        border: Border(
          left: BorderSide(color: mark, width: 3),
          bottom: BorderSide(color: colors.line),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            pin.heading,
            style: TextStyle(
              color: mark,
              fontSize: 12.5,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 3),
          title,
          const SizedBox(height: 5),
          Text(
            pin.said,
            style: TextStyle(color: colors.text2, fontSize: 13, height: 1.45),
          ),
          if (why != null) ...[
            const SizedBox(height: 3),
            Text(
              why,
              key: const Key('talk-pin-why'),
              style: TextStyle(color: colors.text2, fontSize: 13, height: 1.45),
            ),
          ],
          if (link != null)
            Semantics(
              link: true,
              label: link.label,
              excludeSemantics: true,
              child: InkWell(
                key: const Key('talk-pin-link'),
                onTap: () =>
                    unawaited(Clipboard.setData(ClipboardData(text: link.url))),
                child: Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Tooltip(
                    message: '${link.url} (click to copy)',
                    child: Text(
                      link.label,
                      style: TextStyle(
                        color: colors.accent,
                        fontSize: 14,
                        fontWeight: FontWeight.w500,
                        decoration: TextDecoration.underline,
                        decorationColor: colors.accent,
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

Speaker speakerOf(SpeakerDto speaker) => switch (speaker) {
  SpeakerDto.person => Speaker.person,
  SpeakerDto.aerie => Speaker.aerie,
  SpeakerDto.plume => Speaker.plume,
};

class TalkLines extends StatelessWidget {
  const TalkLines({super.key, required this.lines});

  final List<TalkLineDto> lines;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, box) => SingleChildScrollView(
        key: const Key('talk-lines'),
        reverse: true,
        padding: const EdgeInsets.only(top: 14),
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: (box.maxHeight - 12).clamp(0, double.infinity),
          ),
          child: Align(
            alignment: Alignment.topCenter,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final line in lines)
                  TalkRow(
                    key: ValueKey('${line.clock} ${line.name}'),
                    line: line,
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class TalkRow extends StatelessWidget {
  const TalkRow({super.key, required this.line});

  final TalkLineDto line;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final day = line.day;
    final told = line.told;
    final said = TextStyle(color: colors.text, fontSize: 15, height: 1.3);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (day != null)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
            child: Row(
              children: [
                Expanded(child: Container(height: 1, color: colors.line)),
                const SizedBox(width: 12),
                Text(
                  day,
                  style: TextStyle(
                    color: colors.textMuted,
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(child: Container(height: 1, color: colors.line)),
              ],
            ),
          ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 6),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              ExcludeSemantics(
                child: Face(speaker: speakerOf(line.speaker), plume: line.name),
              ),
              const SizedBox(width: faceGap),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.baseline,
                      textBaseline: TextBaseline.alphabetic,
                      children: [
                        Text(
                          line.name,
                          style: TextStyle(
                            color: colors.text,
                            fontSize: 14.5,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          line.clock,
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 12,
                          ),
                        ),
                      ],
                    ),
                    if (told != null)
                      Container(
                        key: const Key('told-builder'),
                        margin: const EdgeInsets.only(top: 4, bottom: 8),
                        padding: const EdgeInsets.only(left: 12),
                        decoration: BoxDecoration(
                          border: Border(
                            left: BorderSide(color: colors.done, width: 2),
                          ),
                        ),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              'What I told the builder',
                              style: TextStyle(
                                color: colors.done,
                                fontSize: 12.5,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                            const SizedBox(height: 2),
                            Text(
                              told,
                              style: TextStyle(
                                color: colors.text,
                                fontSize: 14.5,
                                height: 1.5,
                              ),
                            ),
                          ],
                        ),
                      ),
                    for (final paragraph in line.paragraphs)
                      Padding(
                        padding: const EdgeInsets.only(bottom: 6),
                        child: Text(paragraph, style: said),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class AskBox extends StatelessWidget {
  const AskBox({
    super.key,
    required this.typed,
    required this.hint,
    required this.isSending,
    required this.onSend,
  });

  final TextEditingController typed;
  final String hint;
  final bool isSending;
  final VoidCallback? onSend;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final send = isSending ? null : onSend;
    return Container(
      margin: const EdgeInsets.fromLTRB(16, 2, 16, 8),
      padding: const EdgeInsets.fromLTRB(14, 10, 8, 8),
      decoration: BoxDecoration(
        color: colors.panel,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: colors.edge),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          CallbackShortcuts(
            bindings: {
              const SingleActivator(
                LogicalKeyboardKey.enter,
                control: true,
              ): () =>
                  send?.call(),
              const SingleActivator(LogicalKeyboardKey.enter, meta: true): () =>
                  send?.call(),
            },
            child: TextField(
              key: const Key('talk-message'),
              controller: typed,
              minLines: 2,
              maxLines: 6,
              style: TextStyle(color: colors.text, fontSize: 15, height: 1.45),
              decoration: InputDecoration.collapsed(
                hintText: hint,
                hintStyle: TextStyle(color: colors.textMuted, fontSize: 15),
              ),
            ),
          ),
          Align(
            alignment: Alignment.centerRight,
            child: TextButton(
              key: const Key('talk-send'),
              onPressed: send,
              style: TextButton.styleFrom(
                minimumSize: const Size(0, 36),
                padding: const EdgeInsets.symmetric(horizontal: 16),
                backgroundColor: colors.raised,
                foregroundColor: colors.text,
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(9),
                ),
                textStyle: Theme.of(context).textTheme.labelLarge
                    ?.copyWith(fontWeight: FontWeight.w600, fontSize: 14),
              ),
              child: const Text('Send'),
            ),
          ),
        ],
      ),
    );
  }
}
