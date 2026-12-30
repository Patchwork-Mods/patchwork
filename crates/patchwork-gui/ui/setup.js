// The open profile's part of the Settings page (see settingspage.js): renaming it and the like, then how its
// game is set up to run: what it picks for the game's [env] axes (its mod
// loader, say), its channel (whether betas count as updates), how it's
// kept up to date, whether it's deployed to an instance of its own, its
// starting files (a modpack's settings), and its own settings for what
// starts it there (Java's memory, say). Like the CLI's `env`, `profile
// keep`, `instance`, `starting-files` and `runner`. Each change is saved as it's made,
// and can be undone (see autosave.js).

import {
  errorText,
  invoke,
  invokeResolving,
  offerKeepInBackground,
  run,
  state,
  status,
  windowFixes,
} from "./state.js";
import { $, h } from "./dom.js";
import { openProfile, runProfileAction, showProfile, switchProfile } from "./profile.js";
import { askSwitch, backUp, worthAsking } from "./envswitch.js";
import { freeName } from "./profilestart.js";
import { go } from "./nav.js";
import { defineScope, openSettingsPage } from "./settingspage.js";
import { deployProfile } from "./deploy.js";
import { autosave } from "./autosave.js";
import { describe, readSetting, settingField } from "./settings.js";
import { t } from "./i18n.js";
import { size } from "./locations.js";

const page = $("#settings-profile");
const form = $("#profile-settings-form");
// a profile's settings are undone with its mods' changes, wherever they're
// changed from
const saving = autosave(page, { history: (id) => id });

/** A runner setting under a name of its own, apart from the env axes. */
const runnerSetting = (setting) => ({ ...setting, key: `runner-${setting.key}` });

/** core's EnvDefs::VERSION: the axis that's the game's own version. */
const VERSION = "version";

/**
 * A short line on what profile `p` runs on, for under its name, like
 * "1.21.1 · fabric 0.16.9": what each axis is now, whether picked or left
 * to Auto, the game's version first. Axes the game keeps out of it
 * (`summary = false`) are left out, and ones shown `with` another come
 * after it. A version it has to pick and hasn't says so.
 */
export function setupSummary(p) {
  const env = p.setup.env;
  const shown = env.filter((a) => a.summary && !a.with && (a.current || !a.auto));
  shown.sort((a, b) => (b.id === VERSION) - (a.id === VERSION));
  return shown
    .map((a) =>
      a.current
        ? [a.current, ...env.filter((w) => w.with === a.id && w.current).map((w) => w.current)].join(" ")
        : t("profile-meta-env-unpicked", { axis: a.name }),
    )
    .join(" · ");
}

/** The value Option… in an axis's list stands for: typing one that isn't listed. */
const OTHER = "\u0000other";

/**
 * What the Auto option of `axis` says: what it's on now, and what it'd
 * move to the next time it's set up (`next`, from `profile_env_auto`) if
 * that's something else. Where it's picked, what it's on is the pick, so
 * only what Auto would be is said.
 */
function autoLabel(axis, next) {
  const now = axis.picked ? null : axis.current;
  if (now && next && next !== now) return t("profile-settings-env-auto-next", { value: now, next });
  const value = now ?? next ?? axis.default;
  return value ? t("profile-settings-env-auto-is", { value }) : t("profile-settings-env-auto");
}

/** What a value of an axis is called in its list, with its note ("latest") and how many mods are ready for it. */
function valueLabel(value, note, counts) {
  if (counts) {
    return note
      ? t("profile-settings-value-note-ready", { value, note, ...counts })
      : t("profile-settings-choice-ready", { value, ...counts });
  }
  return note ? t("profile-settings-value-note", { value, note }) : value;
}

/**
 * The options of `axis`'s list: Auto (or, where it can't be left to Auto,
 * a prompt to pick one while nothing is), then `list` (its values, as
 * `{ value, note }`), with the pick kept in if it isn't among them, then
 * Other… for one that isn't listed, for axes without choices of their own.
 */
function axisOptions(axis, list, next) {
  const options = [];
  if (axis.auto) options.push(h("option", { value: "" }, autoLabel(axis, next)));
  else if (!axis.picked) options.push(h("option", { value: "", disabled: true }, t("profile-settings-env-pick")));
  const values = list ?? [];
  for (const v of values) {
    options.push(h("option", { value: v.value, "data-note": v.note ?? null }, valueLabel(v.value, v.note)));
  }
  if (axis.picked && !values.some((v) => v.value === axis.picked)) {
    options.push(h("option", { value: axis.picked }, axis.picked));
  }
  if (!axis.choices.length) options.push(h("option", { value: OTHER }, t("profile-settings-env-other")));
  return options;
}

/**
 * The list for one env axis, named after its id: Auto (what it is now),
 * then what it can be. Axes without choices of their own (versions) are
 * filled in with what patchwork can set up once loadValues() has looked
 * them up, and Other… gives a box to type one in.
 */
function axisField(axis) {
  const id = `profile-env-${axis.id}`;
  const list = axis.choices.length ? axis.choices.map((value) => ({ value })) : null;
  const select = h("select", { id, name: axis.id }, ...axisOptions(axis, list, null));
  select.value = axis.picked ?? "";
  return h("div", { class: "field" }, h("label", { for: id }, axis.name), select);
}

/** A box to type a value of `axis` in, in place of its list (see OTHER). */
function otherField(axis, select) {
  const input = h("input", {
    id: select.id,
    name: axis.id,
    autocomplete: "off",
    spellcheck: "false",
    placeholder: t("profile-settings-env-other-placeholder"),
  });
  // what's saved goes in as defaultValue (see autosave.js)
  input.defaultValue = axis.picked ?? "";
  input.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    input.replaceWith(select);
    select.value = axis.picked ?? "";
    select.focus();
  });
  return input;
}

/**
 * What's been looked up for each axis without choices since the tab was
 * filled in for another profile, by profile, axis and the picks it was
 * looked up with, as promises; and what Auto would move to, by profile
 * and picks.
 */
const values = new Map();
const autos = new Map();

/**
 * How ready profiles' mods are for each value of their axes (from
 * `profile_env_readiness`), by profile, picks, mods turned on and values
 * asked about, as promises.
 */
const readiness = new Map();

/** `invoke(command, args)`, once per `key` in `cache`; null if it fails (offline, say), to try again next time. */
function lookUp(cache, key, command, args) {
  if (!cache.has(key)) {
    cache.set(
      key,
      invoke(command, args).catch(() => {
        cache.delete(key);
        return null;
      }),
    );
  }
  return cache.get(key);
}

/** The select for `axis` of the open profile, if it's showing one. */
const selectOf = (axis) => {
  const field = form.elements[axis.id];
  return field?.matches?.("select") ? field : null;
};

/**
 * Fills in the lists of values to pick for profile `p`'s axes without
 * choices, and what Auto would move to, then says next to each value of
 * every axis how many of its mods are ready for it.
 */
function loadValues(p) {
  const picks = JSON.stringify(p.setup.env.map((a) => [a.id, a.picked]));
  const auto = p.setup.env.some((a) => a.auto && !a.picked)
    ? lookUp(autos, `${p.id}\n${picks}`, "profile_env_auto", { id: p.id })
    : Promise.resolve(null);
  const lists = p.setup.env.map((axis) => {
    if (axis.choices.length) return Promise.resolve(axis.choices.map((value) => ({ value })));
    const key = `${p.id}\n${axis.id}\n${picks}`;
    return lookUp(values, key, "profile_env_values", { id: p.id, axis: axis.id });
  });
  const fillIn = async (axis, i) => {
    const [list, next] = await Promise.all([lists[i], auto]);
    const select = selectOf(axis);
    if (!select || state.profile?.id !== p.id || (!list && !next?.[axis.id])) return;
    // what's showing may be a choice that's still being saved
    const showing = select.value;
    select.replaceChildren(...axisOptions(axis, list, next?.[axis.id]));
    select.value = showing;
  };
  Promise.all(p.setup.env.map(fillIn)).then(async () =>
    loadReadiness(p, picks, await Promise.all(lists)),
  );
}

/**
 * Asks how ready profile `p`'s mods are for each of `lists` (the values of
 * each of its axes, in order, or null where they aren't known) and shows it
 * next to each value, for axes where it tells them apart.
 */
async function loadReadiness(p, picks, lists) {
  const candidates = {};
  p.setup.env.forEach((axis, i) => {
    if (lists[i]?.length) candidates[axis.id] = lists[i].map((v) => v.value);
  });
  if (!Object.keys(candidates).length || !p.mods.some((m) => m.enabled)) return;
  const on = p.mods.filter((m) => m.enabled).map((m) => m.name);
  const key = JSON.stringify([p.id, picks, on, candidates]);
  const found = await lookUp(readiness, key, "profile_env_readiness", { id: p.id, candidates });
  if (!found || state.profile?.id !== p.id) return;
  for (const axis of p.setup.env) {
    const byValue = found[axis.id];
    if (!byValue) continue;
    const known = (r) => r.ready + r.unfit.length;
    // where every value has everything ready, it says nothing
    if (!Object.values(byValue).some((r) => r.ready < known(r))) continue;
    for (const option of selectOf(axis)?.options ?? []) {
      const r = byValue[option.value];
      if (!r || !known(r)) continue;
      option.textContent = valueLabel(option.value, option.dataset.note, { ready: r.ready, total: known(r) });
    }
  }
}

/** The instance select's value for how profile `p` is set: "" for the game's default. */
function instanceValue(p) {
  const inst = p.setup.instance;
  if (!inst || inst.on === inst.default) return "";
  return inst.on ? "on" : "off";
}

/** Fills the form in for profile `p`, as it's saved. */
function fill(p) {
  form.elements.channel.value = p.channel ?? "release";
  form.elements.keep.value = p.setup.keep;
  $("#profile-settings-env").hidden = !p.setup.env.length;
  $("#profile-settings-axes").replaceChildren(...p.setup.env.map(axisField));
  loadValues(p);

  const inst = p.setup.instance;
  $("#profile-settings-instance").hidden = !inst;
  if (inst) {
    const select = form.elements.instance;
    select.options[0].textContent = t("profile-settings-instance-default", { own: inst.default ? "yes" : "no" });
    select.value = instanceValue(p);
    $("#profile-settings-dir").textContent = t("profile-settings-dir", { path: inst.dir });
  }

  fillStarting(p);

  const runner = p.setup.runner;
  $("#profile-settings-runner").hidden = !runner?.settings.length;
  $("#profile-settings-runner-name").textContent = runner ? runner.name : t("profile-settings-runner");
  $("#profile-settings-runner-fields").replaceChildren(...(runner?.settings ?? []).map((s) => runnerField(runner, s)));
}

/**
 * The field for the profile's own runner `setting`, saying what of the
 * game's it replaces, or that what's showing is the game's, with a button
 * to go back to the game's when it has a value of its own.
 */
function runnerField(runner, setting) {
  const field = settingField(runnerSetting(setting), { idPrefix: "profile-runner" });
  const game = runner.game?.[setting.key];
  const own = setting.value != null;
  if (!own && game == null) return field;
  const note = !own
    ? t("profile-settings-runner-game")
    : game != null
      ? t("profile-settings-runner-replaces", { value: describe(setting, game) })
      : setting.default != null
        ? t("profile-settings-runner-replaces-default-value", { value: describe(setting, setting.default) })
        : t("profile-settings-runner-replaces-default");
  const reset =
    own &&
    h(
      "button",
      { type: "button", class: "link", onclick: () => resetRunnerSetting(setting.key).catch(() => {}) },
      t(game != null ? "profile-settings-runner-use-game" : "profile-settings-runner-reset"),
    );
  field.append(h("small", { class: "muted" }, note, reset && " ", reset));
  return field;
}

/** Takes the open profile's own value for runner setting `key` away, so
 *  it's the game's again. */
function resetRunnerSetting(key) {
  const id = state.profile.id;
  const input = form.elements[runnerSetting({ key }).key];
  return saving.change(saving.labelOf(input), async () => {
    const before = state.profile.setup.runner?.settings.find((s) => s.key === key)?.value ?? null;
    if (before == null) return null;
    await setRunnerSetting(id, key, null);
    return { undo: () => setRunnerSetting(id, key, before), redo: () => setRunnerSetting(id, key, null) };
  });
}

$("#profile-settings-game").addEventListener("click", async () => {
  try {
    await openSettingsPage({ scope: "game", tab: "general" });
    $("#game-settings-launching").scrollIntoView({ block: "start" });
  } catch (err) {
    status(errorText(err), true);
  }
});

/** The Starting files line, for profile `p`'s starting files, if it has any. */
function fillStarting(p) {
  const files = p.setup.startingFiles;
  $("#profile-settings-starting").hidden = !files;
  if (!files) return;
  $("#profile-settings-starting-summary").textContent =
    files.files == null
      ? t("profile-settings-starting-on-the-way")
      : !files.instance
        ? t("profile-settings-starting-no-instance")
        : t("profile-settings-starting-summary", { count: files.files, size: size(files.bytes ?? 0) });
  $("#profile-settings-starting-copy").disabled = files.files == null || !files.instance;
}

/** Sets profile `id`'s starting files to the tree `hash`, or forgets them with null. */
const setStarting = (id, hash) => update(id, () => invoke("set_profile_starting_files", { id, hash }));

$("#profile-settings-starting-copy").addEventListener("click", async () => {
  const id = state.profile.id;
  try {
    const count = await invoke("copy_profile_starting_files", { id });
    status(t("profile-settings-starting-copied", { count }));
  } catch (err) {
    status(errorText(err), true);
  }
});

$("#profile-settings-starting-forget").addEventListener("click", () => {
  const id = state.profile.id;
  saving.change(t("autosave-label-starting-files"), async () => {
    const before = state.profile.setup.startingFiles?.hash ?? null;
    if (!before) return null;
    await setStarting(id, null);
    return { undo: () => setStarting(id, before), redo: () => setStarting(id, null) };
  });
});

$("#profile-settings-open").addEventListener("click", () =>
  invoke("open_profile_folder", { profile: state.profile.id }).catch(() =>
    status(t("profile-settings-no-dir"), true),
  ),
);

/** The profile the form was last filled in for. */
let shown = null;

/**
 * Fills the form in for the open profile, as it's saved: afresh for
 * another profile, otherwise keeping focus and typing that isn't saved
 * yet. Run each time the part's shown in Settings, and each time the
 * profile is while it's showing (see profileChanged() in settingspage.js).
 */
async function showSetup() {
  const p = state.profile;
  if (!p) return;
  if (shown !== p.id) {
    shown = p.id;
    values.clear();
    saving.use(p.id);
    saving.hideError();
    fill(p);
    return;
  }
  await saving.refill(() => fill(p));
}

defineScope("profile", {
  title: () => state.profile?.name ?? "",
  sections: () => [["general", "profile-settings-tab-general"]],
  load: showSetup,
});

// Rename, Duplicate, ... do what the profile's right-click menu does.
for (const button of page.querySelectorAll("[data-profile-action]")) {
  button.addEventListener("click", () => runProfileAction(button.dataset.profileAction));
}

// A blocker's Open profile settings (see state.js). What it was for is
// tried again once the settings are saved, by whoever does it.
windowFixes.profileSettings = async () => {
  // Importing in the New profile dialog, there's no profile yet (the one
  // open is another): the dialog has the same picks (see profilestart.js).
  if ($("#new-profile-dialog").open) {
    document.dispatchEvent(new CustomEvent("pw-import-pick-env"));
    return false;
  }
  await openSettingsPage({ scope: "profile" });
  return false;
};

// An issue's Update mods for it (see state.js): the game updated since the
// profile was deployed, so its mods move to versions that fit the version
// installed now, once the Switch dialog has shown what that does (if
// there's anything to show), and it's deployed again.
windowFixes.migrate = async (_fix, id) => {
  status(t("switch-checking"));
  const [p, plan] = await Promise.all([
    invoke("profile", { id }),
    invokeResolving("plan_profile_env", { id, picks: {} }),
  ]);
  let { actions, backup } = plan;
  if (worthAsking(p, plan)) {
    const choice = await askSwitch(p, plan, { gameUpdate: true });
    if (!choice) {
      status(t("status-ready"));
      return false;
    }
    ({ actions, backup } = choice);
  }
  if (plan.changesEnv) {
    await backUp(id, backup);
    status(t("switch-updating", { profile: p.name }));
    await update(id, () => invokeResolving("follow_game_update", { id, actions }));
  }
  await deployProfile(id);
  return false;
};

/**
 * Saves a change to profile `id` with `save()`, which resolves to the
 * profile as it is then, and shows it. If it fails, some of it may have
 * been saved, so the profile's loaded again.
 */
async function update(id, save) {
  let detail;
  try {
    detail = await save();
  } catch (err) {
    // which shows it again, so the tab's filled in as it's saved
    await openProfile(id).catch(() => {});
    throw err;
  }
  if (!detail || state.profile?.id !== id) return;
  showProfile(detail);
}

/** Where profile `id` is deployed: "" for the game's default, "on" or "off". */
const setInstance = (id, value) =>
  update(id, () => invoke("set_profile_instance", { id, on: value === "" ? null : value === "on" }));

/** Sets profile `id`'s channel (`release`, `beta` or `alpha`). */
const setChannel = (id, channel) => update(id, () => invoke("set_profile_channel", { id, channel }));

/**
 * Sets how profile `id` is kept up to date (`off`, `deploy` or `update`).
 * Turning it on offers to turn on background updates too, if they're off,
 * without holding up the save.
 */
async function setKeep(id, level) {
  await update(id, () => invoke("set_keep_up_to_date", { id, level }));
  if (level === "off") return;
  offerKeepInBackground(id).then((on) => on && update(id, () => invoke("profile", { id })));
}

/** Sets profile `id`'s own runner setting `key` to `value`, or null for the game's. */
const setRunnerSetting = (id, key, value) =>
  update(id, () => invoke("set_profile_runner_setting", { id, key, value }));

/**
 * Switches open profile `p` to `value` (null for the default) for env axis
 * `axis`, once the Switch dialog (envswitch.js) has shown what that does to
 * its mods, if there's anything to show. Resolves as autosave's change()
 * wants: null if nothing was switched (cancelled, or a copy was switched
 * instead), otherwise how to undo it, which puts every file the switch
 * changed back as it was (see undo.rs), mods turned off or removed too.
 */
async function switchAxis(p, axis, value) {
  const id = p.id;
  const picks = { [axis]: value };
  status(t("switch-checking"));
  const plan = await invokeResolving("plan_profile_env", { id, picks });
  let choice = { copy: false, actions: plan.actions, backup: plan.backup };
  if (worthAsking(p, plan)) {
    choice = await askSwitch(p, plan, { picks });
    if (!choice) {
      status(t("status-ready"));
      return null;
    }
  }
  if (choice.copy) {
    await switchCopy(p, picks, choice.actions, choice.backup);
    return null;
  }
  await backUp(id, choice.backup);
  status(t("switch-switching", { profile: p.name }));
  const n = await invoke("begin_change").catch(() => null);
  let changed = false;
  try {
    await update(id, () => invokeResolving("set_profile_env", { id, picks, actions: choice.actions }));
  } finally {
    changed = n !== null && (await invoke("end_change", { n }).catch(() => false));
  }
  if (!changed) return null;
  const step = (redo) =>
    update(id, async () => {
      await invoke("undo_change", { n, redo });
      return invoke("profile", { id });
    });
  return { undo: () => step(false), redo: () => step(true), message: t("switch-done", { profile: p.name }) };
}

/**
 * Makes a copy of profile `p`, switches it to `picks`, doing `actions` to
 * its mods, and opens it, backing up `backup` from where the copy deploys
 * first (which is nothing, for a copy with an instance of its own). If
 * switching fails, the copy's kept as it was made, to try again in.
 */
async function switchCopy(p, picks, actions, backup) {
  const name = freeName(
    p.game,
    t("profile-copy-name", { profile: p.name }),
    (n) => t("profile-copy-name-n", { profile: p.name, n }),
  );
  const id = await invoke("duplicate_profile", { id: p.id, name });
  state.overview = await run("overview");
  await go(() => switchProfile(id));
  await backUp(id, backup);
  status(t("switch-switching", { profile: name }));
  showProfile(await invokeResolving("set_profile_env", { id, picks, actions }));
  status(t("switch-copied", { name, profile: p.name }));
}

// Deploy location saves as it changes, which can be refused (while it's
// deployed); so do the picks, which can take a while, as relocking for
// them can mean downloading.
saving.watch(form, (field) => {
  const p = state.profile;
  const id = p.id;
  if (field.name === "channel") {
    return saving.change(saving.labelOf(field), async () => {
      const before = state.profile.channel ?? "release";
      const value = field.value;
      if (value === before) return null;
      await setChannel(id, value);
      return { undo: () => setChannel(id, before), redo: () => setChannel(id, value) };
    });
  }
  if (field.name === "keep") {
    return saving.change(saving.labelOf(field), async () => {
      const before = state.profile.setup.keep;
      const value = field.value;
      if (value === before) return null;
      await setKeep(id, value);
      return { undo: () => setKeep(id, before), redo: () => setKeep(id, value) };
    });
  }
  if (field.name === "instance") {
    return saving.change(saving.labelOf(field), async () => {
      const before = instanceValue(state.profile);
      const value = field.value;
      if (value === before) return null;
      await setInstance(id, value);
      return { undo: () => setInstance(id, before), redo: () => setInstance(id, value) };
    });
  }
  const setting = p.setup.runner?.settings.find((s) => runnerSetting(s).key === field.name);
  if (setting) {
    return saving.change(saving.labelOf(field), async () => {
      const before = state.profile.setup.runner?.settings.find((s) => s.key === setting.key)?.value ?? null;
      const value = readSetting(form, runnerSetting(setting)) ?? null;
      if (value === before) return null;
      await setRunnerSetting(id, setting.key, value);
      return {
        undo: () => setRunnerSetting(id, setting.key, before),
        redo: () => setRunnerSetting(id, setting.key, value),
      };
    });
  }
  const axis = p.setup.env.find((a) => a.id === field.name);
  if (!axis) return false;
  // Other… gives a box to type a version in, which saves on Enter or
  // leaving it
  if (field.value === OTHER) {
    const input = otherField(axis, field);
    field.replaceWith(input);
    input.focus();
    return false;
  }
  return saving.change(saving.labelOf(field), async () => {
    const before = state.profile.setup.env.find((a) => a.id === axis.id)?.picked ?? null;
    const value = field.value.trim() || null;
    // one that can't be left to Auto stays as it is
    if (value === before || (!value && !axis.auto)) {
      resetField(field, before);
      return null;
    }
    try {
      const saved = await switchAxis(state.profile, axis.id, value);
      if (!saved && state.profile?.id === id) resetField(field, before);
      return saved;
    } catch (err) {
      if (state.profile?.id === id) resetField(field, state.profile.setup.env.find((a) => a.id === axis.id)?.picked);
      throw err;
    }
  });
});

/** Puts an axis's field back to `picked` (null or undefined: the default), as it's saved. */
function resetField(field, picked) {
  field.value = picked ?? "";
  if (field.matches("input")) field.defaultValue = field.value;
}
