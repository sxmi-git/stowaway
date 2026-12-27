# Stowaway

Shows what is filling up a Windows PC and explains, in plain English, what each
part is, whether you can delete it and what happens if you do.

![A drive drawn as a stack of slate, with a list of what is on it](docs/storage.jpg)

(The screenshots show a made-up PC.)

## What it does

- **Explains.** Scans a drive or a folder in seconds. Sorts what it finds into *safe to delete*, *your call*,
  *leave alone* and *not explained yet*.
- **Opens up.** Press anything and it pops out as a stack of its own, with a slab for
  each game, folder or file in it. Press one of those to go further in.
- **Shows everything.** Settings has a second view: a folder tree with a map of
  every large file, coloured by type. Double-click a folder in the map to zoom in.
- **Remembers what you know.** Right-click anything to give it a [tag](#tags).
- **Finds files instantly.** Every name on every drive is searched as you type,
  and results keep up as files change. See [searching](#searching).
- **Shows what grew.** Scan a drive again another day to see which folders got
  bigger or smaller.
- **Finds duplicates**, by comparing contents rather than names.
- **Deletes**, straight from any of these lists. See [deleting](#deleting).
- **Frees up space** in other ways, only when you press a button:
  - moves a folder to another drive, leaving a link so programs still find it
  - shrinks a folder in place with Windows' own file compression, and undoes it
  - empties the Recycle Bin
  - limits the page file and shrinks or turns off hibernation

![Xbox games popped out as a stack of its own, with the size of each game](docs/inside.jpg)

Rather have a list with bars? Settings has that too.

![The folder tree and map](docs/map.jpg)

| | |
| --- | --- |
| ![Asking before a folder is emptied](docs/delete.jpg) | ![Files that are there more than once](docs/duplicates.jpg) |
| ![Which folders grew since last time](docs/changes.jpg) | ![Ways to free up space](docs/space.jpg) |

It follows the light or dark colours of Windows, or whichever you choose.

![The same drive in light colours](docs/light.jpg)

## Tags

Nobody has explained every folder there is, but you may know what one is for.
Right-click it, in any list, a stack, the tree or the map. Twelve tags are ready to
use, such as Check later, Can go, Games, Apps and Photos, or type your own. From the
keyboard, use the menu key.

![Adding a tag to a folder that isn't explained yet](docs/tags.jpg)

Tags show up everywhere the folder or file does. The search page has a button for
each tag you use. Typing `tag:` finds all that is tagged, and `tag:games` or
`tag:"check later"` one of them. When Stowaway moves something its tags go
along. They are only a note for you: a tag doesn't protect anything from being
deleted.

## Searching

![Searching for everything that has a tag](docs/search.jpg)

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

## Scanning

The first scan of a drive opens every folder. After that Stowaway remembers what
was there, asks NTFS's own log which folders changed since, and only looks at
those. The result is the same as that of a full scan.

Everything is read from the start again once a week, and whenever the log doesn't
reach back far enough or the sizes don't fit what Windows says is in use. This
works on built-in NTFS drives. The names and sizes are kept in Stowaway's own
folder, compressed. Settings shows how much it is and can turn it off, which deletes it.

## Deleting

Press Delete on anything in a list, or use its button. In a search, Ctrl and Shift
select several. Stowaway first adds up what would go, says what happens if you do
it, and then asks:

- **Move to Recycle Bin**, so that a mistake can be undone. The space comes free when
  you empty the bin.
- **Delete for good.**

Some things it won't touch: Windows itself, anything marked *leave alone*, other
people's files, and folders that have to be there, such as Documents or Program
Files (what is in those can go). For caches and temporary files it empties the
folder and leaves the folder itself. Files in use stay, and it says how many. Of a
duplicate, one copy always stays: the contents are compared again first.

Windows deletes for good, without a word, whatever is too large for the Recycle
Bin. Stowaway checks how much the bin holds and tells you instead.

## Scanning as administrator

Optional, from the start page, below a scan or in Settings. Windows asks first, once
each time you open Stowaway. It then reads an NTFS drive's own table of files, as
WizTree does, instead of opening every folder. That includes the folders Windows
keeps private and makes a first scan faster.

The window itself never gets these rights. A second copy of the program does, and
all it can do is read a drive's table and hand over names, sizes and dates. It
can't open, change or delete anything, and it ends when you close the window.
Deleting and moving happen with your ordinary rights, as always.

- Nothing from such a scan is remembered, because other programs could read what
  only an administrator may see. So there is no list of what grew since last time.
- It isn't possible from a folder that other programs can change, such as
  Downloads. The setup puts Stowaway in Program Files.

[SECURITY.md](SECURITY.md) says what it guards against and what it can't.

## Installing

Needs 64-bit Windows 10 (1809) or 11. The setup asks for an administrator, so
that nothing else can swap the program's files later. It isn't signed, so
Windows may warn you about it.

Once a day Stowaway asks GitHub whether there is a newer release, and Settings has
a button to ask right away. All GitHub gets to see is that a copy of Stowaway
asked. If there is one, Update downloads it from this project's releases, checks
it against GitHub's checksum and starts the setup, for which Windows asks as
usual. Nothing can change the file in between. The daily question can be turned off.

### Updating with Git

As long as this project is private, GitHub shows its releases to nobody. If you can
see it and [Git for Windows](https://git-scm.com/download/win) is signed in to
GitHub, the same Update button gets new versions through Git. Stowaway never sees
how you sign in.

With a copy of the source, `git pull` gets the newest and [Building](#building)
says how to make the setup yourself.

## Opening it

Settings has a few ways to have it at hand. None of them is on until you say so.

- **When Windows starts**, Stowaway can wait beside the clock or open its window.
  Beside the clock it is only an icon that uses about 2 MB of memory and never scans.
  Point at it to see how much room each drive has. It can say when one is almost full,
  which is less than a tenth or 20 GB, whichever is less.
- **In File Explorer**, right-click a folder or drive and choose *Look inside with
  Stowaway*. Windows 11 keeps this under *Show more options*.
- **When Stowaway opens**, it can scan a drive right away.

## What to know

- A file with several names counts once.
- Animations follow the setting in Windows, or can be turned off in Stowaway's own
  settings.
- Scanning only reads names and sizes. Looking for updates is the only thing
  Stowaway uses the internet for.
- To show what grew, it also remembers the names and sizes of folders over 10 MB
  from up to 12 scans per drive. That, the drives, your tags and the settings are in
  `%LOCALAPPDATA%\Stowaway` and go when you uninstall. So does what the settings above
  put in your part of the registry.
- Unless you scan as administrator, other accounts and a few Windows folders can't
  be measured. It says how much that is.
- Looking for duplicates reads the files that could be the same. Online-only
  files are left alone.
- Page file and hibernation changes go through Windows' own `reg.exe` and
  `powercfg.exe`, and Windows asks for permission each time.
- Moving copies the folder, compares every byte, and only then removes the
  original. Dates, permissions and the "downloaded from the internet" mark go
  along, as far as the other drive can keep them. Folders with links or online-only
  files in them are refused.
- Windows' own folders can't be shrunk, moved or deleted.
- Deleting never follows a link: the link goes and what it points to stays.

## Adding an explanation

This is the most useful thing to contribute, and needs no programming. Each file
in [`explanations`](explanations) covers one thing:

```toml
name = "Steam's saved web pages"
verdict = "safe"            # safe, yours or keep
paths = ["{local}/Steam/htmlcache"]
what = "Pictures and pages from the Steam store and community."
if_deleted = "They load again when you visit them."
how = "Quit Steam first."   # optional
icon = "web"                # a name from ui/icons.js
delete = true               # optional: for *yours*, offer to delete all of it
```

Say `safe` only if the thing comes back by itself or is never missed. The tests
check that every file is complete.

## Building

Install [Rust](https://rustup.rs), then:

```
cargo test
cargo build --release
```

With the `x86_64-pc-windows-gnu` toolchain, `WebView2Loader.dll` has to sit
beside `stowaway.exe`; it is in the build's `webview2-com-sys` output folder.

The installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```
.\setup\build.ps1 -Bin target\release -Out target\setup
```

Installed copies find an update once it is a release on GitHub with a tag such as
`v0.4.0` and the setup attached. For those that update with Git while the project is
private, this puts a setup where they look:

```
.\setup\publish.ps1 -Setup "target\setup\Stowaway Setup 0.4.0.exe"
```

The build script refuses a program that has the
names of your own folders in it, and says how to leave them out.

To work on the look without scanning anything, run `dev\serve.ps1` and open
<http://localhost:4178>. It shows the same pages with a made-up PC.

## Licence

[MIT](LICENSE). The libraries it uses are listed in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
