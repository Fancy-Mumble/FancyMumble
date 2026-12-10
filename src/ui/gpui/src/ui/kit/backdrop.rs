//! A surface filled with one of the theme's gradient stacks.

use std::sync::Arc;

use gpui::{
    App, Bounds, ContentMask, Global, Hsla, IntoElement, Pixels, Styled, Window, canvas,
    prelude::FluentBuilder as _, px,
};

use crate::paint::{Paint, Picture, SHRINK};

/// How many pictures are kept. The window, the conversation and a few
/// floating sheets are on screen at once; a resize or a theme change makes
/// new ones and lets the oldest go.
const KEPT: usize = 12;

/// A picture, and what it was painted from.
#[derive(Debug)]
struct Baked {
    paint: Arc<Paint>,
    ground: Hsla,
    /// The area it was drawn for, in whole pixels.
    area: (i32, i32),
    /// How much smaller than that area it is.
    shrink: f32,
    picture: Picture,
}

/// The pictures drawn so far, newest last.
#[derive(Debug, Default)]
struct Kept(Vec<Baked>);

impl Global for Kept {}

/// The picture of `paint` over `ground` for an area this size, `shrink`
/// times smaller: the one kept, or a new one, with the oldest let go of to
/// make room.
fn picture(
    paint: &Arc<Paint>,
    ground: Hsla,
    (width, height): (f32, f32),
    shrink: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Picture> {
    #[expect(clippy::cast_possible_truncation, reason = "a length on screen")]
    let area = (width.round() as i32, height.round() as i32);
    let kept = &mut cx.default_global::<Kept>().0;
    let found = kept.iter().position(|baked| {
        baked.area == area
            && baked.shrink.to_bits() == shrink.to_bits()
            && baked.ground == ground
            && Arc::ptr_eq(&baked.paint, paint)
    });
    if let Some(at) = found {
        // Used again: the last to be let go.
        let baked = kept.remove(at);
        let picture = baked.picture.clone();
        kept.push(baked);
        return Some(picture);
    }
    let picture = paint.picture(width, height, shrink, ground.into())?;
    if kept.len() >= KEPT {
        // It would otherwise stay in the atlas for as long as the window
        // lives.
        let _ = window.drop_image(kept.remove(0).picture.image);
    }
    kept.push(Baked {
        paint: Arc::clone(paint),
        ground,
        area,
        shrink,
        picture: picture.clone(),
    });
    Some(picture)
}

/// A gradient backdrop: absolutely placed, filling its parent, painted with
/// `paint` over `ground`, its corners rounded by `corner`. Put it first
/// among the children of a `relative()` parent.
///
/// With an `edge`, it is the surface's hairline as well: the parent then
/// has a one-pixel border of no colour, the backdrop covers it, and the
/// hairline is drawn over the picture's edge. Placed inside the border, the
/// picture left a pixel of bare ground between the two.
///
/// The picture is drawn once for a size and kept. Translucent chrome goes
/// over it as an ordinary background colour: the renderer blends in the
/// colours' own encoding, as a browser does, so a theme's `rgba()` surfaces
/// come out the shade the theme means.
pub(crate) fn backdrop(
    paint: &Arc<Paint>,
    ground: Hsla,
    corner: Pixels,
    edge: Option<Hsla>,
) -> impl IntoElement + use<> {
    let paint = Arc::clone(paint);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            paint_picture(&paint, ground, corner, bounds, window, cx);
            if let Some(edge) = edge {
                window.paint_quad(gpui::quad(
                    bounds,
                    corner,
                    gpui::transparent_black(),
                    px(1.0),
                    edge,
                    gpui::BorderStyle::Solid,
                ));
            }
        },
    )
    .absolute()
    .when(edge.is_some(), |canvas| {
        canvas
            .top(px(-1.0))
            .left(px(-1.0))
            .right(px(-1.0))
            .bottom(px(-1.0))
    })
    .when(edge.is_none(), |canvas| canvas.top_0().left_0().size_full())
}

/// The picture of `paint` over `ground`, filling `bounds`.
fn paint_picture(
    paint: &Arc<Paint>,
    ground: Hsla,
    corner: Pixels,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if paint.is_empty() {
        return;
    }
    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    // A rounded surface cannot have the picture's margin clipped off
    // (see below), so its picture is drawn a cell to a device pixel:
    // what its edge picks up from its neighbours in the atlas then
    // stays within the hairline the surface's border covers. Drawn
    // small and stretched, the edge smeared a neighbour - an avatar,
    // a banner - a whole cell into the surface.
    let shrink = if corner > px(0.0) {
        1.0 / window.scale_factor()
    } else {
        SHRINK
    };
    let Some(picture) = picture(paint, ground, size, shrink, window, cx) else {
        return;
    };
    // A cell past the surface each way, and clipped to it.
    let (across, down) = picture.margin;
    let spread = bounds.extend(gpui::Edges {
        top: px(down),
        bottom: px(down),
        left: px(across),
        right: px(across),
    });
    if corner > px(0.0) {
        // Rounded: the picture itself is cut to the surface, which
        // costs it the cell of margin, and the device pixel at the
        // edge is hidden under the surface's own border.
        let _ = window.paint_image(
            bounds,
            bounds,
            gpui::Corners::all(corner),
            picture.image,
            0,
            false,
        );
        return;
    }
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let _ = window.paint_image(
            spread,
            spread,
            gpui::Corners::default(),
            picture.image,
            0,
            false,
        );
    });
}
