//! Covers drawn at their device-pixel size: GPUI scales images with no
//! mipmaps, so a cover is drawn from the smallest file at least as big as the
//! frame it fills.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Div, Img, ObjectFit, Pixels, Resource, Window, canvas, img, point, size,
};
use tape_app::Artwork;

use crate::components::track_row::prepaint_at;
use crate::theme::theme;

/// The file path to draw a cover `size` logical pixels wide at `scale_factor`,
/// borrowed from `artwork` without allocating.
pub(crate) fn artwork_path(
    artwork: Option<&Artwork>,
    size: f32,
    scale_factor: f32,
) -> Option<&Path> {
    let edge = (size * scale_factor).ceil() as u32;
    artwork?.path(edge)
}

/// The file to draw a cover `size` logical pixels wide, for an element that
/// already knows its size (one that lays itself out).
pub(crate) fn artwork_file(
    artwork: Option<&Artwork>,
    size: f32,
    window: &Window,
) -> Option<PathBuf> {
    artwork_path(artwork, size, window.scale_factor()).map(Path::to_path_buf)
}

/// Bounded path-to-`Resource` cache for direct-painted catalog items.
///
/// Keyed strictly on the live resolved file path (never caching `None` or
/// binding artwork to an item id/index), so artwork arrival, replacement,
/// removal, thumbnail creation, and scale/size changes take effect immediately.
#[derive(Default)]
pub(crate) struct CoverResourceCache {
    resources: HashMap<PathBuf, Resource>,
}

impl CoverResourceCache {
    const MAX_ENTRIES: usize = 2048;

    pub(crate) fn resolve(
        &mut self,
        artwork: Option<&Artwork>,
        size: f32,
        scale_factor: f32,
    ) -> Option<Resource> {
        let path = artwork_path(artwork, size, scale_factor)?;
        if let Some(resource) = self.resources.get(path) {
            return Some(resource.clone());
        }
        if self.resources.len() >= Self::MAX_ENTRIES {
            self.resources.clear();
        }
        let owned = path.to_path_buf();
        let resource = Resource::from(owned.clone());
        self.resources.insert(owned, resource.clone());
        Some(resource)
    }

    pub(crate) fn resolve_for_window(
        &mut self,
        artwork: Option<&Artwork>,
        size: f32,
        window: &Window,
    ) -> Option<Resource> {
        self.resolve(artwork, size, window.scale_factor())
    }
}

/// An image filling the frame it is in, from the file that suits the size
/// layout gave that frame. `style` adds the fit and the rounding.
pub(crate) fn artwork_img(
    artwork: &Artwork,
    style: impl FnOnce(Img) -> Img + 'static,
) -> AnyElement {
    let artwork = artwork.clone();
    canvas(
        move |bounds, window, cx| {
            let side = bounds.size.width.max(bounds.size.height).as_f32();
            let path = artwork_file(Some(&artwork), side, window)?;
            let mut image = style(img(path).size_full()).into_any_element();
            prepaint_at(&mut image, bounds, window, cx);
            Some(image)
        },
        |_, image, window, cx| {
            if let Some(mut image) = image {
                image.paint(window, cx);
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// A cover in `frame`, or a note in its place without one. Callers keep the
/// frame's sizing and typography for both images and notes; `fit` places the
/// image in the frame.
pub(crate) fn artwork(
    artwork: Option<&Artwork>,
    fit: ObjectFit,
    frame: impl Fn() -> Div + Clone + 'static,
) -> AnyElement {
    let fallback_frame = frame.clone();
    let fallback = move || {
        let t = theme();
        fallback_frame()
            .bg(t.artwork_fallback_bg)
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.artwork_fallback_text)
            .child("♪")
            .into_any_element()
    };
    match artwork {
        Some(artwork) => frame()
            .overflow_hidden()
            .child(artwork_img(artwork, move |image| {
                image.object_fit(fit).with_fallback(fallback)
            }))
            .into_any_element(),
        None => fallback(),
    }
}

/// Where `frame`'s image of width over height `ratio` is drawn: covering the
/// frame, centred horizontally, and showing the top of the photo (faces)
/// rather than its centre: a quarter of what overflows vertically is cut
/// above, the rest below.
fn anchored_cover(frame: Bounds<Pixels>, ratio: f32) -> Bounds<Pixels> {
    let frame_ratio = frame.size.width / frame.size.height;
    let drawn = if ratio > frame_ratio {
        size(frame.size.height * ratio, frame.size.height)
    } else {
        size(frame.size.width, frame.size.width / ratio)
    };
    let overflow = drawn - frame.size;
    Bounds::new(
        frame.origin - point(overflow.width * 0.5, overflow.height * 0.25),
        drawn,
    )
}

/// A photo of width over height `ratio` in `frame` (see [`artwork`]), cropped
/// as [`anchored_cover`] says, or a note without one.
pub(crate) fn artwork_anchored(
    artwork_files: Option<&Artwork>,
    ratio: f32,
    frame: impl Fn() -> Div + Clone + 'static,
) -> AnyElement {
    let Some(files) = artwork_files.cloned() else {
        return artwork(None, ObjectFit::Cover, frame);
    };
    // The fallback colour shows when the file fails to load.
    frame()
        .bg(theme().artwork_fallback_bg)
        .overflow_hidden()
        .child(
            canvas(
                move |bounds, window, cx| {
                    let drawn = anchored_cover(bounds, ratio);
                    // A file's edge is its shorter side.
                    let side = drawn.size.width.min(drawn.size.height).as_f32();
                    let path = artwork_file(Some(&files), side, window)?;
                    let mut image = img(path)
                        .object_fit(ObjectFit::Fill)
                        .size_full()
                        .into_any_element();
                    prepaint_at(&mut image, drawn, window, cx);
                    Some(image)
                },
                |_, image, window, cx| {
                    if let Some(mut image) = image {
                        image.paint(window, cx);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    fn frame(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(10.), px(20.)), size(px(width), px(height)))
    }

    #[test]
    fn a_wide_photo_is_cut_at_the_sides_equally() {
        let drawn = anchored_cover(frame(100., 100.), 2.);
        assert_eq!(drawn.size, size(px(200.), px(100.)));
        assert_eq!(drawn.origin, point(px(-40.), px(20.)));
    }

    #[test]
    fn a_tall_photo_keeps_its_top() {
        let drawn = anchored_cover(frame(100., 100.), 0.5);
        assert_eq!(drawn.size, size(px(100.), px(200.)));
        assert_eq!(drawn.origin, point(px(10.), px(-5.)));
    }

    fn resource_path(res: Option<Resource>) -> Option<PathBuf> {
        match res {
            Some(Resource::Path(path)) => Some(path.to_path_buf()),
            _ => None,
        }
    }

    #[test]
    fn cover_resource_cache_reflects_arrival_change_thumbnail_and_removal() {
        let mut cache = CoverResourceCache::default();
        let size = tape_app::ImageSize {
            width: 1000,
            height: 1000,
        };

        // Initially absent: never caches None.
        assert!(cache.resolve(None, 40., 1.).is_none());

        // Original arrives without thumbnails yet.
        let orig_a = PathBuf::from("/covers/a-orig.jpg");
        let art_a_orig = Artwork {
            thumbnails: vec![],
            original: Some(orig_a.clone()),
            size,
        };
        assert_eq!(
            resource_path(cache.resolve(Some(&art_a_orig), 40., 1.)),
            Some(orig_a.clone())
        );

        // Thumbnail becomes available for the same artwork: picks thumbnail immediately.
        let thumb_64 = PathBuf::from("/covers/a-64.jpg");
        let thumb_256 = PathBuf::from("/covers/a-256.jpg");
        let art_a_thumbs = Artwork {
            thumbnails: vec![(64, thumb_64.clone()), (256, thumb_256.clone())],
            original: Some(orig_a),
            size,
        };
        assert_eq!(
            resource_path(cache.resolve(Some(&art_a_thumbs), 40., 1.)),
            Some(thumb_64.clone())
        );
        // Scale factor / larger size selects larger thumbnail immediately.
        assert_eq!(
            resource_path(cache.resolve(Some(&art_a_thumbs), 200., 1.)),
            Some(thumb_256.clone())
        );
        assert_eq!(
            resource_path(cache.resolve(Some(&art_a_thumbs), 40., 2.)),
            Some(thumb_256)
        );

        // Cover changes to a new blob: picks new path immediately.
        let thumb_b = PathBuf::from("/covers/b-64.jpg");
        let art_b = Artwork {
            thumbnails: vec![(64, thumb_b.clone())],
            original: None,
            size,
        };
        assert_eq!(
            resource_path(cache.resolve(Some(&art_b), 40., 1.)),
            Some(thumb_b)
        );

        // Cover removed: returns None immediately.
        assert!(cache.resolve(None, 40., 1.).is_none());

        // Cache hit reuses the exact same Arc<Path>.
        let first = cache.resolve(Some(&art_a_thumbs), 40., 1.);
        let second = cache.resolve(Some(&art_a_thumbs), 40., 1.);
        match (first, second) {
            (Some(Resource::Path(a)), Some(Resource::Path(b))) => {
                assert!(std::sync::Arc::ptr_eq(&a, &b));
                assert_eq!(&*a, thumb_64.as_path());
            }
            _ => panic!("expected Resource::Path"),
        }
    }
}
