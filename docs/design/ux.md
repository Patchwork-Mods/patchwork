# UX: one model for every game

Status (2026-12-01): steps 1 (the Settings tab), 2 (kind tabs, Add on
each), 3 (the profile overview) and 4 (Play deploys) of "Order of work"
are built; the rest is a proposal. Where it names a screen, field or file, that's how things
are today. Where what gets
built differs from this, the notes under each step say so, and those
notes win.

## The problem

The GUI started as r2modman's layout made a bit roomier: pick a game,
land in a profile, see its mods. That suits games where a profile is a
different set of mods on one install of the game. It suits Minecraft
less well, where a profile is close to an install of its own, with its
own game version, mod loader, Java, account and worlds, and holds things
that aren't mods (resource packs, shader packs).

Each new game has added what it needed where there was room: a cog
that's hidden for most games, a Plugins tab, an Add mods tab, a dialog
for this and a dialog for that (34 of them). Each was reasonable on its
own, but there's no shared answer to "where does this go?", so the app
doesn't hang together and the next game makes it worse.

This doc is that shared answer: a few nouns, a few verbs, and a rule
for where things live. Every screen should be explainable with them, and
anything a game needs that isn't should come from registry data or an
extension, not a special case in the GUI.

## Nouns

- **Game**: something patchwork can mod, from `registry/games/`.
- **Profile**: the thing you play. A set of mods, plus what the game is
  set up with for it (`[env]` choices like the mod loader, an instance,
  a runner). The unit everything else hangs off.
- **Mod**: anything added to a profile from a source. Every mod has a
  **kind** (`[kinds]` in the game's TOML: `mod`, `resourcepack`,
  `shader`, ...). Games that don't declare kinds have one, "Mod".
- **List**: an order the user picks for things *inside* mods, like
  Bethesda plugins or BG3's load order (`OrderedList`). Not a kind: a
  plugin isn't added from a source, it comes with a mod.
- **Config**: settings files the game or mods read (`tab-config`).
- **Source**: where mods come from (Thunderstore, Modrinth, Nexus, a
  link, a file).

Kinds and lists are the two things easiest to mix up, so they're kept
apart on purpose: a kind is *what you add*, a list is *how what you
added is arranged*.

## Two weights of profile

A **light** profile is a variant: same install, different mods.
Switching between them is cheap and they look much alike. Most games.

A **heavy** profile owns an install: it has its own folder (an
instance), its own game version and loader, maybe its own Java and
account. Profiles of one game can be very different from each other.
Minecraft today; maybe Bethesda games if they get stock-game instances.

The weight comes from the game's data. `[instances] default = true` is
already the signal; a game could also say so outright (`profiles =
"heavy"`) if that turns out to be wrong for some game.

What changes with weight:

| | Light | Heavy |
|---|---|---|
| Opening the game | the last profile, as now | a **profile overview** |
| Sidebar | profile names | profile names plus a summary line (`fabric · 1.21.1`); none on the overview |
| Profile settings | rarely needed, can be tucked away | a tab of the profile, always there |
| Play | one button in the header | also on each card of the overview |

The **profile overview** is a grid of cards, one per profile: name,
picture, the summary line (`setupSummary` in `setup.js`), mod counts by
kind, last played, and Play. Clicking a card opens the profile. It's the
same view for every game; light games just don't land on it. They can
still reach it by clicking the game's name above the profiles.

## The profile page

One layout for every game:

```
Profile name   summary line                    [Update] [▶ Play ▾]
Mods | Resource packs | Shader packs | Plugins | Config | Settings
───────────────────────────────────────────────────────────────────
[search / filter]                                     [+ Add]
  rows...                                         │ details panel
```

**Tabs**, in this order:

1. One per **kind** the game lists apart, in the order of its `tabs`
   (`tabs = ["mod", "resourcepack", "shader"]`). A game without `tabs`
   gets one tab, "Mods". Mods of kinds not in `tabs` (`instance`,
   "Instance files"), or of no kind, show on the first tab.
2. One per **list** (Plugins, Load order).
3. **Config**, if the game has config files.
4. **Settings**: the profile's own settings (what's in
   `#profile-settings-dialog` now: env choices, instance, runner), plus
   rename, duplicate, share, export, delete. For every game; light games
   just have less on it.

**Add** is a button on each kind's tab, not a tab of its own. It opens
the search (today's `#tab-browse`) over the list, filtered to that kind
(Modrinth's `project_type`, a Thunderstore category, ...), and closes
back to the list. Pasting a link or dropping a file works from any tab
and works out the kind as now. Searches carry the tab's kind
(`SearchQuery::kinds`), and each source maps it to its own filter:
Modrinth's project types are the kind ids already.

**Details panel**: clicking a row opens it on the right, beside the
list, instead of a dialog: description, versions, files, conflicts,
requirements, options, edit. It's what the card sheet in `details.js`
already starts to be. The list stays visible and the arrow keys move
through it with the panel following.

## Where things live

| Use | For | Examples |
|---|---|---|
| **Page** (a whole view, or a tab) | things you go to, stay in, and come back to | profile overview, profile tabs, app settings, game settings, activity, history |
| **Panel** (beside the list) | looking at or changing *one* thing while the list stays in view | mod details, conflicts, requirements, options, edit mod, game versions |
| **Dialog** | a question that needs an answer before going on, or a short one-off form | confirm delete, name a profile or folder, sign in, update confirmation, blockers |
| **Menu** | less common ways to do a verb | Deploy ▾, Play ▾, right-click menus |

Rules of thumb: if it saves as you go (autosave), it isn't a dialog. If
you'd want to look at the list while using it, it's a panel. If you'd
come back to it, it's a page.

How today's dialogs sort out (first pass):

- **To pages**: `settings-dialog`, `game-settings-dialog`,
  `profile-settings-dialog` (→ Settings tab), `downloads-dialog` (now
  part of Activity), `history-dialog`, `share-dialog`, `export-dialog`,
  `game-log-dialog`, `changelog-dialog`.
- **To the details panel**: `edit-mod-dialog`, `game-versions-dialog`,
  `conflicts-dialog`, `requirements-dialog`, `options-dialog` (when it's
  a mod's options; a FOMOD installer run while adding can stay a dialog).
- **Stay dialogs**: `plan-dialog`, `update-dialog`, `revert-dialog`,
  `remove-dialog`, `delete-profile-dialog`, `profile-name-dialog`,
  `folder-name-dialog`, `sign-in-dialog`, `blocker-dialog`,
  `self-update-dialog`, `daemon-offer-dialog`,
  `store-clean-dialog`, `data-move-dialog`, `new-profile-dialog`
  (making, importing or joining a profile; it took over `import-dialog`
  and `join-dialog`),
  `other-folders-dialog`, `capture-dialog`, `game-dialog`.
- **Decided**: `warnings-dialog`, `missed-dialog` and `downloads-dialog`
  became one Activity page; see [activity.md](activity.md).

## Verbs

Each verb looks and works the same everywhere it shows up.

| Verb | How |
|---|---|
| Add | `+ Add` on a kind's tab; paste a link or drop a file anywhere |
| Remove | Delete key, row menu, details panel; confirms only for many |
| Turn on/off | the row's checkbox, for mods, folders and list items alike |
| Reorder | drag, or the priority chip; the same in kinds and lists |
| Update | the header's Update; per mod in the row and panel |
| Play | the header's Play; Play on overview cards |
| Share | Settings tab → Share; right-click a profile |
| Undo | Ctrl+Z, for everything that saves as it's made |

**Deploying is part of Play.** Play deploys first if what's deployed is
out of date, then starts the game. Deploy moves into Play's menu (with
Check files, Capture, Undeploy, History), and the header shows a small
"not deployed yet" mark when the profile differs from what's deployed.
The mark is itself a Deploy button, for people who use patchwork only to
put mods in place and start the game from Steam: it shows exactly when
there's something to deploy and takes no room otherwise. Whether Play or
Deploy is your main button is about how you use patchwork, not about the
game, so if the mark isn't enough, the next step is a user setting (with
a per-game override), not registry data.

## What data decides

The GUI knows the model above and nothing about particular games. From
the registry and extensions it gets:

- profile weight (`[instances]`, or `profiles = ...`)
- kinds and their names (`[kinds]`), and which are tabs, in what order
  (`tabs`)
- lists (`OrderedList`), config files, profile settings (`[env]`,
  runners), accounts

If a game needs something this can't say, that's a gap in the model to
fix here, not a special case to add to the GUI.

## Decided

- **Kind tabs, not one list with a kind filter** (2026-12-01).
- **The overview is the landing view for heavy profiles only**; light
  ones open the last profile as before (2026-12-01).
- **No details panel beside the list** (2026-12-02): tried, and mod
  details stay in the row and card instead. The "Details panel" section
  and the panel column of "Where things live" are superseded by this.

## Open questions

- **Do folders cross kinds?** A folder of "the shaders setup" might want
  Iris (a mod) and a shader pack together. Probably yes: a folder shows
  in each tab with just the mods of that kind.
- **Worlds, screenshots, logs** for heavy profiles: tabs of their own,
  or things in Settings? They aren't added from sources, so they aren't
  kinds. Maybe a "Files" tab for heavy profiles.
- **The profile overview needs another pass** (2026-12-01): after round
  2 the user called it fine for now but due a rework later; what's off
  isn't pinned down yet.
- **The header is cramped in Minecraft** (seen 2026-12-01, after steps
  1-2): kind tabs plus Config and Settings fill the strip. Steps 3-4
  should ease it (Deploy into Play's menu); look again after those
  before changing anything just for this.
- **Where Browse goes when no profile is open**: the "Add mods without a
  profile" path (`profilestart.js`) needs a home once Add isn't a tab.

## Order of work

1. Settings tab: move `#profile-settings-dialog` into a tab, shown for
   every game. Small, and it settles the tab strip's shape.
   *Built: `#tab-settings` (setup.js), with Rename, Duplicate, Export,
   Share and Delete above the old dialog's fields. The cog is gone.
   autosave.js drives a section as well as a dialog.*
2. Kind tabs + per-tab Add, with Minecraft as the test: `tab` and
   source filters on `[kinds]`, then `#tab-browse` opened from a tab.
   *Built differently: the game's `tabs` list, not a `tab` flag per kind
   (the registry merges TOML tables, which loses the kinds' order), and
   `SearchQuery::kinds` in place of per-source filters in `[kinds]`; only
   Modrinth uses it so far (`patchwork search --kind`). Kind tabs share
   `#tab-mods` (kinds.js); Add is `#mods-add`, and `#tab-browse` has
   `#browse-back`. Files added on a kind tab other than the first are
   said to be that kind. Links pasted there aren't yet. The Add mods tab
   is left only for games with no profile.*
3. Profile overview for heavy profiles.
   *Built: `#profile-overview` (overview.js) in place of the header and
   tabs, with no profile open while it shows. Heavy is `own_folders`
   (`[instances] default`) for now. Cards have no picture yet (profiles
   don't have one), and counts follow the kind tabs. Last played is
   `played` in `<data>/state.toml`, set when the GUI or CLI starts the
   game. The card's Play opens the profile and presses its Play. The
   sidebar's summary line is shown for heavy games only.
   Round 2, after the first cut felt off: the overview hides the sidebar
   (it only repeated the cards) and has its own All games and game
   settings buttons, and a last card for New profile/Import/Join. Cards
   kept at their narrow width (the user's call), and gained the first
   six mod pictures with "+N", and a ready line (problems, deployed,
   changed since deployed) from `profile_cards`, asked for only while
   the overview shows.*
4. Play deploys; Deploy into Play's menu.
   *Built: Play already deployed first. For games with launch options
   (`deploysOnPlay` in deploy.js) `#deploy-split` is hidden and its menu's
   items move, ids and all, into Play's menu under a new Deploy item
   (`#deploy-only`); `#deploy-mark` by the profile's name says "Not
   deployed" or "Changes not deployed". Games without launch options keep
   Deploy as it was. Round 2: hiding Deploy in Play's menu buried it for
   people who start the game from Steam, so `#deploy-mark` is a button
   ("Changes not deployed · Deploy") that deploys without playing. The
   `[ui] primary` idea is dropped; a user setting for the main button
   is the fallback if the mark proves too easy to miss.*
5. Details panel, moving the per-mod dialogs into it one at a time.
   *Dropped (2026-12-02): a panel beside the list was built and the user
   didn't like it. Mod details stay in the row and card as they are; the
   per-mod dialogs stay dialogs for now.*
6. The remaining dialog → page moves.
   *Started (2026-12-02) with `settings-dialog` and
   `game-settings-dialog`: still `<dialog>`s (their ids are theme API),
   but with `class="settings page"` autosave.js shows them without being
   modal, over everything but the status bar, with the rest made inert.
   ← Back at the top replaces Close at the bottom, and "Saved ✓" moves
   by the undo buttons; Escape and the mouse's back button (nav.js)
   close them. Not seen running yet.*
   *Merged (2026-12-13) into one Settings page, `#settings-dialog`
   (settingspage.js): a nav on the left with a part for Patchwork, the
   game and the open profile, each a `.settings-scope` with its own form
   and undo history. The profile's Settings tab is gone (its form is the
   profile part), and `#game-settings-dialog` with it. The gears and
   Ctrl+, open it where the user is.*

Each step is usable on its own. `ui/index.html` ids are public API for
themes, so where one goes away its replacement is noted in the changelog.
