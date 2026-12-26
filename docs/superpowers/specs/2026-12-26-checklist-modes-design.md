# Checklist modes, permissions and compact steps

Approved on 26 December 2026.

## Why

One "edit" permission covered adding, removing, reordering and completing steps, and any approved
member could save answers. People filling in a checklist also saw every editing field.

## Modes

- A checklist opens in user mode: steps are read-only text to answer, comment on and complete.
- The checklist menu shows "Author mode" only to roles that may use it. Author mode shows the
  editing fields and commands.
- The mode belongs to the open checklist and is not saved.

## Permissions

Seven rights, each held by any of the five member roles (Administrator, Author, Preparer,
Reviewer, Viewer): use author mode, add and edit steps, remove steps, reorder steps and groups,
change rules and tags, answer and comment, complete and reopen steps.

- Administrators hold every right.
- The four editing rights need the author-mode right too.
- `arke-project` enforces the rights on every save. The mode itself is a matter for the pane.
- Projects without saved rights derive them from the older `edit_*` flags. Everyone but Viewers may
  answer and complete.
- Saving rights also writes `edit_*`, true only for a role that holds every editing right, so an
  older Slide never allows more.
- Custom sign-off roles stay labels and carry no permissions.

## Steps

One line per step. A fixed place on the left holds the status icons: complete or open, has rules or
affected by one, and hidden. A comment or written answer always shows under its step; selecting the
step opens the fields to change them.

## Approaches

1. Permissions on the five member roles (chosen): every person already has exactly one.
2. Permissions on custom sign-off roles: needs those roles assigned to people first.
