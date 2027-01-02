# Security

Please report anything that could be misused through
[a private report](https://github.com/sxmi-git/stowaway/security/advisories/new) rather than an issue. Say which
version it is and how to see it happen.

## What Stowaway guards against

Stowaway deletes and moves files, and on Windows can scan as administrator. So it assumes
that another program on the computer may be harmful, may know what Stowaway is about to do, and
may swap a folder for a link at the worst moment.

| What could go wrong | What stops it |
| --- | --- |
| A folder is swapped while something is deleted or moved | Places are opened, held and checked first. After that everything goes through the open folder and never through a path. |
| Another program uses Stowaway's rights as administrator | The window never has them. A separate copy without a window does, which has Windows finish writing to a drive and then only reads its table of files. It takes a drive letter and nothing else, and hands over names, sizes and dates. |
| The program itself is swapped | It is installed in Program Files, and won't ask for administrator rights from anywhere that other programs can change. |
| An update isn't genuine | It has to come from this project's releases over HTTPS and match GitHub's checksum. It is held open from then until it is installed. |
| Git does something else while it gets an update | Only a Git that administrators installed is used, without your settings, hooks or anything from the environment that could redirect it, and never as administrator. What arrives has to match the size and checksum that GitHub listed. |
| Another program talks to that copy instead | Only the window that started it is connected to it, there is one connection at most, and none from the network. It ends when the window does. |
| Another program talks to the window instead of a second copy of Stowaway | Only programs of the same person can. All they can do is have it look through a folder, install a newer version, for which Windows asks as usual, come to the front or close. |
| A program loses its protection by being moved | Its permissions go with it, or it isn't moved. |
| A file name tries to do something | Names are only ever drawn as text. What is pressed is asked for by number, never by path. |
| A damaged drive or file | Everything read from one is checked. What makes no sense is left out. |

## On a Mac

The same goes for files: everything is deleted, moved and measured through open folders, and
a link on the way to one stops it. Stowaway never has more rights than you, and doesn't ask
for a password. It has no part that waits in the background or listens to other programs, and
it doesn't install updates, it only opens their page.

With Full Disk Access it can read what macOS keeps from other programs. It only looks at names,
sizes and dates there, and doesn't write down the names in private folders. It isn't signed by
a developer that Apple knows, so macOS can't tell a changed copy from the real one: get it only
from this project's releases.

## What it can't guard against

- A harmful program with administrator rights of its own can do anything.
- One without them can still do to your own files whatever you could. It could also
  read the names and sizes that Stowaway's window shows, including those of private
  folders after a scan as administrator.
- Whoever gets into this project's GitHub account could publish an update.
