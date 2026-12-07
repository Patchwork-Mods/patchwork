// Accounts: who the user signs in as, for games patchwork starts itself
// (Settings → Accounts, and the "Sign in…" fix when a game can't start
// without one). Kinds of account come from extensions, grouped by the
// extension they're from, and say how to sign in as data (see core's
// account.rs), so nothing here knows about any one of them. Each way of
// signing in is shown by its view in `signInViews`, by its `kind`: a new
// way only needs a view added there.

import { errorText, invoke, run, status, windowFixes } from "./state.js";
import { $, copyString, h, openExternal } from "./dom.js";
import { andList, lang, t, translate } from "./i18n.js";

const dialog = $("#sign-in-dialog");

/** `url` without its scheme or a trailing slash, for saying where to go. */
const shortUrl = (url) => url.replace(/^https?:\/\//, "").replace(/\/$/, "");

/**
 * How each way of signing in (core's `SignIn`, by its `kind`) is shown in
 * #sign-in-body while patchwork waits for the user: functions taking what
 * `start_sign_in` gave and returning the nodes to show, or `{ nodes, ready }`
 * when the user has to fill something in first, `ready` being a promise of
 * `started` filled in.
 */
export const signInViews = {
  // Go to a page, on any device, and type in a code.
  deviceCode(started) {
    const page = started.urlWithCode ?? started.url;
    const until = new Date(started.expires).toLocaleTimeString(lang, { hour: "numeric", minute: "2-digit" });
    const goTo = h(
      "p",
      { "data-l10n-id": "sign-in-go-to", "data-l10n-args": JSON.stringify({ url: shortUrl(started.url) }) },
      h("a", {
        href: started.url,
        "data-l10n-name": "link",
        onclick: (e) => (e.preventDefault(), openExternal(started.url)),
      }),
    );
    translate(goTo);
    return [
      goTo,
      h(
        "div",
        { class: "sign-in-code row" },
        h("code", { "aria-label": t("sign-in-code") }, started.code),
        h("button", { type: "button", onclick: () => copyString(started.code, t("sign-in-copied-code")) }, t("copy")),
      ),
      h(
        "div",
        { class: "row" },
        h(
          "button",
          {
            type: "button",
            class: "primary",
            // the code's copied too, for pages that don't fill it in
            onclick: () => {
              copyString(started.code, t("sign-in-copied-code")).catch(() => {});
              openExternal(page);
            },
          },
          t("sign-in-open-page"),
        ),
      ),
      h("p", { class: "muted", role: "status" }, t("sign-in-waiting", { time: until })),
    ];
  },

  // Type in a name. #sign-in-body is inside the dialog's form, so Enter is
  // caught here rather than closing the dialog.
  name(started) {
    const input = h("input", {
      id: "sign-in-name",
      autocomplete: "off",
      spellcheck: "false",
      maxlength: started.maxLen ?? null,
      value: lastName,
    });
    let submit;
    const ready = new Promise((resolve) => (submit = resolve));
    const add = h("button", { type: "button", class: "primary" }, t("sign-in-add"));
    const go = () => {
      lastName = input.value.trim();
      add.disabled = input.disabled = true;
      submit({ ...started, name: lastName });
    };
    add.addEventListener("click", go);
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        go();
      }
    });
    queueMicrotask(() => input.focus());
    return {
      nodes: [
        h("label", { class: "field" }, h("span", {}, started.label), input),
        started.hint && h("p", { class: "muted" }, started.hint),
        h("div", { class: "row" }, add),
      ],
      ready,
    };
  },
};

/** The name last typed into a name view, so one that was turned down can be
 * fixed rather than typed again. */
let lastName = "";

/** Whether `word` starts with a vowel, as "yes" or "no", for messages
 *  that want "a" or "an" before it in English. */
const vowel = (word) => (/^[aeiou]/i.test(word) ? "yes" : "no");

/** The games accounts in `group` are for, or its extension if none. */
const gamesOf = (group) => (group.games.length ? andList(group.games) : group.ext);

/** The sign-in that's showing, so a newer one can tell it's been replaced. */
let current = 0;

/**
 * Walks the user through signing in to one of `group`'s kinds of account
 * (`kindId`, or the one they pick if it has more than one) in
 * #sign-in-dialog. Resolves to the account, or null if they gave up.
 */
export function signIn(group, kindId) {
  const seq = ++current;
  const done = new Promise((resolve) => {
    dialog.addEventListener(
      "close",
      () => {
        // stops waiting for the user, if it still is
        if (seq === current) invoke("cancel_sign_in").catch(() => {});
        resolve(dialog.signedIn ?? null);
      },
      { once: true },
    );
  });
  dialog.signedIn = null;
  $("#sign-in-title").textContent = t("sign-in-title", { games: gamesOf(group) });
  // kinds that need another kind's account first can't be picked yet
  const open = group.kinds.filter((k) => !k.blocked);
  const kind = kindId ? group.kinds.find((k) => k.id === kindId) : open.length === 1 && open[0];
  if (kind) start(seq, kind);
  else {
    showBody(
      h("p", {}, t("sign-in-pick")),
      h(
        "div",
        { class: "row" },
        group.kinds.map((k) => h("button", { type: "button", disabled: !!k.blocked, title: k.blocked ?? null, onclick: () => start(seq, k) }, k.title)),
      ),
    );
  }
  if (!dialog.open) dialog.showModal();
  return done;
}

function showBody(...nodes) {
  $("#sign-in-body").replaceChildren(...nodes);
  $("#sign-in-error").hidden = true;
  $("#sign-in-cancel").textContent = t("cancel");
}

/** Signs in with `kind`, as sign-in number `seq` (see `current`). */
async function start(seq, kind) {
  const stale = () => seq !== current || !dialog.open;
  showBody(h("p", { class: "muted", role: "status" }, t("sign-in-asking", { kind: kind.title })));
  try {
    const started = await invoke("start_sign_in", { kind: kind.id });
    if (stale()) return;
    const view = signInViews[started.kind];
    if (!view) throw new Error(t("sign-in-unknown-way", { kind: kind.title, vowel: vowel(kind.title) }));
    const shown = view(started);
    showBody(...(Array.isArray(shown) ? shown : shown.nodes));
    const filled = Array.isArray(shown) ? started : await shown.ready;
    if (stale()) return;
    const account = await invoke("finish_sign_in", { kind: kind.id, started: filled });
    if (stale()) return;
    dialog.signedIn = account;
    lastName = "";
    accountsChanged(kind.id.split(".")[0]);
    status(t(account.default ? "sign-in-done" : "sign-in-done-not-default", { account: account.name }));
    dialog.close();
  } catch (e) {
    if (stale()) return;
    const error = $("#sign-in-error");
    error.textContent = errorText(e);
    error.hidden = false;
    $("#sign-in-body").replaceChildren(
      h("div", { class: "row" }, h("button", { type: "button", class: "primary", onclick: () => start(seq, kind) }, t("sign-in-try-again"))),
    );
    $("#sign-in-cancel").textContent = t("close");
  }
}

/** Fills Settings → Accounts' part for games' accounts: each extension's
 * accounts, and buttons to sign in. Hidden when no game has accounts. */
export async function renderAccounts() {
  const groups = await run("account_groups");
  const box = $("#settings-accounts");
  box.hidden = !groups.length;
  box.replaceChildren(...groups.map(groupSection));
}

function groupSection(group) {
  const what = gamesOf(group);
  const several = group.accounts.length > 1;
  const rows = group.accounts.map((a) =>
    h(
      "li",
      { class: "peer account" },
      h("span", { class: "peer-name" }, a.name),
      group.kinds.length > 1 && h("span", { class: "peer-id" }, group.kinds.find((k) => k.id === a.kind)?.title ?? a.kind),
      several &&
        (a.default
          ? h("span", { class: "badge", title: t("accounts-default-title", { games: what }) }, t("accounts-default"))
          : h(
              "button",
              {
                type: "button",
                onclick: () =>
                  change(
                    group.ext,
                    () => invoke("set_default_account", { ext: group.ext, id: a.id }),
                    t("accounts-made-default", { account: a.name }),
                  ),
              },
              t("accounts-make-default"),
            )),
      h(
        "button",
        {
          type: "button",
          onclick: () =>
            change(
              group.ext,
              () => invoke("remove_account", { ext: group.ext, id: a.id }),
              t("accounts-signed-out", { account: a.name }),
            ),
        },
        t("accounts-sign-out"),
      ),
    ),
  );
  const add = (kind, label) =>
    h(
      "button",
      {
        type: "button",
        class: group.accounts.length || kind.blocked ? null : "primary",
        disabled: !!kind.blocked,
        title: kind.blocked ?? null,
        onclick: async () => {
          if (await signIn(group, kind?.id)) renderAccounts().catch(() => {});
        },
      },
      label,
    );
  const signInWith = (k) => t("accounts-sign-in-with", { kind: k.title, vowel: vowel(k.title) });
  const adds =
    group.kinds.length === 1
      ? [add(group.kinds[0], group.accounts.length ? t("accounts-add-another") : signInWith(group.kinds[0]))]
      : group.kinds.map((k) => add(k, signInWith(k)));
  return h(
    "fieldset",
    { class: "stack", "data-accounts": group.ext },
    h("legend", {}, what),
    h(
      "p",
      { class: "muted" },
      t(group.accounts.length ? (several ? "accounts-signed-in-many" : "accounts-signed-in-one") : "accounts-none", {
        games: what,
      }),
    ),
    rows.length > 0 && h("ul", { class: "peer-list" }, rows),
    h("div", { class: "row end" }, adds),
  );
}

/** Does `action` to extension `ext`'s accounts, then says `done` and shows
 * the accounts as they are now. */
async function change(ext, action, done) {
  try {
    await action();
    status(done);
  } catch (e) {
    status(errorText(e), true);
  }
  accountsChanged(ext);
  await renderAccounts().catch(() => {});
}

/** Tells the rest of the window (Play's "as …", see play.js) that extension
 * `ext`'s accounts changed. */
function accountsChanged(ext) {
  window.dispatchEvent(new CustomEvent("pw-accounts-changed", { detail: { ext } }));
}

// A blocker's Sign in… (see state.js), for a game that needs an account to
// start: signs in to one of the extension's kinds, and tries again if the
// user did.
windowFixes.signIn = async (fix) => {
  const group = (await invoke("account_groups")).find((g) => g.ext === fix.ext);
  if (!group) throw new Error(t("accounts-no-group", { game: fix.game }));
  return !!(await signIn(group));
};
