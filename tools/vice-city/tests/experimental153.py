"""Check ray guard routing on disposable AMD 4.7.3 files, without running a game.

Windows PowerShell 5.1 and Python 3, with a trusted launcher package:
    python -B experimental153.py <stock-folder> <ZIP> [another-ZIP]
"""

import argparse
import json
import os
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from unittest.mock import patch
from zipfile import ZipFile

from standard import check, powershell, snapshot


GUARDED = {Path(h + '.compute.dxil') for h in (
    'b58eb3ca6ee46427', '3592426e3e9142d8', '6d7fe7745ab9c6d8',
)}
SHADOWS = {Path(h + '.compute.dxil') for h in (
    '002e93a6cc2aa355', '0e64f14fae060d04', '191ecaed66eea3b1',
    '96ccb14ef981fd85', 'b8f3f7979d6bbc50', 'dbdbf36298727135',
    'eae3498e6553afa8',
)}

ROUTE = r"""
[ordered]@{
    runtime = Split-Path -Leaf $runtime
    shaders = $env:LARP_SHADER_REPLACE
    dred = $env:LARP_D3D12_DRED
    audio = $env:LARP_AUDIO_OFFLOAD
    pointer = $env:LARP_MENU_POINTER
    settings = $env:LARP_NATIVE_SETTINGS
} | ConvertTo-Json -Compress
"""

# Reload the installed UI and use the real reset button with only ray guard on.
RESET = r"""
param([string]$Launcher)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot $Launcher) -NoStart -Shot unused.png -TestSet 'state:console=x'
function Read-Widgets($node) {
    if ($node -is [Windows.Controls.Button] -or $node -is [Windows.Controls.RadioButton]) { $node }
    foreach ($child in [Windows.LogicalTreeHelper]::GetChildren($node)) {
        if ($child -is [Windows.DependencyObject]) { Read-Widgets $child }
    }
}
function Check-Guard($expected) {
    $radio = @(Read-Widgets $ui.Content | Where-Object {
        $_ -is [Windows.Controls.RadioButton] -and $_.Tag.id -eq 'launcher:exp_ray_guard' -and $_.IsChecked
    })
    if ($radio.Count -ne 1 -or $radio[0].Tag.v -ne $expected) { throw "Expected ray guard $expected" }
}
($ui.Nav.Children | Where-Object Tag -eq 'Experimental').IsChecked = $true
Check-Guard 'on'
$button = Read-Widgets $ui.Content | Where-Object Content -eq 'Turn all off'
if (!$button -or !$button.IsEnabled) { throw 'Experimental reset missing or disabled' }
$button.RaiseEvent([System.Windows.RoutedEventArgs]::new([System.Windows.Controls.Button]::ClickEvent))
Check-Guard 'off'
Save-All
'PASS WPF ray guard reset'
"""


def check_mode(root, trainer, stock_files):
    binary = root / 'bin'
    script = binary / ('trainer-launch.ps1' if trainer else 'vice-launch.ps1')
    launcher = binary / ('trainer-ui.ps1' if trainer else 'launcher2.ps1')
    prefix, boundary, _ = script.read_text('utf-8-sig').partition("$logs = Join-Path $here 'logs'")
    check(boundary and 'start-process' not in prefix.lower(), f'Review launch boundary in {script.name}')
    probe = binary / 'probe-ray-route.ps1'
    probe.write_text(prefix + ROUTE, encoding='utf-8-sig')
    reset = binary / 'probe-ray-reset.ps1'
    reset.write_text(RESET, encoding='utf-8-sig')
    options = root / 'options.ini'
    state = root / 'launcher.ini'
    state.write_text('x\n', encoding='ascii')
    shadows = snapshot(root / 'vice-city/shadow-fixes')
    check(set(shadows) == SHADOWS | {Path('manifest.json')}, 'Incomplete shadow package')
    check(SHADOWS - stock_files.keys() == {Path('eae3498e6553afa8.compute.dxil')},
          'Unexpected stock shadow set')
    guard_files = snapshot(root / 'vice-city/ray-guard')

    def save(settings):
        result = powershell(root, launcher, '-NoStart', '-Shot', 'unused.png', '-TestSet', settings)
        check('saved; changed now: 0' in result, f'Could not save {settings}')

    def route(*args, guard=False, dred=True, audio=False, pointer=False, settings=False):
        actual = json.loads(powershell(root, probe, *args).splitlines()[-1])
        runtime = 'larp-vice.exe'
        if trainer and not args:
            runtime = 'larp-trainer-menu.exe'
        check(actual['pointer'] == str(int(pointer)), f'Unexpected menu pointer setting in {actual}')
        check(actual['settings'] == str(int(settings)), f'Unexpected native settings in {actual}')
        check(actual['runtime'] == runtime, f'Wrong runtime in {actual}')
        check(actual['dred'] == ('1' if dred else None), f'Wrong crash diagnostics in {actual}')
        check(actual['audio'] == ('1' if audio else None), f'Wrong audio mode in {actual}')
        check(snapshot(binary / 'shader-replace') == stock_files, 'Stock replacement files changed')
        check(actual['shaders'], 'Missing shadow replacement directory')
        folder = Path(actual['shaders']).resolve(strict=True)
        check(root.resolve() in folder.parents and folder != binary / 'shader-replace',
              f'Expected a separate shader folder inside the test installation, got {folder}')
        files = snapshot(folder)
        # Both routes use the same seven shadow shaders. Enabling ray guard
        # adds exactly three changes and leaves all stock sidecars intact.
        expected = stock_files | {p: shadows[p] for p in SHADOWS}
        if guard:
            expected.update({p: guard_files[p] for p in GUARDED})
        check(files == expected, 'Unexpected shader content, file or missing sidecar')
        changed = {p for p in files if stock_files.get(p) != files[p]}
        check(changed == (SHADOWS | GUARDED if guard else SHADOWS),
              f'Unexpected replacement differences: {changed}')
        for path in changed:
            with (folder / path).open('rb') as program:
                check(program.read(4) == b'DXBC', f'Invalid DirectX shader container: {path}')
        return folder

    original = options.read_bytes()
    route()
    save('launcher:exp_menu_pointer=on')
    route(pointer=True)
    save('launcher:exp_menu_pointer=off;launcher:exp_native_settings=on')
    route(settings=True)
    save('launcher:exp_menu_pointer=on')
    route(pointer=True, settings=True)
    save('launcher:exp_ray_guard=on')
    route(guard=True, pointer=True, settings=True)
    route('-PrepareShaders', guard=True, pointer=True, settings=True)
    route('-BenchRuns', '1', '-BenchRoute', '1', guard=True, pointer=True, settings=True)
    result = powershell(root, reset, '-Launcher', launcher.name)
    check('PASS WPF ray guard reset' in result, result)
    route()
    check(options.read_bytes() == original, 'Ray guard changed options.ini')

    save('options:gpu_debug=off')
    route(dred=False)
    save('launcher:exp_ray_guard=on')
    route(guard=True, dred=False)
    save('launcher:exp_audio_offload=on')
    route('-BenchRuns', '1', guard=True, dred=False, audio=True)
    save('launcher:exp_audio_offload=off;launcher:exp_ray_guard=off')
    route(dred=False)

    # Invalid or contradictory hand-edited INI values must fail before launch.
    state.write_text('x\nexp_ray_guard=maybe\n', encoding='ascii')
    powershell(root, probe, reject=True)
    state.write_text('x\nexp_ray_guard=on\n', encoding='ascii')
    options.write_bytes(original.replace(b'shader_replace = on', b'shader_replace = off'))
    powershell(root, probe, reject=True)
    state.write_text('x\nexp_ray_guard=off\n', encoding='ascii')
    disabled = json.loads(powershell(root, probe).splitlines()[-1])
    empty = binary / 'shader-replace-none'
    check(disabled['shaders'] and Path(disabled['shaders']) == empty and empty.is_dir()
          and not snapshot(empty), 'Disabled replacements must select the empty shader directory')
    options.write_bytes(original)
    state.write_text('x\nexp_ray_guard=off\nadvanced = SHADER_REPLACE=other\n', encoding='ascii')
    custom = json.loads(powershell(root, probe).splitlines()[-1])
    check(custom['shaders'] == 'other', 'Explicit shader directories must bypass shadow fixes')
    state.write_text('x\nexp_ray_guard=on\nadvanced = SHADER_REPLACE=other\n', encoding='ascii')
    powershell(root, probe, reject=True)
    state.write_text('x\nexp_ray_guard=on\n', encoding='ascii')
    overlay = route(guard=True)
    shader = sorted(GUARDED)[0]
    for path in (root / 'vice-city' / 'ray-guard' / shader, binary / 'shader-replace' / shader,
                 overlay / shader, overlay / shader.with_suffix('.views')):
        saved = path.read_bytes()
        try:
            path.write_bytes(saved + b'corrupt')
            powershell(root, probe, reject=True)
        finally:
            path.write_bytes(saved)
    route(guard=True)
    probe.unlink()
    reset.unlink()
    print(f'PASS {launcher.name} guard, crash diagnostics, reset, benchmark and shader routing', flush=True)


def exercise(stock, package, root):
    binary = root / 'bin'
    binary.mkdir()
    for name in ('launcher2.ps1', 'launcher-options.json', 'logo.png'):
        shutil.copyfile(stock / 'bin' / name, binary / name)
    shutil.copytree(stock / 'bin/shader-replace', binary / 'shader-replace')
    stock_files = snapshot(binary / 'shader-replace')
    check(GUARDED <= stock_files.keys(), 'Expected unmodified AMD 4.7.3 replacement shaders')
    (binary / 'larp.exe').touch()
    initial = snapshot(binary)
    (root / 'game_scarlett_master.exe').touch()
    (root / 'game-dir.txt').write_text(str(root), encoding='utf-8-sig')
    (root / 'options.ini').write_text('xess_fg = off\ngpu_debug = on\nshader_replace = on\n', encoding='ascii')
    with ZipFile(package) as archive:
        names = archive.namelist()
        check(all(n.startswith('vice-city/') and '..' not in n and ':' not in n and '\\' not in n
                  for n in names), 'Unexpected archive contents')
        trainer = 'vice-city/Trainer.cmd' in names
        archive.extractall(root)
    theme = root / 'vice-city/theme.ps1'
    powershell(root, theme, "-NoShortcut", *(['-Trainer'] if trainer else []))
    for mode in ([False, True] if trainer else [False]):
        check_mode(root, mode, stock_files)
    powershell(root, theme, '-Restore', '-NoShortcut')
    check(snapshot(binary) == initial, 'Restore did not put stock files back')
    print(f'PASS {package.name} preserves stock replacements through install and restore', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('stock', type=Path)
    parser.add_argument('packages', type=Path, nargs='+')
    args = parser.parse_args()
    with patch.dict(os.environ, LARP_SHADER_REPLACE='stale-path', LARP_D3D12_DRED='1'):
        for package in args.packages:
            with TemporaryDirectory(prefix='Vice City ray guard ') as temp:
                exercise(args.stock, package, Path(temp))
