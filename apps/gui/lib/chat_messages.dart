import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'markdown_text.dart';
import 'project_screen.dart';

const String aerieName = 'Aerie';
const String youName = 'You';
const double faceSize = 32;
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
    return switch (speaker) {
      Speaker.person => const SizedBox(width: faceSize, height: faceSize),
      Speaker.aerie => Container(
        key: const Key('face-aerie'),
        width: faceSize,
        height: faceSize,
        decoration: BoxDecoration(color: colors.accent, shape: BoxShape.circle),
        child: Icon(Icons.flutter_dash, size: 20, color: colors.onAccent),
      ),
      Speaker.plume => Container(
        key: Key('face-plume-$plume'),
        width: faceSize,
        height: faceSize,
        alignment: Alignment.center,
        decoration: BoxDecoration(color: colors.raised, shape: BoxShape.circle),
        child: Text(
          plume.isEmpty ? '' : plume.substring(0, 1).toUpperCase(),
          style: TextStyle(
            color: colors.text,
            fontSize: 14,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
    };
  }
}

class DayLine extends StatelessWidget {
  const DayLine({super.key, required this.day});

  final String day;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 10),
      child: Row(
        children: [
          Expanded(child: Divider(height: 1, color: colors.line)),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14),
            child: Text(
              day,
              style: TextStyle(
                color: colors.textMuted,
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          Expanded(child: Divider(height: 1, color: colors.line)),
        ],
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
                                color: colors.accent,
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
  });

  final ProjectDto chat;
  final String? openThread;
  final Map<String, int> unseen;
  final Set<String> folded;
  final void Function(String work) onFold;
  final void Function(String work) onReply;

  WorkDto? workOf(String id) => threadOf(chat, id);

  bool needsYou(WorkDto? work, String id) =>
      (work?.waiting.isNotEmpty ?? false) ||
      chat.messages.any(
        (message) => message.work == id && message.proposals.isNotEmpty,
      );

  List<Widget> questionsOf(String id) {
    final work = workOf(id);
    if (work == null || work.archived || id == openThread) {
      return const [];
    }
    return [
      for (final waiting in work.waiting)
        AskRow(work: work, waiting: waiting, onAnswer: () => onReply(id)),
    ];
  }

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
          needsYou: needsYou(workOf(message.work), message.work),
          onReply: () => onReply(message.work),
        ),
      );
      rows.addAll(questionsOf(message.work));
    }
    for (final work in chat.open) {
      if (!started.contains(work.id)) {
        rows.addAll(questionsOf(work.id));
      }
    }
    return NoticeAbove(
      notice: chat.notice,
      child: NewestInView(
        count: chat.messages.length,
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
    required this.needsYou,
    required this.onReply,
  });

  final ChatMessageDto message;
  final WorkDto? work;
  final bool isOpen;
  final bool isFolded;
  final int count;
  final VoidCallback onFold;
  final int isNew;
  final bool needsYou;
  final VoidCallback onReply;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final id = message.work;
    final replies = work?.replies ?? 0;
    final latest = work?.latestReply;
    final isQuestion = work?.waiting.isNotEmpty ?? false;
    final muted = TextStyle(
      color: colors.textMuted,
      fontSize: 12,
      fontWeight: FontWeight.w600,
    );
    return KeyedSubtree(
      key: Key('thread-$id'),
      child: ColoredBox(
        color: isOpen ? colors.raised : Colors.transparent,
        child: MessageRow(
          speaker: speakerOfMessage(message),
          plume: '',
          clock: message.clock,
          title: work?.label ?? id,
          titleKey: Key('thread-title-$id'),
          mark: needsYou ? colors.attention : null,
          noteKey: Key('thread-attention-$id'),
          note: needsYou
              ? (isQuestion ? 'needs your answer' : 'proposal waits for you')
              : '',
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
              InkWell(
                key: Key('reply-$id'),
                borderRadius: BorderRadius.circular(8),
                onTap: onReply,
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 6),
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
                      if (latest != null)
                        Text(
                          '${latest.isMe ? youName : aerieName}, ${latest.ago}: '
                          '${latest.text.replaceAll('\n', ' ')}',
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
            ],
          ],
        ),
      ),
    );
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
  });

  final ProjectDto chat;
  final List<WaitingDto> waiting;
  final String? focused;
  final void Function(String work) onWork;
  final bool isBusy;
  final void Function(String proposal) onAcceptProposal;
  final void Function(String proposal) onDiscardProposal;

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
    String? lastDay;
    for (final message in chat.messages) {
      if (message.day != lastDay) {
        rows.add(DayLine(day: message.day));
        lastDay = message.day;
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
          for (final draft in proposal.drafts)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(
                '${draft.name} · ${draft.title}',
                key: Key('draft-${draft.name}'),
                style: TextStyle(color: colors.text2, fontSize: 14),
              ),
            ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              FilledButton(
                key: Key('accept-${proposal.id}'),
                onPressed: isBusy ? null : onAccept,
                child: Text(
                  count == 0 ? 'Record decision' : 'Send to the board',
                ),
              ),
              TextButton(
                key: Key('discard-${proposal.id}'),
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
  });

  final WorkDto work;
  final WaitingDto waiting;
  final VoidCallback onAnswer;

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
    return MessageRow(
      key: Key('ask-$id'),
      speaker: Speaker.plume,
      plume: widget.waiting.by,
      clock: widget.waiting.clock,
      title: widget.work.label,
      mark: colors.attention,
      note: 'needs your answer',
      children: [
        Text(
          statement.question,
          style: TextStyle(color: colors.text, fontSize: 15, height: 1.5),
        ),
        if (isUnfolded) StatementDetails(statement: statement),
        Wrap(
          spacing: 8,
          children: [
            TextButton(
              key: Key('answer-$id'),
              onPressed: widget.onAnswer,
              child: const Text('Answer in thread'),
            ),
            TextButton(
              key: Key('ask-more-$id'),
              onPressed: () => setState(() => isUnfolded = !isUnfolded),
              child: Text(isUnfolded ? 'Less' : 'More'),
            ),
          ],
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
  });

  final WaitingDto question;
  final bool isFocused;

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
