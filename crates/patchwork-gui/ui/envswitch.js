// The Switch dialog (#switch-dialog): what moving a profile to another game
// version or mod loader (any of the game's [env] axes) does to its mods,
// before it's done. The plan comes from `plan_profile_env` (core's
// migration.rs): each of the profile's mods stays, moves to a version that
// fits, or has nothing that fits (itself or something it needs), and those
// get a select of what to do with them, turning them off to begin with, or
// replacing them where another mod of the same name fits (found by
// searching the game's sources, `replacement`). A
// synced profile can be switched as a copy instead, leaving it as it is
// everywhere. setup.js does the switching.
//
// It also shows what updating a profile's mods for a game that updated
// under it does (plan.game, for games whose version is found out rather
// than picked), with `{ gameUpdate: true }`: there's no copy to make then,
// since the game's the same for every profile.

import { $, h, openExternal } from "./dom.js";
import { andList, t, translate } from "./i18n.js";

const dialog = $("#switch-dialog");

/**
 * Whether `plan` is worth asking about for profile `p`: it changes what
 * the profile runs on, and something about its mods changes, or the
 * profile's synced, so the switch would reach other computers.
 */
export function worthAsking(p, plan) {
  if (!plan.changesEnv) return false;
  if (p.synced) return true;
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

/** The select of what to do with mod `m`, which needs something done, picking `action`. */
function actionSelect(m, action) {
  const options = [];
  if (m.outcome.kind === "pinned" && m.outcome.latest) {
    options.push(["unpin", t("switch-action-unpin", { version: m.outcome.latest })]);
  }
  if (m.replacement) {
    options.push(["replace", t("switch-action-replace", { mod: m.replacement.name })]);
  }
  options.push(["disable", m.enabled ? t("switch-action-disable") : t("switch-action-off")]);
  options.push(["remove", t("switch-action-remove")]);
  return h(
    "select",
    { "aria-label": t("switch-mod-action", { mod: m.name }), "data-mod": m.name },
    ...options.map(([value, label]) =>
      h("option", { value, selected: value === (actionValue(action) ?? "disable") }, label),
    ),
  );
}

/** The line saying what could replace mod `m`, with a link to its page. */
function replacementLine(m) {
  const r = m.replacement;
  const line = h(
    "div",
    {
      class: "muted",
      "data-l10n-id": r.version ? "switch-replacement-version" : "switch-replacement",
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
 * Shows `plan` (from `plan_profile_env`) for profile `p` and resolves to
 * what was picked: null if it's cancelled, otherwise `{ copy, actions }`,
 * whether to switch a copy, and what to do with each mod that doesn't fit
 * (for `set_profile_env`). With `gameUpdate`, it's for moving the mods to
 * the game's new version (for `follow_game_update`) rather than switching.
 */
export function askSwitch(p, plan, { gameUpdate = false } = {}) {
  $("#switch-title").textContent = gameUpdate
    ? t("switch-update-title", { profile: p.name })
    : t("switch-title", { profile: p.name });
  $("#switch-go").textContent = gameUpdate ? t("switch-update") : t("switch-switch");
  $("#switch-axes").replaceChildren(...axisLines(p, plan));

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
    ...unfit.map((m) =>
      h(
        "li",
        {},
        actionSelect(m, plan.actions[m.name]),
        h(
          "div",
          {},
          h("span", { class: "mod-name" }, m.name),
          ...unfitReasons(m).map((r) => h("div", { class: "muted" }, r)),
          ...(m.replacement ? [replacementLine(m)] : []),
        ),
      ),
    ),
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
        resolve({ copy: picked === "copy", actions });
      },
      { once: true },
    ),
  );
}
