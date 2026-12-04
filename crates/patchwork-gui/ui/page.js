// Pages: dialogs with class="page" (Settings, a game's settings, Activity),
// shown over the rest of the window rather than as a box in the middle.
// A page isn't modal: the rest of the window is made inert under it, with
// the status bar still in view. Back (a `.back` button in it), Escape, or the
// mouse's back button (see nav.js) close it, back to where it was opened
// from. Only one page is open at a time.

/** What a page covers, made inert while it's open. */
const UNDER_PAGES = "#games-screen, #sidebar, #main";

/** What had focus before each open page, to go back to when it closes. */
const returnFocus = new WeakMap();

/** The pages set up so far. */
const ready = new WeakSet();

function setUp(dialog) {
  if (ready.has(dialog)) return;
  ready.add(dialog);
  // Not modal, so Escape is left to us. On the document, since focus is on
  // the body after a click on the page's text; menus and drop-downs, and
  // dialogs over the page, take it first.
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.defaultPrevented || !dialog.open) return;
    // #profile-menu is a .context-menu that's always there, hidden
    if (document.querySelector(".context-menu:not([hidden]), dialog[open]:not(.page)")) return;
    e.preventDefault();
    dialog.close();
  });
  dialog.addEventListener("close", () => {
    for (const el of document.querySelectorAll(UNDER_PAGES)) el.inert = false;
    const back = returnFocus.get(dialog);
    returnFocus.delete(dialog);
    if (back?.isConnected && !back.closest("[inert]")) back.focus({ focusVisible: false });
  });
}

/** Shows page `dialog` in place of the window, closing any other page.
 * Does nothing if it's open already. */
export function openPage(dialog) {
  setUp(dialog);
  if (dialog.open) return;
  for (const other of document.querySelectorAll("dialog.page[open]")) other.close();
  returnFocus.set(dialog, document.activeElement);
  for (const el of document.querySelectorAll(UNDER_PAGES)) el.inert = true;
  // a collapsed sidebar opened by hovering stays open otherwise
  document.querySelector("#sidebar")?.removeAttribute("data-open");
  dialog.show();
  dialog.scrollTop = 0;
  dialog.querySelector(".back")?.focus({ focusVisible: false });
}
