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

## Run it

Install [mise](https://mise.jdx.dev), then:

```sh
mise install
just server run
```

In another terminal, add an item and take it as a plume:

```sh
cargo run -p plumage-tui -- add fix-login --title "Fix the login redirect" --tag auth \
  --outcome "Signing in returns you to the page you came from"
cargo run -p plumage-tui -- show fix-login
cargo run -p plumage-tui -- claim fix-login --as wren
```

Work needs an outcome; `add --help` lists what else an item can carry. Watch the board with
`just tui run`, or `just gui run` for the desktop app.

The server keeps its board in SQLite by default. For Postgres, pass
`--database postgres://…`. Pass `--default-check "my-repo=just check"`, once per check, to give
checks to new work in a repo that names none of its own.

## Run plumes

`just roost run` starts the roost, which runs this machine's plumes. Then, with a harness installed:

```sh
cargo run -p plumage-tui -- spawn tawny --harness claude --repo my-repo --remote git@host:me/my-repo.git
cargo run -p plumage-tui -- plumes
cargo run -p plumage-tui -- pause   # ends every session at once; `resume` carries on
```

## Work on it

`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes;
[docs/repo-design.md](docs/repo-design.md) says why.

Licensed under [MIT](LICENSE).
