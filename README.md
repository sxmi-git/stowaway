<picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/cover-light.png"><img src="assets/pictures/cover-dark.png" alt="Stowaway. See what is filling up your computer, and what you can delete. A stack of slate in four colours: safe to delete, your call, leave alone, and not explained yet."></picture>

<a href="https://github.com/sxmi-git/stowaway/releases/latest"><picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/download-light.png"><img src="assets/pictures/download-dark.png" width="236" alt="Download for Windows"></picture></a>
<a href="https://github.com/sxmi-git/stowaway/releases/latest"><picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/download-mac-light.png"><img src="assets/pictures/download-mac-dark.png" width="236" alt="Download for Mac"></picture></a>

For Windows 10 and 11, and for macOS 11 or newer on Apple silicon and Intel. One small
program, with no browser inside and no account.

## Press it and it opens

Stowaway scans a drive in seconds and stacks up what it finds, the largest on top, each
slab as thick as the space it takes. Press one to see what is in it, what it is for, and
what happens if you delete it.

<picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/open-light.png"><img src="assets/pictures/open-dark.png" alt="Xbox games is pressed in the list and pops out as a stack of its own, with a slab for each game"></picture>

## Find any file as you type

Every name on every drive, narrowed down by size, date, kind or tag. The list keeps up
while files change. The guide has [all the words you can use](docs/guide.md#searching).

<picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/search-light.png"><img src="assets/pictures/search-dark.png" alt="Every file over 1 GB, largest first"></picture>

## See everything at once

Settings has a second look: a folder tree, with a map of every large file coloured by type.
Rest the pointer on anything to see its full path, its size and how much of the drive that
is. Double-click a folder in the map to zoom in, and drag the line between the two to make
either larger. Both looks come in slate and in [frosted glass](docs/guide.md#slate-or-glass),
light and dark, and you can [choose the colours of the stack](docs/guide.md#colours-of-the-stack).

<picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/map-light.png"><img src="assets/pictures/map-dark.png" alt="The folder tree above a map of files, with a card beside the pointer that shows the path and size of a video"></picture>

## Then make room

| Delete, with a way back | Tag what you know |
| --- | --- |
| <picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/delete-light.png"><img src="assets/pictures/delete-dark.png" width="410" alt="A question before a folder is emptied: move to Recycle Bin, or delete for good"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/tags-light.png"><img src="assets/pictures/tags-dark.png" width="410" alt="The right-click menu: Show in File Explorer, Copy path, Delete, and tags such as Check later, Games and Music"></picture> |
| **See what grew since last time** | **Win back what Windows keeps** |
| <picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/changes-light.png"><img src="assets/pictures/changes-dark.png" width="410" alt="Folders that got bigger or smaller, and by how much"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/space-light.png"><img src="assets/pictures/space-dark.png" width="410" alt="Cards for the Recycle Bin and the hibernation file"></picture> |

It also finds duplicates, moves folders to another drive without breaking the programs that
use them, and on Windows shrinks folders in place.

## On a Mac

The same pages, with explanations written for Macs: app caches, iPhone backups, what Xcode
leaves behind, and what belongs to macOS.

<picture><source media="(prefers-color-scheme: light)" srcset="assets/pictures/mac-light.png"><img src="assets/pictures/mac-dark.png" alt="Stowaway on a Mac, with a stack of what is on Macintosh HD beside the list"></picture>

It is new: tested on Intel Macs, but not yet on one with Apple silicon. Apple hasn't checked
it either, so the first time it takes [two more presses to open](docs/guide.md#on-a-mac).

## Careful

- Nothing is deleted without asking, and Windows or macOS itself can't be.
- Nothing about your computer leaves it. Stowaway only goes online to look for a newer version
  and to get it.
- It needs no administrator rights. If you let it scan with them, the window still never
  gets them.
- It isn't signed yet, so Windows or macOS may warn you about it.

## More

- [Guide](docs/guide.md): everything it does, in detail
- [Changes](docs/changes.md) in each version
- [Explain a folder](.github/CONTRIBUTING.md) that Stowaway doesn't know yet, which needs no programming
- [Security](.github/SECURITY.md): what it guards against, and what it can't

The pictures show a made-up PC and a made-up Mac. [MIT licence](LICENSE.txt).
