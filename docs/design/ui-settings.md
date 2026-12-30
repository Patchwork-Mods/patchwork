# UI settings, customizable cards and loadouts

Status (2026-12-30): steps 1 to 3 of the order of work built; 1 and 2
committed, none seen running. Changes from the first sketch: prefs live at their own paths
in `gui.toml` rather than under `[prefs]`; scroll direction is left out
(see Open questions).

## The problem

Three TODO items share one foundation:

- far more settings and customization for the UI in general
- a customizable overview: choosing what each profile card shows
- settings "loadouts" that are easy to switch between

Right now the GUI's own preferences live in three places:

- `<config>/gui.toml` (`GuiPrefs` in `patchwork-gui/src/themes.rs`): theme,
  mode, density, reduce motion, sidebar picture, advanced, favorites,
  hidden mods, profile order
- `<config>/app.toml` (core): language, in-game settings default
- `localStorage`: mods view and order, game sort, show hidden mods,
  dependencies open, collapsed folders, collapsed "others", and so on

Each one is wired up by hand, with its own Tauri command, its own field
on the Settings page and its own way of being applied. Adding a dozen more
that way would be slow, and loadouts couldn't be built on top at all,
because there's no single list of what a "setting of the app" is.

## The model

### Preferences: one schema

Every GUI preference is declared once in Rust (`patchwork-gui/src/prefs.rs`)
as a `PrefSpec`, using core's `SettingSpec` kinds (bool, choice, text) plus
some kinds only the GUI needs:

```rust
PrefSpec::new("overview.card.parts", PrefKind::Parts(CARD_PARTS))
    .section(Section::Layout)
    .default(&["pictures", "runs_with", "contents", "ready", "played", "play"])
    .css(Css::None)         // or Css::Attr("density") → data-density on :root
    .loadout(Group::Layout) // which loadout group it belongs to; None = never in one
```

- **Kinds**: `Bool`, `Choice`, `Number { min, max, step }`, `Color`,
  `Parts(&[part])` (an ordered list where each part is shown or hidden, for
  cards and rows).
- **Values** stay in `gui.toml`, and a pref's id is its dotted path there
  (`theme.density` is `density` in `[theme]`, `mods.view` is `view` in
  `[mods]`). So the typed views of the file (`GuiPrefs`, `ThemePrefs`)
  read the same values and nobody's file needs migrating. Only values that
  differ from the default are written, so changing a default reaches
  everyone who never touched it. Unknown keys are kept.
- **One way in and out**: the commands `prefs()` (schema + values) and
  `set_pref(id, value)` (`null` puts it back to its default). Each change
  emits `patchwork://prefs` so other windows and open pages update.
  theme.js still saves `[theme]` whole through `set_theme_prefs` and keeps
  its own copy; before loadouts (step 5) can set `theme.*`, theme.js has to
  go through prefs or at least re-read on `patchwork://prefs`.
- **`prefs.js`** on the JS side: `pref(id)`, `setPref(id, v)`,
  `onPref(id, fn)`. Prefs marked with `css` are put on `:root` as
  `data-*` attributes or `--pw-*` variables, the way density and reduce
  motion already are. Those become public theme API, so their names are
  picked with care.
- **The Settings page draws itself from the schema**: Appearance, Layout
  and Behaviour sections list their prefs with `settingField`, so a new
  pref is one `PrefSpec` and the code that reads it, nothing more.
  Undo comes from autosave.js / changes.js as it does now.

### Preferences vs view state

Not everything in `localStorage` is a preference. The rule:

- **Preference**: what the user would set once and expect to stay put, on
  every computer: default mods view, default sort, game sort, show hidden
  mods. These move into the schema.
- **View state**: where they left things: collapsed folders, dependencies
  open, scroll positions. This stays in `localStorage`, isn't in Settings
  and is never in a loadout.

A one-time migration copies the preference keys from `localStorage` into
`gui.toml` and removes them.

### What can be customized (first batch)

Defaults stay as they are now (the declutter work holds); customization
mostly lets people add back or take away, not add hover-only controls (see
the no-hover-reveal rule in ux.md).

- **Profile cards** (overview): which parts show and in what order:
  mods' pictures, runs-with (loader/version), contents counts, ready to
  play, last played, Play button; card size (compact / normal / large).
  Edited on a live preview card in Settings → Layout: toggle each part,
  drag to reorder. The card's right-click menu gets "Customize cards…",
  which opens that section.
- **Mod rows**: which bits a row shows (icon, version, author, source,
  update mark, conflict mark, size) and the default view and sort.
- **Game picker**: card size, default sort, whether unsupported games show.
- **Sidebar**: starts collapsed, game picture.
- **Behaviour**: confirm before removing mods, swipe navigation on/off,
  scroll direction (follow the system / natural / traditional; also a TODO
  item), Enter on the game search opens the first game (TODO item).
- **Look**: font scale, alongside density and reduce motion.

Customization is app-wide at first. A per-game override (as themes
already have) fits the schema later: `[prefs.games.<game>]` over `[prefs]`.
See open questions.

## Loadouts

A **loadout** is a named set of preference values you can switch to in one
step: "Compact laptop", "Big screen", "Streaming" (minimal, no NSFW
pictures, large text).

- **Groups**: each `PrefSpec` names its loadout group: **Look** (theme,
  mode, density, font scale, accent), **Layout** (cards, rows, sidebar,
  views) or **Behaviour**. Saving a loadout asks which groups to include,
  all of them ticked by default. Applying one sets every pref in its
  groups (missing ones go back to their default) and leaves the other
  groups alone. So a "Look only" loadout works like a theme preset, and
  loadouts can be combined without surprises.
- **Never included**: accounts, API keys, folders, sync, daemon, favorites,
  hidden mods, profile order: these are data, not preferences
  (`loadout: None`).
- **Storage**: one file per loadout, `<config>/loadouts/<id>.toml`, with
  `name`, `groups` and the values. They're plain files, so they can be
  copied, shared and put in a registry (`registry/loadouts/`, read only,
  like themes) with a few built in: Default, Compact.
- **Active loadout**: `gui.toml` records which one was last applied. When
  a pref in its groups changes after that, it shows as modified ("Compact
  •"), with **Update loadout** and **Save as new…**. Nothing is saved to a
  loadout behind the user's back.
- **Switching**: Settings → Loadouts lists them as cards (name, groups, a
  small swatch from its Look); it also has a quick switcher in the
  game picker's ⋯ menu and in the command list if one exists by then.
  Applying is one undo step (Ctrl+Z goes back to exactly what you had).
- **Sending**: export as a file or as a send code through the same
  mechanism profiles use (`share`). Importing shows what it would change
  before applying.

## Order of work

1. Built: `prefs.rs` + `prefs.js` + commands; the theme fields and
   `advanced` declared in the schema; Advanced, mods view and order, game
   sort and show hidden mods read and saved through it, the last four
   moved over from `localStorage` once. No visible change: that's the test.
2. Built: a pref's `shown` says which section draws it and its message
   ids (`settings-<name>`, `-note`, each choice's, `autosave-label-<name>`;
   a test checks they exist). `prefsform.js` draws Appearance, Layout and
   Behaviour from it, keeping the `#appearance-*` ids for `theme.*` prefs
   (other fields are `#pref-<id>`); choices of on/off and bools are
   checkboxes. theme.js no longer saves mode, density and the rest: it
   applies them on `onPref`, and keeps its copy of `[theme]` in step,
   since the theme, its options and games' themes still go through
   `set_theme_prefs`. New prefs: `look.zoom` (Size, the webview's zoom),
   `sidebar.start` (as left / open / collapsed), `mods.confirm_remove`
   (shared folders always ask), `games.search_enter`. Swiping moved to
   Behaviour. Not yet: game picker card size, unsupported games.
3. Built: `PrefKind::Parts`, whose value is the parts in order, a hidden
   one as `-part`; a part the value doesn't list (one added later) goes
   where it is in the default, after the one before it there (`prefParts`
   in prefs.js), so new parts reach people who customized. A pref can
   start a headed group in its section (`Shown::heading`). prefsform.js
   draws a parts pref as a list with reorder.js' drag handles (arrow keys
   move too) and checkboxes, a "Back to the default" link, and a preview
   from whoever draws the parts (`setPreview`). Prefs `overview.card.size`
   (normal / compact / large, `data-size` on `.profile-grid`, theme API)
   and `overview.card.parts` (pictures, runs_with, contents, ready, played,
   play; last played and Play share the foot row when next to each other;
   the name and the updates badge always show). The card's right-click
   menu has Customize cards…, opening Settings → Layout. The preview is a
   made-up profile, not one of the user's.
4. Mod row customization.
5. Loadouts: save, apply, modified state, undo, built-in ones.
6. Export/import and send codes; registry loadouts.
7. Later: per-game overrides; loadouts on linked computers (over
   patchwork-sync, like follows); themes suggesting a loadout.

## Decided

- Customization is app-wide first; per-game overrides come later
  (`[prefs.games.<game>]`). Cards already hide parts with nothing to show.
- Loadouts include the theme, in the Look group, which can be left unticked.
- Loadout files sync to linked computers; each computer keeps its own
  active loadout.

## Open questions

- Scroll direction (follow the system / natural / traditional): WebKit
  does all the scrolling, and taking wheel events over to flip them is
  ruled out (it broke touchpad scrolling before). Only worth it if WebKit
  or the compositor offers a way.

- Should applying a loadout switch automatically by monitor or window
  size? Fun, but it's a trigger system: not now.
