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
   git clone https://github.com/PibbyGlitch/pibbys-glitching-trainer Larp\trainer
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
  larp and puts the trainer back.

## Good to know

- **Steam controller:** the build also makes `Larp\Play-Test.exe`. Add it to
  Steam as a non-Steam game and start it from there.
- **Saves** are in `%LOCALAPPDATA%\larp\data\7952987A\saves`. To move saves
  between PCs, close the game and copy that folder across.
- **Clothing** is still a work in progress and may not work.
- **Changing the trainer yourself:** edit it inside `Larp`, build, then run
  `Export.cmd` to copy your changes back here.

## Credits and license

Made for [larp](https://github.com/larpcity/larp) by gamingwithhomie and its
contributors, which builds on CNF's original larp and on
[VIctory](https://github.com/Marvisak/VIctory). Parts come from Darner and the
other projects credited in the source files. The trainer, build screen and
launcher are by PibbyGlitch.

GNU General Public License v3.0 or later, the same as larp. See `LICENSE`.
