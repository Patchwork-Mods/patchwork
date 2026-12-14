// The window's text in the user's language, with Fluent (see i18n.rs in
// the GUI and in core). Messages are in crates/patchwork-gui/locales: a
// script asks for one with t("id", { name: value }), and index.html marks
// an element with data-l10n-id="id" to have its text (and attributes such
// as title or placeholder, from the message's .title and so on) replaced
// when the window loads. A message a language hasn't got comes from the
// next one in line, ending with English.
//
// This module waits for the messages before anything that imports it
// runs, so text can be formatted straight away. Changing the language
// reloads the window.
//
// The made-up language en-XA (debug builds only) accents the letters,
// doubles the vowels and brackets each message, to show text that isn't
// translated, is cut short or is put together from pieces.

import { FluentBundle, FluentResource } from "./vendor/fluent-bundle/index.js";

/** Same as pseudo() in core's i18n.rs. */
const PLAIN = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const ACCENTED = [..."ȧƀƈḓḗƒɠħīĵķŀḿƞǿƥɋřşŧŭṽẇẋẏẑȦƁƇḒḖƑƓĦĪĴĶĿḾȠǾƤɊŘŞŦŬṼẆẊẎẐ"];

function pseudo(text) {
  let out = "";
  let tag = false; // inside markup like <b> (see fill()), left alone
  for (const c of text) {
    if (c === "<") tag = true;
    if (tag) {
      out += c;
      if (c === ">") tag = false;
      continue;
    }
    const i = PLAIN.indexOf(c);
    const accented = i < 0 ? c : ACCENTED[i];
    out += "aeiouAEIOU".includes(c) ? accented + accented : accented;
  }
  return out;
}

/**
 * LOWER(text) puts text in lower case, for a name shown on its own (like a
 * setting's label, or a tab's) where a language wants it in lower case in
 * the middle of a sentence: "Saved the { LOWER($label) }". Languages whose
 * nouns keep their capitals just leave it out.
 */
const lower =
  (tag) =>
  ([text]) =>
    typeof text === "string" ? text.toLocaleLowerCase(tag) : text;

let loaded = { lang: "en-US", pseudo: false, files: [] };
try {
  loaded = await window.__TAURI__.core.invoke("messages");
} catch (e) {
  console.error("couldn't load the window's messages", e);
}

/** The language in use, for Intl and toLocaleString(). */
export const lang = loaded.lang;
document.documentElement.lang = lang;

const andFormat = new Intl.ListFormat(lang);
/** `items` as a list in the language in use: "A, B and C". */
export const andList = (items) => andFormat.format(items);
/** `items` as andList() puts them, in parts: `{ type: "element", value }`
 *  for each item and `{ type: "literal", value }` between them, for a list
 *  whose items are links or buttons. */
export const andListParts = (items) => andFormat.formatToParts(items);

const orFormat = new Intl.ListFormat(lang, { type: "disjunction" });
/** `items` as a list of choices in the language in use: "A, B or C". */
export const orList = (items) => orFormat.format(items);

/** One bundle per language, best first. */
const bundles = [];
for (const file of loaded.files) {
  let bundle = bundles.find((b) => b.locales[0] === file.lang);
  if (!bundle) {
    // no isolation marks around placeables, as in core; worth another look
    // with a right-to-left language
    bundle = new FluentBundle(file.lang, {
      useIsolating: false,
      transform: loaded.pseudo ? pseudo : (s) => s,
      functions: { LOWER: lower(file.lang) },
    });
    bundles.push(bundle);
  }
  for (const error of bundle.addResource(new FluentResource(file.ftl))) {
    console.error(`${file.lang} messages:`, error);
  }
}

const reported = new Set();

/** Message `id` from the first language that has it, and its bundle. */
function find(id) {
  for (const bundle of bundles) {
    const message = bundle.getMessage(id);
    if (message) return { bundle, message };
  }
  if (!reported.has(id)) {
    reported.add(id);
    console.error(`no message ${id}`);
  }
  return null;
}

function format(bundle, pattern, args) {
  const errors = [];
  const text = bundle.formatPattern(pattern, args, errors);
  for (const e of errors) console.error(e);
  return loaded.pseudo ? `[${text}]` : text;
}

/** Message `id` formatted with `args`, or `id` if there's no such message. */
export function t(id, args) {
  const found = find(id);
  if (!found?.message.value) return id;
  return format(found.bundle, found.message.value, args);
}

/** The attributes an element can get from its message. */
const ATTRIBUTES = new Set(["title", "placeholder", "aria-label", "aria-description", "alt", "label"]);

/** Elements a message's text can have in it, made afresh with just their
 *  text: for a word in bold and the like. */
const INLINE = new Set(["B", "I", "EM", "STRONG", "CODE", "SMALL", "BR"]);

/** Puts `text` in `el` in place of its children. Text with markup in it
 *  can use the INLINE elements, and the element's own children marked
 *  data-l10n-name="name" by naming them (<button data-l10n-name="name">
 *  their text</button>), which keeps them as they are (with their
 *  handlers and classes) but for their text. Anything else is left as
 *  text. */
function fill(el, text) {
  if (!text.includes("<")) {
    el.textContent = text;
    return;
  }
  const named = new Map([...el.querySelectorAll("[data-l10n-name]")].map((c) => [c.dataset.l10nName, c]));
  const parsed = new DOMParser().parseFromString(`<body>${text}`, "text/html").body;
  const rebuild = (from) =>
    [...from.childNodes].map((node) => {
      if (node.nodeType !== Node.ELEMENT_NODE) return document.createTextNode(node.textContent);
      const name = node.getAttribute("data-l10n-name");
      const own = name != null && named.get(name);
      if (own) {
        own.replaceChildren(...rebuild(node));
        return own;
      }
      if (!INLINE.has(node.tagName)) return document.createTextNode(node.textContent);
      const made = document.createElement(node.tagName);
      made.append(...rebuild(node));
      return made;
    });
  el.replaceChildren(...rebuild(parsed));
}

/** Fills in the text and attributes of the elements under `root` marked
 *  with data-l10n-id (and data-l10n-args, as JSON, for the message's
 *  arguments). Their children are replaced by the message's text, but for
 *  those it names (see fill()). */
export function translate(root = document) {
  const elements = root.querySelectorAll("[data-l10n-id]");
  for (const el of [...(root.matches?.("[data-l10n-id]") ? [root] : []), ...elements]) {
    const found = find(el.dataset.l10nId);
    if (!found) continue;
    const args = el.dataset.l10nArgs ? JSON.parse(el.dataset.l10nArgs) : undefined;
    if (found.message.value) fill(el, format(found.bundle, found.message.value, args));
    for (const [name, pattern] of Object.entries(found.message.attributes)) {
      if (ATTRIBUTES.has(name)) el.setAttribute(name, format(found.bundle, pattern, args));
    }
  }
}

translate();
