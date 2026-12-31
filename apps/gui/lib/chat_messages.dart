import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'design_cards.dart';
import 'markdown_text.dart';
import 'project_screen.dart';

const String aerieName = 'Aerie';
const String youName = 'You';
const double faceSize = 36;
const double faceRadius = 9;
const double faceGap = 12;

enum Speaker { person, aerie, plume }

String speakerName(Speaker speaker, String plume) => switch (speaker) {
  Speaker.person => youName,
  Speaker.aerie => aerieName,
  Speaker.plume => plume,
};

Speaker speakerOfMessage(ChatMessageDto message) =>
    message.isMe ? Speaker.person : Speaker.aerie;

class Face extends StatelessWidget {
  const Face({super.key, required this.speaker, required this.plume});

  final Speaker speaker;
  final String plume;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final shape = BorderRadius.circular(faceRadius);
    return switch (speaker) {
      Speaker.person => const SizedBox(width: faceSize, height: faceSize),
      Speaker.aerie => Container(
        key: const Key('face-aerie'),
        width: faceSize,
        height: faceSize,
        decoration: BoxDecoration(color: colors.accent, borderRadius: shape),
        child: CustomPaint(painter: NestPainter(colors.onAccent)),
      ),
      Speaker.plume => Container(
        key: Key('face-plume-$plume'),
        width: faceSize,
        height: faceSize,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: colors.areas.first,
          borderRadius: shape,
        ),
        child: Text(
          plume.isEmpty ? '' : plume.substring(0, 1).toUpperCase(),
          style: TextStyle(
            color: colors.onAccent,
            fontSize: 15,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    };
  }
}

class NestPainter extends CustomPainter {
  const NestPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final unit = size.width / 36;
    final line = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2 * unit
      ..strokeCap = StrokeCap.round;
    final fill = Paint()..color = color;
    final nest = Path()
      ..moveTo(7 * unit, 21 * unit)
      ..quadraticBezierTo(18 * unit, 33 * unit, 29 * unit, 21 * unit);
    canvas.drawPath(nest, line);
    canvas.drawCircle(Offset(18 * unit, 16 * unit), 5 * unit, fill);
    final beak = Path()
      ..moveTo(22 * unit, 14.5 * unit)
      ..lineTo(27 * unit, 16 * unit)
      ..lineTo(22 * unit, 18 * unit)
      ..close();
    canvas.drawPath(beak, fill);
  }

  @override
  bool shouldRepaint(NestPainter old) => old.color != color;
}

class NewLine extends StatelessWidget {
  const NewLine({super.key});

  @override
  Widget build(BuildContext context) =>
      DayLine(day: 'New', tint: PlumageTheme.of(context).attention);
}

class DayLine extends StatelessWidget {
  const DayLine({super.key, required this.day, this.tint});

  final String day;
  final Color? tint;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 10),
      child: Row(
        children: [
          Expanded(child: Divider(height: 1, color: tint ?? colors.line)),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14),
            child: Text(
              day,
              style: TextStyle(
                color: tint ?? colors.textMuted,
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          Expanded(child: Divider(height: 1, color: tint ?? colors.line)),
        ],
      ),
    );
  }
}

class WatchLinks {
  const WatchLinks({required this.working, required this.onWatch});

  final Set<String> working;
  final void Function(String plume) onWatch;

  VoidCallback? linkFor(String plume) =>
      working.contains(plume) ? () => onWatch(plume) : null;
}

class WatchItLink extends StatelessWidget {
  const WatchItLink({super.key, required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      focusColor: colors.focus.withValues(alpha: 0.25),
      onTap: onTap,
      child: Text(
        'Watch it work',
        style: TextStyle(
          color: colors.accent,
          fontSize: 13,
          decoration: TextDecoration.underline,
          decorationColor: colors.accent,
        ),
      ),
    );
  }
}

class MessageRow extends StatelessWidget {
  const MessageRow({
    super.key,
    required this.speaker,
    required this.plume,
    required this.clock,
    required this.children,
    this.mark,
    this.note = '',
    this.noteKey,
    this.title,
    this.titleKey,
    this.trailing,
    this.bodyKey,
    this.link,
  });

  final Speaker speaker;
  final String plume;
  final String clock;
  final List<Widget> children;
  final Color? mark;
  final String note;
  final Key? noteKey;
  final String? title;
  final Key? titleKey;
  final Widget? trailing;
  final Key? bodyKey;
  final Widget? link;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final muted = TextStyle(color: colors.textMuted, fontSize: 12);
    return Container(
      key: bodyKey,
      padding: const EdgeInsets.fromLTRB(17, 7, 20, 7),
      decoration: BoxDecoration(
        color: mark?.withValues(alpha: 0.1),
        border: Border(
          left: BorderSide(color: mark ?? Colors.transparent, width: 3),
        ),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Face(speaker: speaker, plume: plume),
          const SizedBox(width: faceGap),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Wrap(
                        crossAxisAlignment: WrapCrossAlignment.center,
                        spacing: 8,
                        children: [
                          Text(
                            speakerName(speaker, plume),
                            style: TextStyle(
                              color: colors.text,
                              fontSize: 15,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          Text(clock, style: muted),
                          if (title case final shown?)
                            Text(
                              shown,
                              key: titleKey,
                              style: TextStyle(
                                color: colors.textMuted,
                                fontSize: 12,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          if (note.isNotEmpty)
                            Text(
                              note,
                              key: noteKey,
                              style: TextStyle(
                                color: colors.attention,
                                fontSize: 12,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ?link,
                        ],
                      ),
                    ),
                    ?trailing,
                  ],
                ),
                ...children,
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class MessageBody extends StatelessWidget {
  const MessageBody({
    super.key,
    required this.message,
    required this.pictureKey,
  });

  final ChatMessageDto message;
  final String pictureKey;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (message.images.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (var i = 0; i < message.images.length; i++)
                  PictureView(
                    key: Key('$pictureKey-$i'),
                    image: message.images[i],
                    size: 200,
                  ),
              ],
            ),
          ),
        if (message.designs.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (var i = 0; i < message.designs.length; i++)
                  DesignCard(
                    cardKey: '$pictureKey-design-$i',
                    design: message.designs[i],
                  ),
              ],
            ),
          ),
        if (message.text != picturesOnly)
          MarkdownText(
            message.text,
            style: TextStyle(color: colors.text, fontSize: 15, height: 1.5),
          ),
      ],
    );
  }
}

class Threads extends StatelessWidget {
  const Threads({
    super.key,
    required this.chat,
    required this.openThread,
    required this.unseen,
    required this.folded,
    required this.onFold,
    required this.onReply,
    this.watch,
  });

  final ProjectDto chat;
  final String? openThread;
  final Map<String, int> unseen;
  final Set<String> folded;
  final void Function(String work) onFold;
  final void Function(String work) onReply;
  final WatchLinks? watch;

  WorkDto? workOf(String id) => threadOf(chat, id);

  bool proposalWaits(WorkDto? work, String id) =>
      !(work?.waiting.isNotEmpty ?? false) &&
      chat.messages.any(
        (message) => message.work == id && message.proposals.isNotEmpty,
      );

  List<Widget> questions() => [
    for (final work in chat.open)
      if (!work.archived)
        for (final waiting in work.waiting)
          AskRow(
            work: work,
            waiting: waiting,
            onAnswer: () => onReply(work.id),
            onWatch: watch?.linkFor(waiting.by),
          ),
  ];

  @override
  Widget build(BuildContext context) {
    final started = <String>{};
    final rows = <Widget>[];
    String? lastDay;
    for (final message in chat.messages) {
      if (!started.add(message.work)) {
        continue;
      }
      if (message.day != lastDay) {
        rows.add(DayLine(key: Key('day-${message.day}'), day: message.day));
        lastDay = message.day;
      }
      rows.add(
        ThreadRow(
          message: message,
          work: workOf(message.work),
          isOpen: openThread == message.work,
          isFolded: folded.contains(message.work),
          count: chat.messages
              .where((other) => other.work == message.work)
              .length,
          onFold: () => onFold(message.work),
          isNew: unseen[message.work] ?? 0,
          proposalWaits: proposalWaits(workOf(message.work), message.work),
          onReply: () => onReply(message.work),
        ),
      );
    }
    final asked = questions();
    if (asked.isNotEmpty) {
      rows.add(const NewLine(key: Key('new-line')));
      rows.addAll(asked);
    }
    return NoticeAbove(
      notice: chat.notice,
      child: NewestInView(
        count: chat.messages.length + asked.length,
        builder: (controller) => ListView(
          controller: controller,
          padding: const EdgeInsets.symmetric(vertical: 14),
          children: rows,
        ),
      ),
    );
  }
}

class ThreadRow extends StatelessWidget {
  const ThreadRow({
    super.key,
    required this.message,
    required this.work,
    required this.isOpen,
    required this.isFolded,
    required this.count,
    required this.onFold,
    required this.isNew,
    required this.proposalWaits,
    required this.onReply,
  });

  final ChatMessageDto message;
  final WorkDto? work;
  final bool isOpen;
  final bool isFolded;
  final int count;
  final VoidCallback onFold;
  final int isNew;
  final bool proposalWaits;
  final VoidCallback onReply;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final id = message.work;
    final replies = work?.replies ?? 0;
    final preview = latestPreview(work);
    final muted = TextStyle(
      color: colors.textMuted,
      fontSize: 12,
      fontWeight: FontWeight.w600,
    );
    return KeyedSubtree(
      key: Key('thread-$id'),
      child: MessageRow(
        speaker: speakerOfMessage(message),
        plume: '',
        clock: message.clock,
        title: work?.label ?? id,
        titleKey: Key('thread-title-$id'),
        mark: proposalWaits ? colors.attention : null,
        noteKey: Key('thread-attention-$id'),
        note: proposalWaits ? 'proposal waits for you' : '',
        trailing: IconButton(
          key: Key('thread-fold-$id'),
          tooltip: isFolded ? 'Expand thread' : 'Collapse thread',
          visualDensity: VisualDensity.compact,
          icon: Icon(
            isFolded ? Icons.chevron_right : Icons.expand_more,
            size: 20,
          ),
          onPressed: onFold,
        ),
        children: [
          if (work?.designer case final designer?)
            TypingIndicator(
              key: Key('thread-typing-$id'),
              designer: designer,
              colors: colors,
            ),
          if (isFolded)
            Text(
              count == 1 ? '1 message' : '$count messages',
              key: Key('thread-count-$id'),
              style: muted,
            )
          else ...[
            MessageBody(message: message, pictureKey: 'thread-picture-$id'),
            Transform.translate(
              offset: const Offset(-8, 0),
              child: InkWell(
                key: Key('reply-$id'),
                borderRadius: BorderRadius.circular(8),
                focusColor: colors.focus.withValues(alpha: 0.25),
                onTap: onReply,
                child: Ink(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  decoration: BoxDecoration(
                    color: isOpen ? colors.raised : null,
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Wrap(
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: 10,
                    children: [
                      Text(
                        replies == 0
                            ? 'Reply in thread'
                            : replies == 1
                            ? '1 reply'
                            : '$replies replies',
                        key: Key('thread-replies-$id'),
                        style: TextStyle(
                          color: colors.accent,
                          fontSize: 13.5,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      if (isNew > 0)
                        Text(
                          '$isNew new',
                          key: Key('thread-new-$id'),
                          style: TextStyle(
                            color: colors.accent,
                            fontSize: 12,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      if (preview.isNotEmpty)
                        Text(
                          preview,
                          key: Key('thread-latest-$id'),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            color: colors.textMuted,
                            fontSize: 13.5,
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }

  String latestPreview(WorkDto? work) {
    if (work == null) {
      return '';
    }
    if (work.waiting.isNotEmpty) {
      final asked = work.waiting.last;
      return '${asked.by}, ${asked.clock}: ${asked.statement.question}';
    }
    final latest = work.latestReply;
    if (latest == null) {
      return '';
    }
    return '${latest.isMe ? youName : aerieName}, ${latest.clock}: '
        '${latest.text.replaceAll('\n', ' ')}';
  }
}

class TypingIndicator extends StatelessWidget {
  const TypingIndicator({
    super.key,
    required this.designer,
    required this.colors,
  });

  final String designer;
  final PlumageColors colors;

  @override
  Widget build(BuildContext context) {
    return Text(
      '$aerieName is typing…',
      style: TextStyle(
        color: colors.textMuted,
        fontSize: 12,
        fontStyle: FontStyle.italic,
      ),
    );
  }
}

class Messages extends StatelessWidget {
  const Messages({
    super.key,
    required this.chat,
    required this.waiting,
    required this.focused,
    required this.onWork,
    required this.isBusy,
    required this.onAcceptProposal,
    required this.onDiscardProposal,
    this.watch,
  });

  final ProjectDto chat;
  final List<WaitingDto> waiting;
  final String? focused;
  final void Function(String work) onWork;
  final bool isBusy;
  final void Function(String proposal) onAcceptProposal;
  final void Function(String proposal) onDiscardProposal;
  final WatchLinks? watch;

  String labelOf(String work) {
    for (final open in chat.open) {
      if (open.id == work) {
        return open.label;
      }
    }
    return work;
  }

  @override
  Widget build(BuildContext context) {
    final rows = <Widget>[];
    for (final (index, message) in chat.messages.indexed) {
      if (index == 1) {
        rows.add(
          RepliesLine(
            key: const Key('replies-line'),
            count: chat.messages.length - 1,
          ),
        );
      }
      rows.add(
        MessageRow(
          bodyKey: Key('message-${message.isMe ? 'me' : 'other'}'),
          speaker: speakerOfMessage(message),
          plume: '',
          clock: message.clock,
          children: [
            MessageBody(message: message, pictureKey: 'message-picture'),
            for (final proposal in message.proposals)
              ProposalBlock(
                proposal: proposal,
                isBusy: isBusy,
                onAccept: () => onAcceptProposal(proposal.id),
                onDiscard: () => onDiscardProposal(proposal.id),
              ),
            for (final sent in message.sent)
              SentLine(sent: sent, label: labelOf(sent.work), onWork: onWork),
          ],
        ),
      );
    }
    for (final question in waiting) {
      rows.add(
        QuestionMessage(
          question: question,
          isFocused: question.questionId == focused,
          onWatch: watch?.linkFor(question.by),
        ),
      );
    }
    return NoticeAbove(
      notice: chat.notice,
      child: NewestInView(
        count: chat.messages.length + waiting.length,
        builder: (controller) => ListView(
          controller: controller,
          padding: const EdgeInsets.symmetric(vertical: 14),
          children: rows,
        ),
      ),
    );
  }
}

class RepliesLine extends StatelessWidget {
  const RepliesLine({super.key, required this.count});

  final int count;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 10),
      child: Row(
        children: [
          Text(
            count == 1 ? '1 reply' : '$count replies',
            style: TextStyle(color: colors.textMuted, fontSize: 12.5),
          ),
          const SizedBox(width: 12),
          Expanded(child: Divider(height: 1, color: colors.line)),
        ],
      ),
    );
  }
}

class ProposalBlock extends StatelessWidget {
  const ProposalBlock({
    super.key,
    required this.proposal,
    required this.isBusy,
    required this.onAccept,
    required this.onDiscard,
  });

  final ChatProposalDto proposal;
  final bool isBusy;
  final VoidCallback onAccept;
  final VoidCallback onDiscard;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final decided = proposal.decided;
    final why = proposal.why;
    final count = proposal.drafts.length;
    return Padding(
      key: Key('proposal-${proposal.id}'),
      padding: const EdgeInsets.only(top: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Proposed',
            style: TextStyle(
              color: colors.textMuted,
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
          if (decided != null) ...[
            const SizedBox(height: 4),
            Text(
              'Decision: $decided',
              style: TextStyle(
                color: colors.text,
                fontSize: 15,
                fontWeight: FontWeight.w600,
              ),
            ),
            if (why != null)
              MarkdownText(
                why,
                style: TextStyle(
                  color: colors.text2,
                  fontSize: 14,
                  height: 1.5,
                ),
              ),
            for (final other in proposal.considered)
              Text(
                'Not taken: $other',
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
          ],
          for (final draft in proposal.drafts) ...[
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(
                '${draft.name} · ${draft.title}',
                key: Key('draft-${draft.name}'),
                style: TextStyle(color: colors.text2, fontSize: 14),
              ),
            ),
            for (final (index, point) in draft.judge.indexed)
              Text(
                'Judge: $point',
                key: Key('judge-${draft.name}-$index'),
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
          ],
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              FilledButton(
                key: Key('accept-${proposal.id}'),
                style: FilledButton.styleFrom(
                  backgroundColor: colors.accent,
                  foregroundColor: colors.onAccent,
                ),
                onPressed: isBusy ? null : onAccept,
                child: Text(
                  count == 0 ? 'Record decision' : 'Send to the board',
                ),
              ),
              TextButton(
                key: Key('discard-${proposal.id}'),
                style: TextButton.styleFrom(foregroundColor: colors.accent),
                onPressed: isBusy ? null : onDiscard,
                child: const Text('Put aside'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class SentLine extends StatelessWidget {
  const SentLine({
    super.key,
    required this.sent,
    required this.label,
    required this.onWork,
  });

  final ChatSentDto sent;
  final String label;
  final void Function(String work) onWork;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.only(top: 6),
      child: Wrap(
        children: [
          Text(
            'On the board: ${sent.name} · ${sent.title} · from ',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          ),
          InkWell(
            key: Key('sent-work-${sent.name}'),
            focusColor: colors.focus.withValues(alpha: 0.25),
            onTap: () => onWork(sent.work),
            child: Text(
              label,
              style: TextStyle(color: colors.accent, fontSize: 13),
            ),
          ),
        ],
      ),
    );
  }
}

class AskRow extends StatefulWidget {
  const AskRow({
    super.key,
    required this.work,
    required this.waiting,
    required this.onAnswer,
    this.onWatch,
  });

  final WorkDto work;
  final WaitingDto waiting;
  final VoidCallback onAnswer;
  final VoidCallback? onWatch;

  @override
  State<AskRow> createState() => _AskRowState();
}

class _AskRowState extends State<AskRow> {
  bool isUnfolded = false;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final id = widget.waiting.questionId;
    final statement = widget.waiting.statement;
    final link = TextStyle(
      color: colors.accent,
      fontSize: 13.5,
      fontWeight: FontWeight.w600,
    );
    return MessageRow(
      key: Key('ask-$id'),
      speaker: Speaker.plume,
      plume: widget.waiting.by,
      clock: widget.waiting.clock,
      mark: colors.attention,
      note: 'needs your answer',
      link: switch (widget.onWatch) {
        final watch? => WatchItLink(key: Key('watch-$id'), onTap: watch),
        null => null,
      },
      children: [
        Text(
          statement.question,
          style: TextStyle(color: colors.text, fontSize: 15, height: 1.5),
        ),
        if (isUnfolded) StatementDetails(statement: statement),
        Transform.translate(
          offset: const Offset(-8, 0),
          child: Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              InkWell(
                key: Key('answer-$id'),
                borderRadius: BorderRadius.circular(8),
                focusColor: colors.focus.withValues(alpha: 0.25),
                onTap: widget.onAnswer,
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  child: Text('Answer in thread', style: link),
                ),
              ),
              Text(
                widget.work.label,
                key: Key('ask-thread-$id'),
                style: TextStyle(color: colors.textMuted, fontSize: 13.5),
              ),
              InkWell(
                key: Key('ask-more-$id'),
                borderRadius: BorderRadius.circular(8),
                focusColor: colors.focus.withValues(alpha: 0.25),
                onTap: () => setState(() => isUnfolded = !isUnfolded),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  child: Text(isUnfolded ? 'Less' : 'More', style: link),
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class StatementDetails extends StatelessWidget {
  const StatementDetails({super.key, required this.statement});

  final StatementDto statement;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final style = TextStyle(color: colors.text2, fontSize: 13);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(statement.whyItMatters, style: style),
        if (statement.facts.isNotEmpty) Text(statement.facts, style: style),
        for (final choice in statement.choices)
          Text('${choice.text} → ${choice.leadsTo}', style: style),
      ],
    );
  }
}

class QuestionMessage extends StatelessWidget {
  const QuestionMessage({
    super.key,
    required this.question,
    required this.isFocused,
    this.onWatch,
  });

  final WaitingDto question;
  final bool isFocused;
  final VoidCallback? onWatch;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return MessageRow(
      key: Key('question-${question.questionId}'),
      speaker: Speaker.plume,
      plume: question.by,
      clock: question.clock,
      mark: isFocused ? colors.accent : colors.attention,
      note: 'needs your answer',
      link: switch (onWatch) {
        final watch? => WatchItLink(
          key: Key('watch-${question.questionId}'),
          onTap: watch,
        ),
        null => null,
      },
      children: [
        Text(
          question.statement.question,
          style: TextStyle(color: colors.text, fontSize: 15, height: 1.5),
        ),
        StatementDetails(statement: question.statement),
      ],
    );
  }
}
