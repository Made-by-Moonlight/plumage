import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';

typedef Reactor = Future<AnswerFailure?> Function(
  Reaction reaction,
  String id,
  String text,
);

typedef Sent = ({int turns, Reaction reaction});
typedef Refused = ({int turns, Reaction reaction, AnswerFailure failure});

class Drafts {
  final Map<String, TextEditingController> _texts = {};
  final Map<String, Refused> _refused = {};
  final Set<String> _sending = {};
  final Map<String, Sent> _sent = {};

  TextEditingController textOf(String id) =>
      _texts.putIfAbsent(id, TextEditingController.new);

  Refused? refusedOf(QuestionDto question) {
    final refused = _refused[question.id];
    return refused?.turns == question.turns.length ? refused : null;
  }

  bool isSending(String id) => _sending.contains(id);

  Reaction? sentFor(QuestionDto question) {
    final sent = _sent[question.id];
    return sent?.turns == question.turns.length ? sent?.reaction : null;
  }

  String start(String id) {
    _refused.remove(id);
    _sending.add(id);
    return textOf(id).text;
  }

  void finish(QuestionDto question, Reaction reaction, AnswerFailure? failure) {
    final id = question.id;
    _sending.remove(id);
    if (failure != null) {
      _refused[id] = (
        turns: question.turns.length,
        reaction: reaction,
        failure: failure,
      );
      return;
    }
    _sent[id] = (turns: question.turns.length, reaction: reaction);
    if (reaction == Reaction.moreContext) {
      textOf(id).clear();
    }
  }

  void dispose() {
    for (final text in _texts.values) {
      text.dispose();
    }
  }
}

List<QuestionDto> allQuestions(QuestionsDto? questions) => [
  ...?questions?.open,
  ...?questions?.unclear,
  ...?questions?.settled,
];

QuestionLook lookOf(QuestionStage stage) => switch (stage) {
  QuestionStage.awaitsPerson => QuestionLook.awaitsPerson,
  QuestionStage.awaitsPlume => QuestionLook.awaitsPlume,
  QuestionStage.settled => QuestionLook.settled,
};

String stageLabel(QuestionStage stage) => switch (stage) {
  QuestionStage.awaitsPerson => 'Open question',
  QuestionStage.awaitsPlume => 'Question that a plume explains',
  QuestionStage.settled => 'Settled question',
};

Color stageColor(PlumageColors colors, QuestionStage stage) => switch (stage) {
  QuestionStage.awaitsPerson => colors.attention,
  QuestionStage.awaitsPlume => colors.work,
  QuestionStage.settled => colors.textMuted,
};

String withChoice(String written, String choice, List<String> choices) {
  if (written.trim().isEmpty) {
    return choice;
  }
  final lines = written.split('\n');
  return choices.contains(lines.first)
      ? [choice, ...lines.skip(1)].join('\n')
      : '$choice\n$written';
}

class QuestionsScreen extends StatelessWidget {
  const QuestionsScreen({
    super.key,
    required this.questions,
    required this.failure,
    required this.offer,
    required this.drafts,
    required this.selected,
    required this.onSelect,
    required this.onReact,
  });

  final QuestionsDto? questions;
  final BoardFailure? failure;
  final StartOffer offer;
  final Drafts drafts;
  final String? selected;
  final ValueChanged<String> onSelect;
  final void Function(Reaction reaction, QuestionDto question) onReact;

  QuestionDto? get shown {
    final all = allQuestions(questions);
    for (final question in all) {
      if (question.id == selected) {
        return question;
      }
    }
    return all.firstOrNull;
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final problem = failure;
    final question = shown;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (BoardNotice.isNeeded(problem, offer))
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 0),
            child: BoardNotice(failure: problem, offer: offer),
          ),
        Expanded(
          child: question == null
              ? Center(
                  child: Text(switch ((questions, problem)) {
                    (null, null) => 'Loading the questions…',
                    (null, _) => '',
                    _ => 'No plume has asked anything yet.',
                  }, style: TextStyle(color: colors.textMuted)),
                )
              : LayoutBuilder(
                  builder: (context, space) => Row(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      SizedBox(
                        width: space.maxWidth < 900 ? 260 : 340,
                        child: QuestionList(
                          questions: questions!,
                          shown: question.id,
                          onSelect: onSelect,
                        ),
                      ),
                      VerticalDivider(width: 1, color: colors.line),
                      Expanded(
                        child: QuestionDetail(
                          key: ValueKey(question.id),
                          question: question,
                          drafts: drafts,
                          onReact: (reaction) => onReact(reaction, question),
                        ),
                      ),
                    ],
                  ),
                ),
        ),
      ],
    );
  }
}

class QuestionList extends StatelessWidget {
  const QuestionList({
    super.key,
    required this.questions,
    required this.shown,
    required this.onSelect,
  });

  final QuestionsDto questions;
  final String shown;
  final ValueChanged<String> onSelect;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    Widget heading(String text, int count, Color color) => Padding(
      padding: const EdgeInsets.only(top: 4, bottom: 10),
      child: Semantics(
        header: true,
        child: Text(
          '$text  $count',
          style: TextStyle(
            color: color,
            fontSize: 14,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
    Widget row(QuestionDto question) => Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: QuestionRow(
        question: question,
        isShown: question.id == shown,
        onTap: () => onSelect(question.id),
      ),
    );
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        heading('Open', questions.open.length, colors.waiting),
        if (questions.open.isEmpty)
          Padding(
            padding: const EdgeInsets.only(bottom: 12),
            child: Text(
              'Nothing waits for you.',
              style: TextStyle(color: colors.textMuted),
            ),
          ),
        ...questions.open.map(row),
        if (questions.unclear.isNotEmpty) ...[
          const SizedBox(height: 8),
          heading('Being explained', questions.unclear.length, colors.work),
          ...questions.unclear.map(row),
        ],
        if (questions.settled.isNotEmpty) ...[
          const SizedBox(height: 8),
          heading('Settled', questions.settled.length, colors.text2),
          ...questions.settled.map(row),
        ],
      ],
    );
  }
}

class QuestionRow extends StatelessWidget {
  const QuestionRow({
    super.key,
    required this.question,
    required this.isShown,
    required this.onTap,
  });

  final QuestionDto question;
  final bool isShown;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = question.stage == QuestionStage.awaitsPerson;
    final edge = isOpen ? colors.attention.withValues(alpha: 0.4) : colors.line;
    return Semantics(
      button: true,
      selected: isShown,
      child: Material(
        color: isOpen ? colors.attention.withValues(alpha: 0.1) : colors.panel,
        shape: RoundedRectangleBorder(
          side: BorderSide(color: isShown ? colors.accent : edge),
          borderRadius: BorderRadius.circular(12),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          focusColor: colors.accent.withValues(alpha: 0.25),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.all(12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    QuestionMark(
                      label: stageLabel(question.stage),
                      look: lookOf(question.stage),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        question.item,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: colors.text,
                          fontFamily: 'monospace',
                          fontSize: 12,
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 6),
                Text(
                  question.statement.question,
                  maxLines: 3,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: colors.text, fontSize: 14),
                ),
                const SizedBox(height: 6),
                Text(
                  question.awaitedPlume ?? '${question.plume}, ${question.age}',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class QuestionDetail extends StatelessWidget {
  const QuestionDetail({
    super.key,
    required this.question,
    required this.drafts,
    required this.onReact,
  });

  final QuestionDto question;
  final Drafts drafts;
  final ValueChanged<Reaction> onReact;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final turns = question.turns;
    final shown = turns.lastIndexWhere((turn) => turn.statement != null);
    final awaited = question.awaitedPlume;
    final canAnswer =
        question.stage != QuestionStage.settled &&
        drafts.sentFor(question) == null;
    final details = SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          AskedCard(
            stage: question.stage,
            heading: turnHeading(turns[shown]),
            text: question.statement.question,
          ),
          const SizedBox(height: 20),
          Labelled(
            label: 'Why it matters',
            text: question.statement.whyItMatters,
          ),
          const SizedBox(height: 16),
          Labelled(label: 'What is known', text: question.statement.facts),
          const SizedBox(height: 16),
          Labelled(
            label: question.item,
            text: [question.itemTitle, ?question.outcome].join('\n'),
          ),
          for (final turn in turns.skip(shown + 1)) ...[
            const SizedBox(height: 16),
            TurnText(turn: turn),
          ],
          const SizedBox(height: 20),
          if (awaited != null) ...[
            Text(awaited, style: TextStyle(color: colors.work, fontSize: 14)),
            const SizedBox(height: 12),
          ],
          if (canAnswer)
            ChoiceList(
              choices: question.statement.choices,
              text: drafts.textOf(question.id),
              isSending: drafts.isSending(question.id),
            )
          else
            outcome(colors),
          if (shown > 0) ...[
            const SizedBox(height: 28),
            Semantics(
              header: true,
              child: Text(
                'Before that',
                style: TextStyle(
                  color: colors.text2,
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            for (final turn in turns.take(shown)) ...[
              const SizedBox(height: 16),
              TurnText(turn: turn),
            ],
          ],
        ],
      ),
    );
    if (!canAnswer) {
      return details;
    }
    final text = drafts.textOf(question.id);
    void sendIfFilled() {
      if (!drafts.isSending(question.id) && text.text.trim().isNotEmpty) {
        onReact(Reaction.answer);
      }
    }

    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.enter, control: true):
            sendIfFilled,
        const SingleActivator(LogicalKeyboardKey.enter, meta: true):
            sendIfFilled,
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(child: details),
          Divider(height: 1, color: colors.line),
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 14, 20, 16),
            child: AnswerBox(
              text: text,
              refused: drafts.refusedOf(question),
              isSending: drafts.isSending(question.id),
              canWantMore: question.stage == QuestionStage.awaitsPerson,
              onReact: onReact,
            ),
          ),
        ],
      ),
    );
  }

  Widget outcome(PlumageColors colors) {
    final id = question.id;
    if (question.stage == QuestionStage.settled) {
      final unsent = drafts.textOf(id).text.trim();
      return unsent.isEmpty || unsent == question.turns.last.words?.trim()
          ? const SizedBox.shrink()
          : Labelled(label: 'What you typed and did not send', text: unsent);
    }
    return switch (drafts.sentFor(question)) {
      Reaction.answer => Text(
        'Your answer was sent. Plumes can go on with the item.',
        style: TextStyle(color: colors.done, fontSize: 14),
      ),
      Reaction.moreContext => Text(
        'A plume explains this next. The question comes back to you then.',
        style: TextStyle(color: colors.done, fontSize: 14),
      ),
      null => const SizedBox.shrink(),
    };
  }
}

class AskedCard extends StatelessWidget {
  const AskedCard({
    super.key,
    required this.stage,
    required this.heading,
    required this.text,
  });

  final QuestionStage stage;
  final String heading;
  final String text;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = stage == QuestionStage.awaitsPerson;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 16),
      decoration: BoxDecoration(
        color: isOpen ? colors.attention.withValues(alpha: 0.09) : colors.panel,
        border: Border.all(
          color: isOpen
              ? colors.attention.withValues(alpha: 0.45)
              : colors.line,
        ),
        borderRadius: BorderRadius.circular(16),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              QuestionMark(label: stageLabel(stage), look: lookOf(stage)),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  heading,
                  style: TextStyle(
                    color: stageColor(colors, stage),
                    fontSize: 12,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          SelectableText(
            text,
            style: TextStyle(
              color: colors.text,
              fontSize: 18,
              fontWeight: FontWeight.w500,
            ),
          ),
        ],
      ),
    );
  }
}

String turnHeading(TurnDto turn) => switch (turn.kind) {
  TurnKind.asked => '${turn.by} asked ${turn.age}',
  TurnKind.explained => '${turn.by} explained ${turn.age}',
  TurnKind.moreWanted => '${turn.by} wanted more context ${turn.age}',
  TurnKind.answered => '${turn.by} answered ${turn.age}',
  TurnKind.withdrawn =>
    '${turn.by} withdrew it ${turn.age}, as it needs no answer',
};

class TurnText extends StatelessWidget {
  const TurnText({super.key, required this.turn});

  final TurnDto turn;

  @override
  Widget build(BuildContext context) {
    final statement = turn.statement;
    final words = turn.words;
    return Labelled(
      label: turnHeading(turn),
      text: [
        if (statement != null) ...[
          statement.question,
          statement.whyItMatters,
          statement.facts,
          for (final choice in statement.choices)
            '${choice.text}: ${choice.leadsTo}',
        ] else
          words ?? 'Without saying what is missing.',
      ].join('\n'),
    );
  }
}

class Labelled extends StatelessWidget {
  const Labelled({super.key, required this.label, required this.text});

  final String label;
  final String text;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: TextStyle(color: colors.textMuted, fontSize: 12)),
        const SizedBox(height: 4),
        SelectableText(
          text,
          style: TextStyle(color: colors.text2, fontSize: 14, height: 1.45),
        ),
      ],
    );
  }
}

class ChoiceList extends StatelessWidget {
  const ChoiceList({
    super.key,
    required this.choices,
    required this.text,
    required this.isSending,
  });

  final List<ChoiceDto> choices;
  final TextEditingController text;
  final bool isSending;

  void choose(String choice) {
    final filled = withChoice(text.text, choice, [
      for (final offered in choices) offered.text,
    ]);
    text.value = TextEditingValue(
      text: filled,
      selection: TextSelection.collapsed(offset: filled.length),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: text,
    builder: (context, _) {
      final chosen = text.text.split('\n').first;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final choice in choices)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: ChoiceButton(
                choice: choice,
                isChosen: choice.text == chosen,
                onPressed: isSending ? null : () => choose(choice.text),
              ),
            ),
        ],
      );
    },
  );
}

class AnswerBox extends StatelessWidget {
  const AnswerBox({
    super.key,
    required this.text,
    required this.refused,
    required this.isSending,
    required this.canWantMore,
    required this.onReact,
  });

  final TextEditingController text;
  final Refused? refused;
  final bool isSending;
  final bool canWantMore;
  final ValueChanged<Reaction> onReact;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final problem = refused;
    OutlineInputBorder border(Color color) => OutlineInputBorder(
      borderRadius: BorderRadius.circular(10),
      borderSide: BorderSide(color: color),
    );
    final shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(10),
    );
    return ListenableBuilder(
      listenable: text,
      builder: (context, _) {
        final canSend = !isSending && text.text.trim().isNotEmpty;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            TextField(
              controller: text,
              readOnly: isSending,
              minLines: 2,
              maxLines: 6,
              style: TextStyle(color: colors.text, fontSize: 14),
              decoration: InputDecoration(
                hintText: canWantMore
                    ? 'Your answer, or what you miss to decide'
                    : 'Your answer',
                hintStyle: TextStyle(color: colors.textMuted),
                filled: true,
                fillColor: colors.panel,
                enabledBorder: border(colors.line),
                focusedBorder: border(colors.accent),
              ),
            ),
            if (problem != null) ...[
              const SizedBox(height: 12),
              FailureBanner(
                message: answerFailureMessage(
                  problem.reaction,
                  problem.failure,
                ),
              ),
            ],
            const SizedBox(height: 12),
            Wrap(
              spacing: 12,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                FilledButton(
                  onPressed: canSend ? () => onReact(Reaction.answer) : null,
                  style: FilledButton.styleFrom(
                    minimumSize: const Size(0, 36),
                    foregroundColor: colors.onAccent,
                    backgroundColor: colors.accent,
                    shape: shape,
                  ),
                  child: Text(isSending ? 'Sending…' : 'Send'),
                ),
                if (canWantMore)
                  OutlinedButton(
                    onPressed: isSending
                        ? null
                        : () => onReact(Reaction.moreContext),
                    style: OutlinedButton.styleFrom(
                      minimumSize: const Size(0, 36),
                      foregroundColor: colors.text,
                      side: BorderSide(color: colors.line),
                      shape: shape,
                    ),
                    child: const Text('Ask for more context'),
                  ),
                Text(
                  canWantMore
                      ? 'Ctrl+Enter sends your answer, which settles the question. Asking for more context takes along what you typed.'
                      : 'You can answer already. Ctrl+Enter sends it.',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ],
        );
      },
    );
  }
}

class ChoiceButton extends StatelessWidget {
  const ChoiceButton({
    super.key,
    required this.choice,
    required this.isChosen,
    required this.onPressed,
  });

  final ChoiceDto choice;
  final bool isChosen;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return OutlinedButton(
      onPressed: onPressed,
      style: OutlinedButton.styleFrom(
        alignment: Alignment.centerLeft,
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 16),
        foregroundColor: colors.text,
        backgroundColor: colors.raised,
        side: BorderSide(color: isChosen ? colors.accent : colors.line),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(choice.text),
          const SizedBox(height: 2),
          Text(
            choice.leadsTo,
            style: TextStyle(
              color: colors.textMuted,
              fontSize: 12,
              fontWeight: FontWeight.w400,
            ),
          ),
        ],
      ),
    );
  }
}
