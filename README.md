# bunsen-vad-test

Silero VAD (16 kHz) through bunsen and burn-flex, without `std`, for a Nucleo.

- `vad`: the model (bunsen's own source, by `#[path]`), weights in place in flash.
- `firmware`: the Cortex-M7 binary (NUCLEO-H753ZI). `cargo fw` builds it; `cargo fw-run` flashes it, with probe-rs.
- `host`: the same model on the host, with per-allocator memory use: `cargo run --release -p host -- /tmp/p.txt`.
- `reference.py`: an independent numpy implementation, to check the host's output.

bunsen and burn come from git, at the revisions `Cargo.toml` pins (burn's `feat/flex-buffer-allocator`), so
nothing needs to be checked out beside this directory. `vad/build.rs` finds the Silero source in the
bunsen cargo resolved. To build against local checkouts instead, add
`[patch."https://github.com/skewballfox/bunsen"]` and `[patch."https://github.com/skewballfox/burn"]`
entries with `path`s.

## Memory (STM32H753ZI)

`no_std` with no system heap, but it does link `alloc`: burn and bunsen use `Arc`, `Vec` and `Box`.

| | size | where |
|---|---|---|
| weights | 1.24 MB | flash, read in place |
| code and other constants, with a 64 KB clip | see `size` | flash |
| tensor arena, with microgemm's scratch | 40 KB (24.4 KB peak on the host) | DTCM |
| metadata heap | 32 KB (19.7 KB peak on the host) | DTCM |
| stack | about 54 KB | DTCM, what is left |

Matmul is burn-flex's `microgemm` feature: gemm without `std` takes 512 KB at once.

The findings, and what is missing, are in `../bunsen/.claude/notes/nucleo-vad-findings.md`.
