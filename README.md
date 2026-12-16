<p align="center"><img src="docs/images/patchwork_logo.svg" alt="patchwork logo" width="160"></p>
<h1 align="center">Patchwork</h1>
<p align="center">A mod manager for 300+ games and every major mod site, with endless customizability and modpacks to sync with your friends</p>
<hr>

## What it does

- **Lots of games**: Currently supports (but is not limited to)
  - Minecraft
  - almost every Thunderstore game
  - Helldivers 2
  - Hollow Knight
  - Celeste
  - And More!
- **Every major mod site**: Thunderstore, Nexus Mods, Modrinth, mod.io,
  GitHub and more.
- **Automatic Mod Syncing**: You can share a profile with your friends, and enabling/disabling mods is automatically done by everyone in sync through peer-to-peer.
- **Imports from other managers**: r2modman profiles, Thunderstore codes,
  modpacks and plain lists of links.
- **Endless Customizability**: add new games or change how existing ones are handled
  with a TOML file, and restyle the app with CSS themes.

<table>
  <tr>
    <td width="50%" align="center"><b>Every game in one library</b><br><img src="docs/images/screenshots/library.png" alt="The game library, showing installed games as cover art" width="100%"></td>
    <td width="50%" align="center"><b>Organise mods into folders</b><br><img src="docs/images/screenshots/folders.png" alt="A Lethal Company profile with its mods grouped into folders" width="100%"></td>
  </tr>
  <tr>
    <td width="50%" align="center"><b>Profiles for each game</b><br><img src="docs/images/screenshots/minecraft-overview.png" alt="Minecraft's profiles, each with its own loader and version" width="100%"></td>
    <td width="50%" align="center"><b>Search every site at once</b><br><img src="docs/images/screenshots/browse.png" alt="Browsing Nexus Mods and Thunderstore together, in the Silksong theme" width="100%"></td>
  </tr>
</table>

> [!WARNING]
> Patchwork is in alpha. Back up any saves and game folders you care about
> before you use it, and please report problems on the
> [issue tracker](https://github.com/patchwork-mods/patchwork/issues).

> [!Note]
> Most of patchwork's code was written with claude code.
> The design, architecture and review are done by a maintainer with a CS background
> and experience building mod managers, and every change is tested before release.
>
> See [CONTRIBUTING.md](CONTRIBUTING.md#ai-use) for the policy on
> AI-assisted contributions.

## Installing

Download the file for your OS from the
[latest release](https://github.com/patchwork-mods/patchwork/releases/latest).
The app comes with the `patchwork` CLI, and updates itself from the button at
the top of the game list.

### Windows

Download and run the `.exe` installer. SmartScreen will warn you, since the installer isn't signed yet. Choose
   **More info** → **Run anyway**.

### macOS

Download the `.dmg`, open it, and drag patchwork into Applications. The first time you open it, macOS blocks it,
since it isn't signed yet. Allow it under System Settings → Privacy & Security → **Open Anyway**.

To use the CLI, click **Install command-line tool** at the top of the game list.

### Linux

| Distro | Download |
| --- | --- |
| Debian, Ubuntu, Mint, ... | `.deb` |
| Fedora, openSUSE, ... | `.rpm` |
| Anything else | `.AppImage` |

The `.deb` and `.rpm` put the CLI on your PATH. With the AppImage, click
**Install command-line tool** at the top of the game list.

### Just the CLI

If you don't want the app, install only the CLI:

```sh
# Linux / macOS
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/patchwork-mods/patchwork/releases/latest/download/patchwork-cli-installer.sh | sh
```

```powershell
# Windows
powershell -ExecutionPolicy Bypass -c "irm https://github.com/patchwork-mods/patchwork/releases/latest/download/patchwork-cli-installer.ps1 | iex"
```

Update it with `patchwork self-update`.

## Getting started

1. Open patchwork
2. Pick a game and make a profile.
3. Add mods from the **Add mods** tab, or paste a mod's link into the search bar.
4. Press **Deploy**, then **Play**.

Or from the CLI:

```sh
patchwork game detect
patchwork profile new lethal-company/main
patchwork add thunderstore:notnotnotswipez-MoreCompany
patchwork deploy
patchwork launch
```

To play with friends, open the profile's **Share…** dialog (or run
`patchwork sync share`) and send them the ticket.

The [guide](docs/guide.md) covers load order, dependencies, syncing,
themes, adding games and where files are kept.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for building from source, how the
code is organised, and adding games.

## License

[MIT](LICENSE)
