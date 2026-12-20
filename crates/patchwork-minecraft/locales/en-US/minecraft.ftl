# The Minecraft extension's text. See core.ftl for how these files work.

## Signing in with a Microsoft account

microsoft-unexpected = Microsoft sent something unexpected: { $error }
# $status is an HTTP status, like "500 Internal Server Error"
microsoft-answered = Microsoft answered { $status }
microsoft-declined = signing in was turned down
microsoft-bad-code = Microsoft didn't know the sign-in code
# $error is Microsoft's code for what went wrong, and $why what it says about it
microsoft-said = Microsoft said { $error }
microsoft-said-why = Microsoft said { $error }: { $why }
microsoft-code-expired = the sign-in code ran out before it was used; start signing in again
microsoft-signed-out = Microsoft signed this account out; sign in again
microsoft-unknown-app = Microsoft doesn't know patchwork's app ({ $app }): { $error }
microsoft-sign-in-again = { $name } has to sign in again
microsoft-refresh-failed = couldn't refresh { $name }'s sign-in: { $error }
xbox-no-profile = this Microsoft account has no Xbox profile yet; sign in at minecraft.net once to make one, then try again
xbox-region = Xbox Live isn't available in this account's country or region
xbox-verify-adult = this account has to be verified as an adult on xbox.com before it can play
xbox-child = this is a child's account; an adult has to add it to a Microsoft family at account.microsoft.com before it can play
xbox-refused = Xbox Live turned the account away ({ $status }, error { $error })
xbox-no-user = Xbox Live didn't say who signed in
minecraft-app-refused = Minecraft's services turned patchwork's app away; please report this
minecraft-rate-limited = too many sign-ins for now; wait a minute and try again
minecraft-not-owned = this Microsoft account doesn't own Minecraft: Java Edition, or hasn't picked a player name yet (do that at minecraft.net)

## Offline accounts

offline-no-name = type in a player name
offline-name-too-long = `{ $name }` is too long; player names are up to { $max } characters
offline-name-character = player names can't have `{ $character }` in them, only letters, numbers and underscores

## Setting the game up to run

# $axis is the name the command line gives the Minecraft version
provision-pick-version = pick a Minecraft version first, as in `patchwork env { $axis } 1.21.1`
provision-unknown-loader = can't set { $loader } up yet; pick another mod loader, or set the game up in a launcher like Prism and point patchwork at it
provision-no-version = Mojang has no Minecraft version `{ $version }`
provision-no-loader-version = { $loader } doesn't have a version for Minecraft { $version }
# $name is a mod loader's version, like "Forge 47.3.0"
provision-other-version = { $name } is for Minecraft { $version }, not { $expected }
provision-installer-too-old = { $loader } { $version }'s installer is too old for patchwork to set up; pick a newer version, or set the game up in a launcher like Prism and point patchwork at it

## Shader packs' options

# A shader pack's main settings page, when its own files don't name it.
shaders-main = Main
# The one page of a shader pack's settings, when it has no menus.
shaders-options = Options
shaders-preset = Preset
# "Custom" is what the preset shows when the options match none of them
shaders-preset-detail = Sets many of the pack's options at once. It's Custom when the options don't all match one of them.
shaders-unknown-option = The settings file has `{ $name }`, which isn't one of the pack's options.
shaders-bad-value = The settings file has `{ $name }` as `{ $value }`, which the pack doesn't allow, so it's shown at its default.
shaders-not-zip = the shader pack isn't a zip: { $error }
shaders-unreadable = couldn't read { $name } in the shader pack: { $error }
shaders-no-folder = the shader pack has no shaders folder

## Kinds of accounts

microsoft-account = Microsoft account
offline-account = Offline account
offline-player-name = Player name
offline-player-name-hint = Up to { $max } letters, numbers and underscores. You can only play on your own, in LAN worlds and on servers that don't check accounts.

## Switching a profile to another Minecraft version or mod loader

# $from and $to are Minecraft versions, like "1.21.1"
notes-older = Worlds last played in Minecraft { $from } can be damaged by opening them in { $to }, which is older. Back them up first.
# $from and $to are mod loaders, like "fabric" and "neoforge"
notes-other-loader = Worlds played with { $from } lose the blocks and items of any mods that aren't on { $to } too. Back them up first.
# $from is a mod loader, like "fabric"
notes-no-loader = Worlds played with { $from } lose the blocks and items its mods added once they're opened without them. Back them up first.

## Mods whose jars say they don't work together

clashes-breaks = `{ $name }` says it doesn't work with `{ $with }`; the mod loader won't start the game with both
clashes-breaks-version = `{ $name }` says it doesn't work with `{ $with }` { $version }; the mod loader won't start the game with both
clashes-conflicts = `{ $name }` says it may not work well with `{ $with }`; the game may misbehave with both
# $id is the id the mod loader knows the missing mod by, like "irons_lib";
# $mods the mods that need it
needs-missing =
    { $count ->
        [one] { $mods } needs `{ $id }`, which isn't in the profile; the mod loader won't start the game without it
       *[other] { $mods } need `{ $id }`, which isn't in the profile; the mod loader won't start the game without it
    }
clashes-conflicts-version = `{ $name }` says it may not work well with `{ $with }` { $version }; the game may misbehave with both
