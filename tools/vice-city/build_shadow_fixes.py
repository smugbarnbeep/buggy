"""Package #1266's seven compiled shadow shaders for AMD 4.7.3.

Run after cargo build -p larp. The program's build script always writes
target/shader-replace under the checkout, even with CARGO_TARGET_DIR set.
    python -B build_shadow_fixes.py <stock-install> <package>/vice-city/shadow-fixes
"""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import struct


ROOT = Path(__file__).resolve().parents[2]
COMPILED = ROOT / "target/shader-replace"
COUNT = "eae3498e6553afa8.compute.dxil"
PROGRAMS = (
    "002e93a6cc2aa355.compute.dxil", "0e64f14fae060d04.compute.dxil",
    "191ecaed66eea3b1.compute.dxil", "96ccb14ef981fd85.compute.dxil",
    "b8f3f7979d6bbc50.compute.dxil", "dbdbf36298727135.compute.dxil", COUNT,
)
# SHA-256 of the sorted compact JSON map of the 156 stock filenames and
# digests. Matches the AMD 4.7.3 stock set also used for the ray guard.
STOCK_HASH = "0eae4644b4ec09844d6e791ceea72b3ef05f7585de02b86737792fe4fadcff34"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def pipeline_state(data, name):
    """Reject malformed/unvalidated DXIL and compare the bound resources."""
    error = f"{name}: expected a validated cs_6_6 DXIL container"
    require(len(data) >= 32 and data[:4] == b"DXBC" and any(data[4:20]), error)
    size, count = struct.unpack_from("<II", data, 24)
    require(size == len(data) and 0 < count <= (size - 32) // 4, error)
    parts = {}
    for offset in struct.unpack_from(f"<{count}I", data, 32):
        require(32 + count * 4 <= offset <= size - 8, error)
        tag, length = struct.unpack_from("<4sI", data, offset)
        require(tag not in parts and 0 < length <= size - offset - 8, error)
        parts[tag] = data[offset + 8:offset + 8 + length]
    require(parts.get(b"DXIL", b"").startswith(b"\x66\x00\x05\x00")
            and b"PSV0" in parts and b"RTS0" not in parts, error)
    return parts[b"PSV0"]


def build(stock, destination, compiled=COMPILED):
    stock = (stock / "bin/shader-replace").resolve(strict=True)
    compiled = compiled.resolve(strict=True)
    destination = destination.resolve()
    for source in (stock, compiled):
        require(destination != source and source not in destination.parents,
                "Package the fixes outside both input sets")
    if destination.exists():
        require(all(p.name in (*PROGRAMS, "manifest.json") and p.is_file()
                    and not p.is_symlink() and p.stat().st_nlink == 1 for p in destination.iterdir()),
                "Use a separate shadow-fixes output directory")
    files = list(stock.iterdir())
    require(len(files) == 156 and all(f.is_file() and not f.is_symlink() for f in files),
            "Expected the original AMD 4.7.3 shader set")
    original = {f.name: sha256(f.read_bytes()).hexdigest() for f in files}
    encoded = json.dumps(original, sort_keys=True, separators=(",", ":")).encode()
    require(sha256(encoded).hexdigest() == STOCK_HASH, "AMD 4.7.3 stock shader set differs")

    blobs = {}
    changes = {}
    for name in PROGRAMS:
        path = compiled / name
        hlsl = ROOT / "shaders/replace" / path.with_suffix(".hlsl").name
        require(path.is_file() and path.stat().st_mtime_ns >= hlsl.stat().st_mtime_ns,
                f"{name}: missing or stale, rebuild larp first")
        data = path.read_bytes()
        state = pipeline_state(data, name)
        digest = sha256(data).hexdigest()
        if name != COUNT:
            require(digest != original[name], f"{name}: unchanged stock shader")
            require(state == pipeline_state((stock / name).read_bytes(), name),
                    f"{name}: incompatible pipeline bindings")
        blobs[name] = data
        changes[name] = digest
    require(len(set(changes.values())) == len(PROGRAMS), "Duplicate shadow shader")
    manifest = dict(stock=original, shadows=changes)
    destination.mkdir(parents=True, exist_ok=True)
    for name, data in blobs.items():
        (destination / name).write_bytes(data)
    (destination / "manifest.json").write_bytes((json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode())
    print(f"Packaged six updated shadow shaders and the new tile counter in {destination}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stock", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    build(args.stock, args.destination)
