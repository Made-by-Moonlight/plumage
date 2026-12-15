import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:material_ui/material_ui.dart';

import 'board_screen.dart';

class BoardPage extends StatefulWidget {
  const BoardPage({super.key, required this.server});

  final String server;

  @override
  State<BoardPage> createState() => _BoardPageState();
}

class _BoardPageState extends State<BoardPage> {
  static const refresh = Duration(seconds: 2);

  BoardClient? client;
  BoardDto? board;
  BoardFailure? failure;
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
      setState(() => failure = connectFailure);
      return;
    }
    await load();
    timer = Timer.periodic(refresh, (_) => unawaited(load()));
  }

  Future<void> load() async {
    final current = client;
    if (current == null) {
      return;
    }
    try {
      final loaded = await current.load();
      if (mounted) {
        setState(() {
          board = loaded;
          failure = null;
        });
      }
    } on BoardFailure catch (loadFailure) {
      if (mounted) {
        setState(() => failure = loadFailure);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    return BoardScreen(server: widget.server, board: board, failure: failure);
  }
}
