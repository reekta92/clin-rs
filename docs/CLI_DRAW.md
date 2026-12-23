# Saved drawing commands

`clin draw` reads and edits saved `.draw` documents without opening a terminal.
It requires the `features.draw_view` feature. Paths are public vault-relative
paths, including `.draw`; normal storage, permission and recovery guards apply.
Use global `--json` for the versioned result envelope and typed error codes.

```sh
clin draw create sketch.draw
clin --json draw get sketch.draw
clin draw validate sketch.draw
clin --json draw items list sketch.draw --limit 20 --offset 0
clin --json draw items get sketch.draw ITEM_UUID
clin draw get sketch.draw --raw
clin draw export sketch.draw --output /tmp/sketch.json
```

Typed inspection, validation, export and edits require a saved v2 drawing with
stable UUID v4 item IDs. Legacy documents migrate in memory in the native drawing
view and acquire saved v2 IDs when explicitly saved there. CLI commands never
assign replacement IDs while reading legacy files. `get --raw` returns the exact
UTF-8 saved bytes, including legacy, malformed and unsupported sources, for
inspection or repair. It conflicts with global `--json`.

Unknown document, item, transform and element fields are rejected by the drawing
library, as are future schemas and unsupported legacy images. These sources
remain untouched. An update must supply the complete native `DrawItem` record
with the target ID retained; omitted fields are errors rather than patches.

```sh
clin --json draw items add sketch.draw --body \
  '{"Stroke":{"points":[[10,20],[30,40]],"color":[255,82,82]}}'
clin --json draw items add sketch.draw --input element.json --if-match REVISION
clin --json draw items add sketch.draw --stdin < element.json
clin --json draw items update sketch.draw ITEM_UUID \
  --input item.json --if-match REVISION
clin --json draw items transform sketch.draw ITEM_UUID \
  --input transform.json --if-match REVISION
clin --json draw items delete sketch.draw ITEM_UUID --if-match REVISION --yes
```

Add accepts a native `DrawElement` JSON value (`Stroke`, `Shape`, or `Text`),
appends it, and returns its newly generated `id`. Update retains its existing
position in drawing order. Lists preserve drawing order and include pagination,
the document path, and its whole-document revision. Get returns the complete
`item` record; document get returns it under `document`.

Transform input replaces the complete absolute native transform in world
coordinates:

```json
{
  "pivot_x": 20,
  "pivot_y": 30,
  "translate_x": 10,
  "translate_y": -5,
  "rotation_degrees": 45,
  "scale": 2
}
```

Scale must be positive, and all dimensions, coordinates and transform values
must be finite. Text permits translation but requires rotation `0` and scale `1`.
The native drawing owner validates every edit before publication.

Updates, transforms and deletes require the exact `--if-match` revision returned
by a previous read. Add optionally accepts it. Revisions hash exact saved bytes,
so formatting changes invalidate an old revision. Missing IDs fail with
`not_found`; stale revisions fail with `stale_revision`. Delete also requires
`--yes`. Invalid edits never publish. A semantic no-op preserves the original
bytes and revision and returns `changed: false`.

Mutations use Clin's saved-data writer, including recovery coordination and
atomic publication. Results include `path`, `revision`, `changed`, `persisted`,
and the affected item `id`. A partial completion error after publication retains
committed path, revision and affected item ID; inspect the saved document before
retrying.

Export copies the validated saved native JSON bytes, preserving IDs and
formatting. Its explicit filesystem destination must have an existing parent.
An existing destination requires `--overwrite`. Export is a filesystem copy;
it does not acquire saved-data mutation coordination. Scripts should choose an
external output destination. Export does not render a raster image or capture a
running drawing view.
