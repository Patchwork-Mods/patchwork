# Patchwork guide

This guide covers how to use patchwork. For a quick introduction, see the
[readme](../README.md). Each section says where to find things in the app,
then shows the same thing from the CLI. Run `patchwork help`, or
`patchwork <command> --help`, for every CLI command.

- [Adding mods](#adding-mods)
- [Folders](#folders)
- [Updating mods](#updating-mods)
- [Load order](#load-order)
- [Dependencies](#dependencies)
- [Nexus Mods](#nexus-mods)
- [Minecraft](#minecraft)
- [Sharing profiles](#sharing-profiles)
- [Customising](#customising)
- [Where things are kept](#where-things-are-kept)
- [When something goes wrong](#when-something-goes-wrong)

## Adding mods

Install mods from the **Add mods** tab, or paste a link into the search bar.
You can also drop in a mod you downloaded yourself. Mods released on GitHub
are added from a link to their repo: pick the file you want from the newest
release, and updates find the same file in later releases.

Nothing changes in the game until you deploy, which **Play** does for you.
Right-click any mod, folder or dependency to see what you can do with it,
and **Ctrl+Z** undoes changes to the mod list.

<img src="images/screenshots/context-menu.png" alt="Right-clicking a mod shows what you can do with it" width="720">

```sh
patchwork search more company               # or just `patchwork search` for the most popular
patchwork add thunderstore:notnotnotswipez-MoreCompany
patchwork add ~/Downloads/SomeMod.zip       # a local file works too
patchwork add https://github.com/owner/repo # asks which of its releases' files
patchwork deploy --dry-run                  # see what would change
```

## Folders

Folders group mods so you can turn them on or off together. Make one with
**Add folder → New folder…** above the mod list (or by right-clicking a mod,
or a selection of them), and drag mods in and out.

A folder can also be used by several of a game's profiles: **Add folder →
From another profile…** brings one in. Adding, removing or reordering its mods then
changes it in every profile that has it, while turning them on or off stays
each profile's own.

In a profile you share with friends:

- **Personal** mods are just for you: no one you share with gets them.
  Right-click a mod to keep it on your computer only.
- An **optional** folder (**Make optional** in the folder's menu) goes to everyone,
  but each person turns it on for themselves. It suits things like
  graphics mods that not everyone wants.

```sh
patchwork folder --help    # make folders and move mods into them
patchwork set --help       # folders shared between profiles
```

## Updating mods

A mod with a new version gets an arrow in the mod list. Click it to see
what's new, then update it or ignore that version. The **Update** button at
the top updates every mod at once and shows how many have updates.

Each mod's version is **Auto** (it follows the newest version) unless you
pick one from its version list. A picked version stays put: updates leave it
alone until you set it back to Auto.

If an update breaks something:

- **Revert changes** (the arrow beside Update, shown while there are
  changes) puts the profile back how it was when you last deployed.
- **History…**, in the menu beside **Deploy**, lists past deploys to roll
  back to.

Right-click a game in the library to update all of its profiles at once.
A profile can also be kept up to date in the background: turn on **Keep up
to date** in its settings, with **Settings → Background** on too.

```sh
patchwork lock --update              # update every mod set to Auto
patchwork pin "Better Textures" 1.2  # keep a mod at one version
patchwork unpin "Better Textures"
patchwork history                    # past deploys
patchwork rollback 12                # back to deploy #12
```

## Load order

When two mods provide the same file, the one further down the mod list
wins. To change that without moving it, click a mod's priority (shown when
you hover over it): higher priority loads later and wins.

```sh
patchwork priority "Better Textures" 10   # win over every mod below 10
patchwork list --load-order               # the order they deploy in
patchwork conflicts                       # which mod wins each shared file
```

## Dependencies

The mod list only has the mods you added. What they need is worked out
and downloaded for them when you deploy, and listed under **Dependencies**
below the mods. You can turn a dependency off, pin it to a version, or
remove it, from its row or by right-clicking it.

To use your own copy of a dependency instead, like a fork, add that to the
list and have it replace the dependency:

```sh
patchwork deps                                         # what got pulled in, and why
patchwork add thunderstore:SomeoneElse-R2API_Core
patchwork replace SomeoneElse-R2API_Core RiskofThunder-R2API_Core
patchwork replace SomeoneElse-R2API_Core --undo        # back to the original
```

Only dependencies a source marks as required are installed. Optional ones
(Modrinth) and ones whose source doesn't say (all of Nexus Mods'
requirements) are listed in the mod's details instead. A mod missing any
of the second kind gets a "maybe needed" mark, and patchwork tells you about
them the first time it's deployed. Add the ones you want and ignore the rest:

```sh
patchwork soft-deps --missing                          # what mods list that you don't have
patchwork ignore SkyUI "Skyrim Script Extender (SKSE64)"
patchwork ignore SkyUI nexus:30379 --undo
```

## Nexus Mods

Nexus Mods only lets patchwork download mods with your own API key. Copy it
from [your Nexus API keys page](https://www.nexusmods.com/settings/api-keys)
(at the bottom, under Personal API Key) and paste it into **Settings →
Accounts**, under Nexus Mods. Searching works without one.

- **With Premium**, mods download straight away, like any other site's.
- **Without Premium**, Nexus makes you start each download yourself.
  Patchwork opens **Activity** with a list of them: click **Open page**, then
  **Mod Manager Download** on the mod's page. For those buttons to reach
  patchwork, turn on **Use Patchwork for these links** in **Settings →
  Accounts**. You can also **Choose file…** to use one you downloaded.

Updates that need a download from the browser are **Queued**: the mod stays
at its old version until you deploy, which opens Activity to download them.

CurseForge needs an API key of your own too, set in the same place.

<img src="images/screenshots/activity.png" alt="The Activity page, listing what patchwork is doing" width="720">

```sh
patchwork config set nexus.api_key <key>
patchwork link --help    # handling nxm:// links from the browser
```

## Minecraft

Each Minecraft profile has its own game version and mod loader, picked when
you make it. Mods, resource packs and shaders come from Modrinth, and from
CurseForge with an API key (we're working to get better curseforge support,
stay tuned!).

- **Where it's deployed**: by default each profile gets a folder of its own,
  and patchwork installs Minecraft and the mod loader there and starts it,
  signed in with your Microsoft account (**Settings → Accounts**). To use
  another launcher's instance instead, like one of Prism's, set Minecraft's
  install folder to the instance's `.minecraft` folder (the game's settings),
  and set the profile's **Deploy to** to **The game's folder**.
- **Switching version or loader**: change it in the profile's settings.
  Patchwork shows what happens to each mod first: which move to a version
  that fits, and which have nothing that fits and get turned off until they
  do. It also offers to back up your worlds, since opening them in another
  version can damage them.
- **Modpacks**: paste a Modrinth modpack's link into **New profile** or
  **Import** to pick one of its versions.
- **Java** is found on your computer automatically.

<img src="images/screenshots/version-switch.png" alt="Switching a Minecraft profile to another version, showing what happens to each mod" width="720">

```sh
patchwork env                           # the profile's version and loader
patchwork env version 1.21.4 --dry-run  # what switching would change
patchwork env version 1.21.4
patchwork account --help                # signing in
```

## Sharing profiles

- **Export and import** (**Export…** when you right-click a profile, and
  **New profile → Import**):
  patchwork zips, r2modman profiles (`.r2z`), Thunderstore profile codes,
  Modrinth modpacks and plain lists of mod links.
- **Sync**, peer-to-peer, using [iroh](https://iroh.computer). There's no
  server: changes go straight between computers, so they reach a friend
  once you're both online. Changes from elsewhere are downloaded but never
  deployed without you.
  - **Share…** (right-click a profile) gives friends a ticket (a code to
    paste into **New profile → Join**). **With friends** makes a profile
    everyone can edit.
  - **Read only** lets others follow your profile: they get your changes,
    and anything they add stays on their computer. From the CLI,
    `--hide-addresses` keeps your IP addresses out of a ticket you post
    publicly.
  - **Settings → Sync → My computers** links your own computers, so every
    profile is the same on all of them.
  - A shared profile's **Sync** tab lists who it's synced with and how
    they're connected. **Remove** stops a computer syncing it: everyone
    else moves to a new copy of the profile, and followers need a new
    ticket. You can give each one a name there too; names stay on your
    computer.
  - **Settings → Background** keeps syncing while the app is closed.

<img src="images/screenshots/sync.png" alt="A shared profile's Sync tab, listing who it's synced with" width="720">

```sh
patchwork sync share               # a ticket for friends
patchwork sync share --read-only --hide-addresses
patchwork sync join <ticket>
patchwork sync link                # link your own computers
patchwork sync peers               # who a profile is shared with
patchwork sync remove <id>
patchwork sync name <id> <name>
patchwork sync reset-id            # give this computer a new id
patchwork daemon install           # sync in the background
```

## Customising

`<config>` below is patchwork's config folder (see
[Where things are kept](#where-things-are-kept)).

### Themes

<img src="images/screenshots/appearance.png" alt="Settings → Appearance, listing the themes" width="720">

- **Picking one**: **Settings → Appearance** lists every theme; hover one to
  try it on the whole window. Appearance also picks light, dark or the
  system's mode.
- **Game themes**: some games come with a theme of their own, used while
  that game is open. **Game themes** in Appearance picks whether you get the
  whole theme, just the game's colour, or neither. A game's own settings
  (its **Appearance**) can pick a different theme for just that game.
- **Writing your own**: a theme is a CSS file in `<config>/themes/` that
  starts with a `@theme` comment giving its name (and `game = "<id>"` if
  it's for one game). Changes show as soon as you save. The `--pw-*` CSS
  variables and the ids and classes in the app's `index.html` are kept
  stable for themes to use; CSS for dark mode goes under
  `:root[data-mode="dark"]`. See [examples/themes](../examples/themes) for
  how to write one, and [registry/themes](../registry/themes) for the
  games' own.
- **Small tweaks**: `<config>/themes/user.css` loads last, on top of
  whichever theme is in use.

<img src="images/screenshots/theme-cards.png" alt="Mods in card view, in a game's own theme" width="720">

The same choices are in `<config>/gui.toml`: `[theme] theme = "sorbet"`,
`game_themes = "on"`, `"accent"` or `"off"`, and
`[theme.games] <game> = "<theme>"`.

### Game definitions

Drop a TOML file into `<config>/games/` to change a built-in game. It only
needs the fields you want to change, for example `hidden = true` to hide a
game you don't own. A new file there adds a new game; **Add a game** in the
library makes one for you. See [registry/README.md](../registry/README.md)
for the format.

## Where things are kept

Everything is plain files in two folders: `<config>` and `<data>`, your
platform's usual config and data folders, such as `~/.config/patchwork`
and `~/.local/share/patchwork` on Linux. Set `PATCHWORK_HOME` to keep
everything in one folder instead.

- `<config>/`: your own game definitions, rulesets and themes
- `<data>/profiles/<id>/`: `profile.toml` (the mods you asked for) and
  `profile.lock` (exactly what they resolved to). These are the same on every
  computer, so you can commit or share them.
- `<data>/store/`: downloaded mod files, shared between profiles. This is
  where the disk space goes.
- `<data>/backups/<game>/`: game files that mods replaced, put back when you
  undeploy

**Settings → Folders** (or `patchwork data`) shows each of these and opens
them. To put `<data>` on another drive, use **Move…** there (or
`patchwork data move <folder>`). It brings over everything in the folder,
and what's deployed stays deployed.

## When something goes wrong

Most problems come with a button that fixes them. A few you'll see:

- **A game isn't found**: open it from **Not installed** in the library and
  say where it's installed, or change it in the game's settings.
- **"Start the game from Steam once"** (Linux): a game that runs through
  Proton needs to have been started from Steam once, so Proton sets it up,
  before patchwork can mod it.
- **No Wine prefix** (Linux): a Windows game from outside Steam needs one.
  Patchwork offers to make one, or to use one you already have.
- **Mods that aren't in this profile**: the game's mod folder has mods that
  patchwork didn't put there, often left by another mod manager. **Move them
  aside** keeps them in patchwork's backups, where you can get them back.
- **The game is running**: patchwork won't change its files while it runs;
  **Stop** it, or close it first.
- **The game's files look wrong**: **Check files and deploy**, in the menu
  beside **Deploy**, checks every deployed file and puts back any that
  changed. **Undeploy** takes everything out.
- **The game crashes on start**: when a game patchwork started stops with
  an error, **Activity** has a **Game log** button showing what it printed.

When reporting a bug on the
[issue tracker](https://github.com/patchwork-mods/patchwork/issues), the game
log and the output of `patchwork status` help.

## Games built from source only

Hitman 3 and Deep Rock Galactic are supported when patchwork is built from
source, but left out of releases for licensing reasons. See
[CONTRIBUTING.md](../CONTRIBUTING.md) for building it.
