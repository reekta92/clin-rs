# Upgrading to the plaintext-only app

Backup and encryption features have been removed. clin no longer creates Git repositories, commits, pushes, generates keys, encrypts notes, or decrypts legacy records. Existing vault Git history, encrypted files, and key files are not automatically removed or converted.

## Before upgrading an encrypted vault

1. Securely copy the complete vault, including hidden `.clin` metadata, and separately preserve the original application key files. A vault copy alone does not include the key stored outside it.
2. Use a release that still supports encryption against a copy, with the original key, to recover drafts and decrypt notes. The legacy recovery implementation can discard failed records, so never run this migration against your only surviving copy.
3. Verify recovered plaintext content and supported canvas/drawing formats before opening the copy in this release.
4. Keep originals until the migration and independent backups have been verified.

Legacy `.clin` notes, `.clin/editor_draft.bin`, old `.clin/document-recovery` journals, and opaque encrypted subnote payloads remain untouched by automatic recovery. Startup reports detected legacy notes/recovery records. Encrypted subnotes cannot be read or changed here; use a release that still supports encryption first. Old encrypted catalog caches are not reused or automatically deleted.

## Plaintext recovery and privacy

Recovery now uses version-2 records under `<vault>/.clin/document-recovery-v2`. The directory is private (`0700`) and records use `0600` on Unix. Windows uses inherited filesystem ACLs; review access permissions on shared locations.

These records contain plaintext note contents, including prior contents used for transaction rollback. File permissions are **not encryption**. Choose a vault/filesystem with suitable access controls. A filesystem backup, sync tool, or another process running as your user may copy or read these records.

Draft writes are coalesced off the input thread, with a 150 ms scheduling window. Save and orderly session transitions flush pending writes. Abrupt process or machine failure can lose changes not yet persisted. Failed writes, malformed records, and recovery conflicts are retained and reported, not discarded.

Live draft workers and transactions hold a native shared recovery lock. Startup and migration require the exclusive lock, so they leave recovery records alone while another clin session is writing. The next startup can recover them after those owners close or exit.

If an external-editor save fails, its input stays in the built-in editor and
private recovery storage. If recovery storage also fails, clin retains the
temporary file and reports its path; save a copy before your OS clears temporary files.

`clin maintenance migrate --from SOURCE --yes` copies the complete vault, including attachments, `.base` files, `.obsidian` settings, subnotes, templates, and recovery records. It rejects symlink traversal, nested source/destination vaults, live recovery owners, and read failures. Source data remains in place; external legacy keys still require a separate copy.

`storage set` changes the configured default and records the previous path; it does not
create a vault or copy files. To copy an existing vault into a new location:

```sh
clin storage set /absolute/path/to/new-vault
clin maintenance migrate --from /absolute/path/to/old-vault --yes
```

Migration always requires an explicit source. The destination defaults to the
selected vault, or use `--to DEST`. Existing files fail preflight unless
`--conflict skip` or `--conflict overwrite` is selected explicitly. There are no
interactive collision prompts. Close other Clin sessions before migrating,
then verify per-file results and destination contents before removing the source.
Failures retain completed copies and report remaining work; no batch rollback is implied.

Migration preserves root-relative paths even when all notes live in `notes/`.
Use `clin maintenance migrate --from SOURCE --legacy-layout --yes` only to convert the old layout:
`notes/` contents move to the vault root and `templates/` contents move to
`.clin/templates/`. Private vault metadata is copied in either case.

Migration clears only a matching pending record after an unskipped complete copy.
Invalid local state is retained. If storage selection was saved but its state
record failed, status 7 reports `published: true` and `migration_recorded: false`.
If copying succeeded but state cleanup failed, results contain `copy_complete: true`,
`complete: false`, and `state_error`. Inspect these results before retrying.

## Safe note saving

Loaded notes and public documents share raw-source baseline checks, read-only checks, permission-preserving atomic replacement, and a native lock for cooperating clin writers. A disk change already present when saving is checked causes a conflict rather than silently replacing newer content. Other editors do not honor clin's lock; no cross-application guarantee is made for a write racing inside the final check/publication interval.

Drawing and Canvas engines use the same guarded storage path for eager saves and navigation saves. Canvas save failures remain visible and keep the unsaved model in memory instead of automatically reloading over it.

Ordinary title/body saves retain the existing filename. New notes still derive an initial filename from their title. Explicit rename of Markdown and text files offers a choice to update links and embeds. Existing `rename_on_title_change` settings are retired.

The notes list shows filenames without their extensions, including numbered suffixes such as `test (2)`. Creation and rename prompts preview the resulting filename. Rename in the notes list changes the filename; edit Title in the editor to change the frontmatter title.

## Explicit imports

`import file/url/clipboard` now supports headless conversion into an exact note
path, with explicit `--append` for an existing note. Native text, CSV/TSV, and JSON
inputs reuse the built-in readers; other document formats still require optional
conversion tools. Titles supplied on the command line remain literal.

URL imports reject unresolved or non-success responses, including unsupported
redirects that the HTTP client returns without consulting its redirect policy.
Such responses can no longer reach a general converter and become a misleading
successful note. Imported notes retain revision, recovery, and permission checks.

## Daily goals and automation

When goals are enabled, headless note content writes and task mutations now use
the same successful-save accounting as TUI autosaves and external note editing.
Progress is global across vaults, with qualified note identities. Unchanged bodies,
metadata-only edits, failed writes, and disabled goals do not count. State updates
merge deltas instead of replacing another session's cached totals.

If progress recording fails after publication, the saved document remains intact.
CLI status 7 includes the committed result and an ancillary goals error. An
unchanged retry does not repair an accounting failure; do not repeat an append or
creation just to change progress. `goals reset --yes` clears the current day's
global progress, including other vaults, while retaining targets and other state.

The public `App::save_goals_progress` total-replacement method is removed. Internal
save callers use guarded committed-change accounting; automation should use the
`goals get/set/reset` commands. See [CLI automation](CLI.md) for the complete contract.

## Frontmatter editing and recovery

F7 opens a hidden-by-default properties region above Body for Markdown/text notes. Set `[editor] frontmatter_mode = "raw_yaml"` for raw editing in the same region. `[notes.frontmatter]` controls automatic managed output; disabled fields are retained and explicit edits/removals win for that save. `original_ext` is accepted as a compatibility no-op and existing extension metadata is preserved.

Use raw YAML editing in Terminal.app if Ctrl+Enter opens Terminal's menu instead of applying a property edit.

Version-2 transaction/source-draft records remain readable. New repair-only editor records retain invalid YAML, unfinished property inputs, and conflicting Title/YAML input without automatically writing them into a note. Startup opens the newest repair draft; additional repair sessions remain on disk. Repair and save it using the original baseline; external changes still block replacement. The new enum variant is not readable by older releases, which retain unsupported records. Recovery remains private plaintext under the same permissions and size limits.

Keep stable filename-based wikilinks such as `[[CL-01]]`: ordinary body/property/title saves retain `CL-01.md`. Existing broken links are not rewritten or migrated.

## Retired settings

`[backup]`, `[features].backup`, `[features].encryption`, `[list].preview_encryption`, and backup statusline overrides are removed from configuration. Cleanup preserves unrelated preferences and comments; failures are reported. Keybind files no longer expose a backup scope. These config changes do not touch vault `.git` history or key files.

Use external version control or filesystem backup tools if needed. Removing clin's backup dashboard does not remove the need for independent backups.

Explicit file rename changes only the filename; it preserves source bytes and
does not change the frontmatter title. Plaintext subnotes move with the parent;
opaque legacy subnotes and destination-record collisions block the operation.
An interrupted rename may retain both parent records for manual inspection.

Permission preservation covers Unix mode bits. Replacement does not preserve
owner/group, ACLs, extended attributes, or Windows security descriptors. Review
shared-directory access controls before editing files that depend on those
features. Templates use source conflict checks but do not have note recovery
records.

## CLI automation migration

Core note automation now uses paths including extensions. `notes create` always exits, reads stdin only with `--stdin`, and refuses destination collisions. `notes get` returns a revision; `notes replace` requires that revision through `--if-match`. Explicit title reads reject ambiguity, and invalid or missing explicitly selected configuration fails before mutation. Replace `notes new`, `quick`, `cat`, and `open` usage using the [CLI migration table](CLI.md#migration-from-the-previous-cli). Inspect `clin capabilities --json` for currently implemented commands and JSON support as the remaining rework is delivered.

Replace `config show` with `config path` and add `--yes` to `config reset`. Configuration can be queried and updated without opening a vault. TUI settings now merge unrelated concurrent changes and reject conflicting changes to the same field. Library callers must use a mutable configuration when calling `ClinConfig::save`, which refreshes its effective values and persistence baseline.

Replace `keybinds show` with `keybinds get`; its JSON result includes the preset file path. Keybinding reset requires `--yes`. Empty keybinding arrays now explicitly disable their action. Startup default generation cannot replace a concurrently created override, and legacy flat keybinding files are retained after copying into the preset directory.

Replace `storage migrate` with `maintenance migrate --from SOURCE --yes`. Storage selection no longer initializes the destination. Use explicit `vaults init` or migration before ordinary vault commands. Inspect the [migration contract](CLI.md#explicit-migration) for collision policies, partial completion, and state cleanup.

Template initialization now honors the command's selected vault and strict configuration without TUI bootstrap or automatic recovery. Template CRUD uses exact `.toml` filenames; full-source replacement requires a current revision. CLI replacement keeps filenames independent of display names. Variable set/remove operates on the complete folder-local configuration file. TUI template external editing now validates a temporary copy before publication; failed edits are retained at the reported path. Library initialization returns the created `TemplateSummary` entries, which now include source paths and revisions.
