# The Bethesda extensions's text. See core.ftl for how these files work.

## FOMOD installers

fomod-bad-xml = it isn't valid XML: { $error }
fomod-bad-utf16 = it isn't valid UTF-16
fomod-needs-missing = its installer says it needs other mods or files that aren't there
fomod-source-missing = { $what ->
    [folder] its installer installs the folder `{ $path }`, which isn't in it
   *[file] its installer installs the file `{ $path }`, which isn't in it
}
fomod-bad-destination = its installer would install { $path } to { $error }

## Sorting with LOOT's masterlist

loot-sorted = { $count ->
    [one] Sorted 1 plugin with LOOT's masterlist, which has rules for { $known } of them
   *[other] Sorted { $count } plugins with LOOT's masterlist, which has rules for { $known } of them
}
loot-bad-masterlist = couldn't read LOOT's masterlist: { $error }
loot-loop = { $name } is in a loop of plugins that each have to load after another, so it was put before some of them

## Plugins and their load order

# Badges on plugins in the load order
plugin-badge-master = Master
plugin-badge-light = Light
plugin-badge-medium = Medium
plugin-too-short = it's too short to be a plugin
plugin-not-tes4 = it doesn't start with a TES4 record
plugin-header-size = its header says it's { $size } bytes long
plugin-header-short = its header is cut short
# For games that load plugins by their files' dates
plugin-dated-own = { $name } is the game's own, so it loads before every mod's plugin, { $before } included, whatever the load order says; move it up to see the order the game uses
plugin-copy-failed = couldn't copy { $name } to { $path }: { $error }
plugin-unreadable = couldn't read { $name } from `{ $mod_name }`: { $error }
# Plugins in the game's folder that no mod put there
plugin-unlisted = { $count ->
    [one] a plugin in { $folder } isn't from any of the profile's mods, so the game won't load it while it's deployed (if a tool made it, `patchwork capture` keeps it as a mod): { $names }
   *[other] plugins in { $folder } aren't from any of the profile's mods, so the game won't load them while it's deployed (if a tool made them, `patchwork capture` keeps them as a mod): { $names }
}
plugin-tier-masters = Masters
plugin-tier-plugins = Plugins
# $medium is "true" for games that have medium plugins as well as light ones
plugin-limit-full = { $medium ->
    [true] { $count } plugins that aren't light or medium are enabled, counting the game's own, but the game can only load { $limit }; turn some off in the load order, or use light or medium versions of them
   *[false] { $count } plugins that aren't light are enabled, counting the game's own, but the game can only load { $limit }; turn some off in the load order, or use light versions of them
}
plugin-limit-medium = { $count } medium plugins are enabled, counting the game's own, but the game can only load { $limit }; turn some off in the load order, or use light versions of them
plugin-limit-light = { $count } light plugins are enabled, counting the game's own, but the game can only load { $limit }; turn some off in the load order, or merge some of them
plugin-no-masters = Doesn't need any other plugins
# $names are the plugins it needs
plugin-masters = Needs { $names }

## FOMOD installers' options

fomod-not-picked = `{ $name }` has an installer whose options haven't been picked, so it gets the ones it recommends; pick them with its Installer button, or `patchwork options { $name }`
# What the options picked come to
fomod-summary = { $count ->
    [one] Installs 1 file.
   *[other] Installs { $count } files.
}
fomod-save-failed = can't save the picks: { $error }
fomod-unreadable = its installer couldn't be read: { $error }

## The load order, LOOT and installers, as tabs and buttons

plugins-title = Plugins
plugins-description = The game loads these one after another, and later plugins win when two change the same thing. This order is separate from the mods' order, and it's written for the game when you deploy.
loot-title = Sort with LOOT
loot-description = Puts plugins after their masters and in the order LOOT's masterlist gives (its groups, and which plugins load after which), otherwise keeping your order. It doesn't look at what plugins change, as LOOT itself does.
# A mod's FOMOD installer's options
fomod-title = Installer
