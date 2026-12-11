# Pibby Trainer

A trainer menu for [larp](https://github.com/larpcity/larp). Press **F4** in
game for player, weapon, police, vehicle, clothing, teleport, world and chaos
options.

It is an add-on: it drops into a larp folder and leaves larp itself untouched,
so you can keep updating larp.

**No game files are included.** You need your own copy of the game. This is
not affiliated with the game's publisher or Microsoft.

## Install

You need [Git](https://git-scm.com), [Rust](https://rustup.rs) and the Visual
Studio C++ build tools (Rust's installer offers them).

1. Open a terminal in your game folder and get larp and the trainer:
   ```
   git clone https://github.com/larpcity/larp Larp
   cd Larp
   git clone https://github.com/PibbyGlitch/trainer
   ```
2. Run `Larp\trainer\Install.cmd`. It finds your game and downloads the
   Microsoft and NVIDIA files larp needs (about 100 MB, once).
3. Run `Larp\Build.cmd`. The first build takes about 10 minutes.
4. Run `Larp\Play-Test.cmd` to play.

If the installer can't find the game, it asks you for the folder.

## Keys

| Key | What it opens |
|---|---|
| F4 | The trainer |
| F10 | larp's settings (upscaling, frame generation, display) |
| F9 | Performance panel |

## Updating

Close the game first, then build again afterwards with `Larp\Build.cmd`.

- **New trainer version:** run `Update-Trainer.cmd`.
- **New larp version:** run `Update-Larp.cmd`. It takes the trainer out, updates
  larp and puts the trainer back. If the newest larp does not fit this trainer
  yet, it says so and changes nothing, so your build keeps working.

## Good to know

- **Steam controller:** the build also makes `Larp\Play-Test.exe`. Add it to
  Steam as a non-Steam game and start it from there.
- **Saves** are in `%LOCALAPPDATA%\larp\data\7952987A\saves`. To move saves
  between PCs, close the game and copy that folder across.
- **Clothing** is still a work in progress and may not work.
- **Changing the trainer yourself:** edit it inside `Larp`, build, then run
  `Export.cmd` to copy your changes back here.

## How it hooks in

Two layers: a patch that wires the trainer into larp, and hooks the trainer
places in the game's code at start-up.

### Into larp

`files\` holds the trainer's own source (the menu in `larp-gpu`, the actions
and add-ons in `larp-loader`). `hooks.patch` is the only change to larp's own
files: under 200 added lines across ten files. It

- starts the trainer in `run.rs` once the game image is mapped and before any
  game thread runs, when `LARP_TRAINER_MENU=1` (Play-Test.cmd sets it);
- lets larp's overlay draw the menu and feed it keys;
- maps each menu request to an action and queues it for the game's thread;
- adds `hook_aligned` to larp's `callhook`, for hooking in the middle of a
  function, where the stack is 16-byte aligned, as well as at a function's
  entry.

`Install.cmd` copies the files and applies the patch. `Update-Larp.cmd`
first tries the patch against larp's newest commit on a spare index. If it
fits, it reverses both, moves larp forward, and applies them again; if larp
changed the patched lines it stops before touching anything.

### Into the game

larp runs the game's own x86-64 code natively in its process, so the trainer
calls and patches that code directly. Nothing is injected from outside and no
second process is involved.

**Finding code.** Each place is named by a short byte pattern that must occur
exactly once in the image's code, or by an offset whose first bytes are checked
before use. A mismatch turns that one feature off and logs why; the rest still
load.

**The frame hook.** The game has a cheat system of its own: one function, run
once a frame as a step of its update, reads the pad for cheat input. The single
call to it is redirected to the trainer, which calls the original and then, if
there is work, hands a closure to the game's own deferred-call queue, the one
its cheats use. Every action therefore runs on the game's thread, at the point
where the game runs its own cheats, never on a thread of the trainer's.

**What an action does.** Three kinds:

- *Calls the game's own functions* with the arguments the game passes them:
  spawning a vehicle, setting time and weather, repairing, the purchase a gun
  shop makes to give a gun.
- *Hooks a game function* so its result changes while a toggle is on:

  | Hook | Used for |
  |---|---|
  | health update, and the player's dying | Invulnerable, Indestructible vehicle |
  | wanted level and wanted points setters (replaced), crime report | Never wanted |
  | the call that records where a bullet landed | Explosive rounds |
  | purchase charge and purchase grant | Giving a gun without paying |

  An entry hook swaps the function's first instructions for a jump to a small
  thunk, which saves the registers, runs the trainer's routine, restores them,
  runs the displaced instructions and jumps back.
- *Reads and writes game data* found through the player: stamina, and cash and
  bank, which are item stacks in the save's inventory tree.

**Status.** About twice a second the same frame work reads position, clock,
weather, wanted level, cash and bank, and the menu shows that copy.

**Single player only.** While larp reports the game as online, nothing asked is
done and every toggle is switched off.

larp's git never sees any of this: the installer lists the trainer's files in
larp's local exclude file, which is never committed.

## Credits and license

Made for [larp](https://github.com/larpcity/larp) by gamingwithhomie and its
contributors, which builds on CNF's original larp and on
[VIctory](https://github.com/Marvisak/VIctory). Parts come from Darner and the
other projects credited in the source files. The trainer, build screen and
launcher are by PibbyGlitch.

GNU General Public License v3.0 or later, the same as larp. See `LICENSE`.
