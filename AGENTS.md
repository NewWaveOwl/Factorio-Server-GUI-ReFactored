# Repository guidelines

These rules apply throughout the repository.

- Keep files focused and avoid unnecessary growth. Reuse existing helpers, remove duplication introduced by your change, and keep generated output and unrelated formatting out of the diff.
- Split large or deeply nested functions into smaller, clearly named functions with one responsibility each. Keep the main flow easy to follow and related logic together.
- Comment code where the reasoning matters. Explain non-obvious decisions, invariants, side effects, and failure cases. Keep comments current and avoid narrating obvious statements.
- Before submitting, review the diff for unnecessary additions and run the relevant tests. When refactoring, preserve existing behavior unless the task calls for a change.
