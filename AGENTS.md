# Repository guidelines

These rules apply throughout the repository.

- Keep files focused and avoid unnecessary growth. Reuse existing helpers, remove duplication introduced by your change, and keep generated output and unrelated formatting out of the diff.
- Split large or deeply nested functions into smaller, clearly named functions with one responsibility each. Keep the main flow easy to follow and related logic together.
- Comment code where the reasoning matters. Explain non-obvious decisions, invariants, side effects, and failure cases. Keep comments current and avoid narrating obvious statements.
- Before submitting, review the diff for unnecessary additions and run the relevant tests. When refactoring, preserve existing behavior unless the task calls for a change.

## Mod compatibility

Treat mod compatibility as a core architectural requirement for Factorio Server ReFactored.

- Discover content from each server's Factorio version, enabled mods and startup settings. Keep built-in lists out of validation and UI logic that must accept modded content.
- Use the same game configuration for discovery, map preview and creation. Respect the controls each planet or surface exposes, including resources, terrain and enemies.
- Support modded settings, research, items, fluids, statistics and icons. Preserve unknown data on edits and imports. Explain unsupported scripted features and keep them read-only until an integration exists.
- Test affected workflows with vanilla and modded fixtures. Check that switching mod sets refreshes the UI without changing another server or losing settings.
