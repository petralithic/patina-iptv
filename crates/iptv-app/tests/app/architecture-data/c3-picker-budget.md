# C3 playback picker budget

C3 includes `playback/picker.rs` alongside input, seek, browse, pacing and media. Its combined ceilings remain four Owner parameters, thirty root call sites and zero ambient service calls. B1's round-one limits in `playback/` rose from 223 to 224 Owner parameters and from 617 to 622 root call sites. The eleven B1 sites are listed below, anchored at `33e31d63`. The W stack at `6b6c22f3` retains the eight call sites and two of the original Owner sites in `playback/picker.rs`. It moves `Picker::of` to `root/chooser.rs:21–30` and adds a `window_owner` getter at `playback/picker.rs:182–184` for its temporary exact-owner check. C3 replaces the remaining use of that lookup with typed picker handles, then drops the getter and the root lookup once they have no caller.

| Kind | Source in `playback/picker.rs` | Existing producer and route | C3 disposition |
| --- | --- | --- | --- |
| Owner | Field in `Picker`, line 79, set at line 94 | Composition keeps an Owner in the picker, and the picker uses it to find chooser and shared stores. | Remove the captured Owner. Pass the originating window's chooser and shared handles to the picker. |
| Owner | Parameter of `Picker::of`, line 182 | Looks up the picker from its owning context. W puts the picker in the typed window set. | Remove the lookup from the playback controller. Resolve at the existing composition boundary and pass the picker to the requesting operation. |
| Owner | Parameter of `open_more`, line 210 | Supplies the window used by the chooser entry and the lazy play-bar operations. | Remove the Owner parameter. Supply the chooser and the existing play-bar operations from the calling window, retaining its `WindowRef`. |
| Root call | `shared::picture_for_channel_untracked`, line 141 | SharedStore supplies the per-channel picture setting at open. | Read from the supplied SharedStore at the same point, untracked. |
| Root call | `shared::apply(SetChannelPicture)`, line 146 | SharedStore handles the chosen size for the channel. | Call the supplied SharedStore. Resolve the channel again when the token is picked. |
| Root call | `shared::apply(ApplyPictureToAll)`, line 150 | SharedStore handles the explicit apply-to-all action. | Call the same command on the supplied SharedStore at the same point. |
| Root call | `navigation::open_presented_chooser`, line 175 | `wiring/navigation.rs:73` re-exports the root chooser entry that starts a hosted session. | Open on the supplied local chooser. Preserve whether a missing window can open a session. |
| Root call | `play_bar::overflow`, line 220 | Existing play-bar layout workflow yields the live More membership. | Supply the play-bar operation at the call site. Evaluate only after the width is present. |
| Root call | `play_bar::label`, line 234 | Existing play-bar workflow supplies each option's live label. | Supply the label operation at the call site. Read when rendering, with the same tracking. |
| Root call | `play_bar::activate`, line 235 | Play-bar workflow executes the exact chosen control. | Supply the existing activation operation at the call site. Dispatch the rendered token with the original window. |
| Root call | `navigation::open_presented_chooser`, line 238 | The same chooser root entry starts the More session. | Open on the supplied local chooser after computing the initial options. |

The limits count sites. The three shared dependencies, the chooser start operation and the play-bar operations remain explicit dependencies of the picker. When W or a review commit already removes a site, record its actual removal there and claim no duplicate credit in C3.

## Scoped census on W `6b6c22f3`

| File | Owner parameters | Qualified root calls | Ambient calls | Non-test lines |
| --- | ---: | ---: | ---: | ---: |
| `playback/browse_playback.rs` | 16 | 66 | 8 | 379 |
| `playback/media.rs` | 3 | 3 | 0 | 76 |
| `playback/pacing.rs` | 5 | 5 | 0 | 274 |
| `playback/picker.rs` | 1 | 6 | 0 | 454 |
| `playback/player_keys.rs` | 13 | 44 | 4 | 330 |
| `playback/seek.rs` | 12 | 28 | 3 | 259 |
| Total | 50 | 152 | 15 | 1772 |
| Ceiling | 4 | 30 | 0 | Combined whole-app budget |

The root-call scanner counts six qualified calls inside `picker.rs` and the two chooser re-export calls are listed separately above. The Owner parameter census excludes the struct field and the getter that returns its value.

## Planned replacement for each counted site

Each cell counts baseline **sites**. The first root-call column includes
qualified command constructors that will use the same command at a store
method. Existing dependencies keep their identities in `crossings.tsv`,
including those delivered by a closure. No site earns semantic deletion
credit. The final PR report will use observed routes and counts.

| Controller | Given handle | Closure or hook from composition | Deleted outright |
| --- | ---: | ---: | ---: |
| Browse playback | 63 | 3 | 0 |
| Media | 3 | 0 | 0 |
| Pacing | 5 | 0 | 0 |
| Picker | 3 | 3 | 0 |
| Player keys | 42 | 2 | 0 |
| Seek | 27 | 1 | 0 |
| **Qualified root sites** | **143** | **9** | **0** |

| Controller | Owner replaced by supplied handles | Kept for host or graph lifetime | Gone without a replacement |
| --- | ---: | ---: | ---: |
| Browse playback | 14 | 2 | 0 |
| Media | 3 | 0 | 0 |
| Pacing | 5 | 0 | 0 |
| Picker | 1 | 0 | 0 |
| Player keys | 13 | 0 | 0 |
| Seek | 11 | 1 | 0 |
| **Owner parameters** | **47** | **3** | **0** |

Browse `arm` and `bind`, and seek `commit_later`, need the original
reactive lifetime. Timer registration stays on that window's graph and
retired work checks that lifetime before touching the handles it already
holds. Picker's stored Owner and its getter are outside the parameter count.

| Retained qualified site | Existing supplier to bind at composition |
| --- | --- |
| Browse `shows` at `browse_playback.rs:235` | The originating window's Play Bar visibility workflow at `root/play_bar.rs:361`. Keep the untracked short circuit. |
| Browse `show_playing` at `browse_playback.rs:237,284` | The originating window's Panels workflow at `root/panels.rs:368`. Its live/on-demand decision stays with the workflow. |
| Picker `overflow`, `label`, `activate` at `picker.rs:219,233,234` | More is composed by `root/play_bar.rs:501`. The Play Bar supplies its layout, label and activation workflows (`:444,448,457`). Width remains lazy, labels tracked, and activation carries the original WindowRef. |
| Keys `remote` at `player_keys.rs:124` | The Play Bar supplies its TV remote workflow at `root/play_bar.rs:420` to the input action path in `shell/input/player_actions.rs:77-95`. |
| Keys `enabled` at `player_keys.rs:294` | Panels supplies its availability workflow at `root/panels.rs:178-207` for the Panels hook and the input route. Keep the recording and PiP evaluation guards. |
| Seek `captures` at `seek.rs:225` | The Play Bar supplies the existing TV-only capture predicate at `root/play_bar.rs:440-442`. Seek invokes it only after the Chrome key check. |

In addition to those 152 sites, there are **92 explicit cross-module calls**
without a `root::` path. These are 51 playback, 12 guide, 7 navigation and
its re-exports, 15 ambient runtime/settings/schedule, 4 other wiring, and
3 kit calls. The existing picture identity port is one additional method
call at `picker.rs:104`. Local calls within a file and NSH framework
primitives are outside this cross-module count.

| Controller | Playback | Guide | Navigation and re-exports | Ambient | Other wiring | Kit |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Browse playback | 4 | 8 | 1 | 8 | 3 | 1 |
| Media | 2 | 0 | 0 | 0 | 0 | 0 |
| Pacing | 0 | 0 | 0 | 0 | 0 | 0 |
| Picker | 1 | 0 | 2 | 0 | 0 | 0 |
| Player keys | 33 | 4 | 4 | 4 | 1 | 1 |
| Seek | 11 | 0 | 0 | 3 | 0 | 1 |

Same-cut calls can pass typed handles. The cross-cut playback actions
remain dependencies. Browse still needs Multiview picker state, guide
admission, the external-player offer and Player tune. Keys still invoke
on-demand status, Player transport/retry, external stop, interruption,
Multiview and PiP actions. Seek still invokes on-demand status, step and
seek, the viewer-action notification and Player tune. The guide list
workflow that claims and shows a channel remains independently supplied.
These routes are outside the nine qualified sites above. The runtime
schedule, favorites lookup and toggle, settings and cast cancellation
also remain separately identifiable port operations. Their sampling
points must stay in the current branches.

## Projected store reach and absence answers

This is the union of the **direct** handles used in each file. Composition
must hand each action only the handles it needs. The Main set has 33
stores. Secondary has 16 entries including Picker. The native Player,
Stream, Picker, host ports and workflow callbacks are listed separately
from store handles. The callback table above identifies reach that
remains through existing workflows.

| Controller | Direct Main / Secondary store handles | Absent-store answers no longer reached in the controller |
| --- | ---: | --- |
| Browse playback | 5 / 5 | 31 distinct qualified answers, plus 3 through the Guide and settings-revision helpers |
| Media | 0 / 0, receives Stream | 0. The required native Player context lookup and its panic are bypassed. |
| Pacing | 0 / 0, receives Stream or native Player for export | 0. The required native context lookup is bypassed. |
| Picker | 3 / 3, plus Stream, PlaybackFacts and its picture port | 3, including the two hosted-open sites that share one Chooser answer |
| Player keys | 9 / 7, plus Picker where a picker control is selected | 19 estimated, including direct Guide and Chooser projections. Recordings' two absent-secondary answers remain at their window boundary. |
| Seek | 4 / 4, plus native Player or its main Stream | 11. The required native Player context lookup is also bypassed. |

These are distinct baseline operations per controller, rather than the
number of times a branch executes. Each removed answer is the lookup's
missing-store result in the controller path. Public entry points that
still have lifecycle callers keep their absence behavior. The native
Player's required-context assertion is accounted separately. The
projections can share a store or signal without removing a consumer
operation.

- **Browse playback.** Channels List uses `state`, `follow`, `is_open`
  and `close`. Chrome uses `mode`, `mode_untracked` and `apply(ApplyMode)`.
  Guide uses `list_channel`, `focus`, `focus_pane`, `focus_channel`,
  `list_rc`, `pan_anchor`, `pan_anchor_untracked`, `autoplay_held`,
  `browse_tick`, `browse_playback_untracked`, `list_rc_untracked`,
  `browse_deadline_untracked`, `list_len` and commands `HoldAutoplay`,
  `ClearAutoplayHold`, `BrowseFocus`, `BrowseDragged`, `BrowseActivity`,
  `BrowseSelect`, `SetBrowsePlayback`, `BrowsePlaying`, `SetPanAnchor`.
  Player uses `pending_zap`, `touch_zapped_untracked`, `playing`,
  `playing_untracked`, `playback`, `playback_untracked` and commands
  `CancelPendingZap`, `SchedulePendingZap`. Shared uses `guide_data`,
  `library_shown`, `library_shown_untracked`, `library_catalog_shown`,
  `now_ms` and the tracked `settings_version`.
- **Media.** The supplied Stream owns `tracks`, `choice`, `format`
  and the pacing reset and rate checks. Keep the independent writes and
  their conditional ordering.
- **Pacing.** The supplied Stream owns `token`, `pacing_log`, `pacing`,
  `format` and `accepts_native`. Diagnostics iterates the supplied
  native Player's streams. The caller keeps the source-admission guards.
- **Picker.** Chooser uses `open_presented`. Shared uses
  `picture_for_channel_untracked` and commands `SetChannelPicture` and
  `ApplyPictureToAll`. Media uses `sleep_minutes_untracked`, `set_sleep`,
  `audible_volume`, `set_volume`, `delay_ms_untracked` and `set_delay_ms`.
  Stream supplies tracked and untracked tracks and receives the pick.
  PlaybackFacts and the picture port keep the late channel identity lookup.
- **Player keys.** Player uses `playback_untracked`, `surface`,
  `playing`, `pending_zap_untracked` and command `SetPlaying`. Chrome uses
  `mode`, `mode_untracked` and `apply(ApplyMode)`. Panels uses
  `captures_input`, `select` and commands `MoveFocus`, `ShowInfo`,
  `ShowCard`, `ToggleControls`, `ShowControls`, `Touch`. Channels List
  uses `open`. Guide uses `list_rc`, `focus_channel` and `list_channel`.
  Chooser uses `open(History)`. Search uses `open`. The two Main-only
  stores are Cast (`is_remote`, `stop`) and Recordings (`current`, `open`).
  Keep the stop, navigation and control paths separately supplied so a
  key remap receives only Player facts and settings.
- **Seek.** Player uses `playing`, `playing_untracked`, `playback`,
  `playback_untracked`, `seek_target`, `seek_target_untracked` and
  `SetSeekTarget`. Shared uses `now_ms`. Chrome uses `keys_shown`;
  Panels uses `ShowInfo`. The native main Stream supplies the timeline
  and the lazy position read/reset.

No controller in this proposed cut receives more than nine directly
used stores. Player keys reaches the widest set. It should keep its
input remapping, stop, navigation and panel dispatch boundaries.
Passing it the whole window set or the combined holdings of its
workflow callbacks would go beyond this budget's reach estimate.

## Root functions whose last production caller is in C3

Delete the following when the named call sites have moved. Move the
remaining test-only callers to the held store or the production ingress
that now owns the absence path. This removes entry points without
claiming that their operations disappeared.

| Root | Functions to delete | Last caller evidence |
| --- | --- | --- |
| Cast | `stop` | `playback/player_keys.rs:196` |
| Channels List | `follow` | `playback/browse_playback.rs:232` |
| Chooser | `open_presented` | `playback/picker.rs:175,237` through the navigation re-export |
| Guide | `autoplay_held`, `browse_deadline_untracked`, `browse_playback_untracked`, `browse_tick`, `pan_anchor`, `pan_anchor_untracked` | `playback/browse_playback.rs:45,145,195,218,287,293,311`. The separate restore-order test at `playback/player.rs:1973` can observe GuideStore. |
| Panels | `select` | `playback/player_keys.rs:98` |
| Player | `pending_zap`, `pending_zap_untracked`, `seek_target_untracked`, `touch_zapped_untracked` | `playback/browse_playback.rs:15,216,344`, `playback/player_keys.rs:248`, `playback/seek.rs:111,150,232`. The restore-order test and the empty-window fixture are the remaining test-only callers. |
| Shared | `library_catalog_shown`, `picture_for_channel_untracked` | `playback/browse_playback.rs:141`, `playback/picker.rs:141` |

The More layout workflow currently exposed as `root::play_bar::overflow`
remains behind the composition hook. Its public entry can be removed
once that supplier is in the Play Bar. `Picker::of` and its temporary
`window_owner` getter also go once the production callers and isolation
tests use the originating window's typed picker. No other root public
deletion is budgeted.

## Dispositions

The updated disposition rows trace 88 directly observed crossing
identities and 33 inbound ones through the scoped files, including
Picker. They preserve 1,306 baseline identities and change no pair cap.
Four disputed records in pairs touched by C3 are now traced.
`PipHooks::listen_choice`, `listen_heard` and `listen_sounding` retain
their three branch-specific listening facts. `VodHooks::where_watched`
remains the existing VOD workflow with the actual VOD, shell and Chrome
inputs recorded; its legacy scanner label earns no credit. The other
49 disputed rows remain outside C3's traced pairs.

### Seek composition on the converted tree

- `root::player::build_seek_controller` binds the window's four stores,
  existing native Player, timer lifetime and explicit workflows once.
  The schedule disposition records the lazy provider. The controller
  retains the exact Player, Chrome, Panels and Shared operations above.
- `root::player::seek_controller` returns that existing controller to
  Panels, Play Bar and input. This is the window-boundary resolution in
  the existing `play_bar → playback / seek::elapsed` disposition.
- `root::player::cancel_seek` lets the current C1 source-lifetime paths
  cancel a draft with only PlayerStore. That ingress is recorded with
  `playback → player / command::PlayerCommand::SetSeekTarget`.
- The controller takes step and seek-to operations from On Demand, and
  archive tune from Player. All three stay within playback ownership.
  The Play Bar capture operation still crosses ownership. The generated
  rows use callback evidence for Play Bar visibility and runtime schedule.

### Browse composition on the converted tree

- `root::player::build_browse_controller` wires the five handles, timer
  lifetime and named callbacks. This is the composition behind
  `shell → playback / browse_playback::bind`.
- `root::player::browse_controller` retrieves the held controller at the
  boundary. The Panels `pending_channel` and other inbound dispositions
  account for their existing operations on that controller.
- The tracked settings revision now comes from Shared directly. The
  existing Guide list and focus workflows remain callbacks, so the
  projected 34 avoided answers becomes 32. The effect still samples
  focus/list and playing/kind as before. The stronger effect evidence
  replaces the old Guide/Player playback trigger's evidence for the same
  identity.
- The window supplies Play Bar visibility, Panels banner, input context,
  the existing Guide projections, and the allowed-channel, external-open
  and play workflows. The latter three are within playback ownership.
  The shell ports retain the settings reads. None earns crossing credit.

### Key and transport composition on the converted tree

- Shell provides one KeyController per window. `root::player::key_hooks`
  binds the named operations and `root::player::key_controller` retrieves
  the held controller at input, Panels, Channels List and PiP ingress.
  `root::player::build_transport_controller` binds Player, Chrome, and
  Main's Cast to the same window. `root::player::transport_controller`
  retrieves it for media-key, player lifecycle, native-window and
  recordings callbacks. The focused fixtures can supply the three
  transport stores without constructing a complete app window.
- The held transport samples the original input context for the keymap
  override. The live cast port performs the three ordered cancellation
  calls only on Main. The external, multiview, and player stops keep
  their former order. The window lifetime checks protect held handles
  if one of those calls disposes the window.
- Keys replaces 18 distinct absence answers in live windows. Player's
  six are `playback_untracked`, `seek_target_untracked`, `surface`,
  `command`, `pending_zap_untracked`, and `playing`. Panels' three are
  `captures_input`, `select`, and `command`. Chrome's three are `mode`,
  `mode_untracked`, and `apply`. Guide's are `list_rc` and `focus_channel`.
  The other four are the Channels List, Search, and History opener, and
  the window's picker lookup. Cast and Recordings still branch on
  presence. The Guide list-focus fallback still runs in its existing
  workflow. Keys uses eight of Main's stores directly, plus Player,
  Chrome, and Cast in transport (Player and Chrome are shared with
  Keys). That gives nine distinct stores on Main and seven on Secondary.
- Composition supplies the qualified Play Bar `remote` and Panels
  `enabled` operations, plus unqualified favorites lookup and toggle,
  Guide focus and show-channel workflows, input context, and the existing
  playback retry, previous-channel, live, multiview, PiP, pause and stop
  workflows. Settings and cast cancellation use the playback input port.
  Those operations keep their original lazy branches.

### C3 totals at 62991521 against W

| Scope | Owner parameters | Qualified root calls | Ambient calls |
| --- | ---: | ---: | ---: |
| Six C3 files | 50 → 2 | 152 → 0 | 15 → 0 |
| All playback | 223 → 175 | 622 → 482 | 101 → 86 |
| All app source | 838 → 784 | 1,544 → 1,462 | 274 → 263 |

The remaining scoped Owner parameters establish the Browse and Seek
graph lifetimes. Transport keeps its lifetime as a field. Of the 152
qualified baseline sites, 143 now use supplied handles, including
command constructors resolved through their held stores, and nine use
named composition hooks. All 1,306 crossing identities remain and 15
change routes. The checked-in architecture data counts 17 root API
deletions (the 16 entries above and `Picker::of`) and nine new root
boundary operations, for 445 → 437 root public functions.

Root-to-root calls rise 383 → 420 and shell calls into root rise
353 → 374, including calls that now retrieve a window's held controller.
All calls outside root fall 1,161 → 1,042. Four ambient sites move into
`shell/ports/playback_input.rs`. The four are the settings snapshot,
flag and choice reads and the shared runtime acquisition for Cast
cancellation. Shipped source grows 81,680 → 82,243 lines. The explicit controller fields, composition and guarded entry points add shipped lines. The scoped
ceilings are met and the full-step ceilings still apply to C2 and C1.

### Controller entries after review

[c3-controller-callers.tsv](c3-controller-callers.tsv) traces the 58
sites at `62991521`, including the five test sites. Six production
calls now capture the controller during composition, ten are at event
ingress, and 37 go through named operations. The table gives the
construction order and lifetime for each route.

Main and Secondary construct Seek before Play Bar and Browse before
Menu. The builders store their hooks, and the windows bind after
publication. Desktop close binds after Main is published. The captured
hooks check their owning graph before reading or writing stores. The
secondary installer test retains the Play Bar hooks, closes the
secondary, calls the hooks, and checks that Main's seek stays untouched.
Guide and Channels List are needed to construct Browse. Panels is
needed to construct Seek and Keys. The earlier hooks dispatch through
named entries that resolve their own originating window.

The keyboard event, its delayed action, and the native keyboard menu
action select the originating window's input handles once, then pass
them through classification, remapping and dispatch. A delayed action
selects after the lifetime, generation and capture checks. Platform
Back shares the same Browse activity operation. A key routed to Back
passes its already held input.

There are 16 operation-level controller resolutions and one
input-bundle resolution path in source. The latter is called at three
production keyboard ingress sites. Those routes use five underlying
WindowSet lookup expressions, all in `root/player.rs`. There are zero
caller-side raw controller lookups and zero operations with repeated
absent-window answers. Transport Stop and Browse activity each share
one absence check between the event and Owner-only entry.

| Metric | W | 62991521 | After review |
| --- | ---: | ---: | ---: |
| Scoped Owner / root calls / ambient | 50 / 152 / 15 | 2 / 0 / 0 | 0 / 0 / 0 |
| All playback Owner / root calls / ambient | 223 / 622 / 101 | 175 / 482 / 86 | 173 / 482 / 86 |
| App Owner parameters | 838 | 784 | 801 |
| App qualified root calls | 1,544 | 1,462 | 1,447 |
| Outside root | 1,161 | 1,042 | 1,031 |
| Root-to-root | 383 | 420 | 416 |
| Ambient | 274 | 263 | 263 |
| Public root functions | 445 | 437 | 454 |
| Shipped lines | 81,680 | 82,243 | 82,334 |

The constructor and Cast port trims remove 67 counted lines. Captures,
entry points and event routing add a net 158, so the revised change adds
654 relative to W and 91 relative to the prior head. The original 16
budgeted root functions and `Picker::of` remain deleted. Review removes
four public controller getters and adds 16 named operation entries and
five input methods, a net increase of 17 from the prior head. Crossing
identities stay at 1,306 with the same 15 route changes against W.
