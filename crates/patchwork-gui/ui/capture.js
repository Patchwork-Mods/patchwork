// Capturing tool output. Tools like DynDOLOD, Nemesis or BodySlide write
// into the game's folder; this keeps what they wrote since the profile was
// deployed as a mod, then deploys again so it's put back from there. Like
// `patchwork capture`.

import { run, state, status } from "./state.js";
import { $, h } from "./dom.js";
import { openProfile } from "./profile.js";
import { closeDeployMenus, deployProfile } from "./deploy.js";
import { andList, t } from "./i18n.js";

const dialog = $("#capture-dialog");
const form = $("#capture-form");

function showError(err) {
  $("#capture-error").textContent = String(err);
  $("#capture-error").hidden = !err;
}

$("#capture").addEventListener("click", async () => {
  closeDeployMenus();
  const p = state.profile;
  form.reset();
  showError(null);
  $("#capture-summary").textContent = "";
  $("#capture-warnings").replaceChildren();
  $("#capture-files").replaceChildren();
  // mods captured into before can be added to
  $("#capture-names").replaceChildren(
    ...p.mods.filter((m) => m.source === "local").map((m) => h("option", { value: m.name })),
  );
  status(t("capture-looking"));
  let output;
  try {
    output = await run("tool_output", { id: p.id });
  } catch (err) {
    // usually that it isn't deployed; say so where it's being looked for
    showError(err);
    output = { files: [], changed: [] };
  }
  status(t("status-ready"));
  const count = output.files.length;
  $("#capture-summary").textContent = count
    ? t("capture-found", { count, profile: p.name })
    : $("#capture-error").hidden
      ? t("capture-nothing", { profile: p.name })
      : "";
  if (output.changed.length) {
    $("#capture-warnings").replaceChildren(
      h(
        "li",
        {},
        t("capture-changed", { count: output.changed.length, files: andList(output.changed) }),
      ),
    );
  }
  $("#capture-files").replaceChildren(
    ...output.files.map((f) =>
      h("li", {}, `+ ${f.path}`, f.replaces && h("span", { class: "muted" }, "  ", t("capture-replaces", { mod: f.replaces }))),
    ),
  );
  $("#capture-name-field").hidden = !count;
  $("#capture-submit").disabled = !count;
  dialog.showModal();
});

form.querySelector("[value=cancel]").addEventListener("click", () => dialog.close());

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  const p = state.profile;
  const name = form.elements.name.value.trim();
  const submit = $("#capture-submit");
  submit.disabled = true;
  showError(null);
  let captured;
  try {
    captured = await run("capture", { id: p.id, name });
  } catch (err) {
    showError(err);
    return;
  } finally {
    submit.disabled = false;
  }
  dialog.close();
  // the sidebar's count of its mods
  state.overview = await run("overview");
  await openProfile(p.id);
  // They were taken out of the game's folder, so they go back in from the
  // mod.
  const deployed = await deployProfile(p.id);
  status(
    t("capture-done", {
      count: captured.output.files.length,
      mod: captured.name,
      new: captured.added ? "yes" : "no",
      deployed: deployed ? "yes" : "no",
    }),
  );
});
