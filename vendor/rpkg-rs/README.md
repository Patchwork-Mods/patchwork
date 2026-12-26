# rpkg-rs (vendored)

[rpkg-rs](https://github.com/dafitius/rpkg-rs) reads and writes HITMAN's
`.rpkg` archives. The SMF deployer uses it, and so does glacier-texture;
the workspace's `[patch.crates-io]` points both at this copy.

It's vendored at version 1.4.0 (library only; upstream's README is
`UPSTREAM-README.md`, and its tests, examples and dev-dependencies are
dropped) with these changes, which make building archives faster:

- `src/resource/package_builder.rs`: `PackageResourceBuilder::from_compressed_memory`
  is public, so the deployer can compress and scramble resources itself, in
  parallel, rather than have the builder do them one at a time.
- `src/resource/package_builder.rs`: `XorWriter` scrambles a buffer at a
  time rather than writing a byte at a time.
- `Cargo.toml`: `unstable_name_collisions` is allowed, so binrw's `read_le`
  doesn't warn in every build.

Both would be worth sending upstream, after which this copy can go.
