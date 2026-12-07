# The FTL extension's text. See core.ftl for how these files work.

ftl-no-dat = the game's ftl.dat wasn't found; only FTL 1.6 and later are supported
ftl-nothing = { $name } has no data/, audio/, fonts/ or img/ folder, so nothing from it is deployed
# For Hyperspace on Linux: $script is the game's start script, $library the code it should load
ftl-no-script = { $name }: the game has no { $script } script to load { $library } from; start FTL.amd64 with LD_PRELOAD={ $library }
# $system is Windows or Linux
ftl-rollback-unused = { $name } rolls back the Windows game, but this copy of FTL is for { $system }, so it isn't used
ftl-rollback-unused-other = { $name } rolls back the Windows game, but this copy of FTL is for another system, so it isn't used
ftl-no-rollback-patch = { $name }: none of its patches is for this { $exe }, so it wasn't rolled back to FTL 1.6.9
ftl-needs-rollback = { $name } needs FTL 1.6.9 on Windows, and this { $exe } isn't it; add the rollback as a mod from { $url } to deploy 1.6.9 in its place
# $versions are the versions of FTL its Hyperspace is for
ftl-hyperspace-version = { $name } has Hyperspace for FTL { $versions }, but this is FTL { $version }
ftl-other-system = { $name } has code for { $other }, but this copy of FTL is for { $system }, so it won't load; add the mod's { $system } download instead

## What a deploy's doing, as it goes

ftl-reading-dat = reading ftl.dat
# $patch is the file the game is patched with
ftl-rolling-back = rolling { $exe } back with { $patch }
