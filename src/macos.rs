use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::ffi::{c_char, c_void, CString};
use std::time::Instant;

use crate::cli::Config;
use crate::font::FontAtlas;
use crate::gpu::GpuRenderer;
use crate::model::{AxisInfo, TrackpadInfo, WorkspaceLayout};
use crate::state::{RawSlot, TouchpadState};
use crate::ui::{
    build_ui, DiagnosticSummary, OpenPanel, ParamId, Settings, UiAction, UiDrawList, UiState,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TVMacFinger {
    id: i32,
    state: i32,
    x: f32,
    y: f32,
    major_mm: f32,
    minor_mm: f32,
    angle_rad: f32,
    size: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TVMacDeviceInfo {
    width_mm: f32,
    height_mm: f32,
    device_count: i32,
    has_builtin: i32,
}

const TV_EV_POINTER_MOVE: i32 = 1;
const TV_EV_POINTER_LEAVE: i32 = 2;
const TV_EV_POINTER_CLICK: i32 = 3;
const TV_EV_KEY: i32 = 4;
const TV_EV_RESIZE: i32 = 5;
const TV_EV_FULLSCREEN: i32 = 6;
const TV_EV_CLOSE: i32 = 7;
const TV_EV_TOUCH: i32 = 8;

type TVEventCallback =
    extern "C" fn(ctx: *mut c_void, kind: i32, a: i32, b: i32, fx: f32, fy: f32);
type TVRenderCallback =
    extern "C" fn(ctx: *mut c_void, logical_w: i32, logical_h: i32, scale: f32, button_left: i32);
type TVInitGlCallback = extern "C" fn(ctx: *mut c_void, w: i32, h: i32, scale: f32);

extern "C" {
    fn tv_macos_mt_probe(out_info: *mut TVMacDeviceInfo);
    fn tv_macos_mt_start(out_info: *mut TVMacDeviceInfo);
    fn tv_macos_mt_stop();
    fn tv_macos_mt_snapshot(out_buf: *mut TVMacFinger, max_count: i32, out_seq: *mut u64) -> i32;
    fn tv_macos_gl_get_proc(name: *const c_char) -> *mut c_void;
    fn tv_macos_offscreen_create(width: i32, height: i32) -> *mut c_void;
    fn tv_macos_offscreen_destroy(ptr: *mut c_void);
    fn tv_macos_request_redraw();
    fn tv_macos_toggle_fullscreen();
    fn tv_macos_quit();
    fn tv_macos_set_animating(active: i32);
    fn tv_macos_run_window(
        title_utf8: *const c_char,
        width: i32,
        height: i32,
        rust_ctx: *mut c_void,
        event_cb: TVEventCallback,
        render_cb: TVRenderCallback,
        init_gl_cb: TVInitGlCallback,
    ) -> i32;
}

fn gl_proc_loader(sym: &str) -> *const c_void {
    let Ok(cstr) = CString::new(sym) else {
        return std::ptr::null();
    };
    unsafe { tv_macos_gl_get_proc(cstr.as_ptr()) as *const c_void }
}

fn mac_trackpad_info(dev: &TVMacDeviceInfo) -> TrackpadInfo {
    let w_mm = dev.width_mm.clamp(60.0, 260.0);
    let h_mm = dev.height_mm.clamp(40.0, 200.0);
    let name = if dev.has_builtin != 0 {
        "Apple Trackpad"
    } else if dev.device_count > 0 {
        "Apple Multitouch"
    } else {
        "Trackpad (no MT device)"
    };
    TrackpadInfo {
        name: name.to_string(),
        path: "MultitouchSupport.framework".to_string(),
        x: AxisInfo {
            min: 0,
            max: (w_mm * 100.0).round() as i32,
            resolution: 100,
        },
        y: AxisInfo {
            min: 0,
            max: (h_mm * 100.0).round() as i32,
            resolution: 100,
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

struct MacApp {
    start: Instant,
    settings: Settings,
    ui: UiState,
    touchpad: TouchpadState,
    atlas: FontAtlas,
    gpu: Option<GpuRenderer>,
    init_err: Option<String>,
    allow_software: bool,
    fullscreen: bool,
    last_ui_dl: UiDrawList,
    last_mt_seq: u64,
    id_to_slot: HashMap<i32, usize>,
}

impl MacApp {
    fn now_secs(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn pull_multitouch(&mut self, button_left: bool) {
        if self.settings.demo_mode {
            return;
        }
        let mut buf = [TVMacFinger::default(); 32];
        let mut seq = 0u64;
        let count = unsafe { tv_macos_mt_snapshot(buf.as_mut_ptr(), buf.len() as i32, &mut seq) };
        if seq == self.last_mt_seq && self.touchpad.button_left == button_left {
            return;
        }
        self.last_mt_seq = seq;

        let active = &buf[..(count.max(0) as usize)];
        // Release slot assignments for lifted finger IDs.
        self.id_to_slot
            .retain(|id, _| active.iter().any(|f| f.id == *id));

        let x_max = self.touchpad.info.x.max as f32;
        let y_max = self.touchpad.info.y.max as f32;
        let mut slots = vec![RawSlot::inactive(); self.touchpad.info.slot_count];

        for f in active {
            let slot_idx = if let Some(&existing) = self.id_to_slot.get(&f.id) {
                existing
            } else {
                let free = (0..slots.len())
                    .find(|idx| !self.id_to_slot.values().any(|&used| used == *idx));
                let Some(idx) = free else { continue };
                self.id_to_slot.insert(f.id, idx);
                idx
            };
            if slot_idx >= slots.len() {
                continue;
            }
            // Convert mm contact diameters (typical fingertip ~9–18 mm, palm ~25+ mm) to 0..2048 scale.
            let maj = ((f.major_mm.max(4.0) / 34.0) * 2048.0).clamp(180.0, 2048.0) as i32;
            let min = ((f.minor_mm.max(3.5) / 34.0) * 2048.0)
                .clamp(140.0, maj as f32) as i32;
            let mut ang = FRAC_PI_2 - f.angle_rad;
            while ang > FRAC_PI_2 {
                ang -= std::f32::consts::PI;
            }
            while ang < -FRAC_PI_2 {
                ang += std::f32::consts::PI;
            }
            let orient = ((ang / FRAC_PI_2) * 16384.0).clamp(-16384.0, 16384.0) as i32;

            slots[slot_idx] = RawSlot {
                tracking_id: f.id.max(0),
                x: (f.x.clamp(0.0, 1.0) * x_max).round() as i32,
                y: (f.y.clamp(0.0, 1.0) * y_max).round() as i32,
                touch_major: maj,
                touch_minor: min,
                width_major: (maj + 280).min(2048),
                width_minor: (min + 240).min(2048),
                orientation: orient,
                pressure: (f.size * 100.0).clamp(0.0, 255.0) as i32,
            };
        }

        let now = self.now_secs();
        self.touchpad.apply_direct_touches(&slots, button_left, now);
    }

    fn apply_action(&mut self, action: UiAction) {
        let defaults = Settings::default();
        let mut persist = false;
        match action {
            UiAction::ToggleHelp => {
                self.ui.open_param_help = None;
                self.ui.open_panel = if self.ui.open_panel == OpenPanel::Help {
                    OpenPanel::None
                } else {
                    OpenPanel::Help
                };
            }
            UiAction::ToggleSettings => {
                self.ui.open_param_help = None;
                self.ui.open_panel = if self.ui.open_panel == OpenPanel::Settings {
                    OpenPanel::None
                } else {
                    OpenPanel::Settings
                };
            }
            UiAction::ToggleTrails => {
                self.settings.show_trails = !self.settings.show_trails;
                persist = true;
            }
            UiAction::ToggleGrid => {
                self.settings.show_grid = !self.settings.show_grid;
                persist = true;
            }
            UiAction::SetLabels(mode) => {
                if self.settings.labels != mode {
                    self.settings.labels = mode;
                    persist = true;
                }
            }
            UiAction::SetBar(bar) => {
                if self.settings.bar_placement != bar {
                    self.settings.bar_placement = bar;
                    persist = true;
                }
            }
            UiAction::SetTheme(theme) => {
                if self.settings.theme != theme {
                    self.settings.theme = theme;
                    persist = true;
                }
            }
            UiAction::ToggleDemo => {
                let was_demo = self.settings.demo_mode;
                self.settings.demo_mode = !self.settings.demo_mode;
                if was_demo && !self.settings.demo_mode {
                    self.touchpad.clear_trails();
                    let now = self.now_secs();
                    self.touchpad.resync_slots(0, &[], now);
                    self.last_mt_seq = u64::MAX;
                }
            }
            UiAction::ToggleFullscreen => unsafe {
                tv_macos_toggle_fullscreen();
            },
            UiAction::ClearTrails => {
                self.touchpad.clear_trails();
            }
            UiAction::ToggleParamHelp(param) => {
                self.ui.open_param_help = if self.ui.open_param_help == Some(param) {
                    None
                } else {
                    Some(param)
                };
            }
            UiAction::ResetParam(param) => match param {
                ParamId::Trails => {
                    self.settings.show_trails = defaults.show_trails;
                    persist = true;
                }
                ParamId::Grid => {
                    self.settings.show_grid = defaults.show_grid;
                    persist = true;
                }
                ParamId::Labels => {
                    self.settings.labels = defaults.labels;
                    persist = true;
                }
                ParamId::Bar => {
                    self.settings.bar_placement = defaults.bar_placement;
                    persist = true;
                }
                ParamId::Theme => {
                    self.settings.theme = defaults.theme;
                    persist = true;
                }
                ParamId::Demo => {
                    if self.settings.demo_mode {
                        self.settings.demo_mode = false;
                        self.touchpad.clear_trails();
                        let now = self.now_secs();
                        self.touchpad.resync_slots(0, &[], now);
                        self.last_mt_seq = u64::MAX;
                    }
                }
                ParamId::Fullscreen => {
                    if self.fullscreen {
                        unsafe { tv_macos_toggle_fullscreen() };
                    }
                }
            },
        }
        if persist {
            self.settings.save_default_file();
        }
        unsafe { tv_macos_request_redraw() };
    }
}

extern "C" fn on_init_gl(ctx: *mut c_void, w: i32, h: i32, scale: f32) {
    let app = unsafe { &mut *(ctx as *mut MacApp) };
    match GpuRenderer::new_macos(gl_proc_loader, w, h, scale, app.allow_software, &mut app.atlas) {
        Ok(gpu) => {
            let (w_mm, h_mm) = app.touchpad.info.physical_size_mm();
            eprintln!(
                "trackpad-viz: device={} ({:.1}x{:.1} mm, {} slots) | vendor={} | renderer={} ({})",
                app.touchpad.info.name,
                w_mm,
                h_mm,
                app.touchpad.info.slot_count,
                gpu.info.vendor,
                gpu.info.renderer,
                gpu.info.version
            );
            app.gpu = Some(gpu);
        }
        Err(err) => {
            app.init_err = Some(err);
            unsafe { tv_macos_quit() };
        }
    }
}

extern "C" fn on_event(ctx: *mut c_void, kind: i32, a: i32, b: i32, fx: f32, fy: f32) {
    let app = unsafe { &mut *(ctx as *mut MacApp) };
    match kind {
        TV_EV_POINTER_MOVE => {
            app.ui.pointer_pos = Some((fx, fy));
            let next_hover = app.last_ui_dl.hit_test(fx, fy);
            if next_hover != app.ui.hovered {
                app.ui.hovered = next_hover;
                unsafe { tv_macos_request_redraw() };
            }
        }
        TV_EV_POINTER_LEAVE => {
            app.ui.pointer_pos = None;
            if app.ui.hovered.take().is_some() {
                unsafe { tv_macos_request_redraw() };
            }
        }
        TV_EV_POINTER_CLICK => {
            if let Some(action) = app.last_ui_dl.hit_test(fx, fy) {
                app.apply_action(action);
            } else if app.ui.open_panel != OpenPanel::None
                && !app.last_ui_dl.point_inside_overlay(fx, fy)
            {
                app.ui.open_param_help = None;
                app.ui.open_panel = OpenPanel::None;
                unsafe { tv_macos_request_redraw() };
            } else if app.ui.open_param_help.is_some()
                && app
                    .last_ui_dl
                    .tooltip_rect
                    .is_some_and(|r| !r.contains(fx, fy))
            {
                app.ui.open_param_help = None;
                unsafe { tv_macos_request_redraw() };
            }
        }
        TV_EV_KEY => {
            // macOS keyCode 53 = Escape; b = unicode scalar of character.
            if a == 53 {
                if app.ui.close_topmost() {
                    unsafe { tv_macos_request_redraw() };
                } else {
                    unsafe { tv_macos_quit() };
                }
            } else if let Some(ch) = char::from_u32(b as u32) {
                match ch.to_ascii_lowercase() {
                    'q' => unsafe { tv_macos_quit() },
                    '?' | '/' => app.apply_action(UiAction::ToggleHelp),
                    ',' => app.apply_action(UiAction::ToggleSettings),
                    't' => app.apply_action(UiAction::ToggleTrails),
                    'g' => app.apply_action(UiAction::ToggleGrid),
                    'c' => app.apply_action(UiAction::ClearTrails),
                    'd' => app.apply_action(UiAction::ToggleDemo),
                    'f' => app.apply_action(UiAction::ToggleFullscreen),
                    _ => {}
                }
            }
        }
        TV_EV_RESIZE => {
            if let Some(ref mut gpu) = app.gpu {
                gpu.resize(a, b, fx);
            }
        }
        TV_EV_FULLSCREEN => {
            app.fullscreen = a != 0;
            unsafe { tv_macos_request_redraw() };
        }
        TV_EV_TOUCH => {}
        TV_EV_CLOSE => {}
        _ => {}
    }
}

extern "C" fn on_render(
    ctx: *mut c_void,
    logical_w: i32,
    logical_h: i32,
    scale: f32,
    button_left: i32,
) {
    let app = unsafe { &mut *(ctx as *mut MacApp) };
    let now = app.now_secs();
    if app.settings.demo_mode {
        app.touchpad.apply_demo_frame(now);
    } else {
        app.pull_multitouch(button_left != 0);
        app.touchpad.prune_trails(now);
    }

    let animating = app.settings.demo_mode
        || (app.settings.show_trails && app.touchpad.has_fading_trails(now));
    unsafe { tv_macos_set_animating(if animating { 1 } else { 0 }) };

    let Some(ref mut gpu) = app.gpu else {
        return;
    };
    gpu.resize(logical_w, logical_h, scale);

    let layout = WorkspaceLayout::compute(
        logical_w as f32,
        logical_h as f32,
        app.touchpad.info.aspect_ratio(),
        app.settings.bar_placement,
    );
    let diag = DiagnosticSummary {
        gpu_renderer: &gpu.info.renderer,
        gpu_version: &gpu.info.version,
        fullscreen: app.fullscreen,
    };
    app.last_ui_dl = build_ui(
        logical_w as f32,
        logical_h as f32,
        &layout,
        &app.settings,
        &app.ui,
        &app.touchpad,
        &diag,
        &app.atlas,
    );
    if let Err(err) = gpu.render(
        &app.touchpad,
        &layout,
        &app.settings,
        &app.last_ui_dl,
        &mut app.atlas,
        now,
    ) {
        eprintln!("trackpad-viz render error: {err}");
    }
}

fn run_offscreen(cfg: &Config, settings: Settings, info: TrackpadInfo) -> Result<(), String> {
    let w = cfg.width as i32;
    let h = cfg.height as i32;
    let off = unsafe { tv_macos_offscreen_create(w, h) };
    if off.is_null() {
        return Err("failed to create offscreen macOS OpenGL 3.2 Core context".to_string());
    }

    let result = (|| -> Result<(), String> {
        let mut atlas = FontAtlas::new();
        let mut gpu =
            GpuRenderer::new_macos(gl_proc_loader, w, h, 1.0, cfg.allow_software_renderer, &mut atlas)?;
        let (w_mm, h_mm) = info.physical_size_mm();
        eprintln!(
            "trackpad-viz: device={} ({:.1}x{:.1} mm, {} slots) | vendor={} | renderer={} ({})",
            info.name,
            w_mm,
            h_mm,
            info.slot_count,
            gpu.info.vendor,
            gpu.info.renderer,
            gpu.info.version
        );

        let mut touchpad = TouchpadState::new(info);
        let ui = UiState {
            open_panel: cfg.open_panel,
            ..UiState::default()
        };
        let layout = WorkspaceLayout::compute(
            w as f32,
            h as f32,
            touchpad.info.aspect_ratio(),
            settings.bar_placement,
        );
        let renderer_name = gpu.info.renderer.clone();
        let renderer_version = gpu.info.version.clone();
        let diag = DiagnosticSummary {
            gpu_renderer: &renderer_name,
            gpu_version: &renderer_version,
            fullscreen: false,
        };

        if let Some(ref out_dir) = cfg.record_demo_dir {
            std::fs::create_dir_all(out_dir)
                .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;
            let fps = cfg.record_fps.max(1) as f64;
            let dt = 1.0 / fps;
            // Warm up 1.0 s so fading trails wrap seamlessly across frame 0 <-> last frame.
            let warmup = cfg.record_fps.max(1);
            for i in 0..warmup {
                let t = (i as f64 - warmup as f64) * dt;
                touchpad.apply_demo_frame(t);
            }
            for frame in 0..cfg.record_frames {
                let t = frame as f64 * dt;
                touchpad.apply_demo_frame(t);
                let ui_dl = build_ui(
                    w as f32,
                    h as f32,
                    &layout,
                    &settings,
                    &ui,
                    &touchpad,
                    &diag,
                    &atlas,
                );
                let frame_path = out_dir.join(format!("frame_{frame:04}.ppm"));
                let rb = gpu.render_and_capture(
                    &touchpad,
                    &layout,
                    &settings,
                    &ui_dl,
                    &mut atlas,
                    t,
                    Some(&frame_path),
                )?;
                if rb.min_alpha < 255 {
                    return Err(format!("non-opaque pixel detected (min_alpha={})", rb.min_alpha));
                }
            }
            eprintln!(
                "trackpad-viz recorded {} frames ({} fps, {}x{}) to {}",
                cfg.record_frames,
                cfg.record_fps,
                w,
                h,
                out_dir.display()
            );
            return Ok(());
        }

        // Standard `--smoke-test`
        let total_frames = 12u32;
        let mut readback = crate::gpu::FrameReadback {
            min_luma: 0,
            max_luma: 0,
            min_alpha: 255,
        };
        for frame in 0..total_frames {
            let t = 0.25 + frame as f64 * 0.05;
            touchpad.apply_demo_frame(t);
            let ui_dl = build_ui(
                w as f32,
                h as f32,
                &layout,
                &settings,
                &ui,
                &touchpad,
                &diag,
                &atlas,
            );
            let dump_path = if frame + 1 == total_frames {
                cfg.dump_frame.as_deref()
            } else {
                None
            };
            readback = gpu.render_and_capture(
                &touchpad,
                &layout,
                &settings,
                &ui_dl,
                &mut atlas,
                t,
                dump_path,
            )?;
        }
        eprintln!(
            "trackpad-viz smoke-test OK: frames={total_frames} size={w}x{h} luma_range={}..{} min_alpha={}",
            readback.min_luma, readback.max_luma, readback.min_alpha
        );
        if readback.max_luma <= 4 {
            return Err("smoke-test readback found an all-black framebuffer".to_string());
        }
        if readback.min_alpha < 255 {
            return Err(format!(
                "smoke-test detected unintended transparency (min_alpha={})",
                readback.min_alpha
            ));
        }
        Ok(())
    })();

    unsafe { tv_macos_offscreen_destroy(off) };
    result
}

pub fn run(cfg: Config) -> Result<(), String> {
    let mut settings = if cfg.smoke_test || cfg.record_demo_dir.is_some() {
        Settings::default()
    } else {
        Settings::load_default_file()
    };
    if let Some(v) = cfg.show_trails {
        settings.show_trails = v;
    }
    if let Some(v) = cfg.show_grid {
        settings.show_grid = v;
    }
    if let Some(v) = cfg.bar_placement {
        settings.bar_placement = v;
    }
    if let Some(v) = cfg.theme {
        settings.theme = v;
    }
    if let Some(v) = cfg.labels {
        settings.labels = v;
    }
    if let Some(v) = cfg.demo {
        settings.demo_mode = v;
    }

    let mut mt_info = TVMacDeviceInfo::default();
    if cfg.smoke_test || cfg.record_demo_dir.is_some() {
        unsafe { tv_macos_mt_probe(&mut mt_info) };
        let info = mac_trackpad_info(&mt_info);
        return run_offscreen(&cfg, settings, info);
    }

    unsafe { tv_macos_mt_start(&mut mt_info) };
    let info = mac_trackpad_info(&mt_info);
    let title = CString::new(format!("Trackpad Viz — {}", info.name)).unwrap();

    let mut app = Box::new(MacApp {
        start: Instant::now(),
        settings,
        ui: UiState {
            open_panel: cfg.open_panel,
            ..UiState::default()
        },
        touchpad: TouchpadState::new(info),
        atlas: FontAtlas::new(),
        gpu: None,
        init_err: None,
        allow_software: cfg.allow_software_renderer,
        fullscreen: false,
        last_ui_dl: UiDrawList::default(),
        last_mt_seq: 0,
        id_to_slot: HashMap::new(),
    });

    let rc = unsafe {
        tv_macos_run_window(
            title.as_ptr(),
            cfg.width as i32,
            cfg.height as i32,
            (&mut *app as *mut MacApp) as *mut c_void,
            on_event,
            on_render,
            on_init_gl,
        )
    };
    unsafe { tv_macos_mt_stop() };

    if let Some(err) = app.init_err.take() {
        return Err(err);
    }
    if rc != 0 {
        return Err("failed to initialize macOS OpenGL window".to_string());
    }
    Ok(())
}
