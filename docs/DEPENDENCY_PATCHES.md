# Dependency compatibility

## Dependency footprint

Clin uses bincode's Serde API without its derive macros, shares `directories` 6
with Graf, and reuses TLS's `ring` dependency for streaming SHA-256 file digests.
Stored digests and recovery record formats remain unchanged.

Image features explicitly retain the existing decoders and PNG output while
omitting the unused AVIF encoder. Image 0.25's `avif` feature enables encoding;
AVIF decoding requires the separate `avif-native` feature, which Clin did not
enable. Pinstar 1.1.4 separates `image-defaults` from image-node support, so Clin
disables its defaults and selects codecs itself. Older Pinstar releases force
all image defaults.

The lockfile also selects `rustls 0.23.46`, resolving
`RUSTSEC-2026-0346` through `RUSTSEC-2026-0349` without advisory ignores or an MSRV
change. This is a registry patch update, independent of the Mermaid fork below.
`rustls-webpki 0.103.16` also resolves `RUSTSEC-2026-0382` (acceptance of
distrusted intermediate certificates), preserving the same compiler minimum.

## Mermaid YAML backend

Clin uses registry Graf, Pinstar 1.1.5 pinned to Git revision
`a678c3e7e0def60125588d4430c615cf3baad6c5`, and Draw 0.1.4 pinned to
`d1462b179163334e2ce14c5575d32aa46d578cb7`. The Pinstar pin supplies lossless
Canvas extension-field saves/history, host popup fixes, independent image codec
selection, and native Mermaid diagram support. The Draw pin validates finite
document dimensions and element geometry before serialization. Both libraries
own transactional semantic edits, stable identities, native history, and failed-save
draft retention. Draw rejects unknown fields and unsupported legacy images rather
than dropping data. These APIs are published on each repository's
`feat/cli-automation` branch; their registry releases remain a packaging prerequisite.
`Cargo.lock`
records immutable Git revisions and registry checksums.

Cargo packaging replaces a Git dependency with its declared registry version.
Verify the extracted package before publishing; a successful Git-checkout build
alone does not prove that the registry package has the same adapter API.
Draw's Git revision includes validation beyond registry 0.1.4; a corresponding
registry release is required before crates.io packaging can retain that guarantee.

Pinstar uses `merman-core-clin 0.6.0` from
[the maintained fork branch](https://github.com/reekta92/merman/tree/fix/maintained-yaml-msrv-1.90),
pinned to `d3d4afb75232708616b7e6127b28ff9cb42b4c76` for its quoted-subgraph
parser correction.
The upstream 0.6 parser API, library import, MIT/Apache-2.0 attribution and Rust
1.90 support remain. The backend reaches registry consumers without a root
`[patch]`. No Mermaid feature was disabled to make dependency checks pass.

The fork starts at the published 0.6.0 source revision
`91722fd1881ae37fd276788fe78a5cc7274d4cde`. It replaces archived `serde_yaml`
with YAML Organization's `yaml_serde 0.10.7` and includes the quoted-subgraph
parser correction selected by Pinstar. clin's
historical `serde_yaml_ng` import name aliases that same maintained package;
there is no compatibility wrapper or second semantic value model.

`yaml_serde` uses maintained `libyaml-rs 0.3.0`. This backend still contains
translated libyaml unsafe code; removing the unmaintained dependency advisory
is not a claim that all parser memory-safety risks disappear. No YAML advisory ignore is required. `deny.toml` rejects unknown registries and
Git sources except the explicitly allowed Pinstar, Draw, and maintained Merman repositories. It separately
retains unmaintained-package ignores for bincode (`RUSTSEC-2025-0141`) and paste
(`RUSTSEC-2024-0436`); those are not resolved by the YAML backend.

### Compatibility checks

The maintained parser package owns its semantic snapshots and YAML contracts.
When updating it, run those tests on the declared minimum Rust version, including
tags, arbitrary mapping keys, aliases, numeric precision, quoted text, dates,
multiline strings, CRLF, malformed/recursive aliases, and multi-document streaming.

Clin uses a bounded YAML visitor and lossless `yaml-edit` CST edits. Tests exercise duplicate-key rejection, expanded-node/depth bounds,
malformed frontmatter, opaque tagged values, aliases, LF/CRLF, comments, body
preservation, Base authoring, legacy opaque-data preservation, and native Mermaid
previews. New recovery records use version 2; legacy encrypted formats remain untouched.

Run `scripts/check.sh` for local Clin gates and `cargo package --locked` for
package compilation. Shared CI also checks policy against the extracted archive.
`cargo tree -i yaml_serde` should show the shared maintained backend; `unsafe-libyaml`,
`serde_yaml`, and `serde_yaml_ng` packages must be absent from `Cargo.lock`.

### Updating or retiring the compatibility package

Keep the published compatibility package and its tests until an upstream release
supports the maintained backend without exceeding Rust 1.90. Do not substitute
a moving branch, remove parser limits, suppress advisories, or silently drop
Mermaid support. Update Pinstar first, then Clin's manifest, lockfile, policy and this note
together, then rerun the full gates and throwaway-vault smoke workflows.
