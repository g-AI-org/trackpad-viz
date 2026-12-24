use std::f32::consts::FRAC_PI_2;

/// Distinct high-contrast color palette per multi-touch slot (RGB in 0..1).
pub const SLOT_COLORS: [[f32; 3]; 10] = [
    [0.24, 0.84, 0.96], // #0 cyan
    [1.00, 0.68, 0.22], // #1 amber
    [0.34, 0.92, 0.56], // #2 emerald
    [0.98, 0.42, 0.62], // #3 rose
    [0.68, 0.54, 1.00], // #4 violet
    [0.98, 0.88, 0.28], // #5 lemon
    [0.36, 0.66, 1.00], // #6 sky
    [1.00, 0.46, 0.34], // #7 coral
    [0.52, 0.94, 0.84], // #8 mint
    [0.92, 0.58, 0.96], // #9 orchid
];

pub fn slot_color(slot: usize) -> [f32; 3] {
    SLOT_COLORS[slot % SLOT_COLORS.len()]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisInfo {
    pub min: i32,
    pub max: i32,
    /// Units per millimeter (0 if unknown).
    pub resolution: i32,
}

impl AxisInfo {
    pub fn span(self) -> f32 {
        let diff = (self.max as i64 - self.min as i64).abs();
        if diff == 0 {
            1.0
        } else {
            diff as f32
        }
    }

    pub fn normalize(self, value: i32) -> f32 {
        let t = (value as i64 - self.min as i64) as f32 / self.span();
        t.clamp(0.0, 1.0)
    }

    pub fn length_mm(self) -> Option<f32> {
        if self.resolution > 0 {
            Some(self.span() / self.resolution as f32)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackpadInfo {
    pub name: String,
    pub path: String,
    pub x: AxisInfo,
    pub y: AxisInfo,
    pub slot_count: usize,
    pub touch_major: Option<AxisInfo>,
    pub touch_minor: Option<AxisInfo>,
    pub width_major: Option<AxisInfo>,
    pub width_minor: Option<AxisInfo>,
    pub orientation: Option<AxisInfo>,
    pub pressure: Option<AxisInfo>,
    pub has_mt: bool,
    pub is_buttonpad: bool,
}

impl TrackpadInfo {
    /// Default geometry matching Apple MacBookPro9,2 `bcm5974` (used for `--demo` / tests).
    pub fn synthetic_bcm5974() -> Self {
        Self {
            name: "bcm5974 (demo)".to_string(),
            path: "synthetic".to_string(),
            x: AxisInfo {
                min: -4750,
                max: 5280,
                resolution: 94,
            },
            y: AxisInfo {
                min: -150,
                max: 6730,
                resolution: 92,
            },
            slot_count: 16,
            touch_major: Some(AxisInfo {
                min: 0,
                max: 2048,
                resolution: 0,
            }),
            touch_minor: Some(AxisInfo {
                min: 0,
                max: 2048,
                resolution: 0,
            }),
            width_major: Some(AxisInfo {
                min: 0,
                max: 2048,
                resolution: 0,
            }),
            width_minor: Some(AxisInfo {
                min: 0,
                max: 2048,
                resolution: 0,
            }),
            orientation: Some(AxisInfo {
                min: -16384,
                max: 16384,
                resolution: 0,
            }),
            pressure: None,
            has_mt: true,
            is_buttonpad: true,
        }
    }

    /// Physical `(width_mm, height_mm)` derived from evdev resolutions, falling back to ~106.7x74.8 mm.
    pub fn physical_size_mm(&self) -> (f32, f32) {
        match (self.x.length_mm(), self.y.length_mm()) {
            (Some(w), Some(h)) if w > 5.0 && h > 5.0 => (w, h),
            _ => {
                let ratio = (self.x.span() / self.y.span()).clamp(0.7, 2.2);
                (75.0 * ratio, 75.0)
            }
        }
    }

    pub fn aspect_ratio(&self) -> f32 {
        let (w, h) = self.physical_size_mm();
        (w / h).clamp(0.6, 2.5)
    }

    pub fn normalize_xy(&self, raw_x: i32, raw_y: i32) -> (f32, f32) {
        (self.x.normalize(raw_x), self.y.normalize(raw_y))
    }

    pub fn to_mm(&self, raw_x: i32, raw_y: i32) -> (f32, f32) {
        let (nx, ny) = self.normalize_xy(raw_x, raw_y);
        let (w, h) = self.physical_size_mm();
        (nx * w, ny * h)
    }

    /// Computes normalized contact/tool radii as fractions of trackpad **height**
    /// (so a circular touch stays circular on screen) and rotation angle in radians.
    pub fn contact_ellipse(
        &self,
        touch_major: i32,
        touch_minor: i32,
        width_major: i32,
        width_minor: i32,
        orientation: i32,
    ) -> EllipseGeometry {
        let default_r = 0.068; // ~5.1 mm radius (~10 mm fingertip diameter on 75 mm tall pad)

        let scale_axis = |val: i32, axis: Option<AxisInfo>, fallback: f32, max_frac: f32| -> f32 {
            match axis {
                Some(info) if val > 0 && info.max > 0 => {
                    let frac = (val as f32 / info.max as f32).clamp(0.0, 1.0);
                    (0.024 + frac * max_frac).clamp(0.024, max_frac + 0.03)
                }
                _ => fallback,
            }
        };

        let rx_major = scale_axis(touch_major, self.touch_major, default_r, 0.22);
        let rx_minor = if touch_minor > 0 && self.touch_minor.is_some() {
            scale_axis(touch_minor, self.touch_minor, rx_major * 0.85, 0.22).min(rx_major)
        } else {
            rx_major * 0.88
        };

        let outer_major = if width_major > 0 && self.width_major.is_some() {
            scale_axis(width_major, self.width_major, rx_major * 1.35, 0.28).max(rx_major * 1.12)
        } else {
            rx_major * 1.32
        };
        let outer_minor = if width_minor > 0 && self.width_minor.is_some() {
            scale_axis(width_minor, self.width_minor, rx_minor * 1.35, 0.28)
                .min(outer_major)
                .max(rx_minor * 1.12)
        } else {
            (rx_minor * 1.32).min(outer_major)
        };

        let angle_rad = match self.orientation {
            Some(info) => {
                let bound = info.max.abs().max(info.min.abs()).max(1) as f32;
                (orientation as f32 / bound).clamp(-1.0, 1.0) * FRAC_PI_2
            }
            None => 0.0,
        };

        EllipseGeometry {
            contact_major: rx_major,
            contact_minor: rx_minor,
            halo_major: outer_major,
            halo_minor: outer_minor,
            angle_rad,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EllipseGeometry {
    /// Semi-major radius as fraction of trackpad height.
    pub contact_major: f32,
    /// Semi-minor radius as fraction of trackpad height.
    pub contact_minor: f32,
    /// Outer approach/tool semi-major radius as fraction of trackpad height.
    pub halo_major: f32,
    /// Outer approach/tool semi-minor radius as fraction of trackpad height.
    pub halo_minor: f32,
    /// Orientation angle in radians (`0` = vertical major axis, `+pi/2` = horizontal).
    pub angle_rad: f32,
}

/// Candidate descriptor used to rank Linux `/dev/input/event*` devices.
#[derive(Debug, Clone)]
pub struct DeviceCandidate {
    pub name: String,
    pub has_mt_position: bool,
    pub has_mt_slot: bool,
    pub has_mt_tracking: bool,
    pub is_pointer: bool,
    pub is_buttonpad: bool,
    pub is_direct: bool,
    pub has_btn_tool_finger: bool,
}

/// Higher score = better trackpad match. Returns `None` for non-multitouch devices.
pub fn score_touchpad_candidate(cand: &DeviceCandidate) -> Option<i32> {
    if !cand.has_mt_position || !cand.has_mt_tracking {
        return None;
    }
    let mut score = 100;
    if cand.has_mt_slot {
        score += 40;
    }
    if cand.is_pointer {
        score += 50;
    }
    if cand.is_buttonpad {
        score += 45;
    }
    if cand.has_btn_tool_finger {
        score += 35;
    }
    if cand.is_direct {
        // Touchscreens have INPUT_PROP_DIRECT; still allow as fallback, but rank lower.
        score -= 80;
    }
    let lower = cand.name.to_ascii_lowercase();
    if lower.contains("bcm5974") || lower.contains("trackpad") || lower.contains("touchpad") {
        score += 60;
    }
    Some(score)
}

/// Pixel-space rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn norm_to_px(self, nx: f32, ny: f32) -> (f32, f32) {
        (self.x + nx * self.w, self.y + ny * self.h)
    }
}

pub type PadRect = Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPlacement {
    Auto,
    Left,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedBarSide {
    Left,
    Top,
}

impl ResolvedBarSide {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Top => "Top",
        }
    }
}

/// Complete chrome-minimal layout: one slim rail (`?` + Settings) plus the largest
/// possible aspect-correct trackpad surface in the remaining viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkspaceLayout {
    pub bar_side: ResolvedBarSide,
    pub bar_rect: Rect,
    pub help_btn: Rect,
    pub settings_btn: Rect,
    pub pad_rect: Rect,
}

pub const RAIL_THICKNESS: f32 = 44.0;
const CANVAS_MARGIN: f32 = 10.0;
const RAIL_BTN_SIZE: f32 = 32.0;
const RAIL_BTN_GAP: f32 = 6.0;

fn fit_aspect_in(region: Rect, margin: f32, aspect_ratio: f32) -> Rect {
    let avail_w = (region.w - 2.0 * margin).max(48.0);
    let avail_h = (region.h - 2.0 * margin).max(48.0);
    let (w, h) = if avail_w / avail_h > aspect_ratio {
        (avail_h * aspect_ratio, avail_h)
    } else {
        (avail_w, avail_w / aspect_ratio)
    };
    Rect::new(
        region.x + (region.w - w) * 0.5,
        region.y + (region.h - h) * 0.5,
        w,
        h,
    )
}

impl WorkspaceLayout {
    /// Chooses left rail or top bar so the remaining viewport's aspect ratio is closest
    /// to the trackpad's physical aspect ratio (maximizing the trackpad area).
    /// Defaults to `Left` when both placements yield equal area.
    pub fn compute(win_w: f32, win_h: f32, pad_aspect: f32, placement: BarPlacement) -> Self {
        let rail = RAIL_THICKNESS.min(win_w * 0.25).min(win_h * 0.25).max(32.0);
        let left_canvas = Rect::new(rail, 0.0, (win_w - rail).max(48.0), win_h);
        let top_canvas = Rect::new(0.0, rail, win_w, (win_h - rail).max(48.0));

        let pad_if_left = fit_aspect_in(left_canvas, CANVAS_MARGIN, pad_aspect);
        let pad_if_top = fit_aspect_in(top_canvas, CANVAS_MARGIN, pad_aspect);

        let bar_side = match placement {
            BarPlacement::Left => ResolvedBarSide::Left,
            BarPlacement::Top => ResolvedBarSide::Top,
            BarPlacement::Auto => {
                let area_left = pad_if_left.w * pad_if_left.h;
                let area_top = pad_if_top.w * pad_if_top.h;
                if area_top > area_left + 1.0 {
                    ResolvedBarSide::Top
                } else {
                    ResolvedBarSide::Left
                }
            }
        };

        let btn_offset = ((rail - RAIL_BTN_SIZE) * 0.5).floor();
        let (bar_rect, help_btn, settings_btn, pad_rect) = match bar_side {
            ResolvedBarSide::Left => (
                Rect::new(0.0, 0.0, rail, win_h),
                Rect::new(btn_offset, 8.0, RAIL_BTN_SIZE, RAIL_BTN_SIZE),
                Rect::new(
                    btn_offset,
                    8.0 + RAIL_BTN_SIZE + RAIL_BTN_GAP,
                    RAIL_BTN_SIZE,
                    RAIL_BTN_SIZE,
                ),
                pad_if_left,
            ),
            ResolvedBarSide::Top => (
                Rect::new(0.0, 0.0, win_w, rail),
                Rect::new(8.0, btn_offset, RAIL_BTN_SIZE, RAIL_BTN_SIZE),
                Rect::new(
                    8.0 + RAIL_BTN_SIZE + RAIL_BTN_GAP,
                    btn_offset,
                    RAIL_BTN_SIZE,
                    RAIL_BTN_SIZE,
                ),
                pad_if_top,
            ),
        };

        Self {
            bar_side,
            bar_rect,
            help_btn,
            settings_btn,
            pad_rect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcm5974_geometry_matches_physical_macbook_trackpad() {
        let info = TrackpadInfo::synthetic_bcm5974();
        let (w_mm, h_mm) = info.physical_size_mm();
        assert!((w_mm - 106.7).abs() < 0.2, "w_mm={w_mm}");
        assert!((h_mm - 74.8).abs() < 0.2, "h_mm={h_mm}");
        assert!((info.aspect_ratio() - 1.427).abs() < 0.01);

        assert_eq!(info.normalize_xy(-4750, -150), (0.0, 0.0));
        assert_eq!(info.normalize_xy(5280, 6730), (1.0, 1.0));
    }

    #[test]
    fn auto_bar_picks_left_on_wide_and_top_on_tall_to_maximize_pad() {
        let aspect = 1.427;

        // Wide window (1.53 > 1.427): left sidebar gives full height and larger pad.
        let wide = WorkspaceLayout::compute(920.0, 600.0, aspect, BarPlacement::Auto);
        assert_eq!(wide.bar_side, ResolvedBarSide::Left);
        assert!((wide.pad_rect.w / wide.pad_rect.h - aspect).abs() < 0.002);
        assert!(wide.pad_rect.x >= wide.bar_rect.right());
        assert!(wide.pad_rect.h >= 579.0);

        // Narrower/taller window (1.13 < 1.427): top bar gives full width and larger pad.
        let tall = WorkspaceLayout::compute(700.0, 620.0, aspect, BarPlacement::Auto);
        assert_eq!(tall.bar_side, ResolvedBarSide::Top);
        assert!((tall.pad_rect.w / tall.pad_rect.h - aspect).abs() < 0.002);
        assert!(tall.pad_rect.y >= tall.bar_rect.bottom());
        assert!(tall.pad_rect.w >= 679.0);
    }

    #[test]
    fn touchpad_scoring_prefers_bcm5974_over_touchscreen() {
        let bcm = DeviceCandidate {
            name: "bcm5974".into(),
            has_mt_position: true,
            has_mt_slot: true,
            has_mt_tracking: true,
            is_pointer: true,
            is_buttonpad: true,
            is_direct: false,
            has_btn_tool_finger: true,
        };
        let touchscreen = DeviceCandidate {
            name: "Generic Touchscreen".into(),
            has_mt_position: true,
            has_mt_slot: true,
            has_mt_tracking: true,
            is_pointer: false,
            is_buttonpad: false,
            is_direct: true,
            has_btn_tool_finger: false,
        };
        let keyboard = DeviceCandidate {
            name: "Apple Internal Keyboard".into(),
            has_mt_position: false,
            has_mt_slot: false,
            has_mt_tracking: false,
            is_pointer: false,
            is_buttonpad: false,
            is_direct: false,
            has_btn_tool_finger: false,
        };

        assert!(score_touchpad_candidate(&keyboard).is_none());
        assert!(
            score_touchpad_candidate(&bcm).unwrap()
                > score_touchpad_candidate(&touchscreen).unwrap()
        );
    }
}
