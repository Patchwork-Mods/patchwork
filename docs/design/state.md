# State layout

All of patchwork's state is plain files under two directories. `<config>`
and `<data>` are the platform's usual config and data directories, such as
`~/.config/patchwork` and `~/.local/share/patchwork` on Linux. If
`PATCHWORK_HOME` is set, everything goes in that one directory instead.
The data folder can be moved somewhere else (Settings → Folders, or
`patchwork data move`), and so can just `<data>/store/` (`--mods`);
`<config>/locations.toml` then says where they are.

## Config

- `<config>/games/`, `<config>/rulesets/`, `<config>/themes/`: the user's
  own definitions and themes
- `<config>/daemon.toml`: see Daemon below
- `<config>/follows.toml`: the mods followed for update notifications, as
  `source:id` (`mods`); the same on linked computers
- `<config>/locations.toml`: where the data folder was moved to
  (`data`), and the one it was moved from (`leftover`), removed the next
  time patchwork opens; likewise `store` and `store-leftover` for a store
  moved on its own. A moved store can't be in the data folder other than
  at `<data>/store/`, where it goes back to (and `store` is dropped).
  Moving renames or copies everything over, then rewrites the paths into
  it that `deployments/` and `local-mods.toml` keep, and symlinks deployed
  to games or in the data folder. A moved folder that's missing (on an
  unplugged drive, say) is an error, never a fresh empty one
- `<config>/gui.toml`: the app's own preferences, such as which theme is
  picked, for every game and for single games (`[theme.games]`), and the
  games starred as favorites (`favorites`). Those meant for Settings and
  loadouts are declared in `patchwork-gui/src/prefs.rs`, each by its
  dotted path here (`mods.view` is `view` in `[mods]`); see
  `docs/design/ui-settings.md`

## Registries

- `<data>/registries/<name>/`: installed registries, laid out like
  `registry/` (`games/`, `rulesets/`, `themes/` and so on).
  `$PATCHWORK_REGISTRY_PATH` adds more directories (`:`-separated) on top

## Extensions

- `<data>/extensions/`: extensions installed from the registry, a link or
  a file (`<id>.wasm`), and `installed.toml`, which says for each where it
  came from (`registry`, the link, or the file's path), its registry
  version, the file's BLAKE3 `hash` (a file that isn't it isn't loaded),
  whether it's `enabled`, and the `hosts` the user allowed it to fetch
  from (one that wants more isn't loaded until they're allowed)
- `<cache>/extensions/`: installed extensions compiled for this computer,
  `<hash>-<compiler>.cwasm`, so they aren't compiled each time patchwork
  opens; removed after a month unused

## Profiles

- `<data>/state.toml`: the current profile (`current_profile`), the one
  last opened for each game (`last_profiles`), and when each profile's
  game was last started from patchwork (`played`, Unix seconds by profile
  id), for the profile overview
- `<data>/profiles/<id>/profile.toml`: the mods the user asked for
- `<data>/profiles/<id>/profile.lock`: exactly what they resolved to.
  These two files are the same on every machine; everything specific to one
  machine is kept in `profile-state/`
- `<data>/profile-state/<id>/history/`: the profile and lockfile at each of
  the last 50 deploys that changed something, for `rollback`
- `<data>/profile-state/<id>/synced.json`: the profile as it was at the
  last sync, so local changes can be told apart from remote ones
- `<data>/profile-state/<id>/settings.toml`: what the profile is set to
  on this machine only: whether it uses its instance, its own runner
  settings (Java's memory, say) for when patchwork starts it there, and
  how it's kept up to date in the background (`keep`: `deploy` or
  `update`, off when it's not there; see `keep-up-to-date.md`)
- `<data>/profile-state/<id>/keep.json`: what the last pass keeping the
  profile up to date came to (when, its outcome, and when a pass last
  deployed it and what that updated), so the app can show it without the
  daemon. Removed when it's turned off
- `<data>/profile-state/<id>/personal.toml` and `personal.lock`: a synced
  profile's personal layer, mods kept here and on linked computers rather
  than synced with everyone, and what only they need locked (see
  `folders.md`)
- `<data>/sets/<id>/set.toml`: shared sets, lists of mods that several
  of a game's profiles include (see `folders.md`)
- `<data>/local-mods.toml`: where each local mod was added from. A local
  mod's id is a hash of its file, so it means the same thing on any machine

## Store

- `<data>/store/`: mod files, content-addressed by BLAKE3 hash, unless
  `locations.toml` says they were moved
- `<data>/source-files/`: which stored file each download is
- `<data>/download-history.json`: the last 200 downloads, for
  Activity's Recent: what each was for (name, game, profile, source file),
  the host it came from (never its URL, which can carry keys), its size,
  and why it failed, if it did. A failed file tried again replaces its
  failure
- `<cache>/downloads/`: downloads on their way into the store. One that
  broke off is kept in `partial/<key>.part`, with its server's `ETag` or
  `Last-Modified` beside it (`<key>.json`), so trying again asks for just
  the rest (`Range` with `If-Range`). The key is the source file when
  there is one, since sources' links change, or else the URL. Partial
  downloads untouched for a week are removed. `urls/` says which store
  entry each mod's download link went into (named by the link, which isn't
  kept), so a lock cut short before saving its lockfile doesn't download
  those again

Store entries nothing uses are removed by `patchwork data clean` (or
Settings → Folders → Clean up). Kept are those in any profile's lockfile,
listed as a local mod by any profile, personal layer or set, or deployed
(`deployments/`), plus local mods in the deploy history and anything
changed in the last hour. Other entries only the history has go, and
rolling back downloads them again.

## Deploying

- `<data>/deployments/<game>.json`: every file patchwork put in a game folder
- `<data>/backups/<game>/`: game files that mods replaced
- `<data>/generated/<game>/`: files deployers built (`<inputs>/`), and
  config files with the profile's settings applied (`config/<inputs>/`)
  or as the game rewrote them (`config/read-back-<hash>/`); kept while
  anything deployed comes from them

- `<data>/runtime/<provisioner>/`: what a provisioner (by hook id, like
  `minecraft.provision`) set games up with for profiles' instances: the
  game, its libraries, assets and Java, shared by every setup, and each
  setup's description (`setups/<id>.json`). Which setup a profile was set
  up with is `<data>/profile-state/<id>/provisioned.toml`

## Sync

- `<data>/sync/`: this machine's iroh key, which profiles it syncs, the
  nicknames the user gave other machines (`names.toml`, never synced),
  the followed mods as of the last sync with linked computers
  (`follows.toml`, to tell changes made here from ones that arrived),
  each profile's personal layer as of the last sync with them
  (`personal/<id>`, likewise),
  iroh's data, and what the daemon synced while the app was closed
  (`missed.json`)

## Daemon

- `<config>/daemon.toml`: which of the daemon's tasks are on, and how often
  periodic ones run (`[tasks.<id>]`, `enabled`, `every`), and whether a
  task's desktop notifications are on (`notify`)
- `<data>/daemon/`: where the running daemon can be reached
  (`daemon.json`), its log, and each task's own files under `tasks/<id>/`,
  such as a periodic task's past runs (`runs.json`) and what the update
  check last found (`tasks/updates/found.json`), and which held-back
  profiles `autodeploy` has told the user about, and why
  (`tasks/autodeploy/told.json`)
