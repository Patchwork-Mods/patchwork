// The Switch dialog (#switch-dialog): what moving a profile to another game
// version or mod loader (any of the game's [env] axes) does to its mods,
// before it's done. The plan comes from `plan_profile_env` (core's
// migration.rs): each of the profile's mods stays, moves to a version that
// fits, or has nothing that fits (itself or something it needs), and those
// get a select of what to do with them, turning them off to begin with, or
// replacing them where another mod of the same name fits (found by
// searching the game's sources, `replacement`). "Choose another mod…"
// opens a search of the game's sources under the mod instead, and one
// picked from it is checked with `check_profile_replacement` before it's
// offered: it, and everything it needs, has to fit too. A
// synced profile can be switched as a copy instead, leaving it as it is
// everywhere. setup.js does the switching.
//
// Above the mods go the game's extensions' notes on the switch (plan.notes),
// like Minecraft's that worlds opened in an older version can be damaged,
// and a checkbox, on to begin with, to copy the folders they name
// (plan.backup) into patchwork's backups first (`back_up_for_profile_env`,
// see backUp()).
//
// It also shows what updating a profile's mods for a game that updated
// under it does (plan.game, for games whose version is found out rather
// than picked), with `{ gameUpdate: true }`: there's no copy to make then,
// since the game's the same for every profile.

import { $, h, openExternal } from "./dom.js";
import { andList, t, translate } from "./i18n.js";
import { errorText, gameInfo, invoke, sourceName, status } from "./state.js";

const dialog = $("#switch-dialog");

/**
 * Whether `plan` is worth asking about for profile `p`: it changes what
 * the profile runs on, and something about its mods changes, or the
 * profile's synced, so the switch would reach other computers.
 */
export function worthAsking(p, plan) {
  if (!plan.changesEnv) return false;
  if (p.synced || plan.notes.length) return true;
  return plan.mods.some((m) => m.outcome.kind !== "same") || plan.added.length > 0 || plan.dropped.length > 0;
}

/** The lines for what changes about what profile `p` runs on. */
function axisLines(p, plan) {
  const game = plan.game
    ? [h("li", {}, t("switch-game-version", { from: plan.game.from, to: plan.game.to }))]
    : [];
  return game.concat(p.setup.env
    .filter((axis) => (plan.from[axis.id] ?? null) !== (plan.to[axis.id] ?? null))
    .map((axis) =>
      h(
        "li",
        {},
        t("switch-axis", {
          axis: axis.name,
          from: plan.from[axis.id] ?? t("switch-not-picked"),
          to: plan.to[axis.id] ?? t("switch-not-picked"),
        }),
      ),
    ));
}

/** What `action` (core's ModAction: a name, or `{ replace: {…} }`) is called in the select. */
function actionValue(action) {
  return typeof action === "object" && action ? Object.keys(action)[0] : action;
}

/** The options of the select of what to do with mod `m`, picking `value`. */
function actionOptions(m, value) {
  const options = [];
  if (m.outcome.kind === "pinned" && m.outcome.latest) {
    options.push(["unpin", t("switch-action-unpin", { version: m.outcome.latest })]);
  }
  if (m.replacement) {
    options.push(["replace", t("switch-action-replace", { mod: m.replacement.name })]);
  }
  options.push(["choose", t("switch-action-choose")]);
  options.push(["disable", m.enabled ? t("switch-action-disable") : t("switch-action-off")]);
  options.push(["remove", t("switch-action-remove")]);
  return options.map(([v, label]) => h("option", { value: v, selected: v === value }, label));
}

/**
 * The select of what to do with mod `m`, which needs something done,
 * picking `action`. Picking "Choose another mod…" opens `picker` and goes
 * back to what was picked before, until a mod's chosen there.
 */
function actionSelect(m, action, picker) {
  let picked = actionValue(action) ?? "disable";
  const select = h(
    "select",
    {
      "aria-label": t("switch-mod-action", { mod: m.name }),
      "data-mod": m.name,
      onchange: () => {
        if (select.value !== "choose") {
          picked = select.value;
          return;
        }
        select.value = picked;
        picker.open();
      },
    },
    ...actionOptions(m, picked),
  );
  select.chose = () => {
    picked = "replace";
    select.replaceChildren(...actionOptions(m, picked));
  };
  return select;
}

/** The line saying what could replace mod `m`, with a link to its page. */
function replacementLine(m) {
  const r = m.replacement;
  // one the user chose doesn't go by the same name, necessarily
  const id = m.chosen
    ? r.version
      ? "switch-chosen-version"
      : "switch-chosen"
    : r.version
      ? "switch-replacement-version"
      : "switch-replacement";
  const line = h(
    "div",
    {
      class: "muted",
      "data-l10n-id": id,
      "data-l10n-args": JSON.stringify({ mod: r.name, version: r.version }),
    },
    h("a", {
      href: r.url ?? "#",
      title: r.url ?? "",
      "data-l10n-name": "link",
      onclick: (e) => {
        e.preventDefault();
        if (r.url) openExternal(r.url);
      },
    }),
  );
  translate(line);
  return line;
}

/** How many of each source's results the picker shows. */
const PICKER_RESULTS = 8;

/**
 * The search under mod `m` (of profile `p`, switching to `picks`) for a mod
 * to put in its place, hidden until its `open()` is called. A result's Use
 * checks it fits with `check_profile_replacement`, and if it does,
 * `chose(replacement)` is called and the search closes; if not, why is
 * shown under it.
 */
function replacementPicker(p, picks, m, chose) {
  const box = h("input", {
    type: "search",
    value: m.name,
    "aria-label": t("switch-choose-search-label", { mod: m.name }),
    onkeydown: (e) => {
      // Enter would otherwise submit the dialog's form
      if (e.key === "Enter") {
        e.preventDefault();
        search();
      }
    },
  });
  const note = h("p", { class: "hint", hidden: true });
  const results = h("ul", { class: "switch-pick-results" });
  const picker = h(
    "div",
    { class: "switch-pick stack", hidden: true },
    h(
      "div",
      { class: "row" },
      box,
      h("button", { type: "button", onclick: () => search() }, t("switch-choose-search")),
      h("button", { type: "button", onclick: () => close() }, t("switch-choose-close")),
    ),
    note,
    results,
  );
  const close = () => {
    picker.hidden = true;
  };
  const say = (text) => {
    note.textContent = text ?? "";
    note.hidden = !text;
  };
  const taken = (item) => (p.mods ?? []).some((o) => o.source === item.source && o.id === item.id);

  let seq = 0;
  async function search() {
    const text = box.value.trim();
    if (!text) return;
    const mine = ++seq;
    const sources = gameInfo(p.game)?.searchSources ?? [];
    say(t("switch-choose-searching"));
    results.replaceChildren();
    const parts = await Promise.all(
      sources.map((source) =>
        invoke("search_profile_replacement", {
          id: p.id,
          picks,
          query: {
            game: p.game,
            source,
            text,
            sort: null,
            categories: [],
            excludedCategories: [],
            kinds: [],
            page: 0,
          },
        }).then(
          (page) => ({ items: page.items.slice(0, PICKER_RESULTS) }),
          (e) => ({ items: [], error: `${sourceName(source)}: ${errorText(e)}` }),
        ),
      ),
    );
    if (mine !== seq) return;
    const items = parts.flatMap((part) => part.items).filter((item) => !taken(item));
    const errors = parts.map((part) => part.error).filter(Boolean);
    say(items.length ? errors.join(" ") : [t("switch-choose-none"), ...errors].join(" "));
    results.replaceChildren(...items.map(resultRow));
  }

  function resultRow(item) {
    const why = h("div", { class: "muted", hidden: true });
    const use = h("button", { type: "button", onclick: () => check() }, t("switch-choose-use"));
    const name = item.file ? `${item.name} (${item.file})` : item.name;
    const row = h(
      "li",
      {},
      h(
        "div",
        {},
        h("span", { class: "mod-name" }, name),
        " ",
        h("span", { class: "muted" }, sourceName(item.source)),
        item.summary && h("div", { class: "muted switch-pick-summary" }, item.summary),
        why,
      ),
      use,
    );
    async function check() {
      use.disabled = true;
      use.textContent = t("switch-choose-checking");
      why.hidden = true;
      try {
        const found = { source: item.source, id: item.id, name, version: null, url: item.url ?? null };
        const checked = await invoke("check_profile_replacement", { id: p.id, picks, name: m.name, found });
        if (checked.kind === "fits") {
          const { kind: _, ...replacement } = checked;
          chose(replacement);
          close();
          return;
        }
        why.replaceChildren(...checked.problems.map((problem) => h("div", {}, problem)));
      } catch (e) {
        why.replaceChildren(errorText(e));
      } finally {
        use.disabled = false;
        use.textContent = t("switch-choose-use");
      }
      why.hidden = false;
    }
    return row;
  }

  picker.open = () => {
    picker.hidden = false;
    box.focus();
    box.select();
    if (!results.childElementCount) search();
  };
  return picker;
}

/** Why mod `m` doesn't fit, a line or a few. */
function unfitReasons(m) {
  const o = m.outcome;
  if (o.kind === "pinned") {
    return [
      o.latest
        ? t("switch-pinned-latest", { version: o.version, latest: o.latest })
        : t("switch-pinned", { version: o.version }),
    ];
  }
  return o.problems;
}

/**
 * Shows `plan` (from `plan_profile_env` with `picks`) for profile `p` and resolves to
 * what was picked: null if it's cancelled, otherwise `{ copy, actions,
 * backup }`, whether to switch a copy, what to do with each mod that
 * doesn't fit (for `set_profile_env`), and the folders to back up first
 * (for backUp()). With `gameUpdate`, it's for moving the mods to
 * the game's new version (for `follow_game_update`) rather than switching.
 */
export function askSwitch(p, plan, { gameUpdate = false, picks = {} } = {}) {
  $("#switch-title").textContent = gameUpdate
    ? t("switch-update-title", { profile: p.name })
    : t("switch-title", { profile: p.name });
  $("#switch-go").textContent = gameUpdate ? t("switch-update") : t("switch-switch");
  $("#switch-axes").replaceChildren(...axisLines(p, plan));
  $("#switch-notes").hidden = !plan.notes.length;
  $("#switch-notes").replaceChildren(...plan.notes.map((n) => h("li", {}, n.message)));
  $("#switch-backup").hidden = !plan.backup.length;
  $("#switch-backup-on").checked = true;
  $("#switch-backup-label").textContent = t("switch-backup", { folders: andList(plan.backup) });

  const count = (kind) => plan.mods.filter((m) => m.outcome.kind === kind).length;
  const same = count("same");
  const kept = count("kept");
  $("#switch-summary").textContent = [
    same ? t("switch-same", { count: same }) : "",
    kept ? t("switch-kept", { count: kept }) : "",
  ]
    .filter(Boolean)
    .join(" ");

  const unfit = plan.mods.filter((m) => m.outcome.kind === "noFit" || m.outcome.kind === "pinned");
  $("#switch-unfit").hidden = !unfit.length;
  $("#switch-unfit-list").replaceChildren(
    ...unfit.map((m) => {
      let line = m.replacement ? replacementLine(m) : null;
      const reasons = h(
        "div",
        {},
        h("span", { class: "mod-name" }, m.name),
        ...unfitReasons(m).map((r) => h("div", { class: "muted" }, r)),
        line,
      );
      const picker = replacementPicker(p, picks, m, (replacement) => {
        m.replacement = replacement;
        m.chosen = true;
        const next = replacementLine(m);
        if (line) line.replaceWith(next);
        else reasons.append(next);
        line = next;
        select.chose();
      });
      reasons.append(picker);
      const select = actionSelect(m, plan.actions[m.name], picker);
      return h("li", {}, select, reasons);
    }),
  );

  const moves = plan.mods.filter((m) => m.outcome.kind === "moves");
  $("#switch-moves").hidden = !moves.length;
  // a few are shown, a long list starts folded up
  $("#switch-moves").open = moves.length <= 5;
  $("#switch-moves-summary").textContent = t("switch-moves", { count: moves.length });
  $("#switch-moves-list").replaceChildren(
    ...moves.map((m) =>
      h(
        "li",
        {},
        h("span", { class: "mod-name" }, m.name),
        h(
          "span",
          { class: "muted" },
          `${m.from ?? t("update-new")} → ${m.outcome.to ?? t("update-no-version")}`,
        ),
      ),
    ),
  );

  const deps = [
    plan.added.length ? t("switch-added", { mods: andList(plan.added) }) : "",
    plan.dropped.length ? t("switch-dropped", { mods: andList(plan.dropped) }) : "",
  ].filter(Boolean);
  $("#switch-deps").hidden = !deps.length;
  $("#switch-deps").textContent = deps.join(" ");

  $("#switch-synced").hidden = !p.synced || gameUpdate;
  $("#switch-synced-update").hidden = !p.synced || !gameUpdate;
  $("#switch-copy").hidden = !p.synced || gameUpdate;

  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener(
      "close",
      () => {
        const picked = dialog.returnValue;
        if (picked !== "switch" && picked !== "copy") return resolve(null);
        const actions = {};
        for (const select of $("#switch-unfit-list").querySelectorAll("select")) {
          const m = unfit.find((u) => u.name === select.dataset.mod);
          // a mod that's already off and stays off needs nothing done
          if (select.value === "disable" && !m?.enabled) continue;
          if (select.value === "replace") {
            const { source, id, name } = m.replacement;
            actions[select.dataset.mod] = { replace: { source, id, name } };
            continue;
          }
          actions[select.dataset.mod] = select.value;
        }
        const backup = $("#switch-backup-on").checked ? plan.backup : [];
        resolve({ copy: picked === "copy", actions, backup });
      },
      { once: true },
    ),
  );
}

/**
 * Copies `folders` (from a plan's `backup`, as askSwitch() resolved them)
 * from where profile `id` is deployed into patchwork's backups, saying
 * where they went in the status bar and Activity, so it's there to find
 * once the switch has moved on. Resolves once they're copied, or straight away if
 * there are none.
 */
export async function backUp(id, folders) {
  if (!folders?.length) return;
  const names = andList(folders);
  status(t("switch-backing-up", { folders: names }));
  const path = await invoke("back_up_for_profile_env", { id, folders });
  if (path) status(t("switch-backed-up", { folders: names, path }), false, { record: true });
}
