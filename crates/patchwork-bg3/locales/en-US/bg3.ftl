# The Baldur's Gate 3 extension's text. See core.ftl for how these files work.

## Larian packages (.pak)

pak-not-lspk = it isn't a Larian package (it doesn't start with LSPK)
pak-too-short = it's too short to be a package
pak-version = it's a version { $version } package, and only version { $supported } (Baldur's Gate 3's) can be read
pak-solid = it's a solid package, which can't be read yet
pak-list-short = its file list is cut short
pak-list-broken = its file list is broken
pak-list-broken-why = its file list is broken: { $error }
pak-entry-too-big = { $name } is too big
# $part is another file the package is split into
pak-entry-part-missing = { $name } is in { $part }, which isn't there
pak-entry-short = { $name } is cut short
pak-uncompress = couldn't uncompress { $name }: { $error }
pak-compression = unknown compression method { $method }

## A module's meta.lsx

meta-no-info = it has no ModuleInfo
meta-no-uuid = its ModuleInfo has no UUID
meta-no-folder = its ModuleInfo has no Folder
meta-bad-version = its Version64 `{ $version }` isn't a number

## The load order

bg3-unreadable = couldn't read { $file } from `{ $mod_name }`, so it isn't in the load order: { $error }
bg3-module-twice = { $name } is in both { $first } (from `{ $first_mod }`) and { $second } (from `{ $second_mod }`); the game loads the one in { $second }
bg3-settings-unreadable = couldn't read the game's { $file }, so mods that aren't in the profile are left out of the load order: { $error }
bg3-meta-unreadable = its { $file }: { $error }
bg3-write-failed = couldn't write { $path }: { $error }
# A module in the load order: its folder and version, and the package it's in
bg3-module = { $folder } { $version } in { $file }
# $names are the modules it needs
bg3-module-needs = { $folder } { $version } in { $file }; needs { $names }
bg3-campaign = The game's campaign, always loaded first
bg3-other-module = { $folder } { $version }; not in this profile, but turned on in the game (by its own mod manager, or another one), so it stays loaded, before the profile's
bg3-tier-mods = Mods
# Badges on modules in the load order
bg3-badge-extender = Script Extender
bg3-badge-not-in-profile = Not in profile
bg3-needs-extender = { $count ->
    [one] { $names } needs Script Extender, which isn't installed; add it as a mod (it's on Nexus Mods and GitHub as BG3SE), or turn it off
   *[other] { $names } need Script Extender, which isn't installed; add it as a mod (it's on Nexus Mods and GitHub as BG3SE), or turn them off
}
bg3-load-order = Load order
bg3-load-order-description = The game loads mods' modules one after another, and later ones win when two change the same thing. Turned-off modules stay installed but aren't loaded. Packages without a module of their own (overrides) are always loaded, so they aren't here. The order is written to modsettings.lsx when you deploy.
