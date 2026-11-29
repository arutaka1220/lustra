use super::super::dates::normalize_date;
use super::super::values::{format_number, parse_exposure, parse_number};
use super::super::XmpValues;
use super::container::check_packet_size;
use quick_xml::XmlVersion;
use quick_xml::{
    escape::unescape,
    events::{BytesStart, Event},
    name::{Namespace, ResolveResult},
    reader::NsReader,
};
use std::io::BufRead;

const MAX_XMP_XML_DEPTH: usize = 64;
const TIFF_NS: &str = "http://ns.adobe.com/tiff/1.0/";
const EXIF_NS: &str = "http://ns.adobe.com/exif/1.0/";
const EXIF_EX_NS: &str = "http://cipa.jp/exif/1.0/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XmpField {
    Make,
    Model,
    Lens,
    FocalLength,
    Aperture,
    ShutterSpeed,
    Iso,
    Date,
}

pub(in crate::metadata) fn parse_xmp_packet(packet: &[u8]) -> Result<XmpValues, String> {
    check_packet_size(packet.len()).map_err(|error| format!("{error:?}"))?;
    if std::str::from_utf8(packet).is_err() {
        return Err("XMP packet is not UTF-8.".to_owned());
    }
    let mut reader = NsReader::from_reader(packet);
    reader.config_mut().check_end_names = true;
    reader.config_mut().trim_text(true);
    reader.resolver_mut().set_max_namespace_bindings(64);
    let mut buffer = Vec::new();
    let mut values = XmpValues::default();
    let mut depth = 0usize;
    let mut active: Option<(XmpField, usize, String)> = None;

    loop {
        match reader
            .read_event_into(&mut buffer)
            .map_err(|error| error.to_string())?
        {
            Event::Start(element) => {
                depth += 1;
                if depth > MAX_XMP_XML_DEPTH {
                    return Err("XMP XML nesting exceeds the size limit.".to_owned());
                }
                extract_attributes(&reader, &element, &mut values)?;
                if active.is_none() {
                    if let Some(field) = resolve_xmp_element(&reader, element.name()) {
                        active = Some((field, depth, String::new()));
                    }
                }
            }
            Event::Empty(element) => extract_attributes(&reader, &element, &mut values)?,
            Event::Text(text) => {
                if let Some((_, _, contents)) = active.as_mut() {
                    let decoded = unescape(text.as_ref()).map_err(|error| error.to_string())?;
                    if contents.len().saturating_add(decoded.len()) > 16 * 1024 {
                        return Err("XMP property value exceeds the size limit.".to_owned());
                    }
                    contents.push_str(&decoded);
                }
            }
            Event::CData(text) => {
                if let Some((_, _, contents)) = active.as_mut() {
                    if contents.len().saturating_add(text.len()) > 16 * 1024 {
                        return Err("XMP property value exceeds the size limit.".to_owned());
                    }
                    contents.push_str(text.as_ref());
                }
            }
            Event::End(_) => {
                if active
                    .as_ref()
                    .is_some_and(|(_, active_depth, _)| *active_depth == depth)
                {
                    if let Some((field, _, contents)) = active.take() {
                        assign_xmp_value(&mut values, field, contents.trim());
                    }
                }
                depth = depth.saturating_sub(1);
            }
            Event::DocType(_) => return Err("XMP document types are not accepted.".to_owned()),
            Event::Eof => {
                if depth != 0 {
                    return Err("XMP packet ended before all elements were closed.".to_owned());
                }
                break;
            }
            _ => {}
        }
        buffer.clear();
    }
    Ok(values)
}

fn extract_attributes(
    reader: &NsReader<impl BufRead>,
    element: &BytesStart<'_>,
    values: &mut XmpValues,
) -> Result<(), String> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        let Some(field) = resolve_xmp_attribute(reader, attribute.key) else {
            continue;
        };
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|error| error.to_string())?;
        assign_xmp_value(values, field, value.trim());
    }
    Ok(())
}

fn resolve_xmp_element<R: BufRead>(
    reader: &NsReader<R>,
    name: quick_xml::name::QName<'_>,
) -> Option<XmpField> {
    let (namespace, local) = reader.resolver().resolve_element(name);
    let ResolveResult::Bound(Namespace(uri)) = namespace else {
        return None;
    };
    xmp_field(uri, local.as_ref())
}

fn resolve_xmp_attribute<R: BufRead>(
    reader: &NsReader<R>,
    name: quick_xml::name::QName<'_>,
) -> Option<XmpField> {
    let (namespace, local) = reader.resolver().resolve_attribute(name);
    let ResolveResult::Bound(Namespace(uri)) = namespace else {
        return None;
    };
    xmp_field(uri, local.as_ref())
}

fn xmp_field(namespace: &str, local: &str) -> Option<XmpField> {
    match (namespace, local) {
        (TIFF_NS, "Make") => Some(XmpField::Make),
        (TIFF_NS, "Model") => Some(XmpField::Model),
        (EXIF_EX_NS, "LensModel") => Some(XmpField::Lens),
        (EXIF_NS, "FocalLength") => Some(XmpField::FocalLength),
        (EXIF_NS, "FNumber") => Some(XmpField::Aperture),
        (EXIF_NS, "ExposureTime") => Some(XmpField::ShutterSpeed),
        (
            EXIF_NS,
            "ISOSpeedRatings" | "PhotographicSensitivity" | "RecommendedExposureIndex" | "ISO",
        ) => Some(XmpField::Iso),
        (EXIF_NS, "DateTimeOriginal") => Some(XmpField::Date),
        _ => None,
    }
}

fn assign_xmp_value(values: &mut XmpValues, field: XmpField, raw: &str) {
    let raw = raw.trim();
    if raw.is_empty() {
        return;
    }
    let value = match field {
        XmpField::FocalLength | XmpField::Aperture | XmpField::Iso => {
            parse_number(raw.as_bytes()).map(format_number)
        }
        XmpField::ShutterSpeed => parse_exposure(raw),
        XmpField::Date => normalize_date(raw, None, None),
        _ => Some(raw.to_owned()),
    };
    let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
        return;
    };
    let target = &mut values.0;
    let slot = match field {
        XmpField::Make => &mut target.make,
        XmpField::Model => &mut target.model,
        XmpField::Lens => &mut target.lens,
        XmpField::FocalLength => &mut target.focal_length,
        XmpField::Aperture => &mut target.aperture,
        XmpField::ShutterSpeed => &mut target.shutter_speed,
        XmpField::Iso => &mut target.iso,
        XmpField::Date => &mut target.date,
    };
    if slot.is_none() {
        *slot = Some(value);
    }
}

pub(in crate::metadata) fn merge_xmp_values(target: &mut XmpValues, incoming: XmpValues) {
    let target = &mut target.0;
    let incoming = incoming.0;
    macro_rules! keep_first {
        ($field:ident) => {
            if target.$field.is_none() {
                target.$field = incoming.$field;
            }
        };
    }
    keep_first!(make);
    keep_first!(model);
    keep_first!(lens);
    keep_first!(focal_length);
    keep_first!(aperture);
    keep_first!(shutter_speed);
    keep_first!(iso);
    keep_first!(date);
}
