use super::xmp::{JPEG_XMP_HEADER, PNG_XMP_KEYWORD};
use super::*;
use exif::{experimental::Writer, Field, In, Rational, Tag, Value};
use std::io::Cursor;

const XMP_FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/dsc_8575.xmp");

fn parse_bytes(bytes: &[u8]) -> MetadataReadResult {
    parse_container(&mut Cursor::new(bytes))
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::new();
    chunk.extend((data.len() as u32).to_be_bytes());
    chunk.extend(kind);
    chunk.extend(data);
    let crc = crc32fast::hash(&chunk[4..]);
    chunk.extend(crc.to_be_bytes());
    chunk
}

fn png_with_exif(exif: &[u8]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    bytes.extend(png_chunk(b"IHDR", &ihdr));
    bytes.extend(png_chunk(b"eXIf", exif));
    bytes.extend(png_chunk(b"IDAT", &[0, 0, 0, 0]));
    bytes.extend(png_chunk(b"IEND", &[]));
    bytes
}

fn png_with_itxt(xmp: &[u8], compressed: bool) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend(1u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    bytes.extend(png_chunk(b"IHDR", &ihdr));

    let mut itxt = PNG_XMP_KEYWORD.to_vec();
    itxt.push(0);
    itxt.push(u8::from(compressed));
    itxt.push(0);
    itxt.extend([0, 0]);
    if compressed {
        use flate2::{write::ZlibEncoder, Compression};
        use std::io::Write;
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(xmp).unwrap();
        itxt.extend(encoder.finish().unwrap());
    } else {
        itxt.extend(xmp);
    }
    bytes.extend(png_chunk(b"iTXt", &itxt));
    bytes.extend(png_chunk(b"IDAT", &[0, 0, 0, 0]));
    bytes.extend(png_chunk(b"IEND", &[]));
    bytes
}

fn jpeg_segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut segment = vec![0xff, marker];
    segment.extend(((payload.len() + 2) as u16).to_be_bytes());
    segment.extend(payload);
    segment
}

fn jpeg_with_xmp(xmp: &[u8], exif: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8];
    if let Some(exif) = exif {
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend(exif);
        bytes.extend(jpeg_segment(0xe1, &payload));
    }
    let mut payload = JPEG_XMP_HEADER.to_vec();
    payload.extend(xmp);
    bytes.extend(jpeg_segment(0xe1, &payload));
    bytes.extend([0xff, 0xd9]);
    bytes
}

fn webp_with_xmp(xmp: &[u8]) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    body.extend(b"XMP ");
    body.extend((xmp.len() as u32).to_le_bytes());
    body.extend(xmp);
    if xmp.len() % 2 == 1 {
        body.push(0);
    }
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(body);
    bytes
}

fn webp_with_exif(exif: &[u8]) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    body.extend(b"EXIF");
    body.extend((exif.len() as u32).to_le_bytes());
    body.extend(exif);
    if exif.len() % 2 == 1 {
        body.push(0);
    }
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(body);
    bytes
}

fn make_exif(fields: &[Field]) -> Vec<u8> {
    let mut writer = Writer::new();
    for field in fields {
        writer.push_field(field);
    }
    let mut output = Cursor::new(Vec::new());
    writer.write(&mut output, false).unwrap();
    output.into_inner()
}

fn ascii_field(tag: Tag, value: &str) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![value.as_bytes().to_vec()]),
    }
}

fn rational_field(tag: Tag, numerator: u32, denominator: u32) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Rational(vec![Rational {
            num: numerator,
            denom: denominator,
        }]),
    }
}

#[test]
fn reads_provided_nikon_xmp_values_from_png_itxt() {
    let result = parse_bytes(&png_with_itxt(XMP_FIXTURE, false));
    assert_eq!(result.status, MetadataReadStatus::Complete);
    assert_eq!(
        result.metadata.camera.as_deref(),
        Some("NIKON CORPORATION NIKON Z 6_2")
    );
    assert_eq!(
        result.metadata.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/4 S")
    );
    assert_eq!(result.metadata.focal_length.as_deref(), Some("46.0 mm"));
    assert_eq!(result.metadata.aperture.as_deref(), Some("f/6.3"));
    assert_eq!(result.metadata.iso.as_deref(), Some("51200"));
    assert_eq!(
        result.metadata.date.as_deref(),
        Some("2026:11:07 14:19:45.90+09:00")
    );
}

#[test]
fn reads_the_repository_png_and_jpeg_metadata_samples() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let jpeg = read_photo_metadata_file(&root.join("test_exif_01.jpg"));
    let png = read_photo_metadata_file(&root.join("test_exif_02.png"));
    for result in [jpeg, png] {
        assert_eq!(
            result.metadata.camera.as_deref(),
            Some("NIKON CORPORATION NIKON Z 6_2")
        );
        assert_eq!(
            result.metadata.lens.as_deref(),
            Some("NIKKOR Z 24-70mm f/4 S")
        );
        assert_eq!(result.metadata.iso.as_deref(), Some("51200"));
        assert_eq!(
            result.metadata.date.as_deref(),
            Some("2026:11:07 14:19:45.90+09:00")
        );
    }
}

#[test]
fn reads_png_exif_chunk() {
    let fields = [
        ascii_field(Tag::Make, "NIKON CORPORATION"),
        ascii_field(Tag::Model, "NIKON Z 6_2"),
        ascii_field(Tag::LensModel, "NIKKOR Z 24-70mm f/4 S"),
    ];
    let result = parse_bytes(&png_with_exif(&make_exif(&fields)));
    assert_eq!(
        result.metadata.camera.as_deref(),
        Some("NIKON CORPORATION NIKON Z 6_2")
    );
    assert_eq!(
        result.metadata.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/4 S")
    );
}

#[test]
fn reads_webp_exif_chunk() {
    let fields = [
        ascii_field(Tag::Make, "NIKON CORPORATION"),
        ascii_field(Tag::Model, "NIKON Z 6_2"),
        ascii_field(Tag::LensModel, "NIKKOR Z 24-70mm f/4 S"),
    ];
    let result = parse_bytes(&webp_with_exif(&make_exif(&fields)));
    assert_eq!(
        result.metadata.camera.as_deref(),
        Some("NIKON CORPORATION NIKON Z 6_2")
    );
    assert_eq!(
        result.metadata.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/4 S")
    );
}

#[test]
fn reads_compressed_png_itxt_xmp() {
    let result = parse_bytes(&png_with_itxt(XMP_FIXTURE, true));
    assert_eq!(result.status, MetadataReadStatus::Complete);
    assert_eq!(result.metadata.iso.as_deref(), Some("51200"));
}

#[test]
fn reads_xmp_by_namespace_uri_when_prefixes_change() {
    let xml = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:cam="http://ns.adobe.com/tiff/1.0/" xmlns:opt="http://cipa.jp/exif/1.0/" xmlns:shot="http://ns.adobe.com/exif/1.0/" cam:Make="NIKON CORPORATION" cam:Model="NIKON Z 6_2" opt:LensModel="NIKKOR Z 24-70mm f/4 S" shot:FocalLength="46/1" shot:FNumber="63/10" shot:ISOSpeedRatings="51200" shot:DateTimeOriginal="2026:11:07 14:19:45.90+09:00"/></rdf:RDF></x:xmpmeta>"#;
    let result = parse_bytes(&png_with_itxt(xml, false));
    assert_eq!(
        result.metadata.camera.as_deref(),
        Some("NIKON CORPORATION NIKON Z 6_2")
    );
    assert_eq!(
        result.metadata.date.as_deref(),
        Some("2026:11:07 14:19:45.90+09:00")
    );
}

#[test]
fn reads_jpeg_app1_xmp_and_merges_with_exif_per_field() {
    let fields = [
        ascii_field(Tag::Make, "NIKON CORPORATION"),
        ascii_field(Tag::Model, "NIKON Z 6_2"),
        rational_field(Tag::FocalLength, 46, 1),
        rational_field(Tag::FNumber, 63, 10),
        rational_field(Tag::PhotographicSensitivity, 51200, 1),
        ascii_field(Tag::DateTimeOriginal, "2026:11:07 14:19:45"),
        ascii_field(Tag::SubSecTimeOriginal, "90"),
        ascii_field(Tag::OffsetTimeOriginal, "+09:00"),
    ];
    let exif = make_exif(&fields);
    let result = parse_bytes(&jpeg_with_xmp(XMP_FIXTURE, Some(&exif)));
    assert_eq!(result.status, MetadataReadStatus::Complete);
    assert_eq!(
        result.metadata.camera.as_deref(),
        Some("NIKON CORPORATION NIKON Z 6_2")
    );
    assert_eq!(
        result.metadata.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/4 S")
    );
    assert_eq!(result.metadata.focal_length.as_deref(), Some("46.0 mm"));
    assert_eq!(result.metadata.aperture.as_deref(), Some("f/6.3"));
    assert_eq!(result.metadata.iso.as_deref(), Some("51200"));
    assert_eq!(
        result.metadata.date.as_deref(),
        Some("2026:11:07 14:19:45.90+09:00")
    );
}

#[test]
fn reads_webp_xmp_chunk() {
    let result = parse_bytes(&webp_with_xmp(XMP_FIXTURE));
    assert_eq!(result.status, MetadataReadStatus::Complete);
    assert_eq!(
        result.metadata.lens.as_deref(),
        Some("NIKKOR Z 24-70mm f/4 S")
    );
}

#[test]
fn preserves_exif_priority_when_sources_conflict() {
    let fields = [
        ascii_field(Tag::Make, "NIKON"),
        ascii_field(Tag::Model, "Z 6_2"),
    ];
    let result = parse_bytes(&jpeg_with_xmp(XMP_FIXTURE, Some(&make_exif(&fields))));
    assert_eq!(result.metadata.camera.as_deref(), Some("NIKON Z 6_2"));
    assert!(result
        .diagnostics
        .iter()
        .any(|message| message.contains("cameraMake")));
}

#[test]
fn distinguishes_missing_metadata_partial_metadata_and_parse_failure() {
    let empty_png = {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = vec![0; 13];
        ihdr[..4].copy_from_slice(&1u32.to_be_bytes());
        ihdr[4..8].copy_from_slice(&1u32.to_be_bytes());
        ihdr[8] = 8;
        bytes.extend(png_chunk(b"IHDR", &ihdr));
        bytes.extend(png_chunk(b"IEND", &[]));
        bytes
    };
    assert_eq!(parse_bytes(&empty_png).status, MetadataReadStatus::Missing);
    let present_without_requested_fields = parse_bytes(&png_with_itxt(
            br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>"#,
            false,
        ));
    assert_eq!(
        present_without_requested_fields.status,
        MetadataReadStatus::Partial
    );
    let partial = parse_bytes(&png_with_itxt(
            br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:tiff="http://ns.adobe.com/tiff/1.0/" tiff:Make="NIKON"/></rdf:RDF></x:xmpmeta>"#,
            false,
        ));
    assert_eq!(partial.status, MetadataReadStatus::Partial);
    let malformed = parse_bytes(&png_with_itxt(b"<x:xmpmeta><broken>", false));
    assert_eq!(malformed.status, MetadataReadStatus::ParseError);
}

#[test]
fn distinguishes_source_file_read_failure() {
    let path = std::env::temp_dir().join(format!(
        "lustra-metadata-missing-{}.jpg",
        std::process::id()
    ));
    let result = read_photo_metadata_file(&path);
    assert_eq!(result.status, MetadataReadStatus::FileError);
}

#[test]
fn keeps_valid_exif_if_xmp_packet_is_malformed() {
    let fields = [
        ascii_field(Tag::Make, "NIKON CORPORATION"),
        ascii_field(Tag::Model, "NIKON Z 6_2"),
    ];
    let exif = make_exif(&fields);
    let result = parse_bytes(&jpeg_with_xmp(b"<broken", Some(&exif)));
    assert_eq!(result.status, MetadataReadStatus::ParseError);
    assert_eq!(
        result.metadata.camera.as_deref(),
        Some("NIKON CORPORATION NIKON Z 6_2")
    );
}

#[test]
fn rejects_xmp_doctype_and_oversized_packets() {
    let xmp =
        br#"<!DOCTYPE x [<!ENTITY ex "bad">]><x:xmpmeta xmlns:x="adobe:ns:meta/">&ex;</x:xmpmeta>"#;
    assert!(super::xmp::parse_xmp_packet(xmp).is_err());
    assert!(
        super::xmp::parse_xmp_packet(&vec![b' '; super::xmp::MAX_XMP_PACKET_BYTES + 1]).is_err()
    );
}
