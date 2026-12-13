"""Build the three optional ray-guard replacements for stock AMD 4.7.3.

Requires Windows SDK DXC 1.8.2502.11. The stock compile must match every
input binary before publishing. See larpcity/larp#5420 (amarovndres,
comment 7657979145) for the finite/nonzero hypothesis and larp-amd#1150
for the choice of programs. No original source or stock assets are edited.
"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import struct
import subprocess
from tempfile import TemporaryDirectory

PROGRAMS = {'b58eb3ca6ee46427': 8, '3592426e3e9142d8': 8, '6d7fe7745ab9c6d8': 7}
ROOT = Path(__file__).resolve().parents[2]
SHADERS = ROOT / 'shaders/replace'
VALID = """// Vice City UI experimental validation, before any use of this query.
bool viceValidRay(float3 o, float3 d)
{
    return all(isfinite(o)) && all(isfinite(d)) && any(d != 0.0f);
}
"""
VECTOR = 'if ((0.0f < rq_tmax) && !any(isnan(rq_o)) && !any(isnan(rq_d)))'
RAY = re.compile(r'RayDesc (_\d+ident) = \{(float3\([^)]+\)), 0\.0f, (float3\([^)]+\)), [^}]+\};')


def check(ok, error):
    if not ok:
        raise ValueError(error)


def guarded(shader, source):
    lines = source.splitlines()
    sites = [i for i, line in enumerate(lines) if '.TraceRayInline(' in line]
    check(len(sites) == PROGRAMS[shader], f'{shader}: unexpected trace count')
    for i in sites:
        location = f'{shader}:{i+1}'
        if shader == '6d7fe7745ab9c6d8':
            check(lines[i-4].strip() == VECTOR and
                  'RayDesc rq_ray = { rq_o, 0.0f, rq_d, rq_tmax };' in lines[i-2],
                  f'{location}: unexpected vector guard')
            lines[i-4] = lines[i-4].rstrip()[:-1] + ' && viceValidRay(rq_o, rq_d))'
        else:
            # The same boolean gates traversal and result reads. Changing just
            # the first branch could leave later reads using an unstarted query.
            ray = RAY.fullmatch(lines[i-2].strip())
            cond = re.fullmatch(r'bool (_\d+) = (.+);', lines[i-5].strip())
            check(ray and cond and 'isnan(' in cond[2]
                  and lines[i-4].strip() == f'if ({cond[1]})'
                  and lines[i].strip().endswith(f', {ray[1]});'),
                  f'{location}: unexpected scalar guard')
            lines[i-5] = lines[i-5].rstrip()[:-1] + f' && viceValidRay({ray[2]}, {ray[3]});'
    return VALID + '\n'.join(lines) + '\n'


def interface(data):
    check(data[:4] == b'DXBC', 'Invalid DXIL container')
    count, = struct.unpack_from('<I', data, 28)
    parts = {}
    for offset in struct.unpack_from(f'<{count}I', data, 32):
        tag, size = struct.unpack_from('<4sI', data, offset)
        if tag not in (b'DXIL', b'HASH'):
            parts[tag] = data[offset+8:offset+8+size]
    check(b'PSV0' in parts, 'Missing pipeline state validation data')
    return parts


def compile_shader(dxc, source, out):
    subprocess.run([dxc, '-nologo', '-T', 'cs_6_6', '-E', 'main', '-HV', '2021',
                    '-O3', '-Qstrip_reflect', '-I', str(SHADERS), str(source),
                    '-Fo', str(out)], check=True)
    asm = subprocess.check_output([dxc, '-dumpbin', str(out)]).decode('utf-8')
    return out.read_bytes(), asm


def build(stock, destination, dxc):
    stock = stock.resolve() / 'bin/shader-replace'
    destination = destination.resolve()
    check(stock.is_dir() and stock != destination and stock not in destination.parents,
          'Supply a stock 4.7.3 installation and a separate output directory')
    files = sorted(stock.iterdir())
    check(len(files) == 156 and all(f.is_file() and f.suffix in ('.dxil', '.interface', '.views')
                                    for f in files), 'Expected stock AMD 4.7.3 replacement set')
    manifest = {f.name: sha256(f.read_bytes()).hexdigest() for f in files}
    patches = {}
    with TemporaryDirectory(prefix='vice-rt-') as tmp:
        base = Path(tmp)
        for shader, n in PROGRAMS.items():
            name = shader + '.compute.dxil'
            src = SHADERS / (shader + '.compute.hlsl')
            original, before = compile_shader(dxc, src, base/'original.dxil')
            check(original == (stock/name).read_bytes(), f'{name}: baseline differs from stock')
            edit = base / src.name
            edit.write_text(guarded(shader, src.read_text('utf-8-sig')), encoding='utf-8')
            variant, after = compile_shader(dxc, edit, base/name)
            check(interface(original) == interface(variant), f'{name}: changed shader interface')
            trace = 'call void @dx.op.rayQuery_TraceRayInline('
            check(before.count(trace) == after.count(trace) == n, f'{name}: changed ray count')
            finite = after.count('IsFinite(value)') - before.count('IsFinite(value)')
            zeros = r'fcmp (?:fast )?(?:une|one) float [^,]+, 0\.000000e\+00'
            nonzero = len(re.findall(zeros, after)) - len(re.findall(zeros, before))
            check(finite == 6*n and nonzero == 3*n, f'{name}: check emitted guards {finite}, {nonzero}')
            patches[name] = variant
            print(f'{name}: baseline matched, {n} inline rays, {finite} finite checks, {nonzero} nonzero checks')
    destination.mkdir(parents=True, exist_ok=True)
    for name, patch in patches.items():
        (destination/name).write_bytes(patch)
    index = dict(stock=manifest, guarded={name: sha256(data).hexdigest() for name,data in patches.items()})
    (destination/'manifest.json').write_bytes((json.dumps(index, indent=2, sort_keys=True)+'\n').encode())


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('stock', type=Path)
    parser.add_argument('destination', type=Path)
    parser.add_argument('--dxc', default='dxc.exe')
    args = parser.parse_args()
    build(args.stock, args.destination, args.dxc)
