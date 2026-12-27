# Contributing

## Adding an explanation

This is the most useful thing to add, and needs no programming. Each file in
[`explanations`](../explanations) covers one thing:

```toml
name = "Steam's saved web pages"
verdict = "safe"            # safe, yours or keep
paths = ["{local}/Steam/htmlcache"]
what = "Pictures and pages from the Steam store and community."
if_deleted = "They load again when you visit them."
how = "Quit Steam first."   # optional
icon = "web"                # a name from src/page/icons.rs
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

The installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```
.\setup\build.ps1 -Bin target\release -Out target\setup
```

Installed copies find an update once it is a release on GitHub with a tag such as
`v0.5.1` and the setup attached. For those that update with Git while the project is
private, this puts a setup where they look:

```
.\setup\publish.ps1 -Setup "target\setup\Stowaway Setup 0.5.1.exe"
```

The build script refuses a program that has the names of your own folders in it, and
says how to leave them out.

## Working on the look

This draws every page with a made-up PC and keeps the pictures, without opening a
window. Those in the README are drawn this way too.

```
$env:STOWAWAY_PICTURES = "$env:TEMP"
cargo test pictures_of -- --ignored
```

## Where things are

| | |
| --- | --- |
| `src/app.rs` | what happens when something is pressed |
| `src/scan.rs`, `mft.rs`, `index.rs`, `memory.rs`, `watch.rs` | reading drives, remembering them and keeping up with changes |
| `src/delete.rs`, `moving.rs`, `compress.rs`, `dupes.rs` | what can be done with files |
| `src/guard.rs` | opening files so that nothing can be swapped in between |
| `src/page/` | the pages, and in `demo.rs` the made-up PC |
| `src/ui/` | layout, drawing and input, which know nothing about Stowaway |
| `setup/` | the installer, and `embed.rs`, which puts the explanations and the icon into the program |
