use super::SourceValues;
use exif::{In, Tag, Value};

pub(super) fn exif_values(exif: &exif::Exif) -> SourceValues {
    let make = field_text(exif, Tag::Make);
    let model = field_text(exif, Tag::Model);
    SourceValues {
        make,
        model,
        lens: field_text(exif, Tag::LensModel),
        focal_length: field_number(exif, Tag::FocalLength),
        aperture: field_number(exif, Tag::FNumber),
        shutter_speed: field_exposure(exif, Tag::ExposureTime),
        iso: field_number(exif, Tag::PhotographicSensitivity)
            .or_else(|| field_number(exif, Tag::RecommendedExposureIndex)),
        date: field_text(exif, Tag::DateTimeOriginal),
        subsecond: field_text(exif, Tag::SubSecTimeOriginal),
        offset: field_text(exif, Tag::OffsetTimeOriginal),
    }
}

fn field_text(exif: &exif::Exif, tag: Tag) -> Option<String> {
    exif.get_field(tag, In::PRIMARY)
        .and_then(|field| match &field.value {
            Value::Ascii(values) => values.first().map(|value| {
                String::from_utf8_lossy(value)
                    .trim_matches(|character: char| character.is_whitespace() || character == '\0')
                    .to_owned()
            }),
            _ => Some(field.display_value().to_string().trim().to_owned()),
        })
        .filter(|value| !value.is_empty())
}

fn field_number(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let value = exif.get_field(tag, In::PRIMARY)?.value.clone();
    number_from_exif_value(&value)
}

fn number_from_exif_value(value: &Value) -> Option<String> {
    let number = match value {
        Value::Rational(values) => values.first()?.to_f64(),
        Value::SRational(values) => values.first()?.to_f64(),
        Value::Short(values) => *values.first()? as f64,
        Value::Long(values) => *values.first()? as f64,
        Value::Byte(values) => *values.first()? as f64,
        Value::SShort(values) => *values.first()? as f64,
        Value::SLong(values) => *values.first()? as f64,
        Value::Ascii(values) => parse_number(values.first()?.as_slice())?,
        _ => return None,
    };
    Some(format_number(number))
}

fn field_exposure(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    match &field.value {
        Value::Rational(values) => {
            let rational = values.first()?;
            if rational.denom == 0 {
                return None;
            }
            let value = rational.to_f64();
            Some(format_exposure(value, rational.num, rational.denom))
        }
        _ => parse_exposure(&field.value.display_as(tag).to_string()),
    }
}

fn format_exposure(value: f64, numerator: u32, denominator: u32) -> String {
    let amount = if numerator == 1 {
        format!("1/{denominator}")
    } else if value > 0.0 && value < 0.5 {
        format!("1/{}", (1.0 / value).round() as u32)
    } else {
        format_number(value)
    };
    format!("{amount} s")
}

pub(super) fn parse_exposure(value: &str) -> Option<String> {
    let value = value.trim().trim_end_matches(" s").trim();
    if let Some((numerator, denominator)) = value.split_once('/') {
        let numerator = numerator.trim().parse::<u32>().ok()?;
        let denominator = denominator.trim().parse::<u32>().ok()?;
        if denominator == 0 {
            return None;
        }
        return Some(format!("{numerator}/{denominator} s"));
    }
    let number = parse_number(value.as_bytes())?;
    Some(format!("{} s", format_number(number)))
}

pub(super) fn parse_number(value: &[u8]) -> Option<f64> {
    let value = std::str::from_utf8(value).ok()?.trim();
    let value = value
        .trim_end_matches("mm")
        .trim_end_matches('s')
        .trim_end_matches('f')
        .trim();
    let number = if let Some((numerator, denominator)) = value.split_once('/') {
        let numerator = numerator.trim().parse::<f64>().ok()?;
        let denominator = denominator.trim().parse::<f64>().ok()?;
        if denominator == 0.0 {
            return None;
        }
        numerator / denominator
    } else {
        value.split([',', ' ']).next()?.trim().parse::<f64>().ok()?
    };
    number.is_finite().then_some(number)
}

pub(super) fn format_number(value: f64) -> String {
    let rounded = format!("{value:.6}");
    rounded
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
