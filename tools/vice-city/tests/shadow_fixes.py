"""Check #1266 on disposable copies with Windows PowerShell 5.1. No game runs.

python -B tools/vice-city/tests/shadow_fixes.py <stock-install> [--ray-guard <directory>]
Pass --dxc <path-to-dxc.exe> to compile isolated test blobs instead of using cargo's.
"""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

from standard import SOURCE, check, powershell, snapshot

sys.path.insert(0, str(SOURCE))
from build_shadow_fixes import COMPILED, COUNT, PROGRAMS, ROOT, build


def exercise(stock, ray_guard, root, dxc):
    binary = root / "bin"
    package = root / "vice-city"
    original = binary / "shader-replace"
    assets = package / "shadow-fixes"
    shutil.copytree(stock / "bin/shader-replace", original)
    shutil.copytree(ray_guard, package / "ray-guard")
    for name in ("ray-guard.ps1", "shadow-fixes.ps1"):
        shutil.copyfile(SOURCE / name, package / name)
    baseline = snapshot(original)
    changes = {Path(p) for p in PROGRAMS}
    guards = {p for p in snapshot(package / "ray-guard") if p.suffix == ".dxil"}
    check(len(guards) == 3 and not (changes & guards), "Expected three independent ray guards")

    compiled = root / "compiled"
    compiled.mkdir()
    for name in PROGRAMS:
        if dxc:
            src = ROOT / "shaders/replace" / Path(name).with_suffix(".hlsl")
            subprocess.run([dxc, "-nologo", "-T", "cs_6_6", "-E", "main", "-HV", "2021",
                            "-O3", "-Qstrip_reflect", src, "-Fo", compiled / name], check=True)
        else:
            shutil.copy2(COMPILED / name, compiled / name)
    build(root, assets, compiled)
    payload = snapshot(assets)
    check(set(payload) == changes | {Path("manifest.json")}, "Unexpected shadow package layout")
    check(snapshot(original) == baseline, "Packaging touched stock shaders")
    stale = compiled / PROGRAMS[0]
    stale.write_bytes((original / stale.name).read_bytes())
    try:
        build(root, assets, compiled)
    except ValueError as exc:
        check("unchanged stock" in str(exc), f"Wrong error: {exc}")
    else:
        raise AssertionError("Builder accepted a stale stock shader")
    check(snapshot(assets) == payload, "Failed package changed the existing files")

    script = package / "shadow-fixes.ps1"
    base_args = ("-InstallRoot", str(root))
    stock_dir = Path(powershell(root, script, *base_args))
    guard_dir = Path(powershell(root, package / "ray-guard.ps1", *base_args))
    guarded = snapshot(guard_dir)
    guard_args = (*base_args, "-RayGuardDirectory", str(guard_dir))
    combined_dir = Path(powershell(root, script, *guard_args))
    check(len({stock_dir, guard_dir, combined_dir}) == 3, "Cache selections collided")
    for folder, source in ((stock_dir, baseline), (combined_dir, guarded)):
        check(folder.parent == root / "cache", f"Unexpected cache location: {folder}")
        expected = dict(source)
        expected.update({p: payload[p] for p in changes})
        check(len(expected) == 157 and snapshot(folder) == expected, "Wrong shaders or sidecars")
    check({p for p in guarded if guarded[p] != baseline[p]} == guards, "Wrong ray guards")
    check(Path(powershell(root, script, *base_args)) == stock_dir, "Cache was not reused")
    powershell(root, script, *base_args, "-RayGuardDirectory", str(stock_dir), reject=True)

    # Cached selections must not bypass validation of inputs or of the overlay.
    for file, args in ((original / PROGRAMS[0], base_args), (assets / COUNT, base_args),
                       (stock_dir / COUNT, base_args), (next(stock_dir.glob("*.views")), base_args),
                       (guard_dir / next(iter(guards)), guard_args),
                       (combined_dir / next(iter(guards)), guard_args)):
        saved = file.read_bytes()
        try:
            file.write_bytes(saved + b"bad")
            powershell(root, script, *args, reject=True)
        finally:
            file.write_bytes(saved)
    check(snapshot(original) == baseline and snapshot(guard_dir) == guarded, "Changed input files")
    check(snapshot(assets) == payload, "Changed package contents")
    check(not list((root / "cache").glob("vice-shadows-build-*")), "Temporary directory left over")
    print("PASS stock, ray guard, 157-file overlays, sidecars, reuse and corruption checks")

    # Stop before the launcher can start a process. Only dummy exes are present.
    prefix, boundary, _ = (SOURCE / "vice-launch.ps1").read_text("utf-8-sig").partition(
        "$logs = Join-Path $here 'logs'")
    check(boundary and "start-process" not in prefix.lower(), "Review launch boundary")
    probe = binary / "probe.ps1"
    probe.write_text(prefix + "\n@{ path = $env:LARP_SHADER_REPLACE } | ConvertTo-Json -Compress\n",
                     encoding="utf-8-sig")
    (binary / "larp-vice.exe").touch()
    (root / "game_scarlett_master.exe").touch()
    (root / "game-dir.txt").write_text(str(root), encoding="utf-8-sig")

    def route(*args, state="", opt="on"):
        (root / "options.ini").write_text(f"xess_fg = off\nshader_replace = {opt}\n", encoding="ascii")
        (root / "launcher.ini").write_text(f"x\n{state}\n", encoding="ascii")
        return json.loads(powershell(root, probe, *args).splitlines()[-1])["path"]

    check(route() == str(stock_dir), "Default route skipped shadow fixes")
    check(route("-PrepareShaders") == str(stock_dir), "Precompilation used a different set")
    check(route(state="exp_ray_guard=on") == str(combined_dir), "Ray guard lost shadow fixes")
    check(route("-BenchRuns", "1", state="exp_ray_guard=on") == str(combined_dir),
          "Benchmark lost shadow or ray guard changes")
    for folder in (stock_dir, combined_dir):
        selected = snapshot(folder)
        check(all(selected[name] == payload[name] for name in changes), "Missing shadow fixes after launch")
        if folder == combined_dir:
            check(all(selected[name] == guarded[name] for name in guards),
                  "Combined route lost ray guard replacements")
    check(route(opt="off") == str(binary / "shader-replace-none"), "shader_replace=off ignored")
    check(route(state="advanced=SHADER_REPLACE=custom") == "custom", "Custom path ignored")
    assets.rename(package / "without-fixes")
    check(not route(), "Missing optional assets changed legacy launch")
    check(route(state="exp_ray_guard=on") == str(guard_dir), "Legacy ray guard route changed")
    check(snapshot(original) == baseline and snapshot(guard_dir) == guarded, "Launcher edited inputs")
    print("PASS default, precompile, benchmark, disabled, custom and legacy launch routes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stock", type=Path)
    parser.add_argument("--ray-guard", type=Path)
    parser.add_argument("--dxc", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="Vice City shadows ") as temp:
        exercise(args.stock, args.ray_guard or args.stock / "vice-city/ray-guard", Path(temp), args.dxc)
