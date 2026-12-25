# Stowaway

Shows what is filling up a Windows PC and explains, in plain English, what each
part is, whether you can delete it and what happens if you do.

![A drive drawn as a stack of slate, with a list of what is on it](docs/storage.jpg)

(The screenshots show a made-up PC.)

## What it does

- **Explains.** Scans a drive or a folder and sorts what it finds into *safe to
  delete*, *your call*, *leave alone* and *not explained yet*.
- **Shows everything.** Settings has a second view: a folder tree with a map of
  every large file, coloured by type.
- **Frees up space**, only when you press a button:
  - moves a folder to another drive, leaving a link so programs still find it
  - shrinks a folder in place with Windows' own file compression, and undoes it
  - empties the Recycle Bin
  - limits the page file and shrinks or turns off hibernation

It doesn't delete what it finds. It tells you where to do that yourself.

![The folder tree and map](docs/map.jpg)

## Installing

Needs 64-bit Windows 10 (1809) or 11. The setup asks for an administrator, so
that nothing else can swap the program's files later. It isn't signed, so
Windows may warn you about it.

## What to know

- Scanning only reads names and sizes. Stowaway has no network code of its own.
- It runs without administrator rights, so other accounts and a few Windows
  folders can't be measured. It says how much that is.
- Page file and hibernation changes go through Windows' own `reg.exe` and
  `powercfg.exe`, and Windows asks for permission each time.
- Moving copies the folder, compares every byte, and only then removes the
  original. Folders with links or online-only files in them are refused. File
  permissions are not copied: the folder takes on those of its new place.
- Windows' own folders can't be shrunk or moved.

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

To work on the look without scanning anything, run `dev\serve.ps1` and open
<http://localhost:4178>. It shows the same pages with a made-up PC.

## Licence

[MIT](LICENSE). The libraries it uses are listed in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
