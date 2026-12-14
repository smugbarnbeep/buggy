"""Exercise Save Manager buttons on temporary paired saves. No game is launched."""
import argparse
from pathlib import Path
import shutil
import tempfile
import zipfile

from standard import powershell, snapshot, check


def exercise(stock, package, example=None):
    original = {p: snapshot(example/p) for p in ('saves', 'storage')} if example else None
    with tempfile.TemporaryDirectory(prefix='Vice-SaveManager-') as name, zipfile.ZipFile(package) as archive:
        root = Path(name)
        binary = root/'bin'
        binary.mkdir()
        (binary/'.test-install').touch()
        for file in ('launcher2.ps1', 'launcher-options.json', 'logo.png'):
            shutil.copyfile(stock/'bin'/file, binary/file)
        (binary/'larp.exe').touch()
        (root/'options.ini').write_text('xess_fg = off\n')
        (root/'launcher.ini').write_text('x\n')
        shutil.copyfile(Path(__file__).with_name('save_ui.ps1'), binary/'probe.ps1')
        initial = snapshot(binary)
        check(all(p.startswith('vice-city/') and '..' not in p and ':' not in p and '\\' not in p
                  for p in archive.namelist()), 'Unexpected archive contents')
        archive.extractall(root)
        theme = root/'vice-city/theme.ps1'
        powershell(root, theme, "-NoShortcut")
        profile = root/'data/7952987A'
        for part in ('saves', 'storage'):
            if example:
                shutil.copytree(example/part, profile/part)
            else:
                folder = profile/part
                folder.mkdir(parents=True, exist_ok=True)
                (folder/'fixture').write_bytes(b'original')
        result = powershell(root, binary/'probe.ps1')
        check('PASS' in result, result)
        print(package.name, result.splitlines()[-1], flush=True)
        if original:
            for part in original:
                check(snapshot(example/part) == original[part], 'Source changed during test')
                staged = snapshot(profile/part)
                check(all(staged[k] == v for k, v in original[part].items()), 'Lost original data')
        archives = snapshot(root/'save-archives')
        powershell(root, theme, '-Restore', '-NoShortcut')
        check(archives == snapshot(root/'save-archives'), 'Restore changed archives')
        check(initial == snapshot(binary), 'Restore changed stock installation')
        print('PASS stock launcher restored and saves retained',flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('stock',type=Path)
    parser.add_argument('zip',type=Path)
    parser.add_argument('--example',type=Path,help='Optional source profile to copy into the disposable test')
    args = parser.parse_args()
    exercise(args.stock, args.zip, args.example)
