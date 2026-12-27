---
name: add-setting
description: Checklist for adding a new user setting to LightLine (settings.json). Use whenever a change adds, renames or removes a setting, so no place is missed.
---

A LightLine setting has to be added in each place below; a missed one means it silently does not save, load or reset. Look at an existing setting of the same kind (bool, number, choice) and copy how it is done in each place.

## `src/settings.rs`: five places

1. Field in `pub struct Settings` (top of the file).
2. Default value in `impl Default for Settings`.
3. Parsing in `fn parse` (unknown or bad values fall back to the default, never an error that drops the whole file).
4. Writing in `fn to_json`.
5. The JSON key in `const OWN_KEYS`.

Add or extend a unit test in the same file that round-trips the new key (see `parses_valid_json_settings`).

## If the library crate needs it

Settings used inside `src/` (not just the UI) are pushed in through a setter, like `syntax::set_parse_limit_kb` and `local_history::set_enabled`. Call the setter in all three places that already call those two:

- `src/windows_app/app.rs`: on load.
- `src/windows_app/panels.rs`: on reload.
- `src/windows_app/settings_panel.rs`: when the switch or value changes, and on reset to defaults.

## Settings panel (`src/windows_app/settings_panel.rs`)

If users should change it from the panel:

- add a `Setting` variant;
- add its entry in `ROWS`, `label`, `json_key`, `tip`;
- add it to `setting_on_in` / `setting_value`, depending on the kind.

## Docs

- Add a row to the settings table in `docs/USER_GUIDE.md`.
- Add a bullet under `## [Unreleased]` in `CHANGELOG.md` (`#### Added`, bold title, plain words).

## Rules

- No setting may start a process at launch or add a timer.
- Push and let CI run the tests; don't build locally.
