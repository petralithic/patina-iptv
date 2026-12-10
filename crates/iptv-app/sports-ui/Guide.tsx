import { computed, effect, Image, Scroll, signal, Text, View, type ScrollRef, type TextStyle, type ViewRef, type ViewStyle } from "nsh";
import { Button } from "nsh/base";

export type GuidePalette = Readonly<{
  window: string;
  panel: string;
  raised: string;
  rowCell: string;
  ink: string;
  bright: string;
  restingTitle: string;
  secondary: string;
  accent: string;
  focus: string;
  focusInk: string;
}>;

type Maybe<T> = T | null;
export type PaletteOverrides<P> = { [K in keyof P]?: Maybe<P[K]> };

export function resolvePalette<P extends GuidePalette>(
  defaults: P,
  ...layers: (PaletteOverrides<P> | null | undefined)[]
): P {
  const palette = { ...defaults };
  for (const key in defaults) {
    for (const layer of layers) {
      palette[key] = layer?.[key] ?? palette[key];
    }
  }
  return palette;
}
type GuideFonts = Readonly<{ sans?: Maybe<string>; condensed?: Maybe<string>; medium?: Maybe<string> }>;
type GuideProjection = Readonly<{ id: string; left: number; width: number }>;
type GuideSegment = GuideProjection & Readonly<{ resumesLabel?: Maybe<string> }>;
type GuideTick = GuideProjection & Readonly<{ label: string }>;
type GuideEvent = Readonly<{ id: string; label: string; accessibleLabel: string; playing?: Maybe<boolean> }>;
type GuideCell = GuideEvent & Readonly<{ left: number; width: number; lane?: Maybe<number> }>;
type GuideRow = Readonly<{
  id: string;
  label: string;
  /** A local asset supplied by the host after artwork validation. */
  logoSrc?: Maybe<string>;
  initials?: Maybe<string>;
  markColor?: Maybe<string>;
  playing?: Maybe<boolean>;
  /** Number of simultaneous tracks. Omit for a single lane. */
  lanes?: Maybe<number>;
  cells: readonly GuideCell[];
}>;

export type GuideTarget = Readonly<{ rowId: string; eventId: string }>;
export type GuideAction =
  | (GuideTarget & Readonly<{ type: "focus" | "activate" }>)
  | Readonly<{ type: "scroll"; left: number; top: number }>;

/** The host resolves content, labels, bounds, focus and time before publishing. */
export type GuideSnapshot = Readonly<{
  scale: number;
  laneWidth: number;
  timelineWidth: number;
  dateLabel: string;
  clockLabel: string;
  nowLeft?: Maybe<number>;
  /** A skipped span supplies a localized resumes label. Its underline is omitted. */
  segments: readonly GuideSegment[];
  ticks: readonly GuideTick[];
  rows: readonly GuideRow[];
  focus?: Maybe<GuideTarget>;
  unscheduled?: Maybe<Readonly<{ id: string; label: string; cells: readonly GuideEvent[] }>>;
  emptyLabel?: Maybe<string>;
  /** A new identity lets the host request the same offset twice. Coordinates are DIPs. */
  scrollTo?: Maybe<Readonly<{ id: string; left: number; top: number }>>;
  palette?: Maybe<PaletteOverrides<GuidePalette>>;
  fonts?: Maybe<GuideFonts>;
}>;

// Patina's Blue on Dark Live TV defaults. The host can supply its current theme.
const defaultPalette: GuidePalette = {
  window: "#141c21",
  panel: "#1c2429",
  raised: "#262e33",
  rowCell: "#31393d",
  ink: "#e8edf0",
  bright: "#f5f3ee",
  restingTitle: "#ffffffc4",
  secondary: "#bdc5c9",
  accent: "#9ccbeb",
  focus: "#c8ddeb",
  focusInk: "#171c20",
};

const defaultSans = "Roboto, sans-serif";
const defaultCondensed = "'Roboto Condensed', Roboto, sans-serif";
const singleLine = { numberOfLines: 1, textOverflow: "ellipsis" } as const;

export function Guide(props: { snapshot: GuideSnapshot; onAction: (action: GuideAction) => void }) {
  const palette = computed(() => resolvePalette(defaultPalette, props.snapshot.palette));
  const dp = (value: number) => Math.round(value * props.snapshot.scale);
  const rulerHeight = () => dp(36) + 1;
  const laneHeight = () => dp(50);
  const cellHeight = () => dp(46);
  const rowHeight = (row: GuideRow) => laneHeight() * (row.lanes ?? 1);
  const plotHeight = computed(() => props.snapshot.rows.reduce((height, row) => height + rowHeight(row), 0));
  const horizontal = signal<ScrollRef | undefined>(undefined);
  const vertical = signal<ScrollRef | undefined>(undefined);
  const plotLaidOut = signal(false);
  const offset = signal({ left: 0, top: 0 });
  let lastScrollId: string | undefined;

  effect(() => {
    const target = props.snapshot.scrollTo;
    const timeline = horizontal();
    const lanes = vertical();
    // Scroll refs can exist before the native plot has scrollable bounds.
    if (plotLaidOut() && target && timeline && lanes && target.id !== lastScrollId) {
      lastScrollId = target.id;
      timeline.scrollTo({ x: target.left, animated: false });
      lanes.scrollTo({ y: target.top, animated: false });
    }
  });

  function reportScroll(left: number, top: number) {
    const previous = offset();
    if (left === previous.left && top === previous.top) return;
    offset.set({ left, top });
    props.onAction({ type: "scroll", left, top });
  }

  function typography(size: number, color: string, style?: TextStyle): TextStyle {
    return {
      ...singleLine,
      color,
      fontSize: dp(size),
      fontFamily: props.snapshot.fonts?.sans ?? defaultSans,
      ...style,
    };
  }

  function focusEvent(rowId: string, eventId: string) {
    const current = props.snapshot.focus;
    if (current?.rowId !== rowId || current.eventId !== eventId) {
      props.onAction({ type: "focus", rowId, eventId });
    }
  }

  function EventButton(button: { rowId: string; event: GuideEvent; inset?: number; reveal?: boolean; style: ViewStyle }) {
    const lit = () => props.snapshot.focus?.rowId === button.rowId;
    const focused = () => lit() && props.snapshot.focus?.eventId === button.event.id;
    const fill = () => focused() ? palette().focus : lit() ? palette().rowCell : palette().panel;
    const title = () => focused() ? palette().focusInk : lit() ? palette().bright : palette().restingTitle;
    const focus = () => focusEvent(button.rowId, button.event.id);
    const control = signal<ViewRef | undefined>(undefined);
    if (button.reveal) {
      effect(() => {
        if (focused()) control()?.reveal({ horizontal: "nearest", vertical: "nearest", animated: false });
      });
    }
    return (
      <View style={{ ...button.style, height: cellHeight(), overflow: "hidden" }} onFocusIn={focus}>
        <Button
          ref={ref => { if (button.reveal) control.set(ref); }}
          testID={`sports-cell/${encodeURIComponent(button.rowId)}/${encodeURIComponent(button.event.id)}`}
          accessibilityLabel={button.event.accessibleLabel}
          selected={button.event.playing ?? false}
          onMouseEnter={focus}
          onPress={() => props.onAction({ type: "activate", rowId: button.rowId, eventId: button.event.id })}
          hoverStyle={{ backgroundColor: focused() ? palette().focus : palette().raised }}
          activeStyle={{ opacity: 0.9 }}
          style={{
            flex: 1,
            justifyContent: "center",
            borderRadius: dp(4),
            paddingLeft: dp(14) + (button.inset ?? 0),
            paddingRight: dp(14),
            backgroundColor: fill(),
          }}
        >
          <Text style={typography(20, title(), { fontFamily: props.snapshot.fonts?.condensed ?? defaultCondensed })}>
            {button.event.label}
          </Text>
        </Button>
      </View>
    );
  }

  function LogoWell({ row }: { row: () => GuideRow }) {
    const loaded = signal<string | undefined>(undefined);
    const sources = () => {
      const src = row().logoSrc;
      return src ? [src] : [];
    };
    return (
      <View
        accessibilityElementsHidden
        style={{
          width: dp(60), height: cellHeight(), padding: dp(4), flexShrink: 0, borderRadius: dp(4),
          backgroundColor: palette().panel, alignItems: "center", justifyContent: "center",
        }}
      >
        <If when={row().initials && (!row().logoSrc || loaded() !== row().logoSrc)}>
          <View style={{
            width: dp(33), height: dp(30), borderRadius: dp(5), alignItems: "center", justifyContent: "center",
            backgroundColor: row().markColor ?? palette().raised,
          }}>
            <Text style={typography(15, palette().bright, {
              fontFamily: props.snapshot.fonts?.medium ?? props.snapshot.fonts?.sans ?? defaultSans,
              fontWeight: 500, letterSpacing: 0.6,
            })}>{row().initials}</Text>
          </View>
        </If>
        <Each of={sources()}>
          {(src) => <Image
            src={src()}
            testID="sports-team-logo"
            accessible={false}
            fadeDuration={0}
            onLoad={() => loaded.set(src())}
            onError={() => loaded.update(current => current === src() ? undefined : current)}
            style={{
              position: "absolute", top: dp(4), right: dp(4), bottom: dp(4), left: dp(4),
              objectFit: "contain", opacity: loaded() === src() ? 1 : 0,
            }}
          />}
        </Each>
      </View>
    );
  }

  function Ruler() {
    return (
      <View style={{ flexDirection: "row", height: rulerHeight(), flexShrink: 0 }}>
        <View style={{
          width: props.snapshot.laneWidth, flexShrink: 0, paddingHorizontal: dp(14), justifyContent: "center",
          borderBottomWidth: 1, borderColor: palette().raised,
        }}>
          <Text style={typography(18, palette().accent, { fontVariant: ["tabular-nums"] })}>
            {props.snapshot.dateLabel}{"  "}{props.snapshot.clockLabel}
          </Text>
        </View>
        <View style={{ flex: 1, minWidth: 0, overflow: "hidden" }}>
          <View style={{
            position: "absolute", left: -offset().left, top: 0, width: props.snapshot.timelineWidth, height: rulerHeight(),
          }}>
            <Each of={props.snapshot.segments} key={segment => segment.id}>
              {(segment) => (
                <If when={segment().resumesLabel} else={
                  <View style={{
                    position: "absolute", left: segment().left, bottom: 0, width: segment().width, height: 1,
                    backgroundColor: palette().raised, pointerEvents: "none",
                  }} />
                }>
                  <View accessible role="text" accessibilityLabel={segment().resumesLabel ?? undefined} style={{
                    position: "absolute", left: segment().left, bottom: 0, width: segment().width,
                    height: rulerHeight(), pointerEvents: "none",
                  }} />
                </If>
              )}
            </Each>
            <Each of={props.snapshot.ticks} key={tick => tick.id}>
              {(tick) => (
                <If when={tick().left + dp(8) >= offset().left}>
                  <View style={{
                    position: "absolute", top: 0, bottom: 0, left: tick().left + dp(8),
                    width: Math.max(0, tick().width - dp(8)), overflow: "hidden",
                    justifyContent: "center", pointerEvents: "none",
                  }}>
                    <Text style={typography(18, palette().restingTitle, { fontVariant: ["tabular-nums"] })}>
                      {tick().label}
                    </Text>
                  </View>
                </If>
              )}
            </Each>
            <If when={props.snapshot.nowLeft != null}>
              <View accessibilityElementsHidden style={{
                position: "absolute", width: dp(2), height: dp(4), bottom: 0,
                left: (props.snapshot.nowLeft ?? 0) - dp(2) / 2, pointerEvents: "none",
                backgroundColor: palette().accent,
              }} />
              <View accessibilityElementsHidden style={{
                position: "absolute", width: dp(8), height: dp(8), bottom: 1, borderRadius: dp(4),
                left: (props.snapshot.nowLeft ?? 0) - dp(8) / 2, pointerEvents: "none",
                backgroundColor: palette().accent,
              }} />
            </If>
          </View>
        </View>
      </View>
    );
  }

  return (
    <View testID="sports-guide-grid" style={{ flex: 1, minWidth: 0, minHeight: 0, backgroundColor: palette().window }}>
      <Ruler />
      <Scroll
        ref={ref => vertical.set(ref)} scrollbar={false} bounces={false}
        onScroll={event => reportScroll(offset().left, event.offset.y)}
        style={{ flex: 1, minHeight: 0 }}
      >
        <View style={{ flexDirection: "row", height: plotHeight() }}>
          <View style={{ width: props.snapshot.laneWidth, flexShrink: 0 }}>
            <Each of={props.snapshot.rows} key={row => row.id}>
              {(row) => (
                <View style={{ height: rowHeight(row()) }}>
                  <View style={{
                    height: laneHeight(), paddingHorizontal: dp(8), flexDirection: "row", alignItems: "center", gap: dp(14),
                  }}>
                    <LogoWell row={row} />
                    <Text style={typography(20, row().playing ? palette().accent : palette().ink, { flex: 1, minWidth: 0 })}>
                      {row().label}
                    </Text>
                  </View>
                </View>
              )}
            </Each>
          </View>
          <Scroll
            horizontal ref={ref => horizontal.set(ref)} scrollbar={false} bounces={false}
            onScroll={event => reportScroll(event.offset.x, offset().top)}
            style={{ flex: 1, minWidth: 0, height: plotHeight() }}
          >
            <View
              onLayout={({ bounds }) => plotLaidOut.set(bounds.size.width > 0 && bounds.size.height > 0)}
              style={{ width: props.snapshot.timelineWidth, height: plotHeight(), position: "relative" }}
            >
              <Each of={props.snapshot.rows} key={row => row.id}>
                {(row) => (
                  <View style={{ height: rowHeight(row()), position: "relative" }}>
                    <Each of={row().cells} key={cell => cell.id}>
                      {(cell) => {
                        const left = () => cell().left + dp(3) / 2;
                        const width = () => Math.max(0, cell().width - dp(3));
                        return <EventButton rowId={row().id} event={cell()} inset={Math.max(0, offset().left - left())}
                          style={{
                            position: "absolute", left: left(), width: width(),
                            top: (cell().lane ?? 0) * laneHeight() + Math.floor((laneHeight() - cellHeight()) / 2),
                          }} />;
                      }}
                    </Each>
                  </View>
                )}
              </Each>
              <If when={props.snapshot.nowLeft != null}>
                <View accessibilityElementsHidden style={{
                  position: "absolute", top: 0, bottom: 0, width: dp(2),
                  left: (props.snapshot.nowLeft ?? 0) - dp(2) / 2,
                  backgroundColor: palette().accent, pointerEvents: "none",
                }} />
              </If>
            </View>
          </Scroll>
        </View>
        <If when={props.snapshot.unscheduled}>
          {(strip) => (
            <View style={{ flexDirection: "row", alignItems: "center", minHeight: laneHeight() }}>
              <View style={{ width: props.snapshot.laneWidth, paddingHorizontal: dp(16), flexShrink: 0 }}>
                <Text style={typography(18, palette().secondary)}>{strip().label}</Text>
              </View>
              <Scroll horizontal scrollbar={false} bounces={false} style={{ flex: 1, minWidth: 0, height: laneHeight() }}>
                <View style={{ flexDirection: "row", alignItems: "center", height: laneHeight(), gap: dp(3) }}>
                  <Each of={strip().cells} key={cell => cell.id}>
                    {(cell) => <EventButton rowId={strip().id} event={cell()} reveal style={{ width: dp(280), flexShrink: 0 }} />}
                  </Each>
                </View>
              </Scroll>
            </View>
          )}
        </If>
        <If when={props.snapshot.emptyLabel}>
          <Text style={typography(18, palette().secondary, { paddingHorizontal: dp(16), paddingVertical: dp(12) })}>
            {props.snapshot.emptyLabel}
          </Text>
        </If>
      </Scroll>
    </View>
  );
}
