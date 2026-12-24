use std::ffi::CString;
use std::fs;
use std::io;
use std::mem;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::RawFd;
use std::path::{Path, PathBuf};

use crate::model::{score_touchpad_candidate, AxisInfo, DeviceCandidate, TrackpadInfo};
use crate::state::{
    RawEvent, RawSlot, TouchpadState, ABS_MT_ORIENTATION, ABS_MT_POSITION_X, ABS_MT_POSITION_Y,
    ABS_MT_PRESSURE, ABS_MT_SLOT, ABS_MT_TOUCH_MAJOR, ABS_MT_TOUCH_MINOR, ABS_MT_TRACKING_ID,
    ABS_MT_WIDTH_MAJOR, ABS_MT_WIDTH_MINOR, ABS_X, ABS_Y, EV_ABS, EV_KEY,
};

const IOC_READ: libc::c_ulong = 2;
const INPUT_PROP_POINTER: usize = 0x00;
const INPUT_PROP_DIRECT: usize = 0x01;
const INPUT_PROP_BUTTONPAD: usize = 0x02;
const BTN_TOOL_FINGER: usize = 0x145;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

const fn ioc_read(nr: u8, size: usize) -> libc::c_ulong {
    (IOC_READ << 30) | ((size as libc::c_ulong) << 16) | ((b'E' as libc::c_ulong) << 8) | (nr as libc::c_ulong)
}

fn bit_is_set(bytes: &[u8], bit: usize) -> bool {
    let byte = bit / 8;
    let mask = 1u8 << (bit % 8);
    bytes.get(byte).is_some_and(|b| (b & mask) != 0)
}

fn ioctl_get_name(fd: RawFd) -> io::Result<String> {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::ioctl(fd, ioc_read(0x06, buf.len()), buf.as_mut_ptr()) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Ok(String::from_utf8_lossy(&buf[..end]).trim().to_string())
}

fn ioctl_get_prop(fd: RawFd) -> [u8; 8] {
    let mut buf = [0u8; 8];
    let _ = unsafe { libc::ioctl(fd, ioc_read(0x09, buf.len()), buf.as_mut_ptr()) };
    buf
}

fn ioctl_get_bits(fd: RawFd, ev_type: u16, buf: &mut [u8]) -> bool {
    let nr = 0x20u8.saturating_add(ev_type as u8);
    let rc = unsafe { libc::ioctl(fd, ioc_read(nr, buf.len()), buf.as_mut_ptr()) };
    rc >= 0
}

fn ioctl_get_abs(fd: RawFd, code: u16) -> Option<InputAbsInfo> {
    let mut info = InputAbsInfo::default();
    let nr = 0x40u8.saturating_add(code as u8);
    let rc = unsafe {
        libc::ioctl(
            fd,
            ioc_read(nr, mem::size_of::<InputAbsInfo>()),
            &mut info as *mut InputAbsInfo,
        )
    };
    if rc < 0 {
        None
    } else {
        Some(info)
    }
}

fn to_axis(info: Option<InputAbsInfo>) -> Option<AxisInfo> {
    info.map(|a| AxisInfo {
        min: a.minimum,
        max: a.maximum,
        resolution: a.resolution,
    })
}

fn ioctl_get_mt_slots(fd: RawFd, code: u16, slot_count: usize) -> Option<Vec<i32>> {
    let mut buf = vec![0i32; 1 + slot_count];
    buf[0] = code as i32;
    let byte_len = buf.len() * mem::size_of::<i32>();
    let rc = unsafe { libc::ioctl(fd, ioc_read(0x0a, byte_len), buf.as_mut_ptr()) };
    if rc < 0 {
        None
    } else {
        Some(buf[1..].to_vec())
    }
}

fn open_evdev_readonly(path: &Path) -> io::Result<RawFd> {
    let cpath = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid device path"))?;
    let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(fd)
    }
}

fn probe_device(path: &Path) -> io::Result<(RawFd, TrackpadInfo, DeviceCandidate)> {
    let fd = open_evdev_readonly(path)?;
    let result = (|| -> io::Result<(TrackpadInfo, DeviceCandidate)> {
        let name = ioctl_get_name(fd).unwrap_or_else(|_| "Unknown Input".to_string());
        let prop_bits = ioctl_get_prop(fd);
        let mut abs_bits = [0u8; 8];
        let mut key_bits = [0u8; 96];
        let has_abs = ioctl_get_bits(fd, EV_ABS, &mut abs_bits);
        let _ = ioctl_get_bits(fd, EV_KEY, &mut key_bits);

        let has_mt_x = has_abs && bit_is_set(&abs_bits, ABS_MT_POSITION_X as usize);
        let has_mt_y = has_abs && bit_is_set(&abs_bits, ABS_MT_POSITION_Y as usize);
        let has_mt_slot = has_abs && bit_is_set(&abs_bits, ABS_MT_SLOT as usize);
        let has_mt_tracking = has_abs && bit_is_set(&abs_bits, ABS_MT_TRACKING_ID as usize);
        let has_mt = has_mt_x && has_mt_y && has_mt_tracking;

        let x_raw = if has_mt_x {
            ioctl_get_abs(fd, ABS_MT_POSITION_X)
        } else {
            ioctl_get_abs(fd, ABS_X)
        };
        let y_raw = if has_mt_y {
            ioctl_get_abs(fd, ABS_MT_POSITION_Y)
        } else {
            ioctl_get_abs(fd, ABS_Y)
        };

        let x = to_axis(x_raw).unwrap_or(AxisInfo {
            min: 0,
            max: 1000,
            resolution: 0,
        });
        let y = to_axis(y_raw).unwrap_or(AxisInfo {
            min: 0,
            max: 700,
            resolution: 0,
        });

        let slot_count = if has_mt_slot {
            ioctl_get_abs(fd, ABS_MT_SLOT)
                .map(|a| (a.maximum - a.minimum + 1).clamp(1, 32) as usize)
                .unwrap_or(10)
        } else {
            1
        };

        let is_pointer = bit_is_set(&prop_bits, INPUT_PROP_POINTER);
        let is_buttonpad = bit_is_set(&prop_bits, INPUT_PROP_BUTTONPAD);
        let is_direct = bit_is_set(&prop_bits, INPUT_PROP_DIRECT);
        let has_btn_tool_finger = bit_is_set(&key_bits, BTN_TOOL_FINGER);

        let info = TrackpadInfo {
            name: name.clone(),
            path: path.display().to_string(),
            x,
            y,
            slot_count,
            touch_major: has_abs
                .then(|| bit_is_set(&abs_bits, ABS_MT_TOUCH_MAJOR as usize))
                .and_then(|ok| ok.then(|| to_axis(ioctl_get_abs(fd, ABS_MT_TOUCH_MAJOR))).flatten()),
            touch_minor: has_abs
                .then(|| bit_is_set(&abs_bits, ABS_MT_TOUCH_MINOR as usize))
                .and_then(|ok| ok.then(|| to_axis(ioctl_get_abs(fd, ABS_MT_TOUCH_MINOR))).flatten()),
            width_major: has_abs
                .then(|| bit_is_set(&abs_bits, ABS_MT_WIDTH_MAJOR as usize))
                .and_then(|ok| ok.then(|| to_axis(ioctl_get_abs(fd, ABS_MT_WIDTH_MAJOR))).flatten()),
            width_minor: has_abs
                .then(|| bit_is_set(&abs_bits, ABS_MT_WIDTH_MINOR as usize))
                .and_then(|ok| ok.then(|| to_axis(ioctl_get_abs(fd, ABS_MT_WIDTH_MINOR))).flatten()),
            orientation: has_abs
                .then(|| bit_is_set(&abs_bits, ABS_MT_ORIENTATION as usize))
                .and_then(|ok| ok.then(|| to_axis(ioctl_get_abs(fd, ABS_MT_ORIENTATION))).flatten()),
            pressure: has_abs
                .then(|| bit_is_set(&abs_bits, ABS_MT_PRESSURE as usize))
                .and_then(|ok| ok.then(|| to_axis(ioctl_get_abs(fd, ABS_MT_PRESSURE))).flatten()),
            has_mt,
            is_buttonpad,
        };

        let cand = DeviceCandidate {
            name,
            has_mt_position: has_mt_x && has_mt_y,
            has_mt_slot,
            has_mt_tracking,
            is_pointer,
            is_buttonpad,
            is_direct,
            has_btn_tool_finger,
        };

        Ok((info, cand))
    })();

    match result {
        Ok((info, cand)) => Ok((fd, info, cand)),
        Err(err) => {
            unsafe { libc::close(fd) };
            Err(err)
        }
    }
}

pub struct EvdevReader {
    fd: RawFd,
    pub info: TrackpadInfo,
}

impl EvdevReader {
    pub fn open(explicit_path: Option<&Path>) -> Result<Self, String> {
        if let Some(path) = explicit_path {
            let (fd, info, _cand) = probe_device(path).map_err(|e| {
                format!(
                    "failed to open {}: {e} (check read access or `input` group membership)",
                    path.display()
                )
            })?;
            return Ok(Self { fd, info });
        }

        let entries = fs::read_dir("/dev/input")
            .map_err(|e| format!("failed to scan /dev/input: {e}"))?;
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|ent| ent.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("event"))
            })
            .collect();
        paths.sort();

        let mut best: Option<(i32, RawFd, TrackpadInfo)> = None;
        let mut permission_denied = 0usize;

        for path in paths {
            match probe_device(&path) {
                Ok((fd, info, cand)) => {
                    if let Some(score) = score_touchpad_candidate(&cand) {
                        let replace = best.as_ref().is_none_or(|(best_score, _, _)| score > *best_score);
                        if replace {
                            if let Some((_, old_fd, _)) = best.replace((score, fd, info)) {
                                unsafe { libc::close(old_fd) };
                            }
                        } else {
                            unsafe { libc::close(fd) };
                        }
                    } else {
                        unsafe { libc::close(fd) };
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                    permission_denied += 1;
                }
                Err(_) => {}
            }
        }

        if let Some((_, fd, info)) = best {
            Ok(Self { fd, info })
        } else if permission_denied > 0 {
            Err(format!(
                "no readable multi-touch trackpad found ({permission_denied} /dev/input/event* devices denied permission — add your user to the `input` group or pass --demo)"
            ))
        } else {
            Err("no multi-touch trackpad found under /dev/input/event* (use --device <path> or --demo)".to_string())
        }
    }

    pub fn fd(&self) -> RawFd {
        self.fd
    }

    /// Reads the kernel's current multi-touch slot table via `EVIOCGMTSLOTS`.
    pub fn sync_slots(&self, state: &mut TouchpadState, now_secs: f64) {
        if !self.info.has_mt {
            return;
        }
        let n = self.info.slot_count;
        let current_slot = ioctl_get_abs(self.fd, ABS_MT_SLOT)
            .map(|a| a.value.max(0) as usize)
            .unwrap_or(0);

        let mut slots = vec![RawSlot::inactive(); n];
        if let Some(ids) = ioctl_get_mt_slots(self.fd, ABS_MT_TRACKING_ID, n) {
            for (slot, id) in slots.iter_mut().zip(ids) {
                slot.tracking_id = id;
            }
        }
        if let Some(xs) = ioctl_get_mt_slots(self.fd, ABS_MT_POSITION_X, n) {
            for (slot, x) in slots.iter_mut().zip(xs) {
                slot.x = x;
            }
        }
        if let Some(ys) = ioctl_get_mt_slots(self.fd, ABS_MT_POSITION_Y, n) {
            for (slot, y) in slots.iter_mut().zip(ys) {
                slot.y = y;
            }
        }
        if self.info.touch_major.is_some() {
            if let Some(vals) = ioctl_get_mt_slots(self.fd, ABS_MT_TOUCH_MAJOR, n) {
                for (slot, v) in slots.iter_mut().zip(vals) {
                    slot.touch_major = v;
                }
            }
        }
        if self.info.touch_minor.is_some() {
            if let Some(vals) = ioctl_get_mt_slots(self.fd, ABS_MT_TOUCH_MINOR, n) {
                for (slot, v) in slots.iter_mut().zip(vals) {
                    slot.touch_minor = v;
                }
            }
        }
        if self.info.width_major.is_some() {
            if let Some(vals) = ioctl_get_mt_slots(self.fd, ABS_MT_WIDTH_MAJOR, n) {
                for (slot, v) in slots.iter_mut().zip(vals) {
                    slot.width_major = v;
                }
            }
        }
        if self.info.width_minor.is_some() {
            if let Some(vals) = ioctl_get_mt_slots(self.fd, ABS_MT_WIDTH_MINOR, n) {
                for (slot, v) in slots.iter_mut().zip(vals) {
                    slot.width_minor = v;
                }
            }
        }
        if self.info.orientation.is_some() {
            if let Some(vals) = ioctl_get_mt_slots(self.fd, ABS_MT_ORIENTATION, n) {
                for (slot, v) in slots.iter_mut().zip(vals) {
                    slot.orientation = v;
                }
            }
        }
        if self.info.pressure.is_some() {
            if let Some(vals) = ioctl_get_mt_slots(self.fd, ABS_MT_PRESSURE, n) {
                for (slot, v) in slots.iter_mut().zip(vals) {
                    slot.pressure = v;
                }
            }
        }

        state.resync_slots(current_slot, &slots, now_secs);
    }

    /// Drains all currently queued kernel events. Returns `Ok(true)` if state changed.
    pub fn drain_events(&self, state: &mut TouchpadState, now_secs: f64) -> io::Result<bool> {
        let mut buf: [libc::input_event; 64] = unsafe { mem::zeroed() };
        let event_size = mem::size_of::<libc::input_event>();
        let mut dirty = false;

        loop {
            let bytes = unsafe {
                libc::read(
                    self.fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len() * event_size,
                )
            };
            if bytes < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    break;
                }
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if bytes == 0 {
                break;
            }
            let count = (bytes as usize) / event_size;
            for ev in &buf[..count] {
                if state.apply_event(
                    RawEvent {
                        ev_type: ev.type_,
                        code: ev.code,
                        value: ev.value,
                    },
                    now_secs,
                ) {
                    dirty = true;
                }
            }
        }

        if state.needs_resync {
            self.sync_slots(state, now_secs);
            dirty = true;
        }
        Ok(dirty)
    }
}

impl Drop for EvdevReader {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}
