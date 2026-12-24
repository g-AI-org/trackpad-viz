//! `@g-ai/ui`-compliant settings model, persistence, anchored popovers, and display list.
//!
//! Rules implemented from `g-ai/ui/docs/ui-rules.md` and `g-ai/ui/styles/ui.css`:
//! - Atkinson Hyperlegible Next (Regular & SemiBold) + Atkinson Hyperlegible Mono everywhere.
//! - Minimal chrome: only `?` and Settings (gear) buttons on an aspect-adaptive left/top rail.
//! - Anchored popovers beside their button (never centered modals or dimmed backdrops).
//! - Paragraph-grid flow inside Settings: natural-width controls wrapping left-to-right.
//! - Matryoshka nested rounded rectangles: 10 px -> 8 px -> 6 px with 1 px borders & faint fill.
//! - Sliding pill switches (no checkboxes), segmented choice tracks (no radio circles),
//!   per-parameter `?` tooltips with defaults & reasons, and circular top-right reset badges.

use std::path::PathBuf;

use crate::font::{Face, FontAtlas};
use crate::model::{BarPlacement, Rect, ResolvedBarSide, WorkspaceLayout};
use crate::state::TouchpadState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelMode {
    Off,
    Id,
    Coords,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenPanel {
    None,
    Help,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamId {
    Trails,
    Grid,
    Labels,
    Bar,
    Theme,
    Demo,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub show_trails: bool,
    pub show_grid: bool,
    pub labels: LabelMode,
    pub bar_placement: BarPlacement,
    pub theme: ThemeMode,
    pub demo_mode: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_trails: true,
            show_grid: true,
            labels: LabelMode::Id,
            bar_placement: BarPlacement::Auto,
            theme: ThemeMode::Dark,
            demo_mode: false,
        }
    }
}

impl Settings {
    pub fn config_path() -> Option<PathBuf> {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return Some(PathBuf::from(xdg).join("trackpad-viz").join("settings.conf"));
            }
        }
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.is_empty())
            .map(|h| PathBuf::from(h).join(".config").join("trackpad-viz").join("settings.conf"))
    }

    pub fn load_default_file() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse_conf(&raw)
    }

    pub fn save_default_file(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.serialize_conf());
    }

    pub fn parse_conf(raw: &str) -> Self {
        let mut s = Self::default();
        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            match k {
                "trails" => s.show_trails = v == "true" || v == "1",
                "grid" => s.show_grid = v == "true" || v == "1",
                "labels" => {
                    s.labels = match v {
                        "off" => LabelMode::Off,
                        "mm" | "coords" => LabelMode::Coords,
                        _ => LabelMode::Id,
                    };
                }
                "bar" => {
                    s.bar_placement = match v {
                        "left" => BarPlacement::Left,
                        "top" => BarPlacement::Top,
                        _ => BarPlacement::Auto,
                    };
                }
                "theme" => {
                    s.theme = match v {
                        "light" => ThemeMode::Light,
                        _ => ThemeMode::Dark,
                    };
                }
                _ => {}
            }
        }
        s
    }

    pub fn serialize_conf(&self) -> String {
        let labels = match self.labels {
            LabelMode::Off => "off",
            LabelMode::Id => "id",
            LabelMode::Coords => "mm",
        };
        let bar = match self.bar_placement {
            BarPlacement::Auto => "auto",
            BarPlacement::Left => "left",
            BarPlacement::Top => "top",
        };
        let theme = match self.theme {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        };
        format!(
            "# trackpad-viz saved settings\ntrails={}\ngrid={}\nlabels={labels}\nbar={bar}\ntheme={theme}\n",
            self.show_trails, self.show_grid
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub canvas_bg: [f32; 3],
    pub rail_bg: [f32; 4],
    pub rail_border: [f32; 4],
    pub btn_bg: [f32; 4],
    pub btn_hover: [f32; 4],
    pub btn_active_bg: [f32; 4],
    pub btn_active_border: [f32; 4],
    pub btn_border: [f32; 4],
    pub surface: [f32; 4],
    pub surface_border: [f32; 4],
    pub row_bg: [f32; 4],
    pub row_border: [f32; 4],
    pub track_bg: [f32; 4],
    pub track_border: [f32; 4],
    pub seg_selected_bg: [f32; 4],
    pub seg_selected_border: [f32; 4],
    pub switch_off_bg: [f32; 4],
    pub switch_off_border: [f32; 4],
    pub switch_off_knob: [f32; 4],
    pub switch_on_bg: [f32; 4],
    pub switch_on_border: [f32; 4],
    pub switch_on_knob: [f32; 4],
    pub accent: [f32; 4],
    pub text: [f32; 4],
    pub muted: [f32; 4],
    pub shadow: [f32; 4],
    pub is_light: bool,
}

impl UiPalette {
    pub fn for_theme(theme: ThemeMode) -> Self {
        match theme {
            ThemeMode::Dark => Self {
                canvas_bg: [0.047, 0.067, 0.094],
                rail_bg: [0.067, 0.098, 0.137, 1.0],
                rail_border: [0.580, 0.639, 0.722, 0.24],
                btn_bg: [0.580, 0.639, 0.722, 0.08],
                btn_hover: [0.580, 0.639, 0.722, 0.18],
                btn_active_bg: [0.220, 0.741, 0.973, 0.24],
                btn_active_border: [0.220, 0.741, 0.973, 0.72],
                btn_border: [0.580, 0.639, 0.722, 0.34],
                surface: [0.090, 0.133, 0.173, 1.0], // #17222c from g-ai/ui
                surface_border: [0.580, 0.639, 0.722, 0.40],
                row_bg: [0.580, 0.639, 0.722, 0.08],
                row_border: [0.580, 0.639, 0.722, 0.38],
                track_bg: [0.059, 0.090, 0.165, 0.36],
                track_border: [0.580, 0.639, 0.722, 0.45],
                seg_selected_bg: [0.220, 0.741, 0.973, 0.32],
                seg_selected_border: [0.220, 0.741, 0.973, 0.68],
                switch_off_bg: [0.059, 0.090, 0.165, 0.36],
                switch_off_border: [0.580, 0.639, 0.722, 0.55],
                switch_off_knob: [0.580, 0.639, 0.722, 0.92],
                switch_on_bg: [0.220, 0.741, 0.973, 0.45],
                switch_on_border: [0.220, 0.741, 0.973, 0.85],
                switch_on_knob: [1.0, 1.0, 1.0, 1.0],
                accent: [0.376, 0.647, 0.980, 1.0], // #60a5fa
                text: [0.886, 0.910, 0.941, 1.0],   // #e2e8f0
                muted: [0.600, 0.667, 0.753, 1.0],
                shadow: [0.0, 0.0, 0.0, 0.38],
                is_light: false,
            },
            ThemeMode::Light => Self {
                canvas_bg: [0.933, 0.949, 0.965],
                rail_bg: [0.973, 0.980, 0.988, 1.0],
                rail_border: [0.278, 0.333, 0.412, 0.24],
                btn_bg: [0.059, 0.090, 0.165, 0.04],
                btn_hover: [0.059, 0.090, 0.165, 0.10],
                btn_active_bg: [0.055, 0.647, 0.914, 0.20],
                btn_active_border: [0.008, 0.518, 0.780, 0.75],
                btn_border: [0.278, 0.333, 0.412, 0.30],
                surface: [0.973, 0.980, 0.988, 1.0], // #f8fafc from g-ai/ui
                surface_border: [0.278, 0.333, 0.412, 0.32],
                row_bg: [0.059, 0.090, 0.165, 0.035],
                row_border: [0.278, 0.333, 0.412, 0.30],
                track_bg: [0.059, 0.090, 0.165, 0.07],
                track_border: [0.278, 0.333, 0.412, 0.36],
                seg_selected_bg: [0.055, 0.647, 0.914, 0.22],
                seg_selected_border: [0.008, 0.518, 0.780, 0.72],
                switch_off_bg: [0.059, 0.090, 0.165, 0.12],
                switch_off_border: [0.278, 0.333, 0.412, 0.45],
                switch_off_knob: [0.278, 0.333, 0.412, 0.85],
                switch_on_bg: [0.055, 0.647, 0.914, 0.50],
                switch_on_border: [0.008, 0.518, 0.780, 0.88],
                switch_on_knob: [1.0, 1.0, 1.0, 1.0],
                accent: [0.008, 0.518, 0.780, 1.0],
                text: [0.118, 0.161, 0.231, 1.0], // #1e293b
                muted: [0.330, 0.392, 0.475, 1.0],
                shadow: [0.059, 0.090, 0.165, 0.20],
                is_light: true,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    ToggleHelp,
    ToggleSettings,
    ToggleTrails,
    ToggleGrid,
    SetLabels(LabelMode),
    SetBar(BarPlacement),
    SetTheme(ThemeMode),
    ToggleDemo,
    ToggleFullscreen,
    ClearTrails,
    ToggleParamHelp(ParamId),
    ResetParam(ParamId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    RoundRect,
    GearIcon,
    ResetIcon,
}

#[derive(Debug, Clone, Copy)]
pub struct UiShape {
    pub kind: ShapeKind,
    pub rect: Rect,
    pub radius: f32,
    pub fill: [f32; 4],
    pub border: [f32; 4],
    pub border_w: f32,
    pub shadow_blur: f32,
}

#[derive(Debug, Clone)]
pub struct UiText {
    pub x: f32,
    pub baseline_y: f32,
    pub face: Face,
    pub px: u16,
    pub color: [f32; 4],
    pub text: String,
}

#[derive(Debug, Clone, Copy)]
pub struct HitBox {
    pub rect: Rect,
    pub action: UiAction,
}

#[derive(Debug, Clone, Default)]
pub struct UiDrawList {
    pub shapes: Vec<UiShape>,
    pub texts: Vec<UiText>,
    pub hit_boxes: Vec<HitBox>,
    pub panel_rect: Option<Rect>,
    pub tooltip_rect: Option<Rect>,
    pub tooltip_shape_start: usize,
    pub tooltip_text_start: usize,
}

impl UiDrawList {
    pub fn hit_test(&self, px: f32, py: f32) -> Option<UiAction> {
        // Reverse order so top-most overlays (tooltips, reset badges) win.
        for hb in self.hit_boxes.iter().rev() {
            if hb.rect.contains(px, py) {
                return Some(hb.action);
            }
        }
        None
    }

    pub fn point_inside_overlay(&self, px: f32, py: f32) -> bool {
        self.panel_rect.is_some_and(|r| r.contains(px, py))
            || self.tooltip_rect.is_some_and(|r| r.contains(px, py))
    }

    fn push_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: [f32; 4],
        border: [f32; 4],
        border_w: f32,
    ) {
        self.shapes.push(UiShape {
            kind: ShapeKind::RoundRect,
            rect,
            radius,
            fill,
            border,
            border_w,
            shadow_blur: 0.0,
        });
    }

    fn push_shadow(&mut self, rect: Rect, radius: f32, color: [f32; 4], blur: f32) {
        self.shapes.push(UiShape {
            kind: ShapeKind::RoundRect,
            rect,
            radius,
            fill: color,
            border: [0.0; 4],
            border_w: 0.0,
            shadow_blur: blur,
        });
    }
}

#[derive(Debug, Clone)]
pub struct UiState {
    pub open_panel: OpenPanel,
    pub open_param_help: Option<ParamId>,
    pub pointer_pos: Option<(f32, f32)>,
    pub hovered: Option<UiAction>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            open_panel: OpenPanel::None,
            open_param_help: None,
            pointer_pos: None,
            hovered: None,
        }
    }
}

impl UiState {
    pub fn close_topmost(&mut self) -> bool {
        if self.open_param_help.is_some() {
            self.open_param_help = None;
            return true;
        }
        if self.open_panel != OpenPanel::None {
            self.open_panel = OpenPanel::None;
            return true;
        }
        false
    }
}

pub struct DiagnosticSummary<'a> {
    pub gpu_renderer: &'a str,
    pub gpu_version: &'a str,
    pub fullscreen: bool,
}

fn param_help_copy(
    param: ParamId,
    settings: &Settings,
    resolved_bar: ResolvedBarSide,
    fullscreen: bool,
) -> (&'static str, &'static str, &'static str, String) {
    match param {
        ParamId::Trails => (
            "Trails",
            "Draws short fading motion trails behind moving fingers.",
            "Default: On — helps see swipe velocity and multi-finger gesture paths.",
            format!("Current: {}", if settings.show_trails { "On" } else { "Off" }),
        ),
        ParamId::Grid => (
            "Grid",
            "Draws a physical 10 mm reference grid and center crosshairs on the pad.",
            "Default: On — gives physical scale across the trackpad surface.",
            format!("Current: {}", if settings.show_grid { "On" } else { "Off" }),
        ),
        ParamId::Labels => (
            "Labels",
            "Chooses whether active contacts show nothing, their slot ID, or millimeter coordinates.",
            "Default: ID — identifies each finger without covering the contact ellipse.",
            format!(
                "Current: {}",
                match settings.labels {
                    LabelMode::Off => "Off",
                    LabelMode::Id => "ID",
                    LabelMode::Coords => "mm",
                }
            ),
        ),
        ParamId::Bar => (
            "Bar",
            "Places the slim ? and Settings rail on the edge that keeps the canvas closest to the trackpad aspect ratio.",
            "Default: Auto (Left on wide windows, Top on tall windows) — maximizes visualization area.",
            format!(
                "Current: {} (using {})",
                match settings.bar_placement {
                    BarPlacement::Auto => "Auto",
                    BarPlacement::Left => "Left",
                    BarPlacement::Top => "Top",
                },
                resolved_bar.label()
            ),
        ),
        ParamId::Theme => (
            "Theme",
            "Switches the canvas, trackpad glass, rail, and popovers between dark and light palettes.",
            "Default: Dark — keeps focus on luminous finger indicators.",
            format!(
                "Current: {}",
                match settings.theme {
                    ThemeMode::Dark => "Dark",
                    ThemeMode::Light => "Light",
                }
            ),
        ),
        ParamId::Demo => (
            "Demo",
            "Animates synthetic multi-touch fingers so you can test the view without touching the pad.",
            "Default: Off — shows live hardware trackpad contacts.",
            format!("Current: {}", if settings.demo_mode { "On" } else { "Off" }),
        ),
        ParamId::Fullscreen => (
            "Fullscreen",
            "Expands the window to fill the display (shortcut: F).",
            "Default: Off — opens as a regular desktop window.",
            format!("Current: {}", if fullscreen { "On" } else { "Off" }),
        ),
    }
}

fn anchored_popover_origin(
    anchor_btn: Rect,
    bar_side: ResolvedBarSide,
    pop_w: f32,
    pop_h: f32,
    win_w: f32,
    win_h: f32,
) -> (f32, f32) {
    let gap = 8.0;
    let margin = 8.0;
    let (raw_x, raw_y) = match bar_side {
        ResolvedBarSide::Left => (anchor_btn.right() + gap + 6.0, anchor_btn.y),
        ResolvedBarSide::Top => (anchor_btn.x, anchor_btn.bottom() + gap + 6.0),
    };
    let x = raw_x.clamp(margin, (win_w - pop_w - margin).max(margin));
    let y = raw_y.clamp(margin, (win_h - pop_h - margin).max(margin));
    (x.round(), y.round())
}

fn draw_centered_text(
    dl: &mut UiDrawList,
    atlas: &FontAtlas,
    rect: Rect,
    face: Face,
    px: u16,
    color: [f32; 4],
    text: &str,
) {
    let w = atlas.measure(face, px, text);
    let m = atlas.metrics(face, px);
    let x = rect.x + (rect.w - w) * 0.5;
    let baseline = rect.y + (rect.h + m.ascent + m.descent) * 0.5;
    dl.texts.push(UiText {
        x: x.round(),
        baseline_y: baseline.round(),
        face,
        px,
        color,
        text: text.to_string(),
    });
}

fn draw_param_help_btn(
    dl: &mut UiDrawList,
    atlas: &FontAtlas,
    rect: Rect,
    pal: &UiPalette,
    param: ParamId,
    active: bool,
    hovered: bool,
) {
    let (bg, border, fg) = if active {
        (pal.btn_active_bg, pal.btn_active_border, pal.text)
    } else if hovered {
        (pal.btn_hover, pal.btn_border, pal.text)
    } else {
        (pal.btn_bg, pal.btn_border, pal.muted)
    };
    dl.push_rect(rect, rect.h * 0.5, bg, border, 1.0);
    draw_centered_text(dl, atlas, rect, Face::SemiBold, 11, fg, "?");
    dl.hit_boxes.push(HitBox {
        rect,
        action: UiAction::ToggleParamHelp(param),
    });
}

fn draw_reset_badge(
    dl: &mut UiDrawList,
    widget_rect: Rect,
    pal: &UiPalette,
    param: ParamId,
    hovered: bool,
) {
    let size = 14.0;
    let rect = Rect::new(
        (widget_rect.right() - size * 0.55).round(),
        (widget_rect.y - size * 0.45).round(),
        size,
        size,
    );
    let (bg, fg) = if hovered {
        (pal.accent, pal.surface)
    } else {
        (pal.surface, pal.accent)
    };
    dl.push_rect(rect, size * 0.5, bg, pal.accent, 1.0);
    dl.shapes.push(UiShape {
        kind: ShapeKind::ResetIcon,
        rect,
        radius: 0.0,
        fill: fg,
        border: [0.0; 4],
        border_w: 0.0,
        shadow_blur: 0.0,
    });
    dl.hit_boxes.push(HitBox {
        rect,
        action: UiAction::ResetParam(param),
    });
}

fn draw_switch(
    dl: &mut UiDrawList,
    rect: Rect,
    on: bool,
    pal: &UiPalette,
    action: UiAction,
    hovered: bool,
) {
    let (bg, border, knob) = if on {
        (pal.switch_on_bg, pal.switch_on_border, pal.switch_on_knob)
    } else {
        (
            if hovered { pal.btn_hover } else { pal.switch_off_bg },
            pal.switch_off_border,
            pal.switch_off_knob,
        )
    };
    dl.push_rect(rect, rect.h * 0.5, bg, border, 1.0);
    let knob_d = 12.0;
    let kx = if on {
        rect.right() - knob_d - 3.0
    } else {
        rect.x + 3.0
    };
    let ky = rect.y + (rect.h - knob_d) * 0.5;
    dl.push_rect(
        Rect::new(kx, ky, knob_d, knob_d),
        knob_d * 0.5,
        knob,
        [0.0; 4],
        0.0,
    );
    dl.hit_boxes.push(HitBox { rect, action });
}

/// Builds the complete chrome & popover UI display list for one frame.
pub fn build_ui(
    win_w: f32,
    win_h: f32,
    layout: &WorkspaceLayout,
    settings: &Settings,
    ui: &UiState,
    touchpad: &TouchpadState,
    diag: &DiagnosticSummary<'_>,
    atlas: &FontAtlas,
) -> UiDrawList {
    let mut dl = UiDrawList::default();
    let pal = UiPalette::for_theme(settings.theme);

    // 1. Slim adaptive rail (`Left` or `Top`) with 1 px edge divider.
    dl.push_rect(layout.bar_rect, 0.0, pal.rail_bg, [0.0; 4], 0.0);
    let divider = match layout.bar_side {
        ResolvedBarSide::Left => Rect::new(layout.bar_rect.right() - 1.0, 0.0, 1.0, win_h),
        ResolvedBarSide::Top => Rect::new(0.0, layout.bar_rect.bottom() - 1.0, win_w, 1.0),
    };
    dl.push_rect(divider, 0.0, pal.rail_border, [0.0; 4], 0.0);

    // 2. `?` button on the rail.
    let help_active = ui.open_panel == OpenPanel::Help;
    let help_hover = ui.hovered == Some(UiAction::ToggleHelp);
    dl.push_rect(
        layout.help_btn,
        8.0,
        if help_active {
            pal.btn_active_bg
        } else if help_hover {
            pal.btn_hover
        } else {
            pal.btn_bg
        },
        if help_active {
            pal.btn_active_border
        } else {
            pal.btn_border
        },
        1.0,
    );
    draw_centered_text(
        &mut dl,
        atlas,
        layout.help_btn,
        Face::SemiBold,
        17,
        pal.text,
        "?",
    );
    dl.hit_boxes.push(HitBox {
        rect: layout.help_btn,
        action: UiAction::ToggleHelp,
    });

    // 3. Settings (gear icon) button on the rail.
    let set_active = ui.open_panel == OpenPanel::Settings;
    let set_hover = ui.hovered == Some(UiAction::ToggleSettings);
    dl.push_rect(
        layout.settings_btn,
        8.0,
        if set_active {
            pal.btn_active_bg
        } else if set_hover {
            pal.btn_hover
        } else {
            pal.btn_bg
        },
        if set_active {
            pal.btn_active_border
        } else {
            pal.btn_border
        },
        1.0,
    );
    dl.shapes.push(UiShape {
        kind: ShapeKind::GearIcon,
        rect: layout.settings_btn,
        radius: 0.0,
        fill: pal.text,
        border: [0.0; 4],
        border_w: 0.0,
        shadow_blur: 0.0,
    });
    dl.hit_boxes.push(HitBox {
        rect: layout.settings_btn,
        action: UiAction::ToggleSettings,
    });

    // 4. Anchored popover (only one open at a time, never a centered modal).
    match ui.open_panel {
        OpenPanel::None => {
            dl.tooltip_shape_start = dl.shapes.len();
            dl.tooltip_text_start = dl.texts.len();
        }
        OpenPanel::Help => {
            build_help_popover(
                &mut dl,
                win_w,
                win_h,
                layout,
                &pal,
                touchpad,
                diag,
                atlas,
            );
            dl.tooltip_shape_start = dl.shapes.len();
            dl.tooltip_text_start = dl.texts.len();
        }
        OpenPanel::Settings => build_settings_panel(
            &mut dl,
            win_w,
            win_h,
            layout,
            settings,
            ui,
            &pal,
            diag,
            atlas,
        ),
    }

    dl
}

#[allow(clippy::too_many_arguments)]
fn build_help_popover(
    dl: &mut UiDrawList,
    win_w: f32,
    win_h: f32,
    layout: &WorkspaceLayout,
    pal: &UiPalette,
    touchpad: &TouchpadState,
    diag: &DiagnosticSummary<'_>,
    atlas: &FontAtlas,
) {
    let pop_w = 324.0_f32.min(win_w - 24.0).max(220.0);
    let inner_w = pop_w - 24.0;

    let (w_mm, h_mm) = touchpad.info.physical_size_mm();
    let active_count = touchpad.active_fingers().len();
    let desc_lines = atlas.wrap_lines(
        Face::Regular,
        12,
        "Live GPU multi-touch view showing every finger contact ellipse, approach halo, motion trail, and clickpad press.",
        inner_w,
    );
    let key_lines = atlas.wrap_lines(
        Face::Regular,
        12,
        "Shortcuts: Q/Esc close · ? help · , settings · T trails · G grid · C clear · D demo · F full",
        inner_w,
    );

    let line_h = 17.0;
    let info_rows = 4usize;
    let pop_h = 14.0
        + 22.0 // title
        + desc_lines.len() as f32 * line_h
        + 10.0
        + info_rows as f32 * 18.0
        + 10.0
        + key_lines.len() as f32 * line_h
        + 12.0;

    let (px, py) = anchored_popover_origin(
        layout.help_btn,
        layout.bar_side,
        pop_w,
        pop_h,
        win_w,
        win_h,
    );
    let pop_rect = Rect::new(px, py, pop_w, pop_h);
    dl.panel_rect = Some(pop_rect);

    dl.push_shadow(
        Rect::new(px, py + 4.0, pop_w, pop_h),
        8.0,
        pal.shadow,
        14.0,
    );
    dl.push_rect(pop_rect, 8.0, pal.surface, pal.surface_border, 1.0);

    let x = px + 12.0;
    let mut y = py + 12.0;
    let title_m = atlas.metrics(Face::SemiBold, 14);
    dl.texts.push(UiText {
        x,
        baseline_y: (y + title_m.ascent).round(),
        face: Face::SemiBold,
        px: 14,
        color: pal.text,
        text: "Trackpad Viz".to_string(),
    });
    y += 22.0;

    let body_m = atlas.metrics(Face::Regular, 12);
    for line in &desc_lines {
        dl.texts.push(UiText {
            x,
            baseline_y: (y + body_m.ascent).round(),
            face: Face::Regular,
            px: 12,
            color: pal.muted,
            text: line.clone(),
        });
        y += line_h;
    }

    y += 5.0;
    dl.push_rect(Rect::new(x, y, inner_w, 1.0), 0.0, pal.rail_border, [0.0; 4], 0.0);
    y += 7.0;

    let rows = [
        (
            "Device",
            format!("{} ({})", touchpad.info.name, touchpad.info.path),
        ),
        (
            "Surface",
            format!(
                "{:.1} × {:.1} mm · {} slots",
                w_mm, h_mm, touchpad.info.slot_count
            ),
        ),
        (
            "GPU",
            format!(
                "{} ({})",
                diag.gpu_renderer
                    .strip_prefix("Mesa ")
                    .unwrap_or(diag.gpu_renderer)
                    .replace("(R)", "")
                    .replace("Graphics ", ""),
                diag.gpu_version
                    .split(" Mesa")
                    .next()
                    .unwrap_or(diag.gpu_version)
            ),
        ),
        (
            "State",
            format!(
                "{} active · peak {}{}",
                active_count,
                touchpad.max_simultaneous,
                if touchpad.button_left { " · CLICK" } else { "" }
            ),
        ),
    ];

    let label_col_w = 56.0;
    let mono_m = atlas.metrics(Face::Mono, 11);
    for (k, v) in rows {
        dl.texts.push(UiText {
            x,
            baseline_y: (y + body_m.ascent).round(),
            face: Face::SemiBold,
            px: 12,
            color: pal.text,
            text: k.to_string(),
        });
        let val = truncate_to_width(atlas, Face::Mono, 11, &v, inner_w - label_col_w);
        dl.texts.push(UiText {
            x: x + label_col_w,
            baseline_y: (y + mono_m.ascent + 1.0).round(),
            face: Face::Mono,
            px: 11,
            color: pal.muted,
            text: val,
        });
        y += 18.0;
    }

    y += 4.0;
    dl.push_rect(Rect::new(x, y, inner_w, 1.0), 0.0, pal.rail_border, [0.0; 4], 0.0);
    y += 7.0;

    for line in &key_lines {
        dl.texts.push(UiText {
            x,
            baseline_y: (y + body_m.ascent).round(),
            face: Face::Regular,
            px: 12,
            color: pal.muted,
            text: line.clone(),
        });
        y += line_h;
    }
}

fn truncate_to_width(atlas: &FontAtlas, face: Face, px: u16, text: &str, max_w: f32) -> String {
    if atlas.measure(face, px, text) <= max_w {
        return text.to_string();
    }
    let mut s = String::new();
    for ch in text.chars() {
        let mut next = s.clone();
        next.push(ch);
        next.push_str("...");
        if atlas.measure(face, px, &next) > max_w {
            break;
        }
        s.push(ch);
    }
    s.push_str("...");
    s
}

enum ControlItem {
    Switch {
        param: ParamId,
        label: &'static str,
        value: bool,
        default_val: bool,
        action: UiAction,
    },
    Choices {
        param: ParamId,
        label: &'static str,
        options: Vec<(&'static str, bool, UiAction)>,
        status: Option<&'static str>,
        is_default: bool,
    },
    ActionButton {
        label: &'static str,
        action: UiAction,
    },
}

struct MeasuredItem {
    item: ControlItem,
    width: f32,
    height: f32,
}

#[allow(clippy::too_many_arguments)]
fn build_settings_panel(
    dl: &mut UiDrawList,
    win_w: f32,
    win_h: f32,
    layout: &WorkspaceLayout,
    settings: &Settings,
    ui: &UiState,
    pal: &UiPalette,
    diag: &DiagnosticSummary<'_>,
    atlas: &FontAtlas,
) {
    let defaults = Settings::default();
    let max_panel_w = 348.0_f32.min(win_w - 24.0).max(220.0);
    let pad_outer = 10.0;
    let content_w = max_panel_w - 2.0 * pad_outer;

    let items = vec![
        ControlItem::Switch {
            param: ParamId::Trails,
            label: "Trails",
            value: settings.show_trails,
            default_val: defaults.show_trails,
            action: UiAction::ToggleTrails,
        },
        ControlItem::Switch {
            param: ParamId::Grid,
            label: "Grid",
            value: settings.show_grid,
            default_val: defaults.show_grid,
            action: UiAction::ToggleGrid,
        },
        ControlItem::Choices {
            param: ParamId::Labels,
            label: "Labels",
            options: vec![
                ("Off", settings.labels == LabelMode::Off, UiAction::SetLabels(LabelMode::Off)),
                ("ID", settings.labels == LabelMode::Id, UiAction::SetLabels(LabelMode::Id)),
                ("mm", settings.labels == LabelMode::Coords, UiAction::SetLabels(LabelMode::Coords)),
            ],
            status: None,
            is_default: settings.labels == defaults.labels,
        },
        ControlItem::Choices {
            param: ParamId::Bar,
            label: "Bar",
            options: vec![
                ("Auto", settings.bar_placement == BarPlacement::Auto, UiAction::SetBar(BarPlacement::Auto)),
                ("Left", settings.bar_placement == BarPlacement::Left, UiAction::SetBar(BarPlacement::Left)),
                ("Top", settings.bar_placement == BarPlacement::Top, UiAction::SetBar(BarPlacement::Top)),
            ],
            status: (settings.bar_placement == BarPlacement::Auto)
                .then(|| layout.bar_side.label()),
            is_default: settings.bar_placement == defaults.bar_placement,
        },
        ControlItem::Choices {
            param: ParamId::Theme,
            label: "Theme",
            options: vec![
                ("Dark", settings.theme == ThemeMode::Dark, UiAction::SetTheme(ThemeMode::Dark)),
                ("Light", settings.theme == ThemeMode::Light, UiAction::SetTheme(ThemeMode::Light)),
            ],
            status: None,
            is_default: settings.theme == defaults.theme,
        },
        ControlItem::Switch {
            param: ParamId::Demo,
            label: "Demo",
            value: settings.demo_mode,
            default_val: defaults.demo_mode,
            action: UiAction::ToggleDemo,
        },
        ControlItem::Switch {
            param: ParamId::Fullscreen,
            label: "Fullscreen",
            value: diag.fullscreen,
            default_val: false,
            action: UiAction::ToggleFullscreen,
        },
        ControlItem::ActionButton {
            label: "Clear trails",
            action: UiAction::ClearTrails,
        },
    ];

    let row_h = 32.0;
    let gap = 6.0;
    let measured: Vec<MeasuredItem> = items
        .into_iter()
        .map(|item| {
            let w = measure_control_item(&item, atlas).min(content_w);
            MeasuredItem {
                item,
                width: w,
                height: row_h,
            }
        })
        .collect();

    // Paragraph-grid line wrapping (natural widths flowing left to right).
    let mut positions: Vec<(f32, f32, usize)> = Vec::with_capacity(measured.len());
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut used_w = 0.0f32;
    for (idx, m) in measured.iter().enumerate() {
        if cx > 0.0 && cx + m.width > content_w {
            cx = 0.0;
            cy += row_h + gap;
        }
        positions.push((cx, cy, idx));
        cx += m.width + gap;
        used_w = used_w.max(cx - gap);
    }

    let pop_w = (used_w + 2.0 * pad_outer).max(220.0).min(max_panel_w);
    let pop_h = pad_outer + cy + row_h + pad_outer;
    let (px, py) = anchored_popover_origin(
        layout.settings_btn,
        layout.bar_side,
        pop_w,
        pop_h,
        win_w,
        win_h,
    );
    let pop_rect = Rect::new(px, py, pop_w, pop_h);
    dl.panel_rect = Some(pop_rect);

    dl.push_shadow(
        Rect::new(px, py + 4.0, pop_w, pop_h),
        10.0,
        pal.shadow,
        14.0,
    );
    dl.push_rect(pop_rect, 10.0, pal.surface, pal.surface_border, 1.0);

    let mut active_help_anchor: Option<(ParamId, Rect)> = None;
    let mut deferred_resets: Vec<(Rect, ParamId)> = Vec::new();
    let label_m = atlas.metrics(Face::SemiBold, 12);
    let seg_m = atlas.metrics(Face::Regular, 12);

    for (ox, oy, idx) in positions {
        let m = &measured[idx];
        let r = Rect::new((px + pad_outer + ox).round(), (py + pad_outer + oy).round(), m.width, m.height);

        match &m.item {
            ControlItem::Switch {
                param,
                label,
                value,
                default_val,
                action,
            } => {
                // Matryoshka level-1 parameter box: radius 10px, 1px border, faint fill.
                dl.push_rect(r, 10.0, pal.row_bg, pal.row_border, 1.0);
                let mut x = r.x + 7.0;
                let base_y = r.y + (r.h + label_m.ascent + label_m.descent) * 0.5;
                dl.texts.push(UiText {
                    x: x.round(),
                    baseline_y: base_y.round(),
                    face: Face::SemiBold,
                    px: 12,
                    color: pal.text,
                    text: (*label).to_string(),
                });
                x += atlas.measure(Face::SemiBold, 12, label) + 6.0;

                let sw = Rect::new(x.round(), (r.y + (r.h - 18.0) * 0.5).round(), 30.0, 18.0);
                draw_switch(dl, sw, *value, pal, *action, ui.hovered == Some(*action));
                if *value != *default_val {
                    deferred_resets.push((sw, *param));
                }
                x = sw.right() + 5.0;

                let hb = Rect::new(x.round(), (r.y + (r.h - 18.0) * 0.5).round(), 18.0, 18.0);
                let help_open = ui.open_param_help == Some(*param);
                draw_param_help_btn(
                    dl,
                    atlas,
                    hb,
                    pal,
                    *param,
                    help_open,
                    ui.hovered == Some(UiAction::ToggleParamHelp(*param)),
                );
                if help_open {
                    active_help_anchor = Some((*param, hb));
                }
            }
            ControlItem::Choices {
                param,
                label,
                options,
                status,
                is_default,
            } => {
                dl.push_rect(r, 10.0, pal.row_bg, pal.row_border, 1.0);
                let mut x = r.x + 7.0;
                let base_y = r.y + (r.h + label_m.ascent + label_m.descent) * 0.5;
                dl.texts.push(UiText {
                    x: x.round(),
                    baseline_y: base_y.round(),
                    face: Face::SemiBold,
                    px: 12,
                    color: pal.text,
                    text: (*label).to_string(),
                });
                x += atlas.measure(Face::SemiBold, 12, label) + 6.0;

                // Segmented track: 2px inner padding, 8px outer radius, 6px segment radius, 22px height.
                let seg_widths: Vec<f32> = options
                    .iter()
                    .map(|(txt, _, _)| (atlas.measure(Face::Regular, 12, txt) + 12.0).ceil().max(26.0))
                    .collect();
                let track_w = 4.0 + seg_widths.iter().sum::<f32>();
                let track = Rect::new(x.round(), (r.y + (r.h - 26.0) * 0.5).round(), track_w, 26.0);
                dl.push_rect(track, 8.0, pal.track_bg, pal.track_border, 1.0);

                let mut sx = track.x + 2.0;
                for ((txt, selected, action), sw) in options.iter().zip(seg_widths) {
                    let sr = Rect::new(sx.round(), (track.y + 2.0).round(), sw, 22.0);
                    let hov = ui.hovered == Some(*action);
                    if *selected {
                        dl.push_rect(sr, 6.0, pal.seg_selected_bg, pal.seg_selected_border, 1.0);
                    } else if hov {
                        dl.push_rect(sr, 6.0, pal.btn_hover, [0.0; 4], 0.0);
                    }
                    let face = if *selected { Face::SemiBold } else { Face::Regular };
                    let tw = atlas.measure(face, 12, txt);
                    let sy = sr.y + (sr.h + seg_m.ascent + seg_m.descent) * 0.5;
                    dl.texts.push(UiText {
                        x: (sr.x + (sr.w - tw) * 0.5).round(),
                        baseline_y: sy.round(),
                        face,
                        px: 12,
                        color: if *selected { pal.text } else { pal.muted },
                        text: (*txt).to_string(),
                    });
                    dl.hit_boxes.push(HitBox {
                        rect: sr,
                        action: *action,
                    });
                    sx += sw;
                }

                if !*is_default {
                    deferred_resets.push((track, *param));
                }
                x = track.right() + 5.0;

                if let Some(st) = status {
                    let st_y = r.y + (r.h + seg_m.ascent + seg_m.descent) * 0.5;
                    dl.texts.push(UiText {
                        x: x.round(),
                        baseline_y: st_y.round(),
                        face: Face::Regular,
                        px: 11,
                        color: pal.muted,
                        text: (*st).to_string(),
                    });
                    x += atlas.measure(Face::Regular, 11, st) + 5.0;
                }

                let hb = Rect::new(x.round(), (r.y + (r.h - 18.0) * 0.5).round(), 18.0, 18.0);
                let help_open = ui.open_param_help == Some(*param);
                draw_param_help_btn(
                    dl,
                    atlas,
                    hb,
                    pal,
                    *param,
                    help_open,
                    ui.hovered == Some(UiAction::ToggleParamHelp(*param)),
                );
                if help_open {
                    active_help_anchor = Some((*param, hb));
                }
            }
            ControlItem::ActionButton { label, action } => {
                let hov = ui.hovered == Some(*action);
                dl.push_rect(
                    r,
                    10.0,
                    if hov { pal.btn_hover } else { pal.row_bg },
                    pal.row_border,
                    1.0,
                );
                draw_centered_text(dl, atlas, r, Face::SemiBold, 12, pal.text, label);
                dl.hit_boxes.push(HitBox {
                    rect: r,
                    action: *action,
                });
            }
        }
    }

    // Draw reset badges above rows so they sit cleanly on the top-right corner of widgets.
    for (widget_rect, param) in deferred_resets {
        draw_reset_badge(
            dl,
            widget_rect,
            pal,
            param,
            ui.hovered == Some(UiAction::ResetParam(param)),
        );
    }

    // Draw anchored per-parameter `?` tooltip (never clipped by the Settings card).
    dl.tooltip_shape_start = dl.shapes.len();
    dl.tooltip_text_start = dl.texts.len();
    if let Some((param, anchor)) = active_help_anchor {
        build_param_tooltip(
            dl,
            win_w,
            win_h,
            anchor,
            param,
            settings,
            layout.bar_side,
            diag.fullscreen,
            pal,
            atlas,
        );
    }
}

fn measure_control_item(item: &ControlItem, atlas: &FontAtlas) -> f32 {
    match item {
        ControlItem::Switch { label, .. } => {
            7.0 + atlas.measure(Face::SemiBold, 12, label).ceil() + 6.0 + 30.0 + 5.0 + 18.0 + 6.0
        }
        ControlItem::Choices {
            label,
            options,
            status,
            ..
        } => {
            let segs: f32 = options
                .iter()
                .map(|(txt, _, _)| (atlas.measure(Face::Regular, 12, txt) + 12.0).ceil().max(26.0))
                .sum();
            let status_w = status
                .map(|s| atlas.measure(Face::Regular, 11, s).ceil() + 5.0)
                .unwrap_or(0.0);
            7.0 + atlas.measure(Face::SemiBold, 12, label).ceil()
                + 6.0
                + 4.0
                + segs
                + 5.0
                + status_w
                + 18.0
                + 6.0
        }
        ControlItem::ActionButton { label, .. } => {
            atlas.measure(Face::SemiBold, 12, label).ceil() + 20.0
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_param_tooltip(
    dl: &mut UiDrawList,
    win_w: f32,
    win_h: f32,
    anchor: Rect,
    param: ParamId,
    settings: &Settings,
    resolved_bar: ResolvedBarSide,
    fullscreen: bool,
    pal: &UiPalette,
    atlas: &FontAtlas,
) {
    let (title, desc, reason, current) = param_help_copy(param, settings, resolved_bar, fullscreen);
    let tip_w = 276.0_f32.min(win_w - 20.0).max(180.0);
    let inner_w = tip_w - 20.0;
    let desc_lines = atlas.wrap_lines(Face::Regular, 12, desc, inner_w);
    let reason_lines = atlas.wrap_lines(Face::Regular, 12, reason, inner_w);

    let line_h = 16.5;
    let tip_h = 10.0
        + 19.0
        + desc_lines.len() as f32 * line_h
        + 5.0
        + reason_lines.len() as f32 * line_h
        + 5.0
        + 16.0
        + 10.0;

    // Anchor beside the `?` button (to the right if room, otherwise below).
    let margin = 8.0;
    let (tx, ty) = if anchor.right() + 8.0 + tip_w + margin <= win_w {
        (
            anchor.right() + 8.0,
            (anchor.y - 6.0).clamp(margin, (win_h - tip_h - margin).max(margin)),
        )
    } else {
        (
            (anchor.x - tip_w + anchor.w).clamp(margin, (win_w - tip_w - margin).max(margin)),
            (anchor.bottom() + 6.0).clamp(margin, (win_h - tip_h - margin).max(margin)),
        )
    };
    let rect = Rect::new(tx.round(), ty.round(), tip_w, tip_h);
    dl.tooltip_rect = Some(rect);

    dl.push_shadow(
        Rect::new(rect.x, rect.y + 4.0, rect.w, rect.h),
        8.0,
        pal.shadow,
        14.0,
    );
    dl.push_rect(rect, 8.0, pal.surface, pal.surface_border, 1.0);

    let x = rect.x + 10.0;
    let mut y = rect.y + 10.0;
    let title_m = atlas.metrics(Face::SemiBold, 13);
    let body_m = atlas.metrics(Face::Regular, 12);

    dl.texts.push(UiText {
        x,
        baseline_y: (y + title_m.ascent).round(),
        face: Face::SemiBold,
        px: 13,
        color: pal.text,
        text: title.to_string(),
    });
    y += 19.0;

    for line in &desc_lines {
        dl.texts.push(UiText {
            x,
            baseline_y: (y + body_m.ascent).round(),
            face: Face::Regular,
            px: 12,
            color: pal.text,
            text: line.clone(),
        });
        y += line_h;
    }
    y += 5.0;

    for line in &reason_lines {
        dl.texts.push(UiText {
            x,
            baseline_y: (y + body_m.ascent).round(),
            face: Face::Regular,
            px: 12,
            color: pal.muted,
            text: line.clone(),
        });
        y += line_h;
    }
    y += 5.0;

    dl.texts.push(UiText {
        x,
        baseline_y: (y + body_m.ascent).round(),
        face: Face::SemiBold,
        px: 12,
        color: pal.accent,
        text: current,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TrackpadInfo;

    #[test]
    fn settings_roundtrip_serialization() {
        let orig = Settings {
            show_trails: false,
            show_grid: true,
            labels: LabelMode::Coords,
            bar_placement: BarPlacement::Top,
            theme: ThemeMode::Light,
            demo_mode: true, // transient; not persisted
        };
        let conf = orig.serialize_conf();
        let parsed = Settings::parse_conf(&conf);
        assert_eq!(parsed.show_trails, false);
        assert_eq!(parsed.show_grid, true);
        assert_eq!(parsed.labels, LabelMode::Coords);
        assert_eq!(parsed.bar_placement, BarPlacement::Top);
        assert_eq!(parsed.theme, ThemeMode::Light);
        assert_eq!(parsed.demo_mode, false);
    }

    #[test]
    fn default_ui_has_only_two_rail_buttons_and_zero_edge_text() {
        let atlas = FontAtlas::new();
        let info = TrackpadInfo::synthetic_bcm5974();
        let touchpad = TouchpadState::new(info.clone());
        let settings = Settings::default();
        let layout = WorkspaceLayout::compute(920.0, 600.0, info.aspect_ratio(), settings.bar_placement);
        let ui = UiState::default();
        let diag = DiagnosticSummary {
            gpu_renderer: "Mesa Intel(R) HD Graphics 4000 (IVB GT2)",
            gpu_version: "OpenGL ES 3.0 Mesa 26.3.2",
            fullscreen: false,
        };

        let dl = build_ui(920.0, 600.0, &layout, &settings, &ui, &touchpad, &diag, &atlas);
        assert_eq!(dl.hit_boxes.len(), 2);
        assert_eq!(dl.texts.len(), 1); // Only the '?' glyph on the rail button
        assert_eq!(dl.texts[0].text, "?");
        assert!(dl.panel_rect.is_none());
    }

    #[test]
    fn settings_panel_exposes_reset_badge_only_when_modified() {
        let atlas = FontAtlas::new();
        let info = TrackpadInfo::synthetic_bcm5974();
        let touchpad = TouchpadState::new(info.clone());
        let diag = DiagnosticSummary {
            gpu_renderer: "Mesa Intel(R) HD Graphics 4000 (IVB GT2)",
            gpu_version: "OpenGL ES 3.0 Mesa 26.3.2",
            fullscreen: false,
        };
        let mut settings = Settings::default();
        let layout = WorkspaceLayout::compute(920.0, 600.0, info.aspect_ratio(), settings.bar_placement);
        let ui = UiState {
            open_panel: OpenPanel::Settings,
            open_param_help: Some(ParamId::Bar),
            ..UiState::default()
        };

        let dl_default = build_ui(920.0, 600.0, &layout, &settings, &ui, &touchpad, &diag, &atlas);
        assert!(
            !dl_default
                .hit_boxes
                .iter()
                .any(|h| matches!(h.action, UiAction::ResetParam(_)))
        );
        assert!(dl_default.panel_rect.is_some());
        assert!(dl_default.tooltip_rect.is_some());

        settings.show_trails = false;
        let dl_changed = build_ui(920.0, 600.0, &layout, &settings, &ui, &touchpad, &diag, &atlas);
        assert!(
            dl_changed
                .hit_boxes
                .iter()
                .any(|h| h.action == UiAction::ResetParam(ParamId::Trails))
        );
    }
}
