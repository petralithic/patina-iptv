# Casting and playback transport

Part of the [Architecture](../architecture.md).

The Apple AirPlay adapter lives in `iptv-app/src/host/native/apple_airplay`.
`iptv-runtime::cast` owns its authorization, stream claim and relay lifetime
through a host `NativePort`; the portable core identifies the opaque AirPlay
target without depending on Apple APIs. A runtime-scoped mailbox moves native
commands onto the main thread. Native views use process-unique numeric IDs and a
registry of weak references to find their runtime-owned mailbox. The registry
cannot keep a player or stream alive. The persistent player host belongs to the
chooser layer, so hiding the play bar cannot destroy the remote player. Native
callbacks carry the owning generation; stale callbacks and queued commands are
ignored after cancellation or replacement. Apple's receiver approval stays in
the system UI, rather than being inferred from successful pairing or selection.

Google Cast receivers broadcast the replies to LAUNCH, LOAD and media commands
to every connected sender, so a connection correlates replies by its own
randomly based request IDs rather than by destination. Discovery reports
stable-identity routes while the scan continues; connecting re-resolves the
selected identity and stops shortly after it answers. `Session::stop` retires
only the owned media and keeps the receiver application for a replacement load
on the same receiver. `Session::end`, used when casting ends or a handoff rolls
back, also closes the media receiver application once nothing else is loading
or playing on it, as does closing an unloaded connection that launched it or a
failed load. When a connection launched the application and its media never
started, it closes the application directly: a receiver retrying an unreachable
stream can leave media status unanswered. An attached connection cannot prove
the application is idle in that state and leaves it open.

Handheld Android registers the shared network sender for Chromecast and AirPlay.
The Android host holds a Wi-Fi multicast lock during discovery and grants a
foreground service lease for the selected connection's LAN interface before
Patina submits its gated relay. The service holds its foreground lease through
backgrounding and screen lock and forwards media controls to the owned session.
When the bound network or address disappears, the sender closes the relay and
requires a fresh receiver selection. Android Keystore protects saved AirPlay
pairing records in app-private no-backup storage. The TV host does not register
the sender.

Playback transport uses the same shared play bar for local Media3/mpv and
remote playback. Explicit media Play/Pause keys and Android picture-in-picture
actions enter the same idempotent app-level pause setter; only the toggle key
reverses state. The destination picker carries destination identity separately
from display names, puts this device first, and has no parallel playback remote.
Returning locally joins remote relay retirement before the local viewing claim
is reopened. A newer Stop intent suppresses that reopen. Native picker buttons
may come and go with the play bar while their runtime-owned player stays mounted.
