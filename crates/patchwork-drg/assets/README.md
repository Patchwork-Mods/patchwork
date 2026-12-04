# DRG integration assets

`integration/` is copied unchanged from
[mintfixed](https://github.com/Wasserkleber/mintfixed), a fork of
[mint](https://github.com/trumank/mint) (`assets/integration`, commit
`b8cc6046f835ef241f1a9c9de8fdd05dc7165ab7`), by Truman Kilen and
contributors, under the MIT licence in `LICENSE-mint`. The deployer packs
these blueprints into `mods_P.pak`; the game's patched blueprints spawn
`MI_SpawnMods`, which starts each mod's `InitSpacerig` and `InitCave`.

`hook/hook.dll` is mintfixed's hook (its `hook` crate, same commit and
licence), built by `../hook/build.sh`. Deploying puts it next to the game's
exe as `x3daudio1_7.dll` (Steam) or `d3d9.dll` (Microsoft Store), where the
game loads it in place of the system DLL of that name. It reads the `meta`
entry the deployer writes into `mods_P.pak`.
