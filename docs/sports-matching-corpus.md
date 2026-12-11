# Sports matching corpus

Run the three runtime corpus scores and the XMLTV category check from the repo root.

```sh
cargo test --locked -p iptv-runtime --lib matching_corpus_tests:: -- --nocapture
```

Each row passes a generated guide listing through the XMLTV parser and generated fixtures through the scoreboard parser. The test then runs the Sports projection and checks the published watch options against the labeled fixture, channel, source incarnation and airing start.

| Corpus | Cases and gate |
| --- | --- |
| [Frozen baseline](../crates/iptv-runtime/src/sports/fixture_links/matching-corpus.tsv) | Original recovery and zero-wrong-confirmation gate. |
| [Cross-league collisions](../crates/iptv-runtime/src/sports/fixture_links/matching-collisions.tsv) | Generated abstentions. A Confirmed option on any row fails the test. |
| [Title grammar](../crates/iptv-runtime/src/sports/fixture_links/matching-grammar.tsv) | Independently labeled match and abstain cases. Any unrecorded failure or change to a recorded failure fails the test. |
| [Core watch corpus](../crates/iptv-core/src/sports/watch-corpus.tsv) | Separate portable watch-status cases, run with `cargo test --locked -p iptv-core`. |

## Regenerate the collisions

```sh
python3 tools/make-sports-collision-corpus.py
python3 tools/make-sports-collision-corpus.py --check
```

The generator uses the team tables referenced by [the Patina league catalog](../crates/iptv-core/src/sports/leagues.rs). It selects cross-league pairs with equal or similar full names, shared places, shared mascots, or matching aliases or initials. Similar full names have a folded character similarity ratio of at least 0.82 using Python's `SequenceMatcher`. Each pair gets fictional display names and two directions. The listing substitutes the other league's team for one side of the sole fresh fixture. The shared name or code remains visible in the title. Exact full-name collisions carry an explicit league hint to distinguish otherwise identical titles.

The generated cases exercise full-name collisions. The grammar file also covers the effect of supplementing full names with provider-supplied location and mascot aliases. Both use fictional teams, channels, and guide and schedule records.

## Add a title grammar case

Use `confirmed` for an exact live watch option and `abstain` when the evidence should yield no Confirmed options. The `away` and `home` columns accept `full name|short name|location|mascot|abbreviation`. For a named non-team competition, put the schedule label in `away` and leave `home` empty. For an individual tennis draw, use both columns for the scheduled players. Listings start at 2030-03-17 17:47 UTC plus the row's offset in minutes.

Use `ordinary` for one fresh fixture. The scenarios in the test can add overlapping candidates, such as `other-gender`, `other-league:<key>`, `reverse-fixture`, `doubleheader` or `other-session:<label>`. Keep the target based on the title and schedule. Enter `-` in `known_failure` unless the case demonstrates an engine gap:

| Known failure | Current result |
| --- | --- |
| `missed` | The required fixture was never confirmed. |
| `wrong` | The matcher confirmed an option the case forbids. |
| `missed+wrong` | The matcher missed the required fixture and confirmed a different option. |

When the engine fixes a gap, replace the failure marker with `-`. Use the case ID and the reported fixture league to trace unexpected confirmations.

## Provenance

The negative-pair generation approach and title grammar inventory were adapted from Teamarr's matching suite at revision `b31a2c9`, licensed under AGPL-3.0. [Teamarr](https://github.com/Pharaoh-Labs/teamarr)

The grammar cases cover supported adaptations of its live-status, league-hint, title cleanup, dates, separators, team identity, college gender, All-Star, Formula 1, and tennis tests. MMA, cricket, rugby and other racing series have no corresponding Patina schedule catalog entries. Formula 2 and field hockey appear as exclusion cases where their titles might be confused with cataloged sports. Teamarr-specific settings, cache behavior, learned date formats and custom extraction APIs are outside the guide-title corpus.
