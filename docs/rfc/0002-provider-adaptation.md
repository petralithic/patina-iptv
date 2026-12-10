# RFC 0002: Provider Adaptation for Sports Matching and Guide Interpretation

- **Status:** Draft
- **Date:** 2026-12-10
- **Related:** RFC 0001 (Extensions and Agent Bridge), [Issue #728 (Sports Hub)](https://github.com/teng-lin/patina-iptv/issues/728), [Issue #774 (LLM-assisted matching)](https://github.com/teng-lin/patina-iptv/issues/774)

---

## 1. Problem

Every provider encodes the same facts differently. A spike against one real
lineup (several thousand channels, a multi-day XMLTV guide and ESPN schedules)
found these conventions, none of which appear in the XMLTV metadata:

| Convention (synthetic examples) | What it means | Shipped matcher |
|---|---|---|
| `Northport @ Lake City  ᴸᶦᵛᵉ`, `… ᴺᵉʷ` | Live/new flags are superscript text in the title; an unmarked airing of the same game later is a replay. No `<category>`, `<live/>` or `<previously-shown/>` anywhere. | Flags folded away; every airing `Unknown`, never live |
| `League : Away at Home ᴸᶦᵛᵉ` | League name, ` : `, then the matchup | League prefix not recognized with ` : ` |
| Team channels `DEMO : NBA NORTHPORT` with filler `No Game Today` / `Next Game: A @ B on 2026-12-12 at 07:00PM EST` | One channel per team; the game itself is `A @ B ᴸᶦᵛᵉ`; filler names the *next* game days ahead | `@` is not a separator; filler would look like a game |
| Numbered event slots `ARENA+ EVENT 018` with daily titles `Red Harbor vs. Pine Hill`, filler `Next event starts at 09:30 AM ET`, `Today's event has ended` | Pop-up channels; titles carry the game, no league | No league → not a sports listing |
| `CUP : CONTINENTAL GAME 03` with `ᴸᶦᵛᵉ North London vs Royal Capital` | Competition slots | Flag prefix breaks parsing |

**Shipped matcher on this provider: 0 confirmed airings and 0 automatic
fixture links in four days.**

Variation is not only *between* providers. This one lineup resells guides
from several upstream sources, each with its own grammar. The same game
appeared as:

- `North London v Royal Capital`;
- `North London - Royal Capital`;
- `Continental Cup 26/27: NLD v RCA` (with the teams spelled out
  only in the description);
- `Rois de Lac Sud c. Requins de Baie Claire`;
- `Portoverde Calcio - Lagunavia FC`;
- `ᴸᶦᵛᵉ Søby vs Rivaforte` (competition slot).

Rules must therefore be scoped per channel group or upstream guide, not just
per provider.

A provider-agnostic, fixture-driven matcher recovers almost all of this
provider's games without any provider rules (§6). Provider adaptation is
still needed, but for a narrower set of cases:

- guide-only mode;
- leagues the fixture source does not cover;
- cross-language team names;
- filler and flags in the ordinary guide;
- the next provider's surprises. Every product we surveyed that does
well here does so with per-source rules plus a refusal to guess (Teamarr,
Stream-Mapparr, EPG Janitor); none achieves it with one universal parser,
and none uses an LLM at match time.

The question is not how to build a perfect matcher, but how Patina adapts to
each provider safely, knows how well it is doing per provider, and lets each
device contribute what it can.

## 2. Principles

1. **One deterministic engine everywhere; provider knowledge is data.** The
   same Rust matcher runs on TV, phone, desktop and web. Provider variance
   lives in a *profile*: declarative, versioned, size-capped data. No model
   calls or scripts run per listing at match time.
2. **The schedule is the supervisor.** A fixture source gives the true set of
   games, so any rule — built in, induced, LLM-written, agent-written,
   imported or from a user correction — can be backtested on the user's own
   guide without labels. Trust comes from measured evidence on *this*
   provider, not from where the rule came from.
3. **Invert the search.** Start from known fixtures and ask which nearby
   listings name both teams (retrieval), instead of parsing every title and
   then looking for a fixture (grammar). On the spike provider this alone
   took confirmed games from 0 to 201 of 204 with no provider rules (§6).
   Grammar is needed only for guide-only mode, uncovered leagues and filler
   detection.
4. **Produce knowledge where it is cheap; consume it everywhere.** Desktop can
   run a coding agent, phones can call a model or take touch corrections, TVs
   mostly consume. Profiles sync between a user's devices.
5. **Degrade honestly.** Unvalidated evidence never becomes one-press Watch.
   Every game still shows, with the best available next step.

## 3. Architecture

```
Raw lineup + XMLTV (per source)          Fixture source(s) (ESPN-shaped, optional)
            │                                         │
            ▼                                         │
 ┌──────────────────────────┐                         │
 │ Interpretation            │  Provider profile      │
 │  generic rules            │◄─ (data, per source)   │
 │  + profile rules          │                        │
 │ → airing claims:          │                        │
 │   channel class, flags,   │                        │
 │   participants (raw),     │                        │
 │   kickoff, filler, rule id│                        │
 └────────────┬─────────────┘                         │
              ▼                                       ▼
 ┌──────────────────────────────────────────────────────────┐
 │ Resolution (provider-agnostic)                            │
 │  team identity (directory + schedule-learned surfaces)    │
 │  fixture retrieval by time + both teams, uniqueness       │
 │  → watch options with evidence and rule ids               │
 └────────────┬─────────────────────────────────────────────┘
              ▼
 ┌──────────────────────────┐      ┌──────────────────────────────┐
 │ Backtest (every refresh) │─────►│ Trust: Confirmed / Possible / │
 │ per rule: explained,     │      │ Unknown, per-source health    │
 │ contradicted, ambiguous  │      └──────────────────────────────┘
 └────────────┬─────────────┘
              ▼
   Producers of profile changes (device-dependent, §5)
```

### 3.1 Provider profile

Stored per playlist source, with rules optionally scoped to a channel group
or upstream guide id, because one source can carry several guide grammars.
The following TOML sketch illustrates the rule categories. Appendix A defines the v0 JSON format.

```toml

[markers]                        # literal tokens → programme flags
live = ["ᴸᶦᵛᵉ"]
new  = ["ᴺᵉʷ"]
unmarked_means_replay = ["class:network"]

[[filler]]                       # titles that are not games
pattern = "^(no game today|no event today|signing off|today['’]?s event has ended)$"
[[filler]]
pattern = '^next event starts at (?<time>.+)$'

[[channel_class]]                # how to read channel names
kind = "team"
name = '^DEMO : (?<league>NBA|NHL|NFL|MLB) (?<team>.+)$'
[[channel_class]]
kind = "event_slot"
name = '^ARENA\+ EVENT \d+$'
network = "ARENA+"

[[title]]                        # matchup grammars, tried in order
pattern = '^(?<league>[^:]+?) : (?<away>.+?) at (?<home>.+?)$'
[[title]]
when = "class:team"
pattern = '^(?<away>.+?) @ (?<home>.+?)$'

[[next_game]]                    # filler that announces a future game
desc = '^Next Game: (?<away>.+) @ (?<home>.+) on (?<date>\d{4}-\d\d-\d\d) at (?<time>.+) (?<tz>EST|EDT)$'

[time]
offset_minutes = 0

[aliases]                        # provider spellings → canonical team keys
"nba:northport" = ["Northport BC"]
```

Rules use the Rust `regex` crate (linear time, no backtracking), with caps on
rule count, pattern length and captured text. Every rule has an id, an origin
(`builtin`, `induced`, `assistant`, `agent`, `import`, `user`). Backtest numbers
stay in the separate locally computed report. Profiles can hide filler, show
live/new badges and give event slots readable titles in the ordinary guide.

**Relationship to RFC 0001.** A profile is a declarative extension kind: no
QuickJS, fully diffable, safe to sync to a TV, and the kind of artifact even a
small or mobile model can write reliably. Code extensions stay as the escape
hatch for what profiles cannot express. Both share the agent bridge, the
`check` dry-run (which becomes this backtest) and `iptv-sync`.

### 3.2 Backtest and trust

On each guide or fixture refresh, for each rule:

- **Explained:** claims whose two teams form a fixture in the window, starting
  within tolerance of kickoff.
- **Contradicted:** claims whose pair forms no fixture in a covered league,
  live-flagged claims far from any kickoff, or a team channel airing a game
  without its team.
- **Ambiguous:** claims that fit multiple fixtures and require abstention.
- **Coverage:** the share of fresh fixtures in schedule-covered leagues
  within the window that an explained claim covers. Broadcaster hints
  are optional and do not determine eligibility.

A rule earns *Confirmed* authority only with enough support and a
contradiction rate under a threshold, measured on this source. A rule that
stops explaining anything (the provider changed format) is demoted
automatically and the source's health drops. Without a fixture source
(guide-only mode or no consent), only internal consistency is available, so
claims stay *Possible*.

This uses the existing evidence model: rule-validated airings feed
`StationTrust`, `TimingTrust` and `AiringKind`, and classification stays in
`iptv_core::sports::classify`.

### 3.3 Automatic induction (all devices)

Cheap and deterministic, run in the background with a time budget:

1. **Marker discovery.** Stylized or bracketed tokens (`ᴸᶦᵛᵉ`, `[LIVE]`,
   `(R)`) whose presence correlates with airings that start at kickoff, and
   whose absence correlates with later re-airings of the same matchup.
2. **Template mining.** Log-template clustering (Drain-style) per channel
   group. Templates whose variable slots resolve to a fixture's two teams at
   kickoff become `title` rules, with slot roles. High-volume templates that
   never align become `filler`.
3. **Channel classes.** Groups where each channel name contains exactly one
   team, and that team appears in its aligned airings → `team`. Numbered
   families whose titles change daily → `event_slot`.

Induced rules start as proposals and need the same backtest gate as any
other rule.

## 4. User experience

- **Per-source health** in Sports settings. "Matched 41 of 48 scheduled games
  on this source today. 7 unresolved." It links to the unresolved list.
- **Unresolved games still appear.** They show broadcaster hints, a
  lineup search for both teams, and a manual pick.
- **Corrections generalize.** Picking "this channel shows this game" stores a
  pin; when several pins share a shape, Patina proposes a rule ("Apply to all
  `A @ B` titles on NBA team channels? Explains 37 games, contradicts 0").
- **"Improve matching"** routes to the best producer on this device (§5).

## 5. Producers by device

| Producer | TV | Phone / tablet | Desktop | Web |
|---|---|---|---|---|
| Generic engine + shipped team directory | ✓ | ✓ | ✓ | ✓ |
| Automatic induction (§3.3) | ✓ (idle, budgeted) | ✓ | ✓ | ✓ (sliced) |
| Corrections → pins → proposed rules | ✓ (remote: confirm/dismiss only) | ✓ (touch, best UX) | ✓ | ✓ |
| Model assistant (user's own API key), with voice on TV | ✓ (opt-in, voice) | ✓ (opt-in) | ✓ (opt-in) | ✗ |
| Coding agent via agent bridge (CLI/MCP) | ✗ | ✗ | ✓ | ✗ |
| Profiles from the user's other devices | ✓ (via sync) | ✓ | ✓ | ✓ |

- **TV** runs the engine, induction and the backtest, and takes one-press
  confirmations. Profiles also arrive from the user's phone or desktop over
  `iptv-sync`.

  With the user's own API key, the TV can also run the assistant by **voice**,
  using the platform's speech input. Examples: "Find the North London game", "The
  Northport game is on this channel", "Hide these placeholder channels". The
  model turns speech into a rule or alias proposal. The diff passes the same
  backtest before it applies, and the TV shows the result as one confirm
  card. Patina records individual pins through explicit local corrections.

  Typing a key with a remote is impractical, so the key is entered on a phone
  or desktop. It reaches the TV only by explicit transfer (QR pairing or an
  opted-in `iptv-sync` scope) and is kept in the platform's secure storage.

  Matching itself never needs the model: without a key the TV still works
  fully.
- **Phone** is the main correction surface. With an opt-in assistant it sends
  a redacted sample (titles, channel names and the current backtest report;
  never URLs, hosts or credentials) and gets a profile *diff* back, which is
  backtested locally before it can be accepted.
- **Desktop** adds the agent bridge from RFC 0001:
  - `patina agent inspect` exports redacted samples, unresolved fixtures and
    rule stats.
  - `patina profile check <file>` runs the backtest and prints the delta
    (explained, contradicted, coverage).
  - `patina profile install` installs the profile and syncs it.

  The coding agent iterates until the gate passes. This is the most capable
  producer and needs no Patina-hosted service.

**Model role (#774).** A model writes or repairs *rules and aliases*. It does
not decide individual matches at runtime. The spike shows where that helps:

- cross-language and nickname aliases (`Étoile du Nord`, `Portoverde`,
  `N'port`);
- grammars for leagues the fixture source lacks;
- repairing a profile after a provider changes format.

It is not needed for the common case. Its output is never trusted
directly: it passes the same backtest as induced rules. This keeps results
deterministic and replayable, works offline after authoring, and keeps TVs
free of model dependencies.

## 6. Spike evidence

Results for one real provider, Dec 9–12 (UTC),
scored against a labeled set of live airings:

Truth set: for each ESPN fixture with a kickoff in the window (295 games
across 18 leagues), listings starting 75 minutes before to 20 minutes after
kickoff that name both teams in the title, or in the description for
matchup-shaped titles. Filler, analysis shows, multi-game streams and
listings for the other gender's league are excluded. This gives 869
(game, channel) pairs across 204 games, after an audit fixed three labeling
bugs. "Patina leagues" are the leagues Patina ships today, which account for
42 of those games.

| Matcher | Confirmed (wrong) | Possible (wrong) | Games with a confirmed channel | Games with any channel |
|---|---|---|---|---|
| T0 shipped | 0 | 18 (9) | 0 / 204 (Patina leagues 0 / 42) | 5 / 204 |
| T1 generic fixture-driven | 775 (6) | 75 (2) | 201 / 204 (42 / 42) | 204 / 204 |
| T1b + gender check, multi-game streams → Possible, analysis shows, description fallback with uniqueness, bracketed qualifiers | 786 (2†) | 78 (3) | 201 / 204 | 204 / 204 |
| T1c + club tokens (FC, SK, AIF…) | 802 (18†) | 88 (13) | 201 / 204, plus 5 UEFA games outside the truth set | 204 / 204 |

† Audited rows were real airings that the truth set missed (`Pine Hill vs.
Red Harbor`, where the schedule says `PINE HILL (MA)`; `Eastbank v Portoverde`,
where it says `FC Portoverde`). The truth set undercounts.

T1 needs no provider rules. Its inputs are:

- schedule-learned team surfaces: name, short name, location and mascot,
  with St↔State;
- a generic filler and replay lexicon;
- a ±90/+30 minute retrieval window;
- abstention when one listing fits two fixtures;
- *Confirmed* only when the listing starts within 15 minutes of kickoff.

**Caveats.**

- This is one provider over four days.
- The truth set is built from the same name surfaces, so recall is relative
  to games findable by name.
- Seven UEFA games remain unmatched: either not carried, or named across
  languages (`North Star` as `Étoile du Nord`).
- Leagues outside the fixture source (OHL, Women's Super League, Ekstraklasa,
  cricket, rugby) and guide-only mode were not scored.

Those gaps are exactly where profiles, alias packs and assistants (§3, §5)
earn their place.

**Reproduction.** A test in a spike branch replays real data outside the
repository through the shipped `local::project`, ESPN auto-links and
broadcaster suggestions. Python prototypes implement T1–T1c. Real data
never enters the repository.

## 7. Phasing

1. **Generic engine fixes and the backtest harness together** (largest
   measured gain; every device benefits with no setup). The harness is
   needed to prove the fixes, and it becomes the rule gate in phase 2:
   - fixture-driven retrieval;
   - stylized-flag decoding;
   - separators `@`, `vs.`, ` : `;
   - a generic filler lexicon;
   - schedule-learned team surfaces (name, short name, location, mascot,
     St↔State, club tokens, bracketed qualifiers);
   - a men's/women's league check;
   - multi-game streams kept *Possible*;
   - abstention on ties.

   Extend the league catalog where the fixture source has it: college
   basketball dominates event slots.

   Add a synthetic corpus modeled on each convention in §1.
2. **Profile schema, interpreter and backtest metrics,** with a per-source
   health readout. Profiles are hand-authored or imported. Desktop gets
   `profile check`.
3. **Automatic induction,** gated by the backtest.
4. **Corrections → pins → proposed rules,** plus `iptv-sync` scope
   `profiles`.
5. **Assistant authoring** on phone and desktop (#774), evaluated against
   phases 1–3 on the same corpus.

Profiles are never shared between users (decided 2026-12-10). They stay on
the user's own devices.

## 8. Open questions

1. Should the per-source rules also bind XMLTV channels (the EPG mapping
   problem), or stay limited to programme interpretation at first?
2. How much induction is acceptable on low-end TVs (CPU budget per refresh)?
3. RFC 0001 lists "no embedded LLM or API keys in Patina" as a non-goal.
   Allowing a user-supplied key, including on TV with voice, reverses that.
   RFC 0001 should be amended to match.

## Appendix A. Shared v0 contracts

The portable types live in `iptv_core::sports::profile`. Interpretation emits
an `AiringClaim` with the channel class, independent live/new/replay/filler
flags, optional raw participants in away/home order, optional claimed kickoff
in UTC Unix seconds, raw league and channel-team hints and contributing rule IDs. A future-game
announcement always marks the claim as filler. The matcher resolves the raw
names against the schedule before the existing evidence classifier can
authorize Watch.

A v0 profile is JSON. The runtime binds it to one local source incarnation
before use. Any structural fingerprint used for binding is stored separately
on the device. The profile schema has no fingerprint field. A received profile
requires a local source selection after explicit transfer between the same
user's devices. Scope selectors constrain a rule within the bound source.
An omitted selector is unrestricted and multiple selectors must all match.
Channel classification rules may use group or guide selectors and must
assign a known class. Subsequent rules can also select the resulting class.

```json
{
  "schema": 0,
  "rules": [
    {
      "id": "live-marker",
      "origin": "user",
      "action": { "kind": "marker", "token": "ᴸᶦᵛᵉ", "flag": "live" }
    },
    {
      "id": "slot-title",
      "origin": "user",
      "scope": { "channel_group": "Demo event slots" },
      "action": { "kind": "title", "pattern": "^(?<away>.+?) @ (?<home>.+?)$" }
    }
  ]
}
```

Evaluate channel classification first, then title markers, filler and
future-game rules, then title grammars. The first matching rule wins within
each exclusive category. Multiple marker rules may contribute.
`unmarked_replay` runs after markers and respects existing guide flags.
Time corrections apply after kickoff extraction, with the first matching
offset applied once. An unknown timezone leaves a future kickoff unset.
Aliases go to participant resolution. An explicit local user correction
creates a separate `LocalPin` record with the fixture and exact local channel
identity. Keep these records in device-local storage. Model input, exports
and sync carry only profile rules. A JSON origin label cannot establish
provenance.
Active pins still require source, access and freshness checks. A correction
made on one device reaches another only after it generalizes into a validated
rule eligible for profile sync.

Reject unknown versions, fields and operations. A profile containing an
operation with kind `pin` is rejected as an unknown operation. Cap the encoded
document at 64 KiB, with at most 128 rules and unique nonempty IDs. Patterns are capped
at 512 bytes and use only Rust `regex`, with 128 KiB limits on compiled size
and per-pattern cache. Each searched field is capped at 4 KiB. Rule IDs,
literals, selectors, identities and emitted captures are capped at 256 bytes
each. These limits count UTF-8 bytes. Oversized guide fields and captures
yield no interpretation from that rule. Reject offsets outside ±840 minutes.
Use local validation before installing or evaluating a profile. If installation
or sync rejects a profile, keep the last valid profile active and report the
rejection.

A `BacktestReport` contains one row per rule. Count each comparable claim
at most once per contributing rule as explained, contradicted or ambiguous.
Claims with insufficient schedule coverage do not count as contradictions.
Coverage counts distinct explained fixtures out of all fresh fixtures in
covered leagues within the evaluation window. Zero eligible fixtures means
coverage is unknown. Reports are computed locally from current observations.
An imported or assistant-generated profile carries no trusted metrics.
