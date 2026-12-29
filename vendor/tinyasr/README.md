# Vendored: tinyasr

Unmodified library source from https://github.com/dkaraush/tinyasr at commit
`8bdecc4d2bdd3eb53f3c7961372f8b102ea86dd0`, GPL-3.0-or-later (see `LICENSE`, `LICENSE-EXCEPTION.md`).

It is vendored because the upstream repository contains about 1.4 GB of model files, which Cargo would
clone for a git dependency. When updating, copy `src/`, `include/`, `Cargo.toml` and the licenses, then update
`COMMIT` and the checksums in `crates/lt-core/src/tiny_models.rs` together: library and models must match.
