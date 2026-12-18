# Activity: one place for what needs attention

Status (2026-12-03): agreed; steps 1 to 5 are built (see their notes
under "Order of work"); step 5 is an experiment still to be judged. It settles the "To decide:
`warnings-dialog`" left in [ux.md](ux.md). The open questions were
answered on 2026-12-03; see "Decided" at the end.

## The problem

News reaches the user in many places, each added when it was needed:

| What | Where it shows now | Code |
|---|---|---|
| The open profile's issues | `#mod-problems` list above the mods; a ⚠ on each mod it's about | profile.js, mods.js |
| A list's problems | `#list-problems` on the list's tab | list.js |
| "X may need Y" after adding | `#mod-notices`, dismissable | requirements.js |
| Deploy/undeploy warnings | `#status-warnings` → `#warnings-dialog` (titled "Deploy warnings" even for syncs) | state.js `showWarnings` |
| Sync warnings | the same button, merged across profiles | sync.js |
| "Updated by another computer" | the status text, until the next message replaces it | sync.js |
| Synced while closed | `#missed-dialog`, popping up at start | daemon.js |
| The daemon's recent work | Settings → Background | daemon.js |
| Downloads: running, from the browser, failed | `#status-downloads` → `#downloads-dialog`; `patchwork://pending` opens it by itself | downloads.js |
| The game crashed | `#status-game-log` → `#game-log-dialog` | play.js |
| Mod updates | the count on `#update` | deploy.js |
| Other profiles' problems | counts on overview cards only | overview.js, `profile_cards` |
| Errors | the status text, red, until the next message | state.js `status` |
| Blockers | `#blocker-dialog`, modal | state.js |

Every one of these is reasonable on its own. Together they mean the
user has to learn where each kind of news turns up, and some of it gets
lost: anything said only in the status text is gone once the next
message comes.

## The model

All of that is one of two things:

- **Problems** are *state*: true until they're dealt with, then gone.
  They're worked out again whenever needed, not stored. Examples:
  issues, a download waiting on the browser, a failed download not yet
  retried. Each has a fix, or an action, where possible.
- **Events** are things that *happened*: a deploy (with or without
  warnings), a sync bringing changes, a download finishing, the game
  stopping with an error. They're seen or unseen, but never "fixed".

(This is the same split as VS Code's Problems panel and its
notifications.)

Blockers stay as they are: one is a question about the action you just
took, so it belongs in a dialog. If you cancel a blocker whose cause
lasts (a missing API key, say), it shows up as a problem anyway through
`DownloadBlocked`.

## What the user sees

### The status bar

```
[Ready · Deployed Survival]  [Undo]              [⚠ 2  ↓ 3  •]
```

`#status` and `#undo` stay. `#status-warnings`, `#status-game-log` and
`#status-downloads` are replaced by one button, `#status-activity`,
showing only the parts that apply:

- `⚠ n`: problems (styled `.error` if any are errors)
- `↓ n`: downloading or waiting on the browser
- `•`: unseen events (styled `.failed` when one of them is a failure)

With nothing to show, it reads "Activity" and stays quiet, so it's
always in the same place. `#download-progress` stays across the top of
the bar.

### The Activity page

`#activity-dialog`, a page in the ux.md sense (`class="settings page"`,
like Settings): it comes in over everything but the status bar, with
← Back at the top. Three sections, each hidden when empty:

1. **Needs you**: the problems, errors first.
   - The open profile's issues, each with its fix buttons
     (`issueAction`, moved out of profile.js so both places use it) and
     the mods it's about as links that scroll to them.
   - Downloads waiting on the browser, with Open page / Choose file…
     (`#downloads-waiting`, moved here).
   - Failed downloads with Retry, collapsed to one line per profile.
   - Scoped to where you are: inside a profile, only that profile's
     problems (and the app's, like a source's missing API key); from the
     game list, every profile's, grouped by game and profile, each group
     with Open. A "Show all profiles" toggle switches a profile's view to
     the overall one. See "Decided" 1.
2. **Now**: downloads running (`#downloads-active`, moved here), and a
   deploy or sync while it runs.
3. **Recent**: the events, newest first. Each line has a time, which
   profile, what happened, and a way in:
   - a deploy/undeploy, with its warnings expandable underneath (what
     `#warnings-list` shows now)
   - a sync that changed or warned ("Sam's computer changed Survival ·
     Open · Deploy")
   - the game stopping with an error (opens `#game-log-dialog`, which
     stays a dialog: it's a viewer of one thing)
   - downloads finished or failed (today's Recent list on the Downloads
     page, with its All/Failed filter and Clear)
   - what background sync did while Patchwork was closed (what
     `#missed-dialog` shows; that dialog goes away)

Opening the page marks events as seen (the button's `•` clears). It
doesn't change problems: only fixing them does.

### What stays where it is

- **The ⚠ on a mod's row or card** stays: it's the problem shown where
  the mod is. Clicking it opens Activity scrolled to that mod's problems.
- **Nothing above the mods list**: `#mod-problems` and `#mod-notices`
  both move to Activity. Errors aren't lost: the button turns `.error`,
  the mods they're about carry the ⚠, and a deploy they stop raises its
  blocker as now. See "Decided" 2.
- **`#list-problems`** stays on the list's tab, since it's about the
  order you're looking at. Those problems are `IssueKind::List` issues,
  so they also appear in Activity.
- **The update count** on `#update` stays: an update isn't a problem.
- **The status text** stays, for "Done" or "Deployed". Errors put
  there by `run()` also go into Recent, so they aren't lost.

## How it's built

A new `ui/activity.js` owns the page and the button. Everything else
reports to it instead of touching the status bar:

```js
// a problem source: called again whenever what it knows changes
activity.problems("issues", list)     // [{ severity, message, profile, mods, fixes, action }]
activity.problems("downloads", list)

// an event
activity.event({ kind: "deploy", profile, message, warnings, failed, action })
```

- `showWarnings` becomes `activity.event({ kind: "deploy" | "sync", ... })`
  plus the status text; its callers (deploy.js, sync.js) barely change.
- profile.js gives the open profile's `p.issues` to
  `activity.problems("issues", ...)` where it fills `#mod-problems` now.
- downloads.js keeps its logic (pending, active, history, Retry), but
  renders into the Activity page's sections, and calls
  `activity.problems("downloads", ...)` for waiting and failed.
  `patchwork://pending` opens Activity instead of the Downloads page.
- play.js's `game-exited` handler becomes an event.
- daemon.js's `daemon_missed` becomes events at start (no dialog).
- `run()`'s error goes into an `error` event as well as the status text.

Events are kept in memory, plus `<data>/activity.json` for the last 100
(see ui/activitystore.js) so a
restart doesn't lose them. Downloads already have their own history in
the core (`download_history`), so Recent merges it in rather than
copying it. Nothing new is needed in the core or main.rs for phases 1–3.

### Theme API

`index.html` ids are public API for themes. Going away:
`#status-warnings`, `#status-game-log`, `#status-downloads`,
`#warnings-dialog`, `#warnings-list`, `#missed-dialog`, `#missed-list`,
`#downloads-dialog`, `#downloads-past`, `#downloads-history`,
`#downloads-filter`, `#downloads-retry-all`, `#downloads-clear`,
`#downloads-none` (the history is in Recent now). Staying, now inside
`#activity-dialog`: `#downloads-active`, `#downloads-waiting` and their
lists, and `#downloads-status`. `.failed` and `.unseen` keep their meaning on
`#status-activity`. Note all of this in the changelog.

## Order of work

Each step can ship on its own.

1. **Page and button, with events.** `activity.js`, `#activity-dialog`
   with Recent only, `#status-activity`. Move `showWarnings`, sync's
   "Updated by another computer", `game-exited` and `run()`'s errors to
   events. Remove `#status-warnings`, `#warnings-dialog` and
   `#status-game-log`. Downloads still has its own button for now.
   *Built: `activity.js`, with events reported through `activity.event()`
   in state.js (and buttons through `activity.actions`) so nothing
   imports it. Page behaviour moved out of autosave.js into `page.js`.
   Every error said through `status(..., true)` is kept, not just
   `run()`'s. A deploy you start isn't news (it's kept, but not counted)
   unless it warned; a sync is. The button shows "Activity" and a count
   of what's new, rather than the `⚠ n  ↓ n  •` parts, until problems and
   downloads come in.*
2. **Downloads in.** Move the Downloads page's sections into Activity,
   and the download history into Recent. `↓ n` goes on the button, and
   `#status-downloads` and `#downloads-dialog` are removed.
   *Built: downloads.js renders into `#downloads-waiting` and
   `#downloads-active` on the Activity page, and gives Recent its history
   through `activity.recent()` (state.js), which any other module keeping
   its own records can use too. Downloads for one profile that finished
   within two minutes of each other are one entry ("Downloaded 12 mods",
   "Couldn't download 2 of 12 mods"), the mods listed under it, with Retry
   when some failed. Such entries are news if they failed since the page
   was last open. Recent's All/Failed filter and Clear cover everything in
   it (Clear also forgets the download history). Retry failed (every
   profile at once) went: step 3's Needs you is where failed downloads
   get one line per profile. `NeedsDownload` isn't a blocker yet, so
   `patchwork://pending` still opens the page.*
3. **Problems.** Needs you, with the open profile's issues and their
   fixes, waiting and failed downloads; `⚠ n` on the button. Remove
   `#mod-problems`; the mod's ⚠ opens Activity on it. Move
   `#mod-notices` in as dismissable problems.
   *Built: modules give problems through `activity.problems(name, list)`
   (state.js): profile.js the open profile's issues (`issueAction` stays
   in profile.js, as a problem's `buttons()`), requirements.js what a new
   mod may need (severity `notice`, dismissable), downloads.js failed
   downloads, one line per profile with Retry. A failed download stops
   being one once a later try of that mod works, its profile is locked
   again through Retry or after browser downloads, or it's dismissed
   (`settled` in `<data>/activity.json`). Needs you holds
   `#activity-problems` and `#downloads-waiting`. Only the open profile's
   problems (and ones with no profile) show, on the page and in `⚠ n`.
   The button shows "Activity" only when it has nothing else to show. A
   mod's ⚠ is a button opening the page at its problems; a problem's mod
   names go back to the mod in the list (`revealMod` in mods.js), opening
   Dependencies for a dependency.*
4. **While closed.** `daemon_missed` becomes events, and
   `#missed-dialog` goes.
   *Built: `recordMissed` in daemon.js keeps each profile background
   sync touched as a `sync` event, news, at the time it happened (events
   can carry their own `time`, and `profileName` for one the game list
   doesn't have yet), its warnings as details; one that only warned is
   `failed`. The status text says how many profiles it brought up to
   date; the page doesn't open by itself. `#missed-dialog`, `#missed-list`
   and `.missed-list` are gone.*
5. **Every profile's problems**, as an experiment: the overall view
   from the game list and the "Show all profiles" toggle. This needs an
   `all_problems` command in main.rs, and is the only step that touches
   Rust. Start with what's cheap (`changed-files.json`,
   `blocked-downloads.json`, failed downloads) and see whether a full
   `issues()` per profile is affordable.
   *Built: `all_problems` in main.rs gives every profile's full
   `issues()` (those with any; hidden games' left out; one game's if
   asked), since `profile_cards` already works them out for every card.
   The scope follows where you are: the game list shows every game's
   profiles, a game's overview that game's, and a profile its own, or
   everyone's with "Show all profiles" (`#activity-all-profiles` in the
   page's header, remembered in `<data>/activity.json`). The button's `⚠ n` counts
   what the page would show. Every-profile problems are grouped per
   profile (`li.activity-group`), the app's first, then the open
   profile's (live from profile.js), then the rest by game and name, each
   with Open. Other profiles' issues keep their fix buttons
   (`issueAction`, now exported from profile.js), and are asked for again
   after a fix, when the page opens, and whenever the scope changes;
   their mod names are plain text, since they aren't in the list. Failed
   downloads already covered every profile. Still to judge: whether it's
   useful, and whether asking on every profile switch while "Show all
   profiles" is on is too slow with many profiles.*

Step 1 of "Still to do" in CLAUDE.md (moving `NeedsDownload` onto
blockers) lines up with step 2 here. Doing them together would make
"download it from the browser" a problem with a fix, instead of an
event that opens a page by itself.

## Decided

1. **Problems are scoped to where you are** (2026-12-03): inside a
   profile, Activity and the button's `⚠ n` show only that profile's
   problems; an overall view of every profile's is worth trying (step 5),
   from the game list and a toggle. An experiment: judge it once built.
2. **Nothing crowds above the mods list** (2026-12-03): the user doesn't
   like what's there now, so `#mod-problems` and `#mod-notices` move to
   Activity rather than shrinking to a line.
3. **The name is Activity** (2026-12-03).
4. **Nothing opens the page by itself**, except `patchwork://pending`
   (the user needs it to go on), and only until `NeedsDownload` becomes
   a blocker.

## Still to do

- **Rework the page's design a little** (noted 2026-12-06): the page
  works, but its look and layout want another pass. What to change is
  still to decide.
