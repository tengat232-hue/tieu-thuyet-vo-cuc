# Backend (v2)

Rust workspace (edition 2024, toolchain pinned in `rust-toolchain.toml`).
Crates: `kernel` (shared pure types — ids, time, errors; M0-02).
Platform, modules and the `vocuc` server binary arrive in later modules
(see `work/BOARD.md`).

```bash
just test-be    # cargo test --workspace
just check-be   # fmt --check, clippy -D warnings, cargo deny check
```
