// The Edit dialog for a mod: how one of the profile's mods is shown (its
// name, picture, description, tags, ...) in place of what its source says.
//
// The fields come from the backend (`mod_fields`, see core's edits.rs), so
// a field added there turns up here without changes; editfields.js builds
// them. Games that have kinds of mod (Minecraft's resource packs, say) also
// get a Kind picker, which says where the mod's files go.

import { gameInfo, invoke, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { showProfile } from "./profile.js";
import { changesOf, fieldView, resetAll, wireForm } from "./editfields.js";

const dialog = $("#edit-mod-dialog");
const form = $("#edit-mod-form");
const fieldsEl = $("#edit-mod-fields");
const errorEl = $("#edit-mod-error");
/** The mod the dialog is about, the profile it's in, and its fields' views. */
let open = null;

/** Opens the dialog for mod `m` of the open profile. */
export async function showEditMod(m) {
  const id = state.profile.id;
  let fields;
  try {
    fields = await invoke("mod_fields", { id, name: m.name });
  } catch (err) {
    status(String(err), true);
    return;
  }
  const shown = m.summary?.name ?? m.name;
  $("#edit-mod-title").textContent = `Edit ${shown}`;
  open = { id, name: m.name, views: [], kind: null };
  open.views = fields.map((f) => fieldView(f, "edit-mod", updateResetAll));
  open.kind = kindView(m, gameInfo(state.profile.game)?.kinds ?? []);
  fieldsEl.replaceChildren(...open.views.map((v) => v.el), open.kind?.el ?? "");
  errorEl.hidden = true;
  updateResetAll();
  dialog.showModal();
  open.views[0]?.control.focus();
}

/**
 * The Kind picker for mod `m`, out of the game's `kinds`, or null if it has
 * none. Like a field, it starts out with what the profile says, or else
 * what the mod's source says, and isn't saved as a change when left at the
 * source's.
 */
function kindView(m, kinds) {
  if (!kinds.length) return null;
  const source = m.sourceKind ?? null;
  const known = (id) => kinds.find((k) => k.id === id);
  const sourceName = source ? (known(source)?.name ?? source) : null;
  const control = h(
    "select",
    { id: "edit-mod-kind", name: "kind" },
    h("option", { value: "" }, sourceName ? `${sourceName} (its source says)` : "Go by its files"),
    kinds.map((k) => h("option", { value: k.id }, k.name)),
  );
  // a kind the game no longer has is still shown, so it isn't lost silently
  if (m.kind && !known(m.kind)) control.append(h("option", { value: m.kind }, m.kind));
  control.value = m.kind && m.kind !== source ? m.kind : "";
  const help = h("small", { class: "muted" });
  const badge = h("span", { class: "edit-mod-changed" }, "Changed");
  const value = () => control.value || null;
  const changed = () => value() !== null;
  const resetButton = h(
    "button",
    {
      type: "button",
      class: "link edit-mod-reset",
      title: "Go back to what the mod's source says",
      onclick: () => {
        reset();
        control.focus();
      },
    },
    "Reset",
  );
  const el = h(
    "div",
    { class: "field edit-mod-field edit-mod-kind", "data-field": "kind" },
    h("div", { class: "edit-mod-label" }, h("label", { for: control.id }, "Kind"), badge, resetButton),
    control,
    help,
  );
  const update = () => {
    const isChanged = changed();
    el.classList.toggle("changed", isChanged);
    badge.hidden = resetButton.hidden = !isChanged;
    const picked = known(value() ?? source);
    help.textContent = [
      "Says where its files go.",
      picked?.description && `${picked.name}: ${picked.description}.`,
    ]
      .filter(Boolean)
      .join(" ");
    updateResetAll();
  };
  const reset = () => {
    control.value = "";
    update();
  };
  control.addEventListener("change", update);
  update();
  // what the profile says now, to tell whether saving changes it
  return { el, control, changed, reset, value, saved: m.kind ?? null };
}

/** Only offers to put every field back when some have changed. */
function updateResetAll() {
  const views = [...(open?.views ?? []), ...(open?.kind ? [open.kind] : [])];
  $("#edit-mod-reset").disabled = !views.some((v) => v.changed());
}

wireForm(dialog, form, errorEl, async () => {
  const { id, name, views, kind } = open;
  if (kind && kind.value() !== kind.saved) {
    await invoke("set_mod_kind", { id, name, kind: kind.value() });
  }
  const profile = await invoke("set_mod_edits", { id, name, changes: changesOf(views) });
  dialog.close();
  if (state.profile?.id === id) showProfile(profile);
  status(`Saved changes to ${name}`);
});

$("#edit-mod-reset").addEventListener("click", () => {
  resetAll(open?.views ?? []);
  open?.kind?.reset();
});
