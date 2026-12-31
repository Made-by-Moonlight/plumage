<p align="center"><img src="assets/logo.png" alt="Three feathers, the Plumage logo" width="160"></p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox). Agents, called plumes, share one board of work and verification items; every verification starts from nothing in a new session, and nothing pushes or merges it yet.

**Agents and checks run sandboxed.** The roost starts each session and check under bubblewrap on Linux or Seatbelt on macOS. Without one it still starts, says why in its log and in `plumage plumes`, and runs no agent or check until one is installed. They can read and write their workspace and the build cache, and can run the tools on your `PATH`, such as those from mise. On Linux, Flutter's own folder takes their writes and throws them away, which needs bubblewrap 0.11 or newer, and each session gets its own empty copy of its harness's folders holding only the login, so it cannot change your settings, hooks, skills, plugins or MCP servers, nor read your sessions; a login it renews is written back to yours. On macOS a session can still write to its harness's folders. Your other files, such as SSH keys and cloud credentials, are out of reach. The network is open. The server trusts whatever name a plume gives, so keep it on your own machine.

## How it works

![How Plumage works: you write the design in a project's chat, where a designer plume may propose and you decide. Decisions become items on the board, each linked to its decision. A plume fetches one item of work with its design: the decision, reasons and pages. It builds the item, the checks run, and a new session that knows nothing of the build verifies it against the same design: a pass is done, a fail comes back as rework. While it builds, a plume can ask a question; it comes back to you in the design, and your answer becomes part of the design the plume goes on from.](docs/diagrams/how-it-works.svg)
*You decide what to build; plumes take it from the written design, and a fresh session checks the work.*

Each machine runs one roost, which starts the plumes as Claude, Codex, Antigravity or OpenCode sessions; one server keeps the board for all of them.

## Install it

With [Homebrew](https://brew.sh), on Linux (x86_64) or macOS (Apple silicon):

```sh
brew trust made-by-moonlight/tap  # Homebrew asks this once for any tap but its own
brew install made-by-moonlight/tap/plumage made-by-moonlight/tap/plumage-server
brew install made-by-moonlight/tap/plumage-desktop made-by-moonlight/tap/plumage-tray  # Linux: app, top bar entry
brew services start plumage-server && brew services start plumage  # on Linux, plumage-tray too
```

On macOS, `brew install --cask made-by-moonlight/tap/plumage-app` is the app. Give the machine the harnesses you want, now or later, and log in to each once:

| Harness | Install | Log in |
|---|---|---|
| Claude | `brew install made-by-moonlight/tap/plumage-claude` | `"$(brew --prefix)/opt/plumage-claude/libexec/login"` |
| Codex | `brew install made-by-moonlight/tap/plumage-codex` | `"$(brew --prefix)/opt/plumage-codex/libexec/login"` |
| OpenCode (untested) | `brew install opencode` | `opencode auth login` |
| Antigravity | `brew install --cask antigravity-cli` | `agy login` |

On Linux a sandboxed session finds its login in its own copy of the harness's folders, and a login it renews goes back to where it came from. Claude's is `~/.claude/.credentials.json` (in `$CLAUDE_CONFIG_DIR` if set), Codex's `~/.codex/auth.json` (in `$CODEX_HOME` if set; one Codex keeps in the keyring is not carried in), OpenCode's `~/.local/share/opencode/auth.json`; `ANTHROPIC_API_KEY` and `OPENAI_API_KEY` pass through. Antigravity keeps its login in the desktop's keyring, under service `gemini` and user `antigravity`: the roost reads that one entry and hands it in as `~/.gemini/antigravity-cli/antigravity-oauth-token`, with `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1` so that `agy` reads it there. Without a keyring, `agy` keeps that file itself, and it is copied like the others. A session never reaches the keyring or the session bus.

On Linux, "Quit Plumage" in the top bar stops everything; "Start Plumage" in the launcher brings it back. The [tap](https://github.com/Made-by-Moonlight/homebrew-tap#plumage) covers launchers, logins without a browser, your `PATH`, upgrades and uninstalling.

## Run plumes

```sh
plumage add fix-login --title "Fix the login redirect" --repo my-repo \
  --outcome "Signing in returns you to the page you came from"
plumage repo add my-repo git@host:me/my-repo.git   # plumes work on every repo the roost has
plumage spawn tawny --harness claude
plumage         # watch the board; `plumage plumes` says what each plume does, `plumage questions` what they ask
plumage pause   # ends every session at once; `plumage resume` carries on
plumage remove tawny  # saves its work, gives its item back and deletes its files
```

Work needs an outcome; `plumage add --help` lists the rest. Run by hand, `plumage-server` takes `--database postgres://…`, and `--default-check "my-repo=just check"`, once per check, for new work that names no checks.

## Work on it

Run `mise install` ([mise](https://mise.jdx.dev)); then `just <server|roost|tui|tray|gui> run` starts each program from source.
`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes, [docs/repo-design.md](docs/repo-design.md) why; a `v…` tag on `main` publishes that version.

Licensed under [MIT](LICENSE).
