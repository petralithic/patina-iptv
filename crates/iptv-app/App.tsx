import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { App, SportsUi } from "iptv-rs/native";
import { Guide } from "./sports-ui/Guide";

const guide = await SportsUi.guide();

mount(() => (
    <>
        {/* Patina's Rust root creates and owns the desktop windows. */}
        <Window id="patina-scene-host" open={false} />
        <App sportsGuideTsx>
            <Guide snapshot={guide()} onAction={SportsUi.action} />
        </App>
    </>
));
