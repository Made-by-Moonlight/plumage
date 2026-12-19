import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'atlas_screen.dart';
import 'board_screen.dart';
import 'design_screen.dart';
import 'failures.dart';
import 'focus_view.dart';
import 'item_sheet.dart';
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
    required this.design,
    required this.designFailure,
    required this.clusters,
    required this.atlasFailure,
    required this.desk,
    required this.boardDesk,
    required this.atlasDesk,
    required this.offer,
    required this.onReact,
  });

  final String server;
  final BoardDto? board;
  final BoardFailure? boardFailure;
  final QuestionsDto? questions;
  final BoardFailure? questionsFailure;
  final DesignDto? design;
  final BoardFailure? designFailure;
  final ClustersDto? clusters;
  final BoardFailure? atlasFailure;
  final DesignDesk desk;
  final BoardDesk boardDesk;
  final AtlasDesk atlasDesk;
  final StartOffer offer;
  final Reactor onReact;

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> {
  final Drafts drafts = Drafts();
  final DesignTexts texts = DesignTexts();
  Section section = Section.board;
  String? selected;
  String? thread;
  AtlasView atlasView = AtlasView.clusters;
  String? focusedArea;
  String? discussTag;

  @override
  void dispose() {
    drafts.dispose();
    texts.dispose();
    super.dispose();
  }

  void discuss(String tag) {
    final design = widget.design;
    if (design == null) {
      return;
    }
    final existing = threadFor(design, tag);
    setState(() {
      section = Section.design;
      if (existing == null) {
        discussTag = tag;
      } else {
        discussTag = null;
        thread = existing.id;
      }
    });
  }

  void openQuestion(String id) => setState(() {
    section = Section.questions;
    selected = id;
  });

  void openDesign(String id) => setState(() {
    section = Section.design;
    discussTag = null;
    thread = id;
  });

  Future<void> react(Reaction reaction, QuestionDto question) async {
    final sending = drafts.start(question.id);
    setState(() {});
    final failure = await widget.onReact(reaction, question.id, sending);
    if (mounted) {
      setState(() => drafts.finish(question, reaction, failure));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    if (section == Section.questions) {
      selected ??= allQuestions(widget.questions).firstOrNull?.id;
    }
    final open = widget.questions?.open ?? const <QuestionDto>[];
    final waiting = open.where((one) => drafts.sentFor(one) == null).length;
    return Scaffold(
      backgroundColor: colors.bg,
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Rail(
            selected: section,
            waitingQuestions: waiting,
            designQuestions: widget.design?.waitingQuestions ?? 0,
            onSelect: (chosen) => setState(() => section = chosen),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                HeaderBar(title: section.label, server: widget.server),
                Expanded(
                  child: switch (section) {
                    Section.atlas => AtlasScreen(
                      clusters: widget.clusters,
                      failure: widget.atlasFailure,
                      offer: widget.offer,
                      view: atlasView,
                      focusedArea: focusedArea,
                      onSelectView: (chosen) =>
                          setState(() => atlasView = chosen),
                      onSelectArea: (tag) => setState(() => focusedArea = tag),
                      board: widget.board,
                      onDiscuss: discuss,
                      desk: widget.atlasDesk,
                      design: widget.design,
                      onOpenDesign: openDesign,
                      onOpenQuestion: openQuestion,
                    ),
                    Section.design => DesignScreen(
                      design: widget.design,
                      failure: widget.designFailure,
                      offer: widget.offer,
                      texts: texts,
                      selected: thread,
                      discussTag: discussTag,
                      onDiscussStarted: () => setState(() => discussTag = null),
                      onSelect: (id) => setState(() => thread = id),
                      desk: widget.desk,
                    ),
                    Section.board => BoardScreen(
                      board: widget.board,
                      failure: widget.boardFailure,
                      offer: widget.offer,
                      onOpenQuestion: openQuestion,
                      desk: widget.boardDesk,
                    ),
                    Section.questions => QuestionsScreen(
                      questions: widget.questions,
                      failure: widget.questionsFailure,
                      offer: widget.offer,
                      drafts: drafts,
                      selected: selected,
                      onSelect: (id) => setState(() => selected = id),
                      onReact: react,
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
