<h1 align="center"><img src="docs/images/patchwork_title.svg" alt="Patchwork" height="96"></h1>
<p align="center"><b>A mod manager that supports every</b>*<b> game, and automatic modpack syncing with your friends</b></p>
<p align="center"><sub>* not actually every game</sub></p>
<p align="center">
  <a href="https://github.com/patchwork-mods/patchwork/releases/latest"><img src="https://img.shields.io/github/v/release/patchwork-mods/patchwork?include_prereleases&label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/patchwork-mods/patchwork" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-blue" alt="Windows, macOS and Linux">
</p>

## What it does

- **Automatic mod syncing**: share a modpack with your friends, and patchwork
  keeps everyone's up to date, even as you update.
- **300+ games**: Minecraft, almost every Thunderstore game, Helldivers 2,
  Hollow Knight, Celeste and [more](registry/games).
- **Every major mod site**: Thunderstore, Nexus Mods, Modrinth, mod.io,
  GitHub and more.
- **Imports from other managers**: r2modman profiles, Modrinth modpacks,
  and plain lists of links.
- **Endless customisability**: add games or change how existing ones are
  handled with a small TOML file, and restyle the app with CSS themes.

<table>
  <tr>
    <td width="50%" align="center"><b>Every game in one library</b><br><img src="docs/images/screenshots/library.png" alt="The game library, showing installed games as cover art" width="100%"></td>
    <td width="50%" align="center"><b>Organise mods into folders</b><br><img src="docs/images/screenshots/folders.png" alt="A Lethal Company profile with its mods grouped into folders, in the Sorbet theme's light mode" width="100%"></td>
  </tr>
  <tr>
    <td width="50%" align="center"><b>Profiles for each game</b><br><img src="docs/images/screenshots/profiles.png" alt="Hollow Knight: Silksong's profiles, in its theme" width="100%"></td>
    <td width="50%" align="center"><b>Browse mods without leaving the app</b><br><img src="docs/images/screenshots/browse.png" alt="Browsing Risk of Rain 2 mods, in its theme" width="100%"></td>
  </tr>
</table>

> [!WARNING]
> Patchwork is in alpha. Back up any saves and game folders you care about
> before you use it, and please report problems on the
> [issue tracker](https://github.com/patchwork-mods/patchwork/issues).

> [!Note]
> Most of patchwork's code was written with Claude Code.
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

| OS | Download | First time you open it |
| --- | --- | --- |
| Windows | `.exe` installer | SmartScreen warns you, since it isn't signed yet: choose **More info** → **Run anyway**. |
| macOS | `.dmg`: drag patchwork into Applications | macOS blocks it, since it isn't signed yet: allow it under System Settings → Privacy & Security → **Open Anyway**. |
| Debian, Ubuntu, Mint, ... | `.deb` | |
| Fedora, openSUSE, ... | `.rpm` | |
| Any other Linux | `.AppImage` | |

The Windows installer, `.deb` and `.rpm` put the CLI on your PATH. On macOS or
with the AppImage, click **Install command-line tool** at the top of the game list.

<details>
<summary><b>Just the CLI</b></summary>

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

</details>

## Getting started

1. Open patchwork. It automatically finds the games you have installed, or you
   can add a game manually if it can't be found.
2. Pick a game and make a profile. Profiles are lists of mods you can switch
   between, like "Vanilla+" and "multiplayer".
3. Add mods from the **Add mods** tab, or paste a mod's link into the search bar.
   What they need is added for you.
4. Click **Deploy** to install the mods, then launch the game how you normally
   would. Or just click "Play".

Playing **deploys** the profile first: it puts the mods into the game, and
keeps a backup of any game files they replace. **Undeploy** (in the menu
beside **Deploy**) takes them out again and puts those files back, so the
game is as it was before.

Or from the CLI:

```sh
patchwork game detect
patchwork profile new lethal-company/main
patchwork add thunderstore:notnotnotswipez-MoreCompany
patchwork deploy
patchwork launch
```

### Sharing with friends

1. Right-click the profile, choose **Share…** and create a ticket.
2. Send it to your friends. They choose **New profile**, then **Join**, and
   paste it.
3. From then on, when anyone adds, removes, updates or turns off a mod,
   everyone gets the change. It's downloaded for you, but nothing deploys
   until you press **Deploy** or **Play**.

There's no server in between: changes go straight from one computer to
another, so they only reach a friend once you're both online. Turn on
**Settings → Background** to keep syncing while the app is closed.

From the CLI, that's `patchwork sync share` and `patchwork sync join <ticket>`.
[Sharing profiles](docs/guide.md#sharing-profiles) in the guide covers
read-only tickets, linking your own computers and background sync.

## More Info

The [guide](docs/guide.md) covers folders, updating, Minecraft, Nexus Mods,
load order, dependencies, syncing, themes, adding games, where files are
kept and what to do when something goes wrong.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for building from source, how the
code is organised, and adding games.

## License

[MIT](LICENSE)
