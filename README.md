<p align="center">
  <img src="assets/logo.png" alt="Three feathers, the Plumage logo" width="160">
</p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox).
Agents, called plumes, share one board of work and verification items. The server
assigns each plume its item, which it holds on a lease it has to keep renewing, and no plume
can verify work it built.

It is early: agents build items and submit them, but nothing checks, merges or pushes the result
yet, agents are not sandboxed, and the server trusts whatever name a plume gives.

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
cargo run -p plumage-tui -- done fix-login --as wren
```

`release` gives an item back. Its `--reason` decides whether the server may assign it to the same
plume again.

Work needs an outcome. `add --help` lists what else an item can carry, such as scope, checks
and links to other items.

Watch the board with `just tui run`, or `just gui run` for the desktop app.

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
