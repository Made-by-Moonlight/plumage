<p align="center">
  <img src="assets/logo.png" alt="Three feathers, the Plumage logo" width="160">
</p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox).
Agents, called plumes, share one board of work and verification items. The server leases each plume
its item, and no plume can verify its own work. Nothing pushes or merges verified work yet.

**Agents are not sandboxed.** They run with everything your user account can reach, so only give
them work you trust. The server trusts whatever name a plume gives, so keep it on your own machine.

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

On Linux, "Quit Plumage" in the top bar stops everything; "Start Plumage" in the launcher brings it back. The
[tap](https://github.com/Made-by-Moonlight/homebrew-tap#plumage) covers launchers, logins without a browser, your `PATH`, upgrades and uninstalling.

## Run plumes

```sh
plumage add fix-login --title "Fix the login redirect" --repo my-repo \
  --outcome "Signing in returns you to the page you came from"
plumage spawn tawny --harness claude --repo my-repo --remote git@host:me/my-repo.git
plumage         # watch the board; `plumage plumes` says what each plume does, `plumage questions` what they ask
plumage pause   # ends every session at once; `plumage resume` carries on
plumage remove tawny  # saves its work, gives its item back and deletes its files
```

Work needs an outcome; `plumage add --help` lists what else an item can carry. `plumage-server`
keeps its board in SQLite; run by hand, it also takes `--database postgres://…`, and
`--default-check "my-repo=just check"`, once per check, for new work that names no checks.

## Work on it

Install [mise](https://mise.jdx.dev) and run `mise install`. Then `just server run`, `just roost run`,
`just tui run`, `just tray run` and `just gui run` start each program from source.

`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes, and
[docs/repo-design.md](docs/repo-design.md) why. A `v…` tag on `main` publishes that version.

Licensed under [MIT](LICENSE).
