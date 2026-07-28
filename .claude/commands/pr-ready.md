---
description: Pre-PR review of the working diff against Hyperswitch conventions and CI gates
allowed-tools: Bash, Read, Grep, Glob
---

Review the current branch's diff as a Hyperswitch maintainer would, before it becomes a PR.

Start with `git diff main...HEAD --stat` and `git diff main...HEAD`.

Check, and report findings as `file:line — issue`:

**Will CI fail?**
- Denied lints in added lines: `unwrap`, `expect`, `panic!`, `todo!`, `unreachable!`,
  `dbg!`, `println!`/`eprintln!`, `as` casts, direct indexing. See
  `.claude/docs/error-handling.md`.
- v1/v2 gating consistent — would `just clippy_v2` pass? Every `use`, struct field, and
  construction site gated to match its consumer. See `.claude/docs/feature-flags.md`.
- Migrations: does every `up.sql` have a reversing `down.sql`? New columns nullable or
  defaulted?
- OpenAPI: did a wire type change without regenerating the spec?
- `euclid_wasm` still builds if `euclid` changed.

**Conventions**
- Commit messages / PR title follow Conventional Commits (`cog.toml`:
  `feat fix perf refactor test docs chore build ci`), with a scope, spell-clean against
  `.typos.toml`.
- No hand edits to `Cargo.lock`, `CHANGELOG.md`, generated schema, or the OpenAPI spec.
- New deps checked against `[workspace.dependencies]` first.
- Module layout uses `foo.rs` + `foo/`, not `foo/mod.rs`.

**Substance**
- Layer changes complete end-to-end (api → domain → diesel → core → routes)?
- Auth type correct on any new handler — not silently permissive?
- Any PII (card numbers, credentials) reachable in logs or `Debug` output?
- Tests added where they can actually run without live infrastructure?

Finish with a short verdict: ready, or the specific blocking items. Do not pad the list
with nitpicks — rank by whether it breaks CI, then by risk.
