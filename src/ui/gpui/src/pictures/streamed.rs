//! A picture too large to decode whole, read small straight from its file.
//!
//! Decoded whole, a picture of a hundred megapixels takes four hundred
//! megabytes, and twice that at sixteen bits a channel. That is more than
//! anything here decodes whole, so such a picture had no small copy to
//! stand in for it and was shown as nothing at all. Read here, a PNG's
//! rows are averaged into a small picture as they come out of the file,
//! one row held at a time; an interlaced one gives its first pass, an
//! eighth of it each way, and is read no further; and a JPEG is read at a
//! half, a quarter or an eighth of its size, which it can be without being
//! read whole first.

use std::io::{BufRead, Seek};

use image::DynamicImage;
use image::metadata::Orientation;

/// The most pixels a picture read here may have: past this, reading it
/// even a row at a time takes too long. A file of a few kilobytes can
/// claim to be a picture of billions.
const PIXELS_MOST: u64 = 256 << 20;

/// The most a JPEG's decoder may hold while it reads: a progressive one
/// keeps every coefficient until its last scan.
const JPEG_HELD_MOST: usize = 256 << 20;

/// A picture read small.
#[derive(Debug)]
pub(crate) struct Small {
    /// The picture as its file has it, not yet turned: no smaller than was
    /// asked for each way where it is larger than that, and in RGB.
    pub picture: DynamicImage,
    /// How large it is in its file, in pixels.
    pub natural: (u32, u32),
    /// The way up its file says it is looked at.
    pub turned: Orientation,
}

impl Small {
    /// The picture, turned the way it is looked at.
    pub(crate) fn upright(self) -> DynamicImage {
        let mut picture = self.picture;
        picture.apply_orientation(self.turned);
        picture
    }

    /// How large it is the way it is looked at, in pixels.
    pub(crate) fn upright_size(&self) -> (u32, u32) {
        let (width, height) = self.natural;
        if super::scaled::on_its_side(self.turned) {
            (height, width)
        } else {
            (width, height)
        }
    }
}

/// The picture in `file`, read no larger than it must be for its longer
/// side to stay `at_least` pixels or more. `None` for anything but a PNG
/// or a JPEG, one too large even for this, or one that cannot be read.
pub(crate) fn read<R: BufRead + Seek>(mut file: R, at_least: u32) -> Option<Small> {
    let mut head = [0_u8; 4];
    file.read_exact(&mut head).ok()?;
    file.rewind().ok()?;
    match head {
        [0x89, b'P', b'N', b'G'] => png(file, at_least.max(1)),
        [0xff, 0xd8, 0xff, _] => jpeg(file, at_least.max(1)),
        _ => None,
    }
}

fn too_many(width: u32, height: u32) -> bool {
    width == 0 || height == 0 || u64::from(width) * u64::from(height) > PIXELS_MOST
}

fn png<R: BufRead + Seek>(mut file: R, at_least: u32) -> Option<Small> {
    use image::ImageDecoder as _;
    // What the file says of the way up it is looked at sits before its
    // pixels: read with the header, and the file started over.
    let turned = image::codecs::png::PngDecoder::new(&mut file)
        .ok()
        .and_then(|mut decoder| decoder.orientation().ok())
        .unwrap_or(Orientation::NoTransforms);
    file.rewind().ok()?;
    let mut decoder = png::Decoder::new(file);
    // Palettes opened out, sixteen bits a channel cut to eight: every row
    // comes out as grey, grey and alpha, RGB or RGBA, a byte a channel.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height, interlaced) = {
        let info = reader.info();
        (info.width, info.height, info.interlaced)
    };
    if too_many(width, height) {
        return None;
    }
    let channels = match reader.output_color_type().0 {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        // Opened out by the transformations above.
        png::ColorType::Indexed => return None,
    };
    // An interlaced picture's first pass is every eighth pixel of every
    // eighth row, and comes first: an eighth of it each way, and enough.
    let (width, height) = if interlaced {
        (width.div_ceil(8), height.div_ceil(8))
    } else {
        (width, height)
    };
    let mut averaged = Averaged::new((width, height), at_least);
    for _ in 0..height {
        let row = reader.next_row().ok()??;
        averaged.add(row.data(), channels);
    }
    Some(Small {
        picture: DynamicImage::ImageRgb8(averaged.picture()?),
        natural: {
            let info = reader.info();
            (info.width, info.height)
        },
        turned,
    })
}

/// A picture made smaller as its rows come: each of its pixels the
/// average of a square of the picture's.
struct Averaged {
    /// How many of the picture's pixels each way make one of its own.
    side: u32,
    width: u32,
    picture: Vec<u8>,
    /// The row of its own being added up: red, green and blue, and how
    /// many of the picture's pixels went into each.
    sums: Vec<u64>,
    counts: Vec<u64>,
    /// How many of the picture's rows have come.
    rows: u32,
    /// How many of the picture's rows went into the row being added up.
    pending: u32,
}

impl Averaged {
    fn new((width, height): (u32, u32), at_least: u32) -> Self {
        let side = (width.max(height) / at_least).max(1);
        let own = width.div_ceil(side) as usize;
        Self {
            side,
            width: own as u32,
            picture: Vec::with_capacity(own * height.div_ceil(side) as usize * 3),
            sums: vec![0; own * 3],
            counts: vec![0; own],
            rows: 0,
            pending: 0,
        }
    }

    fn add(&mut self, row: &[u8], channels: usize) {
        for (x, pixel) in row.chunks_exact(channels).enumerate() {
            let at = x / self.side as usize;
            let (red, green, blue) = match *pixel {
                [grey] | [grey, _] => (grey, grey, grey),
                [red, green, blue, ..] => (red, green, blue),
                [] => continue,
            };
            self.sums[at * 3] += u64::from(red);
            self.sums[at * 3 + 1] += u64::from(green);
            self.sums[at * 3 + 2] += u64::from(blue);
            self.counts[at] += 1;
        }
        self.rows += 1;
        self.pending += 1;
        if self.pending == self.side {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.pending == 0 {
            return;
        }
        for (sum, count) in self
            .sums
            .chunks_exact(3)
            .zip(&self.counts)
            .map(|(sum, count)| (sum, (*count).max(1)))
        {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an average of bytes is a byte"
            )]
            self.picture
                .extend(sum.iter().map(|channel| (channel / count) as u8));
        }
        self.sums.fill(0);
        self.counts.fill(0);
        self.pending = 0;
    }

    fn picture(mut self) -> Option<image::RgbImage> {
        self.flush();
        let height = u32::try_from(self.picture.len() / (self.width as usize * 3)).ok()?;
        image::RgbImage::from_raw(self.width, height, self.picture)
    }
}

fn jpeg<R: BufRead + Seek>(file: R, at_least: u32) -> Option<Small> {
    let mut decoder = jpeg_decoder::Decoder::new(file);
    decoder.set_max_decoding_buffer_size(JPEG_HELD_MOST);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    let natural = (u32::from(info.width), u32::from(info.height));
    if too_many(natural.0, natural.1) {
        return None;
    }
    let turned = decoder
        .exif_data()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);
    let share = (f64::from(at_least) / f64::from(natural.0.max(natural.1))).min(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a share of a side that fits a u16"
    )]
    let wanted = |side: u32| ((f64::from(side) * share).ceil() as u16).max(1);
    let (width, height) = decoder.scale(wanted(natural.0), wanted(natural.1)).ok()?;
    let pixels = decoder.decode().ok()?;
    let (width, height) = (u32::from(width), u32::from(height));
    let picture = match decoder.info()?.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            DynamicImage::ImageRgb8(image::RgbImage::from_raw(width, height, pixels)?)
        }
        jpeg_decoder::PixelFormat::L8 => DynamicImage::ImageRgb8(
            DynamicImage::ImageLuma8(image::GrayImage::from_raw(width, height, pixels)?)
                .into_rgb8(),
        ),
        // Rare, and not worth a second way of reading colours.
        _ => return None,
    };
    Some(Small {
        picture,
        natural,
        turned,
    })
}

/// The side of the small copy that stands in for a shared picture.
const STAND_IN_SIDE: u32 = 480;

/// A small copy to stand in for the picture at `path`, as a JPEG, and how
/// large the picture is the way it is looked at: for a picture too large
/// to be read whole, which would otherwise go up with none. `None` for a
/// picture small enough to be shown itself, and for what this cannot read.
pub(crate) fn stand_in(path: &std::path::Path) -> Option<(Vec<u8>, (u32, u32))> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let small = read(file, STAND_IN_SIDE)?;
    let pixels = small.upright_size();
    if pixels.0.max(pixels.1) <= STAND_IN_SIDE {
        return None;
    }
    let picture = small
        .upright()
        .thumbnail(STAND_IN_SIDE, STAND_IN_SIDE)
        .into_rgb8();
    let mut encoded = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 78)
        .encode_image(&picture)
        .ok()?;
    Some((encoded, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView as _;
    use std::io::Cursor;

    /// A PNG `width` by `height`, red on its left half and blue on its
    /// right, written a row at a time.
    fn halves_png(width: u32, height: u32, sixteen: bool) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(if sixteen {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        });
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().expect("a header");
        let bytes = if sixteen { 2 } else { 1 };
        let row: Vec<u8> = (0..width)
            .flat_map(|x| {
                let (red, blue) = if x < width / 2 { (255, 0) } else { (0, 255) };
                [red, 0, blue]
                    .into_iter()
                    .flat_map(move |channel| std::iter::repeat_n(channel, bytes))
            })
            .collect();
        let mut stream = writer.stream_writer().expect("a stream");
        for _ in 0..height {
            std::io::Write::write_all(&mut stream, &row).expect("a row");
        }
        stream.finish().expect("written");
        drop(writer);
        file
    }

    /// Red on the left half, blue on the right.
    fn halves_pixel(x: u32, width: u32) -> [u8; 3] {
        if x < width / 2 {
            [255, 0, 0]
        } else {
            [0, 0, 255]
        }
    }

    /// One bit of a PNG chunk's CRC-32.
    fn crc_step(crc: u32) -> u32 {
        if crc & 1 == 1 {
            (crc >> 1) ^ 0xedb8_8320
        } else {
            crc >> 1
        }
    }

    /// The same, eight bits and interlaced: no encoder to hand writes
    /// Adam7, so it is put together here, its pixels stored uncompressed.
    fn halves_png_interlaced(width: u32, height: u32) -> Vec<u8> {
        const PASSES: [(u32, u32, u32, u32); 7] = [
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ];
        let mut raw = Vec::new();
        for (left, top, across, down) in PASSES {
            if left >= width {
                continue;
            }
            for _ in (top..height).step_by(down as usize) {
                // Each row starts with its filter: none.
                raw.extend(
                    std::iter::once(0).chain(
                        (left..width)
                            .step_by(across as usize)
                            .flat_map(|x| halves_pixel(x, width)),
                    ),
                );
            }
        }
        let mut zlib = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
        for (at, block) in blocks.iter().enumerate() {
            zlib.push(u8::from(at + 1 == blocks.len()));
            let length = u16::try_from(block.len()).expect("a block");
            zlib.extend(length.to_le_bytes());
            zlib.extend((!length).to_le_bytes());
            zlib.extend(*block);
        }
        let (mut a, mut b) = (1_u32, 0_u32);
        for byte in &raw {
            a = (a + u32::from(*byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        zlib.extend(((b << 16) | a).to_be_bytes());
        let chunk = |file: &mut Vec<u8>, kind: &[u8], data: &[u8]| {
            file.extend(u32::try_from(data.len()).expect("a chunk").to_be_bytes());
            let mut checked = kind.to_vec();
            checked.extend(data);
            let mut crc = !0_u32;
            for byte in &checked {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = crc_step(crc);
                }
            }
            file.extend(&checked);
            file.extend((!crc).to_be_bytes());
        };
        let mut header = Vec::new();
        header.extend(width.to_be_bytes());
        header.extend(height.to_be_bytes());
        // Eight bits of RGB, interlaced.
        header.extend([8, 2, 0, 0, 1]);
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut file, b"IHDR", &header);
        chunk(&mut file, b"IDAT", &zlib);
        chunk(&mut file, b"IEND", &[]);
        file
    }

    fn red_left_blue_right(picture: &image::RgbImage) {
        let (width, height) = picture.dimensions();
        let left = picture.get_pixel(width / 8, height / 2).0;
        let right = picture.get_pixel(width - 1 - width / 8, height / 2).0;
        assert!(left[0] > 200 && left[2] < 60, "{left:?}");
        assert!(right[2] > 200 && right[0] < 60, "{right:?}");
    }

    #[test]
    fn a_png_is_averaged_down_as_its_rows_come() {
        let file = halves_png(3000, 1000, false);
        let small = read(Cursor::new(file), 480).expect("read small");
        assert_eq!(small.natural, (3000, 1000));
        // Six of its pixels each way to one: no smaller than asked for.
        assert_eq!(small.picture.dimensions(), (500, 167));
        red_left_blue_right(&small.picture.into_rgb8());
    }

    #[test]
    fn a_png_of_sixteen_bits_reads_the_same() {
        let file = halves_png(2000, 1200, true);
        let small = read(Cursor::new(file), 480).expect("read small");
        assert_eq!(small.natural, (2000, 1200));
        assert_eq!(small.picture.dimensions(), (500, 300));
        red_left_blue_right(&small.picture.into_rgb8());
    }

    #[test]
    fn an_interlaced_png_gives_its_first_pass_and_no_more() {
        let file = halves_png_interlaced(4000, 2000);
        // The whole of it, as a check that the file is a good one.
        let whole = image::load_from_memory(&file).expect("a png").into_rgb8();
        assert_eq!(whole.dimensions(), (4000, 2000));
        let small = read(Cursor::new(file), 480).expect("read small");
        assert_eq!(small.natural, (4000, 2000));
        // Its first pass, 500 by 250, is what was asked for already.
        assert_eq!(small.picture.dimensions(), (500, 250));
        red_left_blue_right(&small.picture.into_rgb8());
    }

    #[test]
    fn a_jpeg_is_read_at_a_fraction_of_its_size() {
        let picture = image::RgbImage::from_fn(3200, 1600, |x, _| {
            if x < 1600 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        let mut file = Vec::new();
        DynamicImage::ImageRgb8(picture)
            .write_to(&mut Cursor::new(&mut file), image::ImageFormat::Jpeg)
            .expect("a jpeg");
        let small = read(Cursor::new(file), 480).expect("read small");
        assert_eq!(small.natural, (3200, 1600));
        // An eighth would be 400 wide, under what was asked: a quarter.
        assert_eq!(small.picture.dimensions(), (800, 400));
        red_left_blue_right(&small.picture.into_rgb8());
    }

    #[test]
    fn what_is_no_png_or_jpeg_or_too_large_is_not_read() {
        assert!(read(Cursor::new(b"GIF89a and the rest".to_vec()), 480).is_none());
        assert!(read(Cursor::new(b"no".to_vec()), 480).is_none());
        assert!(too_many(20_000, 20_000));
        assert!(!too_many(12_000, 9_000));
    }

    #[test]
    fn a_stand_in_is_made_from_a_file_too_large_to_read_whole() {
        let dir = std::env::temp_dir().join(format!("fancy-gpui-streamed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let path = dir.join("wide.png");
        std::fs::write(&path, halves_png(2400, 1200, true)).expect("written");
        let (jpeg, pixels) = stand_in(&path).expect("a stand-in");
        assert_eq!(pixels, (2400, 1200));
        let shown = image::load_from_memory(&jpeg).expect("a jpeg").into_rgb8();
        assert_eq!(shown.dimensions(), (480, 240));
        red_left_blue_right(&shown);
        // Small enough to be shown itself: no stand-in.
        std::fs::write(&path, halves_png(300, 200, false)).expect("written");
        assert!(stand_in(&path).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
