# Contributing

Run the following checks from a clean checkout with stable Rust, Cargo,
Clippy, rustfmt and Bash. The Cargo crate exercises shared code and scripted
USB responses. The kernel module is built separately.

```bash
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
tests/installer.sh
```

On a compatible Linux system also run `./install.sh --check`. Use an isolated
CAN bench for hardware tests. Report firmware, bitrate, mode, kernel and
compiler. Keep captures, personal details, certificates and third-party
binaries out of contributions. Preserve the license choices in each subtree.

Maintainers can run `scripts/dist` in a clean Git checkout to produce a
source archive and SHA-256 checksum under dist. The manual packaging
workflow creates review artifacts only.
