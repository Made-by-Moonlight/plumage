<p align="center">
  <img src="assets/logo.png" alt="Three feathers, the Plumage logo" width="160">
</p>

<h1 align="center">Plumage</h1>

Plumage is a swarm orchestrator, a sibling to [ninox](https://github.com/Made-by-Moonlight/ninox).
Agents, called plumes, share one board of work and verification items. The server
picks each plume's next item, which it holds on a lease it has to keep renewing, and no plume
can verify work it built.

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
cargo run -p plumage-tui -- add fix-login --title "Fix the login redirect" --tag auth --repo my-repo \
  --outcome "Signing in returns you to the page you came from"
cargo run -p plumage-tui -- show fix-login
cargo run -p plumage-tui -- next --as wren --repo my-repo --tag auth
cargo run -p plumage-tui -- done fix-login --as wren
```

`next` prefers items with the plume's tags, then verifications, then the oldest, and only offers
items in the repo it is given. `claim fix-login` takes one by name. `release` gives an item back;
its `--reason` decides whether the same plume may be offered it again.

Work needs an outcome. `add --help` lists what else an item can carry, such as scope, checks
and links to other items.

Watch the board with `just tui run`, or `just gui run` for the desktop app.

The server keeps its board in SQLite by default. For Postgres, pass
`--database postgres://…`. Pass `--default-check "my-repo=just check"`, once per check, to give
checks to new work in a repo that names none of its own.

## Work on it

`just check` and `just test` must both pass. [AGENTS.md](AGENTS.md) says where code goes;
[docs/repo-design.md](docs/repo-design.md) says why.
