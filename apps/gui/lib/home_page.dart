import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:material_ui/material_ui.dart';

import 'app_shell.dart';
import 'atlas_screen.dart';
import 'brain_desk.dart';
import 'brain_screen.dart';
import 'design_screen.dart';
import 'failures.dart';
import 'item_sheet.dart';
import 'settings_screen.dart';

class HomePage extends StatefulWidget {
  const HomePage({
    super.key,
    required this.server,
    this.opensOnQuestions = false,
  });

  final String server;
  final bool opensOnQuestions;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  BoardClient? client;
  BoardDto? board;
  BoardFailure? boardFailure;
  DesignDto? design;
  BoardFailure? designFailure;
  ClustersDto? clusters;
  BoardFailure? atlasFailure;
  PlumesDto? plumes;
  BoardFailure? plumesFailure;
  ServerHere serverHere = ServerHere.unknown;
  bool isStarting = false;
  String? startFailure;
  StreamSubscription<BoardPulse>? pulses;
  bool isLoading = false;
  bool isStale = false;

  @override
  void initState() {
    super.initState();
    unawaited(start());
  }

  @override
  void dispose() {
    unawaited(pulses?.cancel());
    super.dispose();
  }

  Future<void> start() async {
    try {
      client = await BoardClient.connect(server: widget.server);
    } on BoardFailure catch (connectFailure) {
      if (mounted) {
        setState(() {
          boardFailure = connectFailure;
          designFailure = connectFailure;
          atlasFailure = connectFailure;
          plumesFailure = connectFailure;
        });
      }
      return;
    }
    if (mounted) {
      pulses = client?.watch().listen((_) => unawaited(load()));
    }
  }

  Future<void> load() async {
    final current = client;
    if (current == null) {
      return;
    }
    if (isLoading) {
      isStale = true;
      return;
    }
    isLoading = true;
    try {
      do {
        isStale = false;
        await Future.wait([
          loadBoard(current),
          loadDesign(current),
          loadAtlas(current),
          loadPlumes(current),
        ]);
      } while (isStale && mounted);
    } finally {
      isLoading = false;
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

  Future<void> loadDesign(BoardClient current) async {
    try {
      final loaded = await current.design();
      if (mounted) {
        setState(() {
          design = loaded;
          designFailure = null;
        });
      }
    } on BoardFailure catch (failure) {
      if (mounted) {
        setState(() => designFailure = failure);
      }
    }
  }

  Future<void> loadAtlas(BoardClient current) async {
    try {
      final loaded = await current.atlasClusters();
      if (mounted) {
        setState(() {
          clusters = loaded;
          atlasFailure = null;
        });
      }
    } on AtlasFailure catch (failure) {
      if (mounted) {
        setState(() => atlasFailure = boardFailureOfAtlas(failure.problem));
      }
    }
  }

  Future<void> loadPlumes(BoardClient current) async {
    try {
      final loaded = await current.plumes();
      if (mounted) {
        setState(() {
          plumes = loaded;
          plumesFailure = null;
        });
      }
    } on BoardFailure catch (failure) {
      if (mounted) {
        setState(() => plumesFailure = failure);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    return AppShell(
      server: widget.server,
      board: board,
      boardFailure: boardFailure,
      design: design,
      designFailure: designFailure,
      clusters: clusters,
      atlasFailure: atlasFailure,
      plumes: plumes,
      plumesFailure: plumesFailure,
      desk: ClientDesk(client: () => client, reload: load),
      boardDesk: ClientBoardDesk(client: () => client, reload: load),
      atlasDesk: ClientAtlasDesk(client: () => client),
      pricesDesk: ClientPricesDesk(client: () => client),
      brainDesk: ClientBrainDesk(client: () => client),
      brainRefresh: brainRefresh,
      offer: StartOffer(
        server: serverHere,
        isStarting: isStarting,
        failure: startFailure,
        onStart: () => unawaited(startPlumage()),
      ),
      opensOnQuestions: widget.opensOnQuestions,
    );
  }
}

DesignProblem designProblemOf(AnswerProblem problem) => switch (problem) {
  AnswerProblem.blank => DesignProblem.blank,
  AnswerProblem.tooLong => DesignProblem.tooLong,
  AnswerProblem.unreadable => DesignProblem.unreadable,
  AnswerProblem.questionGone => DesignProblem.questionGone,
  AnswerProblem.alreadyAnswered => DesignProblem.alreadyAnswered,
  AnswerProblem.withdrawn => DesignProblem.withdrawn,
  AnswerProblem.contextAlreadyWanted => DesignProblem.alreadyAnswered,
  AnswerProblem.contended => DesignProblem.contended,
  AnswerProblem.runtimeUnavailable => DesignProblem.runtimeUnavailable,
  AnswerProblem.serverUnreachable => DesignProblem.serverUnreachable,
  AnswerProblem.boardUnavailable => DesignProblem.boardUnavailable,
  AnswerProblem.serverMisbehaved => DesignProblem.serverMisbehaved,
};

class ClientDesk implements DesignDesk {
  const ClientDesk({required this.client, required this.reload});

  final BoardClient? Function() client;
  final Future<void> Function() reload;

  static const away = DesignFailure(problem: DesignProblem.serverUnreachable);

  Future<DesignFailure?> call(
    Future<void> Function(BoardClient client) action,
  ) async {
    final current = client();
    if (current == null) {
      return away;
    }
    try {
      await action(current);
    } on DesignFailure catch (failure) {
      return failure;
    } on AnswerFailure catch (failure) {
      return DesignFailure(
        problem: designProblemOf(failure.problem),
        by: failure.settledBy,
      );
    }
    unawaited(reload());
    return null;
  }

  @override
  Future<Started> startThread(
    String first,
    String tags, {
    List<String> follows = const [],
  }) async {
    String? started;
    final failure = await call((client) async {
      started = await client.startThread(
        first: first,
        tags: tags,
        follows: follows,
      );
    });
    return (thread: started, failure: failure);
  }

  @override
  Future<Started> openBigPicture() async {
    String? opened;
    final failure = await call((client) async {
      opened = await client.openBigPicture();
    });
    return (thread: opened, failure: failure);
  }

  @override
  Future<DesignFailure?> rename(String thread, String title) =>
      call((client) => client.renameThread(thread: thread, title: title));

  @override
  Future<DesignFailure?> switchAgent(String thread, {required bool on}) =>
      call((client) => client.switchDesignAgent(thread: thread, on_: on));

  @override
  Future<DesignFailure?> accept(
    String proposal,
    RulingInput? edited, {
    bool replace = false,
    List<LabelsInput> labels = const [],
  }) => call(
    (client) => client.acceptProposal(
      proposal: proposal,
      edited: edited,
      replace: replace,
      labels: labels,
    ),
  );

  @override
  Future<DesignFailure?> putAside(String proposal) =>
      call((client) => client.discardProposal(proposal: proposal));

  @override
  Future<DesignFailure?> say(String thread, String text) =>
      call((client) => client.say(thread: thread, text: text));

  @override
  Future<DesignFailure?> close(String thread, {required bool reopen}) =>
      call((client) => client.closeThread(thread: thread, reopen: reopen));

  @override
  Future<DesignFailure?> decide(String thread, RulingInput ruling) =>
      call((client) => client.recordDecision(thread: thread, ruling: ruling));

  @override
  Future<DesignFailure?> edit(String decision, RulingInput ruling) =>
      call((client) => client.editDecision(decision: decision, ruling: ruling));

  @override
  Future<DesignFailure?> draft(String thread, DraftInput draft) =>
      call((client) => client.draftWork(thread: thread, draft: draft));

  @override
  Future<DesignFailure?> discard(String thread, String name) =>
      call((client) => client.discardDraft(thread: thread, name: name));

  @override
  Future<SentItems> send(String thread) async {
    var items = <String>[];
    final failure = await call((client) async {
      items = await client.sendDrafts(thread: thread);
    });
    return (items: items, failure: failure);
  }

  @override
  Future<DesignFailure?> moreContext(String question) => call(
    (client) => client.requestContext(questionId: question, missing: ''),
  );
}

class ClientBoardDesk implements BoardDesk {
  const ClientBoardDesk({required this.client, required this.reload});

  final BoardClient? Function() client;
  final Future<void> Function() reload;

  static const away = CurateFailure(
    reason: 'could not reach the server',
    neededBy: [],
  );

  Future<CurateFailure?> call(
    Future<void> Function(BoardClient client) action,
  ) async {
    final current = client();
    if (current == null) {
      return away;
    }
    try {
      await action(current);
    } on CurateFailure catch (failure) {
      return failure;
    }
    unawaited(reload());
    return null;
  }

  @override
  Future<Opened> open(String name) async {
    final current = client();
    if (current == null) {
      return (item: null, failure: away);
    }
    try {
      return (item: await current.item(name: name), failure: null);
    } on CurateFailure catch (failure) {
      return (item: null, failure: failure);
    }
  }

  @override
  Future<CurateFailure?> withdraw(String name, String reason) =>
      call((client) => client.withdraw(name: name, reason: reason));

  @override
  Future<CurateFailure?> edit(String name, EditInput changes) =>
      call((client) async {
        await client.editItem(name: name, changes: changes);
      });

  @override
  Future<CurateFailure?> delete(List<String> names) =>
      call((client) => client.deleteItems(names: names));
}

class ClientAtlasDesk implements AtlasDesk {
  const ClientAtlasDesk({required this.client});

  final BoardClient? Function() client;

  static const away = AtlasFailure(problem: AtlasProblem.serverUnreachable);

  @override
  Future<ClustersResult> clusters() async {
    final current = client();
    if (current == null) {
      return (clusters: null, failure: away);
    }
    try {
      return (clusters: await current.atlasClusters(), failure: null);
    } on AtlasFailure catch (failure) {
      return (clusters: null, failure: failure);
    }
  }

  @override
  Future<FocusResult> focus(String tag) async {
    final current = client();
    if (current == null) {
      return (focus: null, failure: away);
    }
    try {
      return (focus: await current.atlasFocus(tag: tag), failure: null);
    } on AtlasFailure catch (failure) {
      return (focus: null, failure: failure);
    }
  }

  @override
  Future<LineageResult> lineage() async {
    final current = client();
    if (current == null) {
      return (lineage: null, failure: away);
    }
    try {
      return (lineage: await current.atlasLineage(), failure: null);
    } on AtlasFailure catch (failure) {
      return (lineage: null, failure: failure);
    }
  }
}

class ClientPricesDesk implements PricesDesk {
  const ClientPricesDesk({required this.client});

  final BoardClient? Function() client;

  static const away = PriceFailure(reason: 'Cannot reach the server.');

  @override
  Future<PriceTable> prices() async {
    final current = client();
    if (current == null) {
      return (prices: null, failure: away);
    }
    try {
      return (prices: await current.prices(), failure: null);
    } on PriceFailure catch (failure) {
      return (prices: null, failure: failure);
    }
  }

  @override
  Future<PriceSet> setPrice(PriceInput input) async {
    final current = client();
    if (current == null) {
      return (price: null, failure: away);
    }
    try {
      return (price: await current.setPrice(input: input), failure: null);
    } on PriceFailure catch (failure) {
      return (price: null, failure: failure);
    }
  }
}

class ClientBrainDesk implements BrainDesk {
  const ClientBrainDesk({required this.client});

  final BoardClient? Function() client;

  static const away = BrainFailure(problem: BrainProblem.serverUnreachable);

  @override
  Future<BrainResult> load() async {
    final current = client();
    if (current == null) {
      return (brain: null, failure: away);
    }
    try {
      return (brain: await current.brain(), failure: null);
    } on BrainFailure catch (failure) {
      return (brain: null, failure: failure);
    }
  }

  @override
  Future<ListResult> list(BrainFilterChoice filter, String query) async {
    final current = client();
    if (current == null) {
      return (list: null, failure: away);
    }
    try {
      return (
        list: await current.brainList(filter: filter, query: query),
        failure: null,
      );
    } on BrainFailure catch (failure) {
      return (list: null, failure: failure);
    }
  }

  @override
  Future<GraphDto> graph(
    GraphScope scope,
    GraphClusterBy by,
    String? focus,
    int hops,
  ) async => await client()!.brainGraph(
    scope: scope,
    by: by,
    focus: focus,
    hops: hops,
  );

  @override
  Future<GraphFrameDto> step() async => await client()!.brainGraphStep();

  @override
  Future<void> pin(int index, double x, double y) async =>
      await client()?.brainGraphPin(index: index, x: x, y: y);

  @override
  Future<void> release() async => await client()?.brainGraphRelease();

  @override
  Future<void> reheat() async => await client()?.brainGraphReheat();
}
