use super::{XmpExtraction, XmpExtractionError};
use flate2::read::ZlibDecoder;
use std::io::{self, Read, Seek, SeekFrom};

pub(in crate::metadata) const MAX_XMP_PACKET_BYTES: usize = 8 * 1024 * 1024;
pub(in crate::metadata) const JPEG_XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
pub(in crate::metadata) const PNG_XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";

pub(in crate::metadata) fn extract_xmp_packets<R: Read + Seek>(
    reader: &mut R,
) -> Result<XmpExtraction, XmpExtractionError> {
    reader
        .seek(SeekFrom::Start(0))
        .map_err(XmpExtractionError::Io)?;
    let mut header = [0; 12];
    let count = reader.read(&mut header).map_err(XmpExtractionError::Io)?;
    reader
        .seek(SeekFrom::Start(0))
        .map_err(XmpExtractionError::Io)?;
    if count >= 2 && header[..2] == [0xff, 0xd8] {
        extract_jpeg_xmp(reader)
    } else if count >= 8 && &header[..8] == b"\x89PNG\r\n\x1a\n" {
        extract_png_xmp(reader)
    } else if count >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP" {
        extract_webp_xmp(reader)
    } else {
        Err(XmpExtractionError::Malformed(
            "Unsupported image container.".to_owned(),
        ))
    }
}

fn extract_jpeg_xmp<R: Read + Seek>(reader: &mut R) -> Result<XmpExtraction, XmpExtractionError> {
    let mut soi = [0; 2];
    reader
        .read_exact(&mut soi)
        .map_err(XmpExtractionError::Io)?;
    if soi != [0xff, 0xd8] {
        return Err(XmpExtractionError::Malformed(
            "Invalid JPEG signature.".to_owned(),
        ));
    }
    let mut extraction = XmpExtraction::default();
    loop {
        let marker = match next_jpeg_marker(reader) {
            Ok(Some(marker)) => marker,
            Ok(None) => break,
            Err(error) => return Err(XmpExtractionError::Io(error)),
        };
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        if marker == 0xd8 || (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
            continue;
        }
        let mut length_bytes = [0; 2];
        reader
            .read_exact(&mut length_bytes)
            .map_err(XmpExtractionError::Io)?;
        let length = u16::from_be_bytes(length_bytes) as usize;
        if length < 2 {
            return Err(XmpExtractionError::Malformed(
                "Invalid JPEG segment length.".to_owned(),
            ));
        }
        let payload_len = length - 2;
        if marker == 0xe1 {
            if payload_len > MAX_XMP_PACKET_BYTES + 256 {
                return Err(XmpExtractionError::Malformed(
                    "JPEG APP1 metadata exceeds the size limit.".to_owned(),
                ));
            }
            let mut payload = vec![0; payload_len];
            reader
                .read_exact(&mut payload)
                .map_err(XmpExtractionError::Io)?;
            if let Some(packet) = payload.strip_prefix(JPEG_XMP_HEADER) {
                check_packet_size(packet.len())?;
                extraction.packets.push(trim_packet(packet));
            }
        } else {
            let offset = i64::try_from(payload_len).map_err(|_| {
                XmpExtractionError::Malformed("JPEG segment is too large.".to_owned())
            })?;
            reader
                .seek(SeekFrom::Current(offset))
                .map_err(XmpExtractionError::Io)?;
        }
    }
    Ok(extraction)
}

fn next_jpeg_marker<R: Read>(reader: &mut R) -> io::Result<Option<u8>> {
    let mut byte = [0; 1];
    loop {
        match reader.read_exact(&mut byte) {
            Ok(()) if byte[0] == 0xff => break,
            Ok(()) => continue,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    loop {
        reader.read_exact(&mut byte)?;
        if byte[0] != 0xff {
            return Ok(Some(byte[0]));
        }
    }
}

fn extract_png_xmp<R: Read + Seek>(reader: &mut R) -> Result<XmpExtraction, XmpExtractionError> {
    reader
        .seek(SeekFrom::Start(8))
        .map_err(XmpExtractionError::Io)?;
    let file_len = reader
        .seek(SeekFrom::End(0))
        .map_err(XmpExtractionError::Io)?;
    reader
        .seek(SeekFrom::Start(8))
        .map_err(XmpExtractionError::Io)?;
    let mut extraction = XmpExtraction::default();
    loop {
        let position = reader.stream_position().map_err(XmpExtractionError::Io)?;
        if position >= file_len {
            return Err(XmpExtractionError::Malformed(
                "PNG is missing its IEND chunk.".to_owned(),
            ));
        }
        let mut chunk_header = [0; 8];
        reader
            .read_exact(&mut chunk_header)
            .map_err(XmpExtractionError::Io)?;
        let length = u32::from_be_bytes(chunk_header[..4].try_into().unwrap()) as usize;
        let kind = &chunk_header[4..8];
        let remaining =
            file_len.saturating_sub(reader.stream_position().map_err(XmpExtractionError::Io)?);
        if length as u64 + 4 > remaining {
            return Err(XmpExtractionError::Malformed(
                "PNG chunk extends beyond the file.".to_owned(),
            ));
        }
        if kind == b"iTXt" {
            if length > MAX_XMP_PACKET_BYTES + 4096 {
                return Err(XmpExtractionError::Malformed(
                    "PNG iTXt metadata exceeds the size limit.".to_owned(),
                ));
            }
            let mut payload = vec![0; length];
            reader
                .read_exact(&mut payload)
                .map_err(XmpExtractionError::Io)?;
            let mut crc = [0; 4];
            reader
                .read_exact(&mut crc)
                .map_err(XmpExtractionError::Io)?;
            if let Some(packet) = parse_png_itxt(&payload)? {
                extraction.packets.push(packet);
            }
        } else {
            let next = i64::try_from(length + 4)
                .map_err(|_| XmpExtractionError::Malformed("PNG chunk is too large.".to_owned()))?;
            reader
                .seek(SeekFrom::Current(next))
                .map_err(XmpExtractionError::Io)?;
        }
        if kind == b"IEND" {
            break;
        }
    }
    Ok(extraction)
}

fn parse_png_itxt(payload: &[u8]) -> Result<Option<Vec<u8>>, XmpExtractionError> {
    let Some(keyword_end) = payload.iter().position(|byte| *byte == 0) else {
        return Err(XmpExtractionError::Malformed(
            "PNG iTXt keyword is unterminated.".to_owned(),
        ));
    };
    if &payload[..keyword_end] != PNG_XMP_KEYWORD {
        return Ok(None);
    }
    let mut position = keyword_end + 1;
    let flag = *payload.get(position).ok_or_else(|| {
        XmpExtractionError::Malformed("PNG iTXt compression flag is missing.".to_owned())
    })?;
    position += 1;
    let method = *payload.get(position).ok_or_else(|| {
        XmpExtractionError::Malformed("PNG iTXt compression method is missing.".to_owned())
    })?;
    position += 1;
    position = after_nul(payload, position)?;
    position = after_nul(payload, position)?;
    let text = payload
        .get(position..)
        .ok_or_else(|| XmpExtractionError::Malformed("PNG iTXt text is missing.".to_owned()))?;
    let packet = match flag {
        0 => {
            check_packet_size(text.len())?;
            text.to_vec()
        }
        1 if method == 0 => {
            let decoder = ZlibDecoder::new(text);
            let mut bounded = decoder.take((MAX_XMP_PACKET_BYTES + 1) as u64);
            let mut packet = Vec::new();
            bounded
                .read_to_end(&mut packet)
                .map_err(XmpExtractionError::Io)?;
            check_packet_size(packet.len())?;
            packet
        }
        _ => {
            return Err(XmpExtractionError::Malformed(
                "Unsupported PNG iTXt compression mode.".to_owned(),
            ))
        }
    };
    Ok(Some(trim_packet(&packet)))
}

fn after_nul(payload: &[u8], position: usize) -> Result<usize, XmpExtractionError> {
    let length = payload
        .get(position..)
        .and_then(|remaining| remaining.iter().position(|byte| *byte == 0))
        .ok_or_else(|| {
            XmpExtractionError::Malformed("PNG iTXt field is unterminated.".to_owned())
        })?;
    Ok(position + length + 1)
}

fn extract_webp_xmp<R: Read + Seek>(reader: &mut R) -> Result<XmpExtraction, XmpExtractionError> {
    reader
        .seek(SeekFrom::Start(0))
        .map_err(XmpExtractionError::Io)?;
    let mut riff_header = [0; 12];
    reader
        .read_exact(&mut riff_header)
        .map_err(XmpExtractionError::Io)?;
    if &riff_header[..4] != b"RIFF" || &riff_header[8..] != b"WEBP" {
        return Err(XmpExtractionError::Malformed(
            "Invalid WebP signature.".to_owned(),
        ));
    }
    let riff_end = u64::from(u32::from_le_bytes(riff_header[4..8].try_into().unwrap())) + 8;
    let file_len = reader
        .seek(SeekFrom::End(0))
        .map_err(XmpExtractionError::Io)?;
    if riff_end > file_len || riff_end < 12 {
        return Err(XmpExtractionError::Malformed(
            "Invalid WebP RIFF size.".to_owned(),
        ));
    }
    reader
        .seek(SeekFrom::Start(12))
        .map_err(XmpExtractionError::Io)?;
    let mut extraction = XmpExtraction::default();
    while reader.stream_position().map_err(XmpExtractionError::Io)? + 8 <= riff_end {
        let mut chunk_header = [0; 8];
        reader
            .read_exact(&mut chunk_header)
            .map_err(XmpExtractionError::Io)?;
        let length = u32::from_le_bytes(chunk_header[4..8].try_into().unwrap()) as usize;
        let padding = length % 2;
        let end = reader.stream_position().map_err(XmpExtractionError::Io)?
            + length as u64
            + padding as u64;
        if end > riff_end {
            return Err(XmpExtractionError::Malformed(
                "WebP chunk extends beyond the RIFF boundary.".to_owned(),
            ));
        }
        if &chunk_header[..4] == b"XMP " {
            check_packet_size(length)?;
            let mut packet = vec![0; length];
            reader
                .read_exact(&mut packet)
                .map_err(XmpExtractionError::Io)?;
            extraction.packets.push(trim_packet(&packet));
            if padding != 0 {
                reader
                    .seek(SeekFrom::Current(1))
                    .map_err(XmpExtractionError::Io)?;
            }
        } else {
            reader
                .seek(SeekFrom::Start(end))
                .map_err(XmpExtractionError::Io)?;
        }
    }
    if reader.stream_position().map_err(XmpExtractionError::Io)? != riff_end {
        return Err(XmpExtractionError::Malformed(
            "WebP RIFF has trailing partial chunk data.".to_owned(),
        ));
    }
    Ok(extraction)
}

pub(super) fn check_packet_size(size: usize) -> Result<(), XmpExtractionError> {
    if size > MAX_XMP_PACKET_BYTES {
        return Err(XmpExtractionError::Malformed(
            "XMP packet exceeds the size limit.".to_owned(),
        ));
    }
    Ok(())
}

fn trim_packet(packet: &[u8]) -> Vec<u8> {
    let packet = packet.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(packet);
    let start = packet
        .iter()
        .position(|byte| !byte.is_ascii_whitespace() && *byte != 0)
        .unwrap_or(packet.len());
    let end = packet
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace() && *byte != 0)
        .map_or(start, |index| index + 1);
    packet[start..end].to_vec()
}
