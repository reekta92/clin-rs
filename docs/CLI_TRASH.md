# Saved trash commands

```sh
clin --vault /path/to/vault trash list --json
clin --vault /path/to/vault trash list --limit 20 --offset 0 --json
clin --vault /path/to/vault trash restore 'trash:…' --if-match 'sha256:…' --json
clin --vault /path/to/vault trash purge 'trash:…' --if-match 'sha256:…' --yes --json
```

These commands inspect the operating system trash without launching the TUI.
`trash list` returns public items originally inside the selected vault, sorted by
original vault-relative path and opaque item ID. Each result includes `id`,
`path`, `revision`, `deleted_at` (Unix seconds), `kind`, and `size_bytes`.
Duplicate original paths remain distinct items. Queries create no configuration,
vault support files, or locks. `features.trash` must be enabled.

IDs are scoped to the canonical vault and native trash identity. Native trash
paths are never returned. Hidden/private paths, legacy encrypted files, symlinks,
special files, disabled file views, and folders containing these entries are
excluded. Unreadable or oversized public items produce partial listing results
with warnings; they cannot be mutated through these commands. Inspection is
limited to 64 MiB of total source bytes and 10,000 entries per item, including its
trash metadata. Large items remain available through the operating system.

Restore and purge require an exact listed ID and revision. Revisions cover the
trash metadata, file contents, names, and filesystem identity/metadata throughout
the inspected tree. A changed item returns `stale_revision`; another vault's ID
or an excluded/missing item returns `not_found`. Restoring never overwrites an
existing destination. Missing public parent folders are recreated by the native
backend. Original contents and permissions are preserved by its native move.
Existing subnote records retained when notes/folders were trashed remain intact.
Purge permanently deletes one item and always requires `--yes`; there is no
implicit purge-all command.

Mutations acquire the existing recovery and document writer guards, reject
pending recovery, and recheck the current item revision before calling the native
backend. They report the original public path and `persisted: true` on success.
A backend failure that may have changed data returns `partial_completion` with
`outcome: "uncertain"`, `published: null`, and `requires_inspection: true`; inspect
both the original path and trash before retrying. External programs and the desktop trash manager
do not participate in Clin's locks; concurrent external changes remain outside
cooperative exclusion.

Guarded CLI trash management currently requires a Freedesktop backend, including
Linux. Windows returns `unsupported` because the existing library cannot expose
the payload/tree needed for full revisions and public-only inspection. macOS
returns `unsupported` because its existing backend does not support listing,
restoration, or purging. The existing platform behavior of `notes trash`,
`folders trash`, and the TUI is unchanged.
