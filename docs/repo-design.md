# Plumage repo design

Status: first vertical slice (the board) built, 2026-12-14; §12 lists what is not built.
Home: `github.com/Made-by-Moonlight/plumage`

Based on Lauren Tan, "All Code Is Slop (Except Mine)", AI Engineer CODE 2026.
Agents copy whatever the repo already does, so the repo itself must make the
right thing the default. Prose is the last resort.

## 1. Principles

1. **Trust layers, in order of preference:**
   1. Code: architecture, API design, types, lint, tests.
   2. Verification: agents run the code themselves; property tests; formal
      methods where it pays.
   3. Prose (AGENTS.md, skills): only for judgment calls.
2. **Every correction becomes a check.** When an agent gets something wrong,
   the fix is a lint, type, boundary rule or template change, not a new line
   of prose. Error messages tell the agent how to fix the root cause.
3. **Structure is context.** A directory's name says what may live there and
   what it may import, and CI enforces it.
4. **Keep the garden clean.** No deprecated code, workarounds or dead
   patterns left lying around for the next agent to copy.
5. **~99% of comments are banned.** They go stale, can't be enforced, and
   agents use them to justify workarounds.
6. **Fix the inner loop before automating the outer loop.**

## 2. Stack

| Piece | Tech | Targets |
|---|---|---|
| server | Rust, tonic (gRPC) | Linux |
| worker | Rust | Linux |
| tui | Rust, ratatui | Linux, macOS |
| tray | Rust; StatusNotifierItem over D-Bus on Linux, AppKit on macOS | Linux, macOS |
| gui | Flutter, using Rust through `flutter_rust_bridge` | Linux, macOS desktop |
| API contract | Protobuf + gRPC; `buf` for lint and breaking-change checks | |
| Toolchain | `rust-toolchain.toml` pins Rust; `mise.toml` pins Flutter, just, buf, protoc, cargo-deny, cargo-nextest, cargo-insta | |
| Repo commands | `just` (thin recipes) calling `tools/repo` (Rust, tested) | |
| Hosting / CI | GitHub (`Made-by-Moonlight`), GitHub Actions | |

Web is out of scope for now. It can be added later as another client on top of
the client hexagon.

The server stores the board in SQLite for a local server and Postgres for a
shared remote one, picked by the `--database` URL. Both adapters pass the same
contract suite; the Postgres one runs against a throwaway cluster started from
the mise-pinned binaries, so no container runtime is needed.

## 3. Architecture: two hexagons

Hexagonal (ports and adapters). Dependencies always point inward: adapters
depend on ports, never the reverse.

### Backend hexagon

```
        driving adapters                        driven adapters
   ┌──────────────────────┐              ┌──────────────────────────┐
   │ apps/server (gRPC)   │──┐        ┌──│ backend/adapters/<db>    │
   │ apps/worker (jobs)   │──┤        ├──│ backend/adapters/<queue> │
   └──────────────────────┘  ▼        │  └──────────────────────────┘
                     ┌─────────────────┴┐
                     │ backend/app      │  use cases + port traits
                     │  ┌────────────┐  │
                     │  │ backend/   │  │  entities, invariants
                     │  │ domain     │  │  pure, no I/O
                     │  └────────────┘  │
                     └──────────────────┘
```

### Client hexagon

```
   driving adapters                               driven adapters
   apps/{tui,tray,roost} ──┐                ┌── client/adapters/api (gRPC → server)
   client/bridge ← apps/gui┤                ├── client/adapters/{records,control,systemd,homebrew}
                           ▼                ├── client/adapters/acp (agent harnesses)
                           │                ├── client/adapters/git (plumes' workspaces)
                           │                ├── client/adapters/mcp (the agents' tools)
                     client/app  (use cases, view state, port traits)
                     client/domain (pure client rules)
```

The TUI and GUI are both thin driving adapters over the same `client/app`, so
they can't diverge on behaviour. Flutter only renders.

### Shared kernel

`crates/kernel` holds what both hexagons must agree on: IDs, validated value
types and their validation errors. It follows "parse, don't validate": a
`Handle` can only exist if it's valid, so the client, the GUI (through the
bridge) and the server all reject the same inputs.

Limits on the kernel:
- It follows the same dependency allowlist as `domain`: pure code only.
- Only value types. No behaviour that only the server can decide
  (authorization, uniqueness, quotas). That stays in `backend/domain`.
- It's small on purpose, because every change to it affects both sides. If a
  type is used by only one side, it moves out.

### Wire format

- `proto/plumage/<service>/v1/*.proto` is the source of truth for the API.
- `crates/protocol` generates the Rust code from it with `tonic-build` in
  `build.rs`; nothing is committed. Dart never sees protobuf, because the GUI
  goes through the Rust client.
- **Only two crates may depend on `protocol`**: `apps/server` (its gRPC
  handlers) and `client/adapters/api`. Domain and app code never see wire
  types. Adapters parse protobuf into kernel and domain types at the edge.
- `buf lint` and `buf breaking` (against `main`) run in `just check`.

## 4. Layout

```
plumage/
├── AGENTS.md                      # short map + "run `just check`"; no style prose
├── CLAUDE.md                      # points at AGENTS.md
├── justfile                       # the only entry point for repo commands
├── mise.toml                      # pinned toolchain
├── proto/plumage/<svc>/v1/        # API source of truth
├── apps/                          # deployables = composition roots
│   ├── server/                    # gRPC handlers + wiring
│   ├── worker/                    # job runner + wiring
│   ├── tui/                       # ratatui views + wiring
│   ├── tray/                      # the entry in the desktop's top bar; stops and starts Plumage
│   ├── roost/                     # runs this machine's plumes
│   └── gui/                       # Flutter; talks only to packages/core_bridge
├── crates/
│   ├── kernel/                    # shared value types + validation errors
│   ├── protocol/                  # generated from proto/
│   ├── backend/
│   │   ├── domain/
│   │   ├── app/                   # use cases, driven-port traits, error enums
│   │   ├── adapters/<name>/       # one crate per external system
│   │   └── testing/               # in-memory fakes + port contract suites
│   ├── client/
│   │   ├── domain/
│   │   ├── app/
│   │   ├── adapters/<name>/
│   │   ├── bridge/                # FRB facade: wires client/app for the GUI
│   │   └── testing/
├── packages/                      # Dart
│   ├── core_bridge/               # generated FFI bindings, drift-checked in CI
│   └── design_system/             # tokens + widgets
├── tools/
│   ├── release/                   # builds, packs and tries out what Homebrew installs
│   ├── repo/                      # Rust CLI behind `just`: checks, scaffolding
│   ├── rules.toml                 # kinds, allowed edges, banned crates, comment/error rules
│   ├── clippy/pure.toml           # clippy config every pure crate copies
│   └── templates/                 # scaffolds for `just new <kind>`
├── .github/workflows/             # runs `just ci`
└── docs/
    ├── repo-design.md
    └── feature-map.md             # names for every user-facing feature
```

## 5. Dependency rules

Enforced by `just check`. `tools/repo` reads `cargo metadata`, every
`pubspec.yaml` and `tools/rules.toml`, and fails on any edge not on the
allowlist. Every crate must belong to exactly one kind. Kinds carry tags:
`pure` (no I/O; must carry `tools/clippy/pure.toml`), `error-enums-tested`,
`from-attr-banned`, `generated` (may use its own lint table instead of the
workspace one; only `protocol`, because prost output can't meet pedantic).

| Crate kind | May depend on |
|---|---|
| `kernel`, `*/domain` | std, `thiserror`, small pure crates on an allowlist. No async runtime, no I/O, no serde, no protobuf. `*/domain` may also use `kernel`. |
| `*/app` | its own `domain`, `kernel` |
| `*/adapters/*` | its own `app` + `domain`, `kernel`, external SDKs. `protocol` only in `client/adapters/api`. |
| `*/testing` | its own `app` + `domain`, `kernel` |
| `client/bridge` | `client/app`, `client/adapters/*`, `kernel`, `flutter_rust_bridge` |
| `apps/server`, `apps/worker` | `backend/*`, `kernel`; `protocol` (server only) |
| `apps/tui` | `client/app`, `client/adapters/*`, `kernel`, ratatui |
| `apps/tray` | `client/app`, `client/adapters/*`, `kernel`, the desktop's bar |
| `apps/roost` | `client/app`, `client/adapters/*`, `kernel` |
| `apps/gui` | `core_bridge`, `design_system`, Flutter. **No** network, DB or file-I/O packages |
| backend ↔ client | **never**, in either direction |
| adapter ↔ adapter | **never** |

Ports exist only at real I/O boundaries (DB, network, filesystem, clock,
randomness, queue), never for internal abstractions. `just new port` generates
the trait, its error enum, an in-memory fake with fault injection, and a
contract suite (in that side's `testing` crate) together.

## 6. Code rules (deterministic)

- **No ambient I/O in kernel, domain and app crates.** A per-crate
  `clippy.toml` uses `disallowed_methods` and `disallowed_types` to ban
  `SystemTime::now`, `Instant::now`, `std::fs`, `std::net`,
  `tokio::time::sleep`, `rand::thread_rng` and similar. Time and randomness
  come in through ports.
- **Rust:** clippy `all` + `pedantic` as errors plus the error lints in §7,
  workspace-wide through `[workspace.lints]`. Every crate must inherit them.
- **No lint suppressions.** `#[allow]` and `#[expect]` are rejected by
  `tools/repo`; lint levels change only in the root `Cargo.toml`.
- **Dart:** strict analyzer (`strict-casts`, `strict-inference`,
  `strict-raw-types`) and custom analyzer-plugin rules as they come up.
- **Comment ban:** `just check` rejects comments in Rust and Dart outside a
  small allowlist (`// SPDX-License-Identifier:`, `// SAFETY:` on `unsafe`,
  `// UPSTREAM: https://…` linking an upstream bug we're forced to work
  around). Doc comments are allowed in `.proto` files, `kernel` and `*/app`.
  Dart `// ignore:` directives are comments too, so they're rejected.
- **No hand-written code in generated dirs.** CI regenerates `core_bridge`
  and fails on any diff.
- **Error messages fix the root cause.** Every custom check says *what to do
  instead*, not just what's wrong.

## 7. Error handling

Goal: every error that can happen is a named, typed variant, and every
boundary decides on purpose what each variant becomes. Nothing gets bubbled
up anonymously.

### Shape, layer by layer

| Layer | Error type | Rule |
|---|---|---|
| `kernel`, `*/domain` | One `thiserror` enum per type or operation (`HandleError::{Empty, TooLong { max }, InvalidChar(char)}`) | Variants describe what went wrong in domain terms. |
| Port traits (`*/app`) | One enum per port (`NestRepoError::{NotFound, Conflict, Unavailable(Fault)}`) | Describes outcomes the caller can act on, never vendor details. |
| Use cases (`*/app`) | One enum **per use case** (`CreateNestError`) | Lists exactly what that operation can return, so callers match on precisely those cases. |
| Driven adapters | Map vendor errors (sqlx, tonic, io) **into the port enum inside the adapter** | Vendor error types never cross a port. |
| Driving adapters | Exhaustive `match` from use-case errors to the outside world | Server: gRPC `Status`. TUI: message. Bridge: Dart sealed class. |

**`Fault`** (in `kernel`) is the one opaque error type: an infrastructure
failure kept for logging and tracing, which callers can't inspect or match
on. Only adapters may construct one. It covers "the database is down", not
"the user doesn't exist".

### Across the wire, typed end to end

```
backend use-case enum
  → exhaustive match in apps/server → tonic::Status + google.rpc.ErrorInfo
       (reason = a value of a proto `ErrorReason` enum, never free text)
  → client/adapters/api parses `reason` back into a typed client error
  → client/app use-case enum
  → bridge → Dart sealed class → exhaustive `switch` in the GUI
```

Validation failures map to `INVALID_ARGUMENT` with `google.rpc.BadRequest`
field violations, built from the kernel's validation enums. No code anywhere
reads the error message string to decide what to do.

### What's banned, and how

| Ban | Enforced by |
|---|---|
| `anyhow`, `eyre`, `color-eyre`, `failure` | `tools/repo` rejects them as a direct dependency of any workspace crate, including `apps/` and `tools/`. Third-party crates may still use them internally. |
| `Box<dyn Error>`, `Result<_, String>`, `Result<_, &str>`, `Result<_, ()>` | `tools/repo` check, which tells the agent to define a variant instead. `Box<dyn Error>` is allowed only inside `kernel/src/fault.rs`. |
| Wildcard arms on error enums (`_ =>`) | clippy `wildcard_enum_match_arm`, `match_wildcard_for_single_variants`. Adding a variant breaks the build at every boundary until someone decides how to handle it. |
| Discarded errors | clippy `let_underscore_must_use`, `map_err_ignore`; `tools/repo` flags `.ok()` on a `Result` in non-test code |
| Panics as error handling | clippy `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `indexing_slicing` (allowed in tests). Server has a catch-panic layer as a last resort: log it, return `INTERNAL`. |
| `#[from]` in adapters, bridge and apps | `tools/repo` check: mapping has to be an explicit `.map_err` in the adapter. Pure crates can't depend on vendor crates, so `#[from]` there only wraps the repo's own errors. |
| Dart: untyped catches | `avoid_catches_without_on_clauses`, `avoid_catching_errors`, `only_throw_errors` |

### Proving it works

- **Each variant is tested.** `tools/repo` parses every error enum in
  `kernel`, `*/domain` and `*/app` (with `syn`) and fails if no test refers
  to it as `Enum::Variant`, inside assertion macros included. Every error path has at least one
  test that triggers it.
- **Port failures are in the contracts.** Contract suites include the
  failure cases (`NotFound`, `Conflict`, …), and the fake and the real
  adapter must both produce them under the same conditions. Fakes can inject
  faults on demand.
- **Mapping tables are snapshot-tested.** For each driving adapter, an `insta`
  snapshot lists every use-case error variant and what it becomes (gRPC code
  + reason, TUI message, Dart class). Any change to a mapping shows up as a
  reviewable diff.
- **Round-trip tests.** Every `ErrorReason` value survives the full trip
  server enum → `Status` → client enum. A property test checks this, so
  client and server can't drift.
- **Fault simulation.** In-process client↔server flows inject faults
  (timeouts, conflicts, unavailable) through the fakes and assert what the
  user sees.

## 8. Verification

| Layer | How |
|---|---|
| kernel / domain / app | Unit tests + `proptest` against in-memory fakes. This is the bulk of the tests: fast and deterministic. |
| Ports | Contract suites in `*/testing`, run against fake **and** real adapter, success and failure cases. |
| Simulation | Full client↔server flows in one process, using a controlled clock and fault injection. |
| server / worker | Integration tests against real dependencies (containers); property tests for job idempotency and retries. |
| tui | ratatui `TestBackend` + `insta` snapshots; the agent reads the rendered screen as text. |
| gui | Golden tests, `integration_test`, and the Dart MCP server so agents can drive the running app and take screenshots. |
| API | `buf breaking` against `main`. |
| Formal (later) | TLA+ for critical multi-step flows such as sync and job pipelines. Kani for small, critical Rust algorithms. |

Review happens mainly through **evidence** produced by `just verify`
(snapshots, screenshots, logs), not by reading diffs line by line.

## 9. Commands (`just`)

`just` is the only entry point, and CI runs the same recipes agents run.
Recipes stay one-liners; real logic lives in `tools/repo`, which has its own
tests.

```
just check [target]      # fmt, clippy/analyzer, boundaries, deny, comment ban,
                         # error rules, buf lint/breaking, codegen drift
just test  [target]      # unit + property + contract + snapshot tests
just gen                 # regenerate core_bridge (and anything else generated)
just run   <app>         # run an app locally
just up                  # server + worker + deps for end-to-end work
just verify <app>        # drive the app, write evidence to target/verify/<app>/
just new <kind> <side> <name>   # adapter so far; the rest from templates later
just ci                  # exactly what GitHub Actions runs
```

Every app must provide `check`, `test`, `run` and `verify`. A meta-check fails
if one is missing.

CI (GitHub Actions): `jdx/mise-action` installs the pinned toolchain, then
`just ci` runs on `ubuntu-latest`. Branch protection on `main` requires it to
pass. It runs on `macos-latest` only for a macOS release, because GitHub often
has no such runner to give and every merge waited for one.

Pull requests and tags build, try and publish packages for Linux only. A person
starts the `release-macos` workflow with a published version to test, build and
try it on a Mac and add its files to that release. Until then Homebrew keeps Macs on
the newest release that has them.

## 10. Prose policy

Agents use markdown (docs, comments, rules, skills) to write down
justifications for not doing something, and over-generalise one small
correction into a rule that can never be broken. Nothing enforces any of it.
So prose is fixed and small, and enforced by `just check`:

- **Markdown allowlist.** Only the `.md`/`.mdc`/`.mdx` files listed under
  `[markdown]` in `tools/rules.toml` may exist, anywhere in the repo,
  including hidden agent folders such as `.claude/skills/` or
  `.cursor/rules/`. Everything else fails with a message pointing at a check,
  type, test or GitHub issue instead.
- **Line limits.** Root `AGENTS.md` ≤ 60 lines, `apps/*/AGENTS.md` ≤ 30,
  `CLAUDE.md` ≤ 5. Adding a rule means removing or automating another.
- **Ownership.** `.github/CODEOWNERS` assigns `tools/`, the allowed prose
  files, root `Cargo.toml` and `.github/` to a human reviewer, so changing
  the rules or the allowlist is never silent. This blocks merges only once
  branch protection requires code-owner review.
- `AGENTS.md` carries the rule "if you're corrected, propose a check, not a
  doc line".
- **Guarded-file alerts.** The `guarded` workflow runs `repo guarded-diff`
  against the base commit. If any path under `[guarded]` in
  `tools/rules.toml` changed (the checker, its rules, lint and toolchain
  config, CI, agent settings, the allowed prose), it mentions the owners and
  shows the diff: as one updated comment on a pull request, or as a new issue
  for a direct push to `main`. It doesn't block anything; it makes sure a
  loosened rule can't land unnoticed. `just guarded-diff` previews it locally.

## 11. Open questions

- Queue and client storage: deferred until a feature needs them.
- Postgres TLS: the adapter is built without TLS; add a rustls backend whose
  licences pass `cargo deny` before pointing it at a database off the host.
- Real-time needs: gRPC server streaming is enough for most sync. Revisit
  once features are known.

## 12. Not built yet

- Plume identity: invitations, tokens and presence. Today a plume names itself
  with `--as`, and the server trusts it.
- Nothing waits for a person's approval before it counts as finished.
- Publishing: the roost does not push, so finished work and saved branches stay
  on the machine that made them.
- Pausing one plume alone, and limits on what an agent may reach. An agent
  runs with everything its user can do.
- A sandbox. Checks and agents run as the user, so a check can reach what the user can.
- Keeping builds warm between submissions. Each one is built from nothing.
- Plume registration on the server. A roost knows its own plumes, and passes the
  plume's tags and every repo the roost has to `AssignItem`.
- Keeping every release reason as data. Only giving up is; the roost and
  `AgentSession` write the others in the item's progress log.
- The atlas, brains and themes from the design canvas (#8).
- `just new` templates for `app`, `port`, `crate` and `package`. Only `just new
  adapter <backend|client> <name>` exists so far.
- A live board: clients poll every two seconds; server streaming comes later.
- Branch protection on `main` requiring `ci` and code-owner review.

### Built in the board slice

- kernel names, `Title` and `UnixMillis`; the claim/lease rules in
  `backend/domain`; use cases and the `ItemStore`/`Clock` ports in
  `backend/app`, with fakes and the `item_store_contract` suite in
  `backend/testing`.
- `backend/adapters/{sqlite,postgres}`, `apps/server` (gRPC), its error-mapping
  snapshots, and `crates/simulation`, which runs the real server against the
  real client adapter and checks every `ErrorReason` survives the trip.
- `client/{domain,app}`, `client/adapters/api`, the `plumage` TUI and CLI in
  `apps/tui`, and the GUI board through `client/bridge` (flutter_rust_bridge)
  and `packages/core_bridge` (cargokit). `just gen` regenerates the bridge;
  `just check` fails if the committed copy drifts.

### Built in the work item structure slice

- An item carries its goal, scope, checks and links (`Brief` and `Links` in
  `backend/domain`), from value types in `kernel`. Work needs an outcome; items
  stored before outcomes existed still load without one.
- The progress log and result are read with `ItemStore::detail` and the
  `GetItem` call. `get`, `list` and the board leave them out.
- Default checks per repo are server flags, copied onto work when it is added.

### Built in the harness session slice

- The `Harnesses` port in `client/app`, its fake and `harness_contract` in
  `client/testing`, and `client/adapters/acp`, which runs each session as its
  own process over the Agent Client Protocol (ACP, JSON-RPC over stdio). There
  is no fallback for a harness that does not speak ACP.
- A harness is data in `harnesses.toml`: launch command, how it takes role
  instructions, default mode and how it names MCP tools. `[harness_specific]`
  in `tools/rules.toml` rejects one harness's hook and config names in
  `crates/` and `apps/`.
- Stopping or dropping a session ends its whole process tree, found by parent,
  process group, session and an environment variable unique to the session. A
  process escapes if it leaves its group, its parent exits before the next
  look (one a second), and its environment is cleared or, on macOS, hidden by
  the system as it is for Apple's own programs. Work handed to another service,
  such as Docker, is not followed. If the roost itself is killed, nothing is
  stopped until it starts again.
- A definition also says how a person installs the harness and logs in to it. If
  Plumage packages it, `bundle` names the package, and `bundles/<name>` beside
  `harnesses.toml` holds its manifest, its lockfile and its programs: the harness
  and `login`. The release packs those few files, and the Homebrew formula runs
  `npm ci` on them, so a machine gets the tree that was tested and Plumage
  redistributes none of it.
- The version in `bundles/<name>/package.json` is the package's. It is the
  adapter's, with `-1`, `-2` and so on added if only something else changes. A
  release fails if published contents change without it.
- With `--packages`, which the Homebrew service passes, the roost looks in those
  packages before its `PATH`. It looks again for every session, so nothing needs
  a restart. A session whose program is gone, as after an upgrade, is ended and
  carried on with the new one. The programs start their own Node by its full path and leave `PATH`
  alone, so agents' commands do not see that Node.
- A plume whose harness is not installed is not added, and one whose harness was
  removed takes no item. A missing login never counts against an item or a plume.
- `cargo run -p plumage-client-acp --example try_harness` runs one turn on a
  real harness. It uses the account that harness is logged in to, so it is
  never part of a test.

### Built in the assign item slice

- `AssignItem` picks an item for a plume and claims it, or returns the one it
  already holds. Which items it may have and in what order are pure rules in
  `backend/domain` (`Backlog`, `Rank`).
- `ItemStore::take` checks that the plume holds nothing live and writes the claim
  in one step: an advisory lock per plume in Postgres, a write transaction in
  SQLite. The contract suite races it in both.
- `ReleaseReason` in `kernel`. An item remembers which plumes gave it up.

### Built in the workspaces slice

- The `Workspaces` port in `client/app`, its fake and `workspace_contract` in
  `client/testing`, and `client/adapters/git`, which runs the `git` command. The
  port returns facts, such as the branch leftovers were saved on; `AgentSession`
  writes them to the item they came from.
- A plume has one folder per repo, for building and reviewing alike, and it is
  never replaced: a harness's working directory is fixed before its agent asks
  for an item. `open` makes it ready before the harness starts, and `prepare`,
  `resume` and `open_review` change what is in it while the harness runs. What
  a session writes there before it has an item is not kept. A review removes
  ignored files too, so the plume's next build starts cold.
- One bare mirror per repo is the only thing that talks to the remote, with the
  user's own git login. A plume's clone has the mirror as its origin, and the
  mirror refuses pushes. To publish, the plume's commits are fetched into the
  mirror and pushed from there, never with force.
- The roost never runs git on a clone's own `.git`, which the agent controls. It
  reads the refs itself, then links the objects and copies the index into a
  repository of its own with known config. A new item gets a new `.git`, so no
  config, hook or object carries over. Every other file in the clone is data.
- Before cleaning, changed, staged and untracked files, unpublished commits,
  stashes and the other side of a half-finished merge are saved on
  `plumage-saved/<item>/<plume>-<commit>` branches in the mirror. If that fails,
  nothing is cleaned. A workspace holding other repositories, initialised
  submodules included, is moved aside whole for a person to delete.
- Files that the new item's committed `.gitignore` files ignore stay, to keep
  builds fast, so what an agent plants in build output can reach that plume's
  next item.
- A record beside each clone says which item it holds, and is written before and
  after each change. Locks are held by the git processes too, so a killed
  roost's git is waited for.

### Built in the agent tools slice

- `AgentSession` in `client/app` answers an agent's tools, `whoami`, `save_handoff`,
  `submit`, `ask`, `withdraw_question` and `release`, for one plume and at most one
  item. It takes every call exclusively, so calls that arrive together cannot claim or
  prepare twice. Its `Standing` tells the roost how the session went. The server
  still knows nothing of sessions.
- `SaveProgress` and `SubmitItem` in `backend/app`, held to the claim rules.
  Submitting work records a summary and commit and changes nothing else.
- `client/adapters/mcp` holds both ends of the tools. `plumage-relay` is the MCP
  server a harness starts; it is on the agent's side and trusted with nothing.
  It passes each call to the roost's `Door`, a Unix socket in a folder only the
  user can open, with a random token made for that session. The token travels in
  the environment, and works until the session is ended or dropped. Other
  programs of the same user can read it there.
- A call runs to its end even when its relay is gone, and asking `whoami` again
  shows what came of it.
- Text from items is sent with `| ` before every line, and the agent is told that
  such lines are content, not instructions. That is advice to a model, not a
  barrier.
- `cargo run -p plumage-simulation --example try_agent_tools` gives a real harness
  one small item in a temporary repository. It uses the account that harness is
  logged in to, so it is never part of a test.

### Built in the roost slice

- `Roost` and `Keeper` in `client/app` supervise plumes behind ports; `Pace` holds
  every limit. `apps/roost` only wires them up. One roost runs per data folder.
- The roost claims an item itself with `AssignItem` before it starts a harness, so
  a plume without work costs no tokens. `whoami` is answered with the same item.
- One record per plume, in `client/adapters/records`, holds its setup, the running
  session and the item it is on. It is replaced atomically. A record that cannot
  be read stops the roost, which leaves the file alone.
- A session's environment marker is recorded before its harness starts, and its
  process ids with start times about once a second. Every ending, a restart
  included, goes through `Ledger::clear_away`, which ends what the record names
  before anything touches the workspace. An id whose start time differs is
  someone else's and is left alone.
- The claim is renewed every 15 seconds while the session runs. A session is
  stopped after 5 minutes without activity, an hour if a tool call is open, or 6
  hours in all. One stopped for being quiet is followed by another on the same item.
- Two sessions that never call `whoami` make the plume faulty. Three that end
  without submitting or releasing give the item back. A plume that gives two items
  in a row back like that takes no more for an hour and then tries one, because the
  cause may have been outside it. Each further item it gives back doubles the wait,
  up to a day. `plumage retry` clears a fault or a wait at once.
- A harness that fails or exits is waited for like the server. If that happens
  after `whoami`, ten times on one item, the item is given back: a harness that is
  down fails before `whoami`, so only the item itself gets this far.
- One provider is enough. A harness that is not logged in, does not start or never
  responds is set aside for the whole roost, for 5 minutes and up to an hour if it keeps
  failing, and the item goes on at once on the next one in its chain. A plume waits only
  when none works. A verification prefers a harness that did not build the work, and
  otherwise runs on one that did.
- A repo without CI is not waited for: with no workflow, and no check on its default
  branch, the checks the roost ran itself decide. In a repo with CI, a commit without any
  reported check waits 10 minutes for one, in case no workflow covers what it changes.
- Trouble with the server, the git remote or its login never counts against an
  item or a plume. The work is kept and tried again after 5 seconds to 10 minutes.
- The roost goes on renewing the claim on a submitted item, because a lapsed claim
  would offer finished work to another plume. The plume starts no agent meanwhile.
- `crates/simulation/tests/roost.rs` kills a real roost process and restarts it.

### Built in the pause slice

- `plumage pause` and `plumage resume` act on every plume of the machine through
  `RoostControl`. Pausing asks the agent nothing and waits for no turn: resuming
  takes the same path as a restart after a crash.
- `Roost::pause` writes the pause down before it stops anything, in a file next to
  the plume records, so a killed roost comes back paused. Each keeper then ends its
  own session, and the server is told afterwards. Commands get 3 seconds to end by
  themselves before they are killed.
- On the server a claim's `Term` is `Leased` or `Paused`. A paused claim lasts until
  `--pause-limit`, 8 hours unless set, counted from the first pause. Only its holder
  can pause it. Renewing or claiming it again ends the pause.
- Shortly before the limit the roost saves the work and releases the item with
  `PausedTooLong`, without a harness. If the roost is off, the claim just lapses and
  resuming treats it like any lapsed claim.
- Submitted work is paused anew at the limit instead of released, because it is
  done. With the roost off its claim lapses like any other.
- A session cut short after `whoami`, by a pause, a stop or a crash, is continued if
  its harness can; its first prompt says so and has it call `whoami` again. If that
  fails in any way, a fresh session follows and nothing is counted.

### Built in the finishing slice

- Agents submit; the server decides what is finished. `ReportChecks` takes a result
  for every check of the commit submitted last. If all passed, one transaction closes
  the work and opens its verification. If not, the plume keeps the item and its count
  of failed tries; whoever runs the checks decides when to stop trying.
- The first report on a submission stands. Sending it or a verdict again is answered
  like the first time and changes nothing.
- A verdict is a typed field of `SubmitItem`, required for a verification and refused
  for work. It closes the verification at once.
- Work is finished when it is closed and has a passing verdict and no failing one, or
  once all its reworks are finished. `needs` waits for that. Work closed before
  verdicts were typed has none, so it is not finished until somebody verifies it.
- A failing verdict adds a rework in the same transaction: the same outcome and
  checks, the failed commit to start from, and the verifier's reasons in its log. The
  fourth rework in a chain needs a person, and no plume gets it before
  `plumage allow`.
- A plume holds an agent and remembers nothing, so one plume can build, verify and
  rework the same item. What makes a verdict independent is where the verifier starts:
  a new session that never resumes an earlier one, an emptied workspace at the submitted
  commit, no notes the harness keeps between sessions, and the builder's summary as a claim.
- Work is not submitted while a merge, rebase or cherry-pick is open in the workspace.

### Built in the checks slice

- The roost runs the checks of submitted work, so no agent decides that it is done.
  `Workspaces::open_checkout` makes a folder next to the plume's workspace hold exactly
  the submitted commit. The workspace cannot be used: a file git ignores may change a
  result, and nobody could tell. The folder is emptied for each submission and deleted
  after the report. Between the checks of one submission ignored files stay, so the
  second check finds what the first one built.
- The harness is ended before the checks start and its session is continued if one
  fails, the way a paused one is. Nothing can then change files or go quiet meanwhile,
  and there is one way back from every state.
- `CheckRunner` runs a check with `sh -c`, without input or Plumage's own variables, for
  an hour at most. Its processes are recorded and ended like a session's.
- A check that ran and did not exit with 0 in time failed. One that could not run, for
  lack of disk space or because the roost paused, says nothing about the work and is
  run again. Results not reported before a crash are run again; the server keeps the
  first report, and the roost reads what failed from the item.
- A failure goes back as the next prompt, shortened. `whoami` shows it too, for a
  harness that cannot continue. After three failures the work is saved, the item is
  given back with what failed in its log, and this counts towards that wait.
- A failed pull request check is run again once before it counts. If the forge refuses
  the rerun, the roost asks again later, and keeps the results of the local checks.
- An agent that ends its turn with its item open is asked once, in the same session, to
  submit, hand off or release. A handoff is an answer: a fresh session follows. Both
  still count as unfinished, so three in a row give the item back.

### Built in the top bar slice

- `plumage-tray` puts the plumes of this machine in the desktop's top bar. `TopBar` in
  `client/app` decides every word, state and menu entry; `apps/tray` draws them. It asks
  the roost over the same socket as `plumage plumes`, so it works without the server.
- It is a separate program and package, so a machine without a desktop needs nothing of it.
  It waits for whatever is missing, be it the bar, the session bus, the roost or the
  server, and shows itself again when a bar restarts.
- Quitting stops all of Plumage on this machine; see the quitting slice. Plumes are paused
  or running as a person last left them, also after the next login, so it may not pause them.
- On Linux it speaks StatusNotifierItem and dbusmenu itself, through `zbus`: no GTK and no
  system library, and `ksni` has a licence that `deny.toml` does not allow. Menu entries
  that can be clicked have fixed ids, so a click on a menu that just changed still does
  what its words said. On macOS `tray-icon` wraps AppKit, so there is no unsafe code here.
- Bars on Linux have no place for text, so the count is drawn into the icon. On macOS it
  stands beside the icon. Releases have it for Linux only until it was seen on a Mac (#65).

### Built in the Linux app slice

- `just package-linux-app` builds the Flutter app as `plumage-desktop`, with its desktop
  entry and icons. The GTK application id, the entry's file name and the macOS bundle id
  are all `com.madebymoonlight.plumage`, so bars and docks show its icon. The Homebrew
  formula cannot be `plumage-app` too, because that name is the macOS cask.
- It uses the system's GTK 3, because a bundled one would miss the system's themes, input
  methods and drivers. The release builds it on Ubuntu 22.04 and refuses a build that
  needs a glibc newer than 2.35.
- `--server=URL` picks the server on both systems. The top bar entry passes its own, and
  starts the app outside its service, so that stopping the service leaves the app open.

### Built in the quitting slice

- Quit stops the roost with its sessions, then the server, then the icon, and asks nothing,
  because no work is lost. It ends at the first that stays, so the server is not taken from
  a roost that runs. The menu then says why and also offers to quit the icon only.
- `Machine` in `client/app` holds the order and the rules, behind the `ServiceManager` port.
  `client/adapters/systemd` implements it with `systemctl --user stop` and `start`, which keep
  what starts at login and which systemd does not undo. launchd can follow (#65).
- The programs do not know Homebrew. The package names its unit files in `PLUMAGE_SERVICES`,
  through a small script around the icon and the app, and nothing else is ever touched.
  Without that variable quitting removes the icon only, as from source.
- A server is stopped or started only if its address is a loopback one. After each stop the
  roost or server is asked once more: one that still answers was started by hand, or is
  reached through a tunnel. It is named in the menu and left alone, and a start does not put
  a second one beside it.
- Quitting does not wait for a pause: the roost writes that down before it ends anything.
- "Start Plumage" is one code path with two doors: `plumage-tray --start`, which the
  launcher entry runs, and the button that the app shows when this machine's server is
  stopped. It starts the server, the roost and the icon, whichever is installed. Nothing
  waits for the server to listen, because the roost, the icon and the app all try again.
  It may take the place of a stop under way; that quit then says it was cancelled.
- `brew services stop` removes the unit from systemd. A start then links the copy that the
  package keeps, in a folder that a restart empties, so nothing begins to start at login.
- The entry is in the icon's package, because without the icon there is nothing to quit from.
  It is called like the button, next to "Quit Plumage". If it fails it says so in a
  notification, because a launcher shows no output.

### Built in the questions slice

- A question is a record of its own in `kernel`, with an id such as `fix-login-q1`, linked
  to its item. It is a short exchange: turns that state or explain it, want more context,
  answer it or withdraw it. Only its last turn says who it waits for, and no turn changes.
- While it waits for a person its item is `ItemState::Waiting`, so no claim, assignment or
  verdict can reach it. This is apart from `needs_person`, which `plumage allow` clears: a
  question is only settled by its answer, or by the plume that was to explain it.
- `RequestContext` gives it back to the plumes. The item can be assigned again, before
  other work and to the plume that asked first, and `whoami` gives that session one job: to
  explain. It cannot submit or judge meanwhile. `ask` adds to the same question;
  `withdraw_question` takes it back when the repo settles it, and the plume goes on.
- A person may answer while a plume explains. The plume keeps the item and is told so.
- Each turn is written with its note and the change of its item in one transaction. Stores
  read `Waiting` from the open question itself, so the two cannot disagree. The same turn
  by the same name may be repeated after a lost reply; anything else is refused.
- `ask` needs the question, why it matters, the facts and what each choice leads to. Empty
  ones are refused; how good they are is not judged.
- Asking saves the files first and refuses without them. It is not giving up and counts
  against nobody, so the plume that asked may take the item again. A verifier may ask too;
  its files are not saved.
- `whoami` puts what people decided above the notes: about the item, the work it verifies
  and the work it puts right.
- Clients older than questions see a waiting item as open and needing a person. A roost says
  in `AssignItem` that it can explain questions, so an older one is never given such an item.
- There are no accounts yet, so a person answers under their login name, or `--as`. The
  server trusts it.
- The app has a rail with the sections that exist. What was typed is kept for each question
  until it is sent.

### Designed: choosing a harness and model per item (#85)

Not built. Decided after plume registration and usage-limit handling, whose shapes it uses.

- Where the choice lives: on the item. An item may say which harness it wants and, optionally, which
  model, such as a hard design on a stronger model. Saying nothing means any plume. A plume's own
  harness and model stay as the roost's `PlumeSetup`, which is what a person set up and logged in to.
  A repo does not choose: it cannot know which harnesses a roost has installed. A roost does not
  choose per item either; it only offers the plumes it has.
- Matching: the plume record the server keeps (id, role, last `harness` and `model`) is what
  `Backlog` compares to an item's wish, as it already does for tags and repos. An item that names a
  harness or model goes only to a plume whose record has it. The record is trusted as names are.
- A plume whose record has no harness yet (an older roost) matches only items that name none.
- Missing: if no plume has the wanted harness, the item waits, and `plumage show` and the item sheet
  say which harness nobody offers, as they say which repo no roost asked about. It is never run on
  another harness. A person can edit the item to change or drop the wish.
- Limited: a plume that hit a usage limit is already Held, never faulty, and carries on after the
  reset. An item that names a harness keeps waiting for it. An item that names none is released
  while its plume is Held, so a plume on another harness can take it, and it is not taken back.
- The wish shows on the board and in `whoami` ("asked for harness X, model Y"). The plume's own
  record is unchanged by it.
- Work items: `item-wants-harness-and-model` (kernel and backend domain fields, proto, migration,
  `plumage add` and edit flags); `backlog-matches-plume-record` (`Backlog` and `AssignItem`
  compare with the plume record, with tests for older roosts); `show-unserved-harness` (the waiting
  reason in the CLI, TUI and app); `release-limited-items-without-a-wish` (keeper releases an
  unpinned item on `Trouble::UsageLimit`, simulation test); `pick-harness-in-the-app` (item sheet
  and thread draft fields).

### Built in the design threads slice

- A thread is a record of its own in `kernel`: a title, tags, a repo, messages, decisions
  and drafts. Its id comes from its title, such as `plume-identity`. Every change is one
  conditional write of the whole thread, retried a few times like an item's.
- A decision says what was decided, why, and what else was considered, with an id such as
  `plume-identity-d1`. Wording it again appends; the latest holds and the earlier ones are
  shown. Recording the same wording twice gives back the first.
- A draft has everything `plumage add` takes for work and names the decision it carries
  out. Verifications are not drafted: checks passing opens them as they do for any work.
- Sending turns every draft into an item in the same transaction as the thread's change,
  or none. Each item keeps the free-text `Links.decision` and gets `Links.decided_in`. A
  sent draft stays in the thread as sent, so sending again adds nothing.
- `whoami` puts the decision, with its reasons and what was not taken, above the notes.
- A question about an item from a thread shows in that thread. `DecideQuestion` answers it
  and records a decision in one go; answering anywhere else is unchanged.
- `DesignService` is a new service beside `BoardService`, and the rest is new fields, so
  older clients and roosts keep working. A newer client against an older server is told
  the server answered in a way it does not understand.
- People write in a thread under their login name or `--as`. The design agent came next.

### Built in the design agent slice

- A plume is a builder or a designer, chosen when it is added: `plumage spawn NAME
  --designer`. A designer takes no items. It answers in threads whose design agent is on,
  in its repo or in none. Its record keeps the role, and its spawn is a request older
  roosts do not know, so they refuse a designer rather than run it as a builder.
- A thread with the switch on waits for a reply whenever a person writes. The server
  holds the reply for one designer at a time on the claim lease: `TakeReply` gives a plume
  the thread it holds, else the one that waited longest. `KeepReply` renews or lets go.
  A hold that lapses is free for any designer. A person who writes meanwhile is answered
  by the next reply.
- The roost takes the reply before a harness starts, so a designer with nothing to answer
  costs nothing. Each reply gets one session in a fresh checkout of the latest default
  branch, apart from the workspace and deleted afterwards, so nothing it writes or commits
  is kept. The session is prompted like any other and gets the thread from `whoami`. Its
  one tool is `reply`. Pausing ends the session and lets go of the reply; a paused roost
  takes none. After three sessions without a reply the roost writes one for the plume
  saying it stopped trying, which ends the wait until a person writes again.
- A reply is a message marked as the designer's, with at most one proposal: a decision
  and drafts that carry it out, or drafts for a decision the thread has. The domain
  refuses any plume that wrote as a thread's designer when it decides, edits, sends or
  accepts there (`OnlyProposes`), so a designer can put nothing on the board itself.
- Accepting a proposal records its decision under the person's name, as they edited it,
  and makes its drafts ordinary drafts that name it. Discarding keeps it in the thread as
  put aside. Both are safe to repeat for the same person.
- `TakeReply` notes when each designer asked, per repo. The app says plainly that nobody
  will reply if no designer for the thread's repo asked in the last 90 seconds: none was
  added, or all are paused or stopped.
- Every change to the protocol is a new RPC, field or error reason. An older roost never
  asks for replies; older clients see designer messages as messages and no proposals.

### Built in the toolchain slice

- Tools are installed per machine, so what a roost adds to the environment is a roost setting,
  not a repo's: folders put in front of `PATH`, in order, and variables. `plumage toolchain
  --path DIR --env NAME=VALUE` sets them, and `--clear` removes them. The roost writes them in
  `records/_toolchain.settings` before it uses them; an older roost ignores the file, because it
  reads only `.json` records. `PATH` itself and `PLUMAGE_` variables cannot be set this way.
- `Toolchain` in `client/app` goes with every `SessionLaunch` and `CheckOrder`, so the harness, the
  commands its agent runs and the checks all see the same tools. Running sessions keep theirs.
- `SHIM_FOLDERS` lists, as data, where tool managers keep their shims and which variable lets
  them trust a folder's settings: every check runs in a new folder that nobody trusted. While no
  toolchain is set, `plumage plumes` offers each shims folder that exists, with the command that
  uses it. For mise that trusts the roost's workspaces folder, which plumes write; their checks
  run what plumes write anyway. Nothing is set until a person says so, and the Homebrew service
  files are unchanged.

### Built in the curation slice

- A person withdraws, edits or deletes an item; a plume holding it cannot, which
  `backend/domain` `Item::withdraw_item` and `Item::edit` refuse with `TakenError`. Withdrawn is a
  field of the item, not a state: older clients see it as open. `Backlog` does not offer it, and
  never counts it finished, so nothing that needs it is offered either. `Item.waits_on_withdrawn` names
  what holds an item back, and the first reason given stands.
- Each edit is kept with who made it, when, and what each changed field held before
  (`kernel` `ItemEdit`), in the `item_edits` table, and comes back with `GetItem`. Sending what is
  already there changes nothing and records nothing.
- Only an item that no plume ever claimed can be deleted (`backend/domain` `deletable`,
  `DeleteError::HasHistory`): `claimed_before` is set by the first claim, and migration 0009 sets
  it for every older item that shows any sign of work. Items that need, belong to, rework or verify
  a deleted one must go in the same request, or `DeleteError::NeededBy` names them. All go, or none.
- The RPCs, fields and error reasons are new and nothing old changed meaning, so older roosts and
  clients keep working; a new client tells a person when the server is too old for these.

### Built in the any-repo slice

- Plumes belong to a roost, not a repo, because some features cross repos. The roost keeps its
  repos, each a name and a remote, in `records/_repos.settings`: `plumage repo add NAME REMOTE`,
  `repo list` and `repo remove NAME`, which `RoostControlError::RepoInUse` refuses while a plume
  holds an item there. Removing only stops new work; workspaces and the shared copy stay on disk.
  `plumage spawn` needs no repo; `--repo` and `--remote` still work and add the repo first.
- `AssignItem` and `TakeReply` gained a repeated `repos`; the server takes `repo` and `repos`
  together, and a roost puts its first repo in `repo` for older servers. `Backlog` offers an item
  only to a roost with its repo and every repo it reads, so an older roost never gets an item it
  cannot check out. Designers are noted per repo (migration 0010).
- The keeper writes the item's repo into its duty, and the session's workspace is the plume's
  place in that repo. Records version 6 keep no repo on the plume; loading an older record adds
  its repo to the roost's list and fills the duty from it, so a plume upgraded mid-item carries on
  in the same folder, branch and conversation.
- An item's `reads` names other repos to read. Each is a separate checkout next to the workspace
  at the latest default branch, detached and with no remote, made fresh for every session and
  thrown away after it; `whoami` lists where each is and says nothing there is saved or submitted.
- Every `AssignItem` notes when a roost last asked for work in each of its repos (`work_asked`).
  `GetItem` returns them with the repos an item needs, and an open item that waits on a repo no
  roost asked about in ten minutes says so in `plumage show` and the app's item sheet.

### Built in the free-form design slice

- Starting a thread asks only what the person wants to work out. `StartThreadRequest.title` may be
  empty when it has text: the thread is then named after its first words (`kernel`
  `Title::from_words`) and marked `untitled`, and its id comes from that name and never changes.
  A designer answers every new thread; `design_agent` in the request is ignored, and
  `plumage design-agent --off` still turns it off for one thread.
- `FileThread` sets any of a thread's title, tags, repo and the repos it reads, and leaves the
  rest; `SetThreadReads` is now a filing of reads alone. A person files with `plumage edit-thread`
  or the app's Name and file; a designer with its `file_thread` tool, before `reply`. Filing does
  not reach the board, so the designer may do it, and the person sees and can change it.
- `untitled` is a new field and column (migration 0013), so older clients see the first words as
  the title. An older server refuses a thread without a title and knows no `FileThread`; the
  client then says the server is older than it.

### Built in the big-picture slice

- `Thread.kind` is `FEATURE` (the default, `THREAD_KIND_UNSPECIFIED` on the wire) or
  `BIG_PICTURE`. `OpenBigPicture` returns the one big-picture thread, starting it under the
  person's name the first time; its id is `big-picture`, numbered past any feature thread that
  took the name. A designer answers in it like any thread.
- The big picture records decisions but drafts no work: `DraftWork` and a reply that proposes
  drafts there fail with `ERROR_REASON_BIG_PICTURE`. A designer proposes feature threads instead
  (`Proposal.threads`, the reply tool's `threads`), each with a title, what it works out and the
  decisions of the thread it follows. Any thread may propose them, to split a conversation.
- Accepting such a proposal records its decision, then starts each feature thread under the
  accepting person, with `about` as its first message and following the decisions named plus the
  one just recorded. A person starts one directly with `StartThreadRequest.follows`
  (`plumage new-thread --follows`, the app's "Start a feature from this" on a big-picture
  decision); every followed decision must exist.
- `Thread.follows` is shown in the thread, and the lineage puts it on each decision the thread
  records (`DecisionNode.follows`), so the Atlas inspector says what a decision follows. The graph
  draws no edge for it yet.
- Migration 0014 adds `threads.kind`, `threads.follows` and `proposed_threads`.

### Built in the self-updating slice

- The icon keeps Plumage up to date, because it already stops and starts Plumage's services and
  can tell the person. It does so only if it was installed by Homebrew and knows the services.
  `Updater` in `client/app` holds every step behind ports: `Packages`, `BoardBackup`,
  `UpdateNotes` and `ServiceManager`. `client/adapters/homebrew` implements the first two.
- Two minutes after it starts and then every hour it runs `brew update` and `brew outdated` for
  Plumage's packages. A release waits until no plume works, replies, clears up or checks.
- It stops the roost and the server, copies the board's folder beside it as
  `plumage-server.backup`, and runs `brew upgrade` with cleanup off, so the old versions stay.
  Each new program must say its version, and the server and roost must answer within 90 seconds.
- Otherwise it stops them again, gives each package back its old version folder (`brew unlink`,
  the new folder removed, `brew link`), puts the board back from the copy, keeping the failed one
  as `plumage-server.failed`, and starts the old version. That release is not tried again.
- A notification says what happened, and `updates.settings` in the roost's folder keeps it with
  whether updates are on. On success the icon has systemd restart itself into its new version.
- The app is never closed: it reads the same file and offers to restart into a version installed
  since it started, through the `opt` path, with its own arguments. Settings has a switch.
