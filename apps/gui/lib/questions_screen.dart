import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';

typedef AnswerSender = Future<AnswerFailure?> Function(String id, String text);

class Drafts {
  final Map<String, TextEditingController> _texts = {};
  final Map<String, AnswerFailure> _failures = {};
  final Set<String> _sending = {};
  final Set<String> _sent = {};

  TextEditingController textOf(String id) =>
      _texts.putIfAbsent(id, TextEditingController.new);

  AnswerFailure? failureOf(String id) => _failures[id];

  bool isSending(String id) => _sending.contains(id);

  bool isSent(String id) => _sent.contains(id);

  String start(String id) {
    _failures.remove(id);
    _sending.add(id);
    return textOf(id).text;
  }

  void finish(String id, AnswerFailure? failure) {
    _sending.remove(id);
    if (failure == null) {
      _sent.add(id);
    } else {
      _failures[id] = failure;
    }
  }

  void dispose() {
    for (final text in _texts.values) {
      text.dispose();
    }
  }
}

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
    required this.drafts,
    required this.selected,
    required this.onSelect,
    required this.onSend,
  });

  final QuestionsDto? questions;
  final BoardFailure? failure;
  final Drafts drafts;
  final String? selected;
  final ValueChanged<String> onSelect;
  final ValueChanged<String> onSend;

  QuestionDto? get shown {
    final all = [...?questions?.open, ...?questions?.answered];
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
        if (problem != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 0),
            child: FailureBanner(message: failureMessage(problem)),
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
                          onSend: () => onSend(question.id),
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
        if (questions.answered.isNotEmpty) ...[
          const SizedBox(height: 8),
          heading('Answered', questions.answered.length, colors.text2),
          ...questions.answered.map(row),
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
    final isOpen = question.answer == null;
    final color = isOpen ? colors.attention : colors.panel;
    final edge = isOpen ? colors.attention.withValues(alpha: 0.4) : colors.line;
    return Semantics(
      button: true,
      selected: isShown,
      child: Material(
        color: isOpen ? color.withValues(alpha: 0.1) : color,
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
                      label: isOpen ? 'Open question' : 'Answered question',
                      isOpen: isOpen,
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
                  question.question,
                  maxLines: 3,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: colors.text, fontSize: 14),
                ),
                const SizedBox(height: 6),
                Text(
                  '${question.plume}, ${question.age}',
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
    required this.onSend,
  });

  final QuestionDto question;
  final Drafts drafts;
  final VoidCallback onSend;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final answer = question.answer;
    final isOpen = answer == null;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 16),
            decoration: BoxDecoration(
              color: isOpen
                  ? colors.attention.withValues(alpha: 0.09)
                  : colors.panel,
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
                    QuestionMark(
                      label: isOpen ? 'Open question' : 'Answered question',
                      isOpen: isOpen,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        '${question.plume} asked ${question.age}',
                        style: TextStyle(
                          color: isOpen ? colors.attention : colors.textMuted,
                          fontSize: 12,
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                SelectableText(
                  question.question,
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 18,
                    fontWeight: FontWeight.w500,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 20),
          Labelled(label: 'What it considered', text: question.considered),
          const SizedBox(height: 16),
          Labelled(
            label: question.item,
            text: [question.itemTitle, ?question.outcome].join('\n'),
          ),
          const SizedBox(height: 20),
          if (answer != null)
            GivenAnswer(
              answer: answer,
              unsent: drafts.textOf(question.id).text.trim(),
            )
          else if (drafts.isSent(question.id))
            Text(
              'Your answer was sent. The item is open again.',
              style: TextStyle(color: colors.done, fontSize: 14),
            )
          else
            AnswerBox(
              choices: question.choices,
              text: drafts.textOf(question.id),
              failure: drafts.failureOf(question.id),
              isSending: drafts.isSending(question.id),
              onSend: onSend,
            ),
        ],
      ),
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

class GivenAnswer extends StatelessWidget {
  const GivenAnswer({super.key, required this.answer, required this.unsent});

  final AnswerDto answer;
  final String unsent;

  @override
  Widget build(BuildContext context) {
    final wasTyped = unsent.isNotEmpty && unsent != answer.text.trim();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Labelled(label: 'Answered by ${answer.given}', text: answer.text),
        if (wasTyped) ...[
          const SizedBox(height: 16),
          Labelled(label: 'What you typed and did not send', text: unsent),
        ],
      ],
    );
  }
}

class AnswerBox extends StatelessWidget {
  const AnswerBox({
    super.key,
    required this.choices,
    required this.text,
    required this.failure,
    required this.isSending,
    required this.onSend,
  });

  final List<String> choices;
  final TextEditingController text;
  final AnswerFailure? failure;
  final bool isSending;
  final VoidCallback onSend;

  void choose(String choice) {
    final filled = withChoice(text.text, choice, choices);
    text.value = TextEditingValue(
      text: filled,
      selection: TextSelection.collapsed(offset: filled.length),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final problem = failure;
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
        void sendIfFilled() {
          if (canSend) {
            onSend();
          }
        }

        final chosen = text.text.split('\n').first;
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
              if (choices.isNotEmpty) ...[
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final choice in choices)
                      OutlinedButton(
                        onPressed: isSending ? null : () => choose(choice),
                        style: OutlinedButton.styleFrom(
                          minimumSize: const Size(0, 36),
                          padding: const EdgeInsets.symmetric(
                            horizontal: 14,
                            vertical: 8,
                          ),
                          foregroundColor: colors.text,
                          backgroundColor: colors.raised,
                          side: BorderSide(
                            color: choice == chosen
                                ? colors.accent
                                : colors.line,
                          ),
                          shape: shape,
                        ),
                        child: Text(choice),
                      ),
                  ],
                ),
                const SizedBox(height: 12),
              ],
              TextField(
                controller: text,
                readOnly: isSending,
                minLines: 4,
                maxLines: 12,
                style: TextStyle(color: colors.text, fontSize: 14),
                decoration: InputDecoration(
                  hintText: 'Your answer',
                  hintStyle: TextStyle(color: colors.textMuted),
                  filled: true,
                  fillColor: colors.panel,
                  enabledBorder: border(colors.line),
                  focusedBorder: border(colors.accent),
                ),
              ),
              if (problem != null) ...[
                const SizedBox(height: 12),
                FailureBanner(message: answerFailureMessage(problem)),
              ],
              const SizedBox(height: 12),
              Wrap(
                spacing: 12,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  FilledButton(
                    onPressed: canSend ? onSend : null,
                    style: FilledButton.styleFrom(
                      minimumSize: const Size(0, 36),
                      foregroundColor: colors.onAccent,
                      backgroundColor: colors.accent,
                      shape: shape,
                    ),
                    child: Text(isSending ? 'Sending…' : 'Send'),
                  ),
                  Text(
                    'Ctrl+Enter sends it. It settles the question for good.',
                    style: TextStyle(color: colors.textMuted, fontSize: 12),
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }
}
