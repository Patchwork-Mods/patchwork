# Built-in registry

This directory holds the games that patchwork knows about out of the box. It's
compiled into patchwork: `build.rs` in `patchwork-core` picks up every
`<kind>/<id>.toml` here, so you can add a new game by just adding a file

- `games/<id>.toml`: game definitions. `id` must match the file name and use
  only lowercase letters, digits and `-`.
- `rulesets/<id>.toml`: shared install rules for the `rules` deployer.
- `hosts/<id>.toml`: file hosts like Dropbox and MediaFire, whose links go to
  a page about a file (see below).
- `runners/<id>.toml`: ways to start games that are just a command to fill
  in (see below).
- `hidden/<source>.toml`: mods that source's searches hide unless asked,
  like other mod managers (see below).
- `extensions/<id>.toml`: extensions compiled to WebAssembly that users can
  install (see below).
- `themes/<id>.css`, or `themes/<id>/theme.css` for a theme with pictures or
  fonts beside it: games' own themes for the app, each with
  `game = "<id>"` in its `@theme` comment (see
  [examples/themes](../examples/themes/README.md)). `build.rs` in
  `patchwork-gui` builds these in, folders' files included.

While you work on definitions, set `PATCHWORK_REGISTRY_PATH` to this
directory so they're loaded at runtime without rebuilding:

```sh
PATCHWORK_REGISTRY_PATH=$PWD/registry patchwork game show my-game
```

## Layers

Definitions are loaded in layers, and later layers win:

1. this built-in registry
2. installed registries, in `<data>/registries/<name>/`
3. directories in `$PATCHWORK_REGISTRY_PATH`
4. the user's own files, in `<config>/games/` and `<config>/rulesets/`

Themes follow the same layers: a `themes/` folder in an installed registry
or a `$PATCHWORK_REGISTRY_PATH` directory adds themes, and one with the
same file name as an earlier one takes its place, up to the user's own in
`<config>/themes/`.

All of them use the same layout. A file for an id that's already defined is
merged over the earlier one: tables merge key by key, and any other value
(arrays like `rules` included) replaces what was there. So an override only
needs the fields it changes:

```toml
# <config>/games/skyrim-se.toml
link = "symlink"
```

## Writing a game definition

A typical Thunderstore game looks like this:

```toml
schema = 1
id = "atlyss"
name = "ATLYSS"
image = "https://..."            # a URL, or a path relative to this file;
                                 # if left out, Steam's library art for detect.steam
banner = "https://..."           # optional: a wide picture (Steam's wide cover
                                 # if left out), shown as the collapsed sidebar opens
accent = "#e8a33d"               # optional: the app's accent while it's open
wip = true                       # optional: support isn't fully tested yet; or a
                                 # note on what's missing, like "Not tried in-game."

[sources.thunderstore]
community = "atlyss"

[deployer]
kind = "rules"
rulesets = ["bepinex"]

[detect]
steam = [2768430]                # Steam app ids
folder = "ATLYSS"                # folder name under steamapps/common
exe = ["ATLYSS.exe"]
```

The tables a definition can have:

| Table | What it's for |
|---|---|
| `[sources.<id>]` | where mods come from, and each source's settings (Thunderstore community, Nexus `game_domain`, Modrinth project types, CurseForge `game`, `site` and `classes`, mod.io `game` and `id`, ModLinks `mods` and `api` catalogs, BeatMods `game` and `platforms`, BeatMods assets `game` and `types`, each type with the mod that loads it, BeatSaver's `needs` and `uses`: the mod every map needs and the mods its difficulties' features come from) |
| `[deployer]` | how mods' files are placed: `kind` (`rules`, `bethesda`, `smf`), plus `rulesets` and `rules` for the `rules` deployer, whose `to` can use `{path}`, `{file}`, `{mod}` (its name) and `{id}` (its id at its source), and `mod_folders` (folders the game loads every mod in, like `BepInEx/plugins`, where patchwork points out what it didn't put there) with `generated` (globs for what mods make in them themselves); a ruleset can set those two as well |
| `link` | `copy` (the default), `hardlink` or `symlink`. Hardlinks fall back to copying across drives |
| `provided` | what the deployer or its extensions do themselves, like Simple Mod Framework for HITMAN, so mods that list it as a dependency don't get it, and it's hidden on Add mods: globs matched, ignoring case, against dependencies' `source:id` and soft dependencies' names |
| `[[config]]` | which files are config the user can change from patchwork (`files`, `format`), and for one file, settings the game always needs (`set`, by group and then setting, which deploying applies under the profile's own and starts the file with if it isn't there yet) |
| `[detect]` | how to find the game: Steam app ids, its folder name, and exes that should be there, plus `[[detect.version]]` probes that read the installed version: an exe's file version (`exe`), a key in a JSON file (`json`) or a regex match in any file, text or binary (`regex`) |
| `[versions]` | how to tell which version of the game is installed, so mods can say which ones they support |
| `[env.<axis>]` | choices each profile makes about the game, such as Minecraft's version and mod loader |
| `[roots.<id>]` | folders outside the game's own that mods may write to, such as `%LOCALAPPDATA%` for Skyrim's `plugins.txt` |
| `[launch.<id>]` | ways to start the game besides the usual one, like SKSE, and which `runners` can run them |
| `[capture]` | where tools write output that should be kept as a mod |
| `[instances]` | per-profile game folders, for pointing a launcher's instance at (Minecraft) |
| `[ext.<id>]` | extensions the game turns on, such as `[ext.fomod.installer]` or `[ext.bethesda.plugins]`. See [extensions.md](../docs/design/extensions.md) |

`games/skyrim-se.toml`, `games/hitman-woa.toml` and `games/minecraft.toml`
are written by hand and commented throughout. They're the best examples of
the less common tables. `rulesets/bepinex.toml` explains the rule format.

## Translations

What a game definition says is English. The text the app shows from it can
be translated in `locales/<lang>/*.ftl` ([Fluent](https://projectfluent.org)
files, like the app's own), compiled in like the definitions. Each message is
named after the game and what it translates:

| Message | Translates |
| --- | --- |
| `game-<game>-kind-<kind>` | `[kinds.<kind>]`'s `name` |
| `game-<game>-kind-<kind>-plural` | its `plural` (or the name with an `s`) |
| `game-<game>-kind-<kind>-description` | its `description` |
| `game-<game>-env-<axis>` | `[env.<axis>]`'s `name` |
| `game-<game>-launch-<id>` | `[launch.<id>]`'s `name` |

```ftl
# locales/de/games.ftl
game-minecraft-kind-shader = Shaderpaket
game-minecraft-kind-shader-plural = Shaderpakete
game-minecraft-env-loader = Mod-Loader
```

Anything not translated shows the definition's English. A test checks that
every message is one of a built-in game's (`GameDef::texts` lists them, with
their English), so rename the message when you rename what it translates.
Only the built-in registry's translations are used for now: installed
registries and your own files can't add any.

## Generated files

Every BepInEx and MelonLoader game on Thunderstore, and the
`rulesets/*-loader.toml` files, are generated from Thunderstore's ecosystem
schema (the data r2modman uses for its game list). Regenerate them with:

```sh
cargo run -p registry-gen
```

Generated files start with a header that says so. Don't edit them by hand,
since the next run overwrites them. Change the generator instead. For a
one-off, remove the header: the generator leaves files without it alone.
It also deletes generated games that are no longer in the schema.

Games that Nexus Mods also has a page for get `[sources.nexus]` as a second
source. They're matched by name against Nexus's game list (from its public
GraphQL API, no key needed), ignoring case and punctuation; servers and other
editions share the game's page. Wrong or missing matches are fixed in
`NEXUS_OVERRIDES` in `crates/registry-gen/src/main.rs`, and games with no
mods on Nexus are left out. `--schema`, `--communities` and `--nexus-games`
read the downloads from files instead.

These rulesets are hand-written:

- `rulesets/bepinex.toml`. A test checks that it matches what the
  generator would produce for the usual BepInEx layout.
- `rulesets/recursive-melonloader.toml`. Every game on MelonLoader 0.7 or
  later uses it, because r2modman puts each mod in a folder of its own for
  those games, whatever the schema's install rules say.
- `rulesets/nexus-bepinex.toml` and `rulesets/nexus-melonloader.toml`: rules
  for mods from Nexus Mods, whose archives aren't packages and come laid out
  however their authors packed them. The loader rulesets include them first,
  so every game on that loader gets them.

## Runners

A game opts in to a runner with `runners = ["umu"]` in its `[launch.<id>]`,
and users can pick any runner for a game in its settings. The built-in
runners (Steam, native, Proton, Wine) are code. Simpler ones are data files
in `runners/`, and `runners/umu.toml` explains the format, including the
settings users can change.

## File hosts

`hosts/<id>.toml` teaches patchwork a file host whose links go to a page
about a file rather than the file itself, like Dropbox, Google Drive,
MediaFire or ModDB. Any source can use them; the `url` source does, so
pasting such a link adds the file for every game. The mod keeps the page's
link, and each download follows it again, since hosts' download links
expire.

```toml
name = "MediaFire"
# Regexes for the host's links, tried in order. Named groups become
# `${name}` variables, along with `${url}` (the link as given).
links = ['^https?://(?:www\.)?mediafire\.com/file/(?<key>\w+)(?:/(?<file>[^/?#]+))?']
# The link to keep in profiles (`${link}`). A list means the first whose
# variables all have values; with none, the link as given is kept.
link = ["https://www.mediafire.com/file/${key}/${file}/file", "https://www.mediafire.com/?${key}"]
# The file's name, if the link has it. Without it, patchwork asks the host
# when the mod is added (a step's `name`, or what the download is called).
file = "${file}"

# Pages to read on the way to the file. Each fetches `fetch` (by default
# the link the step before found, or `${link}` for the first) and finds
# the next link with the first `find` regex that matches: its `url` group,
# its base64 `b64` group decoded, or its first group. Relative links and
# HTML entities are fine. `name` can find the file's name on the page.
[[steps]]
find = ['data-scrambled-url="(?<b64>[^"]+)"', 'href="(?<url>https://download\d+\.mediafire\.com/[^"]+)"']
```

Also:

- `download`: where the file is, if it can be worked out from the link
  without reading any pages (Google Drive), or from the last step's
  `${found}`. By default it's what the last step found, or `${link}`.
- `query`: parameters to set on the download link, like Dropbox's
  `{ dl = "1" }`.
- `browser = true`: the host turns away anything that isn't a browser
  (ModDB), so the user downloads the file from the page and hands it to
  patchwork, as with Nexus Mods without Premium. A host that answers 401,
  403 or 429 is treated the same way.
- `format`: `"archive"` or `"file"`, for when the file's name can't be
  found out, as with `browser` hosts.

A host that sends a web page instead of the file (Google Drive does when a
file's had too many downloads) is reported rather than installed.

### Folders

A `[folder]` table lets patchwork list a host's shared folders, so pasting
a folder's link asks which file in it to add (a folder link can't be added
itself). Each entry on the folder's page that links to one of the host's
files becomes a file to pick, and one that links to another folder opens
as a folder of its own; other entries (like Google Docs) are left out.

```toml
[folder]
# Like the host's own `links` and `link`, for folders.
links = ['^https?://drive\.google\.com/drive/(?:u/\d+/)?folders/(?<id>[\w-]+)']
link = "https://drive.google.com/drive/folders/${id}"
# The page that lists what's in it; by default `${link}`.
fetch = "https://drive.google.com/embeddedfolderview?id=${id}"
# Matched over and over on that page, once per entry: its `link` and
# `name` groups, and an optional `size` group in bytes.
entries = '(?s)<div class="flip-entry"[^>]*>.*?<a href="(?<link>[^"]+)".*?class="flip-entry-title">(?<name>[^<]*)<'
```

## Hidden mods

The app's Add mods tab hides some mods until "Show hidden mods" is on: ones
nobody needs to add by hand with patchwork, like other mod managers, or
loaders that the mods needing them pull in anyway. They're listed per
source, as globs matched against mod ids, ignoring case:

```toml
# hidden/thunderstore.toml
ids = ["ebkr-r2modman", "*-BepInExPack"]
```

A user can hide more mods, or show one of these again, from the Add mods
tab; that's kept per game in `<config>/gui.toml`.

`alike` lists groups of mods that do the same job, so a soft dependency on
one (by `source:id`, or by name for ones the source can't get) counts as
had when the profile has another. Every BepInEx game has its own pack, and
mods published for several games sometimes list another game's:

```toml
alike = [["*-BepInExPack", "*-BepInExPack_*"]]
```

What a game does itself, rather than what one mod does for another, is the
game definition's `provided` instead.

## Extensions

Extensions compiled to WebAssembly (see "WebAssembly extensions" in
`docs/design/extensions.md`) are listed for `patchwork extension install
<id>`:

```toml
# extensions/celeste.toml
id = "celeste"
name = "Celeste"
description = "Everest and Celeste's mods"
version = "0.1.0"
url = "https://example.com/celeste.wasm"   # https only
hash = "03b9ba11ec56..."                    # BLAKE3 of the file, all 64 digits
hosts = ["maddie480.ovh", "everestapi.github.io"]
games = ["celeste"]
```

A download that isn't `hash` isn't installed, and neither is a component
whose id isn't `id` or that fetches from a host `hosts` leaves out. Users
are asked before one that fetches from anywhere is installed, and again
when an update fetches from a host they haven't allowed. `version` is only
shown; a new `hash` is what makes an update. One with a built-in
extension's id takes its place once installed.

Don't write these by hand for `wasm/`'s extensions: the `Extension`
workflow releases one and opens a pull request with its listing (see
`packaging/extension-release.sh`). For an extension of your own,
`patchwork extension listing <file.wasm> --url ... --version ... --name ...`
prints one, with the id, hosts and hash read from the file.

## Other data

Any other directory here is loaded as raw TOML, for sources and deployers
that need shared data of their own.
