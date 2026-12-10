import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { App, SportsUi } from "iptv-rs/native";
import { SportsScene } from "./sports-ui/SportsScene";

const scene = await SportsUi.scene();

mount(() => (
    <>
        {/* Patina's Rust root creates and owns the desktop windows. */}
        <Window id="patina-scene-host" open={false} />
        <App sportsSceneTsx>
            <SportsScene snapshot={scene()} onAction={SportsUi.sceneAction} />
        </App>
    </>
));
