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

## Sidebar: the game's profiles

sidebar-profiles =
    .aria-label = Profiles
sidebar-new-profile-button =
    .title = Make, import or join a profile
sidebar-new-profile = New profile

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

## Status bar

status-downloads =
    .aria-label = Downloads
status-ready = Ready
status-undo = Undo
status-activity = Activity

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
settings-daemon = Background
settings-daemon-intro = Keeps syncing and checking for updates after Patchwork closes.
# Headings in Background: its settings, then what it's done lately.
settings-daemon-settings = Settings
settings-daemon-enabled = Work in the background
settings-daemon-lately = Lately
settings-daemon-uninstall = Uninstall
settings-daemon-restart = Restart
settings-daemon-install = Install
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
