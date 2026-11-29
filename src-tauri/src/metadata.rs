use exif::Reader;
use serde::Serialize;
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

mod dates;
mod values;
mod xmp;

use values::{format_number, parse_exposure, parse_number};
use xmp::{merge_xmp_values, parse_xmp_packet, XmpExtraction, XmpExtractionError};

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PhotoMetadata {
    camera: Option<String>,
    lens: Option<String>,
    focal_length: Option<String>,
    date: Option<String>,
    aperture: Option<String>,
    shutter_speed: Option<String>,
    iso: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MetadataReadStatus {
    Complete,
    Partial,
    Missing,
    ParseError,
    FileError,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MetadataReadResult {
    pub(crate) metadata: PhotoMetadata,
    pub(crate) status: MetadataReadStatus,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) diagnostics: Vec<String>,
}

impl MetadataReadResult {
    fn new(metadata: PhotoMetadata, status: MetadataReadStatus, diagnostics: Vec<String>) -> Self {
        Self {
            metadata,
            status,
            diagnostics,
        }
    }

    fn file_error(message: impl Into<String>) -> Self {
        Self::new(
            PhotoMetadata::default(),
            MetadataReadStatus::FileError,
            vec![message.into()],
        )
    }
}

#[derive(Debug, Default, Clone)]
struct SourceValues {
    make: Option<String>,
    model: Option<String>,
    lens: Option<String>,
    focal_length: Option<String>,
    aperture: Option<String>,
    shutter_speed: Option<String>,
    iso: Option<String>,
    date: Option<String>,
    subsecond: Option<String>,
    offset: Option<String>,
}

#[derive(Debug, Default, Clone)]
struct XmpValues(SourceValues);

pub(crate) fn read_photo_metadata_file(path: &Path) -> MetadataReadResult {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) => {
            return MetadataReadResult::file_error(format!("Could not open source: {error}"))
        }
    };
    parse_container(&mut file)
}

fn parse_container<R: Read + Seek>(reader: &mut R) -> MetadataReadResult {
    let mut diagnostics = Vec::new();
    let mut has_parse_error = false;

    if let Err(error) = reader.seek(SeekFrom::Start(0)) {
        return MetadataReadResult::file_error(format!("Could not seek source: {error}"));
    }
    let exif_result = {
        let mut buffered = BufReader::new(&mut *reader);
        Reader::new()
            .continue_on_error(true)
            .read_from_container(&mut buffered)
    };
    let exif = match exif_result {
        Ok(exif) => Some(exif),
        Err(error) => match error.distill_partial_result(|errors| {
            has_parse_error = true;
            diagnostics.extend(
                errors
                    .into_iter()
                    .map(|error| format!("EXIF field: {error}")),
            );
        }) {
            Ok(exif) => Some(exif),
            Err(exif::Error::NotFound(_)) => None,
            Err(exif::Error::Io(error)) => {
                return MetadataReadResult::file_error(format!("Could not read source: {error}"));
            }
            Err(error) => {
                has_parse_error = true;
                diagnostics.push(format!("EXIF parse: {error}"));
                None
            }
        },
    };

    if let Err(error) = reader.seek(SeekFrom::Start(0)) {
        return MetadataReadResult::file_error(format!("Could not seek source: {error}"));
    }
    let extraction = match xmp::extract_xmp_packets(reader) {
        Ok(extraction) => extraction,
        Err(XmpExtractionError::Io(error))
            if !matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData
            ) =>
        {
            return MetadataReadResult::file_error(format!("Could not read source: {error}"));
        }
        Err(XmpExtractionError::Io(error)) => {
            has_parse_error = true;
            diagnostics.push(format!("Container parse: {error}"));
            XmpExtraction::default()
        }
        Err(XmpExtractionError::Malformed(error)) => {
            has_parse_error = true;
            diagnostics.push(format!("XMP extraction: {error}"));
            XmpExtraction::default()
        }
    };
    diagnostics.extend(extraction.warnings);

    let mut xmp = XmpValues::default();
    let mut has_valid_xmp_packet = false;
    for (index, packet) in extraction.packets.iter().enumerate() {
        match parse_xmp_packet(packet) {
            Ok(parsed) => {
                has_valid_xmp_packet = true;
                merge_xmp_values(&mut xmp, parsed);
            }
            Err(error) => {
                has_parse_error = true;
                diagnostics.push(format!("XMP packet {} parse: {error}", index + 1));
            }
        }
    }

    let exif_values = exif.as_ref().map(values::exif_values).unwrap_or_default();
    let metadata = merge_metadata(&exif_values, &xmp.0, &mut diagnostics);
    let metadata_present = exif.is_some() || has_valid_xmp_packet;
    let required_complete = [
        metadata.camera.as_ref(),
        metadata.lens.as_ref(),
        metadata.focal_length.as_ref(),
        metadata.date.as_ref(),
        metadata.aperture.as_ref(),
        metadata.iso.as_ref(),
    ]
    .into_iter()
    .all(|value| value.is_some());

    let status = if has_parse_error {
        MetadataReadStatus::ParseError
    } else if !metadata_present {
        MetadataReadStatus::Missing
    } else if required_complete {
        MetadataReadStatus::Complete
    } else {
        MetadataReadStatus::Partial
    };

    #[cfg(debug_assertions)]
    for diagnostic in &diagnostics {
        eprintln!("[Lustra metadata] {diagnostic}");
    }

    MetadataReadResult::new(metadata, status, diagnostics)
}

fn merge_metadata(
    exif: &SourceValues,
    xmp: &SourceValues,
    diagnostics: &mut Vec<String>,
) -> PhotoMetadata {
    let make = choose_value("cameraMake", &exif.make, &xmp.make, diagnostics);
    let model = choose_value("cameraModel", &exif.model, &xmp.model, diagnostics);
    let camera = combine_camera(make, model);
    let lens = choose_value("lensModel", &exif.lens, &xmp.lens, diagnostics);

    let focal = choose_value(
        "focalLength",
        &exif.focal_length,
        &xmp.focal_length,
        diagnostics,
    )
    .and_then(|value| parse_number(value.as_bytes()))
    .map(|value| format!("{value:.1} mm"));
    let aperture = choose_value("fNumber", &exif.aperture, &xmp.aperture, diagnostics)
        .and_then(|value| parse_number(value.as_bytes()))
        .map(|value| format!("f/{}", format_number(value)));
    let shutter_speed = choose_value(
        "exposureTime",
        &exif.shutter_speed,
        &xmp.shutter_speed,
        diagnostics,
    )
    .and_then(|value| parse_exposure(&value));
    let iso = choose_value("iso", &exif.iso, &xmp.iso, diagnostics)
        .and_then(|value| parse_number(value.as_bytes()))
        .map(format_number);
    let date = choose_date(exif, xmp, diagnostics);

    PhotoMetadata {
        camera,
        lens,
        focal_length: focal,
        date,
        aperture,
        shutter_speed,
        iso,
    }
}

fn choose_value(
    field: &str,
    exif: &Option<String>,
    xmp: &Option<String>,
    diagnostics: &mut Vec<String>,
) -> Option<String> {
    let exif = nonempty(exif.as_deref());
    let xmp = nonempty(xmp.as_deref());
    if let (Some(exif), Some(xmp)) = (exif, xmp) {
        if !exif.eq_ignore_ascii_case(xmp) {
            diagnostics.push(format!(
                "EXIF and XMP differ for {field}; EXIF was selected."
            ));
            #[cfg(debug_assertions)]
            eprintln!("[Lustra metadata] {field}: EXIF={exif:?}; XMP={xmp:?}; selected={exif:?}");
        }
    }
    exif.or(xmp).map(str::to_owned)
}

fn choose_date(
    exif: &SourceValues,
    xmp: &SourceValues,
    diagnostics: &mut Vec<String>,
) -> Option<String> {
    let exif_date = exif.date.as_deref().and_then(|date| {
        dates::normalize_date(date, exif.subsecond.as_deref(), exif.offset.as_deref())
    });
    let xmp_date = xmp
        .date
        .as_deref()
        .and_then(|date| dates::normalize_date(date, None, None));
    if let (Some(exif_value), Some(xmp_value)) = (&exif_date, &xmp_date) {
        if !dates::date_values_equivalent(exif_value, xmp_value) {
            diagnostics.push("EXIF and XMP differ for captureDate; EXIF was selected.".to_owned());
            #[cfg(debug_assertions)]
            eprintln!("[Lustra metadata] captureDate: EXIF={exif_value:?}; XMP={xmp_value:?}; selected={exif_value:?}");
        }
    }
    match (exif_date, xmp_date) {
        (Some(mut exif_value), Some(xmp_value)) => {
            // EXIF remains authoritative for the date and time. When the EXIF
            // timestamp omits precision or an offset, retain those components
            // from an equivalent XMP timestamp instead of discarding them.
            if dates::same_date_and_time(&exif_value, &xmp_value) {
                let (exif_base, exif_fraction, exif_zone) = dates::split_timestamp(&exif_value);
                let (_, xmp_fraction, xmp_zone) = dates::split_timestamp(&xmp_value);
                if exif_fraction.is_none() || exif_zone.is_none() {
                    let fraction = exif_fraction
                        .or(xmp_fraction)
                        .map(|value| format!(".{value}"))
                        .unwrap_or_default();
                    let zone = exif_zone.or(xmp_zone).unwrap_or_default();
                    exif_value = format!("{exif_base}{fraction}{zone}");
                }
            }
            Some(exif_value)
        }
        (Some(exif_value), None) => Some(exif_value),
        (None, Some(xmp_value)) => Some(xmp_value),
        (None, None) => None,
    }
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn combine_camera(make: Option<String>, model: Option<String>) -> Option<String> {
    let make = make.and_then(|value| nonempty(Some(&value)).map(str::to_owned));
    let model = model.and_then(|value| nonempty(Some(&value)).map(str::to_owned));
    match (make, model) {
        (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => {
            Some(model)
        }
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (Some(make), None) => Some(make),
        (None, model) => model,
    }
}

#[cfg(test)]
#[path = "metadata/tests.rs"]
mod tests;
