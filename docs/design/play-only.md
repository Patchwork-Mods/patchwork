# Mods only while playing

Status (2027-01-02): steps 1 (core), 2 (GUI) and 3 (CLI) committed, the
GUI not seen running; step 4 (daemon) built, not committed.

From TODO.md: "ability for "play" to only temporarily apply mods, and not
affect default behaviour launching from other programs (launching from steam
= vanilla, but "play" button in patchwork = modded)".

## What the user sees

A per-game setting, **Mods only while playing from patchwork** (off by
default), in game settings next to the launch settings. It's kept with the
game's install on this machine (`GameInstall::play_only`), since it's about
the game's folder, which every profile of the game shares.

With it on:

- **Play** deploys the profile as usual, starts the game, and once the game
  has exited, undeploys it. Starting the game from Steam (or anything else)
  at any other time starts it vanilla.
- The profile's status doesn't say "Not deployed" after that: it says the
  mods go in when you press Play. "Changed since deployed" isn't shown for a
  profile that was last deployed for a play.
- **Deploy** still exists and still deploys for good (say, to run the game
  from Steam modded once, or a tool); a deploy by hand turns the "take it
  back out" off for that deploy, until it's undeployed: Play doesn't take
  those mods out (decided 2027-01-02; making Play always end vanilla would
  quietly undo a deliberate Deploy, say for xEdit). The window says so
  instead: Deploy's tooltip ("Keep mods in the game, even after you close
  it"), the status "Mods kept in", and Play's tooltip saying whether the
  mods come out or stay once the game's closed. Play's deploy before
  playing, for a profile kept in, keeps it kept in.
- Games that run from a profile's own instance (Minecraft) don't get the
  setting: nothing else starts an instance, so it's already the case.

## How it works

### Marking a deploy as for one play

`DeployState` gets `play: Option<PlayDeploy>`, saved with what's deployed so
the two can't disagree:

```rust
pub struct PlayDeploy {
    /// When the game was started for it; None until it has been.
    pub launched: Option<Timestamp>,
    /// Whether the game has been seen running since.
    pub seen: bool,
}
```

`DeployPlan::for_play` says a deploy is for a play (`Patchwork::for_play`
sets it when the game's set to play only); `apply` sets `play` from it, so a
deploy by hand clears it. A background auto-deploy (keeping the profile up
to date) keeps it.

### Taking it back out

`Patchwork::after_play(target) -> AfterPlay` is the one place that does it,
and it's safe to call any time, from anywhere, any number of times:

- nothing to do unless `state.play` is set;
- nothing while the game's running, or while that can't be told;
- nothing if the game hasn't been seen running since it was launched and
  it was launched less than `PLAY_GRACE` (15 min) ago: Steam can take
  minutes to hand over (updates, shader pre-caching), and the game isn't
  running yet then;
- otherwise undeploy, as `plan_undeploy` does (config read back first), but
  keeping the last build (`prune_generated` keeps `state.inputs`' build) and
  the capture baseline, so the next Play doesn't rebuild (FTL, DRG, Hitman)
  or mistake what tools wrote for the game's own files.

`Patchwork::after_plays()` runs it for every target with `play` set.

### Who calls it

Nothing can be relied on to be running when the game exits, so several
things call it, and whichever gets there first does it:

1. **The GUI**, right after a launch (`play_started` first, which restarts
   the grace period): a thread calls `after_play` every few seconds until
   it's done (a Steam launch hands over and exits, so the launched process
   ending says nothing), then emits `patchwork://play-undeployed` so the
   status updates. If the launch fails, `end_play` straight away.
2. **The CLI**: `patchwork launch` waits for the game to exit when the
   setting's on, then takes the mods back out (`--no-wait` leaves that to
   the others; Ctrl+C says so).
3. **The daemon**: an `after-play` task, on by default, runs `after_plays`
   every minute while a game's deployed for a play (`played_targets` tells
   from the files, so it doesn't open patchwork otherwise). It keeps
   patchwork open while a game's being played or still starting, and lets
   go of it otherwise (a game whose running can't be told). What it took
   out is only in the daemon's log: it's what the setting asked for.
4. **Start-up**: the GUI and `patchwork launch`/`deploy`/`status` run
   `after_plays` first, which catches a crash, a reboot or a closed GUI
   with no daemon.

`seen` is set by whoever sees the game running (the GUI's thread, the
daemon, `game_status`), so the grace period only applies to a game that
never came up.

## Edge cases

- **Started from Steam while deployed for a play**: it's modded then. Fine:
  that's the window Play opened.
- **Another profile's Play while deployed for one**: the usual switch
  (deploying profile B over A), still marked for a play.
- **Game update while deployed**: handled like today (drift, Stale).
- **Files the game wrote into the mods' folders during play** (BepInEx
  configs, logs): left as strays, as undeploying does now; config read-back
  keeps synced settings. Worth a look in step 5.
- **Bethesda**: `plugins.txt` in AppData is a deployed root, so undeploying
  restores the original. LOOT/tool output captured as usual.
- **Slow deployers**: Hitman's deploy is minutes even with the build kept
  (placing 20 GB of chunk files). The setting's help says so; a game whose
  deploy is slow could say so in its definition later.

## Order of work

1. Core (built): `GameInstall::play_only`, `DeployState::play`,
   `DeployPlan::for_play`/`after_play`, `Patchwork::{plays_only, for_play,
   play_started, after_play, end_play, after_plays}` keeping build and
   baseline; `game_status` notes `seen`. Tests in
   `patchwork/tests/play.rs`.
2. GUI (built): the game setting (Launching, hidden for games whose
   profiles have their own folders); `deploy`'s `for_play`, which Play's
   deploy sets; `launch_game` calls `play_started`, follows the game
   (`patchwork-gui/src/play.rs`, `end_play` once a directly started game's
   process exits) and `end_play`s a launch that failed; start-up sweep
   (which also follows games still running); "Mods go in when you press
   Play" / "Deployed for this play" wording, Deploy not highlighted and
   cards Ready between plays; "Mods kept in" wording for a Deploy by hand.
   Open: a "Mods only while playing" checkbox in Play's menu (suggested,
   not agreed); keep-up-to-date passes skip a profile
   that isn't deployed, so between plays it isn't kept up to date.
3. CLI (built): `game set <game> play_only true` (refused for games
   whose profiles have folders of their own; `game unset` turns it off);
   `launch` deploys for the play (unless a Deploy by hand kept the mods
   in), waits for the game to exit and takes them out, `end_play`s a
   launch that failed; `--no-wait` and Ctrl+C leave it to the others;
   `launch`, `deploy` and `status` sweep first; `status` says "only for
   this play" / "kept in". `play_started` only restarts a play, so Play
   leaves a Deploy by hand in (it used to turn it into a play, against
   the decision above). Test: `mods_can_be_in_only_while_playing` in the
   CLI's e2e tests.
4. Daemon (built): the `after-play` task (`patchwork-daemon/src/play.rs`),
   on by default, and core's `played_targets(paths)` for telling without
   opening patchwork. Errors are logged once per game until they change.
   While the app or `patchwork launch` is following a play, the daemon's
   paused anyway; it's for when neither is.
5. Try it: a hardlink game through Steam (RoR2 or Skyrim), FTL (built),
   and closing the GUI while the game runs.
