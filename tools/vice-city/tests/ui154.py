"""Run the WPF control, topic link and experimental switch checks offline.

Run with python tools/vice-city/tests/ui154.py <stock AMD 4.7.3 folder>.
Only a temporary profile is used. No browser or game is launched.
"""

import argparse
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory

from standard import SOURCE, check, powershell


PROBE = r"""
$ErrorActionPreference = 'Stop'
# Capture the actual hyperlink route without opening a browser.
function Start-Process([string]$FilePath) { $script:openedLink = $FilePath }
. (Join-Path $PSScriptRoot 'launcher2.ps1') -NoStart -Shot unused.png -TestSet 'state:console=x'
function Say($text) { throw $text }
function Find-Widgets($node) {
    if ($node -is [Windows.Documents.Hyperlink] -or $node -is [Windows.Controls.Primitives.ButtonBase]) { $node }
    foreach ($child in [Windows.LogicalTreeHelper]::GetChildren($node)) {
        if ($child -is [Windows.DependencyObject]) { Find-Widgets $child }
    }
}
function Verify-Links([int[]]$expected) {
    $links = @(Find-Widgets $ui.Content | Where-Object { $_ -is [Windows.Documents.Hyperlink] })
    if ($links.Count -ne $expected.Count) { throw "Expected $($expected.Count) links, got $($links.Count)" }
    foreach ($link in $links) {
        $number = [int]$link.Inlines.FirstInline.Text.TrimStart('#')
        if ($number -notin $expected) { throw "Wrong topic $number" }
        $type = if ($number -in 1191,1150,1161,1174) { 'issues' } else { 'pull' }
        $script:openedLink = ''
        $eventArgs = [Windows.Navigation.RequestNavigateEventArgs]::new($link.NavigateUri, '')
        $link.RaiseEvent($eventArgs)
        if (!$eventArgs.Handled -or $script:openedLink -ne "https://github.com/iceboerg00/larp-amd/$type/$number") {
            throw "Unexpected target for $number - $script:openedLink"
        }
    }
}
if ($values['launcher:exp_balanced'] -ne 'on') { throw 'Expected M3 by default' }
if ($expRows.Count -ne 9) { throw 'Expected nine independent experiments' }
foreach ($key in 'exp_menu_pointer','exp_native_settings','exp_ds_speaker','exp_ds_police_radio') {
    if ($values["launcher:$key"] -ne 'off') { throw "$key should start off" }
}
if ($values['launcher:exp_ds_speaker_db'] -ne '0') { throw 'Unexpected speaker volume default' }
($ui.Nav.Children | Where-Object Tag -eq 'Experimental').IsChecked = $true
Verify-Links @(1189,1191,1189,1189,1174,1161,1150,1127,1126,1103,1102)
$ui.Search.Text = '#1174'
Verify-Links @(1174)
$ui.Search.Text = 'DualSense'
$options = @(Find-Widgets $ui.Content | Where-Object { $_.Tag.id -in 'launcher:exp_ds_speaker_db','launcher:exp_ds_police_radio' })
if ($options.Count -ne 6 -or ($options | Where-Object IsEnabled)) { throw 'Speaker options must be disabled until switched on' }
$ui.Search.Text = ''
$on = Find-Widgets $ui.Content | Where-Object { $_.Tag.id -eq 'launcher:exp_ds_speaker' -and $_.Tag.v -eq 'on' }
$on.IsChecked = $true
Render
$options = @(Find-Widgets $ui.Content | Where-Object { $_.Tag.id -in 'launcher:exp_ds_speaker_db','launcher:exp_ds_police_radio' })
if ($options.Count -ne 6 -or ($options | Where-Object { !$_.IsEnabled })) { throw 'Speaker options unavailable' }
($options | Where-Object { $_.Tag.v -eq '12' }).IsChecked = $true
($options | Where-Object { $_.Tag.v -eq 'on' }).IsChecked = $true
Save-All
$mine = Read-Launcher
if ($mine.exp_ds_speaker -ne 'on' -or $mine.exp_ds_police_radio -ne 'on' -or $mine.exp_ds_speaker_db -ne '12') {
    throw 'Speaker options failed to save'
}
$ui.Search.Text = '#1161'
Verify-Links @(1161)
$ui.Search.Text = '#1189'
Verify-Links @(1189,1189)
$ui.Search.Text = '#1191'
Verify-Links @(1191)
$ui.Search.Text = 'Menu shortcuts'
foreach ($key in 'menu_back','menu_prev_tab','menu_next_tab') {
    $buttons = @(Find-Widgets $ui.Content | Where-Object { $_.Tag.id -eq "controls:$key" })
    if (!$buttons.Count) { throw "Shortcut missing in search ($key)" }
}
$ui.Search.Text = ''
foreach ($key in 'exp_menu_pointer','exp_native_settings') {
    Set-Value "launcher:$key" on $true
    Save-All
    if ((Read-Launcher)[$key] -ne 'on') { throw "Could not save $key" }
}
($ui.Nav.Children | Where-Object Tag -eq 'Play').IsChecked = $true
Verify-Links @(1189,1189,1174)
($ui.Nav.Children | Where-Object Tag -eq 'Experimental').IsChecked = $true
$reset = Find-Widgets $ui.Content | Where-Object Content -eq 'Turn all off'
if (!$reset.IsEnabled) { throw 'Experimental reset not enabled' }
$reset.RaiseEvent([System.Windows.RoutedEventArgs]::new([System.Windows.Controls.Button]::ClickEvent))
Save-All
foreach ($key in 'exp_menu_pointer','exp_native_settings','exp_ds_speaker','exp_ds_police_radio') {
    if ((Read-Launcher)[$key] -ne 'off') { throw "$key survived Turn all off" }
}
if ((Read-Launcher).exp_ds_speaker_db -ne '12') { throw 'Reset lost speaker volume' }
($ui.Nav.Children | Where-Object Tag -eq 'Controls').IsChecked = $true
$camera = 'controls:vehicle_auto_center'
if ($values[$camera] -ne '1') { throw 'Expected game camera default' }
$ui.Search.Text = 'recenter'
$modes = @(Find-Widgets $ui.Content | Where-Object { $_.Tag.id -eq $camera })
if ($modes.Count -ne 3) { throw 'Expected three driving camera modes in search' }
foreach ($mode in '0','1','auto') {
    ($modes | Where-Object { $_.Tag.v -eq $mode }).IsChecked = $true
    Save-All
    $current = Read-ControlKeys ([IO.File]::ReadAllLines($controlsFile))
    if ($current.vehicle_auto_center -ne $mode -or $current.Count -ne 1) { throw "Camera setting affected profile ($mode)" }
}
$ui.Search.Text = ''
foreach ($preset in $gtaKeys,$classicKeys) {
    Select-KeyPreset $preset
    if ($values[$camera] -ne 'auto') { throw 'Preset changed driving camera mode' }
    if ($values['controls:menu_back'] -ne 'ESC' -or $values['controls:menu_prev_tab'] -ne 'Q' -or $values['controls:menu_next_tab'] -ne 'E') {
        throw 'Missing menu shortcut in preset'
    }
}
foreach ($entry in $letterPositions.GetEnumerator()) {
    $vk = [LarpLauncher3.Native]::MapVirtualKeyW($entry.Key, 3)
    if ($vk -ge 65 -and $vk -le 90) {
        $key = [Windows.Input.KeyInterop]::KeyFromVirtualKey($vk)
        $file = Key-Name @{Key=$key}
        if ($file -ne $entry.Value -or (Get-KeyLabel $file) -ne [string][char]$vk) { throw "Key mismatch at $($entry.Key)" }
    }
}
Set-Value 'controls:menu_back' BACKSPACE $true
Set-Value 'controls:menu_prev_tab' F3 $true
Set-Value 'controls:menu_next_tab' F4 $true
Save-All
$saved = Read-ControlKeys ([IO.File]::ReadAllLines($controlsFile))
if ($saved.vehicle_auto_center -ne 'auto') { throw 'Lost driving camera mode when saving controls' }
if ($saved.menu_back -ne 'BACKSPACE' -or $saved.menu_prev_tab -ne 'F3' -or $saved.menu_next_tab -ne 'F4') { throw 'Missing menu binding' }
'PASS 1.5.6 WPF topic links, DualSense speaker, experiments, driving camera, shortcuts and key capture'
"""


def run(stock):
    with TemporaryDirectory(prefix="Vice City WPF 154 ") as tmp:
        root = Path(tmp)
        binary = root / "bin"
        binary.mkdir()
        shutil.copyfile(stock / "options.ini", root / "options.ini")
        shutil.copyfile(stock / "bin/launcher-options.json", binary / "launcher-options.json")
        for glob in ("*.ps1", "*.png", "*.ico"):
            for file in SOURCE.glob(glob):
                shutil.copyfile(file, binary / file.name)
        probe = binary / "check154.ps1"
        probe.write_text(PROBE, encoding="utf-8-sig")
        report = powershell(root, probe)
        check("PASS 1.5.6" in report, report)
        print(report.splitlines()[-1])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stock", type=Path)
    run(parser.parse_args().stock)
