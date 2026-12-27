# Security

Please report anything that could be misused through
[a private report](../../security/advisories/new) rather than an issue. Say which
version it is and how to see it happen.

## What Stowaway guards against

Stowaway deletes and moves files, and can run as administrator. So it assumes that
another program on the PC may be harmful, may know what Stowaway is about to do, and
may swap a folder for a link at the worst moment.

| What could go wrong | What stops it |
| --- | --- |
| A folder is swapped while something is deleted or moved | Places are opened, held and checked first. After that everything goes through the open folder and never through a path. |
| Another program uses Stowaway's rights as administrator | What it keeps then is in a folder only administrators can open. Your own folders are written to with your ordinary rights. |
| The program itself is swapped | It is installed in Program Files, and won't run as administrator from anywhere that other programs can change. |
| An update isn't genuine | It has to come from this project's releases over HTTPS and match GitHub's checksum. It is held open from then until it is installed. |
| Git does something else while it gets an update | Only a Git that administrators installed is used, without your settings, hooks or anything from the environment that could redirect it, and never as administrator. What arrives has to match the size and checksum that GitHub listed. |
| Another program reaches into Stowaway's window as administrator | The window's Edge part has the same rights as Stowaway then, comes from the folder only administrators can change, and ignores settings from outside. |
| A program loses its protection by being moved | Its permissions go with it, or it isn't moved. |
| A file name tries to do something | The page only gets names as text, can load nothing from outside, and asks for things by number, never by path. |
| A damaged drive or file | Everything read from one is checked. What makes no sense is left out. |

## What it can't guard against

- A harmful program with administrator rights of its own can do anything.
- One without them can still do to your own files whatever you could.
- Whoever gets into this project's GitHub account could publish an update.
