<div align="center">

<img src="crates/raiz-gui/assets/raiz.png" width="116" alt="">

# Raíz

**Removes programs by the root: the program and everything it left around your PC.**

Free and open source, for Windows 10 and 11. *Raíz* is Spanish for *root*.

<a href="https://github.com/Albeiro999/Raiz/releases/latest/download/Raiz-instalador.exe"><img src="docs/img/en/descargar.svg" height="60" alt="Download Raíz"></a>

[Website](https://albeiro999.github.io/Raiz/en/) · [No-install version](https://github.com/Albeiro999/Raiz/releases/latest/download/Raiz-portable.zip) · [All versions](https://github.com/Albeiro999/Raiz/releases) · [Leer en español](README.md)

[![version](https://img.shields.io/github/v/release/Albeiro999/Raiz?label=version&color=3d7f22)](https://github.com/Albeiro999/Raiz/releases/latest) [![Tests](https://github.com/Albeiro999/Raiz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Albeiro999/Raiz/actions/workflows/ci.yml) [![licence](https://img.shields.io/github/license/Albeiro999/Raiz?label=licence&color=3d7f22)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/en/demo-dark.webp">
  <img src="docs/img/en/demo-light.webp" width="860" alt="Raíz uninstalls a program: it looks for its leftovers, shows them as roots underground, and pulls out the whole plant.">
</picture>

</div>

## What it does

When you uninstall a program it usually leaves things behind: folders, broken shortcuts, tasks that keep firing, registry entries. Raíz runs the program's uninstaller, then finds all of that, shows it to you and removes it.

<table>
<tr>
<td width="50%" valign="top">

**See what you can do without, right away**<br>
How much space your programs take, which ones haven't been opened in months, and what the ones you removed left behind. Every program is a plant: the deeper the root, the more space it takes.

</td>
<td width="50%" valign="top">

**Remove one, or many at once**<br>
Tick the ones you want and Raíz removes them one after another. If one gets stuck, skip it.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/home-dark.webp"><img src="docs/img/en/home-light.webp" alt="Home page with the garden of programs"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/programs-dark.webp"><img src="docs/img/en/programs-light.webp" alt="List of programs with their size and when they were last used"></picture></td>
</tr>
<tr>
<td valign="top">

**Make the room you need**<br>
Say how much free space you want and Raíz suggests what to remove: files that get recreated automatically and programs you haven't opened for months. You see how the disk will look before anything is touched, and you decide.

</td>
<td valign="top">

**See what is filling your disk**<br>
The whole disk, drawn as a slice of earth: each layer is as thick as the space it takes, and the stones are your folders, your programs and your games. Click one to dig into it. And next time it tells you what has grown.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/room-dark.webp"><img src="docs/img/en/room-light.webp" alt="How the disk will look after removing what isn't used, and the list of what goes"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/disk-dark.webp"><img src="docs/img/en/disk-light.webp" alt="The disk drawn as a slice of earth, with what has grown the most"></picture></td>
</tr>
<tr>
<td valign="top">

**Clean up after the others**<br>
It finds leftovers from programs that are gone, even if you didn't remove them with Raíz, games that Steam or Epic forgot on the disk, and temporary files nobody needs any more.

</td>
<td valign="top">

**Turn off what starts on its own**<br>
The programs that open with Windows, with a switch for each one. Services are only shown. If one is better left on, it tells you.

</td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/cleanup-dark.webp"><img src="docs/img/en/cleanup-light.webp" alt="Clean-up page"></picture></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/en/startup-dark.webp"><img src="docs/img/en/startup-light.webp" alt="Startup page"></picture></td>
</tr>
</table>

And also:

- **Right-click → “Uninstall with Raíz”** on any program or shortcut. You can also drag it onto the window (even the icon of a Steam game or a Store app), or point at a program that is open.
- **Programs that are hard to uninstall.** If their uninstaller no longer works, Raíz removes them without it.
- **Steam, Epic or Ubisoft games.** Many of Epic's aren't in Windows' own list: Raíz finds them and removes them without opening their launcher. For the others it asks their launcher and waits until it is done.
- **Microsoft Store apps**, including the ones that come with Windows. When you remove one, Windows deletes what you kept in it: Raíz saves your notes and your saved games first. And if nobody else uses it on that computer, it also deletes the copy Windows keeps on the disk (the Photos one can be over 600 MB).
- **What each one really takes.** A program can say it takes 500 MB and keep another 2 GB in a different folder. Raíz adds up everything that is certainly its own.
- **What turns up unannounced.** Programs that weren't there last time show up as sprouts. Sometimes an installer brings others along, and this is how you see them.
- **History** of everything you removed and the space you got back.
- In English and Spanish, with light and dark themes, larger text, and keyboard or screen reader support.

## Why you can trust it

- **Proof, not resemblance.** Everything it finds says why it belongs to that program. Only what is proven gets ticked on its own.
- **You can undo it.** What it removes is kept for 7 days (or as many as you choose) and one button puts it back, even if the power went out halfway. What is yours never expires: it stays until you delete it. Each drive keeps its own: removing a huge game from `D:` doesn't fill up `C:`. Temporary files, what is in the Recycle Bin and the files of an Epic game, which can be downloaded again, are deleted for good, and it warns you first.
- **What is yours stays.** Saved games, notes, bookmarks, passwords and documents are shown separately and never ticked on their own. If they were about to go with the program, it warns you first. And if its uninstaller deletes them without asking, Raíz puts them back.
- **Not Windows, not other programs.** What another program uses stays, and it tells you which one.
- **No ads, no accounts, no spying.** Raíz only goes online to ask GitHub whether there is a new version, and you can turn that off.
- **Tested on a real Windows.** Before every version is published, a real Windows installs well-known programs, removes them with Raíz, and checks that nothing is left and that whatever is put back is the same as before.

## Install

1. Download **[Raiz-instalador.exe](https://github.com/Albeiro999/Raiz/releases/latest/download/Raiz-instalador.exe)** and open it. It is in English if your Windows is. If the browser says it isn't commonly downloaded, open the three dots next to the download and choose to keep it. If it asks again, keep it.
2. If Windows says it “protected your PC”, click **More info** and then **Run anyway**.
3. Click **Next** and then **Install**.

> **Why does Windows warn me?** Because Raíz is new and doesn't carry a paid signature. It doesn't mean anything bad was found. To check that the file is the original, see [how to verify it](#check-the-download).

Rather not install anything? Download **[Raiz-portable.zip](https://github.com/Albeiro999/Raiz/releases/latest/download/Raiz-portable.zip)**, take the folder out of the ZIP and open `raiz.exe`.

## Questions

**Does it free memory?** Disk space, yes. RAM, only if the program was open or started with Windows: once you remove it, it stops using any, and if you turn it off in **Startup**, from the next time you turn on the PC.

**When is the space freed?** What the program's own uninstaller deletes, right away. The leftovers Raíz keeps just in case, after 7 days: it tells you when you open it and deletes them the next time, with a day's grace. Or sooner, if you empty them in **History**. What is yours is not deleted this way: it stays until you empty it.

**Can I get back a program I removed?** What Raíz removed (its settings, its folders…), yes, from **History**. The program itself has to be installed again, and what its own uninstaller deletes does not come back.

**Why does it ask for administrator rights?** Because many programs are installed for the whole PC, and Windows won't let those be removed without them.

**I can't find “Uninstall with Raíz” in the right-click menu.** On Windows 11 it is under **Show more options**. You can turn it on and off in **Settings**.

**How do I remove Raíz?** Like any other program, from Windows **Settings**. It leaves nothing behind: if it still keeps things just in case, it asks whether to delete or leave them. Connect the drives it kept something on first. If you use the version without installer, its `LEEME.txt` explains how.

**Something went wrong.** Tell us in [Issues](https://github.com/Albeiro999/Raiz/issues) and attach the log file (**Settings → Log file**). It says what Raíz did and with which programs, without your account name.

## On the command line

`raiz-cli.exe` comes with both versions and does the same without windows:

```text
raiz-cli list                              installed programs
raiz-cli disk                              what fills the disk
raiz-cli room --free 100                   what to remove to have 100 GB free
raiz-cli scan Firefox                      show its leftovers, remove nothing
raiz-cli uninstall Firefox --dry-run       what it would do
raiz-cli uninstall 7-Zip --silent --yes    uninstall without asking
raiz-cli orphans                           leftovers from programs that are gone
raiz-cli clean                             temporary files; with --caches, caches too
raiz-cli startup                           what starts with Windows
raiz-cli quarantine list                   what is kept just in case
raiz-cli history                           everything it removed
```

Most of them accept `--json`. With `--demo` it works on a simulated Windows and touches nothing. `raiz-cli <command> --help` explains each one.

## Check the download

Every version comes with a `SHA256SUMS.txt`. In PowerShell:

```powershell
Get-FileHash .\Raiz-instalador.exe
```

GitHub builds the files in the open, and with [GitHub CLI](https://cli.github.com) you can check which code they came from:

```bash
gh attestation verify Raiz-instalador.exe --repo Albeiro999/Raiz
```

## For developers

It is written in Rust with [egui](https://github.com/emilk/egui). With [rustup](https://rustup.rs) installed:

```bash
cargo run -p raiz-gui -- --demo
```

`--demo` uses a simulated Windows: it also runs on Linux and doesn't touch your PC.

| Folder | What is in it |
|---|---|
| `crates/raiz-core` | The engine: inventory, search, undo, clean-up and startup |
| `crates/raiz-gui` | The interface (`raiz.exe`) |
| `crates/raiz-cli` | The command line (`raiz-cli.exe`) |
| `installer` | The installer (Inno Setup) |
| `docs` | [How it works inside](docs/HOW-IT-WORKS.md) and the design of [1.0](docs/dev/diseno-1.0.md) and [1.1](docs/dev/diseno-1.1.md) (in Spanish) |
| `web` | The download page |
| `tools` | What makes the screenshots and the list of licences |

The code and its comments are in Spanish.

**Want to help?** Here is [how](.github/CONTRIBUTING.md#in-english). You can do it without programming too: telling us which program was not fully cleaned helps the most.

## Licence

[MIT](LICENSE). Those of the components it uses are in [LICENCIAS-DE-TERCEROS.txt](LICENCIAS-DE-TERCEROS.txt).
