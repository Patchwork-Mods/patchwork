// What a new profile picks for its game's [env] axes as it's made, like
// Minecraft's version and mod loader: a list for each axis core's
// `new_profile_axes` names, already on what it'd start on anyway (the
// axis's default, or for a version, what `new_profile_values` suggests:
// Minecraft's latest release). The New profile dialog and the name boxes
// that start one in place (profilestart.js) show it. Anything left unpicked
// (a version that couldn't be looked up, offline) is picked as the profile
// is made if it can be, or asked for in its settings.

import { invoke } from "./state.js";
import { h } from "./dom.js";
import { t } from "./i18n.js";

/** The value Other… in a list stands for: typing one that isn't listed. */
const OTHER = "\u0000other";

/** How many pickers have been made, to keep their lists' ids apart. */
let made = 0;

/** The axes to ask for, by game, as promises; an empty list if it fails. */
const axesByGame = new Map();

function axesOf(game) {
  if (!axesByGame.has(game)) {
    axesByGame.set(
      game,
      invoke("new_profile_axes", { game }).catch(() => {
        axesByGame.delete(game);
        return [];
      }),
    );
  }
  return axesByGame.get(game);
}

/** What a value is called in its list, with its note ("latest"). */
const valueLabel = (v) => (v.note ? t("profile-settings-value-note", { value: v.value, note: v.note }) : v.value);

/**
 * The lists for a new profile of `game`'s axes. Returns `{ el, picks }`:
 * `el` to put in the form (empty, and hidden, for games with nothing to
 * ask), and `picks()`, what's picked for each axis, for `create_profile`'s
 * `env`.
 */
export function envPicker(game) {
  const idPrefix = `new-env-${++made}`;
  const el = h("div", { class: "new-profile-env row", hidden: true });
  /** Each axis's select and, for one without choices, its Other… box. */
  const fields = [];
  /** Lookups still to come back, so an older one doesn't fill in over a newer one. */
  let asked = 0;

  /** What's picked for each axis with choices, which the others' values are looked up with. */
  const choicePicks = () =>
    Object.fromEntries(fields.filter((f) => f.axis.choices.length).map((f) => [f.axis.id, f.select.value]));

  /** Fills in the lists of axes without choices, keeping what's picked if it's still there. */
  async function lookUp() {
    const turn = ++asked;
    const open = fields.filter((f) => !f.axis.choices.length);
    await Promise.all(
      open.map(async (f) => {
        const kept = f.select.value && f.select.value !== OTHER ? f.select.value : null;
        if (!f.select.options.length) {
          f.select.append(h("option", { value: "", disabled: true }, t("new-profile-env-looking")));
          f.select.disabled = true;
        }
        const found = await invoke("new_profile_values", { game, axis: f.axis.id, picks: choicePicks() }).catch(
          () => null,
        );
        if (turn !== asked) return;
        const values = found?.values ?? [];
        const options = values.map((v) => h("option", { value: v.value }, valueLabel(v)));
        // offline, say: it's picked as the profile's made, or later
        if (!values.length) options.push(h("option", { value: "" }, t("new-profile-env-later")));
        options.push(h("option", { value: OTHER }, t("profile-settings-env-other")));
        f.select.replaceChildren(...options);
        f.select.disabled = false;
        const has = (value) => values.some((v) => v.value === value);
        f.select.value = kept && has(kept) ? kept : (found?.initial ?? values[0]?.value ?? "");
        if (f.select.selectedIndex < 0) f.select.value = values[0]?.value ?? "";
        f.other.hidden = true;
      }),
    );
  }

  axesOf(game).then((axes) => {
    for (const axis of axes) {
      const id = `${idPrefix}-${axis.id}`;
      const select = h(
        "select",
        { id, name: `env-${axis.id}` },
        ...axis.choices.map((value) => h("option", { value }, value)),
      );
      if (axis.default) select.value = axis.default;
      const other = h("input", {
        name: `env-${axis.id}-other`,
        hidden: true,
        autocomplete: "off",
        spellcheck: "false",
        placeholder: t("new-profile-env-other-placeholder"),
        "aria-label": axis.name,
      });
      select.addEventListener("change", () => {
        other.hidden = select.value !== OTHER;
        if (!other.hidden) other.focus();
        if (axis.choices.length) lookUp();
      });
      fields.push({ axis, select, other });
      el.append(h("div", { class: "field" }, h("label", { for: id }, axis.name), select, other));
    }
    el.hidden = !axes.length;
    lookUp();
  });

  function picks() {
    const env = {};
    for (const { axis, select, other } of fields) {
      const value = select.value === OTHER ? other.value.trim() : select.value;
      if (value) env[axis.id] = value;
    }
    return env;
  }

  return { el, picks };
}
