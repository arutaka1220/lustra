#[derive(Debug, PartialEq, Eq)]
struct DateParts {
    base: String,
    fraction: Option<String>,
    zone: Option<String>,
}

pub(super) fn normalize_date(
    value: &str,
    subsecond: Option<&str>,
    offset: Option<&str>,
) -> Option<String> {
    let mut parts = parse_date_parts(value)?;
    if parts.fraction.is_none() {
        parts.fraction = subsecond
            .map(normalize_subsecond)
            .filter(|value| !value.is_empty());
    }
    if parts.zone.is_none() {
        parts.zone = offset.and_then(normalize_timezone);
    }
    Some(format_date_parts(&parts))
}

fn parse_date_parts(value: &str) -> Option<DateParts> {
    let value = value.trim().trim_matches('\0');
    let (date, time_and_zone) = value.split_once('T').or_else(|| value.split_once(' '))?;
    let date = date.trim();
    let mut date_parts = date.split([':', '-']);
    let year = date_parts.next()?.parse::<u32>().ok()?;
    let month = date_parts.next()?.parse::<u32>().ok()?;
    let day = date_parts.next()?.parse::<u32>().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (time, zone) = split_zone(time_and_zone.trim());
    let (time, fraction) = match time.split_once('.') {
        Some((time, fraction)) => {
            let fraction = normalize_subsecond(fraction);
            (time, (!fraction.is_empty()).then_some(fraction))
        }
        None => (time, None),
    };
    let mut time_parts = time.split(':');
    let hour = time_parts.next()?.parse::<u32>().ok()?;
    let minute = time_parts.next()?.parse::<u32>().ok()?;
    let second = time_parts.next()?.parse::<u32>().ok()?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let base = format!("{year:04}:{month:02}:{day:02} {hour:02}:{minute:02}:{second:02}");
    Some(DateParts {
        base,
        fraction,
        zone,
    })
}

fn split_zone(value: &str) -> (&str, Option<String>) {
    if let Some(without_z) = value.strip_suffix(['Z', 'z']) {
        return (without_z, Some(value[without_z.len()..].to_owned()));
    }
    if let Some(index) = value
        .char_indices()
        .rev()
        .find_map(|(index, ch)| ((ch == '+' || ch == '-') && index > 0).then_some(index))
    {
        let zone = &value[index..];
        if normalize_timezone(zone).is_some() {
            return (&value[..index], Some(zone.to_owned()));
        }
    }
    (value, None)
}

fn normalize_subsecond(value: &str) -> String {
    let value = value.trim().trim_start_matches('.');
    let digits = value
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>();
    digits
}

fn normalize_timezone(value: &str) -> Option<String> {
    let value = value.trim();
    if matches!(value, "Z" | "z") {
        return Some(value.to_owned());
    }
    let bytes = value.as_bytes();
    if bytes.len() != 6
        || !matches!(bytes[0], b'+' | b'-')
        || bytes[3] != b':'
        || !bytes[1..3].iter().all(u8::is_ascii_digit)
        || !bytes[4..6].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let hours = value[1..3].parse::<u8>().ok()?;
    let minutes = value[4..6].parse::<u8>().ok()?;
    (hours <= 23 && minutes <= 59).then_some(value.to_owned())
}

fn format_date_parts(parts: &DateParts) -> String {
    format!(
        "{}{}{}",
        parts.base,
        parts
            .fraction
            .as_ref()
            .map(|value| format!(".{value}"))
            .unwrap_or_default(),
        parts.zone.as_deref().unwrap_or_default()
    )
}

pub(super) fn split_timestamp(value: &str) -> (String, Option<String>, Option<String>) {
    match parse_date_parts(value) {
        Some(parts) => (parts.base, parts.fraction, parts.zone),
        None => (value.to_owned(), None, None),
    }
}

pub(super) fn same_date_and_time(first: &str, second: &str) -> bool {
    let first = split_timestamp(first);
    let second = split_timestamp(second);
    first.0 == second.0
}

pub(super) fn date_values_equivalent(first: &str, second: &str) -> bool {
    let first = split_timestamp(first);
    let second = split_timestamp(second);
    first.0 == second.0
        && first.1.as_deref().unwrap_or("") == second.1.as_deref().unwrap_or("")
        && first.2.as_deref().unwrap_or("") == second.2.as_deref().unwrap_or("")
}
