# How Raíz works

[Leer en español](COMO-FUNCIONA.md)

Raíz removes a program and whatever it scattered around your PC. To avoid taking anything it shouldn't, it follows one rule: **proof, not resemblance**. Everything it finds comes with the reason it believes it belongs to that program, and only what is proven gets ticked on its own.

*Raíz* is Spanish for *root*.

## What happens when you remove a program

1. **It takes notes.** Before touching anything, it writes down the program's folder, its `.exe` files, when it was installed and whether it starts with Windows. Once the program is gone there would be no way to know.
2. **It runs the program's own uninstaller**, which knows the program best. Raíz waits for it to really finish: it follows the helpers it launches, and doesn't hang waiting for a browser or a game launcher it leaves open.
3. **It looks for leftovers** in the places listed below.
4. **It shows them to you.** A summary with a few groups; open one and every path has its own “Why?”.
5. **It removes them and keeps them.** Everything moves to a folder of Raíz's, and one button puts it back.

If the uninstaller is missing or broken, **Remove without its uninstaller** does the same minus step two.

**Store apps** are removed by Windows, along with everything they kept. That is why Raíz first saves what is yours (notes, recordings, saved games) and then puts it back where it was: if you install the app again, it finds it. If it can't save it, it doesn't remove the app, and tells you so.

The same goes for the ones you installed on another drive, except that your things go back to Windows' drive: on the other one they are encrypted with a key that goes away with the app. If you install it on that other drive again, Windows 11 may empty its folder, and Raíz tells you, so that you can copy your things somewhere else first.

Windows also keeps a copy of the apps it came with, in case you create another account, and of any app that a deleted account had. If nobody else uses the app, Raíz deletes that copy. Accounts you create later won't have it: it can be installed for free from the Store. If another account on the computer uses the app, its files stay, and Raíz tells you so.

Many **Epic games** aren't in Windows' list. Raíz finds them in the notes their launcher keeps, and removes them without opening it: it deletes the files Epic put there, which are on a list inside the game's folder, and nothing else. Those aren't kept: to play again you have to download them again. Your mods and saved games stay, and you review them afterwards. If that list can't be read, Raíz doesn't guess: it offers to remove the whole folder, and then keeps it just in case. For the ones that are in Windows' list, and for Steam, Ubisoft or EA games, it asks their launcher.

## Where it looks

| Place | What it finds |
|---|---|
| Program Files, AppData, ProgramData, Documents and `.something` folders | Folders of the program or its maker |
| Start menu and desktop | Shortcuts that open it, and the icons of games |
| Registry | Its settings, its entry in the list of programs, `App Paths` and what Windows Installer stored about it |
| File types and right-click menu | Associated extensions, menu items and COM components |
| Startup | Startup entries, services and scheduled tasks |
| Network | Firewall rules for its files |
| PATH variable | Its folders |
| Browsers | Connectors it installed for Chrome, Edge or Firefox |
| What Windows notes down elsewhere | Tray icons, camera and microphone permissions, graphics preferences, game bar, crash reports, Event Viewer sources, “Open with” and usage traces |

## What counts as proof

| On screen | When | Ticked on its own? |
|---|---|---|
| **Belongs to it** | It is in the program's folder, points to it, runs one of its files, Windows wrote it during setup, it has the program's name or its folder's, or it is where the program is known to keep its things | Yes |
| **Looks like it** | The name is short or common, only the first word matches, or it was created together with the program | No |
| **Not sure** | The name is similar and there is nothing else | No |

The same name isn't always enough. `Google\Chrome` doesn't belong to “Chrome Remote Desktop”, the Blender 3.6 folder isn't Blender 4.1's, and “Foo Beta”'s isn't “Foo”'s.

And some programs go by another name: Visual Studio Code keeps its settings in `Code`, and “Logitech G HUB” in `LGHUB`. Raíz works it out from the names of its folder and its executable and, for the best-known ones, from a list. A test installs over a hundred programs at once and checks that each one finds everything of its own and none shows anything of another.

## What it never touches

- **Windows**, its folders and its keys.
- **What another installed program uses.** It stays, and Raíz tells you which program needs it.
- **Shared folders**, such as audio plug-in folders, or a maker's folder with more programs inside.
- **Your folders.** Your user folder, Documents, Downloads, OneDrive and AppData are never removed. Inside them it only offers the program's own folder and, if that is in Documents, unticked.
- **What is yours.** Saved games, notes, projects, bookmarks, passwords, servers, mail, messages, wallets and documents get their own section, unticked. So does what you made with the program: OBS scenes, Stream Deck profiles, your brushes. Raíz knows over a hundred and fifty places where programs keep things like these. If you choose to remove them, they are kept until you delete them yourself, unless you have turned on “Delete permanently” in **Settings**. If there is a large cache next to them, the kind a program makes again by itself, that one is ticked, separately.
- **What it can't read.** A denied permission, a missing drive or an odd path mean “unknown”, and the unknown is never offered.

The rules are checked while searching and again right before removing.

## How undo works

Whatever is removed from the Windows drive goes to `C:\ProgramData\Raiz\quarantine\<code>`:

```text
manifest.json   what was removed, from where, and its state
files\          files and folders
reg\            registry keys and services
tasks\          scheduled tasks
```

What was on another drive stays on that drive, in `D:\$Raiz\<code>`: keeping an 80 GB game is instant and doesn't fill up `C:`. If a drive doesn't allow it, such as those formatted as exFAT, it is copied to the Windows drive. And if it doesn't fit there, it isn't removed, and Raíz tells you how much space it needs.

Only Windows and the PC's administrators can open those folders.

- Every step is written down **before** it is taken. If the power goes out halfway, what is missing can still be put back.
- Putting things back never overwrites anything newer. If you reinstalled the program and it has new settings, those stay, and the old ones remain kept.
- After 7 days, or as many as you choose, Raíz tells you and deletes it the next time you open it, with a day's grace. Not what has things of yours: that waits until you delete it. What another account on the PC kept waits until Raíz is opened from that account.
- If the drive something is kept on isn't connected, it waits: it is neither lost nor deleted for being old. It doesn't matter if the drive comes back with another letter. If you delete it without the drive, it goes the next time you open Raíz with that drive connected.
- Space is freed when what was kept is deleted. Until then Raíz counts it separately.

The restore point is another safety net, and it belongs to Windows: it takes the whole system back to how it was. Windows makes one a day at most, and sometimes says it made one when it didn't: Raíz checks, and tells you.

Four things can't be undone: temporary files from **Clean-up**, what is in the Recycle Bin if you empty it, the files Epic put in one of its games, which can be downloaded again, and anything you remove with permanent deletion turned on in **Settings**. It always warns you first.

## The other pages

**Disk.** Used and free space are what Windows says. Raíz measures the rest folder by folder and sorts it into layers: your things, programs, games, what programs keep, recycle bin and temporary files, what is kept just in case, and other folders. What is missing to reach the used space belongs to Windows: its files, hibernation, virtual memory, restore points… That is why it always adds up. Everything counts for what it really takes: what is only in the cloud takes nothing, and a file with several names counts once. Here you only look: to remove something it takes you to the program, to the folder or to the right page in Windows, or you click **Make room**.

**Make room.** You say how much free space you want and Raíz ticks just enough to get there. On its own it only ticks four things: files no longer needed, caches, what it was itself keeping just in case (except what is yours) and the programs that, according to Windows and Steam, you haven't opened for 180 days or more, if they don't start on their own and aren't open. A driver, an antivirus, Java or the printer's program work without anyone opening them: it doesn't tick those, and it tells you so. Nor does it tick what came to the disk less than 180 days ago, such as a game you have just installed again: it goes by the date of its folder and by what Steam notes down. The four go in that order, and among the programs it starts with those that take the most space and have gone unused the longest. If one is enough, it doesn't tick the others. That drive's recycle bin, leftovers, installers and the programs you do use are listed too, but you tick them yourself.

What is yours isn't listed: neither documents, nor saved games, nor the folders that have them. Nor are the programs that need a look before they are removed: those with another one inside their folder, those without an uninstaller that works and those that keep something of yours in their own folder. Point at one in the drawing and it tells you why.

The drawing and the figures show how the disk will look before anything is touched. What is inside something else, such as a program's cache, counts only once. What will be kept just in case doesn't count as gained, because it still takes up space until it is emptied: it is shown separately. The result can differ a little, because what an uninstaller leaves in its folder can only be seen once it has finished.

Before starting, it asks you, listing everything it is going to do. First it cleans, and then it removes the programs one after another, just as when you pick them in the list. Of what was kept, it empties only what it told you: what gets kept along the way stays. And if you meanwhile open a program you hadn't opened for months, that one isn't touched.

**What has grown.** When it finishes measuring, Raíz notes down how the disk is, and from then on compares it with how it was a week earlier. It lists what has grown by half a gigabyte or more (on a 2 TB drive, two gigabytes or more). When in doubt it says nothing: something that only changed its name, place or owner hasn't grown. Those notes never leave your PC.

**Leftovers from programs that are gone.** Shortcuts, startup entries, tasks, services and entries in the list of programs that point to something that no longer exists. Also folders of programs Windows remembers opening and that are gone, games that Steam or Epic no longer have on record, mods of a game you removed, and installers still sitting in Downloads. What points to something that no longer exists comes ticked. Folders, games, mods and installers never do, and a game or an installer used in the last month isn't even shown. If a whole Steam library turns up, it may belong to another Windows you have on that drive: check before ticking it.

**Temporary files.** A closed list of places. In temporary folders, only what hasn't changed in 7 days, isn't in use and isn't named by anything that still has to run. If a document turns up, it is set apart and left unticked. Also the caches of browsers and other programs, and the shaders of games: they are made again on their own, and aren't ticked either. What belongs to a program that is open isn't touched.

**Startup.** It uses the same switches as Windows: what you turn off here also shows as off in Task Manager (or in Task Scheduler, if it is a task), and you can turn it back on. A program that is already open stays open until you close it. Services are only shown.

**Size.** Raíz measures the program's folder and what it keeps outside it, which is sometimes more, and shows you both. Of what is outside, it only adds what is certainly the program's. If it doesn't know where the program is, it uses what its installer declared.

**New programs.** Raíz notes which programs were there the last time you opened it, and those that turn up later show as sprouts. An update doesn't count. It doesn't mean they are bad, only that they weren't there.

**Last used.** It comes from what Windows notes when you open a program. Windows soon forgets what you open from Steam, so for those games Raíz also looks at when you last played according to Steam. If nobody knows, it says “No data” and doesn't count it as forgotten.

## Permissions

Raíz asks for administrator rights because many programs are installed for the whole PC. In return, it guards against being tricked by another program: before moving or deleting, it checks that a folder is what it claims to be and holds it so nobody can swap it, and it doesn't trust links that weren't created by an administrator. Uninstallers that belong to a single user run with that user's rights.

It goes online for one thing only: asking GitHub whether there is a new version, once a day. It sends nothing about your PC, and you can turn it off in **Settings**.

## What Raíz leaves on your PC

| Where | What |
|---|---|
| `%APPDATA%\Raiz` | Your settings |
| `%LOCALAPPDATA%\Raiz` | The log file, to find out what happened if something fails |
| `C:\ProgramData\Raiz` | What is kept just in case, the history, and how your programs and drives were the last time |
| `D:\$Raiz`, and the same on other drives | What is kept just in case that was on that drive. It is hidden, and only exists while it keeps something |

Its uninstaller takes it all away. If something is still kept just in case, it asks first. Connect the drives it kept something on beforehand: it can't reach one that isn't connected, and what is there would stay.

## What it doesn't do

On its own it doesn't remove drivers or Windows components, it doesn't “clean the registry” in general, and it doesn't promise to speed up your PC. Those things break more than they fix. If a driver comes with its own uninstaller, like NVIDIA's, it is in the list and it's up to you.

It also has no say in what each program's own uninstaller does. Some, like Notepad++'s, delete the settings and your notes too when told not to ask. Raíz puts a net under that: before opening it silently it saves what is yours, without copying it or taking up more space, and if the uninstaller deletes it, Raíz puts it back where it was, even if you stop waiting or the power goes out halfway. If it can't save it, it doesn't open it. With its own windows it is different: there it asks you, and your answer is what counts.

And it warns you. If the program's folder has saved games, notes or documents of yours, Raíz tells you first and opens the folder so you can copy them. When you remove several at once, it leaves that one for you to do separately.

## How it is tested

The engine works against a description of Windows (registry, files and services) that is swapped for a simulated Windows in tests. That covers the hard cases: programs sharing a folder, power cuts at every step, full disks, or files held open by another program.

On top of that, with every change GitHub opens Raíz on a real Windows, installs well-known programs, removes them, and checks what is left and that whatever is put back is identical. There it also removes Store apps with notes inside, measures whole drives and unplugs a drive that is keeping things. The Steam and Epic games in those tests are made up. The full rules are in the design documents of [1.0](dev/diseno-1.0.md) and [1.1](dev/diseno-1.1.md) (in Spanish).
