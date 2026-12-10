//! Encoded pictures, as GPUI draws them.

/// `bytes` as a picture GPUI can draw, if they are one of the formats a
/// picture arrives in. The format is read from the bytes: nothing else
/// says what it is.
pub(crate) fn picture(bytes: Vec<u8>) -> Option<gpui::Image> {
    let format = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => gpui::ImageFormat::Png,
        [0xff, 0xd8, 0xff, ..] => gpui::ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => gpui::ImageFormat::Gif,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => gpui::ImageFormat::Webp,
        _ => return None,
    };
    Some(gpui::Image::from_bytes(format, bytes))
}

/// The MIME type of the picture in `bytes`, by the same reading.
fn mime(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ => return None,
    })
}

/// Whether `bytes`, the start of a file at least, are a picture this can
/// send in a message.
pub(crate) fn is_picture(bytes: &[u8]) -> bool {
    mime(bytes).is_some()
}

/// The largest picture file that is read whole.
const FILE_MOST: u64 = 20 * 1024 * 1024;

/// The file at `path` whole, if it is a picture small enough to be read
/// whole; `None` for anything else, a file that cannot be read included.
pub(crate) fn at(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > FILE_MOST {
        return None;
    }
    // The first bytes say what it is; the rest is read only if it is one.
    let mut bytes = vec![0; 16];
    let read = file.read(&mut bytes).ok()?;
    bytes.truncate(read);
    if !is_picture(&bytes) {
        return None;
    }
    let _ = file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// How many pixels wide and tall the picture in `bytes` is once it is the
/// way up its file says it is looked at, as its header says: nothing of
/// the picture itself is decoded.
pub(crate) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    use image::ImageDecoder as _;
    use image::metadata::Orientation;
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    // A camera held upright writes the picture lying down, and says so.
    let on_its_side = matches!(
        decoder.orientation(),
        Ok(Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH)
    );
    Some(if on_its_side {
        (height, width)
    } else {
        (width, height)
    })
}

/// The size a picture of `natural` size is drawn at to fit into `most`,
/// keeping its shape. Never larger than it is.
pub(crate) fn fitted(natural: (u32, u32), most: (f32, f32)) -> (f32, f32) {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a picture's side in pixels is nowhere near 2^24"
    )]
    let (width, height) = (natural.0 as f32, natural.1 as f32);
    let scale = (most.0 / width).min(most.1 / height).min(1.0);
    (width * scale, height * scale)
}

/// The size a picture of `natural` size is drawn at to cover `room`,
/// keeping its shape: the smallest that leaves none of the room bare. The
/// side that fits is the room's; the other hangs over.
pub(crate) fn covering(natural: (u32, u32), room: (f32, f32)) -> (f32, f32) {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a picture's side in pixels is nowhere near 2^24"
    )]
    let (width, height) = (natural.0.max(1) as f32, natural.1.max(1) as f32);
    let scale = (room.0 / width).max(room.1 / height);
    (width * scale, height * scale)
}

/// The side a face is scaled to fit: what faces are drawn at, twice over,
/// and small enough for a server's size limit on pictures.
const FACE_SIDE: u32 = 256;
/// The shape of the banner on a card, twice over.
const BANNER: (u32, u32) = (680, 240);

fn jpeg(picture: &image::RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut encoded = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, quality)
        .encode_image(picture)
        .map_err(|error| format!("The picture could not be encoded: {error}"))?;
    Ok(encoded)
}

/// The most a picture decoded whole here may take: a picture of 64
/// megapixels at four bytes each. A file of a few kilobytes can claim to be
/// a picture of gigabytes; the decoder refuses rather than tries.
const DECODED_MOST: u64 = 256 << 20;

/// Held while a picture is decoded whole and what is made from it is made.
///
/// A large picture decoded whole takes a hundred megabytes and more, and
/// several ways in decode one: staging a file, sending one, choosing a face,
/// a banner or a wallpaper. Each runs on a thread of its own, so a user who
/// stages pictures while others go up had several decoded at once, each
/// with its copies: hundreds of megabytes over the budget. With this, one
/// is decoded at a time and the next waits for it. Nothing on the window's
/// thread decodes a picture, so the window never waits for it.
static DECODING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `make` run on the picture in `file`, decoded whole and turned the way up
/// its camera said, while no other picture is decoded whole. What `make`
/// returns should be small: the picture itself is let go of when it ends.
fn with_opened<R>(file: &[u8], make: impl FnOnce(image::DynamicImage) -> R) -> Result<R, String> {
    let _alone = DECODING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    opened(file).map(make)
}

/// The picture in `file`, decoded whole and upright. Only under [`DECODING`].
fn opened(file: &[u8]) -> Result<image::DynamicImage, String> {
    use image::ImageDecoder as _;
    let unreadable =
        |error: image::ImageError| format!("That file is not a picture this can read: {error}");
    let mut reader = image::ImageReader::new(std::io::Cursor::new(file))
        .with_guessed_format()
        .map_err(|error| unreadable(error.into()))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(DECODED_MOST);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    // The way up a camera says it was held, applied here, once: what is
    // made from it is written without that note, upright.
    let orientation = decoder.orientation().ok();
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    Ok(picture)
}

/// A face made from an image file's bytes: scaled to fit [`FACE_SIDE`]
/// and encoded as JPEG, which keeps it under the size a stock server
/// accepts.
pub(crate) fn avatar(file: &[u8]) -> Result<Vec<u8>, String> {
    let scaled = with_opened(file, |picture| {
        picture
            .resize(FACE_SIDE, FACE_SIDE, image::imageops::FilterType::Triangle)
            .into_rgb8()
    })?;
    jpeg(&scaled, 85)
}

/// The side of a role's icon: a square that scales down into a pill.
const ROLE_ICON_SIDE: u32 = 128;

/// A role's icon made from an image file's bytes: the middle of it,
/// square, at [`ROLE_ICON_SIDE`], kept with its transparency as PNG.
pub(crate) fn role_icon(file: &[u8]) -> Result<Vec<u8>, String> {
    let square = with_opened(file, |picture| {
        picture.resize_to_fill(
            ROLE_ICON_SIDE,
            ROLE_ICON_SIDE,
            image::imageops::FilterType::Triangle,
        )
    })?;
    let mut png = Vec::new();
    square
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| format!("The picture could not be encoded: {error}"))?;
    Ok(png)
}

/// The picture in `file` as a cropper works on it: upright, no larger than
/// [`CROPPED_FROM`] on its longer side, as a JPEG; and its size.
pub(crate) fn upright(file: &[u8]) -> Result<(Vec<u8>, (u32, u32)), String> {
    let picture = with_opened(file, |picture| {
        let picture = if picture.width().max(picture.height()) > CROPPED_FROM {
            picture.resize(
                CROPPED_FROM,
                CROPPED_FROM,
                image::imageops::FilterType::Triangle,
            )
        } else {
            picture
        };
        picture.into_rgb8()
    })?;
    let size = picture.dimensions();
    Ok((jpeg(&picture, 92)?, size))
}

/// The longest side of what a cropper is given: more than any crop is
/// made at, and small enough to move about.
const CROPPED_FROM: u32 = 2048;

/// What `crop` (left, top, width, height, in the picture's own pixels) of
/// the picture in `file` is, at `target`, as a JPEG of at most `most`
/// bytes where any quality the web UI tries makes one that small: what its
/// `ImageEditor` makes, from 0.85 down to 0.3.
pub(crate) fn cropped(
    file: &[u8],
    crop: [f32; 4],
    target: (u32, u32),
    most: usize,
) -> Result<Vec<u8>, String> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped into the picture first"
    )]
    let made = with_opened(file, |picture| {
        let (width, height) = (picture.width(), picture.height());
        let left = (crop[0].max(0.0) as u32).min(width.saturating_sub(1));
        let top = (crop[1].max(0.0) as u32).min(height.saturating_sub(1));
        let across = (crop[2].round().max(1.0) as u32).min(width - left);
        let down = (crop[3].round().max(1.0) as u32).min(height - top);
        picture
            .crop_imm(left, top, across, down)
            .resize_exact(target.0, target.1, image::imageops::FilterType::Triangle)
            .into_rgb8()
    })?;
    for quality in [85, 75, 65, 55, 45, 35] {
        let encoded = jpeg(&made, quality)?;
        if encoded.len() <= most {
            return Ok(encoded);
        }
    }
    jpeg(&made, 30)
}

/// A banner made from an image file's bytes: the middle of it at a
/// banner's shape, small enough to travel in the comment that carries a
/// profile.
pub(crate) fn banner(file: &[u8]) -> Result<Vec<u8>, String> {
    let filled = with_opened(file, |picture| {
        picture
            .resize_to_fill(BANNER.0, BANNER.1, image::imageops::FilterType::Triangle)
            .into_rgb8()
    })?;
    jpeg(&filled, 80)
}

/// The shorter side of the copy a waiting file's tile shows: a 150 pixel
/// tile covered at twice its size. And the longest its other side may be,
/// for a picture far longer than it is wide.
const TILE_SIDE: u32 = 300;
const TILE_LONGEST: u32 = 1200;

/// What staging a file needs of a picture.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Staging {
    /// A small copy for its tile, a JPEG: its shorter side [`TILE_SIDE`],
    /// or all of it where it is smaller.
    pub tile: Option<Vec<u8>>,
    /// How many bytes it would go up as made smaller, where it would be.
    pub smaller: Option<u64>,
}

/// What staging shows of the picture in `file`, from one decode of it: its
/// tile, and the size it would go up as made smaller, worked out exactly by
/// making that copy.
///
/// The same decode also makes everything sending it needs: the smaller
/// copy itself, the small copy that stands in for it and the copy a stock
/// client is shown. Those are kept (see [`PREPARED`]), so that sending a
/// staged picture, the usual way one goes, decodes and encodes nothing
/// again: its first byte goes up as soon as the server says where.
pub(crate) fn staged(file: &[u8]) -> Staging {
    let (Some(kind), Some(natural)) = (mime(file), dimensions(file)) else {
        return Staging::default();
    };
    let made = with_opened(file, |picture| {
        let (width, height) = (picture.width().max(1), picture.height().max(1));
        let short = width.min(height);
        // Scaled so its shorter side is the tile's, its longer no longer
        // than the most; never enlarged.
        let scale = (f64::from(TILE_SIDE) / f64::from(short))
            .min(f64::from(TILE_LONGEST) / f64::from(width.max(height)))
            .min(1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "no larger than the side it was scaled down from"
        )]
        let side = |of: u32| ((f64::from(of) * scale).round() as u32).max(1);
        let tile = picture.thumbnail(side(width), side(height)).into_rgb8();
        let made = made_for_sending(kind, natural, picture, file, true);
        (tile, made)
    });
    let Ok((tile, made)) = made else {
        return Staging::default();
    };
    let prepared = made.encoded(natural, file);
    let smaller = prepared
        .smaller
        .as_ref()
        .and_then(|(_, bytes)| u64::try_from(bytes.len()).ok());
    keep_prepared(file, prepared);
    Staging {
        tile: jpeg(&tile, 85).ok(),
        smaller,
    }
}

/// What sending a picture needs, made from its decode and not yet encoded.
struct Made {
    /// The copy no larger than [`SHARED_SIDE`], where one was asked for and
    /// the picture is one to make smaller.
    small: Option<image::RgbImage>,
    stand_in: Option<image::RgbImage>,
    legacy: mumble_tauri_lib::engine_api::legacy_picture::LegacyPicture,
}

/// What sending the decoded `picture` (of `kind`, `natural` pixels, read
/// from `file`) needs: with `smaller`, a copy no larger than
/// [`SHARED_SIDE`]; and from that copy where there is one, since both are
/// smaller still, the stand-in and the copy a stock client is shown. The
/// whole picture is let go of here, before anything is encoded.
fn made_for_sending(
    kind: &str,
    natural: (u32, u32),
    picture: image::DynamicImage,
    file: &[u8],
    smaller: bool,
) -> Made {
    let shrink = smaller && made_smaller(kind, &picture);
    // The whole picture goes as soon as there is a smaller one.
    let picture = if shrink && natural.0.max(natural.1) > SHARED_SIDE {
        image::DynamicImage::ImageRgb8(picture.thumbnail(SHARED_SIDE, SHARED_SIDE).into_rgb8())
    } else {
        picture
    };
    let legacy = mumble_tauri_lib::engine_api::legacy_picture::LegacyPicture::new(&picture, file);
    let stand_in = (natural.0.max(natural.1) > STAND_IN_SIDE)
        .then(|| picture.thumbnail(STAND_IN_SIDE, STAND_IN_SIDE).into_rgb8());
    // The picture made smaller (scaled down where it is large, and as a
    // JPEG however large) stands in place of the whole one; any other goes
    // up as its file.
    let small = shrink.then(|| picture.into_rgb8());
    Made {
        small,
        stand_in,
        legacy,
    }
}

impl Made {
    /// Encoded, as it is kept and sent. A smaller copy that comes out no
    /// smaller than the `file` it was made from is no smaller copy.
    fn encoded(self, natural: (u32, u32), file: &[u8]) -> Prepared {
        Prepared {
            natural,
            smaller: self
                .small
                .and_then(|small| Some((small.dimensions(), jpeg(&small, 85).ok()?)))
                .filter(|(_, bytes)| bytes.len() < file.len()),
            stand_in: self.stand_in.and_then(|small| jpeg(&small, 78).ok()),
            legacy: self.legacy,
        }
    }
}

/// What sending one picture needs, encoded: made once, when it is staged.
#[derive(Clone)]
struct Prepared {
    /// How large the picture is, as it is.
    natural: (u32, u32),
    /// Its smaller copy, how large that is, where it has one.
    smaller: Option<((u32, u32), Vec<u8>)>,
    stand_in: Option<Vec<u8>>,
    legacy: mumble_tauri_lib::engine_api::legacy_picture::LegacyPicture,
}

impl Prepared {
    /// What goes up, with or without the smaller copy. Going up as it is,
    /// the stand-in and the stock client's copy made from the smaller copy
    /// serve as well: both are smaller still.
    fn outgoing(self, smaller: bool) -> Outgoing {
        let smaller = self.smaller.filter(|_| smaller);
        Outgoing {
            pixels: Some(smaller.as_ref().map_or(self.natural, |(size, _)| *size)),
            smaller: smaller.map(|(_, bytes)| bytes),
            stand_in: self.stand_in,
            legacy: Some(self.legacy),
        }
    }
}

/// The pictures staged most recently, with what sending each needs, by
/// what is in its file: a picture sent after it was staged (the usual way)
/// is not decoded again, and a file changed since is not mistaken for it.
/// A few only, newest last: each holds a megabyte or two.
static PREPARED: std::sync::Mutex<std::collections::VecDeque<(PreparedKey, Prepared)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
const PREPARED_MOST: usize = 8;

/// What a picture's file is known by in [`PREPARED`]: its length and a
/// hash of all of it.
type PreparedKey = (usize, u64);

fn prepared_key(file: &[u8]) -> PreparedKey {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    file.hash(&mut hasher);
    (file.len(), hasher.finish())
}

fn keep_prepared(file: &[u8], prepared: Prepared) {
    let key = prepared_key(file);
    let mut kept = PREPARED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    kept.retain(|(was, _)| *was != key);
    if kept.len() >= PREPARED_MOST {
        let _ = kept.pop_front();
    }
    kept.push_back((key, prepared));
}

/// What staging the picture in `file` made for sending it, if it was
/// staged lately. Kept on: a send that fails may be tried again.
fn prepared(file: &[u8]) -> Option<Prepared> {
    let key = prepared_key(file);
    PREPARED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(was, _)| *was == key)
        .map(|(_, prepared)| prepared.clone())
}

/// Whether a picture of this kind goes up made smaller when that is asked
/// for: one that nothing shows through and that does not move, however
/// large (a heavy PNG of a screen's size is far lighter as a JPEG). Where
/// that copy comes out no lighter, it is not used.
fn made_smaller(kind: &str, picture: &image::DynamicImage) -> bool {
    // What lets the page behind it through would lose that as a JPEG; an
    // animation would stop moving.
    kind != "image/gif" && !shows_through(picture)
}

/// Whether anything shows through `picture`: a channel for it is not
/// enough, since many a PNG carries one every pixel of which is opaque.
fn shows_through(picture: &image::DynamicImage) -> bool {
    use image::DynamicImage as D;
    match picture {
        D::ImageLumaA8(_) | D::ImageRgba8(_) => {
            picture.as_flat_samples_u8().is_none_or(|samples| {
                let channels = usize::from(samples.layout.channels);
                samples
                    .samples
                    .iter()
                    .skip(channels - 1)
                    .step_by(channels)
                    .any(|a| *a < u8::MAX)
            })
        }
        other => other.color().has_alpha(),
    }
}

/// The longer side a picture shared as a file is made no larger than,
/// where the sender asks for a smaller one; and the side of the small copy
/// that stands in for it in a conversation.
const SHARED_SIDE: u32 = 2560;
const STAND_IN_SIDE: u32 = 480;

/// What goes up when a picture is shared as a file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Outgoing {
    /// A smaller copy to send in its place, where one was asked for and
    /// the picture is large enough for it to be one: a JPEG.
    pub smaller: Option<Vec<u8>>,
    /// A small copy that stands in for it where it is shown: a JPEG.
    pub stand_in: Option<Vec<u8>>,
    /// How large what goes up is, in pixels.
    pub pixels: Option<(u32, u32)>,
    /// What a stock Mumble client is to be shown of it: made from the same
    /// decoded picture, no larger than a message's picture may be.
    pub legacy: Option<mumble_tauri_lib::engine_api::legacy_picture::LegacyPicture>,
}

/// What goes up for the picture in `file`: with `smaller`, a copy no
/// larger than [`SHARED_SIDE`] in its place; and a small one to stand in
/// for it. Nothing for a file that is no picture. An animation is never
/// made smaller: it would stop moving. A picture staged lately is not
/// decoded again: what staging it made is used. Otherwise it is decoded
/// once, turned the way up its camera said, and let go of once all of it
/// is made.
pub(crate) fn outgoing(file: &[u8], smaller: bool) -> Outgoing {
    let (Some(kind), Some(natural)) = (mime(file), dimensions(file)) else {
        return Outgoing::default();
    };
    if let Some(prepared) = prepared(file) {
        return prepared.outgoing(smaller);
    }
    match with_opened(file, |picture| {
        made_for_sending(kind, natural, picture, file, smaller)
    }) {
        Ok(made) => made.encoded(natural, file).outgoing(smaller),
        Err(_) => Outgoing {
            pixels: Some(natural),
            ..Outgoing::default()
        },
    }
}

/// The longer side of the picture kept for behind a conversation: as
/// much as a large window shows of it.
const WALL_SIDE: u32 = 1920;

/// The picture behind a conversation, made from an image file's bytes:
/// no larger than a window, whatever was chosen, since it is all of it
/// that is kept.
pub(crate) fn wallpaper(file: &[u8]) -> Result<Vec<u8>, String> {
    let kept = with_opened(file, |picture| {
        if picture.width().max(picture.height()) > WALL_SIDE {
            picture.thumbnail(WALL_SIDE, WALL_SIDE)
        } else {
            picture
        }
        .into_rgb8()
    })?;
    jpeg(&kept, 88)
}

/// `picture`, an encoded picture, as the address that holds it whole.
pub(crate) fn data_uri(picture: &[u8]) -> Option<String> {
    use base64::Engine as _;
    let mut address = format!("data:{};base64,", mime(picture)?);
    base64::engine::general_purpose::STANDARD.encode_string(picture, &mut address);
    Some(address)
}

/// How long the message carrying `encoded` bytes of picture is: the bytes
/// in base64, inside the tag around them.
fn message_len(encoded: usize, mime: &str) -> usize {
    encoded.div_ceil(3) * 4 + r#"<img src="data:;base64,"/>"#.len() + mime.len()
}

fn tag(encoded: &[u8], mime: &str) -> String {
    use base64::Engine as _;
    let mut html = String::with_capacity(message_len(encoded.len(), mime));
    html.push_str(r#"<img src="data:"#);
    html.push_str(mime);
    html.push_str(";base64,");
    base64::engine::general_purpose::STANDARD.encode_string(encoded, &mut html);
    html.push_str(r#""/>"#);
    html
}

/// The sides a picture too large for a message is scaled to fit, and the
/// JPEG qualities tried at each, best first.
const SIDES: &[u32] = &[1600, 1200, 900, 640, 480, 320, 200];
const QUALITIES: &[u8] = &[85, 70, 50];

/// The message that sends the picture in `file`: an `<img>` holding it.
///
/// A file that fits `limit` bytes of message goes as it is, so an
/// animation stays one. A larger one is scaled down and encoded as JPEG
/// until it fits. A `limit` of zero is no limit.
pub(crate) fn message_html(file: &[u8], limit: usize) -> Result<String, String> {
    let kind = mime(file).ok_or("That file is not a picture this can send.")?;
    if limit == 0 || message_len(file.len(), kind) <= limit {
        return Ok(tag(file, kind));
    }
    // Decoded whole once, alone, and kept only at the largest size tried.
    let largest = SIDES[0];
    let picture = with_opened(file, |picture| {
        if picture.width().max(picture.height()) > largest {
            picture.resize(largest, largest, image::imageops::FilterType::Triangle)
        } else {
            picture
        }
    })?;
    let mut encoded = Vec::new();
    for side in SIDES {
        // Never scaled up: a small picture that is heavy only loses quality.
        let scaled = if picture.width().max(picture.height()) > *side {
            picture.resize(*side, *side, image::imageops::FilterType::Triangle)
        } else {
            picture.clone()
        }
        .into_rgb8();
        for quality in QUALITIES {
            encoded.clear();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, *quality)
                .encode_image(&scaled)
                .map_err(|error| format!("The picture could not be encoded: {error}"))?;
            if message_len(encoded.len(), "image/jpeg") <= limit {
                return Ok(tag(&encoded, "image/jpeg"));
            }
        }
    }
    Err("That picture is too large for this server, however small it is made.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_file_becomes_a_small_face_and_a_banner() {
        let mut png = Vec::new();
        image::ImageBuffer::from_pixel(1200, 600, image::Rgb([200u8, 40, 40]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("a png");
        let face = avatar(&png).expect("a face");
        assert!(face.starts_with(&[0xff, 0xd8, 0xff]), "a jpeg");
        assert_eq!(dimensions(&face), Some((256, 128)), "scaled to fit");
        assert!(face.len() < 64 * 1024, "well under a server's limit");
        assert!(avatar(b"not a picture").is_err());
        // A banner is filled, whatever shape the picture was.
        let over = banner(&png).expect("a banner");
        assert_eq!(dimensions(&over), Some((680, 240)));
        assert!(over.len() < 64 * 1024);
        let address = data_uri(&over).expect("an address");
        assert!(address.starts_with("data:image/jpeg;base64,/9j/"));
        assert_eq!(data_uri(b"words"), None);
        // Shared as a file: nothing is made of what is small already.
        let made = outgoing(&png, true);
        assert_eq!(made.smaller, None);
        assert_eq!(made.stand_in, outgoing(&png, false).stand_in);
        assert_eq!(made.pixels, Some((1200, 600)));
        // And from the same picture, what a stock client is shown.
        assert_eq!(made.legacy.map(|legacy| legacy.size()), Some((1200, 600)));
        assert!(
            outgoing(&png, true).stand_in.is_some(),
            "but a small copy is"
        );
        assert_eq!(outgoing(b"words", true), Outgoing::default());
        // What goes behind a conversation is no larger than a window.
        let mut large = Vec::new();
        image::ImageBuffer::from_pixel(4000, 1000, image::Rgb([9u8, 9, 9]))
            .write_to(
                &mut std::io::Cursor::new(&mut large),
                image::ImageFormat::Png,
            )
            .expect("a png");
        // A large one is made smaller where that is asked for, and says
        // how large what goes up is.
        let shared = outgoing(&large, true);
        let smaller = shared.smaller.expect("a smaller copy");
        assert_eq!(dimensions(&smaller), Some((2560, 640)));
        assert_eq!(shared.pixels, Some((2560, 640)));
        assert_eq!(outgoing(&large, false).pixels, Some((4000, 1000)));
        assert!(outgoing(&large, false).smaller.is_none());
        let wall = wallpaper(&large).expect("a wallpaper");
        assert_eq!(dimensions(&wall), Some((1920, 480)));
        assert_eq!(
            dimensions(&wallpaper(&png).expect("as it is")),
            Some((1200, 600))
        );
    }

    #[test]
    fn a_picture_covers_its_room_at_its_own_shape() {
        assert_eq!(covering((100, 160), (200.0, 200.0)), (200.0, 320.0));
        assert_eq!(covering((160, 100), (200.0, 200.0)), (320.0, 200.0));
        assert_eq!(covering((50, 50), (200.0, 100.0)), (200.0, 200.0));
        // Smaller than the room: enlarged to fill it, where fitting never is.
        assert_eq!(covering((10, 10), (40.0, 20.0)), (40.0, 40.0));
    }

    /// A picture that compresses badly: `side` square, every pixel its own.
    fn noisy_png(side: u32) -> Vec<u8> {
        let mut seed = 0x2545_f491_u32;
        let picture = image::RgbImage::from_fn(side, side, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [r, g, b, _] = seed.to_le_bytes();
            image::Rgb([r, g, b])
        });
        let mut file = Vec::new();
        image::DynamicImage::ImageRgb8(picture)
            .write_to(
                &mut std::io::Cursor::new(&mut file),
                image::ImageFormat::Png,
            )
            .expect("a png");
        file
    }

    #[test]
    fn a_picture_that_fits_is_sent_as_it_is() {
        let file = noisy_png(8);
        let html = message_html(&file, 0).expect("a message");
        assert!(html.starts_with(r#"<img src="data:image/png;base64,"#));
        assert_eq!(html.len(), message_len(file.len(), "image/png"));
        assert_eq!(
            message_html(&file, html.len()).as_deref(),
            Ok(html.as_str())
        );
        // And it is read back as the same picture.
        let rich = crate::rich::Rich::parse(&html);
        assert_eq!(rich.images, [file]);
    }

    #[test]
    fn a_picture_too_large_is_scaled_until_it_fits() {
        let file = noisy_png(400);
        let limit = 128 * 1024;
        assert!(
            message_len(file.len(), "image/png") > limit,
            "too large as it is"
        );
        let html = message_html(&file, limit).expect("a message");
        assert!(html.len() <= limit);
        assert!(html.starts_with(r#"<img src="data:image/jpeg;base64,"#));
        assert!(message_html(&file, 600).is_err(), "nothing fits in that");
        assert!(message_html(b"not a picture", 0).is_err());
    }

    #[test]
    fn a_picture_says_how_large_it_is_and_is_fitted_without_growing() {
        assert_eq!(dimensions(&noisy_png(12)), Some((12, 12)));
        assert_eq!(dimensions(b"\x89PNG\r\n\x1a\n...."), None, "only a header");
        assert_eq!(dimensions(b""), None);
        // Wider than the room: the width is what limits it.
        assert_eq!(fitted((840, 320), (420.0, 320.0)), (420.0, 160.0));
        // Taller than the room: the height is.
        assert_eq!(fitted((320, 640), (420.0, 320.0)), (160.0, 320.0));
        assert_eq!(fitted((40, 20), (420.0, 320.0)), (40.0, 20.0), "not grown");
    }

    #[test]
    fn a_picture_is_recognised_by_its_first_bytes() {
        let format = |bytes: &[u8]| picture(bytes.to_vec()).map(|image| image.format());
        assert_eq!(
            format(b"\x89PNG\r\n\x1a\n...."),
            Some(gpui::ImageFormat::Png)
        );
        assert_eq!(
            format(b"\xff\xd8\xff\xe0...."),
            Some(gpui::ImageFormat::Jpeg)
        );
        assert_eq!(format(b"GIF89a...."), Some(gpui::ImageFormat::Gif));
        assert_eq!(
            format(b"RIFF\x00\x00\x00\x00WEBPVP8 "),
            Some(gpui::ImageFormat::Webp)
        );
        assert_eq!(format(b"<html>"), None, "not a picture");
        assert_eq!(format(b""), None);
    }

    #[test]
    fn two_pictures_asked_for_at_once_are_decoded_one_after_the_other() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let file = noisy_png(64);
        let (inside, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        // How many are decoded while this one is, at the most.
        let read = || {
            with_opened(&file, |picture| {
                let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(40));
                let _ = inside.fetch_sub(1, Ordering::SeqCst);
                picture.width()
            })
        };
        std::thread::scope(|scope| {
            let readers: Vec<_> = (0..4).map(|_| scope.spawn(read)).collect();
            for reader in readers {
                assert_eq!(reader.join().expect("a reader"), Ok(64));
            }
        });
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two decoded at once");
    }

    #[test]
    fn a_staged_picture_gets_a_tile_and_the_size_it_would_go_up_as() {
        let mut large = Vec::new();
        image::ImageBuffer::from_pixel(4000, 1000, image::Rgb([9u8, 90, 9]))
            .write_to(
                &mut std::io::Cursor::new(&mut large),
                image::ImageFormat::Png,
            )
            .expect("a png");
        let staging = staged(&large);
        let tile = staging.tile.expect("a tile");
        // Its shorter side is the tile's, its longer within the most.
        assert_eq!(dimensions(&tile), Some((1200, 300)));
        let smaller = outgoing(&large, true).smaller.expect("a smaller copy");
        assert_eq!(staging.smaller, u64::try_from(smaller.len()).ok());
        // A small one is shown whole. It is not scaled, but a PNG lighter
        // as a JPEG goes up as one; one that would come out heavier does not.
        let noisy = noisy_png(40);
        let small = staged(&noisy);
        assert_eq!(small.tile.as_deref().and_then(dimensions), Some((40, 40)));
        assert!(
            small
                .smaller
                .is_some_and(|made| made < u64::try_from(noisy.len()).unwrap_or(u64::MAX))
        );
        let made = outgoing(&noisy, true);
        assert_eq!(made.pixels, Some((40, 40)), "not scaled");
        let mut flat = Vec::new();
        image::ImageBuffer::from_pixel(40, 40, image::Rgb([7u8, 7, 7]))
            .write_to(
                &mut std::io::Cursor::new(&mut flat),
                image::ImageFormat::Png,
            )
            .expect("a png");
        assert_eq!(staged(&flat).smaller, None, "lighter as it is");
        // An alpha channel nothing shows through is no reason to keep a PNG;
        // one pixel that does show through is.
        let rgba = |alpha: u8| {
            let mut png = Vec::new();
            image::RgbaImage::from_fn(64, 64, |x, y| {
                let a = if (x, y) == (0, 0) { alpha } else { u8::MAX };
                image::Rgba([
                    ((x * 37) ^ (y * 91)) as u8,
                    (x * y) as u8,
                    (y * 53) as u8,
                    a,
                ])
            })
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("a png");
            png
        };
        assert!(
            staged(&rgba(u8::MAX)).smaller.is_some(),
            "opaque throughout"
        );
        assert_eq!(staged(&rgba(0)).smaller, None, "one pixel shows through");
        assert_eq!(staged(b"words"), Staging::default());
    }

    #[test]
    fn a_staged_picture_goes_up_as_staging_made_it() {
        // A colour no other test uses: what is kept is found by the file.
        let mut large = Vec::new();
        image::ImageBuffer::from_pixel(3000, 700, image::Rgb([201u8, 17, 77]))
            .write_to(
                &mut std::io::Cursor::new(&mut large),
                image::ImageFormat::Png,
            )
            .expect("a png");
        let decoded = outgoing(&large, true);
        assert!(prepared(&large).is_none(), "not staged yet");
        let staging = staged(&large);
        assert!(prepared(&large).is_some(), "kept for sending");
        // Made smaller, it goes up exactly as decoding it again would make it.
        let sent = outgoing(&large, true);
        assert_eq!(sent.smaller, decoded.smaller);
        assert_eq!(sent.stand_in, decoded.stand_in);
        assert_eq!(sent.pixels, decoded.pixels);
        // A legacy copy is equal only to itself: compared by what it is.
        assert_eq!(
            format!("{:?}", sent.legacy),
            format!("{:?}", decoded.legacy)
        );
        assert_eq!(
            staging.smaller,
            sent.smaller
                .as_ref()
                .and_then(|bytes| u64::try_from(bytes.len()).ok())
        );
        // As it is, it goes as its own file, with the same small copies.
        let whole = outgoing(&large, false);
        assert_eq!(whole.smaller, None);
        assert_eq!(whole.pixels, Some((3000, 700)));
        assert_eq!(whole.stand_in, sent.stand_in);
        // Another file is not mistaken for it.
        let mut other = large.clone();
        other.push(0);
        assert!(prepared(&other).is_none());
    }
}
