# The profile formats's text. See core.ftl for how these files work.

## Patchwork's own zip

archive-not-a-profile = not a patchwork profile (no { $file })
archive-newer-schema = the profile uses schema { $found }, but this build only supports up to { $supported }; update patchwork
archive-bad-entry = bad entry: { $entry }

## Modrinth modpacks (.mrpack)

mrpack-not-locked = the profile has to be locked to export it
mrpack-config-left-out = the settings the profile changes on the Mod config tab aren't in the pack; deploy it and copy the instance's config folder in to keep them
mrpack-outside = left out { $path }, which goes outside the instance
mrpack-not-a-pack = not a modpack (no { $file })
mrpack-format = { $file } is format { $format }, and only format 1 can be read
mrpack-other-game = that's a modpack for { $game }
# $env is what the pack says, which patchwork doesn't know
mrpack-unknown-env = { $path }: unknown env `{ $env }`; kept
mrpack-server-only = { $count ->
    [one] left out 1 file only servers need
   *[other] left out { $count } files only servers need
}
mrpack-no-minecraft = { $file } doesn't say which Minecraft it's for
# $first and $second are mod loaders, like Fabric and Forge
mrpack-two-loaders = the pack needs both { $first } and { $second }
mrpack-unknown-dependency = the pack needs `{ $name }`, which patchwork doesn't know
mrpack-pick-version = pick a Minecraft version for the profile first; a modpack has to say which it's for
mrpack-unknown-loader = modpacks can't say they need { $loader }
mrpack-loader-version = couldn't tell which version of { $loader } to put in the pack; pick one for the profile
mrpack-not-modrinth = { $path } isn't from Modrinth, so it goes where its kind of file goes, which may not be { $folder }
mrpack-no-link = { $path } has no link patchwork can download

## Prism Launcher and MultiMC instances

prism-not-an-instance = not a Prism Launcher or MultiMC instance (no mmc-pack.json)
prism-no-minecraft = { $file } doesn't say which Minecraft the instance is for
# $first and $second are mod loaders, like Fabric and Forge
prism-two-loaders = the instance has both { $first } and { $second }
# $name is a mod only on CurseForge, which patchwork can't download from
prism-no-file = { $name } is from somewhere patchwork can't download from, and the export doesn't have its file; skipped
## CurseForge modpacks

cfpack-not-a-pack = not a CurseForge Minecraft modpack (no { $file } that says it's one)
cfpack-no-source = CurseForge modpacks need the CurseForge source, which isn't built in
cfpack-no-minecraft = { $file } doesn't say which Minecraft it's for
cfpack-unknown-loader = the pack needs `{ $loader }`, which patchwork doesn't know
cfpack-no-export = profiles can't be exported as CurseForge modpacks; export a Modrinth modpack (.mrpack) instead, which CurseForge's app imports

prism-no-export = profiles can't be exported as Prism instances; export a Modrinth modpack (.mrpack) instead, which Prism imports

## r2modman profiles and Thunderstore profile codes

r2modman-bad-code = `{ $code }` isn't a profile code
r2modman-no-profile = Thunderstore didn't send back an r2modman profile
r2modman-bad-data = bad profile data from Thunderstore: { $error }
r2modman-not-locked = the profile needs locking first
r2modman-not-thunderstore = { $name } isn't from Thunderstore, so r2modman can't install it; skipped
r2modman-no-version = { $name } has no usable version; skipped
r2modman-not-a-profile = not an r2modman profile (no { $file })
r2modman-configs-skipped = { $count ->
    [one] skipped 1 config file; patchwork doesn't manage configs yet
   *[other] skipped { $count } config files; patchwork doesn't manage configs yet
}

## Lists of mod links

urls-disabled = { $name } is disabled; skipped
urls-unknown-source = { $name } is from an unknown source; skipped
# $source is the id of the source it's from, like "local"
urls-no-link = { $name } is a { $source } mod, which can't be shared as a link; skipped
urls-no-pin = { $name }'s link can't pin version { $version }; it'll import as the latest
urls-none = none of the profile's mods can be shared as links
urls-not-text = not text
urls-no-links = no links given
urls-unknown-link = { $url } isn't a link patchwork recognizes

## What each format is, in a list of them to export as or import from

archive-description = a zip with the profile, its lockfile and any local mods
cfpack-description = a CurseForge modpack (.zip), for Minecraft
mrpack-description = a Modrinth modpack (.mrpack), for Minecraft
prism-description = a Prism Launcher or MultiMC instance (.zip), for Minecraft
r2modman-description = an r2modman profile file (.r2z), for Thunderstore games
thunderstore-code-description = a Thunderstore profile code (uploads the profile to Thunderstore)
urls-description = a comma-separated list of mod links
