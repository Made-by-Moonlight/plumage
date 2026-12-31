import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:core_bridge/core_bridge.dart' as core show updates;
import 'package:material_ui/material_ui.dart';

import 'app_shell.dart';
import 'atlas_screen.dart';
import 'brain_desk.dart';
import 'brain_screen.dart';
import 'failures.dart';
import 'feature_page.dart';
import 'item_sheet.dart';
import 'piece_pages.dart';
import 'project_screen.dart';
import 'plume_watch_screen.dart';
import 'plumes_screen.dart';
import 'settings_screen.dart';
import 'updates.dart';

const plumesRefresh = Duration(seconds: 3);

class HomePage extends StatefulWidget {
  const HomePage({
    super.key,
    required this.server,
    this.opensOnQuestions = false,
    this.opensOnQuestion,
  });

  final String server;
  final bool opensOnQuestions;
  final String? opensOnQuestion;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  BoardClient? client;
  BoardDto? board;
  BoardFailure? boardFailure;
  UnderWayDto? underWay;
  BoardFailure? underWayFailure;
  QuestionsDto? questions;
  int designSignOffs = 0;
  BoardFailure? designFailure;
  ClustersDto? clusters;
  BoardFailure? atlasFailure;
  PlumesDto? plumes;
  BoardFailure? plumesFailure;
  ServerHere serverHere = ServerHere.unknown;
  bool isStarting = false;
  String? startFailure;
  StreamSubscription<BoardPulse>? pulses;
  Timer? plumesTimer;
  bool isLoading = false;
  bool isStale = false;
  int revision = 0;

  @override
  void initState() {
    super.initState();
    unawaited(start());
    plumesTimer = Timer.periodic(
      plumesRefresh,
      (_) => unawaited(loadPlumesIfIdle()),
    );
  }

  Future<void> loadPlumesIfIdle() async {
    final current = client;
    if (current != null && !isLoading) {
      await loadPlumes(current);
    }
  }

  Future<String?> resumeAll() async {
    final current = client;
    if (current == null) {
      return 'Plumage is not connected.';
    }
    final failure = await _ClientPausing.run(current.resumeRoost);
    await load();
    return failure;
  }

  @override
  void dispose() {
    plumesTimer?.cancel();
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
          underWayFailure = connectFailure;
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
          loadUnderWay(current),
          loadQuestions(current),
          loadSignOffs(current),
          loadAtlas(current),
          loadPlumes(current),
        ]);
      } while (isStale && mounted);
      if (mounted) {
        setState(() => revision += 1);
      }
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

  Future<void> loadUnderWay(BoardClient current) async {
    try {
      final loaded = await current.underWay();
      if (mounted) {
        setState(() {
          underWay = loaded;
          underWayFailure = null;
        });
      }
    } on UnderWayFailure catch (failure) {
      if (mounted) {
        setState(
          () => underWayFailure = boardFailureOfUnderWay(failure.problem),
        );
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
          designFailure = null;
        });
      }
    } on BoardFailure catch (failure) {
      if (mounted) {
        setState(() => designFailure = failure);
      }
    }
  }

  Future<void> loadSignOffs(BoardClient current) async {
    try {
      final loaded = await current.listProjects(archived: false);
      if (mounted) {
        setState(() {
          designSignOffs = [
            for (final project in loaded)
              for (final work in project.open)
                if (!work.archived) work.awaitingSignOff.length,
          ].fold(0, (sum, count) => sum + count);
        });
      }
    } on ProjectFailure {
      return;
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
      underWay: underWay,
      underWayFailure: underWayFailure,
      questions: questions,
      designSignOffs: designSignOffs,
      designFailure: designFailure,
      clusters: clusters,
      atlasFailure: atlasFailure,
      plumes: plumes,
      plumesFailure: plumesFailure,
      projectDesk: ClientProjectDesk(client: () => client, reload: load),
      revision: revision,
      boardDesk: ClientBoardDesk(client: () => client, reload: load),
      atlasDesk: ClientAtlasDesk(client: () => client),
      pricesDesk: ClientPricesDesk(client: () => client),
      limitDesk: ClientPlumeLimitDesk(client: () => client, reload: loadPlumes),
      watchDesk: ClientPlumeWatchDesk(client: () => client),
      brainDesk: ClientBrainDesk(client: () => client),
      brainRefresh: brainRefresh,
      projectRefresh: brainRefresh,
      updatesDesk: const ClientUpdatesDesk(),
      onResume: resumeAll,
      offer: StartOffer(
        server: serverHere,
        isStarting: isStarting,
        failure: startFailure,
        onStart: () => unawaited(startPlumage()),
      ),
      opensOnQuestions: widget.opensOnQuestions,
      opensOnQuestion: widget.opensOnQuestion,
    );
  }
}

class ClientProjectDesk implements ProjectDesk {
  const ClientProjectDesk({required this.client, required this.reload});

  final BoardClient? Function() client;
  final Future<void> Function() reload;

  static const away = ProjectFailure(problem: ProjectProblem.serverUnreachable);

  Future<ProjectFailure?> call(
    Future<void> Function(BoardClient client) action,
  ) async {
    final current = client();
    if (current == null) {
      return away;
    }
    try {
      await action(current);
    } on ProjectFailure catch (failure) {
      return failure;
    }
    unawaited(reload());
    return null;
  }

  @override
  Future<Set<String>> folded(String project) async {
    try {
      return (await foldedThreads(project: project)).toSet();
    } on FoldsFailure {
      return {};
    }
  }

  @override
  Future<void> fold(
    String project,
    String work, {
    required bool isFolded,
  }) async {
    try {
      await foldThread(project: project, work: work, folded: isFolded);
    } on FoldsFailure {
      return;
    }
  }

  @override
  Future<ProjectList> list({bool archived = false}) async {
    final current = client();
    if (current == null) {
      return (projects: null, failure: away);
    }
    try {
      return (
        projects: await current.listProjects(archived: archived),
        failure: null,
      );
    } on ProjectFailure catch (failure) {
      return (projects: null, failure: failure);
    }
  }

  @override
  Future<ProjectRead> read(
    String project, {
    String? only,
    bool archived = false,
  }) async {
    final current = client();
    if (current == null) {
      return (project: null, failure: away);
    }
    try {
      return (
        project: await current.readProject(
          project: project,
          only: only,
          archived: archived,
        ),
        failure: null,
      );
    } on ProjectFailure catch (failure) {
      return (project: null, failure: failure);
    }
  }

  @override
  Future<ProjectStarted> start(String title) async {
    final current = client();
    if (current == null) {
      return (project: null, failure: away);
    }
    try {
      final started = await current.startProject(title: title);
      unawaited(reload());
      return (project: started, failure: null);
    } on ProjectFailure catch (failure) {
      return (project: null, failure: failure);
    }
  }

  @override
  Future<ProjectFailure?> say(
    String project,
    String? work,
    String text,
    List<ImageDto> images, {
    String? question,
  }) => call(
    (client) => client.sayInProject(
      project: project,
      work: work,
      question: question,
      text: text,
      images: images,
    ),
  );

  @override
  Future<ProjectFailure?> checkImage(ImageDto image) async {
    final current = client();
    if (current == null) {
      return away;
    }
    try {
      await current.checkChatImage(image: image);
    } on ProjectFailure catch (failure) {
      return failure;
    }
    return null;
  }

  @override
  Future<ProjectArchived> archive(
    String project,
    List<String> work, {
    bool anyway = false,
  }) async {
    final current = client();
    if (current == null) {
      return (waiting: const <String>[], failure: away);
    }
    try {
      final waiting = await current.archiveWork(
        project: project,
        work: work,
        anyway: anyway,
      );
      if (waiting.isEmpty) {
        unawaited(reload());
      }
      return (waiting: waiting, failure: null);
    } on ProjectFailure catch (failure) {
      return (waiting: const <String>[], failure: failure);
    }
  }

  @override
  Future<ProjectFailure?> restore(String project, List<String> work) =>
      call((client) => client.restoreWork(project: project, work: work));

  @override
  Future<ProjectFailure?> removeWork(String project, String work) =>
      call((client) => client.removeWork(project: project, work: work));

  @override
  Future<ProjectFailure?> signOffDesign(
    String project,
    String name,
    int version,
  ) => call(
    (client) =>
        client.signOffDesign(project: project, name: name, version: version),
  );

  @override
  Future<ProjectFailure?> changeMergeGates(
    String project,
    GateOperation operation,
    String gate,
    int place,
  ) => call(
    (client) => client.changeMergeGates(
      project: project,
      operation: operation,
      gate: gate,
      place: place,
    ),
  );

  @override
  Future<ProjectFailure?> setAerieAllowed(
    String project,
    String kind,
    bool allowed,
  ) => call(
    (client) =>
        client.setAerieAllowed(project: project, kind: kind, allowed: allowed),
  );

  @override
  Future<ProjectFailure?> suspendProject(
    String project, {
    required bool suspend,
  }) => call(
    (client) => suspend
        ? client.suspendProject(project: project)
        : client.unsuspendProject(project: project),
  );

  @override
  Future<ProjectFailure?> acceptProposal(String project, String proposal) =>
      call(
        (client) =>
            client.acceptChatProposal(project: project, proposal: proposal),
      );

  @override
  Future<ProjectFailure?> discardProposal(String project, String proposal) =>
      call(
        (client) =>
            client.discardChatProposal(project: project, proposal: proposal),
      );

  @override
  Future<ProjectFailure?> removeProject(String project) =>
      call((client) => client.removeProject(project: project));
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
  Future<FeatureOpened> openFeature(String name) async {
    final current = client();
    if (current == null) {
      return (
        page: null,
        failure: const FeaturePageFailure(
          problem: FeaturePageProblem.serverUnreachable,
        ),
      );
    }
    try {
      return (page: await current.featurePage(name: name), failure: null);
    } on FeaturePageFailure catch (failure) {
      return (page: null, failure: failure);
    }
  }

  @override
  Future<PiecesOpened> openPieces(String feature) async {
    final current = client();
    if (current == null) {
      return (
        pieces: null,
        failure: const FeaturePageFailure(
          problem: FeaturePageProblem.serverUnreachable,
        ),
      );
    }
    try {
      return (
        pieces: await current.featurePieces(feature: feature),
        failure: null,
      );
    } on FeaturePageFailure catch (failure) {
      return (pieces: null, failure: failure);
    }
  }

  @override
  Future<PieceOpened> openPiece(String piece, String feature) async {
    final current = client();
    if (current == null) {
      return (
        piece: null,
        failure: const FeaturePageFailure(
          problem: FeaturePageProblem.serverUnreachable,
        ),
      );
    }
    try {
      return (
        piece: await current.piece(piece: piece, feature: feature),
        failure: null,
      );
    } on FeaturePageFailure catch (failure) {
      return (piece: null, failure: failure);
    }
  }

  @override
  Future<SessionOpened> readSession(
    String plume,
    int began,
    String title,
  ) async {
    final current = client();
    if (current == null) {
      return (watched: null, failed: true);
    }
    try {
      return (
        watched: await current.readSession(
          plume: plume,
          began: began,
          title: title,
        ),
        failed: false,
      );
    } on BoardFailure {
      return (watched: null, failed: true);
    }
  }

  @override
  Future<PlannedOpened> openPlanned(String? only, String? aim) async {
    final current = client();
    if (current == null) {
      return (
        planned: null,
        failure: const PlannedFailure(
          problem: PlannedProblem.serverUnreachable,
        ),
      );
    }
    try {
      return (
        planned: await current.planned(only: only, aim: aim),
        failure: null,
      );
    } on PlannedFailure catch (failure) {
      return (planned: null, failure: failure);
    }
  }

  @override
  Future<CurateFailure?> aimFor(String name, bool on) =>
      call((client) => client.aimFor(name: name, on_: on));

  @override
  Future<ProjectFailure?> setIdeaLevel(
    String project,
    int number,
    IdeaLevelDto level,
  ) async {
    final current = client();
    if (current == null) {
      return const ProjectFailure(problem: ProjectProblem.serverUnreachable);
    }
    try {
      await current.setIdeaLevel(
        project: project,
        number: number,
        level: level,
      );
    } on ProjectFailure catch (failure) {
      return failure;
    }
    return null;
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

class ClientPlumeLimitDesk implements PlumeLimitDesk {
  const ClientPlumeLimitDesk({required this.client, required this.reload});

  final BoardClient? Function() client;
  final Future<void> Function(BoardClient) reload;

  @override
  Future<LimitFailure?> setLimit(int? limit) async {
    final current = client();
    if (current == null) {
      return const LimitFailure(reason: 'Cannot reach the server.');
    }
    try {
      await current.setPlumeLimit(limit: limit);
    } on LimitFailure catch (failure) {
      return failure;
    }
    await reload(current);
    return null;
  }
}

class ClientPlumeWatchDesk implements PlumeWatchDesk {
  const ClientPlumeWatchDesk({required this.client});

  final BoardClient? Function() client;

  @override
  Future<List<WatchEntryDto>?> list() async {
    final current = client();
    if (current == null) {
      return null;
    }
    try {
      return await current.watchList();
    } on BoardFailure {
      return null;
    }
  }

  @override
  Future<WatchDto?> open(String plume) async {
    final current = client();
    if (current == null) {
      return null;
    }
    try {
      return await current.watchPlume(plume: plume);
    } on BoardFailure {
      return null;
    }
  }

  @override
  Future<String?> pause(String plume) async {
    final current = client();
    if (current == null) {
      return 'Plumage is not connected.';
    }
    return _ClientPausing.run(() => current.pausePlume(plume: plume));
  }

  @override
  Future<String?> resume(String plume) async {
    final current = client();
    if (current == null) {
      return 'Plumage is not connected.';
    }
    return _ClientPausing.run(() => current.resumePlume(plume: plume));
  }
}

class _ClientPausing {
  static Future<String?> run(Future<void> Function() ask) async {
    try {
      await ask();
      return null;
    } on PauseFailure catch (failure) {
      return failure.reason;
    }
  }
}

class ClientUpdatesDesk implements UpdatesDesk {
  const ClientUpdatesDesk();

  @override
  Future<UpdatesState> updates() async {
    try {
      return (updates: await core.updates(), failure: null);
    } on UpdatesFailure catch (failure) {
      return (updates: null, failure: failure.reason);
    }
  }

  @override
  Future<String?> turn({required bool isOn}) async {
    try {
      await setUpdates(isOn: isOn);
      return null;
    } on UpdatesFailure catch (failure) {
      return failure.reason;
    }
  }

  @override
  Future<String?> restart() async {
    try {
      await restartApp();
      return null;
    } on UpdatesFailure catch (failure) {
      return failure.reason;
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
