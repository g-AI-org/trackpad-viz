use std::ffi::c_void;
use std::os::unix::io::{AsFd, AsRawFd};
use std::time::Instant;

use wayland_client::protocol::{
    wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_region, wl_registry, wl_seat,
    wl_surface,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::cli::Config;
use crate::evdev::EvdevReader;
use crate::font::FontAtlas;
use crate::gpu::GpuRenderer;
use crate::model::{TrackpadInfo, WorkspaceLayout};
use crate::state::TouchpadState;
use crate::ui::{
    build_ui, DiagnosticSummary, OpenPanel, ParamId, Settings, UiAction, UiDrawList, UiState,
};

// Linux evdev keyboard scancodes (delivered directly by wl_keyboard::Event::Key).
const KEY_ESC: u32 = 1;
const KEY_Q: u32 = 16;
const KEY_T: u32 = 20;
const KEY_D: u32 = 32;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_C: u32 = 46;
const KEY_COMMA: u32 = 51;
const KEY_SLASH: u32 = 53;

const BTN_LEFT_LINUX: u32 = 0x110;

struct WaylandApp {
    compositor: Option<wl_compositor::WlCompositor>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    decoration_mgr: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,

    surface: Option<wl_surface::WlSurface>,
    xdg_surface: Option<xdg_surface::XdgSurface>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    _decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,

    width: i32,
    height: i32,
    pending_width: i32,
    pending_height: i32,
    configured: bool,
    resized: bool,
    fullscreen: bool,
    should_quit: bool,

    frame_pending: bool,
    needs_redraw: bool,

    settings: Settings,
    settings_dirty: bool,
    ui: UiState,
    pending_click: Option<(f32, f32)>,
    demo_toggled_off: bool,
    clear_trails_requested: bool,
    toggle_fullscreen_requested: bool,
}

impl WaylandApp {
    fn new(cfg: &Config, settings: Settings) -> Self {
        Self {
            compositor: None,
            wm_base: None,
            decoration_mgr: None,
            seat: None,
            keyboard: None,
            pointer: None,
            surface: None,
            xdg_surface: None,
            toplevel: None,
            _decoration: None,
            width: cfg.width as i32,
            height: cfg.height as i32,
            pending_width: cfg.width as i32,
            pending_height: cfg.height as i32,
            configured: false,
            resized: false,
            fullscreen: false,
            should_quit: false,
            frame_pending: false,
            needs_redraw: true,
            settings,
            settings_dirty: false,
            ui: UiState {
                open_panel: cfg.open_panel,
                ..UiState::default()
            },
            pending_click: None,
            demo_toggled_off: false,
            clear_trails_requested: false,
            toggle_fullscreen_requested: false,
        }
    }

    fn apply_action(&mut self, action: UiAction) {
        let defaults = Settings::default();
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
                self.settings_dirty = true;
            }
            UiAction::ToggleGrid => {
                self.settings.show_grid = !self.settings.show_grid;
                self.settings_dirty = true;
            }
            UiAction::SetLabels(mode) => {
                if self.settings.labels != mode {
                    self.settings.labels = mode;
                    self.settings_dirty = true;
                }
            }
            UiAction::SetBar(bar) => {
                if self.settings.bar_placement != bar {
                    self.settings.bar_placement = bar;
                    self.settings_dirty = true;
                }
            }
            UiAction::SetTheme(theme) => {
                if self.settings.theme != theme {
                    self.settings.theme = theme;
                    self.settings_dirty = true;
                }
            }
            UiAction::ToggleDemo => {
                let was_demo = self.settings.demo_mode;
                self.settings.demo_mode = !self.settings.demo_mode;
                if was_demo && !self.settings.demo_mode {
                    self.demo_toggled_off = true;
                }
            }
            UiAction::ToggleFullscreen => {
                self.toggle_fullscreen_requested = true;
            }
            UiAction::ClearTrails => {
                self.clear_trails_requested = true;
            }
            UiAction::ToggleParamHelp(param) => {
                self.ui.open_param_help = if self.ui.open_param_help == Some(param) {
                    None
                } else {
                    Some(param)
                };
            }
            UiAction::ResetParam(param) => {
                match param {
                    ParamId::Trails => {
                        self.settings.show_trails = defaults.show_trails;
                        self.settings_dirty = true;
                    }
                    ParamId::Grid => {
                        self.settings.show_grid = defaults.show_grid;
                        self.settings_dirty = true;
                    }
                    ParamId::Labels => {
                        self.settings.labels = defaults.labels;
                        self.settings_dirty = true;
                    }
                    ParamId::Bar => {
                        self.settings.bar_placement = defaults.bar_placement;
                        self.settings_dirty = true;
                    }
                    ParamId::Theme => {
                        self.settings.theme = defaults.theme;
                        self.settings_dirty = true;
                    }
                    ParamId::Demo => {
                        if self.settings.demo_mode {
                            self.settings.demo_mode = false;
                            self.demo_toggled_off = true;
                        }
                    }
                    ParamId::Fullscreen => {
                        if self.fullscreen {
                            self.toggle_fullscreen_requested = true;
                        }
                    }
                }
            }
        }
        self.needs_redraw = true;
    }
}

fn update_opaque_region(
    compositor: &wl_compositor::WlCompositor,
    surface: &wl_surface::WlSurface,
    qh: &QueueHandle<WaylandApp>,
    width: i32,
    height: i32,
) {
    let region = compositor.create_region(qh, ());
    region.add(0, 0, width.max(1), height.max(1));
    surface.set_opaque_region(Some(&region));
    region.destroy();
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor =
                        Some(registry.bind::<wl_compositor::WlCompositor, _, _>(name, version.min(4), qh, ()));
                }
                "xdg_wm_base" => {
                    state.wm_base =
                        Some(registry.bind::<xdg_wm_base::XdgWmBase, _, _>(name, version.min(2), qh, ()));
                }
                "zxdg_decoration_manager_v1" => {
                    state.decoration_mgr = Some(
                        registry.bind::<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, _, _>(
                            name,
                            version.min(1),
                            qh,
                            (),
                        ),
                    );
                }
                "wl_seat" if state.seat.is_none() => {
                    state.seat =
                        Some(registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_region::WlRegion, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            if state.pending_width > 0 && state.pending_height > 0 {
                if state.pending_width != state.width || state.pending_height != state.height {
                    state.width = state.pending_width;
                    state.height = state.pending_height;
                    state.resized = true;
                }
            }
            state.configured = true;
            state.needs_redraw = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                if width > 0 {
                    state.pending_width = width;
                }
                if height > 0 {
                    state.pending_height = height;
                }
                let fs_val = xdg_toplevel::State::Fullscreen as u32;
                let next_fs = states
                    .chunks_exact(4)
                    .any(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]) == fs_val);
                if next_fs != state.fullscreen {
                    state.fullscreen = next_fs;
                    state.needs_redraw = true;
                }
            }
            xdg_toplevel::Event::Close => {
                state.should_quit = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
        _: zxdg_decoration_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        _: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.ui.pointer_pos = Some((surface_x as f32, surface_y as f32));
            }
            wl_pointer::Event::Leave { .. } => {
                state.ui.pointer_pos = None;
                if state.ui.hovered.take().is_some() {
                    state.needs_redraw = true;
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if button == BTN_LEFT_LINUX => {
                if let Some(pos) = state.ui.pointer_pos {
                    state.pending_click = Some(pos);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key {
            key,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = event
        {
            match key {
                KEY_ESC => {
                    if state.ui.close_topmost() {
                        state.needs_redraw = true;
                    } else {
                        state.should_quit = true;
                    }
                }
                KEY_Q => state.should_quit = true,
                KEY_SLASH => state.apply_action(UiAction::ToggleHelp),
                KEY_COMMA => state.apply_action(UiAction::ToggleSettings),
                KEY_T => state.apply_action(UiAction::ToggleTrails),
                KEY_G => state.apply_action(UiAction::ToggleGrid),
                KEY_C => state.apply_action(UiAction::ClearTrails),
                KEY_D => state.apply_action(UiAction::ToggleDemo),
                KEY_F => state.apply_action(UiAction::ToggleFullscreen),
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.frame_pending = false;
        }
    }
}

pub fn run(cfg: Config) -> Result<(), String> {
    let start = Instant::now();
    let now_secs = || start.elapsed().as_secs_f64();

    // Load saved settings and apply any explicit CLI overrides.
    let mut settings = if cfg.smoke_test {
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

    let evdev = if settings.demo_mode && cfg.device.is_none() {
        EvdevReader::open(None).ok()
    } else {
        match EvdevReader::open(cfg.device.as_deref()) {
            Ok(dev) => Some(dev),
            Err(err) => return Err(err),
        }
    };

    let trackpad_info = evdev
        .as_ref()
        .map(|d| d.info.clone())
        .unwrap_or_else(TrackpadInfo::synthetic_bcm5974);
    let mut touchpad = TouchpadState::new(trackpad_info.clone());
    if let Some(ref dev) = evdev {
        dev.sync_slots(&mut touchpad, now_secs());
    }

    let mut atlas = FontAtlas::new();

    let conn = Connection::connect_to_env()
        .map_err(|e| format!("failed to connect to Wayland display (is WAYLAND_DISPLAY set?): {e}"))?;
    let mut event_queue = conn.new_event_queue::<WaylandApp>();
    let qh = event_queue.handle();

    let mut app = WaylandApp::new(&cfg, settings);
    let _registry = conn.display().get_registry(&qh, ());
    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("Wayland initial roundtrip failed: {e}"))?;

    let compositor = app
        .compositor
        .clone()
        .ok_or_else(|| "Wayland compositor missing wl_compositor".to_string())?;
    let wm_base = app
        .wm_base
        .clone()
        .ok_or_else(|| "Wayland compositor missing xdg_wm_base".to_string())?;

    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_title(format!("Trackpad Viz — {}", trackpad_info.name));
    toplevel.set_app_id("trackpad-viz".to_string());
    toplevel.set_min_size(320, 240);

    if let Some(ref deco_mgr) = app.decoration_mgr {
        let deco = deco_mgr.get_toplevel_decoration(&toplevel, &qh, ());
        deco.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
        app._decoration = Some(deco);
    }

    update_opaque_region(&compositor, &surface, &qh, app.width, app.height);
    surface.commit();
    app.surface = Some(surface.clone());
    app.xdg_surface = Some(xdg_surface);
    app.toplevel = Some(toplevel.clone());

    while !app.configured && !app.should_quit {
        event_queue
            .blocking_dispatch(&mut app)
            .map_err(|e| format!("Wayland configure dispatch failed: {e}"))?;
    }
    if app.should_quit {
        return Ok(());
    }

    update_opaque_region(&compositor, &surface, &qh, app.width, app.height);

    let wl_display_ptr = conn.backend().display_ptr() as *mut c_void;
    let wl_surface_ptr = surface.id().as_ptr() as *mut c_void;
    let mut gpu = GpuRenderer::new(
        wl_display_ptr,
        wl_surface_ptr,
        app.width,
        app.height,
        cfg.allow_software_renderer,
        &mut atlas,
    )?;

    let (w_mm, h_mm) = trackpad_info.physical_size_mm();
    eprintln!(
        "trackpad-viz: device={} ({}, {:.1}x{:.1} mm, {} slots) | vendor={} | renderer={} ({})",
        trackpad_info.name,
        trackpad_info.path,
        w_mm,
        h_mm,
        trackpad_info.slot_count,
        gpu.info.vendor,
        gpu.info.renderer,
        gpu.info.version
    );

    if cfg.smoke_test || cfg.record_demo_dir.is_some() {
        if let Some(ref out_dir) = cfg.record_demo_dir {
            std::fs::create_dir_all(out_dir)
                .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;
            let fps = cfg.record_fps.max(1) as f64;
            let dt = 1.0 / fps;
            let warmup = cfg.record_fps.max(1);
            for i in 0..warmup {
                let t = (i as f64 - warmup as f64) * dt;
                touchpad.apply_demo_frame(t);
            }
            for frame in 0..cfg.record_frames {
                let t = frame as f64 * dt;
                touchpad.apply_demo_frame(t);
                let layout = WorkspaceLayout::compute(
                    app.width as f32,
                    app.height as f32,
                    touchpad.info.aspect_ratio(),
                    app.settings.bar_placement,
                );
                let diag = DiagnosticSummary {
                    gpu_renderer: &gpu.info.renderer,
                    gpu_version: &gpu.info.version,
                    fullscreen: app.fullscreen,
                };
                let ui_dl = build_ui(
                    app.width as f32,
                    app.height as f32,
                    &layout,
                    &app.settings,
                    &app.ui,
                    &touchpad,
                    &diag,
                    &atlas,
                );
                let frame_path = out_dir.join(format!("frame_{frame:04}.ppm"));
                let rb = gpu.render_and_capture(
                    &touchpad,
                    &layout,
                    &app.settings,
                    &ui_dl,
                    &mut atlas,
                    t,
                    Some(&frame_path),
                )?;
                if rb.min_alpha < 255 {
                    return Err(format!("non-opaque pixel detected (min_alpha={})", rb.min_alpha));
                }
                let _ = event_queue.roundtrip(&mut app);
            }
            return Ok(());
        }

        let mut rendered = 0u32;
        let total_frames = 12u32;
        let mut readback = crate::gpu::FrameReadback {
            min_luma: 0,
            max_luma: 0,
            min_alpha: 255,
        };
        for frame in 0..total_frames {
            let t = 0.25 + frame as f64 * 0.05;
            touchpad.apply_demo_frame(t);
            let layout = WorkspaceLayout::compute(
                app.width as f32,
                app.height as f32,
                touchpad.info.aspect_ratio(),
                app.settings.bar_placement,
            );
            let diag = DiagnosticSummary {
                gpu_renderer: &gpu.info.renderer,
                gpu_version: &gpu.info.version,
                fullscreen: app.fullscreen,
            };
            let ui_dl = build_ui(
                app.width as f32,
                app.height as f32,
                &layout,
                &app.settings,
                &app.ui,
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
                &app.settings,
                &ui_dl,
                &mut atlas,
                t,
                dump_path,
            )?;
            rendered += 1;
            let _ = event_queue.roundtrip(&mut app);
        }
        eprintln!(
            "trackpad-viz smoke-test OK: frames={rendered} size={}x{} luma_range={}..{} min_alpha={}",
            app.width, app.height, readback.min_luma, readback.max_luma, readback.min_alpha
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
        return Ok(());
    }

    let wl_fd = conn.as_fd().as_raw_fd();
    let evdev_fd = evdev.as_ref().map(|d| d.fd());
    let mut last_ui_dl = UiDrawList::default();

    while !app.should_quit {
        event_queue
            .dispatch_pending(&mut app)
            .map_err(|e| format!("Wayland dispatch failed: {e}"))?;

        if app.should_quit {
            break;
        }

        // Update pointer hover state against the last drawn UI hitboxes.
        let next_hover = app
            .ui
            .pointer_pos
            .and_then(|(px, py)| last_ui_dl.hit_test(px, py));
        if next_hover != app.ui.hovered {
            app.ui.hovered = next_hover;
            app.needs_redraw = true;
        }

        // Handle pointer click against rail buttons, controls, or outside-click dismissal.
        if let Some((cx, cy)) = app.pending_click.take() {
            if let Some(action) = last_ui_dl.hit_test(cx, cy) {
                app.apply_action(action);
            } else if app.ui.open_panel != OpenPanel::None && !last_ui_dl.point_inside_overlay(cx, cy)
            {
                app.ui.open_param_help = None;
                app.ui.open_panel = OpenPanel::None;
                app.needs_redraw = true;
            } else if app.ui.open_param_help.is_some()
                && last_ui_dl
                    .tooltip_rect
                    .is_some_and(|r| !r.contains(cx, cy))
            {
                app.ui.open_param_help = None;
                app.needs_redraw = true;
            }
        }

        if app.settings_dirty {
            app.settings.save_default_file();
            app.settings_dirty = false;
        }

        if app.clear_trails_requested {
            touchpad.clear_trails();
            app.clear_trails_requested = false;
        }
        if app.demo_toggled_off {
            touchpad.clear_trails();
            if let Some(ref dev) = evdev {
                dev.sync_slots(&mut touchpad, now_secs());
            } else {
                touchpad.resync_slots(0, &[], now_secs());
            }
            app.demo_toggled_off = false;
        }
        if app.toggle_fullscreen_requested {
            if app.fullscreen {
                toplevel.unset_fullscreen();
            } else {
                toplevel.set_fullscreen(None);
            }
            app.toggle_fullscreen_requested = false;
        }
        if app.resized {
            gpu.resize(app.width, app.height, 1.0);
            update_opaque_region(&compositor, &surface, &qh, app.width, app.height);
            app.resized = false;
            app.needs_redraw = true;
        }

        let t = now_secs();
        if app.settings.demo_mode {
            touchpad.apply_demo_frame(t);
            app.needs_redraw = true;
        } else {
            let had_trails = touchpad.has_fading_trails(t);
            touchpad.prune_trails(t);
            if had_trails {
                app.needs_redraw = true;
            }
        }

        if app.needs_redraw && !app.frame_pending {
            surface.frame(&qh, ());
            app.frame_pending = true;
            app.needs_redraw = false;

            let layout = WorkspaceLayout::compute(
                app.width as f32,
                app.height as f32,
                touchpad.info.aspect_ratio(),
                app.settings.bar_placement,
            );
            let diag = DiagnosticSummary {
                gpu_renderer: &gpu.info.renderer,
                gpu_version: &gpu.info.version,
                fullscreen: app.fullscreen,
            };
            last_ui_dl = build_ui(
                app.width as f32,
                app.height as f32,
                &layout,
                &app.settings,
                &app.ui,
                &touchpad,
                &diag,
                &atlas,
            );
            gpu.render(&touchpad, &layout, &app.settings, &last_ui_dl, &mut atlas, t)?;
        }

        event_queue
            .flush()
            .map_err(|e| format!("Wayland flush failed: {e}"))?;

        let animating = app.settings.demo_mode
            || (app.settings.show_trails && touchpad.has_fading_trails(now_secs()));
        let timeout_ms: i32 = if app.needs_redraw && !app.frame_pending {
            0
        } else if animating {
            16
        } else {
            -1
        };

        if let Some(read_guard) = event_queue.prepare_read() {
            let mut fds = [
                libc::pollfd {
                    fd: wl_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: evdev_fd.unwrap_or(-1),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let nfds: libc::nfds_t = if evdev_fd.is_some() { 2 } else { 1 };
            let rc = unsafe { libc::poll(fds.as_mut_ptr(), nfds, timeout_ms) };
            if rc < 0 {
                drop(read_guard);
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("poll failed: {err}"));
            }

            if (fds[0].revents & libc::POLLIN) != 0 {
                if let Err(wayland_client::backend::WaylandError::Io(io_err)) = read_guard.read() {
                    if io_err.kind() != std::io::ErrorKind::WouldBlock {
                        return Err(format!("Wayland read failed: {io_err}"));
                    }
                }
            } else {
                drop(read_guard);
            }

            if (fds[0].revents & (libc::POLLHUP | libc::POLLERR)) != 0 {
                break;
            }

            if nfds == 2 && (fds[1].revents & libc::POLLIN) != 0 {
                if let Some(ref dev) = evdev {
                    match dev.drain_events(&mut touchpad, now_secs()) {
                        Ok(changed) => {
                            if changed && !app.settings.demo_mode {
                                app.needs_redraw = true;
                            }
                        }
                        Err(err) => {
                            return Err(format!("evdev read error: {err}"));
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
