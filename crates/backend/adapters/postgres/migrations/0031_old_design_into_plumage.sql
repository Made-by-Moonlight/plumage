ALTER TABLE chat_decisions ADD COLUMN answers TEXT;

CREATE TABLE chat_decision_edits (
    project TEXT NOT NULL,
    work TEXT NOT NULL,
    decision BIGINT NOT NULL,
    number BIGINT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    decided TEXT NOT NULL,
    why TEXT NOT NULL,
    considered TEXT NOT NULL,
    PRIMARY KEY (project, work, decision, number),
    FOREIGN KEY (project, work, decision) REFERENCES chat_decisions (project, work, number)
);

INSERT INTO projects (id, title, created_at)
SELECT * FROM (
    SELECT 'plumage' AS id, 'Plumage' AS title, MIN(started_at) AS created_at
    FROM threads HAVING COUNT(*) > 0
) AS first_thread WHERE true
ON CONFLICT (id) DO NOTHING;

CREATE TABLE moved_design (
    old TEXT PRIMARY KEY NOT NULL,
    work TEXT NOT NULL UNIQUE,
    position BIGINT NOT NULL
);

INSERT INTO moved_design (old, work, position)
SELECT
    threads.id,
    CASE
        WHEN EXISTS (
            SELECT 1 FROM chat_work WHERE chat_work.project = 'plumage' AND chat_work.id = threads.id
        ) THEN threads.id || '-before'
        ELSE threads.id
    END,
    (SELECT COALESCE(MAX(position), 0) FROM chat_work WHERE project = 'plumage')
        + ROW_NUMBER() OVER (ORDER BY threads.started_at, threads.id)
FROM threads;

INSERT INTO chat_work (project, id, position, label, done, waiting, archived)
SELECT 'plumage', moved_design.work, moved_design.position, threads.title,
    threads.closed_by IS NOT NULL, NULL, TRUE
FROM threads JOIN moved_design ON moved_design.old = threads.id;

UPDATE items SET decided_in = (
    SELECT moved_design.work || '-d' || decisions.number
    FROM decisions JOIN moved_design ON moved_design.old = decisions.thread
    WHERE items.decided_in = decisions.thread || '-d' || decisions.number
)
WHERE decided_in IN (
    SELECT decisions.thread || '-d' || decisions.number
    FROM decisions JOIN moved_design ON moved_design.old = decisions.thread
    WHERE moved_design.old <> moved_design.work
);

CREATE TABLE moved_messages (
    work TEXT NOT NULL,
    by_name TEXT NOT NULL,
    at BIGINT NOT NULL,
    body TEXT NOT NULL,
    old TEXT NOT NULL,
    part BIGINT NOT NULL,
    number INTEGER NOT NULL
);

INSERT INTO moved_messages (work, by_name, at, body, old, part, number)
SELECT moved_design.work, threads.started_by, threads.started_at, note, threads.id, 0, 0
FROM (
    SELECT id, rtrim(
        CASE WHEN tags <> '' THEN 'Tags: ' || tags || '. ' ELSE '' END
        || CASE WHEN issues <> '' THEN 'About ' || replace(issues, chr(10), ', ') || '. ' ELSE '' END
        || CASE WHEN opened_for IS NOT NULL THEN 'Opened for item ' || opened_for || '. ' ELSE '' END
        || CASE WHEN follows <> '' THEN 'Follows ' || replace(follows, chr(10), ', ') || '.' ELSE '' END
    ) AS note
    FROM threads
) AS notes
JOIN threads ON threads.id = notes.id
JOIN moved_design ON moved_design.old = threads.id
WHERE note <> '';

INSERT INTO moved_messages (work, by_name, at, body, old, part, number)
SELECT moved_design.work, by_name, at, body, thread, 1, number
FROM thread_messages JOIN moved_design ON moved_design.old = thread_messages.thread;

INSERT INTO moved_messages (work, by_name, at, body, old, part, number)
SELECT moved_design.work, proposals.by_name, proposals.at,
    'Proposed new work "' || proposed_threads.title || '": ' || proposed_threads.about,
    proposals.thread, 2, proposals.number * 1000 + proposed_threads.position
FROM proposed_threads
JOIN proposals ON proposals.thread = proposed_threads.thread
    AND proposals.number = proposed_threads.proposal
JOIN moved_design ON moved_design.old = proposals.thread;

INSERT INTO moved_messages (work, by_name, at, body, old, part, number)
SELECT moved_design.work, by_name, at,
    'Proposed adding repos: ' || replace(repos, chr(10), ', '), thread, 3, number
FROM proposals JOIN moved_design ON moved_design.old = proposals.thread
WHERE repos <> '';

INSERT INTO moved_messages (work, by_name, at, body, old, part, number)
SELECT moved_design.work, refused_by, refused_at,
    'Could not accept ' || moved_design.work || '-p' || number || ': ' || refusal, thread, 4, number
FROM proposals JOIN moved_design ON moved_design.old = proposals.thread
WHERE refused_by IS NOT NULL;

CREATE TABLE moved_base AS
SELECT COALESCE(MAX(number), 0) AS base FROM chat_messages WHERE project = 'plumage';

INSERT INTO chat_messages (project, number, work, by_name, at, body)
SELECT 'plumage',
    (SELECT base FROM moved_base) + ROW_NUMBER() OVER (ORDER BY at, old, part, number),
    work, by_name, at, body
FROM moved_messages;

INSERT INTO chat_decisions (project, work, number, by_name, at, decided, why, considered, answers)
SELECT 'plumage', moved_design.work, decisions.number, decision_wordings.by_name,
    decision_wordings.at, decision_wordings.decided, decision_wordings.why,
    decision_wordings.considered, decisions.answers
FROM decisions
JOIN moved_design ON moved_design.old = decisions.thread
JOIN decision_wordings ON decision_wordings.thread = decisions.thread
    AND decision_wordings.decision = decisions.number
    AND decision_wordings.number = 0;

INSERT INTO chat_decision_edits (project, work, decision, number, by_name, at, decided, why, considered)
SELECT 'plumage', moved_design.work, decision, number, by_name, at, decided, why, considered
FROM decision_wordings JOIN moved_design ON moved_design.old = decision_wordings.thread
WHERE number > 0;

INSERT INTO chat_proposals (project, work, number, by_name, at, decided, why, considered,
    handled_by, handled_at, accepted)
SELECT 'plumage', moved_design.work, number, by_name, at, decided, why, considered,
    handled_by, handled_at, accepted
FROM proposals JOIN moved_design ON moved_design.old = proposals.thread;

INSERT INTO chat_drafts (project, work, proposal, name, position, title, decision, tags, outcome,
    why, repo, checks, paths, out_of_scope, needs, reads, issues, priority)
SELECT 'plumage', moved_design.work, proposal, name, proposed_drafts.position, title, decision, tags, outcome,
    why, repo, checks, paths, out_of_scope, needs, reads, issues, priority
FROM proposed_drafts JOIN moved_design ON moved_design.old = proposed_drafts.thread;

CREATE TABLE moved_drafts AS
SELECT
    thread_drafts.*,
    moved_design.work AS work,
    (
        SELECT proposals.number
        FROM proposals
        JOIN proposed_drafts ON proposed_drafts.thread = proposals.thread
            AND proposed_drafts.proposal = proposals.number
        WHERE proposals.thread = thread_drafts.thread
            AND proposed_drafts.name = thread_drafts.name
            AND proposals.accepted
            AND proposals.handled_by = thread_drafts.sent_by
            AND proposals.handled_at = thread_drafts.sent_at
    ) AS accepted_in,
    ROW_NUMBER() OVER (
        PARTITION BY thread_drafts.thread, thread_drafts.sent_by IS NULL
        ORDER BY thread_drafts.position
    ) AS sent_position,
    (SELECT COALESCE(MAX(number), 0) FROM proposals WHERE proposals.thread = thread_drafts.thread)
        AS proposals_before
FROM thread_drafts JOIN moved_design ON moved_design.old = thread_drafts.thread;

UPDATE chat_drafts SET
    title = moved.title, decision = moved.decision, tags = moved.tags, outcome = moved.outcome,
    why = moved.why, repo = moved.repo, checks = moved.checks, paths = moved.paths,
    out_of_scope = moved.out_of_scope, needs = moved.needs, reads = moved.reads,
    issues = moved.issues, priority = moved.priority, sent_by = moved.sent_by,
    sent_at = moved.sent_at, sent_position = moved.sent_position
FROM moved_drafts AS moved
WHERE chat_drafts.project = 'plumage' AND chat_drafts.work = moved.work
    AND chat_drafts.proposal = moved.accepted_in AND chat_drafts.name = moved.name;

CREATE TABLE moved_hand AS
SELECT thread, name,
    proposals_before + DENSE_RANK() OVER (PARTITION BY thread ORDER BY sent_at, sent_by) AS proposal
FROM moved_drafts
WHERE accepted_in IS NULL AND sent_by IS NOT NULL;

INSERT INTO moved_hand (thread, name, proposal)
SELECT moved_drafts.thread, moved_drafts.name,
    moved_drafts.proposals_before + 1 + (
        SELECT COUNT(DISTINCT sent_at || ' ' || sent_by) FROM moved_drafts AS sent
        WHERE sent.thread = moved_drafts.thread AND sent.accepted_in IS NULL
            AND sent.sent_by IS NOT NULL
    )
FROM moved_drafts
WHERE moved_drafts.sent_by IS NULL;

INSERT INTO chat_proposals (project, work, number, by_name, at, handled_by, handled_at, accepted)
SELECT DISTINCT 'plumage', moved_drafts.work, moved_hand.proposal,
    COALESCE(moved_drafts.sent_by, threads.started_by),
    COALESCE(moved_drafts.sent_at, threads.started_at),
    moved_drafts.sent_by, moved_drafts.sent_at,
    CASE WHEN moved_drafts.sent_by IS NULL THEN NULL ELSE TRUE END
FROM moved_hand
JOIN moved_drafts ON moved_drafts.thread = moved_hand.thread AND moved_drafts.name = moved_hand.name
JOIN threads ON threads.id = moved_drafts.thread;

INSERT INTO chat_drafts (project, work, proposal, name, position, title, decision, tags, outcome,
    why, repo, checks, paths, out_of_scope, needs, reads, issues, priority, sent_by, sent_at,
    sent_position)
SELECT 'plumage', moved_drafts.work, moved_hand.proposal, moved_drafts.name, moved_drafts.position,
    title, decision, tags, outcome, why, repo, checks, paths, out_of_scope, needs, reads, issues,
    priority, sent_by, sent_at,
    CASE WHEN sent_by IS NULL THEN NULL ELSE moved_drafts.sent_position END
FROM moved_hand
JOIN moved_drafts ON moved_drafts.thread = moved_hand.thread AND moved_drafts.name = moved_hand.name;

ALTER TABLE design_usage RENAME COLUMN thread TO work;

UPDATE design_usage SET work = (SELECT moved_design.work FROM moved_design WHERE moved_design.old = design_usage.work)
WHERE work IN (SELECT old FROM moved_design WHERE old <> work);

DROP TABLE moved_hand;
DROP TABLE moved_drafts;
DROP TABLE moved_base;
DROP TABLE moved_messages;
DROP TABLE moved_design;
DROP TABLE proposed_threads;
DROP TABLE proposed_drafts;
DROP TABLE proposals;
DROP TABLE thread_drafts;
DROP TABLE decision_wordings;
DROP TABLE decisions;
DROP TABLE thread_messages;
DROP TABLE threads;
DROP TABLE designers;
