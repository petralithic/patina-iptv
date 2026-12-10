//! A local guide with consecutive games on separate channels.

use std::fmt::Write as _;

/// Three generated stations and their current/upcoming guide for native Sports tests.
pub fn generated_sports_guide(now: i64) -> String {
    let now = now.div_euclid(60) * 60;
    let mut xml = String::from("<tv>");
    for (id, name) in [("a", "Local A"), ("b", "Local B"), ("c", "Local C")] {
        write!(
            xml,
            "<channel id=\"{id}\"><display-name>{name}</display-name></channel>"
        )
        .expect("writing generated XML into a String");
    }
    for (id, start, end, title, category) in [
        ("a", now - 1_800, now + 3_600, "Generated live", "News"),
        (
            "b",
            now - 1_800,
            now + 3_600,
            "Northport vs Lake City",
            "NBA",
        ),
        ("c", now + 3_600, now + 9_000, "Northport vs Summit", "NBA"),
        (
            "c",
            now + 10_800,
            now + 16_200,
            "Northport vs Bayview replay",
            "NBA",
        ),
    ] {
        let start = iptv_epg::format_xmltv_time(start);
        let end = iptv_epg::format_xmltv_time(end);
        let live = if category == "NBA" && !title.ends_with("replay") {
            "<live/>"
        } else {
            ""
        };
        write!(
            xml,
            "<programme channel=\"{id}\" start=\"{start}\" stop=\"{end}\">\
             <title>{title}</title><category>{category}</category>{live}</programme>"
        )
        .expect("writing generated XML into a String");
    }
    xml.push_str("</tv>");
    xml
}
