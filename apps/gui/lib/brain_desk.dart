import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/painting.dart';

typedef BrainResult = ({BrainDto? brain, BrainFailure? failure});
typedef ListResult = ({BrainListDto? list, BrainFailure? failure});

abstract interface class BrainDesk {
  Future<BrainResult> load();
  Future<ListResult> list(BrainFilterChoice filter, String query);
  Future<GraphDto> graph(
    GraphScope scope,
    GraphClusterBy by,
    String? focus,
    int hops,
  );
  Future<GraphFrameDto> step();
  Future<void> pin(int index, double x, double y);
  Future<void> release();
  Future<void> reheat();
}

String brainFailureMessage(BrainFailure failure) => switch (failure.problem) {
  BrainProblem.noBrain =>
    'This server keeps no brain. Start plumage-server with --brain FOLDER '
        'to serve one.',
  BrainProblem.runtimeUnavailable =>
    'Plumage could not start its network runtime.',
  BrainProblem.serverUnreachable =>
    'Cannot reach the server. Showing what we saw last.',
  BrainProblem.brainUnavailable =>
    'The server is up but cannot read its brain.',
  BrainProblem.serverMisbehaved =>
    'The server answered in a way this app does not understand. '
        'One of them may be a newer version.',
};

String filterLabel(BrainFilterChoice filter) => switch (filter) {
  BrainFilterChoice.all => 'All',
  BrainFilterChoice.decisions => 'Decisions',
  BrainFilterChoice.features => 'Features',
  BrainFilterChoice.lessons => 'Lessons',
  BrainFilterChoice.repos => 'Repos',
  BrainFilterChoice.stale => 'Stale',
  BrainFilterChoice.flagged => 'Flagged',
};

String kindLabel(BrainKind kind) => switch (kind) {
  BrainKind.decision => 'decision',
  BrainKind.feature => 'feature',
  BrainKind.lesson => 'lesson',
  BrainKind.repo => 'repo',
};

Color kindColor(PlumageColors colors, BrainKind kind) => switch (kind) {
  BrainKind.decision => colors.decision,
  BrainKind.feature => colors.accent,
  BrainKind.lesson => colors.work,
  BrainKind.repo => colors.text2,
};

String howLabel(RowHow how, {required bool byMeaning}) => switch (how) {
  RowHow.namesTheSearch => 'names your search',
  RowHow.related => byMeaning ? 'similar meaning' : 'matches your words',
};

String scopeLabel(GraphScope scope) => switch (scope) {
  GraphScope.neighbourhood => 'Neighbourhood',
  GraphScope.clusters => 'Clusters',
  GraphScope.everything => 'Everything',
};

String clusterLabel(GraphClusterBy by) => switch (by) {
  GraphClusterBy.repo => 'repo',
  GraphClusterBy.tag => 'tag',
};
