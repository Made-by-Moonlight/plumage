ALTER TABLE items ADD COLUMN project TEXT;

UPDATE items SET project = (
    SELECT MIN(sent.project) FROM chat_drafts sent
    WHERE sent.name = items.name AND sent.sent_at IS NOT NULL
        AND items.decided_in = sent.work || '-d' || sent.decision
)
WHERE decided_in IS NOT NULL AND (
    SELECT COUNT(DISTINCT sent.project) FROM chat_drafts sent
    WHERE sent.name = items.name AND sent.sent_at IS NOT NULL
        AND items.decided_in = sent.work || '-d' || sent.decision
) = 1;

UPDATE items SET project = (
    SELECT MIN(taken.project) FROM chat_decisions taken
    WHERE items.decided_in = taken.work || '-d' || taken.number
)
WHERE project IS NULL AND decided_in IS NOT NULL AND (
    SELECT COUNT(DISTINCT taken.project) FROM chat_decisions taken
    WHERE items.decided_in = taken.work || '-d' || taken.number
) = 1;

WITH RECURSIVE above (item, origin, hops) AS (
    SELECT name, COALESCE(verifies, reworks, parent), 1 FROM items
    WHERE project IS NULL AND COALESCE(verifies, reworks, parent) IS NOT NULL
    UNION ALL
    SELECT above.item, COALESCE(next.verifies, next.reworks, next.parent), above.hops + 1
    FROM above JOIN items next ON next.name = above.origin
    WHERE next.project IS NULL AND above.hops < 1000
        AND COALESCE(next.verifies, next.reworks, next.parent) IS NOT NULL
)
UPDATE items SET project = (
    SELECT MIN(origin.project) FROM above JOIN items origin ON origin.name = above.origin
    WHERE above.item = items.name
)
WHERE project IS NULL;

UPDATE items SET project = (
    SELECT MIN(user_of.project) FROM items user_of
    WHERE user_of.repo = items.repo AND user_of.withdrawn_by IS NULL
)
WHERE project IS NULL AND repo IS NOT NULL AND (
    SELECT COUNT(DISTINCT user_of.project) FROM items user_of
    WHERE user_of.repo = items.repo AND user_of.withdrawn_by IS NULL
) = 1
    AND NOT EXISTS (
        SELECT 1 FROM items origin
        WHERE origin.name = COALESCE(items.verifies, items.reworks, items.parent)
    );

WITH RECURSIVE above (item, origin, hops) AS (
    SELECT name, COALESCE(verifies, reworks, parent), 1 FROM items
    WHERE project IS NULL AND COALESCE(verifies, reworks, parent) IS NOT NULL
    UNION ALL
    SELECT above.item, COALESCE(next.verifies, next.reworks, next.parent), above.hops + 1
    FROM above JOIN items next ON next.name = above.origin
    WHERE next.project IS NULL AND above.hops < 1000
        AND COALESCE(next.verifies, next.reworks, next.parent) IS NOT NULL
)
UPDATE items SET project = (
    SELECT MIN(origin.project) FROM above JOIN items origin ON origin.name = above.origin
    WHERE above.item = items.name
)
WHERE project IS NULL;

UPDATE items SET project = (
    SELECT MIN(user_of.project) FROM items user_of
    WHERE user_of.repo = items.repo AND user_of.withdrawn_by IS NULL
)
WHERE project IS NULL AND repo IS NOT NULL AND (
    SELECT COUNT(DISTINCT user_of.project) FROM items user_of
    WHERE user_of.repo = items.repo AND user_of.withdrawn_by IS NULL
) = 1;

WITH RECURSIVE above (item, origin, hops) AS (
    SELECT name, COALESCE(verifies, reworks, parent), 1 FROM items
    WHERE project IS NULL AND COALESCE(verifies, reworks, parent) IS NOT NULL
    UNION ALL
    SELECT above.item, COALESCE(next.verifies, next.reworks, next.parent), above.hops + 1
    FROM above JOIN items next ON next.name = above.origin
    WHERE next.project IS NULL AND above.hops < 1000
        AND COALESCE(next.verifies, next.reworks, next.parent) IS NOT NULL
)
UPDATE items SET project = (
    SELECT MIN(origin.project) FROM above JOIN items origin ON origin.name = above.origin
    WHERE above.item = items.name
)
WHERE project IS NULL;
