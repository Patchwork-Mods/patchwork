# The SMF (HITMAN) extension's text. See core.ftl for how these files work.

## Deploying

smf-destinations-failed = couldn't add contracts to the Destinations menu: { $error }
smf-nothing = `{ $name }` has no manifest.json or .rpkg files, so there's nothing to deploy
smf-bad-manifest = `{ $name }`: { $file } isn't a valid SMF manifest: { $error }
# $name is a mod, with the id its manifest gives it
smf-default-options = { $name } gets its default options, since { $why }
smf-unsupported-feature = { $name } uses `{ $feature }`, which patchwork can't deploy yet
smf-unsupported-files = { $name } has .{ $extension } files, which patchwork can't deploy yet
smf-needs = { $name } needs `{ $id }`, which isn't being deployed
smf-incompatible = { $name } doesn't work with `{ $id }`, which is being deployed
smf-already-patched = { $file } has already been changed by another mod manager; if the game misbehaves, verify its files and deploy again
# $value is a name the mod gives that the game's $type has no value for;
# $zero is what's used instead. SMF does the same without saying so.
smf-unknown-enum = { $name }: { $file } uses `{ $value }`, which isn't a { $type } the game has, so it's `{ $zero }` instead (as in SMF)
smf-no-game-file = the game has no { $file }; is its folder set to the right place?

## Mods' options

smf-saved-unreadable = the options saved for it can't be read: { $error }
# $why is what's wrong with the option's condition
smf-option-off = option "{ $name }" is left off, since { $why }
# $condition is when the option's on, as the mod's manifest says it
smf-option-condition = On when: { $condition }
smf-option-condition-tooltip = { $tooltip }

    On when: { $condition }
# The options the mod turns on by itself, by which other mods are enabled
smf-automatic = { $name } (decided by the other mods enabled)
smf-no-manifest = it has no manifest.json
smf-no-group = it has no options "{ $group }"
smf-no-option = "{ $group }" has no option "{ $option }"
# An option's name, in a list of them
smf-quoted = "{ $name }"
smf-pick-one = pick one of { $options } for "{ $group }"
smf-manifest-unreadable = its { $file } can't be read: { $error }
smf-manifest-invalid = its { $file } isn't a valid SMF manifest: { $error }

## Peacock (the server for playing offline)

# Where Peacock's settings are, when patchwork can't find them
peacock-its-options = its options.ini
peacock-set = for Peacock to load the mods' plugins, set `{ $setting }` in { $file }
peacock-set-wine = for Peacock to load the mods' plugins, set `{ $setting }` in { $file } (or `frameworkDeploySummaryPath={ $native }` if Peacock isn't running in Wine)
# A mod's options, as its tab
smf-options = Options

## SMF 3 mods

# $name is a mod, with the id its manifest gives it; $examples are a few
# runtime IDs, like 00123456789ABCDE
smf3-missing-references = { $name } references { $count ->
        [one] a resource
       *[other] { $count } resources
    } that neither the game nor any mod has ({ $examples }), so whatever uses { $count ->
        [one] it
       *[other] them
    } may not work
smf3-deleted-references = { $name } references { $count ->
        [one] a resource
       *[other] { $count } resources
    } that a game update deleted ({ $examples }); the mod can bring { $count ->
        [one] it
       *[other] them
    } back by listing { $count ->
        [one] it
       *[other] them
    } in `restoreResources`
# $partition is an archive name like chunk25; $resource is a runtime ID;
# $limit is a size like 2048 MiB
smf3-too-much-copied = { $name } would need more than { $limit } of the game copied into { $partition } for what { $resource } uses, so patchwork stopped rather than run out of memory; please report this, with the mods in the profile
# $id is a runtime ID or resource path from the mod's manifest
smf3-restore-missing = { $name } asks to restore { $id }, which the game doesn't have
# $games are SMF's names for games, like h1, h3 or h3-epic
smf3-not-for-game = it's only for { $games }
# $reference is a mod's id and the versions of it meant, like Author.Mod@1.0.0
smf3-needs-mod = it needs { $reference }
smf3-incompatible-mod = it doesn't work with { $reference }
# $condition is a Rune expression from the mod's manifest
smf3-bad-condition = its condition `{ $condition }` can't be worked out: { $error }
smf3-option-off = option "{ $id }" is left off, since { $why }
smf3-option-locked = "{ $name }" can't be changed, since { $why }
# $why says why, as the mod explains it
smf3-cant-pick = Can't be picked: { $why }
smf3-cant-deploy = This mod can't be deployed: { $why }
smf3-saved-value-unusable = a saved option is set to its default instead: { $problem }
smf3-no-option = it has no option "{ $id }" to set
smf3-bad-value = option "{ $id }" can't be set to that: { $error }
smf3-automatic = Conditional options
smf3-preset = Preset
# $picks are options this preset picks that are shown elsewhere, like "Colour → Red"
smf3-preset-picks = Also pick: { $picks }
