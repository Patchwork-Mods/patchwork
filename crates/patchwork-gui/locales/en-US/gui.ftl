# The window's messages in American English, which every other language
# falls back to. See crates/patchwork-gui/ui/i18n.js: scripts ask for them
# with t("id", { name: value }), and index.html with data-l10n-id="id"
# (the message's value replaces the element's text, and its attributes,
# like .title or .placeholder, set the element's).
#
# Write them as the rest of patchwork's text is written: whole sentences,
# with plurals and the like as Fluent selectors rather than put together
# in the code. Ids start with where they're shown.
#
# A message for index.html can have a few elements in it, like <b>, <i>,
# <code> and <small>, and the element's own children that are marked
# data-l10n-name="name", as <button data-l10n-name="name">its text</button>
# (see fill() in i18n.js). Keep those, but move them to wherever the
# sentence needs them.

## Shared

# Buttons and fields used in many places.
cancel = Cancel
close = Close
copy = Copy
save = Save
# Picks a folder.
browse = Browse…
field-name = Name
option-default = Default
path-placeholder =
    .placeholder = /path/to/game
learn-more = Learn more
open = Open
copied = Copied to the clipboard
copied-path = Copied the path
# How much of something's been downloaded or moved, like "1.5 MB of 20 MB".
size-of = { $done } of { $total }
page-back =
    .title = Back (Esc)
page-back-label = Back
back-to-games =
    .title = All games
back-to-games-label = All games
# The gears under the game's picture in the sidebar, on the game picker and on the overview, which open Settings
# where you are: on the open profile, the game or Patchwork's own.
game-settings-button =
    .title = Settings (Ctrl+,)
    .aria-label = Settings

## Games: the first screen, every game

games-intro = Pick a game to manage its profiles and mods.
games-install-cli = Install command-line tool
    .title = Put the patchwork command on your PATH, to use Patchwork from a terminal
games-find =
    .aria-label = Find games
    .title = Look for games in Steam, GOG and Epic, and check the ones set up are still there
games-settings =
    .title = Settings (Ctrl+,)
    .aria-label = Settings
games-self-update-button =
    .title = A newer version of Patchwork is out
games-self-update = Update available
games-sort =
    .title = Sort games
    .aria-label = Sort games
games-sort-name = Name
games-sort-mods = Most mods
games-sort-profiles = Most profiles
games-sort-updates = Most updates
games-search =
    .placeholder = Search games
    .aria-label = Search games
games-favorites = Favorites
games-installed = Installed
# A section's count while searching: the games matching, of all it has.
games-count-of = { $count } of { $total }
games-section-show = Show these games
games-section-hide = Hide these games
games-add-button =
    .title = Set up a game patchwork doesn't know yet
    .aria-label = Add a game
games-not-installed = Not installed
games-no-match = No games match “{ $query }”.
games-add = Add a game
games-add-note = Set up one patchwork doesn't know yet
games-missing = Folder missing
games-missing-title = Not found at { $path }
# On a game whose support is a work in progress (its definition says `wip`),
# and its tooltip, with what's missing or untested when the definition says.
games-wip = WIP
games-wip-title = Support for this game is a work in progress: some of it may not be tested or may not work yet.
games-wip-note = Support for this game is a work in progress: { $note }
# Under a game's name, when sorted by mods: its mods, and for each profile.
games-mods =
    { $count ->
        [one] { $count } mod
       *[other] { $count } mods
    }
games-profile-mods =
    { $count ->
        [one] { $profile }: { $count } mod
       *[other] { $profile }: { $count } mods
    }
games-profiles =
    { $count ->
        [one] { $count } profile
       *[other] { $count } profiles
    }
games-updates =
    { $count ->
        [one] { $count } update
       *[other] { $count } updates
    }
games-newer-versions =
    { $count ->
        [one] { $count } mod has a newer version
       *[other] { $count } mods have a newer version
    }
# Something said about one of a game's profiles, when it has more than one.
games-for-profile = { $profile }: { $text }
games-game-profile = { $game }: { $profile }
games-favorite-title = Favorite: show it above the rest
games-unfavorite-title = Unfavorite
games-favorite-label = Favorite { $game }
games-unfavorite-label = Unfavorite { $game }
games-edit-title = Change its name, picture or color
games-edit-label = Change how { $game } looks
games-detecting = Looking for games…
# Up to three games' names, and how many more there are.
games-names-and-more = { $names } and { $count } more
games-detected-added =
    { $count ->
        [one] Found a game: { $names }.
       *[other] Found { $count } games: { $names }.
    }
games-detected-moved = Found { $names } in a new folder.
games-detected-ambiguous =
    { $count ->
        [one] { $names } is in more than one place; open it to pick.
       *[other] { $names } are in more than one place; open them to pick.
    }
games-detected-missing =
    { $count ->
        [one] Couldn't find a game where it was set up.
       *[other] Couldn't find { $count } games where they were set up.
    }
games-detected-failed = Couldn't set up { $names }.
games-detected-none = No new games found
# A game's right-click menu.
games-menu-open = Open
games-menu-open-profile = Open profile
games-menu-keep = Keep up to date
games-menu-keep-profile = Keep { $profile } up to date
games-menu-check-now = Check now
games-menu-check-now-title = Deploy it now if it's fallen behind
games-menu-update-all = Update all profiles
games-menu-update-all-title = Move every mod that follows the latest version to its newest one, in each profile
games-menu-favorite = Favorite
games-menu-unfavorite = Unfavorite
games-menu-settings = Game settings…
games-menu-appearance = Edit appearance…
games-menu-open-install = Open install folder
games-menu-copy-install = Copy install folder path
games-update-all-checking = Checking { $profile } for updates…
games-update-all-updating = Updating { $profile }…
games-update-all-done =
    { $mods ->
        [one] Updated 1 mod
       *[other] Updated { $mods } mods
    } { $profiles ->
        [one] in 1 profile
       *[other] in { $profiles } profiles
    } of { $game }; deploy to apply{ $failed ->
        [0] {""}
        [one] ; couldn't check 1 mod
       *[other] ; couldn't check { $failed } mods
    }{ $waiting ->
        [0] {""}
        [one] ; 1 profile has updates queued until you deploy it, which downloads them from the browser
       *[other] ; { $waiting } profiles have updates queued until you deploy them, which downloads them from the browser
    }
games-update-all-waiting =
    { $waiting ->
        [one] 1 profile of { $game } has updates queued until you deploy it, which downloads them from the browser
       *[other] { $waiting } profiles of { $game } have updates queued until you deploy them, which downloads them from the browser
    }{ $failed ->
        [0] {""}
        [one] ; couldn't check 1 mod
       *[other] ; couldn't check { $failed } mods
    }
games-update-all-none =
    Everything in { $game } is up to date{ $failed ->
        [0] {""}
        [one] ; couldn't check 1 mod
       *[other] ; couldn't check { $failed } mods
    }

## Keeping a profile up to date, on its game's card and in its menus

keep-off = Off
keep-off-title = Deploy it yourself
keep-deploy = Keep deployed
keep-deploy-title = Deploy it again whenever what's deployed falls behind (a sync from another computer, the game updating)
keep-update = Update and keep deployed
keep-update-title = Also move its mods that follow the latest version to their newest, then deploy it
# On a game's card, in place of its updates, with more in its tooltip.
keep-chip-checking = Checking…
keep-chip-kept = Kept up to date
keep-chip-not-checked = Not checked yet
keep-chip-up-to-date = Up to date
keep-chip-not-deployed = Not deployed
keep-chip-not-deployed-title = Deploy it once and it's kept deployed from then on
keep-chip-paused = Paused
keep-chip-paused-title = Paused while { $profile } is deployed
keep-chip-paused-other-title = Paused while another profile is deployed
keep-chip-waiting =
    { $count ->
        [0] Waiting
        [one] 1 update waiting
       *[other] { $count } updates waiting
    }
keep-chip-waiting-title = Deploys once the game's closed
keep-chip-needs-you = Needs attention
keep-chip-failed = Deploy failed
keep-chip-failed-title = Deploy it again to try again
keep-chip-only-while-open = Only while open
keep-chip-only-while-open-title = Right-click the game to turn on background updates
keep-chip-skipped = Couldn't update { $mods }
keep-chip-checked = Checked { $when }
keep-chip-last-change = Last deployed by itself { $when }
keep-turned-off = { $name } isn't kept up to date any more
keep-keeping = Keeping { $name } up to date…
keep-background-on = Background updates are on
keep-busy = Something else is deploying; it'll be checked again shortly
keep-error = Couldn't keep { $name } up to date: { $error }
# What keeping profile $name up to date came to, as core's KeepOutcome::describe says it.
# $problem is what's in the way, or why the deploy failed.
keep-outcome =
    { $outcome ->
        [up-to-date] { $name } is up to date
        [not-deployed] { $name } isn't deployed; deploy it once and it's kept deployed
        [paused] { $name } is paused while { $profile } is deployed
        [paused-other] { $name } is paused while another profile is deployed
        [waiting] { $count ->
            [0] { $name } has changes waiting for the game to close
            [one] { $name } has 1 update waiting for the game to close
           *[other] { $name } has { $count } updates waiting for the game to close
        }
        [deployed] { $count ->
            [0] { $name } was deployed again
            [one] { $name } was deployed with 1 update
           *[other] { $name } was deployed with { $count } updates
        }
        [needs-you] { $name } can't be kept up to date: { $problem }
        [failed] { $name } couldn't be deployed: { $problem }
       *[off] { $name } isn't kept up to date
    }

## A game's profiles, as cards (overview.js)

overview-played = Played { $ago }
overview-not-played = Not played from patchwork yet
overview-problems =
    { $count ->
        [one] 1 problem
       *[other] { $count } problems
    }
overview-problems-title = Open the profile to see what's wrong
# Whether it's ready to play, then how many warnings it has, if any.
overview-ready =
    { $warnings ->
        [0] Ready to play
        [one] Ready to play · 1 warning
       *[other] Ready to play · { $warnings } warnings
    }
overview-ready-title = Deployed as it is now
overview-stale =
    { $warnings ->
        [0] Changed since deployed
        [one] Changed since deployed · 1 warning
       *[other] Changed since deployed · { $warnings } warnings
    }
overview-stale-title = Play deploys it again first
overview-not-deployed =
    { $warnings ->
        [0] Not deployed
        [one] Not deployed · 1 warning
       *[other] Not deployed · { $warnings } warnings
    }
overview-not-deployed-title = Play deploys it first
overview-play-only-title = Play puts its mods in, and takes them back out once the game's closed
overview-open = Open { $profile }
overview-updates =
    { $count ->
        [one] 1 update
       *[other] { $count } updates
    }
overview-updates-title = Mods set to Auto with a newer version out
# How many of a kind of mod the profile has: $single and $plural are the
# kind's names, like Resource pack and Resource packs.
overview-kind-count =
    { $count ->
        [one] 1 { LOWER($single) }
       *[other] { $count } { LOWER($plural) }
    }
overview-no-mods = No mods yet
overview-play-title = Open { $profile } and play it
overview-new = New profile
# The button that picks how the profiles on a game's home page (and in the
# sidebar) are ordered; $sort is one of the overview-sort-* names
overview-sort-button = Sort: { $sort }
overview-sort-button-title = The order the profiles are in. Drag a profile to put them in your own.
overview-sort-name = Name
overview-sort-played = Last played
overview-sort-manual = Your order
overview-sort-manual-title = The order you dragged them into
overview-sorted-manual = Profiles are in your order now. Pick another in Sort.
overview-reordered = Moved { $profile }
overview-new-note = Empty, imported, or shared with you
overview-profiles =
    { $count ->
        [one] 1 profile
       *[other] { $count } profiles
    }
# A kind of mod, for games whose kinds don't say.
kind-mod = Mod

## Sidebar: the game's profiles

sidebar-profiles =
    .aria-label = Profiles
sidebar-new-profile-button =
    .title = Make, import or join a profile
sidebar-new-profile = New profile
sidebar-game-title = All of { $game }'s profiles
sidebar-following = Following someone's profile; mods you add stay on this computer
sidebar-synced = Synced, so far only with your own computers
sidebar-shared = Shared with other people
sidebar-not-synced = Not synced with your other computers
sidebar-no-profiles = No profiles yet.
# While picking a profile by dragging with the middle mouse button or with Alt+↑/↓: which of the game's profiles it is.
profile-pick-place = { $at } of { $of }
sidebar-expand = Keep the sidebar open
sidebar-collapse = Collapse the sidebar: show it in full only while the pointer is over it

## A profile: its header, with Deploy and Play

profile-none = No profile yet
profile-revert =
    .title = Revert changes made since the last deploy
    .aria-label = Revert changes
# The button that updates mods: just an icon, with how many updates there are.
profile-update =
    .title = Update all mods that are set to Auto
    .aria-label = Update all mods that are set to Auto
profile-deploy = Deploy
profile-deploy-not-downloaded =
    { $count ->
        [one] A mod isn't downloaded yet; deploying downloads it first
       *[other] { $count } mods aren't downloaded yet; deploying downloads them first
    }
profile-deploy-more =
    .title = More deploy options
    .aria-label = More deploy options
profile-verify-deploy = Check files and deploy
    .title = Read every deployed file to check nothing changed it, and put back any that changed
profile-capture = Capture tool output…
    .title = Keep what tools like DynDOLOD or Nemesis wrote into the game's folder as a mod
profile-history = History…
profile-undeploy = Undeploy
profile-play = Play
profile-play-more =
    .title = Launch options
    .aria-label = Launch options
profile-play-as =
    .title = Change who you play as
# Beside Play, for a game that's started signed in to an account.
play-as = as { $account }
play-as-title = Change who you play as
play-signed-out = Not signed in
play-signed-out-title = Sign in to play
play-as-heading = Playing as
play-sign-in-another = Sign in with another account…
play-sign-in = Sign in…
play-playing-as = Playing as { $account }
play-cancel = Cancel
play-cancel-title = Stop deploying before the next file; the game won't start (Esc)
# Play's tooltip: the launch option, who it signs in as, and whether the
# profile's deployed first.
play-title =
    { $deploy ->
        [yes] { $account ->
            [none] Play { $option }, deploying the profile first
           *[other] Play { $option } as { $account }, deploying the profile first
        }
       *[no] { $account ->
            [none] Play { $option }
           *[other] Play { $option } as { $account }
        }
    }
# Under play-title, for a game set to have mods only while it's played from Patchwork.
play-title-after-out = The mods come out once you close the game
play-title-after-kept = The mods stay in after you close the game, since Deploy kept them in; Undeploy takes them out
play-none-usable = None of the game's launch options can be used
# Beside a launch option.
play-option-unavailable = unavailable
play-option-default = default
# In Play's menu: undeploys whatever's in the game's folder, then starts
# it with no mods. Play deploys the profile again next time.
play-vanilla = Launch vanilla
play-vanilla-title = Take every mod out of the game and start it without them; Play deploys this profile again next time
play-vanilla-undeploying = Undeploying before starting the game without mods…
play-vanilla-undeploy-stopped = Undeploy stopped partway; the game wasn't started
play-launch-settings = Launch settings…
play-last-log = Last game log…
play-starting = Starting the game…
play-stop = Stop
play-stopping-short = Stopping…
play-stop-title = The game is running. Stop it, losing anything it hasn't saved
play-stopping = Stopping { $game }…
play-stopped = Stopped { $game }
stop-game-title = Stop { $game }?
stop-game-detail = { $game } will be closed straight away, without saving. Anything you haven't saved in it will be lost.
stop-game-confirm = Stop the game
# $names lists the programs, like "game.exe and wineserver"
stop-game-left = { $count ->
    [one] Patchwork couldn't stop { $names }.
   *[other] Patchwork couldn't stop { $count } of the game's programs: { $names }.
}
# In Activity, when starting a profile set its game up again because
# something it leaves to Auto moved on: $axis is its name, like "Mod
# loader version".
play-env-moved = { $profile } now runs { $axis } { $to } (Auto, was { $from })
# The game stopped on its own, with an error: how long it ran, and its exit status.
play-exited-seconds =
    { $seconds ->
        [one] { $game } stopped after 1 second ({ $status })
       *[other] { $game } stopped after { $seconds } seconds ({ $status })
    }
play-exited-minutes =
    { $minutes ->
        [one] { $game } stopped after 1 minute ({ $status })
       *[other] { $game } stopped after { $minutes } minutes ({ $status })
    }
game-log-button = Game log
game-log-button-title = See what the game printed the last time it was started
game-log-none = The game hasn't been started from patchwork yet
game-log-from = From { $path }
game-log-empty = The game didn't print anything.
game-log-copied = Copied the game's log
game-path-question = Where is this game installed?
# Saves the folder typed in as where the game is installed.
game-path-set = Set
game-path-found =
    { $count ->
        [one] Found in { $origin }
       *[other] Found in { $count } places; this one's in { $origin }
    }
# What a new game's first profile is called.
profile-default-name = Default
no-profile-title = No profiles for { $game } yet
# Under the profile's name; more about it may follow, after a ·.
# In the line under a profile's name, for one that has to pick $axis (like
# "Minecraft version") and hasn't.
profile-meta-env-unpicked = { $axis } not picked
profile-meta-enabled =
    { $count ->
        [one] { $enabled } of 1 mod enabled
       *[other] { $enabled } of { $count } mods enabled
    }
# Where the profile stands against what's deployed. $play is yes when Play
# deploys it first.
profile-state-stale = Changed since deployed
profile-state-stale-title =
    Deploy to bring the game up to date{ $play ->
        [yes] ; Play deploys it first
       *[no] {""}
    }
profile-state-checking = Checking what's deployed…
profile-state-checking-title = Patchwork has changed since this profile was deployed, so it's checking whether deploying again would change anything
profile-state-deployed = Deployed
profile-state-deployed-title = What's in the game is this profile as it is now
profile-state-other = { $profile } is deployed
profile-state-another = Another profile is deployed
profile-state-other-title =
    Deploying this one takes the other's mods out first{ $play ->
        [yes] ; Play deploys it first
       *[no] {""}
    }
profile-state-play-only = Mods go in when you press Play
profile-state-play-only-title = This game has mods only while it's played from Patchwork: Play puts this profile's mods in, and takes them back out once the game's closed
profile-state-for-play = Deployed for this play
profile-state-for-play-title = The mods come back out once the game's closed. Deploy keeps them in.
# Deployed with Deploy, for a game that has mods only while it's played from Patchwork.
profile-state-kept = Mods kept in
profile-state-kept-title = Deploy put this profile's mods in for good, so they stay in after the game closes, even after playing from Patchwork, until you undeploy
profile-deploy-play-only-title = Keep mods in the game, even after you close it
profile-state-not-deployed = Not deployed
profile-state-not-deployed-title =
    Nothing of this profile's is in the game yet{ $play ->
        [yes] ; Play deploys it first
       *[no] {""}
    }
profile-steam-branch = { $branch } branch
profile-steam-branch-title = Steam has the { $branch } beta branch of the game installed, so mods made for the default branch may not work
# Beside Undeploy in the Deploy menu: what it would take out.
profile-undeploy-nothing = nothing's deployed
profile-undeploy-other = another profile's mods
profile-undeploy-files =
    { $count ->
        [one] 1 file
       *[other] { $count } files
    }
# On the Deploy button while a deploy or undeploy runs.
job-cancelling = Cancelling…
job-cancel-title = Stop before the next file (Esc)
# A fix for a problem has been applied.
issue-fixed = Done
issue-it-works = It works
issue-it-works-title = Say which versions of the game { $mod } works with

## A profile's mods (the Mods tab)

no-profile-intro = Name a new profile to start adding mods to it, or paste an r2modman code, a list of mod links, or a sync ticket someone shared with you.
no-profile-import-file = Import a file…
mods-search =
    .title = Searches mods or adds a mod from a link
    .placeholder = Search mods or paste a link
    .aria-label = Search this profile's mods, or add one from a link
mods-add = Add mods
mods-sort = Sort
    .title = Rearrange the load order. Mods further down win when two change the same file.
mods-sort-name = Name
mods-sort-a-to-z = A to Z
mods-sort-z-to-a = Z to A
mods-sort-category = Category
mods-sort-category-note = grouped by their tags
mods-sort-source = Source
mods-sort-source-note = grouped by where they're from
mods-sort-updated = Last updated
mods-sort-updated-note = most recently updated on top
mods-sort-libraries = Libraries first
mods-sort-libraries-note = mods that others need on top
mods-sort-dependencies = Most dependencies first
mods-sort-dependencies-note = mods that need the most on top
# Saying how the mods are being sorted, by the keys of the sort picked.
mods-sorting =
    { $sort ->
        [name] Sorting by name, A to Z…
        [name-desc] Sorting by name, Z to A…
        [tags_name] Sorting by category…
        [source_name] Sorting by source…
        [updated-desc_name] Sorting by when they were last updated…
        [dependents-desc_name] Sorting libraries first…
        [dependencies-desc_name] Sorting by most dependencies first…
       *[other] Sorting…
    }
mods-sorted =
    { $sort ->
        [name] Sorted by name, A to Z
        [name-desc] Sorted by name, Z to A
        [tags_name] Sorted by category
        [source_name] Sorted by source
        [updated-desc_name] Sorted by when they were last updated
        [dependents-desc_name] Sorted libraries first
        [dependencies-desc_name] Sorted by most dependencies first
       *[other] Sorted
    }
mods-sorted-already =
    { $sort ->
        [name] Already sorted by name, A to Z
        [name-desc] Already sorted by name, Z to A
        [tags_name] Already sorted by category
        [source_name] Already sorted by source
        [updated-desc_name] Already sorted by when they were last updated
        [dependents-desc_name] Already sorted libraries first
        [dependencies-desc_name] Already sorted by most dependencies first
       *[other] Already sorted
    }
mods-filter-no-tags = No tags yet. They show up once the mods' details have loaded.
mods-filter = Filter
    .title = Only show mods with some tags, or move ones with others, like libraries, out of the way
mods-new-folder = Add folder
    .title = Group mods in a folder, to keep them together and turn them on or off at once; or use a folder from another of the game's profiles
mods-selection-actions = Actions
mods-selection-clear = Clear
mods-selection-count = { $count } selected
    .title = Clear the selection (Esc)
mods-view =
    .aria-label = Layout
mods-view-cards = Cards
mods-view-list = List
mods-order =
    .aria-label = Order
mods-order-arranged = Your order
    .title = The order you've put the mods in. Mods with the same priority load in this order.
mods-order-load = Load order
    .title = The order mods deploy in, with priorities applied: further down wins when two change the same file. Switch back to Your order to rearrange them.
mods-hidden-note = These are only out of the way here; they're still deployed while they're enabled.
mods-dependencies-note = Downloaded because the mods above need them.
link-add = Add
link-from-file = From file…
    .title = Add mods from files on this computer (or drop them on the window)
link-files-head = Select a file:
link-file-add = Add selected file
# The first kind tab, for games that list every mod together.
kind-mods = Mods
# $kind is the tab's name, like Mods or Resource packs.
mods-no-match = No { LOWER($kind) } match “{ $query }”.
mods-none-yet = No { LOWER($kind) } yet.
mods-add-some = Add some
# The Filter button on the Mods and Add mods tabs; $count is how many
# categories are shown only or hidden.
filter-summary =
    { $count ->
        [0] Filter
       *[other] Filter ({ $count })
    }
filter-loading = Loading categories…
filter-categories = Categories
filter-clear = Clear
filter-only = Only
filter-only-title = Only show mods in { $category }, or in other categories shown only
filter-hide = Hide
filter-hide-title = Leave out mods in { $category }
mods-hidden-summary =
    { $off ->
        [0] Hidden ({ $count })
       *[other] Hidden ({ $count }) · { $off } disabled
    }
mods-not-downloaded = Download { $mod }
mods-not-downloaded-title = Not downloaded yet. Deploying downloads it first, or click to download it now
mods-downloading-missing = Downloading…
mods-downloaded-missing = Downloaded
mods-issue-title =
    { $messages }
    Click to see what to do
mods-follow-title = Follow: get a notification when a new version is out
mods-followed-title = You follow it, so you're told when a new version is out. Click to stop.
mods-follow-label = Follow { $mod }
mods-unfollowed = Stopped following { $mod }
# $reason is why no notification would come, like the background service being off.
# $reason is why no notification would come
mods-followed-unheard = { $reason ->
    [daemon] Following { $mod }, but nothing will tell you yet: the background daemon isn't installed (Settings → Background)
    [check] Following { $mod }, but nothing will tell you yet: the background update check is off (Settings → Background)
   *[notifications] Following { $mod }, but nothing will tell you yet: update notifications are off (Settings → Background)
}
mods-followed = Following { $mod }; you'll get a notification when a new version is out
mods-open-page = Open its page: { $url }
mods-author-page = The author's mods: { $url }
# A mod's first few authors, when it has more; the tooltip lists them all.
mods-authors-shortened = { $names }, …
mods-expand-title = More about this mod
mods-expand-label = More about { $mod }
mods-switch-title = Disabled mods are left out when deploying
mods-enable-label = Enable { $mod }
# On a card's switch.
mods-on = On
mods-off = Off
mods-no-versions = No versions
mods-updated-ago = Updated { $ago }
# $shown is the count as it's shown, like 1.2M.
mods-downloads =
    { $count ->
        [one] { $shown } download
       *[other] { $shown } downloads
    }
mods-likes =
    { $count ->
        [one] { $shown } like
       *[other] { $shown } likes
    }
mods-also-lists = It also lists
# What a mod is tied to, on its open row or its card; each name is a link
# that brings that mod or dependency into view.
mods-ties-needs = Needs <span data-l10n-name="mods">{ $mods }</span>
mods-ties-brings-in = Through them, also brings in <span data-l10n-name="mods">{ $mods }</span>
# In place of that list until it's clicked: the count is the link.
mods-ties-brings-in-count = Through them, also brings in <span data-l10n-name="more">{ $count ->
        [one] one more dependency
       *[other] { $count } more dependencies
    }</span>
# The last item of a shortened list of mods ("A, B, C and 4 more"), a
# link that shows the rest.
ties-more = { $count } more
ties-more-title = Show them all
mods-ties-needed-by = Needed by <span data-l10n-name="mods">{ $mods }</span>
mods-ties-stands-in-for = Stands in for <span data-l10n-name="mods">{ $mods }</span>
mods-moved-to-deps = Took { $mod } off the list; it stays installed as a dependency
mods-remove = Remove
# The "…" button on an open mod row and in a card's corner. It opens the
# same menu as right-clicking the mod.
mods-more = More
# For screen readers; the tooltip is just mods-more.
mods-more-label = More for { $mod }
mods-remove-title = Remove { $mod }
mods-edit = Edit
mods-edit-title = Edit: change its name, picture, description, tags or notes
mods-changelog = Changelog
mods-game-versions = Game versions
mods-game-versions-title = Game versions: say which versions of the game it works with
mods-tags-label = Tags: { $tags }
mods-works-with = Works with { $versions }
mods-works-with-set = Set in the profile
mods-works-with-source = Going by its source
# What a mod's ties are: the mods it needs, that need it, or that it stands in for.
mods-ties =
    { $tie ->
        [needs] Needs { $mods }
        [needed-by] Needed by { $mods }
       *[stands-in-for] Stands in for { $mods }
    }
mods-ties-heading =
    { $tie ->
        [needs] Needs ({ $count })
        [needed-by] Needed by ({ $count })
       *[stands-in-for] Stands in for ({ $count })
    }
mods-file-title = Just the “{ $file }” file of { $mod }
mods-copied =
    { $count ->
        [one] Copied { $mod }; paste it into another profile with Ctrl+V
       *[other] Copied { $count } mods; paste them into another profile with Ctrl+V
    }
mods-paste =
    { $count ->
        [one] Paste { $mod }
       *[other] Paste { $count } mods
    }
mods-paste-other-game = The copied mods are for another game
mods-paste-same-profile = They're from this profile; open another to paste them into
# $already of them (just $alreadyMod, if one) were in the profile already.
mods-pasted =
    { $count ->
        [one] Pasted { $mod }
       *[other] Pasted { $count } mods
    } from { $profile }{ $already ->
        [0] {""}
        [one] {" "}(it has { $alreadyMod } already)
       *[other] {" "}(it has { $already } of them already)
    }
mods-paste-nothing =
    { $count ->
        [one] This profile has it already
       *[other] This profile has them already
    }
mods-copied-id = Copied { $id }
mods-removed =
    { $count ->
        [one] Removed { $mod }
       *[other] Removed { $count } mods
    }
# Right-clicking several selected mods.
mods-bulk-selected = { $count } mods selected
mods-bulk-enable = Enable all
mods-bulk-disable = Disable all
mods-bulk-enabled = Turned on { $count } mods
mods-bulk-disabled = Turned off { $count } mods
mods-bulk-update =
    { $count ->
        [one] Update { $mod }
       *[other] Update { $count } mods…
    }
mods-bulk-follow = Follow all
mods-bulk-unfollow = Stop following all
mods-bulk-followed = Following { $count } mods
mods-bulk-unfollowed = Stopped following { $count } mods
mods-bulk-copy-ids = Copy their ids
mods-bulk-copied-ids = Copied { $count } mods' ids
mods-bulk-select-all = Select all
mods-bulk-clear = Clear selection
mods-bulk-remove = Remove { $count } mods…
# Right-clicking a mod.
mods-menu-enable = Enable
mods-menu-disable = Disable
mods-menu-update-to = Update to { $version }
mods-menu-pin-to = Pin to { $version }
mods-menu-tell-updates = Point out new versions
mods-menu-version = Version
mods-menu-latest = Latest
mods-menu-latest-is = Latest ({ $version })
mods-menu-edit = Edit…
mods-menu-show-files = Show files
mods-show-files = Show files
mods-show-files-title = Show files: open the folder its files are in, in the game
mods-menu-settings = Settings
# One of a mod's settings pages, like its config, which opens a dialog.
mods-menu-opens = { $label }…
# Sends every setting of the mod's the user has changed (send.js).
mods-menu-send-mine = Send my settings…
mods-menu-send-mine-title = Send someone the settings you've changed for this mod, as a code they paste into Patchwork
mods-menu-folder = Move to folder
mods-menu-priority = Priority
mods-menu-priority-reset = Reset to 0
mods-menu-priority-set = Set…
mods-menu-game-versions = Game versions…
mods-menu-follow = Follow
mods-menu-follow-title = Get a notification when a new version is out
mods-menu-unfollow = Stop following
mods-menu-unfollow-title = You follow it, so you're told when a new version is out
mods-menu-view-on = View on { $source }
mods-menu-author = Open the author's page
mods-menu-copy = Copy
mods-menu-copy-title = To paste into another profile (Ctrl+C)
mods-menu-copy-id = Copy its id
mods-menu-remove = Remove…
# A mod's version.
mods-version-label = Version of { $mod }
mods-version-title = Auto follows the latest version its channel allows; pick one to freeze the mod at it
mods-version-auto = Auto
mods-version-auto-is = Auto ({ $version })
# Right-clicking a version dropdown (or Version in several mods' menu)
mods-lock-current-one = Lock to { $version }
mods-lock-current =
    { $count ->
        [0] Lock to current version
        [one] Lock to current version
       *[other] Lock { $count } mods to their current versions
    }
mods-lock-current-title = Stay at the version that's installed now, rather than updating
mods-set-auto =
    { $count ->
        [0] Set to Auto
        [one] Set to Auto
       *[other] Set { $count } mods to Auto
    }
mods-set-auto-title = Follow the latest version again
mods-bulk-locked = Locked { $count } mods to their current versions
mods-bulk-set-auto = Set { $count } mods to Auto
mods-version-unavailable = { $version } (unavailable)
mods-pinning = Pinning { $mod } to { $version }…
mods-unpinning = Unpinning { $mod }…
mods-pinned = Pinned { $mod } to { $version }
mods-unpinned = { $mod } follows the latest version
# A newer version of a mod.
mods-update-mark-title = { $version } is out. Click to update.
mods-update-pinned-mark-title = { $version } is out. Click for what to do about it.
mods-update-mark-label = { $mod }: { $version } is out
mods-update-popover-label = New version of { $mod }
mods-update-installed = Installed
mods-update-pinned-to = Pinned to
mods-update-newest = Newest
mods-update-whats-new = What's new
mods-update-whole-changelog = Whole changelog
mods-update-now = Update
mods-update-queued = Queued
mods-update-queued-title = Updating to { $version } is queued: its site only lets you download it yourself, so deploying opens Activity to download it, then deploys
mods-update-queued-label = { $mod }: update to { $version } queued until you deploy
mods-update-queued-for = Queued
mods-update-queued-hint = Its site only lets you download it yourself. Deploying, or Update once nothing else needs updating, opens Activity to download it.
mods-update-unqueue = Don't update
mods-update-unqueue-title = Stay at this version instead of waiting to download { $version }
mods-update-unqueued = { $mod } stays at the version it's at
mods-update-title = Update to { $version }
mods-update-pin = Update
mods-update-pin-title = Pin it to { $version } instead of { $current }
mods-update-dismiss = Ignore
mods-update-dismiss-title = Stop pointing out { $version }; only a newer version will be
mods-update-skip-title = Don't count { $version } as an update or take it with Update all; a newer version will be pointed out again
mods-update-skipped = Ignored { $mod } { $version } until a newer version is out
mods-update-ignore = Always ignore
mods-update-ignore-title = Never point out its new versions. You can still pick one from its version list, and turn this back off from its menu (right-click it).
# $followed is yes or no: whether it was followed, and so isn't any more.
mods-update-ignored = { $followed ->
    [yes] You won't be told about new versions of { $mod }, and it's no longer followed. Right-click it to change that.
   *[no] You won't be told about new versions of { $mod }. Right-click it to change that.
}
mods-update-told = New versions of { $mod } will be pointed out again
# A mod's priority, which decides which wins when two change the same file.
priority-title = Priority: higher wins conflicts. Click or use the arrow keys.
priority-of = Priority of { $mod }
# $priority has its sign, like +2 or −1.
priority-value =
    { $direction ->
        [later] { $priority }, loads later
        [earlier] { $priority }, loads earlier
       *[none] 0, by its place in the list
    }
priority-set = { $mod } has priority { $priority }
priority-reset = { $mod }'s priority is back to 0
priority-lower = Lower
priority-lower-title = Load it earlier
priority-higher = Higher
priority-higher-title = Load it later
priority-note = Higher loads later, and wins when two mods change the same file.
priority-last = Load last
priority-last-title = Higher than every other mod
priority-first = Load first
priority-first-title = Lower than every other mod
priority-reset-button = Reset
priority-reset-title = Back to 0, going by its place in the list
# Mods the profile's mods brought in.
deps-summary =
    { $replaced ->
        [0] Dependencies ({ $count })
       *[other] Dependencies ({ $count }) · { $replaced } replaced
    }
deps-disabled = (Disabled)
deps-turned-off = (Off)
deps-switch-title = A dependency that's off stays downloaded, but is left out when deploying, along with what only it needs
deps-remove-title = Remove dependency
deps-remove-summary =
    { $count ->
        [one] Remove { $mod }? { $mods } goes without it from now on; you can put it back from its soft dependencies.
       *[other] Remove { $mod }? { $mods } go without it from now on; you can put it back from their soft dependencies.
    }
deps-remove-summary-added =
    { $count ->
        [one] Remove { $mod }? { $mods } has it because its files need it, so it'll be pointed out as missing again.
       *[other] Remove { $mod }? { $mods } have it because their files need it, so it'll be pointed out as missing again.
    }
deps-removing = Removing { $mod }…
deps-removed = Removed { $mod }
# Under a dependency's name: which of the profile's own mods it's there
# for (the first few, then ties-more); each name is a link to that mod.
# With $via, on the open row, the dependencies it's needed through.
deps-for = For <span data-l10n-name="mods">{ $mods }</span>
deps-for-through = For <span data-l10n-name="mods">{ $mods }</span>, through <span data-l10n-name="via">{ $via }</span>
deps-needed-by-mods =
    { $count ->
        [one] Needed by the mod <span data-l10n-name="mods">{ $mods }</span>
       *[other] Needed by the mods <span data-l10n-name="mods">{ $mods }</span>
    }
deps-needed-by-dependencies =
    { $count ->
        [one] Needed by the dependency <span data-l10n-name="mods">{ $mods }</span>, for a mod in the list
       *[other] Needed by the dependencies <span data-l10n-name="mods">{ $mods }</span>, for mods in the list
    }
deps-show-mod-title = Show { $mod }
deps-unneeded = Nothing needs it any more
# a dependency added because a mod's own files need it, though its page
# doesn't list it; $mods are those mods
deps-found = (Found in files)
deps-found-title =
    { $count ->
        [one] { $mods } needs it, going by its files, though its page doesn't list it
       *[other] { $mods } need it, going by their files, though their pages don't list it
    }
deps-found-for =
    { $count ->
        [one] Added for <span data-l10n-name="mods">{ $mods }</span>, whose files need it though its page doesn't list it
       *[other] Added for <span data-l10n-name="mods">{ $mods }</span>, whose files need it though their pages don't list it
    }
deps-replaced-by = Replaced by { $mod }
deps-stop-replacing = Stop replacing
deps-stop-replacing-title = Have the mods that need it use { $mod } again
deps-add = Add to list
deps-add-title = Add it to the main list as one of your own mods, so it stays even when nothing needs it
deps-replace = Replace with
deps-replace-title = Use a mod from the list in its place, like a fork of it
deps-replacing = Replacing { $dependency } with { $mod }…
deps-replaced = { $mod } stands in for { $dependency }
deps-restoring = Bringing back { $dependency }…
deps-restored = Mods that need { $dependency } use it again
deps-adding = Adding { $mod }…
deps-added = Added { $mod } to the list
deps-bulk-selected = { $count } dependencies selected
deps-bulk-enabled = Turned on { $count } dependencies
deps-bulk-disabled = Turned off { $count } dependencies
# Removing mods, in a dialog that asks first.
remove-summary = Remove { $mod } from { $profile }? Its files leave the game on the next deploy.
# Removing a mod other mods still need: it's only taken off the list.
remove-summary-kept = Take { $mod } off the list in { $profile }?
# $mods are what still needs it.
remove-kept =
    { $count ->
        [one] { $mods } needs it, so it stays installed and moves to Dependencies, where it follows the version { $mods } needs. To take it out for good, remove it there.
       *[other] { $mods } need it, so it stays installed and moves to Dependencies, where it follows the version they need. To take it out for good, remove it there.
    }
# $mods are the ones being removed that other mods still need.
remove-kept-many =
    { $count ->
        [one] { $mods } stays installed, in Dependencies, since other mods need it.
       *[other] { $mods } stay installed, in Dependencies, since other mods need them.
    }
# $profiles are the profiles the folder's in; $synced how many people it's
# also shared with, $people who.
remove-summary-shared =
    Remove { $mod } from the shared folder { $folder }? The folder's shared, so it leaves { $profiles }{ $synced ->
        [0] {""}
       *[other] , and everyone { $people } shares it with
    }. Its files leave the game on the next deploy.
remove-title-many =
    { $count ->
        [one] Remove mod
       *[other] Remove mods
    }
# $mods names them when $named is yes; $shared of them are in shared folders.
remove-summary-many =
    { $count ->
        [one] Remove { $mod } from { $profile }?
       *[other] Remove { $count } mods from { $profile }{ $named ->
            [yes] : { $mods }?
           *[no] ?
        }
    } { $shared ->
        [0] {""}
        [one] { $count ->
            [one] It's in a shared folder, so it leaves every profile that has it too.{" "}
           *[other] One is in a shared folder, so it leaves every profile that has it too.{" "}
        }
       *[other] { $shared } are in a shared folder, so they leave every profile that has it too.{" "}
    }{ $count ->
        [one] Its files leave the game on the next deploy.
       *[other] Their files leave the game on the next deploy.
    }

## Folders of mods in a profile (folders.js)

# What changing a shared folder's mods means, in several messages below.
-folder-same = adding, removing or reordering its mods changes it in every profile that has it, while turning them on or off is each profile's own
folder-empty = Empty. Put mods in it with each mod's folder button.
folder-switch = Enable the mods in { $folder }
folder-switch-optional = Use { $folder }, just for you
folder-switch-title = Turn all of this folder's mods on or off
folder-switch-title-optional = Turn this folder's mods on or off, just for you
folder-expand = Show the mods in { $folder }
folder-rename = Rename…
folder-unlink-personal = Stop sharing, keeping its mods in Personal
folder-unlink-keep = Stop sharing, keeping its mods here
folder-unlink-remove = Remove from this profile
folder-make-required = Make required
folder-make-optional = Make optional
folder-remove = Remove folder
folder-menu-linked = Rename this shared folder, or stop sharing it
folder-menu-synced = Rename or remove this folder, or make it optional
folder-menu = Rename or remove this folder
folder-menu-label = { $folder } options
# A badge on a folder kept off the profile's sync.
folder-only-here =
    { $devices ->
        [yes] 💻 Your computers only
       *[no] 💻 This computer only
    }
folder-personal-title =
    { $devices ->
        [yes] Goes to your linked computers, not to anyone the profile's shared with
       *[no] Not synced to anyone the profile's shared with
    }
folder-personal-set-title = In this profile just for you, so no one it's shared with gets it
folder-optional-badge = 👥 Everyone turns on
folder-optional-badge-title = Everyone the profile's shared with gets it, and turns it on for themselves
# A badge on a folder that's in other profiles too: $count of them, named in
# $profiles (0 when it's not known which).
folder-linked-badge =
    { $count ->
        [0] 🔗 Shared
        [one] 🔗 Shared with 1 profile
       *[other] 🔗 Shared with { $count } profiles
    }
# $synced is how many synced profiles have it, named in $people's place:
# everyone they're shared with gets changes to it too.
folder-linked-badge-title =
    { $count ->
        [0] Also in other profiles
       *[other] Also in { $profiles }
    }: changing what's in it changes it there too{ $synced ->
        [0] {""}
        [one] , and everyone { $people } is shared with
       *[other] , and everyone { $people } are shared with
    }
folder-drag = Drag to move the whole folder in the load order.
folder-show-mods = Show its mods
folder-hide-mods = Hide its mods
folder-mods-on = Turn its mods on
folder-mods-off = Turn its mods off
# A folder's mods, shown with how many are off and hidden by search, between dots.
folder-count =
    { $count ->
        [one] 1 mod
       *[other] { $count } mods
    }
folder-count-off = { $count } off
folder-count-hidden = { $count } hidden
folder-turned =
    { $enabled ->
        [yes] { $optional ->
            [yes] Turned on the mods in { $folder }, just for you
           *[no] Turned on the mods in { $folder }
        }
       *[no] { $optional ->
            [yes] Turned off the mods in { $folder }, just for you
           *[no] Turned off the mods in { $folder }
        }
    }
# A mod's button for putting it in a folder.
folder-button = Move to folder
folder-button-title = Move to folder: group it with other mods in this profile, or take it out of its folder
folder-share-everyone = Share with everyone
folder-keep-personal =
    { $devices ->
        [yes] Keep on your computers only
       *[no] Keep on this computer only
    }
folder-move-to =
    { $kind ->
        [shared] Move to { $folder } (shared)
        [optional] Move to { $folder } (optional)
       *[other] Move to { $folder }
    }
folder-take-out =
    { $linked ->
        [yes] Take out of { $folder }, in every profile
       *[no] Take out of { $folder }
    }
folder-take-out-all = Take out of their folders
folder-new = New folder…
folder-from-other = From another profile…
folder-moved-many =
    { $count ->
        [one] Put 1 mod in { $folder }
       *[other] Put { $count } mods in { $folder }
    }
folder-took-out-many =
    { $count ->
        [one] Took 1 mod out of its folder
       *[other] Took { $count } mods out of their folders
    }
folder-moved = Put { $mod } in { $folder }
folder-took-out = Took { $mod } out of its folder
folder-personal-on =
    { $devices ->
        [yes] { $mod } stays on your computers now; it isn't synced to anyone else
       *[no] { $mod } stays on this computer now; it isn't synced to anyone else
    }
folder-personal-off = { $mod } is synced to everyone now
folder-new-title = New folder
folder-create = Create
folder-made = Made folder { $folder }
folder-rename-title = Rename { $folder }
folder-rename-go = Rename
# Renaming a shared folder. See folder-linked-badge-title.
folder-rename-note =
    { $count ->
        [0] It's renamed in the other profiles that have it
       *[other] It's renamed in every profile that has it ({ $profiles })
    }{ $synced ->
        [0] {""}
        [one] , and everyone { $people } is shared with
       *[other] , and everyone { $people } are shared with
    }.
folder-renamed = Renamed { $old } to { $new }
folder-unlinked-personal = { $folder }'s mods are in Personal now; the other profiles still have the folder
folder-unlinked-keep = { $folder } is this profile's own now; the other profiles still have theirs
folder-unlinked-remove = Took { $folder } out of this profile; add it again from Add folder
folder-optional-on = { $folder } is optional now: everyone gets its mods, and turns them on for themselves
folder-optional-off = { $folder } is required now: everyone has its mods as you do
folder-removed = Removed folder { $folder }; its mods are still in the profile
# Add folder → From another profile, when there's nothing to add.
folder-others-none = The game's other profiles have no folders this one doesn't.
folder-whose =
    { $count ->
        [0] Not in any profile
        [one] From { $profiles }
       *[other] Shared by { $profiles }
    }
folder-already = Already in this profile: { $profiles }
folder-others-empty = Empty
folder-copy = Copy
folder-copy-title = Copy its mods in as a folder of this profile's own, which changes apart from the other's
folder-share-me = Share just for me
folder-share-me-title =
    { $devices ->
        [yes] Use the same folder here, only on your computers: no one else this profile's shared with gets it; { -folder-same }
       *[no] Use the same folder here, only on this computer: no one else this profile's shared with gets it; { -folder-same }
    }
folder-share = Share
folder-share-title = Use the same folder here: { -folder-same }
folder-share-everyone-title = Use the same folder here, and everyone this profile's shared with gets it too; { -folder-same }. What they change in it stays in this profile until you say otherwise.
folder-share-followed-title =
    { $devices ->
        [yes] Use the same folder here, only on your computers, since you follow this profile; { -folder-same }
       *[no] Use the same folder here, only on this computer, since you follow this profile; { -folder-same }
    }
# $count is how many profiles it's in, named in $profiles; $only is yes
# when it's kept off the profile's sync.
folder-added =
    { $only ->
        [yes] { $devices ->
            [yes] { $count ->
                [0] Added { $folder }, shared with this profile, only on your computers
               *[other] Added { $folder }, shared with { $profiles }, only on your computers
            }
           *[no] { $count ->
                [0] Added { $folder }, shared with this profile, only on this computer
               *[other] Added { $folder }, shared with { $profiles }, only on this computer
            }
        }
       *[no] { $count ->
            [0] Added { $folder }, shared with this profile
           *[other] Added { $folder }, shared with { $profiles }
        }
    }
folder-copied = Copied { $folder } in as a folder

## A profile's ordered lists, like plugins

# For mods not downloaded yet, so the list can show what's in them.
list-lock = Download them
list-unlocked-one = { $mod } hasn't been downloaded yet, so what it has isn't here.
list-unlocked-many = { $count } mods haven't been downloaded yet, so what they have isn't here.
# Items a game always puts first, folded up.
list-fixed =
    { $count ->
        [one] 1 always comes first
       *[other] { $count } always come first
    }
# $list is the list's name, like Plugins.
list-empty = None of this profile's mods have anything for { LOWER($list) }.
list-drag = Drag to change where it comes. Further down comes later.
# The mod an item's from.
list-from = from { $mod }
list-switch-title = Turned off, its files are still deployed, but it's left out of the list
list-switch-fixed-title = This one can't be turned off
list-use = Use { $item }
list-moved = Moved { $item }
list-turned-on = Turned on { $item }
list-turned-off = Turned off { $item }
# An action, like sorting the list, while it runs.
list-action-running = { $action }…
# $said is what the action said it did, or its name.
list-action-moved =
    { $count ->
        [one] { $said }; moved 1 item
       *[other] { $said }; moved { $count } items
    }
list-action-in-order = { $said }; it was already in order
list-action-warned = { $message } ({ $warnings })
list-downloading = Downloading mods…
list-downloaded = Downloaded mods

## A profile's config files

config-intro = Settings changed here are kept in the profile and applied when you deploy. Settings changed in game are kept too.
config-filter =
    .placeholder = Filter config files
config-from-code = Settings from a code…
config-empty = No config files yet. Mods often make theirs the first time the game starts with them.
config-looking = Looking for config files…
config-missing-title = It isn't there now, so the settings changed in it aren't applied
config-open-title = Change its settings
config-mod-copy = { $mod }'s copy
config-owner-title = Named like { $mod }, so probably made by it
config-not-there = Not there
config-changed = Changed
# $sets are the shared folders' names.
config-sets-title =
    { $count ->
        [one] Its settings are changed in the shared folder { $sets }, for every profile that includes it
       *[other] Its settings are changed in the shared folders { $sets }, for every profile that includes them
    }
config-forget = Forget
# A mod's settings, in its settings menu: what its options are called, like Installer.
config-pick-options = Pick the options in its { LOWER($title) }
config-changed-here = { $path }, changed in this profile
# Two of a mod's config files with the same title, told apart by the folder each is in.
config-same-title = { $title } ({ $folder })
config-button-one = { $mod }'s settings: { $setting } ({ $about })
config-chip-label = { $mod }'s settings: { $setting }
config-button-many = { $mod }'s settings: { $settings }
config-missing-warning = { $path } isn't there now, so the settings changed in it aren't applied. Mods often make theirs the first time the game starts with them.

## Add mods

browse-search =
    .title = Searches every source ticked below, or adds a mod from a link
    .placeholder = Search mods or paste a link
    .aria-label = Search for mods, or add one from a link
browse-sources =
    .aria-label = Sources to search
browse-sort = Sort
    .title = The order to show what's found in
# The Sort button once an order's picked, like "Sort: Downloads".
browse-sort-summary = Sort: { $sort }
browse-sort-default = Default order
browse-sort-relevance = Relevance
browse-sort-downloads = Downloads
browse-sort-updated = Updated
browse-sort-newest = Newest
browse-sort-rating = Rating
browse-filter = Filter
    .title = Only show, or hide, mods in some categories, like libraries
browse-show-hidden =
    .title = Show hidden mods
    .aria-label = Show hidden mods
browse-loading-more = Loading more…
# Leaves Add mods for the kind tab it's adding to, like Mods.
browse-back = ← { $kind }
browse-back-title = Back to the profile's { LOWER($kind) }
# For a kind tab other than Mods, like Resource packs.
mods-search-kind = Search { LOWER($kind) } or paste a link
mods-add-kind = Add { LOWER($kind) }
# The search box on Add mods, with nowhere to search.
browse-paste-link = Paste a link to a mod
tab-config = Mod config
tab-add = Add mods
browse-source-off = Leave { $source } out of searches
browse-source-only = { $source } is the only source being searched
browse-source-on = Search { $source } too
browse-source-set-up = { $source }: add API key
browse-source-set-up-title = { $source } needs an API key of your own before it can be searched. Add one in Settings.
# $sources are the sources' names, like "Thunderstore and mod.io".
browse-searching = Searching { $sources }…
browse-search-failed = Couldn't search { $sources }: { $error }
# After a search: how many mods it found, and how long it took.
browse-searched =
    { $count ->
        [one] 1 mod · fetched in { $fetched }, rendered in { $rendered }
       *[other] { $count } mods · fetched in { $fetched }, rendered in { $rendered }
    }
browse-showing =
    { $count ->
        [one] 1 mod · showing { $shown }
       *[other] { $count } mods · showing { $shown }
    }
browse-all-hidden = Every mod found is hidden.
browse-none-found = No mods found.
browse-unhide-title = Unhide this mod
browse-hide-title = Hide this mod from searches
browse-unhide-label = Unhide { $mod }
browse-hide-label = Hide { $mod }
browse-options-title = Pick a version and more before adding it
browse-options-label = Options for adding { $mod }
browse-options-hide = Hide add options
browse-options-show = Add with options…
browse-unhide = Unhide
browse-hide = Hide from searches
browse-view-on = View on { $source }
browse-author-page = Open the author's page
browse-copy-link = Copy link
browse-copied-link = Copied the link
# A search result's button, for a mod in the profile already, one that's
# there as another's dependency, or one that isn't.
browse-added = Added
browse-add-to-list = Add to list
browse-add = Add
browse-add-to-list-title = It's installed already, because other mods need it. Add it to the main list, so you can pick its version or turn it off
browse-add-another = Add another of its files
# Under a mod that's installed as a dependency: its version, if known, and
# how many mods need it. The full list is in browse-dependency-title.
browse-dependency =
    { $version ->
        [none] { $count ->
            [0] Installed, needed by nothing any more
            [one] Installed, needed by 1 mod
           *[other] Installed, needed by { $count } mods
        }
       *[other] { $count ->
            [0] Installed ({ $version }), needed by nothing any more
            [one] Installed ({ $version }), needed by 1 mod
           *[other] Installed ({ $version }), needed by { $count } mods
        }
    }
browse-dependency-title = Needed by { $mods }
browse-adding = Adding { $mod }…
browse-added-mod = Added { $mod }
browse-added-off = Added { $mod }, turned off
browse-looking-up = Looking up { $mod }…
browse-pick-files = Pick the files to add
browse-which-files = Which files?
browse-loading = Loading…
browse-loading-versions = Loading versions…
browse-file = File
browse-file-added = { $file } (added)
browse-version = Version
browse-latest = Latest
browse-latest-version = Latest ({ $version })
browse-updates = Updates
browse-channel-title = Which new versions it updates to, unless a version's picked above
browse-channel-profile = { $channel } (the profile's)
browse-turn-on = Turn it on
# The eye button: $count of the results are hidden.
browse-show-hidden-title =
    { $count ->
        [0] Show hidden mods
       *[other] Show hidden mods ({ $count } in these results)
    }
browse-leave-hidden-title =
    { $count ->
        [0] Leave hidden mods out again
       *[other] Leave hidden mods out again ({ $count } in these results)
    }
browse-show-hidden-label = Show hidden mods
browse-leave-hidden-label = Hide hidden mods
browse-hid = Hid { $mod }
browse-unhid = Unhid { $mod }
browse-categories-failed = Couldn't load the categories.
browse-no-categories = This source has no categories.
browse-no-categories-many = These sources have no categories.
# Searching sources from the Mods tab's search box, under the profile's mods.
source-search-found =
    { $count ->
        [one] 1 mod found on { $sources }
       *[other] { $count } mods found on { $sources }
    }
source-search-from = From { $sources }
source-search-failed = Couldn't search { $sources }.
source-search-try-again = Try again
source-search-all-title = Open this search on the Add mods tab, to sort, filter and see every result
source-search-see-all = See all on Add mods
source-search-open = Open in Add mods
source-search-have-all = You already have everything { $sources } found for “{ $query }”.
source-search-none = Nothing on { $sources } matches “{ $query }”.

## A profile's settings, and its menu in the sidebar

profile-settings-profile = Profile
# The open profile's one section in the Settings page's list.
profile-settings-tab-general = General
profile-settings-updates = Updates
profile-settings-channel = Channel
profile-settings-channel-release = Release: only full releases
profile-settings-channel-beta = Beta: betas and full releases
profile-settings-channel-alpha = Alpha: alphas, betas and full releases
profile-settings-channel-note = What mods move to when they're added or updated, unless a mod's own Edit dialog says otherwise. Only some sites, like Modrinth and GitHub, say which versions are betas.
profile-settings-keep = Keep up to date
profile-settings-keep-label = In the background
profile-settings-keep-off = Off: deploy it yourself
profile-settings-keep-deploy = Keep deployed: deploy it again when it falls behind
profile-settings-keep-update = Update and keep deployed: update its mods too
profile-settings-keep-note = Only on this computer. It's deployed again when what's deployed falls behind (a sync from another computer, the game updating), never while the game's running, and only while it's the profile deployed. Anything that needs a decision stops it and shows in the warnings. The background service does it while patchwork's closed.
# What the profile picks about the game it runs, like its version.
profile-settings-game = Game
profile-settings-game-note = Changing these shows first what it does to the profile's mods, then finds the version of each that suits them, which can mean downloading.
profile-settings-instance = Deploy location
profile-settings-instance-label = Deploy to
profile-settings-instance-on = A folder of its own
profile-settings-instance-off = The game's folder
profile-settings-open = Open
    .title = Open the profile's own folder
profile-settings-instance-note = Only on this computer. Undeploy first to change this while it's deployed.
# Replaced by what runs the game, like Proton.
profile-settings-runner = Starting it
profile-settings-runner-note = Only on this computer, and only for this profile. Left empty, it's what the <button data-l10n-name="game">game's settings</button> say.
# Under one of the profile's settings for starting it, left empty, so it's
# what the game's settings say
profile-settings-runner-game = From the game's settings.
# Under one the profile has its own value for; $value is the game's
profile-settings-runner-replaces = Instead of the game's { $value }.
# Under one the profile has its own value for, which the game doesn't set
profile-settings-runner-replaces-default = Instead of the default.
# The same, where the default is known; $value is it
profile-settings-runner-replaces-default-value = Instead of the default, { $value }.
# Takes the profile's own value away, so it's the game's again
profile-settings-runner-use-game = Use the game's
profile-settings-runner-reset = Reset
# The first entry in the list of an env axis (the game's version, the mod
# loader, its version), for leaving it to patchwork, as a mod's version
# list has Auto: what it's on now ($value), and where it'd move the next
# time the game's set up ($next), if that's newer.
profile-settings-env-auto = Auto
profile-settings-env-auto-is = Auto ({ $value })
profile-settings-env-auto-next = Auto ({ $value }, { $next } next time it's started)
# In place of Auto, for one that has to be picked (the game's version,
# where patchwork sets the game up), while it isn't.
profile-settings-env-pick = Pick one
# The last entry, for typing a version that isn't listed.
profile-settings-env-other = Other…
profile-settings-env-other-placeholder = Type a version, then press Enter
# A value in the list with a word on it ($note), like "latest".
profile-settings-value-note = { $value } ({ $note })
# How many of a profile's mods (those turned on, whose source can tell)
# have a version for a game version or mod loader it could switch to,
# shown next to it in the list to pick from.
profile-settings-value-note-ready = { $value } ({ $note }, { $ready }/{ $total } mods ready)
profile-settings-choice-ready = { $value } ({ $ready }/{ $total } mods ready)
profile-settings-instance-default =
    { $own ->
        [yes] Default (a folder of its own)
       *[no] Default (the game's folder)
    }
# A modpack's files besides its mods (its settings and such), which a
# profile imported from it starts its own folder off with.
profile-settings-starting = Starting files
profile-settings-starting-copy = Copy in again
    .title = Copy the ones that aren't in its own folder back in
profile-settings-starting-forget = Forget
    .title = Stop copying them into new instances. What's in its own folder stays.
profile-settings-starting-note = What the modpack it came from brings besides its mods, like its settings. They're copied into its own folder when that's new (on another computer too), only where there isn't a file already. After that they're the game's and yours: deploying never puts them back or takes them out.
# $size is formatted already, like "1.5 MB"
profile-settings-starting-summary =
    { $count ->
        [one] 1 file, { $size }
       *[other] { $count } files, { $size }
    }
profile-settings-starting-on-the-way = On their way from another computer
profile-settings-starting-no-instance = Only copied into a folder of its own, and it's deployed to the game's folder here
profile-settings-starting-copied =
    { $count ->
        [0] Nothing was missing from its own folder
        [one] Copied 1 starting file back in
       *[other] Copied { $count } starting files back in
    }
profile-settings-dir = Its own folder is { $path }
profile-settings-no-dir = The profile's own folder isn't there yet; deploying it to its own folder makes it
profile-rename = Rename…
profile-customize-cards = Customize cards…
profile-duplicate = Duplicate…
profile-export = Export…
profile-share = Share…
profile-delete = Delete
profile-delete-ellipsis = Delete…
delete-profile-title = Delete profile
# Opens the folder of its own that the profile deployed to, kept after it's deleted.
delete-profile-open = Open folder
delete-profile-delete = Delete
delete-profile-summary =
    { $count ->
        [one] Delete { $profile } and its mod? This can't be undone.
       *[other] Delete { $profile } and its { $count } mods? This can't be undone.
    }
delete-profile-instance = Its own folder ({ $size }) is deleted too, with everything the game keeps there, like saved worlds and settings. Copy out anything you want to keep first.
# For a synced profile: what deleting it here does for the others.
# $people names the people it's shared with, $count how many.
delete-profile-shared-named =
    { $count ->
        [one] { $people } keeps their copy, and goes on syncing it without this computer.
       *[other] { $people } keep their copies, and go on syncing it without this computer.
    }
delete-profile-shared = The people you share it with keep their copies, and go on syncing it without this computer.
delete-profile-linked = Your other computers keep it too: delete it on each of them if you don't want it there either.
delete-profile-follow = Only your copy is deleted: whoever shares it with you keeps theirs.
delete-profile-leave-note = To keep it here as it is and only stop syncing it, stop syncing instead.
delete-profile-leave = Stop syncing instead
profile-deleted = Deleted { $profile }
# For a synced profile, under the new name: who sees it. A rename is the
# user's own unless they suggest it to the others.
profile-rename-own = Only you see the new name: the people you share it with keep theirs.
profile-rename-linked = Your other computers get the new name too.
profile-rename-follow = Only you see the new name: whoever shares it with you keeps theirs.
# A checkbox under the new name. $people names the people it's shared
# with, $count how many.
profile-rename-suggest-named =
    { $count ->
        [one] Suggest this name to { $people }; they're asked whether to use it
       *[other] Suggest this name to { $people }; each of them is asked whether to use it
    }
profile-rename-suggest = Suggest this name to the people you share it with; each of them is asked whether to use it
profile-renamed-suggested = Renamed { $profile } to { $name }, and suggested the name to the people you share it with
# For a synced profile, under the copy's name.
profile-duplicate-shared = The copy is your own: the people you share { $profile } with don't get it, and changes to either don't reach the other.
profile-duplicate-linked = Your other computers get the copy too, as they get every profile.
profile-duplicate-follow = The copy is your own to change: it doesn't follow { $profile } any more.
profile-rename-title = Rename { $profile }
profile-rename-submit = Rename
profile-renamed = Renamed { $profile } to { $name }
profile-duplicate-title = Duplicate { $profile }
profile-duplicate-submit = Duplicate
profile-duplicated = Copied { $profile } to { $name }
# A duplicate's name, and if that's taken, the next ones tried.
profile-copy-name = { $profile } (copy)
profile-copy-name-n = { $profile } (copy { $n })

## Offline mode: the no-connection mark in the headers (network.js)

network-offline = Offline
network-offline-mark =
    .title = No internet connection. Mods can't be downloaded or checked for updates until it's back; deploying what's downloaded, playing and syncing with computers on your network still work. Click to check again.
# In the status bar, when the internet goes
network-lost = Offline: no internet connection
# In the status bar, when it comes back
network-back = Back online
# In the status bar, after the mark's clicked and it's still gone
network-still-offline = Still offline

## Status bar

status-downloads =
    .aria-label = Downloads
status-ready = Ready
# Under an error's full text in the status bar's tooltip; clicking opens Activity.
status-error-open = Click to see it in Activity
status-undo = Undo
# Undoing a change to a profile (undo.js): $change is one of the
# undo-change- messages below, as these sentences put it.
undo-nothing = Nothing to undo
redo-nothing = Nothing to redo
undo-failed = Couldn't undo { $change }: { $error }
redo-failed = Couldn't redo { $change }: { $error }
undo-done = Undid { $change }
redo-done = Redid { $change }
undo-title = Undo { $change } (Ctrl+Z)
undo-change-add-mod = adding a mod
undo-change-remove-mod = removing { $mod }
undo-change-remove-mods = removing { $count } mods
undo-change-paste-mod = pasting { $mod }
undo-change-paste-mods = pasting { $count } mods
undo-change-enable = { $enabled ->
        [yes] turning on { $mod }
       *[no] turning off { $mod }
    }
undo-change-enable-many = { $enabled ->
        [yes] turning on { $count } mods
       *[no] turning off { $count } mods
    }
undo-change-enable-dependencies = { $enabled ->
        [yes] turning on { $count } dependencies
       *[no] turning off { $count } dependencies
    }
undo-change-priority = the priority of { $mod }
undo-change-version = the version of { $mod }
undo-change-replaces = what { $mod } replaces
undo-change-ignored = a requirement of { $mod }
undo-change-without = a requirement of { $mod }
undo-change-remove-dependency = removing { $mod }
undo-change-options = the options of { $mod }
undo-change-edits = the changes to { $mod }
undo-change-kind = what kind of mod { $mod } is
undo-change-mod-channel = { $mod }'s channel
undo-change-profile-channel = the profile's channel
undo-change-config = the config
undo-change-take-sent = taking settings sent to you
undo-change-tag-filter = the filter
undo-change-dismiss-update = dismissing an update to { $mod }
undo-change-update = updating mods
undo-change-reorder = moving mods
undo-change-profile-order = moving profiles
undo-change-sort = sorting the mods
undo-change-list = rearranging the list
undo-change-action = sorting the list
undo-change-revert = reverting
undo-change-rollback = rolling back
undo-change-add-folder = making the folder { $folder }
undo-change-rename-folder = renaming a folder to { $folder }
undo-change-remove-folder = removing a folder
undo-change-move-mod = moving { $mod } between folders
undo-change-move-mods = moving { $count } mods between folders
undo-change-folder-enabled = { $enabled ->
        [yes] turning on a folder
       *[no] turning off a folder
    }
undo-change-folder-optional = { $optional ->
        [yes] making a folder optional
       *[no] making a folder required
    }
undo-change-personal = keeping a mod to yourself
undo-change-shared = sharing a mod with everyone
undo-change-unlink = unlinking a folder
undo-change-use-folder = adding a folder from another profile
undo-change-accept-requirement = accepting { $mod }'s version of { $dependency }
undo-change-go-without = going without what { $mods } can't get
# $need is the id the game knows a mod by, like irons_lib
undo-change-not-needed = saying { $need } isn't needed
undo-change-needed = pointing out { $need } again
status-activity = Activity
# A message about something that's done, and how many warnings it came with.
status-with-warnings =
    { $count ->
        [one] { $message }, with 1 warning
       *[other] { $message }, with { $count } warnings
    }
# The Activity button's tooltip, a line for each of what it counts. $message
# is the first of them; … says there are more.
status-activity-problems =
    { $errors ->
        [0] { $count ->
            [one] 1 thing to look at: { $message }
           *[other] { $count } things to look at: { $message } …
        }
       *[other] { $count ->
            [one] 1 problem, stopping a deploy: { $message }
           *[other] { $count } problems, { $errors } stopping a deploy: { $message } …
        }
    }
status-activity-downloads =
    { $count ->
        [one] 1 download running or waiting on you
       *[other] { $count } downloads running or waiting on you
    }
status-activity-news =
    { $count ->
        [one] 1 new: { $message }
       *[other] { $count } new: { $message } …
    }
status-activity-title = Activity: what's happened lately, and what needs you

## When something's in the way of what was asked, with what would fix it

blocker-try-again = Try again
blocker-not-now = Not now
blocker-cancelled = Cancelled: { $title }

## Activity

activity-title = Activity
activity-all =
    .title = Show every profile's problems, not just this one's
activity-all-label = Show all profiles
activity-needs = Needs you
# How many problems there are, by Needs you.
activity-needs-count-title =
    { $count ->
        [one] 1 problem
       *[other] { $count } problems
    }
activity-browser-downloads = Download from the browser
activity-downloading = Downloading
activity-recent = Recent
# Downloads (downloads.js): the ones Nexus Mods makes you start from the
# browser, and what's been downloaded lately.
downloads-browser = Downloading from the browser…
downloads-downloading = Downloading { $mod }…
downloads-browser-failed = Couldn't download from the browser: { $error }
downloads-failed = Couldn't download { $mod }: { $error }
# Downloaded with nothing waiting for it; $file is its source and id.
downloads-downloaded-file = Downloaded { $file }; it's used whenever a profile needs it
downloads-take-links-failed = Couldn't take links from the browser: { $error }
downloads-open-page = Open page
downloads-open-all = Open all pages
    .title = Open each one's page in the browser, then click Mod Manager Download on each
downloads-open-page-title = Open its page, then click Mod Manager Download there
downloads-choose-file = Choose file…
downloads-choose-file-title = Or download it however you like and choose the file
downloads-done = Downloaded
# Under each mod in Download from the browser.
# $file is the name the file's site gives it
downloads-open-page-file-title = Open its page, where the download starts
downloads-row-hint-file = Download { $file } from its page: it's picked up from your Downloads folder by itself. Or choose the file if it's somewhere else
downloads-row-hint = Its site only lets you start this download: open its page and click Mod Manager Download, or choose the file if you already have it
downloads-row-failed = Couldn't download: { $error }
downloads-downloaded = Downloaded { $mod }
downloads-locking = Locking…
downloads-all-done = Everything's downloaded; deploy to apply
# A download in Recent.
downloads-stopped-at = { $mod }: stopped at { $size }: { $error }. Retry carries on from there.
downloads-line-failed = { $mod }: couldn't download: { $error }
downloads-resumed = carried on from { $size }
downloads-failed-mod = Couldn't download { $mod }
downloads-failed-some = Couldn't download { $failed } of { $count } mods
downloads-downloaded-many = Downloaded { $count } mods
downloads-details = Details
downloads-count = { $count } downloads
downloads-failed-many = Couldn't download { $count } mods
downloads-retry = Retry
downloads-retrying = Retrying…
downloads-retry-title = Lock the profile again, which downloads what it's missing
# The bar under the status bar for every download going on: how many
# are done, and how much is downloaded.
downloads-overall =
    { $count ->
        [one] { $finished } of 1 download done, { $done } of { $total }
       *[other] { $finished } of { $count } downloads done, { $done } of { $total }
    }
# The job running (locking, deploying, setting a game up), in the status
# bar and on the Activity page, a stage at a time. See progress.js.
job-title = In progress
job-stage-resolving = Resolving mods
job-stage-downloading = Downloading mods
job-stage-gameFiles = Downloading game files
job-stage-setUp = Setting up the game
job-stage-applying = Deploying files
job-count = { $done } of { $total }
job-steps = step { $done } of { $total }
job-size-so-far = { $done } so far
job-speed = { $speed }/s
job-left-seconds = about { $seconds } s left
job-left-minutes =
    { $minutes ->
        [one] about 1 minute left
       *[other] about { $minutes } minutes left
    }
job-waiting =
    { $count ->
        [one] 1 to download from the browser
       *[other] { $count } to download from the browser
    }
job-failed = { $count } failed
job-done = Done
job-progress-title = { $progress }. Click for details.
downloads-overall-unsized =
    { $count ->
        [one] { $finished } of 1 download done, { $done } so far
       *[other] { $finished } of { $count } downloads done, { $done } so far
    }
activity-filter =
    .aria-label = Show
activity-filter-all = All
activity-filter-failed = Failed
activity-clear = Clear
    .title = Forget everything listed here; downloaded mods stay downloaded
activity-today = Today
activity-yesterday = Yesterday
# Under an entry in Recent, for others just like it that are folded into it.
activity-more-alike =
    { $count ->
        [one] 1 more like this
       *[other] { $count } more like this
    }
activity-show-older =
    { $count ->
        [one] Show 1 older
       *[other] Show { $count } older
    }
activity-empty = Nothing's happened yet. Deploys, syncs, downloads, and anything that goes wrong show up here.
activity-empty-failed = Nothing's gone wrong.
activity-check-failed = Couldn't check for problems: { $error }
activity-warnings =
    { $count ->
        [one] 1 warning
       *[other] { $count } warnings
    }
activity-show-mod = Show { $mod } in the list
# What an entry in Activity is about.
activity-kind =
    { $kind ->
        [deploy] Deploy
        [undeploy] Undeploy
        [sync] Sync
        [game] Game
        [error] Error
        [download] Download
        [warning] Warning
       *[other] { $kind }
    }
activity-open = Open
activity-go-to = Go to { $name }
activity-dismiss = Dismiss
# Problems that aren't any profile's.
activity-patchwork = Patchwork
activity-gone = A profile that's gone
# Under a game's name in Needs you, when the game has more than one profile.
activity-group-profile = { $name } profile

## Add a game

new-game-title = Add a game
new-game-id = Id
new-game-id-hint = used in profile names and file names
new-game-install = Install folder
new-game-install-hint = optional; can be set later
new-game-sources = Where its mods come from
new-game-add-source = Add a source…
new-game-remove-source = Remove
new-game-source-nothing = Nothing to fill in.
new-game-sources-hint = Local files and links work for every game.
new-game-install-how = How mods are installed
new-game-submit = Add game
new-game-rulesets = Install rules
new-game-ruleset-bepinex = most Thunderstore games
new-game-ruleset-melonloader = Thunderstore games on MelonLoader 0.7+
new-game-no-rulesets = No shared rules are installed; files go in as they are.
new-game-added = Added { $game }

## How files are put in the game folder, when adding a game and in its settings

link-mode = Put files in the game folder by
link-mode-copy = Copying (safest)
link-mode-hardlink = Hard linking (saves space)
link-mode-symlink = Symlinking

## Game settings

game-settings-tab-general = General
game-settings-install = Install folder
game-settings-open-install = Open
    .title = Open the install folder
game-settings-deploying = Deploying
game-settings-launching = Launching
# Which of the ways to start the game Play uses.
game-settings-launch = Start
game-settings-launch-note = What Play starts. Its menu can start the others.
game-settings-runner = Run with
game-settings-play-only = Mods only while playing from Patchwork
game-settings-play-only-note = Play puts the profile's mods in and takes them back out once the game's closed, so starting it from Steam or anywhere else starts it without mods. Deploy still puts them in for good. Games whose deploy takes a while take that long each time you press Play.
# The program the game's usual way of starting runs, like HITMAN3.exe.
game-settings-exe = Executable
game-settings-exe-note = The game's program, which Play runs. Left empty, it's the one Patchwork found.
# When there are other ways to start the game, which have programs of their own.
game-settings-exe-note-others = The game's program, which Play runs when Start is { $game }. Left empty, it's the one Patchwork found.
game-settings-exe-pick-title = Choose the game's executable
game-settings-roots = Other folders
    .title = Folders outside the game's own that Patchwork puts a few files in
game-settings-prefix = Wine prefix
    .title = Where a Windows game keeps its files when it runs through Proton or Wine
game-settings-open-prefix = Open
game-settings-make-prefix = Make one
    .title = Have Wine make a new prefix just for this game
    .title = Open the Wine prefix
game-settings-theme = Theme
game-settings-accounts-hint = Accounts for sources like Nexus Mods are in <button data-l10n-name="settings">Settings</button>.
game-settings-env = Installed: { $summary }
game-settings-path-empty = The install folder can't be empty.
# The first choice of how files go in the game folder, with what that is.
game-settings-link-default = Default ({ $link })
game-settings-launch-default = The game's default
game-settings-launch-default-is = Default ({ $launch })
game-settings-runner-automatic = Automatic
game-settings-runner-automatic-is = Automatic ({ $runner })
game-settings-runner-unavailable = { $runner } (unavailable)
game-settings-runner-automatic-note = Patchwork uses the first runner that can start the game.
game-settings-runner-none = Nothing can start the game right now.
game-settings-dll-overrides = Wine DLL overrides
game-settings-dll-overrides-note = Which copy of each DLL Wine loads, as WINEDLLOVERRIDES takes them: n is the game's own, b is Wine's, n,b tries the game's first, and nothing turns the DLL off. They win over the ones Patchwork adds for mods. Started through Steam, they're written into the game's Wine prefix and stay there if you take them out here.
# A folder outside the game's, like its saves: what goes in it.
game-settings-root-for = for { $kinds }
game-settings-found = Found automatically: { $path }
game-settings-not-found = Not found
game-settings-making-prefix = Making a Wine prefix… Wine may show a window of its own while it sets up.
game-settings-root-found =
    { $prefix ->
        [yes] Found in the Wine prefix: { $path }
       *[no] Found: { $path }
    }
game-settings-root-open-title = Open the { $root } folder

## Signing in to games' accounts (accounts.js)

# $games are the games the account's for, like Minecraft.
sign-in-title = Sign in to play { $games }
sign-in-pick = Which account do you want to sign in with?
# $url is a link to the page.
sign-in-go-to = Go to <a data-l10n-name="link">{ $url }</a> on any device and enter this code:
sign-in-code =
    .aria-label = Sign-in code
sign-in-copied-code = Copied the code
sign-in-open-page = Open the page
sign-in-waiting = Waiting for you to sign in… The code works until { $time }.
sign-in-add = Add
sign-in-asking = Asking { $kind } how to sign in…
# $kind is a kind of account, like Microsoft account; $vowel is yes when it
# starts with a vowel, for English's "a" or "an".
sign-in-unknown-way =
    { $vowel ->
        [yes] This version of Patchwork can't sign in to an { $kind } that way; update it.
       *[no] This version of Patchwork can't sign in to a { $kind } that way; update it.
    }
sign-in-done = Signed in as { $account }
sign-in-done-not-default = Signed in as { $account }; it isn't the default account
sign-in-try-again = Try again
accounts-default = Default
accounts-default-title = { $games } starts signed in to this one
accounts-make-default = Make default
accounts-made-default = { $account } is the default now
accounts-sign-out = Sign out
accounts-signed-out = Signed out of { $account }
accounts-add-another = Add another account
accounts-sign-in-with =
    { $vowel ->
        [yes] Sign in with an { $kind }
       *[no] Sign in with a { $kind }
    }
accounts-signed-in-one = Patchwork starts { $games } signed in to this account.
accounts-signed-in-many = Patchwork starts { $games } signed in to the default account.
accounts-none = Sign in so Patchwork can start { $games } for you.
accounts-no-group = Patchwork has no accounts for { $game }

## Settings

settings-tab-appearance = Appearance
settings-nav =
    .aria-label = Settings
# The heading over Patchwork's own settings in the Settings page's list,
# above the game's (its name) and the open profile's (its name).
settings-scope-app = Patchwork
settings-tab-accounts = Accounts
# Holds what the user goes by, linking their computers, and how this one connects.
settings-tab-computers = Sync
settings-tab-daemon = Background
settings-tab-extensions = Extensions
settings-tab-folders = Folders
settings-links = Links from the browser
settings-links-intro = So Nexus Mods' <b>Mod Manager Download</b> buttons send their downloads to Patchwork, it has to be the program your system opens <code>nxm://</code> links with.
settings-links-handle = Use Patchwork for these links
# Which program opens nxm:// links now.
links-patchwork = Patchwork opens them.
links-other-copy = Another copy of Patchwork opens them, at { $path }.
links-other = Another program opens them ({ $program }).
links-other-unknown = Another program opens them, or nothing does.
links-nothing = Nothing opens them yet.
links-bundled = Patchwork opens them; that comes with installing it.
links-handle-failed = Couldn't make Patchwork open nxm:// links
links-handled = Patchwork opens nxm:// links now
settings-computers = My computers
settings-computers-intro = Link the computers you play on so they all have the same profiles.
settings-computers-about-everywhere = Every profile on a linked computer shows up on the others, including ones you make later.
settings-computers-about-changes = When you change a profile on one computer, the others get the change the next time Patchwork (or background sync) is running on both.
settings-computers-about-shared = Profiles you've shared with friends, or joined from them, are included.
settings-computers-linked = This computer is linked to your others.
settings-computers-others = Your other computers
# What the people the user syncs with see.
settings-you = You
settings-my-name = Your name
settings-my-name-note = Shown to the people you sync profiles with: on their Sync tab, and on settings you send them.
sync-my-name-saved = Saved your name.
sync-my-name-cleared = You go by no name now.
settings-computers-here = On this computer
settings-computers-create = Create ticket
settings-computers-ticket =
    .aria-label = Ticket to paste on your other computer
settings-computers-ticket-warning = Anyone with it can change all your profiles.
settings-computers-there = On the other one
settings-computers-paste =
    .placeholder = Paste the ticket
    .aria-label = Ticket from your other computer
settings-computers-link = Link
settings-computers-unlink = Unlink
settings-connect = Connecting to other computers
settings-connect-intro = Force connections to your other computers to be direct or go through a relay, or let them use whatever works. Applies to every profile.
# What changed, for undo.
settings-connect-label = How this computer connects
settings-connect-any = Whatever works
settings-connect-any-note = Directly where it can, through a relay where it can't.
settings-connect-direct = Direct only
settings-connect-direct-note = No relays. Computers behind some routers can't be reached.
settings-connect-relay = Relay only
settings-connect-relay-note = Others never see your IP address. Slower.
# A source's setting, for saying it was changed: "Saved the Nexus Mods API key".
settings-source-setting-label = { $source } { LOWER($label) }
# Under a setting, where its value came from: $var is an environment variable.
setting-from-env = Set by { $var }, which is used instead of anything saved here.
setting-from-keychain = Saved in the system keychain.
setting-on = On
setting-off = Off
setting-default = Default
# The choice that leaves a setting unset, with what that comes to.
setting-default-value = Default ({ $value })
setting-automatic = Automatic
setting-automatic-value = Automatic ({ $value })
# A saved password or key, which isn't shown.
setting-secret-saved = Saved; type a new one to replace it
setting-remove = Remove
# The choice for typing in a value that isn't one of those found.
setting-another = Another…
# One of the values found, like a Java: its name, and where it is.
setting-suggestion = { $name } — { $value }
settings-checking = Checking…
# $label is settings-source-setting-label.
settings-source-removed = Removed the { $label }
settings-source-no-keychain = There's no system keychain to keep the { $label } in, so it's saved in settings.toml.
settings-extensions = Extensions
settings-extensions-intro = Add support for more games, or fixes for ones Patchwork has, without waiting for a new version of Patchwork.
settings-extensions-unsupported = This build of Patchwork can't run extensions.
settings-extensions-restart-note = Restart Patchwork to load your changes to extensions.
settings-extensions-restart = Restart now
# Heading over the extensions that are installed.
settings-extensions-installed = Installed
# Heading over the extensions the registry offers that aren't installed.
settings-extensions-available = Available
settings-extensions-none = No extensions are installed, and none are listed yet.
settings-extensions-from = Install from a link or file
settings-extensions-from-input =
    .placeholder = https://…/extension.wasm
settings-extensions-install = Install
settings-extensions-choose = Choose file…
settings-extensions-from-note = Only install extensions from people you trust. An extension can only reach the sites you allow it to.
# $games is a list of game names.
extension-games = For { $games }
# $hosts is a list of sites, like "gamebanana.com and github.com".
extension-hosts = Reaches { $hosts }
extension-no-hosts = Doesn't go online
extension-replaces-builtin = Takes the place of the one built into Patchwork.
extension-homepage = Website
extension-state-off = Off
extension-state-restart = Loads when Patchwork restarts
extension-state-wants-hosts = Not loaded: it now wants to reach { $hosts } too
extension-state-not-loaded = Couldn't be loaded; see the warnings from when Patchwork opened
extension-from-registry = From Patchwork's list
extension-from-link = From { $from }
extension-from-file = From { $from }
# Read out for an extension's on/off switch.
extension-enabled = { $name } on
# $version is the newer version's number.
extension-update = Update to { $version }
extension-allow = Allow
extension-allow-title = Let { $name } reach more sites?
extension-ask-title = Install { $name }?
extension-ask-update-title = Update { $name }?
extension-ask-hosts = { $name } goes online to reach { $count ->
    [one] this site:
   *[other] these sites:
}
extension-ask-more-hosts = { $name } now wants to reach { $count ->
    [one] this site
   *[other] these sites
} too:
extension-ask-no-hosts = { $name } doesn't go online.
extension-ask-yes = Allow and install
extension-ask-yes-update = Allow and update
extension-installed = Installed { $name }. Restart Patchwork to load it.
extension-updated = Updated { $name }. Restart Patchwork to load it.
extension-file-title = Install an extension
extension-file-filter = Extensions
settings-daemon = Background
settings-daemon-intro = Keeps syncing and checking for updates after Patchwork closes.
settings-daemon-enabled = Work in the background
# Heading in Background over what it's done lately.
settings-daemon-lately = Lately
settings-daemon-uninstall = Uninstall
settings-daemon-restart = Restart
settings-daemon-install = Install
# Starts it when it's installed but not running.
settings-daemon-start = Start
# Stops it when it's running but not installed.
settings-daemon-stop = Stop
# A task's checkbox, for saying it was changed: "Undid the change to the “Sync” setting".
daemon-task-label = “{ $name }” setting
# What background sync is doing, after whether it's installed.
daemon-state-starting = It's starting.
daemon-state-running = It's busy with what's below.
daemon-state-paused = It's paused while Patchwork is open, and picks up again once it's closed.
daemon-state-waiting = It's waiting for Patchwork to close.
daemon-state-idle = It has nothing to do for now.
daemon-installed = Installed as { $service }, so it starts when you log in.
daemon-not-installed-running = Running, but not installed, so it won't start again when you log in.
daemon-not-installed = Not installed. Profiles only sync while Patchwork is open.
daemon-not-running = It isn't running right now.
daemon-outdated = It's running Patchwork { $running }, not { $version } like this app. Restart it to update it.
daemon-log = Everything it does is logged to { $path }
# Beside a task: it's running, or when it next runs.
daemon-task-running = running now
daemon-task-next = next { $time }
daemon-task-on = Turned on; it starts once Patchwork is closed
daemon-task-off = Turned off
daemon-notify-on = Notifications on
daemon-notify-off = Notifications off
daemon-off = Turned off; it won't do anything in the background
daemon-change-failed = Couldn't change that
daemon-starting = Starting…
daemon-started = Started background sync
daemon-start-failed = Couldn't start background sync
daemon-installing = Installing…
daemon-installed-now = Installed background sync; it takes over once Patchwork is closed
daemon-install-failed = Couldn't install background sync
daemon-restarting = Restarting…
daemon-restarted = Restarted background sync
daemon-restart-failed = Couldn't restart background sync
daemon-stopping = Stopping…
daemon-stopped = Stopped background sync
daemon-stop-failed = Couldn't stop background sync
# Offered after sharing or linking a profile.
daemon-offer = Patchwork only syncs while it's open. With background sync, changes still go back and forth, and others can still join, after you close it, whenever you're logged in.
daemon-offer-later = Not now
daemon-offer-install = Install background sync
daemon-offer-done = Background sync is installed; it takes over whenever Patchwork is closed. It's under Settings.
daemon-offer-installed = Installed background sync
daemon-offer-joined = Joined { $profile }
# In Activity, for what background sync did while Patchwork was closed.
daemon-missed-created = Arrived from another computer while Patchwork was closed
daemon-missed-changed = Updated by another computer while Patchwork was closed; deploy to apply the changes
daemon-missed-warned = Synced while Patchwork was closed
daemon-missed =
    { $count ->
        [one] Background sync brought a profile up to date while Patchwork was closed
       *[other] Background sync brought { $count } profiles up to date while Patchwork was closed
    }
settings-folders = Folders
settings-folders-intro = Where Patchwork keeps its own files. Each game's folders are in its own settings.
settings-appearance = Appearance
settings-language = Language
# What following the system comes to, like "System (English)".
settings-language-system = System ({ $language })
settings-language-note = Changing it reloads the window.
settings-theme = Theme
settings-mode = Mode
settings-mode-system = System
settings-mode-light = Light
settings-mode-dark = Dark
settings-density = Density
settings-density-normal = Normal
settings-density-compact = Compact
settings-density-note = Compact fits more mods on screen, with whichever theme you use.
settings-sidebar-picture = Game picture in the sidebar
settings-sidebar-picture-note = Shown in place of the game's name. The collapsed sidebar always shows it.
settings-zoom = Size
settings-zoom-90 = 90%
settings-zoom-100 = 100%
settings-zoom-110 = 110%
settings-zoom-125 = 125%
settings-zoom-150 = 150%
settings-zoom-note = Makes text and everything else bigger or smaller. Ctrl+Plus and Ctrl+Minus change it until Patchwork restarts.
settings-reduce-motion = Reduce motion
settings-reduce-motion-note = Also on when your system asks for it.
settings-swipe = Swiping back and forward
settings-swipe-natural = Like scrolling
settings-swipe-reversed = Reversed
settings-swipe-note = Swipe sideways with two fingers, or drag with the middle mouse button, to go back or forward. Like scrolling, back is to the left.
settings-tab-advanced = Advanced
settings-tab-layout = Layout
settings-tab-behaviour = Behaviour
settings-layout = Layout
settings-behaviour = Behaviour
settings-mods-view = Mods are shown as
settings-mods-view-note = The same as the buttons above a profile's mods.
settings-mods-order = Mods are in
settings-mods-order-note = The same as the buttons above a profile's mods. The two only differ once a mod has a priority.
settings-show-hidden = Show hidden mods in Add mods
settings-show-hidden-note = The same as the eye button in Add mods.
settings-games-sort = Sort games by
settings-sidebar-start = Sidebar on start
settings-sidebar-start-last = As you left it
settings-sidebar-start-open = Open
settings-sidebar-start-collapsed = Collapsed
settings-cards = Profile cards
settings-card-size = Card size
settings-card-size-normal = Normal
settings-card-size-compact = Compact
settings-card-size-large = Large
settings-card-parts = What a card shows
settings-card-parts-note = Untick what you don't need and drag the rest into the order you like. Cards are what a game with profiles of their own, like Minecraft, opens on; any game's name in the sidebar shows them.
settings-card-parts-pictures = Mods' pictures
settings-card-parts-runs_with = What it runs with
settings-card-parts-contents = How many mods
settings-card-parts-ready = Ready to play
settings-card-parts-played = Last played
settings-card-parts-play = Play button
settings-card-parts-move = Move { $part }: drag it, or press the arrow keys
settings-card-parts-reset = Back to the default
settings-preview = Preview
settings-card-preview-name = My profile
settings-card-preview-runs = fabric · 1.21.1
settings-confirm-remove = Ask before removing mods
settings-confirm-remove-note = When this is off, mods are removed straight away: Ctrl+Z puts them back. Removing a mod from a folder shared with other profiles or people always asks.
settings-search-enter = Enter in the game search opens the first game
settings-search-enter-note = Type a few letters of a game's name and press Enter to open it.
settings-advanced = Advanced
settings-advanced-show = Show advanced options
settings-updates = Updates
settings-check-update = Check for updates
settings-advanced-note = Shows settings that can change a lot about how games run, like how files are put in the game's folder and Wine's DLL overrides. One you've changed shows either way.
settings-game-themes = Game themes
settings-game-themes-on = Full: the game's own theme replaces yours
settings-game-themes-accent = Accent only: yours, in the game's color
settings-game-themes-off = Off: always yours
theme-options-reset = Back to the theme's defaults
theme-options = { $theme } options
# The sample of a theme in the picker, with a button on it.
theme-sample-play = Play
theme-default = Default
# A badge on a theme the user made.
theme-yours = yours
# A badge on a theme that has only a light or only a dark look.
theme-mode-only =
    { $mode ->
        [light] light only
        [dark] dark only
       *[other] { $mode } only
    }
theme-game-uses = While this game is open, it uses { $theme } instead.
theme-game-uses-default = While this game is open, it uses the default look instead.
theme-mode-note =
    { $mode ->
        [light] The theme in use ({ $theme }) only has a light look.
        [dark] The theme in use ({ $theme }) only has a dark look.
       *[other] The theme in use ({ $theme }) only has a { $mode } look.
    }
# A game's Theme: what Automatic comes to now, with the theme picked in
# Appearance ($usual).
theme-automatic = Automatic: { $theme }
theme-automatic-layer = Automatic: { $usual } with { $theme }
theme-automatic-accent = Automatic: { $usual } in the game's color
theme-yours-named = Your theme ({ $theme })
theme-game-own = This game's themes
theme-others = Other themes
theme-all = Themes
theme-missing = { $theme } (missing)
autosave-label-theme = theme
autosave-label-mode = mode
autosave-label-game-themes = game themes setting
autosave-label-reduce-motion = reduce motion setting
autosave-label-sidebar-picture = sidebar picture setting
autosave-label-swipe = swipe direction setting
autosave-label-density = density setting
autosave-label-zoom = size
autosave-label-mods-view = mods view
autosave-label-mods-order = mods order
autosave-label-show-hidden = hidden mods setting
autosave-label-games-sort = game order
autosave-label-sidebar-start = sidebar setting
autosave-label-card-size = card size
autosave-label-card-parts = what cards show
autosave-label-confirm-remove = remove confirmation setting
autosave-label-search-enter = game search setting
autosave-label-advanced = advanced options setting
autosave-label-theme-options = { $theme } options
autosave-label-theme-option = { $theme } { LOWER($option) }

## New profile

new-profile-title = New profile
new-profile-from =
    .aria-label = Start from
new-profile-empty = Empty
new-profile-empty-note = Add mods as you go.
new-profile-import = Import
new-profile-import-note = From a code, links or a file.
new-profile-join = Join
new-profile-join-note = One shared with you.
new-profile-import-label = Paste an r2modman code, a modpack link or a list of mod links
new-profile-choose-file = Choose a file…
new-profile-file-none = or a profile exported to a file
new-profile-join-label = Paste the ticket someone made with <b>Share…</b>
new-profile-join-ticket-note = Their Patchwork has to be open. The profile keeps the name it was shared with, and nothing deploys until you do.
new-profile-name-optional = optional
# Under the name box when importing; $profile is the name typed
new-profile-name-taken = There's already a profile called { $profile }. Importing will ask whether to update it or make a new one.
new-profile-create = Create
# Why a name can't be a profile's.
profile-name-empty = A profile needs a name
profile-name-slash = Names can't have a /
profile-name-long = Names can't be longer than { $max } characters
# What pasting something in the New profile box does.
new-profile-hint-ticket = Joins the profile shared with this ticket
new-profile-hint-code = Imports the r2modman profile with this code
new-profile-hint-links =
    { $count ->
        [one] Imports a profile with this mod
       *[other] Imports a profile with these { $count } mods
    }
new-profile-hint-empty = Creates an empty profile called { $name }
new-profile-part-ticket = That looks like part of a sync ticket
new-profile-only-links = Paste only links, separated by spaces or commas
# A name suggested for a game's next profile.
profile-numbered = Profile { $number }
new-profile-imported = Imported { $profile }; deploy it to install its mods
new-profile-title-game = New { $game } profile
new-profile-importing = Importing…
new-profile-import-nothing = Paste a code or links, or choose a file
new-profile-join-nothing = Paste the ticket you were sent
new-profile-name-placeholder = Name, or paste a code, links or ticket
new-profile-name = Name
new-profile-name-label = Profile name
new-profile-join-go = Join…
new-profile-import-go = Import…
new-profile-looking = Looking at the link…
new-profile-pack-found = { $pack } is a modpack, which says which version of the game it's for. Import asks which of its versions to get.
new-profile-import-pick-env = Pick what these mods are for below, then Import again.
new-profile-ask = Make a profile to add mods to
new-profile-name-shared = The name it was shared with
new-profile-submit-import = Import
new-profile-submit-join = Join
new-profile-joining = Joining…
new-profile-import-failed = Couldn't import the profile
# The version list in New profile while it's being looked up.
new-profile-env-looking = Looking up…
# In New profile's version list when it couldn't be looked up (offline):
# the profile picks one as it's made if it can, or its settings ask.
new-profile-env-later = Pick later
new-profile-env-other-placeholder = Type one

## Adding a mod from a link (addlink.js)

add-link-unknown = Not a link patchwork recognizes
add-link-from = Add the mod from { $site }
add-link-this = Add the mod from this link
add-link-looking-in-folder = Looking in the folder…
add-link-folder-empty = Nothing in it
add-link-looking-up = Looking up the link…
add-link-pick-file = Pick a file to add
add-link-adding = Adding…
add-link-added = Added { $mod }
# Beside a file in a mod's files.
add-link-not-mod = (probably not a mod)

## Asking what the user goes by, the first time they share a profile,
## join one or send settings over sync (askMyName() in sync.js)

my-name-title = What should people call you?
my-name-why-share = You're about to share a profile. Pick a name or nickname so the people you share it with know who you are.
my-name-why-join = You've joined a profile someone shared with you. Pick a name or nickname so they know who you are.
my-name-why-send = You're about to send settings. Pick a name or nickname so they know who they're from.
my-name-about = Friends you sync profiles with see it on the profile's Sync tab, in their list of who to send settings to, and on settings you send them. You can change it later in Settings → Sync.
my-name-submit = Continue
my-name-empty = Enter a name or nickname.
# Joining went ahead; only the name wasn't given.
my-name-skip = Later

## Sharing a profile

share-title = Share profile
share-who = Who it's synced with, and how they're connected, is on its <button data-l10n-name="sync">Sync</button> tab.
share-mode-write =
    .title = Everyone can add, remove and change mods, and every change goes to everyone
share-mode-write-label = With friends
share-mode-write-note = Everyone can change the mods.
share-mode-read =
    .title = Others get your mods and your changes; mods they add stay on their computer
share-mode-read-label = Read only
share-mode-read-note = They follow your changes.
share-computers-hint = Just for your own computers? Use <button data-l10n-name="computers">My computers</button>.
share-ticket-label = Send this ticket; they choose <b>New profile</b>, then <b>Join</b>, and paste it
share-leave = Stop syncing
share-submit = Create ticket
sync-updated = Updated by another computer; deploy to apply the changes
# Settings someone sent over sync arrived; Look at them in the profile's
# issues.
sync-received-settings = { $count ->
    [one] Someone sent you settings. Look at them in the profile's notices.
   *[other] Someone sent you settings, { $count } times. Look at them in the profile's notices.
}
sync-synced = Synced
# $id is the start of this computer's id.
sync-me = This computer is { $id }
tab-sync = Sync
sync-summary =
    { $count ->
        [0] Not synced with anyone yet
       *[other] { $online } of { $count } connected now
    }
sync-mode-change = Change
# What's synced, on a synced profile's Sync tab: a row for each kind of
# thing, and a column for each place it goes (everyone, or just the user).
sync-what = What's synced
sync-what-everyone =
    { $following ->
        [yes] Shared with you
       *[other] Everyone
    }
sync-what-everyone-title =
    { $following ->
        [yes] What whoever shares the profile gives everyone who follows it
       *[other] Goes to everyone the profile's synced with
    }
sync-what-mine = Just you
sync-what-mine-title =
    { $devices ->
        [yes] Your own mods and settings, on your linked computers, not on anyone else's
       *[other] Your own mods and settings, not on anyone else's. Link your computers to have them on all of them.
    }
sync-what-mods-row = Mods
sync-what-mods-title = A mod's menu can keep it just for you, or share it with everyone
sync-what-mods =
    { $count ->
        [one] { $count } mod
       *[other] { $count } mods
    }
# $folder is an optional folder's name.
sync-what-optional-row = { $folder } (optional)
sync-what-optional-title = Everyone gets this folder's mods, and turns them on for themselves
sync-what-optional-everyone =
    { $count ->
        [one] { $count } mod, off until turned on
       *[other] { $count } mods, off until turned on
    }
sync-what-optional-on = You have it on
sync-what-optional-off = You have it off
sync-what-file-open = Open its settings
sync-what-starting-row = Starting files
sync-what-starting-title = Files the profile started with, like a modpack's settings. What the game changes in them since stays on this computer.
sync-what-starting-everyone = As the profile got them
# Mods' settings, under What's synced: the config files whose settings
# the profile keeps in sync for everyone, by mod, saying what of each.
sync-settings = Mods' settings
sync-settings-intro =
    { $any ->
        [yes] { $devices ->
            [yes] Everyone has the profile's value for these. Every other setting you change is yours, on your computers.
           *[other] Everyone has the profile's value for these. Every other setting you change is yours.
        }
       *[other] { $devices ->
            [yes] Settings you change are yours, on your computers. To keep one the same for everyone, pick Keep in sync for everyone from its ⋯ in the mod's settings.
           *[other] Settings you change are yours. To keep one the same for everyone, pick Keep in sync for everyone from its ⋯ in the mod's settings.
        }
    }
sync-settings-intro-following = You follow this profile, so settings you change are yours, but for these, which everyone has the same.
# What of a config file is synced, joined into a list.
sync-settings-whole = The whole file
sync-settings-groups =
    { $count ->
        [one] { $count } group
       *[other] { $count } groups
    }
sync-settings-settings =
    { $count ->
        [one] { $count } setting
       *[other] { $count } settings
    }
# $what is the list above.
sync-settings-except = { $what }, except { $count }
# For config files that no mod is known to be for.
sync-settings-other = Other files
sync-mode-any = Connects directly where it can, through a relay where it can't.
sync-mode-direct = Connects directly only, never through a relay.
sync-mode-relay = Connects through relays only, so others don't see your IP address.
# What another computer is to a profile, in the list of who it's synced with.
sync-role-device = Your computer
sync-role-writer = Can change it
sync-role-follower = Follows it
sync-route-direct = Direct
# $relay is the relay server's address.
sync-route-relay = Through { $relay }
sync-route-relayed = Through a relay
sync-route-connecting = Connecting…
sync-offline = Not connected
# A round trip to the other computer; $ms is a number.
sync-latency = { $ms } ms
# $when is how long ago, like "3 hours ago".
sync-last-seen = seen { $when }
sync-just-now = just now
sync-never-seen = not seen yet
sync-reconnecting = Reconnecting…
# $mode is one of the sync-mode-* sentences.
sync-connect-saved = Saved. { $mode }
sync-no-peers = No one else yet; they appear here once they've joined.
sync-peer-name-placeholder = Give them a name
sync-peer-name-title = Names stay on this computer
# The name the person at another computer has given themselves, when it
# isn't the one the user gave it.
sync-peer-goes-by = goes by { $name }
# On the name box of a computer whose owner has given their name.
sync-peer-goes-by-title = They go by { $name }. A name you give them here stays on this computer.
sync-peer-name-label = Name for { $id }
sync-named = Named { $id } { $name }
sync-unnamed = Forgot the name of { $id }
sync-remove = Remove
sync-remove-title = Stop this computer syncing the profile with anyone. Everyone else moves to a new copy of it; whoever follows it needs a new ticket.
# Asked on the Remove button, to click again.
sync-remove-sure = Remove { $peer }?
sync-removing = Removing { $peer }; moving everyone else to a new copy…
sync-remove-failed = Couldn't remove { $peer }
# $told of the others were told; $waiting more will be later.
sync-removed =
    { $waiting ->
        [0] Removed { $peer }; told { $told } of the others
       *[other] Removed { $peer }; told { $told } of the others; { $waiting } more are told when they're next online with a computer syncing it
    }
sync-forget = Forget
sync-forget-title = Stop listing this computer here, for one that's gone for good. It's listed again if it's ever back online.
sync-forgot = Forgot { $peer }; it's listed again if it's back online
sync-forget-failed = Couldn't forget { $peer }
share-title-profile = Share { $profile }
share-following = You follow this profile, so you can only pass it on read only.
share-already = Already synced; a new ticket lets more people join.
share-sharing = Sharing { $profile }…
share-failed = Couldn't share { $profile }
share-note-write = Anyone with it can change this profile for good, so only send it to friends.
share-note-read = They get your changes, and only you can change what everyone gets.
share-keep-open = Sharing { $profile }; keep Patchwork open until they've joined
share-left = Stopped syncing { $profile }; it stays here as it is
join-waiting = Waiting for the other computer…
join-failed = Couldn't join the profile
join-fetching = Joined { $profile }; fetching its mods…
join-done = Joined { $profile }; deploy it to install its mods
join-done-warnings = Joined { $profile }, but not everything could be fetched; see Activity
computers-linking = Linking…
computers-link-failed = Couldn't link this computer
computers-keep-open = Keep Patchwork open until your other computer has linked
computers-paste-first = Paste the ticket from your other computer, or create one here to paste there.
computers-waiting = Waiting for your other computer…
computers-was-profile = That was a ticket for one shared profile, which has been joined; it's under its game
computers-unlinked = Unlinked; profiles synced so far stay synced until you stop each one
computers-linked =
    { $count ->
        [one] Linked to your other computers; 1 profile will appear as they arrive
       *[other] Linked to your other computers; { $count } profiles will appear as they arrive
    }
# After joining a profile someone shared.
daemon-offer-title = Joined

## Exporting a profile, and importing a pack

export-title = Export profile
export-format = Format
export-submit = Export
export-title-profile = Export { $profile }
# Exporting to a file, which asks where to save it.
export-save = Save…
export-exporting = Exporting { $profile }…
export-failed = Couldn't export { $profile }
export-saved = Exported { $profile } to { $path }
export-done = Exported { $profile } as { $format }
pack-version-title = Import a pack
pack-version-game-version = Game version
pack-version-loader = Loader
pack-version-channel = Channel
pack-version-channel-any = Any
pack-version-channel-beta = Releases and betas
pack-version-channel-release = Releases only
pack-version-version = Version
pack-version-search =
    .placeholder = Search
pack-version-list =
    .aria-label = Versions
pack-version-empty = No versions match these filters.
pack-version-import = Import
pack-version-title-pack = Import { $pack }
# How many of the pack's versions the filters show.
pack-version-count =
    { $count ->
        [one] 1 version
       *[other] { $count } versions
    }
pack-version-count-shown = { $shown } of { $count } versions
# A filter's choice, with how many versions have it.
pack-version-filter-choice = { $value } ({ $count })
other-folders-title = Add a folder from another profile

## Patchwork's folders

store-clean-title = Clean up mods' files
store-clean-note = This removes the files of mods that no profile has any more, and old versions of mods that were updated. Going back to an older deploy downloads what it needs again. Local mods and anything deployed are always kept.
# Removes the files.
store-clean-go = Remove
data-move-title = Move Patchwork's data
data-move-to = New folder
data-move-to-input =
    .aria-label = Where it goes
data-move-pick = Change…
data-move-conflicts = That folder already has things with the same names as Patchwork's, so it can't go there. Pick an empty folder, or move these out of the way first:
data-move-stop = Stop
data-move-restart = Restart Patchwork
data-move-go = Move and restart
# Each of Patchwork's folders, with what's in it.
app-folder-config = Settings
app-folder-config-about = Your games, themes and preferences
app-folder-data = Data
app-folder-data-about = Profiles, mods, backups
app-folder-store = Mod files
app-folder-store-about = Each mod's files, kept once
app-folder-profiles = Profiles
app-folder-profiles-about = Mod lists and lockfiles
app-folder-backups = Backups
app-folder-backups-about = Game files mods replaced
app-folder-cache = Cache
app-folder-cache-about = Downloads and lookups; safe to delete
# Titles of the folder pickers and dialogs for moving them.
data-move-pick-data = Where should Patchwork's data go?
data-move-pick-store = Where should the mods' files go?
data-move-title-store = Move mods' files
app-folders-home = PATCHWORK_HOME puts everything in { $path }.
app-folder-moved = (moved)
app-folder-not-made = Not made yet
app-folder-move-back = Move back
app-folder-move-back-title = Back to { $path }
app-folder-move = Move…
app-folder-clean = Clean up…
app-folder-copy-path = Copy path
store-clean-working = Working out what isn't used…
store-clean-nothing = Nothing to clean up: every mod's files are in use.
store-clean-found =
    { $count ->
        [one] { $size } isn't used, the files of 1 mod.
       *[other] { $size } isn't used, the files of { $count } mods.
    }
store-clean-go-size = Remove { $size }
store-clean-removing = Removing…
store-cleaned = Freed { $size }
data-move-working = Working out how much there is…
data-move-summary =
    { $files ->
        [one] Moves { $size } (1 file) from { $from }.
       *[other] Moves { $size } ({ $files } files) from { $from }.
    }
data-move-same-drive = It's on the same drive, so this is quick.
data-move-other-drive = It's on another drive, so everything is copied, which can take a while. The old folder is removed once Patchwork has restarted.
data-move-maybe-other-drive = If it's on another drive, everything is copied, which can take a while.
data-move-hard-links = Hard links can't reach another drive, so games set to deploy by hard link get copies from then on.
data-move-after = Deployed mods stay deployed. Syncing and background work stop while it moves, and Patchwork restarts afterwards.
data-move-starting = Starting…
data-move-stopped = Stopped. Everything is back where it was.
data-move-failed = { $error }. Everything is back where it was.
data-move-stopping = Stopping and putting things back…

## Deploying, undeploying and going back

# Confirming an undeploy.
plan-title = Undeploy
plan-undeploy = Undeploy
# Confirming an update of a profile's mods, with what it changes.
update-title = Update
update-update = Update
update-ignore = Ignore
    .title = Hide these updates until newer versions are out
revert-title = Revert changes
revert-revert = Revert
history-title = History
history-intro = Roll back to an earlier deploy.
history-unknown-time = Unknown time
# What changed in a deploy.
history-enabled = Enabled { $mod }
history-disabled = Disabled { $mod }
history-priority = { $mod } priority { $from } → { $to }
history-reordered = Reordered mods
# $list is an ordered list's name, like Plugins.
history-list = Rearranged { LOWER($list) }
# $ext is an extension, like minecraft, that keeps something of its own.
history-ext = Changed what { $ext } keeps
history-current = Current
history-roll-back = Roll back
history-oldest = Oldest kept
history-no-changes = No changes
history-number = #{ $number }
history-enabled-count = { $count } enabled
history-rolled-back = Rolled back to deploy #{ $number }; deploy to apply it
history-none = { $profile } hasn't been deployed yet.
capture-title = Capture tool output
capture-name-label = Keep them in the mod
# An example name for the mod.
capture-name =
    .placeholder = DynDOLOD output
capture-name-note = Taken out of the game folder and deployed from this mod.
capture-submit = Capture and deploy
capture-looking = Looking for what tools wrote…
capture-found =
    { $count ->
        [one] Tools have written 1 file into the game's folder since { $profile } was deployed.
       *[other] Tools have written { $count } files into the game's folder since { $profile } was deployed.
    }
capture-nothing = Nothing new in the game's folder since { $profile } was deployed. Run the tool, then capture what it made.
# $files are the game's own files.
capture-changed =
    { $count ->
        [one] The game's own file was changed, and can't be kept as a mod: { $files }
       *[other] The game's own files were changed, and can't be kept as a mod: { $files }
    }
# A file the tool wrote that's also another mod's.
capture-replaces = (replaces { $mod }'s)
# $new is yes when it made a new mod.
capture-done =
    { $deployed ->
        [yes] { $new ->
            [yes] { $count ->
                [one] Captured 1 file into the new mod { $mod } and deployed it
               *[other] Captured { $count } files into the new mod { $mod } and deployed it
            }
           *[no] { $count ->
                [one] Captured 1 file into { $mod } and deployed it
               *[other] Captured { $count } files into { $mod } and deployed it
            }
        }
       *[no] { $new ->
            [yes] { $count ->
                [one] Captured 1 file into the new mod { $mod }; deploy to put it back
               *[other] Captured { $count } files into the new mod { $mod }; deploy to put them back
            }
           *[no] { $count ->
                [one] Captured 1 file into { $mod }; deploy to put it back
               *[other] Captured { $count } files into { $mod }; deploy to put them back
            }
        }
    }
deploy-checking = Checking deployed files…
deploy-planning = Working out what to deploy…
deploy-before-play = Deploying before playing…
# Mods only while playing from Patchwork: the game's closed, so its mods came back out.
play-undeployed = { $game } closed, so its mods were taken back out
play-undeploy-failed = Couldn't take { $game }'s mods back out after playing: { $error }
deploy-stopped = Deploy stopped partway; deploy again to finish it, or undeploy to take it back out
deploy-cancelled = Deploy cancelled; nothing in the game was changed
# $changes files changed, leaving $files in the game.
deploy-done =
    { $changes ->
        [one] { $files ->
            [one] Deployed 1 change, 1 file in place
           *[other] Deployed 1 change, { $files } files in place
        }
       *[other] { $files ->
            [one] Deployed { $changes } changes, 1 file in place
           *[other] Deployed { $changes } changes, { $files } files in place
        }
    }
deploy-nothing =
    { $files ->
        [one] Nothing to deploy; 1 file already in place
       *[other] Nothing to deploy; { $files } files already in place
    }
undeploy-planning = Working out what to undeploy…
undeploy-summary =
    { $files ->
        [one] Remove 1 file patchwork put in { $game }'s folder and put back any of the game's own files it replaced? Your profiles stay as they are.
       *[other] Remove { $files } files patchwork put in { $game }'s folder and put back any of the game's own files they replaced? Your profiles stay as they are.
    }
undeploy-running = Undeploying…
undeploy-stopped = Undeploy stopped partway; undeploy again to finish it
undeploy-done = Undeployed everything from { $game }
# Under a fix that undeploys, before the files it takes out.
undeploy-preview =
    { $files ->
        [one] It takes out 1 file:
       *[other] It takes out { $files } files:
    }
# A file the undeploy puts back from its backup.
plan-op-backup = ~ { $path } (backing up original)
revert-summary = Undo every change made to { $profile } since it was last deployed?
reverted = Reverted to the last deploy
update-checking = Checking for updates…
update-checking-mod = Checking for updates to { $mod }…
update-check-failed =
    { $count ->
        [one] Couldn't check 1 mod for updates
       *[other] Couldn't check { $count } mods for updates
    }
update-up-to-date = Everything's up to date
update-mod-up-to-date = { $mod } is already up to date
update-updating = Updating { $mod }…
update-updating-many = Updating { $count } mods…
update-nothing = Nothing needed updating after all
# After updating: the mod, or how many, and $extra more that they need.
# $queued is how many of those picked wait on downloads from the browser.
update-done =
    { $extra ->
        [0] Updated { $mod } to { $version }
       *[other] Updated { $mod } to { $version }, and { $extra } more they need
    }{ $queued ->
        [0] {""}
        [one] ; 1 more is queued, and downloaded from its page when you deploy
       *[other] ; { $queued } more are queued, and downloaded from their pages when you deploy
    }; deploy to apply
update-done-many =
    { $extra ->
        [0] Updated { $count } mods
       *[other] Updated { $count } mods, and { $extra } more they need
    }{ $queued ->
        [0] {""}
        [one] ; 1 more is queued, and downloaded from its page when you deploy
       *[other] ; { $queued } more are queued, and downloaded from their pages when you deploy
    }; deploy to apply
update-queued =
    { $count ->
        [one] Update queued; its file is downloaded from its page when you deploy
       *[other] { $count } updates queued; their files are downloaded from their pages when you deploy
    }
update-downloading-queued = Downloading the queued updates…
update-queued-done = Queued updates done; deploy to apply
# A version that's not known.
update-no-version = (no version)
update-new = (new)
# The Update button in the dialog, when only some are ticked.
update-some = Update { $count }
update-ignore-some = Ignore { $count }
# After ignoring updates in the Update dialog.
update-ignored = { $count ->
    [one] Ignored the update to { $mod } until a newer version is out
   *[other] Ignored { $count } updates until newer versions are out
}
# In the Update dialog, after a version the user ignored before.
update-was-ignored = (ignored)
update-title-mod = Update { $mod }?
update-title-many = Update { $count } mods?
update-summary-one = Here's what's changed. Nothing changes in the game until you deploy.
update-summary-many = Here's what's changed in each. Untick any to leave as they are; nothing changes in the game until you deploy.
update-check-failed-mod = Couldn't check { $mod }
update-mod-label = Update { $mod }
# In the Update dialog, the folded group with the dependencies' updates.
update-deps = { $count ->
    [one] 1 dependency
   *[other] { $count } dependencies
}
update-deps-label = Update the dependencies
update-changelog-failed = Couldn't get the changelog: { $error }
update-no-changelog = No changelog for these versions.
update-mod-page = See the mod's page
# The Update button in the profile's header.
update-button =
    { $count ->
        [0] Update all mods that are set to Auto
        [one] Update 1 mod set to Auto
       *[other] Update { $count } mods set to Auto
    }
update-button-queued =
    { $count ->
        [one] Download the queued update from its page
       *[other] Download the { $count } queued updates from their pages
    }
# What a long-running command is doing, in the status bar.
event-resolving = Resolving { $name }…
event-downloading = Downloading { $name }…
event-building = Building { $step }…
event-removing = Removing { $path }
event-deploying = Deploying { $path }

## A mod: removing, editing, their versions and choices

remove-title = Remove mod
remove-remove = Remove
game-versions-works-with = Works with
game-versions-input =
    .title = Versions or ranges, separated by commas
game-versions-reset = Use what its source says
game-versions-title-mod = Game versions for { $mod }
# $versions are versions or ranges, as "1.5.97 or 1.6.*".
game-versions-source = Its source says it works with { $versions }.
game-versions-source-overridden = Its source says it works with { $versions }. The profile says otherwise.
game-versions-no-source = Its source doesn't say which versions it works with.
game-versions-saved = { $mod } works with { $versions }
game-versions-cleared = { $mod } goes by what its source says about game versions
edit-mod-reset = Reset all
    .title = Go back to what the mod's source says for everything
edit-mod-title = Edit { $mod }
# The Kind picker: what the mod's source says it is, or nothing.
edit-mod-kind = Kind
edit-mod-kind-source = { $kind } (its source says)
edit-mod-kind-files = Go by its files
edit-mod-kind-help = Says where its files go.
edit-mod-kind-about = { $kind }: { $description }.
edit-mod-channel = Channel
edit-mod-channel-profile = { $channel } (the profile's)
edit-mod-channel-reset-title = Follow the profile's channel
edit-mod-channel-help =
    { $channel ->
        [release] Updates move it to only full releases. Mods only say if they're betas or alphas on some sites, like Modrinth and GitHub.
        [beta] Updates move it to betas and full releases. Mods only say if they're betas or alphas on some sites, like Modrinth and GitHub.
        [alpha] Updates move it to alphas, betas and full releases. Mods only say if they're betas or alphas on some sites, like Modrinth and GitHub.
       *[other] Updates move it to what its source picks. Mods only say if they're betas or alphas on some sites, like Modrinth and GitHub.
    }
edit-mod-saved = Saved changes to { $mod }
# Update channels.
channel-release = Release
channel-beta = Beta
channel-alpha = Alpha
# A field that's been changed from what its source says.
edit-field-changed = Changed
edit-field-reset = Reset
edit-field-clear = Clear
edit-field-reset-mod-title = Go back to what the mod's source says
edit-field-reset-game-title = Go back to what the game's definition says
edit-field-picture-placeholder = A link, or choose a picture on this computer
edit-field-list-placeholder = Separate several with commas
edit-field-choose = Choose…
# A color field's own color, rather than the source's.
edit-field-custom = Custom
edit-field-color-code = { $field } code
edit-field-picture-failed = Can't show it
edit-field-no-picture = No picture
edit-field-pictures = Pictures
conflicts-title = Conflicts
# Other mods that share files with one: named when there are one or two.
conflicts-mods =
    { $named ->
        [yes] { $mods }
       *[no] { $count } mods
    }
conflicts-files =
    { $count ->
        [one] 1 file
       *[other] { $count } files
    }
# The mark's tooltip, a line each way: "Overwritten by SMIM (48 files)".
conflicts-overwritten-by = Overwritten by { $mods } ({ $files })
conflicts-overwrites = Overwrites { $mods } ({ $files })
conflicts-title-mod = { $mod }: shared files
conflicts-overwritten-by-heading = Overwritten by
conflicts-overwritten-by-note = Their copies are used. Move { $mod } below them to use its own.
conflicts-overwrites-heading = Overwrites
conflicts-overwrites-note = { $mod }'s copies are used, since it's below them.
conflicts-identical =
    { $count ->
        [one] 1 other shared file is identical in every mod, so it doesn't matter which copy is used.
       *[other] { $count } other shared files are identical in every mod, so it doesn't matter which copy is used.
    }
requirements-title = Requirements
# A mark on a mod whose page lists mods ($mods) without saying whether
# they're required.
requirements-mark = { $count } maybe needed
requirements-mark-title =
    { $count ->
        [one] Its page lists { $mods } without saying whether it's required. Click to add or ignore it.
       *[other] Its page lists { $mods } without saying whether they're required. Click to add or ignore them.
    }
requirements-optional = optional
requirements-maybe = may be required
requirements-have = ✓ in the profile
# The profile has it under another name.
requirements-have-as = ✓ as { $mod }
requirements-ignored = ignored
requirements-missing = not in the profile
requirements-add = Add
requirements-add-title = Add { $mod } to the list
requirements-ignore = Ignore
requirements-ignore-title = Stop pointing it out, because you've got it some other way or don't want it
requirements-unignore = Unignore
requirements-unignore-title = Point it out again while it's missing
requirements-title-mod = What { $mod } lists
requirements-intro-unsure = Its page lists the ones marked “may be required” without saying whether they really are, so they weren't installed with it.
requirements-intro-optional = Optional ones weren't installed either.
requirements-intro-left-out = Ones marked “left out” are listed as required, but you said it was by mistake, so it goes without them.
requirements-intro = Add the ones you want, and ignore the rest so they aren't pointed out.
requirements-adding = Adding { $mod }…
requirements-added = Added { $mod } to the list
requirements-left-out = required, left out
requirements-put-back = Put back
requirements-put-back-title = Install it with { $mod } again
requirements-putting-back = { $mod }: putting { $requirement } back…
requirements-put-back-done = { $mod }: { $requirement } is installed with it again
# $need is the id the game knows a mod by, like irons_lib, which the mod's
# own files say it needs and the user said it doesn't
requirements-not-needed = needed by its files, you said it isn't
requirements-needed-again = Point it out again
requirements-needed-again-title = Say again that { $mod } needs { $need } while it isn't in the profile
requirements-needed-again-done = { $mod }: pointing out { $need } again
requirements-intro-not-needed = Ones marked “you said it isn't” are what its own files say it needs, which you said the game has some other way.
requirements-now-ignored = { $mod }: ignoring { $requirement }
requirements-now-unignored = { $mod }: pointing out { $requirement } again
requirements-notice = { $mod } may need { $mods }
requirements-review = Review
requirements-review-title = Add or ignore them
options-title = Options
options-filter =
    .placeholder = Filter settings
    .aria-label = Filter settings
# Which of a config file's settings are shown.
options-show-label = Show
options-show-all = All
options-show-changed = Changed
options-show-synced = Synced
# The button for a setting's, a group's or a config file's menu.
options-more = ⋯
    .title = More
    .aria-label = More
options-more-title = More
# On a synced profile, a setting that everyone has the profile's value for.
options-synced = ⟳ Synced
options-synced-title = Everyone has the profile's value for this.
options-synced-followed-title = Everyone has the profile's value for this, and only whoever shares the profile can change it.
options-synced-yours-kept = Yours ({ $value }) is kept for if it stops being synced.
# A setting the user has a value of their own for.
options-out-of-sync = ⟳ ⚠ Out of sync
# $yours is what the game changed it to here, $everyone the profile's value
options-out-of-sync-title = You changed this to { $yours } in game, but it's synced, so everyone has { $everyone }. Deploying puts { $everyone } back here.
options-in-game-share = Change it for everyone
options-in-game-put-back = Put it back
config-in-game-shared = Everyone has your { $name } now.
options-mine = ● Yours
options-mine-from = ● Yours, from { $set }
# One that isn't synced, though its group or file is.
options-mine-except = ● Yours (not synced)
options-mine-title =
    { $devices ->
        [yes] Only you have this, on your computers, over what the profile has.
       *[other] Only you have this, over what the profile has.
    }
# In a setting's, group's or file's menu. $name is its name.
options-sync-keep = Keep in sync for everyone
options-sync-stop = Stop syncing
options-sync-keep-group = Keep all of { $name } in sync for everyone
options-sync-stop-group = Stop syncing anything in { $name }
options-sync-keep-file = Keep all of { $name } in sync for everyone
options-sync-stop-file = Stop syncing anything in { $name }
config-now-synced = { $name } is now kept in sync for everyone
options-reset-profile = Reset to profile default ({ $value })
options-reset-mod = Reset to mod default ({ $value })
options-reset-mod-everyone = Reset to mod default for everyone ({ $value })
# For a setting whose file doesn't say its default: what the mod wrote in it
# when patchwork first saw it, which might not be the default.
options-reset-first = Reset to what the mod first wrote ({ $value })
options-reset-first-everyone = Reset to what the mod first wrote, for everyone ({ $value })
options-make-default = Make this the profile's default
options-make-default-group = Make your settings in { $name } the profile's defaults
options-make-default-file = Make your settings in { $name } the profile's defaults
config-made-default = Made your { $name } the profile's default for everyone who hasn't changed it
config-sync-stopped = { $name } is no longer synced; everyone's own values are used again
# In a setting's, group's or file's menu: adds it to the settings to send.
options-send = Send to someone…
options-send-group = Send all of { $name } to someone…
options-send-file = Send all of { $name } to someone…
# The tray at the bottom of the options dialog, of settings to send.
send-tray = { $count ->
    [one] Sending 1 setting
   *[other] Sending { $count } settings
}
options-tray-send = Send…
options-tray-clear = Clear
    .title = Send none of them
send-added = { $count ->
    [one] 1 setting to send. Add more from other settings' ⋯, then Send.
   *[other] { $count } settings to send. Add more from other settings' ⋯, then Send.
}

## Sending settings to someone, and taking settings sent (send.js)

send-title = Send settings
send-intro = Whoever you send them to gets them as their own settings, to change as they like. Nothing ties them to yours afterwards.
send-note-label = Note (optional)
send-count = { $count ->
    [0] Nothing ticked to send.
    [one] Sending 1 setting.
   *[other] Sending { $count } settings.
}
send-clear = Send none
send-copy = Copy as code
send-submit = Send
send-to-label = Send to
# Over sync, to everyone syncing the profile.
send-to-everyone = Everyone on { $profile }
# A follower's: to whoever can change the profile, to sync for everyone.
send-to-owners = Whoever shares { $profile }, as a suggestion
# Someone who hasn't given a name, by how many computers they have.
send-to-someone = { $count ->
    [one] Someone
   *[other] Someone ({ $count } computers)
}
send-to-code = Anyone else: copy as code
send-style-label = Code style
send-style-plain = Letters and digits
send-style-emoji = Emoji (40% shorter)
send-style-compact = Chinese characters (57% shorter)
send-style-hint = Shorter codes look odd, and some apps count each emoji or Chinese character as two. Anyone with this version of Patchwork can read any style.
send-sent = { $count ->
    [one] Sent 1 setting. It reaches them when they're online.
   *[other] Sent { $count } settings. They reach them when they're online.
}
send-copied = { $count ->
    [one] Copied a code for 1 setting. Send it to whoever you like; pasting it into Patchwork takes it.
   *[other] Copied a code for { $count } settings. Send it to whoever you like; pasting it into Patchwork takes them.
}
send-mine-none = You haven't changed any of { $mod }'s settings, so there's nothing to send.
# A setting in a group, where the group's name says more.
sent-setting-in = { $group } › { $setting }
take-title = Settings sent to you
take-paste-intro = Paste the code you were sent.
take-code =
    .placeholder = pw-settings:…
    .aria-label = Settings code
take-no-profile = Open the profile to take the settings into, then paste the code again.
take-from = From { $from }
take-from-someone = From someone you sync { $profile } with
take-suggestion = { $from } suggests these for everyone on { $profile }.
take-suggestion-someone = Someone who follows { $profile } suggests these for everyone on it.
take-everyone = Keep in sync for everyone
take-dismiss = Dismiss
take-dismissed = Put the settings away.
take-intro = Tick the settings to take into { $profile }.
# When the sender had another version of the mod.
take-version = Sent from { $mod } { $theirs }; you have { $here }
take-missing-file = This profile doesn't have this file, so its settings can't be taken. Its mod may not be in the profile, or the game hasn't made the file yet.
take-same = You have this already
take-synced = Synced in this profile, so everyone has the profile's
take-missing = Your version doesn't have this setting
take-unfit = Doesn't fit here: { $problem }
# What you have now, and what was sent.
take-change = { $yours } → { $theirs }
take-nothing = None of these settings can be taken here.
take-nothing-same = You have all of these settings already.
take-submit = { $count ->
    [0] Take
    [one] Take 1 setting
   *[other] Take { $count } settings
}
take-done-everyone = { $count ->
    [0] None of the settings were different from the profile's.
    [one] Synced 1 setting for everyone. Deploy to use it.
   *[other] Synced { $count } settings for everyone. Deploy to use them.
}
take-done = { $count ->
    [0] None of the settings were different from yours.
    [one] Took 1 setting. Deploy to use it.
   *[other] Took { $count } settings. Deploy to use them.
}
options-reset = Use defaults
    .title = Forget the options picked, and deploy with the defaults
options-back = Back
options-next = Next
# How many of a group's choices can be picked.
options-rule-exactly-one = Pick one
options-rule-at-most-one = Pick one or none
options-rule-at-least-one = Pick at least one
options-rule-all = All of these are picked
options-rule-any = Pick any
# A badge on a choice.
options-state-required = Required
options-state-recommended = Recommended
options-state-not-usable = Can't be used
options-state-could-be-usable = Might not work
options-loading = Loading…
# The dialog's title: a mod's name and what its choices are called, like
# its Options or Installer.
options-mod-title = { $mod } { LOWER($title) }
# Along with the name the choices give the mod, if that's something else.
options-mod-title-named = { $mod } { LOWER($title) }: { $name }
config-title = { $file } settings
config-title-from = { $file } settings (from { $mod })
options-step = Step { $step } of { $steps }: { $page }
options-none = There aren't any options to pick.
options-no-match = No settings match.
options-until-saved = Until you save, deploys use the defaults.
options-save = Save
options-undo-all = Undo all changes
options-reset-title = Forget the options picked, and deploy with the defaults
options-reset-personal-title = Forget your own settings in this file, going back to what the profile has
options-reset-set-title = Forget the settings { $set } changes in this file, for every profile that includes it
options-reset-sets-title = Forget the settings this profile changes in this file, keeping its shared folders'
options-reset-config-title = Forget the settings changed in this file, and deploy it as it is
options-none-picked = None
# Beside a folded group: how many of its settings are changed.
options-changed-count = { $count } changed
# Where a setting's value comes from, when it isn't the profile's own.
options-from-set = From { $set }
options-over-set = Changed here, over { $set }
# A preset that isn't one of them, as the settings are.
options-custom = Custom
options-opacity = Opacity
options-no-description = No description.
options-default = Default: { $value }
options-defaults = Mod default: { $mod } · Profile: { $profile }
options-first-default = As the mod first wrote it: { $value }
options-first-defaults = As the mod first wrote it: { $mod } · Profile: { $profile }
options-profile-default = Profile default: { $value }
options-on = On
options-off = Off
options-saved = Saved { $mod }'s { LOWER($title) } options
config-saved = Saved { $file }'s settings; deploy to apply them
config-saved-in = Saved { $file }'s settings in { $set }; deploy to apply them
options-reset-done = { $mod } is back to the default { LOWER($title) } options
config-reset-done = { $file } is back to its own settings
game-log-title = Game log
game-log-all = Everything it printed
game-log-crash = Open crash report
game-log-open = Open log file
changelog-title = Changelog
changelog-none = { $mod } doesn't have a changelog here.
changelog-title-mod = { $mod } changelog
changelog-loading = Loading…
changelog-expand-all = Expand all
changelog-collapse-all = Collapse all
# Adding mods from files on this computer, or dropped on the window.
add-file-busy = Still adding the last files
add-file-adding = Adding…
add-file-adding-of = Adding { $done } of { $count }…
add-file-failed = Couldn't add { $files }
add-file-added = Added { $mod }
add-file-added-many = Added { $count } mods
add-file-title = Add mods from files
add-file-drop = Drop to add as mods
add-file-drop-folder = Drop to add to { $folder }
# A right-click menu on a link, or on text that's picked.
menu-open-link = Open link in your browser
menu-copy-link = Copy link
menu-copied = Copied
# The color picker.
color-hue = Hue
color-pick = Pick a color
# A mod's handle for dragging it.
drag-title = Drag to move in the load order. Mods further down win when two change the same file, unless they have different priorities.
drag-label = Move { $mod }
drag-moved = Moved { $mod }
drag-moved-many =
    { $count ->
        [one] Moved 1 mod
       *[other] Moved { $count } mods
    }

## Updating Patchwork

self-update-title = Update Patchwork
self-update-manual = This copy wasn't installed by Patchwork's installer, so it can't update itself. Update it the way you installed it, or download the new version.
self-update-command =
    .aria-label = The command that updates Patchwork
self-update-later = Not now
self-update-download = Open download page
self-update-install = Update and restart
self-update-checking = Checking for updates…
self-update-check-failed = Couldn't check for updates: { $error }
self-update-up-to-date = Patchwork { $version } is up to date
self-update-available = Patchwork { $version } is available
self-update-summary = Patchwork { $latest } is out. You have { $current }.
# $manager is a package manager, like Flatpak or Homebrew.
self-update-managed = Patchwork was installed with { $manager }, so update it there. New versions can take a little while to reach it.
self-update-downloading-of = Downloading { $done } of { $total }
self-update-downloading = Downloading { $done }
self-update-installing = Installing; Patchwork will restart when it's done
self-update-progress = Updating Patchwork: { $progress }
self-update-updating = Updating…
self-update-starting = Starting download…
self-update-failed = Couldn't update Patchwork: { $error }
self-update-cancelled = Update cancelled

## Settings that save as they change, with undo (autosave.js)

autosave-undo = Undo
autosave-redo = Redo
# $label is what was changed, as a sentence has it (see autosave-field and
# the autosave-label- messages), like "install folder".
autosave-saved = Saved the { $label }
autosave-save-failed = Couldn't save the { $label }
autosave-undid = Undid the change to the { $label }
autosave-redid = Redid the change to the { $label }
autosave-undo-failed = Couldn't undo that
autosave-redo-failed = Couldn't redo that
autosave-undo-title = Undo the change to the { $label } (Ctrl+Z)
autosave-redo-title = Redo the change to the { $label } (Ctrl+Shift+Z)
autosave-nothing-to-undo = Nothing to undo
autosave-nothing-to-redo = Nothing to redo
# Flashes by Close on each save.
autosave-flash = Saved ✓
# A field's label, as the messages above put it in a sentence.
autosave-field = { LOWER($label) }
# A field with nothing to call it.
autosave-setting = setting
# Fields whose labels don't read well in those sentences.
autosave-label-channel = channel
autosave-label-keep = keeping it up to date
autosave-label-starting-files = starting files
autosave-label-instance = folder it deploys to
autosave-label-link = way files are put in the game folder
autosave-label-launch = way Play starts the game
autosave-label-runner = runner
autosave-label-play-only = mods only while playing from Patchwork
autosave-label-exe = executable
autosave-label-dll-overrides = Wine DLL overrides


## Text the app itself (not the window's scripts) puts together

# A game's been started. $via is how: through Steam, directly, or with
# Proton, Wine, a runner the game defines ($runner) or Java.
launch-started = { $via ->
    [steam] Started { $name } through Steam
    [proton] Started { $name } with Proton
    [wine] Started { $name } with Wine
    [runner] Started { $name } with { $runner }
    [java] Started { $name } with Java
   *[direct] Started { $name }
}
# $dlls are the DLLs whose overrides were just set in the game's Wine prefix
launch-started-overrides = { $via ->
    [steam] Started { $name } through Steam, after setting Wine's overrides for { $dlls }
    [proton] Started { $name } with Proton, after setting Wine's overrides for { $dlls }
    [wine] Started { $name } with Wine, after setting Wine's overrides for { $dlls }
    [runner] Started { $name } with { $runner }, after setting Wine's overrides for { $dlls }
    [java] Started { $name } with Java, after setting Wine's overrides for { $dlls }
   *[direct] Started { $name }, after setting Wine's overrides for { $dlls }
}
# $started is one of the two messages above
launch-no-steam = { $started }; Steam doesn't look to be running, and the game may need it
launch-exit-code = exit code { $code }
game-added-path-failed = { $game } was added, but its install folder couldn't be set: { $error }
game-not-set-up = { $game } hasn't been set up
deploy-failed-partway = deploy failed partway; what was done is recorded and can be undeployed: { $error }
undeploy-nothing-waiting = there's no undeploy waiting to be applied
vanilla-instance = { $profile } has its own instance, so there's nothing to undeploy to start the game without mods
vanilla-deployed = mods are still deployed to the game; undeploy them first to start it without mods
link-unknown = patchwork doesn't know what { $link } is for
needs-download = { $count ->
    [one] 1 mod has to be downloaded from the browser first (see Activity); patchwork carries on once it's here
   *[other] { $count } mods have to be downloaded from the browser first (see Activity); patchwork carries on once they're here
}
# $name is the mod a fix added; $error why it couldn't be downloaded
add-needed-not-locked = Added { $name }, but it couldn't be downloaded: { $error }
undeploy-stopped-partway = undeploy stopped partway; undeploy again to finish it
cli-cant-install = this copy of patchwork can't install its command-line tool
cli-installed = Installed the patchwork command at { $path }
cli-installed-not-on-path = Installed the patchwork command at { $path }; add { $folder } to your PATH to use it
cli-move-to-applications = move Patchwork to Applications first, then try again
cli-install-failed = couldn't install the patchwork command: { $error }
# Fetching mods' details from their sources failed for some. $doing is
# what was being fetched, and $first what went wrong with the first.
details-failed = { $doing ->
    [versions] { $count ->
        [one] Couldn't check for new versions of 1 mod; { $first }
       *[other] Couldn't check for new versions of { $count } mods; { $first }
    }
   *[summary] { $count ->
        [one] Couldn't get the details of 1 mod; { $first }
       *[other] Couldn't get the details of { $count } mods; { $first }
    }
}
language-unavailable = patchwork can't be shown in { $tag } yet
links-windows-elsewhere = Windows still sends nxm:// links somewhere else. Pick Patchwork for them under Settings > Apps > Default apps > Choose defaults by link type.
# Linux: $list is the file that says which app opens which links, $mime
# the kind of link, and $file Patchwork's entry for opening them.
links-nix = { $list } is managed by Nix (home-manager, most likely), so Patchwork can't change it. Add this to your home-manager configuration instead: xdg.mimeApps.defaultApplications."{ $mime }" = "{ $file }";
links-unwritable = { $list } can't be changed, so Patchwork can't set { $mime } to { $file } there.
links-xdg-mime-missing = Couldn't run xdg-mime to set { $mime } to { $file }: { $error }
links-xdg-mime-failed = xdg-mime couldn't set { $mime } to { $file }: { $error }
links-elsewhere = Registered, but the system still sends { $scheme }:// links elsewhere. Your desktop may keep its own default; set { $mime } to { $file } in its settings.
folder-no-install = { $game } has no install folder set
folder-no-prefix = patchwork hasn't found the game's Wine prefix
# Showing a mod's files on disk, before it's been put in the game.
mod-files-not-deployed = { $name } isn't in the game yet. Its files are put there when you play or deploy the profile.
move-wait-for-deploy = wait for the deploy to finish first
# $names are what's in both the folder being moved and where it's going
move-conflicts = { $to } already has { $names }, which the folder being moved has too
update-underway = patchwork is updating
update-busy = patchwork is busy (deploying or downloading); update once that's finished
extension-nothing-prepared = `{ $id }` wasn't ready to install; try installing it again
extensions-restart-busy = patchwork is busy (deploying or downloading); restart once that's finished
update-not-installed = this copy of patchwork wasn't installed from one of its installers; update it the way you installed it
sync-moved = the profile moved to a new document; another computer syncing it hands that over when you're both online, unless you were removed or only follow it, in which case you need a new ticket
sync-failed = sync failed: { $error }
# Local mods that another computer has, which haven't come across
sync-files-missing = { $count ->
    [one] { $names } didn't arrive; turn on a PC that has it and open Patchwork there, then try again
   *[other] { $names } didn't arrive; turn on a PC that has them and open Patchwork there, then try again
}
undo-too-old = That change is too old to undo now

## Switching a profile to another game version or mod loader (envswitch.js)

switch-title = Switch { $profile }?
# One line per thing that changes, like "Minecraft version: 1.20.1 → 1.21.4".
switch-axis = { $axis }: { $from } → { $to }
switch-not-picked = Auto
switch-checking = Checking which mods fit…
switch-same = { $count ->
    [one] One mod stays as it is.
   *[other] { $count } mods stay as they are.
}
switch-kept = { $count ->
    [one] One mod is on another computer, so it can't be checked here; it stays as it is.
   *[other] { $count } mods are on another computer, so they can't be checked here; they stay as they are.
}
switch-moves = { $count ->
    [one] One mod moves to a version that fits
   *[other] { $count } mods move to versions that fit
}
switch-unfit-heading = Nothing fits these
switch-unfit-hint = Mods turned off stay in the profile, to turn back on once they fit.
switch-pinned = Pinned to { $version }, which doesn't fit
switch-pinned-latest = Pinned to { $version }, which doesn't fit; { $latest } does
switch-mod-action = What to do with { $mod }
switch-action-disable = Turn off
switch-action-off = Leave off
switch-action-remove = Remove
switch-action-unpin = Use { $version }
switch-action-replace = Replace with { $mod }
switch-replacement = <a data-l10n-name="link">{ $mod }</a> goes by the same name and fits.
switch-replacement-version = <a data-l10n-name="link">{ $mod }</a> goes by the same name and fits, at { $version }.
switch-chosen = <a data-l10n-name="link">{ $mod }</a> fits.
switch-chosen-version = <a data-l10n-name="link">{ $mod }</a> fits, at { $version }.
switch-action-choose = Choose another mod…
switch-choose-search-label = Search for a mod to use instead of { $mod }
switch-choose-search = Search
switch-choose-close = Close
switch-choose-searching = Searching…
switch-choose-none = Nothing found.
switch-choose-use = Use
switch-choose-checking = Checking…
switch-added = Brings in { $mods }.
switch-dropped = No longer needs { $mods }.
switch-synced = This profile is synced, so it switches on every computer it's on. Switch a copy to keep this one as it is.
switch-copy = Switch a copy
switch-switch = Switch
switch-switching = Switching { $profile }…
switch-update-title = Update { $profile } for the new version of the game?
switch-game-version = Game version: { $from } → { $to }
switch-synced-update = This profile is synced, so its mods are updated on every computer it's on.
switch-update = Update mods
switch-updating = Updating { $profile }'s mods…
switch-done = Switched { $profile }
switch-copied = Made { $name } from { $profile } and switched it
# $folders are folder names, like "saves", joined as a list
switch-backup = Copy { $folders } into patchwork's backups first
switch-backing-up = Backing up { $folders }…
# $path is the folder they were copied to
switch-backed-up = Backed up { $folders } to { $path }

## F5 (refreshkey.js)

refresh-busy = Refreshing…
refresh-done = Refreshed
refresh-settings-typing = Not refreshed: something you typed here isn't saved yet. Press Enter to save it, then refresh.
