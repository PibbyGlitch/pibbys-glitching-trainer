//! The trainer: where the title's own code for its actions is, and the hook that runs them once a
//! frame on the title's own thread. Off unless the menu is on (`LARP_TRAINER_MENU=1`).
//!
//! The title has a cheat system of its own: a function reads the pad once a frame (a step of the title's
//! update graph), and a typed cheat is run through a table of sixteen handlers that take no argument. That
//! function is where the menu's work is done: its one call site becomes a call of ours, which calls it and
//! then hands the title's own deferred-call queue (the one its cheats go through) the work the menu asked
//! for. So an action runs where the title runs its own cheats, never on a thread of ours.
//!
//! Every place is named by a short pattern of its bytes (`??`: any byte) that must be in the image's code
//! exactly once, never by an address; on game_scarlett_master.exe 1.0.2.1 all eleven are.
#![cfg_attr(not(windows), allow(dead_code))]

/// `IMAGE_SCN_MEM_EXECUTE`.
const SCN_MEM_EXECUTE: u32 = 0x2000_0000;

/// `LARP_TRAINER_MENU=1`: the menu and its actions are there.
pub fn wanted() -> bool {
    std::env::var_os("LARP_TRAINER_MENU").is_some_and(|v| v == "1")
}

/// A byte pattern: each byte fixed or any (`??`).
struct Pattern(Vec<Option<u8>>);

impl Pattern {
    fn parse(text: &str) -> Option<Pattern> {
        let bytes: Option<Vec<Option<u8>>> = text
            .split_ascii_whitespace()
            .map(|t| if t == "??" { Some(None) } else { u8::from_str_radix(t, 16).ok().map(Some) })
            .collect();
        bytes.filter(|b| !b.is_empty()).map(Pattern)
    }

    /// The offsets in `bytes` where it is, `most` of them at most.
    fn find(&self, bytes: &[u8], most: usize) -> Vec<usize> {
        let p = &self.0;
        let Some(first) = p.iter().position(Option::is_some) else { return Vec::new() };
        let lead = p[first].unwrap_or(0);
        let mut out = Vec::new();
        if bytes.len() < p.len() {
            return out;
        }
        let mut i = first;
        while i + p.len() - first <= bytes.len() {
            match bytes[i..bytes.len() - (p.len() - first) + 1].iter().position(|&b| b == lead) {
                Some(k) => i += k,
                None => break,
            }
            let at = i - first;
            if p.iter().enumerate().all(|(j, b)| b.is_none_or(|b| bytes[at + j] == b)) {
                out.push(at);
                if out.len() >= most {
                    break;
                }
            }
            i += 1;
        }
        out
    }
}

/// What the actions need of the title, each an offset in its image (or a number read from its code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Site {
    /// The `call` (its first byte) of the cheat input function, in the update step that wraps it.
    HookCall,
    /// The cheat input function: reads the pad, once a frame.
    CheatsUpdate,
    /// The title's deferred call: `(queue, closure)`; runs the closure now, or at the queue's next point of
    /// rest when the thread is inside a parallel update.
    Defer,
    /// Runs cheat `*index`: `(index: *const u32)`, through the table.
    CheatDispatch,
    /// The table of the sixteen cheat handlers (functions without arguments).
    CheatTable,
    /// The global that holds the player's ped.
    PlayerPed,
    /// Sets a ped's wanted level: `(ped, level, bool, bool, bool)`; level 0 clears it.
    WantedSet,
    /// The wanted state of an entity: `(entity id) -> pointer or null`.
    WantedGet,
    /// Number: where the level is in the wanted state.
    WantedLevelAt,
    /// Sets the time of day: `(hour, minute, second)`.
    ClockSet,
    /// The clock's time: hour, minute, second, millisecond (four `i32`).
    ClockTime,
    /// The byte that stops the clock.
    ClockPaused,
    /// Forces a weather type now: `(type index, flags)`.
    WeatherForce,
    /// Lets the weather run again: `()`.
    WeatherClear,
    /// The weather state; its first `u32` is the number of types.
    Weather,
    /// The weather's previous, next and forced type index (`u32` each; forced is -1 when none).
    WeatherPrev,
    WeatherNext,
    WeatherForced,
    /// The global that points at the weather types ([`WEATHER_TYPE_STRIDE`] bytes each, the name's hash first).
    WeatherTypes,
    /// The global that holds the vehicle the player is in, null on foot. Read from the code, not yet seen in
    /// the running title: its one setter is called with a vehicle from a large function, with null where a ped
    /// that is the player is taken out of a vehicle, and with what the title's own "the vehicle this ped is in"
    /// gives when the player's ped is set.
    PlayerVehicle,
}

/// How many [`Site`]s there are.
pub const SITES: usize = Site::PlayerVehicle as usize + 1;

/// The queue the title's own cheats are deferred to (`mov ecx, 4` in the pattern of [`Site::Defer`], whose
/// stores are the closure's four words).
pub const CHEAT_QUEUE: u32 = 4;
/// The cheat table's entries: 0 to 15 (the dispatcher does not check).
pub const CHEATS: u32 = 16;
/// Where an entity keeps its id (`mov ebx, [rsi + 9Ch]` in the pattern of [`Site::WantedSet`]).
pub const ENTITY_ID_AT: usize = 0x9c;
/// Where an entity keeps its position (`vmovaps xmm0, [rax + 70h]` in the pattern of [`Site::PlayerPed`]): the
/// fourth row of a 4x4 matrix at 40h, whose second row (50h) is the forward axis the title's vehicle cheats use.
pub const ENTITY_POSITION_AT: usize = 0x70;
pub const ENTITY_FORWARD_AT: usize = 0x50;
/// The side (m) of the cells of the map a position is kept by. The row at 70h is three floats, the metres from
/// the corner of the entity's cell, and then that cell's x and y as two i16: the game's setter of a position
/// (function 47 of a ped's table, 0x52ae150) divides by 32 and packs them so, and every ped and vehicle read
/// that way was where the game had it (2026-12-09). Two entities' floats compare only inside one cell.
const CELL: f32 = 32.0;

/// Where `entity` is in the world.
#[cfg(windows)]
pub fn place(entity: usize) -> Option<[f32; 3]> {
    let mut row = [0u8; 16];
    if !read(entity + ENTITY_POSITION_AT, &mut row) {
        return None;
    }
    let part = |i: usize| f32::from_le_bytes([row[i * 4], row[i * 4 + 1], row[i * 4 + 2], row[i * 4 + 3]]);
    let cell = |i: usize| f32::from(i16::from_le_bytes([row[12 + i * 2], row[13 + i * 2]])) * CELL;
    let at = [part(0) + cell(0), part(1) + cell(1), part(2)];
    at.iter().all(|c| c.is_finite() && c.abs() < 1.0e6).then_some(at)
}
/// The size of a weather type and where its name's hash is (`imul rax, rax, 38h; mov eax, [rcx + rax]` in the
/// pattern of [`Site::WeatherTypes`]).
pub const WEATHER_TYPE_STRIDE: usize = 0x38;

/// What a place gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Take {
    /// The address this many bytes into the pattern.
    At(usize),
    /// The address this many bytes before the pattern: the start of the function the pattern lies in, which
    /// must be at a multiple of 16 as the title's functions are.
    Back(usize),
    /// What a 32-bit displacement at `at` points to, counted from `next` (offsets in the pattern).
    Rel { at: usize, next: usize },
    /// The 32-bit number at this offset in the pattern.
    Number(usize),
}

/// A place in the title's code and what is read there.
struct Place {
    what: &'static str,
    pattern: &'static str,
    takes: &'static [(Site, Take)],
}

/// The places. The comments read the patterns, which are no longer than they must be to be in the code once
/// and to hold what is taken.
const PLACES: &[Place] = &[
    Place {
        what: "the update step that reads the cheat buttons",
        // sub rsp, 28h; call +7 (the function right after); mov al, 1; add rsp, 28h; ret;
        // push rsi; push rdi; push rbx; sub rsp, 30h; mov esi, [...
        pattern: "48 83 EC 28 E8 07 00 00 00 B0 01 48 83 C4 28 C3 56 57 53 48 83 EC 30 8B 35",
        takes: &[(Site::HookCall, Take::At(4)), (Site::CheatsUpdate, Take::At(16))],
    },
    Place {
        what: "the deferred call of a typed cheat",
        // mov ecx, 4; lea r9, [copy]; mov byte [x], 1; mov [rdx], rax; mov [rdx + 8], r8; lea r8, [nothing];
        // mov [rdx + 10h], r9; mov dword [rax], 0; mov [rdx + 18h], r8; call defer
        pattern: "B9 04 00 00 00 4C 8D 0D ?? ?? ?? ?? C6 05 ?? ?? ?? ?? 01 48 89 02 4C 89 42 08 4C 8D 05 ?? ?? ?? ?? \
                  4C 89 4A 10 C7 00 00 00 00 00 4C 89 42 18 E8 ?? ?? ?? ??",
        takes: &[(Site::Defer, Take::Rel { at: 48, next: 52 })],
    },
    Place {
        what: "the cheat dispatcher",
        // mov eax, [rcx]; lea rcx, [rax - 10h]; cmp rcx, 3; jae +0Ch; lea rcx, [toggles]; xor byte [rax + rcx], 1;
        // ret; lea rcx, [table]; jmp [rcx + rax * 8]
        pattern: "8B 01 48 8D 48 F0 48 83 F9 03 73 0C 48 8D 0D ?? ?? ?? ?? 80 34 08 01 C3 48 8D 0D ?? ?? ?? ?? 48 FF 24 C1",
        takes: &[(Site::CheatDispatch, Take::At(0)), (Site::CheatTable, Take::Rel { at: 27, next: 31 })],
    },
    Place {
        what: "the function that gives the player's position",
        // sub rsp, 38h; mov rax, [player]; mov rdx, rcx; test rax, rax; je +1Bh; vmovaps xmm0, [rax + 70h]
        pattern: "48 83 EC 38 48 8B 05 ?? ?? ?? ?? 48 89 CA 48 85 C0 74 1B C5 F8 28 40 70",
        takes: &[(Site::PlayerPed, Take::Rel { at: 7, next: 11 })],
    },
    Place {
        what: "the function that sets a ped's wanted level",
        // 39 bytes into it: mov ebx, [rsi + 9Ch]; mov bpl, [rsp + n]; mov edi, edx; mov r15d, r8d; mov r13d, r9d;
        // mov ecx, ebx; call (wanted state); test rax, rax; je; mov r12d, [rax + level]
        pattern: "8B 9E 9C 00 00 00 40 8A AC 24 ?? ?? ?? ?? 89 D7 45 89 C7 45 89 CD 89 D9 E8 ?? ?? ?? ?? 48 85 C0 \
                  0F 84 ?? ?? ?? ?? 44 8B A0 ?? ?? 00 00",
        takes: &[
            (Site::WantedSet, Take::Back(39)),
            (Site::WantedGet, Take::Rel { at: 25, next: 29 }),
            (Site::WantedLevelAt, Take::Number(41)),
        ],
    },
    Place {
        what: "the function that sets the time of day",
        // push rsi, rdi, rbx; sub rsp, 50h; vmovups ymm0, [clock]; mov r9d, r8d; mov r8d, edx; mov edx, ecx;
        // lea rsi, [rsp + 30h]; lea rcx, [clock's time]; lea rdi, [...
        pattern: "56 57 53 48 83 EC 50 C5 FC 10 05 ?? ?? ?? ?? 45 89 C1 41 89 D0 89 CA 48 8D 74 24 30 48 8D 0D ?? ?? ?? ?? 48 8D 3D",
        takes: &[(Site::ClockSet, Take::At(0)), (Site::ClockTime, Take::Rel { at: 31, next: 35 })],
    },
    Place {
        what: "the function that gives the length of a game minute",
        // cmp byte [paused], 0; mov eax, [ms a minute]; jne; vmovss xmm0, [x]; vxorps xmm1, xmm1, xmm1;
        // xor ecx, ecx; vmulss
        pattern: "80 3D ?? ?? ?? ?? 00 8B 05 ?? ?? ?? ?? 75 ?? C5 FA 10 05 ?? ?? ?? ?? C5 F0 57 C9 31 C9 C5 FA 59",
        takes: &[(Site::ClockPaused, Take::Rel { at: 2, next: 7 })],
    },
    Place {
        what: "the function that forces a weather type",
        // push rsi, rdi; sub rsp, 28h; cmp [types], ecx; jbe; mov esi, edx; mov edi, ecx; call; mov edx, esi;
        // mov ecx, edi; mov dword [x], 0; and edx, 2; shr edx, 1; call; (12 bytes); mov [previous], edi;
        // mov [next], edi; mov [forced], edi
        pattern: "56 57 48 83 EC 28 39 0D ?? ?? ?? ?? 76 ?? 89 D6 89 CF E8 ?? ?? ?? ?? 89 F2 89 F9 C7 05 ?? ?? ?? ?? \
                  00 00 00 00 83 E2 02 D1 EA E8 ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? ?? \
                  89 3D ?? ?? ?? ?? 89 3D ?? ?? ?? ?? 89 3D ?? ?? ?? ??",
        takes: &[
            (Site::WeatherForce, Take::At(0)),
            (Site::Weather, Take::Rel { at: 8, next: 12 }),
            (Site::WeatherPrev, Take::Rel { at: 61, next: 65 }),
            (Site::WeatherNext, Take::Rel { at: 67, next: 71 }),
            (Site::WeatherForced, Take::Rel { at: 73, next: 77 }),
        ],
    },
    Place {
        what: "the function that lets the weather run again",
        // sub rsp, 28h; vxorps xmm1, xmm1, xmm1; mov ecx, -1; mov r8b, 1; mov dword [forced], -1; call
        pattern: "48 83 EC 28 C5 F0 57 C9 B9 FF FF FF FF 41 B0 01 C7 05 ?? ?? ?? ?? FF FF FF FF E8",
        takes: &[(Site::WeatherClear, Take::At(0))],
    },
    Place {
        what: "a read of the current weather type's name",
        // mov rcx, [types]; lea rdx, [rsp + n]; mov r8w, 8000h; vucomiss xmm0, [half]; seta al; add rsi, imm;
        // mov eax, [rdi + rax * 4 + n]; imul rax, rax, 38h; mov eax, [rcx + rax]
        pattern: "48 8B 0D ?? ?? ?? ?? 48 8D 54 24 ?? 66 41 B8 00 80 C5 F8 2E 05 ?? ?? ?? ?? 0F 97 C0 48 81 C6 ?? ?? ?? ?? \
                  8B 84 87 ?? ?? 00 00 48 6B C0 38 8B 04 01",
        takes: &[(Site::WeatherTypes, Take::Rel { at: 3, next: 7 })],
    },
    Place {
        what: "the function that records the vehicle the player is in",
        // push rsi, rdi; sub rsp, 38h; mov rsi, rcx; lea rcx, [player's vehicle]; mov rdx, rsi; call (set the
        // reference); test rsi, rsi; je; mov rcx, rsi; call; test al, al; jne
        pattern: "56 57 48 83 EC 38 48 89 CE 48 8D 0D ?? ?? ?? ?? 48 89 F2 E8 ?? ?? ?? ?? 48 85 F6 0F 84 ?? ?? ?? ?? \
                  48 89 F1 E8 ?? ?? ?? ?? 84 C0 0F 85",
        takes: &[(Site::PlayerVehicle, Take::Rel { at: 12, next: 16 })],
    },
];

/// What was found: each [`Site`]'s offset in the image (or its number), `None` for what this executable does
/// not have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sites {
    found: [Option<usize>; SITES],
    /// The places that were not found, or were found more than once, as text for the log.
    pub missing: Vec<String>,
}

impl Sites {
    /// The site's offset in the image, or its number.
    pub fn get(&self, site: Site) -> Option<usize> {
        self.found[site as usize]
    }

    /// How many of the [`SITES`] were found.
    pub fn count(&self) -> usize {
        self.found.iter().flatten().count()
    }

    /// Whether every one of `sites` was found.
    pub fn has(&self, sites: &[Site]) -> bool {
        sites.iter().all(|s| self.get(*s).is_some())
    }
}

/// Where the pattern is in `code` (offset in the image, bytes), if it is there exactly once.
fn once(pattern: &Pattern, code: &[(usize, &[u8])]) -> Result<(usize, usize), &'static str> {
    let mut found = None;
    for (section, &(start, bytes)) in code.iter().enumerate() {
        for offset in pattern.find(bytes, 2) {
            if found.is_some() {
                return Err("is there more than once");
            }
            found = Some((section, start + offset));
        }
    }
    found.ok_or("is not there")
}

/// The sites of an image whose executable sections are `code` (offset in the image, bytes) and whose size is
/// `image_size`. A place that is missing, there twice, or that points outside the image leaves its sites `None`
/// and a line in [`Sites::missing`].
pub fn resolve(code: &[(usize, &[u8])], image_size: usize) -> Sites {
    resolve_some(code, image_size, None)
}

/// [`resolve`] for the places that give one of `wanted` only (all of them with `None`): each place is a pass
/// over the image's code, and whoever needs two sites need not pay for all.
pub fn resolve_some(code: &[(usize, &[u8])], image_size: usize, wanted: Option<&[Site]>) -> Sites {
    let mut sites = Sites::default();
    for place in PLACES {
        if wanted.is_some_and(|wanted| !place.takes.iter().any(|(site, _)| wanted.contains(site))) {
            continue;
        }
        let Some(pattern) = Pattern::parse(place.pattern) else {
            sites.missing.push(format!("{}: its pattern does not read", place.what));
            continue;
        };
        let (section, at) = match once(&pattern, code) {
            Ok(found) => found,
            Err(why) => {
                sites.missing.push(format!("{}: its code {why} in this executable", place.what));
                continue;
            }
        };
        let (start, bytes) = code[section];
        let here = &bytes[at - start..];
        let u32_at = |offset: usize| -> Option<u32> {
            Some(u32::from_le_bytes(here.get(offset..offset + 4)?.try_into().ok()?))
        };
        let taken: Option<Vec<(Site, usize)>> = place
            .takes
            .iter()
            .map(|&(site, take)| {
                let value = match take {
                    Take::At(offset) => at + offset,
                    Take::Back(offset) => at.checked_sub(offset).filter(|start| start.is_multiple_of(16))?,
                    Take::Rel { at: disp, next } => {
                        let target = (at + next) as i64 + i64::from(u32_at(disp)? as i32);
                        usize::try_from(target).ok().filter(|t| *t > 0 && *t < image_size)?
                    }
                    Take::Number(offset) => u32_at(offset)? as usize,
                };
                Some((site, value))
            })
            .collect();
        match taken {
            Some(taken) => taken.into_iter().for_each(|(site, value)| sites.found[site as usize] = Some(value)),
            None => sites.missing.push(format!("{}: it does not lead where it should", place.what)),
        }
    }
    sites
}

/// The sites (those of `wanted`, or all with `None`) of the image mapped at `base`. Reads the image's code and
/// changes nothing.
///
/// # Safety
/// `base` is the mapped image `info` describes, and nothing writes its code meanwhile (none of it runs yet).
pub unsafe fn find(base: usize, info: &larp_pe::ImageInfo, wanted: Option<&[Site]>) -> Sites {
    let code: Vec<(usize, &[u8])> = info
        .sections
        .iter()
        .filter(|s| s.characteristics & SCN_MEM_EXECUTE != 0)
        .filter(|s| u64::from(s.rva) + u64::from(s.virtual_size) <= u64::from(info.size_of_image))
        .map(|s| {
            let (start, len) = (s.rva as usize, s.virtual_size as usize);
            // SAFETY: a section of the mapped image, readable, which nothing writes now.
            (start, unsafe { std::slice::from_raw_parts((base + start) as *const u8, len) })
        })
        .collect();
    resolve_some(&code, info.size_of_image as usize, wanted)
}

/// `jmp [rip + 0]` and the address it jumps to: 14 bytes of code that reach anywhere.
fn far_jump(to: usize) -> [u8; 14] {
    let mut code = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&(to as u64).to_le_bytes());
    code
}

/// The 32-bit distance of a `call` at `call` (its first byte) to `to`, if it reaches.
fn call_distance(call: usize, to: usize) -> Option<[u8; 4]> {
    i32::try_from(to as i64 - (call as i64 + 5)).ok().map(i32::to_le_bytes)
}

/// Finds the sites in the image mapped at `base` and makes the title's call of its cheat input function a
/// call of `hook` (a function without arguments in the title's calling convention, which calls
/// [`Site::CheatsUpdate`] itself). `Err` says why nothing was changed.
///
/// # Safety
/// `base` is the mapped image `info` describes, no title code runs yet, and `hook` stays valid.
#[cfg(windows)]
pub unsafe fn install(base: usize, info: &larp_pe::ImageInfo, hook: usize) -> (Sites, Result<(), String>) {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: forwarded from this function's contract.
    let sites = unsafe { find(base, info, None) };
    let (Some(call), Some(_), Some(_)) =
        (sites.get(Site::HookCall), sites.get(Site::CheatsUpdate), sites.get(Site::Defer))
    else {
        return (sites, Err("the title's cheat update or its deferred call was not found".into()));
    };
    let Some(stub) = near(base + call) else {
        return (sites, Err("no free memory near the title's code for the hook".into()));
    };
    let Some(distance) = call_distance(base + call, stub) else {
        return (sites, Err("the hook's code is out of reach of the call".into()));
    };
    // SAFETY: `stub` is fresh writable memory of ours.
    unsafe { std::ptr::copy_nonoverlapping(far_jump(hook).as_ptr(), stub as *mut u8, 14) };
    let at = base + call + 1;
    // SAFETY: inside the image's code, which nothing runs yet.
    let there = unsafe { std::slice::from_raw_parts(at as *const u8, 4) };
    if there != [0x07, 0, 0, 0] {
        return (sites, Err("the cheat update's call is not the one expected".into()));
    }
    let mut old = 0;
    // SAFETY: four bytes of the image made writable and put back; nothing runs them yet.
    unsafe {
        if VirtualProtect(at as *const _, 4, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return (sites, Err("the call could not be made writable".into()));
        }
        std::ptr::copy_nonoverlapping(distance.as_ptr(), at as *mut u8, 4);
        VirtualProtect(at as *const _, 4, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, 4);
    }
    (sites, Ok(()))
}

/// What the trainer asks the title's thread to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The title's own health and armour cheat.
    Heal,
    /// Wanted level up or down by one; 0 clears it.
    WantedUp,
    WantedDown,
    ClearWanted,
    /// Kept at 0 while on.
    NeverWanted(bool),
    /// The player's health refilled at every change of it while on.
    Invulnerable(bool),
    /// Shots taken from neither the clip nor the ammo left while on, for every ped.
    InfiniteAmmo(bool),
    /// The player's stamina kept full while on.
    InfiniteStamina(bool),
    /// The player's focus kept full while on.
    InfiniteFocus(bool),
    /// The locked cars near the player unlocked while on, as the game's key cloner opens one.
    KeyCloner(bool),
    /// One of the title's nine vehicle cheats (0 to 8), in front of the player.
    Vehicle(u32),
    /// The vehicle model at this place in the game's list of them ([`Info::vehicles`] long), in front of the player.
    Model(u32),
    /// A vehicle model picked at random from that list.
    RandomVehicle,
    /// The health of the vehicle the player is in kept full while on.
    VehicleInvulnerable(bool),
    /// The health of the vehicle the player is in made full once.
    RepairVehicle,
    /// The time of day an hour on or back.
    HourForward,
    HourBack,
    /// The clock stopped or running.
    ClockPaused(bool),
    /// The next weather type of the title's table, kept until let go.
    WeatherNext,
    WeatherFree,
    /// The wanted level set to this (0 to 5).
    SetWanted(i32),
    /// The time of day set to this hour and minute.
    SetTime(i32, i32),
    /// The weather type at this place in the game's table ([`Info::weathers`]), kept until let go.
    Weather(usize),
    /// The weather kept as it is now.
    WeatherFreeze,
    /// Where the player stands, kept for [`Action::TeleportSaved`].
    SavePosition,
    /// The player put back where [`Action::SavePosition`] was asked (written for some frames).
    TeleportSaved,
    /// The player put this many metres ahead.
    TeleportForward(i32),
    /// Whether a changed gravity pulls on the player too.
    GravityOnPlayer(bool),
    /// Traffic given the game's fastest driving style while on.
    MadDrivers(bool),
    /// Cars kept sliding sideways while on.
    SlipperyCars(bool),
    /// The player put where the map's cursor was last (a marker placed puts the cursor on it).
    TeleportMap,
    /// The player put at this one of [`crate::trainer_addons::CHASE_SPOTS`].
    TeleportSpot(usize),
    /// The two full peds nearest the player made to fight each other (a test of the riot's call).
    Brawl,
    /// Everything the menu knows of the game, with every list and address, written to `trainer-report.txt`
    /// in the data folder.
    Report,
    /// The world's gravity set, in tenths of a metre a second squared, any size; below 0 it pulls up (98, the
    /// game's own, stops keeping it).
    Gravity(i32),
    /// Every bullet of the player's sets off an explosion of this type where it lands; below 0, none.
    ExplosiveRounds(i32),
    /// The driving boost's level, 0 for off (`crate::trainer_addons`).
    DriveBoost(i32),
    /// A change of clothes (a Trainer addon): what to do, and the item of [`Info::outfits`] it is for.
    Clothes(u32, u32),
    /// The player's cash on hand made this many dollars.
    SetCash(u64),
    /// The bank balance made this many dollars.
    SetBank(u64),
    /// The gun at this place in [`Info::guns`] bought from nowhere: the purchase a gun shop starts, made from
    /// The trainer's own data for a gun the shop sells ([`GIVE_OFFER`]) and run through a basket on the player's own
    /// purchase manager as the shop's script does, with [`PURCHASE_AS`] set so its grant is the gun asked for
    /// (a test, 2026-12-08). Nothing is charged for it ([`BUY_CHARGE`]). A gun the player owns already is not
    /// bought again; either way the game is then asked to carry it ([`PUT_IN_SLOT`]: a gun in a holster of its
    /// size, the second one's gun making way when both are full; anything else in the hand), and the
    /// loadout before is written to the log.
    GiveGun(u32),
}

/// Weather names the title's table may hold the hashes of, and how the menu shows them. A type whose
/// hash is none of these is shown by its number.
pub const WEATHER_NAMES: [(&str, &str); 30] = [
    ("EXTRASUNNY", "Extra sunny"),
    ("CLEAR", "Clear"),
    ("CLOUDS", "Clouds"),
    ("OVERCAST", "Overcast"),
    ("FOGGY", "Foggy"),
    ("RAIN", "Rain"),
    ("THUNDER", "Thunder"),
    ("SMOG", "Smog"),
    ("CLEARING", "Clearing"),
    ("NEUTRAL", "Neutral"),
    ("SNOW", "Snow"),
    ("BLIZZARD", "Blizzard"),
    ("SNOWLIGHT", "Light snow"),
    ("XMAS", "Christmas"),
    ("HALLOWEEN", "Halloween"),
    ("WINDY", "Windy"),
    ("SUNNY", "Sunny"),
    ("CLOUDY", "Cloudy"),
    ("PARTLY_CLOUDY", "Partly cloudy"),
    ("STORM", "Storm"),
    ("TROPICAL_STORM", "Tropical storm"),
    ("HURRICANE", "Hurricane"),
    ("DRIZZLE", "Drizzle"),
    ("LIGHT_RAIN", "Light rain"),
    ("HEAVY_RAIN", "Heavy rain"),
    ("SHOWERS", "Showers"),
    ("MIST", "Mist"),
    ("HAZE", "Haze"),
    ("HUMID", "Humid"),
    ("HEATWAVE", "Heatwave"),
];

/// How the menu shows the weather type at `index` whose name's hash is `hash`.
fn weather_name(hash: u32, index: usize) -> String {
    WEATHER_NAMES.iter().find(|(n, _)| joaat(n) == hash).map_or_else(|| format!("Type {}", index + 1), |(_, shown)| (*shown).to_owned())
}

/// Jenkins one-at-a-time of the lower-cased name: the title's hash of names.
pub fn joaat(name: &str) -> u32 {
    let mut h = 0u32;
    for c in name.to_ascii_lowercase().bytes() {
        h = h.wrapping_add(u32::from(c));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// What the menu shows of the game, read on the game's thread about twice a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub position: Option<[f32; 3]>,
    pub clock: Option<(i32, i32)>,
    pub weather: Option<String>,
    pub wanted: Option<i32>,
    /// The player's cash on hand and the bank balance, in dollars.
    pub cash: Option<u64>,
    pub bank: Option<u64>,
    /// The game's vehicles by name (empty when the game has none for one), once they were listed;
    /// [`Action::Model`] counts in this order.
    pub vehicles: Vec<String>,
    /// The place in [`Info::vehicles`] of the last vehicle spawned.
    pub last_vehicle: Option<usize>,
    /// The menu's group of each of [`Info::vehicles`], 255 for none.
    pub vehicle_groups: Vec<u8>,
    /// The game's weather types, in its order.
    pub weathers: Vec<String>,
    /// The game's weapons by name (empty when the game has none for one), once they were listed.
    pub weapons: Vec<String>,
    /// The guns by name from `weapon-types.txt`; [`Action::GiveGun`] counts in this order.
    pub guns: Vec<String>,
    /// What the menu reads of the game for whoever works on it, a line each (`what: value`).
    pub details: Vec<String>,
    /// The suits and outfits there are to wear; [`Action::Clothes`] counts in this order.
    pub outfits: Vec<String>,
}

/// The title's deferred call takes four words: what the function is given, the function, how its
/// argument is copied into the queue and how the copy is dropped.
#[repr(C)]
struct Closure {
    data: *mut u32,
    call: unsafe extern "win64" fn(*mut u32),
    copy: unsafe extern "win64" fn(*mut u32, *const u32),
    drop: unsafe extern "win64" fn(*mut u32),
}

/// The title's functions, each at the address its pattern gave.
struct Game {
    base: usize,
    size: usize,
    sites: Sites,
    cheats_update: unsafe extern "win64" fn(),
    defer: unsafe extern "win64" fn(u32, *const Closure),
}

static GAME: std::sync::OnceLock<Game> = std::sync::OnceLock::new();
static QUEUE: std::sync::Mutex<std::collections::VecDeque<Action>> = std::sync::Mutex::new(std::collections::VecDeque::new());
static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BROKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static INVULNERABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The player kept from harm for the fall of a teleport to the map: until when, and whether [`INVULNERABLE`]
/// was on before (it is put back as it was).
static FALL_GUARD: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
/// The player's health object while [`INVULNERABLE`], else 0.
static PLAYER_HEALTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Where the title's health update goes on after [`health_hook`] (0: not hooked), and its refill of one part.
static HEALTH_UPDATE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static HEALTH_REFILL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static NEVER_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static INFINITE_STAMINA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static INFINITE_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The console layer tells the title it can reach the internet: the menu does nothing (single player only).
static ONLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static TICKET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static INFO: std::sync::Mutex<Option<Info>> = std::sync::Mutex::new(None);
static SAVED: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);

const CHEAT_HEALTH: u32 = 2;
const CHEAT_VEHICLES: u32 = 7;

/// The models of the game's nine vehicle cheats (7 to 15), as their handlers ask for them.
const VEHICLE_MODELS: [u64; 9] = [
    0x1d27_91ce_e56c_976b,
    0x3b9b_283a_5603_d341,
    0x4e86_41a5_68ee_2d15,
    0x71c4_65a1_4056_5342,
    0xc39f_87f8_ecbd_a3fb,
    0x1d27_91ce_e56c_976b,
    0x76e8_a9ba_e0c0_7d92,
    0x53b4_cee6_bf57_a0ac,
    0x10d3_23d5_55ac_74db,
];

/// The game's functions a vehicle cheat uses to have its model loaded, on game_scarlett_master.exe
/// 1.0.2.1, with their first bytes (checked before use): a model's index by its name's hash, a request
/// that loads it (a handle), whether that request's model is loaded, and the request let go. A vehicle
/// cheat asks for its model and lets the request go at once when the model is not loaded yet, so on a
/// PC, where models stream in slower than on the console, it spawned nothing; the menu holds its own
/// request until the model is in and runs the cheat then.
const MODEL_LOOKUP: (usize, [u8; 7]) = (0x00b_f810, [0x56, 0x57, 0x55, 0x53, 0x48, 0x85, 0xc9]);
const MODEL_REQUEST: (usize, [u8; 9]) = (0x3b2_5440, [0x56, 0x48, 0x83, 0xec, 0x60, 0x89, 0x54, 0x24, 0x48]);
const MODEL_LOADED: (usize, [u8; 8]) = (0x51e_7ff0, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce]);
const MODEL_RELEASE: (usize, [u8; 8]) = (0x52d_56f0, [0x56, 0x48, 0x83, 0xec, 0x20, 0x0f, 0xb7, 0x01]);
/// The update every change of a health object ends in (it sums the parts and tells the title of a loss or a
/// death), the refill of one part (the loop of the title's own full heal) and a ped's health object, on
/// game_scarlett_master.exe 1.0.2.1, with their first bytes (checked before use). The update begins with
/// four pushes, five bytes: the length of the jump put over them.
const HEALTH_CHANGED: (usize, [u8; 9]) = (0x08d_c4a0, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x68]);
const HEALTH_PART: (usize, [u8; 9]) = (0x0d5_dd60, [0x48, 0x89, 0xc8, 0x8a, 0x49, 0x3f, 0x8a, 0x50, 0x3e]);
const HEALTH_OF: (usize, [u8; 9]) = (0x1a5_96c0, [0x56, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce]);
const HEALTH_PUSHES: usize = 5;
/// The game's full heal of a health object: every part refilled, then the update.
/// The game's use of ammo by a shot: it takes the rounds from the clip and from the ammo left, by a
/// `sub edx, edi` at each of `AMMO_SUBS`, which infinite ammo makes a two-byte nop.
const AMMO_USE: (usize, [u8; 9]) = (0xdf_a230, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce]);
const AMMO_SUBS: [usize; 2] = [0x46, 0x75];
const AMMO_SUB: [u8; 2] = [0x29, 0xfa];
const AMMO_KEEP: [u8; 2] = [0x66, 0x90];

const HEALTH_FULL: (usize, [u8; 9]) = (0x186_a7b0, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x48]);
/// The change of a health object by an amount: up fills its parts, down takes from them. Every loss of
/// health goes through it before the update; it begins with the same five bytes of pushes.
const HEALTH_DELTA: (usize, [u8; 9]) = (0x08d_c650, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x48]);
/// A health object's parts: how many, where, and the size of one; its current total.
const HEALTH_COUNT_AT: usize = 0x4;
const HEALTH_PARTS_AT: usize = 0x8;
const HEALTH_PART_SIZE: usize = 0x44;
const HEALTH_MOST_PARTS: u32 = 16;
const HEALTH_NOW_AT: usize = 0x40;

/// Never wanted, at the source: a player's wanted state (0xd01e10 by entity id) holds wanted points at +0x5f28,
/// and its level, the stars, at +0x5f2c is only ever worked out from them (0x9b1440, the one writer of the
/// level, which reads the points). Every raise of the points goes through this setter `(state, points)`, which
/// clamps them to 0 ..= the most (0x9af480) and stores them; the other two writers store 0 (the full clear and
/// the state's start). So the setter is replaced by [`points_hook`], which stores 0 while [`NEVER_WANTED`]:
/// the level worked out after it is 0, and no star is ever shown, instead of stars being cleared after they
/// came. Found 2026-12-02.
///
/// The setter whole: `push rsi; push rdi; sub rsp, 28h; mov esi, edx; mov rdi, rcx; call most; cmp esi, eax;
/// cmovl eax, esi; xor ecx, ecx; test esi, esi; cmovns ecx, eax; mov [rdi+5f28h], ecx; ...; ret`.
const WANTED_POINTS_SET: (usize, [u8; 29]) = (
    0x1ab_e650,
    [
        0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd6, 0x48, 0x89, 0xcf, 0xe8, 0x20, 0x0e, 0xef, 0xfe, 0x39, 0xc6,
        0x0f, 0x4c, 0xc6, 0x31, 0xc9, 0x85, 0xf6, 0x0f, 0x49, 0xc8, 0x89,
    ],
);
/// The most wanted points: `mov eax, [rip + ...]; ret`.
const WANTED_POINTS_MOST: (usize, [u8; 2]) = (0x9a_f480, [0x8b, 0x05]);
/// Stopping the points was not enough (tried 2026-12-02: the hook stopped 400 points three times and stars
/// showed all the same). A crime's points are also counted while it is pending, before they reach the state:
/// 0x2dbf2b0 adds the crime's points to the state's and asks for the level of the sum, and the title's other
/// users of a level (8 callers, the HUD's among them) ask the same function. So the function of a level by
/// points `(points) -> level` (0..=6: the highest `n` whose threshold, 0x9b1520 `(n)`, is at or under the
/// points) is replaced as well, by [`level_hook`], which answers 0 while [`NEVER_WANTED`]: every level the
/// title works out, the state's own (0x9b1440) and every projected one, is 0.
const WANTED_LEVEL_OF: (usize, [u8; 18]) =
    (0x9b_1490, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x89, 0xce, 0xb9, 0x06, 0x00, 0x00, 0x00, 0xbf, 0x06, 0x00, 0x00, 0x00]);
const WANTED_THRESHOLD: (usize, [u8; 5]) = (0x9b_1520, [0x48, 0x83, 0xec, 0x28, 0xe8]);
const WANTED_POINTS_AT: usize = 0x5f28;
/// Stars were never the whole of it (reported 2026-12-09: with never wanted on the stars stayed away and the
/// police still came). Every crime goes through one report `(crime, ...)`, which finds the offender by the
/// ped pool ticket at the crime's +0x100 and, when that ped has a wanted state, hands the crime to it
/// (0x2dc30c0): the state keeps the crime and the police answer it, whatever the level shown. And the title's
/// own clear of a wanted level (0x2367780, which the setter jumps to for level 0) is what calls the police
/// off, clears the state's crimes and does the same for the player's companions; with no star ever shown it
/// never ran. So while [`NEVER_WANTED`] the player's crimes are not reported ([`crime_hook`] gives the report
/// a crime with no offender, which it returns from at once), and the clear is run whenever the state or its
/// pursuit holds anything.
const CRIME_REPORT: (usize, [u8; 14]) =
    (0x1dd_72b0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x44, 0x8b, 0x81, 0x00, 0x01, 0x00, 0x00]);
/// The report's pushes and its `sub rsp`: whole instructions, the hook's jump goes over them.
const CRIME_PROLOGUE: usize = 7;
const CRIME_OFFENDER_AT: usize = 0x100;
const CRIME_TYPE_AT: usize = 0xc0;
/// A crime with no offender: the pool's "no ticket" where the offender's is.
static NO_CRIME: [u32; 0x48] = {
    let mut crime = [0u32; 0x48];
    crime[CRIME_OFFENDER_AT / 4] = 0x1_ffff;
    crime
};
/// The pursuit a wanted state keeps `(entity id, 0, 0) -> pointer or null`, as the title's setter of a wanted
/// level asks for it, and the points and the level it holds besides the state's own.
const PURSUIT_OF: (usize, [u8; 11]) = (0xe4_f330, [0x56, 0x53, 0x48, 0x83, 0xec, 0x28, 0x44, 0x89, 0xc3, 0x89, 0xd6]);
const PURSUIT_POINTS_AT: usize = 0xb1f0;
const PURSUIT_LEVEL_AT: usize = 0xb224;

/// A ped is made to fight another with the title's own "you are threatened by this ped" event (type 0x13,
/// constructor 0x57b7bb0 `(event, attacker, forced)`), posted to the ped the way the title posts one (0x57b7b60:
/// an event from the event pool, then 0x871790 `(ped id, event)`). The event's answer (0x5cc7d20) gives the ped
/// the combat task against the attacker in the mode the ped chooses (0x4230e0; a civilian may back off), or,
/// when the event is forced, in mode 3 (fight), reason 0x19. Found 2026-12-02.
///
/// What did not work before it: only starting combat (0xe5b7d0, or 0x26a26b0 which defers it) made the ped's
/// combat component, component 69, with its target set, but nobody fought and the component went within 7 s;
/// giving the combat task (0x1a79e30, wrapped by 0x1a79b50) in a script-command event (0x1391aa0, posted by
/// 0x1010140, with the marks and task record of the title's script commands, 0x1a5f680) had the peds flinch and
/// walk away: the task was cloned and dropped within a second, mode 3 set or not.
///
/// The event pool's allocation, none when the pool is full; its pool's global is the distance ending 0xc in.
const EVENT_NEW: (usize, [u8; 8]) = (0x87_1a00, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8b, 0x0d]);
const THREAT_EVENT: (usize, [u8; 12]) = (0x57b_7bb0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x44, 0x89, 0xc3, 0x48, 0x89]);
/// `(ped id, event)`: posts the event to the ped's intelligence component, which the ped must have, in a
/// message it takes from the message pool (in 0x8717f0, where it jumps; `int3` when that pool is full, so its
/// room is checked first; its global is the distance ending 0x11 bytes in).
const POST_EVENT: (usize, [u8; 8]) = (0x87_1790, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xd6]);
const MESSAGE_NEW: (usize, [u8; 13]) = (0x87_17f0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x49, 0x89, 0xc8, 0x48, 0x8b, 0x0d]);
const EVENT_POOL_GLOBAL_END: usize = 0xc;
const MESSAGE_POOL_GLOBAL_END: usize = 0x11;
/// The pools' free-list head (`0xfffffffe` for the event pool and `0x1fffe` for the message pool when empty),
/// and how many are taken (their capacity is at [`POOL_COUNT_AT`]).
const POOL_HEAD_AT: usize = 0x20;
const POOL_USED_AT: usize = 0x10;
const EVENT_POOL_EMPTY: u32 = 0xffff_fffe;
const MESSAGE_POOL_EMPTY: u32 = 0x1_fffe;
/// The threat event's third argument: fight, rather than the ped choosing.
const THREAT_FORCED: u8 = 1;
/// The intelligence component a ped's events are posted to (its getter 0x4fdf400).
const INTELLIGENCE_COMPONENT: usize = 26;

/// The title's functions that make a ped fight another (see [`THREAT_EVENT`]).
struct Fight {
    event_new: usize,
    message_new: usize,
    threat_event: unsafe extern "win64" fn(usize, usize, u8) -> usize,
    post_event: unsafe extern "win64" fn(u32, usize),
}

impl Fight {
    /// Has `ped` threatened by `attacker`, both entity records of the ped pool, so it fights it.
    ///
    /// # Safety
    /// On the title's thread, with two live peds that have the intelligence component, and room for an event
    /// and a message.
    unsafe fn give(&self, ped: usize, attacker: usize) {
        let Some(id) = read_u32(ped + ENTITY_ID_AT) else { return };
        // SAFETY: the order and arguments of the title's own 0x57b7b60, on its thread, with room in the pools
        // checked by the caller and the event checked here.
        unsafe {
            let event_new = std::mem::transmute::<usize, unsafe extern "win64" fn() -> usize>(self.event_new);
            let event = event_new();
            if event == 0 {
                return;
            }
            (self.threat_event)(event, attacker, THREAT_FORCED);
            tracing::info!(event = format_args!("{event:#x}"), ped = format_args!("{id:#x}"), "Trainer: brawl: threat event posted");
            (self.post_event)(id, event);
        }
    }
}
/// A `mov rcx, [ped pool]` of the title's (in its cheat that lowers the wanted level): the pool's global is the
/// distance in its last four bytes from its end.
const PED_POOL_REF: (usize, [u8; 3]) = (0x301_1c35, [0x48, 0x8b, 0x0d]);
/// The pool: its slots, the size of one, how many, each slot's flags and the mask a live slot's flags hold.
const POOL_STORAGE_AT: usize = 0x0;
const POOL_SIZE_AT: usize = 0x8;
const POOL_COUNT_AT: usize = 0xc;
const POOL_FLAGS_AT: usize = 0x28;
const POOL_MASK_AT: usize = 0x30;
/// The getter of a ped's combat component, whose code holds the component table's two globals: the number of
/// component types (`imul ecx, [rip + ..]`, its distance at 0x17) and the table (`mov rax, [rip + ..]`, at 0x1e).
/// A ped's row in the table holds a `u16` per component type, `0xffff` for none.
const COMBAT_GET: (usize, [u8; 23]) = (
    0x531_1f50,
    [0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d, 0x00, 0x00, 0x06, 0x00, 0x75, 0x3a, 0x81, 0xe1, 0xff, 0xff, 0x01, 0x00, 0x0f, 0xaf, 0x0d],
);
/// Bits 17 to 21 of an entity id are its kind; a ped's.
const KIND_MASK: u32 = 0x3e_0000;
const KIND_PED: u32 = 0x6_0000;
/// A component every full ped has and the crowd's light peds lack (seen on 66 of 66 full peds, 2026-12-02);
/// the light ones are left out of fights.
const FULL_PED_COMPONENT: usize = 11;
/// How far from the player a ped may be to be made to brawl.
const BRAWL_RANGE: f32 = 30.0;
/// How near a ped is (m) for a change of clothes asked for the nearby peds.
const CLOTHES_RANGE: f32 = 40.0;

/// The vehicle cheats' spawn: a model by its hash, in front of the player.
const VEHICLE_SPAWN: (usize, [u8; 8]) = (0x301_1d30, [0x56, 0x48, 0x81, 0xec, 0xe0, 0x07, 0x00, 0x00]);
/// A model's info by its index.
const MODEL_INFO: (usize, [u8; 12]) = (0x4e9_29d0, [0x81, 0xe1, 0xff, 0xff, 0x3f, 0x00, 0x81, 0xf9, 0xff, 0xff, 0x3f, 0x00]);
/// In [`MODEL_LOOKUP`]: `lea r10, [table]` at this offset, its distance in the next four bytes.
const MODEL_TABLE_LEA: usize = 0x20;
/// The table of models: a count of lists at 4, each list this long, with its count and its hashes.
const MODEL_LISTS_AT: usize = 0x4;
const MODEL_LIST_SIZE: usize = 0x58;
const MODEL_LIST_COUNT_AT: usize = 0xc;
const MODEL_LIST_HASHES_AT: usize = 0x10;
/// A model info's kind, in the low three bits of this byte; vehicles are 5 (327 of 48865 models on 1.0.2.1).
const MODEL_KIND_AT: usize = 0x99;
const VEHICLE_KIND: u8 = 5;
/// A vehicle's model info says what it is twice (found 2026-12-09 on 1.0.2.1, by sorting the 327 models on
/// each byte of their infos): a type at 0x1dc (0 on wheels, 1 plane, 2 quad, 5 helicopter, 7 motorbike,
/// 8 bicycle, 9 boat, 10 kayak, 12 and 13 trains), and at 0x120 the hash of a class that splits the ones on
/// wheels (119 cars, 16 pickups, 11 vans and so on; 0 for a trailer).
const MODEL_TYPE_AT: usize = 0x1dc;
const MODEL_CLASS_AT: usize = 0x120;
/// A vehicle's model info is 0x430 bytes of a block whose first eight, 0x78 before the info, point at its
/// record (its model's name as text at 0x138, its name's label at 0x1e0). The pointer at 0x3b8 of an info is
/// the next block's: names read through it were each the next model's, and a vehicle picked by name came as
/// the model before it (the user, 2026-12-09: Cargobob gave a Carbon RS, Crake a Coquette). The info's own
/// model is the one whose name hashes (joaat) to its 0x68; checked so on 326 of the 327.
const VEHICLE_BLOCK_BEFORE: usize = 0x78;
/// A vehicle the menu has no group for.
const NO_GROUP: u8 = 255;
/// The menu's group of each of [`VEHICLES`], in its order.
static VEHICLE_GROUPS: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

/// The menu's group of a vehicle by its model info, in the order of the menu's page of them: cars, pickups
/// and off-road, vans and campers, trucks and machinery, service and military, bikes and quads, boats,
/// aircraft, trains, trailers.
fn vehicle_group(info: usize) -> u8 {
    let (Some(kind), Some(class)) = (read_u32(info + MODEL_TYPE_AT), read_u32(info + MODEL_CLASS_AT)) else {
        return NO_GROUP;
    };
    match (kind, class) {
        (0, 0x0429_48dd | 0xc1cb_cc50) => 1,
        (0, 0xbb89_a6eb | 0x40ae_4073) => 2,
        (0, 0xc37a_7332 | 0x2ab5_ace6) => 3,
        (0, 0x39b7_9911 | 0x5308_ffd7) => 4,
        (0, 0 | 0x0677_2d36) => 9,
        (0, _) => 0,
        (2 | 7 | 8, _) => 5,
        (9 | 10, _) => 6,
        (1 | 5, _) => 7,
        (12 | 13, _) => 8,
        _ => NO_GROUP,
    }
}
/// Frames between tries at listing the vehicles while the list comes back empty.
const LIST_RETRY: u64 = 300;
static LISTED_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// Frames a vehicle's model is waited for (about ten seconds).
const VEHICLE_WAIT: u32 = 300;

/// What is spawned once a model is in: a vehicle cheat, or a model by its hash.
#[derive(Clone, Copy)]
enum Spawn {
    Cheat(u32),
    Model(u64),
}

/// A vehicle asked for whose model is loading: what to spawn, the request's handle, frames left.
static LOADING: std::sync::Mutex<Option<(Spawn, [u8; 16], u32)>> = std::sync::Mutex::new(None);
/// The game's vehicle models by hash and their names, by name, listed once.
static VEHICLES: std::sync::Mutex<Vec<(u64, String)>> = std::sync::Mutex::new(Vec::new());
/// The game's text of a label's hash, or null: `(hash, 0)`; how the game shows a line of its own.
const TEXT_LOOKUP: (usize, [u8; 9]) = (0x10f_bf80, [0x48, 0x83, 0xec, 0x28, 0x41, 0x89, 0xd0, 0x89, 0xca]);
/// Vehicles whose model info is searched for where their name's label is.
const NAME_SAMPLE: usize = 24;
/// How far into a model info, and into what it points at, a name's label is looked for.
const NAME_SEARCH: usize = 0x400;
const NAME_SEARCH_THROUGH: usize = 0x200;
/// Weapons. The game defines them in data, not code (of the weapons' name hashes only `WEAPON_UNARMED`'s
/// is in its code), so the list is read from the game's store of definitions, as found 2026-12-07 on
/// 1.0.2.1: `(0) -> store` gives it; its packs (an array at 0x58, how many a `u16` at 0x60, 0xf8 bytes each)
/// each hold, while loaded (byte 0xf1 is 1), a sorted array of `(name hash, offset)` pairs at 0x28 (how many
/// at 0x1c), the definition being at the pack's base (0x10) plus the offset. Which of them are weapons the
/// game's own lookup says, `(store, hash, kind) -> definition or null`, of kind 0x17 (its weapon info getter,
/// 0x243bf90, asks it so).
const DEFINITIONS: (usize, [u8; 6]) = (0x4dd_b100, [0x48, 0x63, 0xc1, 0x48, 0x8d, 0x15]);
const DEFINITION_OF: (usize, [u8; 10]) = (0x4e7_e0f0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x45, 0x31, 0xc9]);
const STORE_PACKS_AT: usize = 0x58;
const STORE_PACK_COUNT_AT: usize = 0x60;
const PACK_SIZE: usize = 0xf8;
const PACK_LOADED_AT: usize = 0xf1;
const PACK_COUNT_AT: usize = 0x1c;
const PACK_ENTRIES_AT: usize = 0x28;
const WEAPON_KIND: u32 = 0x17;
/// Fists, which every ped has: left out of the list.
const UNARMED: u32 = 0xa271_9263;
/// Weapon names by hash, from `weapon-names.txt` in the data folder (`LARP_DATA_DIR`), one `0xHASH Name`
/// a line. The definitions keep no label, and the names are the game's text, so they live beside the game's
/// data, never in this tree; the file was read from the running game's item catalogue (records of vtable
/// rva 0x63e5b30: text key at +8, weapon hash at +0xc), 2026-12-08.
fn known_weapons() -> Vec<(u32, String)> {
    let Some(dir) = std::env::var_os("LARP_DATA_DIR") else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(std::path::Path::new(&dir).join("weapon-names.txt")) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let (hash, name) = line.trim().split_once(' ')?;
            let hash = u32::from_str_radix(hash.strip_prefix("0x")?, 16).ok()?;
            Some((hash, name.trim().to_owned()))
        })
        .collect()
}
/// Guns by item type, from `weapon-types.txt` in the data folder (`LARP_DATA_DIR`), one `0xTYPE 0xHASH Name`
/// a line, read once. A weapon item record's type at `+0x28` is its catalogue record's text key, so the file
/// was made from the same catalogue scan as `weapon-names.txt`, kept to the item definitions of the weapon
/// category (0xe68a4a98), 2026-12-08. Fists are left out.
fn known_gun_types() -> &'static [(u32, String)] {
    static GUNS: std::sync::OnceLock<Vec<(u32, String)>> = std::sync::OnceLock::new();
    GUNS.get_or_init(|| {
        let Some(dir) = std::env::var_os("LARP_DATA_DIR") else { return Vec::new() };
        let Ok(text) = std::fs::read_to_string(std::path::Path::new(&dir).join("weapon-types.txt")) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| {
                let mut words = line.trim().splitn(3, ' ');
                let kind = u32::from_str_radix(words.next()?.strip_prefix("0x")?, 16).ok()?;
                let hash = u32::from_str_radix(words.next()?.strip_prefix("0x")?, 16).ok()?;
                (hash != UNARMED).then(|| (kind, words.next().unwrap_or("").trim().to_owned()))
            })
            .collect()
    })
}
/// The game's gift of a weapon to a ped, `(ped, weapon hash, 0, 0)` as its weapon pickups call it (0x749fbd):
/// a message to the ped's inventory, which takes it at its next update.
const GIVE_WEAPON: (usize, [u8; 13]) = (0x246_d950, [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x60, 0x48, 0x85, 0xc9]);
/// The game's weapons by hash and their names, by name, listed once.
static WEAPONS: std::sync::Mutex<Vec<(u64, String)>> = std::sync::Mutex::new(Vec::new());
static WEAPONS_LISTED_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
/// Gravity, as found 2026-12-08 on 1.0.2.1. The game's setter takes a vector (`(&[f32; 4])`, 16-byte aligned):
/// it keeps its length, the strength, in [`GRAVITY_AT`] (9.8 in the image) and its direction, then hands both
/// to the physics, whose update of the gravity scale (strength / 9.8) also walks the live objects. Its default is
/// `(0, 0, -9.8)`, z up; a strength of 0 is taken (the scale then becomes a tiny number, not 0). The game sets it
/// again where it loads the world, so the strength asked for is kept: put back when it differs.
const GRAVITY_SET: (usize, [u8; 8]) = (0x59b_2640, [0xc5, 0xf8, 0x28, 0x01, 0xc5, 0xe8, 0x57, 0xd2]);
/// The script command that adds an explosion (`(call)`, the call's `+0` pointing at its arguments and its
/// `+0x10` count not below 0): it takes the explosions' lock, builds the request with 0x1c58060 and hands it
/// to 0x1c581a0, the same way as every explosion of the game (a grenade's included), then lets the lock go.
/// The arguments, eight bytes apart: the position (three floats), the type, the damage scale, audible,
/// invisible, the camera's shake. Found 2026-12-08 from the grenade's blast back to the 32 explosion slots at
/// 0x7645500, the function that fills them (0x2518fe0) and its 21 callers, one of them this command's 0x593be00.
const ADD_EXPLOSION: (usize, [u8; 10]) = (0x3c0_4930, [0x56, 0x57, 0x48, 0x83, 0xec, 0x48, 0x83, 0x79, 0x10, 0x00]);
/// The title's explosions: 32 pointers, an object each (its type at `+0`, its position at `+0x60`).
const EXPLOSION_SLOTS: usize = 0x764_5500;
const EXPLOSION_SLOTS_COUNT: usize = 32;
/// The player's position in the world's own frame, a copy the title keeps beside its globals. An entity's
/// The game's copy of where the player is in the world: what [`place`] gives for its ped (a grenade thrown at
/// (-10, 0) in its cell blew up at (-900, 3840), 2026-12-08; explosions take places in the world).
const PLAYER_WORLD_AT: usize = 0x744_6540;
/// The game's record of where a bullet landed, `(hit, shooter)`: the hit's first 16 bytes are the place, in
/// the world's own frame, and its `+0x20` the handle of what it hit; the shooter is the ped that fired (the
/// player's own for the player's shots). It appends them to a list the frame clears (place 0x7641430,
/// shooter 0x7643450, 256 at most). Found 2026-12-08 by watching the image for places that change only when a
/// shot lands (on the ground, a tree), then what writes the list; this is its one call, from the bullets'
/// update 0x2516c90, which tests each bullet's path and records every hit of it that struck something.
/// The function's own first bytes read a global by `rip`, so the call is hooked rather than its entry.
const IMPACT_RECORD_CALL: usize = 0x251_8e28;
const IMPACT_RECORD: usize = 0x1f8_2e00;
/// Money is item stacks (2026-12-08, found by scanning for the amount shown and written once to check: the
/// HUD and the shop both took it; the tree they are in read 2026-12-10). An item is `{vtable, the items in
/// it, u16 how many, u16 room, u32, count u64, key {1 << 63, id}, the item it is in, type info, type hash
/// u32}`. The save's root item holds each character and the purses they share; a purse holds pockets and a
/// pocket holds the stacks. Cash on hand is the cash in the purses of the player's character. The bank is
/// the two types below in the root's purses, counted together: a stack of 320,995 of the first and 666 of
/// the second, 1,500,000 in all but one, were $998,820,995 on the HUD.
const CASH_TYPE: u32 = 0xf824_8dc6;
const BANK_TYPES: [u32; 2] = [0x9e5f_7b71, 0x33af_f5cf];
const PURSE_TYPE: u32 = 0xc83a_e766;
const STACK_KEY_HIGH: u64 = 1 << 63;
const ITEM_KIDS_AT: usize = 8;
const ITEM_COUNT_AT: usize = 0x18;
const ITEM_KEY_AT: usize = 0x20;
const ITEM_IN_AT: usize = 0x30;
const ITEM_TYPE_AT: usize = 0x40;
/// The most money [`Action::SetCash`] and [`Action::SetBank`] leave.
const MONEY_MOST: u64 = 999_999_999;

/// An item's type and the items in it: nothing for what is not an item.
#[cfg(windows)]
fn item(at: usize) -> Option<(u32, Vec<usize>)> {
    if read_u64(at + ITEM_KEY_AT)? != STACK_KEY_HIGH {
        return None;
    }
    let kind = read_u32(at + ITEM_TYPE_AT)?;
    let many = read_u32(at + ITEM_KIDS_AT + 8)? as usize & 0xffff;
    let mut bytes = vec![0u8; 8 * many];
    if many > 0 && !read(read_u64(at + ITEM_KIDS_AT)? as usize, &mut bytes) {
        return None;
    }
    Some((kind, bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default()) as usize).collect()))
}

/// Where the counts of the stacks of these types are, in the purses of `owner`.
#[cfg(windows)]
fn purse_stacks(owner: usize, kinds: &[u32]) -> Vec<usize> {
    let inside = |at| item(at).map(|(_, items)| items).unwrap_or_default();
    let mut found = Vec::new();
    for purse in inside(owner) {
        let Some((PURSE_TYPE, pockets)) = item(purse) else { continue };
        for pocket in pockets {
            for stack in inside(pocket) {
                if item(stack).is_some_and(|(kind, _)| kinds.contains(&kind)) {
                    found.push(stack + ITEM_COUNT_AT);
                }
            }
        }
    }
    found
}

/// The stacks at `counts` made to hold `want` dollars between them, and what they hold after. Each keeps a
/// dollar at least (a stack of none was never seen); those after the first keep what they have while it
/// fits, and the first takes the rest.
#[cfg(windows)]
fn set_money(counts: &[usize], want: u64) -> u64 {
    let many = counts.len() as u64;
    let want = want.min(MONEY_MOST).max(many);
    let mut spare = want - many;
    for (i, &at) in counts.iter().enumerate().rev() {
        let keep = if i == 0 { spare } else { read_u64(at).unwrap_or(1).saturating_sub(1).min(spare) };
        spare -= keep;
        // SAFETY: the count of a money stack of the game's, found by its key and type just now: a plain u64,
        // written on the game's own thread.
        unsafe { (at as *mut u64).write(1 + keep) };
    }
    want
}

/// What the stacks at `counts` hold together: nothing when there are none.
#[cfg(windows)]
fn money_held(counts: &[usize]) -> Option<u64> {
    (!counts.is_empty()).then(|| counts.iter().filter_map(|&at| read_u64(at)).sum())
}

/// The explosion type [`Action::ExplosiveRounds`] sets off where the player's bullets land; below 0, none.
static EXPLOSIVE_ROUNDS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
/// Where the player's bullets landed since the title's thread last ran our work.
static IMPACTS: std::sync::Mutex<Vec<[f32; 3]>> = std::sync::Mutex::new(Vec::new());
/// Landings kept between two runs of our work at most (a shotgun's pellets, a fast gun's frame).
const IMPACTS_KEPT: usize = 16;
/// Explosions set off a frame at most, and how near two landings may be (metres) before they share one.
const ROUNDS_A_FRAME: usize = 4;
const ROUNDS_APART: f32 = 1.5;

/// The arguments of [`ADD_EXPLOSION`], as a script passes them.
#[repr(C, align(16))]
struct ExplosionArgs {
    at: [f32; 4],
    kind: i64,
    damage_scale: f32,
    _pad0: u32,
    audible: i64,
    invisible: i64,
    shake: f32,
    _pad1: u32,
}

/// What a script command is called with: where its arguments are, and their count.
#[repr(C)]
struct CommandCall {
    args: *const ExplosionArgs,
    result: usize,
    count: i32,
    _rest: [u32; 13],
}
const GRAVITY_AT: usize = 0x6dd_5d7c;
/// The direction the setter keeps beside the strength (a unit vector; z is -1 for the game's own).
const GRAVITY_DIRECTION_AT: usize = 0x909_0750;
/// The game's own strength, in tenths.
const GRAVITY_NORMAL: i32 = 98;
/// The strength kept, in tenths (below 0, pulling up); `i32::MIN`, none (the game's own).
static GRAVITY_KEPT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(i32::MIN);

/// A vector as the game's SIMD code reads it.
#[repr(C, align(16))]
struct Vector([f32; 4]);

/// The game's own teleport of a ped, function 76 of a ped's table: `(ped, place in the world, heading, eight
/// flags)`. Called as the game calls it at 0x1ffba5d (flags 0 1 0 1 0 1 1 1), with the -10 its caller at
/// 0x1e18d90 passes for no heading (outside -pi..2 pi the ped is not turned). It moves the ped and all that
/// keeps the ped's place beside the ped. Floats written into the ped alone held for a few frames and then the
/// player was back where it had stood, 1 km and 3.8 km away alike (the user's teleports, 2026-12-09).
const PED_TELEPORT: (usize, [u8; 15]) = (0x1ca_ad40, [0x48, 0x83, 0xec, 0x58, 0xc5, 0xf8, 0x28, 0x02, 0x8a, 0x84, 0x24, 0x80, 0x00, 0x00, 0x00]);
const PED_TELEPORT_SLOT: usize = 76 * 8;
const NO_HEADING: f32 = -10.0;
/// The game's height of the ground under a place, `(x, y) -> z`: a probe from 1200 m down to -1200 m, which
/// its placing of a ped at coordinates asks (0x1e18bf4) when it is given no height. 20 when nothing is hit,
/// as where the place is not loaded.
const GROUND_HEIGHT: (usize, [u8; 12]) = (0xfd_ba70, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x08, 0x0e, 0x00, 0x00]);
const NO_GROUND: f32 = 20.0;
/// The game's setter of a driver's driving style (`(the driver's style part, number, force)`), which copies
/// the style of that number over the driver's; see `trainer_addons`.
const STYLE_SET: (usize, [u8; 17]) =
    (0x8a_3bd0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0x89, 0xd1, 0x44, 0x89, 0xc3, 0x89, 0xd7]);
/// How far above the ground it stands on a ped's place is (m).
const PED_STANDS: f32 = 1.0;

/// The game's setter of a vehicle's lock (`(lock component, state, 0, 0)`), as its key cloner calls it with 1
/// on a car it opened; see `trainer_addons`.
const LOCK_SET: (usize, [u8; 19]) = (
    0xfc_5030,
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x83, 0xfa, 0x14],
);
/// The game's repair of a vehicle (`(vehicle)`: its damage component, then the rest), the lookup of a vehicle's
/// component 0x12 (`(id) -> component or null`) and the reset of one of that component's parts, as its heal cheat
/// (0x30119e0) calls them on the player's vehicle, found 2026-12-08.
const VEHICLE_REPAIR: (usize, [u8; 14]) = (0x1d1_b1c0, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0x8b, 0x89, 0x9c, 0x00, 0x00, 0x00]);
const VEHICLE_PARTS_OF: (usize, [u8; 12]) = (0x505_72a0, [0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d, 0x00, 0x00, 0x04, 0x00]);
const VEHICLE_PART_RESET: (usize, [u8; 4]) = (0x3d2_e580, [0xc5, 0xfa, 0x10, 0x09]);
const VEHICLE_PARTS_COUNT_AT: usize = 0xc4;
const VEHICLE_PARTS_AT: usize = 0xc8;
const VEHICLE_PART_SIZE: usize = 0x14;
const VEHICLE_MOST_PARTS: u32 = 64;
/// Frames between repairs of an indestructible vehicle.
const VEHICLE_KEEP_EVERY: u64 = 5;

/// Every [`Site`], in its order.
const ALL_SITES: [Site; SITES] = [
    Site::HookCall,
    Site::CheatsUpdate,
    Site::Defer,
    Site::CheatDispatch,
    Site::CheatTable,
    Site::PlayerPed,
    Site::WantedSet,
    Site::WantedGet,
    Site::WantedLevelAt,
    Site::ClockSet,
    Site::ClockTime,
    Site::ClockPaused,
    Site::WeatherForce,
    Site::WeatherClear,
    Site::Weather,
    Site::WeatherPrev,
    Site::WeatherNext,
    Site::WeatherForced,
    Site::WeatherTypes,
    Site::PlayerVehicle,
];

/// A health object as the details show it: its total, how many parts, and whether it looks whole.
fn health_text(health: usize) -> String {
    let total = read_u32(health + HEALTH_NOW_AT).map(f32::from_bits);
    let parts = read_u32(health + HEALTH_COUNT_AT);
    match (total, parts) {
        (Some(t), Some(p)) => format!("{t:.1} in {p} parts{}", if health_looks_whole(health) { "" } else { ", does not look whole" }),
        _ => "unreadable".into(),
    }
}

/// Whether a health object looks like one: a few parts, a part picked among them, and the parts where they
/// say they are. The game's own heal follows these without a check.
fn health_looks_whole(health: usize) -> bool {
    let (Some(count), Some(parts)) = (read_u32(health + HEALTH_COUNT_AT), read_u64(health + HEALTH_PARTS_AT)) else { return false };
    let mut picked = [0u8; 1];
    if count == 0 || count > HEALTH_MOST_PARTS || !read(health + 0x44, &mut picked) || u32::from(picked[0]) > count {
        return false;
    }
    let mut all = vec![0u8; count as usize * HEALTH_PART_SIZE];
    (0x10000..0x7fff_ffff_0000).contains(&parts) && read(parts as usize, &mut all)
}

/// A line of the trainer's own log, `trainer.log` in the data folder (`LARP_DATA_DIR`), which is outside the
/// repository: the console keeps only the layer's summary lines, so what the menu did is kept here.
pub(crate) fn jot(line: std::fmt::Arguments) {
    use std::io::Write;
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let Some(dir) = std::env::var_os("LARP_DATA_DIR") else { return };
    let start = START.get_or_init(std::time::Instant::now);
    let path = std::path::Path::new(&dir).join("trainer.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{:>8.1}s {line}", start.elapsed().as_secs_f32());
    }
}

/// The model of the last vehicle spawned, 0 for none.
static LAST_MODEL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The weather types' hashes were logged.
static WEATHERS_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static VEHICLE_INVULNERABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The health object of the vehicle the player is in while [`VEHICLE_INVULNERABLE`], else 0.
static VEHICLE_HEALTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Where the title's change of health goes on after [`damage_hook`] (0: not hooked).
static HEALTH_CHANGE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The image's base, for logging where in it a call came from.
static BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The title's most wanted points (see [`WANTED_POINTS_MOST`]) once [`points_hook`] replaces the setter, else 0.
static WANTED_MOST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The title's threshold of a level (see [`WANTED_THRESHOLD`]) once [`level_hook`] replaces its level function.
static WANTED_THRESHOLDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The player's crimes [`crime_hook`] kept from being reported.
static CRIMES_STOPPED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Levels over 0 seen while never wanted, which the hooks should have made impossible, that were logged.
static WANTED_SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Losses of the player's health logged since Invulnerable was turned on.
static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The player's ped and health object last seen while Invulnerable, to log a change of either.
static SEEN: std::sync::Mutex<(usize, usize)> = std::sync::Mutex::new((0, 0));

/// Bytes of our own process, read through the system, which fails instead of faulting.
#[cfg(windows)]
fn read(address: usize, out: &mut [u8]) -> bool {
    let mut got = 0usize;
    // SAFETY: a read of our own process into a buffer of that size.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            address as *const _,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut got,
        )
    } != 0;
    ok && got == out.len()
}

#[cfg(windows)]
fn read_u32(address: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read(address, &mut b).then(|| u32::from_le_bytes(b))
}

#[cfg(windows)]
fn read_u64(address: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    read(address, &mut b).then(|| u64::from_le_bytes(b))
}

#[cfg(windows)]
impl Game {
    fn at(&self, site: Site) -> Option<usize> {
        self.sites.get(site).map(|rva| self.base + rva)
    }

    /// The player's ped, when there is one.
    fn ped(&self) -> Option<usize> {
        let ped = read_u64(self.at(Site::PlayerPed)?)? as usize;
        (ped > 0x10000).then_some(ped)
    }

    /// Where the player's stamina is and the most it holds, when both read as a meter does.
    fn stamina(&self) -> Option<(usize, f32)> {
        let part = component(self.base, read_u32(self.ped()? + 0x9c)?, STAMINA_COMPONENT)?;
        let most = read_u32(part + STAMINA_MOST_AT).map(f32::from_bits)?;
        let now = read_u32(part + STAMINA_AT).map(f32::from_bits)?;
        (most > 1.0 && most < 10_000.0 && now >= 0.0 && now <= most).then_some((part + STAMINA_AT, most))
    }

    /// Where the player's focus is and the most it holds, when the meter reads as one.
    fn focus(&self) -> Option<(usize, f32)> {
        let part = component(self.base, read_u32(self.ped()? + 0x9c)?, FOCUS_COMPONENT)?;
        let meter = read_u64(part + FOCUS_METER_AT)? as usize;
        if meter < 0x10000 || read_u64(meter + FOCUS_SELF_AT)? as usize != meter {
            return None;
        }
        let most = read_u32(meter + FOCUS_MOST_AT).map(f32::from_bits)?;
        let now = read_u32(meter + FOCUS_AT).map(f32::from_bits)?;
        (most > 1.0 && most < 10_000.0 && now >= 0.0 && now <= most).then_some((meter + FOCUS_AT, most))
    }

    /// Hour, minute, second.
    /// Where the counts of the player's cash stacks are, and of the bank's.
    fn money(&self) -> (Vec<usize>, Vec<usize>) {
        let owners = || {
            let items = component(self.base, read_u32(self.ped()? + 0x9c)?, ITEMS_COMPONENT)?;
            let manager = read_u64(items + 0x18)? as usize;
            if read_u64(manager)? as usize != self.base + MANAGER_VTABLE {
                return None;
            }
            // What the player buys goes into an item of their character's, and the character is in the root.
            let mut character = read_u64(manager + MANAGER_CONTAINER_AT)? as usize;
            let mut root = read_u64(character + ITEM_IN_AT)? as usize;
            for _ in 0..8 {
                match read_u64(root + ITEM_IN_AT)? as usize {
                    0 => return Some((character, root)),
                    above => (character, root) = (root, above),
                }
            }
            None
        };
        match owners() {
            Some((character, root)) => (purse_stacks(character, &[CASH_TYPE]), purse_stacks(root, &BANK_TYPES)),
            None => Default::default(),
        }
    }

    fn clock(&self) -> Option<(i32, i32, i32)> {
        let at = self.at(Site::ClockTime)?;
        let n = |i: usize| read_u32(at + i * 4).map(|v| v as i32);
        let (h, m, s) = (n(0)?, n(1)?, n(2)?);
        ((0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&s)).then_some((h, m, s))
    }

    /// Three floats at `address`, when they are a place in a world.
    fn vector(address: usize) -> Option<[f32; 3]> {
        let v = [0, 1, 2].map(|i| read_u32(address + i * 4).map(f32::from_bits));
        let v = [v[0]?, v[1]?, v[2]?];
        v.iter().all(|c| c.is_finite() && c.abs() < 1.0e6).then_some(v)
    }

    /// The global a `rip`-relative instruction at `at` names: its distance is the four bytes before `next`
    /// bytes into it.
    fn global(at: usize, next: usize) -> Option<usize> {
        let distance = read_u32(at + next - 4)? as i32;
        Some((at + next).wrapping_add_signed(distance as isize))
    }

    /// The live slots of the title's ped pool (the player's among them).
    fn peds(&self) -> Option<Vec<usize>> {
        let reference = self.function(PED_POOL_REF)?;
        let pool = read_u64(Self::global(reference, 7)?)? as usize;
        let storage = read_u64(pool + POOL_STORAGE_AT)? as usize;
        let size = read_u32(pool + POOL_SIZE_AT)? as usize;
        let count = read_u32(pool + POOL_COUNT_AT)? as usize;
        let flags = read_u64(pool + POOL_FLAGS_AT)? as usize;
        let mask = read_u32(pool + POOL_MASK_AT)?;
        if storage < 0x10000 || flags < 0x10000 || !(0x40..=0x1000).contains(&size) || count == 0 || count > 0x4000 {
            return None;
        }
        let mut all = vec![0u8; count * 4];
        if !read(flags, &mut all) {
            return None;
        }
        Some(
            all.chunks_exact(4)
                .enumerate()
                .filter(|(_, f)| !u32::from_le_bytes([f[0], f[1], f[2], f[3]]) & mask == 0)
                .map(|(i, _)| storage + i * size)
                .collect(),
        )
    }

    /// Whether the entity of `id` has component `component`, read from the title's component table.
    fn has_component(&self, id: u32, component: usize) -> Option<bool> {
        let getter = self.function(COMBAT_GET)?;
        let types = read_u32(Self::global(getter, 0x1b)?)? as usize;
        let table = read_u64(Self::global(getter, 0x22)?)? as usize;
        if component >= types || types > 0x400 || table < 0x10000 {
            return None;
        }
        let slot = (id & 0x1ffff) as usize;
        let mut there = [0u8; 2];
        read(table + 2 * (slot * types + component), &mut there).then(|| u16::from_le_bytes(there) != 0xffff)
    }

    /// The two full peds nearest the player, within [`BRAWL_RANGE`], made to fight each other with the
    /// title's own threat event (see [`THREAT_EVENT`]).
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn brawl(&self) -> Result<String, String> {
        let player = self.ped().ok_or("no player yet")?;
        let here = self.position().ok_or("no player yet")?;
        let mut near: Vec<(f32, usize)> = self
            .peds()
            .ok_or("the peds do not read yet")?
            .into_iter()
            .filter(|&p| p != player)
            .filter(|&p| {
                read_u32(p + ENTITY_ID_AT).is_some_and(|id| {
                    id & KIND_MASK == KIND_PED
                        && self.has_component(id, FULL_PED_COMPONENT) == Some(true)
                        && self.has_component(id, INTELLIGENCE_COMPONENT) == Some(true)
                })
            })
            .filter_map(|p| {
                let at = place(p)?;
                let d = ((at[0] - here[0]).powi(2) + (at[1] - here[1]).powi(2) + (at[2] - here[2]).powi(2)).sqrt();
                (d <= BRAWL_RANGE).then_some((d, p))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let [(da, a), (db, b), ..] = near[..] else {
            return Err(format!("fewer than two full peds within {BRAWL_RANGE:.0} m"));
        };
        let fight = self.fight().ok_or("not found in this game build")?;
        // An event and a message for each of the two.
        if !(Self::room(fight.event_new, EVENT_POOL_GLOBAL_END, EVENT_POOL_EMPTY, 2)
            && Self::room(fight.message_new, MESSAGE_POOL_GLOBAL_END, MESSAGE_POOL_EMPTY, 2))
        {
            return Err("the title's event pool is full".into());
        }
        // SAFETY: two live full peds of the pool with the intelligence component, on the title's thread, with
        // room in both pools.
        unsafe {
            fight.give(a, b);
            fight.give(b, a);
        }
        tracing::info!(a = format_args!("{a:#x}"), b = format_args!("{b:#x}"), da, db, "Trainer: brawl");
        Ok(format!("two peds brawl ({da:.0} m and {db:.0} m away)"))
    }

    /// The title's functions that make a ped fight another, all found or none.
    fn fight(&self) -> Option<Fight> {
        let event_new = self.function(EVENT_NEW)?;
        let message_new = self.function(MESSAGE_NEW)?;
        let threat_event = self.function(THREAT_EVENT)?;
        let post_event = self.function(POST_EVENT)?;
        // SAFETY: each the address of the title's function, its first bytes checked, with the type of its use
        // in the title's own 0x57b7b60.
        unsafe {
            Some(Fight {
                event_new,
                message_new,
                threat_event: std::mem::transmute::<usize, unsafe extern "win64" fn(usize, usize, u8) -> usize>(threat_event),
                post_event: std::mem::transmute::<usize, unsafe extern "win64" fn(u32, usize)>(post_event),
            })
        }
    }

    /// Whether the pool the allocation at `new` takes from has `wanted` free entries.
    fn room(new: usize, global_end: usize, empty: u32, wanted: u32) -> bool {
        let Some(pool) = Self::global(new, global_end).and_then(read_u64).map(|p| p as usize) else {
            return false;
        };
        let (Some(head), Some(capacity), Some(used)) =
            (read_u32(pool + POOL_HEAD_AT), read_u32(pool + POOL_COUNT_AT), read_u32(pool + POOL_USED_AT))
        else {
            return false;
        };
        pool >= 0x10000 && head != empty && capacity <= 0x10_0000 && used <= capacity && capacity - used >= wanted
    }

    fn position(&self) -> Option<[f32; 3]> {
        place(self.ped()?)
    }

    /// The player's ped moved to `to` in the world by the game's own teleport of a ped.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn teleport(&self, to: [f32; 3]) -> Result<(), String> {
        let ped = self.ped().ok_or("no player yet")?;
        if self.at(Site::PlayerVehicle).and_then(read_u64).is_some_and(|v| v > 0x10000) {
            return Err("get out of the vehicle first".into());
        }
        let teleport = self.function(PED_TELEPORT).ok_or("not found in this game build")?;
        let own = read_u64(ped).and_then(|table| read_u64(table as usize + PED_TELEPORT_SLOT));
        if own != Some(teleport as u64) {
            return Err("the player's ped is not the kind expected".into());
        }
        let place = Vector([to[0], to[1], to[2], 0.0]);
        // SAFETY: the game's own function, checked by its first bytes and found in the ped's own table.
        let teleport: unsafe extern "win64" fn(usize, *const Vector, f32, u8, u8, u8, u8, u8, u8, u8, u8) = unsafe { std::mem::transmute(teleport) };
        // SAFETY: called as the game calls it, on its thread, with its live ped.
        unsafe { teleport(ped, &place, NO_HEADING, 0, 1, 0, 1, 0, 1, 1, 1) };
        jot(format_args!("teleport: to {to:?}, now at {:?}", self.position()));
        Ok(())
    }

    /// The height of the ground under `(x, y)`, where the game finds any.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn ground(&self, x: f32, y: f32) -> Option<f32> {
        let find = self.function(GROUND_HEIGHT)?;
        // SAFETY: the game's own function, checked by its first bytes.
        let find: unsafe extern "win64" fn(f32, f32) -> f32 = unsafe { std::mem::transmute(find) };
        // SAFETY: called as the game calls it, on its thread.
        let z = unsafe { find(x, y) };
        (z.is_finite() && z != NO_GROUND && z.abs() < 1200.0).then_some(z)
    }

    /// The player put on the ground under `at` if the game finds it, or else held above it; whether it was found.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn land(&self, at: [f32; 3]) -> Result<bool, String> {
        // SAFETY: forwarded from this function's contract.
        let ground = unsafe { self.ground(at[0], at[1]) };
        jot(format_args!("teleport: ground {ground:?} under {at:?}"));
        let to = [at[0], at[1], ground.map_or(at[2], |ground| ground + PED_STANDS)];
        // SAFETY: forwarded from this function's contract.
        unsafe { self.teleport(to) }?;
        Ok(ground.is_some())
    }

    fn forward(&self) -> Option<[f32; 3]> {
        Self::vector(self.ped()? + ENTITY_FORWARD_AT)
    }

    /// The hashes of the weather types' names, in the title's order.
    fn weather_hashes(&self) -> Option<Vec<u32>> {
        let count = read_u32(self.at(Site::Weather)?)? as usize;
        let types = read_u64(self.at(Site::WeatherTypes)?)? as usize;
        if count == 0 || count > 256 || types < 0x10000 {
            return None;
        }
        (0..count).map(|i| read_u32(types + i * WEATHER_TYPE_STRIDE)).collect()
    }

    /// The weather type of index `index`, forced.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn force_weather(&self, index: u32) -> Result<String, String> {
        let force = self.at(Site::WeatherForce).ok_or("not found in this game build")?;
        // SAFETY: the address of the title's function, found by its pattern.
        let force: unsafe extern "win64" fn(u32, u32) = unsafe { std::mem::transmute(force) };
        // SAFETY: the title's own function, with a type index below its count and no flag.
        unsafe { force(index, 0) };
        Ok("weather set".into())
    }

    /// What the menu shows, read now.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn info(&self) -> Info {
        use std::sync::atomic::Ordering::Relaxed;
        let hashes = self.weather_hashes().unwrap_or_default();
        if !hashes.is_empty() && !WEATHERS_LOGGED.swap(true, Relaxed) {
            let list: Vec<String> = hashes.iter().map(|h| format!("{h:#010x}")).collect();
            tracing::info!(types = list.join(" "), "Trainer: weather types");
        }
        let weathers: Vec<String> = hashes.iter().enumerate().map(|(i, h)| weather_name(*h, i)).collect();
        let weather = self.at(Site::WeatherNext).and_then(read_u32).and_then(|next| weathers.get(next as usize).cloned());
        let last = LAST_MODEL.load(Relaxed);
        // SAFETY: forwarded from this function's contract.
        let vehicles = self.ped().map(|_| unsafe { self.vehicles() }).unwrap_or_default();
        // SAFETY: forwarded from this function's contract.
        let weapons = self.ped().map(|_| unsafe { self.weapons() }).unwrap_or_default();
        let (cash, bank) = self.money();
        Info {
            position: self.position(),
            cash: money_held(&cash),
            bank: money_held(&bank),
            clock: self.clock().map(|(h, m, _)| (h, m)),
            weather,
            // SAFETY: forwarded from this function's contract.
            wanted: self.ped().and_then(|ped| unsafe { self.wanted_level(ped) }),
            // SAFETY: forwarded from this function's contract.
            last_vehicle: vehicles.iter().position(|(h, _)| *h == last && last != 0),
            vehicles: vehicles.into_iter().map(|(_, name)| name).collect(),
            vehicle_groups: VEHICLE_GROUPS.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            weathers,
            weapons: weapons.into_iter().map(|(_, name)| name).collect(),
            guns: known_gun_types().iter().map(|(_, name)| name.clone()).collect(),
            // SAFETY: forwarded from this function's contract.
            details: unsafe { self.details() },
            outfits: self.ped().map(|_| crate::trainer_addons::clothes::names(self.base)).unwrap_or_default(),
        }
    }

    /// What the menu reads of the game for whoever works on it: addresses, ids, states and counts, a line
    /// each. Only reads, and only what is cheap; the game's functions it calls are lookups.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn details(&self) -> Vec<String> {
        use std::sync::atomic::Ordering::Relaxed;
        let on = |b: bool| if b { "on" } else { "off" };
        let mut d = Vec::new();
        d.push(format!("image base: {:#x}, {:#x} bytes", self.base, self.size));
        d.push(format!("frame: {}", FRAMES.load(Relaxed)));
        d.push(format!("places found: {} of {SITES}", self.sites.count()));
        d.extend(self.sites.missing.iter().map(|m| format!("place missing: {m}")));
        d.push(format!("last action: {}", LAST.lock().unwrap_or_else(|e| e.into_inner())));
        let here = self.position();
        match self.ped() {
            None => d.push("player ped: none yet".into()),
            Some(p) => {
                d.push(format!("player ped: {p:#x}"));
                if let Some(id) = read_u32(p + ENTITY_ID_AT) {
                    d.push(format!("player id: {id:#x}, kind {:#x}, slot {}", id & KIND_MASK, id & 0x1ffff));
                }
                if let Some(at) = here {
                    d.push(format!("player position: {:.1}, {:.1}, {:.1}", at[0], at[1], at[2]));
                }
                if let Some(f) = self.forward() {
                    d.push(format!("player facing: {:.0} degrees", f[1].atan2(f[0]).to_degrees()));
                }
                // SAFETY: forwarded from this function's contract.
                match unsafe { self.health_of(p) } {
                    Some(h) => d.push(format!("player health: {} (object {h:#x})", health_text(h))),
                    None => d.push("player health: none found".into()),
                }
                // SAFETY: forwarded from this function's contract.
                if let Some(state) = unsafe { self.wanted_state(p) } {
                    let points = read_u32(state + WANTED_POINTS_AT).map_or(-1, |v| v as i32);
                    let level = self.sites.get(Site::WantedLevelAt).and_then(|at| read_u32(state + at)).map_or(-1, |v| v as i32);
                    d.push(format!("wanted: level {level}, points {points} (state {state:#x})"));
                }
            }
        }
        match self.at(Site::PlayerVehicle).and_then(read_u64).filter(|v| *v > 0x10000) {
            None => d.push("player vehicle: none, on foot".into()),
            Some(v) => {
                let v = v as usize;
                let id = read_u32(v + ENTITY_ID_AT).map_or("unreadable".into(), |id| format!("{id:#x}, kind {:#x}", id & KIND_MASK));
                let at = place(v).map_or("none".into(), |a| format!("{:.1}, {:.1}, {:.1}", a[0], a[1], a[2]));
                d.push(format!("player vehicle: {v:#x}, id {id}, at {at}"));
            }
        }
        if let Some(peds) = self.peds() {
            d.push(format!("peds alive: {}", peds.len()));
            for (n, (dist, p)) in self.nearest(&peds, here, 5).into_iter().enumerate() {
                d.push(format!("ped near {}: {dist:.0} m, {}", n + 1, self.ped_text(p)));
            }
        }
        let counted = |list: &std::sync::Mutex<Vec<(u64, String)>>| {
            let l = list.lock().unwrap_or_else(|e| e.into_inner());
            (l.len(), l.iter().filter(|(_, n)| !n.is_empty()).count())
        };
        let (v, vn) = counted(&VEHICLES);
        let (w, wn) = counted(&WEAPONS);
        d.push(format!("vehicles listed: {v}, {vn} named; last spawned model {:#010x}", LAST_MODEL.load(Relaxed)));
        d.push(format!("weapons listed: {w}, {wn} named"));
        if let Some((count, next)) = self.weather() {
            let forced = self.at(Site::WeatherForced).and_then(read_u32).map_or(-1, |f| f as i32);
            d.push(format!("weather: type {next} of {count}, forced {forced}"));
        }
        if let Some((h, m, sec)) = self.clock() {
            d.push(format!("clock: {h:02}:{m:02}:{sec:02}"));
        }
        if let Some(g) = self.gravity() {
            let kept = GRAVITY_KEPT.load(Relaxed);
            let kept = if kept == i32::MIN { "the game's own".into() } else { format!("{:.1} kept", kept as f32 / 10.0) };
            d.push(format!("gravity: {g:.2} m/s2, {kept} (at {:#x})", self.base + GRAVITY_AT));
        }
        d.push(format!(
            "toggles: invulnerable {}, never wanted {}, indestructible vehicle {}",
            on(INVULNERABLE.load(Relaxed)),
            on(NEVER_WANTED.load(Relaxed)),
            on(VEHICLE_INVULNERABLE.load(Relaxed)),
        ));
        d.push(format!(
            "hooks: health {}, wanted {}, wanted levels kept off {}",
            on(HEALTH_UPDATE.load(Relaxed) != 0),
            on(WANTED_THRESHOLDS.load(Relaxed) != 0),
            BLOCKED.load(Relaxed),
        ));
        for (name, rva, there) in self.functions() {
            d.push(format!("function {name}: {} at {:#x} (image +{rva:#x})", if there { "found" } else { "changed or other build" }, self.base + rva));
        }
        for (n, site) in ALL_SITES.iter().enumerate() {
            let text = match (self.sites.get(*site), site) {
                (None, _) => "not found".into(),
                (Some(n), Site::WantedLevelAt) => format!("number {n:#x}"),
                (Some(rva), _) => format!("{:#x} (image +{rva:#x})", self.base + rva),
            };
            d.push(format!("place {n} {site:?}: {text}"));
        }
        d
    }

    /// The live peds nearest `here`, at most `most`, with how far each is.
    fn nearest(&self, peds: &[usize], here: Option<[f32; 3]>, most: usize) -> Vec<(f32, usize)> {
        let Some(here) = here else { return Vec::new() };
        let player = self.ped().unwrap_or(0);
        let mut near: Vec<(f32, usize)> = peds
            .iter()
            .filter(|&&p| p != player)
            .filter_map(|&p| {
                let at = place(p)?;
                Some((((at[0] - here[0]).powi(2) + (at[1] - here[1]).powi(2) + (at[2] - here[2]).powi(2)).sqrt(), p))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(most);
        near
    }

    /// A ped as the details show it: where it is in memory, its id and which of the riot's components it has.
    fn ped_text(&self, p: usize) -> String {
        let Some(id) = read_u32(p + ENTITY_ID_AT) else { return format!("{p:#x}, id unreadable") };
        let has = |c| match self.has_component(id, c) {
            Some(true) => "yes",
            Some(false) => "no",
            None => "?",
        };
        format!("{p:#x}, id {id:#x}, full ped {}, intelligence {}", has(FULL_PED_COMPONENT), has(INTELLIGENCE_COMPONENT))
    }

    /// The vehicle the player is in repaired as the game's heal cheat repairs it (0x30119e0): its repair
    /// ([`VEHICLE_REPAIR`]), then each of the parts of its component 0x12 reset ([`VEHICLE_PART_RESET`]).
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn repair_vehicle(&self) -> Result<(), String> {
        let repair = self.function(VEHICLE_REPAIR).ok_or("not found in this game build")?;
        let vehicle = self.at(Site::PlayerVehicle).and_then(read_u64).filter(|v| *v > 0x10000).ok_or("not in a vehicle")? as usize;
        let id = read_u32(vehicle + ENTITY_ID_AT).ok_or("not in a vehicle")?;
        // SAFETY: the game's own repair, checked by its first bytes, on the vehicle its heal cheat repairs.
        let repair: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(repair) };
        unsafe { repair(vehicle) };
        if let (Some(parts_of), Some(reset)) = (self.function(VEHICLE_PARTS_OF), self.function(VEHICLE_PART_RESET)) {
            // SAFETY: as above: the game's component lookup and part reset, as its cheat calls them.
            let parts_of: unsafe extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(parts_of) };
            let reset: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(reset) };
            let parts = unsafe { parts_of(id) };
            if parts > 0x10000
                && let (Some(count), Some(first)) = (read_u32(parts + VEHICLE_PARTS_COUNT_AT), read_u64(parts + VEHICLE_PARTS_AT))
                && count <= VEHICLE_MOST_PARTS
                && first > 0x10000
            {
                for i in 0..count as usize {
                    // SAFETY: each part of the array the component holds, as the cheat walks it.
                    unsafe { reset(first as usize + i * VEHICLE_PART_SIZE) };
                }
            }
        }
        Ok(())
    }

    /// While the vehicle is indestructible, the one the player is in repaired every few frames.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn keep_vehicle(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        if VEHICLE_INVULNERABLE.load(Relaxed) && FRAMES.load(Relaxed).is_multiple_of(VEHICLE_KEEP_EVERY) {
            // SAFETY: forwarded from this function's contract. On foot it says so and does nothing.
            let _ = unsafe { self.repair_vehicle() };
        }
    }

    /// The world's gravity strength now, when the game's setter is where it was found.
    fn gravity(&self) -> Option<f32> {
        self.function(GRAVITY_SET)?;
        read_u32(self.base + GRAVITY_AT).map(f32::from_bits)
    }

    /// The world's gravity now with its sense: positive pulls down, negative up.
    fn gravity_signed(&self) -> Option<f32> {
        let strength = self.gravity()?;
        let z = read_u32(self.base + GRAVITY_DIRECTION_AT + 8).map(f32::from_bits)?;
        Some(if z > 0.0 { -strength } else { strength })
    }

    /// The world's gravity set to `strength`, straight down (up when below 0), by the game's own setter.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn set_gravity(&self, strength: f32) -> Result<(), String> {
        let set = self.function(GRAVITY_SET).ok_or("not found in this game build")?;
        let down = Vector([0.0, 0.0, -strength, 0.0]);
        // SAFETY: the game's setter, checked by its first bytes, given an aligned vector as it reads one.
        let set: unsafe extern "win64" fn(*const Vector) = unsafe { std::mem::transmute(set) };
        unsafe { set(&down) };
        Ok(())
    }

    /// An explosion of type `kind` at `at`, by the game's own script command.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn explode(&self, at: [f32; 3], kind: i32) -> Result<(), String> {
        let add = self.function(ADD_EXPLOSION).ok_or("not found in this game build")?;
        let args = ExplosionArgs {
            at: [at[0], at[1], at[2], 0.0],
            kind: i64::from(kind),
            damage_scale: 1.0,
            _pad0: 0,
            audible: 1,
            invisible: 0,
            shake: 1.0,
            _pad1: 0,
        };
        let call = CommandCall { args: &args, result: 0, count: 7, _rest: [0; 13] };
        // SAFETY: the address of the title's command, checked by its first bytes.
        let add: unsafe extern "win64" fn(*const CommandCall) = unsafe { std::mem::transmute(add) };
        // SAFETY: the command reads its arguments' pointer and count, and takes the explosions' lock itself.
        unsafe { add(&call) };
        // Where the game holds its explosions now, against where this one was asked for (a blast heard but
        // not seen, 2026-12-08).
        let mut held = String::new();
        for i in 0..EXPLOSION_SLOTS_COUNT {
            let Some(e) = read_u64(self.base + EXPLOSION_SLOTS + i * 8).filter(|&e| e >= 0x10000) else { continue };
            let e = e as usize;
            let kind = read_u32(e).map_or(-1, |k| k as i32);
            let raw = [0, 1, 2, 3].map(|j| read_u32(e + 0x60 + j * 4).map_or(f32::NAN, f32::from_bits));
            held.push_str(&format!(" [{i}: type {kind} at {:.1}, {:.1}, {:.1}, {:.1}]", raw[0], raw[1], raw[2], raw[3]));
        }
        jot(format_args!("explosion type {kind} asked at {:.1}, {:.1}, {:.1}; held:{held}", at[0], at[1], at[2]));
        Ok(())
    }

    /// The ped a pool ticket is for: its place in the pool under the record's generation.
    fn ped_of(&self, ticket: u32) -> Option<usize> {
        let reference = self.function(PED_POOL_REF)?;
        let pool = read_u64(Self::global(reference, 7)?)? as usize;
        let storage = read_u64(pool + POOL_STORAGE_AT)? as usize;
        let size = read_u32(pool + POOL_SIZE_AT)? as usize;
        (storage > 0x10000 && ticket & 0x1_ffff != 0x1_ffff).then_some(storage + (ticket & 0x1_ffff) as usize * size)
    }

    /// The points and the level of the pursuit the game keeps for a ped's wanted state, when it has one.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn pursuit(&self, ped: usize) -> Option<(i32, i32)> {
        let of = self.function(PURSUIT_OF)?;
        // SAFETY: the address was checked to hold the title's function, whose arguments these are.
        let of: unsafe extern "win64" fn(u32, u32, u32) -> usize = unsafe { std::mem::transmute(of) };
        let id = read_u32(ped + ENTITY_ID_AT)?;
        // SAFETY: the title's own lookup, called as its setter of a wanted level calls it.
        let pursuit = Some(unsafe { of(id, 0, 0) }).filter(|p| *p > 0x10000)?;
        Some((read_u32(pursuit + PURSUIT_POINTS_AT)? as i32, read_u32(pursuit + PURSUIT_LEVEL_AT)? as i32))
    }

    /// The player's wanted state, when the game has one for it.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn wanted_state(&self, ped: usize) -> Option<usize> {
        // SAFETY: the address of the title's function, found by its pattern.
        let get: unsafe extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(self.at(Site::WantedGet)?) };
        let id = read_u32(ped + ENTITY_ID_AT)?;
        // SAFETY: the title's own lookup, called as its wanted-level function calls it.
        Some(unsafe { get(id) }).filter(|s| *s > 0x10000)
    }

    /// Each of the game's functions the menu calls or hooks by its place: its name, its offset in the image
    /// and whether its first bytes are still the ones expected (a hooked one's are not: the hook is over them).
    fn functions(&self) -> Vec<(&'static str, usize, bool)> {
        macro_rules! check {
            ($($c:ident),* $(,)?) => { vec![$((stringify!($c), $c.0, self.function($c).is_some())),*] };
        }
        check!(
            MODEL_LOOKUP, MODEL_REQUEST, MODEL_LOADED, MODEL_RELEASE, HEALTH_CHANGED, HEALTH_PART, HEALTH_OF, AMMO_USE,
            HEALTH_FULL, HEALTH_DELTA, WANTED_POINTS_SET, WANTED_POINTS_MOST, WANTED_LEVEL_OF, WANTED_THRESHOLD,
            EVENT_NEW, THREAT_EVENT, POST_EVENT, MESSAGE_NEW, PED_POOL_REF, COMBAT_GET, VEHICLE_SPAWN, MODEL_INFO,
            TEXT_LOOKUP, DEFINITIONS, DEFINITION_OF, GIVE_WEAPON, GRAVITY_SET, VEHICLE_REPAIR, VEHICLE_PARTS_OF,
            VEHICLE_PART_RESET, ADD_EXPLOSION, LOCK_SET, PED_TELEPORT, GROUND_HEIGHT, STYLE_SET,
        )
    }

    /// Everything the menu knows, written to `trainer-report.txt` in the data folder: the details, then every
    /// weapon, vehicle and live ped, and the weather types.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn report(&self) -> Result<String, String> {
        use std::fmt::Write;
        let dir = std::env::var_os("LARP_DATA_DIR").ok_or("LARP_DATA_DIR is not set")?;
        let mut t = String::new();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(t, "Trainer report, unix time {stamp}\n\n== details");
        // SAFETY: forwarded from this function's contract.
        for line in unsafe { self.details() } {
            let _ = writeln!(t, "{line}");
        }
        // SAFETY: forwarded from this function's contract.
        let weapons = unsafe { self.weapons() };
        let _ = writeln!(t, "\n== weapons ({}): place, hash, name", weapons.len());
        for (i, (hash, name)) in weapons.iter().enumerate() {
            let _ = writeln!(t, "{i:4} {hash:#010x} {name}");
        }
        // SAFETY: forwarded from this function's contract.
        let vehicles = unsafe { self.vehicles() };
        let _ = writeln!(t, "\n== vehicles ({}): place, model hash, name", vehicles.len());
        for (i, (hash, name)) in vehicles.iter().enumerate() {
            let _ = writeln!(t, "{i:4} {hash:#010x} {name}");
        }
        let peds = self.peds().unwrap_or_default();
        let near = self.nearest(&peds, self.position(), peds.len());
        let _ = writeln!(t, "\n== peds alive ({}), nearest first: distance, address, id, components", peds.len());
        for (dist, p) in near {
            let _ = writeln!(t, "{dist:7.1} m {}", self.ped_text(p));
        }
        let hashes = self.weather_hashes().unwrap_or_default();
        let _ = writeln!(t, "\n== weather types ({}): place, name hash", hashes.len());
        for (i, h) in hashes.iter().enumerate() {
            let _ = writeln!(t, "{i:4} {h:#010x} {}", weather_name(*h, i));
        }
        let path = std::path::Path::new(&dir).join("trainer-report.txt");
        std::fs::write(&path, t).map_err(|e| format!("not written: {e}"))?;
        jot(format_args!("report written to {}", path.display()));
        Ok("report written to trainer-report.txt".into())
    }

    /// The number of weather types and the next one.
    fn weather(&self) -> Option<(u32, u32)> {
        let count = read_u32(self.at(Site::Weather)?)?;
        let next = read_u32(self.at(Site::WeatherNext)?)?;
        (1..=256).contains(&count).then_some((count, next))
    }

    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn wanted_level(&self, ped: usize) -> Option<i32> {
        // SAFETY: the address of the title's function, found by its pattern.
        let get: unsafe extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(self.at(Site::WantedGet)?) };
        let id = read_u32(ped + ENTITY_ID_AT)?;
        // SAFETY: the title's own lookup, called as its wanted-level function calls it.
        let state = unsafe { get(id) };
        if state < 0x10000 {
            return None;
        }
        read_u32(state + self.sites.get(Site::WantedLevelAt)?).map(|l| l as i32)
    }

    /// A function of the game's at `rva` whose first bytes are `bytes`, or `None` on another build.
    fn function<const N: usize>(&self, (rva, bytes): (usize, [u8; N])) -> Option<usize> {
        let mut there = [0u8; N];
        (rva + N <= self.size && read(self.base + rva, &mut there) && there == bytes).then_some(self.base + rva)
    }

    /// Asks for vehicle `n`'s model to be loaded and holds the request; the cheat runs once it is in.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn vehicle(&self, n: u32) -> Result<String, String> {
        let model = *VEHICLE_MODELS.get(n as usize).ok_or("no such vehicle")?;
        if self.function(MODEL_LOOKUP).is_none() || self.function(MODEL_REQUEST).is_none() {
            // Another build: the cheat as it is.
            // SAFETY: forwarded from this function's contract.
            return unsafe { self.cheat(CHEAT_VEHICLES + n) };
        }
        // SAFETY: forwarded from this function's contract.
        unsafe { self.load(model, Spawn::Cheat(CHEAT_VEHICLES + n)) }
    }

    /// The model of this hash asked to be loaded, the request held; `spawn` runs once it is in.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn load(&self, model: u64, spawn: Spawn) -> Result<String, String> {
        self.ped().ok_or("no player yet")?;
        let (Some(lookup), Some(request)) = (self.function(MODEL_LOOKUP), self.function(MODEL_REQUEST)) else {
            return Err("not found in this game build".into());
        };
        let mut loading = LOADING.lock().unwrap_or_else(|e| e.into_inner());
        if loading.is_some() {
            return Err("a vehicle is still loading".into());
        }
        let mut index: u32 = 0x3f_ffff;
        // SAFETY: the game's own lookup of a model's index by its name's hash, as its cheats call it.
        let lookup: unsafe extern "win64" fn(u64, *mut u32, u32) -> usize = unsafe { std::mem::transmute(lookup) };
        unsafe { lookup(model, &mut index, 0) };
        if !index & 0x3f_ffff == 0 {
            return Err("this game build has no such vehicle".into());
        }
        let mut handle = [0u8; 16];
        // SAFETY: the game's own request of a model by its index, into a handle of ours it fills.
        let request: unsafe extern "win64" fn(*mut u8, u32) -> *mut u8 = unsafe { std::mem::transmute(request) };
        unsafe { request(handle.as_mut_ptr(), index) };
        *loading = Some((spawn, handle, VEHICLE_WAIT));
        Ok("vehicle loading".into())
    }

    /// The game's vehicle models by hash, sorted: every model of its table whose kind is that of the first
    /// cheat vehicle. Listed once, the first time it is asked for.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn vehicles(&self) -> Vec<(u64, String)> {
        use std::sync::atomic::Ordering::Relaxed;
        let mut list = VEHICLES.lock().unwrap_or_else(|e| e.into_inner());
        let frame = FRAMES.load(Relaxed);
        let last = LISTED_AT.load(Relaxed);
        if list.is_empty() && (last == u64::MAX || frame.wrapping_sub(last) >= LIST_RETRY) {
            LISTED_AT.store(frame, Relaxed);
            // SAFETY: forwarded from this function's contract.
            let hashes = unsafe { self.list_vehicles() }.unwrap_or_default();
            // SAFETY: forwarded from this function's contract.
            *list = unsafe { self.name_vehicles(hashes) };
            // SAFETY: forwarded from this function's contract.
            let groups = list.iter().map(|(hash, _)| unsafe { self.model_info(*hash) }.map_or(NO_GROUP, vehicle_group)).collect();
            *VEHICLE_GROUPS.lock().unwrap_or_else(|e| e.into_inner()) = groups;
            let named = list.iter().filter(|(_, n)| !n.is_empty()).count();
            tracing::info!(count = list.len(), named, "Trainer: vehicle models");
        }
        list.clone()
    }

    /// The game's weapons by hash, by name. Listed once, the first time it is asked for (again a while later
    /// while the game has none loaded yet).
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn weapons(&self) -> Vec<(u64, String)> {
        use std::sync::atomic::Ordering::Relaxed;
        let mut list = WEAPONS.lock().unwrap_or_else(|e| e.into_inner());
        let frame = FRAMES.load(Relaxed);
        let last = WEAPONS_LISTED_AT.load(Relaxed);
        if list.is_empty() && (last == u64::MAX || frame.wrapping_sub(last) >= LIST_RETRY) {
            WEAPONS_LISTED_AT.store(frame, Relaxed);
            // SAFETY: forwarded from this function's contract.
            let found = unsafe { self.list_weapons() }.unwrap_or_default();
            // SAFETY: forwarded from this function's contract.
            *list = unsafe { self.name_infos(found, "weapon") };
            // Where the definitions keep no label, a name read from the game wins, else the hash may be one.
            let known = known_weapons();
            for (hash, name) in list.iter_mut().filter(|(_, n)| n.is_empty()) {
                if let Some((_, found)) = known.iter().find(|(h, _)| u64::from(*h) == *hash) {
                    name.clone_from(found);
                    continue;
                }
                // SAFETY: forwarded from this function's contract.
                *name = unsafe { self.text(*hash as u32) }.unwrap_or_default();
            }
            list.sort_by_key(|(hash, name)| (name.is_empty(), name.to_lowercase(), *hash));
            let named = list.iter().filter(|(_, n)| !n.is_empty()).count();
            tracing::info!(count = list.len(), named, "Trainer: weapons");
            jot(format_args!("weapons: {} listed, {} named", list.len(), named));
        }
        list.clone()
    }

    /// Every weapon definition of the game's store, with where it is: see [`DEFINITIONS`].
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn list_weapons(&self) -> Option<Vec<(u64, Option<usize>)>> {
        let (store_of, of) = (self.function(DEFINITIONS)?, self.function(DEFINITION_OF)?);
        // SAFETY: the game's own functions, checked by their first bytes.
        let store_of: unsafe extern "win64" fn(i32) -> usize = unsafe { std::mem::transmute(store_of) };
        let of: unsafe extern "win64" fn(usize, u32, u32) -> usize = unsafe { std::mem::transmute(of) };
        // SAFETY: as the game's weapon info getter asks for its store.
        let store = unsafe { store_of(0) };
        if store < 0x10000 {
            return None;
        }
        let packs = read_u64(store + STORE_PACKS_AT)? as usize;
        let mut count = [0u8; 2];
        if packs < 0x10000 || !read(store + STORE_PACK_COUNT_AT, &mut count) {
            return None;
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut found = Vec::new();
        for p in 0..usize::from(u16::from_le_bytes(count)) {
            let pack = packs + p * PACK_SIZE;
            let mut loaded = [0u8; 1];
            if !read(pack + PACK_LOADED_AT, &mut loaded) || loaded[0] != 1 {
                continue;
            }
            let (Some(n), Some(entries)) = (read_u32(pack + PACK_COUNT_AT), read_u64(pack + PACK_ENTRIES_AT)) else { continue };
            let mut pairs = vec![0u8; n.min(0x10_0000) as usize * 8];
            if entries < 0x10000 || !read(entries as usize, &mut pairs) {
                continue;
            }
            for pair in pairs.chunks_exact(8) {
                let hash = u32::from_le_bytes([pair[0], pair[1], pair[2], pair[3]]);
                if hash == 0 || hash == UNARMED || !seen.insert(hash) {
                    continue;
                }
                // SAFETY: the game's lookup of a definition by its hash and kind, which only reads.
                let definition = unsafe { of(store, hash, WEAPON_KIND) };
                if definition > 0x10000 {
                    found.push((u64::from(hash), Some(definition)));
                }
            }
        }
        tracing::info!(definitions = seen.len(), weapons = found.len(), "Trainer: the game's definitions read");
        jot(format_args!("definitions: {} read, {} of them weapons", seen.len(), found.len()));
        Some(found)
    }

    /// A model's info by its name's hash.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn model_info(&self, hash: u64) -> Option<usize> {
        let lookup = self.function(MODEL_LOOKUP)?;
        let info = self.function(MODEL_INFO)?;
        // SAFETY: the game's own functions, checked by their first bytes.
        let lookup: unsafe extern "win64" fn(u64, *mut u32, u32) -> usize = unsafe { std::mem::transmute(lookup) };
        let info: unsafe extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(info) };
        let mut index: u32 = 0x3f_ffff;
        // SAFETY: as the game's cheats call its lookup.
        unsafe { lookup(hash, &mut index, 0) };
        if !index & 0x3f_ffff == 0 {
            return None;
        }
        // SAFETY: the game's own lookup of a model's info by an index it gave.
        Some(unsafe { info(index) }).filter(|at| *at > 0x10000)
    }

    /// The game's text of a label, as it would show it.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn text(&self, label: u32) -> Option<String> {
        let lookup = self.function(TEXT_LOOKUP)?;
        // SAFETY: the game's own lookup, checked by its first bytes; it gives null for a label it has not.
        let lookup: unsafe extern "win64" fn(u32, u32) -> usize = unsafe { std::mem::transmute(lookup) };
        let at = unsafe { lookup(label, 0) };
        if at < 0x10000 {
            return None;
        }
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 16];
        while bytes.len() < 96 && read(at + bytes.len(), &mut chunk) {
            match chunk.iter().position(|b| *b == 0) {
                Some(end) => {
                    bytes.extend_from_slice(&chunk[..end]);
                    break;
                }
                None => bytes.extend_from_slice(&chunk),
            }
        }
        let text = String::from_utf8_lossy(&bytes).trim().to_owned();
        (!text.is_empty() && text.chars().all(|c| !c.is_control())).then_some(text)
    }

    /// The vehicles named as the game names them, by name. Where a model info keeps its name's label is
    /// found on some of them: the place that gives the most different texts.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn name_vehicles(&self, hashes: Vec<u64>) -> Vec<(u64, String)> {
        // SAFETY (each call below): forwarded from this function's contract.
        let infos: Vec<(u64, Option<usize>)> =
            hashes.iter().map(|h| (*h, unsafe { self.model_info(*h) }.map(|info| info - VEHICLE_BLOCK_BEFORE))).collect();
        // SAFETY: forwarded from this function's contract.
        unsafe { self.name_infos(infos, "vehicle") }
    }

    /// Things named as the game names them, by name, from where each one's info (`(hash, info)`) keeps its
    /// name's label: the place that gives the most different texts on some of them.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn name_infos(&self, infos: Vec<(u64, Option<usize>)>, what: &str) -> Vec<(u64, String)> {
        let label = |info: usize, (through, at): (Option<usize>, usize)| {
            let from = match through {
                Some(p) => read_u64(info + p).filter(|v| *v > 0x10000 && *v < 0x7fff_ffff_0000)? as usize,
                None => info,
            };
            read_u32(from + at).filter(|v| *v != 0)
        };
        let mut texts: std::collections::HashMap<u32, Option<String>> = std::collections::HashMap::new();
        let mut found: std::collections::HashMap<(Option<usize>, usize), std::collections::BTreeSet<String>> = std::collections::HashMap::new();
        let step = (infos.len() / NAME_SAMPLE).max(1);
        for (_, info) in infos.iter().step_by(step).take(NAME_SAMPLE) {
            let Some(info) = *info else { continue };
            let mut places: Vec<(Option<usize>, usize)> = (0..NAME_SEARCH).step_by(4).map(|at| (None, at)).collect();
            for p in (0..NAME_SEARCH).step_by(8) {
                if read_u64(info + p).is_some_and(|v| v > 0x10000 && v < 0x7fff_ffff_0000) {
                    places.extend((0..NAME_SEARCH_THROUGH).step_by(4).map(|at| (Some(p), at)));
                }
            }
            for place in places {
                let Some(l) = label(info, place) else { continue };
                let text = texts.entry(l).or_insert_with(|| unsafe { self.text(l) });
                if let Some(text) = text {
                    found.entry(place).or_default().insert(text.clone());
                }
            }
        }
        let mut best: Vec<_> = found.into_iter().collect();
        best.sort_by_key(|(place, t)| (std::cmp::Reverse(t.len()), *place));
        for (place, t) in best.iter().take(4) {
            let some: Vec<&String> = t.iter().take(4).collect();
            tracing::info!(place = ?place, texts = t.len(), ?some, "Trainer: a {what} name's label");
            jot(format_args!("{what} names: label at {place:?} gives {} texts, such as {some:?}", t.len()));
        }
        let place = best.first().filter(|(_, t)| t.len() >= 4).map(|(place, _)| *place);
        let mut named: Vec<(u64, String)> = infos
            .into_iter()
            .map(|(hash, info)| {
                let name = place.zip(info).and_then(|(place, info)| label(info, place)).and_then(|l| unsafe { self.text(l) });
                (hash, name.unwrap_or_default())
            })
            .collect();
        named.sort_by_key(|(hash, name)| (name.is_empty(), name.to_lowercase(), *hash));
        named
    }

    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn list_vehicles(&self) -> Option<Vec<u64>> {
        let lookup = self.function(MODEL_LOOKUP)?;
        let info = self.function(MODEL_INFO)?;
        // SAFETY: the game's own functions, checked by their first bytes.
        let lookup: unsafe extern "win64" fn(u64, *mut u32, u32) -> usize = unsafe { std::mem::transmute(lookup) };
        let info: unsafe extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(info) };
        let kind = |hash: u64| {
            let mut index: u32 = 0x3f_ffff;
            // SAFETY: as the game's cheats call its lookup.
            unsafe { lookup(hash, &mut index, 0) };
            if !index & 0x3f_ffff == 0 {
                return None;
            }
            // SAFETY: the game's own lookup of a model's info by an index it gave.
            let at = unsafe { info(index) };
            let mut byte = [0u8; 1];
            (at > 0x10000 && read(at + MODEL_KIND_AT, &mut byte)).then_some(byte[0] & 7)
        };
        // Most cheat vehicles are not in the table until the story brings them; any one that is gives the kind.
        let vehicle = VEHICLE_MODELS.iter().find_map(|h| kind(*h)).unwrap_or(VEHICLE_KIND);
        let mut distance = [0u8; 4];
        if !read(lookup as usize + MODEL_TABLE_LEA + 3, &mut distance) {
            return None;
        }
        let table = (lookup as usize + MODEL_TABLE_LEA + 7).wrapping_add_signed(i32::from_le_bytes(distance) as isize);
        let lists = read_u32(table + MODEL_LISTS_AT)? as usize;
        if lists == 0 || lists > 1 << 20 {
            return None;
        }
        let mut found = Vec::new();
        for l in 0..lists {
            let list = table + l * MODEL_LIST_SIZE;
            let count = read_u32(list + MODEL_LIST_COUNT_AT).unwrap_or(0) as usize;
            let hashes = read_u64(list + MODEL_LIST_HASHES_AT).unwrap_or(0) as usize;
            if count > 100_000 || hashes < 0x10000 {
                continue;
            }
            for i in 0..count {
                if let Some(hash) = read_u64(hashes + i * 8)
                    && kind(hash) == Some(vehicle)
                {
                    found.push(hash);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        (!found.is_empty()).then_some(found)
    }

    /// Once a frame while a vehicle's model loads: the cheat run when it is in, the request let go then
    /// or when it took too long.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn vehicle_wait(&self) {
        let mut loading = LOADING.lock().unwrap_or_else(|e| e.into_inner());
        let Some((spawn, mut handle, left)) = *loading else { return };
        let (Some(loaded), Some(release)) = (self.function(MODEL_LOADED), self.function(MODEL_RELEASE)) else {
            *loading = None;
            return;
        };
        // SAFETY: the game's own functions, on a handle its request filled.
        let loaded: unsafe extern "win64" fn(*mut u8) -> bool = unsafe { std::mem::transmute(loaded) };
        let release: unsafe extern "win64" fn(*mut u8) = unsafe { std::mem::transmute(release) };
        let said = if unsafe { loaded(handle.as_mut_ptr()) } {
            // SAFETY: forwarded from this function's contract; the model is in, so the spawn works.
            let done = match spawn {
                Spawn::Cheat(cheat) => unsafe { self.cheat(cheat) },
                Spawn::Model(hash) => match self.function(VEHICLE_SPAWN) {
                    Some(at) => {
                        let at: unsafe extern "win64" fn(u64) = unsafe { std::mem::transmute(at) };
                        unsafe { at(hash) };
                        Ok(String::new())
                    }
                    None => Err("not found in this game build".into()),
                },
            };
            let model = match spawn {
                Spawn::Cheat(cheat) => VEHICLE_MODELS.get(cheat.wrapping_sub(CHEAT_VEHICLES) as usize).copied().unwrap_or(0),
                Spawn::Model(hash) => hash,
            };
            if done.is_ok() {
                LAST_MODEL.store(model, std::sync::atomic::Ordering::Relaxed);
            }
            Some(match done {
                Ok(_) => "vehicle spawned".to_owned(),
                Err(why) => format!("not done: {why}"),
            })
        } else if left <= 1 {
            Some("not done: the vehicle did not load in time".to_owned())
        } else {
            None
        };
        match said {
            Some(said) => {
                // SAFETY: the request is ours, let go once.
                unsafe { release(handle.as_mut_ptr()) };
                *loading = None;
                tracing::info!(said, "Trainer: vehicle");
                *LAST.lock().unwrap_or_else(|e| e.into_inner()) = said;
            }
            None => *loading = Some((spawn, handle, left - 1)),
        }
    }

    /// An entity's health object, or none.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn health_of(&self, entity: usize) -> Option<usize> {
        let of = self.function(HEALTH_OF)?;
        // SAFETY: the title's own lookup, checked by its first bytes; 0: nothing is made when there is none.
        let of: unsafe extern "win64" fn(usize, u32) -> usize = unsafe { std::mem::transmute(of) };
        Some(unsafe { of(entity, 0) }).filter(|h| *h > 0x10000)
    }

    /// Notes the health objects the hooks keep full: the player's while [`INVULNERABLE`], the player's
    /// vehicle's while [`VEHICLE_INVULNERABLE`]. Logs a new ped or health object, or a total at zero.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn note_health(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        let ped = self.ped();
        // SAFETY: forwarded from this function's contract.
        let health = INVULNERABLE.load(Relaxed).then(|| ped.and_then(|p| unsafe { self.health_of(p) })).flatten();
        PLAYER_HEALTH.store(health.unwrap_or(0), Relaxed);
        // A vehicle has no ped's health object: the lookup gives memory that is not one (2026-12-08), so the
        // hook keeps none of a vehicle's. An indestructible vehicle is repaired instead ([`Game::keep_vehicle`]).
        VEHICLE_HEALTH.store(0, Relaxed);
        if !INVULNERABLE.load(Relaxed) {
            return;
        }
        let now = (ped.unwrap_or(0), health.unwrap_or(0));
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if *seen != now {
            tracing::info!(ped = format_args!("{:#x}", now.0), health = format_args!("{:#x}", now.1), "Trainer: player");
            *seen = now;
        }
        if let Some(h) = health
            && let Some(total) = read_u32(h + HEALTH_NOW_AT).map(f32::from_bits)
            && total <= 0.0
            && FRAMES.load(Relaxed).is_multiple_of(30)
        {
            tracing::info!(total, "Trainer: player's health at zero while invulnerable");
            watch(format_args!("the player's health is {total:.1} (ped {:#x})", ped.unwrap_or(0)));
        }
    }

    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn cheat(&self, number: u32) -> Result<String, String> {
        let (Some(dispatch), Some(table)) = (self.at(Site::CheatDispatch), self.at(Site::CheatTable)) else {
            return Err("not found in this game build".into());
        };
        self.ped().ok_or("no player yet")?;
        let handler = read_u64(table + number as usize * 8).unwrap_or(0) as usize;
        if number >= CHEATS || !(self.base..self.base + self.size).contains(&handler) {
            return Err("not found in this game build".into());
        }
        // SAFETY: the address of the title's dispatcher, found by its pattern.
        let dispatch: unsafe extern "win64" fn(*const u32) = unsafe { std::mem::transmute(dispatch) };
        // SAFETY: what the title does with a typed cheat: the dispatcher with the cheat's number.
        unsafe { dispatch(&number) };
        Ok("done".into())
    }

    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn set_wanted(&self, level: i32) -> Result<String, String> {
        let level = level.clamp(0, 6);
        let ped = self.ped().ok_or("no player yet")?;
        let set = self.at(Site::WantedSet).ok_or("not found in this game build")?;
        // SAFETY: forwarded from this function's contract.
        let now = unsafe { self.wanted_level(ped) }.ok_or("no wanted state yet")?;
        // Level 0 is the title's full clear, which also calls the police off: run even with no star shown.
        if now != level || level == 0 {
            // SAFETY: the address of the title's function, found by its pattern.
            let set: unsafe extern "win64" fn(usize, i32, u32, u32, u32) = unsafe { std::mem::transmute(set) };
            // The flags the title's own two cheats pass: (0, 1, 1) to raise, (1, 1, 1) to lower.
            // SAFETY: the title's function with the player's ped, as its cheats call it.
            unsafe { set(ped, level, u32::from(level < now), 1, 1) };
        }
        Ok(format!("wanted level {level}"))
    }

    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn hours(&self, by: i32) -> Result<String, String> {
        let set = self.at(Site::ClockSet).ok_or("not found in this game build")?;
        let (h, m, s) = self.clock().ok_or("the clock does not read yet")?;
        let hour = (h + by).rem_euclid(24);
        // SAFETY: the address of the title's function, found by its pattern.
        let set: unsafe extern "win64" fn(i32, i32, i32) = unsafe { std::mem::transmute(set) };
        // SAFETY: the title's own setter of the time of day, three numbers in range.
        unsafe { set(hour, m, s) };
        Ok(format!("time {hour:02}:{m:02}"))
    }

    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn perform(&self, action: Action) -> Result<String, String> {
        use std::sync::atomic::Ordering::Relaxed;
        // SAFETY (each call below): forwarded from this function's contract.
        match action {
            Action::Heal => unsafe { self.cheat(CHEAT_HEALTH) },
            Action::Vehicle(n) if n < CHEATS - CHEAT_VEHICLES => unsafe { self.vehicle(n) },
            Action::Vehicle(_) => Err("no such vehicle".into()),
            Action::ClearWanted => unsafe { self.set_wanted(0) },
            Action::WantedUp | Action::WantedDown => {
                let ped = self.ped().ok_or("no player yet")?;
                let now = unsafe { self.wanted_level(ped) }.ok_or("no wanted state yet")?;
                let by = if action == Action::WantedUp { 1 } else { -1 };
                unsafe { self.set_wanted(now + by) }
            }
            Action::NeverWanted(on) => {
                NEVER_WANTED.store(on, Relaxed);
                // Stars and police there already go once; from then on the hooks let none come.
                if on {
                    // SAFETY: forwarded from this function's contract.
                    let _ = unsafe { self.set_wanted(0) };
                }
                Ok(if on { "never wanted: on" } else { "never wanted: off" }.into())
            }
            Action::Invulnerable(on) => {
                if HEALTH_UPDATE.load(Relaxed) == 0 {
                    return Err("not found in this game build".into());
                }
                // Asked for while a teleport's fall is guarded: what is asked stands when the guard ends.
                *FALL_GUARD.lock().unwrap_or_else(|e| e.into_inner()) = None;
                INVULNERABLE.store(on, Relaxed);
                LOGGED.store(0, Relaxed);
                // SAFETY: forwarded from this function's contract.
                unsafe { self.note_health() };
                Ok(if on { "invulnerable: on" } else { "invulnerable: off" }.into())
            }
            Action::InfiniteAmmo(on) => {
                let at = self.function(AMMO_USE).ok_or("not found in this game build")?;
                // SAFETY: two bytes of the game's ammo code, each checked to be the subtraction or its nop.
                unsafe { infinite_ammo(at, on) }?;
                Ok(if on { "infinite ammo: on" } else { "infinite ammo: off" }.into())
            }
            Action::InfiniteStamina(on) => {
                self.stamina().ok_or("the player's stamina was not found")?;
                INFINITE_STAMINA.store(on, Relaxed);
                Ok(if on { "infinite stamina: on" } else { "infinite stamina: off" }.into())
            }
            Action::InfiniteFocus(on) => {
                self.focus().ok_or("the player's focus was not found")?;
                INFINITE_FOCUS.store(on, Relaxed);
                Ok(if on { "infinite focus: on" } else { "infinite focus: off" }.into())
            }
            Action::VehicleInvulnerable(on) => {
                self.function(VEHICLE_REPAIR).ok_or("not found in this game build")?;
                VEHICLE_INVULNERABLE.store(on, Relaxed);
                // SAFETY: forwarded from this function's contract.
                unsafe { self.note_health() };
                Ok(if on { "indestructible vehicle: on" } else { "indestructible vehicle: off" }.into())
            }
            Action::RepairVehicle => {
                // SAFETY: forwarded from this function's contract.
                unsafe { self.repair_vehicle() }?;
                Ok("vehicle repaired".into())
            }
            Action::Model(n) => {
                // SAFETY: forwarded from this function's contract.
                let list = unsafe { self.vehicles() };
                let hash = list.get(n as usize).ok_or("no such vehicle")?.0;
                unsafe { self.load(hash, Spawn::Model(hash)) }
            }
            Action::RandomVehicle => {
                // SAFETY: forwarded from this function's contract.
                let list = unsafe { self.vehicles() };
                if list.is_empty() {
                    return Err("no vehicle list in this game build".into());
                }
                let pick = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
                let hash = list[pick % list.len()].0;
                unsafe { self.load(hash, Spawn::Model(hash)) }
            }
            Action::HourForward => unsafe { self.hours(1) },
            Action::HourBack => unsafe { self.hours(-1) },
            Action::ClockPaused(paused) => {
                let at = self.at(Site::ClockPaused).ok_or("not found in this game build")?;
                // The title's own setter is this one store, of a byte in its data.
                // SAFETY: a byte of the title's writable data, found by its pattern.
                unsafe { *(at as *mut u8) = u8::from(paused) };
                Ok(if paused { "clock stopped" } else { "clock running" }.into())
            }
            Action::WeatherNext => {
                let force = self.at(Site::WeatherForce).ok_or("not found in this game build")?;
                let (count, next) = self.weather().ok_or("the weather does not read yet")?;
                let to = (next + 1) % count;
                // SAFETY: the address of the title's function, found by its pattern.
                let force: unsafe extern "win64" fn(u32, u32) = unsafe { std::mem::transmute(force) };
                // SAFETY: the title's own function, with a type index below its count and no flag.
                unsafe { force(to, 0) };
                Ok(format!("weather {} of {count}", to + 1))
            }
            Action::SetWanted(level) => unsafe { self.set_wanted(level) },
            Action::SetTime(hour, minute) => {
                let set = self.at(Site::ClockSet).ok_or("not found in this game build")?;
                let (hour, minute) = (hour.rem_euclid(24), minute.clamp(0, 59));
                // SAFETY: the address of the title's function, found by its pattern.
                let set: unsafe extern "win64" fn(i32, i32, i32) = unsafe { std::mem::transmute(set) };
                // SAFETY: the title's own setter of the time of day, three numbers in range.
                unsafe { set(hour, minute, 0) };
                Ok(format!("time {hour:02}:{minute:02}"))
            }
            Action::Weather(index) => {
                let hashes = self.weather_hashes().ok_or("the weather does not read yet")?;
                let hash = *hashes.get(index).ok_or("no such weather")?;
                unsafe { self.force_weather(index as u32) }.map(|_| format!("weather {}", weather_name(hash, index).to_ascii_lowercase()))
            }
            Action::WeatherFreeze => {
                let (_, next) = self.weather().ok_or("the weather does not read yet")?;
                unsafe { self.force_weather(next) }.map(|_| "weather kept as it is".into())
            }
            Action::SavePosition => {
                let at = self.position().ok_or("no player yet")?;
                *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
                Ok(format!("position saved ({:.0}, {:.0}, {:.0})", at[0], at[1], at[2]))
            }
            Action::TeleportSaved => {
                let to = SAVED.lock().unwrap_or_else(|e| e.into_inner()).ok_or("no position saved yet")?;
                // SAFETY: forwarded from this function's contract.
                unsafe { self.teleport(to) }?;
                Ok("teleported to the saved position".into())
            }
            Action::TeleportForward(metres) => {
                let (here, fwd) = (self.position().ok_or("no player yet")?, self.forward().ok_or("no player yet")?);
                let len = (fwd[0] * fwd[0] + fwd[1] * fwd[1]).sqrt().max(1.0e-3);
                let d = metres as f32;
                let to = [here[0] + fwd[0] / len * d, here[1] + fwd[1] / len * d, here[2] + 0.5];
                // SAFETY: forwarded from this function's contract.
                unsafe { self.teleport(to) }?;
                Ok(format!("teleported {metres} m ahead"))
            }
            Action::TeleportMap | Action::TeleportSpot(_) => {
                let at = match action {
                    Action::TeleportSpot(i) => *crate::trainer_addons::CHASE_SPOTS.get(i).ok_or("no such spot")?,
                    _ => crate::trainer_addons::map_place(self.base)?,
                };
                let to = [at[0], at[1], at[2] + crate::trainer_addons::TRAVEL_ABOVE];
                // SAFETY: forwarded from this function's contract.
                let landed = unsafe { self.land(to) }?;
                crate::trainer_addons::travel_on((!landed).then_some(to));
                if HEALTH_UPDATE.load(Relaxed) != 0 {
                    let until = std::time::Instant::now() + crate::trainer_addons::TRAVEL_GUARD;
                    let mut guard = FALL_GUARD.lock().unwrap_or_else(|e| e.into_inner());
                    let before = guard.map_or_else(|| INVULNERABLE.swap(true, Relaxed), |(_, before)| before);
                    *guard = Some((until, before));
                }
                let how = if landed { "" } else { ": held above it until the ground loads" };
                Ok(format!("teleported to ({:.0}, {:.0}){how}", to[0], to[1]))
            }
            // SAFETY: forwarded from this function's contract.
            Action::Brawl => unsafe { self.brawl() },
            Action::Report => unsafe { self.report() },
            Action::Gravity(tenths) => {
                let strength = tenths as f32 / 10.0;
                // SAFETY: forwarded from this function's contract.
                unsafe { self.set_gravity(strength) }?;
                GRAVITY_KEPT.store(if tenths == GRAVITY_NORMAL { i32::MIN } else { tenths }, Relaxed);
                Ok(format!("gravity {strength:.1} m/s2"))
            }
            Action::DriveBoost(level) => Ok(crate::trainer_addons::set_drive_boost(level)),
            Action::KeyCloner(on) => {
                self.function(LOCK_SET).ok_or("not found in this game build")?;
                Ok(crate::trainer_addons::set_key_cloner(on))
            }
            Action::GravityOnPlayer(on) => Ok(crate::trainer_addons::set_gravity_on_player(on)),
            Action::MadDrivers(on) => {
                self.function(STYLE_SET).ok_or("not found in this game build")?;
                Ok(crate::trainer_addons::set_mad_drivers(on))
            }
            Action::SlipperyCars(on) => Ok(crate::trainer_addons::set_slippery(on)),
            Action::Clothes(what, index) => {
                let near: Vec<usize> = self
                    .nearest(&self.peds().unwrap_or_default(), self.position(), crate::trainer_addons::clothes::NEARBY)
                    .into_iter()
                    .filter(|(far, _)| *far <= CLOTHES_RANGE)
                    .map(|(_, ped)| ped)
                    .collect();
                // SAFETY: forwarded from this function's contract; the peds were read from the pool now.
                unsafe { crate::trainer_addons::clothes::ask(self.base, self.ped(), &near, what, index) }
            }
            Action::ExplosiveRounds(kind) => {
                if kind >= 0 {
                    self.function(ADD_EXPLOSION).ok_or("not found in this game build")?;
                }
                EXPLOSIVE_ROUNDS.store(kind.max(-1), Relaxed);
                IMPACTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
                Ok(if kind < 0 { "explosive rounds off".into() } else { format!("explosive rounds: type {kind}") })
            }
            Action::SetCash(dollars) => {
                let (cash, _) = self.money();
                if cash.is_empty() {
                    return Err("no cash found: the wallet is empty".into());
                }
                Ok(format!("cash ${}", set_money(&cash, dollars)))
            }
            Action::SetBank(dollars) => {
                let (_, bank) = self.money();
                if bank.is_empty() {
                    return Err("no bank money found".into());
                }
                Ok(format!("bank ${}", set_money(&bank, dollars)))
            }
            Action::GiveGun(n) => {
                let (kind, name) = known_gun_types().get(n as usize).ok_or("no such gun (weapon-types.txt missing?)")?;
                if !BUY_GRANT_HOOKED.load(Relaxed) {
                    return Err("the shop's purchase was not found in this game build".into());
                }
                item_definition(self.base, *kind).ok_or("that gun has no item definition")?;
                let ped = self.ped().ok_or("no player")?;
                let items = component(self.base, read_u32(ped + 0x9c).ok_or("no player")?, ITEMS_COMPONENT).ok_or("the player has no items")?;
                let manager = read_u64(items + 0x18).ok_or("the player has no purchase manager")? as usize;
                if read_u64(manager) != Some((self.base + MANAGER_VTABLE) as u64) {
                    return Err("the player's purchase manager is not where it was".into());
                }
                let id = read_u32(manager + MANAGER_ID_AT).ok_or("the purchase manager is unreadable")?;
                let container = read_u64(manager + MANAGER_CONTAINER_AT).ok_or("the purchase manager is unreadable")? as usize;
                if read_u64(container) != Some((self.base + CONTAINER_VTABLE) as u64) || read_u64(container + 0x20) != Some(RECORD_KEY_HIGH) {
                    return Err("the player's weapon container is not where it was".into());
                }
                let key = read_u64(container + 0x28).ok_or("the weapon container is unreadable")?;
                // Owning a gun and carrying it are two things: the six slots hold item records of their own, and
                // the game fills one by its put-in-slot call ([`PUT_IN_SLOT`]). The loadout as it stands goes in the
                // log first, and a gun already owned is put in a holster without buying another.
                let inventory = component(self.base, read_u32(ped + 0x9c).ok_or("no player")?, INVENTORY_COMPONENT).ok_or("the player has no inventory")?;
                if read_u64(inventory) != Some((self.base + INVENTORY_VTABLE) as u64) || read_u64(inventory + 8) != Some(ped as u64) {
                    return Err("the player's inventory is not where it was".into());
                }
                let put_in_slot = self.function(PUT_IN_SLOT).ok_or("the game's put-in-slot call was not found in this game build")?;
                jot_loadout(self.base, ped, inventory, container);
                if let Some((owned, stack)) = owned_gun(self.base, ped, container, *kind) {
                    // SAFETY: on the title's thread, the call's prologue and the inventory checked just now.
                    return unsafe { carry_gun(put_in_slot, inventory, owned, stack, name) }.map(|said| format!("{said} (already owned, nothing bought)"));
                }
                // What the shop does next for a gun (the script command log, 2026-12-08): a second basket, on the
                // player's other manager, handing it the catalogue's one-gun entry. Both looked up before anything
                // is bought; a gun without an entry, or a save without that manager, gets the first basket alone.
                let unlock = gun_unlock(self.base, *kind);
                let lookup = self.function(MANAGER_LOOKUP).ok_or("the managers' lookup was not found in this game build")?;
                // SAFETY: the title's manager lookup (0xb44d50, prologue checked just now), called as the title does
                // with its registry and an id; it takes the registry's own lock.
                let lookup = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(usize, u32) -> usize>(lookup) };
                let registry = read_u64(self.base + MANAGER_REGISTRY).ok_or("the managers' registry is unreadable")? as usize;
                // SAFETY: as above.
                if unsafe { lookup(registry, id) } != manager {
                    return Err("the managers' lookup does not give the player's manager".into());
                }
                let loadout_id = id.wrapping_add(1);
                // SAFETY: as above.
                let loadout = unsafe { lookup(registry, loadout_id) };
                // The shop's second basket goes to the manager after the player's, when that one is the player's
                // too (0xc0000002 and 0xc0000003 on one save; on another the player's own was 0xc0000003 and the
                // next one somebody else's). It never put a gun on the wheel, so without it the purchase goes on.
                let paired = loadout != 0
                    && read_u64(loadout) == Some((self.base + MANAGER_VTABLE) as u64)
                    && read_u64(loadout + MANAGER_OWNER_AT) == read_u64(manager + MANAGER_OWNER_AT);
                if !BUY_CHARGE_HOOKED.load(Relaxed) {
                    return Err(format!("{name} is not among your guns, and nothing was bought: the purchase's charge was not found in this game build"));
                }
                let (bought, shop) = GIVE_OFFER;
                // What 0x3ea3e20 reads, at the data's +8: the same fields a gun shop's purchase had (2026-12-08),
                // with the destination the player's container as the script handle the game converts back
                // (0x10ff7b0: four u32s, high then low halves of the key's two words), no attachments (+0x40),
                // and at +0x48 the weapon listener a shop's gun purchase has ([`WEAPON_LISTENER_TYPE`]): without
                // it the gun is owned but never put in the player's loadout (2026-12-08, seventeen of them).
                let kind_object: [u64; 3] = [0, 0, PURCHASE_DATA_TYPE];
                let listener_kind: [u64; 3] = [0, 0, WEAPON_LISTENER_TYPE];
                let mut listener = [0u8; 0x28];
                listener[0..8].copy_from_slice(&(listener_kind.as_ptr() as u64).to_le_bytes());
                listener[8..16].copy_from_slice(&u64::from(u32::MAX).to_le_bytes());
                listener[0x24] = 1;
                listener[0x26] = 1;
                let mut data = [0u8; 0x50];
                let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
                put(0x00, &(kind_object.as_ptr() as u64).to_le_bytes());
                put(0x08, &GIVE_FIELD.to_le_bytes());
                put(0x0c, &GIVE_ID.to_le_bytes());
                put(0x14, &bought.to_le_bytes());
                put(0x18, &((RECORD_KEY_HIGH >> 32) as u32).to_le_bytes());
                put(0x1c, &(RECORD_KEY_HIGH as u32).to_le_bytes());
                put(0x20, &((key >> 32) as u32).to_le_bytes());
                put(0x24, &(key as u32).to_le_bytes());
                put(0x28, &GIVE_ROLE.to_le_bytes());
                put(0x2c, &1i32.to_le_bytes());
                put(0x30, &shop.to_le_bytes());
                put(0x34, &u32::MAX.to_le_bytes());
                // The weapon listener, as the shop's data has it. Through 0x3eadbd0 it charged and made no gun
                // (2026-12-08); a real purchase hands it the gun (0x2eb8af0, "buy deliver") from the basket's run.
                put(0x48, &(listener.as_ptr() as u64).to_le_bytes());
                // How a shop really buys (the script command log, 2026-12-08): make a basket on the manager with
                // the purchase data's +8 as its kind (0x3e89ca0 -> 0x3eabd20(id, kind, -1)), add the data
                // (0x3e89a60 -> 0x3eac0e0(slot, &data)), then run it at once (0x3e896a0 -> 0x3eae0f0(slot)).
                // The shop's two calls between them are left out: 0x3e8b350 only copies its own details into the
                // basket and returns false without them, and 0x3e89fc0 only reads the basket's state.
                let not_here = "the shop's basket was not found in this game build";
                // Under the pickup trace these two are hooked, their prologues a jump into the trace's thunk.
                let hooked = |at: usize, on: &std::sync::atomic::AtomicBool| on.load(Relaxed).then_some(self.base + at);
                let make = self.function(BASKET_MAKE).or_else(|| hooked(BASKET_MAKE.0, &BASKET_MAKE_HOOKED)).ok_or(not_here)?;
                let add = self.function(BASKET_ADD).or_else(|| hooked(BASKET_ADD.0, &BASKET_ADD_HOOKED)).ok_or(not_here)?;
                let run = self.function(BASKET_RUN).ok_or(not_here)?;
                // SAFETY: the title's basket functions at those places (prologues checked just now), with the
                // signatures the script commands call them with, on the title's own thread.
                let make = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(u32, u32, i32) -> i32>(make) };
                // SAFETY: as above.
                let add = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(i32, *const u64) -> i32>(add) };
                // SAFETY: as above.
                let run = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(i32) -> i32>(run) };
                let data_ref = data.as_ptr() as u64;
                PURCHASE_AS.store(*kind, Relaxed);
                jot(format_args!(
                    "give gun: {kind:#010x} ({name}) through manager {id:#x} (kind {:#010x}) at {manager:#x}, container key {key:#x}, as {bought:#010x} from shop {shop:#010x}, by basket; the next manager is {}",
                    read_u32(manager + MANAGER_ID_AT + 4).unwrap_or(0),
                    if paired { "the player's too" } else { "not the player's" },
                ));
                // SAFETY: the id of the player's own manager, read just now; the kind and -1 as the shop passed them.
                let slot = unsafe { make(id, GIVE_FIELD, -1) };
                if slot < 0 {
                    PURCHASE_AS.store(0, Relaxed);
                    jot(format_args!("give gun: no basket ({slot})"));
                    return Err("the shop would not make a basket".into());
                }
                // Nothing is charged from here to the end of the run ([`buy_charge`]).
                GIVE_FREE.store(true, Relaxed);
                // SAFETY: the slot just made, and a reference to data laid out as above (its listener spec too),
                // alive until this function returns; the add only reads it, into a request of its own.
                let added = unsafe { add(slot, &data_ref) };
                // SAFETY: the same slot. The run frees it either way (an empty basket is only destroyed), so it is
                // called even when the add failed.
                let ran = unsafe { run(slot) };
                GIVE_FREE.store(false, Relaxed);
                let left = PURCHASE_AS.swap(0, Relaxed);
                jot(format_args!(
                    "give gun: basket {slot}, add {added}, run {ran:#x}; {}",
                    if left == 0 { "its grant was swapped" } else { "it never reached its grant" }
                ));
                if added < 0 {
                    return Err(format!("the shop refused the purchase data (add {added})"));
                }
                if left != 0 {
                    return Err(format!("the purchase did not go through (run {ran:#x})"));
                }
                if let (true, Some(unlock)) = (paired, unlock) {
                    // The second basket, as the shop made it (2026-12-08): kind 0xe4df46d5 on the other manager, its
                    // data of type UNLOCK_DATA_TYPE read by 0x1a2c0e0 from the data's +8: +8 UNLOCK_FIELD, +0xc a u64 0,
                    // +0x14 the catalogue entry, +0x18 and +0x20 two optional lists (null, as the shop's were).
                    let unlock_kind: [u64; 3] = [0, 0, UNLOCK_DATA_TYPE];
                    let mut unlock_data = [0u8; 0x40];
                    unlock_data[0..8].copy_from_slice(&(unlock_kind.as_ptr() as u64).to_le_bytes());
                    unlock_data[8..12].copy_from_slice(&UNLOCK_FIELD.to_le_bytes());
                    unlock_data[0x14..0x18].copy_from_slice(&unlock.to_le_bytes());
                    let unlock_ref = unlock_data.as_ptr() as u64;
                    // SAFETY: the other manager's id, checked just now; the kind and -1 as the shop passed them.
                    let slot = unsafe { make(loadout_id, UNLOCK_BASKET, -1) };
                    if slot < 0 {
                        jot(format_args!("give gun: no loadout basket ({slot})"));
                        return Err(format!("{name} bought, but the loadout would not make a basket"));
                    }
                    // Whether this basket charges was not read; it is asked for nothing either way.
                    GIVE_FREE.store(true, Relaxed);
                    // SAFETY: the slot just made and a reference to data laid out as above, alive until this returns.
                    let added = unsafe { add(slot, &unlock_ref) };
                    // SAFETY: the same slot, freed by the run either way.
                    let ran = unsafe { run(slot) };
                    GIVE_FREE.store(false, Relaxed);
                    jot(format_args!(
                        "give gun: loadout manager {loadout_id:#x} at {loadout:#x}, catalogue entry {unlock:#010x}: basket {slot}, add {added}, run {ran:#x}"
                    ));
                    if added < 0 {
                        return Err(format!("{name} bought, but the loadout refused it (add {added})"));
                    }
                } else {
                    jot(format_args!("give gun: no second basket (the next manager the player's: {paired}, catalogue entry: {unlock:x?})"));
                }
                // The purchase's item is among the player's only once its transaction is done, after this call: the
                // first one made so was looked for here and found a little later (2026-12-08).
                let Some((owned, stack)) = owned_gun(self.base, ped, container, *kind) else {
                    *GUN_TO_CARRY.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Bought { kind: *kind, name: name.clone(), ped, container, inventory, put: put_in_slot, frames: BOUGHT_WAIT_FRAMES });
                    return Ok(format!("{name} bought; it goes in a holster as soon as the game hands it over"));
                };
                // SAFETY: on the title's thread, the call's prologue and the inventory checked before the purchase.
                unsafe { carry_gun(put_in_slot, inventory, owned, stack, name) }.map(|said| format!("{said} (bought first)"))
            }
            Action::WeatherFree => {
                let clear = self.at(Site::WeatherClear).ok_or("not found in this game build")?;
                // SAFETY: the address of the title's function, found by its pattern.
                let clear: unsafe extern "win64" fn() = unsafe { std::mem::transmute(clear) };
                // SAFETY: the title's own function, which takes nothing.
                unsafe { clear() };
                Ok("weather runs again".into())
            }
        }
    }

    /// Our work on the title's thread: what was asked, then never wanted.
    ///
    /// # Safety
    /// On the title's thread, from the deferred call.
    unsafe fn work(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        let asked: Vec<Action> = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect();
        if refused(&asked) {
            return;
        }
        for action in asked {
            // SAFETY: forwarded from this function's contract.
            let said = match unsafe { self.perform(action) } {
                Ok(line) => line,
                Err(why) => format!("not done: {why}"),
            };
            tracing::info!(?action, said, "Pibby");
            jot(format_args!("{action:?}: {said}"));
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = said;
        }
        if INVULNERABLE.load(Relaxed) || VEHICLE_INVULNERABLE.load(Relaxed) {
            // SAFETY: forwarded from this function's contract.
            unsafe { self.note_health() };
        }
        if INFINITE_STAMINA.load(Relaxed)
            && let Some((at, most)) = self.stamina()
        {
            // SAFETY: the player's stamina and what was spent of it, floats of the component just read.
            unsafe {
                (at as *mut f32).write_unaligned(most);
                ((at - STAMINA_AT + STAMINA_SPENT_AT) as *mut f32).write_unaligned(0.0);
            }
        }
        if INFINITE_FOCUS.load(Relaxed)
            && let Some((at, most)) = self.focus()
        {
            // SAFETY: the player's focus, a float just read at this address.
            unsafe { (at as *mut f32).write_unaligned(most) };
        }
        // A vehicle whose model is loading.
        // SAFETY: forwarded from this function's contract.
        unsafe { self.vehicle_wait() };
        if PICKUP_TRACE_ON.load(Relaxed)
            && let Some(ped) = self.ped()
        {
            note_slots(self.base, ped);
        }
        // Gravity the game set back (it does where it loads the world), put as asked again.
        let kept = GRAVITY_KEPT.load(Relaxed);
        if kept != i32::MIN && FRAMES.load(Relaxed).is_multiple_of(30) && self.gravity_signed().is_some_and(|g| (g - kept as f32 / 10.0).abs() > 0.01) {
            // SAFETY: forwarded from this function's contract.
            if unsafe { self.set_gravity(kept as f32 / 10.0) }.is_ok() {
                jot(format_args!("gravity: the game set it back; {:.1} again", kept as f32 / 10.0));
            }
        }
        // An indestructible vehicle kept repaired.
        // SAFETY: forwarded from this function's contract.
        unsafe { self.keep_vehicle() };
        // A gun bought whose item the game had not handed over yet: put in a holster once it has.
        let bought = GUN_TO_CARRY.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut b) = bought {
            let here = self.ped() == Some(b.ped)
                && read_u64(b.inventory) == Some((self.base + INVENTORY_VTABLE) as u64)
                && read_u64(b.inventory + 8) == Some(b.ped as u64);
            let said = if !here {
                Some(format!("not done: {} bought, but the player changed before it was holstered", b.name))
            } else if let Some((key, stack)) = owned_gun(self.base, b.ped, b.container, b.kind) {
                // SAFETY: on the title's thread; the call's prologue was checked when the gun was asked for, and
                // the inventory is the player's still, checked just now.
                Some(match unsafe { carry_gun(b.put, b.inventory, key, stack, &b.name) } {
                    Ok(said) => format!("{said} (bought first)"),
                    Err(why) => format!("not done: {why}"),
                })
            } else if b.frames == 0 {
                Some(format!("not done: {} bought, but it is not among the player's items", b.name))
            } else {
                b.frames -= 1;
                None
            };
            match said {
                Some(said) => {
                    jot(format_args!("give gun: {} after {} frames: {said}", b.name, BOUGHT_WAIT_FRAMES - b.frames));
                    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = said;
                }
                None => *GUN_TO_CARRY.lock().unwrap_or_else(|e| e.into_inner()) = Some(b),
            }
        }
        // The menu's readout, about twice a second.
        if FRAMES.load(Relaxed).is_multiple_of(15) {
            // SAFETY: forwarded from this function's contract.
            let info = unsafe { self.info() };
            *INFO.lock().unwrap_or_else(|e| e.into_inner()) = Some(info);
        }
        if let Some(to) = crate::trainer_addons::travel() {
            // SAFETY: forwarded from this function's contract.
            if unsafe { self.land(to) } != Ok(false) {
                crate::trainer_addons::travel_on(None);
            }
        }
        {
            let mut guard = FALL_GUARD.lock().unwrap_or_else(|e| e.into_inner());
            let now = std::time::Instant::now();
            match *guard {
                // Held over the place still: the fall has not begun.
                Some((_, before)) if crate::trainer_addons::travelling() => *guard = Some((now + crate::trainer_addons::TRAVEL_GUARD, before)),
                Some((until, before)) if now >= until => {
                    INVULNERABLE.store(before, Relaxed);
                    *guard = None;
                    jot(format_args!("teleport: landed at {:?}", self.position()));
                }
                _ => {}
            }
        }
        crate::trainer_addons::player_gravity(self.ped(), self.gravity_signed());
        // SAFETY: forwarded from this function's contract; the setter is checked by its first bytes.
        unsafe { crate::trainer_addons::key_cloner(self.base, self.position(), self.function(LOCK_SET)) };
        crate::trainer_addons::drive(self.at(Site::PlayerVehicle));
        // SAFETY: forwarded from this function's contract; the setter is checked by its first bytes.
        unsafe { crate::trainer_addons::mad_drivers(self.base, self.function(STYLE_SET)) };
        crate::trainer_addons::slippery(self.base);
        // SAFETY: forwarded from this function's contract.
        unsafe { crate::trainer_addons::clothes::tick(self.base) };
        // A net under the hooks, which should leave nothing to catch: a level seen while never wanted is
        // logged (it means a way to the stars the hooks miss) and cleared. Without the hooks (another build)
        // this is all there is.
        // The same for what the police go by with no star shown: points in the state, or in its pursuit.
        if NEVER_WANTED.load(Relaxed)
            && FRAMES.load(Relaxed).is_multiple_of(30)
            && let Some(ped) = self.ped()
        {
            // SAFETY: forwarded from this function's contract.
            let level = unsafe { self.wanted_level(ped) }.unwrap_or(0);
            // SAFETY: forwarded from this function's contract.
            let points = unsafe { self.wanted_state(ped) }.and_then(|s| read_u32(s + WANTED_POINTS_AT)).unwrap_or(0) as i32;
            // SAFETY: forwarded from this function's contract.
            let (chase_points, chase_level) = unsafe { self.pursuit(ped) }.unwrap_or((0, 0));
            if level > 0 || points > 0 || chase_points > 0 || chase_level > 0 {
                if WANTED_MOST.load(Relaxed) != 0 && WANTED_SEEN.fetch_add(1, Relaxed) < 20 {
                    tracing::warn!(level, points, chase_points, chase_level, "Trainer: never wanted: got past the hooks; cleared");
                    jot(format_args!(
                        "never wanted: level {level}, points {points}, pursuit points {chase_points} and level {chase_level} got past the hooks; cleared"
                    ));
                }
                // SAFETY: forwarded from this function's contract.
                let _ = unsafe { self.set_wanted(0) };
            }
        }
        // Explosive rounds: where the player's bullets landed, an explosion each (landings close together
        // share one, and a frame sets off a few at most).
        let landed: Vec<[f32; 3]> = std::mem::take(&mut *IMPACTS.lock().unwrap_or_else(|e| e.into_inner()));
        let kind = EXPLOSIVE_ROUNDS.load(Relaxed);
        if kind >= 0 {
            let mut set_off: Vec<[f32; 3]> = Vec::new();
            for at in landed {
                let near = |o: &[f32; 3]| (0..3).map(|i| (o[i] - at[i]) * (o[i] - at[i])).sum::<f32>() < ROUNDS_APART * ROUNDS_APART;
                if set_off.len() >= ROUNDS_A_FRAME || set_off.iter().any(near) {
                    continue;
                }
                set_off.push(at);
                // SAFETY: forwarded from this function's contract.
                if let Err(why) = unsafe { self.explode(at, kind) } {
                    jot(format_args!("explosive rounds: not set off: {why}"));
                    EXPLOSIVE_ROUNDS.store(-1, Relaxed);
                    break;
                }
            }
        }
    }
}

/// Called before the game records where a bullet landed ([`IMPACT_RECORD`]): `rcx` the hit, `rdx` the
/// shooter. While explosive rounds are on, a landing of the player's is kept for our work to blow up; the
/// game's own call goes on unchanged.
#[cfg(windows)]
unsafe extern "C" fn impact_hook(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    if EXPLOSIVE_ROUNDS.load(Relaxed) < 0 {
        return;
    }
    let Some(game) = GAME.get() else { return };
    // SAFETY: the thunk's saved registers, ours for the length of this call.
    let (hit, shooter) = unsafe { ((*regs).rcx as usize, (*regs).rdx as usize) };
    if shooter == 0 || game.ped() != Some(shooter) {
        return;
    }
    let Some(at) = Game::vector(hit) else { return };
    if let Ok(mut kept) = IMPACTS.try_lock()
        && kept.len() < IMPACTS_KEPT
    {
        kept.push(at);
    }
}

/// Single player only: while [`ONLINE`], nothing asked is done and nothing the menu keeps up runs; the
/// menu says why. Whether that is so.
fn refused(asked: &[Action]) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if !ONLINE.load(Relaxed) {
        return false;
    }
    EXPLOSIVE_ROUNDS.store(-1, Relaxed);
    IMPACTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    NEVER_WANTED.store(false, Relaxed);
    INFINITE_STAMINA.store(false, Relaxed);
    INFINITE_FOCUS.store(false, Relaxed);
    INVULNERABLE.store(false, Relaxed);
    PLAYER_HEALTH.store(0, Relaxed);
    VEHICLE_INVULNERABLE.store(false, Relaxed);
    VEHICLE_HEALTH.store(0, Relaxed);
    crate::trainer_addons::stop();
    if !asked.is_empty() {
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = "not done: the game may be online (single player only)".into();
    }
    true
}

/// Tells the menu whether the console layer gives the title an internet connection; while it does, the
/// menu does nothing.
pub fn set_online(online: bool) {
    ONLINE.store(online, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the title's thread has something of ours to do this frame.
fn work_waits(frame: u64) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    QUEUE.try_lock().is_ok_and(|q| !q.is_empty())
        || frame.is_multiple_of(15)
        || LOADING.try_lock().is_ok_and(|l| l.is_some())
        || GUN_TO_CARRY.try_lock().is_ok_and(|g| g.is_some())
        || (frame.is_multiple_of(30) && GRAVITY_KEPT.load(Relaxed) != i32::MIN)
        || INVULNERABLE.load(Relaxed)
        || INFINITE_STAMINA.load(Relaxed)
        || INFINITE_FOCUS.load(Relaxed)
        || VEHICLE_INVULNERABLE.load(Relaxed)
        || (frame.is_multiple_of(30) && NEVER_WANTED.load(Relaxed))
        || IMPACTS.try_lock().is_ok_and(|i| !i.is_empty())
        || crate::trainer_addons::busy()
}

/// The title's update step calls this in place of its cheat input function.
#[cfg(windows)]
extern "win64" fn frame_hook() {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(game) = GAME.get() else { return };
    // SAFETY: the title's own function, called where the title called it, with what it takes: nothing.
    unsafe { (game.cheats_update)() };
    let frame = FRAMES.fetch_add(1, Relaxed) + 1;
    if BROKEN.load(Relaxed) || !work_waits(frame) {
        return;
    }
    let closure = Closure { data: TICKET.as_ptr().cast(), call: deferred, copy: copy_ticket, drop: drop_ticket };
    // SAFETY: the title's deferred call, as its cheat input function calls it for a typed cheat: the
    // cheats' queue and a closure of four words, which it copies before it returns.
    unsafe { (game.defer)(CHEAT_QUEUE, &closure) };
}

/// What the title's queue calls, on the title's thread.
#[cfg(windows)]
unsafe extern "win64" fn deferred(_ticket: *mut u32) {
    let Some(game) = GAME.get() else { return };
    // SAFETY: this is the deferred call, on the title's thread.
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { game.work() })).is_err() {
        BROKEN.store(true, std::sync::atomic::Ordering::Relaxed);
        tracing::warn!("Trainer: its work in the game failed once; nothing more is done there");
    }
}

/// Copies the closure's argument into the title's queue.
unsafe extern "win64" fn copy_ticket(to: *mut u32, from: *const u32) {
    if !to.is_null() && !from.is_null() {
        // SAFETY: the queue's storage for one entry and our ticket: four bytes each.
        unsafe { to.write_unaligned(from.read_unaligned()) };
    }
}

unsafe extern "win64" fn drop_ticket(_ticket: *mut u32) {}

/// Whether `health` is one the menu keeps full: the player's or the player's vehicle's.
/// Lines the invulnerability watch writes to the log at most in a run: what reached the player's health while
/// it was guarded. A hit bigger than the whole of it left the player down for good with invulnerability on,
/// healing doing nothing (2026-12-08, explosions a few metres ahead); the watch is to find where the game
/// decides that, apart from the loss the hook drops.
const WATCH_MOST: u32 = 300;
static WATCH_LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A line of the invulnerability watch, while there is room for it.
fn watch(line: std::fmt::Arguments) {
    if WATCH_LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < WATCH_MOST {
        jot(format_args!("invulnerable: {line}"));
    }
}

/// Where in the image the running call came from: its return addresses as offsets, innermost first.
#[cfg(windows)]
fn callers() -> String {
    let mut frames = [std::ptr::null_mut(); 24];
    // SAFETY: room for that many frames.
    let got = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(1, 24, frames.as_mut_ptr(), std::ptr::null_mut())
    };
    let base = BASE.load(std::sync::atomic::Ordering::Relaxed);
    let from: Vec<String> = frames[..usize::from(got)]
        .iter()
        .filter_map(|f| (*f as usize).checked_sub(base).filter(|r| *r < 0x1000_0000).map(|r| format!("{r:#x}")))
        .collect();
    from.join(" < ")
}

fn guarded(health: usize) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    health != 0
        && ((INVULNERABLE.load(Relaxed) && health == PLAYER_HEALTH.load(Relaxed))
            || (VEHICLE_INVULNERABLE.load(Relaxed) && health == VEHICLE_HEALTH.load(Relaxed)))
}

/// Whether `health` is to be refilled, and not dead already.
fn refills(health: usize, now: f32) -> bool {
    guarded(health) && now > 0.0
}

/// Runs in place of the title's change of health: a loss of a guarded health object is dropped. The
/// player's first losses are logged with where they came from in the image.
#[cfg(windows)]
unsafe extern "win64" fn damage_hook(health: usize, by: f32, how: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    if by < 0.0 && TRACE_ON.load(Relaxed) {
        trace_damage(health, by, how);
    }
    if by < 0.0 && guarded(health) {
        if health == PLAYER_HEALTH.load(Relaxed) {
            let total = read_u32(health + HEALTH_NOW_AT).map_or(f32::NAN, f32::from_bits);
            // Every loss as big as the health there is, and the first few of the rest.
            if -by >= total || LOGGED.load(Relaxed) < 10 {
                watch(format_args!("loss of {by:.1} (kind {how:#x}) stopped at health {total:.1}, from {}", callers()));
            }
        }
        if health == PLAYER_HEALTH.load(Relaxed) && LOGGED.fetch_add(1, Relaxed) < 40 {
            let mut frames = [std::ptr::null_mut(); 10];
            // SAFETY: room for that many frames.
            let got = unsafe {
                windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(0, 10, frames.as_mut_ptr(), std::ptr::null_mut())
            };
            let base = BASE.load(Relaxed);
            let from: Vec<String> = frames[..got as usize]
                .iter()
                .map(|f| (*f as usize).checked_sub(base).filter(|r| *r < 0x1000_0000).map_or_else(|| "ours".into(), |r| format!("{r:#x}")))
                .collect();
            tracing::info!(by, how, from = from.join(" "), "Trainer: loss of the player's health stopped");
        }
        return;
    }
    // SAFETY: the change's own first pushes, then the rest of it, with what it was given.
    unsafe {
        let change: unsafe extern "win64" fn(usize, f32, u32) = std::mem::transmute(HEALTH_CHANGE.load(Relaxed));
        change(health, by, how)
    }
}

/// Runs in place of the title's health update, on whichever of its threads called it: the player's parts are
/// refilled first, so the update sums a full health and has no loss to tell of.
#[cfg(windows)]
unsafe extern "win64" fn health_hook(health: usize, now: f32, most: f32, part: usize) -> usize {
    use std::sync::atomic::Ordering::Relaxed;
    // A bullet's hit on a ped goes through neither the change of health nor the weapon's damage (2026-12-08:
    // peds shot down, neither traced), but every change ends here: its callers show the bullet's path.
    if TRACE_ON.load(Relaxed) && health != PLAYER_HEALTH.load(Relaxed) {
        trace_damage(health, now, HEALTH_UPDATE_KIND);
    }
    let player = INVULNERABLE.load(Relaxed) && health != 0 && health == PLAYER_HEALTH.load(Relaxed);
    if player && now <= 0.0 {
        watch(format_args!("health update with the player's at {now:.1} already (not refilled), from {}", callers()));
    }
    if refills(health, now) {
        // SAFETY: the title's health object, live in its own update; the refill is the title's.
        unsafe {
            let refill: unsafe extern "win64" fn(usize) = std::mem::transmute(HEALTH_REFILL.load(Relaxed));
            let count = *((health + HEALTH_COUNT_AT) as *const u32);
            let parts = *((health + HEALTH_PARTS_AT) as *const usize);
            if count <= HEALTH_MOST_PARTS && parts != 0 {
                (0..count as usize).for_each(|i| refill(parts + i * HEALTH_PART_SIZE));
            }
        }
    }
    // SAFETY: the update's own first pushes, then the rest of it, with what it was given.
    let back = unsafe {
        let update: unsafe extern "win64" fn(usize, f32, f32, usize) -> usize = std::mem::transmute(HEALTH_UPDATE.load(Relaxed));
        update(health, now, most, part)
    };
    if player && let Some(total) = read_u32(health + HEALTH_NOW_AT).map(f32::from_bits) && total < now.min(most) {
        watch(format_args!("the player's health went from {now:.1} to {total:.1} in an update, from {}", callers()));
    }
    back
}

/// The ammo code's subtractions made nops (`on`) or put back.
///
/// # Safety
/// `at` is the game's ammo use function, found by [`AMMO_USE`].
#[cfg(windows)]
unsafe fn infinite_ammo(at: usize, on: bool) -> Result<(), String> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let bytes = if on { AMMO_KEEP } else { AMMO_SUB };
    for site in AMMO_SUBS.map(|o| at + o) {
        let mut there = [0u8; 2];
        if !read(site, &mut there) || (there != AMMO_SUB && there != AMMO_KEEP) {
            return Err("the ammo code is not the one expected".into());
        }
    }
    for site in AMMO_SUBS.map(|o| at + o) {
        let mut old = 0;
        // SAFETY: two bytes of the image's code, checked above, made writable and put back.
        unsafe {
            if VirtualProtect(site as *const _, 2, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err("the ammo code could not be made writable".into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), site as *mut u8, 2);
            VirtualProtect(site as *const _, 2, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), site as *const _, 2);
        }
    }
    Ok(())
}

/// The jump to `hook` put over the first bytes of the title's function at `at`, `pushes` (whole instructions,
/// five bytes or more, none of them `rip`-relative); a piece of code of ours does them and goes on into the
/// function. Returns where to call to run the function as it
/// was. `Err` says why nothing was changed.
///
/// # Safety
/// `at` is a function of the title's mapped image beginning with `pushes`, and none of its code runs yet.
#[cfg(windows)]
pub(crate) unsafe fn hook_pushes(at: usize, pushes: &[u8], hook: usize) -> Result<usize, String> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if pushes.len() < 5 || pushes.len() > 16 {
        return Err("the bytes moved are not five to sixteen".into());
    }
    let stub = near(at).ok_or("no free memory near the title's code")?;
    let distance = call_distance(at, stub).ok_or("the hook's code is out of reach of the title's")?;
    let rest = stub + 16;
    let mut jump = [0xE9, 0, 0, 0, 0];
    jump[1..].copy_from_slice(&distance);
    let mut old = 0;
    // SAFETY: `stub` is fresh writable memory of ours; the five bytes are the image's, made writable and put
    // back, and nothing runs them yet.
    unsafe {
        std::ptr::copy_nonoverlapping(far_jump(hook).as_ptr(), stub as *mut u8, 14);
        std::ptr::copy_nonoverlapping(pushes.as_ptr(), rest as *mut u8, pushes.len());
        let on = far_jump(at + pushes.len());
        std::ptr::copy_nonoverlapping(on.as_ptr(), (rest + pushes.len()) as *mut u8, on.len());
        if VirtualProtect(at as *const _, jump.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("the title's code could not be made writable".into());
        }
        std::ptr::copy_nonoverlapping(jump.as_ptr(), at as *mut u8, jump.len());
        VirtualProtect(at as *const _, jump.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, jump.len());
    }
    Ok(rest)
}

/// [`health_hook`] over the title's health update and [`damage_hook`] over its change of health.
///
/// # Safety
/// `game` is the title's mapped executable, and none of its code runs yet.
#[cfg(windows)]
unsafe fn hook_health(game: &Game) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    let (Some(update), Some(change), Some(refill), Some(_)) =
        (game.function(HEALTH_CHANGED), game.function(HEALTH_DELTA), game.function(HEALTH_PART), game.function(HEALTH_OF))
    else {
        return Err("the title's health code is not the one expected".into());
    };
    BASE.store(game.base, Relaxed);
    HEALTH_REFILL.store(refill, Relaxed);
    let hook = health_hook as unsafe extern "win64" fn(usize, f32, f32, usize) -> usize as usize;
    // SAFETY: forwarded from this function's contract; both begin with the pushes checked above.
    let rest = unsafe { hook_pushes(update, &HEALTH_CHANGED.1[..HEALTH_PUSHES], hook) }?;
    HEALTH_UPDATE.store(rest, Relaxed);
    let hook = damage_hook as unsafe extern "win64" fn(usize, f32, u32) as usize;
    let rest = unsafe { hook_pushes(change, &HEALTH_DELTA.1[..HEALTH_PUSHES], hook) }?;
    HEALTH_CHANGE.store(rest, Relaxed);
    Ok(())
}

/// Runs in place of the title's setter of a wanted state's points (see [`WANTED_POINTS_SET`]), doing what it
/// did, except that while [`NEVER_WANTED`] the points stored are 0. Returns what the setter left in `eax`.
#[cfg(windows)]
unsafe extern "win64" fn points_hook(state: usize, points: i32) -> i32 {
    use std::sync::atomic::Ordering::Relaxed;
    // SAFETY: the title's function of the most points, checked when the hook went in: no arguments, an int.
    let most = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn() -> i32>(WANTED_MOST.load(Relaxed))() };
    let kept = points.min(most);
    let stored = if points < 0 || NEVER_WANTED.load(Relaxed) { 0 } else { kept };
    if stored == 0 && points > 0 && BLOCKED.fetch_add(1, Relaxed) < 20 {
        tracing::info!(points, "Trainer: never wanted: wanted points stopped");
    }
    // SAFETY: the title's wanted state, given to its own setter; the points are where the setter stores them.
    unsafe { ((state + WANTED_POINTS_AT) as *mut i32).write_unaligned(stored) };
    kept
}

/// Runs before the title's report of a crime (see [`CRIME_REPORT`]): while [`NEVER_WANTED`] a crime of the
/// player's is swapped for one with no offender, which the report returns from at once.
#[cfg(windows)]
unsafe extern "C" fn crime_hook(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    if !NEVER_WANTED.load(Relaxed) {
        return;
    }
    let Some(game) = GAME.get() else { return };
    // SAFETY: the thunk's saved registers, ours for the length of this call.
    let crime = unsafe { (*regs).rcx } as usize;
    let Some(offender) = read_u32(crime + CRIME_OFFENDER_AT).and_then(|ticket| game.ped_of(ticket)) else { return };
    if game.ped() != Some(offender) {
        return;
    }
    if CRIMES_STOPPED.fetch_add(1, Relaxed) < 20 {
        jot(format_args!("never wanted: a crime of the player's (type {:#x}) not reported", read_u32(crime + CRIME_TYPE_AT).unwrap_or(0)));
    }
    // SAFETY: as above; the report only reads the offender of the crime it is given before it returns.
    unsafe { (*regs).rcx = NO_CRIME.as_ptr() as u64 };
}

/// Runs in place of the title's level of a number of wanted points (see [`WANTED_LEVEL_OF`]): 0 while
/// [`NEVER_WANTED`], else what the title's function gives, worked out the same way.
#[cfg(windows)]
unsafe extern "win64" fn level_hook(points: i32) -> i32 {
    use std::sync::atomic::Ordering::Relaxed;
    if NEVER_WANTED.load(Relaxed) {
        return 0;
    }
    // SAFETY: the title's threshold of a level, checked when the hook went in: an int in, an int out.
    let threshold = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(i32) -> i32>(WANTED_THRESHOLDS.load(Relaxed)) };
    // SAFETY: the threshold of a level, 1 to 6, as the title's function asks for it.
    let reached = |n: i32| unsafe { threshold(n) } <= points;
    (2..=6).rev().find(|n| reached(*n)).unwrap_or_else(|| i32::from(reached(1)))
}

/// Wanted points stopped by [`points_hook`] that were logged.
static BLOCKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The title's whole function at `at` replaced: a jump to `hook` put over its first five bytes, through a
/// piece of code of ours near it. `Err` says why nothing was changed.
///
/// # Safety
/// `at` is a function of the title's mapped image, `hook` does all it did, and none of its code runs yet.
#[cfg(windows)]
unsafe fn replace(at: usize, hook: usize) -> Result<(), String> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let stub = near(at).ok_or("no free memory near the title's code")?;
    let distance = call_distance(at, stub).ok_or("the hook's code is out of reach of the title's")?;
    let mut jump = [0xE9, 0, 0, 0, 0];
    jump[1..].copy_from_slice(&distance);
    let mut old = 0;
    // SAFETY: `stub` is fresh writable memory of ours; the five bytes are the image's, made writable and put
    // back, and nothing runs them yet.
    unsafe {
        std::ptr::copy_nonoverlapping(far_jump(hook).as_ptr(), stub as *mut u8, 14);
        if VirtualProtect(at as *const _, jump.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("the title's code could not be made writable".into());
        }
        std::ptr::copy_nonoverlapping(jump.as_ptr(), at as *mut u8, jump.len());
        VirtualProtect(at as *const _, jump.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, jump.len());
    }
    Ok(())
}

/// [`points_hook`] in place of the title's setter of wanted points.
///
/// # Safety
/// `game` is the title's mapped executable, and none of its code runs yet.
#[cfg(windows)]
unsafe fn hook_wanted(game: &Game) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    let (Some(set), Some(most), Some(level), Some(threshold)) = (
        game.function(WANTED_POINTS_SET),
        game.function(WANTED_POINTS_MOST),
        game.function(WANTED_LEVEL_OF),
        game.function(WANTED_THRESHOLD),
    ) else {
        return Err("the title's wanted code is not the one expected".into());
    };
    WANTED_THRESHOLDS.store(threshold, Relaxed);
    let hook = level_hook as unsafe extern "win64" fn(i32) -> i32 as usize;
    // SAFETY: forwarded from this function's contract; the hook does all the level function did.
    unsafe { replace(level, hook) }?;
    WANTED_MOST.store(most, Relaxed);
    let hook = points_hook as unsafe extern "win64" fn(usize, i32) -> i32 as usize;
    // SAFETY: forwarded from this function's contract; the hook does all the setter did.
    if let Err(why) = unsafe { replace(set, hook) } {
        WANTED_MOST.store(0, Relaxed);
        return Err(why);
    }
    Ok(())
}

/// With the menu on: finds the title's code in the image just mapped and hooks its cheat update. Says
/// what came of it.
///
/// # Safety
/// `base` is the title's executable `info` describes, mapped, and none of its code runs yet.
#[cfg(windows)]
pub unsafe fn start(base: usize, info: &larp_pe::ImageInfo) -> Result<String, String> {
    // SAFETY: forwarded from this function's contract; the hook is a function of this program.
    let (sites, hooked) = unsafe { install(base, info, frame_hook as extern "win64" fn() as usize) };
    for line in &sites.missing {
        tracing::warn!("Trainer: not found: {line}");
    }
    hooked?;
    let (Some(update), Some(defer)) = (sites.get(Site::CheatsUpdate), sites.get(Site::Defer)) else {
        return Err("the title's cheat update was not found".into());
    };
    let found = sites.count();
    let game = Game {
        base,
        size: info.size_of_image as usize,
        // SAFETY: the addresses of the title's functions, found by their patterns.
        cheats_update: unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn()>(base + update) },
        // SAFETY: as above.
        defer: unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(u32, *const Closure)>(base + defer) },
        sites,
    };
    // SAFETY: forwarded from this function's contract.
    if let Err(why) = unsafe { hook_health(&game) } {
        tracing::warn!("Trainer: no invulnerability: {why}");
    }
    // SAFETY: forwarded from this function's contract.
    if let Err(why) = unsafe { hook_dying(&game) } {
        tracing::warn!("Trainer: invulnerability cannot stop the player's dying: {why}");
        jot(format_args!("invulnerable: the player's dying is not stopped: {why}"));
    }
    // SAFETY: forwarded from this function's contract.
    // SAFETY: forwarded from this function's contract; redirect_call checks the call is there first.
    match unsafe { crate::callhook::redirect_call(base + IMPACT_RECORD_CALL, base + IMPACT_RECORD, impact_hook) } {
        Ok(()) => tracing::info!("Trainer: explosive rounds watch where bullets land"),
        Err(why) => tracing::warn!("Trainer: no explosive rounds: {why}"),
    }
    // SAFETY: forwarded from this function's contract.
    match unsafe { hook_wanted(&game) } {
        Ok(()) => tracing::info!("Trainer: never wanted stops wanted points and levels where the game works them out"),
        Err(why) => tracing::warn!("Trainer: never wanted clears the wanted level instead: {why}"),
    }
    // SAFETY: forwarded from this function's contract; the report's first bytes are checked first.
    match game
        .function(CRIME_REPORT)
        .ok_or_else(|| "the title's crime report is not the one expected".to_owned())
        .and_then(|at| unsafe { crate::callhook::hook_entry(at, &CRIME_REPORT.1[..CRIME_PROLOGUE], crime_hook) }.map_err(|e| e.to_string()))
    {
        Ok(()) => tracing::info!("Trainer: never wanted keeps the player's crimes from being reported"),
        Err(why) => {
            tracing::warn!("Trainer: never wanted cannot stop crime reports: {why}");
            jot(format_args!("never wanted: crime reports are not stopped: {why}"));
        }
    }
    // SAFETY: forwarded from this function's contract; hook_entry checks the prologue first.
    match unsafe { crate::callhook::hook_entry(base + BUY_GRANT.0, &BUY_GRANT.1, buy_grant) } {
        Ok(()) => BUY_GRANT_HOOKED.store(true, std::sync::atomic::Ordering::Relaxed),
        Err(why) => tracing::warn!("Trainer: no purchase swap: {why}"),
    }
    // SAFETY: as above.
    match unsafe { crate::callhook::hook_entry(base + BUY_CHARGE.0, &BUY_CHARGE.1, buy_charge) } {
        Ok(()) => BUY_CHARGE_HOOKED.store(true, std::sync::atomic::Ordering::Relaxed),
        Err(why) => tracing::warn!("Trainer: guns not owned are not given, their purchase would be charged: {why}"),
    }
    if std::env::var("LARP_TRAINER_PICKUP_TRACE").as_deref() == Ok("1") {
        // SAFETY: forwarded from this function's contract.
        match unsafe { hook_pickup_trace(&game) } {
            Ok(()) => jot(format_args!("pickup trace: on")),
            Err(why) => jot(format_args!("pickup trace: off: {why}")),
        }
    }
    if std::env::var("LARP_TRAINER_SPAWN_TRACE").as_deref() == Ok("1") {
        // SAFETY: forwarded from this function's contract.
        match unsafe { hook_spawn_trace(&game) } {
            Ok(()) => jot(format_args!("spawn trace: on")),
            Err(why) => jot(format_args!("spawn trace: off: {why}")),
        }
    }
    let _ = GAME.set(game);
    jot(format_args!("start: {found} of {SITES} of the game's places found"));
    Ok(format!("on: {found} of {SITES} of the game's places found"))
}

/// The game's code a new weapon item goes through, watched by the spawn trace (`LARP_TRAINER_SPAWN_TRACE=1`):
/// entry, its first bytes (whole, position-independent instructions), and what it does. Found 2026-12-08 from
/// the weapon component's vtable (rva 0x6529140, constructed at 0x1016370 from the pool 0x99aafd8) and the
/// item catalogue record's slot 4 (0x18aef80), which makes the per-item name object (vtable rva 0x63ea3f0).
/// What calls them, and so builds a weapon, is the unknown the trace is for.
const SPAWN_TRACE: [(usize, &[u8], &str); 3] = [
    (0x101_61a0, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28], "weapon component added"),
    (0x101_6140, &[0x44, 0x8b, 0x81, 0x9c, 0x00, 0x00, 0x00], "weapon component asked for"),
    (0x18a_ef90, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20], "item name object made"),
];
/// The image's code, `[start, end)`, for telling return addresses on the stack.
static TRACE_CODE: (std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize) =
    (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
/// How often each (watched entry, chain of callers) was seen; each logged the first time only.
static TRACE_SEEN: std::sync::Mutex<Option<std::collections::HashMap<(usize, Vec<u32>), u32>>> =
    std::sync::Mutex::new(None);
/// Distinct chains logged at most, so a busy entry cannot flood the log.
const TRACE_MOST: usize = 400;
/// The trace is on: damage is traced too (see [`trace_damage`]).
static TRACE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The kind [`trace_damage`] is given for a health update rather than a change by an amount.
const HEALTH_UPDATE_KIND: u32 = 0x100;

/// Logs who dealt a loss of health, by its kind (`how`), the first time each chain of callers comes: an
/// explosion's damage runs inside the game's explosion code, so a grenade's chain leads back to it.
#[cfg(windows)]
fn trace_damage(health: usize, by: f32, how: u32) {
    use std::sync::atomic::Ordering::Relaxed;
    let mut frames = [std::ptr::null_mut(); 28];
    // SAFETY: room for that many frames.
    let got = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(0, 28, frames.as_mut_ptr(), std::ptr::null_mut())
    };
    let base = TRACE_CODE.0.load(Relaxed).wrapping_sub(0x1000);
    let chain: Vec<u32> = frames[..usize::from(got)]
        .iter()
        .filter_map(|f| (*f as usize).checked_sub(base).filter(|r| *r < 0x1000_0000))
        .map(|r| r as u32)
        .collect();
    let mut seen = TRACE_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(std::collections::HashMap::new);
    let key = (3 + how as usize, chain);
    if let Some(n) = seen.get_mut(&key) {
        *n += 1;
        return;
    }
    if seen.len() >= TRACE_MOST {
        return;
    }
    let callers: Vec<String> = key.1.iter().map(|c| format!("{c:#x}")).collect();
    let player = if health == PLAYER_HEALTH.load(Relaxed) { " (the player)" } else { "" };
    if how == HEALTH_UPDATE_KIND {
        jot(format_args!("spawn trace: health update to {by:.1} of {health:#x}{player} from {}", callers.join(" < ")));
    } else {
        jot(format_args!("spawn trace: damage {by:.1} kind {how:#x} to {health:#x}{player} from {}", callers.join(" < ")));
    }
    seen.insert(key, 1);
}

/// Hooks the entries of [`SPAWN_TRACE`] with routines that only log who called them.
///
/// # Safety
/// `game` is the title's mapped executable, and none of its code runs yet.
#[cfg(windows)]
unsafe fn hook_spawn_trace(game: &Game) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    // The image's .text: rva 0x1000, 0x5f3f966 bytes in this build.
    TRACE_CODE.0.store(game.base + 0x1000, Relaxed);
    TRACE_CODE.1.store(game.base + 0x1000 + 0x5f3_f966, Relaxed);
    TRACE_ON.store(true, Relaxed);
    let routines: [crate::callhook::Before; 3] = [trace_0, trace_1, trace_2];
    for ((rva, prologue, _), before) in SPAWN_TRACE.iter().zip(routines) {
        // SAFETY: forwarded from this function's contract; hook_entry checks the prologue first.
        unsafe { crate::callhook::hook_entry(game.base + rva, prologue, before) }.map_err(|e| format!("{rva:#x}: {e}"))?;
    }
    let (rva, prologue) = DAMAGE_RECORD_RUN;
    // SAFETY: as above.
    unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_record) }.map_err(|e| format!("{rva:#x}: {e}"))?;
    let (rva, prologue) = WEAPON_HIT;
    // SAFETY: as above.
    unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_hit) }.map_err(|e| format!("{rva:#x}: {e}"))?;
    let (rva, prologue) = PED_SHOT_TASK;
    // SAFETY: as above. Invulnerability's [`dying_hook`] is over these bytes when it took them, and then
    // this is refused (changing nothing): the trace goes on without it.
    if let Err(e) = unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_shot) } {
        jot(format_args!("spawn trace: the shot task is not traced: {rva:#x}: {e}"));
    }
    Ok(())
}

/// The pickup trace (`LARP_TRAINER_PICKUP_TRACE=1`, launcher `Larp\Play-PickupTrace.cmd`), quiet beside the spawn
/// trace: a gun picked up from the ground is the game giving a weapon the player did not have, the step a menu
/// gift has to copy. The weapons-cache map thought to be the owned weapons (2026-12-08) is a cache of the weapon
/// models in use (its stamps tick every frame; guns of peds come and go in it), so what the pickup does to the
/// inventory is traced instead: the pickup's take, `(pickup state, edx, r8d)`, its object at `+0x10`
/// (0x749bc0, six callers), and the move of an item into an inventory it calls, `(item, to)` (0x12e0850, four
/// callers). Every take is logged with its callers and its arguments dumped. Item moves are only kept, the last
/// [`RECENT_MOVES_MS`] of them, and logged when one of the player's weapon slots changes ([`note_slots`]):
/// armed peds move items about every shot, and picking up a dropped gun did not call the take at all
/// (2026-12-08), yet put the very weapon it dropped back in a slot.
const PICKUP_TAKE: (usize, [u8; 12]) = (0x74_9bc0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]);
const ITEM_MOVE: (usize, [u8; 8]) = (0x12e_0850, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]);
/// The request to build a slot's weapon from its item record, `(?, record)` (0x170c1c0; its only reference is
/// the thunk 0x170c1a0, `rcx = [rcx + 8]`, itself only referenced as data). A record's weapon entity handle is at
/// `+0x18` and its build ticket at `+0x40`; the build's callback (0x2564f90) gives the weapon to the ped. A gun
/// taken from the car trunk was built this way (2026-12-08), so its callers are how a stored gun is taken.
const BUILD_REQUEST: (usize, [u8; 12]) = (0x170_c1c0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]);
/// The maker of a new unique id, `(out, new)`: with `dl` set it writes `{1 << 63, id}` to `out`, the id from
/// the time-based counter 0x216f10 (its last at [`LAST_ID_AT`]). Every item record's key is made by it; a gun
/// bought at a shop is a new record in a slot (2026-12-08), so the call that made its key names the shop's code
/// that makes it. Kept, not logged, and matched to a slot's new record in [`note_slots`].
const ID_MAKE: (usize, [u8; 6]) = (0x50e_1440, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28]);
const LAST_ID_AT: usize = 0x984_8c60;
/// One call of [`ID_MAKE`] that made an id: when, `out`, the counter's last id before it, and its callers.
#[cfg(windows)]
struct IdMade {
    at_ms: u64,
    out: usize,
    before: u64,
    chain: Vec<u32>,
}
#[cfg(windows)]
static RECENT_IDS: std::sync::Mutex<std::collections::VecDeque<IdMade>> = std::sync::Mutex::new(std::collections::VecDeque::new());
const RECENT_IDS_MOST: usize = 256;

/// A call of [`ID_MAKE`]: kept when it makes an id (`dl` set).
#[cfg(windows)]
unsafe extern "C" fn trace_id_make(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    if r.rdx as u8 == 0 {
        return;
    }
    let base = TRACE_CODE.0.load(std::sync::atomic::Ordering::Relaxed).wrapping_sub(0x1000);
    let before = read_u64(base + LAST_ID_AT).unwrap_or(0);
    let now = pickup_clock();
    // SAFETY: as above.
    let chain = unsafe { call_chain(regs) };
    let mut kept = RECENT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    while kept.front().is_some_and(|m| now.saturating_sub(m.at_ms) > RECENT_MOVES_MS) || kept.len() >= RECENT_IDS_MOST {
        kept.pop_front();
    }
    kept.push_back(IdMade { at_ms: now, out: r.rcx as usize, before, chain });
}

/// Logs which kept [`ID_MAKE`] call made the key `{1 << 63, id}` of the record at `record`: the one whose `out`
/// was the record, else the last one whose counter stood below `id` before it.
#[cfg(windows)]
fn note_record_made(record: usize, id: u64) {
    let kept = RECENT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    let clock = pickup_clock();
    let made = kept.iter().rev().find(|m| m.out == record).map(|m| (m, "its out was the record")).or_else(|| {
        kept.iter().rev().find(|m| m.before < id).map(|m| (m, "by the counter"))
    });
    match made {
        Some((m, how)) => {
            let callers: Vec<String> = m.chain.iter().map(|c| format!("{c:#x}")).collect();
            jot(format_args!(
                "slot trace: record {record:#x} key id {id:#x} made -{}ms ({how}), out {:#x}, from {}",
                clock.saturating_sub(m.at_ms),
                m.out,
                callers.join(" < ")
            ));
        }
        None => jot(format_args!("slot trace: record {record:#x} key id {id:#x}: no id made in the last {} kept", kept.len())),
    }
}

/// The grant builder, `(out, ?, grant, ?, [stack] ...)` (0x2ec3d60): by the grant's kind at `+0xc` (and
/// `+0xfc`) a count (0x2eb92f0), an item made from a definition (0x2eb93a0, `+0x10`'s `+0x14` and `+0x18`) or an
/// item from a catalogue (0x2eb9760, `+0x100`'s `+0x10`). A gun bought at a shop was made through it and
/// 0x2eb93a0 (2026-12-08); both are dumped, with the stack's arguments, so the gift can be copied.
const GRANT_BUILD: (usize, [u8; 6]) = (0x2ec_3d60, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54]);
const ITEM_MAKE: (usize, [u8; 6]) = (0x2eb_93a0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55]);
const GRANTS_LOGGED_MOST: usize = 30;
/// The return address in the purchase's caller of [`GRANT_BUILD`] (in 0x2ed3230): a shop's other grants, a
/// burst of them as it opens (from 0x2ed0eb3 and 0x2ecf5f5), spent the log before a gun was bought.
const PURCHASE_GRANT_RETURN: usize = 0x2ed_32a3;
std::thread_local! {
    /// Whether this thread is in a purchase's [`GRANT_BUILD`], so its [`ITEM_MAKE`] is logged.
    static IN_PURCHASE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static GRANTS_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A shop's purchase, as read 2026-12-08: 0x2ed26f0(request, status) looks the request's item type (`+0x18`)
/// up in the item table and its offer by the shop (`+0x1c`), charges (0x2ed29c0), then calls 0x2ed3230(request,
/// item definition, 0, price * count, status), which builds the grant at the request's `+0x28` for that
/// definition (0x2ec3d60), applies it (0x1fe5170) and hands it to each of the request's `+0x194` listeners at
/// `+0x198` (0x2eb8af0, 32 bytes each). All four are dumped on a purchase, so Trainer can make the same call
/// with another gun's definition.
const BUY_REQUEST: (usize, [u8; 6]) = (0x2ed_26f0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55]);
const BUY_GRANT: (usize, [u8; 5]) = (0x2ed_3230, [0x41, 0x56, 0x56, 0x57, 0x55]);
const BUY_APPLY: (usize, [u8; 6]) = (0x1fe_5170, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28]);
const BUY_DELIVER: (usize, [u8; 5]) = (0x2eb_8af0, [0x41, 0x57, 0x41, 0x56, 0x56]);
const BUYS_LOGGED_MOST: usize = 200;
static BUYS_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
std::thread_local! {
    /// Whether this thread is in a purchase ([`BUY_REQUEST`]), so the calls under it are logged.
    static IN_BUY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Where a purchase starts, read 2026-12-08: a script command (0x3e899a0, arguments `(id, &data)`) calls
/// 0x3eadbd0(id, &data): the shop's manager by id (0xb44d50), the data (a reflected object, type hash
/// 0x9b813a27962797a4) made into a request on the stack (0x3ea3e20), then 0x2ed1550 (through the thunk
/// 0x2ed1540) (manager, &out, &request, 0) queues a purchase job made from a copy of it (0x2ed1ab0). Both are
/// dumped, so Trainer can start one itself.
const BUY_SCRIPT: (usize, [u8; 10]) = (0x3ea_dbd0, [0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x00, 0x02, 0x00, 0x00]);
const BUY_SUBMIT: (usize, [u8; 6]) = (0x2ed_1550, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55]);

/// The player's purchase manager, read 2026-12-08: the items component's `+0x18` (vtable 0x6393b60), the
/// same object as the managers' registry gives for the id at its `+8` (0xb44d50), the player's item map at its
/// `+0x10` and the container purchases are granted into at its `+0x78` (a plain stack, vtable 0x63968e0, its key
/// at `+0x20`).
const MANAGER_VTABLE: usize = 0x639_3b60;
const MANAGER_ID_AT: usize = 8;
/// What a player's two managers share (2026-12-08: c0000002 and c0000003 the same object here).
const MANAGER_OWNER_AT: usize = 0x10;
/// The managers by id: 0xb44d50(registry, id), the registry at this place in the image.
const MANAGER_LOOKUP: (usize, [u8; 10]) = (0xb4_4d50, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8d, 0xb1]);
const MANAGER_REGISTRY: usize = 0xa92_2bd8;
/// The second basket a shop makes for a gun (2026-12-08), on the player's other manager (id one more: c0000003,
/// where every gun on the wheel has a stack, and where the Molotov and Frag Grenade on the wheel have their only
/// one): its kind, its data's type hash (0x3ead630's) and the data's `+8`.
const UNLOCK_BASKET: u32 = 0xe4df_46d5;
const UNLOCK_DATA_TYPE: u64 = 0xc2c5_7075_9322_ba5b;
const UNLOCK_FIELD: u32 = 0x43b7_248b;
/// The catalogue (image `+0xabb81f8`): a sorted array of 0x70-byte entries (`+0x18`, count a u16 at `+0x20`),
/// each with its key at `+0` and a list of what it grants at `+0x20` (count a u16 at `+0x28`; each
/// `{item type, kind, count}`). A gun's own entry grants just it, of this kind, once (75 of 97 weapon types).
const OFFERS: usize = 0xabb_81f8;
const CATALOGUE_UNLOCK: u32 = 0x6471_b0ce;

/// The key of the catalogue entry that grants exactly one of `kind` ([`CATALOGUE_UNLOCK`]).
fn gun_unlock(base: usize, kind: u32) -> Option<u32> {
    let map = read_u64(base + OFFERS)? as usize;
    let entries = read_u64(map + 0x18)? as usize;
    let count = read_u32(map + 0x20)? & 0xffff;
    (0..count as usize).find_map(|i| {
        let entry = entries + i * 0x70;
        let list = read_u64(entry + 0x20)? as usize;
        let grants = read_u32(entry + 0x28)? & 0xffff;
        let one = grants == 1
            && read_u32(list) == Some(kind)
            && read_u32(list + 4) == Some(CATALOGUE_UNLOCK)
            && read_u32(list + 8) == Some(1);
        if one { read_u32(entry) } else { None }
    })
}
const MANAGER_CONTAINER_AT: usize = 0x78;
const CONTAINER_VTABLE: usize = 0x639_68e0;
/// The type hash 0x3eadbd0 checks the purchase data's type for, at the type's `+0x10`.
const PURCHASE_DATA_TYPE: u64 = 0x9b81_3a27_9627_97a4;
/// What [`Action::GiveGun`] asks the shop for: a gun this shop was seen to sell (a Laird 350, 2026-12-08), and
/// the purchase data's other fields as both gun purchases had them.
const GIVE_OFFER: (u32, u32) = (0x13a8_dc79, 0xc96f_ec6b);
const GIVE_FIELD: u32 = 0x05a6_c39d;
const GIVE_ID: u64 = 0xc320_3b87_bc65_b89d;
const GIVE_ROLE: u32 = 0x7a78_c04d;
/// A purchase data's `+0x48`, as a gun shop's had it (2026-12-08): an object whose type hash is this, which
/// 0x3ea3340 turns into the request's first listener's weapon context (0x20 bytes, kind 0xe68a4a98, the item
/// table's weapon category): its `+8` and `+0x10` copied (`u32::MAX` and 0 seen), a byte from the float at
/// `+0x1c` (0 seen), and flags from the bytes at `+0x24..+0x27` (1, 0, 1 seen).
const WEAPON_LISTENER_TYPE: u64 = 0xc71d_41d8_0ab4_970c;

/// How a shop really starts one, read 2026-12-08 (neither of the above ran for a purchase): a script command
/// makes a basket, 0x3eabd20(manager id, a, b), which stores {manager id, basket} in the table at image
/// +0x98f7370 (16 bytes a slot) and returns the slot; 0x3eac0e0(slot, &data) adds the data to that basket (for
/// purchase data, 0x3eace10: the request made by 0x3ea3e20 as above, then 0x2ed8970); 0x3e896a0's 0x3eae0f0(slot)
/// then runs it at once. Both are dumped, so Trainer can make the same three calls.
const BASKET_MAKE: (usize, [u8; 6]) = (0x3ea_bd20, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57]);
const BASKET_ADD: (usize, [u8; 10]) = (0x3ea_c0e0, [0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xb0, 0x00, 0x00, 0x00]);
/// Runs a basket at once and frees its slot (0x3eae0f0(slot), what script command 0x3e896a0 calls); an empty
/// basket is only destroyed.
const BASKET_RUN: (usize, [u8; 7]) = (0x3ea_e0f0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30]);
const BASKET_TABLE: usize = 0x98f_7370;
/// Whether the pickup trace hooked [`BASKET_MAKE`] / [`BASKET_ADD`]: their prologues are then the hook's jump,
/// and [`Action::GiveGun`] takes them as found (the prologue was checked when hooking).
static BASKET_MAKE_HOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BASKET_ADD_HOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const BASKETS_LOGGED_MOST: usize = 60;
static BASKETS_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A basket made: its manager id and the other two arguments. Also where the script command log
/// ([`NATIVE_CALL`]) starts: what this thread's scripts called just before, then all scripts' calls for a while.
#[cfg(windows)]
unsafe extern "C" fn trace_basket_make(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    unsafe { pickup_logged("basket make", regs, &[], (&BASKETS_LOGGED, BASKETS_LOGGED_MOST)) };
    natives_follow("basket made");
}

/// Where the script interpreter (0x3de2550) calls a script command, read 2026-12-08: the command's
/// handler is the image base plus the u32 the instruction carries (at `rsp+0x30`, added to the base kept at
/// image +0x98c1810), called (`call r15`, 0x3de750e) with `rcx` the call context at `rsp+0xa8`: `+0` the
/// arguments (8 bytes each), `+8` where results go, `+0x10` how many arguments, `+0x14` how many results. The
/// script's program is at `rsp+0x50`. Hooked at the `lea rcx, [rsp+0xa8]` before it; nothing else in the
/// image calls a command handler. Every command scripts run passes here, so the trace can show exactly what a
/// shop's script does, in order, and Trainer can do the same.
const NATIVE_CALL: (usize, [u8; 8]) = (0x3de_7503, [0x48, 0x8d, 0x8c, 0x24, 0xa8, 0x00, 0x00, 0x00]);
const NATIVE_RING: usize = 512;
/// How long after a trigger every script command is logged, and how often one command at most.
const NATIVE_FOLLOW_MS: u64 = 15_000;
const NATIVE_FOLLOW_EACH: u16 = 6;
const NATIVE_DUMP_EACH: u16 = 4;

#[derive(Clone, Copy)]
struct NativeCall {
    at_ms: u64,
    rva: u32,
    nargs: u32,
    nrets: u32,
    program: u64,
    args: [u64; 8],
}

impl NativeCall {
    const NONE: NativeCall = NativeCall { at_ms: 0, rva: 0, nargs: 0, nrets: 0, program: 0, args: [0; 8] };
}

std::thread_local! {
    /// This thread's last [`NATIVE_RING`] script commands, and where the next goes.
    static NATIVES: std::cell::RefCell<([NativeCall; NATIVE_RING], usize)> =
        const { std::cell::RefCell::new(([NativeCall::NONE; NATIVE_RING], 0)) };
}
/// Until when (pickup clock ms) every script command is logged; 0 for not.
static NATIVES_FOLLOW_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// How often each command was logged since the last trigger.
static NATIVES_FOLLOWED: std::sync::Mutex<Vec<(u32, u16)>> = std::sync::Mutex::new(Vec::new());

/// One script command as a log line: its handler, script, arguments, and any argument that points at text.
fn native_line(call: &NativeCall) -> String {
    use std::fmt::Write;
    let n = (call.nargs as usize).min(call.args.len());
    let mut line = format!("{:>7}ms cmd {:#09x} prog {:#x} args {} rets {} [", call.at_ms, call.rva, call.program, call.nargs, call.nrets);
    for (i, a) in call.args[..n].iter().enumerate() {
        let _ = write!(line, "{}{a:#x}", if i == 0 { "" } else { " " });
    }
    line.push(']');
    for a in &call.args[..n] {
        if *a > 0x1_0000 && *a < 0x8000_0000_0000 {
            let words = [read_u64(*a as usize), read_u64(*a as usize + 8), read_u64(*a as usize + 16)];
            let bytes: Vec<u8> = words.iter().flatten().flat_map(|w| w.to_le_bytes()).take_while(|b| *b != 0).collect();
            if bytes.len() >= 3 && bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
                let _ = write!(line, " {a:#x}=\"{}\"", String::from_utf8_lossy(&bytes));
            }
        }
    }
    line
}

/// Whether a command was logged fewer than `most` times since the last trigger (and counts this one).
fn native_fresh(rva: u32, most: u16) -> bool {
    let mut seen = NATIVES_FOLLOWED.lock().unwrap_or_else(|e| e.into_inner());
    match seen.iter_mut().find(|(r, _)| *r == rva) {
        Some((_, n)) if *n >= most => false,
        Some((_, n)) => {
            *n += 1;
            true
        }
        None => {
            seen.push((rva, 1));
            true
        }
    }
}

/// The trigger: this thread's last commands logged, then every script's for [`NATIVE_FOLLOW_MS`].
fn natives_follow(why: &str) {
    use std::sync::atomic::Ordering::Relaxed;
    NATIVES_FOLLOWED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let calls: Vec<NativeCall> = NATIVES.with(|r| {
        let (ring, next) = &*r.borrow();
        (0..NATIVE_RING).map(|i| ring[(next + i) % NATIVE_RING]).filter(|c| c.rva != 0).collect()
    });
    jot(format_args!("script commands: {why}; the {} before on this thread (each at most {NATIVE_DUMP_EACH} times):", calls.len()));
    for call in &calls {
        if native_fresh(call.rva, NATIVE_DUMP_EACH) {
            jot(format_args!("  before {}", native_line(call)));
        }
    }
    NATIVES_FOLLOWED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    jot(format_args!("script commands: every script's next {} s (each at most {NATIVE_FOLLOW_EACH} times):", NATIVE_FOLLOW_MS / 1000));
    NATIVES_FOLLOW_UNTIL.store(pickup_clock() + NATIVE_FOLLOW_MS, Relaxed);
}

/// A script command about to run ([`NATIVE_CALL`]): kept in this thread's ring, and logged while following.
#[cfg(windows)]
unsafe extern "C" fn trace_native(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    // hook_aligned: the interpreter's own rsp is 8 above the thunk's padding.
    let sp = stack_arguments(regs) + 8;
    // SAFETY: the interpreter's own frame at its command call (see NATIVE_CALL): the instruction's operand at
    // rsp+0x30, the program at rsp+0x50, the call context at rsp+0xa8, all written just before; the arguments
    // are on the script's stack, `nargs` of them.
    let call = unsafe {
        let ctx = sp + 0xa8;
        let args_at = std::ptr::read((ctx) as *const u64) as *const u64;
        let nargs = std::ptr::read((ctx + 0x10) as *const u32);
        let mut args = [0u64; 8];
        if !args_at.is_null() {
            for (i, a) in args.iter_mut().enumerate().take((nargs as usize).min(8)) {
                *a = std::ptr::read(args_at.add(i));
            }
        }
        NativeCall {
            at_ms: pickup_clock(),
            rva: std::ptr::read((sp + 0x30) as *const u32),
            nargs,
            nrets: std::ptr::read((ctx + 0x14) as *const u32),
            program: std::ptr::read((sp + 0x50) as *const u64),
            args,
        }
    };
    NATIVES.with(|r| {
        if let Ok(mut r) = r.try_borrow_mut() {
            let (ring, next) = &mut *r;
            ring[*next] = call;
            *next = (*next + 1) % NATIVE_RING;
        }
    });
    let until = NATIVES_FOLLOW_UNTIL.load(Relaxed);
    if until != 0 {
        if call.at_ms > until {
            NATIVES_FOLLOW_UNTIL.store(0, Relaxed);
            jot(format_args!("script commands: following ended"));
        } else if native_fresh(call.rva, NATIVE_FOLLOW_EACH) {
            jot(format_args!("  after {}", native_line(&call)));
        }
    }
}

/// Data added to a basket: its slot, the basket, and the data with what it points at.
#[cfg(windows)]
unsafe extern "C" fn trace_basket_add(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let base = GAME.get().map_or(0, |game| game.base);
    let slot = base + BASKET_TABLE + (r.rcx as u32 as i32 as isize as usize).wrapping_mul(16);
    let basket = read_u64(slot + 8).unwrap_or(0) as usize;
    let data = read_u64(r.rdx as usize).unwrap_or(0) as usize;
    let field = |at: usize| read_u64(data + at).unwrap_or(0) as usize;
    let dumps = [
        ("its slot", slot, 0x10),
        ("the basket", basket, 0x180),
        ("its rdx", r.rdx as usize, 0x20),
        ("the data", data, 0x80),
        ("the data's type", field(0), 0x40),
        ("the data's +0x18", field(0x18), 0x40),
        ("the data's +0x20", field(0x20), 0x40),
        ("the data's +0x48", field(0x48), 0x40),
        ("the +0x48's type", read_u64(field(0x48)).unwrap_or(0) as usize, 0x20),
        ("the +0x48's +8", read_u64(field(0x48) + 8).unwrap_or(0) as usize, 0x40),
        ("the +0x48's +0x28", read_u64(field(0x48) + 0x28).unwrap_or(0) as usize, 0x40),
        ("the data's +0x40", field(0x40), 0x40),
        ("the data's +0x28", field(0x28), 0x40),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("basket add", regs, &dumps, (&BASKETS_LOGGED, BASKETS_LOGGED_MOST)) };
}

/// A purchase started by a script: its id and data.
#[cfg(windows)]
unsafe extern "C" fn trace_buy_script(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let data = read_u64(r.rdx as usize).unwrap_or(0) as usize;
    let kind = read_u64(data).unwrap_or(0) as usize;
    let dumps = [("its rdx", r.rdx as usize, 0x20), ("the data", data, 0x100), ("the data's type", kind, 0x40)];
    // SAFETY: as above.
    unsafe { pickup_logged("buy script", regs, &dumps, (&BUYS_LOGGED, BUYS_LOGGED_MOST)) };
}

/// A purchase queued: the manager and the request it is made from.
#[cfg(windows)]
unsafe extern "C" fn trace_buy_submit(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let request = r.r8 as usize;
    let field = |at: usize| read_u64(request + at).unwrap_or(0) as usize;
    let dumps = [
        ("the manager", r.rcx as usize, 0x60),
        ("the request", request, 0x200),
        ("its +0x128", field(0x128), 0x60),
        ("its +0x198", field(0x198), 0x80),
        ("its +0x198's +0x18", read_u64(field(0x198) + 0x18).unwrap_or(0) as usize, 0x60),
        ("its +0x1a8", field(0x1a8), 0x60),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("buy submit", regs, &dumps, (&BUYS_LOGGED, BUYS_LOGGED_MOST)) };
}

/// A purchase's request: the request, its listeners and its status.
#[cfg(windows)]
unsafe extern "C" fn trace_buy_request(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    IN_BUY.with(|b| b.set(true));
    let request = r.rcx as usize;
    let listeners = read_u64(request + 0x198).unwrap_or(0) as usize;
    let first = read_u64(listeners).unwrap_or(0) as usize;
    let grant_object = read_u64(request + 0x38).unwrap_or(0) as usize;
    let dumps = [
        ("the request", request, 0x200),
        ("its listeners", listeners, 0x60),
        ("its first listener's object", first, 0x60),
        ("its grant's +0x10", grant_object, 0x40),
        ("its status", r.rdx as usize, 0x60),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("buy request", regs, &dumps, (&BUYS_LOGGED, BUYS_LOGGED_MOST)) };
}

/// The item type the next real purchase hands over instead of what was bought (set by [`Action::GiveGun`]); 0 for
/// none.
static PURCHASE_AS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Set while [`Action::GiveGun`] runs its basket, so [`buy_grant`] lets that purchase through unpaid.
static GIVE_FREE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The error a purchase's charge (0x2ed29c0) puts in its transaction's `+4` when it could not take the whole
/// price from the player's money (2026-12-08: every Trainer give, with $4050 on the player and no cash stack found).
const PAYMENT_NOT_COLLECTED: u32 = 0xab06_03bc;
/// A purchase's charge, `(0, item type, u32, offer, count, payment sources, status, ..)` (0x2ed29c0, read
/// 2026-12-08; five callers, the shop's purchase 0x2ed26f0 among them, which passes the request's `+0x20` as
/// the count). Its first test: a count of zero takes nothing and marks the status with [`CHARGE_SKIPPED`]
/// (0x2eb5c00, as for [`PAYMENT_NOT_COLLECTED`]).
const BUY_CHARGE: (usize, [u8; 12]) = (0x2ed_29c0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]);
/// The error a purchase's charge puts in its transaction's `+4` when it was asked for a count of zero.
const CHARGE_SKIPPED: u32 = 0x056d_f61f;
static BUY_CHARGE_HOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A purchase's charge ([`BUY_CHARGE`], always hooked): the trainer's own purchase ([`GIVE_FREE`]) is charged for
/// none of what it buys, the count the charge is asked for (its fifth argument) made zero, so the charge takes
/// nothing from the player and [`buy_grant`] clears the mark it leaves.
#[cfg(windows)]
unsafe extern "C" fn buy_charge(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    if !GIVE_FREE.load(Relaxed) {
        return;
    }
    let count = (stack_arguments(regs) + 0x28) as *mut u64;
    // SAFETY: the charge's fifth argument, in its caller's frame above the return address, on the thread making
    // the call; the caller reads the count for its grant from the request again, not from here.
    let was = unsafe { count.replace(0) };
    jot(format_args!("give gun: the charge was asked for {was} and is asked for none"));
}
static BUY_GRANT_HOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A gun [`Action::GiveGun`] bought that was not among the player's items when its basket had run: what is
/// needed to put it in a holster once it is, and the frames left to wait for it.
struct Bought {
    kind: u32,
    name: String,
    ped: usize,
    container: usize,
    inventory: usize,
    put: usize,
    frames: u32,
}
static GUN_TO_CARRY: std::sync::Mutex<Option<Bought>> = std::sync::Mutex::new(None);
/// How long a bought gun is waited for: some ten seconds of frames.
const BOUGHT_WAIT_FRAMES: u32 = 600;

/// A purchase's grant call ([`BUY_GRANT`], always hooked): when a gun was asked for, a real purchase's item
/// definition (`rdx`) swapped for that gun's, so the shop's own transaction makes, places and commits it. A real
/// purchase's status (the fifth argument) starts with its owner (0xc0100 seen); the shop screen's previews of
/// it, which never commit, with `u32::MAX` (2026-12-08). Then traced, when the pickup trace is on.
#[cfg(windows)]
unsafe extern "C" fn buy_grant(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    if PURCHASE_AS.load(Relaxed) != 0 {
        let status = read_u64(stack_arguments(regs) + 0x28).unwrap_or(0) as usize;
        if status > 0x10000 && read_u32(status).is_some_and(|owner| owner != u32::MAX) {
            let kind = PURCHASE_AS.swap(0, Relaxed);
            // The trainer's own purchase ([`Action::GiveGun`]) is free: the charge just before this (0x2ed29c0) marks
            // the transaction with PAYMENT_NOT_COLLECTED when it cannot take the whole price (its +4, set by
            // 0x2eb5c00 only while it is 0), and the purchase is then thrown away after its grant.
            // Asked for a count of zero ([`buy_charge`]) it takes nothing and leaves CHARGE_SKIPPED the same way.
            let marked = read_u32(status + 4).unwrap_or(0);
            if GIVE_FREE.load(Relaxed) && matches!(marked, PAYMENT_NOT_COLLECTED | CHARGE_SKIPPED) {
                // SAFETY: the purchase's transaction, read just now, on the game's own thread inside the purchase.
                unsafe { ((status + 4) as *mut u32).write(0) };
                jot(format_args!("purchase as: its payment was not collected ({marked:#010x}); cleared, so it goes through free"));
            } else if GIVE_FREE.load(Relaxed) {
                jot(format_args!("purchase as: the transaction's mark is {marked:#010x}, left as it is"));
            }
            // SAFETY: the thunk's registers, valid for this call.
            let bought = read_u32(unsafe { (*regs).rdx } as usize + 8).unwrap_or(0);
            match GAME.get().and_then(|game| item_definition(game.base, kind)) {
                Some(definition) => {
                    // SAFETY: as above; the thunk restores rdx from here, so the call takes this definition.
                    unsafe { (*regs).rdx = definition as u64 };
                    jot(format_args!("purchase as: bought {bought:#010x}, given {kind:#010x} (definition {definition:#x})"));
                }
                None => jot(format_args!("purchase as: no definition for {kind:#010x}; {bought:#010x} given as bought")),
            }
        }
    }
    if PICKUP_TRACE_ON.load(Relaxed) {
        // SAFETY: forwarded.
        unsafe { trace_buy_grant(regs) };
    }
}

/// A purchase's grant call: the request, the item definition, the price and the status.
#[cfg(windows)]
unsafe extern "C" fn trace_buy_grant(regs: *mut crate::callhook::Regs) {
    if !IN_BUY.with(|b| b.get()) {
        return;
    }
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let status = read_u64(stack_arguments(regs) + 0x28).unwrap_or(0) as usize;
    let dumps = [
        ("the request", r.rcx as usize, 0x40),
        ("the definition", r.rdx as usize, 0x60),
        ("its r8", r.r8 as usize, 0x40),
        ("its stack", stack_arguments(regs), 0x30),
        ("its status", status, 0x60),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("buy grant", regs, &dumps, (&BUYS_LOGGED, BUYS_LOGGED_MOST)) };
}

/// A purchase's grant applied: the result and the status.
#[cfg(windows)]
unsafe extern "C" fn trace_buy_apply(regs: *mut crate::callhook::Regs) {
    if !IN_BUY.with(|b| b.get()) {
        return;
    }
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let dumps = [("the result", r.rcx as usize, 0x80), ("the status", r.rdx as usize, 0x60)];
    // SAFETY: as above.
    unsafe { pickup_logged("buy apply", regs, &dumps, (&BUYS_LOGGED, BUYS_LOGGED_MOST)) };
}

/// A purchase handed to a listener: the listener, what it is given and the status.
#[cfg(windows)]
unsafe extern "C" fn trace_buy_deliver(regs: *mut crate::callhook::Regs) {
    if !IN_BUY.with(|b| b.get()) {
        return;
    }
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let status = read_u64(stack_arguments(regs) + 0x30).unwrap_or(0) as usize;
    let dumps = [
        ("the listener", r.rcx as usize, 0x40),
        ("its r8", r.r8 as usize, 0x60),
        ("its stack", stack_arguments(regs), 0x40),
        ("its status", status, 0x60),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("buy deliver", regs, &dumps, (&BUYS_LOGGED, BUYS_LOGGED_MOST)) };
}

/// The stack's arguments of a hooked call: from its return address's slot.
#[cfg(windows)]
fn stack_arguments(regs: *mut crate::callhook::Regs) -> usize {
    regs as usize + std::mem::offset_of!(crate::callhook::Regs, ret)
}

/// A call of [`GRANT_BUILD`]: the grant (`r8`) and what it points at.
#[cfg(windows)]
unsafe extern "C" fn trace_grant_build(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let base = TRACE_CODE.0.load(std::sync::atomic::Ordering::Relaxed).wrapping_sub(0x1000);
    let purchase = (r.ret as usize).wrapping_sub(base) == PURCHASE_GRANT_RETURN;
    IN_PURCHASE.with(|p| p.set(purchase));
    if !purchase {
        return;
    }
    let grant = r.r8 as usize;
    let made = read_u64(grant + 0x10).unwrap_or(0) as usize;
    let catalogue = read_u64(grant + 0x100).unwrap_or(0) as usize;
    let dumps = [
        ("its rdx", r.rdx as usize, 0x40),
        ("the grant", grant, 0x110),
        ("the grant's +0x10", made, 0x40),
        ("the grant's +0x100", catalogue, 0x40),
        ("its stack", stack_arguments(regs), 0x48),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("grant built", regs, &dumps, (&GRANTS_LOGGED, GRANTS_LOGGED_MOST)) };
}

/// A call of [`ITEM_MAKE`]: its arguments, the stack's included.
#[cfg(windows)]
unsafe extern "C" fn trace_item_make(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    if !IN_PURCHASE.with(|p| p.replace(false)) {
        return;
    }
    let dumps = [
        ("its rdx", r.rdx as usize, 0x40),
        ("its r9", r.r9 as usize, 0x80),
        ("its stack", stack_arguments(regs), 0x48),
    ];
    // SAFETY: as above.
    unsafe { pickup_logged("item made", regs, &dumps, (&GRANTS_LOGGED, GRANTS_LOGGED_MOST)) };
}

/// Build requests the pickup trace logs at most.
const BUILDS_LOGGED_MOST: usize = 40;
static BUILDS_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Takes the pickup trace logs at most.
const PICKUP_LOGGED_MOST: usize = 40;
static PICKUP_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Whether the pickup trace is on, so [`Game::work`] watches the slots.
static PICKUP_TRACE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Milliseconds since the pickup trace's first look at the clock.
fn pickup_clock() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Hooks [`PICKUP_TAKE`] and [`ITEM_MOVE`] with routines that only log.
///
/// # Safety
/// `game` is the title's mapped executable, and none of its code runs yet.
#[cfg(windows)]
unsafe fn hook_pickup_trace(game: &Game) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    // The image's .text: rva 0x1000, 0x5f3f966 bytes in this build.
    TRACE_CODE.0.store(game.base + 0x1000, Relaxed);
    TRACE_CODE.1.store(game.base + 0x1000 + 0x5f3_f966, Relaxed);
    PICKUP_TRACE_ON.store(true, Relaxed);
    let (rva, prologue) = PICKUP_TAKE;
    // SAFETY: forwarded from this function's contract; hook_entry checks the prologue first.
    unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_pickup) }.map_err(|e| format!("{rva:#x}: {e}"))?;
    let (rva, prologue) = ITEM_MOVE;
    // SAFETY: as above.
    unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_item_move) }.map_err(|e| format!("{rva:#x}: {e}"))?;
    let (rva, prologue) = ID_MAKE;
    // SAFETY: as above. Not taking it leaves the rest of the trace.
    if let Err(e) = unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_id_make) } {
        jot(format_args!("pickup trace: id makes not traced: {rva:#x}: {e}"));
    }
    for (rva, prologue, before) in [
        (GRANT_BUILD.0, GRANT_BUILD.1, trace_grant_build as crate::callhook::Before),
        (ITEM_MAKE.0, ITEM_MAKE.1, trace_item_make),
    ] {
        // SAFETY: as above. Not taking it leaves the rest of the trace.
        if let Err(e) = unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, before) } {
            jot(format_args!("pickup trace: {rva:#x} not traced: {e}"));
        }
    }
    for (rva, prologue, before) in [
        (BUY_REQUEST.0, &BUY_REQUEST.1[..], trace_buy_request as crate::callhook::Before),
        (BUY_APPLY.0, &BUY_APPLY.1[..], trace_buy_apply),
        (BUY_SCRIPT.0, &BUY_SCRIPT.1[..], trace_buy_script),
        (BUY_SUBMIT.0, &BUY_SUBMIT.1[..], trace_buy_submit),
        (BASKET_MAKE.0, &BASKET_MAKE.1[..], trace_basket_make),
        (BASKET_ADD.0, &BASKET_ADD.1[..], trace_basket_add),
        (BUY_DELIVER.0, &BUY_DELIVER.1[..], trace_buy_deliver),
    ] {
        // SAFETY: as above. Not taking it leaves the rest of the trace.
        match unsafe { crate::callhook::hook_entry(game.base + rva, prologue, before) } {
            Ok(_) if rva == BASKET_MAKE.0 => BASKET_MAKE_HOOKED.store(true, Relaxed),
            Ok(_) if rva == BASKET_ADD.0 => BASKET_ADD_HOOKED.store(true, Relaxed),
            Ok(_) => {}
            Err(e) => jot(format_args!("pickup trace: {rva:#x} not traced: {e}")),
        }
    }
    let (rva, prologue) = NATIVE_CALL;
    // SAFETY: as above. Not taking it leaves the rest of the trace.
    if let Err(e) = unsafe { crate::callhook::hook_aligned(game.base + rva, &prologue, trace_native) } {
        jot(format_args!("pickup trace: script commands not traced: {rva:#x}: {e}"));
    }
    let (rva, prologue) = BUILD_REQUEST;
    // SAFETY: as above. Not taking it leaves the rest of the trace.
    if let Err(e) = unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_build_request) } {
        jot(format_args!("pickup trace: build requests not traced: {rva:#x}: {e}"));
    }
    let (rva, prologue) = HOLD_ITEM;
    // SAFETY: as above. Not taking it leaves the rest of the trace.
    if let Err(e) = unsafe { crate::callhook::hook_entry(game.base + rva, &prologue, trace_hold_item) } {
        jot(format_args!("pickup trace: hold calls not traced: {rva:#x}: {e}"));
    }
    for (rva, prologue, before) in [
        (SLOT_SET.0, &SLOT_SET.1[..], trace_slot_set as crate::callhook::Before),
        (SLOT_BATCH.0, &SLOT_BATCH.1[..], trace_slot_changes),
    ] {
        // SAFETY: as above. Not taking it leaves the rest of the trace.
        if let Err(e) = unsafe { crate::callhook::hook_entry(game.base + rva, prologue, before) } {
            jot(format_args!("pickup trace: {rva:#x} not traced: {e}"));
        }
    }
    Ok(())
}

/// One call of the pickup trace: its callers, then each `(what, address, length)` dumped when it reads.
#[cfg(windows)]
unsafe fn pickup_logged(
    tag: &str,
    regs: *mut crate::callhook::Regs,
    dumps: &[(&str, usize, usize)],
    (count, most): (&std::sync::atomic::AtomicUsize, usize),
) {
    use std::sync::atomic::Ordering::Relaxed;
    if count.fetch_add(1, Relaxed) >= most {
        return;
    }
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, Relaxed);
    let base = TRACE_CODE.0.load(Relaxed).wrapping_sub(0x1000);
    let player = read_u64(base + PLAYER_PED_AT).unwrap_or(0);
    // Each call its own key, so a chain seen before is still logged.
    // SAFETY: forwarded from this function's contract.
    unsafe { trace_as(0x1000 + n, &format!("pickup trace #{n}: {tag} (player {player:#x})"), regs) };
    for (what, at, len) in dumps {
        if *at > 0x10000 {
            dump_bytes(&format!("pickup trace #{n}: {what}"), *at, *len);
        }
    }
}

/// The pickup's take ([`PICKUP_TAKE`]): its state (`rcx`) and the object at its `+0x10`.
#[cfg(windows)]
unsafe extern "C" fn trace_pickup(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let state = unsafe { (*regs).rcx } as usize;
    let object = read_u64(state + 0x10).unwrap_or(0) as usize;
    // SAFETY: as above.
    unsafe {
        pickup_logged(
            "pickup taken",
            regs,
            &[("its state", state, 0x100), ("the object at +0x10", object, 0x200)],
            (&PICKUP_LOGGED, PICKUP_LOGGED_MOST),
        )
    };
}

/// What puts an item in one of the six slots (read 2026-12-08). The item managers report slot changes in
/// batches, `(holder, batch)` (0x11390a0): the batch's `+0x34` counts its 0x48-byte changes at `[+0x38]`, each
/// with the slot left at `+0x20`, the slot taken at `+0x2c` (`u32::MAX` none) and a block at `+0x30`; a slot
/// taken goes to 0x25254e0 and one only left to 0x535610. Both end in the slot's setter, `(inventory + 0x58,
/// item, info)` (0x535b00, through 0x535a20): `item` is `{u32 0 to set, key at +8, slot at +0x20}`, and the
/// setter finds or makes the key's record (0x13457d0), puts it in the slot's entry (`+8`) and copies `info`,
/// `{u32, u32, u64}`, to the entry's `+0x10`. The game then builds every slot's unbuilt weapon by itself
/// (0x2069ec0). [`HOLD_ITEM`] alone built an Assault Rifle that stood at the player's feet in no slot, so the
/// setter is the missing step. A take from a car's boot traced (2026-12-08) showed `info` to be the slot's, not
/// the gun's: one hash a holster and a pointer to an object of the ped's; [`PUT_IN_SLOT`] works both out.
const SLOT_SET: (usize, [u8; 9]) = (0x53_5b00, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53]);
const SLOT_BATCH: (usize, [u8; 12]) = (0x113_90a0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]);
const SLOT_SETS_LOGGED_MOST: usize = 60;
static SLOT_SETS_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SLOT_BATCHES_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Whether `holder`'s first word is the player's inventory component (its `+8` the player's ped, low bits
/// masked as the game masks them).
#[cfg(windows)]
fn of_player(holder: usize) -> bool {
    let base = TRACE_CODE.0.load(std::sync::atomic::Ordering::Relaxed).wrapping_sub(0x1000);
    let ped = |inventory: u64| read_u64(inventory as usize + 8).map(|p| p & !0xf);
    holder > 0x10000 && read_u64(holder).is_some_and(|i| i > 0x10000 && ped(i) == read_u64(base + PLAYER_PED_AT))
}

/// A slot of the player's set or cleared ([`SLOT_SET`]): the item and the info, and its callers.
#[cfg(windows)]
unsafe extern "C" fn trace_slot_set(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let (part, item, info) = unsafe { ((*regs).rcx as usize, (*regs).rdx as usize, (*regs).r8 as usize) };
    if !of_player(part) {
        return;
    }
    // SAFETY: as above.
    unsafe { pickup_logged("slot set", regs, &[("its item", item, 0x38), ("its info", info, 0x10)], (&SLOT_SETS_LOGGED, SLOT_SETS_LOGGED_MOST)) };
}

/// A batch of slot changes for the player ([`SLOT_BATCH`]): the batch, its first changes, and its callers.
#[cfg(windows)]
unsafe extern "C" fn trace_slot_changes(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let (holder, batch) = unsafe { ((*regs).rcx as usize, (*regs).rdx as usize) };
    if !of_player(holder) {
        return;
    }
    let count = read_u32(batch + 0x34).unwrap_or(0) as usize;
    let changes = read_u64(batch + 0x38).unwrap_or(0) as usize;
    // SAFETY: as above.
    unsafe {
        pickup_logged(
            "slot changes",
            regs,
            &[("the batch", batch, 0x40), ("its changes", changes, 0x48 * count.clamp(1, 4))],
            (&SLOT_BATCHES_LOGGED, SLOT_SETS_LOGGED_MOST),
        )
    };
}

/// Hold calls the pickup trace logs at most.
const HOLDS_LOGGED_MOST: usize = 40;
static HOLDS_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The game asked to carry an owned item ([`HOLD_ITEM`]): the player's only, its key (`rdx`) and its callers,
/// which name the code that puts a bought, stored or picked up gun in a slot.
#[cfg(windows)]
unsafe extern "C" fn trace_hold_item(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let (inventory, key) = unsafe { ((*regs).rcx as usize, (*regs).rdx as usize) };
    let base = TRACE_CODE.0.load(std::sync::atomic::Ordering::Relaxed).wrapping_sub(0x1000);
    if inventory < 0x10000 || read_u64(inventory + 8) != read_u64(base + PLAYER_PED_AT) {
        return;
    }
    // SAFETY: as above.
    unsafe { pickup_logged("hold asked", regs, &[("its key", key, 0x18)], (&HOLDS_LOGGED, HOLDS_LOGGED_MOST)) };
}

/// A request to build a weapon from its item record ([`BUILD_REQUEST`]): `rcx` and the record (`rdx`).
#[cfg(windows)]
unsafe extern "C" fn trace_build_request(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let (first, record) = unsafe { ((*regs).rcx as usize, (*regs).rdx as usize) };
    // Only the player's: armed peds' builds spent the log by 602 s of the first run with this (2026-12-08).
    let base = TRACE_CODE.0.load(std::sync::atomic::Ordering::Relaxed).wrapping_sub(0x1000);
    if read_u64(base + PLAYER_PED_AT).unwrap_or(0) as usize != first {
        return;
    }
    // SAFETY: as above.
    unsafe {
        pickup_logged(
            "weapon build asked",
            regs,
            &[("its rcx", first, 0x40), ("the record", record, 0x80)],
            (&BUILDS_LOGGED, BUILDS_LOGGED_MOST),
        )
    };
}

/// One call of [`ITEM_MOVE`] kept for [`note_slots`]: when (ms of [`pickup_clock`]), `rcx`, `rdx`, `r8`, `r9`,
/// its callers, and the weapon hash the moved object holds at `+0x6b8` when it is a weapon object.
#[cfg(windows)]
struct Move {
    at_ms: u64,
    args: [u64; 4],
    chain: Vec<u32>,
    hash: u32,
}
/// How long, and how many, item moves are kept.
const RECENT_MOVES_MS: u64 = 3000;
const RECENT_MOVES_MOST: usize = 128;
#[cfg(windows)]
static RECENT_MOVES: std::sync::Mutex<std::collections::VecDeque<Move>> = std::sync::Mutex::new(std::collections::VecDeque::new());

/// The move of an item into an inventory ([`ITEM_MOVE`]): kept, not logged, until a slot changes.
#[cfg(windows)]
unsafe extern "C" fn trace_item_move(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let now = pickup_clock();
    // SAFETY: as above.
    let chain = unsafe { call_chain(regs) };
    let hash = read_u32(r.rcx as usize + WEAPON_HASH_AT).unwrap_or(0);
    let mut kept = RECENT_MOVES.lock().unwrap_or_else(|e| e.into_inner());
    while kept.front().is_some_and(|m| now.saturating_sub(m.at_ms) > RECENT_MOVES_MS) || kept.len() >= RECENT_MOVES_MOST {
        kept.pop_front();
    }
    kept.push_back(Move { at_ms: now, args: [r.rcx, r.rdx, r.r8, r.r9], chain, hash });
}

/// The player's weapon slots, as the game's slot walk (0x243c3f0) finds them: the ped's id (`+0x9c`) gives its
/// inventory component, whose six 40-byte entries from `+0x88` are slots 0, 1, 2, 3, 9 and 10:
/// `{object, object, ?, ?, slot, 1}`. The object's `+0x18` is the weapon entity's handle; the entity's id
/// (`+0x9c` in its pool) gives its weapon component, whose `+0x1f08` is the weapon object, its hash at `+0x6b8`.
/// Dropping a gun zeroed its entry, and picking it up put the same handle and weapon object back, in another
/// slot (2026-12-08). Read only.
const SLOTS: usize = 6;
const SLOT_NUMBERS: [u32; SLOTS] = [0, 1, 2, 3, 9, 10];
const SLOTS_AT: usize = 0x88;
const SLOT_BYTES: usize = 40;
const WEAPON_HASH_AT: usize = 0x6b8;
/// The ped's inventory component and the weapon entity's weapon component: `(kind bits, stride, map, add,
/// pools, pool base, pool stride)`, the game's component lookup.
const INVENTORY_COMPONENT: (u32, usize, usize, usize, usize, usize, usize) = (0x6_0000, 0xabb_eecc, 0xabb_eed8, 0x19, 0xabb_eee8, 0x190, 0x198);
const WEAPON_COMPONENT: (u32, usize, usize, usize, usize, usize, usize) = (0x8_0000, 0xabb_e024, 0xabb_e030, 0x1d, 0xabb_e040, 0x1d0, 0x1d8);
/// The weapon entities' pool (storage, stride `+8`, flags `+0x28`, mask `+0x30`) and the weapon object in the
/// weapon component.
const WEAPON_POOL: usize = 0xabb_e2e8;
const WEAPON_OBJECT_AT: usize = 0x1f08;
/// Slot changes the pickup trace logs at most.
const SLOT_CHANGES_MOST: usize = 30;
#[cfg(windows)]
static SLOTS_SEEN: std::sync::Mutex<Option<[[u8; SLOT_BYTES]; SLOTS]>> = std::sync::Mutex::new(None);
static SLOT_CHANGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The component of `kind` for the entity `id`, by the game's lookup.
#[cfg(windows)]
fn component(base: usize, id: u32, (kind, stride, map, add, pools, at, size): (u32, usize, usize, usize, usize, usize, usize)) -> Option<usize> {
    if id & 0x3e_0000 != kind {
        return None;
    }
    let i = (id & 0x1_ffff) as usize * read_u32(base + stride)? as usize + add;
    let mut w = [0u8; 2];
    if !read(read_u64(base + map)? as usize + 2 * i, &mut w) {
        return None;
    }
    let w = u16::from_le_bytes(w);
    if w == 0xffff {
        return None;
    }
    let c = read_u64(base + pools)? as usize;
    Some(w as usize * read_u64(c + size)? as usize + read_u64(c + at)? as usize)
}

/// An item record: `+0` its key's high word, `+0x18` its weapon entity's handle (0x1ffff before the game
/// builds it), `+0x20` its name object, `+0x28` its item type, `+0x40` its build ticket (`u32::MAX` none).
const RECORD_HANDLE_AT: usize = 0x18;
const RECORD_TYPE_AT: usize = 0x28;
const RECORD_TICKET_AT: usize = 0x40;
const RECORD_KEY_HIGH: u64 = 1 << 63;

/// A weapon's name object (the item record's `+0x20`, the inventory stack's `+0x78`): `+0x10` its catalogue
/// record, whose `+0xc` is the weapon hash the game builds from, `+0x20` the item type. The inventory stack's
/// `+0x38` is its item definition (a row of the item table, from its `+8`). Read 2026-12-08: the build request
/// 0x170c1c0 finds the stack by the record's key (0x1138160 -> 0x54164a0) and takes its name object.
const STACK_DEFINITION_AT: usize = 0x38;
/// The ped's item component (`0x50ab0f0`), whose `[+0x18] -> [+0x10]` is the map of its items by key: `+0x60`
/// its group count, `+0x68` its groups, each 16 control bytes and 16 slots of `{key, key, item}`.
const ITEMS_COMPONENT: (u32, usize, usize, usize, usize, usize, usize) = (0x6_0000, 0xabb_eecc, 0xabb_eed8, 0x26, 0xabb_eee8, 0x260, 0x268);
/// The ped's stamina component (found 2026-12-10 by recording the player sprinting: it fell from 68 to 43
/// and came back): `+0x50` the most it holds, `+0x58` what is left, `+0x98` what was spent. The game writes
/// what is left each frame as the most less what was spent (2026-12-10: with only what is left kept full it
/// wrote 12.98 over it, 55.02 spent of 68), so both are set.
const STAMINA_COMPONENT: (u32, usize, usize, usize, usize, usize, usize) = (0x6_0000, 0xabb_eecc, 0xabb_eed8, 0x44, 0xabb_eee8, 0x440, 0x448);
const STAMINA_MOST_AT: usize = 0x50;
const STAMINA_SPENT_AT: usize = 0x98;
/// The ped component whose `+0x70` points at the player's focus meter (found 2026-12-10 by comparing the
/// game's memory with focus full, empty, full and empty: 20 when full, climbing back at about 0.2 a
/// second). The meter: `+0x18` its own address, `+0x44` the most it holds, `+0x48` what is left.
const FOCUS_COMPONENT: (u32, usize, usize, usize, usize, usize, usize) = (0x6_0000, 0xabb_eecc, 0xabb_eed8, 0x41, 0xabb_eee8, 0x410, 0x418);
const FOCUS_METER_AT: usize = 0x70;
const FOCUS_SELF_AT: usize = 0x18;
const FOCUS_MOST_AT: usize = 0x44;
const FOCUS_AT: usize = 0x48;
const STAMINA_AT: usize = 0x58;
const ITEM_GROUP_BYTES: usize = 0x190;
/// The item table: `[image + this]`, `+0x58` rows of 0x68 bytes sorted by their `u32` key, `+0x60` their count
/// (a u16); lookup 0xb1ed80.
const ITEM_TABLE: usize = 0xabb_75a0;
const ITEM_ROW_BYTES: usize = 0x68;

/// The item definition of an item type, as an inventory stack points at it: its row of the item table, `+8`.
#[cfg(windows)]
fn item_definition(base: usize, kind: u32) -> Option<usize> {
    let table = read_u64(base + ITEM_TABLE)? as usize;
    let rows = read_u64(table + 0x58)? as usize;
    let mut count = [0u8; 2];
    if !read(table + 0x60, &mut count) {
        return None;
    }
    let (mut low, mut high) = (0usize, u16::from_le_bytes(count) as usize);
    while low < high {
        let mid = (low + high) / 2;
        let k = read_u32(rows + mid * ITEM_ROW_BYTES)?;
        match k.cmp(&kind) {
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
            std::cmp::Ordering::Equal => return Some(rows + mid * ITEM_ROW_BYTES + 8),
        }
    }
    None
}

/// The game's own way to carry an item the ped owns, `(inventory component, key) -> build ticket` (0x599fa90,
/// read 2026-12-08): the key is `{1 << 63, id, u32 0}`. It finds or makes the inventory's item record of that
/// key (0x13457d0: the owned stack by 0x1138160 in the ped's item map, a 0x48-byte record pushed on the list at
/// the component's `+0x17c`/`+0x180`), clears the record's `+0x44`, and asks for the weapon's build
/// ([`BUILD_REQUEST`], through 0x599faf0), whose callback (0x2564f90 -> 0x25650c0) gives the built weapon to
/// the ped. It returns the build's ticket, or -1: no such item, or its weapon stands already. Sixteen callers,
/// among them script commands (0x44f0cd0, 0x44f0f70, 0x44d5ce0) and deferred commands that pass a key and a
/// zero (0x37067e0, 0x44f1350). The trainer's replay of the shop's two baskets made the owned stacks and no build
/// was ever asked after it (2026-12-08). Called alone it builds the weapon and fills no slot (tested that day);
/// [`PUT_IN_SLOT`] is what fills one.
const HOLD_ITEM: (usize, [u8; 10]) = (0x599_fa90, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0x3a, 0x00]);
/// The game's own way to put an item the ped owns in one of its slots, `(inventory + 0x10, key, slot, options)
/// -> whether it did` (0x532b80, read 2026-12-08; it copies both blocks and calls 0x5332f0). Fifty-four callers,
/// among them the take from a car's boot that was traced (0x2f79960: the inventory by the ped's id, the key at
/// the stack's `+0x20`, the slot asked) and a script command (0x4a584b0). It checks the item (0x1a84c40: the
/// ped must own it), takes the weapon already built for the key's record if there is one, works out the
/// slot's changes (0x11396e0) and reports them ([`SLOT_BATCH`]), which ends in the slot's setter
/// ([`SLOT_SET`]); the game then builds the slot's weapon by itself. The options are 0x30 bytes, and the
/// three callers read start from the same ones: `u32 3` at `+4`, the bytes at `+0xd` and `+0xe` set, the rest
/// zero (`+0x18` a weapon already built, or none). Nothing read in it refuses a long gun a sidearm's holster,
/// so the holster is chosen here ([`TAG_SMALL`]).
///
/// What is not a gun does not go in a holster. Brass knuckles asked into slot 3 were taken (it returned 1) and
/// taken out again within the same call, and a knife was never tried there (2026-12-08, the log of that run).
/// The wheel's own pick of a sticky bomb and of a hunting knife, traced in the same run, was this call with
/// slot 0, the hand (0x4aa2f10, which takes slots 0, 1 and 14 to 17 only; its call is at 0x4aa30ae): the gun
/// held went back to its holster first, by the game. Its options are the same but for `u32 2` at `+0` (0 when
/// its caller wants it at once, 1 on a flag of the ped's). The take from a boot passes the slot it was asked
/// straight on, with nothing emptied before it, which is why a full holster is asked for here too; that the
/// call makes the gun in it give way is read from that, and not yet seen.
const PUT_IN_SLOT: (usize, [u8; 9]) = (0x53_2b80, [0x48, 0x83, 0xec, 0x68, 0xc4, 0xc1, 0x7c, 0x10, 0x01]);
/// The holsters, as the slots number them: two for sidearms and two for long guns (slots 0 and 1 are the hands).
const SIDEARM_HOLSTERS: [u32; 2] = [2, 3];
const LONG_HOLSTERS: [u32; 2] = [9, 10];
/// The hand, as the slots number it: where the wheel puts what it is asked for ([`PUT_IN_SLOT`]).
const HAND: u32 = 0;
/// A stack's name object, whose `+0x74` is the item's tags, a bit set (the game's test of one is 0x50e1330).
const STACK_NAME_AT: usize = 0x78;
const NAME_TAGS_AT: usize = 0x74;
/// Tags the guns carried differed by (read live 2026-12-08, one save, some sixty guns owned): the two in the
/// sidearm holsters and every other pistol and machine pistol had 0x8c and not 0x90; the two in the long
/// holsters and every other rifle, shotgun, sniper and launcher had 0x90 and not 0x8c. That the game picks the
/// holster by these two is an inference from that, not something read in its code.
const TAG_SMALL: u32 = 0x8c;
const TAG_LONG: u32 = 0x90;
/// The inventory component's vtable (`+8` its ped, `+0x58` the part the slot code works on, `+0x88` the slots).
const INVENTORY_VTABLE: usize = 0x651_f5b0;
/// An owned stack in the ped's item map: `+0` this vtable, `+0x10` flags, `+0x28` its key's id, `+0x30` its
/// container, `+0x38` its definition (the item type 8 bytes before it), `+0x50` the slot it is carried in
/// (`u32::MAX` none), `+0x5c` its manager's id.
const ITEM_STACK_VTABLE: usize = 0x639_6a60;
const STACK_FLAGS_AT: usize = 0x10;
const STACK_CONTAINER_AT: usize = 0x30;
const STACK_SLOT_AT: usize = 0x50;

/// Every stack in the ped's item map: its key and where it is.
#[cfg(windows)]
fn owned_stacks(base: usize, ped: usize) -> Vec<([u64; 2], usize)> {
    let mut found = Vec::new();
    let map = || {
        let items = read_u64(read_u64(component(base, read_u32(ped + 0x9c)?, ITEMS_COMPONENT)? + 0x18)? as usize + 0x10)? as usize;
        Some((read_u32(items + 0x60)? as usize, read_u64(items + 0x68)? as usize))
    };
    let Some((groups, at)) = map() else { return found };
    if groups > 0x1_0000 {
        return found;
    }
    let mut group = [0u8; ITEM_GROUP_BYTES];
    for g in 0..groups {
        if !read(at + g * ITEM_GROUP_BYTES, &mut group) {
            break;
        }
        for (n, slot) in group[0x10..].chunks_exact(24).enumerate() {
            // A control byte with its top bit set is an empty place.
            if group[n] & 0x80 != 0 {
                continue;
            }
            let word = |i: usize| u64::from_le_bytes(slot[8 * i..8 * i + 8].try_into().unwrap_or_default());
            let stack = word(2) as usize;
            if stack > 0x10000 && read_u64(stack) == Some((base + ITEM_STACK_VTABLE) as u64) {
                found.push(([word(0), word(1)], stack));
            }
        }
    }
    found
}

/// The item type of an owned stack, from its definition.
#[cfg(windows)]
fn stack_type(stack: usize) -> Option<u32> {
    let definition = read_u64(stack + STACK_DEFINITION_AT)? as usize;
    (definition > 0x10000).then(|| read_u32(definition - 8)).flatten()
}

/// The key and the stack of a gun of this type the ped owns in this container (its purchase manager's), if it
/// owns one.
#[cfg(windows)]
fn owned_gun(base: usize, ped: usize, container: usize, kind: u32) -> Option<([u64; 2], usize)> {
    owned_stacks(base, ped)
        .into_iter()
        .find(|(key, stack)| {
            key[0] == RECORD_KEY_HIGH && read_u64(stack + STACK_CONTAINER_AT) == Some(container as u64) && stack_type(*stack) == Some(kind)
        })
}

/// Whether the item of this stack has this tag ([`NAME_TAGS_AT`]).
#[cfg(windows)]
fn stack_tagged(stack: usize, tag: u32) -> bool {
    let Some(name) = read_u64(stack + STACK_NAME_AT).filter(|n| *n > 0x10000) else { return false };
    read_u32(name as usize + NAME_TAGS_AT + (tag as usize / 32) * 4).is_some_and(|word| word >> (tag % 32) & 1 == 1)
}

/// The player's loadout written to the log: the six slots, then every gun owned, with its key, its flags, the
/// slot its stack names and which of the two containers holds it. Read only; what to look at when a gun given
/// or bought is not on the wheel.
#[cfg(windows)]
fn jot_loadout(base: usize, ped: usize, inventory: usize, container: usize) {
    let named = |kind: u32| known_gun_types().iter().find(|(k, _)| *k == kind).map(|(_, n)| n.clone());
    for (n, number) in SLOT_NUMBERS.iter().enumerate() {
        let record = read_u64(inventory + SLOTS_AT + n * SLOT_BYTES + 8).unwrap_or(0) as usize;
        if record < 0x10000 {
            jot(format_args!("loadout: slot {number}: empty"));
            continue;
        }
        let kind = read_u32(record + RECORD_TYPE_AT).unwrap_or(0);
        jot(format_args!(
            "loadout: slot {number}: {} ({kind:#010x}), key {:#x}, weapon handle {:#x}, build ticket {:#x}",
            named(kind).unwrap_or_else(|| "?".into()),
            read_u64(record + 8).unwrap_or(0),
            read_u32(record + RECORD_HANDLE_AT).unwrap_or(0),
            read_u32(record + RECORD_TICKET_AT).unwrap_or(0),
        ));
    }
    let (count, list) = (read_u32(inventory + 0x17c).unwrap_or(0), read_u64(inventory + 0x180).unwrap_or(0));
    jot(format_args!("loadout: the inventory keeps {count} item records, at {list:#x}"));
    for (key, stack) in owned_stacks(base, ped) {
        let Some(kind) = stack_type(stack) else { continue };
        let Some(name) = named(kind) else { continue };
        jot(format_args!(
            "loadout: owns {name} ({kind:#010x}), key {:#x}, flags {:#x}, slot {:#x}, in {} container, stack {stack:#x}",
            key[1],
            read_u64(stack + STACK_FLAGS_AT).unwrap_or(0),
            read_u32(stack + STACK_SLOT_AT).unwrap_or(0),
            if read_u64(stack + STACK_CONTAINER_AT) == Some(container as u64) { "the purchase" } else { "the other" },
        ));
    }
}

/// Asks the game to carry the owned item of this key ([`PUT_IN_SLOT`]). A gun goes in a holster of its size: a
/// free one if there is one, else the second, whose gun makes way (it stays the player's). Anything else, a
/// knife or a grenade, goes in the hand, as it does from the wheel.
///
/// # Safety
/// On the title's thread; `put` is the title's put-in-slot call and `inventory` the player's inventory component.
#[cfg(windows)]
unsafe fn carry_gun(put: usize, inventory: usize, key: [u64; 2], stack: usize, name: &str) -> Result<String, String> {
    let (small, long) = (stack_tagged(stack, TAG_SMALL), stack_tagged(stack, TAG_LONG));
    let (holsters, which): (&[u32], &str) = match (small, long) {
        (true, false) => (&SIDEARM_HOLSTERS, "sidearm holsters (slots 2 and 3)"),
        (false, true) => (&LONG_HOLSTERS, "long-gun holsters (slots 9 and 10)"),
        _ => (&[], "hand"),
    };
    let (mut free, mut full) = (Vec::new(), Vec::new());
    for (n, number) in SLOT_NUMBERS.iter().enumerate() {
        let record = read_u64(inventory + SLOTS_AT + n * SLOT_BYTES + 8).unwrap_or(0) as usize;
        if record >= 0x10000 && read_u64(record + 8) == Some(key[1]) {
            return Ok(if *number == HAND { format!("{name} is in your hand already") } else { format!("{name} is in slot {number} already") });
        }
        if !holsters.contains(number) {
            continue;
        }
        if record < 0x10000 {
            free.push(*number);
        } else {
            let kind = read_u32(record + RECORD_TYPE_AT).unwrap_or(0);
            let held = known_gun_types().iter().find(|(k, _)| *k == kind).map_or_else(|| format!("{kind:#010x}"), |(_, n)| n.clone());
            full.push((*number, held));
        }
    }
    jot(format_args!("give gun: {name}, key {:#x}: small {small}, long {long}, free of its {which}: {free:?}, full: {full:?}", key[1]));
    // SAFETY: the title's function at that place, with the signature its callers use; only `al` of what it
    // returns means anything.
    let put = unsafe { std::mem::transmute::<usize, unsafe extern "win64" fn(usize, *const [u64; 2], u32, *const [u8; 0x30]) -> u8>(put) };
    // The options every caller read starts from ([`PUT_IN_SLOT`]).
    let mut options = [0u8; 0x30];
    (options[4], options[0xd], options[0xe]) = (3, 1, 1);
    if holsters.is_empty() {
        // As the wheel asks for it.
        options[0] = 2;
        // SAFETY: as below.
        let took = unsafe { put(inventory + 0x10, &key, HAND, &options) };
        jot(format_args!("give gun: put {name}, key {:#x}, in the hand: {took}", key[1]));
        return if took != 0 { Ok(format!("{name} put in your hand")) } else { Err(format!("{name} is yours, but the game would not put it in your hand")) };
    }
    // The free holsters first; with none, the second holster, whose gun makes way.
    let replaced = if free.is_empty() { full.pop() } else { None };
    let tries: Vec<u32> = if let Some((slot, _)) = &replaced { vec![*slot] } else { free.clone() };
    for slot in tries.iter().copied() {
        // SAFETY: forwarded from this function's contract; the key and the options are copied by the call and
        // outlive it, and the holder is the inventory's own, as its callers pass it.
        let took = unsafe { put(inventory + 0x10, &key, slot, &options) };
        jot(format_args!("give gun: put {name}, key {:#x}, in slot {slot}: {took}", key[1]));
        if took != 0 {
            return Ok(match &replaced {
                Some((_, held)) => format!("{name} put in slot {slot}, in place of {held}"),
                None => format!("{name} put in slot {slot}"),
            });
        }
    }
    Err(match &replaced {
        Some((slot, held)) => format!("{name} is yours, but the game would not swap it for {held} in slot {slot}: put a gun away and ask again"),
        None => format!("{name} is yours, but the game would not take it in {free:?} of its {which}"),
    })
}

/// The weapon in a slot entry: its handle, weapon object and hash.
#[cfg(windows)]
fn slot_weapon(base: usize, entry: &[u8; SLOT_BYTES]) -> Option<(u32, usize, u32)> {
    let object = u64::from_le_bytes(entry[8..16].try_into().ok()?) as usize;
    if object < 0x10000 {
        return None;
    }
    let handle = read_u32(object + 0x18)?;
    let pool = read_u64(base + WEAPON_POOL)? as usize;
    let (storage, stride) = (read_u64(pool)? as usize, read_u32(pool + 8)? as usize);
    let (flags, mask) = (read_u64(pool + 0x28)? as usize, read_u32(pool + 0x30)?);
    let i = (handle & 0x1_ffff) as usize;
    let f = read_u32(flags + 4 * i)?;
    if handle == 0x1_ffff || mask & !f != 0 || f & 0x7fe_0000 != handle & 0xfffe_0000 {
        return Some((handle, 0, 0));
    }
    let id = read_u32(storage + i * stride + 0x9c)?;
    let weapon = read_u64(component(base, id, WEAPON_COMPONENT)? + WEAPON_OBJECT_AT)? as usize;
    Some((handle, weapon, read_u32(weapon + WEAPON_HASH_AT).unwrap_or(0)))
}

/// Logs a change of the player's weapon slots, with the item moves of the [`RECENT_MOVES_MS`] before it.
#[cfg(windows)]
fn note_slots(base: usize, ped: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    let Some(inventory) = read_u32(ped + 0x9c).and_then(|id| component(base, id, INVENTORY_COMPONENT)) else {
        return;
    };
    let mut raw = [0u8; SLOT_BYTES * SLOTS];
    if !read(inventory + SLOTS_AT, &mut raw) {
        return;
    }
    let mut now = [[0u8; SLOT_BYTES]; SLOTS];
    for (slot, bytes) in now.iter_mut().zip(raw.chunks_exact(SLOT_BYTES)) {
        slot.copy_from_slice(bytes);
    }
    let mut seen = SLOTS_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let before = seen.replace(now);
    let describe = |entry: &[u8; SLOT_BYTES]| match slot_weapon(base, entry) {
        Some((handle, weapon, hash)) => format!("handle {handle:#x} weapon {weapon:#x} hash {hash:#010x}"),
        None => "empty".to_string(),
    };
    let Some(before) = before else {
        for (n, entry) in SLOT_NUMBERS.iter().zip(&now) {
            jot(format_args!("slot trace: inventory {inventory:#x} slot {n}: {}", describe(entry)));
        }
        return;
    };
    if before == now || SLOT_CHANGES.fetch_add(1, Relaxed) >= SLOT_CHANGES_MOST {
        return;
    }
    let clock = pickup_clock();
    let mut weapons = Vec::new();
    for ((n, old), new) in SLOT_NUMBERS.iter().zip(&before).zip(&now) {
        if old == new {
            continue;
        }
        jot(format_args!(
            "slot trace: slot {n} was {} now {} (entry {})",
            describe(old),
            describe(new),
            new.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ));
        if let Some((_, weapon, _)) = slot_weapon(base, new) {
            weapons.push(weapon);
        }
        let object = u64::from_le_bytes(new[..8].try_into().unwrap_or_default()) as usize;
        if object > 0x10000 {
            dump_bytes(&format!("slot trace: slot {n}'s first object"), object, 0x80);
            let old_object = u64::from_le_bytes(old[..8].try_into().unwrap_or_default()) as usize;
            if old_object != object
                && read_u64(object) == Some(STACK_KEY_HIGH)
                && let Some(id) = read_u64(object + 8)
            {
                note_record_made(object, id);
            }
        }
    }
    let kept: Vec<Move> = RECENT_MOVES.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect();
    jot(format_args!("slot trace: {} item moves in the {RECENT_MOVES_MS} ms before", kept.len()));
    for m in kept {
        let [rcx, rdx, r8, r9] = m.args;
        let mark = if weapons.contains(&(rcx as usize)) { " <- this slot's weapon" } else { "" };
        let callers: Vec<String> = m.chain.iter().map(|c| format!("{c:#x}")).collect();
        jot(format_args!(
            "slot trace:   -{}ms rcx={rcx:#x} rdx={rdx:#x} r8={r8:#x} r9={r9:#x} hash {:#010x}{mark} from {}",
            clock.saturating_sub(m.at_ms),
            m.hash,
            callers.join(" < ")
        ));
    }
}

/// Of [`PED_SHOT_TASK`]'s first bytes, the pushes [`dying_hook`] moves: `push r15; push r14; push r13`.
const DYING_PUSHES: usize = 6;
/// What a state's update gives back to end its task: the task's state machine (0x17ddea0, `(task, state,
/// event)`, event 0 the update) gives 1 for a state it does not know. Not 2, which the start gives back of its
/// own accord at 0x17e06c5: that runs the state again at once (2026-12-08, the player's run 300 times in the
/// same moment).
const DYING_QUIT: u32 = 1;
/// The last of the player's dying tasks ended, so each is logged once.
static DYING_LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Where the task's start goes on, past the hook.
static DYING_REST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Puts [`dying_hook`] over the start of a ped's dying task.
///
/// # Safety
/// `game` is the title's mapped executable, and none of its code runs yet.
#[cfg(windows)]
unsafe fn hook_dying(game: &Game) -> Result<(), String> {
    let start = game.function(PED_SHOT_TASK).ok_or("the dying task is not the one expected")?;
    let hook = dying_hook as unsafe extern "win64" fn(usize, usize) -> u32 as usize;
    // SAFETY: forwarded from this function's contract; the pushes are checked above.
    let rest = unsafe { hook_pushes(start, &PED_SHOT_TASK.1[..DYING_PUSHES], hook) }?;
    DYING_REST.store(rest, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// Runs in place of the update of a ped's dying task's first state ([`PED_SHOT_TASK`]), `(task, ped)`. A hit bigger than the
/// whole of the player's health has the game give the player this task without a loss of health first (2026-12-08:
/// explosions at the player's feet, nothing through the change of health or the update before it): it takes the
/// health from inside it, and the player, refilled at once, lay there for good with nothing to do, healing
/// doing nothing. While invulnerable, the player's quits there, before any of it is done.
#[cfg(windows)]
unsafe extern "win64" fn dying_hook(task: usize, ped: usize) -> u32 {
    use std::sync::atomic::Ordering::Relaxed;
    if INVULNERABLE.load(Relaxed) && ped != 0 && GAME.get().and_then(Game::ped) == Some(ped) {
        if DYING_LAST.swap(task, Relaxed) != task {
            watch(format_args!("the game began the player's dying (task {task:#x}); ended there"));
        }
        return DYING_QUIT;
    }
    // SAFETY: the task's start as it was: its moved pushes, then the rest of it, with what it was given.
    unsafe {
        let rest: unsafe extern "win64" fn(usize, usize) -> u32 = std::mem::transmute(DYING_REST.load(Relaxed));
        rest(task, ped)
    }
}

/// The game's run of a queued damage record, `(record)`, and its first bytes: weapon damage (a grenade's
/// too) is queued and dealt here a moment later (2026-12-08: 0x46eb5f0, called by the update 0x3700ce0 of
/// the system whose vtable is rva 0x64d6d10). The record is dumped by the trace, to find what dealt it.
const DAMAGE_RECORD_RUN: (usize, [u8; 9]) = (0x46e_b5f0, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x48]);
/// Weapon damage dealt, `(hit, amount in xmm1, r8d)`: the hit's `+8` is what dealt it (its low four bits
/// tags), checked by 0x1971320 (2026-12-08, 17 callers). Its dump is to find where a bullet landed and on what,
/// for explosive rounds.
const WEAPON_HIT: (usize, [u8; 9]) = (0x197_1180, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x58]);
/// A ped's reaction to being shot, `(task, ped)`, one state of the task whose vtable is rva 0x665cbc0 (its
/// state machine at `+0xd8`, 0x17ddea0): a bullet's loss of health is dealt from inside it (49.9 by 0x4667820,
/// a kill by 0x46688f0), not by the weapon's damage (2026-12-08, peds shot down). The task is dumped, with the
/// ped's position, to find who shot and where the bullet landed.
const PED_SHOT_TASK: (usize, [u8; 12]) = (0x17e_0680, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]);
/// How much of the task is dumped.
const SHOT_TASK_DUMPED: usize = 0x400;

/// Dumps a ped's shot reaction task (`rcx`), with the ped (`rdx`), its position and the player beside it.
#[cfg(windows)]
unsafe extern "C" fn trace_shot(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    let base = TRACE_CODE.0.load(Relaxed).wrapping_sub(0x1000);
    let player = read_u64(base + PLAYER_PED_AT).unwrap_or(0);
    // SAFETY: the thunk's registers, valid for this call.
    let (task, ped) = unsafe { ((*regs).rcx as usize, (*regs).rdx as usize) };
    let local = Game::vector(ped + ENTITY_POSITION_AT).unwrap_or([f32::NAN; 3]);
    let world = Game::vector(base + PLAYER_WORLD_AT).unwrap_or([f32::NAN; 3]);
    let here = read_u64(player as usize + ENTITY_POSITION_AT)
        .and_then(|_| Game::vector(player as usize + ENTITY_POSITION_AT))
        .unwrap_or([f32::NAN; 3]);
    let what = format!(
        "ped shot task (ped {ped:#x} at local {:.2}, {:.2}, {:.2}; player {player:#x} at local {:.2}, {:.2}, {:.2}, world {:.2}, {:.2}, {:.2})",
        local[0], local[1], local[2], here[0], here[1], here[2], world[0], world[1], world[2]
    );
    dump_bytes(&what, task, SHOT_TASK_DUMPED);
}

/// The key [`trace_as`] keeps the weapon hit's callers under, past [`SPAWN_TRACE`]'s.
const WEAPON_HIT_KEY: usize = 10;
/// Where the title keeps the player's ped.
const PLAYER_PED_AT: usize = 0xab5_6e38;

/// Damage records dumped at most; one is dumped again only when its contents changed.
const RECORDS_MOST: usize = 1000;
static RECORDS: std::sync::Mutex<Option<std::collections::HashMap<usize, u64>>> = std::sync::Mutex::new(None);
/// Dumps written at most in all, so a record changing every frame cannot flood the log.
const DUMPS_MOST: usize = 600;
static DUMPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Dumps a queued damage record (`rcx`) to the log: each 8 bytes, and for a pointer, the image offset of
/// the vtable of what it points at (a pointer to code or data of the image is shown as one too).
#[cfg(windows)]
unsafe extern "C" fn trace_record(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    dump_record("damage record", unsafe { (*regs).rcx } as usize);
}

/// Dumps a weapon hit (`rcx`) the same way, with the player's ped beside it.
#[cfg(windows)]
unsafe extern "C" fn trace_hit(regs: *mut crate::callhook::Regs) {
    use std::sync::atomic::Ordering::Relaxed;
    let base = TRACE_CODE.0.load(Relaxed).wrapping_sub(0x1000);
    let player = read_u64(base + PLAYER_PED_AT).unwrap_or(0);
    // SAFETY: the thunk's registers, valid for this call.
    let (hit, r8) = unsafe { ((*regs).rcx as usize, (*regs).r8) };
    // The player's own record changes every frame (its health kept full) and filled the log the first time.
    let victim = read_u64(hit + 8).unwrap_or(0) & !0xf;
    if victim == player & !0xf {
        return;
    }
    // SAFETY: forwarded from this function's contract.
    unsafe { trace_as(WEAPON_HIT_KEY, "weapon hit on another", regs) };
    dump_record(&format!("weapon hit (player {player:#x}, r8 {r8:#x})"), hit);
}

/// Dumps `record`'s first 0x200 bytes to the log under `what`, once for each new content.
#[cfg(windows)]
fn dump_record(what: &str, record: usize) {
    dump_bytes(what, record, 0x200);
}

/// Dumps `record`'s first `len` bytes (at most 0x400) to the log under `what`, once for each new content.
#[cfg(windows)]
fn dump_bytes(what: &str, record: usize, len: usize) {
    let len = len.min(0x400);
    use std::hash::{Hash, Hasher};
    use std::sync::atomic::Ordering::Relaxed;
    let mut bytes = [0u8; 0x400];
    let bytes = &mut bytes[..len];
    if !read(record, bytes) {
        return;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let contents = hasher.finish();
    {
        let mut seen = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
        let seen = seen.get_or_insert_with(std::collections::HashMap::new);
        if seen.get(&record) == Some(&contents) || (seen.len() >= RECORDS_MOST && !seen.contains_key(&record)) {
            return;
        }
        seen.insert(record, contents);
    }
    if DUMPS.fetch_add(1, Relaxed) >= DUMPS_MOST {
        return;
    }
    let (code, _) = (TRACE_CODE.0.load(Relaxed), TRACE_CODE.1.load(Relaxed));
    let base = code.wrapping_sub(0x1000);
    let image = |v: usize| v.checked_sub(base).filter(|r| *r < 0x1000_0000);
    let mut out = Vec::new();
    for off in (0..len).step_by(8) {
        let Some(v) = read_u64(record + off) else { break };
        if v == 0 {
            continue;
        }
        let v = v as usize;
        let note = if let Some(r) = image(v) {
            format!(" (image +{r:#x})")
        } else if let Some(r) = read_u64(v).and_then(|t| image(t as usize)) {
            format!(" (-> vtable +{r:#x})")
        } else {
            String::new()
        };
        out.push(format!("+{off:#x}={v:#x}{note}"));
    }
    jot(format_args!("spawn trace: {what} {record:#x}: {}", out.join(" ")));
}

#[cfg(windows)]
unsafe extern "C" fn trace_0(regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's saved registers, on its stack.
    unsafe { trace(0, regs) }
}
#[cfg(windows)]
unsafe extern "C" fn trace_1(regs: *mut crate::callhook::Regs) {
    // SAFETY: as above.
    unsafe { trace(1, regs) }
}
#[cfg(windows)]
unsafe extern "C" fn trace_2(regs: *mut crate::callhook::Regs) {
    // SAFETY: as above.
    unsafe { trace(2, regs) }
}


/// Logs the arguments and the callers of a [`SPAWN_TRACE`] entry, the first time each chain of callers comes.
/// The callers are the stack's values that point into the image's code just after a call instruction.
///
/// # Safety
/// `regs` is the thunk's saved registers, on the calling thread's stack.
#[cfg(windows)]
unsafe fn trace(which: usize, regs: *mut crate::callhook::Regs) {
    // SAFETY: forwarded from this function's contract.
    unsafe { trace_as(which, SPAWN_TRACE[which].2, regs) }
}

/// The return address of a hooked call and the calls on the stack above it, as rvas: up to 28.
///
/// # Safety
/// `regs` is a hook thunk's registers, on the thread that called it.
#[cfg(windows)]
unsafe fn call_chain(regs: *mut crate::callhook::Regs) -> Vec<u32> {
    use std::sync::atomic::Ordering::Relaxed;
    use windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits;
    let (code, end) = (TRACE_CODE.0.load(Relaxed), TRACE_CODE.1.load(Relaxed));
    let base = code - 0x1000;
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    let (mut low, mut high) = (0usize, 0usize);
    // SAFETY: two out values of ours.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    let from = regs as usize + std::mem::offset_of!(crate::callhook::Regs, ret);
    let to = (from + 0x4000).min(high);
    let mut chain = vec![(r.ret as usize).wrapping_sub(base) as u32];
    let mut at = from + 8;
    while at + 8 <= to && chain.len() < 28 {
        // SAFETY: inside this thread's stack, below its top.
        let v = unsafe { (at as *const usize).read() };
        at += 8;
        if v < code + 8 || v >= end {
            continue;
        }
        // SAFETY: within the image's code, just before `v`.
        let before = unsafe { std::slice::from_raw_parts((v - 7) as *const u8, 7) };
        let called = before[2] == 0xe8 || before[5] == 0xff || before[4] == 0xff || before[1] == 0xff || before[0] == 0xff;
        if called {
            chain.push((v - base) as u32);
        }
    }
    chain
}

/// [`trace`] under `tag`, its callers kept under `which`.
///
/// # Safety
/// As [`trace`].
#[cfg(windows)]
unsafe fn trace_as(which: usize, tag: &str, regs: *mut crate::callhook::Regs) {
    // SAFETY: the thunk's registers, valid for this call.
    let r = unsafe { *regs };
    // SAFETY: forwarded from this function's contract.
    let chain = unsafe { call_chain(regs) };
    let mut seen = TRACE_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(std::collections::HashMap::new);
    let full = seen.len() >= TRACE_MOST;
    let key = (which, chain);
    if let Some(n) = seen.get_mut(&key) {
        *n += 1;
        return;
    }
    // The pickup trace keys each call (0x1000 up) and caps itself.
    if full && which < 0x1000 {
        return;
    }
    let callers: Vec<String> = key.1.iter().map(|c| format!("{c:#x}")).collect();
    jot(format_args!(
        "spawn trace: {}: rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} from {}",
        tag,
        r.rcx,
        r.rdx,
        r.r8,
        r.r9,
        callers.join(" < ")
    ));
    seen.insert(key, 1);
}

/// Asks the title's thread to do `action` at its next update.
pub fn ask(action: Action) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back(action);
}

/// Whether the actions run in this process (the game's code was found and hooked).
pub fn on() -> bool {
    GAME.get().is_some()
}

/// What the menu shows of the game, as last read.
pub fn info() -> Info {
    INFO.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// What the last action said.
pub fn last() -> String {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Free memory for a stub within reach of a rel32 jump from `at`.
fn near(at: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    let at = at & !0xffff;
    (0x10_0000..0x7000_0000).step_by(0x10_0000).flat_map(|d| [at.checked_sub(d), at.checked_add(d)]).flatten().find_map(|place| {
        // SAFETY: reserves free memory at that address or fails.
        let got = unsafe { VirtualAlloc(place as *const _, 64 << 10, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        (got != 0).then_some(got)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_hash_as_the_game_hashes_them() {
        assert_eq!(joaat("a"), 0xca2e9442);
        assert_eq!(joaat("RAIN"), 0x54a69840);
        assert_eq!(joaat("SNOW"), 0xefb6eff6);
    }

    #[test]
    fn nothing_is_done_while_online() {
        use std::sync::atomic::Ordering::Relaxed;
        assert!(!refused(&[Action::Heal]), "offline: done");
        set_online(true);
        NEVER_WANTED.store(true, Relaxed);
        INVULNERABLE.store(true, Relaxed);
        assert!(refused(&[Action::Heal]));
        assert!(!NEVER_WANTED.load(Relaxed) && !INVULNERABLE.load(Relaxed), "what the menu keeps up stops");
        assert!(last().contains("single player"));
        set_online(false);
        assert!(!refused(&[]));
        PLAYER_HEALTH.store(0x20000, Relaxed);
        assert!(!refills(0x20000, 1.0), "off: nobody");
        INVULNERABLE.store(true, Relaxed);
        assert!(refills(0x20000, 1.0), "the player");
        assert!(!refills(0x30000, 1.0), "nobody else");
        assert!(!refills(0x20000, 0.0), "not the dead");
        INVULNERABLE.store(false, Relaxed);
        PLAYER_HEALTH.store(0, Relaxed);
        VEHICLE_HEALTH.store(0x40000, Relaxed);
        assert!(!guarded(0x40000), "the vehicle: off");
        VEHICLE_INVULNERABLE.store(true, Relaxed);
        assert!(guarded(0x40000), "the vehicle: on");
        set_online(true);
        assert!(refused(&[]) && !guarded(0x40000), "online: nothing kept");
        set_online(false);
    }

    #[test]
    #[cfg(windows)]
    fn money_is_spread_over_its_stacks() {
        let mut stacks = [320_995u64, 1_500_000, 1_000_000];
        let counts: Vec<usize> = stacks.iter_mut().map(|s| s as *mut u64 as usize).collect();
        let held = || counts.iter().map(|&at| read_u64(at).unwrap()).collect::<Vec<_>>();
        assert_eq!(money_held(&counts), Some(2_820_995));
        assert_eq!(set_money(&counts, 5_000_000), 5_000_000);
        assert_eq!(held(), [2_500_000, 1_500_000, 1_000_000], "more: the first takes it");
        assert_eq!(set_money(&counts, 1_200_000), 1_200_000);
        assert_eq!(held(), [1, 199_999, 1_000_000], "less: taken from the first on");
        assert_eq!(set_money(&counts, 0), 3);
        assert_eq!(held(), [1, 1, 1], "a dollar each at least");
        assert_eq!(set_money(&counts, u64::MAX), MONEY_MOST);
        assert_eq!(money_held(&counts), Some(MONEY_MOST));
        assert_eq!(money_held(&[]), None);
    }

    #[test]
    fn patterns_read_and_find() {
        for place in PLACES {
            assert!(Pattern::parse(place.pattern).is_some(), "{}", place.what);
        }
        let p = Pattern::parse("AA ?? CC").unwrap();
        assert_eq!(p.find(&[1, 0xAA, 2, 0xCC, 0xAA, 9, 0xCC], 4), vec![1, 4]);
        assert!(p.find(&[0xAA, 0xCC], 4).is_empty());
    }
}
