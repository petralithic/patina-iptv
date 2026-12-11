# Architecture records

Run the architecture tests after a shell change. Bless mode updates mechanical
inventories, including added rows, and lowers existing ratchets. It can remove
obsolete exceptions. Review the diff, then run the checks without bless mode
so the harness reads the updated files.

```sh
IPTV_ARCHITECTURE_BLESS=1 cargo test --locked -p iptv-app --features test-support --test app -- architecture::
cargo test --locked -p iptv-app --features test-support --test app -- architecture:: catalog_lint::
```

The refreshable inventories are `root-functions.tsv`, `runtime-ports.tsv`,
`screen-references.tsv`, `store-root-operation-edges.tsv`, `test-tiers.tsv` and
`wiring.tsv`. A count increase in a ratchet or a new exception requires review.

Per-tree and per-root-file counts are reported, not checked in: owner
parameters, `root::` call sites, ambient `runtime()`, `schedule()` and
`settings::` calls, view runtime and settings references, and each root
file's public functions and forwarders. The coupling scanner writes them to
`architecture-counts.tsv` for a PR's head and merge base, and the report shows
the totals and each tree or file that changed. The architecture tests only
keep the trees where a count must stay at zero (`ABSENT` in
`architecture/limits.rs`), and no shipped function may take the whole `Ui` or
write a signal through a UI handle.
Keep hand-edited TSV files sorted with one record per line. Give a new shell
static its reason. A new store under `src/stores/<name>.rs` is checked alongside
its matching `screens/<name>_view.rs` or `library_ui/<name>_view.rs` and
`shell/ports/<name>.rs` when present. The equivalent `mod.rs` paths also work.
For a different ownership layout, the reviewed `converted-stores.tsv` maps
each store name to store, page and live-port files. Separate multiple paths
with commas and use `-` for an empty set.

CI scans crossings and other coupling metrics for the PR head and merge base.
The resulting files are published in the `coupling-report` artifact. Run the
same report locally from the repository root after committing:

```sh
report_directory=$(mktemp -d)
python3 tools/ci/coupling-report.py --head HEAD --base origin/master --scan-output "$report_directory"
```

The report uses `converted-store-needs.tsv` and `root-caller-ledger.tsv` as
historical ownership evidence. Add feature hooks in code. The report includes
source line counts, the architecture counts, crossings with their owner evidence and
return slots, runtime state access, and answers when a window has no store.
For playback-to-chooser dependencies it shows counts from `playback/` and from
its feature modules in `root/`, plus their union. The artifact names the caller
files for each operation. Scanner fixtures run in the app test harness.
