# Vice City UI 1.4.2 for LARP AMD 4.7.2

An optional Windows launcher for the [AMD 4.7.2 Windows package](https://github.com/iceboerg00/larp-amd/releases/tag/amd-4.7.2). Installation preserves existing controls and keeps `bin\larp.exe` in place.

![Vice City launcher on AMD 4.7.2](https://raw.githubusercontent.com/bizzlebug/larp-vice-city-ui/v1.4.2/Play472.png)

## Build and install

Use the project's Windows build prerequisites, including Rust, MSVC, the Windows SDK and DXC. From the root of this source checkout, build the companion and copy it into the theme folder.

```powershell
$env:LARP_VERSION = 'amd-4.7.2-vice-1.4.2'
$env:LARP_RELEASE_VERSION = $env:LARP_VERSION
$env:CARGO_PROFILE_RELEASE_LTO = 'off'
$env:CARGO_PROFILE_RELEASE_DEBUG = '0'
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=/build"
cargo build --release --locked -p larp
Copy-Item -LiteralPath target\release\larp.exe -Destination tools\vice-city\larp-vice.exe
```

1. Finish any shader build and close the launcher and game. If an earlier theme is installed, restore it using its own folder before replacing anything.
2. Copy the full `tools\vice-city` folder next to `launcher.cmd` in an unpacked AMD 4.7.2 release. Keep the folder there for the artwork and restore script.
3. Open PowerShell beside `launcher.cmd` and run the following command.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\vice-city\theme.ps1
```

The installer verifies the original launcher and options table by SHA-256, then backs up the launcher as `bin\launcher2.ps1.vice-original`. Open `launcher.cmd` as usual.

## Keyboard and mouse

Open **Controls** to edit individual bindings or apply **GTA V PC** or **LARP Classic**. Search by action or key, click a binding and press the new key or mouse button. Use **+** for alternatives where supported and **Delete** to clear a slot. Back up `controls.ini` before saving a preset if you want to recover your previous bindings.

The GTA V PC preset enables **Mouse flight**. Pull back to climb, push forward to dive and move sideways to roll. The arrow keys and numpad also control pitch and roll. Use **Save** and restart the game after changing controls.

### Pattern 2 vehicle controls

![Keyboard driving and Pattern 2 vehicle controls](https://raw.githubusercontent.com/bizzlebug/larp-vice-city-ui/v1.4.2/Pattern2.png)

Use this with the game's second control layout. The launcher cannot detect the in-game layout.

1. In **Controls**, turn on **Keyboard driving** and set **Vehicle layout** to **Pattern 2**.
2. Assign **Headlights** and **Horn**, for example `H` and `Mouse3`. If you used the workaround from [#1143](https://github.com/iceboerg00/larp-amd/issues/1143), remove the extra `H` from **Jump** first. Keep your usual jump key.
3. Optionally assign **Vehicle interaction (X)**. Choosing `Shift` replaces lean while driving. Leave the slot empty to keep lean.
4. Save and restart. Choose **Default** to switch back.

Pattern 2 sends Xbox X for headlights while driving. The default layout uses B. X is contextual, so the game decides what it does and may still show the original prompt. Assigning a dedicated horn prevents the on-foot left-stick binding from also honking. These changes apply at the wheel and leave on-foot, flight and gamepad controls alone.

## Display, camera and shaders

- **Display** uses the AMD 4.7.2 **HDR10** and **HDR paper white** settings. Enable Windows HDR on your gaming display first.
- **Graphics → Camera effects** has independent **Speed vignette** and **Aim vignette** switches. Both default to On. Disabling either is experimental and may change exposure or trigger shader rebuilding.
- The shader compilation thread selector offers **4** and **2** for systems where pipeline preparation stalls. Fewer threads may slow a full build.

By default the launcher uses the stock executable. Pattern 2 or either disabled vignette selects `larp-vice.exe` for play, shader preparation and benchmarks. Clear conflicting advanced switches before comparing settings.

## Restore before upgrading

Close the launcher and game. Run this from the folder containing `launcher.cmd`.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\vice-city\theme.ps1 -Restore
```

The script verifies the installed launcher and backup before restoring the original. It keeps saved controls. After a successful restore you can remove the `vice-city` folder.

## Tests

From the checkout root, supply a clean unpacked release and the companion built above. The Windows smoke test uses temporary copies, exercises the launcher settings and verifies restoration without starting the game.

```powershell
cargo test --release --locked -p larp-hle --lib modules::gameinput::
python tools\vice-city\tests\standard.py 'C:\path\to\stock-4.7.2' tools\vice-city\larp-vice.exe
```

## Credits

Based on the [LARP AMD launcher](https://github.com/iceboerg00/larp-amd). Theme code under GPLv3. Sunset generated with OpenAI. GTA VI logo and trademarks belong to their respective owners. Unofficial fan project.
