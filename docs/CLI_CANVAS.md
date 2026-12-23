# Saved Canvas commands

`clin canvas` inspects and edits public `.canvas` files without opening the TUI,
starting image workers, initializing layouts, or fetching link contents. It
requires `features.canvas_view`. Use global `--json` for the usual result and
error envelopes.

```sh
clin canvas create board.canvas
clin canvas create imported.canvas --input original.canvas
clin --json canvas get board.canvas
clin canvas get board.canvas --raw
clin canvas validate board.canvas
clin canvas export board.canvas --output /tmp/board.canvas
clin --json canvas nodes list board.canvas --limit 20 --offset 0
clin --json canvas nodes get board.canvas NODE_ID
clin --json canvas edges list board.canvas
clin --json canvas edges get board.canvas EDGE_ID
```

Create accepts an optional complete Canvas JSON document through `--body`,
`--input FILE`, or explicit `--stdin`; otherwise it creates an empty canvas.
Creation refuses existing destinations. Get returns `document` and an exact-byte
`revision`. `--raw` writes only the original UTF-8 source, including malformed or
unsupported sources for repair, and conflicts with `--json`. Inspection preserves
saved positions even when every node starts at zero. Lists preserve native array
order and include pagination and the whole-document revision.

```sh
clin --json canvas nodes add board.canvas --body \
  '{"id":"idea","type":"text","x":10,"y":20,"width":200,"height":100,"text":"Plan"}'
clin --json canvas nodes add board.canvas --input node.json --if-match REVISION
clin --json canvas edges add board.canvas --body \
  '{"id":"connection","fromNode":"idea","toNode":"other","fromSide":"right","toSide":"left"}'
clin --json canvas nodes update board.canvas idea --if-match REVISION \
  --body '{"text":"Updated plan","x":30,"title":null}'
clin --json canvas edges update board.canvas connection --if-match REVISION \
  --body '{"label":"depends on","style":"dashed"}'
clin --json canvas edges delete board.canvas connection --if-match REVISION --yes
clin --json canvas nodes delete board.canvas idea --if-match REVISION --yes --cascade
```

Node and edge additions take native JSON objects with explicit stable IDs.
Updates take sparse objects of supported native fields. IDs and node types cannot
change. Invalid or unknown requested fields fail, while existing extension fields
at the document, node, and edge levels survive edits through Pinstar's native
source merger. Text nodes support `text`, `title`, and `shape`; file nodes support
`file`, `title`, and `subpath`; link nodes support `url` and `title`; groups support
`label`. All nodes support geometry and color. Edges support native endpoints,
sides, label, color, and style. Set an optional field to `null` to clear it.

Coordinates must be finite, dimensions positive, IDs nonempty and unique within
their collection, and both edge endpoints must exist. Supported sides are `top`,
`right`, `bottom`, and `left`. Nodes retain order and identities. Deleting a node
with connections requires `--cascade`, which removes all incident edges; every
deletion also requires `--yes`.

File nodes use Canvas-parent-relative paths or absolute paths under the canonical vault root.
References must resolve to public files inside the selected vault; missing public
files are permitted. Relative `..` components may reach another public directory
inside the vault. Private paths, vault escapes, legacy encrypted references, and
symlink traversal are rejected. The same check applies
when opening or saving a native Canvas view. Its image picker imports selected
images into vault attachments before adding references. Existing canvases with
external file references must be repaired or their images imported before typed
inspection or editing. Link nodes remain data and do not trigger HTTP requests.

Updates and deletes require `--if-match`; additions optionally accept it. A stale
revision fails without writing. Semantic no-ops preserve original bytes and return
`changed: false`. Mutations use the shared saved-data writer and recovery guards.
Post-publication durability errors retain the committed result; inspect it before
retrying.

Export copies validated native JSON without changing formatting or IDs. Its
explicit filesystem destination must have an existing parent. Replacement
requires `--overwrite` and preserves destination permissions. Export is a
filesystem copy and does not acquire saved-data mutation coordination; scripts
should choose an external destination. This surface does not add raster output
or capture a running Canvas view.
