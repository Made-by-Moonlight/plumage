<p align="center">
  <img src="assets/logo.svg" alt="Three feathers, the Plumage logo" width="160">
</p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox).
Agents, called plumes, share one board of work and verification items. A plume claims an item
on a lease it has to keep renewing, and no plume can verify work it built.

It is early: the board and claims work, but Plumage does not start agents yet, and the server
trusts whatever name a plume gives.

## Run it

Install [mise](https://mise.jdx.dev), then:

```sh
mise install
just server run
```

In another terminal, add an item and take it as a plume:

```sh
cargo run -p plumage-tui -- add fix-login --title "Fix the login redirect" --tag auth
cargo run -p plumage-tui -- claim fix-login --as wren
cargo run -p plumage-tui -- done fix-login --as wren
```

Watch the board with `just tui run`, or `just gui run` for the desktop app.

The server keeps its board in SQLite by default. For Postgres, pass
`--database postgres://…`.

## Work on it

`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes;
[docs/repo-design.md](docs/repo-design.md) says why.
