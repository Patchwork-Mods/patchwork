# Syncing and sending mods' settings

Status (2026-12-12): steps 1 (core rules, precedence, pinning, schema,
CLI), 2 (saving by state, the dialog's rows and menus, the Sync tab
read-out), 3 (in game), 4 (profile defaults), 5 (mods' defaults
from first sight), 6 (sending as a code) and 7 (sending over sync) of
the order of work are built; step 7 hasn't been tried in the running GUI
yet.

## The problem

A synced profile has several controls for where a mod's settings go, and
they overlap:

1. The options dialog's **Save changes in** (`#options-save-to`,
   `core::patchwork::config::SaveTo`): this profile (for everyone), each
   shared folder the profile includes, or just you. It's picked per edit,
   per file.
2. The Sync tab's **Mods' settings**: an Everyone / Just you switch per
   mod, which only says where settings changed *in game* go
   (`Personal::sharing`, used by `read_back_config`). Switching it to
   Everyone can ask to move your own settings over.
3. A **global default** for in-game changes (`in-game-settings` in
   `app.toml`, `personal::in_game`), for mods with no switch picked.
4. **Following** a profile makes everything you change yours, so 1–3 mean
   something different there.
5. **Shared folders** carry settings too (a set's `config`), so they show
   up in 1 as places to save.

1 and 2 can disagree about the same file. And since the personal layer
wins over the profile's settings, "everyone" never makes a setting match:
anyone can still have their own. That's the opposite of what's needed for
settings that change how the game plays.

What people want to do is simpler:

- **Keep a setting in sync**: "ProperSave's *Save on stage start* changes
  the game, so everyone has it the same."
- **Send settings once**: "I like this config, try it." The other person
  gets them as their own, and nothing ties them to the sender afterwards.

## The model

Every setting is addressed as file → group → setting id, as the options
form already does (`Field::id` in its group, in a `Dest`).

### A setting's state: synced or yours

On a synced profile, each setting is either:

- **⟳ Synced**: everyone has the profile's value. Your own value for it
  is ignored, and the row is read-only for whoever can't change the
  profile (followers).
- **● Yours** (the default): what you change is yours. It goes to your
  personal layer and your linked computers, whether you change it in the
  dialog or in game.

So there's no longer a question of where an edit goes: it follows from
the setting's state, which the row shows.

Syncing can be set on a **setting**, a **group** or a **whole file**,
with exceptions underneath ("ProperSave.cfg is synced, except
*Auto-load*"). A mod's menu offers *Sync all its settings*, which adds a
rule for each of its files. Rules over a group or file are kept as rules,
not expanded into a setting each, so settings a mod update adds are
covered, and the profile doesn't fill up with hundreds of entries.

Not synced profiles have no states: everything you change is the
profile's, as today, and nothing here is shown but the defaults and
sending.

### A setting's value: mod default → profile default → yours, synced over all

| Layer | Example | Who it applies to |
|---|---|---|
| The mod's default | 12 | everyone, unless something below changes it |
| The profile's default | 8 | everyone who hasn't changed it themselves |
| Yours | 16 | you, on your computers |
| Synced | the profile's value | everyone, over yours |

- The **profile's default** is a value that keeps following the profile:
  if whoever can change the profile makes it 6, everyone who hasn't set
  their own gets 6, and those who have keep theirs. It's what the
  profile's `config` is today, so nothing new is stored for it.
- A **synced setting is a profile value that yours doesn't override.**
  Its value is the same profile `config` entry; the rule only says the
  personal layer is skipped for it. So syncing needs no second copy of
  values, and *Change for everyone* on a synced setting and *Make this
  the profile's default* on another both write the profile's `config`.
- **Syncing pins a value.** Syncing a setting writes its current value
  (yours, as you see it) into the profile's `config`, even when that's the
  mod's default, so everyone ends up with what you saw. Syncing a group
  or file pins every setting in it. A setting added later under a rule,
  with no value pinned, is at the mod's default; where that isn't known
  the Sync tab says so (see "Checking").
- Your own values for synced settings are kept, not deleted, so they come
  back if the setting stops being synced. The row says so.
- **Shared folders**: settings in a set the profile includes for
  everyone are under the profile's defaults, as now; a set in your
  personal layer counts as yours. The dialog no longer offers a set as a
  place to save. See open questions.

### The mod's own default

`Field::default` (core's options.rs) is the mod's default where the file
says it: BepInEx configs (`# Default value:`), shader packs, and plain
INI/JSON/TOML files only where a comment says `default:`. Most Minecraft
mod configs say nothing.

To cover more, patchwork keeps a copy of a config file the **first time
it sees it**, before any edit of patchwork's or anyone's, in the store,
keyed by the mod, its version and the file. Many mods write their config
on first run with everything at its default, so that copy's values serve
as defaults where the file names none. They might not be (the file could
have been edited before patchwork saw it), so they're labelled "As the
mod first wrote it", not "Mod default".

## In the options dialog

Each setting's row:

```
  Save on stage start     [✓]                     ⟳ Synced
  Auto-load               [ ]                     ● Yours        ⋯
  Max saves               [ 5     ]                              ⋯
```

- The **indicator** is the setting's state, when it isn't plain: ⟳ Synced
  (click: who synced it, *Stop syncing*), ● Yours (you've changed it), or
  nothing. An exception inside a synced file shows as ● Yours (not
  synced). A synced setting this computer doesn't have right yet (changed
  in game, not deployed) shows **⟳ ⚠ Out of sync**: "You have 10,
  everyone has 5", with *Put it back* and *Change it for everyone*.
- **⋯** on every row: *Keep in sync for everyone* / *Stop syncing*,
  *Make this the profile's default*, *Send to…*, and Reset. It's drawn on
  every row, not shown on hover: a whole column of icons would be noise in
  a shader pack, and revealing things on hover with `opacity` is slow in
  WebKitGTK (see CLAUDE.md's GUI performance notes).
- **Reset** goes to the profile's default when there is one, and offers
  the mod's too: *Reset to profile default (8)*, *Reset to mod default
  (12)*.
- The description panel says the defaults: "Mod default: 12 · Profile:
  8", leaving out what isn't known.
- A group's header and the file get a ⋯ too, for syncing or sending the
  whole group or file.
- The filter gets **All / Changed / Synced** chips. *Changed* compares
  with the profile's default, or the mod's where there's none, so it
  means what you've changed, not what the pack did.
- **Save changes in** goes, and so does `SaveTo` in the GUI.

A profile default that's the same as the mod's default does nothing, so
it's dropped when saved.

## Sending settings

Sending one setting at a time is rare; sending three or four from a
couple of files is the usual case. So sending collects them first:

- *Send to…* on a row (or a group or file) adds it to a **send tray** at
  the bottom of the dialog: "Sending 3 settings ▸ Send". The tray lasts
  while you move between the mod's files, and between mods.
- The mod's menu has **Send my settings**: the tray filled with every
  setting of the mod's you've changed from its defaults (sending defaults
  changes nothing). Each can be unticked.
- **Send** offers everyone on the profile, one person on it, or *Copy as
  code* for anyone else (another profile, or someone who isn't syncing).

What's sent is data, not text: the game, each file's `Dest` and its
settings as `Edits`, the mod and version they came from, who sent it and
an optional note. As a code it's that, compressed and base64'd, with a
prefix (`pw-settings:`), so pasting it anywhere in the window (or Add →
Settings from a code) opens it.

The recipient sees each setting with their value beside the sender's and
ticks which to take. Taking them writes them as **theirs** (the personal
layer, or the profile's own when it isn't synced), as one change they can
undo. Settings that are synced on their profile are skipped with a note,
and so are settings their version of the mod doesn't have.

Over sync, a sent bundle is a one-time entry addressed to the person (or
everyone), which each recipient removes once they've taken or dismissed
it. It shows as an issue-style notice on the profile ("Alex sent you 4
settings for Sodium": *Look* / *Dismiss*), and the daemon notifies once.

A follower, who can't change what's synced, can use the same thing to
**suggest** settings to whoever shares the profile, whose choices then
include *Keep in sync for everyone*.

## In game

`read_back_config` takes up what the game changed in a config file. Now:

- A change to a setting that's yours goes to the personal layer, always.
  `Personal::sharing` and the global `in-game-settings` stop being read.
- A change to a **synced** setting isn't taken up. The next deploy puts
  the profile's value back. For someone who can change the profile, it's
  an issue first ("You changed *Max saves* in game, but it's synced"),
  with fixes *Change it for everyone* (`Fix::ShareInGame`) and *Put
  it back* (`Fix::PutBack`, which redeploys), and deploying asks the same
  before it puts it back.
- For a follower it's put back, with a warning saying so.

## The Sync tab

**Mods' settings** becomes a read-out of what's synced, by mod:

```
ProperSave       whole file, except 1        ⟳
Sodium           2 settings                  ⟳
                 ⚠ 1 out of sync on this computer
```

Each row opens the mod's settings filtered to *Synced*. The per-mod
Everyone / Just you switches, the share-your-settings question and the
in-game line go.

### Checking

The read-out also lists what needs a look: synced settings the mod no
longer has (renamed in an update), with *Stop syncing*, and settings
under a rule with no pinned value whose mod default isn't known, with
*Pin the value you have*.

## Storage

The profile's `config` stays as it is: its values are the profile's
defaults, and the synced settings' values. Rules are a new table:

```toml
[[synced]]
file = "BepInEx/config/ProperSave.cfg"   # a Dest, as config's keys
except = [{ group = "Main", setting = "AutoLoad" }]

[[synced]]
file = "config/sodium-options.json"
group = "quality"
setting = "render_distance"               # no group: the whole file
```

A setting is synced when the most specific rule or exception that covers
it says so. Files are matched ignoring case, as `same_dest` does.

The profile is saved with a new schema only when it has `synced` rules,
as sets do with `config`, so older builds (which would let personal values
win over them) refuse it with an *update patchwork* blocker rather than
playing with the wrong settings.

The rules sync with the profile. Sent bundles over sync are their own
entries, outside the profile's file.

## Migration

- The profile's `config` becomes the profile's defaults: no change in
  data or in what anyone gets.
- The personal layer's `config` becomes yours: no change.
- `Personal::sharing` and `in-game-settings` are no longer read. They
  only said where future in-game changes go; what they already put where
  stays. `personal.toml` keeps reading `sharing` so a file with it still
  opens; it's dropped when next saved.
- Nothing becomes synced by itself: syncing is new, so a profile has no
  rules until someone adds them.

## Order of work

1. ✅ **Core: rules and precedence.** Done: `crate::synced` (rules,
   `sync`/`stop`, most specific wins, an exception on a tie),
   `Profile::synced` (profile schema 7, sync entries `synced/<path>` at
   format 4), `set::personal_config` leaving synced settings out of the
   personal layer, `Patchwork::sync_settings` (pins, refuses unsynced
   and followed profiles), `ConfigView::{synced, can_sync, settings}`,
   in-game changes to synced settings dropped with a warning (step 3
   adds the issue), and `patchwork settings FILE --sync [WHAT]` /
   `--stop-syncing [WHAT]`. The CLI flags replace the planned
   `patchwork config sync`, since `config` is sources' settings.
2. ✅ **GUI: rows and the Sync tab.** Done: on a synced profile
   `set_config` saves by state by default (`default_save_to` is the
   personal layer, or a set included personally): synced settings go in
   the profile, pinned, and the person's own for them stay as they were;
   a follower changing one is refused (`config-synced-followed`). In-game
   changes that aren't synced are always the person's own on a synced
   profile. `Personal::sharing` (schema 5 is still read, and dropped on
   save), `in-game-settings`, `set_settings_sharing` and the share
   dialog are gone. The dialog: ⟳ Synced / ● Yours / ● Yours (not
   synced) under a row's title, read-only synced rows for followers, ⋯
   on rows, groups (with an id of their own, not a shader pack's `""`)
   and the file, syncing through `sync_config_settings` (which saves
   unsaved edits first, so what's pinned is what's shown), All / Changed
   / Synced chips, and no Save changes in (the GUI's `set_config` takes
   no `to`; the CLI's `--to` stays). Menus open inside the dialog they're
   for (menu.js). The Sync tab lists synced files by mod (`SyncedFile`:
   whole file, groups, settings, exceptions), each opening its settings
   showing *Synced*. Not done here: the mod menu's *Sync all its
   settings*, the ⟳ ⚠ Out of sync state (step 3), *Checking* (synced
   settings a mod no longer has), and a row's Reset (step 4). ⋯ only has
   sync items so far, so it's only drawn where they apply (synced
   profiles not followed here).
3. ✅ **In game.** Done (`patchwork/in_game.rs`): read-back keeps what
   the game changed synced settings to in the profile's state
   (`synced-in-game.json`) instead of dropping it, and the profile shows
   as needing a deploy until it's deployed again (which clears it). For
   someone who can change the profile, deploying first raises a blocker
   with `Fix::ShareInGame` (*Change for everyone*, which writes them into
   the profile's `config`) and `Fix::PutBack` (*Use the profile's*); an
   issue (`IssueKind::SyncedInGame`) offers the same, its PutBack
   deploying (`deploy: true`). A follower's issue offers Deploy, and
   deploying puts them back with a warning. The GUI reads back when a
   game it started exits, so it shows straight away; the dialog's rows
   say ⟳ ⚠ Out of sync ("You changed this to 10 in game…") with both in
   their ⋯ (`settle_config_in_game`). CLI: `settings [FILE]
   --share-in-game`, `deploy --put-back`, and `settings FILE` says which
   are out of sync. A game started outside patchwork is only read back
   when the profile's settings are opened or it's deployed.
4. ✅ **Profile defaults.** Done: `Patchwork::make_settings_default`
   moves the person's own values at a `Spot` (not synced ones) into the
   profile's `config` and out of the personal layer, so they follow the
   default like everyone (values from a set included personally stay in
   it). A default that's what the file (with the profile's shared sets)
   has anyway is dropped, rather than one equal to the mod's
   `Field::default`: that's what the setting would be without it, while
   the mod's default may not be (a file the pack edited). `ConfigView::
   defaults` gives each setting's profile default on a synced profile.
   The dialog: ⋯ on a row has *Reset to profile default (8)*, *Reset to
   mod default (12)* (*for everyone* on a synced row) and *Make this the
   profile's default*; a group's and the file's ⋯ make all the person's
   own in them defaults (`make_config_default`, saving unsaved edits
   first). Reset is an edit like typing, saved with Save. *Changed*
   compares with the profile's default on a synced profile; the
   description says "Mod default: 12 · Profile: 8". CLI: `settings FILE
   --make-default [WHAT]`. Most Minecraft configs name no mod default, so
   their rows only get Reset to profile default until step 5.
5. ✅ **Mods' defaults from first sight.** Done
   (`patchwork/config/first_seen.rs`): rather than a copy of the file
   per mod version, each setting's value is kept the first time it's
   seen, per game and file (`<data>/first-seen/<game>.json`, this
   computer only), so a setting a mod update adds is picked up when it
   first appears, and a value the game changes later isn't. A mod's
   version doesn't help for files in the game's folders, which keep
   their old values across updates, and the owning mod is only a guess
   there. It's read from the copy patchwork hasn't changed (the file, or
   its backup once patchwork's deployed over it; never one patchwork
   started), leaving out what the profile's starting files set (a
   pack's, not the mod's). Noted whenever the files are listed or one is
   opened, and when a game the GUI started exits
   (`note_config_defaults`). A mod's own copy of a file needs nothing
   kept: its values are what the mod wrote. Either fills `Field::default`
   where the file names none, and `ConfigView::first_seen` says which,
   so the dialog says *As the mod first wrote it: 12* and *Reset to what
   the mod first wrote (12)*; *Changed* and the groups' counts go by them
   too. Not caught: a file changed in game during the very first run,
   before patchwork could see it.
6. ✅ **Sending as a code.** Done: `crate::sent` is the format
   (`SentSettings`: format `v`, game, files of `Dest` + `Edits` with
   the mod and its locked version, optional `from` and `note`), as JSON,
   deflated, base64url after `pw-settings:`. Decoding finds the code in
   whatever it was pasted with and takes a chat's line breaks; words
   after it don't matter, since the deflate stream says where it ends.
   A newer format is an `UpdatePatchwork` blocker. The sender can
   write it shorter (`CodeStyle`, `sent/style.rs`): 1024 emoji at 10
   bits each, or 16384 CJK ideographs from U+4E00 at 14; the first
   character after the prefix says which, and variation selectors a chat
   adds are skipped. Builds before this read those as a bad code. Core
   (`patchwork/config/send.rs`): `send_settings` (what's at some
   `Spot`s, as the sender has it), `my_settings` (a mod's settings the
   person changed, as the *Changed* chip means it; synced ones aren't
   theirs), `sent_from`, `look_at_sent` (each setting beside the
   taker's, `SentState` New / Same / Synced / Missing / Unfit; another
   game's are refused) and `take_sent` (the New ones, through
   `set_config` with its default place, so on a synced profile they're
   the person's own). The window (send.js): *Send to someone…* in a
   row's, group's and file's ⋯ adds what's shown to a tray at the
   bottom of the options dialog, kept across files and mods of one
   profile; the mod menu's *Send my settings…*; #send-dialog to untick
   and add a note, then *Copy as code*. Pasting a code anywhere, or the
   Config tab's *Settings from a code…* (rather than an Add menu, which
   there isn't), opens #take-dialog, ticked where they can be taken;
   taking is one undo (`take_sent`). CLI: `settings FILE --send [WHAT]`,
   `settings --mod NAME --send`, `--note`, `settings --take CODE
   [--dry-run]`. The sender's name (`from`) isn't filled in yet: nothing
   knows the person's name until step 7.
7. ✅ **Sending over sync**, and followers' suggestions. Done
   (2026-12-12), as decided under *Sending over sync* below:
   a. core (`patchwork/config/inbox.rs`): `receive_sent` keeps a
      `Received` (id, suggestion, when, the `SentSettings`) in
      `inbox.json`; each is an issue (`IssueKind::SentSettings`, the new
      `Severity::Notice`) with `Fix::LookAtSent` (the window's) and
      `Fix::DismissSent`; `sent_done` puts one away and remembers its id
      for 60 days, so it isn't taken again. `take_sent(.., everyone)`
      syncs what it takes for everyone, pinned, including settings synced
      already with another value; refused for followers.
   b. who (`patchwork-sync/src/me.rs`): `me.toml` keeps the name and
      person id; the devices document's `person` gives linked computers
      one; `announce` writes `who/<endpoint>` beside `peer/`.
   c. sending (`patchwork-sync/src/sending.rs`): `send` adds to
      `outbox.json` (refusing an unsynced profile, a follower sending to
      everyone or one person, and a writer suggesting); the running node
      sends it at once (`Node::send`) and tries again every minute:
      `sent/<id>` for everyone, cleared after 30 days, or
      `patchwork/sent/0` to each machine, worked out once from `who/`.
      Each step reads `sent/` entries not from this person. Done ids go
      between linked computers as `sent-done/<profile>/<id>`.
   d. the window: #send-dialog's *Send to* (everyone, each person,
      *Whoever shares it, as a suggestion* for a follower, or a code),
      with a note when the user has no name; *Your name* in Settings → My
      computers; the issue's *Look* opens #take-dialog with *Dismiss*,
      and for a suggestion *Keep in sync for everyone*; Activity says when
      settings arrive (`Outcome::received_sent`). The daemon notifies once
      per run for each.
   e. CLI: `settings ... --send-to everyone|owners|NAME`, `settings
      --inbox`, `--take-sent ID [--for-everyone] [--dry-run]`,
      `--dismiss-sent ID`, `sync me [NAME] [--clear]`.
   Not done: undoing a take doesn't bring its notice back; a new name
   reaches each profile's document when that profile next syncs; the
   CLI's `--send-to NAME` starts a node to look the name up, which may
   not work while the window's running.

## Decisions since

- **Settings in shared folders** (decided 2026-12-12): a mod in a linked
  folder offers *Use in every profile with <folder>* in its ⋯, an action
  like the profile default.
- **The per-mod switches** (`Personal::sharing`, personal schema 5,
  `in-game-settings`, `sync_overview.rs`) were reworked in place in
  step 2: the overview's grouping of files by mod stays, the switches
  and in-game default went.
- **Shared folders on a synced profile** (step 2): edits to a mod in a
  shared folder are the person's own now, like any other; putting them
  in the folder is the ⋯ action decided above (not built yet). On a
  profile that isn't synced they still go to the mod's folder by
  default, as before.

- **Sending over sync** (decided 2026-12-12, step 7):
  - *Who.* Sync knew only machines, named by each person for themselves.
    Now each person sets *Your name* (Settings → Sync) and has a random
    person id, kept in `<sync>/me.toml`; linked computers share one (the
    devices document's `person`). A machine that can write to a profile
    puts both in its document as `who/<endpoint id>`. Followers can't
    write there, so their name goes with what they send.
  - *Everyone* goes in the profile's document as `sent/<id>`, so whoever
    is offline gets it later; anyone on the profile could read it anyway.
    Its sender clears it after 30 days.
  - *One person*, and a follower's *suggestion* (to everyone who can
    change the profile), go straight to their machines over
    `patchwork/sent/0`, kept in an outbox (`<sync>/outbox.json`) and
    tried again until each has it, or for 30 days, like word of a move.
    Only they see it; both machines have to be online at once
    sometime. A suggestion is taken from anyone syncing the profile (a
    follower can't be checked); one person's from a machine in the
    document's `peer/` keys.
  - Sending, from the window or the CLI, only adds to the outbox; the
    running node (window or daemon) sends it.
  - Received bundles go in the profile's state (`inbox.json`, this
    computer only) as one issue each. Taking or dismissing one marks it
    done, which goes to the person's other computers through the devices
    document (`sent-done/<profile>/<id>`), so it goes from all of them.

## Open questions

- **A profile-wide state.** States could be inherited from the profile
  (all settings synced by default, with some kept yours, for a
  competitive pack). Left for later; the rules above can take a
  profile-level rule without changing their format.
- **Sent bundles over sync**: decided at step 7, see below.
