// A mod's choices, from the button on its card or row for them (Installer,
// for a FOMOD installer): a page at a time, like the installers mods were
// made for. Also a config file's settings, from the Config tab (config.js),
// which are one page of fields. Each change is worked out again by main.rs (the extension in
// core), since picks can show or hide later pages and change what can be
// picked. Nothing's saved until the last page's Save. Nothing here knows
// what the choices are for; it draws the form core hands it: groups of items
// to pick, or of fields to set. A config file's settings can come from the
// shared folders (sets) the profile includes, and changes can be saved in
// one of those instead of the profile, for every profile that includes it.
// A synced profile's can be saved as the person's own (its personal layer),
// which only their computers have and which win over everyone's.

import { $, h } from "./dom.js";
import { colorPicker } from "./colorpick.js";
import { run, state, status } from "./state.js";
import { showProfile } from "./profile.js";
import { refreshList } from "./list.js";
import { reopens } from "./nav.js";
import { t } from "./i18n.js";

/**
 * The form being shown: the mod and choices it's for (or the config file's
 * `path`), what's picked so far, the page that's showing, and the pictures
 * already fetched, by path in the mod.
 */
let open = null;
/** The latest load, so an older one finishing late is ignored. */
let loads = 0;

/** Past this many groups on a page, they fold away (all but the first),
 * like a shader pack's many pages. They do too when some are within
 * others. */
const FOLD_PAST = 3;
/** Past this many settings on a page, there's a box to filter them. */
const FILTER_PAST = 20;

/** The message saying how many of a group's choices can be picked. */
const RULES = {
  exactlyOne: "options-rule-exactly-one",
  atMostOne: "options-rule-at-most-one",
  atLeastOne: "options-rule-at-least-one",
  all: "options-rule-all",
  any: "options-rule-any",
};

/** The message for each badge a choice can have. */
const STATES = {
  required: "options-state-required",
  recommended: "options-state-recommended",
  notUsable: "options-state-not-usable",
  couldBeUsable: "options-state-could-be-usable",
};

/** Mod `key` in the open profile, as it is now. */
const modKeyed = (key) => state.profile?.mods.find((m) => m.key === key);

/** Opens #options-dialog on `m`'s choices `options` (one of `m.options`),
 * starting from what's saved. */
export async function showOptions(m, options) {
  open = {
    id: state.profile.id,
    name: m.name,
    options: options.id,
    title: options.title,
    answers: null,
    view: null,
    page: 0,
    pictures: new Map(),
    // which folded groups are open, by foldKey(); the first is until it's
    // closed
    unfolded: new Map(),
  };
  $("#options-title").textContent = t("options-mod-title", { mod: m.name, title: options.title });
  $("#options-page").textContent = "";
  $("#options-groups").replaceChildren(h("p", { class: "muted" }, t("options-loading")));
  $("#options-filter").value = "";
  $("#options-filter").hidden = true;
  preview(null);
  $("#options-warnings").replaceChildren();
  $("#options-summary").textContent = "";
  $("#options-save-to").hidden = true;
  $("#options-next").disabled = true;
  $("#options-back").disabled = true;
  $("#options-dialog").showModal();
  reopens($("#options-dialog"), () => {
    const cur = modKeyed(m.key);
    const opts = cur?.options?.find((o) => o.id === options.id);
    if (opts) showOptions(cur, opts);
  });
  await load(null);
}

/** Opens #options-dialog on a config file's settings (one of those from
 * config_files in main.rs), starting from what's saved. */
export async function showConfig(file) {
  const name = file.title ?? file.path.split("/").pop();
  open = {
    id: state.profile.id,
    name,
    path: file.path,
    title: null,
    // where changes are saved: "profile" or a set's id; core's pick until
    // the first load
    to: null,
    answers: null,
    view: null,
    page: 0,
    pictures: new Map(),
    // which folded groups are open, by foldKey(); the first is until it's
    // closed
    unfolded: new Map(),
  };
  $("#options-title").textContent = t("config-title", { file: name });
  $("#options-page").textContent = file.path;
  $("#options-groups").replaceChildren(h("p", { class: "muted" }, t("options-loading")));
  $("#options-filter").value = "";
  $("#options-filter").hidden = true;
  preview(null);
  $("#options-warnings").replaceChildren();
  $("#options-summary").textContent = "";
  $("#options-save-to").hidden = true;
  $("#options-next").disabled = true;
  $("#options-back").disabled = true;
  $("#options-dialog").showModal();
  reopens($("#options-dialog"), () => showConfig(file));
  await load(null);
}

/** Works out the form for `answers` (what's saved, if null) and shows it. */
async function load(answers) {
  const cur = open;
  const seq = ++loads;
  let view;
  try {
    view = cur.path
      ? { ...(await run("config_form", { id: cur.id, path: cur.path, answers })), pictures: {} }
      : await run("mod_options", {
          id: cur.id,
          name: cur.name,
          options: cur.options,
          answers,
          have: [...cur.pictures.keys()],
        });
  } catch (e) {
    if (cur === open) $("#options-groups").replaceChildren(h("p", { class: "error" }, String(e)));
    return;
  }
  if (seq !== loads || cur !== open) return;
  for (const [path, src] of Object.entries(view.pictures)) cur.pictures.set(path, src);
  cur.view = view;
  if (cur.path && cur.to == null) cur.to = view.saveTo === "profile" ? "profile" : view.saveTo.set;
  cur.answers = view.form.answers;
  cur.page = Math.max(0, Math.min(cur.page, view.form.pages.length - 1));
  render();
}

function render() {
  const { view, page: at, name } = open;
  const form = view.form;
  const pages = form.pages;
  const page = pages[at];
  // Along with the name the choices give the mod, like an installer's, if
  // it's something else. A config file's is its own name, and the mod it's
  // from.
  if (open.path) {
    $("#options-title").textContent = view.mod
      ? t("config-title-from", { file: form.title, mod: view.mod })
      : t("config-title", { file: form.title });
  } else {
    const args = { mod: name, title: view.title, name: form.title };
    $("#options-title").textContent = t(
      form.title && form.title !== name ? "options-mod-title-named" : "options-mod-title",
      args,
    );
  }
  $("#options-page").textContent = page
    ? pages.length > 1
      ? t("options-step", { step: at + 1, steps: pages.length, page: page.title })
      : page.title
    : "";
  // Each change draws the form again, so the field that had focus gets it
  // back, as tabbing out of one changes it.
  const focused = document.activeElement?.dataset?.field;
  $("#options-groups").replaceChildren(
    ...(page
      ? groupsView(page.groups)
      : [h("p", { class: "muted" }, t("options-none"))]),
    h("p", { id: "options-no-match", class: "muted", hidden: true }, t("options-no-match")),
  );
  if (focused) {
    const again = [...$("#options-groups").querySelectorAll("[data-field]")].find(
      (el) => el.dataset.field === focused,
    );
    again?.focus();
  }
  const items = page?.groups.flatMap((g) => g.items ?? []) ?? [];
  const fields = page?.groups.flatMap((g) => g.fields ?? []) ?? [];
  $("#options-filter").hidden = fields.length <= FILTER_PAST;
  filter();
  preview(items.find((i) => i.picked) ?? items[0] ?? fields[0] ?? null);

  $("#options-warnings").replaceChildren(
    ...form.warnings.map((w) => h("li", { class: "warning" }, w)),
  );
  // core's summary, then a sentence of the window's
  $("#options-summary").textContent = [form.summary, view.saved || open.path ? "" : t("options-until-saved")]
    .filter(Boolean)
    .join(" ");
  renderSaveTo();
  $("#options-back").disabled = at === 0;
  // A form of one page, like a config file's, has nowhere to go back to.
  $("#options-back").hidden = pages.length <= 1;
  const last = at >= pages.length - 1;
  $("#options-next").textContent = t(last ? "options-save" : "options-next");
  $("#options-next").disabled = false;
  renderReset();
}

/** The shared set changes are saved in, if they're saved in one. */
const savingIn = () =>
  open.path && open.to !== "profile" ? open.view.sets.find((s) => s.id === open.to) : null;

/** "yes" if personal settings go to all the person's linked computers, for messages. */
const devices = () => (state.profile?.devicesLinked ? "yes" : "no");

/** What a set settings are saved in is called: the personal layer is the
 * person's own settings. */
const setName = (s) =>
  s.personal
    ? s.id === open.id
      ? t("options-just-for-you", { devices: devices() })
      : t("options-personal-set", { set: s.name, devices: devices() })
    : t("options-shared-set", { set: s.name });

/** The Save changes in choice, for a config file when the profile includes
 * shared folders or is synced (so has the person's own settings). */
function renderSaveTo() {
  const { view } = open;
  const sets = open.path ? view.sets : [];
  $("#options-save-to").hidden = !sets.length;
  if (!sets.length) return;
  $("#options-save-to-select").replaceChildren(
    h(
      "option",
      { value: "profile", selected: open.to === "profile" },
      t(state.profile?.synced ? "options-save-to-everyone" : "options-save-to-profile"),
    ),
    ...sets.map((s) => h("option", { value: s.id, selected: open.to === s.id }, setName(s))),
  );
  const set = savingIn();
  $("#options-save-to").title = !set
    ? t(state.profile?.synced ? "options-save-to-everyone-title" : "options-save-to-profile-title")
    : set.personal
      ? t("options-save-to-personal-title", { devices: devices() })
      : t("options-save-to-set-title", { set: set.name });
}

/** Undo all changes, for what's saved where changes are being saved. */
function renderReset() {
  const { view } = open;
  const set = savingIn();
  $("#options-reset").hidden = open.path ? !(set ? set.edited : view.own) : !view.saved;
  $("#options-reset").textContent = t(open.path ? "options-undo-all" : "options-reset");
  $("#options-reset").title = !open.path
    ? t("options-reset-title")
    : set?.personal
      ? t("options-reset-personal-title")
      : set
        ? t("options-reset-set-title", { set: set.name })
        : t(view.sets.length ? "options-reset-sets-title" : "options-reset-config-title");
}

$("#options-save-to-select").addEventListener("change", (e) => {
  if (!open?.view) return;
  open.to = e.target.value;
  renderSaveTo();
  renderReset();
});

/** Where `set_config` saves, as core takes it. */
const saveTo = (to) => (to === "profile" ? "profile" : { set: to });

/** A group's items, as radio buttons or checkboxes. */
function groupView(group, index) {
  const single = group.pick === "exactlyOne" || group.pick === "atMostOne";
  const input = `options-group-${index}`;
  const items = group.items.map((item) => {
    const locked = item.state === "required" || item.state === "notUsable" || group.pick === "all";
    return h(
      "label",
      {
        class: item.state === "notUsable" ? "options-item disabled" : "options-item",
        onmouseenter: () => preview(item),
        onfocusin: () => preview(item),
      },
      h("input", {
        type: single ? "radio" : "checkbox",
        name: input,
        value: item.id,
        checked: item.picked,
        disabled: locked,
        onchange: () => pick(group, input),
      }),
      h("span", {}, item.title),
      STATES[item.state] && h("span", { class: "badge" }, t(STATES[item.state])),
    );
  });
  if (group.pick === "atMostOne") {
    items.push(
      h(
        "label",
        { class: "options-item" },
        h("input", {
          type: "radio",
          name: input,
          value: "",
          checked: !group.items.some((i) => i.picked),
          onchange: () => pick(group, input),
        }),
        h("span", { class: "muted" }, t("options-none-picked")),
      ),
    );
  }
  return h(
    "fieldset",
    { class: "options-group" },
    h("legend", {}, group.title),
    h("p", { class: "muted" }, RULES[group.pick] && t(RULES[group.pick])),
    ...items,
  );
}

/** Takes what's checked in a group into the answers and works them out
 * again. */
function pick(group, input) {
  const items = [...document.querySelectorAll(`input[name="${input}"]:checked`)]
    .map((i) => i.value)
    .filter(Boolean);
  answer(group, (a) => ({ ...a, items }));
}

/** Replaces `group`'s answer with what `change` makes of it (an empty one,
 * if it hasn't got one), and works them out again. */
function answer(group, change) {
  const at = open.answers.findIndex((a) => a.group === group.id);
  const answers = [...open.answers];
  const changed = change(at < 0 ? { group: group.id, items: [] } : answers[at]);
  if (at < 0) answers.push(changed);
  else answers[at] = changed;
  open.answers = answers;
  load(answers);
}

/** Where a setting's value comes from, when it isn't the profile's own. */
function sharedNote(shared) {
  const set = shared.set;
  if (!shared.personal) return t(shared.overridden ? "options-over-set" : "options-from-set", { set });
  const own = shared.id === open.id;
  if (shared.overridden) return t(own ? "options-yours-over" : "options-yours-from-over", { set });
  return own ? t("options-yours") : t("options-yours-from", { set });
}

/** What finds the `index`th group, `group`, again once the form's drawn
 * again, for whether it's folded. Groups can share an id (a shader pack's
 * pages are all `""`), so it's by title too. */
const foldKey = (group, index) => JSON.stringify([index, group.id, group.title]);

/** A page's groups, nested in the sections they're `within` (like a
 * shader pack's menus within menus): a group goes in the one before it
 * when that's the section it's in (its `section`), or else in a section
 * that's only a title, shared with the groups beside it in the same one.
 * Sections go by id, not title, so two can share a title. */
function groupsView(groups) {
  const fold = groups.length > FOLD_PAST || groups.some((g) => g.within?.length);
  const top = [];
  // The sections being filled, outermost first: their ids, after those of
  // the sections they're in, and where what's in them goes.
  const sections = [];
  const add = (el) => (sections.length ? sections.at(-1).body.append(el) : top.push(el));
  const starts = (path, within) =>
    path.length <= within.length && path.every((id, i) => id === within[i]);
  groups.forEach((group, index) => {
    const within = group.within ?? [];
    const ids = within.map((s) => s.id);
    while (sections.length && !starts(sections.at(-1).path, ids)) sections.pop();
    for (let depth = sections.at(-1)?.path.length ?? 0; depth < within.length; depth++) {
      const path = ids.slice(0, depth + 1);
      const section = foldView(JSON.stringify(["section", ...path]), within[depth].title, [], false);
      add(section);
      sections.push({ path, body: section.lastChild });
    }
    if (group.kind !== "fields") return add(groupView(group, index));
    const el = fieldsView(group, index, fold, index === 0 && !within.length);
    add(el);
    if (el.tagName === "DETAILS" && group.section != null) {
      sections.push({ path: [...ids, group.section], body: el.lastChild });
    }
  });
  // what's changed in a folded group counts what's in those within it
  for (const el of top.flatMap((t) => [t, ...t.querySelectorAll("details")])) {
    const count = el.querySelectorAll("[data-changed]").length;
    if (el.tagName === "DETAILS" && count > 0) {
      el.firstChild.append(h("small", { class: "muted" }, t("options-changed-count", { count })));
    }
  }
  return top;
}

/** A group that folds away under `title`, remembering whether it's open by
 * `key`, with `children` in it. */
function foldView(key, title, children, openFirst) {
  return h(
    "details",
    {
      class: "options-group options-fields",
      open: open.unfolded.get(key) ?? openFirst,
      "data-fold": key,
      "data-open-first": openFirst,
      // Opening them to show what the filter finds isn't the person's.
      ontoggle: (e) => {
        if (!filtering()) open?.unfolded.set(key, e.target.open);
      },
    },
    h("summary", {}, title),
    h("div", { class: "options-group-body" }, ...children),
  );
}

/** What picking `preset` field's preset `id` changes: the values it
 * sets that the settings (in any group with `group`'s id) aren't at
 * already. */
function presetChanges(group, preset, id) {
  const values = preset.presets.find((p) => p.id === id)?.values ?? {};
  const now = new Map(
    open.view.form.pages
      .flatMap((p) => p.groups)
      .filter((g) => g.id === group.id)
      .flatMap((g) => g.fields ?? [])
      .map((f) => [f.id, JSON.stringify(f.value)]),
  );
  return Object.fromEntries(
    Object.entries(values).filter(([f, v]) => now.get(f) !== JSON.stringify(v)),
  );
}

/** Whether a field's at something other than its default. */
const changed = (field) =>
  field.default != null && JSON.stringify(field.value) !== JSON.stringify(field.default);

/** A group's fields, each with something to set it with that suits it. When
 * `fold`, it folds away (open at first if `openFirst`), and groupsView()
 * says how many of them are changed. */
function fieldsView(group, index, fold, openFirst) {
  const fields = group.fields.map((field) => {
    // A preset isn't a setting: picking one sets what it sets.
    const set = (value) =>
      answer(group, (a) => ({
        ...a,
        values: {
          ...a.values,
          ...(field.type === "preset" ? presetChanges(group, field, value) : { [field.id]: value }),
        },
      }));
    const key = JSON.stringify([group.id, field.id]);
    const control = fieldControl(field, set, key);
    const toggle = field.type === "toggle";
    const shared = open.path
      ? open.view.shared.find((s) => s.group === group.id && s.field === field.id)
      : null;
    return h(
      "label",
      {
        class: toggle ? "options-field options-item" : "options-field",
        "data-changed": changed(field),
        "data-search": [field.title, field.id, field.description]
          .filter(Boolean)
          .join("\n")
          .toLowerCase(),
        onmouseenter: () => preview(field),
        onfocusin: () => preview(field),
      },
      toggle && control,
      h(
        "span",
        {},
        field.title,
        shared &&
          h(
            "small",
            { class: "options-shared muted" },
            sharedNote(shared),
          ),
      ),
      !toggle && control,
    );
  });
  if (!fold) {
    return h(
      "fieldset",
      { class: "options-group options-fields" },
      h("legend", {}, group.title),
      ...fields,
    );
  }
  return foldView(foldKey(group, index), group.title, fields, openFirst);
}

/** The words being filtered by, if any. */
const filtering = () => $("#options-filter").value.trim().toLowerCase().split(/\s+/).filter(Boolean);

/** Shows only the settings with every word typed in the filter, and the
 * groups with any of them, opening folded ones while it does. */
function filter() {
  const words = $("#options-filter").hidden ? [] : filtering();
  let any = false;
  for (const group of $("#options-groups").querySelectorAll(".options-fields")) {
    let shown = 0;
    for (const field of group.querySelectorAll("[data-search]")) {
      field.hidden = !words.every((w) => field.dataset.search.includes(w));
      if (!field.hidden) shown += 1;
    }
    group.hidden = shown === 0;
    any ||= shown > 0;
    if (group.dataset.fold) {
      const unfolded = open.unfolded.get(group.dataset.fold);
      group.open = words.length ? true : (unfolded ?? "openFirst" in group.dataset);
    }
  }
  $("#options-no-match").hidden = any || !words.length;
}

$("#options-filter").addEventListener("input", () => {
  if (open?.view) filter();
});
// Enter would submit the dialog's form, closing it.
$("#options-filter").addEventListener("keydown", (e) => {
  if (e.key === "Enter") e.preventDefault();
});

/** What sets `field`: `set` gets the value it's changed to. `key` finds it
 * again once the form's drawn again. */
function fieldControl(field, set, key) {
  const value = field.value;
  switch (field.type) {
    case "toggle":
      return h("input", {
        type: "checkbox",
        checked: value === true,
        "data-field": key,
        onchange: (e) => set(e.target.checked),
      });
    case "int":
    case "float": {
      const whole = field.type === "int";
      return h("input", {
        type: "number",
        class: "options-number",
        value: String(value),
        min: field.min,
        max: field.max,
        step: field.step ?? (whole ? 1 : "any"),
        "data-field": key,
        onchange: (e) => {
          const n = whole ? Number.parseInt(e.target.value, 10) : Number(e.target.value);
          // Left as it was, if it isn't a number at all; core says what's
          // wrong with ones that are, but are out of range.
          if (e.target.value.trim() === "" || !Number.isFinite(n)) e.target.value = String(value);
          else set(n);
        },
      });
    }
    case "text":
      return h(field.multiline ? "textarea" : "input", {
        type: field.multiline ? null : "text",
        class: "options-text",
        value: field.multiline ? null : value,
        rows: field.multiline ? 4 : null,
        "data-field": key,
        onchange: (e) => set(e.target.value),
        // A textarea's text is its contents rather than an attribute.
      }, field.multiline ? String(value) : null);
    case "choice":
      if (field.slider && field.choices.length > 1) return sliderControl(field, set, key);
      return h(
        "select",
        { "data-field": key, onchange: (e) => set(e.target.value) },
        ...field.choices.map((c) =>
          h("option", { value: c.id, selected: c.id === value }, c.title),
        ),
      );
    case "preset":
      // Custom is what it is when the settings match none of them, which
      // can't be picked.
      return h(
        "select",
        { "data-field": key, onchange: (e) => set(e.target.value) },
        ...field.presets.map((p) =>
          h("option", { value: p.id, selected: p.id === value }, p.title),
        ),
        h("option", { value: "", selected: !value, disabled: true }, t("options-custom")),
      );
    case "color": {
      const rgb = String(value).slice(0, 7);
      const alpha = String(value).slice(7) || "ff";
      const picker = colorPicker({
        "data-field": key,
        onchange: (e) => set(field.alpha ? e.target.value + alpha : e.target.value),
      });
      picker.value = rgb;
      if (!field.alpha) return picker;
      const opacity = h("input", {
        type: "range",
        class: "options-alpha",
        min: 0,
        max: 255,
        value: Number.parseInt(alpha, 16),
        title: t("options-opacity"),
        "data-field": `${key}alpha`,
        onchange: (e) => set(rgb + Number(e.target.value).toString(16).padStart(2, "0")),
      });
      return h("span", { class: "options-color" }, picker, opacity);
    }
    default:
      return h("span", { class: "muted" }, String(value));
  }
}

/** A choice of many along a scale (a shader pack's `sliders`): a slider
 * over the choices, in their order, with the one it's on beside it. It's
 * set once it's let go of. */
function sliderControl(field, set, key) {
  const at = Math.max(
    0,
    field.choices.findIndex((c) => c.id === field.value),
  );
  const label = h("output", {}, field.choices[at].title);
  const slider = h("input", {
    type: "range",
    min: 0,
    max: field.choices.length - 1,
    step: 1,
    value: at,
    "aria-valuetext": field.choices[at].title,
    "data-field": key,
    oninput: (e) => {
      const title = field.choices[Number(e.target.value)].title;
      label.textContent = title;
      e.target.setAttribute("aria-valuetext", title);
    },
    onchange: (e) => set(field.choices[Number(e.target.value)].id),
  });
  return h("span", { class: "options-slider" }, slider, label);
}

/** Shows an item's or field's picture and description beside the groups,
 * with a field's default. */
function preview(item) {
  const picture = $("#options-picture");
  const src = item?.image && open?.pictures.get(item.image);
  picture.hidden = !src;
  if (src) picture.src = src;
  else picture.removeAttribute("src");
  let text = item ? item.description || t("options-no-description") : "";
  const preset = item?.type === "preset" && item.presets.find((p) => p.id === item.value);
  if (preset) text += `\n\n${preset.title}${preset.description ? `: ${preset.description}` : ""}`;
  if (item && "default" in item && item.default != null) {
    text += `\n\n${t("options-default", { value: shown(item, item.default) })}`;
  }
  $("#options-description").textContent = text;
}

/** `value` as `field` shows it: a choice by its title. */
function shown(field, value) {
  if (field.type === "choice") return field.choices.find((c) => c.id === value)?.title ?? value;
  if (field.type === "toggle") return t(value ? "options-on" : "options-off");
  return String(value);
}

$("#options-back").addEventListener("click", () => {
  if (!open?.view || open.page === 0) return;
  open.page -= 1;
  render();
});

$("#options-next").addEventListener("click", async () => {
  if (!open?.view) return;
  if (open.page < open.view.form.pages.length - 1) {
    open.page += 1;
    render();
    return;
  }
  await save(
    open.answers,
    !open.path
      ? t("options-saved", { mod: open.name, title: open.title })
      : savingIn()
        ? t("config-saved-in", { file: open.name, set: savingIn().name })
        : t("config-saved", { file: open.name }),
  );
});

$("#options-reset").addEventListener("click", () =>
  save(
    null,
    open.path
      ? t("config-reset-done", { file: open.name })
      : t("options-reset-done", { mod: open.name, title: open.title }),
  ),
);

/** Saves `answers` (or forgets them, if null) and closes the dialog. */
async function save(answers, message) {
  const { id, name, options, path, to } = open;
  $("#options-next").disabled = true;
  try {
    const profile = path
      ? await run("set_config", { id, path, answers, to: saveTo(to) })
      : await run("set_mod_options", { id, name, options, answers });
    $("#options-dialog").close();
    if (state.profile?.id === id) {
      // Showing the profile loads the open list or Config tab again.
      showProfile(profile);
      if (!path) refreshList();
    }
    status(message);
  } catch {
    $("#options-next").disabled = false;
  }
}

$("#options-dialog").addEventListener("close", () => {
  open = null;
});
