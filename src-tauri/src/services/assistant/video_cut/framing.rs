//! All dimensions are even, with a 10% inset. Keep the user's complete
//! source in the area between the upper and lower graphic bands in safe mode.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Shape {
    #[default]
    Portrait,
    Landscape,
    Square,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Fit {
    #[default]
    Contain,
    Safe,
    Cover,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Anchor {
    #[default]
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Framing {
    shape: Shape,
    fit: Fit,
    anchor: Anchor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    match_edges: Option<bool>,
}

pub(super) struct Bounds {
    pub width: u32,
    pub height: u32,
    pub title_y: u32,
    pub caption_y: u32,
}
impl Bounds {
    pub fn inset_x(&self) -> u32 {
        self.width / 10
    }
    pub fn inset_y(&self) -> u32 {
        self.height / 10
    }
    pub fn text_x(&self) -> u32 {
        (self.width - 576) / 2
    }
    fn product(&self, logo: bool, title: bool, captions: bool) -> (u32, u32, u32) {
        let mut y = self.inset_y();
        if logo {
            y = y.max(self.inset_y() + 96 + 16);
        }
        if title {
            y = y.max(self.title_y + 80 + 16);
        }
        let end = if captions {
            self.caption_y - 16
        } else {
            self.height - self.inset_y()
        };
        (self.width - 2 * self.inset_x(), end - y, y)
    }
}

impl Framing {
    // None is the untouched default, including a local draft made before
    // filming. An explicit contain choice must continue to use black padding.
    pub(super) fn manual(mut self) -> Self {
        self.match_edges = Some(self.match_edges());
        self
    }

    pub(super) fn for_mixed_cut(mut self) -> Self {
        if self.fit == Fit::Contain {
            self.match_edges.get_or_insert(true);
        }
        self
    }

    pub(super) fn match_edges(self) -> bool {
        self.match_edges == Some(true) && self.fit == Fit::Contain
    }

    pub(super) fn bounds(self) -> Bounds {
        let (width, height, title_y, caption_y) = match self.shape {
            Shape::Portrait => (720, 1280, 264, 1040),
            Shape::Landscape => (1280, 720, 72, 552),
            Shape::Square => (960, 960, 216, 768),
        };
        Bounds {
            width,
            height,
            title_y,
            caption_y,
        }
    }
    pub(super) fn filter(self, index: usize, logo: bool, title: bool, captions: bool) -> String {
        let bounds = self.bounds();
        let (w, h) = (bounds.width, bounds.height);
        let (x, y) = match self.anchor {
            Anchor::Center => ("(iw-ow)/2", "(ih-oh)/2"),
            Anchor::Left => ("0", "(ih-oh)/2"),
            Anchor::Right => ("iw-ow", "(ih-oh)/2"),
            Anchor::Top => ("(iw-ow)/2", "0"),
            Anchor::Bottom => ("(iw-ow)/2", "ih-oh"),
        };
        let full = format!("crop='min(iw,ih*{w}/{h})':'min(ih,iw*{h}/{w})':{x}:{y},scale={w}:{h}");
        let fit = |w: u32, h: u32| {
            format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2")
        };
        match self.fit {
            Fit::Contain => format!("{},pad={w}:{h}:(ow-iw)/2:(oh-ih)/2", fit(w, h)),
            Fit::Cover => full,
            Fit::Safe => {
                let (fw, fh, top) = bounds.product(logo, title, captions);
                let front = fit(fw, fh);
                format!("split=2[bg{index}][fg{index}];[bg{index}]{full},setsar=1,boxblur=20:1[blur{index}];[fg{index}]{front},setsar=1[item{index}];[blur{index}][item{index}]overlay=x=(W-w)/2:y={top}+({fh}-h)/2:shortest=1")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_cut_framing_reserves_margins_for_product_logo_and_each_label() {
        for shape in [Shape::Portrait, Shape::Landscape, Shape::Square] {
            let b = Framing {
                shape,
                ..Default::default()
            }
            .bounds();
            let (width, height, top) = b.product(true, true, true);
            assert_eq!(width * 10, b.width * 8);
            assert!(height >= 320);
            assert!(top >= b.inset_y() + 96 && top >= b.title_y + 80);
            assert!(top + height <= b.caption_y);
            assert!(b.caption_y + 80 <= b.height - b.inset_y());
            assert!(b.text_x() >= b.inset_x());
            assert!(b.title_y >= b.inset_y() + 96 || b.text_x() >= b.inset_x() + 144);
        }
    }
}
