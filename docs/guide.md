# Patchwork guide

More detail on how patchwork works, for when the [README](../README.md)
isn't enough. Run `patchwork help`, or `patchwork <command> --help`, for
every CLI command.

## Adding mods

Install mods from the **Add mods** tab, or paste a link into the search bar.
Mods released on GitHub are added from a link to their repo: pick the file
you want from the newest release (`ModName-0.1.2.zip`, say), and updates
find the same file in later releases (`ModName-*.zip`).

```sh
patchwork search more company               # or just `patchwork search` for the most popular
patchwork add thunderstore:notnotnotswipez-MoreCompany
patchwork add ~/Downloads/SomeMod.zip       # a local file works too
patchwork add https://github.com/owner/repo # asks which of its releases' files
patchwork deploy --dry-run                  # see what would change
```

## Load order

When two mods provide the same file, the one further down the mod list
wins. You can also manually set priorities for each mod in the GUI

```sh
patchwork priority "Better Textures" 10   # win over every mod below 10
patchwork list --load-order               # the order they deploy in
patchwork conflicts                       # which mod wins each shared file
```

## Dependencies

The mod list only has the mods you added; what they need is downloaded
for them when the profile is locked (deploying locks it). The app lists
these under **Dependencies** below the mods. To use your own copy of
one instead, like a fork, add that to the list and have it replace the
dependency:

```sh
patchwork deps                                         # what got pulled in, and why
patchwork add thunderstore:SomeoneElse-R2API_Core
patchwork replace SomeoneElse-R2API_Core RiskofThunder-R2API_Core
patchwork replace SomeoneElse-R2API_Core --undo        # back to the original
```

Adding a dependency to the list yourself (to pin its version, say) works
too; mods that need it then use that one.

Only dependencies a source marks as required are installed. Optional ones
(Modrinth) and ones whose source doesn't say (all of Nexus Mods'
requirements) are listed in the mod's details instead. A mod missing any
of the second kind gets a "maybe needed" mark, and locking it the first
time tells you about them. Add the ones you want and ignore the rest:

```sh
patchwork soft-deps --missing                          # what mods list that you don't have
patchwork ignore SkyUI "Skyrim Script Extender (SKSE64)"
patchwork ignore SkyUI nexus:30379 --undo
```

## Sharing profiles

- **Export and import**: `patchwork profile export` and `import` read and
  write patchwork zips, r2modman profiles (`.r2z`), Thunderstore profile
  codes, and plain lists of mod links.
- **Sync** (peer-to-peer, using [iroh](https://iroh.computer)):
  - `patchwork sync link` keeps every profile the same on all your
    computers.
  - `patchwork sync share` gives friends a ticket to a profile that everyone
    can edit.
  - `patchwork sync share --read-only` lets others follow your profile:
    they get your changes, and anything they add stays on their computer.
    Add `--hide-addresses` to keep your IP addresses out of a ticket you
    post publicly.
  - `patchwork sync remove <id>` removes a friend's computer from a shared
    profile (`patchwork sync peers` lists them). Everyone else moves to a
    new document and gets told about it the next time they're online.
    Followers need a new ticket.
  - `patchwork sync name <id> <name>` gives another computer a nickname,
    shown wherever it's listed. Names stay on your computer. In the app,
    name people in a profile's **Share…** dialog, or your own computers
    under **Settings → My computers**.
  - `patchwork sync reset-id` gives this computer a new id. Profiles stay
    synced, and the others stop trying to reach the old one.

  Changes from elsewhere are downloaded but never deployed without you.
  The background daemon (`patchwork daemon install`, or **Settings →
  Background sync**) keeps syncing while the app is closed.

## Customising

- **Themes.** A theme is a CSS file in `<config>/themes/` that starts with
  a `@theme` comment giving its name, and `game = "<id>"` if it's for one
  game. Pick one for every game in **Settings → Appearance** (hover one
  to try it on the whole window), or in `<config>/gui.toml`
  (`[theme] theme = "sorbet"`); a game's own theme is used while that game
  is open and replaces it. A game without one can still have its colour,
  `accent = "#rrggbb"` in its definition, as the accent. **Game themes**
  in Appearance (`game_themes = "on"`, `"accent"` or `"off"`) picks how
  much of that you get, and a game's **Game settings** can pick a theme
  for just that game (`[theme.games] <game> = "<theme>"`).
  `<config>/themes/user.css` loads last, on top of whichever theme is in
  use, for your own changes. Appearance also picks light, dark or the
  system's mode; CSS for dark mode goes under
  `:root[data-mode="dark"]`. The `--pw-*` CSS variables and the ids and
  classes in the app's `index.html` are kept stable for themes to use.
  Changes to theme files show as soon as they're saved. Games' own themes
  come with the registry, in [registry/themes](../registry/themes); see
  [examples/themes](../examples/themes) for how to write one.
- **Game definitions.** Drop a TOML file into `<config>/games/` to change a
  built-in game. It only needs the fields you want to change, for example
  `hidden = true` to hide a game you don't own. A new file there adds a new
  game. See [registry/README.md](../registry/README.md) for the format.

`<config>` and `<data>` are your platform's usual config and data
directories, such as `~/.config/patchwork` and `~/.local/share/patchwork`
on Linux. Set `PATCHWORK_HOME` to keep everything in one directory instead.

## Where things are kept

Everything is plain files under `<config>` and `<data>` (see
[Customising](#customising)):

- `<config>/`: your own game definitions, rulesets and themes
- `<data>/profiles/<id>/`: `profile.toml` (the mods you asked for) and
  `profile.lock` (exactly what they resolved to). These are the same on every
  machine, so you can commit or share them.
- `<data>/store/`: downloaded mod files, shared between profiles. This is
  where the disk space goes.
- `<data>/backups/<game>/`: game files that mods replaced, put back by
  `patchwork undeploy`

Settings → Folders in the app (or `patchwork data`) shows each of these and
opens them. To put `<data>` on another drive, use **Move…** there (or
`patchwork data move <folder>`). It brings over everything in the folder,
and what's deployed stays deployed.

## Games built from source only

Hitman 3 and Deep Rock Galactic are supported when patchwork is built from
source, but left out of releases for licensing reasons. See
[CONTRIBUTING.md](../CONTRIBUTING.md) for building it.
