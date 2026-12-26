# quickentity-rs 3.2 (vendored)

[QuickEntity](https://github.com/atampy25/quickentity-rs) converts HITMAN
entities between the game's TEMP/TBLU form and QuickEntity JSON, and applies
QuickEntity patches. This copy is QuickEntity 3.2 (patch version 7), which
mods made for SMF 3 use. Mods made for SMF 2 use 3.1, which 3.2 refuses, so
`../quickentity-rs` stays for them, as SMF 3 also keeps both.

Upstream needs nightly Rust, so it's vendored here at commit `98dc41e`
(library only; the CLI and the `rune`, `tracing`, `schemars` and `hotpath`
integrations are dropped) with these changes:

- `src/lib.rs`: `Iterator::try_find` (unstable) is replaced by an equivalent
  `find_ok` extension method.
- `src/variant.rs`: `type Error = !` (unstable) is `std::convert::Infallible`.
- `Cargo.toml`: the version is 3.2.0 (upstream says 1.0.0) so it can sit
  beside the 3.1 copy, `glacier-commons` and `glacier-bin1` are pinned to the
  revisions SMF 3.0.5 builds it with (patchwork-smf uses the same
  `glacier-bin1`, and must: two versions of it can't be in one binary), and `auto_context` is the 3.1 copy's
  (patched there to build on stable; upstream's is unchanged since).

Licensed under the LGPL-3.0; see `COPYING` and `COPYING.LESSER`.
