# The Deep Rock Galactic extension's text. See core.ftl for how these files work.

drg-no-pak = { $name } has no .pak, so none of it was deployed
# $files are the names the game's own pak goes by
drg-no-game-pak = the game's pak wasn't found (looked for { $files } in { $folder })
drg-not-in-game-pak = { $path } isn't in the game's pak; this version of the game may not be supported
drg-unreadable = couldn't read { $path }: { $error }
drg-unreadable-in-pak = couldn't read { $path } from the game's pak: { $error }
drg-outside-mount = { $name }: { $path } is mounted at { $mount }, outside the game's folder
drg-register-failed = { $name }: couldn't register { $path }: { $error }
drg-not-registered = { $name }: { $path } couldn't be read, so it's missing from the asset registry: { $error }
drg-change-failed = couldn't change the game's { $path }: { $error }
drg-registry-write-failed = couldn't write the asset registry: { $error }

## What a deploy's doing, as it goes

drg-reading-game-pak = reading the game's pak
# $name is a mod whose files are being added to the game's
drg-adding = adding { $name }
drg-changing-blueprints = changing the game's blueprints
drg-writing-registry = writing the asset registry
