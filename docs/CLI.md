# Command-line automation

`clin capabilities --json` reports the implemented commands, JSON support, and platform support. Saved notes, configuration, vaults, templates, imports, attachments, tasks, goals, Bases, Calendar, graph inspection, Canvas, drawings, and guarded trash operations run without TUI bootstrap. The interactive command shell and IPC/live TUI control are outside the scope of this rework.

See [Canvas commands](CLI_CANVAS.md), [drawing commands](CLI_DRAW.md),
[trash commands](CLI_TRASH.md), and the exhaustive [action coverage](CLI_ACTION_COVERAGE.md)
for saved-data equivalents and explicit session-only exclusions.

Run `clin` or `clin tui` to launch the TUI. Use `clin tui --open boards/Plan.canvas`
to open a direct, public vault path. Native `.base`, `.canvas` and `.draw` files
open in their own views, never in the Markdown editor. Saved note commands execute
and exit without initializing terminal state, loading the application UI, or reading
stdin unless `--stdin` is supplied.

## Targets and configuration

Use vault-relative paths including `.md` or `.txt`. Paths use `/`, cannot contain `.` or `..` components, and cannot expose hidden directories, legacy encrypted files, or targets outside the vault. Moves and trash reject symlink traversal. An explicit destination collision fails; creation never silently adds a filename suffix.

```sh
clin --vault /path/to/vault notes list --limit 200 --offset 0
clin --vault /path/to/vault notes get projects/design.md --json
clin --vault /path/to/vault notes get --title 'Design' --raw
```

Only reads support explicit title lookup. Matching is case-insensitive; multiple matching titles produce an ambiguity error with candidate paths. Mutations always require paths. Note titles and filenames are independent; renaming a file does not edit its title or rewrite references.

Note commands require an existing vault. An explicit `--config FILE` must exist and parse successfully. A missing default config uses defaults in memory. Queries never create support directories, rewrite config, migrate formats, or recover drafts. Existing recovery records block saved-data mutations until explicitly recovered.

## Vault initialization and maintenance

```sh
clin --vault /path/to/new-vault vaults init
clin maintenance inspect --json
clin maintenance recover --yes --json
clin maintenance migrate --from /path/to/source --to /path/to/destination --yes --json
clin storage show --json
clin storage set /path/to/destination --json
clin storage reset --json
clin config path --json
clin keybinds export --json
clin cache status --json
clin cache reset --json
```

`vaults init` creates the selected vault directory without migration, recovery, or configuration changes. Repeating it reports `changed: false`. `maintenance inspect` reports the selected vault's existence, pending recovery records, local state path, and pending migration without modifying them. It works before the vault is initialized. Unreadable, corrupt, empty, or unsupported state is retained and reported as a partial result. Explicit recovery requires `--yes`, reports a busy lease when a TUI recovery worker is active, and retains conflicts or corrupt records. Retained records produce exit status 7 with `records_removed`, `records_retained`, and `complete: false`. Editor-only drafts require the TUI; legacy encrypted records require the previous release.

`storage show` reports the selected vault path. `config path` reports the config path even if the file is missing or malformed. Keybinding queries validate existing overrides without creating default files. `cache status` and `cache reset` address only the selected vault's scoped summary cache; reset preserves legacy caches and other vaults' caches.

`storage set` and `storage reset` update the future configured default through coordinated config publication. They do not create a vault or copy data. Use `vaults init` for an empty destination or explicit migration for existing data. A command-level `--vault` selects queries and migration's default destination; it does not replace the configured default being updated by set/reset. Selection records the earliest pending source and the latest destination in local state. If configuration publication succeeds but recording fails, exit status 7 includes `published: true` and `migration_recorded: false`; inspect these fields before retrying.

### Explicit migration

Migration requires `--from SOURCE` and `--yes`; it never infers a source or prompts. `--to DEST` defaults to the command's selected vault. Neither path changes the configured default. The source remains intact, including attachments, hidden files, legacy payloads, and recovery records. Native lock files stay local. Close active Clin sessions first: migration requires exclusive recovery ownership and coordinates calendar and document writers for both roots.

The complete source tree is checked before copying files. Symlinks, special files, nested roots, incompatible legacy mappings, and structural collisions fail. The default `--conflict error` reports existing file collisions without copying data. Choose `--conflict skip` to retain existing files or `--conflict overwrite` to replace preflighted existing files. New destination files and changed sources/destinations detected after preflight stop execution without overwriting them. Other programs that ignore Clin locks remain outside cooperative exclusion.

Results report `completed`, `skipped`, `directories_created`, `failed`, and `unattempted` in deterministic order. A failure after publication retains completed copies and returns partial status 7; there is no batch rollback. Successful policy execution has `copy_complete: true`, including deliberate skips. A pending migration record is cleared only after an unskipped copy matching both its source and destination. `state_record_cleared` reports cleanup; a cleanup failure returns overall `complete: false`, `copy_complete: true`, and `state_error` while retaining local state.

Normal migration preserves vault-relative paths. Add `--legacy-layout` only for the old layout: `notes/` contents map to the root and `templates/` contents map to `.clin/templates/`. Other root assets remain at their existing relative paths. Verify destination contents before removing any source files or external legacy keys.

## Vault registry

```sh
clin vaults list --json
clin vaults add /path/to/vault
clin vaults rename /path/to/vault 'Work notes'
clin vaults rename /path/to/vault ''
clin vaults remove /path/to/vault
```

Registry operations update `[core].vaults` and `[core.vault_names]` through coordinated configuration saves. Add accepts a path that expands to an absolute directory path, preserves literal `~`/`$VAR` references, and permits a directory that has not been created yet. It never initializes or selects the vault. Existing aliases, including symlinks, are deduplicated through the same identity rules as the TUI switcher.

Rename updates only the display name; an empty name clears it. Remove deletes registrations and their aliases while preserving every vault file. The configured default vault is protected from removal. Use storage configuration to choose another default first. List includes the current command's vault, the configured default, and registered vaults, with separate `current` and `configured_default` indicators. It needs no existing vault and creates no files. Pagination preserves current-first registry order.

## Keybindings

```sh
clin keybinds get --json
clin keybinds get list quit --json
clin keybinds export --preset vim
clin keybinds set list quit 'Ctrl+q'
clin keybinds set list quit 'Ctrl+x Ctrl+q' --preset vim
clin keybinds set list quit
clin keybinds reset --yes --preset vim
```

Get returns effective bindings with their preset and file path; scope and action selectors narrow the result. Export writes effective TOML in normal output. `--preset` selects `default`, `helix`, `vim`, or `emacs` without changing the active preset in config. Missing override files use built-in bindings in memory. Queries require no vault and create no files.

Set replaces one action's key combinations; omit combinations to disable it explicitly. Scope and action names use their TOML spellings. Invalid scopes, actions, and combinations fail before publication. Invalid existing combinations produce partial query results with warnings; mutations require a valid resulting preset. Reset requires `--yes` and replaces only the selected preset.

CLI changes preserve comments, unrelated overrides, and file permissions. TUI saves, startup repair, and headless mutations share native preset locks. Startup default creation never replaces a concurrently created override. Legacy flat preset migration retains its original source; saved preset queries do not perform migration.

## Configuration

```sh
clin config path
clin config get --json
clin config get goals.word_goal --json
clin config set goals.word_goal --value 750
clin config set ui.theme --value '"nord"'
clin config set editor.external_command --value '"nvim"'
clin config unset editor.external_command
clin config validate --json
clin config edit
clin config reset --yes
```

Configuration commands need no vault. `get` returns effective typed settings; unknown or omitted optional keys return `not_found`. Dotted keys use letters, digits, and underscores. Update named maps and arrays through their owning key, such as `core.vault_names` or `calendar.caldav`. `--value` is JSON; strings must include JSON quotes. Unknown keys, unknown nested fields, invalid types, null values, and invalid configuration values fail before publication. Unset removes an explicit value so its default applies. Credential references such as `password_env` remain literal variable names in output.

Writes use a native configuration lock, preserve unrelated values and comments, and retain existing file permissions. Config symlinks resolve to their target for coordinated publication. Busy writers return status 5; read-only files return status 8. TUI saves merge field changes against their loaded baseline, preserve unrelated concurrent settings, and reject conflicting field changes with status 4. A successful save refreshes its baseline and effective settings.

External config editing uses the same private temporary-file workflow as note editing. It can repair malformed existing configuration. Editor failure, invalid edited TOML, or an intervening config change retains the temporary input and reports its path. Reset requires `--yes`, can repair malformed configuration, and preserves vault data and local state. `path`, `get`, and `validate` never create files or locks.

## Templates and folder variables

```sh
clin templates init --json
clin templates list --json
clin templates get meeting.toml --json
clin templates get meeting.toml --raw
clin templates create custom.toml --input custom-template.toml
clin templates replace custom.toml --if-match 'sha256:…' --stdin
clin templates validate custom.toml
clin templates render custom.toml --folder books/chapter --json
clin templates render custom.toml --folder books/chapter --raw
clin templates delete custom.toml --yes --if-match 'sha256:…'
clin templates variables get books/chapter --json
clin templates variables set books/chapter --input folder-variables.toml
clin templates variables set books/chapter --if-match 'sha256:…' --input folder-variables.toml
clin templates variables remove books/chapter --yes --if-match 'sha256:…'
```

Template commands require an existing vault and enabled templates. Initialization creates meeting, todo, and journal examples only when the template directory is empty; it preserves existing files and never initializes config, keybindings, or another vault. Its result includes `changed` and the exact `created` entries. Unresolved recovery records block saved-data mutations.

Template targets are exact filenames including `.toml` within the selected vault's `.clin/templates/`; they cannot traverse symlinks or include path separators. Create/replace consume complete TOML through one explicit content input. Get returns complete source, its revision, and a parsed view. Malformed sources remain inspectable with `valid: false`, warnings, and partial status 7; `get --raw` returns exact bytes without requiring valid TOML. Validate reports malformed TOML as invalid input. Replace requires a current revision and keeps the exact filename even if the display name changes. Delete requires `--yes`; its revision precondition is optional. List includes source paths and revisions; its `filename` field retains the historical stem without `.toml`.

Rendering reuses built-ins, folder inheritance, and substitution rules. It creates no note or destination folder. JSON returns title, content, missing variables, and `persisted: false`; raw mode writes only content bytes. Unknown variables remain literal with warnings. Creating a note from a template still uses `notes create --template DISPLAY_NAME`; explicit title/body inputs remain literal.

Variable commands address a folder's entire local `.clin-template.toml`. Get returns its source and revision, parsed local settings, and effective inherited variables. A missing local file has `exists: false`; inherited settings remain available. Invalid local or inherited files produce partial results with warnings while preserving source and revision for repair. Set accepts complete TOML with `inherit_parent` and `[variables]`, validates names and reserved built-ins, and requires `--if-match` when replacing an existing file. Remove deletes the entire local file, requires `--yes`, and leaves ancestors intact. To select the vault root, omit the folder for get or pass `''` explicitly to set/remove.

Template and variable writes share native coordination, source baselines, and permission-preserving publication with TUI editing. External TUI template editing uses a private temporary source; editor failure, invalid output, or a stale original retains that input and reports its path. Other programs that ignore Clin locks remain outside cooperative exclusion. Templates retain their existing lack of note recovery records; keep reported failed-edit input until verified.

## Content input and output

Supply exactly one input source: `--body TEXT`, `--input FILE`, or `--stdin`. Text must be valid UTF-8 and at most 16 MiB, including the resulting document after append. Omitting input during creation creates an empty body. A pipe alone does not select stdin.

```sh
printf 'Meeting notes\n' | clin notes create meetings/today.md --title 'Meeting' --stdin
clin notes create imported.md --input notes.txt
clin notes create exact.md --source --input complete-source.md
clin notes get exact.md --source --raw
```

`--source` reads or writes complete source including frontmatter. Body-only replacement preserves unrelated frontmatter, comments, and line-ending conventions. `--raw` writes content bytes without adding a newline and conflicts with `--json`.

Normal output is concise text. Global `--json` produces one result envelope on stdout:

```json
{"schema_version":1,"data":{"path":"a.md","revision":"sha256:…","changed":true,"persisted":true},"warnings":[]}
```

Diagnostics use stderr. JSON failures use this envelope:

```json
{"schema_version":1,"error":{"code":"stale_revision","message":"Saved data changed since the supplied revision.","retryable":false,"details":{}}}
```

Help, version, and argument syntax failures retain Clap formatting. Partial list results appear on stdout with `complete: false`, warnings, and exit status 7. Pagination is deterministic by path; each invocation observes an independent snapshot, so concurrent changes can affect later pages.

## Revisions and mutation safety

Document revisions are `sha256:` tokens over exact persisted source bytes. Subnotes use parent-collection revisions as described below. Capture a revision, then supply it for replacement:

```sh
revision=$(clin notes get a.md --json | jq -r '.data.revision')
clin notes replace a.md --if-match "$revision" --body 'Replacement body'
clin notes replace a.md --if-match "$revision" --source --input complete-source.md
clin notes append a.md --body 'Additional text'
clin notes rasterize a.md --if-match REVISION
```

Every replacement requires `--if-match`. Append and property mutations can also accept preconditions. A stale revision is a conflict and leaves current bytes intact. Cooperating writers coordinate through the vault lock; noncooperating editors remain subject to the existing baseline checks rather than a filesystem-wide transaction guarantee. Do not automatically retry create or append after an uncertain outcome.

`notes rasterize` applies the existing spacing normalizer to the body: it removes redundant blank lines and trailing whitespace outside fenced code, retains frontmatter, and reports `changed: false` for an unchanged result. Its optional `--if-match` checks the saved revision before normalization. This operation normalizes text; it does not render an image. The corresponding TUI action saves through the active editor baseline and retains local edits if another writer changed the note.

```sh
clin notes copy a.md archive/copy.md
clin notes move a.md archive/a.md
clin notes rename archive/a.md archive/renamed.md
clin notes trash archive/renamed.md --yes
```

Copy preserves source bytes, Unix permissions, and dependent subnotes. Move and rename preserve dependent subnote ownership. A failure after primary publication reports `partial_completion` with publication details. Trash uses the operating system backend and requires `--yes`.

## Calendar

```sh
clin calendar events list --json
clin calendar events list --deleted --limit 100 --offset 0 --json
clin calendar events get EVENT_ID --json
clin calendar events get EVENT_ID --raw
clin calendar collections --json
clin calendar conflicts list --json
clin calendar occurrences --from 2026-10-01 --until 2026-11-01 --json
```

Calendar inspection requires the Calendar feature. Commands read the saved per-vault store without creating it or contacting a server. Event resource IDs remain stable UUIDs, distinct from iCalendar UIDs. Event lists sort by resource ID; `--deleted` includes pending remote deletions. `events get --raw` returns exact saved iCalendar source, including retained extension properties. Results include an opaque `revision` over the complete saved Calendar store bytes; any stored Calendar change invalidates that revision. Unsupported store versions and private support-directory aliases fail explicitly.

Occurrence queries require an explicit half-open local-date range: `--from` is included and `--until` is excluded. Positive-duration events ending exactly at the first midnight are excluded. Timed events include RFC 3339 local times with offsets and UTC instants; all-day events use date strings and exclusive end dates, with null UTC fields. Recurrence and timezone handling reuse the TUI engine. Existing per-series expansion limits and a shared 10,000-occurrence aggregate limit produce warnings and partial-completion status when exceeded. Linked public notes sort deterministically; unavailable associations also produce partial completion. Pagination applies after expansion and sorting. Collections and conflict inspection expose saved state only.

```sh
clin calendar events create --body '{"title":"Review","start":"2026-11-06","end":"2026-11-07"}' --json
clin calendar events create --input event.json --collection https://calendar.example/events/ --json
clin calendar events update EVENT_ID --if-match REVISION --body '{"title":"Updated"}'
clin calendar events update EVENT_ID --if-match REVISION --scope series --body '{"repeat":"FREQ=WEEKLY;COUNT=4"}'
clin calendar events delete EVENT_ID --if-match REVISION --scope series --yes
clin calendar conflicts resolve EVENT_ID --if-match REVISION --choice local
clin calendar conflicts resolve EVENT_ID --if-match REVISION --choice remote
```

Creation accepts JSON `title`, `start`, and `end`, plus optional `location`, `description`, and `repeat` strings. Updates accept any subset of those fields; omitted fields remain unchanged, empty strings clear optional fields, and unknown fields or null values fail. Titles stay literal. Dates and times follow the native Calendar editor: all-day `YYYY-MM-DD` dates with an exclusive end, local `YYYY-MM-DDTHH:MM`, or RFC 3339 times with offsets. Start and end must have matching kinds and a positive duration. Creation without `--collection` stays local; an explicit collection must be discovered, writable, and associated with a configured account.

Updates, deletions, and conflict choices require the latest whole-store `--if-match` revision. Updates/deletions involving a recurring series require `--scope series`; no individual-occurrence editing is available. Native rescheduling restrictions for series with exceptions remain in force. The same Calendar domain methods serve the TUI and CLI, retain UID and unowned iCalendar properties, and check collection permissions and unresolved conflicts. No-op updates retain exact stored bytes and revisions. Deletion requires `--yes`; previously synchronized resources retain a pending deletion for the next sync, while local resources are removed. Note associations are retained.

Conflict resolution always requires `--choice local` or `--choice remote`. Local keeps pending edits and adopts the observed remote baseline; remote adopts the saved remote source or deletion. Resolving does not contact a server. Ordinary mutations reject pending document recovery and coordinate with Calendar sync and other writers. Results include the resulting revision, `changed`, and publication state; a failure after publication retains the committed result. TUI creation also retains its published ID on a finalization failure, so a form retry does not create a duplicate event.

```sh
clin calendar import events.ics --if-match CALENDAR_REVISION --json
clin calendar export --output events.ics --json
clin calendar export --output events.ics --overwrite
clin calendar links add EVENT_ID Note.md --if-match NOTE_REVISION --json
clin calendar links remove EVENT_ID Note.md --if-match NOTE_REVISION --json
```

Import reads a regular UTF-8 file of at most 16 MiB and validates every series before publication. At most 10,000 series are accepted. Events import into Local; identical local UID/source pairs are skipped, while differing duplicate UIDs reject the entire batch. The optional import revision checks the whole Calendar store. Export includes every active series, preserves component extensions, and deduplicates identical timezone definitions; conflicting timezones or duplicate UIDs refuse export. It requires an explicit output path, creates a new file by default, and replaces an existing file only with `--overwrite`, preserving its permissions.

Note links are idempotent setters over Markdown `calendar-events` frontmatter. Add requires an active event; remove permits orphan cleanup after an event was deleted. The optional `--if-match` checks the note's exact-source revision. Results return that note `revision` and a separate `calendar_revision`. Unrelated frontmatter, comments, line endings, and the body are preserved through native property validation. Malformed link lists and incompatible property declarations fail before publication. Repeated form saves also retain an existing association.

```sh
clin calendar sync --json
clin calendar sync --account Work --timeout 60 --json
```

Sync waits for completion. With no selector it uses all configured accounts; `--account` matches one exact configured name. Missing or ambiguous selections and duplicate selected account URLs fail before network requests. The total deadline defaults to 60 seconds; `--timeout` accepts 1–3600 seconds. Ctrl-C cancels with status 130. Recovery preflight releases document coordination before networking, so ordinary note saves can continue while the separate Calendar lock excludes competing event writes and syncs.

Results include the actual saved `revision`, `changed`, completed `collections`, retained `conflicts` across the saved Calendar store, and acknowledged `remote_writes`. Retained conflicts produce partial status 7 and require an explicit conflict choice. Authentication failures use status 8 (`permission_denied`), timeouts status 9, and server/transport failures status 1 (`internal`); HTTP failures include `http_status` and a `kind`. Errors retain progress in `error.details.result`, including earlier published checkpoints, and `error.details.published` reports whether this run changed saved data. No rollback is implied.

Sync preserves native ETags, conditional PUT/DELETE, same-origin restrictions, and environment-based credential references. It never automatically replays a failed request. If a write may have reached the server without a confirmed local checkpoint, `remote_outcome_uncertain` is true and `pending_resource` identifies it. Pending edits remain saved locally. Inspect remote state before deciding to rerun; the next explicit sync pulls first and reconciles the saved UID and ETag. Password values and remote response bodies are not included in failure output.

## Graph

```sh
clin graph nodes --json
clin graph edges --limit 100 --offset 0 --json
clin graph neighbors folder/Note.md --json
clin graph export --output graph.json --json
clin graph export --output graph.json --overwrite --json
```

Graph commands require `features.graph_view` and read the full public vault metadata snapshot. They use exact vault-relative file paths as node identities, including public attachments, so same-named notes in different folders remain separate. Nodes and neighbors sort by path; edges sort by source, resolved target, original link, and kind. Collection results use ordinary pagination. Queries initialize no storage, launch no terminal/image/physics workers, and maintain no separately saved graph.

Edges contain `source`, resolved `target` or null, original `link`, and `kind` (`link` or `embed`). The shared Markdown/frontmatter parser and link resolver handle relative paths, percent escapes, aliases, headings, and ambiguous names. Missing, ambiguous, private, encrypted, and symlink targets remain unresolved; graph queries never invent destination nodes. Ordinary external Markdown URLs and references inside code spans are excluded by the shared parser. Equivalent edge records are deduplicated. Text edge rows identify unresolved targets explicitly.

`neighbors` requires an existing exact public file path and returns unique neighboring paths with `incoming` and `outgoing` flags. A self-link sets both flags. Unresolved links remain available through `edges` and export without creating neighbors. Relationship changes continue to use ordinary note/link edits.

JSON export includes the complete unpaginated snapshot as `schema_version`, `nodes`, `edges`, `complete`, and `warnings`. It requires an explicit output path, refuses replacement by default, and preserves destination permissions with `--overwrite`. Output is limited to 16 MiB. Metadata property failures retain available nodes and diagnostics: query/export results report `complete: false` and status 7; incomplete collection totals are null. An export can therefore publish a partial snapshot with explicit warnings. Fatal scan failures publish no export. Post-publication durability failures retain the committed output result.

## Bases

```sh
clin bases list --json
clin bases create inventory.base
clin bases get inventory.base --raw
clin bases replace inventory.base --if-match REVISION --input inventory.yaml
clin bases validate inventory.base --json
clin bases query inventory.base --view Totals --limit 100 --offset 0 --json
clin bases query inventory.base --search project --json
clin bases export inventory.base --view Totals --format csv --output ./inventory.csv
clin bases export inventory.base --format markdown --output ./inventory.md --overwrite
```

Bases commands require `features.bases_view` and an exact public `.base` path. Reads do not initialize storage. Creation uses the built-in table when content is omitted; supplied YAML is validated before publication. Replacement requires its complete-source revision. Unsupported plugin views retain their configuration and produce warnings; `validate` reports partial completion when those views cannot be checked. A selected unsupported view fails explicitly. Exact view names must be unambiguous; omission selects the first saved view.

Queries call the same public metadata loader, expression evaluator, work budgets, ordering, grouping, summaries, and Find matching as the TUI. Private files remain excluded, and an incomplete metadata scan fails instead of silently dropping files. Formula errors fail explicitly. The saved Base is the `this` host; time and random expressions are evaluated afresh for each invocation. SIGINT cancels metadata/evaluation work. No overlay or UI worker is constructed.

JSON results include the Base revision, resolved view, columns, paginated `items`, groups, summaries, matched and returned totals, and diagnostics in `warnings`. Each cell has `type` and `value`; nested values retain types. Objects use ordered key/value entries. Dates use RFC 3339; durations expose months and milliseconds. Non-finite numbers use `NaN`, `Infinity`, or `-Infinity` strings with type `number`. Strings with unpaired UTF-16 surrogates additionally expose exact `utf16` code units. Group `row_indexes` refer to absolute item indexes and include only the current page; group and overall summaries cover the complete query result. A saved view limit applies before CLI pagination.

Exports include every row selected by the saved view, without CLI pagination, and enforce the 16 MiB export bound even for header-only results. CSV protects both data cells and column headers against spreadsheet formulas. An explicit filesystem output and existing parent directory are required. Existing destinations fail unless `--overwrite` is supplied. Publication is atomic and preserves existing file permissions on replacement; a failure after publication retains the committed output details. Markdown escapes raw HTML and cell separators. Exports do not execute rendered content.

```sh
clin bases views list inventory.base --json
clin bases views add inventory.base Cards --layout cards --if-match REVISION
clin bases views set inventory.base Cards order --value '["file.name", "formula.total"]'
clin bases views unset inventory.base Cards groupBy
clin bases views remove inventory.base Cards --yes
clin bases formulas list inventory.base --json
clin bases formulas set inventory.base total 'note.price * note.amount'
clin bases formulas remove inventory.base total
clin bases fields set inventory.base filters --value '"file.ext == \"md\""'
clin bases fields unset inventory.base filters
```

View, formula, and field setters use the same lossless YAML methods as native authoring. They retain unrelated comments and extension fields, validate edited views and previously valid views before saving, and preserve unrelated invalid views with warnings. Optional `--if-match` rejects a stale Base revision. View names must resolve exactly and uniquely. Adding supports Table, List, Cards, and Kanban; removing requires `--yes` and cannot remove the last view. `views set` accepts a JSON field value, while `unset` removes the field. `fields` manages the global `filters`, `properties` (display labels/settings), and `summaries` fields. Formula expressions are compiled before publication; formulas retain evaluator restrictions.

Bulk note properties use explicit Markdown paths and complete-source revisions:

```sh
clin bases properties apply --input property-edits.json --json
```

```json
{
  "targets": [
    {"path": "a.md", "revision": "sha256:..."},
    {"path": "b.md", "revision": "sha256:..."}
  ],
  "set": {"score": 3, "reviewed": true},
  "remove": ["obsolete"]
}
```

Supply between one and 1,000 unique targets, with at least one set/remove operation. Unknown request fields and conflicting property keys fail. `note.` prefixes are accepted for property keys; file metadata and formula properties remain read-only. Every target revision and declared property type is checked before publication. The existing 32 MiB transaction history budget, frontmatter validation, permission preservation, and recovery journal apply. One document writer covers the complete batch and rollback; cooperating writers receive busy errors. Stale or invalid preflight leaves every target unchanged. Noncooperating filesystem changes still receive baseline checks. A rollback conflict retains external bytes and its recovery record with a partial-completion result. Results include each target's revision and `changed` state. Property-only changes do not count toward writing goals.

## Search

```sh
clin search 'design' --json
clin search 'design' --body 'decision' --folder projects --tag rust --pinned
clin search 'design f:projects t:rust p: g:decision' --json
clin search 'dsgn' --match fuzzy --limit 50 --offset 0
```

Search defaults to case-insensitive literal title/path matching. A body query additionally requires a matching body line; results include body-relative one-based line numbers and snippets. Folder filters include descendants, while `--folder ''` selects only the root. Repeated `--tag` options match any supplied frontmatter tag. Explicit flags override corresponding query filters. The default matching mode and query parser are shared with TUI search; `--match fuzzy` uses subsequence matching. Search scans saved public Markdown/text notes and does not construct the TUI.

Results are ordered by path. Body output is limited to 200 matching lines per note and 20000 per page; `match_count` includes omitted lines. Read failures and omitted lines produce `complete: false`, warnings, and exit status 7. Pagination limits matching documents; snippets are previews limited to 160 characters. `sn:` is reserved for `subnotes search` and reports unsupported in this command.

## Subnotes

```sh
clin subnotes list projects/design.md --json
clin subnotes create projects/design.md --title 'Decision' --body 'Use the shared writer.'
clin subnotes get projects/design.md SUBNOTE_ID --json
clin subnotes get projects/design.md SUBNOTE_ID --raw
clin subnotes replace projects/design.md SUBNOTE_ID --title 'Updated decision' --input body.md --if-match REVISION
clin subnotes delete projects/design.md SUBNOTE_ID --yes --if-match REVISION
clin subnotes search 'decision' --json
clin subnotes search 'dcsn' --match fuzzy --parent projects/design.md
```

Targets use an existing public regular file's exact path and the stored subnote ID. Parent paths cannot traverse symlinks. Parents may be Markdown, text, or structured files; subnote operations do not parse or rewrite the parent source. Subnotes and the parent's view must be enabled in configuration. Creation generates and returns a UUID using the TUI's existing identity convention. Existing string IDs remain valid. Duplicate IDs produce an ambiguity error for get, replace, and delete; array positions and titles never select a subnote.

Get returns title, body content, timestamp, and revision. Raw mode writes only body bytes. Create accepts the ordinary explicit content inputs; omitted content creates an empty body. Replace requires both a title and explicit body input, preserves the ID, and requires `--if-match`. Create and delete optionally accept a revision; deletion always requires `--yes` and permanently removes that subnote from the database. Identical replacements report `changed: false` and preserve timestamps and database bytes.

Subnote revisions cover the parent's complete ordered collection, including IDs, titles, body bytes, and timestamps. They hash the UTF-8 JSON encoding of `[parent_path, subnotes]` using SHA-256 and use the same token syntax as document revisions. List exposes a revision even for an empty parent. Every item and mutation returns its parent collection's revision. Any change within that parent invalidates the token; writes to other parents do not. These tokens do not hash the whole binary database or the parent file's source.

List and search use deterministic parent-path/ID order with `--limit` and `--offset`. Search matches titles or complete bodies using the shared case-insensitive literal matcher; fuzzy matching is optional. Search body previews are limited to 160 characters. Empty queries are invalid. Global search reads the database once and skips disabled file views. Unsupported opaque legacy records and unavailable or non-public parents remain intact and cause visible partial results, warnings, and status 7. Parent-scoped queries fail directly when their target is unavailable or unsupported.

Mutations use the same guarded collection replacement as the TUI, with recovery coordination and stale-edit protection. Corrupt, oversized, symlinked, and non-regular databases cannot be overwritten. Existing opaque legacy payloads belonging to other parents are preserved. A durability failure after publication reports `published: true` and includes the committed parent, ID, and revision under `result`; inspect these details before retrying creation. As with ordinary notes, programs that ignore Clin's locks remain outside cooperative exclusion.

## Tasks

```sh
clin tasks list --json --limit 100 --offset 0
clin tasks add --body '(A) 2026-11-02 Review +project @work'
clin tasks update 3 --if-match REVISION --body 'Updated task +project'
clin tasks complete 3 --if-match REVISION
clin tasks reopen 3 --if-match REVISION
clin tasks delete 3 --if-match REVISION --yes
```

Tasks address the selected vault's public `todo.txt`. Listing never creates the file: a missing file returns `exists: false`, `revision: null`, and an empty collection. All nonempty physical lines are listed in source order, including completed tasks, unprioritized tasks, and text with unrecognized syntax. Each item returns its one-based physical line number, exact task text, completion state, priority, and recognized dates using the existing todo.txt parser. Blank lines count toward line numbers and remain untouched. The TUI widget's priority/date filter does not limit CLI results.

Update, complete, reopen, and delete require a line number and the revision of the complete file, so identical task text cannot redirect an edit after another line changes. Add optionally accepts `--if-match` for an existing file and creates `todo.txt` explicitly when missing. Add and update require one ordinary content input; a single trailing LF or CRLF is accepted, while empty, multiline, and NUL-containing input is rejected. Add appends a newline-terminated task using the file's first existing newline style, or LF for a new file.

Complete preserves priority, creation date, description, and metadata, adding an `x` marker and today's local completion date. Reopen removes the marker and the parser's recognized completion date; it keeps creation dates and unrecognized text. Repeating either operation in its current state reports `changed: false`. Delete permanently removes the complete selected physical line and requires `--yes`.

Edits preserve unrelated bytes, BOMs, existing line terminators, and permissions. Task files use the ordinary 16 MiB bounded document owner, native writer coordination, source baseline checks, and recovery gating. Symlink aliases, malformed UTF-8, read-only publication, and stale revisions fail without replacing current bytes. A publication followed by a durability failure includes `published: true` and the committed result. Task commands do not require the optional TUI widget to be visible.

## Goals

```sh
clin goals get --json
clin goals set --words 750 --notes 4
clin goals set --words 0
clin goals reset --yes
```

Get returns the effective targets, whether goals are enabled, today's progress, the local state path, and `scope: "application"`. Daily progress is global across vaults; edited-note identities include both the canonical vault and note path. Get never creates state or requires a vault. If the stored progress belongs to another day, today's empty progress is returned in memory. Invalid or unsupported state fails without quarantine or replacement.

Set requires at least one target, updates only the supplied targets through coordinated configuration publication, and preserves unrelated settings and comments. Zero disables that target. Reset requires `--yes` and clears today's global progress while retaining unrelated local state and configured targets. Set and reset require the goals feature to be enabled; get remains available when it is disabled. Targets can also be managed through ordinary configuration commands.

TUI note autosaves/external edits, CLI note create/replace/append/external edits, and task mutations share successful-save accounting. New notes and changed bodies are recorded once after publication. Positive net word additions increase the total; deleting words does not decrease it. Unchanged bodies, title/property/tag-only changes, failed publications, and disabled goals do not record progress. Template, subnote, and visual-source edits do not count as ordinary note body saves. State updates merge deltas under the native state lock, preserving another session's totals and unrelated state. A busy state lock reports an ancillary failure instead of blocking automation indefinitely.

A progress-recording failure after a document save produces status 7 with the document's committed path, revision, and `persisted: true`, plus `goals_recorded`, `goals_error`, and a warning. If the state bytes were published before durability finalization failed, `goals_recorded` is true; otherwise it is false. The document remains saved. Do not repeat an append or creation to repair progress: those operations would create another content change. An unchanged retry does not retroactively record a previously failed accounting update.

## Properties, tags, and pinning

Property mutation applies to Markdown and validates declared property types. Values supplied through `--value` are JSON, including quoted JSON strings.

```sh
clin notes properties get a.md --json
clin notes properties set a.md done --value true
clin notes properties set a.md owner --value '"Ada"'
clin notes properties remove a.md owner
clin notes tags add a.md rust automation
clin notes tags remove a.md automation
clin notes tags set a.md rust cli
clin notes tags set a.md
clin notes pin set a.md true
clin notes pin set a.md false
```

Tags are frontmatter tags. `tags set` with no tags clears them. Setters report `changed: false` when their requested state is already present. The tags and trash commands respect feature configuration. Non-string YAML property keys cannot be represented by the JSON property result; inspect those documents using `notes get --source --raw`.

## Public files and Markdown structure

```sh
clin files list --json --limit 100
clin files get attachments/image.png --json
clin links projects/design.md --json
clin backlinks projects/design.md --json
clin outline projects/design.md --json
```

File inventory includes public files of every type, excludes symlink aliases and private directories, and uses the same metadata policy as Bases. `files get` reads only its target, returning filesystem metadata and Markdown properties when applicable. Invalid or unreadable Markdown metadata produces partial results with visible warnings.

Links and backlinks reuse the vault metadata resolver, including relative paths, wikilinks, Markdown links, embeds, and property links. Outbound results retain unresolved/external targets with `resolved_path: null`. Backlinks contain exact source paths. These queries scan the public vault and report source errors, so incomplete metadata cannot look like an empty successful result.

Outline uses the same Markdown parser and nodes as the TUI, including a synthetic title root. Each item carries its kind, depth, one-based body-relative line, and child indicator. The result includes the saved source revision. Collection commands accept `--limit` and `--offset`; public files and backlinks use path order, outbound links use target/kind order, and outline uses document order.

## Imports

```sh
clin import file /path/to/input.csv imports/table.md --json
clin import file /path/to/source.txt imports/note.md --title '{date} stays literal'
clin import url https://example.org/article imports/article.md --json
clin import file /path/to/extra.txt existing.md --append --if-match REVISION
clin import clipboard imports/clipboard.md
clin import ocr /path/to/image.png imports/scan.md
clin import ocr /path/to/image.png existing.md --append --if-match REVISION
```

Imports require the import feature and an explicit public `.md` or `.txt` destination. Creation never overwrites an existing note. `--title` supplies a literal creation title; otherwise the converter supplies it. Source Markdown is imported as body content, rather than replacing the destination's complete source. Append adds `\n\n` followed by the converted content, retaining frontmatter through the ordinary note handler. An optional `--if-match` can reject an already stale append before conversion. Every append captures and rechecks the original destination revision, even without that flag. Conversion keeps the document lock free, and publication uses the vault opened before conversion even if a selection alias changes.

File imports automatically use the existing native text, CSV/TSV, or JSON conversion path for `.md`, `.markdown`, `.txt`, `.csv`, `.tsv`, `.tab`, and `.json` inputs. Text is bounded at 16 MiB and sanitized using the TUI's import rules, including CRLF normalization and removal of unsafe control characters. Other document formats use MarkItDown, then Pandoc when MarkItDown is unavailable. A missing converter reports unsupported. Local sources must be regular files; converter arguments use resolved absolute paths.

URL imports share the TUI's HTTP(S) policy: five redirects, a five-second connection timeout, a thirty-second HTTP deadline, and a 16 MiB response limit including streamed bodies. Unresolved redirects and non-success responses cannot be imported as notes. Text, Markdown, JSON, and CSV response types can use native conversion. HTML can use optional Trafilatura article extraction from the single downloaded response; failed or empty extraction falls back to general conversion with a returned warning. A missing extractor uses general conversion. Extraction is heuristic and does not guarantee that every page element is retained.

External converters retain a sixty-second deadline, bounded stdout/stderr, private temporary inputs, and subprocess cleanup. Ctrl-C cancels conversion or download and reports interrupted status 130 before publication. Conversion failures retain the existing destination and publish no incomplete note. Recovery is checked before conversion and again when publishing. Other applications that ignore Clin locks remain outside cooperative exclusion.

Clipboard access occurs only for `import clipboard`. The ordinary file/stdin commands do not read it implicitly. Missing desktop support, empty/non-text clipboard contents, and oversized input fail explicitly. Successful CLI imports and TUI import publications use the shared goals accounting when enabled; an accounting failure retains the imported document and reports an ancillary failure.

`import ocr` reads a regular image file, decodes it using the public-image safety limits (8192 pixels per dimension and a 16 MiB decode allocation budget), and runs Tesseract with English recognition. Encoded input and text output are limited to 16 MiB; execution has a sixty-second deadline and shares import cancellation and child cleanup. Private temporary image files are removed after conversion. Missing Tesseract, invalid/oversized images, and empty text fail before publication. Creation uses the extracted text; append retains the TUI's `---` / `**OCR Extract:**` marker and rechecks the captured note revision. The TUI's clipboard OCR uses the same extraction path and appends through guarded editor saves, preserving pending local text on conflicts. Recognition quality depends on the installed Tesseract and English language data.

## Attachments

```sh
clin attachments add /path/to/image.png --json
clin attachments list --json --limit 100 --offset 0
```

Attachment commands use `image.attachments_subdir` in the selected vault and require the images feature to be enabled. Add reuses the TUI's attachment importer: it copies a regular local file, preserves source bytes and permissions, generates a timestamp/UUID filename while keeping the extension, and never overwrites an existing file. It returns the embedding `path` and canonical public `resolved_path`. The original file remains intact. Files are copied as attachments without image decoding or conversion; these commands do not insert a link into a note.

List scans only the configured attachment folder and its descendants using the public-file metadata policy. A missing folder returns an empty result without creating it. Entries use deterministic path order and ordinary pagination; unavailable metadata produces partial results and warnings. Public folder aliases may resolve within the vault, but private or external aliases are rejected, and aliases inside the scanned tree are excluded.

Attachment publication shares native writer coordination with the TUI; headless writes also honor pending recovery. Source validation precedes attachment-folder creation. A durability failure after publication reports `published: true` and the generated public `attachment_path` so callers can inspect the committed copy before retrying.

## Folders

```sh
clin folders list --json
clin folders create projects/new
clin folders copy projects/new archive/copy
clin folders rename archive/copy archive/renamed
clin folders move archive/renamed saved/project
clin folders trash saved/project --yes
```

Folder commands use exact public paths. Creation is idempotent; copy, move, and rename reject existing destinations and descendants of the source. All mutations coordinate with document writers and stop when recovery records remain. Copy and move preserve dependent subnotes. Copy preserves file and directory permissions; moving and trash reject read-only descendants. Folder trees containing symlinks, special files, or legacy encrypted files fail preflight.

Folder copying is not a multi-file transaction. A failure after destination creation retains source data, reports `partial_completion` with `published: true` and the destination path, and leaves the destination for inspection. Directory moves retain existing subnote cleanup protections. Folder trash requires `--yes` and retains subnote records for restoration.

## Multi-target trash

```sh
clin notes trash old/a.md old/b.md --yes --json
clin folders trash archived/one archived/two --yes --json
```

Trash accepts multiple explicit targets. Duplicate paths and overlapping folder trees are rejected. All targets are validated before mutation, under one writer lease. Preflight failure returns the original failure status with `phase: "preflight"`, empty `completed`, one `failed` target, and `unattempted` paths in the error details. Read-only notes and folder descendants fail preflight.

Execution proceeds in path order and stops on the first failure. Multi-target results report `complete`, `completed` items, a `failed` item or null, and `unattempted` paths. A runtime failure returns exit status 7 and preserves the underlying error's publication details. Successful prior operations remain applied; there is no batch rollback. A successful single target retains the ordinary `{path, changed, persisted}` result.

## Templates and external editors

```sh
clin templates list --json --limit 100 --offset 0
clin notes create --template 'Meeting Notes' --folder meetings --title 'Weekly Standup'
clin notes edit meetings/Weekly\ Standup.md
```

Template variables inherit from the destination folder. Explicit title and body arguments remain literal. Unknown variables remain literal with a returned warning. A template display name must resolve uniquely.

Template listing is read-only and ordered by filename. Invalid template files produce partial results with visible warnings and exit status 7. Symlink template directories and files are rejected.

External editing is explicit. The editor command comes from `editor.external_command`, then `VISUAL`, then `EDITOR`, using the TUI's existing whitespace splitting convention. Editing occurs in a private temporary file. The final source is validated and published only against the captured disk baseline. Editor output goes to stderr. A failed editor, invalid source, or concurrent change retains the edited temporary file and reports its path; it never discards that input or overwrites a newer document.

## Exit status

| Status | Meaning |
|---:|---|
| 0 | Success |
| 1 | Operational or internal failure |
| 2 | Invalid syntax or input |
| 3 | Missing target |
| 4 | Revision, identity, or destination conflict |
| 5 | Busy resource or unresolved recovery |
| 6 | Unsupported operation or disabled feature |
| 7 | Partial completion |
| 8 | Permission denied or read-only document |
| 9 | Timeout |
| 10 | Protocol mismatch |
| 130 | Interrupted |

## Migration from the previous CLI

| Previous usage | Current replacement |
|---|---|
| `notes new [TITLE]` | `notes create [PATH] --title TITLE`; always exits |
| `notes quick CONTENT TITLE` | `notes create --title TITLE --body CONTENT` |
| `notes cat TITLE` | `notes get --title TITLE --raw` |
| `notes open TITLE` | `tui --open PATH` |
| `notes search QUERY` | `search QUERY --match fuzzy` for titles and paths, or `search --body QUERY` for body text |
| `storage migrate` | `maintenance migrate --from SOURCE --yes` |
| `config show` | `config path` |
| `config reset` | `config reset --yes` |
| `keybinds show` | `keybinds get --json` and read `data.path` |
| `keybinds reset` | `keybinds reset --yes` |
| Automatic piped stdin | Explicit `--stdin` or `--input FILE` |
| `--no-tui` during creation | Remove the flag; creation always exits |

There are no aliases for the old implicit-TUI or implicit-stdin behavior. Use `clin capabilities --json` to check command availability, including [Canvas](CLI_CANVAS.md), [Draw](CLI_DRAW.md), and [platform-specific trash management](CLI_TRASH.md). Saved-data commands run once and exit; they do not control a running TUI.
