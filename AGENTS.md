# Plumage

Rust backend (gRPC) + Flutter desktop GUI + Rust TUI, for Linux and macOS.
Full design and the reasons behind it: `docs/repo-design.md`.

## Commands

Toolchain is pinned in `mise.toml` and `rust-toolchain.toml`; run `mise install` once.

- `just check` — everything CI checks: fmt, clippy, `repo` rules, cargo-deny, buf, dart analyze
- `just test` — all tests
- `just <app> check|test|run|verify` — one app (`server`, `worker`, `tui`, `gui`)
- `just fmt` — format Rust and Dart

**You are done when `just check` and `just test` pass.** CI runs `just ci`, nothing else.

## Commits

Semantic: `feat: `, `fix: `, `perf: `, `refactor: `, `test: `, `docs: `, `build: `, `ci: `, `chore: `.
Merging `feat`, `fix` or `perf` releases a new version by itself, so use them only for what a person
using Plumage can notice once merged; a part that nothing shows yet is a `refactor`. `!` marks a
change that breaks something. The version is the last tag; never write one into a file.

## Where code goes

Two hexagons. Dependencies point inward; `just rules` enforces every edge in `tools/rules.toml`.

| Path | Holds |
|---|---|
| `crates/kernel` | Value types both sides must agree on, plus `Fault` |
| `crates/{backend,client}/domain` | Pure rules. No I/O, no time, no randomness |
| `crates/{backend,client}/app` | Use cases, port traits, error enums |
| `crates/{backend,client}/adapters/<name>` | One crate per external system, implementing ports |
| `crates/{backend,client}/testing` | In-memory fakes for every port |
| `crates/protocol` | Generated from `proto/`. Only `apps/server` and `client/adapters/api` use it |
| `crates/simulation` | Tests that run the real server and client adapter together |
| `crates/client/bridge` | The GUI's Rust API; `just gen` regenerates `frb_generated.rs` and the Dart side |
| `apps/*` | Composition roots and driving adapters. No business logic |
| `apps/gui` | Flutter, rendering only. Behaviour lives in `client/app`, reached through the bridge |

## Rules that are enforced (read the error, it says what to do)

- No comments. Name things so the code says it. Doc comments only in `kernel` and `*/app`.
- No `anyhow`/`eyre`, `Box<dyn Error>`, `Result<_, String>`, `.ok()`, or `#[from]` in adapters and apps.
  One thiserror enum per use case and per port; adapters map vendor errors explicitly.
- Every error variant in `kernel`, `*/domain` and `*/app` is referenced by a test as `Enum::Variant`.
- No `#[allow]` / `#[expect]`. Lint levels live only in the root `Cargo.toml`.
- No wildcard `_ =>` arms on enums.
- No new markdown. Only the files listed in `tools/rules.toml` may exist, with line limits;
  that includes `.claude/`, `.cursor/` and other agent rule or skill folders.

## When you are corrected

Propose a check (lint, rule in `tools/rules.toml`, type, test or template) that would have caught it.
Do not add the lesson to this file unless it is a judgment call no check can make.
