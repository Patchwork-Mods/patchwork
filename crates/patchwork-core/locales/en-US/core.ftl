# Core's messages in American English, which every other language falls
# back to. See crates/patchwork-core/src/i18n.rs; the code asks for them
# with tr!("id", name = value).
#
# Write them as the rest of patchwork's text is written: whole sentences,
# with plurals and the like as Fluent selectors rather than put together
# in the code.

## Lists of names, as CLDR's list patterns have them: two together, or
## more, the last two joined by -end and the ones before by -middle, and
## -start for the first.

list-and-pair = { $first } and { $rest }
list-and-start = { $first }, { $rest }
list-and-middle = { $first }, { $rest }
list-and-end = { $first } and { $rest }
list-or-pair = { $first } or { $rest }
list-or-start = { $first }, { $rest }
list-or-middle = { $first }, { $rest }
list-or-end = { $first } or { $rest }
# A list cut short: $names is the first few, joined by list-separator,
# and $count how many more there are.
list-separator = {", "}
list-and-more = { $names } and { $count } more

## Fixes (fix.rs): what a button that applies one says, and what's shown
## while it runs (-doing). $names is a list of mods' names.

fix-accept-changed = { $count ->
    [one] Use the new file
   *[other] Use the new files
}
fix-accept-changed-doing = Using the new file for { $names }…
fix-update-mods = Update to latest
fix-update-mods-doing = Updating { $names }…
fix-remove-mod = Remove { $name }
fix-remove-mods = Remove them
fix-remove-mods-doing = Removing { $names }…
fix-disable-dependency = Turn off { $name }
fix-disable-dependency-doing = Turning off { $name }…
fix-enable-dependency = Turn { $name } back on
fix-enable-dependency-doing = Turning { $name } back on…
fix-undeploy = Undeploy and continue
fix-redeploy = Undeploy and deploy again
fix-undeploy-doing = Undeploying…
fix-stop-game = Stop the game
fix-stop-game-doing = Stopping the game…
fix-deploy = Deploy
fix-deploy-doing = Deploying…
fix-migrate = Update mods for it
fix-migrate-doing = Updating mods for the new version of the game…
fix-set-game-path = Use this folder
fix-choose-game-path = Choose folder…
# $name is what a website is for, like Everest (a name, so not translated)
fix-open-page = Get { $name } from its website
fix-open-page-doing = Opening { $name }'s website…
fix-make-prefix = Make one for this game
fix-make-prefix-there = Make a new prefix there
# $game is the game's name
fix-make-prefix-doing = Making a Wine prefix for { $game }…
# $path is a folder, like ~/.wine
fix-set-prefix = Use { $path }
fix-choose-prefix = Choose a prefix…
fix-set-prefix-doing = Setting the game's Wine prefix…
# $name is what's installed, like Everest (a name, so not translated), and
# $version the version a profile picked for it, or "none" for its newest
fix-set-up-game = { $version ->
        [none] Install { $name }
       *[other] Install { $name } { $version }
    }
fix-set-up-game-doing = { $version ->
        [none] Installing { $name }…
       *[other] Installing { $name } { $version }…
    }
fix-set-game-path-doing = Setting the game's folder…
fix-lock = Download
fix-lock-doing = Downloading…
fix-sync = Get it from my other PC
fix-sync-doing = Waiting for your other PC…
fix-update-patchwork = Update Patchwork
fix-update-patchwork-doing = Updating Patchwork…
fix-profile-settings = Open profile settings
fix-profile-settings-doing = Opening profile settings…
fix-source-settings = Open Settings
fix-source-settings-doing = Opening Settings…
fix-sign-in = Sign in…
fix-sign-in-doing = Signing in…
fix-use-everywhere = Use in every profile
fix-use-everywhere-doing = Saving { $name } for every profile…
fix-keep-here = Keep it only in this profile
fix-keep-here-doing = Keeping { $name } only in this profile…
fix-make-required = Make { $name } required
fix-make-required-doing = Making { $name } required…
fix-go-back-restore = Put them back as they were
fix-go-back-copy = Copy them in as they were
fix-go-back-keep = Keep them as they are
fix-revert-doing = Reverting…
fix-rollback-doing = Rolling back…
fix-forget-set = Stop including it
fix-forget-set-doing = Removing the missing set…
fix-use-shared-name = Rename it to { $name }
fix-use-shared-name-doing = Renaming it to { $name }…
fix-keep-own-name = Keep calling it { $name }
fix-keep-own-name-doing = Keeping the name { $name }…
fix-keep-in-background = Turn on background updates
fix-keep-in-background-doing = Turning on background updates…
fix-accept-requirement = It works with { $version }
fix-accept-requirement-doing = Accepting { $name }'s version of { $dependency }…
fix-go-without =
    { $count ->
        [one] Go without it
       *[other] Go without them
    }
fix-go-without-doing = Leaving out what { $mods } can't get…
fix-share-in-game = Change for everyone
fix-share-in-game-doing = Changing the synced settings for everyone…
fix-put-back = Use the profile's
fix-put-back-doing = Putting the profile's settings back…
fix-look-at-sent = Look
fix-look-at-sent-doing = Opening the settings sent…
fix-dismiss-sent = Dismiss
fix-dismiss-sent-doing = Putting the settings away…
# $profile is the name of the profile already here that an import would update
fix-import-replacing = Update { $profile }
fix-import-replacing-doing = Updating { $profile }…
# $name is a free name for a new profile, like "Survival 2"
fix-import-as = Import as { $name }
fix-import-as-doing = Importing as { $name }…
fix-set-aside-strays = { $count ->
    [one] Move it aside
   *[other] Move them aside
}
fix-set-aside-strays-doing = Moving { $names } into patchwork's backups…
fix-keep-strays = { $count ->
    [one] Keep it
   *[other] Keep them
}
fix-keep-strays-doing = Keeping { $names }…
# $id is the id the game knows a mod by, like "irons_lib"
fix-add-needed = Find and add { $id }
fix-add-needed-doing = Looking for { $id }…
# $name is a mod found for a missing id, $source where, like "Modrinth"
fix-add-found = Add { $name } from { $source }
fix-add-found-doing = Adding { $name }…
# $text is what's searched for, like "irons_lib"
fix-search-mods = Search for { $text }
fix-search-mods-doing = Searching for { $text }…
# for a mod a mod's own files say they need, when the game works without it
fix-not-needed = It's not needed
# $mods is a list of mod names, $count how many
fix-not-needed-doing = { $count ->
    [one] Noting that { $mods } doesn't need { $id }…
   *[other] Noting that { $mods } don't need { $id }…
}

## Issues: problems with a profile, shown in its warnings (issue.rs and
## where they're found). Names of mods and the like are in `backticks`.

# $supports is the game versions the mod says it's for, like "1.20–1.20.4"
issue-incompatible-game = `{ $name }` is for { $game } { $supports }, but { $version } is installed; look for a version of it that works with { $version }
# $axis is what the game calls something the profile picks, like "mod
# loader", and $supports a list of what the mod works with ("Fabric or
# Quilt")
issue-incompatible-env = `{ $name }` is for { $axis } { $supports }, but the profile uses { $value }; look for a version of it that works with { $value }
# $names are settings' names, like "Max saves, Auto-load and 2 more"
issue-synced-in-game = { $count ->
    [one] You changed { $names } in game, but it's synced, so everyone has the profile's value; deploying puts that back here
   *[other] You changed { $names } in game, but they're synced, so everyone has the profile's values; deploying puts those back here
}
issue-synced-in-game-followed = { $count ->
    [one] { $names } was changed in game, but it's synced, so it goes back to the profile's value when it's next deployed
   *[other] { $names } were changed in game, but they're synced, so they go back to the profile's values when it's next deployed
}
# $from is who sent them, as they call themselves; $mods names the mods
# they're for, like "Sodium and Iris"
issue-sent-settings = { $count ->
    [one] { $from } sent you a setting for { $mods }
   *[other] { $from } sent you { $count } settings for { $mods }
}
issue-sent-settings-someone = { $count ->
    [one] Someone sent you a setting for { $mods }
   *[other] Someone sent you { $count } settings for { $mods }
}
issue-sent-suggestion = { $count ->
    [one] { $from } suggests a setting for { $mods } for everyone
   *[other] { $from } suggests { $count } settings for { $mods } for everyone
}
issue-sent-suggestion-someone = { $count ->
    [one] Someone suggests a setting for { $mods } for everyone
   *[other] Someone suggests { $count } settings for { $mods } for everyone
}
# $name_by and $with_by are the mods that need $name and $with, for a
# dependency, or "none" for one of the profile's own mods
issue-incompatible-mod = `{ $name }`{ $name_by ->
        [none] {""}
       *[other] {" "}(needed by { $name_by })
    } says it doesn't work with `{ $with }`{ $with_by ->
        [none] {""}
       *[other] {" "}(needed by { $with_by })
    }; the game may crash or misbehave with both
issue-incompatible-mod-version = `{ $name }`{ $name_by ->
        [none] {""}
       *[other] {" "}(needed by { $name_by })
    } says it doesn't work with `{ $with }` { $version }{ $with_by ->
        [none] {""}
       *[other] {" "}(needed by { $with_by })
    }; the game may crash or misbehave with both
issue-dependency-off =
    { $count ->
        [one] `{ $name }` is turned off, though { $mods } needs it
       *[other] `{ $name }` is turned off, though { $mods } need it
    }
issue-missing-extension = { $game } uses the `{ $id }` extension, which this build of patchwork doesn't include, so some of what it does for { $game } is missing
issue-unknown-hook = { $game } turns off `{ $name }` of the `{ $ext }` extension, which doesn't have one; check the `off` list in its `[ext.{ $ext }]`
issue-artifact-changed = `{ $name }` downloads as a different file now than the one it was locked with, most likely because it was repackaged; use the new file to deploy it
issue-on-another-pc-one = `{ $name }` was added from a file on another PC that hasn't been copied here yet
issue-on-another-pc = { $count } mods were added from files on another PC that haven't been copied here yet
# $title is what's in the way, like "Nexus Mods needs an API key"
issue-download-blocked-one = `{ $name }` can't be downloaded: { $title }
issue-download-blocked = { $count } mods can't be downloaded: { $title }
issue-game-changed = { $game } has changed since this profile was deployed ({ $from } -> { $to }); deploy again, and check that its mods work with this version
issue-game-updated = { $game } has updated since this profile was deployed ({ $from } -> { $to }), so its mods may need other versions
issue-files-changed = { $changed ->
    [0] { $missing ->
        [one] 1 file patchwork deployed is missing
       *[other] { $missing } files patchwork deployed are missing
    }
   *[other] { $missing ->
        [0] { $changed ->
            [one] 1 file patchwork deployed has been replaced
           *[other] { $changed } files patchwork deployed have been replaced
        }
        [one] 1 file patchwork deployed is missing and { $changed } replaced
       *[other] { $missing } files patchwork deployed are missing and { $changed } replaced
    }
}, most likely by a game update or a check of the game's files; deploy again to put them back

## Keeping a profile up to date (keep.rs). $title is what's in the way,
## and $error what went wrong.

issue-keep-held-back = It isn't being kept up to date: { $title }
issue-keep-failed = It isn't being kept up to date: deploying failed: { $error }
issue-keep-failed-title = Deploying it failed
issue-keep-failed-detail = Patchwork tried to deploy it to keep it up to date, but that failed partway: { $error }. It won't try again by itself until it's deployed.
issue-update-skipped = { $name } couldn't be updated automatically, so it was left as it is: { $error }
issue-update-skipped-to = { $name } couldn't be updated to { $version } automatically, so it was left as it is: { $error }
keep-moves-files-title = Deploying would move files out of the way
keep-moves-file = { $profile } wasn't deployed again to keep it up to date because `{ $file }` that Patchwork didn't put there would have to be moved out of the way first. Deploy it to go ahead: it's kept, and put back when it's undeployed.
keep-moves-files = { $profile } wasn't deployed again to keep it up to date because { $count ->
    [0] files
   *[other] { $count } files, like `{ $file }`,
} that Patchwork didn't put there would have to be moved out of the way first. Deploy it to go ahead: they're kept, and put back when it's undeployed.

## A linked folder someone else changed (changed_folders.rs). $what is a
## list of the folder-changed-… below, and $others the other profiles
## that have the folder.

issue-folder-changed = Someone you share { $profile } with changed { $folder } ({ $what }), which is also in { $others }; it's changed only in this profile for now
folder-changed-renamed = renamed it from { $from }
folder-changed-optional = made it optional
folder-changed-added = added { $names }
folder-changed-removed = removed { $names }
folder-changed-changed = changed { $names }
folder-changed-moved = moved its mods around

# $profile is what the user calls the profile, $name what someone it's
# synced with suggested calling it instead.
issue-name-suggested = Someone you sync { $profile } with suggests calling it { $name }
rename-followed = { $profile } is only followed here, so you can only rename it for yourself
issue-missing-set = { $profile } includes a shared set that isn't on this computer ({ $set })

## A mod that needs a version of another the profile doesn't have
## (lock.rs). $needs is how it says which: any, at-least or exact
## $version. $found is the version the profile has.

unmet-requirement = `{ $name }` needs `{ $dependency }` { $needs ->
    [at-least] { $version } or newer
    [exact] exactly { $version }
   *[any] any version
}, but { $found } is the newest available
unmet-requirement-pinned = `{ $name }` needs `{ $dependency }` { $needs ->
    [at-least] { $version } or newer
    [exact] exactly { $version }
   *[any] any version
}, but the profile pins it to { $found }

## Blockers for errors (error.rs)

schema-title = Patchwork needs updating
# $kind is what was saved, like "profile" or "lockfile"
schema-detail = { $path } was saved by a newer version of Patchwork, most likely on another PC it syncs with. It's { $kind } schema { $found }, and this version only reads up to { $supported }. Update Patchwork to use it here.
changed-title = { $name } changed since it was locked
changed-title-many = { $count } mods changed since they were locked
changed-detail = { $name } downloads as a different file now than the one this profile was locked with, here or on a PC it syncs with. That usually means its author or the site it's from repackaged it. Using the new file keeps { $name } at the same version, and PCs this profile syncs with will use it too.
changed-detail-version = { $name } { $version } downloads as a different file now than the one this profile was locked with, here or on a PC it syncs with. That usually means its author or the site it's from repackaged it. Using the new file keeps { $name } at the same version, and PCs this profile syncs with will use it too.
changed-detail-many = { $names } download as different files now than the ones this profile was locked with, here or on a PC it syncs with. That usually means their authors or the sites they're from repackaged them. Using the new files keeps them at the same versions, and PCs this profile syncs with will use them too.

## Keeping profiles up to date only while Patchwork's open, since the
## daemon isn't set up to start (notInstalled), is off, or has the task
## that does it off (taskOff). In patchwork-daemon's autodeploy.rs.

issue-not-in-background = It's only kept up to date while Patchwork is open: { $reason ->
    [notInstalled] Patchwork's background daemon isn't set up to start when you log in
    [off] Patchwork's background daemon is off
   *[taskOff] the background daemon's task that keeps profiles up to date is off
}
background-off-title = Background updates are off
background-off-detail = { $reason ->
    [notInstalled] Patchwork's background daemon isn't set up to start when you log in
    [off] Patchwork's background daemon is off
   *[taskOff] The background daemon's task that keeps profiles up to date is off
}, so this profile will only be kept up to date while Patchwork is open. Turn background updates on to keep it up to date when you start the game from somewhere else, such as Steam.

## Errors (error.rs). $id is what was asked for by its id, and $error what
## went wrong, which may be in English when it comes from somewhere else
## (the system, a website).

error-schema = { $path } uses { $kind } schema { $found }, but this build only supports up to { $supported }; update patchwork
error-json = error decoding json: { $error }
error-unknown-game = unknown game `{ $id }`
error-unknown-source = unknown source `{ $id }`
error-unknown-deployer = unknown deployer `{ $id }`
error-unknown-format = unknown profile format `{ $id }`
error-source = source `{ $id }`: { $error }
error-deployer = deployer `{ $id }`: { $error }
error-extension = extension `{ $id }`: { $error }
error-uuid = uuid error: { $error }
error-busy = another patchwork process is running (lock held on { $path })
error-needs-download = { $count ->
    [one] this mod has to be downloaded from its page first:
   *[other] these mods have to be downloaded from their pages first:
}
error-self-update = updating patchwork: { $error }
error-cancelled = cancelled
# a request that failed for want of an internet connection; $host is the
# server it was for, like api.nexusmods.com
error-offline = couldn't reach { $host }: no internet connection
# $expected and $got are the start of the files' hashes
error-changed = `{ $name }` changed since it was locked (expected { $expected }, got { $got })
error-changed-many = { $names } changed since they were locked

## Blockers raised where something's in the way. Each has the message
## for where only a sentence fits, and a -title and -detail for the
## window's dialog.

# $ext is the id of the extension that signs in, for the command
sign-in-needed = sign in to play { $game }: `patchwork account add { $ext }`
sign-in-needed-title = Sign in to play { $game }
sign-in-needed-detail = { $game } starts signed in to your account. Sign in once and Patchwork remembers it, keeping its tokens in the system keychain.
sign-in-failed-title = Couldn't sign in to { $game }
sign-in-failed-detail = { $error }. Sign in again, or if you're offline, try again once you're back online.
not-downloaded = `{ $name }` hasn't been downloaded yet
not-downloaded-title = { $name } hasn't been downloaded yet
not-downloaded-detail = { $name } has to be downloaded before its files can be looked at. Downloading gets everything { $profile } needs that isn't here yet.
on-another-pc = `{ $name }` is a local mod from another machine, and its file isn't on this one
on-another-pc-title = { $name } is on another PC
on-another-pc-detail = { $name } was added from a file on another PC this profile syncs with, and that file hasn't been copied here yet. Syncing copies it over once that PC is on and running Patchwork.
# Game setups: something a game needs installed into its own folder before
# its mods work (Celeste's Everest, say). $name is what it installs, a name.
game-setup-missing = { $name } isn't installed in { $game }'s folder, and its mods need it
game-setup-missing-title = Install { $name }?
game-setup-missing-detail = { $game }'s mods need { $name }, which isn't in the game's folder. Patchwork can install its newest version there. It changes the game's own files, so undeploying won't take it out, and an update to the game can undo it.
issue-game-setup-missing = { $name } isn't installed in { $game }'s folder, so its mods won't load
# $installed is the version in the game's folder, $wanted the one the profile picks
game-setup-wrong-version = { $game }'s folder has { $name } { $installed }, but this profile uses { $wanted }
game-setup-wrong-version-title = Switch to { $name } { $wanted }?
game-setup-wrong-version-detail = This profile uses { $name } { $wanted }, but { $game }'s folder has { $installed }, which every profile of the game shares. Patchwork can install { $wanted } in its place. Deploying another profile that picks a different version will ask to switch again; one that doesn't pick a version uses whichever is installed.
issue-game-setup-wrong-version = { $game }'s folder has { $name } { $installed }, but this profile uses { $wanted }
game-setup-still-wrong = { $name } { $installed } is still installed after the installer for { $wanted } ran
game-setup-unknown = couldn't tell whether { $name } is installed: { $error }
game-setup-installing = Installing { $name }
game-setup-no-program = { $name }'s download doesn't have { $path }, which installs it
game-setup-failed = installing { $name } failed ({ $status }):
    { $output }
    { $log ->
        [none] {""}
       *[other] More is in { $log }.
    }
game-setup-still-missing = { $name } still isn't installed after its installer ran
no-game-setup = { $game } doesn't need anything installed into its folder
no-such-game-setup = { $game } has nothing called { $id } to install into its folder
not-installed = patchwork doesn't know where { $game } is installed
not-installed-title = Where's { $game } installed?
not-installed-found = Patchwork hasn't been told where { $game } is installed yet, but it looks to be in { $path }. Use that folder, or choose where it is from the game's settings.
not-installed-detail = Patchwork hasn't been told where { $game } is installed yet, and couldn't find it. Choose the folder it's installed in.
# $needs is what the personal mods need (unmet-requirement above), one
# after another
personal-needs-newer = { $needs } (personal mods can't change what { $profile } shares)
personal-needs-newer-title = A personal mod needs a newer version
# $count is how many personal mods there are, and $name the first one
personal-needs-newer-detail = { $needs }. Personal mods go on top of what everyone shares, so { $count ->
    [one] `{ $name }` can't change the versions it's locked to. Remove it,
   *[other] they can't change the versions it's locked to. Remove them,
} or ask whoever shares { $profile } to update.

## Something that can't change while mods are deployed. Each has a message
## and a -why, which goes at the start of the blocker's detail ($why
## below). $place is where they're deployed: the game's folder or a
## profile's instance, $name being the game's or the profile's.

deployed-to-title = Mods are deployed to { $place ->
    [game] { $name }'s folder
   *[instance] { $name }'s instance
}
undeploy-first-detail = { $why } Undeploying takes every file Patchwork put in { $place ->
    [game] { $name }'s folder
   *[instance] { $name }'s instance
} back out and puts back any of the game's own files they replaced. Your profiles stay as they are, and you can deploy again afterwards.
# $profile is the profile to deploy again afterwards
redeploy-after-detail = { $why } Patchwork can take every file it put in { $place ->
    [game] { $name }'s folder
   *[instance] { $name }'s instance
} back out, putting back any of the game's own files they replaced, make the change, and then deploy { $profile } again. Or it can just undeploy, and you deploy again when you like. Your profiles stay as they are either way.
instance-change-deployed = { $profile } is deployed, so where it's deployed to can't change
instance-change-deployed-why = { $profile } is deployed, so it has to come out before it can move between the game's folder and an instance of its own. Otherwise Patchwork would lose track of its files.
delete-deployed = { $profile } is deployed, so it can't be deleted
delete-deployed-why = { $profile } is deployed, so its mods have to come out before it's deleted. Otherwise they'd be left in the game with nothing keeping track of them.
folder-change-deployed = mods are still deployed to { $path }
folder-change-deployed-why = Mods are still deployed to { $path }, so they have to come out of there before { $game }'s folder can change. Otherwise Patchwork would lose track of them.
link-change-deployed = mods are still deployed to { $path }, so how they're linked can't change
link-change-deployed-why = Files Patchwork already placed stay the way they were placed, so how they're linked can only change while nothing's deployed.
# $now is the folder that's set now
root-moved = mods are deployed to { $path }, but { $game } is now set to { $now }
root-moved-why = Mods are deployed to { $path }, but { $game } is now set to { $now }. They have to come out of the old place before deploying to the new one, or Patchwork would lose track of them.
root-gone = mods are deployed to { $path }, but { $game } doesn't have a folder set for them any more
root-gone-why = Mods are deployed to { $path }, but { $game } doesn't have a folder set for them any more. They have to come out of the old place before deploying anywhere else, or Patchwork would lose track of them.
optional-folder = { $name } is optional in { $profile }, so it can't be in other profiles too
optional-folder-title = { $name } is optional
optional-folder-detail = { $name } is optional in { $profile }: everyone it's synced with picks for themselves whether its mods are on. A folder in more profiles than one has its mods on or off in each profile instead, so it has to be required first. Its mods stay as they are for you, and everyone else gets them as you have them.

## What keeping a profile up to date came to (keep.rs), and what the
## background daemon says about it (patchwork-daemon's autodeploy.rs).

keep-off = { $profile } isn't kept up to date
keep-up-to-date = { $profile } is up to date
keep-not-deployed = { $profile } isn't deployed
# $other is the profile that's deployed instead
keep-paused = { $profile } is paused while { $other } is deployed
keep-paused-another = { $profile } is paused while another profile is deployed
keep-waiting = { $count ->
    [0] { $profile } has changes waiting for the game to close
    [one] { $profile } has 1 update waiting for the game to close
   *[other] { $profile } has { $count } updates waiting for the game to close
}
keep-deployed = { $count ->
    [0] { $profile } was deployed again
    [one] { $profile } was deployed with 1 update
   *[other] { $profile } was deployed with { $count } updates
}
keep-game-updated-title = { $game } updated, and some mods don't fit
keep-game-updated-detail = { $game } updated from { $from } to { $to }. { $count ->
    [one] One of the profile's mods has
   *[other] { $count } of the profile's mods have
} nothing that fits the new version, so patchwork won't update them by itself. See what updating them would do, and choose what to do with the ones that don't fit.
keep-needs-you = { $profile } can't be kept up to date: { $title }
keep-deploy-failed-profile = { $profile } couldn't be deployed: { $error }
keep-deploy-failed = Deploying it failed: { $error }
keep-failed = { $profile }: couldn't keep it up to date: { $error }
keep-skipped = Couldn't update { $name } in { $profile }
keep-held-back = { $profile } isn't being kept up to date
keep-started-held-back = { $profile } is running without its latest mods
keep-redeployed = { $profile } was deployed again
keep-redeployed-detail = It had changes that weren't deployed yet.
keep-updated = { $profile } is up to date
keep-updated-detail = Updated { $names } and deployed it.
# after a sentence saying what's wrong, $why, which has no full stop
open-to-fix = { $why }. Open Patchwork to fix it.
# $why is what was sent, like "Alex sent you 4 settings for Sodium"
open-to-look = { $why }. Open Patchwork to look at them.
# $why is a suggestion or a change someone made, like "Someone you sync Main with suggests calling it Survival"
open-to-choose = { $why }. Open Patchwork to choose what to do.

## The background daemon's tasks, as settings (patchwork-daemon), and
## what they say they did.

task-autodeploy = Keeping profiles up to date in the background
task-autodeploy-notify = Tell me when mods are updated
task-after-play = Taking mods back out of games after playing, for games set to have mods only while played from Patchwork
# $game is the game's name
after-play-undeployed = Took the mods back out of { $game }, since it's closed
after-play-failed = Couldn't take the mods back out of { $game } after playing: { $error }
task-updates = Automatic mod update checks
task-updates-notify = Notify me about mods I follow
task-sync = Automatic profile sync with other computers
task-sync-notify = Tell me about settings, suggestions and problems that arrive by sync
updates-found-one = { $profile }: { $name } can be updated to { $version }
updates-found = { $count } mods can be updated
# $name is one of the mods, with why it couldn't be checked
updates-check-failed = { $count ->
    [one] couldn't check 1 mod: { $name }
   *[other] couldn't check { $count } mods, such as { $name }
}
updates-follows-failed = couldn't read the mods you follow: { $error }
updates-out = { $name } { $version } is out
updates-out-detail = It can be updated in { $profiles }.
updates-out-many = { $count } mods you follow have updates
updates-out-many-detail = { $names }.
needs-attention = { $profile } needs attention
# what clicking a notification does, where the system shows it as a button
notify-open = Open Patchwork
sent-notify-title = Settings for { $profile }
sync-moved = { $profile }: moved to a new document this computer hasn't been told about
sync-added = { $profile }: added
sync-updated = { $profile }: updated
sync-received-files = { $count ->
    [one] { $profile }: got 1 local mod file from other computers
   *[other] { $profile }: got { $count } local mod files from other computers
}

## A setting in a mod's or a config file's options (options.rs): what it
## should be, and why what it was set to won't do. $range says which of
## $min and $max there are: both, min, max or none.

field-toggle = true or false
field-int = { $range ->
    [both] a whole number from { $min } to { $max }
    [min] a whole number of at least { $min }
    [max] a whole number of at most { $max }
   *[none] a whole number
}
field-float = { $range ->
    [both] a number from { $min } to { $max }
    [min] a number of at least { $min }
    [max] a number of at most { $max }
   *[none] a number
}
field-text = text
# $choices is a list of what it can be
field-choice = one of { $choices }
field-color = a colour like #ff8800
field-color-alpha = a colour like #ff8800 or #ff880080
field-preset = a preset, one of { $presets }
# $should is one of the field-… above
field-wrong = `{ $title }` should be { $should }, not { $value }
field-one-line = `{ $title }` should be one line
field-out-of-range = `{ $title }`: { $error }
field-less-than = { $value } is less than { $min }
field-more-than = { $value } is more than { $max }
field-preset-set = `{ $title }` is a preset, which isn't set itself: set the settings it sets

## Deploying, and the settings a profile changes in the game's config files
## (deploy.rs, config.rs). $path is a config file's path in the game.

deploy-drifted = { $count ->
    [one] 1 deployed file was changed or deleted since it was deployed, most likely by a game update or a check of the game's files; it'll be put back
   *[other] { $count } deployed files were changed or deleted since they were deployed, most likely by a game update or a check of the game's files; they'll be put back
}
config-changed = { $count ->
    [0] No settings changed
    [one] 1 setting changed
   *[other] { $count } settings changed
}
config-no-setting = there's no setting `{ $id }`
config-none = { $game } has no config files, so the settings the profile changes in them aren't applied
config-not-config = { $path } isn't a config file for { $game } any more, so the settings the profile changes in it aren't applied
config-not-there = { $path } isn't there yet, so the settings the profile changes in it aren't applied; start the game once so it's made, then deploy again
# $format is the id of the file's format, like "ini"
config-cant-start = it isn't there yet and `{ $format }` files can't be started empty
# $problem is what's wrong with one of the settings, like field-wrong
config-problem = { $path }: { $problem }, so it isn't changed
config-failed = the settings the profile changes in { $path } aren't applied, since { $error }
# A mod's choices (like an installer's) couldn't be applied
options-failed = `{ $name }`'s files are deployed as they're packed, since { $error }
options-missing-file = `{ $name }` would install { $from } to { $to }, but it hasn't got { $from }
# $action is what an extension's action is called, and $list the title of
# the game's list (like "Load order"), with LOWER() where it's mid-sentence
action-unknown-entries = { $action } named what isn't in { LOWER($list) }: { $names }

## Errors in what was asked for (patchwork.rs). $profile is a profile's
## name, and $has, $ids a list of what there is to pick from.

pack-no-version = { $name } has no version { $version }
pack-no-versions = { $name } has no versions
game-no-folder = { $count ->
    [0] { $game } has no folders besides its own
   *[other] { $game } has no folder called `{ $id }`; it has { $has }
}
game-no-launch = { $game } can't be launched as `{ $id }`; it can be { $ids }
game-needs-name = the game needs a name
game-id-taken = there's already a game with the id `{ $id }`
not-a-mod-spec = `{ $spec }` isn't a path or a `source:id`
unknown-link = `{ $link }` isn't a link patchwork recognizes
mod-already-there = { $profile } already has that mod
# $id is the id the game knows a mod by, like "irons_lib"; $mods the mods
# that need it
needed-not-found = Couldn't find a mod called { $id } for this profile
needed-not-found-title = Couldn't find { $id }
needed-not-found-detail =
    { $count ->
        [0] No mod going by { $id } has a file for what this profile runs on. Search for it to pick one yourself.
        [one] { $mods } needs { $id }, but no mod going by that name has a file for what this profile runs on. Search for it to pick one yourself.
       *[other] { $mods } need { $id }, but no mod going by that name has a file for what this profile runs on. Search for it to pick one yourself.
    }
mod-name-taken = { $profile } already has a mod named `{ $name }`; pick another with --name
replace-no-dependency = no dependency named `{ $name }` is locked; give it as `source:id`
replace-itself = `{ $name }` can't replace itself
replace-in-profile = `{ $name }` is in { $profile } itself; remove it first to replace it
# $key is what's replaced, as `source:id`
replace-already = `{ $name }` already replaces `{ $key }`
no-versions-to-pick = `{ $name }` comes from { $source }, which doesn't have versions to pick from
not-pinned = `{ $name }` isn't pinned, so it's updated rather than told about updates
game-no-kind = { $count ->
    [0] { $game } has no kinds of mod to pick from
   *[other] { $game } has no kind of mod `{ $kind }`; it has { $has }
}
order-unknown = `{ $name }` is listed twice or isn't in { $profile }
order-leaves-out = the new order for { $profile } leaves out `{ $name }`
source-no-sort = { $source } can't sort by { $sort }; it can sort by { $ids }
source-no-category = { $source } has no category `{ $category }` for { $game }
not-locked = { $profile } isn't locked yet
mod-not-locked = `{ $key }` isn't locked in { $profile }
download-is-folder = { $url } can't be downloaded as a directory
cant-export-as = { $game } profiles can't be exported as { $format }
cant-import-from = { $game } profiles can't be imported from { $format }
# a modpack that has to be downloaded from its $page in a browser
# $file is the name of the file it should be, $path the one the user picked
provided-wrong-file = { $path } isn't the file { $name } is waiting on, { $file }
pack-by-hand = { $name } has to be downloaded from { $page } by hand, then imported from the file
pack-cant-download = { $name } { $version } can't be downloaded from { $from }
pack-web-page = { $url } sent a web page instead of { $name }
import-unknown-format = couldn't tell what kind of profile that is
# $theirs is the game the profile's for, and $game the one it was imported into
import-other-game = that's a { $theirs } profile, not { $game }
import-unknown-game = couldn't tell which game this profile is for; pass --game
import-lock-schema = the imported lockfile uses schema { $found }, but this build only supports up to { $supported }; update patchwork
import-lock-other-game = the imported lockfile is for { $theirs }, not { $game }
import-name-taken = { $profile } already exists; pass --name to import it under another name, or --replace to overwrite it
import-already-here = that profile is already here as { $profile }; pass --replace to update it, or --name to import a separate copy
# The blockers for those, in the window; $profile is the profile's name
import-name-taken-title = There's already a profile called { $profile }
import-name-taken-detail = Updating it replaces its mods and settings with the imported ones. Or import this as a new profile beside it.
import-already-here-title = This profile is already here as { $profile }
import-already-here-detail = Updating it brings it in line with the imported one, replacing its mods and settings. Or import this as a separate copy.
import-replace-other-game = { $profile } is a { $theirs } profile, not { $game }
import-file-not-locked = the file that came with `{ $name }` isn't the one it was locked to
import-files-not-added = the files that came with `{ $name }` aren't the ones it was added with
not-a-folder = { $path } isn't a directory

## Starting files (starting.rs)

# what they're called where a mod's name would go
starting-files-name = starting files

starting-files-not-here = the profile's starting files aren't on this computer yet; they come from another computer it's synced with
starting-files-no-instance = starting files are only copied into a profile's own instance, and this profile doesn't use one here
starting-files-not-copied = couldn't copy the profile's starting files into its instance: { $error }

## Shared sets and folders (sets.rs, config.rs)

set-not-found = { $game } has no set named `{ $name }`
set-still-included = { $set } is still included by { $profiles }; unlink it from { $count ->
    [one] it
   *[other] them
} first
set-already = { $name } is already a set
folder-own = that's this profile's own folder
profile-other-game = { $profile } is a profile for { $theirs }, not { $game }
folder-not-found-id = { $profile } has no folder of its own with id { $id }
set-other-game = { $set } is a set for { $theirs }, not { $game }
set-already-included = { $profile } already includes { $set }
no-own-mod = { $profile } has no mod of its own named `{ $name }`
set-not-included = { $profile } doesn't include the set { $id }
set-needs-name = a set needs a name
set-name-taken = { $game } already has a set named `{ $name }`
set-no-id = there's no set with id { $id }
config-not-a-config = { $path } isn't a config file for { $game }
config-missing = { $path } isn't there; if the game makes it, start the game once first
config-beside-off = { $path } is for something none of the profile's enabled mods deploy
config-cant-start-path = { $path } isn't there yet and `{ $format }` files can't be started empty
config-not-synced = { $profile } isn't synced, so it has no personal settings; its own are only on this computer already
config-sync-not-synced = { $profile } isn't synced, so there's nobody to keep its settings in sync with
config-sync-followed = you follow { $profile }, so only whoever shares it can change which of its settings are synced
config-synced-followed = you follow { $profile }, so its synced settings are whatever whoever shares it picks; only your own settings can change here
config-default-not-synced = { $profile } isn't synced, so what's changed in it is its defaults already
config-default-followed = you follow { $profile }, so only whoever shares it can change its defaults
config-no-such-group = { $path } has no group `{ $group }`
config-no-such-setting = { $path } has no setting `{ $setting }` in `{ $group }`
synced-in-game-message = { $count ->
    [one] a synced setting of { $profile } was changed in game; say whether everyone has it, or it's put back
   *[other] { $count } synced settings of { $profile } were changed in game; say whether everyone has them, or they're put back
}
synced-in-game-title = { $count ->
    [one] A synced setting changed in game
   *[other] { $count } synced settings changed in game
}
# $names are settings' names, like "Max saves, Auto-load and 2 more"
synced-in-game-detail = { $count ->
    [one] You changed { $names } in game, but it's synced, so everyone has the profile's value. Change it for everyone, or put the profile's back here?
   *[other] You changed { $names } in game, but they're synced, so everyone has the profile's values. Change them for everyone, or put the profile's back here?
}
config-synced-in-game = { $count ->
    [one] a setting changed in game in { $path } is synced, so it'll go back to the profile's value when it's next deployed
   *[other] { $count } settings changed in game in { $path } are synced, so they'll go back to the profile's values when it's next deployed
}

## Moving patchwork's folders (relocate.rs). $what is which: patchwork's
## data folder (data), or the folder of mods' files (store).

move-not-absolute = { $path } isn't a full path; pick a folder
move-same = { $what ->
    [data] that's where patchwork's data already is
   *[store] that's where the mods' files already are
}
move-into-itself = { $what ->
    [data] the data folder can't move into itself, or into a folder it's in
   *[store] the mods' files can't move into themselves, or into a folder they're in
}
move-into-settings = { $what ->
    [data] the data folder can't go in patchwork's settings folder
   *[store] the mods' files can't go in patchwork's settings folder
}
move-data-around-store = the data folder can't go in or around the folder mods' files were moved to
move-store-in-data = the mods' files can only go in the data folder where they usually are, { $path }
move-conflicts = { $path } already has { $names }, which { $what ->
    [data] patchwork's data folder has
   *[store] the folder of mods' files has
} too. Pick an empty folder, or move those out of the way first
path-loops = { $path } loops back on itself

## Downloading from a link to a file host (links.rs). $host is the site's
## name.

link-no-files = couldn't find any files in { $link }; it may be empty or private, or { $host } may have changed its pages
link-no-download = couldn't find the download on { $page }; { $host } may have changed its pages
link-bad-next = { $host } links to `{ $link }`: { $error }
link-web-page = { $host } sent a web page instead of the file at { $link }; it may need a sign-in, or be out of downloads for now
link-no-name = couldn't tell what file { $link } is
not-a-link = `{ $url }` isn't a link: { $error }

## A profile's folders (folders.rs) and names (profile.rs)

folder-is-set = { $name } is a shared set; unlink it instead
folder-personal-optional = { $profile }'s personal mods are only on your computers, so they can't be optional
folder-shared-optional = { $name } is in other profiles too, where its mods are on or off for each profile, so it can't be optional; stop sharing it first
folder-followed-optional = you follow { $profile }, so only whoever shares it can change which folders are optional
folder-unsynced-optional = { $profile } isn't synced, so there's no one else to pick for themselves; turn { $name }'s mods on or off instead
# $name is what the folder of personal mods is called
folder-personal-share = { $profile }'s personal mods are always in { $name }; move them out to share them
folder-needs-name = a folder needs a name
folder-name-taken = { $profile } already has a folder named `{ $name }`
profile-needs-name = a profile needs a name
profile-name-slash = `{ $name }` can't be a profile name, because it has a `/`
profile-name-control = a profile name can't have control characters
profile-name-long = a profile name can't be longer than { $max } characters
no-such-mod = { $profile } has no mod named `{ $name }`
no-such-dependency = { $profile } has no dependency `{ $name }`
no-such-folder = { $profile } has no folder named `{ $name }`

## Accounts to sign in to (accounts.rs). $ext is the extension that has
## them.

account-not-found = { $ext } has no account `{ $id }`
account-unknown-kind = unknown kind of account `{ $id }`
account-no-ext = `{ $ext }` isn't an extension with accounts
# $secret is what was kept, like "token"
account-keychain = couldn't read the { $secret } of account { $account } from the keychain: { $error }; sign in again
# $what is which of the account's names, like "id"
account-bad-name = signing in gave { $what } `{ $name }`, which can't be saved
account-none = { $ext } has no account; sign in first

## Setting a game up to run from an instance of its own (provision.rs)

setup-step-stopped = a setup step stopped: { $error }
# $step is a setup step's name, and $output the end of what it printed
setup-failed = setting up failed at "{ $step }" ({ $status }):
    { $output }
setup-didnt-make = "{ $step }" didn't make { $path }
setup-wrong-output = "{ $step }" made { $path } with sha1 { $found } rather than { $expected }, so it's been removed; try again
setup-no-java = setting up needs Java, and patchwork couldn't find it; install it
setup-no-java-version = setting up needs Java { $version }, and patchwork couldn't find it; install it
jar-no-main = { $path } doesn't say what to run
# $axis is the id of something a profile picks, like "loader"
game-no-env = { $game } has no env `{ $axis }`
cant-provision = patchwork can't set { $game } up itself; whatever installed it does
provision-no-instance = { $profile } is deployed to the game's folder, which is set up by whatever installed it; run `patchwork --profile { $profile } instance on` to give it a folder of its own
cant-start-instance = patchwork can't start { $game } in an instance of its own; start it from the launcher the instance is for, or run `patchwork --profile { $profile } instance off` to deploy it to the game's folder
provision-pick-version = pick which version of { $game } { $profile } is for first, in its settings or with `patchwork --profile { $profile } env version <version>`
provision-pick-version-title = Pick a version of { $game }
provision-pick-version-detail = { $profile } doesn't say which version of { $game } it's for, so it can't be set up yet. Pick one in its settings.
not-provisioned = { $game } isn't set up for what { $profile } picks; run `patchwork --profile { $profile } provision` first
runtime-file-size = { $url } was { $size } bytes rather than { $expected }, so it's been left out in case it's corrupt; try again
runtime-file-hash = { $url } was not the file expected (sha1 { $found }), so it's been left out in case it's corrupt; try again

## A mod's details changed by hand (edits.rs). $id is the field's id.

edit-takes-list = `{ $id }` takes a list
edit-takes-text = `{ $id }` takes text
edit-bad-value = `{ $id }`: { $error }
edit-one-line = `{ $id }` takes one line
edit-no-field = mods have no field `{ $id }` to change

## Starting a game (launch.rs). A runner is what starts it, like Steam or
## Proton.

no-runner = no runner named `{ $id }`
nothing-can-run = nothing can run { $game }
cant-launch = can't launch { $name }: { $why }
# The program the user picked for the game to run ($path) has gone.
launch-exe-missing = the program picked for it, { $path }, isn't there any more
not-a-file = { $path } isn't a file
steam-not-found = can't find where Steam is installed
game-didnt-start = the game didn't start ({ $status }); everything it printed is in { $log }
# $output is the end of what it printed, on lines of its own
game-didnt-start-output = the game didn't start ({ $status }):
    { $output }; everything it printed is in { $log }

## Syncing profiles (sync.rs)

sync-not-arrived = the synced profile hasn't arrived yet
sync-newer-format = the synced profile was written by a newer patchwork (sync format { $found }, this build reads up to { $supported }); update patchwork
sync-bad-entry = synced entry `{ $key }` can't be read: { $error }

## Profiles (profiles.rs, personal.rs, instances.rs, capture.rs)

profile-exists = profile { $profile } already exists
profile-not-found = no profile named { $name }
profile-no-id = no profile with id { $id }
set-gone = the set { $id } that { $profile } includes is gone
personal-followed = you follow { $profile }, so the mods you add to it are only on your computers already, and only whoever shares it can change the rest
personal-not-synced = { $profile } isn't synced, so its mods are only on this computer already
personal-in-set = `{ $name }` is in { $set }, which other profiles include; take it out of the set first
personal-other-game = the personal mods for { $profile } that came from another computer are for { $theirs }, not { $game }
no-instances = { $game } profiles can't have instances of their own
instance-runner = patchwork starts { $game } itself in a profile's own instance, so it can't be run with `{ $runner }`
instance-launch-option = { $game } can't be launched as `{ $id }` in an instance of its own
instance-no-runner-settings = { $profile } isn't started in an instance of its own by patchwork, so it has no runner settings of its own; change the game's instead
capture-name-taken = { $profile } already has a mod named `{ $name }` that wasn't captured; pick another name
capture-unknown = patchwork doesn't know where tools write files for { $game }
capture-not-deployed = { $profile } isn't deployed; deploy it, run the tool, then capture what it made
capture-no-baseline = patchwork doesn't know yet what was in the game's folder before; deploy { $profile } again, then run the tool

## Extensions' actions and lists (actions.rs)

action-not-found = there's no action `{ $id }`
action-not-on = { $game } doesn't have the `{ $id }` action
list-not-on = { $game } doesn't have the `{ $id }` list on
fetch-no-copy = { $url } said nothing had changed, but there's no copy of it

## What a profile picks about its game, like its version or mod loader
## (game.rs). $name is what the game calls it.

env-unknown = { $count ->
    [0] there's nothing to pick about this game, so not `{ $axis }`
   *[other] `{ $axis }` isn't one of { $ids }
}
env-empty = { $name } can't be empty
env-not-a-choice = { $name } can't be `{ $value }`; pick one of { $choices }
game-bad-id = `{ $id }` isn't a valid game id; use lowercase letters, digits and `-`

## Settings of patchwork's own, its sources' and extensions' (settings.rs).
## $label is what the setting's called; $should is what it should be,
## field-toggle, field-choice, setting-number or setting-text.

setting-text = some text
setting-number = a whole number
setting-wrong = `{ $value }` won't do for “{ $label }”; it should be { $should }
# $owner is what has the settings, like a source
setting-not-found = { $count ->
    [0] { $owner } doesn't have any settings
   *[other] { $owner } has no setting `{ $key }`; it has { $has }
}

## A mod's choices (options.rs) and the game's lists, like a load order
## (lists.rs, list.rs)

options-none-of = `{ $name }` hasn't any `{ $id }` choices for { $game }
options-none = `{ $name }` hasn't any choices to make for { $game }
options-several = `{ $name }` has more than one set of choices; say which of { $ids }
# $group is the title of a group of settings
options-no-setting = `{ $group }` has no setting `{ $id }`
list-twice = `{ $name }` is in the list twice
list-not-found = there's no list `{ $id }`
list-not-used = { $game } doesn't use the `{ $id }` list
# $list is the list's title, like "Load order"
list-no-entry = there's nothing named `{ $name }` in { LOWER($list) }
list-always-on = { $name } can't be turned off

## Folders shared between profiles (changed_folders.rs)

folder-not-changed = { $name } in { $profile } isn't a folder someone else changed while other profiles had it too
folder-set-gone = the set { $name } came from isn't here any more, so it's only this profile's now

## Downloading (downloads.rs) and deploying (deploy.rs, roots.rs)

download-web-page = { $url } sent a web page instead of a file; it may need a sign-in, or link to a page about the file rather than the file itself
download-bad-resume = { $url } sent part of the file that doesn't follow on from what was downloaded
download-cut-short = the download from { $url } stopped before the end of the file
deploy-backup-exists = a backup of { $file } already exists at { $path }; move it somewhere safe and try again
# $root is the id of one of the game's folders
deploy-no-root = { $path } is in a folder called `{ $root }`, which this game doesn't have

## Patchwork's folders (paths.rs). $what is which: its data folder (data),
## or the folder of mods' files (store). $file is where it says they were
## moved to.

folder-missing = { $what ->
    [data] patchwork's data folder
   *[store] the folder of mods' files
} { $path } isn't there. If it's on a drive that isn't connected, connect it; to start again without it, remove { $file }

## History, undo and syncing (history.rs, checkpoint.rs, sync.rs)

revert-not-deployed = { $profile } hasn't been deployed, so there's nothing to revert to
history-not-found = { $profile } has no deploy { $number } in its history; `patchwork history` lists them
# $what is what changed: a profile ($name), a shared folder (set, $name),
# a shared folder whose name isn't known (shared), or neither known
# (unknown). $redo is whether it's being redone or undone.
checkpoint-changed = { $what ->
    [profile] { $name }
    [set] the folder { $name }
    [shared] a shared folder
   *[unknown] the profile
} has changed since, so that can't be { $redo ->
    [redo] redone
   *[undo] undone
}
sync-wrong-file = the file received for `{ $name }` isn't the one that was locked (expected { $expected }, got { $got })
sync-set-id = the set { $id } that came from another computer says it's { $says }

## Extensions (extensions.rs)

ext-missing = this build of patchwork doesn't include the `{ $id }` extension
ext-not-on = the `{ $id }` extension isn't on for { $game }; its definition needs an `[ext.{ $id }]` table

## What goes after "source `id`: " or "extension `id`: " (see error-source
## and error-extension)

source-no-downloads = has no downloads of its own
source-no-versions = can't list versions
source-no-search = can't be searched
ext-old-state = can't read state saved at version { $version }
ext-bad-mod-state = its saved state for the mod can't be read: { $error }
provision-failed = couldn't work out how to set { $game } up: { $error }
# $allowed is a list of the patterns of what the folder can have
deploy-not-allowed = { $path } isn't allowed in `{ $root }`, which can only have { $allowed }
deploy-root-unknown = { $path } can't be deployed because { $why }
deploy-root-missing = { $path } goes in { $folder }, which doesn't exist; games usually make their folders the first time they run, so try starting it once

## Unpacking a mod's archive (unpack.rs): what follows its path and ": "

unpack-unknown = isn't a zip, 7z or RAR archive, which are the kinds patchwork can unpack
unpack-bad-entry = bad entry: { $error }
unpack-password = is password-protected, which patchwork can't unpack

## Folders of the game's that mods go in besides its own (roots.rs). $id is
## the folder's id, and $game the game's, for the command that sets it.

# $folder is the system's name for a folder, like "documents"
root-folder-not-found = your {"{"}{ $folder }{"}"} folder couldn't be found; set it with `patchwork game set { $game } root.{ $id } <dir>`
root-no-macos = the game doesn't say where its `{ $id }` folder is on macOS; set it with `patchwork game set { $game } root.{ $id } <dir>`
root-no-prefix = the Wine prefix the game runs in couldn't be found; Steam makes it the first time the game runs, or set it with `patchwork game set { $game } prefix <dir>`
root-not-a-prefix = { $path } doesn't look like a Wine prefix (it has no `drive_c/users`)

## Starting a game through Proton (launch.rs)

# $named is whether there's the game's name, $game; $what is what isn't
# set up yet
steam-once-title = { $named ->
    [no] Start the game from Steam once
   *[yes] Start { $game } from Steam once
}
steam-once-detail = { $named ->
    [no] The game
   *[yes] { $game }
} runs through Proton, and { $what ->
    [overrides] patchwork can't find the Wine prefix its mods have to be loaded in
    [proton] patchwork can't tell which Proton it uses or where its Wine prefix is
    [runtime] the Steam Linux Runtime its Proton runs in isn't installed
   *[prefix] its Wine prefix isn't set up
} until it's been started from Steam at least once. Start it from Steam, close it once it's at its menu, and then try again.

## Why a runner can't start a game (runner.rs). $runner is its name.

run-no-exe = patchwork doesn't know which file starts { $game }; its definition needs `exe` in `[launch.{ $option }]` or `[detect]`
run-not-windows = { $runner } is for running Windows programs on other systems, which { $path } isn't
run-needs-prefix-not-steam = { $game } is a Windows game that isn't from Steam, so it needs a Wine prefix to run in
run-needs-prefix = patchwork doesn't know which Wine prefix { $game } runs in

## A Windows game with no Wine prefix (launch.rs, patchwork.rs). $game is its name.

prefix-needed-title = { $game } needs a Wine prefix
prefix-needed-detail = A Windows game runs on Linux inside a Wine prefix: a folder Wine makes look like a Windows drive, where the game also keeps its settings and saves. patchwork can make one just for { $game }, or use one you already have.
# $program is the Wine program, like `wine`
prefix-no-wine = patchwork couldn't find { $program }, which it needs to make a Wine prefix
# $output is the last lines Wine printed
prefix-failed = Wine couldn't make a prefix in { $path }:
    { $output }
prefix-missing = { $path } doesn't exist
prefix-missing-title = There's no Wine prefix there yet
prefix-missing-detail = { $path } doesn't exist. patchwork can have Wine make a new prefix there for { $game }.
prefix-not-made = Wine finished, but { $path } doesn't look like a Wine prefix (it has no `drive_c/users`)
run-not-steam = { $game } wasn't installed by Steam
run-steam-custom = Steam can only start a game's usual exe, without changing its environment
# $dlls is a list of files
run-no-proton-prefix = can't find { $game }'s Proton prefix, where Wine has to be told how to load { $dlls }; start it from Steam once so Proton sets it up, then try again
# The user's Wine DLL overrides, written like dxgi=n,b;mscoree=
dll-overrides-no-mode = “{ $entry }” doesn't say how to load it: write it like { $entry }=n,b, or { $entry }= to turn it off
dll-overrides-bad-mode = “{ $mode }” isn't a load order Wine knows: use n, b, n,b or b,n, or nothing to turn the DLL off
dll-overrides-bad-name = “{ $name }” isn't a DLL name
run-windows-exe = { $path } is a Windows program, so it can't run by itself here
run-proton-not-steam = patchwork only knows which Proton runs games from Steam, which { $game } isn't
run-not-proton-prefix = { $game } uses a Wine prefix Proton didn't make
run-no-proton = can't find which Proton runs { $game }; start it from Steam once so Proton sets it up, then try again
run-proton-missing = there's no Proton in { $path }, which { $game }'s settings say to use
run-no-steam-client = can't find the Steam install that has { $path }, which Proton needs
# $app is the runtime's id on Steam
run-no-runtime = { $path } needs the Steam Linux Runtime (Steam app { $app }) to run in, and it isn't installed; start { $game } from Steam once so it installs it
run-wine-proton-prefix = { $path } is a prefix Proton made, which Wine shouldn't run things in
run-program-missing = patchwork couldn't find { $program }, which { $game }'s settings say to run it with
run-needs-program = { $runner } has to be told which program to run, in { $game }'s settings
run-needs-steam = { $runner } needs a game from Steam, which { $game } isn't
run-not-for-system = { $runner } isn't for this system
run-not-for-exe = { $runner } doesn't run { $path }
run-command-missing = { $runner } needs { $program }, and patchwork couldn't find it

## Going back to an earlier deploy when shared sets it had changed since
## (history.rs). $deploy is the deploy's number, or 0 for the last one;
## $copied says what copying them in does: puts their mods in the
## Personal folder (personal), makes folders of the profile's own (own),
## or some of each (mixed).

sets-changed = the shared { $count ->
    [one] set
   *[other] sets
} { $names } that { $profile } included at { $deploy ->
    [0] the last deploy
   *[other] deploy #{ $deploy }
} changed since
sets-changed-title = Shared { $count ->
    [one] set
   *[other] sets
} changed since { $deploy ->
    [0] the last deploy
   *[other] deploy #{ $deploy }
}
sets-changed-detail = { $count ->
    [one] { $names } changed since { $deploy ->
        [0] the last deploy
       *[other] deploy #{ $deploy }
    }. Putting it back as it was changes it for every profile that includes it. Copying it in as it was { $copied ->
        [personal] puts its mods in your Personal folder
       *[other] makes an ordinary folder of { $profile }'s own
    } instead, and keeping it as it is goes back for everything else.
   *[other] { $names } changed since { $deploy ->
        [0] the last deploy
       *[other] deploy #{ $deploy }
    }. Putting them back as they were changes them for every profile that includes them. Copying them in as they were { $copied ->
        [personal] puts their mods in your Personal folder
        [mixed] makes ordinary folders of { $profile }'s own (or, for those included just for you, puts their mods in your Personal folder)
       *[own] makes ordinary folders of { $profile }'s own
    } instead, and keeping them as they are goes back for everything else.
}

## Accounts and settings

# $kind is what kind of account, like "Microsoft account"
sign-in-with = Sign in with a { $kind } first
setting-keychain = couldn't read { $owner }'s { $label }: { $error }

## Ways of running games (launch/runner.rs, launch/java.rs) and their
## settings. Steam, Proton, Wine and Java go by their own names.

runner-native = Run directly
proton-folder = Proton
proton-folder-help = The Proton folder to use, instead of the one Steam last ran the game with.
# What umu runs with when no Proton is picked: the one the PROTONPATH environment variable names.
proton-from-env = { $name }, from PROTONPATH
wine-program = Wine version
wine-program-help = Which Wine runs the game: left empty, the system's own `wine`; or a command name or path, for another build. This isn't the game's program, which is Executable, above.
java-program = Java
java-program-help = The Java to run the game with, or its folder. Automatic is the one patchwork downloaded for the game, or else an installed Java of the version the game needs.
java-memory = Memory
java-memory-help = The most memory the game can use, as Java takes it: 4G, or 4096M.
java-args = Java arguments
java-args-help = More arguments for Java, separated by spaces, such as -XX:+UseZGC.

## Fields of a mod or game the user can change

mod-field-name = Name
mod-field-name-help = The display name of the mod
mod-field-picture = Picture
mod-field-description = Description
mod-field-author = Author
mod-field-page = Page
mod-field-page-help = Where the mod links to
mod-field-tags = Tags
mod-field-notes = Notes
mod-field-notes-help = Anything to remember about the mod. Only shown here.
game-field-name = Name
game-field-picture = Picture
game-field-color = Accent Color

## A mod with no version that suits the profile

# $message says why there's none, $by is the mod that needs it
no-fit-needed-by = { $message } (needed by { $by })
# A mod pinned to a version that doesn't suit what a profile would switch
# to: $game is the game's name and $supports the versions it's for
# ("1.20–1.20.4"); $installed the version the profile would run.
migration-pinned-game = `{ $name }` { $version } is for { $game } { $supports }, not { $installed }
# $axis is what the game calls something the profile picks, like "mod
# loader", and $supports a list of what the mod works with ("Fabric or
# Quilt").
migration-pinned-env = `{ $name }` { $version } is for { $axis } { $supports }, not { $value }
no-fit-title-mod = { $name } has no version for this profile
no-fit-title-dependency = A mod's dependency has no version for this profile
no-fit-title-many = { $count } mods have no version for this profile
# $count is how many mods have no version
no-fit-advice-env =
    { $count ->
        [one] Pick another game version or loader in the profile's settings, or remove it.
       *[other] Pick another game version or loader in the profile's settings, or remove them.
    }
# $count is how many of the profile's mods need them, $name the one when
# it's exactly 1 (so keep [1], not [one])
no-fit-advice-env-needing =
    { $count ->
        [1] Pick another game version or loader in the profile's settings, or remove { $name }.
       *[other] Pick another game version or loader in the profile's settings, or remove the mods that need them.
    }
no-fit-advice =
    { $count ->
        [one] Remove it, or wait for versions that fit.
       *[other] Remove them, or wait for versions that fit.
    }
no-fit-advice-needing =
    { $count ->
        [1] Remove { $name }, or wait for versions that fit.
       *[other] Remove the mods that need them, or wait for versions that fit.
    }
no-fit-advice-go-without =
    { $count ->
        [one] If the mod's page lists it by mistake (as happens when an author copies one loader's list to another), go without it.
       *[other] If the mods' pages list them by mistake (as happens when an author copies one loader's list to another), go without them.
    }

## Smaller pieces

# A step of setting a game up, like "Forge installer (2 of 3)"
setup-step-of = { $step } ({ $number } of { $count })
launch-no-instance = patchwork can't start it in an instance of its own
java-only-set-up = Java only starts games that patchwork set up itself
java-downloaded-version = Java { $version }, downloaded by patchwork
java-downloaded = the Java patchwork downloaded
java-downloaded-missing = the Java patchwork downloaded, which is missing; set the game up again
java-downloaded-gone = the Java patchwork downloaded for { $game } isn't at { $path } any more; set the game up again
java-system = the system's Java
# $wanted is the Java version the game needs, or 0 if any will do
java-none-found = { $wanted ->
    [0] none found
   *[other] none found; needs Java { $wanted }
}
java-not-found = { $wanted ->
    [0] { $game } needs Java, and patchwork couldn't find any; install it, or set the Java runner's `program` to it
   *[other] { $game } needs Java { $wanted }, and patchwork couldn't find any; install it, or set the Java runner's `program` to it
}
# $found is a list of java-found-at
java-only-found = { $wanted ->
    [0] { $game } needs Java, and patchwork only found { $found }; install it, or set the Java runner's `program` to it
   *[other] { $game } needs Java { $wanted }, and patchwork only found { $found }; install it, or set the Java runner's `program` to it
}
java-found-at = { $java } at { $path }
# An installed Java; $arch is a processor it's for, which isn't this one
java-installed = Java { $version }
java-installed-vendor = Java { $version } ({ $vendor })
java-installed-wrong-arch = Java { $version } ({ $arch }, won't run here)
java-installed-vendor-wrong-arch = Java { $version } ({ $vendor }, { $arch }, won't run here)
deploy-left-changed = { $file } was changed after it was deployed, so it was left in place
deploy-left-changed-backup = { $file } was changed after it was deployed, so it was left in place (the original is at { $backup })
download-record-failed = couldn't record the download: { $error }
# Where a game was found installed
origin-steam-library = Steam library { $path }
# What's known of a game's install, like "1.6.1170 (Steam build 13190634, experimental branch)"
env-steam-build = Steam build { $build }
env-steam-branch = { $branch } branch
env-steam-build-branch = Steam build { $build }, { $branch } branch
env-version-steam = { $version } ({ $steam })
env-unknown-version = unknown version

## Whether a game is running (see running.rs)

game-running = { $game } is running.
strays = { $count ->
    [one] { $game } also loads { $names }, which isn't in this profile.
   *[other] { $game } also loads { $names }, which aren't in this profile.
}
strays-title = { $count ->
    [one] A mod that isn't in this profile
   *[other] Mods that aren't in this profile
}
strays-detail = { $count ->
    [one] { $names } is in { $folders }, but patchwork didn't put it there: it was most likely copied in by hand or left by another mod manager. { $game } loads everything in that folder, so it would load it along with this profile's mods. Move it aside to keep it in patchwork's backups, where you can get it back from, or keep it where it is.
   *[other] { $names } are in { $folders }, but patchwork didn't put them there: they were most likely copied in by hand or left by another mod manager. { $game } loads everything in those folders, so it would load them along with this profile's mods. Move them aside to keep them in patchwork's backups, where you can get them back from, or keep them where they are.
}
strays-not-set-up = The game isn't set up here, so there's nothing to move.
game-running-title = { $game } is running
game-running-detail = Patchwork can't change { $game }'s files while it's running. Close it and try again, or stop it from here: anything it hasn't saved will be lost.
game-already-running = { $game } is already running.
game-already-running-detail = { $game } is already running, so patchwork won't start it again. Switch to it, or stop it from here to start it afresh: anything it hasn't saved will be lost.
game-status-unknown = Patchwork can't tell which programs are running on this computer.

## Settings sent from one person to another (sent.rs, config/send.rs)

sent-bad-code = that isn't a settings code, or not all of it was copied
# $found and $supported are format numbers
sent-newer = these settings were sent from a newer version of patchwork (format { $found }, and this version reads up to { $supported }); update patchwork to take them
sent-newer-detail = These settings were sent from a newer version of Patchwork than this one. Update Patchwork to take them.
sent-not-received = no settings sent were received as { $id }
sent-take-followed = you follow { $profile }, so only whoever shares it can sync settings for everyone
sent-other-game = these settings are for { $game }, not { $profile }'s game

## Installed extensions

extension-not-listed = no extension `{ $id }` is listed in the registry
extension-not-installed = no extension `{ $id }` is installed
extension-bad-id = `{ $id }` can't be an extension's id: use only lowercase letters, digits, `-` and `_`
extension-web-page = { $url } is a web page, not an extension's file
extension-hash-mismatch = what { $url } gave isn't the file the registry lists (expected { $expected }, got { $got })
