import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'board_screen.dart';
import 'questions_screen.dart';
import 'rail.dart';

class AppShell extends StatefulWidget {
  const AppShell({
    super.key,
    required this.server,
    required this.board,
    required this.boardFailure,
    required this.questions,
    required this.questionsFailure,
    required this.onAnswer,
  });

  final String server;
  final BoardDto? board;
  final BoardFailure? boardFailure;
  final QuestionsDto? questions;
  final BoardFailure? questionsFailure;
  final AnswerSender onAnswer;

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> {
  final Drafts drafts = Drafts();
  Section section = Section.board;
  String? selected;

  @override
  void dispose() {
    drafts.dispose();
    super.dispose();
  }

  void openQuestion(String id) => setState(() {
    section = Section.questions;
    selected = id;
  });

  String? get firstQuestion {
    final questions = widget.questions;
    return [...?questions?.open, ...?questions?.answered].firstOrNull?.id;
  }

  Future<void> send(String id) async {
    final sending = drafts.start(id);
    setState(() {});
    final failure = await widget.onAnswer(id, sending);
    if (mounted) {
      setState(() => drafts.finish(id, failure));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    if (section == Section.questions) {
      selected ??= firstQuestion;
    }
    final open = widget.questions?.open ?? const <QuestionDto>[];
    final waiting = open.where((one) => !drafts.isSent(one.id)).length;
    return Scaffold(
      backgroundColor: colors.bg,
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Rail(
            selected: section,
            waitingQuestions: waiting,
            onSelect: (chosen) => setState(() => section = chosen),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                HeaderBar(title: section.label, server: widget.server),
                Expanded(
                  child: switch (section) {
                    Section.board => BoardScreen(
                      board: widget.board,
                      failure: widget.boardFailure,
                      onOpenQuestion: openQuestion,
                    ),
                    Section.questions => QuestionsScreen(
                      questions: widget.questions,
                      failure: widget.questionsFailure,
                      drafts: drafts,
                      selected: selected,
                      onSelect: (id) => setState(() => selected = id),
                      onSend: send,
                    ),
                  },
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class HeaderBar extends StatelessWidget {
  const HeaderBar({super.key, required this.title, required this.server});

  final String title;
  final String server;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 12),
      decoration: BoxDecoration(
        color: colors.panel,
        border: Border(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Semantics(
            header: true,
            child: Text(
              title,
              style: TextStyle(
                color: colors.text,
                fontSize: 14,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
          const SizedBox(width: 16),
          Expanded(
            child: Text(
              server,
              textAlign: TextAlign.end,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
          ),
        ],
      ),
    );
  }
}
