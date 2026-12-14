"""Exercise a trusted Vice City 1.5.2 release on disposable stock AMD 4.7.3 files.

Run on Windows with Python 3 and Windows PowerShell 5.1:
    python -B experimental152.py <stock-folder> <ZIP> [another-ZIP]

No game, plugin or companion binary is started.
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


# Stop before creating logs or launching a process. Include old experiments and
# the user's gain and reverb settings to catch unexpected interactions.
ROUTE = r"""
[ordered]@{
    runtime = Split-Path -Leaf $runtime
    weather = $env:LARP_WEATHER_FIX
    log = $env:LARP_LOG
    audio = $env:LARP_AUDIO_OFFLOAD
    apu = $env:LARP_APU_THREADS
    dsp = $env:LARP_DSP_THREADS
    buffer = $env:LARP_AUDIO_BUFFER_MS
    gain = $env:LARP_DSP_GAIN
    reverb = $env:LARP_DSP_CONVOLVE
    windows = $env:LARP_EXP_WINDOW_CULL_ORDER
    indirect = $env:LARP_EXP_INDIRECT_DRAW_BUDGET
    wait = $env:LARP_PIPELINE_WAIT_MS
    pacing = $env:LARP_EXP_FRAME_PACING
    mvfg = $env:LARP_EXP_MVFG
    layout = $env:LARP_VEHICLE_LAYOUT
    late = $env:LARP_LATE_MOST
} | ConvertTo-Json -Compress
"""


# Reload in a fresh WPF instance. Inspect the rendered controls, then press the
# real Experimental reset button. Weather is on a different tab and must survive.
RESET = r"""
param([string]$Launcher)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot $Launcher) -NoStart -Shot unused.png -TestSet 'state:console=x'
function Read-Widgets($node) {
    if ($node -is [Windows.Controls.Button]) { $node }
    if ($node -is [Windows.Controls.RadioButton] -and $node.IsChecked) { $node }
    if ($node -is [Windows.Controls.ComboBox]) { $node }
    foreach ($child in [Windows.LogicalTreeHelper]::GetChildren($node)) {
        if ($child -is [Windows.DependencyObject]) { Read-Widgets $child }
    }
}
function Check-Page($page, $expected) {
    ($ui.Nav.Children | Where-Object Tag -eq $page).IsChecked = $true
    if ($ui.Title.Text -ne $page) { throw "Cannot navigate to $page" }
    $actual = @{}
    foreach ($widget in Read-Widgets $ui.Content) {
        if ($widget -is [Windows.Controls.ComboBox]) { $actual[$widget.Tag] = $widget.SelectedItem.Tag }
        if ($widget -is [Windows.Controls.RadioButton]) { $actual[$widget.Tag.id] = $widget.Tag.v }
    }
    foreach ($key in $expected.Keys) {
        if ($actual["launcher:$key"] -ne $expected[$key]) { throw "Failed to reload $key on $page" }
    }
}
Check-Page 'Graphics' @{weather_fix='on'}
Check-Page 'Experimental' @{exp_audio_offload='on'; exp_apu_threads='6'; exp_dsp_threads='3'; exp_audio_buffer='80'}
$button = Read-Widgets $ui.Content | Where-Object Content -eq 'Turn all off'
if (!$button -or !$button.IsEnabled) { throw 'Experimental reset missing or disabled' }
$button.RaiseEvent([System.Windows.RoutedEventArgs]::new([System.Windows.Controls.Button]::ClickEvent))
if ($values['launcher:weather_fix'] -ne 'on') { throw 'Experiment reset changed weather' }
Check-Page 'Experimental' @{exp_audio_offload='off'}
if (Read-Widgets $ui.Content | Where-Object { $_.Tag -eq 'launcher:exp_audio_buffer' }) {
    throw 'Audio tuning should be hidden when offload is off'
}
Save-All
'PASS WPF reload and reset'
"""


def check_mode(root, trainer):
    binary = root / 'bin'
    script = binary / ('trainer-launch.ps1' if trainer else 'vice-launch.ps1')
    launcher = binary / ('trainer-ui.ps1' if trainer else 'launcher2.ps1')
    prefix, boundary, _ = script.read_text('utf-8-sig').partition("$logs = Join-Path $here 'logs'")
    check(boundary and 'start-process' not in prefix.lower(), f'Review launch boundary in {script.name}')
    probe = binary / 'probe-route.ps1'
    probe.write_text(prefix + ROUTE, encoding='utf-8-sig')
    reset = binary / 'probe-reset.ps1'
    reset.write_text(RESET, encoding='utf-8-sig')

    def save(settings):
        test = ';'.join('launcher:' + pair for pair in settings.split(';'))
        result = powershell(root, launcher, '-NoStart', '-Shot', 'unused.png', '-TestSet', test)
        check('saved; changed now: 0' in result, f'Could not save {test}')

    def route(*args, weather=False, audio=None, graphics=False, layout=False, late=None, log=None):
        runtime = 'larp-vice.exe'
        if trainer and not args:
            runtime = 'larp-trainer-menu.exe'
        apu, dsp, buffer = audio or (None, None, None)
        expected = dict(runtime=runtime, weather='1' if weather else None, audio='1' if audio else None,
                        apu=apu, dsp=dsp, buffer=buffer, gain='0.8', reverb='0',
                        windows='1' if graphics else None, indirect='1' if graphics else None,
                        wait='8' if graphics else None, pacing='1' if graphics else None,
                        mvfg='3' if graphics else None, layout='2' if layout else None, late=late, log=log)
        actual = json.loads(powershell(root, probe, *args).splitlines()[-1])
        for key in ('audio', 'weather', 'windows', 'indirect', 'pacing', 'mvfg'):
            if actual[key] == '0':
                actual[key] = None
        check(actual == expected, f'{script.name} expected {expected}, got {actual}')

    route()
    save('weather_fix=on')
    route(weather=True)
    save('weather_fix=off;exp_audio_offload=on')
    route(audio=('4', '2', '60'))
    save('weather_fix=on;exp_apu_threads=6;exp_dsp_threads=3;exp_audio_buffer=80;'
         'exp_window_cull_order=on;exp_indirect_draw_budget=on;exp_frame_pacing=on;exp_mvfg=3')
    route(weather=True, audio=('6', '3', '80'), graphics=True)
    result = powershell(root, reset, '-Launcher', launcher.name)
    check('PASS WPF reload and reset' in result, result)
    route(weather=True)
    save('exp_audio_offload=on')
    route(weather=True, audio=('6', '3', '80'))
    save('weather_fix=off;exp_audio_offload=off;vehicle_layout=pattern2')
    route(layout=True)
    route('-PrepareShaders', layout=True)
    save('vehicle_layout=default')
    route()

    state = root / 'launcher.ini'
    saved = state.read_bytes()
    with patch.dict(os.environ, RUST_LOG='warn'):
        state.write_text('x\nadvanced = AUDIO_DIAG=1\n', encoding='ascii')
        route(log='info')
        state.write_text('x\nadvanced = AUDIO_DIAG=1;LOG=error\n', encoding='ascii')
        route(log='error')
    # A previous Advanced weather toggle is honoured until the dedicated
    # control is changed. Leave unrelated advanced settings in effect.
    state.write_text('x\nadvanced = LATE_MOST=128;LARP_WEATHER_FIX=1;\n', encoding='ascii')
    route(weather=True, late='128')
    save('weather_fix=off')
    route(late='128')
    for pair in ('exp_audio_offload=maybe', 'exp_apu_threads=0', 'exp_dsp_threads=5',
                 'exp_audio_buffer=900', 'weather_fix=maybe'):
        state.write_text(f'x\n{pair}\n', encoding='ascii')
        powershell(root, probe, reject=True)
    state.write_bytes(saved)
    probe.unlink()
    reset.unlink()
    print(f'PASS {launcher.name} audio, weather, WPF reset, graphics, runtime routing and invalid input', flush=True)


def exercise(stock, package, root):
    binary = root / 'bin'
    binary.mkdir()
    for name in ('launcher2.ps1', 'launcher-options.json', 'logo.png'):
        shutil.copyfile(stock / 'bin' / name, binary / name)
    # 1.5.7 validates the stock shader inputs even on a normal launch.
    shutil.copytree(stock / 'bin/shader-replace', binary / 'shader-replace')
    (binary / 'larp.exe').touch()
    initial = snapshot(binary)
    (root / 'game_scarlett_master.exe').touch()
    (root / 'game-dir.txt').write_text(str(root), encoding='utf-8-sig')
    settings = root / 'data/7952987A/settings.ini'
    settings.parent.mkdir(parents=True)
    settings.write_text('[picture]\nframe_generator = fsr\nframe_generation = 2x\n', encoding='ascii')
    options = root / 'options.ini'
    options.write_text('xess_fg = off\npipeline_wait = full\naudio_gain = 0.8\naudio_reverb = off\n', encoding='ascii')
    controls = root / 'controls.ini'
    controls.write_text('profile = custom\nkeyboard_driving = 1\nheadlights = M\nvehicle_action = Shift\n', encoding='ascii')
    originals = {path: path.read_bytes() for path in (settings, options, controls)}
    with ZipFile(package) as archive:
        names = archive.namelist()
        check(all(n.startswith('vice-city/') and '..' not in n and ':' not in n and '\\' not in n
                  for n in names), 'Unexpected archive contents')
        trainer = 'vice-city/Trainer.cmd' in names
        if not trainer:
            check(not any(n.lower().endswith(('.dll', '.asi')) or 'trainer' in n.lower() for n in names),
                  'Unexpected plugins in standard package')
        archive.extractall(root)
    theme = root / 'vice-city/theme.ps1'
    powershell(root, theme, "-NoShortcut", *(['-Trainer'] if trainer else []))
    for name in ('trainer-ui.ps1', 'trainer-launch.ps1', 'larp-trainer-menu.exe', 'vice-menu-input'):
        check((binary / name).exists() == trainer, f'Unexpected install state for {name}')
    for mode in ([False, True] if trainer else [False]):
        # Both entry points share launcher.ini. Start each default-value test
        # cleanly so the first pass cannot supply the second pass's defaults.
        (root / 'launcher.ini').write_text('x\n', encoding='ascii')
        check_mode(root, mode)
        for path, data in originals.items():
            check(path.read_bytes() == data, f'Launcher changed {path.name}')
    powershell(root, theme, '-Restore', '-NoShortcut')
    check(snapshot(binary) == initial, 'Restore did not put stock files back')
    print(f'PASS {package.name} install, profile preservation and stock restore', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('stock', type=Path)
    parser.add_argument('packages', type=Path, nargs='+')
    args = parser.parse_args()
    with patch.dict(os.environ, LARP_AUDIO_OFFLOAD='1', LARP_WEATHER_FIX='1',
                    LARP_APU_THREADS='8', LARP_DSP_THREADS='4', LARP_AUDIO_BUFFER_MS='120'):
        for package in args.packages:
            with TemporaryDirectory(prefix='Vice City experimental ') as temp:
                exercise(args.stock, package, Path(temp))
