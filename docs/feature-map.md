# Feature map

Shared names for every user-facing feature, so humans and agents mean the same thing.
One row per feature; update it in the same change that adds or renames a feature.

| Name | Surface | Where it lives | What the user does |
|---|---|---|---|
| Board | GUI, TUI, `plumage board` | `client/app` `BoardActions::load`, `client/domain` `BoardView` | Watches items move from open to in progress to done |
| Add item | `plumage add` | `backend/app` `AddItem` | Puts a work or verification item on the board, with its goal, scope, checks and links; work needs an outcome |
| Show item | `plumage show` | `client/app` `BoardActions::show`, `backend/app` `GetItem` | Reads everything known about one item, including its progress log and result |
| Default checks | `plumage-server --default-check` | `backend/domain` `DefaultChecks` | Gives new work in a repo its usual checks when it names none |
| Assign item | None; the roost uses it | `backend/app` `AssignItem`, `backend/domain` `Backlog`, `client/app` `BoardActions::assign_item` | Each fresh agent session is given one item for its plume; a plume that already holds one gets that one back |
| Agent session | None; the roost uses it | `client/app` `Harnesses`, `HarnessSession`, `client/adapters/acp` | Runs one agent harness in a workspace: sends it a prompt, follows what it does, and stops it with everything it started |
| Workspace | None; the roost uses it | `client/app` `Workspaces`, `client/adapters/git` | Gives a plume a clean branch for each item, saves what the last one left, picks up after a pause or crash, shows a verifier the commit to check, and puts finished branches on the remote |
| Agent tools | `whoami`, `save_handoff`, `submit`, `ask`, `withdraw_question`, `release` over MCP; the roost attaches them | `client/app` `AgentSession`, `client/adapters/mcp` `Door`, `plumage-relay` | An agent asks who it is and gets its one item with the files in place, saves notes for the next one, hands the item in, with a verdict when it verifies, asks a person, or gives it back |
| Roost | `plumage-roost`; `plumage spawn`, `plumes`, `retry`, `remove` | `client/app` `Roost`, `Keeper`, `RoostControl`, `client/adapters/records`, `client/adapters/control`, `apps/roost` | Runs this machine's plumes: finds each one work, gives every item a fresh session, keeps its claim while the agent is active, and carries on after a crash; removing a plume saves its work, gives its item back and deletes its files |
| Save progress, submit | Agent tools, `plumage submit` | `backend/app` `SaveProgress`, `SubmitItem` | A plume that holds an item adds to its progress log, or records what it made; work is not done until its checks are reported |
| Report checks | `plumage done`, `checks-failed` | `backend/app` `ReportChecks`, `client/app` `BoardActions::report_checks` | Records how the checks of submitted work went: passing closes the work and opens its verification, failing lets the plume submit again |
| Verdict | Agent tool `submit`, `plumage verdict` | `backend/app` `SubmitItem`, `client/app` `BoardActions::judge` | A verifier passes or fails the work with its reasons, which closes the verification |
| Rework | None; a failed verdict makes it | `backend/domain` `Backlog::rework_for` | Puts failed work right from the failed commit, with the verifier's reasons; what needs the work waits for it |
| Question | Agent tool `ask`; GUI Questions, `plumage questions`, `answer`, `more-context`; marked on the board and in the top bar | `backend/app` `AskQuestion`, `AnswerQuestion`, `RequestContext`, `WithdrawQuestion`, `ListQuestions`, `kernel` `Question`, `client/app` `BoardActions::{ask,answer,request_context,withdraw_question,questions}` | A plume that cannot go on without a decision asks a person; its item waits, and goes on from the saved work with the answer. Who cannot decide yet has a plume explain the question first |
| Quit, start Plumage | Top bar menu, launcher entry "Start Plumage", the app when its server is stopped, `plumage-tray --start` | `client/app` `Machine`, `ServiceManager`, `client/adapters/systemd` | Stops the roost with its sessions, this machine's server and the icon, and brings them back as they were; nothing changes about what starts at login |
| Allow item | `plumage allow` | `backend/app` `AllowItem` | A person lets plumes take an item that was reworked too often |
| Claim | `plumage claim` | `backend/app` `ClaimItem`, `backend/domain` `Item::claim` | A person takes one open item in particular for a plume, on a lease; nobody verifies their own work |
| Renew, release | `plumage renew`, `release` | `backend/app` `ActOnClaim` | A plume keeps its lease alive, or gives the item back with a reason; an item it gave up is not assigned to it again |
