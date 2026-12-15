# Profile-guided builds

A profile-guided build of `larp.exe` is compiled with a record of which code the game really runs, so
the compiler lays out and inlines the hot paths better. It changes nothing in what the program does.
On an RX 7900 XTX with a Ryzen 9 7950X3D, at 4K on an older tree, an otherwise equal build went from
17.29 to 16.88 ms per frame (three runs). Your numbers will differ.

A plain `cargo build --release -p larp` is unchanged and needs none of this.

## What it takes

- Rust as for any build, and `llvm-profdata` of the same LLVM as the compiler: `rustup component add llvm-tools`.
- A PowerShell window and a few minutes of play.

## Making the build

```powershell
tools\build-pgo.ps1 [-ProfileDir <folder>] [-LlvmProfdata <path>] [-ExtraRustFlags '<flags>']
```

1. It builds `larp.exe` with `-C profile-generate` and `--cfg larp_pgo` in `target-pgo-gen\`. With that
   cfg the program writes its profile every 10 seconds (`write_profile` in `apps/larp/src/run.rs`), because
   the game is normally ended from outside and nothing runs at its exit.
2. It stops and tells you to put that `larp.exe` in the `bin` folder of a package, set
   `$env:LLVM_PROFILE_FILE` to a name with `%p` in it (the script prints the line) and start the game from
   that same window. `%p` is the process id: every run writes its own file instead of replacing one.
   Play a few minutes of what you want fast, then close the game and press Enter.
3. It merges the `larp-*.profraw` files with `llvm-profdata` into `larp.profdata`, and builds again with
   `-C profile-use` in `target-pgo\`. The result is `target-pgo\release\larp.exe`.

`-ProfileDir` (default `pgo-profile` in the repository, ignored by git) holds the raw and the merged profile.
`-SkipInstrumented` goes straight to the playing with the instrumented build already made.

## Rules

- The profile is remade when the hot code changes. A profile of older code still builds, but the functions
  that changed get no help from it.
- The profile must come from a build with the same compiler flags as the build that uses it: pass the same
  `-ExtraRustFlags` (for example `-C target-cpu=...`) to the script every time.
- A profile holds counters of our code only: how often each branch and function ran. Nothing of the game
  is in it.

## For maintainers

The release workflow is not changed by this. A release made by hand could use the script in place of
`cargo build --release -p larp`: run it on the commit being released with the flags the release uses, play
a typical session on the instrumented build, and ship `target-pgo\release\larp.exe`. Keep the merged
`larp.profdata` of that release (it is a few megabytes) if the same build is to be made again without
playing; it is not valid for a later commit that changed the hot code.
