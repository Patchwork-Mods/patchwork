# Changelog

Each release's section is its GitHub release notes and what the app's update
dialog shows, so the heading has to match the version being released.

## 0.4.2

- Patchwork now has a website! It can be found at [patchwork.com](patchwork.com).

- Patchwork now supports WASM extensions, meaning you can add deployers without
  needing to rebuild the program from source

- Improved the progress bar and added progress display to activity tab
- Fixed importing curseforge modpacks
- Added ability to mark games as WIP
- CurseForge mods that have to be downloaded in the browser are now picked up
  from your Downloads folder automatically

- Improved Mod version detection for curseforge mods specifically
- Added WIP Satisfactory support, with mods from ficsit.app
- Added an offline mode while there's no internet
- Sync now finds computers on the same network without the internet

## 0.4.1

- Improved background notifications quite a bit
- Added Hitman SMF 3 support, and Hitman is now included in release builds
  - Hitman deploys are much faster now too :)
- Minecraft now parses the mod's files for unlisted dependencies
- Cancelling a deploy now stops faster

### UI

- Added cool slide transitions for going back/forward
- Added Slab, a new neo-brutalist theme
- Improved Settings cog placement and added warning icons for settings errors
- Pressing F5 or Ctrl+r now refreshes the page that you're using
- Improved game search for initials, so "ror2" will now find "risk of rain 2"
- Made it easier to get out of the "Add Mods" tab
- Improved UI to control the background program
- Clicking notifications now takes you to the proper place to deal with them
- Added ability to sort and reorder profiles in overview
- Improved and clarified sync icons on sidebar
- You can now drag profiles around in the sidebar to reorder them
- Added version selection to the right-click menu
- Improved the UI for showing what mods are connected to what dependencies
- Added Advanced toggle in settings and moved some settings around
- Added datetime information and dropdowns to changelogs
- Added Layout and Behaviour sections to Settings
- Profile cards can now be customized
- The mod search bar and Add mods button now stay at the top while you scroll
- Cleaned up the mod list: Auto versions read as plain text, and settings
  are just the cog until you open a mod
- Advanced is now only about settings
- Moved the check for updates button to Settings → Advanced
- Ctrl+Z now undoes mod settings changes
- Ctrl+Z and Ctrl+Shift+Z work in the mod options window before you save
- Mod options windows keep folded sections and the description you were
  looking at when you change something
- Right-click submenus no longer stay highlighted after you move off them

## 0.4.0

A big one. Patchwork now supports Minecraft, mod lists can be split into
folders, and most of the window has been redesigned.

### Games

- Added Minecraft support
  - Fabric, Quilt, Forge and NeoForge, with mods from Modrinth and CurseForge
    (CurseForge needs an API key for now)
  - Shader packs and resource packs, with shader settings you can
    change in patchwork
  - Microsoft and offline accounts
  - Import Modrinth modpacks (paste a link to pick a version) and export
    profiles as `.mrpack`
  - Pick the Minecraft version and loader when making a profile, and switch
    them later: patchwork finds versions of your mods that fit, lets you pick
    replacements, and offers to back up your worlds first
  - Crash reports are shown when the game crashes
- Added Celeste, with Everest and mods from GameBanana
- Added Beat Saber, with mods from BeatMods, custom songs from BeatSaver and
  sabers, notes, avatars and platforms
- Added Baldur's Gate 3
- Added Nexus Mods to Thunderstore games that have mods there, and a handful
  of new Thunderstore games
- Helldivers 2 mods let you pick their options and mixes
- Deep Rock Galactic installs mint's hook alongside the mods, fixing some mods
  never starting in big profiles

### Mods

- Folders in the mod list
  - Drag mods into them, and turn a whole folder on or off
  - Share a folder between a game's profiles, carrying its mods' settings
    with it, or keep it personal
  - Folders in shared profiles can be optional, so each person picks whether
    to use them
- Mod settings can be synced in shared profiles, or kept as your own, and
  sent to other people as a code
- Dependencies can be turned off, removed or pinned to a version, and mods
  that clash say which mods brought them in and offer ways out
- Update channels: a profile or a single mod can choose to get betas or
  alphas
- Updates that have to be downloaded from the browser (like Nexus) wait in
  Activity instead of holding up the rest, and any update can be ignored
- Copy and paste mods between profiles, and add local files from the window
- Mods left in a game's mod folder that patchwork didn't put there are
  pointed out, with the option to set them aside
- Fixed Modrinth and GitHub mods whose newest version is a prerelease always
  saying they had an update

### App

- Redesigned most of the window: a new mod layout, a collapsible sidebar, a
  profile Overview page and a new New profile page
- Settings is now one page, covering patchwork, the game and the profile
- Added an Activity page, showing downloads and what patchwork is doing in
  the background
- Undo and redo (Ctrl+Z, Ctrl+Shift+Z) for most changes to the mod list
- Right-click menus on mods, games, folders and search results, and
  multi-select
- Stop a game started from patchwork, and launch it without mods
- Profiles can be kept up to date in the background: the daemon updates and
  re-deploys them
- Game cards show how many updates are waiting, and right-clicking a game
  updates all its profiles
- Patchwork's data, or just the mod files, can be moved to another folder or
  drive
- Changing a game's folder while mods are deployed offers to move them
- The Sharing page shows who you're connected to and how, and asks for a
  nickname when sharing a profile
- Better Wine and Proton support: DLL overrides, and patchwork can make a Wine
  prefix when a game needs one
- Interrupted downloads pick up where they left off
- The update notice shows what's new
- Patchwork's text is now ready to be translated into other languages

### Themes

- Added a Minecraft theme
- Replaced the built-in themes with Catppuccin and Gruvbox, and added a
  Density setting
- Reworked the game themes

## 0.3.1

Did a lot of improvements for increasing clarity and easy of use from the GUI.
Also added a few new custom themes for games with distinct UI styles

- Fixed Nexus links
- Added Hollow Knight and ModLinks support
- Added ability for themes to declare options
- You can now follow mods, which will give you a notification when a new update comes out.
- Cleaned up the mod tab and improved the buttons
- Shows when a Steam game is on a beta branch beside the profile's name
- Finds installed games in Steam, GOG and Epic each time Patchwork opens, or with the new Find games button, and notices when a game set up has been moved or uninstalled
- When something has to be fixed before an action can continue, Patchwork now explains what and offers to fix it
- A mod whose file changed since it was locked (say, repackaged by its author) can now be accepted at the same version
- Reworked settings page to not require manual saving
- No longer warns about mods for games that aren't set up on this computer
- Added per-mod download progress bars to the manual download modal

### Themes

Added new themes for the following:
- FTL
- Hollow Knight
- Hollow Knight: Silksong
- Return of the Obra Dinn

## 0.3.0

This is a big update, mostly focused on cleaning up the ui a bit and expanding
functionality. Many small gui improvements, such as a theme selector, support
for steam's game art, and a progress bar for downloads

### Mods

- Added support for downloading from Dropbox, Google Drive, MediaFire and ModDB
- Dramatically expanded the mod search bar functionality to allow for adding mods
  too
- Mods are now smarter about what versions of dependencies they need
- Nexus mods with multiple main files ask which to add
- Reduced annoyance of a pinned mod's update notice

### App

- The update dialog shows what's new in the release
- Lots of usability improvements to the mod page
- A few places, such as the settings page, load faster and act snappier
- Added a theme selector to the GUI, and a few 
- Default game art pulls from Steam if possible
- Improved UI for games without profiles
- The Add mods tab works before there's a profile, to look around first;
  adding a mod then asks for a profile to add it to.
- Added checking for updates to the background daemon
- Added progress bar for downloads
- Patchwork doesn't self-update if it was installed via package manager
- The background daemon keeps starting at login after a package manager
  moves Patchwork somewhere new (Homebrew and Nix do on every update).

### Games

- Fixed settings for a few games
- Gave Risk of Rain 2 a custom GUI to match it's in-game UI
- FTL: Faster Than Light, with Slipstream mods, Hyperspace and Multiverse.
  - On Windows, add [Hyperspace's rollback](`https://github.com/FTL-Hyperspace/FTL-Version-Rollback/archive/refs/heads/main.zip`)
  as a mod to turn the game into 1.6.9, which Hyperspace needs
- mod.io takes an OAuth access token as well as an API key
- Hitman and DRG are no longer in the release downloads due to licensing issues.
  Building from source fixes this but we can't ship them in release just yet
