# The built-in extensions's text. See core.ftl for how these files work.

## Config files: INI, JSON, TOML and BepInEx's

config-not-text = it isn't text (UTF-8)
# The same setting is in a section of the file twice
config-key-twice = `{ $key }` is in [{ $section }] more than once; only the first is shown
config-skipped = { $count ->
    [one] 1 setting isn't shown, since it's a list or has no value, which can't be changed here yet
   *[other] { $count } settings aren't shown, since they're lists or have no value, which can't be changed here yet
}
# What a JSON file has wrong with it, and on which line
json-invalid = { $what ->
    [comment] it isn't valid JSON: a comment that doesn't end on line { $line }
    [nesting] it isn't valid JSON: too much nesting on line { $line }
    [list] it isn't valid JSON: a list without a `,` or `]` on line { $line }
    [number] it isn't valid JSON: a number that isn't one on line { $line }
    [key-quotes] it isn't valid JSON: an object key that isn't in quotes on line { $line }
    [key-colon] it isn't valid JSON: a key without a `:` on line { $line }
    [object] it isn't valid JSON: an object without a `,` or `{ "}" }` on line { $line }
    [escape] it isn't valid JSON: a bad `\u` escape on line { $line }
    [text] it isn't valid JSON: text that doesn't end on line { $line }
    [top] it isn't valid JSON: something other than an object at the top on line { $line }
    [after] it isn't valid JSON: more after the end on line { $line }
   *[value] it isn't valid JSON: something that isn't a value on line { $line }
}
toml-invalid = it isn't valid TOML: { $error }
toml-not-a-table = `{ $key }` is a setting, not a table
# The settings at the top of an INI file, before any [section]
ini-top-of-file = Top of the file

## Checks

# A mod (like GTA V's Script Hook V) that only loads in the game versions
# up to the one it was built for, when the game has updated past it
built-for-older-game = { $name } is built for version { $built } of the game, and the game is at { $game } now: it won't load until { $name } is updated for it.

## Installed extensions (extensions.rs)

extensions-unsupported = this build of patchwork can't run extensions compiled to WebAssembly
extensions-installed-unsupported = { $count ->
    [one] 1 installed extension is left out: this build of patchwork can't run extensions compiled to WebAssembly
   *[other] { $count } installed extensions are left out: this build of patchwork can't run extensions compiled to WebAssembly
}
# The registry lists an extension with one id, but its file is another
extension-not-what-listed = the file for extension `{ $listed }` is extension `{ $id }`
extension-unlisted-hosts = extension `{ $id }` fetches from { $hosts }, which the registry doesn't say it does, so it isn't installed
extension-changed = its file has changed since it was installed; install it again
extension-wants-hosts = extension `{ $id }` is left out: it wants to fetch from { $hosts }, which you haven't allowed (`patchwork extension allow { $id }`)
extension-left-out = extension `{ $id }` is left out: { $error }
