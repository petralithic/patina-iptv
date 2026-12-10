# Full-screen play bar customization

Settings → Playback → Play bar uses the standard settings switches. Move with
the D-pad or keyboard and press OK or Enter, or tap or click the row. Changes
apply immediately. Preferences apply to every playlist and player window in the
local installation and travel with a settings backup.

- **Display**, **Record**, and **Multiview** start on. Record and Multiview
  appear in Settings on devices that support them. The guide’s channel options
  still offer recording, and the Recordings screen can stop a capture. Turn
  Display or Multiview back on here to use its play-bar shortcut again.
- **Search** starts off so existing play bars keep their layout on upgrade. When
  enabled, it opens Patina’s existing Search screen. The browsing group runs
  Channels, Search, Guide, which keeps Guide next to transport on TV. TV and
  touch give Search lower overflow priority than Channels. Desktop gives the
  ways to watch their current priority ahead of Search.
- Transport, Guide, Favorite, Back, and the rest of the controls follow their
  existing availability rules. Guide and Back still provide the route to the
  navigation rail, with Settings in the main window. The order is fixed across
  devices.

The app combines host availability and the four preferences before passing
controls to `iptv_presentation::play_bar::layout`. Filtering happens before
group widths and overflow are calculated. Hidden buttons are absent from the
row, More, and focus order. More appears only when the remaining controls
overflow. The same canonical groups and input priorities apply, including
Record yielding first on touch when it is offered.
