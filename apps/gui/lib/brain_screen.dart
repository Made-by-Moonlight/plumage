import 'dart:async';

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

import 'brain_desk.dart';
import 'brain_entry_tile.dart';
import 'brain_graph_view.dart';

const brainRefresh = Duration(seconds: 10);
const searchPause = Duration(milliseconds: 250);
const sideBySideFrom = 900.0;
const rowHeight = 54.0;

class BrainScreen extends StatefulWidget {
  const BrainScreen({
    super.key,
    required this.desk,
    this.refresh,
    this.pause = searchPause,
  });

  final BrainDesk desk;
  final Duration? refresh;
  final Duration pause;

  @override
  State<BrainScreen> createState() => _BrainScreenState();
}

class _BrainScreenState extends State<BrainScreen> {
  final TextEditingController search = TextEditingController();
  final ScrollController scroll = ScrollController();
  final Map<String, GlobalKey> tiles = {};
  Map<String, BrainEntryDto> entries = {};
  Map<String, BrokenPageDto> broken = {};
  BrainDto? brain;
  BrainFailure? failure;
  BrainListDto? list;
  BrainFilterChoice filter = BrainFilterChoice.all;
  String query = '';
  String? open;
  GraphScope scope = GraphScope.neighbourhood;
  GraphClusterBy by = GraphClusterBy.repo;
  int hops = 2;
  GraphDto? graph;
  int heat = 0;
  int generation = 0;
  Timer? polling;
  Timer? pausing;

  @override
  void initState() {
    super.initState();
    unawaited(load());
    final every = widget.refresh;
    if (every != null) {
      polling = Timer.periodic(every, (_) => unawaited(load()));
    }
  }

  @override
  void dispose() {
    polling?.cancel();
    pausing?.cancel();
    search.dispose();
    scroll.dispose();
    super.dispose();
  }

  Future<void> load() async {
    final result = await widget.desk.load();
    if (!mounted) {
      return;
    }
    final loaded = result.brain;
    if (loaded == null) {
      setState(() => failure = result.failure);
      return;
    }
    final first = brain == null;
    setState(() {
      brain = loaded;
      failure = result.failure;
      entries = {for (final entry in loaded.entries) entry.name: entry};
      broken = {for (final page in loaded.broken) page.name: page};
    });
    if (first || loaded.changed) {
      await refreshList(opening: first);
      await rebuildGraph();
    }
  }

  Future<void> refreshList({bool opening = false}) async {
    final wanted = generation = generation + 1;
    final result = await widget.desk.list(filter, query);
    if (!mounted || wanted != generation) {
      return;
    }
    final listed = result.list;
    setState(() {
      if (listed != null) {
        list = listed;
        failure = null;
        if (opening && open == null) {
          open = listed.rows
              .where((row) => !row.broken)
              .map((row) => row.name)
              .firstOrNull;
        }
      } else {
        failure = result.failure;
      }
    });
  }

  Future<void> rebuildGraph() async {
    final built = await widget.desk.graph(scope, by, open, hops);
    if (!mounted) {
      return;
    }
    setState(() {
      graph = built;
      heat++;
    });
  }

  void chooseFilter(BrainFilterChoice chosen) {
    setState(() => filter = chosen);
    unawaited(refreshList());
    unawaited(warm());
  }

  void typed(String text) {
    pausing?.cancel();
    pausing = Timer(widget.pause, () {
      setState(() => query = text.trim());
      unawaited(refreshList());
      unawaited(warm());
    });
  }

  Future<void> warm() async {
    await widget.desk.reheat();
    if (mounted) {
      setState(() => heat++);
    }
  }

  void openEntry(String name, {bool toggle = false}) {
    setState(() => open = toggle && open == name ? null : name);
    if (scope == GraphScope.neighbourhood) {
      unawaited(rebuildGraph());
    }
    if (open != null) {
      showEntry(name, tries: 3);
    }
  }

  void showEntry(String name, {required int tries}) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final context = tiles[name]?.currentContext;
      if (context != null && context.mounted) {
        unawaited(
          Scrollable.ensureVisible(
            context,
            duration: const Duration(milliseconds: 200),
          ),
        );
        return;
      }
      final index = list?.rows.indexWhere((row) => row.name == name) ?? -1;
      if (index >= 0 && tries > 0 && scroll.hasClients) {
        scroll.jumpTo(
          (index * rowHeight).clamp(0, scroll.position.maxScrollExtent),
        );
        showEntry(name, tries: tries - 1);
      }
    });
  }

  void chooseScope(GraphScope chosen) {
    setState(() => scope = chosen);
    unawaited(rebuildGraph());
  }

  void chooseBy(GraphClusterBy chosen) {
    setState(() => by = chosen);
    unawaited(rebuildGraph());
  }

  void chooseHops(int chosen) {
    setState(() => hops = chosen);
    unawaited(rebuildGraph());
  }

  Set<String>? shown() {
    final listed = list;
    if (listed == null || (query.isEmpty && filter == BrainFilterChoice.all)) {
      return null;
    }
    return {for (final row in listed.rows) row.name};
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final loaded = brain;
    final problem = failure;
    if (loaded == null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Text(
            problem == null
                ? 'Loading the brain…'
                : brainFailureMessage(problem),
            key: const Key('brain-message'),
            textAlign: TextAlign.center,
            style: TextStyle(color: colors.textMuted),
          ),
        ),
      );
    }
    return LayoutBuilder(
      builder: (context, space) {
        final entriesPane = _EntriesPane(state: this, brain: loaded);
        final graphPane = _GraphPane(state: this);
        if (space.maxWidth >= sideBySideFrom) {
          return Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(flex: 11, child: entriesPane),
              Container(
                width: 520,
                decoration: BoxDecoration(
                  color: colors.panel,
                  border: Border(left: BorderSide(color: colors.line)),
                ),
                child: graphPane,
              ),
            ],
          );
        }
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(child: entriesPane),
            Container(
              height: 380,
              decoration: BoxDecoration(
                color: colors.panel,
                border: Border(top: BorderSide(color: colors.line)),
              ),
              child: graphPane,
            ),
          ],
        );
      },
    );
  }
}

class _EntriesPane extends StatelessWidget {
  const _EntriesPane({required this.state, required this.brain});

  final _BrainScreenState state;
  final BrainDto brain;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final rows = state.list?.rows ?? const <BrainRowDto>[];
    final byMeaning = state.list?.byMeaning ?? false;
    final problem = state.failure;
    return Padding(
      padding: const EdgeInsets.fromLTRB(28, 24, 28, 0),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Semantics(
                      header: true,
                      child: Text(
                        'Brain',
                        style: TextStyle(
                          color: colors.text,
                          fontSize: 24,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    const SizedBox(height: 4),
                    Text(
                      '${brain.entries.length + brain.broken.length} entries · '
                      '${brain.repos} repos · ${brain.stale} stale · '
                      '${brain.flagged} flagged',
                      key: const Key('brain-count'),
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                  ],
                ),
              ),
              Container(
                key: const Key('brain-freshness'),
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 6,
                ),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: colors.line),
                  color: colors.panel,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 8,
                      height: 8,
                      decoration: BoxDecoration(
                        color: colors.done,
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 8),
                    Text(
                      brain.freshness,
                      style: TextStyle(color: colors.text2, fontSize: 12),
                    ),
                  ],
                ),
              ),
            ],
          ),
          if (problem != null) ...[
            const SizedBox(height: 10),
            Text(
              brainFailureMessage(problem),
              key: const Key('brain-notice'),
              style: TextStyle(color: colors.attention, fontSize: 13),
            ),
          ],
          const SizedBox(height: 14),
          Container(
            height: 40,
            padding: const EdgeInsets.symmetric(horizontal: 12),
            decoration: BoxDecoration(
              color: colors.raised,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: colors.line),
            ),
            child: TextField(
              key: const Key('brain-search'),
              controller: state.search,
              onChanged: state.typed,
              style: TextStyle(color: colors.text, fontSize: 14),
              decoration: InputDecoration(
                border: InputBorder.none,
                hintText: 'Search decisions, features, lessons and repos',
                hintStyle: TextStyle(color: colors.textMuted),
              ),
            ),
          ),
          const SizedBox(height: 12),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final count in brain.counts)
                _Toggle(
                  key: Key('brain-filter-${count.filter.name}'),
                  label: '${filterLabel(count.filter)} ${count.count}',
                  on: state.filter == count.filter,
                  onTap: () => state.chooseFilter(count.filter),
                ),
            ],
          ),
          const SizedBox(height: 14),
          Expanded(
            child: rows.isEmpty
                ? Align(
                    alignment: Alignment.topLeft,
                    child: Text(
                      'Nothing matches.',
                      key: const Key('brain-empty'),
                      style: TextStyle(color: colors.textMuted, fontSize: 13),
                    ),
                  )
                : ListView.separated(
                    controller: state.scroll,
                    padding: const EdgeInsets.only(bottom: 24),
                    itemCount: rows.length,
                    separatorBuilder: (_, _) => const SizedBox(height: 8),
                    itemBuilder: (context, index) {
                      final row = rows[index];
                      final key = state.tiles.putIfAbsent(
                        row.name,
                        GlobalKey.new,
                      );
                      final page = state.broken[row.name];
                      final entry = state.entries[row.name];
                      if (row.broken && page != null) {
                        return BrokenPageTile(key: key, page: page);
                      }
                      if (entry == null) {
                        return const SizedBox.shrink();
                      }
                      return BrainEntryTile(
                        key: key,
                        entry: entry,
                        how: row.how,
                        byMeaning: byMeaning,
                        limit: brain.limit,
                        isOpen: state.open == row.name,
                        onToggle: () => state.openEntry(row.name, toggle: true),
                        onOpenLink: state.openEntry,
                      );
                    },
                  ),
          ),
        ],
      ),
    );
  }
}

class _GraphPane extends StatelessWidget {
  const _GraphPane({required this.state});

  final _BrainScreenState state;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final built = state.graph;
    return Padding(
      padding: const EdgeInsets.all(24),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Semantics(
                  header: true,
                  child: Text(
                    'Graph',
                    style: TextStyle(
                      color: colors.text,
                      fontSize: 16,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.all(3),
                decoration: BoxDecoration(
                  color: colors.raised,
                  borderRadius: BorderRadius.circular(10),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    for (final scope in GraphScope.values)
                      _Tab(
                        key: Key('brain-scope-${scope.name}'),
                        label: scopeLabel(scope),
                        on: state.scope == scope,
                        onTap: () => state.chooseScope(scope),
                      ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(switch (state.scope) {
                GraphScope.clusters => 'Cluster by',
                GraphScope.neighbourhood =>
                  state.open == null
                      ? 'Nothing selected'
                      : '${state.hops} hops from '
                            '${state.entries[state.open]?.title ?? state.open}',
                GraphScope.everything => 'Every entry',
              }, style: TextStyle(color: colors.textMuted, fontSize: 12)),
              if (state.scope == GraphScope.clusters)
                for (final by in GraphClusterBy.values)
                  _Toggle(
                    key: Key('brain-by-${by.name}'),
                    label: clusterLabel(by),
                    on: state.by == by,
                    onTap: () => state.chooseBy(by),
                  ),
              if (state.scope == GraphScope.neighbourhood)
                for (final hops in const [1, 2, 3])
                  _Toggle(
                    key: Key('brain-hops-$hops'),
                    label: '$hops',
                    on: state.hops == hops,
                    onTap: () => state.chooseHops(hops),
                  ),
              Text(
                'drag a node to pin it',
                style: TextStyle(color: colors.textMuted, fontSize: 12),
              ),
              _Toggle(
                key: const Key('brain-fit'),
                label: 'Fit',
                on: false,
                onTap: () {
                  unawaited(
                    state.widget.desk.release().then((_) => state.warm()),
                  );
                },
              ),
            ],
          ),
          const SizedBox(height: 12),
          Expanded(
            child: built == null
                ? const SizedBox.shrink()
                : BrainGraphView(
                    desk: state.widget.desk,
                    graph: built,
                    selected: state.open,
                    shown: state.shown(),
                    heat: state.heat,
                    onSelect: state.openEntry,
                  ),
          ),
          const SizedBox(height: 10),
          Wrap(
            spacing: 14,
            children: [
              for (final kind in BrainKind.values)
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 8,
                      height: 8,
                      decoration: BoxDecoration(
                        color: kindColor(colors, kind),
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Text(
                      kindLabel(kind),
                      style: TextStyle(color: colors.text2, fontSize: 12),
                    ),
                  ],
                ),
            ],
          ),
        ],
      ),
    );
  }
}

class _Toggle extends StatelessWidget {
  const _Toggle({
    super.key,
    required this.label,
    required this.on,
    required this.onTap,
  });

  final String label;
  final bool on;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: on,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onTap,
        child: Container(
          height: 28,
          padding: const EdgeInsets.symmetric(horizontal: 11),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: on ? colors.accent : colors.line),
            color: on ? colors.accent.withValues(alpha: 0.16) : null,
          ),
          child: Text(
            label,
            style: TextStyle(
              color: on ? colors.text : colors.text2,
              fontSize: 12,
              fontWeight: on ? FontWeight.w600 : FontWeight.w400,
            ),
          ),
        ),
      ),
    );
  }
}

class _Tab extends StatelessWidget {
  const _Tab({
    super.key,
    required this.label,
    required this.on,
    required this.onTap,
  });

  final String label;
  final bool on;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: on,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: onTap,
        child: Container(
          height: 28,
          padding: const EdgeInsets.symmetric(horizontal: 10),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(8),
            color: on ? colors.panel : null,
          ),
          child: Text(
            label,
            style: TextStyle(
              color: on ? colors.text : colors.text2,
              fontSize: 12,
              fontWeight: on ? FontWeight.w600 : FontWeight.w400,
            ),
          ),
        ),
      ),
    );
  }
}
