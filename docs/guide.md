# Guide

What Stowaway does in detail, and what to know before it does it. Most of it is the same
on Windows and on a Mac. [On a Mac](#on-a-mac) says what isn't.

- [Looking inside](#looking-inside)
- [Folder tree and map](#folder-tree-and-map)
- [Slate or glass](#slate-or-glass)
- [Colours of the stack](#colours-of-the-stack)
- [Searching](#searching)
- [Tags](#tags)
- [Scanning](#scanning)
- [Scanning as administrator](#scanning-as-administrator)
- [Deleting](#deleting)
- [Freeing up space](#freeing-up-space)
- [Installing and updating](#installing-and-updating)
- [Opening it](#opening-it)
- [On a Mac](#on-a-mac)
- [What to know](#what-to-know)

## Looking inside

Press something in the list or the stack and it opens as a stack of its own. Press a layer,
or its name, to go further in. Backspace, the back button of the mouse or the path at the
top lead out again.

If there is more than fits, turn the wheel over it, or use the arrow keys, Page Up, Page
Down, Home and End. The largest is always at the top.

Right-click anything, here or in a list, the tree or the map, to show it in File Explorer, to
copy its full path, to [delete](#deleting) it, or to [tag](#tags) it.

## Folder tree and map

Settings has two looks: the explained list, and a folder tree above a map. Each block in
the map is as large as the file it stands for, in the colour of its type. What is too small
for a block of its own is shown together, in the same colours.

- Rest the pointer on a block or a line for a card with the full path, the size, how much of
  its folder and of the drive that is, when a file last changed, and whether it can go.
- Double-click a folder in the map to zoom in, and press Escape to zoom out.
- Drag the line between the tree and the map to make either larger. All the way up or down
  only one of them is left. A double-click puts it back.

## Slate or glass

Under *What it's made of* in Settings, choose slate or frosted glass, each in light and dark.
Through glass you see what is behind the window, blurred. Windows 10 can't do that, so there
the background is plain. On Windows 11 it is plain too while another window is in front, or
if you have turned off transparency effects.

## Colours of the stack

Settings has five sets of colours for what is safe to delete, your call, to be left alone and
not explained yet. *Easy to tell apart* also works for eyes that see red and green alike.

Press *Your own* to make a set yourself. It starts with the colours you had. Choose what a
colour is for, then pick it on the wheel: around it are the colours, and further out they
are stronger. The strip below makes it darker or brighter. *Start over* goes back to slate.

The colours are the same everywhere: in the stack, the list, the figures above it and the
cards. Buttons that delete and what you have deleted stay red.

## Searching

Works like [Everything](https://www.voidtools.com), which inspired it, and uses
the same words where it can:

| Type | To find |
| --- | --- |
| `beach 2024` | names with both words |
| `"beach 2024"` | exactly that |
| `cat\|dog` | either one |
| `!draft` | without that word |
| `*.psd` | `*` is any letters, `?` is one |
| `ext:mp4;mkv` | file types |
| `video:` `pic:` `audio:` `doc:` `zip:` `exe:` | kinds of file |
| `size:>1gb` `size:10mb..50mb` | sizes |
| `dm:week` `dm:2024` `dm:<2023-06` | when it last changed |
| `old:6m` | not changed for that long (`d`, `w`, `m`, `y`) |
| `path:downloads` | anywhere in the full path |
| `tag:keep` `tag:` | what you gave that tag, or any |
| `folder:` `file:` | only folders, or only files |

Ctrl+F opens search from anywhere. Enter opens a result, Ctrl+Enter shows it in
File Explorer. "Save this list" writes everything found to a CSV file.

## Tags

Nobody has explained every folder there is, but you may know what one is for.
Right-click it, in any list, a stack, the tree or the map. Below the three buttons are twelve
tags, such as Check later, Can go, Games, Apps and Photos, or type your own. From the
keyboard, use the menu key.

Tag a folder Games, Apps or anything else that says what it is, and it gets the picture
for that. If nobody has explained it, it also moves from "Not explained yet" to "Your
call". A tag never makes anything safe to delete.

Tags show up everywhere the folder or file does. The search page has a button for
each tag you use. Typing `tag:` finds all that is tagged, and `tag:games` or
`tag:"check later"` one of them. When Stowaway moves something its tags go
along. They are only a note for you: a tag doesn't protect anything from being
deleted.

## Scanning

The first scan of a drive opens every folder. After that Stowaway remembers what
was there, asks NTFS's own log which folders changed since, and only looks at
those. The result is the same as that of a full scan.

Everything is read from the start again once a week, and whenever the log doesn't
reach back far enough or the sizes don't fit what Windows says is in use. This
works on built-in NTFS drives. The names and sizes are kept in Stowaway's own
folder, compressed. Settings shows how much it is and can turn it off, which deletes it.

## Scanning as administrator

Optional, from the start page, below a scan or in Settings. Windows asks first, once
each time you open Stowaway. It then reads an NTFS drive's own table of files, as
WizTree does, instead of opening every folder. That includes the folders Windows
keeps private and makes a first scan faster. If a scan takes long without these rights,
Stowaway offers to go on with them.

The window itself never gets these rights. A second copy of the program does, and
all it can do is read a drive's table and hand over names, sizes and dates. First it
has Windows finish writing to the drive, so that the table is up to date. It can't
open, change or delete anything itself, and it ends when you close the window.
Deleting and moving happen with your ordinary rights, as always.

- Nothing from such a scan is remembered, because other programs could read what
  only an administrator may see. So there is no list of what grew since last time.
- It isn't possible from a folder that other programs can change, such as
  Downloads. The setup puts Stowaway in Program Files.

[The security page](../.github/SECURITY.md) says what it guards against and what it can't.

## Deleting

Right-click anything and choose Delete: a layer of the stack, a line of a list or the
folder tree, or a block of the map. Or press Delete on it, or use its button. In a
search, Ctrl and Shift select several. Stowaway first adds up what would go, says what happens if you do
it, and then asks:

- **Move to Recycle Bin**, so that a mistake can be undone. The space comes free when
  you empty the bin.
- **Delete for good.**

Some things it won't touch: Windows itself, anything marked *leave alone*, other
people's files, and folders that have to be there, such as Documents or Program
Files (what is in those can go). For caches and temporary files it empties the
folder and leaves the folder itself. Files in use stay, and it says how many. Of a
duplicate, one copy always stays: the contents are compared again first.

What you deleted stays where it was, in red and with a line through its name, until the
next scan. Its size is the one it had. The totals around it are already without it.

Windows deletes for good, without a word, whatever is too large for the Recycle
Bin. Stowaway checks how much the bin holds and tells you instead.

## Freeing up space

Only when you press a button, Stowaway also

- moves a folder to another drive, leaving a link so that programs still find it
- shrinks a folder in place with Windows' own file compression, and undoes it
- empties the Recycle Bin
- limits the page file, and shrinks or turns off hibernation
- finds duplicates by comparing contents rather than names, on all drives or those you
  pick, and deletes the copies you choose

## Installing and updating

Needs 64-bit Windows 10 (1809) or 11. The setup asks for an administrator, so
that nothing else can swap the program's files later. It isn't signed, so
Windows may warn you about it.

Once a day Stowaway asks GitHub whether there is a newer release, and Settings has
a button to ask right away. All GitHub gets to see is that a copy of Stowaway
asked. If there is one, Update downloads it from this project's releases, checks
it against GitHub's checksum and starts the setup, for which Windows asks as
usual. Nothing can change the file in between.

When a new version is out, Windows shows a notification. Press it to install. It
comes once for each version, while Stowaway is open or waits [beside the
clock](#opening-it). The notification and the daily question can each be turned off.

### Updating with Git

As long as this project is private, GitHub shows its releases to nobody. If you can
see it and [Git for Windows](https://git-scm.com/download/win) (2.32 or newer) is
signed in to GitHub, the same Update button gets new versions through Git. Stowaway
never sees how you sign in.

With a copy of the source, `git pull` gets the newest and
[CONTRIBUTING.md](../.github/CONTRIBUTING.md#building) says how to make the setup yourself.

## Opening it

Settings has a few ways to have it at hand. None of them is on until you say so.

- **When Windows starts**, Stowaway can wait beside the clock or open its window.
  Beside the clock it is only an icon that uses about 2 MB of memory and never scans.
  Point at it to see how much room each drive has. It can say when one is almost full,
  which is less than a tenth or 20 GB, whichever is less.
- **In File Explorer**, right-click a folder or drive and choose *Look inside with
  Stowaway*. Windows 11 keeps this under *Show more options*.
- **When Stowaway opens**, it can scan a drive right away.

## On a Mac

One app for Apple silicon and Intel, for macOS 11 or newer. Where this guide says Ctrl it is
Command here, and Finder, the Trash and the Dock do what File Explorer, the Recycle Bin and
the taskbar do.

**To install it**, open the downloaded file and drag Stowaway to Applications. Apple hasn't
checked it, which needs a paid membership, so macOS won't open it the first time. Try once,
then go to System Settings > Privacy & Security, scroll down, and press *Open Anyway* next
to Stowaway. After that it opens like any other app.

**To count everything**, press *Full Disk Access* on the start page or in Settings and
switch Stowaway on in the list that opens. Without it macOS asks about some folders and
keeps others closed, such as those of Mail, Messages and Safari. Stowaway says so when
something was left out. It doesn't take administrator rights. After an update macOS may
want this switched off and on again, because it can't tell that it is the same app.

**What works differently:**

- Stowaway says when there is a newer version and opens the page to download it from. It
  doesn't install it by itself.
- Every scan reads the whole drive. macOS has no log that is as reliable as that of NTFS.
- There is no shrinking in place, page file or hibernation, and no icon that waits beside
  the clock.
- macOS starts from several volumes that look like one. Each is counted once, and what
  only macOS uses is shown as its own.
- Copies that macOS makes without using more space, as Finder does when you duplicate a
  file, count in full each time. So the total can be more than what is in use.
- To look through one folder, drop it on Stowaway, in the window or in the Dock.
- A folder with something open in it isn't moved to another drive.

Settings, tags and what Stowaway remembers are in `~/Library/Application Support/Stowaway`.
To remove everything, put Stowaway in the Trash, and that folder too.

## What to know

- The back button of your mouse goes one step back, up to choosing a drive. Alt and
  Left do the same, and so does pressing Storage while it is open for the last step.
- A file with several names counts once.
- It is a single program of less than 5 MB that draws its own window. There is no
  browser in it.
- Animations follow the setting in Windows, or can be turned off in Stowaway's own
  settings.
- While something takes a while, the button on the taskbar shows how far it is.
- Scanning only reads names and sizes. Looking for updates is the only thing
  Stowaway uses the internet for.
- To show what grew, it also remembers the names and sizes of folders over 10 MB
  from up to 12 scans per drive. That, the drives, your tags and the settings are in
  `%LOCALAPPDATA%\Stowaway` on Windows and go when you uninstall. So does what the settings above
  put in your part of the registry.
- Unless you scan as administrator, other accounts and a few Windows folders can't
  be measured. It says how much that is.
- Looking for duplicates reads the files that could be the same, and not again until they
  change or Stowaway is closed. Online-only
  files are left alone. When more than 500 seem to be the same file, it compares
  the first 500 of them.
- Page file and hibernation changes go through Windows' own `reg.exe` and
  `powercfg.exe`, and Windows asks for permission each time.
- Moving copies the folder, compares every byte, and only then removes the
  original. Dates, permissions and the "downloaded from the internet" mark go
  along, as far as the other drive can keep them. Folders with links or online-only
  files in them are refused.
- Windows' own folders can't be shrunk, moved or deleted.
- Deleting never follows a link: the link goes and what it points to stays.
