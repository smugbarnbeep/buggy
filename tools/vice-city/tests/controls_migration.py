"""Offline Windows regression tests for launcher control profiles (issue #1143).

Run from the checkout with Python 3 and Windows PowerShell 5.1:
    python tools/vice-city/tests/controls_migration.py <stock-folder> <compiled-larp.exe>

The launcher is installed and exercised in temporary folders. No game is run.
"""

import argparse
import os
from pathlib import Path
import re
import shutil
from tempfile import TemporaryDirectory

from standard import SOURCE, check, powershell


def install(stock, companion, root):
    binary = root / "bin"
    binary.mkdir()
    for name in ("launcher2.ps1", "launcher-options.json", "logo.png"):
        shutil.copyfile(stock / "bin" / name, binary / name)
    (binary / "larp.exe").touch()
    (root / "game_scarlett_master.exe").touch()
    (root / "game-dir.txt").write_text(str(root), encoding="utf-8-sig")
    (root / "options.ini").write_text("xess_fg = off\n", encoding="ascii")
    data = root / "data/7952987A"
    data.mkdir(parents=True)
    (data / "settings.ini").write_text("[picture]\nframe_generation = off\n", encoding="ascii")

    package = root / "vice-city"
    package.mkdir()
    for name in ("theme.ps1", "launcher2.ps1", "vice-launch.ps1", "save-manager.ps1",
                 "save-manager-ui.ps1", "vice-logo.png", "vice-sunset.png", "vice-city.ico"):
        shutil.copyfile(SOURCE / name, package / name)
    shutil.copyfile(companion, package / "larp-vice.exe")
    powershell(root, package / "theme.ps1", "-NoShortcut")
    return binary / "launcher2.ps1"


def save(ui, settings):
    report = powershell(ui.parent.parent, ui, "-NoStart", "-Shot", "unused.png", "-TestSet", settings)
    check("saved; changed now: 0" in report, f"Could not save {settings!r}")


def bindings(path):
    result = {}
    for line in path.read_text("utf-8-sig").splitlines():
        key, sep, value = re.split(r"[;#]", line, maxsplit=1)[0].partition("=")
        if sep:
            name = key.strip().lower()
            check(name not in result, f"Duplicate binding {name} in {path}")
            result[name] = value.strip().lower()
    return result


def check_profile(root, ui, source):
    # Distinct key values make using the wrong file detectable, even after a save.
    # Keep the original reporter's secondary bindings and custom flight controls.
    active = root / "controls.ini"
    profiles = {"bin": root / "bin/controls.ini", "data": root / "data/7952987A/controls.ini", "root": active}
    headlights = {"bin": "M", "data": "K", "root": "L"}
    original = {}
    for location, path in profiles.items():
        contents = (
            "; Personal controls – keep this note\n"
            "profile = custom\nkeyboard_driving = 1\njump = Shift\n"
            "sprint = SPACE, MOUSE4\nhorn = Mouse3\nflight_pitch_up = S, NUM5\n"
            f"headlights = {headlights[location]}\n"
            f"extra_option_{location} = preserve-{location}\n"
        )
        path.write_text(contents, encoding="utf-16" if location == "data" else "utf-8-sig")
        original[path] = path.read_bytes()
        if location == source:
            break

    # Opening Controls and switching the vehicle layout alone must be read-only
    # for controls.ini. Reapplying the selected key also tests the UI's read path.
    if source == "bin":
        powershell(root, ui, "-NoStart", "-Shot", str(root / "controls.png"), "-ShotTab", "Controls")
        check(not active.exists(), "Opening the Controls page created a root profile")
    save(ui, "launcher:vehicle_layout=pattern2")
    check(active.exists() == (source == "root"), "Switching layouts changed profile precedence")
    check(not list(root.glob("controls.ini.*.bak")), "Unrelated change created a migration backup")
    if source != "root":
        save(ui, "controls:jump=Shift")
        check(not active.exists(), "Re-selecting the current key created a root profile")
    for path, content in original.items():
        check(path.read_bytes() == content, f"An unrelated setting rewrote {path}")

    save(ui, "controls:vehicle_action=Shift")
    check(active.is_file(), "Saving the vehicle binding did not create the root profile")
    expected = dict(jump="shift", sprint="space, mouse4", horn="mouse3",
                    flight_pitch_up="s, num5", keyboard_driving="1", vehicle_action="shift",
                    headlights=headlights[source].lower())
    expected[f"extra_option_{source}"] = f"preserve-{source}"
    for change in (None, "controls:horn=Mouse5"):
        if change:
            save(ui, change)
            expected["horn"] = "mouse5"
        saved = bindings(active)
        for key, value in expected.items():
            check(saved.get(key) == value, f"Expected {key} = {value}, got {saved.get(key)}")
        check(sum(k.startswith("extra_option_") for k in saved) == 1, "Merged multiple profiles")
        check("Personal controls – keep this note" in active.read_text("utf-8-sig"),
              "Lost a comment from the active profile")
        for path, content in original.items():
            if path != active:
                check(path.read_bytes() == content, f"Saved over the original {path}")
        if source != "root":
            backups = list(root.glob("controls.ini.*.bak"))
            check(len(backups) == 1, f"Expected one migration backup, found {len(backups)}")
            check(backups[0].read_bytes() == original[profiles[source]], "Backup differs from source")


def check_empty_root(root, ui):
    # The runtime treats a readable, empty file as an explicit choice of defaults.
    (root / "bin/controls.ini").write_text("jump = J\nlegacy_only = 1\n", encoding="ascii")
    active = root / "controls.ini"
    active.touch()
    save(ui, "controls:vehicle_action=Shift")
    saved = bindings(active)
    check("legacy_only" not in saved and saved.get("jump") != "j", "Empty root lost precedence")


def check_import(root, ui):
    # Older launchers could create a root file over an existing bin profile.
    # Review and cancel an import first, then repeat and save through WPF.
    active = root / "controls.ini"
    old = root / "bin/controls.ini"
    before = b"profile = custom\njump = B\nhorn = G\nvehicle_action = Shift\nroot_only = keep\n"
    source = b"profile = custom\njump = Shift\nhorn = Mouse3\nheadlights = M\n"
    active.write_bytes(before)
    old.write_bytes(source)
    probe = ui.with_name("review.ps1")
    probe.write_text(r"""
. (Join-Path $PSScriptRoot 'launcher2.ps1') -NoStart -Shot unused.png -TestSet 'state:console=x'
function Say([string]$text) { throw $text }
function Invoke-TestButton($button) {
    if (!$button.IsEnabled) { throw "Expected an enabled button" }
    $button.RaiseEvent([System.Windows.RoutedEventArgs]::new([System.Windows.Controls.Button]::ClickEvent))
}
$script:tab = 'Controls'
Render
$initial = (Get-FileHash -LiteralPath $controlsFile).Hash
foreach ($attempt in 'cancel','save') {
    $buttons = $ui.Content.Children[0].Child.Children[1].Children
    $importButton = $buttons | Where-Object Content -eq 'Import from bin'
    Invoke-TestButton $importButton
    if (!$script:showChanges -or $values['controls:jump'] -ne 'Shift') { throw 'No review of imported keys' }
    if ((Get-FileHash -LiteralPath $controlsFile).Hash -ne $initial) { throw 'Import wrote before Save' }
    if ($attempt -eq 'cancel') {
        Invoke-TestButton $ui.Discard
        if ($values['controls:jump'] -ne 'B' -or $ui.Save.IsEnabled) { throw 'Discard left changes' }
    } else {
        Invoke-TestButton $ui.Save
    }
}
""", encoding="utf-8-sig")
    powershell(root, probe)
    saved = bindings(active)
    for key, value in dict(jump="shift", horn="mouse3", headlights="m",
                           vehicle_action="shift", root_only="keep").items():
        check(saved.get(key) == value, f"Manual import lost {key}")
    check(old.read_bytes() == source, "Manual import modified the source profile")
    backups = list(root.glob("controls.ini.*.bak"))
    check(len(backups) == 1 and backups[0].read_bytes() == before,
          "Manual import must preserve the previous root controls in one backup")


def check_fresh(root, ui):
    active = root / "controls.ini"
    save(ui, "launcher:vehicle_layout=pattern2;controls:headlights=M;controls:vehicle_action=Shift")
    text = active.read_text("utf-8-sig")
    headings = re.findall(r"^[ \t]*[;#][^\r\n]*\w[^\r\n]*", text, re.MULTILINE)
    check(len(headings) >= 2, "Fresh controls.ini is missing comment headings")
    expected = bindings(active)
    check(expected.get("headlights") == "m" and expected.get("vehicle_action") == "shift",
          "Fresh controls.ini lost Pattern 2 settings")
    save(ui, "controls:horn=Mouse3")
    expected["horn"] = "mouse3"
    check(bindings(active) == expected, "Reopening and editing one binding changed other controls")
    lines = active.read_text("utf-8-sig").splitlines()
    for heading in headings:
        check(lines.count(heading) == 1, f"Lost or duplicated {heading!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stock", type=Path)
    parser.add_argument("companion", type=Path)
    args = parser.parse_args()
    # Keep the caller's custom profile completely outside the test.
    os.environ.pop("LARP_CONTROLS_INI", None)
    for case in ("bin", "data", "root", "empty root", "fresh", "manual import"):
        with TemporaryDirectory(prefix="Vice City controls ") as temp:
            root = Path(temp)
            ui = install(args.stock, args.companion, root)
            if case == "fresh":
                check_fresh(root, ui)
            elif case == "empty root":
                check_empty_root(root, ui)
            elif case == "manual import":
                check_import(root, ui)
            else:
                check_profile(root, ui, case)
        print(f"PASS {case} controls", flush=True)
