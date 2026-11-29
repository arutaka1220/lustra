use std::io;

mod container;
mod packet;

pub(super) use container::extract_xmp_packets;
#[cfg(test)]
pub(super) use container::{JPEG_XMP_HEADER, MAX_XMP_PACKET_BYTES, PNG_XMP_KEYWORD};
pub(super) use packet::{merge_xmp_values, parse_xmp_packet};

#[derive(Debug)]
pub(super) enum XmpExtractionError {
    Malformed(String),
    Io(io::Error),
}

#[derive(Debug, Default)]
pub(super) struct XmpExtraction {
    pub(super) packets: Vec<Vec<u8>>,
    pub(super) warnings: Vec<String>,
}
