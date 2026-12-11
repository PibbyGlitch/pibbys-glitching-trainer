//! Trainer addons: extras for the F4 menu kept apart from `trainer_actions`, which only calls in here.
//!
//! Driving boost (found 2026-12-08 on 1.0.2.1, by watching the player's car in memory while driving):
//! the vehicle's physics object is at `vehicle + 0x38` (it points back to the vehicle at +0x48), and its
//! `+0x20` points at the body the physics works on this frame, a different one most frames. The body's
//! velocity is three floats at +0xd0, with a copy at +0x150. Raising both every frame while the car moves
//! made it go faster; raising them once did nothing. The gas is the W key (larp's keyboard driving) or a
//! pad's right trigger.
//!
//! Gravity kept off the player (found 2026-12-09 on 1.0.2.1, by matching the player's data against how fast
//! it moved): a ped has the physics object a vehicle has, at `+0x38` (pointing back to the ped at +0x48), with
//! this frame's body at its `+0x20` (none while the ped is at rest) and the body's velocity at +0xd0 and
//! +0x150. The game's gravity is one strength for the whole world, with no switch for one ped that was found,
//! so the player is given back the difference each frame: its body's upward speed raised by (strength - 9.8)
//! times the frame's length.
//!
//! Teleport to the map (found 2026-12-09 on 1.0.2.1, by watching the map's manager while the map's cursor
//! moved): the manager (the pointer at image + 0x74fc260, which larp's own map mouse uses) keeps the place in
//! the world the map's cursor is over at +0x430, three floats. It follows the cursor while the map is open and
//! keeps the last place once it is closed; placing a marker puts the cursor on it. Where the marker itself is
//! kept was not found. The height there is the map's own model's, where the cursor's ray meets it (0x2a7d690):
//! near the ground's (1.76 by the sea, 25.5 inland) but not it, and a ped's place is its middle (a teleport
//! to it put the player under the ground, 2026-12-09; 10 m above it did so twice more). So the player is put
//! on the ground the game's own probe finds there (`trainer_actions`); where the place is not loaded yet the
//! probe finds none, and the player is held well above the place until it does, kept from harm meanwhile
//! ([`TRAVEL_GUARD`]).
//! The player is moved by the game's own teleport of a ped (`trainer_actions`). Floats written into the ped's position did not do: they are metres
//! from the corner of a 32 m cell the ped names beside them, and what else keeps the ped's place put the
//! player back where it had stood once the writing stopped (the user, 2026-12-09: slung back each time).
//!
//! Key cloner (found 2026-12-09 on 1.0.2.1, from the routine the game runs when its own key cloner has
//! opened a car, at image + 0x36f60c0, the one place the hash of `keycloner` is in its code): it sets the
//! car's lock to 1 with `(lock component, 1, 0, 0)` at image + 0xfc5030. The lock is at 0xf4c of a
//! component of the vehicle; read live, traffic had 1 there and the parked cars beside the player 7, one 20.
//! Entities are kept by type (a vehicle is type 2) in pools at image + 0xabbe7c0, a pointer each: storage,
//! record size at 8, slots at 0xc, and at 0x28 a `u32` a slot whose low 17 bits are all set while it is in
//! use. A type's components are described 0x238 bytes a type at image + 0xabbf3b0: how many kinds a record
//! has at 0x14, the lock's kind at 0x77, each record's places (`u16`, 0xffff for none) at 0x20, and the
//! kinds' stores (first, size) at 0x30. A component points back at its entity at 8 (low four bits are flags).
//! A car unlocked so would not start (the user, 2026-12-09), for the game's cloner goes on to the car's engine,
//! component 0x12 of a second description of a vehicle's components at image + 0xabbdfd0 (laid out as the
//! first): it sets byte 0x7d where bit 19 of the flags at 0x10 is set, byte 0x80 and the eight at 0x84 to 1,
//! and clears bits 12 and 13 of the flags, telling who listens (`(engine + 0x18, bit)` at 0x30, when 0x18 or
//! 0x28 is not null). Read live, every parked car had bit 13 set and no car with its engine on had.
//! What unlocks the game's own cloner (a mission gives it as an app of the phone) was not found, so the
//! trainer does its work instead: the cars near the player are unlocked as a clone that went well does.
//!
//! Carmageddon (found 2026-12-09 on 1.0.2.1, from the data file the game names
//! `common:/data/ai/VehicleDrivingStyles`): the game keeps 32 driving styles, numbered 0 to 30 and 32, in a
//! table at image + 0x7c363b8, each 0x1a8 bytes of speeds, gaps and switches. A vehicle the game drives has
//! component 0x11 of the description at image + 0xabbdfd0 (0x30e0 bytes), and at 0xcc8 of it the vehicle, a
//! copy of its style, and the style's number (at 0x1b0 from there). Read live, traffic had style 0 (half
//! speed, 5 m gaps, two switches no faster style has set), trains 21 and 22, and styles 1 to 9 are the fast
//! ones: 7 is the fastest (full speed, 2 m gaps). The game's own setter (`(that part, number, force)`, at
//! image + 0x8a3bd0, called with a number from 24 places) copies a style over a driver's, so the mad drivers
//! are traffic given style 7 by it, and given style 0 back when turned off. What each number of a style
//! means was not found (its fields are named by hashes only).
//! Slippery cars: no grip or friction number was found (the names GTA V has for them are not in this game),
//! so a car slides by its speed: each frame a car whose physics has a body is given back most of the
//! sideways speed its tyres took from it since the frame before. Traffic far from the player has no body
//! (2 of 123 vehicles had one, read live), so this reaches the player's car and the cars near it.
//!
//! Clothing (found 2026-12-08 on 1.0.2.1, from the game's own routine that changes a ped's clothes, at
//! image + 0x1ad8510): see [`clothes`].

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// Where a vehicle keeps its physics object, and where that keeps its vehicle and this frame's body.
const PHYSICS_AT: usize = 0x38;
const PHYSICS_VEHICLE_AT: usize = 0x48;
const PHYSICS_BODY_AT: usize = 0x20;
/// A body's velocity, and the copy beside it.
const BODY_VELOCITY_AT: [usize; 2] = [0xd0, 0x150];
/// A vehicle's forward axis, the second row of its matrix, and its right axis, the first.
const FORWARD_AT: usize = 0x50;
const RIGHT_AT: usize = 0x40;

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

/// The game's own gravity (m/s2).
const GRAVITY_NORMAL: f32 = 9.8;
/// Whether a changed gravity pulls on the player too.
#[cfg(windows)]
static GRAVITY_ON_PLAYER: AtomicBool = AtomicBool::new(true);
/// When the player's gravity was last put right.
#[cfg(windows)]
static LAST_PLAYER_FRAME: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Whether a changed gravity pulls on the player too; what the menu says.
#[cfg(windows)]
pub fn set_gravity_on_player(on: bool) -> String {
    GRAVITY_ON_PLAYER.store(on, Relaxed);
    if on { "gravity changes pull on the player too" } else { "gravity changes leave the player alone (work in progress)" }.into()
}

/// Each frame, on the game's thread: while a changed gravity is to leave the player alone, the player's body
/// given back the difference. `gravity` is the world's strength now, positive pulling down.
#[cfg(windows)]
pub fn player_gravity(ped: Option<usize>, gravity: Option<f32>) {
    let extra = gravity.map_or(0.0, |g| g - GRAVITY_NORMAL);
    let wanted = !GRAVITY_ON_PLAYER.load(Relaxed) && extra.abs() > 0.01;
    let now = std::time::Instant::now();
    let dt = {
        let mut last = LAST_PLAYER_FRAME.lock().unwrap_or_else(|e| e.into_inner());
        let dt = last.map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(LONGEST_FRAME));
        *last = wanted.then_some(now);
        dt
    };
    if !wanted || dt <= 0.0 {
        return;
    }
    let Some(ped) = ped else { return };
    let Some(physics) = read_u64(ped + PHYSICS_AT).filter(|p| *p > 0x10000) else { return };
    if read_u64(physics + PHYSICS_VEHICLE_AT) != Some(ped) {
        return;
    }
    let Some(body) = read_u64(physics + PHYSICS_BODY_AT).filter(|b| *b > 0x10000) else { return };
    for at in BODY_VELOCITY_AT {
        if let Some(v) = read_vec(body + at).filter(|v| v.iter().all(|c| c.is_finite())) {
            write_vec(body + at, [v[0], v[1], v[2] + extra * dt]);
        }
    }
}

/// The map's manager, and where it keeps the place in the world its cursor was last over.
const MAP_MANAGER: usize = 0x74f_c260;
const MAP_POINTED_AT: usize = 0x430;
/// How far above the map's height (m) the player is held while a place loads, how many times at most the
/// ground is looked for there, and the frames between.
pub const TRAVEL_ABOVE: f32 = 80.0;
/// The six places the game keeps for its No Paws Clause event (read from the running game 2026-12-10).
pub const CHASE_SPOTS: [[f32; 3]; 6] = [
    [-1405.7, 770.1, 4.1],
    [-1950.8, -1976.2, 4.5],
    [1841.9, -13.2, 2.6],
    [-329.0, 1745.0, 3.1],
    [-571.5, 1153.5, 1.9],
    [-2269.5, 417.8, 3.3],
];
const TRAVEL_TIMES: u32 = 20;
const TRAVEL_EVERY: u32 = 30;
/// How long after it is let go the player is kept from harm: the fall.
pub const TRAVEL_GUARD: std::time::Duration = std::time::Duration::from_secs(15);

/// A place the player is held at while it loads: the place, the frames left.
#[cfg(windows)]
static TRAVEL: std::sync::Mutex<Option<([f32; 3], u32)>> = std::sync::Mutex::new(None);

/// Where the map's cursor was last, with the map's height.
#[cfg(windows)]
pub fn map_place(base: usize) -> Result<[f32; 3], String> {
    let manager = read_u64(base + MAP_MANAGER).filter(|m| *m > 0x10000).ok_or("the map is not there yet")?;
    let at = read_vec(manager + MAP_POINTED_AT).ok_or("the map is not there yet")?;
    if !at.iter().all(|v| v.is_finite() && v.abs() < 20_000.0) || (at[0] == 0.0 && at[1] == 0.0) {
        return Err("open the map and point at a place first".into());
    }
    Ok(at)
}

/// The player, just sent to `to`, is held there while the ground under it is looked for; `None` ends it.
#[cfg(windows)]
pub fn travel_on(to: Option<[f32; 3]>) {
    *TRAVEL.lock().unwrap_or_else(|e| e.into_inner()) = to.map(|to| (to, TRAVEL_TIMES * TRAVEL_EVERY));
}

/// Whether the player is being held over a place travelled to.
#[cfg(windows)]
pub fn travelling() -> bool {
    TRAVEL.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// Each frame, on the game's thread: the place the player is held at, when it is time to look for its ground.
#[cfg(windows)]
pub fn travel() -> Option<[f32; 3]> {
    let mut travel = TRAVEL.lock().unwrap_or_else(|e| e.into_inner());
    let (to, left) = (*travel)?;
    *travel = (left > 1).then_some((to, left - 1));
    (left - 1).is_multiple_of(TRAVEL_EVERY).then_some(to)
}

/// The entity pools by type, a type's components, and where a vehicle's lock is among them.
const ENTITY_POOLS: usize = 0xabb_e7c0;
const ENTITY_KINDS: usize = 0xabb_f3b0;
const ENTITY_KINDS_SIZE: usize = 0x238;
const VEHICLE_TYPE: usize = 2;
const LOCK_KIND_AT: usize = 0x77;
const LOCK_AT: usize = 0xf4c;
const UNLOCKED: u32 = 1;
/// The description of a vehicle's components the engine is in, and the engine among them.
const VEHICLE_KINDS: usize = 0xabb_dfd0;
const ENGINE_KIND: usize = 0x12;
const ENGINE_FLAGS_AT: usize = 0x10;
/// The engine's flags a cloned car loses, and the one that says it has what byte 0x7d bypasses.
const ENGINE_HELD: [u32; 2] = [12, 13];
const ENGINE_GUARDED: u32 = 1 << 19;
/// How far past its base the game's image is looked for a function in.
const IMAGE_MOST: usize = 0xc00_0000;
/// The most lock states the game's own setter takes.
const LOCK_STATES: u32 = 0x14;
/// How near the player a car is unlocked (m), and how many frames between looks.
const CLONER_REACH: f32 = 20.0;
const CLONER_EVERY: u32 = 30;

#[cfg(windows)]
static KEY_CLONER: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static CLONER_FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(windows)]
static CLONER_SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The key cloner turned on or off; what the menu says.
#[cfg(windows)]
pub fn set_key_cloner(on: bool) -> String {
    KEY_CLONER.store(on, Relaxed);
    CLONER_SAID.store(0, Relaxed);
    if on { "key cloner on: locked cars near you are unlocked" } else { "key cloner off" }.into()
}

/// Each frame, on the game's thread: while the key cloner is on, the locked cars near the player unlocked by
/// the game's own setter (`set`), as its key cloner does. `me` is where the player is in the world.
///
/// # Safety
/// On the title's thread; `set` is the game's setter of a lock, checked by its first bytes.
#[cfg(windows)]
pub unsafe fn key_cloner(base: usize, me: Option<[f32; 3]>, set: Option<usize>) {
    if !KEY_CLONER.load(Relaxed) || !CLONER_FRAME.fetch_add(1, Relaxed).is_multiple_of(CLONER_EVERY) {
        return;
    }
    let (Some(me), Some(set)) = (me, set) else { return };
    // SAFETY: the game's own function, checked by its first bytes.
    let set: unsafe extern "win64" fn(usize, u32, u32, u32) = unsafe { std::mem::transmute(set) };
    let Some(pool) = read_u64(base + ENTITY_POOLS + VEHICLE_TYPE * 8).filter(|p| *p > 0x10000) else { return };
    let kinds = base + ENTITY_KINDS + VEHICLE_TYPE * ENTITY_KINDS_SIZE;
    let mut kind = [0u8; 1];
    let (Some(storage), Some(size), Some(count), Some(used)) = (read_u64(pool), read_u32(pool + 8), read_u32(pool + 0xc), read_u64(pool + 0x28)) else {
        return;
    };
    if !read(kinds + LOCK_KIND_AT, &mut kind) || kind[0] == 0xff || count > 4096 {
        return;
    }
    let (size, count, kind) = (size as usize, count as usize, kind[0] as usize);
    let mut slots = vec![0u8; count * 4];
    if !read(used, &mut slots) {
        return;
    }
    for i in 0..count {
        let slot = u32::from_le_bytes([slots[i * 4], slots[i * 4 + 1], slots[i * 4 + 2], slots[i * 4 + 3]]);
        if slot & 0x1_ffff != 0x1_ffff {
            continue;
        }
        let entity = storage + i * size;
        let near = crate::trainer_actions::place(entity).is_some_and(|at| (0..3).map(|c| (at[c] - me[c]).powi(2)).sum::<f32>() <= CLONER_REACH * CLONER_REACH);
        if !near {
            continue;
        }
        let Some(lock) = component(kinds, kind, i, entity) else { continue };
        if let Some(state) = read_u32(lock + LOCK_AT).filter(|s| *s != UNLOCKED && *s <= LOCK_STATES) {
            // SAFETY: as the game's key cloner calls it on a car it opened.
            unsafe { set(lock, UNLOCKED, 0, 0) };
            if CLONER_SAID.fetch_add(1, Relaxed) < 40 {
                crate::trainer_actions::jot(format_args!("key cloner: vehicle {i} unlocked, its lock was {state}"));
            }
        }
        let Some(engine) = component(base + VEHICLE_KINDS, ENGINE_KIND, i, entity) else { continue };
        let Some(flags) = read_u32(engine + ENGINE_FLAGS_AT).filter(|f| ENGINE_HELD.iter().any(|bit| f & (1 << bit) != 0)) else { continue };
        if flags & ENGINE_GUARDED != 0 {
            write(engine + 0x7d, &[1]);
        }
        write(engine + 0x80, &[1]);
        write(engine + 0x84, &1u64.to_le_bytes());
        for bit in ENGINE_HELD {
            let Some(now) = read_u32(engine + ENGINE_FLAGS_AT).filter(|f| f & (1 << bit) != 0) else { continue };
            write(engine + ENGINE_FLAGS_AT, &(now & !(1 << bit)).to_le_bytes());
            let heard = read_u64(engine + 0x18).unwrap_or(0) | read_u64(engine + 0x28).unwrap_or(0);
            if heard != 0
                && let Some(tell) = read_u64(engine + 0x30).filter(|f| (base..base + IMAGE_MOST).contains(f))
            {
                // SAFETY: the engine's own listener, in the game's image, called as the game's cloner calls it.
                let tell: unsafe extern "win64" fn(usize, u32) = unsafe { std::mem::transmute(tell) };
                // SAFETY: as above.
                unsafe { tell(engine + 0x18, bit) };
            }
        }
        if CLONER_SAID.fetch_add(1, Relaxed) < 40 {
            crate::trainer_actions::jot(format_args!("key cloner: vehicle {i} given its keys, its engine's flags were {flags:#x}"));
        }
    }
}

/// The component of `kind` of the record at `index`, by a type's description of its components (`kinds`),
/// when it points back at `entity`.
#[cfg(windows)]
fn component(kinds: usize, kind: usize, index: usize, entity: usize) -> Option<usize> {
    let each = read_u32(kinds + 0x14).filter(|n| *n <= 256)? as usize;
    let (places, stores) = (read_u64(kinds + 0x20)?, read_u64(kinds + 0x30)?);
    let mut place = [0u8; 2];
    if !read(places + 2 * (index * each + kind), &mut place) || place == [0xff, 0xff] {
        return None;
    }
    let at = read_u64(stores + kind * 16)? + u16::from_le_bytes(place) as usize * read_u64(stores + kind * 16 + 8)?;
    (read_u64(at + 8)? & !0xf == entity).then_some(at)
}

/// A driver among a vehicle's components, and in it the part the game's setter of a style takes: the
/// vehicle, its style, and that style's number.
const DRIVER_KIND: usize = 0x11;
const DRIVER_STYLE_AT: usize = 0xcc8;
const STYLE_NUMBER_AT: usize = 0x1b0;
/// The style traffic has, the fastest one, and the first of the styles of trains, boats and aircraft.
const CALM_STYLE: u32 = 0;
const MAD_STYLE: u32 = 7;
const OTHER_STYLES: u32 = 19;
/// A vehicle's model info, the type in it, and the types that drive on roads (wheels, quad, motorbike).
const MODEL_INFO_AT: usize = 0x20;
const MODEL_TYPE_AT: usize = 0x1dc;
const ROAD_TYPES: [u32; 3] = [0, 2, 7];
/// How many frames between looks for drivers to madden.
const MAD_EVERY: u32 = 30;
/// How much of the sideways speed its tyres took a slippery car is given back, and the most taken in a frame
/// (m/s) that counts as tyres: more is a wall or another car.
const SLIDE_KEPT: f32 = 0.9;
const SLIDE_MOST: f32 = 1.5;

#[cfg(windows)]
static MAD_DRIVERS: AtomicBool = AtomicBool::new(false);
/// Set when the mad drivers are turned off, until they are calmed.
#[cfg(windows)]
static MAD_CALMING: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static MAD_FRAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(windows)]
static MAD_SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(windows)]
static SLIPPERY: AtomicBool = AtomicBool::new(false);
/// Each car with a body and its velocity the frame before.
#[cfg(windows)]
static SLIDES: std::sync::Mutex<Vec<(usize, [f32; 3])>> = std::sync::Mutex::new(Vec::new());

/// The mad drivers turned on or off; what the menu says.
#[cfg(windows)]
pub fn set_mad_drivers(on: bool) -> String {
    MAD_DRIVERS.store(on, Relaxed);
    MAD_CALMING.store(!on, Relaxed);
    MAD_SAID.store(0, Relaxed);
    if on { "mad drivers on (untested): traffic drives its fastest" } else { "mad drivers off" }.into()
}

/// The slippery cars turned on or off; what the menu says.
#[cfg(windows)]
pub fn set_slippery(on: bool) -> String {
    SLIPPERY.store(on, Relaxed);
    SLIDES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    if on { "slippery cars on (untested)" } else { "slippery cars off" }.into()
}

/// The vehicles in use: each one's slot and entity.
#[cfg(windows)]
fn vehicles(base: usize) -> Vec<(usize, usize)> {
    let Some(pool) = read_u64(base + ENTITY_POOLS + VEHICLE_TYPE * 8).filter(|p| *p > 0x10000) else { return Vec::new() };
    let (Some(storage), Some(size), Some(count), Some(used)) = (read_u64(pool), read_u32(pool + 8), read_u32(pool + 0xc), read_u64(pool + 0x28)) else {
        return Vec::new();
    };
    let mut slots = vec![0u8; count.min(4096) as usize * 4];
    if !read(used, &mut slots) {
        return Vec::new();
    }
    let live = |slot: &[u8]| u32::from_le_bytes([slot[0], slot[1], slot[2], slot[3]]) & 0x1_ffff == 0x1_ffff;
    slots.chunks_exact(4).enumerate().filter(|(_, slot)| live(slot)).map(|(i, _)| (i, storage + i * size as usize)).collect()
}

/// Every so many frames, on the game's thread: while the mad drivers are on, each road vehicle the game
/// drives given the fastest driving style by the game's own setter (`set`); once after they are turned off,
/// those given the style traffic has.
///
/// # Safety
/// On the title's thread; `set` is the game's setter of a driving style, checked by its first bytes.
#[cfg(windows)]
pub unsafe fn mad_drivers(base: usize, set: Option<usize>) {
    let on = MAD_DRIVERS.load(Relaxed);
    let due = if on { MAD_FRAME.fetch_add(1, Relaxed).is_multiple_of(MAD_EVERY) } else { MAD_CALMING.swap(false, Relaxed) };
    let (true, Some(set)) = (due, set) else { return };
    // SAFETY: the game's own function, checked by its first bytes.
    let set: unsafe extern "win64" fn(usize, u32, u8) = unsafe { std::mem::transmute(set) };
    for (i, vehicle) in vehicles(base) {
        let road = read_u64(vehicle + MODEL_INFO_AT).and_then(|info| read_u32(info + MODEL_TYPE_AT)).is_some_and(|t| ROAD_TYPES.contains(&t));
        if !road {
            continue;
        }
        let Some(style) = component(base + VEHICLE_KINDS, DRIVER_KIND, i, vehicle).map(|d| d + DRIVER_STYLE_AT) else { continue };
        let (Some(of), Some(now)) = (read_u64(style), read_u32(style + STYLE_NUMBER_AT)) else { continue };
        let to = if on { MAD_STYLE } else { CALM_STYLE };
        if of != vehicle || now == to || (on && now >= OTHER_STYLES) || (!on && now != MAD_STYLE) {
            continue;
        }
        // SAFETY: as the game calls it on a driver, with a style of its own table.
        unsafe { set(style, to, 0) };
        if MAD_SAID.fetch_add(1, Relaxed) < 40 {
            crate::trainer_actions::jot(format_args!("carmageddon: vehicle {i} driving style {now} -> {:?}", read_u32(style + STYLE_NUMBER_AT)));
        }
    }
}

/// Each frame, on the game's thread: while the slippery cars are on, each vehicle with a body given back
/// most of the sideways speed it lost since the frame before.
#[cfg(windows)]
pub fn slippery(base: usize) {
    if !SLIPPERY.load(Relaxed) {
        return;
    }
    let mut slides = SLIDES.lock().unwrap_or_else(|e| e.into_inner());
    let before = std::mem::take(&mut *slides);
    for (_, vehicle) in vehicles(base) {
        let Some(physics) = read_u64(vehicle + PHYSICS_AT).filter(|p| *p > 0x10000) else { continue };
        let Some(body) = read_u64(physics + PHYSICS_BODY_AT).filter(|b| *b > 0x10000) else { continue };
        if read_u64(physics + PHYSICS_VEHICLE_AT) != Some(vehicle) {
            continue;
        }
        let (Some(right), Some(mut velocity)) = (read_vec(vehicle + RIGHT_AT), read_vec(body + BODY_VELOCITY_AT[0])) else { continue };
        if !(0.9..1.1).contains(&dot(right, right).sqrt()) {
            continue;
        }
        if let Some((_, last)) = before.iter().find(|(v, _)| *v == vehicle) {
            let (was, now) = (dot(*last, right), dot(velocity, right));
            let lost = was - now;
            if was * now >= 0.0 && now.abs() < was.abs() && lost.abs() <= SLIDE_MOST {
                velocity = [0, 1, 2].map(|i| velocity[i] + right[i] * lost * SLIDE_KEPT);
                for at in BODY_VELOCITY_AT {
                    write_vec(body + at, velocity);
                }
            }
        }
        slides.push((vehicle, velocity));
    }
}

#[cfg(windows)]
fn write(address: usize, bytes: &[u8]) {
    use windows_sys::Win32::System::{Diagnostics::Debug::WriteProcessMemory, Threading::GetCurrentProcess};
    let mut put = 0usize;
    // SAFETY: a write of our own process from a buffer of that size, to a component the caller found.
    unsafe { WriteProcessMemory(GetCurrentProcess(), address as *const _, bytes.as_ptr().cast(), bytes.len(), &mut put) };
}

/// Everything the addons keep up turned off.
#[cfg(windows)]
pub fn stop() {
    KEY_CLONER.store(false, Relaxed);
    DRIVE_BOOST.store(0, Relaxed);
    GRAVITY_ON_PLAYER.store(true, Relaxed);
    *TRAVEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    MAD_DRIVERS.store(false, Relaxed);
    SLIPPERY.store(false, Relaxed);
}

/// Whether the addons have work on the game's thread every frame.
#[cfg(windows)]
pub fn busy() -> bool {
    DRIVE_BOOST.load(Relaxed) > 0
        || KEY_CLONER.load(Relaxed)
        || MAD_DRIVERS.load(Relaxed)
        || MAD_CALMING.load(Relaxed)
        || SLIPPERY.load(Relaxed)
        || !GRAVITY_ON_PLAYER.load(Relaxed)
        || clothes::waiting()
        || TRAVEL.try_lock().is_ok_and(|t| t.is_some())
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
fn read_u32(address: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read(address, &mut b).then(|| u32::from_le_bytes(b))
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

/// A ped's clothes changed the way the game changes them.
///
/// A piece of clothing is a u64: the asset's name hash below, its variant's above (`base` for most). Names
/// are hashed by [`joaat`] in lower case. The game keeps every asset in a list (`CATALOGUE`), each with a
/// category that is a plain word hashed (`shoes`, `pants`, `hats`, `undies`, `costume`), and every outfit
/// (a named list of items) in another (`OUTFITS`).
///
/// To change a ped the game takes a handle (`NEW`), copies the ped's look into it (`COPY`), takes items
/// off by category (`REMOVE`), adds items (`ADD`), asks for the result to be loaded (`BUILD`), and once it
/// is (`READY`) puts it on the ped (`WEAR`) and gives the handle back (`FREE`). This does the same.
#[cfg(windows)]
pub mod clothes {
    use super::{read, read_u32, read_u64};
    use crate::trainer_actions::{ENTITY_ID_AT, joaat, jot};
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// A function of the game's: where it is from the image's start, and its first bytes in this build.
    type Check = (usize, [u8; 16]);
    const NEW: Check = (0x1ad_8d40, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0x48, 0x8d, 0x0d, 0x67, 0xcd, 0xdb]);
    const COPY: Check = (0x1ad_8e10, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x78]);
    const REMOVE: Check = (0x1ad_8ab0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38]);
    const ADD: Check = (0x1d8_e120, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28]);
    const BUILD: Check = (0x279_93d0, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x98, 0x00, 0x00, 0x00, 0x89, 0xce, 0x48, 0x8d]);
    const READY: Check = (0x27a_53e0, [0x56, 0x48, 0x83, 0xec, 0x20, 0x89, 0xce, 0x48, 0x8d, 0x0d, 0xca, 0x06, 0x0f, 0x05, 0xe8, 0x4d]);
    const WEAR: Check = (0x277_82f0, [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00, 0x48, 0x89, 0xcf]);
    const FREE: Check = (0x1ad_8a70, [0x56, 0x48, 0x83, 0xec, 0x20, 0x89, 0xce, 0x48, 0x8d, 0x0d, 0x3a, 0xd0, 0xdb, 0x05, 0xe8, 0xbd]);
    /// A ped's clothing component by entity id, and whether that has finished loading what the ped wears.
    const COMPONENT: Check = (0x50a_16e0, [0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d, 0x00, 0x00, 0x06, 0x00, 0x75, 0x34, 0x81, 0xe1]);
    const SETTLED: Check = (0xab_f950, [0x48, 0x83, 0xec, 0x28, 0xe8, 0x47, 0x80, 0xb0, 0xff, 0x8b, 0x50, 0x04, 0x48, 0x85, 0xd2, 0x74]);

    /// Globals: the asset list, the outfit list, the handle table and the ped pool.
    const CATALOGUE: usize = 0xab5_66c0;
    const OUTFITS: usize = 0xab5_6730;
    const HANDLES: usize = 0x78a_34d0;
    const PED_POOL: usize = 0xabb_6918;
    /// A list's count and array, in either list.
    const LIST_COUNT_AT: usize = 0xc;
    const LIST_ARRAY_AT: usize = 0x10;
    /// An asset: its size, and where its category is (its hash is first).
    const ASSET_BYTES: usize = 0x58;
    const ASSET_CATEGORY_AT: usize = 0x18;
    /// An outfit: its size, and its item count and items (its hash is first).
    const OUTFIT_BYTES: usize = 0x50;
    const OUTFIT_COUNT_AT: usize = 0x3c;
    const OUTFIT_ITEMS_AT: usize = 0x40;
    /// A handle's slot: its size, its item count and items, and its generation (the handle's upper half).
    const SLOT_BYTES: usize = 0x80;
    const SLOT_COUNT_AT: usize = 0x4c;
    const SLOT_ITEMS_AT: usize = 0x50;
    const SLOT_GENERATION_AT: usize = 0x78;
    /// What the game passes for the kind of a handle it changes a ped with.
    const KIND: u8 = 0x1d;
    /// How many frames a change may take to load before it is given up.
    const PATIENCE: u32 = 900;
    /// How many nearby peds one press changes: each takes a handle, and the game has 192.
    pub const NEARBY: usize = 12;

    /// The categories that are clothes, by the game's word for each. Hair, skin, tattoos and jewellery stay.
    const GARMENTS: [&str; 32] = [
        "tshirts", "tshirt", "tanktops", "shirts", "jackets", "hoodies", "pants", "shorts", "skirts", "dress", "swimsuit",
        "fullbody", "costume", "undies", "bras", "lingerie", "socks", "shoes", "boots", "gloves", "hats", "helmets", "masks",
        "vests", "towel", "aprons", "cape", "neckwear", "bandanas", "backpacks", "goggles", "headphones",
    ];
    /// More of them, whose word is not known: named here by what is in them.
    const MORE_GARMENTS: [(u32, &str); 10] = [
        (0x690f_fee0, "sweatshirts"),
        (0x96b7_9275, "bodices"),
        (0x4e34_7dc1, "sports bottoms"),
        (0x3459_6ce1, "sports tops"),
        (0xf8bb_65be, "armour"),
        (0xac64_1c9a, "gilets"),
        (0xbf71_8b3a, "wraps"),
        (0x5438_003c, "headbands"),
        (0xd49a_5421, "shades"),
        (0xaa76_2282, "specs"),
    ];
    /// Categories only the female rig's clothes are in: how a ped's rig is guessed.
    const WOMENS: [&str; 5] = ["bras", "dress", "skirts", "lingerie", "swimsuit"];

    /// Suits kept here by item, so they are on the list wherever the player is. The first two are the
    /// game's `GARMENT_S01_COSTUMEANIMAL_MR1_000_001` and `..._FR1_000_001`.
    const SUITS: [(&str, &[u64]); 5] = [
        ("Animal suit (male)", &[0x44e2_1c90_696f_8cd4]),
        ("Animal suit (female)", &[0x44e2_1c90_ad37_e894]),
        ("Animal suit 2 (male)", &[0x44e2_1c90_f8d3_6144]),
        (
            "Animal suit 3 with mask and gloves (male)",
            &[0x44e2_1c90_b6f2_da7a, 0x44e2_1c90_ecd4_9679, 0x44e2_1c90_6df7_e091, 0x1e2f_0834_37d1_4207],
        ),
        (
            "Caped costume (male)",
            &[
                0x44e2_1c90_7290_9e34,
                0x44e2_1c90_fc31_7d49,
                0x44e2_1c90_bdfb_6b05,
                0x44e2_1c90_b01f_da7c,
                0x9a16_9951_8175_868d,
                0x44e2_1c90_e8b8_0b13,
            ],
        ),
    ];

    /// A change the game is still loading: the ped's entity id and its ticket in the pool, the handle, and
    /// the frames left to wait.
    struct Job {
        id: u32,
        ticket: u32,
        handle: u32,
        left: u32,
    }
    static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
    /// The clothes each ped wore before its first change, by entity id.
    static BEFORE: Mutex<Vec<(u32, Vec<u64>)>> = Mutex::new(Vec::new());
    /// The outfits on the menu's list after the suits, and the game's outfit count when they were listed.
    static LISTED: Mutex<(usize, Vec<(u32, String)>)> = Mutex::new((0, Vec::new()));
    /// When they were listed: the game loads outfits as the player moves, and listing them takes a moment.
    static LISTED_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    const LIST_EVERY: std::time::Duration = std::time::Duration::from_secs(20);

    /// Two empty callbacks, as the game passes them.
    #[repr(align(16))]
    struct Nothing(#[allow(dead_code)] [u8; 32]);

    struct Game {
        base: usize,
        new: unsafe extern "win64" fn(*mut u32, *mut u8, u8),
        copy: unsafe extern "win64" fn(usize, u32, u8) -> u8,
        remove: unsafe extern "win64" fn(u32, u32, *mut u8) -> u8,
        add: unsafe extern "win64" fn(*const u64, u32, u8, u8) -> u8,
        build: unsafe extern "win64" fn(u32, u8, *mut Nothing, *mut Nothing) -> u8,
        ready: unsafe extern "win64" fn(u32) -> u8,
        wear: unsafe extern "win64" fn(usize, u32, *mut Nothing, *mut Nothing) -> u8,
        free: unsafe extern "win64" fn(u32),
        component: unsafe extern "win64" fn(u32) -> usize,
        settled: unsafe extern "win64" fn(usize) -> u8,
    }

    fn found(base: usize, (at, bytes): Check) -> Option<usize> {
        let mut b = [0u8; 16];
        (read(base + at, &mut b) && b == bytes).then_some(base + at)
    }

    /// The game's functions, when this is the build they were found in.
    fn game(base: usize) -> Option<Game> {
        // SAFETY: each address was checked to hold the function this build has there, whose arguments
        // these are.
        unsafe {
            Some(Game {
                base,
                new: std::mem::transmute::<usize, unsafe extern "win64" fn(*mut u32, *mut u8, u8)>(found(base, NEW)?),
                copy: std::mem::transmute::<usize, unsafe extern "win64" fn(usize, u32, u8) -> u8>(found(base, COPY)?),
                remove: std::mem::transmute::<usize, unsafe extern "win64" fn(u32, u32, *mut u8) -> u8>(found(base, REMOVE)?),
                add: std::mem::transmute::<usize, unsafe extern "win64" fn(*const u64, u32, u8, u8) -> u8>(found(base, ADD)?),
                build: std::mem::transmute::<usize, unsafe extern "win64" fn(u32, u8, *mut Nothing, *mut Nothing) -> u8>(
                    found(base, BUILD)?,
                ),
                ready: std::mem::transmute::<usize, unsafe extern "win64" fn(u32) -> u8>(found(base, READY)?),
                wear: std::mem::transmute::<usize, unsafe extern "win64" fn(usize, u32, *mut Nothing, *mut Nothing) -> u8>(
                    found(base, WEAR)?,
                ),
                free: std::mem::transmute::<usize, unsafe extern "win64" fn(u32)>(found(base, FREE)?),
                component: std::mem::transmute::<usize, unsafe extern "win64" fn(u32) -> usize>(found(base, COMPONENT)?),
                settled: std::mem::transmute::<usize, unsafe extern "win64" fn(usize) -> u8>(found(base, SETTLED)?),
            })
        }
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    /// The clothes categories by hash, with a word for each.
    fn garments() -> &'static HashMap<u32, &'static str> {
        static ALL: std::sync::OnceLock<HashMap<u32, &'static str>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| GARMENTS.iter().map(|name| (joaat(name), *name)).chain(MORE_GARMENTS).collect())
    }

    /// One of the game's two lists read whole: its entries' bytes.
    fn list(base: usize, global: usize, entry: usize) -> Option<Vec<u8>> {
        let store = read_u64(base + global).filter(|s| *s > 0x10000)?;
        let count = read_u32(store + LIST_COUNT_AT)? as usize;
        let array = read_u64(store + LIST_ARRAY_AT).filter(|a| *a > 0x10000)?;
        if count == 0 || count > 200_000 {
            return None;
        }
        let mut bytes = vec![0u8; count * entry];
        read(array, &mut bytes).then_some(bytes)
    }

    /// Every asset's category, by asset.
    fn categories(base: usize) -> Option<HashMap<u32, u32>> {
        let bytes = list(base, CATALOGUE, ASSET_BYTES)?;
        Some(bytes.chunks_exact(ASSET_BYTES).map(|a| (u32_at(a, 0), u32_at(a, ASSET_CATEGORY_AT))).collect())
    }

    fn items_at(count: usize, array: usize) -> Vec<u64> {
        let mut bytes = vec![0u8; count.min(512) * 8];
        if array < 0x10000 || !read(array, &mut bytes) {
            return Vec::new();
        }
        bytes.chunks_exact(8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])).collect()
    }

    /// The game's outfits: each one's name hash and items.
    fn outfits(base: usize) -> Vec<(u32, Vec<u64>)> {
        let Some(bytes) = list(base, OUTFITS, OUTFIT_BYTES) else { return Vec::new() };
        bytes
            .chunks_exact(OUTFIT_BYTES)
            .map(|o| {
                let array = u64::from_le_bytes(o[OUTFIT_ITEMS_AT..OUTFIT_ITEMS_AT + 8].try_into().unwrap_or([0; 8])) as usize;
                (u32_at(o, 0), items_at(u32_at(o, OUTFIT_COUNT_AT) as usize, array))
            })
            .collect()
    }

    /// The items of `all` that are clothes.
    fn clothes_of(all: &[u64], categories: &HashMap<u32, u32>) -> Vec<u64> {
        all.iter().copied().filter(|item| categories.get(&(*item as u32)).is_some_and(|c| garments().contains_key(c))).collect()
    }

    /// The menu's list: the suits, then every outfit of the game's that has clothes in it, named by them.
    pub fn names(base: usize) -> Vec<String> {
        let mut listed = LISTED.lock().unwrap_or_else(|e| e.into_inner());
        let count = read_u64(base + OUTFITS).and_then(|s| read_u32(s + LIST_COUNT_AT)).unwrap_or(0) as usize;
        let mut at = LISTED_AT.lock().unwrap_or_else(|e| e.into_inner());
        if count != listed.0 && at.is_none_or(|t| t.elapsed() >= LIST_EVERY) {
            *at = Some(std::time::Instant::now());
            let categories = categories(base).unwrap_or_default();
            let mut all: Vec<(u32, String)> = outfits(base)
                .into_iter()
                .filter_map(|(hash, items)| {
                    let mut words: Vec<&str> = Vec::new();
                    for item in clothes_of(&items, &categories) {
                        let word = garments()[&categories[&(item as u32)]];
                        if !words.contains(&word) {
                            words.push(word);
                        }
                    }
                    (!words.is_empty()).then(|| (hash, words.join(", ")))
                })
                .collect();
            all.sort_by(|a, b| a.1.cmp(&b.1));
            for (n, (_, text)) in all.iter_mut().enumerate() {
                *text = format!("{text} #{}", n + 1);
            }
            *listed = (count, all);
        }
        SUITS.iter().map(|(name, _)| (*name).to_owned()).chain(listed.1.iter().map(|(_, text)| text.clone())).collect()
    }

    /// The item at `index` of [`names`]: its name and its clothes.
    fn pick(base: usize, index: usize, categories: &HashMap<u32, u32>) -> Result<(String, Vec<u64>), String> {
        if let Some((name, items)) = SUITS.get(index) {
            return Ok(((*name).to_owned(), items.to_vec()));
        }
        let (hash, text) = LISTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1
            .get(index - SUITS.len())
            .cloned()
            .ok_or("no such outfit on the list")?;
        let items = outfits(base).into_iter().find(|(h, _)| *h == hash).ok_or("the game no longer has that outfit loaded")?.1;
        Ok((text, clothes_of(&items, categories)))
    }

    /// The ped pool's storage, record size, and the flags and mask that say which records are live.
    fn pool(base: usize) -> Option<(usize, usize, usize, u32)> {
        let pool = read_u64(base + PED_POOL).filter(|p| *p > 0x10000)?;
        let storage = read_u64(pool).filter(|s| *s > 0x10000)?;
        let size = read_u32(pool + 8).filter(|s| *s > 0)? as usize;
        Some((storage, size, read_u64(pool + 0x28)?, read_u32(pool + 0x30)?))
    }

    /// A ped's ticket, as the game keeps one to find the ped again: its place in the pool under the
    /// record's generation.
    fn ticket(base: usize, ped: usize) -> Option<u32> {
        let (storage, size, flags, mask) = pool(base)?;
        let index = ped.checked_sub(storage)? / size;
        let flags = read_u32(flags + index * 4)?;
        (storage + index * size == ped && index < 0x2_0000 && !flags & mask == 0).then_some(flags & 0xfffe_0000 | index as u32)
    }

    /// A ped's record by its ticket, the way the game finds it; `None` once the ped is gone.
    fn record(base: usize, ticket: u32) -> Option<usize> {
        let (storage, size, flags, mask) = pool(base)?;
        let index = (ticket & 0x1_ffff) as usize;
        let flags = read_u32(flags + index * 4)?;
        (!flags & mask == 0 && flags & 0x7fe_0000 == ticket & 0xfffe_0000).then_some(storage + index * size)
    }

    /// What a handle holds: its items, with an outfit among them opened into its own.
    fn held(base: usize, handle: u32, categories: &HashMap<u32, u32>) -> Vec<u64> {
        let index = (handle & 0xffff) as usize;
        if index >= read_u32(base + HANDLES + 4).unwrap_or(0) as usize {
            return Vec::new();
        }
        let slot = base + HANDLES + 8 + index * SLOT_BYTES;
        if read_u32(slot + SLOT_GENERATION_AT).map(|g| g & 0xffff) != Some(handle >> 16) {
            return Vec::new();
        }
        let items = items_at(read_u32(slot + SLOT_COUNT_AT).unwrap_or(0) as usize, read_u64(slot + SLOT_ITEMS_AT).unwrap_or(0));
        if items.iter().all(|item| categories.contains_key(&(*item as u32))) {
            return items;
        }
        let outfits = outfits(base);
        items
            .into_iter()
            .flat_map(|item| match outfits.iter().find(|(hash, _)| *hash == item as u32) {
                Some((_, inside)) if !categories.contains_key(&(item as u32)) => inside.clone(),
                _ => vec![item],
            })
            .collect()
    }

    /// Items as the log shows them: asset, variant and category.
    fn shown(items: &[u64], categories: &HashMap<u32, u32>) -> String {
        let one = |item: &u64| {
            let category = categories.get(&(*item as u32)).copied();
            let word = category.and_then(|c| garments().get(&c).map(|w| (*w).to_owned()));
            format!("{:08x}:{:08x}/{}", *item as u32, item >> 32, word.unwrap_or_else(|| format!("{:08x}", category.unwrap_or(0))))
        };
        items.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    /// What a ped is to wear.
    enum Look {
        /// Nothing: every piece of clothing off.
        Bare,
        /// These clothes in place of its own.
        Wear(Vec<u64>),
        /// What it wore before its first change.
        Before,
        /// The animal suit for its rig.
        Animal,
    }

    /// A ped's look copied into a new handle; the handle is the caller's to free.
    ///
    /// # Safety
    /// On the game's thread, in a frame's update.
    unsafe fn copied(game: &Game, ped: usize) -> Result<u32, String> {
        let id = read_u32(ped + ENTITY_ID_AT).ok_or("the ped does not read")?;
        // SAFETY: the game's own checks before it changes a ped's clothes, with its own functions.
        let settled = unsafe {
            let component = (game.component)(id);
            component != 0 && (game.settled)(component) != 0
        };
        if !settled {
            return Err("its clothes are still loading".into());
        }
        let (mut handle, mut again) = (0xffffu32, [0u8; 16]);
        // SAFETY: as the game calls them: a handle asked for, then the ped's look copied into it.
        unsafe {
            (game.new)(&mut handle, again.as_mut_ptr(), KIND);
            if handle & 0xffff == 0xffff {
                return Err("the game has no free clothing handle".into());
            }
            if (game.copy)(ped, handle, 2) == 0 {
                (game.free)(handle);
                return Err("the game would not copy its look".into());
            }
        }
        Ok(handle)
    }

    /// One ped's clothes changed: asked of the game, and put on by [`tick`] once loaded.
    ///
    /// # Safety
    /// On the game's thread, in a frame's update.
    unsafe fn change(game: &Game, categories: &HashMap<u32, u32>, ped: usize, look: &Look) -> Result<String, String> {
        let id = read_u32(ped + ENTITY_ID_AT).ok_or("the ped does not read")?;
        let ticket = ticket(game.base, ped).ok_or("not a live ped of the pool")?;
        if JOBS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|job| job.id == id) {
            return Err("still changing".into());
        }
        let before = BEFORE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(i, _)| *i == id).map(|(_, items)| items.clone());
        if matches!(look, Look::Before) && before.is_none() {
            return Err("nothing was changed".into());
        }
        // SAFETY: forwarded from this function's contract.
        let handle = unsafe { copied(game, ped) }?;
        let worn = held(game.base, handle, categories);
        jot(format_args!("clothes: ped {id:#x}: handle {handle:#x} holds {} items: {}", worn.len(), shown(&worn, categories)));
        let own = clothes_of(&worn, categories);
        let womens = WOMENS.map(joaat);
        let add: Vec<u64> = match look {
            Look::Bare => Vec::new(),
            Look::Wear(items) => items.clone(),
            Look::Before => before.clone().unwrap_or_default(),
            Look::Animal if own.iter().any(|item| categories.get(&(*item as u32)).is_some_and(|c| womens.contains(c))) => SUITS[1].1.to_vec(),
            Look::Animal => SUITS[0].1.to_vec(),
        };
        if before.is_none() {
            let mut kept = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
            if kept.len() >= 256 {
                kept.remove(0);
            }
            kept.push((id, own));
        }
        let (mut off, mut on) = (0, 0);
        // SAFETY: as the game calls them, on a handle it gave: each kind of clothing taken off, the new
        // items added, and the result asked for.
        let asked = unsafe {
            for category in garments().keys() {
                for _ in 0..8 {
                    let mut out = [0u8; 32];
                    if (game.remove)(handle, *category, out.as_mut_ptr()) == 0 {
                        break;
                    }
                    off += 1;
                }
            }
            for item in &add {
                if (game.add)(item, handle, 0, 0) != 0 {
                    on += 1;
                } else {
                    jot(format_args!("clothes: ped {id:#x}: the game would not add {}", shown(&[*item], categories)));
                }
            }
            let (mut a, mut b) = (Nothing([0; 32]), Nothing([0; 32]));
            (game.build)(handle, KIND, &mut a, &mut b) != 0
        };
        let now = held(game.base, handle, categories);
        jot(format_args!(
            "clothes: ped {id:#x}: {off} off, {on} of {} on, asked {asked}; now {} items, clothes: {}",
            add.len(),
            now.len(),
            shown(&clothes_of(&now, categories), categories)
        ));
        if !asked {
            // SAFETY: the handle is ours and nothing else holds it.
            unsafe { (game.free)(handle) };
            return Err("the game would not build the outfit".into());
        }
        JOBS.lock().unwrap_or_else(|e| e.into_inner()).push(Job { id, ticket, handle, left: PATIENCE });
        Ok(format!("{off} off, {on} of {} on", add.len()))
    }

    /// Whether a change waits for the game to load it.
    pub fn waiting() -> bool {
        JOBS.try_lock().is_ok_and(|jobs| !jobs.is_empty())
    }

    /// Each frame, on the game's thread: the changes the game has loaded are put on their peds.
    ///
    /// # Safety
    /// On the game's thread, in a frame's update.
    pub unsafe fn tick(base: usize) {
        let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        if jobs.is_empty() {
            return;
        }
        let Some(game) = game(base) else { return jobs.clear() };
        jobs.retain_mut(|job| {
            job.left -= 1;
            // SAFETY: the game's own question of a handle it gave.
            let ready = unsafe { (game.ready)(job.handle) } != 0;
            if !ready && job.left > 0 {
                return true;
            }
            let (id, waited) = (job.id, PATIENCE - job.left);
            match record(base, job.ticket) {
                Some(ped) if ready => {
                    let (mut a, mut b) = (Nothing([0; 32]), Nothing([0; 32]));
                    // SAFETY: as the game calls it once the outfit is loaded: a live ped and its handle.
                    let worn = unsafe { (game.wear)(ped, job.handle, &mut a, &mut b) } != 0;
                    jot(format_args!("clothes: ped {id:#x}: loaded after {waited} frames, put on: {worn}"));
                }
                Some(_) => jot(format_args!("clothes: ped {id:#x}: not loaded after {waited} frames, given up")),
                None => jot(format_args!("clothes: ped {id:#x}: gone after {waited} frames")),
            }
            // SAFETY: the handle is ours; the game frees its own the same way after the ped wears it.
            unsafe { (game.free)(job.handle) };
            false
        });
    }

    /// What the menu asked: `what` is 0 strip, 1 wear item `index` of [`names`], 2 the clothes from before;
    /// 3, 4 and 5 the same for the peds in `near`; 6 animal suits for them; 7 a report in `trainer.log`.
    ///
    /// # Safety
    /// On the game's thread, in a frame's update; `player` and `near` are live ped records.
    pub unsafe fn ask(base: usize, player: Option<usize>, near: &[usize], what: u32, index: u32) -> Result<String, String> {
        let game = game(base).ok_or("not found in this game build")?;
        let categories = categories(base).ok_or("the game's clothing list does not read")?;
        let me = player.ok_or("no player yet")?;
        if what == 7 {
            for ped in std::iter::once(me).chain(near.iter().take(3).copied()) {
                let id = read_u32(ped + ENTITY_ID_AT).unwrap_or(0);
                // SAFETY: forwarded from this function's contract; the handle is freed here.
                match unsafe { copied(&game, ped) } {
                    Ok(handle) => {
                        let worn = held(base, handle, &categories);
                        jot(format_args!(
                            "clothes report: ped {id:#x}, ticket {:#x}: {} items: {}",
                            ticket(base, ped).unwrap_or(0),
                            worn.len(),
                            shown(&worn, &categories)
                        ));
                        // SAFETY: the handle is ours and nothing else holds it.
                        unsafe { (game.free)(handle) };
                    }
                    Err(why) => jot(format_args!("clothes report: ped {id:#x}: {why}")),
                }
            }
            let used = (0..read_u32(base + HANDLES + 4).unwrap_or(0) as usize)
                .filter(|i| read_u32(base + HANDLES + 8 + i * SLOT_BYTES + SLOT_GENERATION_AT).is_some_and(|g| g & 0xff_0000 != 0))
                .count();
            jot(format_args!("clothes report: {} assets, {} outfits, {used} handles in use", categories.len(), outfits(base).len()));
            return Ok("clothing report written to trainer.log".into());
        }
        let (look, name) = match what % 3 {
            _ if what == 6 => (Look::Animal, "animal suits".to_owned()),
            0 => (Look::Bare, "stripped".to_owned()),
            1 => {
                let (name, items) = pick(base, index as usize, &categories)?;
                (Look::Wear(items), name)
            }
            _ => (Look::Before, "clothes back".to_owned()),
        };
        if what < 3 {
            // SAFETY: forwarded from this function's contract.
            return unsafe { change(&game, &categories, me, &look) }.map(|done| format!("{name}: {done}"));
        }
        let mut changed = 0;
        for ped in near {
            // SAFETY: forwarded from this function's contract.
            match unsafe { change(&game, &categories, *ped, &look) } {
                Ok(_) => changed += 1,
                Err(why) => jot(format_args!("clothes: ped at {ped:#x}: {why}")),
            }
        }
        Ok(format!("{name}: {changed} of {} nearby peds", near.len()))
    }
}
