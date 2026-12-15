# Feature map

Shared names for every user-facing feature, so humans and agents mean the same thing.
One row per feature; update it in the same change that adds or renames a feature.

| Name | Surface | Where it lives | What the user does |
|---|---|---|---|
| Board | GUI, TUI, `plumage board` | `client/app` `BoardActions::load`, `client/domain` `BoardView` | Watches items move from open to in progress to done |
| Add item | `plumage add` | `backend/app` `AddItem` | Puts a work or verification item on the board |
| Claim | `plumage claim` | `backend/app` `ClaimItem`, `backend/domain` `Item::claim` | A plume takes an open item on a lease; nobody verifies their own work |
| Renew, release, done | `plumage renew`, `release`, `done` | `backend/app` `ActOnClaim` | A plume keeps its lease alive, gives the item back, or finishes it |
