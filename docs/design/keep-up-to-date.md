# Keep up to date: auto-update and auto-deploy (plan)

## Problem

Games started outside patchwork (from Steam, say) run whatever was last
deployed. Today the daemon's `updates` task only *finds* updates
(`crates/patchwork-daemon/src/updates.rs`: "Nothing is ever updated or
deployed"), and synced changes from other PCs or a Steam game update leave
the deploy stale until someone opens the app and deploys. The goal: opt a
profile in, and patchwork keeps the game current in the background, so
starting from Steam means playing with up-to-date mods. The game list shows
which games are kept up to date and how that's going.

## Decisions made

- **Three levels, per profile:** `off` (default) / `deploy` ("Keep
  deployed": redeploy whenever `deploy_status` is `Stale`) / `update`
  ("Update and keep deployed": also move mods that follow the latest
  version to their newest, then redeploy).
- **Per computer**, not synced: stored in the profile's local
  `settings.toml` (`LocalSettings` in
  `crates/patchwork-core/src/patchwork/instances.rs`, next to `instance`
  and `runners`). Remember `copy_local_settings` (copying a profile) and
  its early-return check.
- **Changed artifacts always stop it.** If locking or downloading raises
  `Error::ArtifactChanged` (a locked file's hash no longer matches the
  download), never pick a fix automatically: leave the deploy as it is,
  keep it as an issue (`download_locked` already records
  `changed-files.json`) and notify, both when it's found and again
  whenever the game is started while it's still unresolved (see the
  daemon task below).
- **Steam launch wrapper** (`patchwork launch-hook <profile> -- %command%`
  so a Steam launch updates and deploys first) is a **follow-up**, not part
  of this.

## Design

### Core (`patchwork-core`)

1. **Setting.** `enum KeepUpToDate { Off, Deploy, Update }` (serde
   lowercase). Add `keep: Option<KeepUpToDate>` to `LocalSettings`; public
   `keep_up_to_date(profile)` / `set_keep_up_to_date(profile, level)`, and a
   way to list the opted-in profiles (walk `pw.profiles()`).
2. **Is the game running?** New `game_running(&DeployTarget) ->
   Option<bool>` (`None` = can't tell, which callers treat as running).
   - Linux: scan `/proc/*/{exe,cwd}` and `cmdline` for paths inside the
     target's roots (`target_roots`); this catches Proton/Wine too (cwd and
     cmdline point into the install). Only this user's processes.
   - Windows: process image paths under the roots (`sysinfo` crate or
     Toolhelp). Optionally Steam's per-app `Running` flag
     (`HKCU\Software\Valve\Steam\Apps\<appid>`, `registry.vdf` on Linux;
     `vdf.rs` can read it) as a cheap extra signal.
   - Instances: their roots are the instance dir.
3. **One pass.** `Patchwork::keep_up_to_date_pass(profile, cancel) ->
   Result<KeepOutcome>` used by both the daemon and the GUI:
   ```
   level = keep_up_to_date(profile); Off → Skipped
   target = deploy_target; if deploy_status is OtherProfile → Paused(other profile)
   if level == Update:
       updates = the same selection as the GUI's preview_updates
                 (crates/patchwork-gui/src/changelog.rs: locked mods with
                 requested == None whose source lists versions, newer known
                 for the profile's channel; pins are respected)
       move that selection into core so both share it
       lock_updating(profile, keys)          // records what changed
   if deploy_status != Stale → UpToDate
   if game_running(target) != Some(false) → WaitingForGame(n pending)
   plan = plan_deploy_checked(profile, Check::Quick, cancel)
   if plan has DeployOp::Backup (unmanaged files would be moved) → NeedsYou(issue)
   apply(&plan)                               // history.rs records the deploy
   → Deployed { updated: Vec<LockChange-like>, ops }
   ```
   Errors: a blocker (`Error::blocker()` is Some, including
   `ArtifactChanged`, missing API keys) → `NeedsYou`, nothing changed. A
   failure in `apply` partway → `Failed`; **don't retry automatically**
   (see CLAUDE.md: partial deploys are never blockers).
4. **Last outcome**, saved per profile in its state dir (e.g.
   `keep.json`: when checked, last outcome, last change), so the app can
   show status without the daemon running. Add a `KeepUpToDate`-related
   `Issue` for `NeedsYou`/`Failed`/backup-needed so the existing warnings
   panel and fixes cover it.
5. **Undo** is already there: each deploy goes into the profile's history
   (`patchwork/history.rs`, `revert` / `rollback`). Make sure automatic
   deploys are marked as such in `HistoryEntry` (a `by: auto` or similar)
   so the history dialog can say so.
6. New `Fix::KeepUpToDateService` (or similar: "Turn on background
   updates") for when the level's set but the daemon or its task is off,
   or the service isn't set to start at login (`daemon::service`).
   Label, `doing`, CLI `command`, applied in `gui/src/blockers.rs`.

### Daemon (`patchwork-daemon`)

7. New task `autodeploy` (`src/autodeploy.rs`, added to `tasks()`),
   **separate from `updates`**, so `updates` keeps its promise for people
   who haven't opted in. `default_enabled = true` but `wanted` is `Never`
   unless some profile is opted in. Runs `keep_up_to_date_pass` for each
   opted-in profile one at a time.
   - Schedule: every 30 min by default (`every` in `daemon.toml` overrides).
     `versions_since` already skips recently fetched mods, so it's cheap.
   - While any profile is `WaitingForGame`, want to run again in ~1 min
     (only the running check, which needs no network).
   - `notifies()`: "Tell me when mods are updated". One notification per
     pass that changed something: "Main: updated A, B and 1 more and
     deployed" (reuse `updates::list`). `NeedsYou` notifies once per issue,
     like `sync::notify_blockers`.
   - Record what it did in the daemon activity log (`cx.record`).
   - **Notify when the game starts while it's held back.** While any
     opted-in profile is `NeedsYou` or `Failed` (a changed file, a missing
     API key, files that would need moving, a failed deploy), the task
     checks `game_running` for its target every ~15 s (no network, just
     the process scan). When the game goes from not running to running,
     notify once for that start, e.g. "Main is running without its latest
     mods: `Foo`'s file changed since it was locked. Open Patchwork to fix
     it." Notify again only on a later start, not again while it keeps
     running. This one stays on even when update notifications are off,
     since it's the only sign that you're not playing what you expect.
     (The follow-up Steam wrapper could warn before the game starts
     instead of after.)
8. Mark updates it made in the `updates` task's `found.json` as done (or
   just let the next check drop them) so the cards' counts don't lag.

### GUI

The daemon pauses while the app is open, so **the app runs the same pass
itself** while open: on a timer (same interval) and after anything that
makes an opted-in profile stale (sync arriving, `take_missed`). Skip the
pass while a deploy or other `app.work` is in progress. First version: run
it on the timer and on returning to the game list, and skip the profile
that's open, so it doesn't deploy halfway through the user's edits.

9. Commands: `keep_up_to_date_status(ids)` (level + last outcome +
   running), `set_keep_up_to_date(id, level)`, `keep_up_to_date_now(id)`.
   Include level + status in `overview` per profile so cards get it for
   free.
10. **Game card** (`ui/games.js`, `gameCard` / `updatesBadge`): when the
    profile the card opens (`opened(profiles)`) is opted in, show a status
    chip in `.game-meta` in place of the updates badge:
    `⟳ Up to date` (muted) · `⟳ Updating…` / `⟳ Deploying…` ·
    `⟳ 3 updates waiting for the game to close` ·
    `⟳ Paused: Testing is deployed` · `⚠ Needs attention` (error colour;
    click opens the blocker/issue via `run`/`applyFix`). `title` with
    details: last checked, last change. Add the status to `cardFor`'s key.
    Static styling only: no opacity/visibility hover reveals (CLAUDE.md
    performance notes).
11. **Card context menu** (`gameMenu`): "Keep up to date ▸ Off / Keep
    deployed / Update and keep deployed" for the opened profile, and
    "Check now".
12. **Profile settings** (`ui/profile.js`, autosave dialog, see CLAUDE.md
    on `autosave.js`): a "Keep up to date" section with the level, a note
    that it's for this computer only, and the notify toggle (it's the
    daemon task's `notify`). Changes are undoable via `change()`. Turning
    it on with the service off raises the new fix as a blocker.
13. **Profile view**: a one-line strip in the sidebar when opted in:
    "Kept up to date · updated 3 mods 2 h ago · View changes · Undo"
    (View → history dialog; Undo → `revert`, through `run`).

### CLI

14. `patchwork profile keep <profile> off|deploy|update`, shown in
    `profile show`; `patchwork daemon status` lists the task like the
    others. Optional `patchwork profile keep <profile> --now` to run one
    pass.

## Order of work

1. Core setting + `game_running` (with tests: a fake `/proc`-like root, or
   spawn a child process with cwd inside a temp install).
2. Move the update selection out of `gui/src/changelog.rs` into core;
   `keep_up_to_date_pass` + outcome file + issues. Tests in
   `patchwork/tests.rs` style: Off skips; OtherProfile pauses; Update moves
   a following mod and deploys; pinned mod untouched; running game waits;
   Backup op stops; ArtifactChanged stops with nothing changed.
3. Daemon task + notifications, including the one when the game starts
   while held back (test the edge detection: one notification per start).
4. GUI: overview fields, card chip, menu, settings section, sidebar strip,
   app-side timer.
5. CLI, `docs/design/state.md` (new `settings.toml` key, `keep.json`),
   CHANGELOG, CLAUDE.md Fix list (new `Fix` variant).

Run the CI checks listed in CLAUDE.md (fmt, clippy `-D warnings`, tests,
`node --check` on changed `ui/*.js`).

## Open questions for implementation

- In-app runs while a profile is open: run them, or wait until it's
  closed? (Plan above starts with "not while open".)
- Whether `deploy` level should also redeploy after a Steam game update
  that may have broken mods, or flag it first. (Plan: redeploy, since
  `GameEnv` change → Stale already means "deploy again".)

## Progress

Done (2026-12-05): steps 1–3 and the CLI from step 5, i.e. design items
1–5, 7 and 14.

- **Core**: `crate::keep` (`KeepUpToDate`, `KeepOutcome`, `KeepRecord`,
  `KeptUpdate`, `running_under`, `anything_kept`) and
  `patchwork/keep.rs` (`available_updates`, `kept_profiles`,
  `game_running`, `keep_up_to_date_pass`, `keep_record`, the issue).
  `keep_up_to_date` / `set_keep_up_to_date` are in `instances.rs` with
  the rest of `LocalSettings`. Tests in `patchwork/tests/keep.rs`.
- **Update selection** is `Patchwork::available_updates`; the GUI's
  `preview_updates` now uses it and only adds changelogs.
- **History**: `DeployPlan::automatic` → `Deployed::automatic` →
  `HistoryEntry::automatic`. A deploy by hand (`automatic` false) also
  clears a held-back or waiting record (`deployed_by_hand`).
- **Daemon**: `autodeploy` task (`src/autodeploy.rs`), `Periodic` under
  the hood, `Never` unless `anything_kept`. Its run loops while something
  is waiting or held back, looking every 15 s; `Cx::notify_always` is the
  game-start notification that ignores the task's `notify`. What it's told
  about is in `tasks/autodeploy/told.json`.
- **CLI**: `patchwork [--profile P] profile keep [off|deploy|update]
  [--now]` (there's no `profile show`, so it shows the level and the last
  record itself).
- `state.md` and CHANGELOG updated. No new `Fix` yet, so CLAUDE.md's list
  is unchanged.

Decided while implementing:

- `NotDeployed` is an outcome of its own: a profile that isn't deployed
  is left alone, like one paused by another profile.
- `game_running` only looks at the target's game root, not every root:
  other roots can be broad (a documents or config folder), where an
  unrelated program's working folder would hold deploys back forever.
  Linux reads `/proc` (exe, cwd, and absolute or `Z:\` paths in
  cmdline); Windows each process's image path (`windows-sys`, Toolhelp);
  other Unix `ps`. A shell open in the game's folder counts as running.
- A changed artifact found by the pass is recorded in
  `changed-files.json` (`record_changed`), so it shows as the usual
  `ArtifactChanged` issue; the `KeepUpToDate` issue is left out for it
  rather than shown twice. Other `NeedsYou` and `Failed` are an Error
  `IssueKind::KeepUpToDate { title, detail }` with the blocker's fixes.
- Errors that aren't blockers before anything changed (network down) are
  returned and not recorded, so the next pass just tries again.
- **One mod that can't update doesn't stop the rest.** The updates are
  locked together first; if that fails, each is locked on its own
  (`update_each`), and the ones that fail (versions that couldn't be
  fetched included) stay where they were and are kept in
  `KeepRecord::skipped`, with the error and blocker. The rest are
  updated and the pass still deploys, so synced changes aren't held up
  by a broken update either. Each skipped mod still in the lock (and not
  updated by hand since) is a Warning `IssueKind::UpdateSkipped`, fixed
  by its blocker's fixes or else `UpdateMods` (trying it by hand shows
  what goes wrong). Every pass tries them again. The daemon tells the
  user once per mod and version. A file that changed upstream on a mod
  that's already locked still stops the whole pass, since the profile
  can't be deployed without it.
- Updates locked while the game was running are carried in
  `WaitingForGame { updated }` and reported when they're finally
  deployed.
- Design item 8 (marking `found.json`): left to the next `updates` check.

Left:

- Design item 6. Done (2026-12-06): `Fix::KeepInBackground { install,
  turn_on, enable }`, each saying what's off; its CLI command is just
  those steps (`daemon install`, `daemon on`, `daemon enable
  autodeploy`). Core can't see the daemon, so `patchwork_daemon::
  autodeploy` works it out (`background_off`: not set up to start at
  login, daemon off, or task off; set up but not running counts as on)
  and makes the Warning `IssueKind::NotInBackground` (`background_issue`)
  and the blocker (`background_blocker`). The GUI adds the issue to each
  kept profile's issues (`issues` in main.rs: cards, Activity, profile
  view), applies the fix in `apply_fix` (`daemon::keep_in_background`),
  and offers the blocker as soon as a level's set (`offerKeepInBackground`
  in state.js, from the card menu and profile settings; "Not now" keeps
  the level, kept up to date only while the app's open). It's offered,
  not raised as an error, since setting the level should go through
  either way. The CLI's `profile keep` prints it with the command. Game
  cards don't show issues, so `overview` carries it as `background` (the
  blocker): a kept profile's chip then says "Only while open" in the
  warning colour unless something worse is wrong, and the card menu's
  Keep up to date submenu has the fix. daemon.js sends
  `pw-daemon-changed` after changing the daemon, so the cards refresh.
- Step 4, the GUI: the sidebar strip (design item 13). Done
  (2026-12-05): `keep`/`keepRecord` in `overview`'s `ProfileInfo`,
  `ProfileSetup::keep`, `set_keep_up_to_date` and `keep_up_to_date_now`
  (`gui/src/keep.rs`), the card chip in place of the updates badge, the
  card menu's Keep up to date submenu with Check now, and the profile
  Settings field (undoable). The app runs passes when the games are shown
  and every 15 minutes while they are. Deploys, undeploys and passes take
  turns (`App::jobs`, held by `Job`): a deploy waits for a running pass,
  and a pass is skipped while anything else is running.
- A `keep.json` stays as the last pass left it until the next pass or a
  deploy by hand, so after accepting a changed file, say, the GUI should
  run a pass (or deploy) to clear it.
