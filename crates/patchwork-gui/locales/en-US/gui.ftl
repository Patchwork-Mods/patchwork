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
page-back =
    .title = Back (Esc)
page-back-label = Back
back-to-games =
    .title = All games
back-to-games-label = All games
game-settings-button =
    .title = Game settings
    .aria-label = Game settings

## Games: the first screen, every game

games-intro = Pick a game to manage its profiles and mods.
games-install-cli = Install command-line tool
    .title = Put the patchwork command on your PATH, to use Patchwork from a terminal
games-find = Find games
    .title = Look for games in Steam, GOG and Epic, and check the ones set up are still there
games-settings = Settings
    .title = Accounts for where mods come from, and linking your computers
games-self-update-button =
    .title = Check for a newer version of Patchwork
games-self-update = Check for updates
games-update-mark =
    .aria-label = An update is available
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
games-not-installed = Not installed
games-no-match = No games match “{ $query }”.
games-add = Add a game
games-add-note = Set up one patchwork doesn't know yet
games-missing = Folder missing
games-missing-title = Not found at { $path }
games-added-by-you = Added by you
games-customized = Customized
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

## Sidebar: the game's profiles

sidebar-profiles =
    .aria-label = Profiles
sidebar-new-profile-button =
    .title = Make, import or join a profile
sidebar-new-profile = New profile
sidebar-game-title =
    .title = All of { $game }'s profiles
sidebar-following = Following someone's profile; mods you add stay on this computer
sidebar-synced = Synced with your other computers or friends
sidebar-no-profiles = No profiles yet.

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
profile-state-deployed = Deployed
profile-state-deployed-title = What's in the game is this profile as it is now
profile-state-other = { $profile } is deployed
profile-state-another = Another profile is deployed
profile-state-other-title =
    Deploying this one takes the other's mods out first{ $play ->
        [yes] ; Play deploys it first
       *[no] {""}
    }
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
mods-filter-hide = Hide mods tagged:
mods-filter = Filter
    .title = Move mods with some tags, like libraries, out of the way
mods-new-folder = Add folder
    .title = Group mods in a folder, to keep them together and turn them on or off at once; or use a folder from another of the game's profiles
mods-selection-actions = Actions
mods-selection-clear = Clear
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
mods-filter-summary =
    { $count ->
        [0] Filter
       *[other] Filter ({ $count })
    }
mods-hidden-summary =
    { $off ->
        [0] Hidden ({ $count })
       *[other] Hidden ({ $count }) · { $off } disabled
    }
mods-issue-title =
    { $messages }
    Click to see what to do
mods-follow-title = Follow: get a notification when a new version is out
mods-followed-title = You follow it, so you're told when a new version is out. Click to stop.
mods-follow-label = Follow { $mod }
mods-unfollowed = Stopped following { $mod }
# $reason is why no notification would come, like the background service being off.
mods-followed-unheard = Following { $mod }, but nothing will tell you yet: { $reason } (Settings → Background)
mods-followed = Following { $mod }; you'll get a notification when a new version is out
mods-open-page = Open its page: { $url }
mods-author-page = The author's mods: { $url }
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
mods-remove = Remove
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
mods-menu-version = Version
mods-menu-latest = Latest
mods-menu-latest-is = Latest ({ $version })
mods-menu-edit = Edit…
mods-menu-settings = Settings
# One of a mod's settings pages, like its config, which opens a dialog.
mods-menu-opens = { $label }…
mods-menu-folder = Folder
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
mods-version-unavailable = { $version } (unavailable)
mods-pinning = Pinning { $mod } to { $version }…
mods-unpinning = Unpinning { $mod }…
mods-pinned = Pinned { $mod } to { $version }
mods-unpinned = { $mod } follows the latest version
# A newer version of a mod.
mods-update-title = Click to update to { $version }
mods-update-available = { $version } available
mods-update-pinned-title = Pinned to { $current }; click to pin to { $version } instead
mods-update-dismiss-label = Dismiss { $version }
mods-update-dismiss-title = Stop pointing out { $version }; only a newer version will be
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
deps-needed-by = Needed by { $mods }
deps-unneeded = Nothing needs it any more
deps-replaced-by = Replaced by { $mod }
deps-stop-replacing = Stop replacing
deps-stop-replacing-title = Have the mods that need it use { $mod } again
deps-add = Add to list
deps-add-title = Add it to the main list, so you can pick its version or turn it off
deps-replace = Replace with
deps-replace-title = Use a mod from the list in its place, like a fork of it
deps-replacing = Replacing { $dependency } with { $mod }…
deps-replaced = { $mod } stands in for { $dependency }
deps-restoring = Bringing back { $dependency }…
deps-restored = Mods that need { $dependency } use it again
deps-adding = Adding { $mod }…
deps-added = Added { $mod } to the list
# Removing mods, in a dialog that asks first.
remove-summary = Remove { $mod } from { $profile }? Its files leave the game on the next deploy.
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

## A profile's ordered lists, like plugins

# For mods not downloaded yet, so the list can show what's in them.
list-lock = Download them

## A profile's config files

config-intro = Settings changed here are kept in the profile and applied when you deploy. Settings changed in game are kept too.
config-filter =
    .placeholder = Filter config files
config-empty = No config files yet. Mods often make theirs the first time the game starts with them.

## Add mods

browse-search =
    .title = Searches every source ticked below, or adds a mod from a link
    .placeholder = Search mods or paste a link
    .aria-label = Search for mods, or add one from a link
browse-sources =
    .aria-label = Sources to search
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

## A profile's settings, and its menu in the sidebar

profile-settings-autosave = Changes save as they're made.
profile-settings-profile = Profile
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
profile-settings-game-note = Changing these finds the version of each mod that suits them, which can mean downloading.
profile-settings-instance = Deploy location
profile-settings-instance-label = Deploy to
profile-settings-instance-on = A folder of its own
profile-settings-instance-off = The game's folder
profile-settings-open = Open
    .title = Open the profile's own folder
profile-settings-instance-note = Only on this computer. Undeploy first to change this while it's deployed.
# Replaced by what runs the game, like Proton.
profile-settings-runner = Starting it
profile-settings-runner-note = Only on this computer, and only for this profile. Left empty, it's what the game's settings say.
profile-rename = Rename…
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
profile-deleted = Deleted { $profile }
profile-rename-title = Rename { $profile }
profile-rename-submit = Rename
profile-renamed = Renamed { $profile } to { $name }
profile-duplicate-title = Duplicate { $profile }
profile-duplicate-submit = Duplicate
profile-duplicated = Copied { $profile } to { $name }
# A duplicate's name, and if that's taken, the next ones tried.
profile-copy-name = { $profile } (copy)
profile-copy-name-n = { $profile } (copy { $n })

## Status bar

status-downloads =
    .aria-label = Downloads
status-ready = Ready
status-undo = Undo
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
activity-browser-downloads = Download from the browser
activity-browser-downloads-hint = Their site only lets you start these downloads yourself.
activity-browser-step-open = <b>Open page</b> → click <b>Mod Manager Download</b>
activity-browser-step-choose = or <b>Choose file…</b> you downloaded
activity-downloading = Downloading
activity-recent = Recent
activity-filter =
    .aria-label = Show
activity-filter-all = All
activity-filter-failed = Failed
activity-clear = Clear
    .title = Forget everything listed here; downloaded mods stay downloaded
activity-empty = Nothing's happened yet. Deploys, syncs, downloads, and anything that goes wrong show up here.

## Add a game

new-game-title = Add a game
new-game-id = Id
new-game-id-hint = used in profile names and file names
new-game-install = Install folder
new-game-install-hint = optional; can be set later
new-game-sources = Where its mods come from
new-game-thunderstore = Thunderstore community
new-game-thunderstore-hint = from thunderstore.io/c/<b>community</b>/
new-game-nexus = Nexus Mods game
new-game-nexus-hint = from nexusmods.com/<b>game</b>/
new-game-sources-hint = Local files and URLs work for every game.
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

game-settings-title = Game settings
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
game-settings-roots = Other folders
    .title = Folders outside the game's own that Patchwork puts a few files in
game-settings-prefix = Wine prefix
    .title = Where a Windows game keeps its files when it runs through Proton or Wine
game-settings-open-prefix = Open
    .title = Open the Wine prefix
game-settings-theme = Theme
game-settings-accounts-hint = Accounts for sources like Nexus Mods are in <button data-l10n-name="settings">Settings</button>.
game-settings-title-game = { $game } settings
game-settings-env = Installed: { $summary }
game-settings-path-empty = The install folder can't be empty.
# The first choice of how files go in the game folder, with what that is.
game-settings-link-default = Default ({ $link })
game-settings-launch-default = The game's default
game-settings-runner-automatic = Automatic
game-settings-runner-automatic-is = Automatic ({ $runner })
game-settings-runner-unavailable = { $runner } (unavailable)
game-settings-runner-automatic-note = Patchwork uses the first runner that can start the game.
game-settings-runner-none = Nothing can start the game right now.
# A folder outside the game's, like its saves: what goes in it.
game-settings-root-for = for { $kinds }
game-settings-found = Found automatically: { $path }
game-settings-not-found = Not found
game-settings-root-found =
    { $prefix ->
        [yes] Found in the Wine prefix: { $path }
       *[no] Found: { $path }
    }
game-settings-root-open-title = Open the { $root } folder

## Settings

settings-tab-appearance = Appearance
settings-title = Settings
settings-tab-accounts = Accounts
settings-tab-computers = My computers
settings-tab-daemon = Background
settings-tab-folders = Folders
settings-links = Links from the browser
settings-links-intro = So Nexus Mods' <b>Mod Manager Download</b> buttons send their downloads to Patchwork, it has to be the program your system opens <code>nxm://</code> links with.
settings-links-handle = Use Patchwork for these links
settings-computers = My computers
settings-computers-intro = Link the computers you play on so they all have the same profiles.
settings-computers-about-everywhere = Every profile on a linked computer shows up on the others, including ones you make later.
settings-computers-about-changes = When you change a profile on one computer, the others get the change the next time Patchwork (or background sync) is running on both.
settings-computers-about-shared = Profiles you've shared with friends, or joined from them, are included.
settings-computers-linked = This computer is linked to your others.
settings-computers-others = Your other computers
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
# A source's setting, for saying it was changed: "Saved the Nexus Mods API key".
settings-source-setting-label = { $source } { LOWER($label) }
settings-daemon = Background
settings-daemon-intro = Keeps syncing and checking for updates after Patchwork closes.
# Headings in Background: its settings, then what it's done lately.
settings-daemon-settings = Settings
settings-daemon-enabled = Work in the background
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
settings-reduce-motion = Reduce motion
settings-reduce-motion-note = Also on when your system asks for it.
settings-game-themes = Game themes
settings-game-themes-on = Full: the game's own theme replaces yours
settings-game-themes-accent = Accent only: yours, in the game's color
settings-game-themes-off = Off: always yours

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
new-profile-import-label = Paste an r2modman code or a list of mod links
new-profile-choose-file = Choose a file…
new-profile-file-none = or a profile exported to a file
new-profile-join-label = Paste the ticket someone made with <b>Share…</b>
new-profile-join-ticket-note = Their Patchwork has to be open. The profile keeps the name it was shared with, and nothing deploys until you do.
new-profile-name-optional = optional
new-profile-replace = Update the profile if it's already here, rather than failing
new-profile-create = Create

## Sharing a profile

share-title = Share profile
share-peers = Computers that can change it
share-peers-hint = name them to tell them apart; names stay on this computer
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

## Deploying, undeploying and going back

# Confirming an undeploy.
plan-title = Undeploy
plan-undeploy = Undeploy
# Confirming an update of a profile's mods, with what it changes.
update-title = Update
update-update = Update
revert-title = Revert changes
revert-revert = Revert
history-title = History
history-intro = Roll back to an earlier deploy.
capture-title = Capture tool output
capture-name-label = Keep them in the mod
# An example name for the mod.
capture-name =
    .placeholder = DynDOLOD output
capture-name-note = Taken out of the game folder and deployed from this mod.
capture-submit = Capture and deploy

## A mod: removing, editing, their versions and choices

remove-title = Remove mod
remove-remove = Remove
game-versions-works-with = Works with
game-versions-input =
    .title = Versions or ranges, separated by commas
game-versions-reset = Use what its source says
edit-mod-reset = Reset all
    .title = Go back to what the mod's source says for everything
conflicts-title = Conflicts
requirements-title = Requirements
options-title = Options
options-filter =
    .placeholder = Filter settings
    .aria-label = Filter settings
options-save-to = Save changes in
options-reset = Use defaults
    .title = Forget the options picked, and deploy with the defaults
options-back = Back
options-next = Next
game-log-title = Game log
game-log-all = Everything it printed
game-log-crash = Open crash report
game-log-open = Open log file
changelog-title = Changelog

## Updating Patchwork

self-update-title = Update Patchwork
self-update-manual = This copy wasn't installed by Patchwork's installer, so it can't update itself. Update it the way you installed it, or download the new version.
self-update-command =
    .aria-label = The command that updates Patchwork
self-update-later = Not now
self-update-download = Open download page
self-update-install = Update and restart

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
autosave-label-instance = folder it deploys to
autosave-label-link = way files are put in the game folder
autosave-label-launch = way Play starts the game
autosave-label-runner = runner
