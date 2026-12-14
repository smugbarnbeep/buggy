from pathlib import Path
import tempfile,zipfile,sys
from standard import powershell,check

def exercise(archive):
    with tempfile.TemporaryDirectory(prefix='vice-bench-') as tmp:
        root=Path(tmp)
        with zipfile.ZipFile(archive) as z:
            code=z.read('vice-city/vice-launch.ps1').decode('utf-8-sig')
        pos=code.index("$results = Join-Path $env:LARP_DATA_DIR")
        count=code[pos:code.index('$before = & $lines',pos)]
        check('Start-Process' not in count and 'Remove-Item' not in count, 'Review probe')
        script=root/'count.ps1'
        script.write_text("$ErrorActionPreference='Stop'\n$env:LARP_DATA_DIR=$PSScriptRoot\n"+count+r"""
function Expect([int]$n) { if ((& $lines) -ne $n) {throw "Drive count expected $n but saw $(& $lines)"} }
New-Item -ItemType Directory -Path (Split-Path $results) | Out-Null
Expect 0
$head='time_utc,seconds,frames,average_fps,low_1_fps,low_01_fps,least_fps,most_fps,median_ms,p99_ms,route'
$row='2026-12-14 19:03:13,59.6,3050,51.20,21.52,13.81,7.69,164.94,17.042,38.013'
Set-Content -LiteralPath $results -Value $head
Expect 0
Add-Content -LiteralPath $results -Value "$row,1"
Expect 1
Add-Content -LiteralPath $results -Value "$row,all"
Expect 2
Add-Content -LiteralPath $results -Value @('', $head, '2026-12-14 19:03:13,59.6,30')
Expect 2
Set-Content -LiteralPath $results -Value @($head,$row)
Expect 1
Add-Content -LiteralPath $results -Value "$row,2"
Expect 2
Write-Output 'PASS missing CSV, heading, single, paired, partial and legacy results'
""",encoding="utf-8-sig")
        print(powershell(root,script))
if __name__=="__main__":
    exercise(sys.argv[1])
