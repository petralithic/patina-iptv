# RFC 0001: Sandboxed TypeScript/TSX Extensions and Agent Bridge

- **Status:** Draft
- **Date:** 2026-12-09
- **Related:** [Issue #728 (Sports Hub)](https://github.com/teng-lin/patina-iptv/issues/728), [Architecture](../architecture.md), [Security Model](../../SECURITY.md), [RFC 0002 (Provider Adaptation)](0002-provider-adaptation.md)

---

## 1. Summary & Motivation

IPTV playlists and EPG feeds are extraordinarily inconsistent across providers:

- **EPG gaps & drift:** Missing or mismatched `tvg-id`s, provider-specific prefixes (`US | FHD | DEMO SPORTS 2`), wrong timezone offsets, and hundreds of dynamic event channels (`US | NCAAF 04: Northport vs Lake City 19:30 ET`, `FOOTBALL 14: NO EVENT STREAMING NOW`) that have blank XMLTV guides.
- **Long-tail sports & personal workflows:** A built-in Sports Hub can cover major leagues, but fans of specific teams or niche/collegiate competitions (for example, following **Northport college football** across North Broadcast, Lake Sports, and Metro Sports, and event channels, with automatic kickoff reminders) are chronically underserved by one-size-fits-all players.

Hardcoding rules for every provider format and every fan's team/league preferences does not scale. At the same time, coding agents (`claude`, `codex`, `agy`, local models) excel at writing small, deterministic parsers, matchers, and views when given a real (redacted) sample of the user's library and a strict typed SDK.

This RFC proposes giving Patina a **sandboxed TypeScript/TSX extension runtime**—reusing NSH's existing `nsh-js` QuickJS engine—paired with a **privacy-safe local Agent Bridge** (CLI/MCP). Users can ask their own coding agent to fix their EPG, tune their Sports Hub, or build a personal team/hub extension, verify it locally, and sync it to their TV via `iptv-sync`.

---

## 2. Goals & Non-Goals

### Goals

- **Reuse NSH's existing JS/TSX stack (`nsh-js` / QuickJS):** One language (`.ts` for headless logic, `.tsx` for custom views) across Linux, macOS, Windows, Android TV, iOS/tvOS, and `wasm32` (QuickJS is interpreted, requiring no JIT).
- **One unified seam for EPG, Playlist Cleanup, Reminders, and Custom Hubs:** Eliminate separate ad-hoc plugin mechanisms.
- **Zero-credential exposure:** Extensions and the Agent Bridge never see stream URLs, hostnames, M3U tokens, or Xtream/Stalker credentials—only opaque `ChannelId`s and display metadata.
- **10-foot TV friendly:** Users author/refine extensions with a coding agent on desktop (or phone) and push the resulting extension bundle to their TV via Patina's accountless P2P `iptv-sync`.
- **Safe by default:** Deterministic dry-run verification, strict per-call CPU/memory budgets, explicit permission prompts for any outbound HTTP domain, and instant 1-click disable/rollback.

### Non-Goals

- **Model-free matching and extensions.** Matching runs locally without an API key. The opt-in Sports assistant can use the viewer’s own API key from phone, desktop, or a TV with system speech recognition. The viewer enters the key on phone or desktop and explicitly transfers it to a TV. Extensions and the Agent Bridge have no access to that key.
- **No arbitrary native code or unrestricted DOM/OS access:** Extensions render only through Patina's TV-focus-safe component primitives and run inside QuickJS with capability-scoped host APIs.
- **No central extension marketplace server in Phase 1:** Packs are plain versioned bundles (`.patina-ext` / directory) that users can keep locally, sync P2P, or share as files/git repos.

---

## 3. Architecture

### 3.1 Why TypeScript/TSX over Lua or Custom DSLs

NSH (`../nsh-patina`) already ships:
- `nsh-js` (QuickJS via `rquickjs`, targeting native desktop/Android/Apple and `wasm32`)
- `nsh-engine` (`js-core` feature, currently disabled in Patina's `Cargo.toml` because Patina's core UI is pure Rust)
- `nsh-bundler` (TypeScript/TSX bundling)

Choosing TypeScript/TSX over Lua gives Patina three structural advantages:
1. **Agent accuracy & static checking:** Coding agents produce far higher-quality TypeScript/TSX than Lua, and shipping `@patina/sdk` `.d.ts` declarations lets the agent type-check extensions before Patina ever executes them.
2. **Unified logic + UI:** Headless transforms (`.ts`) and custom hubs (`.tsx`) share one runtime, one package format, and NSH's native view tree.
3. **No new VM family or JIT requirement:** QuickJS runs as an interpreter on iOS/tvOS, Android TV, desktop, and `wasm32` without adding a second embedded scripting language to Patina's dependency graph.

### 3.2 Extension Pipeline

Extensions hook into two well-defined stages of Patina's existing runtime:

```
Raw Playlist + XMLTV (iptv-providers / iptv-epg)
        │
        ▼
┌──────────────────────────────────────────────────────────┐
│ Stage 1: Data Extensions (.ts, headless)                 │
│  • EPG binding rules (Channel -> XMLTV channel + offset) │
│  • Synthetic EPG from event-channel names                │
│  • Category/title normalization & placeholder hiding     │
│  • Reminder scheduling hooks (e.g. followed team games)  │
└──────────────────────────────────────────────────────────┘
        │  writes deterministic overlays / synthetic slots / reminders
        ▼
Patina Store (SQLite: channel_overlays, group_overlays,
              epg_programs, reminders, sync state)
        │
        ▼
┌──────────────────────────────────────────────────────────┐
│ Stage 2: Hub / View Extensions (.tsx, optional)          │
│  • Custom rail entries (Sports, College Football, News)  │
│  • Renders Patina focus-safe primitives (Tabs, Chips,    │
│    Rails, Cards) + emits Play / Replay / Multiview       │
└──────────────────────────────────────────────────────────┘
```

### 3.3 Extension Manifest (`patina-ext.json`)

Each extension is a self-contained bundle (manifest + pre-bundled JS/bytecode + optional source `.ts`/`.tsx` for future agent edits):

```json
{
  "id": "local.northport-cfb",
  "name": "Northport Football",
  "version": "1.0.0",
  "sdk": "1",
  "entry": "index.js",
  "hooks": ["epg.enrich", "reminders.sync", "hub.view"],
  "permissions": {
    "network": ["schedule.example.test"],
    "reminders": true,
    "epgOverlays": true
  }
}
```

### 3.4 `@patina/sdk` Surface (Draft)

All APIs operate strictly on opaque IDs (`ChannelId`, `GroupId`, `EpgSourceId`) and pure data:

```ts
export interface RedactedChannel {
  id: string;           // opaque ChannelId (never a stream URL)
  name: string;
  groups: string[];
  epgId?: string;
  hasCatchup: boolean;
  qualityHint?: "4K" | "FHD" | "HD" | "SD";
  isFavorite: boolean;
}

export interface EpgProgram {
  channelId: string;
  startMs: number;
  stopMs: number;
  title: string;
  subTitle?: string;
  categories: string[];
}

export interface EpgPatch {
  bindings?: Array<{ channelId: string; epgSourceId: string; epgChannelId: string; offsetMinutes?: number }>;
  syntheticPrograms?: Array<{ channelId: string; startMs: number; stopMs: number; title: string; categories: string[] }>;
  hideChannels?: string[]; // e.g. "NO EVENT STREAMING NOW"
}

export interface ReminderRequest {
  key: string;          // idempotent key, e.g. "np-cfb-2026-10-17"
  title: string;
  channelId: string;
  startMs: number;
  leadMinutes: number;  // e.g. 15
}

export type HubAction =
  | { type: "play"; channelId: string }
  | { type: "replay"; channelId: string; startMs: number }
  | { type: "recordLive"; channelId: string }
  | { type: "multiview"; channelIds: string[] }
  | { type: "remind"; reminder: ReminderRequest };
```

For `.tsx` views, `@patina/sdk/ui` exposes a constrained set of Patina-native, 10-foot D-pad-aware components (`HubScreen`, `FilterBar`, `SectionRail`, `EventCard`, `ChannelBadge`, `EmptyState`). Focus tracking stays by stable content key (`key`), preserving Patina's state-ownership invariant.

### 3.5 Local Agent Bridge (CLI + MCP)

Patina provides a local developer/power-user bridge (invoked from desktop CLI or registered as an MCP server for `claude` / `codex` / `agy`):

| Command / MCP Tool | Purpose |
|---|---|
| `patina agent inspect channels [--unmatched] [--group ...]` | Exports redacted channel/group samples (no URLs, no credentials). |
| `patina agent inspect epg [--sources] [--window 48h]` | Exports available XMLTV channel IDs/display names and sample programme titles. |
| `patina agent sdk` | Prints the exact `@patina/sdk` TypeScript declarations and manifest schema. |
| `patina ext check <dir>` | Type-checks, bundles via `nsh-bundler`, and runs in a sandboxed QuickJS dry-run against the user's local SQLite snapshot; prints exact diff (e.g., EPG coverage delta, matched games, reminders queued, runtime ms). |
| `patina ext preview <dir>` | Renders a headless TV/desktop screenshot (reusing `tools/ui-shot.py` / NSH headless render) so the agent can visually verify `.tsx` output. |
| `patina ext install <dir>` | Installs the verified bundle into Patina's SQLite store and marks it for P2P `iptv-sync`. |

### 3.6 Persistence, Backup & P2P Sync

- **SQLite (`extensions` table, migration v30+):** Stores `id`, `manifest_json`, `bundle_bytes`, `source_archive` (optional, for later agent refinement), `enabled`, `granted_permissions`, `updated_at`, and last-run diagnostics.
- **Rollback:** Every `EpgPatch` and `ReminderRequest` is tagged with `extension_id`. Disabling or removing an extension cleanly reverts its overlays, synthetic EPG rows, and reminders without corrupting manual user edits.
- **P2P Sync (`crates/iptv-sync`):** Extensions sync under a new opt-in `SyncScope::extensions` (default off until user enables it on paired devices). A user authors an extension on desktop with their coding agent and receives it on Android TV / Apple TV in one sync.

---

### 3.7 Sports matching assistant

An explicit assistant request sends a redacted guide and fixture sample to
the configured model service. Voice capture on Android TV uses NSH's platform
speech recognition. The TV's speech service may process the audio online.
Patina asks the viewer to approve the redacted transcript before sending it
and the sample to OpenAI. The model proposes deterministic profile rules and
aliases. Patina validates proposals locally and the backtest determines whether
they can be used.
The assistant has no playback authority.

The API key lives separately from the library, backups and regular library sync.
The TV shows a one-time pairing code. The sender confirms the TV named in the
code, and the TV asks the viewer to accept the incoming key. The code contains
a session credential and endpoint reference. The model key travels over the
authenticated, encrypted session after acceptance. Profiles stay within the
viewer's devices and the structural fingerprint stays on the device that
computed it.

## 4. Security & Privacy Model

1. **Credential & URL isolation:** The QuickJS runtime and Agent Bridge never receive stream URLs, provider hostnames, usernames, passwords, or raw M3U/Xtream configs. Redaction happens in Rust *before* serialization.
2. **Capability-based permissions:**
   - Default permission set is **pure offline read-only** (no network, no filesystem, no timers).
   - `permissions.network` is an **exact domain allowlist** (e.g. `["schedule.example.test"]`), HTTPS-only, GET-only, with response size caps and explicit user approval on install/upgrade.
   - `permissions.epgOverlays` and `permissions.reminders` write only through validated, extension-scoped Rust APIs (cannot overwrite manual user overrides or other extensions' rows).
3. **Resource limits:** Each QuickJS isolate runs with a hard memory cap (e.g. 16 MiB) and execution interrupt timeout (e.g. 50 ms for UI render, 500 ms for background EPG enrichment). Repeated crashes or timeouts auto-disable the extension and surface a non-blocking notice.
4. **Synthetic-data discipline for upstream development:** All tests, fixtures, and example extensions in the Patina repo use synthetic playlists and mock servers only.

---

## 5. Concrete Walkthroughs (Synthetic Data)

### Walkthrough A: Fixing a Messy Provider EPG

1. User notices 60% of their sports and local channels show *"No information"* in the Guide.
2. User prompts their coding agent (connected to Patina's MCP/CLI): *"Inspect my unmatched channels and available XMLTV sources, and build a Patina EPG extension to bind them, fix the +1h offset on my UK group, and synthesize EPG for my `NCAAF` and `NFL` event channels."*
3. Agent calls `patina agent inspect channels --unmatched` and `patina agent inspect epg --sources`.
4. Agent writes a 60-line `index.ts` implementing `epg.enrich`:
   - Strips provider prefixes (`US | FHD |`, `UK: RAW`) and maps to XMLTV channel IDs.
   - Emits `offsetMinutes: -60` for the drifted group.
   - Parses `US | NCAAF 04: Northport vs Lake City 19:30 ET` into a 3.5-hour synthetic EPG programme and hides `NO EVENT STREAMING NOW` slots.
5. Agent runs `patina ext check ./my-epg-fix` → reports: `EPG coverage 40% -> 89% (+412 channels), 14 event channels synthesized, 128 placeholders hidden, 18ms`.
6. User runs `patina ext install ./my-epg-fix`; Patina applies it and syncs to their Android TV.

### Walkthrough B: Northport College Football Tracker & Kickoff Reminders

1. User wants to never miss a **Northport** football game, even though games bounce between North Broadcast, Lake Sports, Metro Sports, and college football event channels.
2. User prompts their coding agent: *"Build a Patina extension that tracks Northport college football, matches each game to my best HD/4K channel (North Broadcast, Lake Sports, and college football event channels), schedules a 15-minute kickoff reminder automatically, and adds a 'Northport' section to my rail."*
3. Agent writes `index.ts` / `view.tsx`:
   - Requests `permissions: { network: ["schedule.example.test"], reminders: true }`.
   - Fetches Northport's upcoming schedule (only the public schedule team/league path leaves the device), matches broadcast network (`North Broadcast`, `Lake Sports`) and event-channel names (`Northport` / `Bay Foxes` / `NP`) against the user's `RedactedChannel[]`, and ranks `4K > FHD > HD > SD`.
   - Calls `reminders.sync` with idempotent key `np-cfb-<eventId>` (`leadMinutes: 15`) so Patina's native reminder overlay pops up on TV/desktop with **Watch now** (`OK`).
   - Exports a `hub.view` `.tsx` screen showing the next game countdown, matched feeds (with 1-click Play / Multiview), and past replayable games when catch-up is available.
4. Agent runs `patina ext check` + `patina ext preview` to verify layout and match accuracy, then user installs and syncs to TV.

---

## 6. Phased Rollout

| Phase | Scope | Key Deliverables |
|---|---|---|
| **Phase 0 (Prereq): Native Reminders** | Complete Patina's stubbed reminder engine (`guide_repair.rs:230`). | SQLite `reminders` table, runtime scheduler, tune-at-start overlay, `MenuItem::Remind`, backup/sync. |
| **Phase 1: Headless `.ts` Extensions + Agent Bridge (EPG & Reminders)** | Embed isolated `nsh-js` QuickJS worker in `iptv-runtime`; ship `epg.enrich` and `reminders.sync` hooks + CLI/MCP bridge (`inspect`, `check`, `install`). | Solves EPG repair, event-channel synthesis, and automated team reminders (Northport walkthrough) with **zero new UI runtime risk**. |
| **Phase 2: `.tsx` Custom Hubs + P2P Sync** | Enable `hub.view` using `@patina/sdk/ui` mapped to Patina's native NSH components; add `SyncScope::extensions`. | Lets agents build custom Sports/Team/News hubs synced to TV; built-in Sports Hub (#728) can share the same card/matcher contracts. |
| **Phase 3: Built-In Extension Management UI** | In-app Settings screen on TV/Desktop/Touch to view installed extensions, toggle on/off, inspect permissions/last-run stats, and roll back. | Safe day-to-day management from the couch without touching a terminal. |

---

## 7. Open Questions

1. **Bundle format for TV/iOS:** Should desktop `patina ext install` bundle `.ts`/`.tsx` → plain ES2020 JS (portable across QuickJS versions and easy to inspect/diff) or QuickJS bytecode (faster startup, but coupled to exact QuickJS version)? *(Recommended: plain bundled JS + optional source map.)*
2. **Relationship to Sports Hub (#728):** Should the built-in Sports Hub (#728) remain pure Rust in `iptv-core` / `iptv-presentation` (with extensions able to contribute custom matchers/cards to it), or be implemented as a bundled `.tsx` extension itself? *(Recommended: keep the default Sports Hub in pure Rust for zero-overhead startup and `wasm32` parity, and let extensions plug into its matcher + custom-hub hooks.)*
3. **iOS App Store compliance:** Apple's Guideline 2.5.2 permits interpreted JS running in an embedded engine only if it does not materially change the primary purpose of the app or download executable code from third-party stores. Local user-authored extensions synced privately via P2P (`iptv-sync`) are low-risk, but we should verify whether `.tsx` views on iOS should be gated behind a local/TestFlight toggle or restricted to declarative SDUI cards on the App Store build.
4. **Background refresh cadence:** When should `reminders.sync` / `epg.enrich` run—only on playlist/EPG refresh + app start, or also on a periodic timer while open? *(Recommended: on playlist/EPG refresh, on extension install, and at most once per 6 hours while the app is open.)*

### Local assistant commands

On Linux, the native package command is `patina agent inspect`; the AppImage
accepts the same arguments. On macOS the console executable is
`Patina.app/Contents/MacOS/patina-cli`, and on Windows it is `patina-cli.exe`
in the installation folder. A source build can use `cargo run --bin patina-cli --`.

`agent inspect` reads the existing local catalog and cached schedules. It
returns redacted Sports samples, unresolved fixtures, and a rule-stats field.
Rule stats populate when the profile backtest is wired in.
`profile check <file>` checks a bounded v0 JSON document. Local backtesting
and installation wait for the profile gate.
