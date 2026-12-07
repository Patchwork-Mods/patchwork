# The Helldivers 2 extension's text. See core.ftl for how these files work.

helldivers-no-patches = { $name } has no patch files (`<archive>.patch_0` and the like), so nothing from it is deployed
# A folder in a mod, named in a list of them
helldivers-folder = “{ $name }”
helldivers-top-folder = the mod's top folder
# $folders are the mod's folders that change the same files, and $last the one that wins
helldivers-variants = In { $name }, the folders { $folders } change the same game files, so they're probably versions to choose between, but the mod has no manifest.json to choose with. All of them are deployed, and { $last } wins where they clash; the mod's page may say which to use.
helldivers-bad-manifest = its manifest.json can't be read: { $error }
# What the options picked come to
helldivers-summary = { $count ->
    [one] Deploys 1 patch.
   *[other] Deploys { $count } patches.
}
helldivers-save-failed = can't save the picks: { $error }
# A mod's options, as its tab
helldivers-options = Options
