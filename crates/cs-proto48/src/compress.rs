//! BZ2 packing of netchan fragment streams: a stream that starts with `b"BZ2\0"` carries a bzip2
//! body. Packed by `Netchan_CreateFragments` (hw.dll `0x101dbdf0`), unpacked by
//! `Netchan_CopyNormalFragments` (`ReHLDS/engine/net_chan.cpp`).

use std::borrow::Cow;
use std::io::Read;

use bzip2::{Action, Compress, Compression, Status};
use bzip2_rs::DecoderReader;

use crate::bitbuf::ProtoError;

/// Output limit of [`decompress_stream_default`].
pub const MAX_DECOMPRESSED_STREAM: usize = 4 * 1024 * 1024;

const BZ2_PREFIX: &[u8] = b"BZ2\0";

/// `BZ2_bzBuffToBuffCompress(.., 9, 0, 30)`: `data` as one bzip2 body, or `None` when that takes
/// more than `limit` bytes.
pub fn compress_bz2(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    if data.is_empty() || limit == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(limit);
    let status = Compress::new(Compression::new(9), 30)
        .compress_vec(data, &mut out, Action::Finish)
        .ok()?;
    (status == Status::StreamEnd && out.len() <= limit).then_some(out)
}

/// The form `Netchan_CreateFragments` sends `payload` in: `b"BZ2\0"` and the packed body, unless
/// that is longer than the payload itself or the payload already starts that way.
pub fn compress_stream(payload: &[u8]) -> Cow<'_, [u8]> {
    if payload.starts_with(BZ2_PREFIX) {
        return Cow::Borrowed(payload);
    }
    let limit = payload.len().saturating_sub(BZ2_PREFIX.len());
    match compress_bz2(payload, limit) {
        Some(body) => Cow::Owned([BZ2_PREFIX, &body].concat()),
        None => Cow::Borrowed(payload),
    }
}

/// Decompress a `b"BZ2\0"`-prefixed stream; any other payload is returned unchanged.
///
/// Decoding is incremental and fails with [`ProtoError::InvalidPayload`] as soon as the output
/// passes `limit` bytes, on corrupt data, and on a truncated bzip2 body.
pub fn decompress_stream(payload: &[u8], limit: usize) -> Result<Vec<u8>, ProtoError> {
    let Some(body) = payload.strip_prefix(BZ2_PREFIX) else {
        return Ok(payload.to_vec());
    };

    let mut reader = DecoderReader::new(body);
    let mut out = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|e| ProtoError::InvalidPayload(format!("bz2 stream: {e}")))?;
        if n == 0 {
            break;
        }
        if out.len() + n > limit {
            return Err(ProtoError::InvalidPayload(format!(
                "bz2 stream decompresses past {limit} bytes"
            )));
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
}

/// [`decompress_stream`] with the [`MAX_DECOMPRESSED_STREAM`] limit.
pub fn decompress_stream_default(payload: &[u8]) -> Result<Vec<u8>, ProtoError> {
    decompress_stream(payload, MAX_DECOMPRESSED_STREAM)
}
