# Pibbys Glitching Trainer

A trainer for **larp** (https://github.com/larpcity/larp): an F4 menu with
player, weapons, police, vehicles, clothing, teleport, time and weather, and
chaos options, plus a build screen and a launcher. The driving boost (Vehicles
page) and the Clothing page (suits, outfits, strip) are work in progress and
may not work.

It is an add-on. `Install.cmd` drops it into a larp folder, and larp itself
stays as released, so new larp releases can be taken at any time.

**This repository contains no game files, code or assets.** You need your own
copy of the game. It is not affiliated with or endorsed by the game's
publisher or by Microsoft.

## Setup

The folder layout:

```
<game folder>\
  game_scarlett_master.exe      the game
  Larp\                         larp
    trainer\                    this repository
```

larp keeps saves, settings, caches and logs in its own folder,
`%LOCALAPPDATA%\larp`.

1. In the game folder, get larp, then this repository inside it:
   ```
   git clone https://github.com/larpcity/larp Larp
   git clone https://github.com/PibbyGlitch/pibbys-glitching-trainer Larp\trainer
   ```
2. Install Rust from https://rustup.rs (larp picks its own version) and the
   Visual Studio C++ build tools ("Desktop development with C++"), which
   Rust's installer offers. Install.cmd and Build.cmd say if either is missing.
3. Run `Larp\trainer\Install.cmd`. It finds the game: next to the `Larp`
   folder, else a `*CYBERLEEK*` folder on any drive, else it asks for the
   folder. It is kept in `Larp\game-dir.txt` (Play-Test.cmd sets
   `LARP_GAME_DIR` from it); delete that file to search again.
   It also downloads, once, what `larp.exe` needs beside it: Microsoft's
   D3D12 runtime (nuget.org, 35 MB) into `Larp\D3D12`, and NVIDIA's DLSS and
   frame generation (github.com/NVIDIA/DLSS, 63 MB) into `Larp\dlss`. Each
   file is kept only if Microsoft or NVIDIA signed it. Play-Test.cmd copies
   them beside `larp.exe`.
4. Run `Larp\Build.cmd` (the first build takes about 10 minutes).
5. Run `Larp\Play-Test.cmd`.

For Steam (Steam Input, a Steam controller): Build.cmd also makes
`Larp\Play-Test.exe`, which starts Play-Test.cmd. In Steam, Add a Game, Add a
Non-Steam Game, Browse, pick `Larp\Play-Test.exe`, then start it from Steam.

larp's git never sees the trainer: `Install.cmd` lists the `trainer` folder and
the files it adds in larp's `.git\info\exclude`, which is never committed.

Saves are in `%LOCALAPPDATA%\larp\data\7952987A\saves`. To bring saves from
another PC, close the game and copy that PC's `saves` folder over this one's.

Optional files beside `Larp\target\release\larp.exe`, not in either
repository: `D3D12\` (the Agility SDK runtime, `D3D12Core.dll` and
`d3d12SDKLayers.dll` from the `Microsoft.Direct3D.D3D12` package) and `dlss\`
(`nvngx_dlss.dll`). Without them Windows' own Direct3D 12 is used and DLSS may
be missing.

## In the game

| Key | What |
|---|---|
| F4 | Trainer |
| F10 | larp's settings (upscaler, frame generation, frame cap, display) |
| F9 | performance panel |

## Updating larp

Run `Update-Larp.cmd`, then `Larp\Build.cmd`. It takes the trainer out of
larp, pulls larp's newest release, and puts the trainer back.

If it says larp changed where the trainer hooks in, nothing was changed: the
hook lines need adjusting for that larp release.

## Updating the trainer

Run `Update-Trainer.cmd`, then `Larp\Build.cmd`. It takes the trainer out of
larp, pulls the trainer's newest version, and puts it back. If the update
fails, the version you had goes back in.

## Changing the trainer

Edit it inside `Larp` and build there as usual. Then run `Export.cmd`: it
copies the trainer's files into `files\` and its hook lines into
`hooks.patch`, ready to commit here. `Update-Larp.cmd` refuses to run while
the trainer in `Larp` has edits that were not exported.

## Credits and license

Made for **LarpCity / larp** (https://github.com/larpcity/larp), by
gamingwithhomie and its contributors, itself built on CNF's original larp and
on **VIctory** (https://github.com/Marvisak/VIctory). Parts come from Darner
and the other projects credited in the source files. The trainer, its addons,
the build screen and the launcher are by PibbyGlitch, December 2026.

Licensed under the GNU General Public License v3.0 or later, as larp is. See
`LICENSE`.
