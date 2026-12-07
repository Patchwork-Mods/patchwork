# The window's messages in American English, which every other language
# falls back to. See crates/patchwork-gui/ui/i18n.js: scripts ask for them
# with t("id", { name: value }), and index.html with data-l10n-id="id"
# (the message's value replaces the element's text, and its attributes,
# like .title or .placeholder, set the element's).
#
# Write them as the rest of patchwork's text is written: whole sentences,
# with plurals and the like as Fluent selectors rather than put together
# in the code. Ids start with where they're shown.

## Settings → Appearance

settings-language = Language
# What following the system comes to, like "System (English)".
settings-language-system = System ({ $language })
settings-language-note = Changing it reloads the window.
