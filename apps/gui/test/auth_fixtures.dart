import 'package:core_bridge/core_bridge.dart';

CardDto _card(
  String name,
  CardStatus status, {
  String? holder,
  List<String> tags = const ['auth'],
}) => CardDto(
  name: name,
  title: name,
  subtitle: name,
  kind: CardKind.work,
  level: CardLevel.standard,
  status: status,
  holder: holder,
  when: 'now',
  tags: tags,
  withdrawn: false,
  canDelete: false,
  projectSuspended: false,
  priority: false,
  linkLines: const [],
  chain: const [],
);

final authBoard = BoardDto(
  waiting: ColumnDto(
    id: ColumnId.waiting,
    heading: 'Waiting',
    cards: [
      _card(
        'rejoin-replay',
        CardStatus.waiting,
        holder: 'ethan-barn',
        tags: ['auth', 'presence'],
      ),
    ],
  ),
  columns: [
    ColumnDto(
      id: ColumnId.inProgress,
      heading: 'In progress',
      cards: [
        _card(
          'token-rotation',
          CardStatus.inProgress,
          holder: 'ethan-tawny',
          tags: ['auth', 'sessions'],
        ),
        _card('token-renewal-frame', CardStatus.open),
        _card(
          'audit-log-auth',
          CardStatus.done,
          holder: 'priya-elf',
          tags: ['auth', 'deploy'],
        ),
        _card('scoped-invitations', CardStatus.inProgress, holder: 'sam-hawk'),
        _card('sso-invitations', CardStatus.open),
      ],
    ),
  ],
  withdrawn: ColumnDto(id: ColumnId.withdrawn, heading: 'Withdrawn', cards: []),
  decisions: const [],
);

const authLineage = LineageDto(
  decisions: [
    LineageDecisionDto(
      id: 'rotate-plume-tokens-daily',
      work: ['token-rotation', 'token-renewal-frame'],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'plume-identity-is-token',
      work: ['audit-log-auth'],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'invitations-are-scoped',
      work: ['scoped-invitations', 'sso-invitations'],
      ruling: null,
    ),
    LineageDecisionDto(
      id: 'token-revocation-on-rejoin',
      work: ['rejoin-replay'],
      ruling: null,
    ),
  ],
  work: [
    LineageItemDto(
      name: 'token-rotation',
      title: 't',
      status: CardStatus.inProgress,
      decision: 'rotate-plume-tokens-daily',
      verifications: ['verify-token-rotation'],
      questions: [],
    ),
    LineageItemDto(
      name: 'token-renewal-frame',
      title: 't',
      status: CardStatus.open,
      decision: 'rotate-plume-tokens-daily',
      verifications: [],
      questions: [],
    ),
    LineageItemDto(
      name: 'audit-log-auth',
      title: 't',
      status: CardStatus.done,
      decision: 'plume-identity-is-token',
      verifications: [],
      questions: [],
    ),
    LineageItemDto(
      name: 'scoped-invitations',
      title: 't',
      status: CardStatus.inProgress,
      decision: 'invitations-are-scoped',
      verifications: ['verify-scoped-invitations'],
      questions: [],
    ),
    LineageItemDto(
      name: 'sso-invitations',
      title: 't',
      status: CardStatus.open,
      decision: 'invitations-are-scoped',
      verifications: [],
      questions: [],
    ),
    LineageItemDto(
      name: 'rejoin-replay',
      title: 't',
      status: CardStatus.waiting,
      decision: 'token-revocation-on-rejoin',
      verifications: [],
      questions: [],
    ),
  ],
  verifications: [
    LineageItemDto(
      name: 'verify-token-rotation',
      title: 'v',
      status: CardStatus.open,
      verifies: 'token-rotation',
      verifications: [],
      questions: [],
    ),
    LineageItemDto(
      name: 'verify-scoped-invitations',
      title: 'v',
      status: CardStatus.open,
      verifies: 'scoped-invitations',
      verifications: [],
      questions: [],
    ),
  ],
  questions: [],
  reworks: [],
);
