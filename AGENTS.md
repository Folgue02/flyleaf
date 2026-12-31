# Notes for agents

`README.md` covers building, branches and releases. The module map is at the top
of `src/main.rs`.

## Books from previous versions must keep working

Every update has to open books made with any earlier release, without losing
anything and without the user having to do something. Text, colours, positions,
comments, saved versions and pictures all stay.

- **Never rename or reuse a stored name.** That covers the names in
  `Kind::as_str` and the keys in `put_element` (`src/book.rs`). Add new ones
  instead.
- **New fields need a default** for books that do not have them, one that keeps
  the look those books had. See `value` in `element_from_value`.
- **Removing or replacing a feature means converting what it left behind.** The
  old name stays readable in `Kind::parse`, and the result keeps the colours and
  content of the original. See `from_sticky_note`.
- **Convert while reading.** Opening a book must not rewrite it. The new form is
  stored when the user next changes that element.
- **Saved versions, pasted elements and shared books take the same path.** An
  old form can arrive through `element_from_value` and through
  `ElementWire::to_element`, so handle it in both.
- **The files next to the books count too:** `library.json` and `settings.json`.
  Give new fields a serde default, and move changed settings over with
  `keymap_revision` or something like it.

Add a unit test for each conversion. Before a release that changes what is
stored, also make a book with the previous release and open it with the new one.
