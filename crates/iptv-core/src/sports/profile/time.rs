use chrono::{FixedOffset, NaiveDate, NaiveTime};

pub(super) fn kickoff(date: &str, time: &str, zone: &str) -> Option<i64> {
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let time = ["%H:%M:%S", "%H:%M", "%I:%M:%S %p", "%I:%M %p"]
        .into_iter()
        .find_map(|format| NaiveTime::parse_from_str(time, format).ok())?;
    let offset = match zone {
        "UTC" | "GMT" | "Z" => FixedOffset::east_opt(0),
        "EST" => FixedOffset::west_opt(5 * 3600),
        "EDT" => FixedOffset::west_opt(4 * 3600),
        zone => numeric_offset(zone),
    }?;

    Some(
        date.and_time(time)
            .and_local_timezone(offset)
            .single()?
            .timestamp(),
    )
}

fn numeric_offset(zone: &str) -> Option<FixedOffset> {
    let (sign, hours, minutes) = match zone.as_bytes() {
        [sign, h1, h2, b':', m1, m2] | [sign, h1, h2, m1, m2] => (*sign, [*h1, *h2], [*m1, *m2]),
        _ => return None,
    };
    let decimal = |pair: [u8; 2]| {
        if !pair.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(i32::from(pair[0] - b'0') * 10 + i32::from(pair[1] - b'0'))
    };
    let minutes = decimal(minutes)?;
    if minutes >= 60 {
        return None;
    }
    let seconds = decimal(hours)? * 3600 + minutes * 60;
    if seconds > 14 * 3600 {
        return None;
    }
    match sign {
        b'+' => FixedOffset::east_opt(seconds),
        b'-' if seconds != 0 => FixedOffset::west_opt(seconds),
        _ => None,
    }
}
