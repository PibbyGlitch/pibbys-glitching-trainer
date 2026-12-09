//! Trainer addons: extras for the F4 menu kept apart from `trainer_actions`, which only calls in here.
//!
//! Driving boost (found 2026-12-08 on 1.0.2.1, by watching the player's car in memory while driving):
//! the vehicle's physics object is at `vehicle + 0x38` (it points back to the vehicle at +0x48), and its
//! `+0x20` points at the body the physics works on this frame, a different one most frames. The body's
//! velocity is three floats at +0xd0, with a copy at +0x150. Raising both every frame while the car moves
//! made it go faster; raising them once did nothing. The gas is the W key (larp's keyboard driving) or a
//! pad's right trigger.

#[cfg(windows)]
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// Where a vehicle keeps its physics object, and where that keeps its vehicle and this frame's body.
const PHYSICS_AT: usize = 0x38;
const PHYSICS_VEHICLE_AT: usize = 0x48;
const PHYSICS_BODY_AT: usize = 0x20;
/// A body's velocity, and the copy beside it.
const BODY_VELOCITY_AT: [usize; 2] = [0xd0, 0x150];
/// A vehicle's forward axis, the second row of its matrix.
const FORWARD_AT: usize = 0x50;

/// For each level: the push added while the gas is held (m/s2), and the speed it stops at (m/s).
pub const DRIVE_BOOST_LEVELS: [(f32, f32); 5] = [(8.0, 60.0), (15.0, 85.0), (25.0, 110.0), (40.0, 150.0), (60.0, 200.0)];
/// Below this forward speed (m/s) nothing is added, so the boost never starts a car or pushes it in reverse.
const LEAST_SPEED: f32 = 1.0;
/// The longest frame the push is worked out for (s).
const LONGEST_FRAME: f32 = 0.05;
/// How far the right trigger is pressed to count as gas.
const TRIGGER_GAS: u8 = 40;

/// The driving boost's level, 0 for off.
#[cfg(windows)]
static DRIVE_BOOST: AtomicI32 = AtomicI32::new(0);
/// When the boost last ran.
#[cfg(windows)]
static LAST_FRAME: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// The driving boost set to `level` (0 off, up to [`DRIVE_BOOST_LEVELS`]); what the menu says.
#[cfg(windows)]
pub fn set_drive_boost(level: i32) -> String {
    let level = level.clamp(0, DRIVE_BOOST_LEVELS.len() as i32);
    DRIVE_BOOST.store(level, Relaxed);
    match level {
        0 => "driving boost off".into(),
        n => {
            let (_, top) = DRIVE_BOOST_LEVELS[n as usize - 1];
            format!("driving boost {n} (work in progress, may not work): up to {:.0} km/h while the gas is held", top * 3.6)
        }
    }
}

/// Everything the addons keep up turned off.
#[cfg(windows)]
pub fn stop() {
    DRIVE_BOOST.store(0, Relaxed);
}

/// Whether the addons have work on the game's thread every frame.
#[cfg(windows)]
pub fn busy() -> bool {
    DRIVE_BOOST.load(Relaxed) > 0
}

/// Each frame, on the game's thread: the player's car pushed forward while the gas is held.
/// `player_vehicle` is the global that holds the vehicle the player is in.
#[cfg(windows)]
pub fn drive(player_vehicle: Option<usize>) {
    let level = DRIVE_BOOST.load(Relaxed);
    let now = std::time::Instant::now();
    let dt = {
        let mut last = LAST_FRAME.lock().unwrap_or_else(|e| e.into_inner());
        let dt = last.map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(LONGEST_FRAME));
        *last = (level > 0).then_some(now);
        dt
    };
    if level <= 0 || dt <= 0.0 || !gas() {
        return;
    }
    let (push, top) = DRIVE_BOOST_LEVELS[level as usize - 1];
    let Some(vehicle) = player_vehicle.and_then(read_u64).filter(|v| *v > 0x10000) else { return };
    let Some(physics) = read_u64(vehicle + PHYSICS_AT).filter(|p| *p > 0x10000) else { return };
    if read_u64(physics + PHYSICS_VEHICLE_AT) != Some(vehicle) {
        return;
    }
    let Some(body) = read_u64(physics + PHYSICS_BODY_AT).filter(|b| *b > 0x10000) else { return };
    let (Some(forward), Some(velocity)) = (read_vec(vehicle + FORWARD_AT), read_vec(body + BODY_VELOCITY_AT[0])) else { return };
    let length = dot(forward, forward).sqrt();
    if !(0.9..1.1).contains(&length) {
        return;
    }
    let speed = dot(velocity, forward);
    if !(LEAST_SPEED..top).contains(&speed) {
        return;
    }
    let add = (push * dt).min(top - speed);
    let faster = [0, 1, 2].map(|i| velocity[i] + forward[i] * add);
    for at in BODY_VELOCITY_AT {
        write_vec(body + at, faster);
    }
}

/// Whether the gas is held: W while the game's window is in front, or a pad's right trigger.
#[cfg(windows)]
fn gas() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries of the system; the state is a local of the right size.
    unsafe {
        let mut owner = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut owner);
        if owner != std::process::id() {
            return false;
        }
        if GetAsyncKeyState(i32::from(b'W')) < 0 {
            return true;
        }
        (0..4).any(|pad| {
            let mut state: XINPUT_STATE = std::mem::zeroed();
            XInputGetState(pad, &mut state) == 0 && state.Gamepad.bRightTrigger >= TRIGGER_GAS
        })
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Bytes of our own process read through the system, which fails instead of faulting.
#[cfg(windows)]
fn read(address: usize, out: &mut [u8]) -> bool {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    let mut got = 0usize;
    // SAFETY: a read of our own process into a buffer of that size.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), address as *const _, out.as_mut_ptr().cast(), out.len(), &mut got) };
    ok != 0 && got == out.len()
}

#[cfg(windows)]
fn read_u64(address: usize) -> Option<usize> {
    let mut b = [0u8; 8];
    read(address, &mut b).then(|| u64::from_le_bytes(b) as usize)
}

#[cfg(windows)]
fn read_vec(address: usize) -> Option<[f32; 3]> {
    let mut b = [0u8; 12];
    if !read(address, &mut b) {
        return None;
    }
    let v = [0, 1, 2].map(|i| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]));
    v.iter().all(|c| c.is_finite()).then_some(v)
}

/// Three floats written into our own process through the system, which fails instead of faulting.
#[cfg(windows)]
fn write_vec(address: usize, v: [f32; 3]) {
    use windows_sys::Win32::System::{Diagnostics::Debug::WriteProcessMemory, Threading::GetCurrentProcess};
    let mut b = [0u8; 12];
    for (i, c) in v.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
    }
    let mut put = 0usize;
    // SAFETY: a write of our own process from a buffer of that size; a body is plain floats the physics owns.
    unsafe { WriteProcessMemory(GetCurrentProcess(), address as *const _, b.as_ptr().cast(), b.len(), &mut put) };
}
