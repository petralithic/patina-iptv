import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { App } from "iptv-rs/native";

mount(() => (
    <>
        {/* Patina's Rust root creates and owns the desktop windows. */}
        <Window id="patina-scene-host" open={false} />
        <App />
    </>
));
