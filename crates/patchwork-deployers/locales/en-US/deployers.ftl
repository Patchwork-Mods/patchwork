# The deployers's text. See core.ftl for how these files work.

## Placing mods' files by the game's rules

rules-unmatched = no rule for { $path } in `{ $name }`
rules-outside-top = { $count ->
    [one] left out 1 file of `{ $name }` that isn't inside its top folder `{ $top }`
   *[other] left out { $count } files of `{ $name }` that aren't inside its top folder `{ $top }`
}
# None of the mod's files go anywhere. $files names a few of them.
rules-unmatched-all = { $count ->
    [one] nothing in `{ $name }` goes in the game: no rule for { $files }; it may be a tool to run on its own
   *[other] nothing in `{ $name }` goes in the game: no rule for any of its { $count } files ({ $files }); it may be a tool to run on its own
}
# Some of the mod's files go somewhere, and these don't.
rules-unmatched-some = { $count ->
    [one] no rule for { $files } in `{ $name }`; skipped it
   *[other] no rule for { $count } files in `{ $name }` ({ $files }); skipped them
}
# $path is a file in the mod that means its folders can't be laid out
rules-unless = `{ $name }` has { $path }, which patchwork can't handle yet; deployed its files as packed
rules-many-tops = `{ $name }` could start at any of { $folders }; deployed its files as packed

## The rules deployer's setting

rules-unmatched-setting = Files no rule matches
rules-unmatched-warn = Leave them out and warn
rules-unmatched-error = Stop the deploy
rules-unmatched-help = What to do with files in mods that the game's rules don't say where to put.
