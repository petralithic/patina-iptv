# Application runtime and commands

Part of the [Architecture](../architecture.md).

`iptv-runtime` is the application layer. It builds and tests without
NSH or the player. The shell holds one `Rc<Runtime>` and installs a task host, timers
and an event sink. Runtime events enter the shell at
`runtime_events::apply`; views issue named commands rather than closures
that can reach a `Store`. `iptv-runtime/src/model.rs` exposes command values, without
exposing the connection or worker API. Early playback receives a runtime-owned
`PlaybackChannel` containing the provider channel and its parental block, rather
than a storage row. Native library snapshots, import metadata, store errors and
stored feed configuration remain behind private implementation surfaces.
`DatabaseKey` is the one adapter-owned boundary exception: the platform credential
broker supplies this opaque, redacting key through `Ports`; commands return no
adapter-owned values. Compile-checked contracts cover every public command result,
including inferred values and aliases, and compile-fail examples keep native
snapshot and planning helpers private.

Runtime owns the current schedule, library snapshot, refresh tickets and
attempts, combined-source parts, guide status, favorites, search indexes,
backup progress and settings. Its services own the store lanes, bounded
refresh pool, file writer and shared two-worker Tokio executor. Refresh
scheduling consumes foreground notifications and emits refresh requests;
it does not wake a sleeping device. Platform handles, caches and UI gesture
flags remain in the shell, with an explicit list in
[the app architecture data](../../crates/iptv-app/tests/app/architecture-data/).
The boundary uses exact lists. `iptv-runtime/tests/it/architecture.rs` lists
the crates the runtime may name, the runtime modules that may name the store
adapter, and the runtime's process-lifetime statics (no thread-local).
`iptv-runtime/tests/it/shell_boundary.rs` lists what the shell may name from the
runtime, and keeps store types and the store dependency out of the shell.

The runtime has no ambient owner. Every operation is given the `Runtime` it
acts for, and that owner's fields are private behind methods named for what
they do. Work that leaves the UI thread carries a `Send` handle to its
owner's services (store lanes, file writer, executor, refresh pool, settings,
ports) taken when the work was accepted, with the application epoch of that
moment. A late reply therefore keeps its owner's settings, paths and epoch;
it cannot adopt a newer application's state, and constructing or starting
another `Runtime` changes nothing an open owner can observe. Closures kept
inside an owner's own state (a schedule's page loader and description
lookup) hold it weakly. Android's off-thread `onStop` callback flushes
through a `HostHandle` the application root registered in the shell; it
does not keep the owner alive. Teardown drains accepted writes, rejects
later work and cancels imports and link resolves.

Closing has two phases. An epoch-bound token first closes admission, so
owner-bound queries see the closure at once. Writer jobs already accepted keep
their epoch until the writer's FIFO barrier closes it, so a dropped reply does
not discard accepted persistence. A restart installs a new token and epoch;
old handles stay closed. Hosts drain explicitly (`Runtime::drain_services`).
Dropping a runtime that was not drained attempts the same for its own lanes,
within one ten-second deadline, and then waits up to two seconds for accepted
small-file writes, so that SQLCipher's process cleanup does not run under an
open connection. An explicit attempt spends that budget once, even if it timed
out. A timed-out or noncooperative worker is not guaranteed closed, and the
failure is logged without paths or credentials. The recording host keeps its
own services and continues after the UI owner is gone; an explicit desktop
Quit closes the window only after the recording host has shut down.

The private store service owns two long-lived connections to the encrypted
catalog. The writer serializes mutations, staging and reads that must
follow queued writes. The read-only connection serves guide, search and
organization queries without waiting behind a publish transaction. Both
are lanes of the owner's execution port, natively dedicated threads; no
SQLite operation runs on the UI thread there.
Each owner has its own pair. Each request carries its application epoch.
Recursive requests to the same worker and requests from a retired owner are
rejected.

Imports use the bounded refresh pool so their blocking store waits cannot
hold Tokio's network workers. Channel indexing and organization preparation
run off the UI thread. The final `EpgSchedule` wraps prepared data and local
callbacks on the UI thread, retaining its `Rc` model. The storage prerequisite
measured the expensive preparation at 100k channels; no `Rc` to `Arc` rewrite
is needed for that work to leave the UI thread.

The shell constructs `Runtime::new(Ports)` with its private directory,
credential-key callback, OS backup-exclusion hook and startup instrumentation.
`Ports` is also the runtime's whole I/O boundary: `network` makes the
clients (`network::Client`, an `iptv_import::Fetch`) for imports, browsing,
link resolves, staged probes and artwork; `execution` supplies the store
lanes, long-lived workers (the refresh pool, the file and favorites writers)
and each owner's task executor; `entropy` gives random bytes. The runtime
reads time through `iptv_runtime::time` (the system's clocks natively, the
host's in a browser build). The native adapter module implements `Ports::new`
using `iptv-net`, threads and a two-worker Tokio runtime per owner, and the OS
random source. Browser hosts pass their network, executor and entropy
implementations to `Ports::with_adapters`.
`execution::Cooperative` is the browser's: one thread, lanes run in turns of
the host's event loop, a blocking request runs its lane's queue inline, and a
`Sliced` job (a resumable publish) runs at most one step per turn, the rest of
the turn going to the other lanes' reads. It has no workers,
so the services built on them report themselves unavailable, and staged
probes, whose workers block, are refused. Where the host keeps the store
itself (`Ports::store_host`, the browser), the runtime opens and persists it
through that port, runs catalog and guide publishes as `Sliced` jobs on a
publish copy (`publish.rs`: reads continue on the last commit between
200-row steps, writes wait for the swap), and runs imports and guide
downloads as tasks, one at a time (`Services::submit_import`). Only `native` modules may name
`iptv-net` or start threads and Tokio runtimes
(`iptv-runtime/tests/it/architecture.rs`).
Native workers capture those inputs with their accepting service. JNI entry
points and credential-broker implementations remain in the shell. The host's
local task executor and timers are installed separately through `bind_tasks`.
The shell retains the one handle (`crate::runtime()`) and passes it to every
runtime call. A local task polls with the owner that accepted it, also after
the root was recreated: that scoping, and its restoring on unwinding, live
in the shell (`in_runtime`), not in the runtime. Local controllers use
explicit state accessors; store connections, writer queues and native
service handles remain private.

Run `cargo test --locked -p iptv-runtime` to test application services without
linking a display toolkit or reaching an OS credential broker. Public-API tests
cover suspended task delivery, a second owner constructed, started and closed
beside an open one, per-owner settings and small files, owner lifetime, and
requests keeping their accepting private directory and key broker on another
thread.
Scenario processes stay isolated because NSH and the player have their own
platform globals.
