import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'failures.dart';
import 'labels.dart';
import 'markdown_text.dart';

typedef Started = ({String? thread, DesignFailure? failure});
typedef SentItems = ({List<String> items, DesignFailure? failure});

abstract interface class DesignDesk {
  Future<Started> startThread(
    String first,
    String tags, {
    List<String> follows = const [],
  });
  Future<Started> openBigPicture();
  Future<DesignFailure?> rename(String thread, String title);
  Future<DesignFailure?> switchAgent(String thread, {required bool on});
  Future<DesignFailure?> accept(
    String proposal,
    RulingInput? edited, {
    bool replace = false,
    List<LabelsInput> labels = const [],
  });
  Future<DesignFailure?> putAside(String proposal);
  Future<DesignFailure?> say(String thread, String text);
  Future<DesignFailure?> close(String thread, {required bool reopen});
  Future<DesignFailure?> decide(String thread, RulingInput ruling);
  Future<DesignFailure?> edit(String decision, RulingInput ruling);
  Future<DesignFailure?> draft(String thread, DraftInput draft);
  Future<DesignFailure?> discard(String thread, String name);
  Future<SentItems> send(String thread);
  Future<DesignFailure?> moreContext(String question);
}

class DesignTexts {
  final Map<String, TextEditingController> _texts = {};

  TextEditingController of(String key) =>
      _texts.putIfAbsent(key, TextEditingController.new);

  String textOf(String key) => _texts[key]?.text ?? '';

  void clear(String prefix) {
    for (final entry in _texts.entries) {
      if (entry.key.startsWith(prefix)) {
        entry.value.clear();
      }
    }
  }

  void dispose() {
    for (final text in _texts.values) {
      text.dispose();
    }
  }
}

List<String> linesOf(String text) => [
  for (final line in text.split('\n'))
    if (line.trim().isNotEmpty) line.trim(),
];

String designFailureMessage(DesignFailure failure) {
  final field = failure.field ?? 'a field';
  final by = failure.by ?? 'someone';
  final named = failure.named ?? 'it';
  return switch (failure.problem) {
    DesignProblem.blank => 'Not sent: $field is empty.',
    DesignProblem.tooLong => 'Not sent: $field is too long.',
    DesignProblem.unreadable =>
      'Not sent: $field holds characters that cannot be kept.',
    DesignProblem.badName =>
      'Not sent: $field must be lowercase words joined by hyphens.',
    DesignProblem.threadGone => 'The server does not know this thread.',
    DesignProblem.closed =>
      '$by closed this thread. Reopen it to write in it again.',
    DesignProblem.decisionGone => 'The server does not know this decision.',
    DesignProblem.unknownDecision => 'This thread has no decision $named.',
    DesignProblem.draftSent =>
      '$named is on the board already and cannot change.',
    DesignProblem.noSuchDraft => 'This thread has no draft named $named.',
    DesignProblem.nothingToSend => 'Nothing is drafted to send yet.',
    DesignProblem.nameTaken =>
      'An item named $named is on the board. Rename the draft.',
    DesignProblem.unknownNeed =>
      'Nothing named $named is on the board or drafted here to finish first.',
    DesignProblem.questionGone => 'The server does not know this question.',
    DesignProblem.alreadyAnswered => '$by answered this question first.',
    DesignProblem.withdrawn =>
      '$by withdrew this question; it needs no answer.',
    DesignProblem.notFromAThread =>
      'The item of this question did not come from a design thread.',
    DesignProblem.onlyProposes =>
      '$by answers here as the designer, so it can only propose.',
    DesignProblem.proposalGone => 'The server does not know this proposal.',
    DesignProblem.proposalHandled => '$by already handled this proposal.',
    DesignProblem.contended =>
      'Others kept changing this thread; send it again.',
    DesignProblem.runtimeUnavailable =>
      'Plumage could not start its network runtime.',
    DesignProblem.serverUnreachable =>
      'The server cannot be reached; send it again once it can.',
    DesignProblem.boardUnavailable =>
      'The server cannot reach its board database; send it again later.',
    DesignProblem.serverMisbehaved =>
      'The server answered in a way this app does not understand.',
    DesignProblem.bigPicture =>
      'The big picture drafts no work. Start a feature thread from one of '
          'its decisions.',
    DesignProblem.replacesOtherDecision =>
      'Accepting it replaces drafts of other decisions: $named.',
    DesignProblem.noRepo =>
      'Nothing was accepted: $named names no repo. Give it one, or ask the '
          'designer to.',
    DesignProblem.repoNotAdded =>
      'Accepted, but the roost on this machine did not add $named. Add it '
          'with `plumage repo add`.',
  };
}

const agentReason =
    'A designer plume reads any repo of the roost and answers what you write here. It only '
    'proposes: you accept, edit or discard what it suggests.';

const nobodyAround =
    'No designer plume is running, so nobody will reply. Add one '
    'with `plumage spawn NAME --designer`, or resume a paused roost.';

String designingWords(ThreadDto thread) => switch (thread.designing) {
  DesigningKind.off => 'Design agent: off',
  DesigningKind.ready => 'Design agent: on',
  DesigningKind.writing =>
    'Design agent: ${thread.designingBy ?? 'a designer'} is writing a reply…',
  DesigningKind.waiting => 'Design agent: a designer will reply soon',
  DesigningKind.nobodyAround => 'Design agent: on, but nobody will reply',
};

class DesignScreen extends StatefulWidget {
  const DesignScreen({
    super.key,
    required this.design,
    required this.failure,
    required this.offer,
    required this.texts,
    required this.selected,
    required this.discussTag,
    required this.onDiscussStarted,
    required this.onSelect,
    required this.desk,
  });

  final DesignDto? design;
  final BoardFailure? failure;
  final StartOffer offer;
  final DesignTexts texts;
  final String? selected;
  final String? discussTag;
  final VoidCallback onDiscussStarted;
  final ValueChanged<String> onSelect;
  final DesignDesk desk;

  @override
  State<DesignScreen> createState() => _DesignScreenState();
}

class _DesignScreenState extends State<DesignScreen> {
  DesignFailure? refused;
  String? news;
  bool isBusy = false;
  bool showsPlan = false;
  bool isDiscussionPending = false;
  final Map<String, Map<String, Labels>> filed = {};

  @override
  void initState() {
    super.initState();
    openRequestedDiscussion();
  }

  @override
  void didUpdateWidget(DesignScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    openRequestedDiscussion();
  }

  void openRequestedDiscussion() {
    final tag = widget.discussTag;
    if (tag == null || isDiscussionPending) {
      return;
    }
    isDiscussionPending = true;
    widget.texts.of('new/tags').text = tag;
    widget.texts.of('new/say').text = 'About $tag: ';
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        isDiscussionPending = false;
        widget.onDiscussStarted();
        unawaited(startThread());
      }
    });
  }

  ThreadDto? get shown {
    final threads = widget.design?.threads ?? const <ThreadDto>[];
    for (final thread in threads) {
      if (thread.id == widget.selected) {
        return thread;
      }
    }
    return threads.firstOrNull;
  }

  Future<void> run(
    Future<DesignFailure?> Function() call, {
    String? done,
  }) async {
    setState(() {
      isBusy = true;
      refused = null;
      news = null;
    });
    final failure = await call();
    if (mounted) {
      setState(() {
        isBusy = false;
        refused = failure;
        news = failure == null ? done : null;
      });
    }
  }

  Future<void> openBigPicture() async {
    await run(() async {
      final opened = await widget.desk.openBigPicture();
      if (opened.thread case final thread?) {
        widget.onSelect(thread);
      }
      return opened.failure;
    });
  }

  Future<void> startThread({DecisionDto? following}) async {
    final texts = widget.texts;
    final follows = [if (following != null) following.id];
    final start = await showDialog<bool>(
      context: context,
      builder: (context) => FormDialog(
        title: following == null ? 'New thread' : 'New feature thread',
        action: 'Start the thread',
        intro: [
          if (following != null)
            'It follows ${following.id}: ${following.now.decided}',
          'Say what you want to work out, in your own words. A designer '
              'answers, and names and files the thread from the conversation; '
              'you can change what it records.',
        ].join('\n\n'),
        fields: [
          FieldSpec(
            'What do you want to work out?',
            texts.of('new/say'),
            lines: 5,
            autofocus: true,
          ),
        ],
      ),
    );
    if (start != true) {
      return;
    }
    await run(() async {
      final started = await widget.desk.startThread(
        texts.textOf('new/say'),
        texts.textOf('new/tags'),
        follows: follows,
      );
      final thread = started.thread;
      if (thread != null) {
        texts.clear('new/');
        widget.onSelect(thread);
      }
      return started.failure;
    });
  }

  Future<void> rename(ThreadDto thread, String title) async {
    if (title.trim().isEmpty || title.trim() == thread.title) {
      return;
    }
    await run(
      () => widget.desk.rename(thread.id, title.trim()),
      done: 'Renamed.',
    );
  }

  Future<RulingInput?> askRuling(
    String key,
    String title,
    String action,
  ) async {
    final texts = widget.texts;
    final go = await showDialog<bool>(
      context: context,
      builder: (context) => FormDialog(
        title: title,
        action: action,
        fields: [
          FieldSpec(
            'What was decided, in one line',
            texts.of('$key/decided'),
            autofocus: true,
          ),
          FieldSpec('Why', texts.of('$key/why'), lines: 3),
          FieldSpec(
            'What else was considered, one per line',
            texts.of('$key/considered'),
            lines: 3,
          ),
        ],
      ),
    );
    if (go != true) {
      return null;
    }
    return RulingInput(
      decided: texts.textOf('$key/decided'),
      why: texts.textOf('$key/why'),
      considered: linesOf(texts.textOf('$key/considered')),
    );
  }

  Future<void> recordDecision(ThreadDto thread) async {
    final key = 'decide/${thread.id}';
    final said = widget.texts.of('say/${thread.id}').text.trim();
    final decided = widget.texts.of('$key/decided');
    if (decided.text.isEmpty && !said.contains('\n')) {
      decided.text = said;
    }
    final ruling = await askRuling(key, 'Record a decision', 'Record it');
    if (ruling == null) {
      return;
    }
    await run(() async {
      final failure = await widget.desk.decide(thread.id, ruling);
      if (failure == null) {
        widget.texts.clear('$key/');
        if (widget.texts.textOf('say/${thread.id}').trim() ==
            ruling.decided.trim()) {
          widget.texts.clear('say/${thread.id}');
        }
      }
      return failure;
    }, done: 'Decision recorded.');
  }

  Future<void> editDecision(DecisionDto decision) async {
    final key = 'edit/${decision.id}';
    final texts = widget.texts;
    if (texts.textOf('$key/decided').isEmpty) {
      texts.of('$key/decided').text = decision.now.decided;
      texts.of('$key/why').text = decision.now.why;
      texts.of('$key/considered').text = decision.now.considered.join('\n');
    }
    final ruling = await askRuling(
      key,
      'Word ${decision.id} anew',
      'Keep the new wording',
    );
    if (ruling == null) {
      return;
    }
    await run(() async {
      final failure = await widget.desk.edit(decision.id, ruling);
      if (failure == null) {
        texts.clear('$key/');
      }
      return failure;
    }, done: 'The new wording holds; the earlier one stays visible.');
  }

  Future<void> draftWork(ThreadDto thread, {DraftDto? from}) async {
    final key = 'draft/${thread.id}';
    final texts = widget.texts;
    final decision = texts.of('$key/decision');
    if (from != null) {
      texts.of('$key/name').text = from.name;
      texts.of('$key/title').text = from.title;
      decision.text = from.decision;
      texts.of('$key/outcome').text = from.outcome;
      texts.of('$key/why').text = from.why ?? '';
      texts.of('$key/repo').text = from.repo ?? '';
      texts.of('$key/tags').text = from.tags.join(' ');
      texts.of('$key/checks').text = from.checks.join('\n');
      texts.of('$key/paths').text = from.paths.join('\n');
      texts.of('$key/out').text = from.outOfScope.join('\n');
      texts.of('$key/needs').text = from.needs.join(' ');
    }
    if (decision.text.isEmpty && thread.decisions.isNotEmpty) {
      decision.text = thread.decisions.last.id;
    }
    final go = await showDialog<bool>(
      context: context,
      builder: (context) => FormDialog(
        title: 'Draft work for the board',
        action: 'Keep the draft',
        fields: [
          FieldSpec(
            'Name on the board, such as token-rotation',
            texts.of('$key/name'),
            autofocus: true,
          ),
          FieldSpec('Title', texts.of('$key/title')),
          FieldSpec(
            'Decision it carries out: ${thread.decisions.map((one) => one.id).join(', ')}',
            decision,
          ),
          FieldSpec(
            'Outcome: what is true once it is done',
            texts.of('$key/outcome'),
            lines: 2,
          ),
          FieldSpec('Why it matters', texts.of('$key/why'), lines: 2),
          FieldSpec(
            'Repo; left empty, ${thread.repo ?? 'none'}',
            texts.of('$key/repo'),
          ),
          FieldSpec('Tags; left empty, the thread\'s', texts.of('$key/tags')),
          FieldSpec(
            'Checks, one per line; left empty, the repo\'s',
            texts.of('$key/checks'),
            lines: 2,
          ),
          FieldSpec(
            'Paths worth reading, one per line',
            texts.of('$key/paths'),
            lines: 2,
          ),
          FieldSpec(
            'Out of scope, one per line',
            texts.of('$key/out'),
            lines: 2,
          ),
          FieldSpec(
            'Needs: items or drafts to finish first',
            texts.of('$key/needs'),
          ),
        ],
      ),
    );
    if (go != true) {
      return;
    }
    final draft = DraftInput(
      name: texts.textOf('$key/name'),
      title: texts.textOf('$key/title'),
      decision: texts.textOf('$key/decision'),
      outcome: texts.textOf('$key/outcome'),
      why: texts.textOf('$key/why'),
      repo: texts.textOf('$key/repo'),
      tags: texts.textOf('$key/tags'),
      checks: linesOf(texts.textOf('$key/checks')),
      paths: linesOf(texts.textOf('$key/paths')),
      outOfScope: linesOf(texts.textOf('$key/out')),
      needs: texts.textOf('$key/needs'),
    );
    await run(() async {
      final failure = await widget.desk.draft(thread.id, draft);
      if (failure == null) {
        texts.clear('$key/');
      }
      return failure;
    }, done: 'Drafted ${draft.name}.');
  }

  Future<void> say(ThreadDto thread) async {
    final key = 'say/${thread.id}';
    final text = widget.texts.textOf(key);
    if (isBusy || text.trim().isEmpty) {
      return;
    }
    await run(() async {
      final failure = await widget.desk.say(thread.id, text);
      if (failure == null) {
        widget.texts.clear(key);
      }
      return failure;
    });
  }

  Future<void> send(ThreadDto thread) async {
    await run(() async {
      final sent = await widget.desk.send(thread.id);
      final failure = sent.failure;
      if (failure == null && mounted) {
        setState(() => showsPlan = true);
      }
      return failure;
    }, done: 'Sent to the board. Plumes can claim them now.');
  }

  Labels labelsOf(ThreadDto thread, ProposalDto proposal, DraftDto draft) =>
      filed[proposal.id]?[draft.name] ??
      Labels(
        repo: draft.repo ?? thread.repo,
        reads: draft.reads.isEmpty ? thread.reads : draft.reads,
        tags: draft.tags.isEmpty ? thread.tags : draft.tags,
      );

  void label(ProposalDto proposal, DraftDto draft, Labels labels) =>
      setState(() => (filed[proposal.id] ??= {})[draft.name] = labels);

  List<LabelsInput> labelsFor(ProposalDto proposal) => [
    for (final MapEntry(key: name, value: labels)
        in (filed[proposal.id] ?? const <String, Labels>{}).entries)
      LabelsInput(
        name: name,
        tags: labels.tags,
        repo: labels.repo ?? '',
        reads: labels.reads,
      ),
  ];

  Future<bool> confirmReplacing(DesignFailure failure) async {
    final colors = PlumageTheme.of(context);
    final go = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: colors.panel,
        title: Text(
          'Replace drafts of another decision?',
          style: TextStyle(color: colors.text, fontSize: 18),
        ),
        content: Text(
          'Accepting puts this proposal on the board in place of drafts that '
          'carry out other decisions: ${failure.named ?? 'some drafts'}. '
          'Those drafts will not go on the board.',
          style: TextStyle(color: colors.text2),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Keep them'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: const Text('Replace them'),
          ),
        ],
      ),
    );
    return go == true;
  }

  Future<void> accept(ProposalDto proposal, {required bool edits}) async {
    RulingInput? edited;
    if (edits) {
      final key = 'accept/${proposal.id}';
      final texts = widget.texts;
      if (texts.textOf('$key/decided').isEmpty) {
        texts.of('$key/decided').text = proposal.decided ?? '';
        texts.of('$key/why').text = proposal.why ?? '';
        texts.of('$key/considered').text = proposal.considered.join('\n');
      }
      edited = await askRuling(
        key,
        'Edit what ${proposal.by} proposed',
        'Accept as edited',
      );
      if (edited == null) {
        return;
      }
    }
    final labels = labelsFor(proposal);
    final count = proposal.drafts.length;
    final done = switch (count) {
      0 => 'Accepted. The decision is yours.',
      1 => 'Accepted. The decision is yours and its item is on the board.',
      _ =>
        'Accepted. The decision is yours and its $count items are on the '
            'board.',
    };
    await run(() async {
      final failure = await widget.desk.accept(
        proposal.id,
        edited,
        labels: labels,
      );
      if (failure?.problem != DesignProblem.replacesOtherDecision ||
          !mounted ||
          !await confirmReplacing(failure!)) {
        return failure;
      }
      return widget.desk.accept(
        proposal.id,
        edited,
        replace: true,
        labels: labels,
      );
    }, done: done);
    if (refused == null && mounted) {
      setState(() => filed.remove(proposal.id));
    }
  }

  Future<void> askForMore(QuestionDto question) => run(
    () => widget.desk.moreContext(question.id),
    done: 'Asked for more context. A plume explains ${question.id} here next.',
  );

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final thread = shown;
    final design = widget.design;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (BoardNotice.isNeeded(widget.failure, widget.offer))
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 0),
            child: BoardNotice(failure: widget.failure, offer: widget.offer),
          ),
        Expanded(
          child: LayoutBuilder(
            builder: (context, space) {
              final isWide = space.maxWidth >= 1000;
              final list = SizedBox(
                width: space.maxWidth < 900 ? 220 : 280,
                child: ThreadList(
                  design: design,
                  shown: thread?.id,
                  onSelect: widget.onSelect,
                  onStart: isBusy ? null : () => unawaited(startThread()),
                  onBigPicture: isBusy
                      ? null
                      : () => unawaited(openBigPicture()),
                ),
              );
              if (thread == null) {
                return Row(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    list,
                    VerticalDivider(width: 1, color: colors.line),
                    Expanded(
                      child: Center(
                        child: Text(
                          design == null
                              ? (widget.failure == null
                                    ? 'Loading the threads…'
                                    : '')
                              : 'Start a thread to work out what to build.',
                          style: TextStyle(color: colors.textMuted),
                        ),
                      ),
                    ),
                  ],
                );
              }
              final plan = PlanPanel(
                thread: thread,
                isBusy: isBusy,
                onDraft: () => unawaited(draftWork(thread)),
                onRedraft: (draft) => unawaited(draftWork(thread, from: draft)),
                onDiscard: (draft) => unawaited(
                  run(() => widget.desk.discard(thread.id, draft.name)),
                ),
                onSend: () => unawaited(send(thread)),
                onAccept: (proposal, edits) =>
                    unawaited(accept(proposal, edits: edits)),
                onPutAside: (proposal) =>
                    unawaited(run(() => widget.desk.putAside(proposal.id))),
              );
              final talk = Conversation(
                key: ValueKey(thread.id),
                thread: thread,
                text: widget.texts.of('say/${thread.id}'),
                isBusy: isBusy,
                refused: refused,
                news: news,
                onSay: () => unawaited(say(thread)),
                onDecide: () => unawaited(recordDecision(thread)),
                onEdit: (decision) => unawaited(editDecision(decision)),
                onFollow: (decision) =>
                    unawaited(startThread(following: decision)),
                onMoreContext: (question) => unawaited(askForMore(question)),
                onClose: (reopen) => unawaited(
                  run(() => widget.desk.close(thread.id, reopen: reopen)),
                ),
                onRename: (title) => unawaited(rename(thread, title)),
                labelsOf: (proposal, draft) =>
                    labelsOf(thread, proposal, draft),
                onLabel: label,
                onSwitch: (on) => unawaited(
                  run(() => widget.desk.switchAgent(thread.id, on: on)),
                ),
                onAccept: (proposal, edits) =>
                    unawaited(accept(proposal, edits: edits)),
                onPutAside: (proposal) =>
                    unawaited(run(() => widget.desk.putAside(proposal.id))),
              );
              return Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  list,
                  VerticalDivider(width: 1, color: colors.line),
                  if (isWide) ...[
                    Expanded(child: talk),
                    SizedBox(width: 320, child: plan),
                  ] else
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Padding(
                            padding: const EdgeInsets.fromLTRB(16, 10, 16, 0),
                            child: SegmentedButton<bool>(
                              segments: [
                                const ButtonSegment(
                                  value: false,
                                  label: Text('Conversation'),
                                ),
                                ButtonSegment(
                                  value: true,
                                  label: Text(
                                    thread.openProposals.isEmpty
                                        ? 'Plan (${thread.drafts.length} drafts)'
                                        : 'Plan (${thread.openProposals.length} proposed)',
                                  ),
                                ),
                              ],
                              selected: {showsPlan},
                              showSelectedIcon: false,
                              onSelectionChanged: (chosen) =>
                                  setState(() => showsPlan = chosen.first),
                            ),
                          ),
                          Expanded(child: showsPlan ? plan : talk),
                        ],
                      ),
                    ),
                ],
              );
            },
          ),
        ),
      ],
    );
  }
}

class FieldSpec {
  const FieldSpec(
    this.label,
    this.text, {
    this.lines = 1,
    this.autofocus = false,
  });

  final String label;
  final TextEditingController text;
  final int lines;
  final bool autofocus;
}

class FormDialog extends StatelessWidget {
  const FormDialog({
    super.key,
    required this.title,
    required this.action,
    required this.fields,
    this.intro,
  });

  final String title;
  final String action;
  final List<FieldSpec> fields;
  final String? intro;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    void done() => Navigator.of(context).pop(true);
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.enter, control: true): done,
        const SingleActivator(LogicalKeyboardKey.enter, meta: true): done,
      },
      child: AlertDialog(
        backgroundColor: colors.panel,
        title: Text(title, style: TextStyle(color: colors.text, fontSize: 18)),
        content: SizedBox(
          width: 520,
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (intro case final intro?) ...[
                  Text(intro, style: TextStyle(color: colors.text2)),
                  const SizedBox(height: 12),
                ],
                for (final field in fields)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 12),
                    child: TextField(
                      controller: field.text,
                      autofocus: field.autofocus,
                      minLines: field.lines,
                      maxLines: field.lines == 1 ? 1 : field.lines + 4,
                      style: TextStyle(color: colors.text, fontSize: 14),
                      decoration: InputDecoration(
                        labelText: field.label,
                        labelStyle: TextStyle(color: colors.textMuted),
                        filled: true,
                        fillColor: colors.raised,
                        border: const OutlineInputBorder(),
                      ),
                    ),
                  ),
                Text(
                  'Ctrl+Enter keeps it. What you typed stays here if you cancel.',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(onPressed: done, child: Text(action)),
        ],
      ),
    );
  }
}

class ThreadList extends StatelessWidget {
  const ThreadList({
    super.key,
    required this.design,
    required this.shown,
    required this.onSelect,
    required this.onStart,
    required this.onBigPicture,
  });

  final DesignDto? design;
  final String? shown;
  final ValueChanged<String> onSelect;
  final VoidCallback? onStart;
  final VoidCallback? onBigPicture;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final listed = design?.threads ?? const <ThreadDto>[];
    final threads = [
      for (final thread in listed)
        if (thread.bigPicture) thread,
      for (final thread in listed)
        if (!thread.bigPicture) thread,
    ];
    final hasBigPicture = threads.any((thread) => thread.bigPicture);
    final asked = [
      for (final thread in threads)
        for (final question in thread.openQuestions) (thread, question),
    ];
    return ListView(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 20),
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(8, 0, 4, 12),
          child: Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: [
              Semantics(
                header: true,
                child: Text(
                  'Design',
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 22,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              OutlinedButton(
                onPressed: onStart,
                child: const Text('New thread'),
              ),
            ],
          ),
        ),
        if (!hasBigPicture)
          Padding(
            padding: const EdgeInsets.fromLTRB(4, 0, 4, 8),
            child: TextButton(
              onPressed: onBigPicture,
              child: const Text('Open the big picture'),
            ),
          ),
        for (final thread in threads)
          ThreadRow(
            thread: thread,
            isShown: thread.id == shown,
            onTap: () => onSelect(thread.id),
          ),
        if (asked.isNotEmpty) ...[
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 20, 12, 6),
            child: Semantics(
              header: true,
              child: Text(
                'From the swarm',
                style: TextStyle(
                  color: colors.textMuted,
                  fontSize: 13,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ),
          for (final (thread, question) in asked)
            Padding(
              padding: const EdgeInsets.only(bottom: 6),
              child: Material(
                color: colors.attention.withValues(alpha: 0.1),
                shape: RoundedRectangleBorder(
                  side: BorderSide(
                    color: colors.attention.withValues(alpha: 0.4),
                  ),
                  borderRadius: BorderRadius.circular(12),
                ),
                clipBehavior: Clip.antiAlias,
                child: InkWell(
                  onTap: () => onSelect(thread.id),
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const QuestionMark(label: 'Open question'),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                question.statement.question,
                                maxLines: 3,
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                  color: colors.text,
                                  fontSize: 14,
                                ),
                              ),
                              const SizedBox(height: 4),
                              Text(
                                '${question.plume}, ${question.age}',
                                style: TextStyle(
                                  color: colors.textMuted,
                                  fontSize: 12,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
        ],
      ],
    );
  }
}

class ThreadRow extends StatelessWidget {
  const ThreadRow({
    super.key,
    required this.thread,
    required this.isShown,
    required this.onTap,
  });

  final ThreadDto thread;
  final bool isShown;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = thread.closedBy == null;
    return Semantics(
      button: true,
      selected: isShown,
      child: Material(
        color: isShown ? colors.raised : Colors.transparent,
        borderRadius: BorderRadius.circular(12),
        child: InkWell(
          borderRadius: BorderRadius.circular(12),
          focusColor: colors.accent.withValues(alpha: 0.25),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Container(
                    width: 8,
                    height: 8,
                    decoration: BoxDecoration(
                      color: isOpen ? colors.work : colors.textMuted,
                      shape: BoxShape.circle,
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        thread.title,
                        style: TextStyle(
                          color: isOpen ? colors.text : colors.textMuted,
                          fontSize: 14,
                          fontWeight: isShown
                              ? FontWeight.w600
                              : FontWeight.w500,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        thread.bigPicture
                            ? 'Big picture · ${thread.summary}'
                            : thread.summary,
                        style: TextStyle(color: colors.textMuted, fontSize: 12),
                      ),
                      if (thread.openQuestions.isNotEmpty)
                        Container(
                          key: Key('waiting-${thread.id}'),
                          margin: const EdgeInsets.only(top: 4),
                          padding: const EdgeInsets.symmetric(
                            horizontal: 8,
                            vertical: 2,
                          ),
                          decoration: BoxDecoration(
                            color: colors.attention.withValues(alpha: 0.15),
                            borderRadius: BorderRadius.circular(10),
                          ),
                          child: Text(
                            waitingCount(thread.openQuestions.length),
                            style: TextStyle(
                              color: colors.attention,
                              fontSize: 12,
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class Conversation extends StatelessWidget {
  const Conversation({
    super.key,
    required this.thread,
    required this.text,
    required this.isBusy,
    required this.refused,
    required this.news,
    required this.onSay,
    required this.onDecide,
    required this.onEdit,
    required this.onFollow,
    required this.onMoreContext,
    required this.onClose,
    required this.onRename,
    required this.labelsOf,
    required this.onLabel,
    required this.onSwitch,
    required this.onAccept,
    required this.onPutAside,
  });

  final ThreadDto thread;
  final TextEditingController text;
  final bool isBusy;
  final DesignFailure? refused;
  final String? news;
  final VoidCallback onSay;
  final VoidCallback onDecide;
  final ValueChanged<DecisionDto> onEdit;
  final ValueChanged<DecisionDto> onFollow;
  final ValueChanged<QuestionDto> onMoreContext;
  final ValueChanged<bool> onClose;
  final ValueChanged<String> onRename;
  final Labels Function(ProposalDto proposal, DraftDto draft) labelsOf;
  final void Function(ProposalDto proposal, DraftDto draft, Labels labels)
  onLabel;
  final ValueChanged<bool> onSwitch;
  final void Function(ProposalDto proposal, bool edits) onAccept;
  final ValueChanged<ProposalDto> onPutAside;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = thread.closedBy == null;
    final problem = refused;
    final told = news;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsets.fromLTRB(28, 20, 20, 14),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: colors.line)),
          ),
          child: Wrap(
            spacing: 10,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              ThreadTitle(
                key: ValueKey('title ${thread.id} ${thread.title}'),
                title: thread.title,
                onRename: isOpen && !thread.bigPicture && !isBusy
                    ? onRename
                    : null,
              ),
              if (thread.untitled)
                Text(
                  'untitled: the designer names it',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              if (thread.bigPicture)
                Text(
                  'big picture: decisions across features; start a feature '
                  'thread from one',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              if (thread.follows.isNotEmpty)
                Text(
                  'follows ${thread.follows.join(', ')}',
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              Text(
                isOpen
                    ? 'started by ${thread.startedBy}'
                    : 'closed by ${thread.closedBy}',
                style: TextStyle(color: colors.textMuted, fontSize: 12),
              ),
              TextButton(
                onPressed: isBusy ? null : () => onClose(!isOpen),
                child: Text(isOpen ? 'Close thread' : 'Reopen thread'),
              ),
            ],
          ),
        ),
        Expanded(
          child: ListView(
            reverse: true,
            padding: const EdgeInsets.fromLTRB(28, 20, 28, 20),
            children: [
              if (isOpen && thread.designing == DesigningKind.nobodyAround)
                Padding(
                  padding: const EdgeInsets.only(top: 16),
                  child: Semantics(
                    liveRegion: true,
                    child: Text(
                      nobodyAround,
                      style: TextStyle(color: colors.attention, fontSize: 13),
                    ),
                  ),
                ),
              for (final entry in thread.entries.reversed)
                Padding(
                  padding: const EdgeInsets.only(top: 16),
                  child: switch (entry.kind) {
                    EntryKind.message => MessageBubble(message: entry.message!),
                    EntryKind.decision => DecisionCard(
                      decision: entry.decision!,
                      onEdit: isBusy ? null : () => onEdit(entry.decision!),
                      onFollow: !thread.bigPicture || isBusy
                          ? null
                          : () => onFollow(entry.decision!),
                    ),
                    EntryKind.question => QuestionMessage(
                      question: entry.question!,
                      onMoreContext: isBusy || !isOpen
                          ? null
                          : () => onMoreContext(entry.question!),
                    ),
                    EntryKind.proposal => ProposalCard(
                      proposal: entry.proposal!,
                      labelsOf: (draft) => labelsOf(entry.proposal!, draft),
                      onLabel: isBusy || !isOpen
                          ? null
                          : (draft, labels) =>
                                onLabel(entry.proposal!, draft, labels),
                      onAccept: isBusy || !isOpen
                          ? null
                          : (edits) => onAccept(entry.proposal!, edits),
                      onPutAside: isBusy || !isOpen
                          ? null
                          : () => onPutAside(entry.proposal!),
                    ),
                  },
                ),
              if (thread.entries.isEmpty)
                Text(
                  'Nothing said yet. Say what you want to work out.',
                  style: TextStyle(color: colors.textMuted),
                ),
            ],
          ),
        ),
        if (problem != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(28, 0, 28, 10),
            child: FailureBanner(message: designFailureMessage(problem)),
          ),
        if (told != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(28, 0, 28, 10),
            child: Semantics(
              liveRegion: true,
              child: Text(
                told,
                style: TextStyle(color: colors.done, fontSize: 13),
              ),
            ),
          ),
        if (isOpen)
          Composer(
            text: text,
            thread: thread,
            isBusy: isBusy,
            onSay: onSay,
            onDecide: onDecide,
            onSwitch: onSwitch,
          )
        else
          Padding(
            padding: const EdgeInsets.fromLTRB(28, 0, 28, 20),
            child: Text(
              'This thread is closed. Its decisions can still be worded anew.',
              style: TextStyle(color: colors.textMuted),
            ),
          ),
      ],
    );
  }
}

class Composer extends StatelessWidget {
  const Composer({
    super.key,
    required this.text,
    required this.thread,
    required this.isBusy,
    required this.onSay,
    required this.onDecide,
    required this.onSwitch,
  });

  final TextEditingController text;
  final ThreadDto thread;
  final bool isBusy;
  final VoidCallback onSay;
  final VoidCallback onDecide;
  final ValueChanged<bool> onSwitch;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    void sendUnlessComposing() {
      if (text.value.composing.isValid && !text.value.composing.isCollapsed) {
        return;
      }
      if (isBusy || text.text.trim().isEmpty) {
        return;
      }
      onSay();
    }

    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.enter): sendUnlessComposing,
        const SingleActivator(LogicalKeyboardKey.numpadEnter):
            sendUnlessComposing,
        const SingleActivator(LogicalKeyboardKey.enter, control: true):
            sendUnlessComposing,
        const SingleActivator(LogicalKeyboardKey.enter, meta: true):
            sendUnlessComposing,
      },
      child: Container(
        margin: const EdgeInsets.fromLTRB(28, 0, 28, 20),
        padding: const EdgeInsets.fromLTRB(14, 10, 14, 12),
        decoration: BoxDecoration(
          color: colors.panel,
          border: Border.all(color: colors.line),
          borderRadius: BorderRadius.circular(16),
        ),
        child: ListenableBuilder(
          listenable: text,
          builder: (context, _) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TextField(
                controller: text,
                readOnly: isBusy,
                minLines: 2,
                maxLines: 6,
                style: TextStyle(color: colors.text, fontSize: 15),
                decoration: InputDecoration(
                  hintText: thread.openQuestions.isEmpty
                      ? 'Think out loud, ask about a trade-off, or state a decision'
                      : waitingHere(thread.openQuestions.length),
                  hintStyle: TextStyle(color: colors.textMuted),
                  border: InputBorder.none,
                ),
              ),
              Text(
                'Enter sends. Shift+Enter adds a line.',
                style: TextStyle(color: colors.textMuted, fontSize: 12),
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 12,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                alignment: WrapAlignment.spaceBetween,
                children: [
                  Tooltip(
                    message: agentReason,
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Switch(
                          value: thread.designAgent,
                          onChanged: isBusy ? null : onSwitch,
                        ),
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            designingWords(thread),
                            style: TextStyle(
                              color: colors.textMuted,
                              fontSize: 13,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      OutlinedButton(
                        onPressed: isBusy ? null : onDecide,
                        child: const Text('Record a decision'),
                      ),
                      const SizedBox(width: 10),
                      FilledButton(
                        onPressed: isBusy || text.text.trim().isEmpty
                            ? null
                            : onSay,
                        child: Text(isBusy ? 'Sending…' : 'Send'),
                      ),
                    ],
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class MessageBubble extends StatelessWidget {
  const MessageBubble({super.key, required this.message});

  final MessageDto message;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isDesigner = message.designer;
    return Align(
      alignment: isDesigner ? Alignment.centerLeft : Alignment.centerRight,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 560),
        child: Column(
          crossAxisAlignment: isDesigner
              ? CrossAxisAlignment.start
              : CrossAxisAlignment.end,
          children: [
            Text(
              isDesigner
                  ? '${message.by}, designer plume, ${message.age}'
                  : '${message.by}, ${message.age}',
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
            const SizedBox(height: 4),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
              decoration: BoxDecoration(
                color: isDesigner ? colors.panel : colors.raised,
                border: isDesigner ? Border.all(color: colors.line) : null,
                borderRadius: BorderRadius.only(
                  topLeft: const Radius.circular(18),
                  topRight: const Radius.circular(18),
                  bottomLeft: Radius.circular(isDesigner ? 6 : 18),
                  bottomRight: Radius.circular(isDesigner ? 18 : 6),
                ),
              ),
              child: MarkdownText(
                message.text,
                style: TextStyle(color: colors.text, fontSize: 15, height: 1.5),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

String rulingWords(WordingDto wording) =>
    reasonWords(wording.why, wording.considered);

String reasonWords(String? why, List<String> considered) {
  String sentence(String text) {
    final trimmed = text.trim();
    return trimmed.endsWith('.') ? trimmed : '$trimmed.';
  }

  return [
    if (why != null && why.trim().isNotEmpty) 'Why: ${sentence(why)}',
    if (considered.isNotEmpty)
      'Also considered: ${sentence(considered.map((one) => one.trim().replaceFirst(RegExp(r'\.$'), '')).join('; '))}',
  ].join(' ');
}

class DecisionCard extends StatelessWidget {
  const DecisionCard({
    super.key,
    required this.decision,
    required this.onEdit,
    this.onFollow,
  });

  final DecisionDto decision;
  final VoidCallback? onEdit;
  final VoidCallback? onFollow;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final wording = decision.now;
    return Container(
      padding: const EdgeInsets.fromLTRB(18, 14, 14, 14),
      decoration: BoxDecoration(
        color: colors.decision.withValues(alpha: 0.09),
        border: Border.all(color: colors.decision.withValues(alpha: 0.45)),
        borderRadius: BorderRadius.circular(16),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Padding(
            padding: EdgeInsets.only(top: 3),
            child: DecisionMark(label: 'Decision'),
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                MarkdownText(
                  'Decision recorded: ${wording.decided}',
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 15,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 6),
                MarkdownText(
                  rulingWords(wording),
                  style: TextStyle(
                    color: colors.text2,
                    fontSize: 14,
                    height: 1.5,
                  ),
                ),
                const SizedBox(height: 6),
                Text(
                  [
                    '${decision.id}, ${decision.firstBy} ${decision.firstAge}',
                    if (decision.earlier.isNotEmpty)
                      'worded anew by ${wording.by} ${wording.age}',
                    if (decision.answers case final question?)
                      'answers $question',
                  ].join(', '),
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
                for (final earlier in decision.earlier) ...[
                  const SizedBox(height: 6),
                  Text(
                    'Earlier wording, ${earlier.by} ${earlier.age}: ${earlier.decided}. ${rulingWords(earlier)}',
                    style: TextStyle(
                      color: colors.textMuted,
                      fontSize: 12,
                      decoration: TextDecoration.lineThrough,
                    ),
                  ),
                ],
              ],
            ),
          ),
          Column(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              OutlinedButton(onPressed: onEdit, child: const Text('Edit')),
              if (onFollow case final follow?) ...[
                const SizedBox(height: 6),
                TextButton(
                  onPressed: follow,
                  child: const Text('Start a feature from this'),
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

class ProposalCard extends StatelessWidget {
  const ProposalCard({
    super.key,
    required this.proposal,
    required this.onAccept,
    required this.onPutAside,
    this.isCompact = false,
    this.labelsOf,
    this.onLabel,
  });

  final ProposalDto proposal;
  final ValueChanged<bool>? onAccept;
  final VoidCallback? onPutAside;
  final bool isCompact;
  final Labels Function(DraftDto draft)? labelsOf;
  final void Function(DraftDto draft, Labels labels)? onLabel;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = proposal.handledBy == null;
    final accept = onAccept;
    final fate = switch (proposal.handledBy) {
      null => 'waits for you',
      final by when proposal.accepted => 'accepted by $by',
      final by => 'put aside by $by',
    };
    return Container(
      padding: const EdgeInsets.fromLTRB(18, 14, 14, 14),
      decoration: BoxDecoration(
        color: isOpen ? colors.decision.withValues(alpha: 0.05) : colors.panel,
        border: Border.all(
          color: isOpen ? colors.decision.withValues(alpha: 0.45) : colors.line,
        ),
        borderRadius: BorderRadius.circular(16),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Padding(
                padding: EdgeInsets.only(top: 3),
                child: ProposalMark(label: 'Proposed'),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Proposed by ${proposal.by}, ${proposal.age} · $fate',
                      style: TextStyle(color: colors.textMuted, fontSize: 12),
                    ),
                    if (proposal.decided case final decided?) ...[
                      const SizedBox(height: 6),
                      MarkdownText(
                        'Decide: $decided',
                        style: TextStyle(
                          color: colors.text,
                          fontSize: 15,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      if (!isCompact) ...[
                        const SizedBox(height: 4),
                        MarkdownText(
                          reasonWords(proposal.why, proposal.considered),
                          style: TextStyle(
                            color: colors.text2,
                            fontSize: 14,
                            height: 1.5,
                          ),
                        ),
                      ],
                    ],
                    for (final draft in proposal.drafts) ...[
                      const SizedBox(height: 6),
                      MarkdownText(
                        isCompact
                            ? 'Work: ${draft.name}'
                            : 'Work: ${draft.name}, ${draft.outcome}',
                        style: TextStyle(color: colors.text2, fontSize: 13),
                      ),
                      if (labelsOf case final labelsOf? when !isCompact)
                        Padding(
                          padding: const EdgeInsets.only(left: 12, top: 2),
                          child: LabelsView(
                            key: ValueKey('labels ${draft.name}'),
                            foundBy: proposal.by,
                            labels: labelsOf(draft),
                            onChanged: switch (onLabel) {
                              final onLabel? when isOpen => (labels) => onLabel(
                                draft,
                                labels,
                              ),
                              _ => null,
                            },
                          ),
                        ),
                    ],
                    for (final split in proposal.threads) ...[
                      const SizedBox(height: 6),
                      MarkdownText(
                        isCompact
                            ? 'Feature thread: ${split.title}'
                            : 'Feature thread: ${split.title}, ${split.about}',
                        style: TextStyle(color: colors.text2, fontSize: 13),
                      ),
                    ],
                    for (final repo in proposal.repos) ...[
                      const SizedBox(height: 6),
                      SelectableText(
                        isCompact
                            ? 'Add repo: ${repo.name}'
                            : 'Add repo: ${repo.name}, from ${repo.remote}',
                        style: TextStyle(color: colors.text2, fontSize: 13),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
          if (proposal.refusal case final refusal? when isOpen) ...[
            const SizedBox(height: 10),
            Semantics(
              liveRegion: true,
              child: Text(
                'Not accepted when ${proposal.refusedBy ?? 'someone'} tried: '
                '$refusal. Nothing went on the board; the designer is told and '
                'can revise it.',
                style: TextStyle(color: colors.attention, fontSize: 13),
              ),
            ),
          ],
          if (isOpen && accept != null) ...[
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 6,
              alignment: WrapAlignment.end,
              children: [
                TextButton(onPressed: onPutAside, child: const Text('Discard')),
                if (proposal.decided != null)
                  OutlinedButton(
                    onPressed: () => accept(true),
                    child: const Text('Edit'),
                  ),
                FilledButton(
                  onPressed: () => accept(false),
                  child: Text(acceptWords(proposal.drafts.length)),
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

String acceptWords(int drafts) => switch (drafts) {
  0 => 'Accept',
  1 => 'Accept and send 1 item',
  _ => 'Accept and send $drafts items',
};

String waitingHere(int count) => count == 1
    ? 'Answer the waiting question in your own words'
    : 'Answer any of the $count waiting questions in your own words';

String waitingCount(int count) =>
    count == 1 ? '1 question waits' : '$count questions wait';

class QuestionMessage extends StatelessWidget {
  const QuestionMessage({
    super.key,
    required this.question,
    required this.onMoreContext,
  });

  final QuestionDto question;
  final VoidCallback? onMoreContext;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = question.stage == QuestionStage.awaitsPerson;
    final more = onMoreContext;
    final last = question.turns.lastOrNull;
    final settledBy = switch (last?.kind) {
      TurnKind.answered =>
        '${last?.by} answered ${last?.age}: ${last?.words ?? ''}',
      TurnKind.withdrawn =>
        '${last?.by} withdrew it ${last?.age}: ${last?.words ?? ''}',
      TurnKind.asked ||
      TurnKind.explained ||
      TurnKind.moreWanted ||
      null => null,
    };
    final statement = question.statement;
    return Align(
      alignment: Alignment.centerLeft,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 560),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              '${question.plume} asks about ${question.item}, ${question.age}',
              style: TextStyle(color: colors.textMuted, fontSize: 12),
            ),
            const SizedBox(height: 4),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
              decoration: BoxDecoration(
                color: isOpen
                    ? colors.attention.withValues(alpha: 0.09)
                    : colors.panel,
                border: Border.all(
                  color: isOpen
                      ? colors.attention.withValues(alpha: 0.45)
                      : colors.line,
                ),
                borderRadius: const BorderRadius.only(
                  topLeft: Radius.circular(18),
                  topRight: Radius.circular(18),
                  bottomLeft: Radius.circular(6),
                  bottomRight: Radius.circular(18),
                ),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  MarkdownText(
                    statement.question,
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 15,
                      height: 1.5,
                    ),
                  ),
                  const SizedBox(height: 6),
                  MarkdownText(
                    statement.whyItMatters,
                    style: TextStyle(color: colors.text2, fontSize: 14),
                  ),
                  const SizedBox(height: 4),
                  MarkdownText(
                    statement.facts,
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  ),
                  for (final choice in statement.choices)
                    Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: MarkdownText(
                        '${choice.text}: ${choice.leadsTo}',
                        style: TextStyle(color: colors.text2, fontSize: 13),
                      ),
                    ),
                  if (question.awaitedPlume case final awaited?)
                    Padding(
                      padding: const EdgeInsets.only(top: 6),
                      child: Text(
                        awaited,
                        style: TextStyle(color: colors.textMuted, fontSize: 13),
                      ),
                    ),
                  if (settledBy != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 6),
                      child: MarkdownText(
                        settledBy,
                        style: TextStyle(color: colors.done, fontSize: 13),
                      ),
                    ),
                ],
              ),
            ),
            if (isOpen && more != null)
              TextButton(
                onPressed: more,
                child: const Text('Ask for more context'),
              ),
          ],
        ),
      ),
    );
  }
}

class PlanPanel extends StatelessWidget {
  const PlanPanel({
    super.key,
    required this.thread,
    required this.isBusy,
    required this.onDraft,
    required this.onRedraft,
    required this.onDiscard,
    required this.onSend,
    required this.onAccept,
    required this.onPutAside,
  });

  final ThreadDto thread;
  final bool isBusy;
  final VoidCallback onDraft;
  final ValueChanged<DraftDto> onRedraft;
  final ValueChanged<DraftDto> onDiscard;
  final VoidCallback onSend;
  final void Function(ProposalDto proposal, bool edits) onAccept;
  final ValueChanged<ProposalDto> onPutAside;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final isOpen = thread.closedBy == null;
    final drafts = thread.drafts;
    Widget heading(String text) => Padding(
      padding: const EdgeInsets.only(top: 20, bottom: 8),
      child: Semantics(
        header: true,
        child: Text(
          text,
          style: TextStyle(
            color: colors.textMuted,
            fontSize: 13,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
    Widget step(Widget mark, String text, String below, {Color? color}) =>
        Padding(
          padding: const EdgeInsets.only(bottom: 14),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Padding(padding: const EdgeInsets.only(top: 2), child: mark),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      text,
                      style: TextStyle(
                        color: color ?? colors.text,
                        fontSize: 14,
                        fontWeight: FontWeight.w500,
                      ),
                    ),
                    Text(
                      below,
                      style: TextStyle(color: colors.textMuted, fontSize: 12),
                    ),
                  ],
                ),
              ),
            ],
          ),
        );
    return Container(
      color: colors.panel,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: ListView(
              padding: const EdgeInsets.all(20),
              children: [
                Semantics(
                  header: true,
                  child: Text(
                    'Plan',
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 18,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'What this thread has decided, and the work it creates',
                  style: TextStyle(color: colors.textMuted, fontSize: 13),
                ),
                const SizedBox(height: 16),
                for (final decision in thread.decisions)
                  step(
                    const DecisionMark(label: 'Decision'),
                    decision.now.decided,
                    '${decision.id}, ${decision.now.age}',
                  ),
                for (final question in thread.openQuestions)
                  step(
                    const QuestionMark(label: 'Open question'),
                    question.statement.question,
                    'Open question',
                    color: colors.attention,
                  ),
                if (thread.decisions.isEmpty && thread.openQuestions.isEmpty)
                  Text(
                    'Nothing decided yet. Work is drafted from a decision.',
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  ),
                if (thread.openProposals.isNotEmpty) ...[
                  heading('Proposed by the designer'),
                  for (final proposal in thread.openProposals)
                    Padding(
                      padding: const EdgeInsets.only(bottom: 10),
                      child: ProposalCard(
                        proposal: proposal,
                        isCompact: true,
                        onAccept: isBusy || !isOpen
                            ? null
                            : (edits) => onAccept(proposal, edits),
                        onPutAside: isBusy || !isOpen
                            ? null
                            : () => onPutAside(proposal),
                      ),
                    ),
                ],
                if (thread.bigPicture) ...[
                  heading('Features'),
                  Text(
                    'The big picture drafts no work. Start a feature thread '
                    'from a decision, or accept one the designer proposes.',
                    style: TextStyle(color: colors.textMuted, fontSize: 13),
                  ),
                ] else
                  heading('New work for the board'),
                for (final draft in drafts)
                  DraftRow(
                    draft: draft,
                    onEdit: isBusy || !isOpen ? null : () => onRedraft(draft),
                    onDiscard: isBusy || !isOpen
                        ? null
                        : () => onDiscard(draft),
                  ),
                if (isOpen && !thread.bigPicture)
                  Align(
                    alignment: Alignment.centerLeft,
                    child: TextButton(
                      onPressed: isBusy || thread.decisions.isEmpty
                          ? null
                          : onDraft,
                      child: Text(
                        thread.decisions.isEmpty
                            ? 'Record a decision to draft work'
                            : 'Draft work',
                      ),
                    ),
                  ),
                if (thread.sent.isNotEmpty) ...[
                  heading('On the board'),
                  for (final sent in thread.sent)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 6),
                      child: Row(
                        children: [
                          const KindMark(
                            shape: MarkShape.filledSquare,
                            label: 'Work item',
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Text(
                              sent.draft.name,
                              style: TextStyle(
                                color: colors.text2,
                                fontSize: 14,
                              ),
                            ),
                          ),
                          Text(
                            sent.age,
                            style: TextStyle(
                              color: colors.textMuted,
                              fontSize: 12,
                            ),
                          ),
                        ],
                      ),
                    ),
                ],
              ],
            ),
          ),
          if (!thread.bigPicture)
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 0, 20, 20),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  FilledButton(
                    onPressed: isBusy || drafts.isEmpty || !isOpen
                        ? null
                        : onSend,
                    style: FilledButton.styleFrom(
                      minimumSize: const Size(0, 42),
                    ),
                    child: Text(switch (drafts.length) {
                      0 => 'Nothing to send yet',
                      1 => 'Send 1 item to the board',
                      final many => 'Send $many items to the board',
                    }),
                  ),
                  const SizedBox(height: 8),
                  Text(
                    'For drafts you wrote here. Accepting a proposal sends '
                    'its own. All go, or none.',
                    textAlign: TextAlign.center,
                    style: TextStyle(color: colors.textMuted, fontSize: 12),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class DraftRow extends StatelessWidget {
  const DraftRow({
    super.key,
    required this.draft,
    required this.onEdit,
    required this.onDiscard,
  });

  final DraftDto draft;
  final VoidCallback? onEdit;
  final VoidCallback? onDiscard;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Padding(
            padding: EdgeInsets.only(top: 3),
            child: KindMark(shape: MarkShape.filledSquare, label: 'Work item'),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  draft.name,
                  style: TextStyle(color: colors.text, fontSize: 14),
                ),
                Text(
                  [
                    draft.outcome,
                    'carries out ${draft.decision}',
                    if (draft.needs.isNotEmpty)
                      'needs ${draft.needs.join(', ')}',
                  ].join(' · '),
                  style: TextStyle(color: colors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ),
          IconButton(
            tooltip: 'Change ${draft.name}',
            onPressed: onEdit,
            icon: const Icon(Icons.edit_outlined, size: 18),
          ),
          IconButton(
            tooltip: 'Discard ${draft.name}',
            onPressed: onDiscard,
            icon: const Icon(Icons.close, size: 18),
          ),
        ],
      ),
    );
  }
}

class ThreadTitle extends StatefulWidget {
  const ThreadTitle({super.key, required this.title, required this.onRename});

  final String title;
  final ValueChanged<String>? onRename;

  @override
  State<ThreadTitle> createState() => _ThreadTitleState();
}

class _ThreadTitleState extends State<ThreadTitle> {
  final TextEditingController typed = TextEditingController();
  bool isEditing = false;

  @override
  void dispose() {
    typed.dispose();
    super.dispose();
  }

  void edit() {
    typed.text = widget.title;
    setState(() => isEditing = true);
  }

  void keep(ValueChanged<String> rename) {
    setState(() => isEditing = false);
    rename(typed.text);
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final rename = widget.onRename;
    final style = TextStyle(
      color: colors.text,
      fontSize: 22,
      fontWeight: FontWeight.w600,
    );
    if (isEditing && rename != null) {
      return SizedBox(
        width: 420,
        child: CallbackShortcuts(
          bindings: {
            const SingleActivator(LogicalKeyboardKey.escape): () =>
                setState(() => isEditing = false),
          },
          child: TextField(
            key: const ValueKey('rename the thread'),
            controller: typed,
            autofocus: true,
            style: style,
            decoration: InputDecoration(
              isDense: true,
              helperText: 'Enter keeps it, Esc cancels',
              helperStyle: TextStyle(color: colors.textMuted),
            ),
            onSubmitted: (_) => keep(rename),
          ),
        ),
      );
    }
    final shown = Semantics(
      header: true,
      child: Text(widget.title, style: style),
    );
    if (rename == null) {
      return shown;
    }
    return Tooltip(
      message: 'Click to rename',
      child: InkWell(
        onTap: edit,
        borderRadius: BorderRadius.circular(6),
        child: shown,
      ),
    );
  }
}
