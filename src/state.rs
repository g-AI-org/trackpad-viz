use std::collections::VecDeque;
use std::f32::consts::TAU;

use crate::model::{EllipseGeometry, TrackpadInfo};

// Linux evdev event types & codes (kept platform-independent for unit testing on macOS).
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;

pub const SYN_REPORT: u16 = 0x00;
pub const SYN_DROPPED: u16 = 0x03;

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_TOUCH: u16 = 0x14a;

pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_TOUCH_MAJOR: u16 = 0x30;
pub const ABS_MT_TOUCH_MINOR: u16 = 0x31;
pub const ABS_MT_WIDTH_MAJOR: u16 = 0x32;
pub const ABS_MT_WIDTH_MINOR: u16 = 0x33;
pub const ABS_MT_ORIENTATION: u16 = 0x34;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;
pub const ABS_MT_PRESSURE: u16 = 0x3a;

pub const TRAIL_LIFETIME_SECS: f32 = 0.85;
const MAX_TRAILS: usize = 32;
const MAX_TRAIL_POINTS: usize = 72;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEvent {
    pub ev_type: u16,
    pub code: u16,
    pub value: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawSlot {
    pub tracking_id: i32,
    pub x: i32,
    pub y: i32,
    pub touch_major: i32,
    pub touch_minor: i32,
    pub width_major: i32,
    pub width_minor: i32,
    pub orientation: i32,
    pub pressure: i32,
}

impl RawSlot {
    pub fn inactive() -> Self {
        Self {
            tracking_id: -1,
            ..Self::default()
        }
    }

    pub fn is_active(&self) -> bool {
        self.tracking_id >= 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveFinger {
    pub slot: usize,
    pub tracking_id: i32,
    pub x: f32,
    pub y: f32,
    pub x_mm: f32,
    pub y_mm: f32,
    pub ellipse: EllipseGeometry,
    pub pressure: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailPoint {
    pub x: f32,
    pub y: f32,
    pub time_secs: f64,
}

#[derive(Debug, Clone)]
pub struct FingerTrail {
    pub slot: usize,
    pub tracking_id: i32,
    pub active: bool,
    pub ended_at: Option<f64>,
    pub points: VecDeque<TrailPoint>,
}

/// Complete multi-touch Protocol B state machine with atomic `SYN_REPORT` commits and trails.
#[derive(Debug, Clone)]
pub struct TouchpadState {
    pub info: TrackpadInfo,
    current_slot: usize,
    pending: Vec<RawSlot>,
    committed: Vec<RawSlot>,
    pending_button_left: bool,
    pub button_left: bool,
    pub needs_resync: bool,
    pub total_frames: u64,
    pub max_simultaneous: usize,
    pub trails: Vec<FingerTrail>,
}

impl TouchpadState {
    pub fn new(info: TrackpadInfo) -> Self {
        let count = info.slot_count.clamp(1, 32);
        let empty = vec![RawSlot::inactive(); count];
        Self {
            info,
            current_slot: 0,
            pending: empty.clone(),
            committed: empty,
            pending_button_left: false,
            button_left: false,
            needs_resync: false,
            total_frames: 0,
            max_simultaneous: 0,
            trails: Vec::new(),
        }
    }

    /// Replaces all slot states from an `EVIOCGMTSLOTS` snapshot (startup or after `SYN_DROPPED`).
    pub fn resync_slots(&mut self, current_slot: usize, slots: &[RawSlot], now_secs: f64) {
        self.current_slot = current_slot.min(self.pending.len().saturating_sub(1));
        for (dst, src) in self.pending.iter_mut().zip(slots.iter()) {
            *dst = *src;
        }
        for dst in self.pending.iter_mut().skip(slots.len()) {
            *dst = RawSlot::inactive();
        }
        self.needs_resync = false;
        self.commit(now_secs);
    }

    /// Commits a full direct touch frame (used by macOS `MultitouchSupport.framework`).
    pub fn apply_direct_touches(&mut self, slots: &[RawSlot], button_left: bool, now_secs: f64) {
        self.pending_button_left = button_left;
        for (dst, src) in self.pending.iter_mut().zip(slots.iter()) {
            *dst = *src;
        }
        for dst in self.pending.iter_mut().skip(slots.len()) {
            *dst = RawSlot::inactive();
        }
        self.commit(now_secs);
    }

    /// Feeds one Linux `input_event`. Returns `true` when `SYN_REPORT` commits a new snapshot.
    pub fn apply_event(&mut self, ev: RawEvent, now_secs: f64) -> bool {
        match ev.ev_type {
            EV_SYN => match ev.code {
                SYN_REPORT => {
                    self.commit(now_secs);
                    return true;
                }
                SYN_DROPPED => {
                    self.needs_resync = true;
                }
                _ => {}
            },
            EV_KEY => match ev.code {
                BTN_LEFT => {
                    self.pending_button_left = ev.value != 0;
                }
                BTN_TOUCH if !self.info.has_mt => {
                    if ev.value != 0 {
                        if self.pending[0].tracking_id < 0 {
                            self.pending[0].tracking_id = 1;
                        }
                    } else {
                        self.pending[0].tracking_id = -1;
                    }
                }
                _ => {}
            },
            EV_ABS => {
                if ev.code == ABS_MT_SLOT {
                    if ev.value >= 0 {
                        let idx = ev.value as usize;
                        if idx < self.pending.len() {
                            self.current_slot = idx;
                        }
                    }
                    return false;
                }

                let slot = &mut self.pending[self.current_slot];
                match ev.code {
                    ABS_MT_TRACKING_ID => {
                        slot.tracking_id = ev.value;
                        if ev.value < 0 {
                            slot.touch_major = 0;
                            slot.touch_minor = 0;
                            slot.width_major = 0;
                            slot.width_minor = 0;
                            slot.pressure = 0;
                        }
                    }
                    ABS_MT_POSITION_X => slot.x = ev.value,
                    ABS_MT_POSITION_Y => slot.y = ev.value,
                    ABS_MT_TOUCH_MAJOR => slot.touch_major = ev.value,
                    ABS_MT_TOUCH_MINOR => slot.touch_minor = ev.value,
                    ABS_MT_WIDTH_MAJOR => slot.width_major = ev.value,
                    ABS_MT_WIDTH_MINOR => slot.width_minor = ev.value,
                    ABS_MT_ORIENTATION => slot.orientation = ev.value,
                    ABS_MT_PRESSURE => slot.pressure = ev.value,
                    ABS_X if !self.info.has_mt => self.pending[0].x = ev.value,
                    ABS_Y if !self.info.has_mt => self.pending[0].y = ev.value,
                    _ => {}
                }
            }
            _ => {}
        }
        false
    }

    fn commit(&mut self, now_secs: f64) {
        self.button_left = self.pending_button_left;
        self.total_frames = self.total_frames.wrapping_add(1);

        let mut active_count = 0usize;
        for slot_idx in 0..self.pending.len() {
            let prev = self.committed[slot_idx];
            let next = self.pending[slot_idx];
            self.committed[slot_idx] = next;

            // Mark ended trail if previous contact lifted or changed tracking ID.
            if prev.is_active() && (!next.is_active() || next.tracking_id != prev.tracking_id) {
                if let Some(trail) = self
                    .trails
                    .iter_mut()
                    .rev()
                    .find(|t| t.active && t.slot == slot_idx && t.tracking_id == prev.tracking_id)
                {
                    trail.active = false;
                    trail.ended_at = Some(now_secs);
                }
            }

            if next.is_active() {
                active_count += 1;
                let (nx, ny) = self.info.normalize_xy(next.x, next.y);
                self.record_trail_point(slot_idx, next.tracking_id, nx, ny, now_secs);
            }
        }

        if active_count > self.max_simultaneous {
            self.max_simultaneous = active_count;
        }
        self.prune_trails(now_secs);
    }

    fn record_trail_point(
        &mut self,
        slot: usize,
        tracking_id: i32,
        x: f32,
        y: f32,
        now_secs: f64,
    ) {
        if let Some(trail) = self
            .trails
            .iter_mut()
            .rev()
            .find(|t| t.active && t.slot == slot && t.tracking_id == tracking_id)
        {
            let should_push = match trail.points.back() {
                None => true,
                Some(last) => {
                    let dx = x - last.x;
                    let dy = y - last.y;
                    dx * dx + dy * dy >= 0.000016 // ~0.4% pad movement threshold
                }
            };
            if should_push {
                if trail.points.len() >= MAX_TRAIL_POINTS {
                    trail.points.pop_front();
                }
                trail.points.push_back(TrailPoint {
                    x,
                    y,
                    time_secs: now_secs,
                });
            }
        } else {
            let mut points = VecDeque::with_capacity(MAX_TRAIL_POINTS);
            points.push_back(TrailPoint {
                x,
                y,
                time_secs: now_secs,
            });
            self.trails.push(FingerTrail {
                slot,
                tracking_id,
                active: true,
                ended_at: None,
                points,
            });
            if self.trails.len() > MAX_TRAILS {
                self.trails.remove(0);
            }
        }
    }

    pub fn prune_trails(&mut self, now_secs: f64) {
        let cutoff = now_secs - TRAIL_LIFETIME_SECS as f64;
        for trail in &mut self.trails {
            while let Some(front) = trail.points.front() {
                if front.time_secs < cutoff {
                    trail.points.pop_front();
                } else {
                    break;
                }
            }
        }
        self.trails.retain(|t| {
            t.active
                || !t.points.is_empty()
                || t.ended_at
                    .is_some_and(|end| now_secs - end < TRAIL_LIFETIME_SECS as f64)
        });
    }

    pub fn clear_trails(&mut self) {
        self.trails.clear();
    }

    /// True if inactive trails are still fading out and need periodic frame updates.
    pub fn has_fading_trails(&self, now_secs: f64) -> bool {
        self.trails.iter().any(|t| {
            !t.points.is_empty()
                && (!t.active
                    || t.points
                        .front()
                        .is_some_and(|p| now_secs - p.time_secs > 0.02))
        })
    }

    pub fn active_fingers(&self) -> Vec<ActiveFinger> {
        let mut out = Vec::new();
        for (slot_idx, raw) in self.committed.iter().enumerate() {
            if !raw.is_active() {
                continue;
            }
            let (x, y) = self.info.normalize_xy(raw.x, raw.y);
            let (x_mm, y_mm) = self.info.to_mm(raw.x, raw.y);
            let ellipse = self.info.contact_ellipse(
                raw.touch_major,
                raw.touch_minor,
                raw.width_major,
                raw.width_minor,
                raw.orientation,
            );
            let pressure = self.info.pressure.map(|p| p.normalize(raw.pressure));
            out.push(ActiveFinger {
                slot: slot_idx,
                tracking_id: raw.tracking_id,
                x,
                y,
                x_mm,
                y_mm,
                ellipse,
                pressure,
            });
        }
        out
    }

    /// Populates a seamless 6.0 s periodic 5-finger multi-touch choreography for `--demo`,
    /// `--smoke-test`, and `--record-demo`.
    pub fn apply_demo_frame(&mut self, t_secs: f64) {
        const LOOP_SECS: f64 = 6.0;
        let phase_u = (t_secs.rem_euclid(LOOP_SECS) / LOOP_SECS) as f32;
        let w = phase_u * TAU;

        let x_span = self.info.x.span();
        let y_span = self.info.y.span();
        let aspect = self.info.aspect_ratio().max(0.8);
        let to_raw_x = |nx: f32| self.info.x.min + (nx.clamp(0.0, 1.0) * x_span) as i32;
        let to_raw_y = |ny: f32| self.info.y.min + (ny.clamp(0.0, 1.0) * y_span) as i32;

        // Smooth hand glide + rotation + pinch/spread (all exact integer harmonics of w).
        let cx = 0.50 + 0.13 * w.sin();
        let cy = 0.53 + 0.065 * (2.0 * w).sin();
        let hand_rot = 0.44 * (w - 0.5).cos();
        let spread = 0.84 + 0.24 * (2.0 * w).cos();
        let cos_r = hand_rot.cos();
        let sin_r = hand_rot.sin();

        // Ergonomic 5-finger offsets (thumb + 4 fingers) in pad-height units.
        let finger_spec: [(f32, f32, f32, f32, f32); 5] = [
            (-0.27, 0.21, 780.0, 560.0, -0.45), // #0 thumb
            (-0.15, -0.15, 620.0, 460.0, -0.14), // #1 index
            (0.00, -0.23, 650.0, 480.0, 0.02),   // #2 middle
            (0.14, -0.16, 600.0, 445.0, 0.16),   // #3 ring
            (0.26, -0.02, 530.0, 400.0, 0.30),   // #4 pinky
        ];

        let mut slots = vec![RawSlot::inactive(); self.pending.len()];
        for (i, &(ox, oy, base_maj, base_min, base_ang)) in
            finger_spec.iter().enumerate().take(slots.len())
        {
            let fi = i as f32;
            // Subtle organic per-finger curl/wiggle (integer harmonics -> seamless loop).
            let dx = ox * spread + 0.022 * (2.0 * w + fi * 1.1).sin();
            let dy = oy * spread + 0.020 * (w + fi * 0.9).cos();

            let rx = dx * cos_r - dy * sin_r;
            let ry = dx * sin_r + dy * cos_r;
            let nx = (cx + rx / aspect).clamp(0.08, 0.92);
            let ny = (cy + ry).clamp(0.10, 0.90);

            let pulse = 1.0 + 0.14 * (2.0 * w + fi * 0.8).sin();
            let major = (base_maj * pulse) as i32;
            let minor = (base_min * pulse) as i32;
            let total_ang = (hand_rot + base_ang).clamp(-1.45, 1.45);
            let orient = ((total_ang / std::f32::consts::FRAC_PI_2) * 16384.0) as i32;

            slots[i] = RawSlot {
                tracking_id: 100 + i as i32,
                x: to_raw_x(nx),
                y: to_raw_y(ny),
                touch_major: major,
                touch_minor: minor,
                width_major: major + 310,
                width_minor: minor + 260,
                orientation: orient.clamp(-16384, 16384),
                pressure: 130,
            };
        }

        // Brief physical clickpad press around the middle of the loop.
        self.pending_button_left = phase_u >= 0.46 && phase_u <= 0.54;
        self.pending = slots;
        self.commit(t_secs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mt_protocol_b_tracks_multiple_fingers_and_lifts_cleanly() {
        let info = TrackpadInfo::synthetic_bcm5974();
        let mut st = TouchpadState::new(info);

        // Two fingers down in one SYN_REPORT frame.
        let events = [
            RawEvent { ev_type: EV_ABS, code: ABS_MT_SLOT, value: 0 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_TRACKING_ID, value: 42 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_POSITION_X, value: -4750 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_POSITION_Y, value: -150 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_TOUCH_MAJOR, value: 600 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_TOUCH_MINOR, value: 450 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_SLOT, value: 1 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_TRACKING_ID, value: 43 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_POSITION_X, value: 5280 },
            RawEvent { ev_type: EV_ABS, code: ABS_MT_POSITION_Y, value: 6730 },
            RawEvent { ev_type: EV_KEY, code: BTN_LEFT, value: 1 },
            RawEvent { ev_type: EV_SYN, code: SYN_REPORT, value: 0 },
        ];
        let mut committed = false;
        for ev in events {
            if st.apply_event(ev, 1.0) {
                committed = true;
            }
        }
        assert!(committed);
        assert!(st.button_left);
        assert_eq!(st.max_simultaneous, 2);

        let fingers = st.active_fingers();
        assert_eq!(fingers.len(), 2);
        assert_eq!(fingers[0].slot, 0);
        assert_eq!(fingers[0].tracking_id, 42);
        assert_eq!((fingers[0].x, fingers[0].y), (0.0, 0.0));
        assert_eq!(fingers[1].slot, 1);
        assert_eq!(fingers[1].tracking_id, 43);
        assert_eq!((fingers[1].x, fingers[1].y), (1.0, 1.0));

        // Lift finger 0; finger 1 stays active and finger 0's trail enters fade-out.
        st.apply_event(RawEvent { ev_type: EV_ABS, code: ABS_MT_SLOT, value: 0 }, 1.2);
        st.apply_event(RawEvent { ev_type: EV_ABS, code: ABS_MT_TRACKING_ID, value: -1 }, 1.2);
        st.apply_event(RawEvent { ev_type: EV_KEY, code: BTN_LEFT, value: 0 }, 1.2);
        st.apply_event(RawEvent { ev_type: EV_SYN, code: SYN_REPORT, value: 0 }, 1.2);

        assert!(!st.button_left);
        assert_eq!(st.active_fingers().len(), 1);
        assert_eq!(st.active_fingers()[0].slot, 1);
        assert!(st.has_fading_trails(1.3));

        // After trail lifetime elapses, inactive trail is pruned.
        st.prune_trails(3.0);
        assert_eq!(st.trails.len(), 1);
        assert!(st.trails[0].active);
    }

    #[test]
    fn syn_dropped_and_resync_clears_ghost_contacts() {
        let mut st = TouchpadState::new(TrackpadInfo::synthetic_bcm5974());
        st.apply_event(RawEvent { ev_type: EV_ABS, code: ABS_MT_SLOT, value: 0 }, 0.1);
        st.apply_event(RawEvent { ev_type: EV_ABS, code: ABS_MT_TRACKING_ID, value: 7 }, 0.1);
        st.apply_event(RawEvent { ev_type: EV_SYN, code: SYN_REPORT, value: 0 }, 0.1);
        assert_eq!(st.active_fingers().len(), 1);

        st.apply_event(RawEvent { ev_type: EV_SYN, code: SYN_DROPPED, value: 0 }, 0.2);
        assert!(st.needs_resync);

        let empty = vec![RawSlot::inactive(); 16];
        st.resync_slots(0, &empty, 0.25);
        assert!(!st.needs_resync);
        assert!(st.active_fingers().is_empty());
    }

    #[test]
    fn demo_frame_generates_active_multitouch_fingers() {
        let mut st = TouchpadState::new(TrackpadInfo::synthetic_bcm5974());
        st.apply_demo_frame(0.5);
        assert!(st.active_fingers().len() >= 3);
    }
}
