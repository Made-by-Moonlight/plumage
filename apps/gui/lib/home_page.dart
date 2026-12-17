import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:material_ui/material_ui.dart';

import 'app_shell.dart';
import 'failures.dart';

class HomePage extends StatefulWidget {
  const HomePage({super.key, required this.server});

  final String server;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  static const refresh = Duration(seconds: 2);

  BoardClient? client;
  BoardDto? board;
  BoardFailure? boardFailure;
  QuestionsDto? questions;
  BoardFailure? questionsFailure;
  ServerHere serverHere = ServerHere.unknown;
  bool isStarting = false;
  String? startFailure;
  Timer? timer;

  @override
  void initState() {
    super.initState();
    unawaited(start());
  }

  @override
  void dispose() {
    timer?.cancel();
    super.dispose();
  }

  Future<void> start() async {
    try {
      client = await BoardClient.connect(server: widget.server);
    } on BoardFailure catch (connectFailure) {
      if (mounted) {
        setState(() {
          boardFailure = connectFailure;
          questionsFailure = connectFailure;
        });
      }
      return;
    }
    await load();
    if (mounted) {
      timer = Timer.periodic(refresh, (_) => unawaited(load()));
    }
  }

  Future<void> load() async {
    final current = client;
    if (current != null) {
      await Future.wait([loadBoard(current), loadQuestions(current)]);
    }
  }

  Future<void> loadBoard(BoardClient current) async {
    try {
      final loaded = await current.load();
      if (mounted) {
        setState(() {
          board = loaded;
          boardFailure = null;
        });
      }
    } on BoardFailure catch (failure) {
      final here = failure == BoardFailure.serverUnreachable
          ? await current.serverHere()
          : ServerHere.unknown;
      if (mounted) {
        setState(() {
          boardFailure = failure;
          serverHere = here;
        });
      }
    }
  }

  Future<void> startPlumage() async {
    final current = client;
    if (current == null || isStarting) {
      return;
    }
    setState(() {
      isStarting = true;
      startFailure = null;
    });
    String? reason;
    try {
      await current.startPlumage();
    } on StartFailure catch (failure) {
      reason = failure.reason;
    }
    await load();
    if (mounted) {
      setState(() {
        isStarting = false;
        startFailure = reason;
      });
    }
  }

  Future<void> loadQuestions(BoardClient current) async {
    try {
      final loaded = await current.questions();
      if (mounted) {
        setState(() {
          questions = loaded;
          questionsFailure = null;
        });
      }
    } on BoardFailure catch (failure) {
      if (mounted) {
        setState(() => questionsFailure = failure);
      }
    }
  }

  Future<AnswerFailure?> react(
    Reaction reaction,
    String questionId,
    String text,
  ) async {
    final current = client;
    if (current == null) {
      return const AnswerFailure(problem: AnswerProblem.serverUnreachable);
    }
    try {
      await switch (reaction) {
        Reaction.answer => current.answer(questionId: questionId, text: text),
        Reaction.moreContext => current.requestContext(
          questionId: questionId,
          missing: text,
        ),
      };
    } on AnswerFailure catch (failure) {
      return failure;
    }
    unawaited(load());
    return null;
  }

  @override
  Widget build(BuildContext context) {
    return AppShell(
      server: widget.server,
      board: board,
      boardFailure: boardFailure,
      questions: questions,
      questionsFailure: questionsFailure,
      offer: StartOffer(
        server: serverHere,
        isStarting: isStarting,
        failure: startFailure,
        onStart: () => unawaited(startPlumage()),
      ),
      onReact: react,
    );
  }
}
