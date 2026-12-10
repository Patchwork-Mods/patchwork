// The open profile's Settings tab: renaming it and the like, then how its
// game is set up to run: what it picks for the game's [env] axes (its mod
// loader, say), its channel (whether betas count as updates), how it's
// kept up to date, whether it's deployed to an instance of its own, and its
// own settings for what starts it there (Java's memory, say). Like the
// CLI's `env`, `profile keep`, `instance` and `runner`. Each change is saved as it's made,
// and can be undone (see autosave.js).

import { invoke, invokeResolving, offerKeepInBackground, run, state, status, windowFixes } from "./state.js";
import { $, h } from "./dom.js";
import { openProfile, runProfileAction, showProfile, switchProfile } from "./profile.js";
import { askSwitch, backUp, worthAsking } from "./envswitch.js";
import { freeName } from "./profilestart.js";
import { go } from "./nav.js";
import { selectTab } from "./browse.js";
import { deployProfile } from "./deploy.js";
import { autosave } from "./autosave.js";
import { readSetting, settingField } from "./settings.js";
import { t } from "./i18n.js";

/** The tab's key, for selectTab() in browse.js. */
export const SETTINGS_TAB = "settings";

const page = $("#tab-settings");
const form = $("#profile-settings-form");
const saving = autosave(page);

/** A runner setting under a name of its own, apart from the env axes. */
const runnerSetting = (setting) => ({ ...setting, key: `runner-${setting.key}` });

/**
 * A short line on what profile `p` runs with, for under its name, like
 * "fabric · 1.21.1". Values the game picks by default, and axes the game
 * keeps out of it (`summary = false`), are left out.
 */
export function setupSummary(p) {
  return p.setup.env
    .filter((a) => a.picked && a.summary)
    .map((a) => a.picked)
    .join(" · ");
}

/** The id of the datalist suggesting values for env axis `axis`. */
const valuesId = (axis) => `profile-env-${axis.id}-values`;

/**
 * The select or text field for one env axis, named after its id. A text
 * field can be typed in or picked from what patchwork can set up (Minecraft
 * versions, say), once loadValues() fills its list in.
 */
function axisField(axis) {
  const id = `profile-env-${axis.id}`;
  if (axis.choices.length) {
    const select = h(
      "select",
      { id, name: axis.id },
      h("option", { value: "" }, axis.default ? t("setting-default-value", { value: axis.default }) : t("setting-default")),
      ...axis.choices.map((c) => h("option", { value: c, selected: c === axis.picked }, c)),
    );
    return h("div", { class: "field" }, h("label", { for: id }, axis.name), select);
  }
  const input = h("input", {
    id,
    name: axis.id,
    list: valuesId(axis),
    autocomplete: "off",
    spellcheck: "false",
    // core's EnvDefs::VERSION, which stands in for the version found
    placeholder: axis.default ?? t(axis.id === "version" ? "profile-settings-env-installed" : "profile-settings-env-none"),
  });
  // what's saved goes in as defaultValue (see autosave.js)
  input.defaultValue = axis.picked ?? "";
  return h("div", { class: "field" }, h("label", { for: id }, axis.name), input, h("datalist", { id: valuesId(axis) }));
}

/**
 * What's been looked up for each text axis since the tab was filled in for
 * another profile, by
 * profile, axis and the picks it was looked up with, as promises.
 */
const values = new Map();

/**
 * How ready profiles' mods are for each value of their axes (from
 * `profile_env_readiness`), by profile, picks, mods turned on and values
 * asked about, as promises.
 */
const readiness = new Map();

/**
 * Fills in the lists of values to pick for profile `p`'s text axes, then
 * says next to each value of every axis how many of its mods are ready for
 * it.
 */
function loadValues(p) {
  const picks = JSON.stringify(p.setup.env.map((a) => [a.id, a.picked]));
  const lists = p.setup.env.map((axis) => {
    if (axis.choices.length) return Promise.resolve(axis.choices.map((value) => ({ value })));
    const key = `${p.id}\n${axis.id}\n${picks}`;
    if (!values.has(key)) {
      values.set(
        key,
        invoke("profile_env_values", { id: p.id, axis: axis.id }).catch(() => {
          values.delete(key); // offline, say; try again next time
          return null;
        }),
      );
    }
    return values.get(key).then((list) => {
      const datalist = document.getElementById(valuesId(axis));
      if (list && datalist && state.profile?.id === p.id) {
        datalist.replaceChildren(...list.map((v) => h("option", { value: v.value, label: v.note ?? null })));
      }
      return list;
    });
  });
  Promise.all(lists).then((found) => loadReadiness(p, picks, found));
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
  if (!readiness.has(key)) {
    readiness.set(
      key,
      invoke("profile_env_readiness", { id: p.id, candidates }).catch(() => {
        readiness.delete(key);
        return null;
      }),
    );
  }
  const found = await readiness.get(key);
  if (!found || state.profile?.id !== p.id) return;
  p.setup.env.forEach((axis, i) => {
    const byValue = found[axis.id];
    if (!byValue) return;
    const known = (r) => r.ready + r.unfit.length;
    // where every value has everything ready, it says nothing
    if (!Object.values(byValue).some((r) => r.ready < known(r))) return;
    const ready = (value) => {
      const r = byValue[value];
      return r && known(r) ? { ready: r.ready, total: known(r) } : null;
    };
    if (axis.choices.length) {
      const select = form.elements[axis.id];
      for (const option of select?.options ?? []) {
        const counts = option.value && ready(option.value);
        if (counts) option.textContent = t("profile-settings-choice-ready", { value: option.value, ...counts });
      }
      return;
    }
    const datalist = document.getElementById(valuesId(axis));
    lists[i].forEach((v, n) => {
      const counts = ready(v.value);
      const option = datalist?.children[n];
      if (!counts || option?.value !== v.value) return;
      option.label = v.note
        ? t("profile-settings-value-note-ready", { note: v.note, ...counts })
        : t("profile-settings-value-ready", counts);
    });
  });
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

  const runner = p.setup.runner;
  $("#profile-settings-runner").hidden = !runner?.settings.length;
  $("#profile-settings-runner-name").textContent = runner ? runner.name : t("profile-settings-runner");
  $("#profile-settings-runner-fields").replaceChildren(
    ...(runner?.settings ?? []).map((s) => settingField(runnerSetting(s), { idPrefix: "profile-runner" })),
  );
}

$("#profile-settings-open").addEventListener("click", () =>
  invoke("open_profile_folder", { profile: state.profile.id }).catch(() =>
    status(t("profile-settings-no-dir"), true),
  ),
);

/** The profile the tab was last filled in for. */
let shown = null;

/**
 * Fills the tab in for the open profile, as it's saved: afresh for another
 * profile, otherwise keeping focus and typing that isn't saved yet. Run by
 * selectTab() each time the tab's shown, and so each time the profile is.
 */
export async function showSetup() {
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

/**
 * Called by selectTab() when the tab's left: typing that isn't saved yet
 * is saved, as closing a settings dialog does (see autosave.js).
 */
export function leaveSetup() {
  page.dispatchEvent(new Event("close"));
}

// Rename, Duplicate, ... do what the profile's right-click menu does.
for (const button of page.querySelectorAll("[data-profile-action]")) {
  button.addEventListener("click", () => runProfileAction(button.dataset.profileAction));
}

// A blocker's Open profile settings (see state.js). What it was for is
// tried again once the settings are saved, by whoever does it.
windowFixes.profileSettings = async () => {
  selectTab(SETTINGS_TAB);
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

// Picking one of a text axis's values saves it at once, as a select would;
// typing saves on Enter or leaving the field.
form.addEventListener("input", (e) => {
  const field = e.target;
  if (!field.list || !state.profile?.setup.env.some((a) => a.id === field.name)) return;
  const picked = !e.inputType || e.inputType === "insertReplacementText";
  if (picked) field.dispatchEvent(new Event("change", { bubbles: true }));
});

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
  return saving.change(saving.labelOf(field), async () => {
    const before = state.profile.setup.env.find((a) => a.id === axis.id)?.picked ?? null;
    const value = field.value.trim() || null;
    if (value === before) return null;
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
