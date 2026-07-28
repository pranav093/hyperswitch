---
description: Run the Hyperswitch compile/lint gate (v1 + v2), optionally scoped to one crate
argument-hint: [crate-name]
allowed-tools: Bash, Read, Grep, Edit
---

Verify the current changes against the Hyperswitch build gate.

Target crate (empty means whole workspace): `$1`

Follow `.claude/skills/hs-verify/SKILL.md`. In short:

1. **Scan the diff first** for denied lints — cheaper than compiling:
   `git diff -U0 | grep -E '^\+' | grep -nE '\.unwrap\(\)|\.expect\(|panic!|todo!|unreachable!|dbg!|println!| as [ui][0-9]'`
2. `just fmt`
3. If `$1` is given: `cargo clippy -p $1 --no-default-features --features v1 --all-targets`
   (add `,redis-rs` for `router`). Otherwise: `just clippy`.
4. `just clippy_v2` if v2-gated or shared code is in scope.
5. Run relevant unit tests: `cargo test -p <crate> --no-default-features --features v1`.

Report the real output. If the toolchain is not installed on this machine, say that
plainly instead of implying the gate passed.
