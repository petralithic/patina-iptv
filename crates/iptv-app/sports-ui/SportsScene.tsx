import { computed, effect, Image, Scroll, signal, Text, View, type TextStyle, type ViewRef, type ViewStyle } from "nsh";
import { Button } from "nsh/base";
import backChevron from "./back-chevron.svg";
import { Guide, resolvePalette, type GuideAction, type GuidePalette, type GuideSnapshot, type PaletteOverrides } from "./Guide";

type Maybe<T> = T | null;

export type SceneAction = Readonly<{
  id: string;
  label: string;
  focused?: Maybe<boolean>;
  disabled?: Maybe<boolean>;
}>;

export type SceneGroup = SceneAction & Readonly<{ selected?: Maybe<boolean> }>;

export type SportsScenePalette = GuidePalette & Readonly<{
  modalPanel: string;
  resting: string;
  scrim: string;
}>;

type SceneHeader = Readonly<{
  /** Native GuideHeader bounds, in points. */
  height: number;
  preview: Readonly<{
    width: number;
    height: number;
    playing: boolean;
    label?: Maybe<string>;
    idleLabel?: Maybe<string>;
    /** Vetted local artwork when the host has a preview fixture. */
    artSrc?: Maybe<string>;
  }>;
  league: string;
  title: string;
  time?: Maybe<string>;
  watch?: Maybe<string>;
  back: SceneAction;
  controls: readonly SceneAction[];
}>;

type SceneDialog = Readonly<{
  kind: "details" | "start-over";
  title: string;
  time?: Maybe<string>;
  message?: Maybe<string>;
  choices?: Maybe<readonly string[]>;
  actions: readonly SceneAction[];
  back: SceneAction;
}>;

export type SportsSceneSnapshot = Readonly<{
  scale: number;
  /** Effective font multiplier, independent of the UI geometry scale. */
  textFactor: number;
  covered?: Maybe<boolean>;
  palette?: Maybe<PaletteOverrides<SportsScenePalette>>;
  fonts?: Maybe<Readonly<{ sans?: Maybe<string>; medium?: Maybe<string> }>>;
  header: SceneHeader;
  groups: readonly SceneGroup[];
  nextGame?: Maybe<SceneAction>;
  empty?: Maybe<Readonly<{ title: string; refresh: SceneAction }>>;
  guide?: Maybe<GuideSnapshot>;
  dialog?: Maybe<SceneDialog>;
}>;

export type SportsSceneAction = GuideAction | Readonly<{ type: "press"; id: string }>;

const pinnedEdges = { position: "absolute", top: 0, right: 0, bottom: 0, left: 0 } as const;

const defaultPalette: SportsScenePalette = {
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
  modalPanel: "#1c2429",
  resting: "#ffffff16",
  scrim: "#000000aa",
};

export function SportsScene(props: {
  snapshot: SportsSceneSnapshot;
  onAction: (action: SportsSceneAction) => void;
}) {
  const snapshot = () => props.snapshot;
  const header = () => snapshot().header;
  const palette = computed(() => resolvePalette<SportsScenePalette>(
    defaultPalette, snapshot().guide?.palette, snapshot().palette,
  ));
  const dp = (value: number) => value * snapshot().scale;
  const sans = () => snapshot().fonts?.sans ?? snapshot().guide?.fonts?.sans ?? "Roboto, sans-serif";
  const medium = () => snapshot().fonts?.medium ?? snapshot().guide?.fonts?.medium ?? sans();
  const rowPitch = () => Math.round(dp(50) * Math.max(1, snapshot().textFactor));

  function font(size: number, color: string, numberOfLines: number, isTitle = false): TextStyle {
    return {
      color,
      fontFamily: isTitle ? medium() : sans(),
      fontSize: dp(size) * snapshot().textFactor,
      fontWeight: isTitle ? 500 : 400,
      numberOfLines,
      textOverflow: "ellipsis",
    };
  }

  function SceneButton(button: {
    action: SceneGroup;
    tab?: boolean;
    reveal?: boolean;
    style?: ViewStyle;
  }) {
    const focused = computed(() => button.action.focused === true);
    const control = signal<ViewRef | undefined>(undefined);
    if (button.reveal) {
      effect(() => {
        if (focused()) control()?.reveal({ vertical: "nearest", animated: false });
      });
    }
    const fill = () => {
      if (focused()) return palette().focus;
      return !button.tab || button.action.selected ? palette().resting : "transparent";
    };
    const ink = () => {
      if (focused()) return palette().focusInk;
      return button.tab && button.action.selected ? palette().accent : palette().ink;
    };
    return (
      <Button
        ref={node => { if (button.reveal) control.set(node); }}
        testID={`sports-action/${encodeURIComponent(button.action.id)}`}
        role={button.tab ? "tab" : "button"}
        accessibilityLabel={button.action.label}
        selected={button.tab ? button.action.selected ?? false : focused()}
        disabled={button.action.disabled ?? false}
        onPress={() => props.onAction({ type: "press", id: button.action.id })}
        hoverStyle={{ backgroundColor: focused() ? palette().focus : palette().raised }}
        activeStyle={{ opacity: 0.9 }}
        style={{
          justifyContent: "center",
          minHeight: button.tab ? rowPitch() - 2 * Math.round(dp(1)) : dp(40),
          marginVertical: button.tab ? Math.round(dp(1)) : 0,
          paddingHorizontal: dp(button.tab ? 14 : 12),
          paddingVertical: button.tab ? 0 : dp(4),
          borderRadius: 6,
          backgroundColor: fill(),
          ...button.style,
        }}
      >
        <Text allowFontScaling={false} style={font(20, ink(), button.tab ? 1 : 2)}>{button.action.label}</Text>
      </Button>
    );
  }

  function Header() {
    const preview = () => header().preview;
    return (
      <View style={{
        height: header().height, padding: 12, flexDirection: "row", gap: dp(24), flexShrink: 0,
      }}>
        <View testID="sports-preview" style={{
          position: "relative", width: preview().width, height: preview().height, flexShrink: 0,
          borderRadius: 10, overflow: "hidden", justifyContent: "center", alignItems: "center",
          backgroundColor: preview().playing ? "transparent" : palette().panel,
        }}>
          <If when={preview().artSrc}>
            {(src) => <Image
              src={src()}
              accessible={false}
              fadeDuration={0}
              style={{ ...pinnedEdges, width: "100%", height: "100%", objectFit: "cover", pointerEvents: "none" }}
            />}
          </If>
          <If when={!preview().playing && preview().idleLabel}>
            <Text allowFontScaling={false} style={font(17, palette().restingTitle, 2)}>{preview().idleLabel}</Text>
          </If>
          <Button
            testID={`sports-action/${encodeURIComponent(header().back.id)}`}
            accessibilityLabel={header().back.label}
            disabled={header().back.disabled ?? false}
            onPress={() => props.onAction({ type: "press", id: header().back.id })}
            hoverStyle={{ backgroundColor: palette().raised }}
            style={{
              position: "absolute", top: 4, left: 8, width: 48, height: 48, borderRadius: 24,
              backgroundColor: palette().panel, alignItems: "center", justifyContent: "center",
            }}
          >
            <Image src={backChevron} accessible={false} style={{ width: 26, height: 26, tintColor: palette().bright }} />
          </Button>
          <If when={preview().playing && preview().label}>
            <View style={{
              position: "absolute", left: 0, right: 0, bottom: 0, paddingHorizontal: dp(10), paddingVertical: dp(4),
              backgroundColor: palette().scrim, pointerEvents: "none",
            }}>
              <Text allowFontScaling={false} style={font(17, palette().restingTitle, 1)}>{preview().label}</Text>
            </View>
          </If>
        </View>
        <View style={{ flex: 1, minWidth: 0, gap: dp(6) }}>
          <Text allowFontScaling={false} style={font(17, palette().accent, 1)}>{header().league}</Text>
          <View testID="sports-focused-event">
            <Text allowFontScaling={false} style={font(22, palette().bright, 2, true)}>{header().title}</Text>
          </View>
          <If when={header().time}>
            <View testID="sports-event-time">
              <Text allowFontScaling={false} style={font(17, palette().restingTitle, 2)}>{header().time}</Text>
            </View>
          </If>
          <If when={header().watch}>
            <View testID="sports-watch-state">
              <Text allowFontScaling={false} style={font(17, palette().restingTitle, 2)}>{header().watch}</Text>
            </View>
          </If>
          <View style={{ flexDirection: "row", flexWrap: "wrap", gap: dp(6) }}>
            <Each of={header().controls} key={action => action.id}>
              {(action) => <SceneButton action={action()} />}
            </Each>
          </View>
        </View>
      </View>
    );
  }

  function Groups() {
    return (
      <View testID="sports-groups" style={{
        width: dp(234), paddingHorizontal: dp(8), paddingBottom: dp(4), flexShrink: 0,
      }}>
        <Scroll scrollbar={false} bounces={false} style={{ flex: 1 }}>
          <View>
            <Each of={snapshot().groups} key={group => group.id}>
              {(group) => <SceneButton action={group()} tab reveal />}
            </Each>
          </View>
        </Scroll>
      </View>
    );
  }

  function Dialog({ data }: { data: () => SceneDialog }) {
    return (
      <View testID="sports-dialog" style={{
        ...pinnedEdges, backgroundColor: palette().scrim, alignItems: "center", justifyContent: "center",
      }}>
        <View
          testID="sports-details"
          role="dialog"
          accessibilityLabel={data().title}
          style={{
            width: "65%", maxWidth: 760, maxHeight: "85%", borderRadius: 6, backgroundColor: palette().modalPanel,
            padding: dp(22), gap: dp(10),
          }}
        >
          <View testID="sports-details-title">
            <Text allowFontScaling={false} style={font(22, palette().bright, 2, true)}>{data().title}</Text>
          </View>
          <If when={data().time}>
            <Text allowFontScaling={false} style={font(17, palette().restingTitle, 2)}>{data().time}</Text>
          </If>
          <If when={data().message}>
            <Text allowFontScaling={false} style={font(17, palette().restingTitle, 2)}>{data().message}</Text>
          </If>
          <If when={data().kind === "details"} else={
            <View testID="sports-start-over" style={{ flexDirection: "row", flexWrap: "wrap", gap: dp(8) }}>
              <Each of={data().actions} key={action => action.id}>
                {(action) => <SceneButton action={action()} />}
              </Each>
            </View>
          }>
            <Scroll bounces={false} style={{ minHeight: 0, flexShrink: 1 }}>
              <View style={{ gap: dp(6) }}>
                <Each of={data().choices ?? []}>
                  {(choice) => <Text allowFontScaling={false} style={font(17, palette().restingTitle, 2)}>{choice()}</Text>}
                </Each>
                <Each of={data().actions} key={action => action.id}>
                  {(action) => <SceneButton action={action()} reveal />}
                </Each>
              </View>
            </Scroll>
          </If>
          <SceneButton action={data().back} />
        </View>
      </View>
    );
  }

  return (
    <View testID="sports-screen" accessibilityElementsHidden={snapshot().covered ?? false} style={{ flex: 1, minHeight: 0 }}>
      <View accessibilityElementsHidden={Boolean(snapshot().dialog)} style={{
        flex: 1, minHeight: 0, pointerEvents: snapshot().dialog ? "none" : "auto",
      }}>
        <Header />
        <View style={{ flex: 1, minHeight: 0, flexDirection: "row", backgroundColor: palette().window }}>
          <Groups />
          <View style={{ flex: 1, minWidth: 0 }}>
            <If when={snapshot().nextGame}>
              {(next) => <SceneButton action={next()} />}
            </If>
            <If when={snapshot().empty} else={
              <If when={snapshot().guide}>
                {(guide) => <Guide snapshot={guide()} onAction={props.onAction} />}
              </If>
            }>
              {(empty) => <View testID="sports-empty" style={{ padding: dp(24), gap: dp(12), alignItems: "flex-start" }}>
                <Text allowFontScaling={false} style={font(22, palette().bright, 2, true)}>{empty().title}</Text>
                <SceneButton action={empty().refresh} />
              </View>}
            </If>
          </View>
        </View>
      </View>
      <If when={snapshot().dialog}>{(data) => <Dialog data={data} />}</If>
    </View>
  );
}
