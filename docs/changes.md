# Changes

## 1.1.3

- **Driver installers are no longer called safe to delete.** Stowaway said that about
  `C:\AMD` and `C:\NVIDIA`. Windows goes back to what is in there to repair, update or
  remove drivers, so it now says "Leave alone", and doesn't delete them. Drivers that
  are installed still work if you have deleted one of these folders. If one of them won't
  update or uninstall, install it again from its maker's website first.
- A right-click now has Delete as well, on the stack, in an opened stack, in every list,
  in the folder tree and on the map. It asks first, as always.
- **What you delete stays where it was, in red,** with a line through its name and the size
  it had, until the next scan. So you can see what you have done so far. That goes for the
  stacks, the lists, the folder tree, the map, search and duplicates. The totals around it
  are already without it.
- **Choose which drives to look for duplicates on:** one, several or all of them.
- Duplicates are found faster. The largest are shown while it is still looking, and Stop
  keeps what was found, to carry on later. What was compared before and hasn't changed isn't
  read again. Several drives are read at the same time, so a slow one doesn't hold up a fast
  one.
- **Frosted glass, as a second look for everything.** Choose it in Settings, in light or
  dark. What is behind the window shines through, blurred, and menus and boxes blur the page
  under them. It needs Windows 11 or a Mac; on Windows 10 you get the same panels on a plain
  background. Slate stays as it was, and is what you get until you choose.
- **Choose the colours of the stack.** There are five sets in Settings, one of them easy to
  tell apart if you don't see red and green well. Or make your own: pick a colour on a wheel
  for what is safe to delete, your call, to be left alone and not explained yet.
- Hard disks are read in order, so that a scan doesn't go back and forth across the disk. As
  administrator, Stowaway reads the disk's list of files from start to end in large pieces.
  Without those rights it goes through many more folders at once, on every drive, in the
  order they are in on it.
- If a scan takes long, Stowaway offers to go on as administrator.
- Files that Windows has compressed are no longer opened one by one to see what they take up.

## 1.1.2

- Press a layer of an opened stack to open it. Until now only its name beside it did that.
- A stack that holds a lot can be gone through from top to bottom, with the wheel, the bar
  beside it or the arrow keys.
- A right-click starts with Show in File Explorer, or Show in Finder, and Copy path. The
  tags are below them.
- On Windows, Stowaway is no longer taken for a game. Programs that show frames per second
  have nothing to draw over, and Discord doesn't say that you are playing. There is a game
  called Stowaway, so the program's file has a new name. What you had pinned keeps working.

## 1.1.1

- **Stowaway for Macs**, with Apple silicon or Intel and macOS 11 or newer. It has the
  same pages and its own explanations. The guide says [what is different](guide.md#on-a-mac).
- The map has no empty places any more. What is too small to be drawn one by one is
  shown as what it is, in the colours of its types.
- Drag the line between the folder tree and the map to make either larger. All the way up
  or down only one of them is left, and a double-click puts the line back. Stowaway
  remembers where it was.
- Rest the pointer on anything in the tree or the map, and a card beside it shows the full
  path, the size, how much of its folder and the drive that is, when a file last changed,
  and whether it is safe to delete.

## 1.1.0

- The back button of the mouse goes one step back: it closes what is open, leaves the
  page, zooms the map out, and ends at the drives. So do Alt and Left on the keyboard.
- Press Storage while it is open to go back to the drives.

## 1.0.0

- Tag something as a game and it looks like the other games: the same colour and picture,
  in the list, the stack and when it is open. The other tags that say what something is
  do the same.

Safer:

- Deleting stops if a folder on the way there has become a link to somewhere else since
  the scan. Names on a drive that somebody has prepared can't lead out of their folder.
- Something whose name ends in a dot or a space no longer goes to the Recycle Bin, which
  could have taken the thing with the same name without it. It can be deleted for good.
- If one of two copies has changed since they were compared, neither is deleted.
- Looking for updates through Git no longer obeys the settings of the folder Stowaway was
  opened for. It needs Git for Windows 2.32 or newer.
- An update is locked from the moment its download starts.
- Tags stay as they are if the file they are in can't be read for a moment.
- Another person who uses the PC can't keep Stowaway from opening.

Better:

- A folder that Stowaway was opened for can be moved and deleted while it is open.
- Looking for duplicates no longer leaves files out because many have the same size.
- Moving a folder says so when the other drive can't keep its files private, and takes
  along hidden notes on the folder itself.
- Without an internet connection it looks for updates once an hour, not every ten minutes.
- An open search rests while you do something else.

## 0.5.1

- The stack goes from the largest at the top to the smallest at the bottom, like the
  list beside it.
- "Smaller files" and "Everything else" are where their size puts them, in opened
  stacks, their lists and the folder tree.
- After something is deleted, the folder tree puts itself in order again.

## 0.5.0

- Stowaway draws its own window now. Microsoft Edge no longer runs inside it, so it
  opens sooner and uses less memory. It looks the same as before.
- When a new version is out, Windows shows a notification. Press it to install. Settings
  can turn that off.
- "Scan again", or F5, looks through the same place once more.
- Drop a folder or drive on the window to look through it.
- The taskbar shows how far a scan, a move or anything else that takes a while is, and
  lights up when it is done and you are busy elsewhere.
- Left open for days, it still notices new versions.
- Two more explanations: Yarn's cache and Go's build cache.

## 0.4.0

- Stowaway can start with Windows, if you want: as an icon beside the clock that opens
  it when you press it, or with its window. The icon can tell you when a drive is
  almost full.
- Folders and drives can have "Look inside with Stowaway" in their right-click menu.
- It can scan a drive as soon as it opens.
- All of this is off until you turn it on in Settings, and goes when you uninstall.
- The window opens where you left it, at the same size.
- Opening Stowaway while it is open brings its window to the front. Before, there
  were two, which overwrote each other's settings.
- Fixed: after adding a tag while a list was changing, tags in other places could stay
  as they were.
- Fixed: Settings jumped back to the top when scanning as administrator was turned on.
- Uninstalling closes Stowaway first, so that nothing stays behind.

## 0.3.3

- Scanning as administrator works again. Stowaway no longer has to restart for it:
  Windows asks, and the next scan includes the folders Windows keeps private.
- The window itself never has administrator rights any more. A second copy does,
  without a window, and all it can do is read the names and sizes on a drive.
- "Always open as administrator" is now "Always scan as administrator".
- Opened as administrator, Stowaway opens itself again without those rights instead
  of failing.

## 0.3.2

- Pressing something opens it as another stack, with a slab and a size for each thing
  in it. A slab you press unfolds into what is in there. The list with bars from
  0.3.1 is in Settings, under "When you press something in the list".
- Known problem: Stowaway can't open as administrator since 0.3.0. Then it only showed
  a warning from Microsoft Edge, "We couldn't create the data directory". Now it says
  so itself. Everything else works without those rights.
- If Stowaway can't open as administrator, "Always open as administrator" turns itself
  off, so that it opens normally the next time.

## 0.3.1

- Press anything in the list to see what is in it, and go as deep as you like.
- The games of Xbox and GOG are together, each with its size, wherever their folder is.
- Twelve tags are ready to use, such as Check later, Can go, Games and Apps, and the
  search page has a button for each tag in use.
- Updates come through Git while the project is private.

## 0.3

**Safer**, after going through everything Stowaway may do with your files. None of
this could be used from the internet. It needed a harmful program that was already
on the PC, and mostly also Stowaway running as administrator.

- As administrator, everything Stowaway keeps is in a folder that only
  administrators can change. Before, another program could have had it write
  somewhere it shouldn't.
- Moving a folder works through open folders instead of paths, so nothing can be
  swapped halfway. A program's folder keeps its permissions on the new drive, and
  isn't moved to a place where any program could replace it.
- An update is kept where nothing can be put beside it, and is started directly.
- Uninstalling clears your own folder with your rights, not an administrator's.
- Stowaway won't run as administrator from a folder that anybody can change.
- Names written to look like something else, such as a program that shows up as a
  picture, are shown as they are.
- A damaged file of its own can no longer keep Stowaway from starting.

**New**

- Tags. Right-click anything to add one, most of all what isn't explained yet, and
  find it again with `tag:`.
- A new look for the folder tree and the map: guide lines, calmer colours, folders
  that hold only one other folder share a title, and a path to click your way back.
- All movement is smoother. Lists open and close as one piece, nothing overshoots,
  and everything keeps the same few speeds.

**Also**

- Scanning a drive again and moving thousands of small files are quicker.
- Moving keeps everything about a file: dates of folders, the "downloaded from the
  internet" mark, and permissions. The copy is safely on the drive before the
  original goes.
- Things best left alone, and other people's folders, can't be moved either.

## 0.2

- Deletes, to the Recycle Bin or for good, from every list.
- Remembers each drive, so that scanning it again is quicker.
- Looks for updates and installs them.

## 0.1

- Explains what is on a drive or in a folder and whether it can go.
- A folder tree with a map, instant search, duplicates, and what has grown.
- Moves folders to another drive, shrinks them in place, empties the Recycle Bin and
  limits the page file and hibernation.
- Can run as administrator to read a drive's own table of files.
