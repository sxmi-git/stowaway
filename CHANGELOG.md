# Changes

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

- Sorting what a scan found is quicker. It only follows the explanations that can
  still fit.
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
