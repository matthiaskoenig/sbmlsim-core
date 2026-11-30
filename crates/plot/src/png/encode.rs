//! The PNG of the pixels of a figure, deflated in pieces on the threads of the machine (since
//! 0.50.0).
//!
//! The rows are filtered with the filter Up, the difference to the row above, which turns the
//! rows of a figure that repeat the one above them (its white, the vertical lines of its axes
//! and grids) into zeros: on a figure of the acetaminophen model of pkdb_models (10500 x 4500
//! pixels) its PNG is 1.4 % larger than with the adaptive filter of libpng, at a third of its
//! time. The rows are deflated in pieces of [`PIECE_ROWS`] rows, each piece a deflate stream
//! ended by a sync flush, the last one by the end of the stream, so the pieces are one zlib
//! stream (pigz's way) of level [`LEVEL`]. The pieces do not depend on the number of threads,
//! so the PNG is the same on every machine.

use super::{error, in_threads};
use crate::error::RenderError;

/// The rows of a piece of the image the encoder filters and deflates on its own.
const PIECE_ROWS: usize = 256;

/// The level of the deflate: on the figure above zlib-rs at level 5 is as small as at its
/// default level 6 at three quarters of its time.
const LEVEL: u32 = 5;

/// The PNG of opaque RGB pixels, `width * height * 3` bytes, on at most `threads` threads.
pub(super) fn encode(
    width: u32,
    height: u32,
    rgb: &[u8],
    threads: usize,
) -> Result<Vec<u8>, RenderError> {
    let row = width as usize * 3;
    let rows = height as usize;
    let pieces: Vec<usize> = (0..rows).step_by(PIECE_ROWS).collect();
    let deflated = in_threads(
        pieces,
        |first| {
            let last = (first + PIECE_ROWS).min(rows);
            let mut filtered = Vec::with_capacity((last - first) * (row + 1));
            for r in first..last {
                let current = &rgb[r * row..(r + 1) * row];
                if r == 0 {
                    // the row above the first is zeros, Up is no filter
                    filtered.push(0);
                    filtered.extend_from_slice(current);
                } else {
                    let above = &rgb[(r - 1) * row..r * row];
                    filtered.push(2);
                    filtered.extend(current.iter().zip(above).map(|(x, b)| x.wrapping_sub(*b)));
                }
            }
            let stream = deflate(&filtered, last == rows)?;
            Ok((stream, adler32(&filtered), filtered.len()))
        },
        threads,
    )?;
    let mut adler = 1u32;
    // the zlib header of a deflate of a window of 32 KiB at the default level
    let mut zlib = vec![0x78, 0x9c];
    for (stream, a, len) in &deflated {
        adler = adler32_combine(adler, *a, *len);
        zlib.extend_from_slice(stream);
    }
    zlib.extend_from_slice(&adler.to_be_bytes());
    let mut out = Vec::with_capacity(zlib.len() + 64);
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let fail = |e: png::EncodingError| error(e.to_string());
    let mut writer = encoder.write_header().map_err(fail)?;
    for chunk in zlib.chunks(1 << 30) {
        writer.write_chunk(png::chunk::IDAT, chunk).map_err(fail)?;
    }
    writer.finish().map_err(fail)?;
    Ok(out)
}

/// The raw deflate of a piece at [`LEVEL`], ended by a sync flush, or by the end of the stream
/// for the last piece.
fn deflate(input: &[u8], last: bool) -> Result<Vec<u8>, RenderError> {
    use flate2::{Compress, Compression, FlushCompress, Status};
    let mut c = Compress::new(Compression::new(LEVEL), false);
    let flush = if last {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    let mut out = Vec::with_capacity(input.len() / 8 + 1024);
    loop {
        if out.capacity() - out.len() < 1024 {
            out.reserve(out.capacity().max(1024));
        }
        let at = c.total_in() as usize;
        let status = c
            .compress_vec(&input[at..], &mut out, flush)
            .map_err(|e| error(e.to_string()))?;
        let consumed = c.total_in() as usize == input.len();
        // a sync flush is complete when the deflate left room in the output
        match status {
            Status::StreamEnd => break,
            _ if consumed && !last && out.len() < out.capacity() => break,
            _ => {}
        }
    }
    Ok(out)
}

/// The Adler-32 checksum of bytes.
fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes keep `b` below 2^32 before it is reduced (zlib's NMAX)
    for chunk in bytes.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// The Adler-32 checksum of two pieces from the checksums of each and the length of the second
/// (zlib's `adler32_combine`).
fn adler32_combine(first: u32, second: u32, len2: usize) -> u32 {
    const MOD: u64 = 65521;
    let rem = len2 as u64 % MOD;
    let (a1, b1) = (u64::from(first & 0xffff), u64::from(first >> 16));
    let (a2, b2) = (u64::from(second & 0xffff), u64::from(second >> 16));
    let a = (a1 + a2 + MOD - 1) % MOD;
    let b = (b1 + b2 + rem * a1 % MOD + MOD - rem) % MOD;
    ((b << 16) | a) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adler32_of_pieces() {
        // zlib's checksum of "Wikipedia"
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        let text: Vec<u8> = (0..20000u32).map(|i| (i * 7 + i / 13) as u8).collect();
        for cut in [0, 1, 5552, 9999, 20000] {
            let (x, y) = text.split_at(cut);
            assert_eq!(
                adler32_combine(adler32(x), adler32(y), y.len()),
                adler32(&text)
            );
        }
    }

    #[test]
    fn the_png_reads_back_as_its_pixels() {
        // three pieces, the last one short, of rows which differ and repeat
        let (w, h) = (37u32, (2 * PIECE_ROWS + 5) as u32);
        let rgb: Vec<u8> = (0..w * h * 3)
            .map(|i| {
                if (i / (w * 3)) % 7 == 0 {
                    (i % 251) as u8
                } else {
                    255
                }
            })
            .collect();
        let png = encode(w, h, &rgb, 4).unwrap();
        assert_eq!(
            png,
            encode(w, h, &rgb, 1).unwrap(),
            "the same bytes on any threads"
        );
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (w, h));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(pixels, rgb);
    }
}
