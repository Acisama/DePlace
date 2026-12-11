use std::time::SystemTime;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;

use crate::{
    settings::{DataSizeUnit, DateFormat, HourFormat},
    timeline::event::TimeStamp,
};

pub fn format_bytes(bytes: u64, unit: DataSizeUnit) -> String {
    let (size, units): (f64, [&str; 5]) = match unit {
        DataSizeUnit::Bytes => (bytes as f64, ["B", "KB", "MB", "GB", "TB"]),
        DataSizeUnit::Mibibytes => (bytes as f64, ["B", "KiB", "MiB", "GiB", "TiB"]),
        DataSizeUnit::Bits => (bytes as f64 * 8.0, ["b", "Kb", "Mb", "Gb", "Tb"]),
    };

    let mut size = size;
    let mut unit_index = 0;

    while size >= 1024.0 && unit_index < units.len() - 1 {
        size /= 1024.0;
        unit_index += 1;
    }

    if unit_index == 0 {
        format!("{} {}", size as u64, units[unit_index])
    } else {
        format!("{:.2} {}", size, units[unit_index])
    }
}

pub fn format_message_long_date(
    date: TimeStamp,
    timezone: Tz,
    hour_format: HourFormat,
    date_format: DateFormat,
) -> String {
    let hour_str = hour_format.date_format();
    let date_str = date_format.date_format();

    let date = DateTime::<Utc>::from(date.timestamp).with_timezone(&timezone);
    let now = DateTime::<Utc>::from(SystemTime::now()).with_timezone(&timezone);

    match (date.date_naive() - now.date_naive()).num_days() {
        0 => date.format(&format!("Today, {}", hour_str)).to_string(),
        -1 => date.format(&format!("Yesterday, {}", hour_str)).to_string(),
        -6..-1 => date
            .format(&format!("%a {}, {}", date_str, hour_str))
            .to_string(),
        _ => date
            .format(&format!("{}, {}", date_str, hour_str))
            .to_string(),
    }
}

pub fn format_date_divider(date: TimeStamp, timezone: Tz) -> String {
    let now = DateTime::<Utc>::from(SystemTime::now()).with_timezone(&timezone);
    let date = DateTime::<Utc>::from(date.timestamp).with_timezone(&timezone);

    let is_today = date.date_naive() == now.date_naive();
    let is_yesterday = date.date_naive() == (now - chrono::Duration::days(1)).date_naive();
    let is_week_ago = date > now - chrono::Duration::days(7);

    if is_today {
        "Today".to_string()
    } else if is_yesterday {
        "Yesterday".to_string()
    } else {
        date.format(&format!("{}%d %B %Y", if is_week_ago { "%a " } else { "" }))
            .to_string()
    }
}

pub fn format_message_short_date(date: TimeStamp, timezone: Tz, hour_format: HourFormat) -> String {
    let format_str = hour_format.date_format();

    let date = DateTime::<Utc>::from(date.timestamp).with_timezone(&timezone);
    date.format(format_str).to_string()
}

pub fn format_elapsed_time(seconds: u64) -> String {
    let mut seconds = seconds;
    let mut minutes = seconds / 60;
    seconds %= 60;
    let hours = minutes / 60;
    minutes %= 60;

    let mut text = String::new();
    if hours > 0 {
        text.push_str(&format!("{}h", hours));
    }
    if minutes > 0 {
        text.push_str(&format!(
            " {}m",
            if minutes < 10 {
                format!("0{}", minutes)
            } else {
                format!("{}", minutes)
            }
        ));
    }
    text.push_str(&format!(
        " {}s",
        if seconds < 10 {
            format!("0{}", seconds)
        } else {
            format!("{}", seconds)
        }
    ));
    text.trim_start().to_string()
}

/// Formats `seconds` as `H:MM:SS`, `M:SS`, or `SS`, omitting the hours and/or
/// minutes component entirely when it's zero.
pub fn format_elapsed_time_hms(seconds: u64) -> String {
    let mut seconds = seconds;
    let mut minutes = seconds / 60;
    seconds %= 60;
    let hours = minutes / 60;
    minutes %= 60;

    if hours > 0 {
        format!("{}:{:02}:{:02}", hours, minutes, seconds)
    } else if minutes > 0 {
        format!("{}:{:02}", minutes, seconds)
    } else {
        format!("{}", seconds)
    }
}

/// Fits `(w, h)` into `(max_w, max_h)` preserving aspect ratio, then grows the result back up
/// (still preserving aspect ratio) if needed so the width is at least `min_w` - e.g. so an
/// overlaid label has room to fit. If `max_h` doesn't allow reaching `min_w` without exceeding
/// it, `max_h` wins and the result stays narrower than `min_w`.
///
/// `min_h` is enforced as a hard floor instead: it's raised directly rather than by scaling
/// both dimensions together, since it exists purely to keep a label overlay readable, not to
/// preserve aspect ratio -- scaling both together would be a no-op whenever width is already
/// pinned at `max_w` (the common case for wide content).
pub fn fit_dimensions(
    w: f32,
    h: f32,
    max_w: f32,
    max_h: f32,
    min_w: f32,
    min_h: f32,
) -> (f32, f32) {
    if w == 0.0 || h == 0.0 {
        return (max_w, max_h);
    }

    let scale = (max_w / w).min(max_h / h).min(1.0);
    let (mut width, mut height) = (w * scale, h * scale);

    if width < min_w {
        // Capped by max_w/width too, not just max_h/height -- otherwise
        // growing to satisfy min_w can push width past max_w, and the
        // final clamp would then shrink width back down without rescaling
        // height, distorting the aspect ratio.
        let grow = (min_w / width).min(max_w / width).min(max_h / height);
        width *= grow;
        height *= grow;
    }

    height = height.max(min_h).min(max_h);

    (width.min(max_w), height)
}

/// Windows forbids `< > : " / \ | ? *` and control characters in filenames --
/// replace them so a suggested name sourced from outside our control (a
/// sender's own attachment filename, or an mxid baked into `avatar_<id>`)
/// doesn't trip up the save dialog on that platform.
pub fn sanitize_filename(name: &str) -> String {
    let sanitized: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();

    if sanitized.is_empty() {
        "_".to_owned()
    } else {
        sanitized
    }
}

pub fn format_avatar_name(id: &str, size: u32) -> String {
    sanitize_filename(&format!("avatar_{id}_{size}x{size}"))
}

pub fn format_thumbnail_name(filename: &str, width: u32, height: u32) -> String {
    sanitize_filename(&format!("thumbnail_{filename}_{width}x{height}"))
}
