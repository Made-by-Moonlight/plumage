<p align="center">
  <img src="assets/logo.png" alt="Three feathers, the Plumage logo" width="160">
</p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox).
Agents, called plumes, share one board of work and verification items. The server
assigns each plume its item, which it holds on a lease it has to keep renewing, and no plume
can verify work it built.

It is early. Submitted work is checked, and another plume verifies it, but nothing pushes or
merges the result yet.

**Agents are not sandboxed.** They run with everything your user account can reach, so only give
them work you trust. The server also trusts whatever name a plume gives, so keep it on your own
machine.

## Install it

With [Homebrew](https://brew.sh), on Linux (x86_64) or macOS (Apple silicon):

```sh
brew install made-by-moonlight/tap/plumage made-by-moonlight/tap/plumage-server
brew install --cask made-by-moonlight/tap/plumage-app  # the macOS desktop app
brew services run plumage-server  # `start` in place of `run` also starts it at every login
brew services run plumage         # the roost, which runs this machine's plumes
```

`brew info plumage` says how to show the roost your `PATH`, so that it finds your harnesses, and
how to stop, upgrade (the server before the roost) and uninstall. Your data stays: the board in
`$(brew --prefix)/var/plumage-server`, plumes and their work in `~/.local/share/plumage`.

## Run plumes

```sh
plumage add fix-login --title "Fix the login redirect" --repo my-repo \
  --outcome "Signing in returns you to the page you came from"
plumage spawn tawny --harness claude --repo my-repo --remote git@host:me/my-repo.git
plumage         # watch the board; `plumage plumes` says what each plume is doing
plumage pause   # ends every session at once; `plumage resume` carries on
plumage remove tawny  # saves its work, gives its item back and deletes its files
```

Work needs an outcome; `plumage add --help` lists what else an item can carry. `plumage-server`
keeps its board in SQLite; run by hand, it also takes `--database postgres://…`, and
`--default-check "my-repo=just check"`, once per check, for new work that names no checks.

## Work on it

Install [mise](https://mise.jdx.dev) and run `mise install`. Then `just server run`, `just roost run`,
`just tui run` and `just gui run` start each program from source.

`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes;
[docs/repo-design.md](docs/repo-design.md) says why. Pushing a tag such as `v0.1.0` that is on
`main` and matches the version in `Cargo.toml` publishes a release.

Licensed under [MIT](LICENSE).
