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
  larp and puts the trainer back.

## Good to know

- **Steam controller:** the build also makes `Larp\Play-Test.exe`. Add it to
  Steam as a non-Steam game and start it from there.
- **Saves** are in `%LOCALAPPDATA%\larp\data\7952987A\saves`. To move saves
  between PCs, close the game and copy that folder across.
- **Clothing** is still a work in progress and may not work.
- **Changing the trainer yourself:** edit it inside `Larp`, build, then run
  `Export.cmd` to copy your changes back here.

## How it hooks in

The trainer is two things: its own files, and a small patch to larp.

- **Its own files** (`files\`) are copied into larp as they are: the F4 menu,
  the code that carries out each menu action, the add-ons, and the build and
  play scripts.
- **The patch** (`hooks.patch`, under 200 added lines across about ten larp
  files) is where larp is told the trainer exists. It starts the trainer when
  the game loads, lets larp's overlay draw the menu, passes each menu choice
  on to the game, and extends larp's call hooks so the trainer can step in at
  a few of the game's own function calls.

`Install.cmd` copies the files and applies the patch. `Update-Larp.cmd` undoes
both, updates larp, and applies them again. If a new larp release changed the
lines the patch touches, the update stops and changes nothing, and the patch
needs adjusting for that release.

In game, the trainer finds the functions it needs either by searching the
game's code for known byte patterns or by checking the first bytes at a known
place before using it. A menu choice is queued and carried out on the game's
own thread. If something is not where it should be in your game build, that
option says so instead of guessing.

larp's git never sees any of this: the installer lists the trainer's files in
larp's local exclude file, which is never committed.

## Credits and license

Made for [larp](https://github.com/larpcity/larp) by gamingwithhomie and its
contributors, which builds on CNF's original larp and on
[VIctory](https://github.com/Marvisak/VIctory). Parts come from Darner and the
other projects credited in the source files. The trainer, build screen and
launcher are by PibbyGlitch.

GNU General Public License v3.0 or later, the same as larp. See `LICENSE`.
