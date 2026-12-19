<p align="center"><img src="assets/logo.png" alt="Three feathers, the Plumage logo" width="160"></p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox). Agents, called plumes, share one board of work and verification items; no plume verifies its own work, and nothing pushes or merges it yet.

**Agents are not sandboxed.** They can reach whatever your account can, so only give them work you trust. The server trusts whatever name a plume gives, so keep it on your own machine.

## How it works

![The pieces: one server, over gRPC, keeps the board in SQLite or Postgres. Each machine has one roost, which runs plumes as Claude, Codex, Antigravity or opencode processes over ACP and answers their tools through plumage-relay. The app, the TUI and the top bar icon talk to the server and to their machine's roost.](docs/diagrams/pieces.svg)
*The pieces: one server, a roost on each machine, and the plumes it runs. Finished work stays in the roost's copy of the repo.*

![Idea to board: a person starts a design thread; a designer plume, if the design agent is on, reads the repo and proposes a decision and drafts; the person accepts, edits or puts it aside, then sends the drafts to the board, all at once or none.](docs/diagrams/idea-to-board.svg)
*Idea to board: a designer plume only proposes. A person decides, and sends the drafts as items linked to their decision.*

![An item's life: a session starts, whoami gives the item on a clean branch, the plume works and submits, the roost runs the checks, and a different plume verifies. A plume can ask a person or give the item back.](docs/diagrams/item-life.svg)
*An item's life: from a fresh session to done, with each way back: failed checks, a failed verdict, a question, a release.*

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

On Linux, "Quit Plumage" in the top bar stops everything; "Start Plumage" in the launcher brings it back. The [tap](https://github.com/Made-by-Moonlight/homebrew-tap#plumage) covers launchers, logins without a browser, your `PATH`, upgrades and uninstalling.

## Run plumes

```sh
plumage add fix-login --title "Fix the login redirect" --repo my-repo \
  --outcome "Signing in returns you to the page you came from"
plumage spawn tawny --harness claude --repo my-repo --remote git@host:me/my-repo.git
plumage         # watch the board; `plumage plumes` says what each plume does, `plumage questions` what they ask
plumage pause   # ends every session at once; `plumage resume` carries on
plumage remove tawny  # saves its work, gives its item back and deletes its files
```

Work needs an outcome; `plumage add --help` lists the rest. Run by hand, `plumage-server` takes `--database postgres://…`, and `--default-check "my-repo=just check"`, once per check, for new work that names no checks.

## Work on it

Run `mise install` ([mise](https://mise.jdx.dev)); then `just <server|roost|tui|tray|gui> run` starts each program from source.
`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes, [docs/repo-design.md](docs/repo-design.md) why; a `v…` tag on `main` publishes that version.

Licensed under [MIT](LICENSE).
