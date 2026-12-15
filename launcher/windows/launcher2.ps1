# The new launcher window (WPF, Windows PowerShell 5.1): the Play page, the benchmark, every option of the
# in-game menu (F10), the keys, the fixes of options.ini and the tools, with a search over all options.
# The options and their values come from launcher-options.json beside this file, made from the game's
# settings table (optionen-bauen.py), so the launcher offers what F10 offers. The files written are
# data\7952987A\settings.ini, options.ini, controls.ini, game-dir.txt and launcher.ini (the console on its
# first line, then the launcher's own `key = value` lines, which launch2.ps1 reads).
#   -NoStart        Play saves and closes without starting the game
#   -OpenOn <page>  opens on that page (after a benchmark the launcher opens itself again, on Benchmark)
#   -Start          no window: runs the start script (its switches in -StartArgs, without their dashes and
#                   separated by commas), what it says goes to logs\launch.log; -BackTo <page> opens the
#                   launcher on that page afterwards. This is how the window starts the game, so that no
#                   console window opens.
#   -Shot <png>     renders the window to a picture and closes (for checking the layout); -ShotTab names the
#                   page, -ShotSearch a search, -ShotDo an action: changes | settings | first | building | changespage (clicks through the list of
#                   changes and writes what came of it to <png>.txt)
#   -AddToSteam     no window: adds the game to the Steam library as the button does (the launcher runs itself
#                   so, as administrator, when the Steam folder is not writable for the user)
#   -TestSet <list> sets `src:key=value;...` as a click would, saves and exits without a window
#   -UpdateFrom <url> asks that address for the newest release in place of GitHub's (for tests); -TestUpdate
#                   prints what "Check for updates" would offer and exits
param([string]$Root = (Split-Path -Parent $PSScriptRoot), [switch]$NoStart, [string]$Shot = '', [string]$ShotTab = 'Play', [string]$ShotSearch = '', [string]$ShotDo = '', [string]$TestSet = '', [string]$UpdateFrom = '', [switch]$TestUpdate, [string]$OpenOn = '', [switch]$Start, [string]$StartArgs = '', [string]$BackTo = '', [switch]$AddToSteam)
$ErrorActionPreference = 'Stop'
# --- the display language: a table of English sentence -> translation, in bin\locales\<tag>.json ---
# Which one: the game's own `language` of data\7952987A\settings.ini (the Language option of the Display
# page), where it names one; else the language of Windows. A file is matched by its "tag" or one of its
# "aliases" (pt-BR, then pt); no file, or English: the launcher stays as written. An entry with {0}, {1} ...
# stands for a sentence with something put in at those places (a number, a name, a path). Saved values,
# options.ini and settings.ini keep their English words; only what is shown is translated.
Add-Type -Namespace LarpLauncher3 -Name Lang -UsingNamespace System.Collections.Generic, System.Text, System.Text.RegularExpressions -MemberDefinition @'
private sealed class Pattern { public Regex Re; public int[] Order; public string To; public int Literal; }
private static readonly Dictionary<string, string> exact = new Dictionary<string, string>(System.StringComparer.Ordinal);
private static readonly List<Pattern> patterns = new List<Pattern>();
private static readonly Dictionary<string, string> memo = new Dictionary<string, string>(System.StringComparer.Ordinal);
public static string Tag = "en";
public static int Count { get { return exact.Count + patterns.Count; } }
public static void Add(string from, string to) {
    if (string.IsNullOrEmpty(from) || string.IsNullOrEmpty(to)) return;
    if (!Regex.IsMatch(from, @"\{\d+\}")) { exact[from] = to; return; }
    var re = new StringBuilder("^"); var order = new List<int>(); int literal = 0;
    foreach (string part in Regex.Split(from, @"(\{\d+\})")) {
        Match m = Regex.Match(part, @"^\{(\d+)\}$");
        if (m.Success) { re.Append("(.+?)"); order.Add(int.Parse(m.Groups[1].Value)); }
        else { re.Append(Regex.Escape(part)); literal += part.Length; }
    }
    re.Append("$");
    patterns.Add(new Pattern { Re = new Regex(re.ToString(), RegexOptions.Singleline), Order = order.ToArray(), To = to, Literal = literal });
    patterns.Sort((a, b) => b.Literal.CompareTo(a.Literal));
    memo.Clear();
}
public static string T(string s) {
    if (string.IsNullOrEmpty(s) || (exact.Count == 0 && patterns.Count == 0)) return s;
    string r;
    if (exact.TryGetValue(s, out r)) return r;
    if (memo.TryGetValue(s, out r)) return r;
    r = s;
    foreach (Pattern p in patterns) {
        Match m = p.Re.Match(s);
        if (!m.Success) continue;
        var got = new Dictionary<int, string>();
        for (int i = 0; i < p.Order.Length; i++) got[p.Order[i]] = m.Groups[i + 1].Value;
        r = Regex.Replace(p.To, @"\{(\d+)\}", x => { string v; return got.TryGetValue(int.Parse(x.Groups[1].Value), out v) ? v : x.Value; });
        break;
    }
    memo[s] = r;
    return r;
}
'@
function Tr([string]$s) { [LarpLauncher3.Lang]::T($s) }
function Load-Language {
    $want = ''
    $set = Join-Path $Root 'data\7952987A\settings.ini'
    if (Test-Path $set) {
        foreach ($line in [IO.File]::ReadAllLines($set)) { if ($line -match '^\s*language\s*=\s*([A-Za-z_-]+)') { $want = $Matches[1] } }
    }
    if (-not $want -or $want -in 'auto', 'system', 'default') { $want = [Globalization.CultureInfo]::CurrentUICulture.Name }
    $dir = Join-Path $PSScriptRoot 'locales'
    if (-not $want -or -not (Test-Path $dir)) { return }
    # read with .NET's own reader: ConvertFrom-Json of Windows PowerShell takes "Start" and "start" for one key
    Add-Type -AssemblyName System.Web.Extensions
    $json = New-Object Web.Script.Serialization.JavaScriptSerializer; $json.MaxJsonLength = 64MB
    $tables = @(Get-ChildItem $dir -Filter '*.json' | ForEach-Object { try { $json.DeserializeObject([IO.File]::ReadAllText($_.FullName, [Text.Encoding]::UTF8)) } catch { } } | Where-Object { $_ -is [Collections.IDictionary] -and $_['tag'] -and $_['messages'] -is [Collections.IDictionary] })
    $tag = $want.Replace('_', '-')
    while ($tag) {
        $hit = @($tables | Where-Object { $_['tag'] -eq $tag -or @($_['aliases']) -contains $tag }) | Select-Object -First 1
        if ($hit) {
            [LarpLauncher3.Lang]::Tag = [string]$hit['tag']
            foreach ($p in $hit['messages'].GetEnumerator()) { [LarpLauncher3.Lang]::Add([string]$p.Key, [string]$p.Value) }
            return
        }
        $tag = if ($tag.Contains('-')) { $tag.Substring(0, $tag.LastIndexOf('-')) } else { '' }
    }
}
try { Load-Language } catch { }
if ($Start) {
    $logDir = Join-Path $Root 'logs'; if (-not (Test-Path $logDir)) { [void](New-Item -ItemType Directory -Path $logDir) }
    $said = Join-Path $logDir 'launch.log'
    $more = @($StartArgs -split ',' | Where-Object { $_ } | ForEach-Object { if ($_ -match '^\d+$') { $_ } else { "-$_" } })
    $ErrorActionPreference = 'Continue'
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'launch2.ps1') @more *>&1 | ForEach-Object { "$_" } | Out-File -FilePath $said -Encoding utf8
    $ErrorActionPreference = 'Stop'
    # the start script ends with an `exit <code>` line once larp ran; without one it stopped before, and why is in its last lines
    $lines = @(Get-Content $said -ErrorAction SilentlyContinue)
    if (-not ($lines -match '^exit -?\d+')) {
        Add-Type -AssemblyName PresentationFramework
        $last = (@($lines | Where-Object { "$_".Trim() } | Select-Object -Last 6) -join "`n")
        [void][Windows.MessageBox]::Show((Tr 'The start did not get as far as the game.') + "`n`n$last`n`n" + (Tr 'All of it: {0}').Replace('{0}', $said), 'larp-amd', 'OK', 'Warning')
    }
    if ($BackTo) { Start-Process powershell -WindowStyle Hidden -ArgumentList "-NoProfile -ExecutionPolicy Bypass -STA -File `"$PSCommandPath`" -Root `"$($Root.TrimEnd('\'))`" -OpenOn $BackTo" }
    return
}
# the launcher speaks English: its numbers and dates are written the same on every PC (30.2, not 30,2)
[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase, System.Windows.Forms, System.IO.Compression, System.IO.Compression.FileSystem
# drawn by the processor, not the card: a window drawn by the card stayed empty on a PC whose card was in a bad way
# (seen once here, with a plain test window too), and this window has nothing a card is needed for
[Windows.Media.RenderOptions]::ProcessRenderMode = 'SoftwareOnly'
Add-Type -Namespace LarpLauncher3 -Name Native -UsingNamespace System.IO, System.Threading.Tasks -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow();
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr window, int show);
// A folder's size in bytes, off the window's thread (a shader cache has many thousand files).
public static long DirSize(string path) {
    long sum = 0;
    try { foreach (string f in Directory.EnumerateFiles(path, "*", SearchOption.AllDirectories)) { try { sum += new FileInfo(f).Length; } catch { } } } catch { }
    return sum;
}
public static Task<long> DirSizeAsync(string path) { return Task.Run(() => DirSize(path)); }
'@
if (-not $Shot) { [void][LarpLauncher3.Native]::ShowWindow([LarpLauncher3.Native]::GetConsoleWindow(), 0) }

$ini = Join-Path $Root 'options.ini'
$state = Join-Path $Root 'launcher.ini'
$settingsFile = Join-Path $Root 'data\7952987A\settings.ini'
$gameDirFile = Join-Path $Root 'game-dir.txt'
# The game plays the first controls.ini it can read: the main folder's, then the one beside larp.exe, then the
# one beside settings.ini (mouse.rs, controls_candidates). The launcher shows and saves that same file, so keys
# kept in bin (where 4.6 had them) stay the layout; saving to the main folder would put a second file before it
# and every key it does not name would fall back. With no file yet, the main folder gets it.
$controlsFile = @((Join-Path $Root 'controls.ini'), (Join-Path $PSScriptRoot 'controls.ini'), (Join-Path $Root 'data\7952987A\controls.ini')) |
    Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $controlsFile) { $controlsFile = Join-Path $Root 'controls.ini' }
$benchDir = Join-Path $Root 'data\benchmark'
# the routes given with the package, beside larp.exe; one of the data folder with the same number is played in its place
$givenDir = Join-Path $PSScriptRoot 'benchmark'
$logsDir = Join-Path $Root 'logs'
$utf8 = New-Object System.Text.UTF8Encoding($false)
# the start script: launch2.ps1 where it is beside this file (it knows the launcher's own options, the
# benchmark's start and the shaders built ahead), else the package's launch.ps1
$launch = Join-Path $PSScriptRoot 'launch2.ps1'
if (-not (Test-Path $launch)) { $launch = Join-Path $PSScriptRoot 'launch.ps1' }
$launchKnows = (Test-Path $launch) -and ((Get-Content $launch -Raw) -match 'BenchRuns')

# --- the files: single `key = value` lines, everything else kept ---
function Read-Ini([string]$path, [string]$comment = '[;#]', [bool]$lower = $false) {
    $o = @{}
    if (Test-Path $path) {
        foreach ($line in [IO.File]::ReadAllLines($path)) {
            $t = ($line -replace "^$([char]0xFEFF)", '' -replace "$comment.*$", '').Trim()
            if (-not $t -or $t.StartsWith('[') -or $t -notmatch '=') { continue }
            $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim() }
            $o[$k.ToLowerInvariant()] = $(if ($lower) { $v.ToLowerInvariant() } else { $v })
        }
    }
    $o
}
function Write-Ini([string]$path, [System.Collections.IDictionary]$values, [string]$section = '') {
    $lines = [System.Collections.Generic.List[string]]::new()
    if (Test-Path $path) { $lines.AddRange([string[]][IO.File]::ReadAllLines($path)) }
    if ($section -and $lines.Count -eq 0) { $lines.Add($section) }
    foreach ($k in $values.Keys) {
        $set = "$k = $($values[$k])"
        $at = -1
        for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i] -match "^\s*$([regex]::Escape($k))\s*=") { $at = $i; break } }
        if ($at -ge 0) { $lines[$at] = $set; continue }
        $under = -1
        if ($section) { for ($i = 0; $i -lt $lines.Count; $i++) { if ($lines[$i].Trim() -eq $section) { $under = $i; break } } }
        if ($under -ge 0) { $lines.Insert($under + 1, $set) } else { $lines.Add($set) }
    }
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    [IO.File]::WriteAllLines($path, [string[]]$lines, $utf8)
}
# launcher.ini: the console (x or s) on its first line, then the launcher's own options
function Read-Launcher {
    $o = @{ console = 'x' }
    if (Test-Path $state) {
        $all = @(Get-Content $state)
        if ($all.Count -and $all[0].Trim() -in 'x', 's') { $o.console = $all[0].Trim() }
        foreach ($line in ($all | Select-Object -Skip 1)) { if ($line -match '^\s*([a-z_]+)\s*=\s*(.*?)\s*$') { $o[$Matches[1]] = $Matches[2] } }
    }
    $o
}
function Write-Launcher([System.Collections.IDictionary]$values) {
    $now = Read-Launcher
    foreach ($k in $values.Keys) { $now[$k] = $values[$k] }
    $lines = @($now.console) + @($now.Keys | Where-Object { $_ -ne 'console' } | Sort-Object | ForEach-Object { "$_ = $($now[$_])" })
    [IO.File]::WriteAllLines($state, [string[]]$lines, $utf8)
}

# --- this PC, for the Play page and the system info ---
$card = try {
    $all = @(Get-CimInstance Win32_VideoController | Where-Object { $_.Name -notmatch 'Basic|Virtual|Remote' })
    $builtIn = '^(AMD )?Radeon\(TM\) Graphics$|^AMD Radeon Graphics$|Vega [0-9]+ Graphics|Intel\(R\) (UHD|HD|Iris)|^Intel\(R\) Graphics'
    $dedicated = @($all | Where-Object { $_.Name -notmatch $builtIn })
    if ($dedicated.Count -gt 0) { $dedicated | Select-Object -First 1 } else { $all | Select-Object -First 1 }
} catch { $null }
$gpu = if ($card) { $card.Name } else { 'unknown' }
$driver = if ($card) { $card.DriverVersion } else { '' }
# the card's memory: the registry's 64-bit figure (Win32_VideoController's stops at 4 GB)
$vram = 0
try {
    foreach ($k in Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction SilentlyContinue) {
        $p = Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue
        if ($p -and $p.DriverDesc -eq $gpu -and $p.'HardwareInformation.qwMemorySize') { $vram = [math]::Round($p.'HardwareInformation.qwMemorySize' / 1GB) }
    }
} catch { }
$cpu = try { Get-CimInstance Win32_Processor | Select-Object -First 1 } catch { $null }
$ram = try { [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB) } catch { 0 }
# What Windows can commit (RAM plus page file), and whether the page file has a fixed size. The game commits
# about 25 GB beside everything else that runs; with a small fixed page file Windows runs out, and the game
# then loses the graphics device after some minutes or loads textures late (issues 1116, 1149, 1151). A page
# file Windows sizes itself grows as needed, so only a fixed one (or none) is warned about.
$commitGb = try { [math]::Round((Get-CimInstance Win32_OperatingSystem).TotalVirtualMemorySize / 1MB) } catch { 0 }
$pageFixed = $false
try {
    if (-not (Get-CimInstance Win32_ComputerSystem).AutomaticManagedPagefile) {
        $pf = @(Get-CimInstance Win32_PageFileSetting)
        $pageFixed = ($pf.Count -eq 0) -or (@($pf | Where-Object { $_.MaximumSize -gt 0 }).Count -eq $pf.Count)
    }
} catch { }
$memoryShort = $pageFixed -and $commitGb -gt 0 -and $commitGb -lt 56
# A page file Windows sizes itself still cannot grow past the free room of its drive: with the system drive
# nearly full the limit stays low too, and the game's allocations fail a few seconds into the world ("the
# paging file is too small", os error 1455; seen at 38 GB on a 32 GB PC whose C: had 7 GB free). The game
# commits about 40 GB with everything else that runs.
$memoryLow = -not $memoryShort -and $commitGb -gt 0 -and $commitGb -lt 48
$vendor = if ($gpu -match 'NVIDIA|GeForce|RTX|GTX') { 'nvidia' } elseif ($gpu -match 'AMD|Radeon') { 'amd' } elseif ($gpu -match 'Intel|Arc') { 'intel' } else { 'other' }
function For-Card($r) { -not $r.soon -and (-not $r.card -or $r.card -eq $vendor) -and ($r.src -ne 'launcher' -or $launchKnows) }

# --- the options and what the files say now ---
$data = Get-Content (Join-Path $PSScriptRoot 'launcher-options.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$opt = Read-Ini $ini '[;#]' $true
$gameSet = Read-Ini $settingsFile ';'
$keySet = Read-Ini $controlsFile '[;#]'
# Whether controls.ini names any key (or a profile other than Classic PC). With none the game plays its
# Classic PC layout, keyboard driving on. A file that names some plays the others at the input layer's own
# defaults (the Modern PC layout) and, unless it says otherwise, with keyboard driving off: so the keys shown
# for what the file does not name follow that (Default-Of), and the first key changed is saved with the whole
# layout as shown (Save-All), or the game would change every other key with it.
$keyNames = @($data.tabs | ForEach-Object { $_.sections } | ForEach-Object { $_.rows } | Where-Object { $_.src -eq 'controls' } | ForEach-Object { [string]$_.k })
if ($data.controlsClassic) { $keyNames += @($data.controlsClassic.PSObject.Properties | ForEach-Object { $_.Name }) }
$script:keysBound = [bool]@($keyNames | Where-Object { $keySet.ContainsKey($_) }).Count -or ($keySet.ContainsKey('profile') -and [string]$keySet['profile'] -in 'modern', 'default', 'custom')
$mineSet = Read-Launcher
# the game's own values of its settings (title-values.ini, which the game writes at every start): what
# "game default" stands for; empty until the game has run once with a build that writes it
$own = Read-Ini (Join-Path $Root 'data\7952987A\title-values.ini') ';'
$values = @{}; $orig = @{}; $rowsById = @{}
function Row-Id($r) { "$($r.src):$($r.k)" }
function Default-Of($r) {
    if ($r.src -eq 'settings') { if ($r.dflt) { [string]$r.dflt } else { 'default' } }
    elseif ($r.src -eq 'controls') { if ($script:keysBound -and $null -ne $r.phModern) { [string]$r.phModern } else { [string]$r.ph } }
    elseif ($r.dflt) { [string]$r.dflt } elseif (@($r.c).Count) { [string]$r.c[0] } elseif ($r.ph) { [string]$r.ph } else { 'default' }
}
foreach ($t in $data.tabs) { foreach ($s in $t.sections) { foreach ($r in $s.rows) {
    $from = switch ($r.src) { 'settings' { $gameSet } 'controls' { $keySet } 'launcher' { $mineSet } default { $opt } }
    $now = if ($from.ContainsKey($r.k)) { [string]$from[$r.k] } else { Default-Of $r }
    # an option whose untouched value is one of its choices shows that choice (no "game default" beside it)
    if ($now -eq 'default' -and $r.dflt) { $now = [string]$r.dflt }
    $values[(Row-Id $r)] = $now; $orig[(Row-Id $r)] = $now; $rowsById[(Row-Id $r)] = $r
} } }
$values['state:console'] = $mineSet.console; $orig['state:console'] = $mineSet.console
function Show-Name($r, [string]$v) {
    if ($r.names -and $r.names.PSObject.Properties[$v]) { return (Tr ([string]$r.names.$v)) }
    if ($v -eq 'default' -and $r.src -eq 'settings') { if ($own.ContainsKey($r.k)) { return (Tr "game default: $($own[$r.k])") } else { return (Tr 'game default') } }
    $v
}
function Label-Of([string]$id) { if ($id -eq 'state:console') { Tr 'Console profile' } else { Tr ([string]$rowsById[$id].l) } }
function Value-Text([string]$id, [string]$v) { if ($id -eq 'state:console') { if ($v -eq 's') { 'Series S' } else { 'Series X' } } else { Show-Name $rowsById[$id] $v } }
# what an untouched option runs with: the game's own value where the game has written it
function Real([string]$id) { $r = $rowsById[$id]; $v = $values[$id]; if ($v -eq 'default' -and $r -and $own.ContainsKey($r.k)) { [string]$own[$r.k] } else { $v } }
# an option that does nothing as the others stand, and why
function Idle-Why($r) {
    $n = $r.needs; if (-not $n) { return '' }
    $v = Real ([string]$n.id)
    if (($n.on -and @($n.on) -notcontains $v) -or ($n.off -and @($n.off) -contains $v)) { [string]$n.why } else { '' }
}
function Keys-Of([string]$v) { @($v -split ',' | ForEach-Object { $_.Trim().ToUpperInvariant() } | Where-Object { $_ -and $_ -ne 'NONE' }) }

# --- the window ---
[xml]$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="larp-amd" Width="1240" Height="820" MinWidth="900" MinHeight="580" Background="#101214" Foreground="#E9E7E2"
        FontFamily="Segoe UI" FontSize="14" WindowStartupLocation="CenterScreen" UseLayoutRounding="True">
  <WindowChrome.WindowChrome><WindowChrome CaptionHeight="34" GlassFrameThickness="0" CornerRadius="0" ResizeBorderThickness="6" UseAeroCaptionButtons="False"/></WindowChrome.WindowChrome>
  <Window.Resources>
    <DrawingImage x:Key="Mark"><DrawingImage.Drawing><DrawingGroup><GeometryDrawing Brush="Transparent" Geometry="M0,0 H64 V64 H0 Z"/><GeometryDrawing Brush="#CFE8FB" Geometry="M32,4 L25,13 L21,14 L16,22 L12,27 L30,27 L27,16 Z"/><GeometryDrawing Brush="#FFFFFF" Geometry="M32,4 L27,16 L30,27 L37,27 L36,15 Z"/><GeometryDrawing Brush="#93CBF6" Geometry="M32,4 L36,15 L37,27 L47,27 L44,16 L40,14 Z"/><GeometryDrawing Brush="#5CA9EA" Geometry="M44,16 L48,21 L52,27 L47,27 Z"/><GeometryDrawing Brush="#A9D6F8" Geometry="M21,14 L16,22 L22,27 L12,27 Z"/><GeometryDrawing Brush="#1668B8" Geometry="M11,31 L22,31 L24,44 L26,53 L20,46 L15,39 Z"/><GeometryDrawing Brush="#4FB4F0" Geometry="M22,31 L36,31 L33,43 L30,51 L32,61 L26,53 L24,44 Z"/><GeometryDrawing Brush="#1E86D6" Geometry="M36,31 L44,31 L42,43 L37,51 L32,61 L30,51 L33,43 Z"/><GeometryDrawing Brush="#0D4F9A" Geometry="M44,31 L53,31 L49,40 L44,47 L40,54 L32,61 L37,51 L42,43 Z"/><GeometryDrawing Brush="#2A9BE0" Geometry="M3,28 Q10,26 17,28 T31,28 T45,28 T61,28 L61,31 Q54,33 47,31 T33,31 T19,31 T3,31 Z"/><GeometryDrawing Brush="#A7DBFA" Geometry="M3,28 Q10,26 17,28 T31,28 T45,28 T61,28 L61,29 Q54,31 47,29 T33,29 T19,29 T3,29 Z"/></DrawingGroup></DrawingImage.Drawing></DrawingImage>
    <SolidColorBrush x:Key="Line" Color="#23262B"/>
    <SolidColorBrush x:Key="Muted" Color="#A3A8AE"/>
    <Style x:Key="Cap" TargetType="Button">
      <Setter Property="Width" Value="46"/><Setter Property="Height" Value="34"/><Setter Property="Foreground" Value="#A3A8AE"/><Setter Property="FontSize" Value="13"/>
      <Setter Property="WindowChrome.IsHitTestVisibleInChrome" Value="True"/><Setter Property="Focusable" Value="False"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="Button">
        <Border x:Name="b" Background="Transparent"><ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/></Border>
        <ControlTemplate.Triggers><Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#1C1F23"/><Setter Property="Foreground" Value="#E9E7E2"/></Trigger></ControlTemplate.Triggers>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Nav" TargetType="RadioButton">
      <Setter Property="Foreground" Value="#B4B8BD"/><Setter Property="Background" Value="Transparent"/>
      <Setter Property="MinHeight" Value="38"/><Setter Property="Cursor" Value="Hand"/><Setter Property="FontWeight" Value="Medium"/>
      <Setter Property="FocusVisualStyle" Value="{x:Null}"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="RadioButton">
        <Border x:Name="b" Background="{TemplateBinding Background}" CornerRadius="6" Padding="12,0" BorderThickness="1" BorderBrush="Transparent">
          <ContentPresenter VerticalAlignment="Center"/>
        </Border>
        <ControlTemplate.Triggers>
          <Trigger Property="IsMouseOver" Value="True"><Setter Property="Foreground" Value="#E9E7E2"/></Trigger>
          <Trigger Property="IsChecked" Value="True"><Setter TargetName="b" Property="Background" Value="#1C1F23"/><Setter Property="Foreground" Value="#E9E7E2"/></Trigger>
          <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#36A3E0"/></Trigger>
        </ControlTemplate.Triggers>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Seg" TargetType="RadioButton">
      <Setter Property="Foreground" Value="#C9CCD0"/><Setter Property="MinHeight" Value="36"/><Setter Property="MinWidth" Value="56"/>
      <Setter Property="Margin" Value="4,0,0,0"/><Setter Property="Cursor" Value="Hand"/><Setter Property="FontSize" Value="13"/>
      <Setter Property="FocusVisualStyle" Value="{x:Null}"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="RadioButton">
        <Border x:Name="b" Background="Transparent" BorderBrush="#2B2F35" BorderThickness="1" CornerRadius="6" Padding="14,0">
          <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
        </Border>
        <ControlTemplate.Triggers>
          <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#6B7078"/></Trigger>
          <Trigger Property="IsChecked" Value="True"><Setter TargetName="b" Property="Background" Value="#E9E7E2"/><Setter TargetName="b" Property="BorderBrush" Value="#E9E7E2"/><Setter Property="Foreground" Value="#101214"/></Trigger>
          <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#36A3E0"/></Trigger>
        </ControlTemplate.Triggers>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Btn" TargetType="Button">
      <Setter Property="Foreground" Value="#E9E7E2"/><Setter Property="Background" Value="Transparent"/><Setter Property="BorderBrush" Value="#2B2F35"/>
      <Setter Property="MinHeight" Value="36"/><Setter Property="Padding" Value="16,0"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="FocusVisualStyle" Value="{x:Null}"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="Button">
        <Border x:Name="b" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" CornerRadius="6" Padding="{TemplateBinding Padding}">
          <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
        </Border>
        <ControlTemplate.Triggers>
          <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#6B7078"/></Trigger>
          <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#36A3E0"/></Trigger>
          <Trigger Property="IsEnabled" Value="False"><Setter Property="Opacity" Value="0.45"/></Trigger>
        </ControlTemplate.Triggers>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Box" TargetType="TextBox">
      <Setter Property="Foreground" Value="#E9E7E2"/><Setter Property="Background" Value="#16191C"/><Setter Property="BorderBrush" Value="#2B2F35"/>
      <Setter Property="CaretBrush" Value="#E9E7E2"/><Setter Property="MinHeight" Value="36"/><Setter Property="Padding" Value="10,0"/>
      <Setter Property="VerticalContentAlignment" Value="Center"/><Setter Property="FocusVisualStyle" Value="{x:Null}"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="TextBox">
        <Border x:Name="b" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" CornerRadius="6">
          <ScrollViewer x:Name="PART_ContentHost" Margin="{TemplateBinding Padding}" VerticalAlignment="Center"/>
        </Border>
        <ControlTemplate.Triggers>
          <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#36A3E0"/></Trigger>
        </ControlTemplate.Triggers>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style TargetType="ComboBoxItem">
      <Setter Property="Foreground" Value="#E9E7E2"/><Setter Property="Padding" Value="12,8"/><Setter Property="FontSize" Value="13"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="ComboBoxItem">
        <Border x:Name="b" Background="Transparent" Padding="{TemplateBinding Padding}"><ContentPresenter/></Border>
        <ControlTemplate.Triggers><Trigger Property="IsHighlighted" Value="True"><Setter TargetName="b" Property="Background" Value="#23262B"/></Trigger></ControlTemplate.Triggers>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Pick" TargetType="ComboBox">
      <Setter Property="Foreground" Value="#E9E7E2"/><Setter Property="MinHeight" Value="36"/><Setter Property="Width" Value="230"/><Setter Property="FontSize" Value="13"/>
      <Setter Property="FocusVisualStyle" Value="{x:Null}"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="ComboBox">
        <Grid>
          <ToggleButton Focusable="False" ClickMode="Press" IsChecked="{Binding IsDropDownOpen, Mode=TwoWay, RelativeSource={RelativeSource TemplatedParent}}">
            <ToggleButton.Template><ControlTemplate TargetType="ToggleButton">
              <Border x:Name="b" Background="#16191C" BorderBrush="#2B2F35" BorderThickness="1" CornerRadius="6">
                <Path HorizontalAlignment="Right" VerticalAlignment="Center" Margin="0,0,13,0" Data="M0,0 L4,4 L8,0" Stroke="#A3A8AE" StrokeThickness="1.5"/>
              </Border>
              <ControlTemplate.Triggers><Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="BorderBrush" Value="#6B7078"/></Trigger></ControlTemplate.Triggers>
            </ControlTemplate></ToggleButton.Template>
          </ToggleButton>
          <ContentPresenter IsHitTestVisible="False" Content="{TemplateBinding SelectionBoxItem}" Margin="12,0,32,0" VerticalAlignment="Center"/>
          <Popup IsOpen="{TemplateBinding IsDropDownOpen}" Placement="Bottom" AllowsTransparency="True" Focusable="False" PopupAnimation="None">
            <Border Background="#16191C" BorderBrush="#2B2F35" BorderThickness="1" CornerRadius="6" Margin="0,4,0,0" MinWidth="{TemplateBinding ActualWidth}" MaxHeight="320">
              <ScrollViewer VerticalScrollBarVisibility="Auto"><ItemsPresenter/></ScrollViewer>
            </Border>
          </Popup>
        </Grid>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Slide" TargetType="Slider">
      <Setter Property="Width" Value="170"/><Setter Property="IsSnapToTickEnabled" Value="True"/><Setter Property="TickFrequency" Value="1"/>
      <Setter Property="FocusVisualStyle" Value="{x:Null}"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="Slider">
        <Grid Height="24" Background="Transparent">
          <Border Height="4" CornerRadius="2" Background="#2B2F35" VerticalAlignment="Center"/>
          <Track x:Name="PART_Track">
            <Track.DecreaseRepeatButton><RepeatButton Command="Slider.DecreaseLarge" Focusable="False"><RepeatButton.Template><ControlTemplate TargetType="RepeatButton"><Grid Background="Transparent"><Border Height="4" CornerRadius="2" Background="#E9E7E2" VerticalAlignment="Center"/></Grid></ControlTemplate></RepeatButton.Template></RepeatButton></Track.DecreaseRepeatButton>
            <Track.IncreaseRepeatButton><RepeatButton Command="Slider.IncreaseLarge" Focusable="False"><RepeatButton.Template><ControlTemplate TargetType="RepeatButton"><Border Background="Transparent"/></ControlTemplate></RepeatButton.Template></RepeatButton></Track.IncreaseRepeatButton>
            <Track.Thumb><Thumb><Thumb.Template><ControlTemplate TargetType="Thumb"><Ellipse Width="14" Height="14" Fill="#E9E7E2"/></ControlTemplate></Thumb.Template></Thumb></Track.Thumb>
          </Track>
        </Grid>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style x:Key="Tip" TargetType="ToolTip">
      <Setter Property="Foreground" Value="#E9E7E2"/><Setter Property="HasDropShadow" Value="False"/><Setter Property="Placement" Value="Right"/>
      <Setter Property="HorizontalOffset" Value="8"/><Setter Property="ToolTipService.InitialShowDelay" Value="250"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="ToolTip">
        <Border Background="#16191C" BorderBrush="#2B2F35" BorderThickness="1" CornerRadius="6" Padding="12,10" MaxWidth="300"><ContentPresenter/></Border>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
    <Style TargetType="ScrollBar">
      <Setter Property="Width" Value="10"/><Setter Property="Background" Value="Transparent"/>
      <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="ScrollBar">
        <Track x:Name="PART_Track" IsDirectionReversed="True" Width="10">
          <Track.Thumb><Thumb><Thumb.Template><ControlTemplate TargetType="Thumb"><Border Background="#33383F" CornerRadius="5" Margin="2,0"/></ControlTemplate></Thumb.Template></Thumb></Track.Thumb>
        </Track>
      </ControlTemplate></Setter.Value></Setter>
    </Style>
  </Window.Resources>
  <Grid x:Name="Frame" Background="#101214">
    <Grid.RowDefinitions><RowDefinition Height="34"/><RowDefinition Height="*"/></Grid.RowDefinitions>
    <Border Background="#0B0C0E" BorderBrush="{StaticResource Line}" BorderThickness="0,0,0,1">
      <DockPanel>
        <StackPanel DockPanel.Dock="Right" Orientation="Horizontal">
          <Button x:Name="CapMin" Style="{StaticResource Cap}" Content="&#x2013;" ToolTip="Minimize"/>
          <Button x:Name="CapMax" Style="{StaticResource Cap}" Content="&#x25A1;" ToolTip="Maximize"/>
          <Button x:Name="CapClose" Style="{StaticResource Cap}" Content="&#x2715;" ToolTip="Close"/>
        </StackPanel>
        <Image x:Name="LogoSmall" Source="{StaticResource Mark}" Width="16" Height="16" Margin="12,0,0,0" VerticalAlignment="Center" RenderOptions.BitmapScalingMode="HighQuality"/>
        <TextBlock Text="larp-amd" Foreground="{StaticResource Muted}" FontSize="12" VerticalAlignment="Center" Margin="8,0,0,0"/>
      </DockPanel>
    </Border>
    <Grid Grid.Row="1">
      <Grid.ColumnDefinitions><ColumnDefinition Width="232"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
      <Border Background="#0B0C0E" BorderBrush="{StaticResource Line}" BorderThickness="0,0,1,0">
        <DockPanel Margin="12,20,12,12">
          <StackPanel DockPanel.Dock="Top" Orientation="Horizontal" Margin="12,0,0,16">
            <Image x:Name="Logo" Source="{StaticResource Mark}" Width="36" Height="36" Margin="0,0,10,0" VerticalAlignment="Center" RenderOptions.BitmapScalingMode="HighQuality"/>
            <StackPanel VerticalAlignment="Center">
              <TextBlock Text="larp-amd" FontFamily="Cascadia Mono, Consolas" FontSize="18" FontWeight="Medium"/>
              <TextBlock x:Name="Version" Text="" FontFamily="Cascadia Mono, Consolas" FontSize="12" Foreground="{StaticResource Muted}" Margin="0,2,0,0"/>
            </StackPanel>
          </StackPanel>
          <Button x:Name="Update" DockPanel.Dock="Bottom" Style="{StaticResource Btn}" Content="Check for updates" ToolTip="Looks for a newer release, and fetches and installs it when you say yes." Foreground="{StaticResource Muted}" FontSize="13" Margin="0,12,0,0"/>
          <Border DockPanel.Dock="Bottom" BorderBrush="{StaticResource Line}" BorderThickness="0,1,0,0" Margin="0,10,0,0" Padding="0,4,0,0"><StackPanel x:Name="Keys"/></Border>
          <ScrollViewer VerticalScrollBarVisibility="Auto" Focusable="False"><StackPanel x:Name="Nav"/></ScrollViewer>
        </DockPanel>
      </Border>
      <Grid Grid.Column="1">
        <Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="*"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
        <Border BorderBrush="{StaticResource Line}" BorderThickness="0,0,0,1" Padding="32,16">
          <Grid>
            <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="300"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
            <TextBlock x:Name="Title" Text="Play" FontSize="22" FontWeight="SemiBold" VerticalAlignment="Center"/>
            <Grid Grid.Column="1">
              <TextBox x:Name="Search" Style="{StaticResource Box}" MinHeight="40"/>
              <TextBlock x:Name="SearchHint" Text="Search all options" Foreground="#8B9097" Margin="12,0,0,0" VerticalAlignment="Center" IsHitTestVisible="False"/>
              <Border HorizontalAlignment="Right" VerticalAlignment="Center" Margin="0,0,10,0" BorderBrush="#2B2F35" BorderThickness="1" CornerRadius="4" Padding="6,1" IsHitTestVisible="False">
                <TextBlock Text="Ctrl F" FontFamily="Cascadia Mono, Consolas" FontSize="11" Foreground="#8B9097"/>
              </Border>
            </Grid>
            <Button x:Name="Play" Grid.Column="2" Style="{StaticResource Btn}" Content="Play" Background="#36A3E0" BorderBrush="#36A3E0" Foreground="#101214" FontWeight="SemiBold" FontSize="15" MinHeight="40" Padding="30,0" Margin="14,0,0,0"/>
          </Grid>
        </Border>
        <ScrollViewer x:Name="Scroll" Grid.Row="1" VerticalScrollBarVisibility="Auto" Focusable="False"><StackPanel x:Name="Content" Margin="32,8,32,32"/></ScrollViewer>
        <Border Grid.Row="2" Background="#0B0C0E" BorderBrush="{StaticResource Line}" BorderThickness="0,1,0,0" Padding="32,12">
          <DockPanel>
            <StackPanel DockPanel.Dock="Right" Orientation="Horizontal">
              <Button x:Name="Discard" Style="{StaticResource Btn}" Content="Discard changes" Margin="0,0,8,0"/>
              <Button x:Name="Save" Style="{StaticResource Btn}" Content="Save" Background="#E9E7E2" BorderBrush="#E9E7E2" Foreground="#101214" FontWeight="Medium"/>
            </StackPanel>
            <Button x:Name="Status" Style="{StaticResource Btn}" BorderBrush="Transparent" Padding="0" HorizontalAlignment="Left" Foreground="{StaticResource Muted}" FontSize="13"/>
          </DockPanel>
        </Border>
      </Grid>
    </Grid>
  </Grid>
</Window>
'@
$win = [Windows.Markup.XamlReader]::Load((New-Object System.Xml.XmlNodeReader $xaml))
$ui = @{}
foreach ($n in 'Logo', 'LogoSmall', 'Update', 'Frame', 'CapMin', 'CapMax', 'CapClose', 'Nav', 'Title', 'Search', 'SearchHint', 'Play', 'Scroll', 'Content', 'Status', 'Discard', 'Save', 'Version', 'Keys') { $ui[$n] = $win.FindName($n) }
$muted = $win.Resources['Muted']; $line = $win.Resources['Line']
# the window's own words, as the language has them
$ui.CapMin.ToolTip = Tr 'Minimize'; $ui.CapMax.ToolTip = Tr 'Maximize'; $ui.CapClose.ToolTip = Tr 'Close'
$ui.Update.Content = Tr 'Check for updates'; $ui.Update.ToolTip = Tr 'Looks for a newer release, and fetches and installs it when you say yes.'
$ui.SearchHint.Text = Tr 'Search all options'; $ui.Play.Content = Tr 'Play'; $ui.Discard.Content = Tr 'Discard changes'; $ui.Save.Content = Tr 'Save'
# dates as the language writes them (numbers stay as they are written in the files: 30.2, not 30,2)
$shownCulture = try { [Globalization.CultureInfo]::GetCultureInfo([LarpLauncher3.Lang]::Tag) } catch { [Globalization.CultureInfo]::InvariantCulture }
# a section's name without the note about keys the Controls page gives it, translated
function Section-Name([string]$name) { Tr ($name -replace ' \(several keys.*\)$', '') }
$brush = New-Object Windows.Media.BrushConverter
function Brush([string]$hex) { $brush.ConvertFromString($hex) }
$dim = Brush '#8B9097'; $accent = Brush '#36A3E0'; $ink = Brush '#E9E7E2'
$mono = New-Object Windows.Media.FontFamily 'Cascadia Mono, Consolas'
$dot = "  $([char]0xB7)  "
$buildFile = Join-Path $Root 'BUILD.txt'
if (Test-Path $buildFile) { $m = [regex]::Match((Get-Content $buildFile -Raw), 'tag amd-([0-9][0-9A-Za-z.\-]*)'); if ($m.Success) { $ui.Version.Text = $m.Groups[1].Value } }
$script:tab = 'Play'; $script:capture = $null; $script:rendering = $false; $script:customOpen = @{}
$script:benchRuns = 3; $script:benchFixed = $false; $script:drawn = @(); $script:opened = @(); $script:renaming = 0; $script:showFirst = $false
$ui.CapMin.Add_Click({ $win.WindowState = 'Minimized' })
$ui.CapMax.Add_Click({ $win.WindowState = $(if ($win.WindowState -eq 'Maximized') { 'Normal' } else { 'Maximized' }) })
$ui.CapClose.Add_Click({ $win.Close() })
# --- updates: the newest release of the project's own repository, fetched and put in place on a click ---
$releasesPage = 'https://github.com/iceboerg00/larp-amd/releases'
$updateApi = 'https://api.github.com/repos/iceboerg00/larp-amd/releases/latest'
if (-not $UpdateFrom) { $UpdateFrom = $updateApi }
function Newer([string]$a, [string]$b) {
    try { [version]($a -replace '[^0-9.].*$', '') -gt [version]($b -replace '[^0-9.].*$', '') } catch { $a -ne $b }
}
# What there is to update to: a table with `new`, `url`, `sha`, `mb`, or a sentence why there is nothing.
function Find-Update {
    $have = $ui.Version.Text
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $rel = Invoke-RestMethod -Uri $UpdateFrom -Headers @{ 'User-Agent' = 'larp-amd-launcher' } -TimeoutSec 20
    } catch {
        # GitHub answers a query without a sign-in 60 times an hour for one address; past that (a VPN, a shared
        # connection, many checks) it refuses with 403 or 429 (issue 1167)
        $code = try { [int]$_.Exception.Response.StatusCode } catch { 0 }
        if ($code -in 403, 429) { return "GitHub refused the query ($code). It answers 60 an hour for one address, and a VPN or a shared connection uses them up. Try again in an hour, or get the zip from $releasesPage, unpack it into a new folder and move data, cache, game-dir.txt, options.ini, launcher.ini and controls.ini over." }
        return "The releases could not be asked for: $($_.Exception.Message)"
    }
    $new = ([string]$rel.tag_name) -replace '^amd-', ''
    $asset = @($rel.assets | Where-Object { $_.name -match '\.zip$' }) | Select-Object -First 1
    if (-not $new -or -not $asset) { return 'page' }
    if ($have -and -not (Newer $new $have)) { return "You have the newest release ($have)." }
    $url = [string]$asset.browser_download_url
    # only the project's own releases, unless a test names another place
    if ($UpdateFrom -eq $updateApi -and -not $url.StartsWith("$releasesPage/download/")) { return 'page' }
    @{ new = $new; have = $have; url = $url; mb = [math]::Round($asset.size / 1MB); sha = $(if ([string]$asset.digest -match '^sha256:([0-9a-fA-F]{64})$') { $Matches[1] } else { '' }) }
}
function Check-Update {
    # a folder with a file no-update.txt beside the launcher is never updated (a build under test)
    if (Test-Path (Join-Path $Root 'no-update.txt')) { Say 'Updates are off in this folder (no-update.txt): it holds a build under test.'; return }
    $ui.Update.Content = (Tr 'Looking ...'); $win.Dispatcher.Invoke([action]{}, 'Render')
    $u = Find-Update
    $ui.Update.Content = (Tr 'Check for updates')
    if ($u -is [string]) { if ($u -eq 'page') { Start-Process $releasesPage } else { Say $u }; return }
    if (Get-Process larp -ErrorAction SilentlyContinue) { Say "Release $($u.new) is out. The game is running: close it first, then press the button again."; return }
    $script = Join-Path $PSScriptRoot 'update.ps1'
    if (-not (Test-Path $script)) { Start-Process $releasesPage; return }
    if (-not (Ask "Release $($u.new) is out$(if ($u.have) { " (you have $($u.have))" }).`nDownload it ($($u.mb) MB) and update this folder?`n`nSettings, saves, shader cache and logs stay. The launcher closes and opens again when it is done; the first start after an update builds the shaders again.")) { return }
    Save-All
    # the update replaces the program folder, this script's own too: it runs from a copy
    $copy = Join-Path $env:TEMP "larp-update-$(Get-Random).ps1"; Copy-Item -LiteralPath $script -Destination $copy
    $a = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$copy`"", '-Root', "`"$Root`"", '-Url', "`"$($u.url)`"", '-Tag', "`"$($u.new)`"")
    if ($u.sha) { $a += @('-Sha256', $u.sha) }
    Start-Process powershell -ArgumentList $a
    $win.Close()
}
$ui.Update.Add_Click({ Check-Update })
$win.Icon = $win.Resources['Mark']
# the project's picture, logo.png beside this file, in place of the drawn mark where it is there
$logoFile = Join-Path $PSScriptRoot 'logo.png'
if (Test-Path $logoFile) {
    try {
        $pic = New-Object Windows.Media.Imaging.BitmapImage
        $pic.BeginInit(); $pic.CacheOption = 'OnLoad'; $pic.UriSource = New-Object Uri $logoFile; $pic.EndInit(); $pic.Freeze()
        $ui.Logo.Source = $pic; $ui.LogoSmall.Source = $pic; $win.Icon = $pic
    } catch { }
}
# a maximized window without its own frame reaches a few pixels past the screen's edge
$win.Add_StateChanged({ $ui.Frame.Margin = $(if ($win.WindowState -eq 'Maximized') { '7' } else { '0' }) })

# --- small builders ---
function Text([string]$s, $size = 14, $color = $null, $weight = 'Normal') {
    $t = New-Object Windows.Controls.TextBlock
    $t.Text = (Tr $s); $t.FontSize = $size; $t.FontWeight = $weight; $t.TextWrapping = 'Wrap'
    if ($color) { $t.Foreground = $color }
    $t
}
function Mono([string]$s, $size = 12, $color = $muted) { $t = Text $s $size $color; $t.FontFamily = $mono; $t }
function Heading([string]$s) { $t = Text (Tr $s).ToUpperInvariant() 12 $dim 'Medium'; $t.Margin = '0,24,0,8'; $t }
function Btn([string]$text, $tag, [scriptblock]$click, [switch]$Light, [switch]$Small) {
    $b = New-Object Windows.Controls.Button
    $b.Style = $win.Resources['Btn']; $b.Content = (Tr $text); $b.Tag = $tag
    if ($Light) { $b.Background = $ink; $b.BorderBrush = $ink; $b.Foreground = Brush '#101214'; $b.FontWeight = 'Medium' }
    if ($Small) { $b.MinHeight = 28; $b.Padding = '10,0'; $b.FontSize = 12 }
    if ($click) { $b.Add_Click($click) }
    $b
}
function Segs($pairs, [string]$now, [scriptblock]$picked) {
    $p = New-Object Windows.Controls.StackPanel; $p.Orientation = 'Horizontal'; $g = [string][guid]::NewGuid()
    foreach ($pair in $pairs) {
        $rb = New-Object Windows.Controls.RadioButton
        $rb.Style = $win.Resources['Seg']; $rb.Content = (Tr ([string]$pair[1])); $rb.GroupName = $g; $rb.Tag = $pair[0]; $rb.IsChecked = ([string]$pair[0] -eq $now)
        $rb.Add_Checked($picked); [void]$p.Children.Add($rb)
    }
    $p
}
# A row: what it is at the left (a name, a line about it), a control at the right, a rule above.
function Frame-Row($left, $right, [string]$pad = '0,10') {
    $outer = New-Object Windows.Controls.Border
    $outer.BorderBrush = $line; $outer.BorderThickness = '0,1,0,0'; $outer.Padding = $pad
    $grid = New-Object Windows.Controls.Grid
    $c0 = New-Object Windows.Controls.ColumnDefinition; $c0.Width = New-Object Windows.GridLength 1, 'Star'
    $c1 = New-Object Windows.Controls.ColumnDefinition; $c1.Width = [Windows.GridLength]::Auto
    [void]$grid.ColumnDefinitions.Add($c0); [void]$grid.ColumnDefinitions.Add($c1)
    $left.VerticalAlignment = 'Center'; $left.Margin = '0,0,24,0'; [void]$grid.Children.Add($left)
    if ($right) { $right.VerticalAlignment = 'Center'; [Windows.Controls.Grid]::SetColumn($right, 1); [void]$grid.Children.Add($right) }
    $outer.Child = $grid; $outer
}
function Plain-Row([string]$name, [string]$about, $right) {
    $left = New-Object Windows.Controls.StackPanel
    [void]$left.Children.Add((Text $name 14 $null 'Medium'))
    if ($about) { $a = Text $about 13 $muted; $a.MaxWidth = 600; $a.HorizontalAlignment = 'Left'; $a.Margin = '0,2,0,0'; [void]$left.Children.Add($a) }
    Frame-Row $left $right
}
function Info-Row([string]$name, $content, $right = $null) {
    $outer = New-Object Windows.Controls.Border
    $outer.BorderBrush = $line; $outer.BorderThickness = '0,1,0,0'; $outer.Padding = '0,14'
    $grid = New-Object Windows.Controls.Grid
    foreach ($w in @((New-Object Windows.GridLength 170), (New-Object Windows.GridLength 1, 'Star'), [Windows.GridLength]::Auto)) { $c = New-Object Windows.Controls.ColumnDefinition; $c.Width = $w; [void]$grid.ColumnDefinitions.Add($c) }
    [void]$grid.Children.Add((Text $name 14 $muted))
    [Windows.Controls.Grid]::SetColumn($content, 1); [void]$grid.Children.Add($content)
    if ($right) { $right.VerticalAlignment = 'Top'; $right.Margin = '16,0,0,0'; [Windows.Controls.Grid]::SetColumn($right, 2); [void]$grid.Children.Add($right) }
    $outer.Child = $grid; $outer
}
function Ask([string]$text) { [Windows.MessageBox]::Show((Tr $text), 'larp-amd', 'YesNo') -eq 'Yes' }
function Say([string]$text) { [void][Windows.MessageBox]::Show((Tr $text), 'larp-amd') }

# --- what is changed, and the list of it over the footer ---
$script:showChanges = $false
function Changed-Ids { @($values.Keys | Where-Object { $values[$_] -ne $orig[$_] } | Sort-Object) }
function Update-Status {
    $ids = Changed-Ids; $n = $ids.Count
    $ui.Status.Content = Tr $(if ($n -eq 0) { 'Nothing changed. Read from settings.ini and options.ini.' } else { "$n change$(if ($n -ne 1) { 's' }) not saved yet - $(if ($script:showChanges) { 'back to the options' } else { 'show' })" })
    $ui.Status.IsEnabled = $n -gt 0; $ui.Status.Foreground = $(if ($n) { $ink } else { $muted })
    $ui.Discard.IsEnabled = $n -gt 0; $ui.Save.IsEnabled = $n -gt 0
    if ($n -eq 0) { $script:showChanges = $false }
}
# the list of what is not saved yet: a page of its own in place of the options (the footer's line opens it and
# goes back), so it covers nothing
function Show-Changes {
    $c = $ui.Content
    [void]$c.Children.Add((Heading 'Not saved yet'))
    foreach ($id in (Changed-Ids)) {
        $left = New-Object Windows.Controls.StackPanel
        $head = New-Object Windows.Controls.WrapPanel
        [void]$head.Children.Add((Text (Label-Of $id) 14 $null 'Medium'))
        if ($rowsById[$id] -and $rowsById[$id].restart) { $b = Text 'next start' 12 $muted; $b.Margin = '10,1,0,0'; [void]$head.Children.Add($b) }
        [void]$left.Children.Add($head)
        $was = Text ((Value-Text $id $orig[$id]) + '  ->  ' + (Value-Text $id $values[$id])) 13 $muted; $was.Margin = '0,2,0,0'; [void]$left.Children.Add($was)
        [void]$c.Children.Add((Frame-Row $left (Btn 'Undo' $id { param($s, $e) Set-Value $s.Tag $orig[$s.Tag] })))
    }
}
function Queue-Render { if ($script:rendering) { return }; $script:rendering = $true; [void]$win.Dispatcher.BeginInvoke([action]{ $script:rendering = $false; Render $true }, [Windows.Threading.DispatcherPriority]::Background) }
function Set-Value([string]$id, [string]$v, [bool]$quiet = $false) {
    $values[$id] = $v
    Update-Status
    if (-not $quiet) { Queue-Render }
}

# --- one option: its name, what it does, and a control of the kind its values ask for ---
function Name-Block([string]$text, [string]$q) {
    $text = Tr $text
    $t = Text '' 14 $null 'Medium'
    $i = if ($q) { $text.ToLowerInvariant().IndexOf($q) } else { -1 }
    if ($i -lt 0) { $t.Text = $text; return $t }
    [void]$t.Inlines.Add($text.Substring(0, $i))
    $hit = New-Object Windows.Documents.Run $text.Substring($i, $q.Length); $hit.Foreground = $accent; [void]$t.Inlines.Add($hit)
    [void]$t.Inlines.Add($text.Substring($i + $q.Length))
    $t
}
function Tag-Block([string]$s, $color = $muted) { $b = Text $s 12 $color; $b.Margin = '10,1,0,0'; $b }
function New-Row($r, [string]$q = '', $section = $null) {
    $id = Row-Id $r; $now = $values[$id]
    $left = New-Object Windows.Controls.StackPanel
    $head = New-Object Windows.Controls.WrapPanel
    [void]$head.Children.Add((Name-Block ([string]$r.l) $q))
    if ($r.restart) { [void]$head.Children.Add((Tag-Block 'next start')) }
    if ($r.rec -and $now -ne [string]$r.rec) { [void]$head.Children.Add((Tag-Block "recommended: $(Show-Name $r ([string]$r.rec))")) }
    if ($now -ne $orig[$id]) { [void]$head.Children.Add((Tag-Block 'changed' $accent)) }
    [void]$left.Children.Add($head)
    $about = $null
    if ($r.a) { $about = Text $r.a 13 $muted; $about.MaxWidth = 600; $about.HorizontalAlignment = 'Left'; $about.Margin = '0,2,0,0'; [void]$left.Children.Add($about) }
    $why = Idle-Why $r
    $right = New-Object Windows.Controls.StackPanel; $right.Orientation = 'Horizontal'
    $list = @($r.c | Where-Object { -not ($r.cardChoices -and $r.cardChoices.PSObject.Properties[$_] -and $r.cardChoices.$_ -ne $vendor) -or $_ -eq $now })
    if ($r.src -eq 'controls') {
        # a key: click it and press the new one; several keys side by side
        $keys = Keys-Of $now
        if ($section) {
            foreach ($o in $section.rows) {
                if ($o -ne $r -and $o.src -eq 'controls' -and @(Keys-Of $values[(Row-Id $o)] | Where-Object { $keys -contains $_ }).Count) { [void]$head.Children.Add((Tag-Block "also: $($o.l)" $accent)); break }
            }
        }
        $i = 0
        foreach ($k in @($keys) + @($(if ($keys.Count) { '+' } else { 'not set' }))) {
            $extra = $i -ge $keys.Count
            $b = Btn $k @{ id = $id; at = $i } { param($s, $e) $script:capture = @{ id = $s.Tag.id; at = $s.Tag.at; button = $s }; $s.Content = (Tr 'Press a key'); $s.BorderBrush = $accent; $s.Foreground = $accent }
            $b.MinWidth = 44; $b.Padding = '12,0'; $b.Margin = '4,0,0,0'; $b.FontSize = 13
            if ($extra) { $b.Foreground = $muted } else { $b.FontFamily = $mono; $b.Background = Brush '#16191C' }
            $b.ToolTip = Tr $(if ($extra) { 'Add a key: click, then press it.' } else { 'Click, then press the new key. Delete removes it.' })
            [Windows.Automation.AutomationProperties]::SetName($b, "$(Tr $r.l): $(if ($extra) { Tr 'add a key' } else { Tr "$k, change" })")
            [void]$right.Children.Add($b); $i++
        }
    } elseif ($r.free) {
        $box = New-Object Windows.Controls.TextBox
        $box.Style = $win.Resources['Box']; $box.Width = 230
        $empty = if ($r.ph) { [string]$r.ph } else { 'default' }
        $box.Text = if ($now -eq 'default' -or $now -eq $empty) { '' } else { $now }
        $hint = Text $(if ($r.ph) { [string]$r.ph } elseif ($own.ContainsKey($r.k)) { "game default: $($own[$r.k])" } else { 'game default' }) 13 $dim; $hint.Margin = '11,0,0,0'; $hint.VerticalAlignment = 'Center'; $hint.IsHitTestVisible = $false
        $hint.Visibility = if ($box.Text) { 'Collapsed' } else { 'Visible' }
        $box.Tag = @{ id = $id; hint = $hint; empty = $empty }
        [Windows.Automation.AutomationProperties]::SetName($box, (Tr ([string]$r.l)))
        # the value is taken as it is typed; the page is drawn anew when the box is left (it would lose the caret)
        $box.Add_TextChanged({ param($s, $e) $v = $s.Text.Trim(); $s.Tag.hint.Visibility = if ($v) { 'Collapsed' } else { 'Visible' }; Set-Value $s.Tag.id $(if ($v) { $v } else { $s.Tag.empty }) $true })
        $box.Add_LostFocus({ param($s, $e) Queue-Render })
        $wrap = New-Object Windows.Controls.Grid
        [void]$wrap.Children.Add($box); [void]$wrap.Children.Add($hint); [void]$right.Children.Add($wrap)
    } elseif ($r.slider) {
        # the scale has no place for "game default": the handle stands at the game's own value then, and going back there is the default again
        $back = if (($list -contains 'default') -and $own.ContainsKey($r.k)) { [string]$own[$r.k] } else { '' }
        $steps = @($list | Where-Object { $_ -ne 'default' })
        $at = [array]::IndexOf($steps, (Real $id)); if ($at -lt 0) { $at = 0 }
        $out = Mono (Show-Name $r $steps[$at]) 13 $ink; $out.Width = 52; $out.TextAlignment = 'Right'; $out.VerticalAlignment = 'Center'
        $sl = New-Object Windows.Controls.Slider
        $sl.Style = $win.Resources['Slide']; $sl.Minimum = 0; $sl.Maximum = $steps.Count - 1; $sl.Value = $at
        $sl.Tag = @{ id = $id; steps = $steps; back = $back; out = $out; row = $r }
        [Windows.Automation.AutomationProperties]::SetName($sl, (Tr ([string]$r.l)))
        $sl.Add_ValueChanged({ param($s, $e) $v = [string]$s.Tag.steps[[int]$s.Value]; $s.Tag.out.Text = (Show-Name $s.Tag.row $v); Set-Value $s.Tag.id $(if ($s.Tag.back -and $v -eq $s.Tag.back) { 'default' } else { $v }) $true })
        [void]$right.Children.Add($sl); [void]$right.Children.Add($out)
    } else {
        if ($list -notcontains $now) { $list = @($now) + $list }
        $len = (($list | ForEach-Object { Show-Name $r $_ }) -join '').Length
        if ($list.Count -le 4 -and $len -le 44) {
            $g = "$id/$([guid]::NewGuid())"
            foreach ($v in $list) {
                $rb = New-Object Windows.Controls.RadioButton
                $rb.Style = $win.Resources['Seg']; $rb.Content = (Show-Name $r $v); $rb.GroupName = $g
                $rb.Tag = @{ id = $id; v = $v }; $rb.IsChecked = ($v -eq $now)
                $rb.Add_Checked({ param($s, $e) Set-Value $s.Tag.id $s.Tag.v })
                [void]$right.Children.Add($rb)
            }
        } else {
            # a list that also takes a value of one's own: "custom" opens a field beside it
            $mine = $r.custom -and ($script:customOpen[$id] -or @($r.c) -notcontains $now)
            if ($r.custom) { $list = @($r.c) }
            $pick = New-Object Windows.Controls.ComboBox
            $pick.Style = $win.Resources['Pick']; $pick.Tag = $id
            [Windows.Automation.AutomationProperties]::SetName($pick, (Tr ([string]$r.l)))
            foreach ($v in $list) { $it = New-Object Windows.Controls.ComboBoxItem; $it.Content = (Show-Name $r $v); $it.Tag = $v; [void]$pick.Items.Add($it); if (-not $mine -and $v -eq $now) { $pick.SelectedItem = $it } }
            if ($r.custom) { $it = New-Object Windows.Controls.ComboBoxItem; $it.Content = (Tr 'custom'); $it.Tag = [char]0; [void]$pick.Items.Add($it); if ($mine) { $pick.SelectedItem = $it } }
            $pick.Add_SelectionChanged({ param($s, $e)
                if (-not $s.SelectedItem) { return }
                if ($s.SelectedItem.Tag -is [char]) { $script:customOpen[$s.Tag] = $true; Queue-Render } else { $script:customOpen[$s.Tag] = $false; Set-Value $s.Tag ([string]$s.SelectedItem.Tag) } })
            [void]$right.Children.Add($pick)
            if ($mine) {
                $box = New-Object Windows.Controls.TextBox
                $box.Style = $win.Resources['Box']; $box.Width = 120; $box.Margin = '8,0,0,0'
                $box.Text = $(if (@($r.c) -contains $now) { '' } else { $now }); $box.ToolTip = (Tr ([string]$r.custom.ph))
                $box.Tag = @{ id = $id; pattern = [string]$r.custom.pattern }
                [Windows.Automation.AutomationProperties]::SetName($box, (Tr "$($r.l), your own value"))
                $box.Add_TextChanged({ param($s, $e) $v = $s.Text.Trim(); if ($v -match $s.Tag.pattern) { Set-Value $s.Tag.id $v $true } })
                $box.Add_LostFocus({ param($s, $e) Queue-Render })
                [void]$right.Children.Add($box)
            }
        }
    }
    if ($why) {
        $head.Opacity = 0.45; if ($about) { $about.Opacity = 0.45 }; $right.Opacity = 0.45
        $w = Text $why 13 $ink; $w.MaxWidth = 600; $w.HorizontalAlignment = 'Left'; $w.Margin = '0,2,0,0'; [void]$left.Children.Add($w)
    }
    Frame-Row $left $right
}
# keys named as controls.ini names them
function Key-Name($e) {
    $n = [string]$(if ($e.Key -eq 'System') { $e.SystemKey } else { $e.Key })
    if ($n -match '^[A-Z]$') { return $n }
    if ($n -match '^(?:D|NumPad)([0-9])$') { return $Matches[1] }
    if ($n -match '^F([1-9]|1[0-2])$') { return $n }
    $map = @{ Space = 'SPACE'; LeftShift = 'SHIFT'; RightShift = 'RSHIFT'; LeftCtrl = 'CTRL'; RightCtrl = 'RCTRL'; LeftAlt = 'ALT'; RightAlt = 'RALT'; Tab = 'TAB'; Return = 'ENTER'; Enter = 'ENTER'
        Escape = 'ESC'; Back = 'BACKSPACE'; Up = 'UP'; Down = 'DOWN'; Left = 'LEFT'; Right = 'RIGHT'; Capital = 'CAPSLOCK'; CapsLock = 'CAPSLOCK'; Insert = 'INSERT'; Home = 'HOME'; End = 'END'
        PageUp = 'PAGEUP'; Prior = 'PAGEUP'; PageDown = 'PAGEDOWN'; Next = 'PAGEDOWN' }
    if ($map.ContainsKey($n)) { $map[$n] } else { $null }
}
function Take-Key($name, [bool]$remove = $false) {
    $c = $script:capture; $script:capture = $null
    $list = [System.Collections.ArrayList]@(Keys-Of $values[$c.id])
    if ($remove) { if ($c.at -lt $list.Count) { $list.RemoveAt($c.at) } }
    elseif ($name) { if ($c.at -lt $list.Count) { $list[$c.at] = $name } else { [void]$list.Add($name) } }
    Set-Value $c.id $(if ($list.Count) { $list -join ', ' } else { 'none' })
}
$win.Add_PreviewKeyDown({ param($s, $e)
    if ($script:capture) {
        $e.Handled = $true
        $k = [string]$(if ($e.Key -eq 'System') { $e.SystemKey } else { $e.Key })
        if ($k -eq 'Delete') { Take-Key $null $true } else { $n = Key-Name $e; if ($n) { Take-Key $n } }
        return
    }
    if ($e.Key -eq 'F' -and [Windows.Input.Keyboard]::Modifiers -eq 'Control') { $e.Handled = $true; [void]$ui.Search.Focus(); $ui.Search.SelectAll() }
    elseif ($e.Key -eq 'Escape' -and $ui.Search.IsKeyboardFocused) { $ui.Search.Text = '' }
})
$win.Add_PreviewMouseDown({ param($s, $e)
    if (-not $script:capture) { return }
    $name = switch ([string]$e.ChangedButton) { 'Middle' { 'MOUSE3' } 'Right' { 'MOUSE2' } 'XButton1' { 'MOUSE4' } 'XButton2' { 'MOUSE5' } default { $(if ($script:capture.button.IsMouseOver) { 'MOUSE1' } else { $null }) } }
    $e.Handled = $true
    if ($name) { Take-Key $name } else { $script:capture = $null; Queue-Render }
})

# --- the Play page ---
function Game-Dir { if (Test-Path $gameDirFile) { (Get-Content $gameDirFile -TotalCount 1).Trim() } else { '' } }
function Game-Found { $d = Game-Dir; [bool]($d -and (Test-Path (Join-Path $d 'game_scarlett_master.exe'))) }
function Cache-Dir { $c = [string]$values['launcher:cache_dir']; if ($c -and $c -ne 'default') { $c } else { Join-Path $Root 'cache' } }
function Pick-GameDir {
    $pick = New-Object System.Windows.Forms.FolderBrowserDialog
    $pick.Description = (Tr 'The folder with game_scarlett_master.exe')
    if ($pick.ShowDialog() -ne 'OK') { return }
    if (Test-Path (Join-Path $pick.SelectedPath 'game_scarlett_master.exe')) { Set-Content -Path $gameDirFile -Value $pick.SelectedPath -Encoding utf8; Render $true }
    else { Say 'There is no game_scarlett_master.exe in that folder.' }
}
function Start-Launch([string[]]$more = @(), [string]$backTo = '') {
    $s = @(); if ($values['state:console'] -eq 's') { $s += 'SeriesS' }
    $s += @($more | ForEach-Object { "$_".TrimStart('-') })
    # no console window: this script again, with -Start (see there); what the start script says is in logs\launch.log.
    # $backTo: once the start script is through, the launcher opens again on that page (after a benchmark: its results)
    $a = "-NoProfile -ExecutionPolicy Bypass -STA -File `"$PSCommandPath`" -Root `"$($Root.TrimEnd('\'))`" -Start"
    if ($s.Count) { $a += " -StartArgs $($s -join ',')" }
    if ($backTo) { $a += " -BackTo $backTo" }
    Start-Process powershell -ArgumentList $a -WorkingDirectory $Root -WindowStyle Hidden -PassThru
}
function Start-Game([string[]]$more = @(), [string]$backTo = '') {
    Save-All
    if ($NoStart) { $win.Close(); return }
    if (-not (Game-Found)) { Say 'Choose the game''s folder first (Play page, Game files).'; return }
    [void](Start-Launch $more $backTo)
    $win.Close()
}
# the shaders built ahead: larp's own log says how far it is (`READING percent/100` while it reads the game's
# files for the count, then `PROGRESS done/total`)
$prepareLog = Join-Path $logsDir 'prepare-shaders.log'
function Prepare-State {
    $o = @{ done = 0; total = 0; read = 0; when = $null }
    if (Test-Path $prepareLog) {
        try {
            $fs = [IO.File]::Open($prepareLog, 'Open', 'Read', 'ReadWrite'); $rd = New-Object IO.StreamReader $fs; $text = $rd.ReadToEnd(); $rd.Close(); $fs.Close()
            $m = [regex]::Matches($text, 'PROGRESS (\d+)/(\d+)')
            if ($m.Count) { $o.done = [int]$m[$m.Count - 1].Groups[1].Value; $o.total = [int]$m[$m.Count - 1].Groups[2].Value }
            $m = [regex]::Matches($text, 'READING (\d+)/100')
            if ($m.Count) { $o.read = [int]$m[$m.Count - 1].Groups[1].Value }
            $o.when = (Get-Item $prepareLog).LastWriteTime
        } catch { }
    }
    $o
}
$script:preparing = $null; $script:sizeTask = $null; $script:sizeText = ''
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromSeconds(1)
$timer.Add_Tick({
    if ($script:sizeTask -and $script:sizeTask.IsCompleted) { $script:sizeText = ('{0:N1} GB' -f ($script:sizeTask.Result / 1GB)); $script:sizeTask = $null; if ($script:tab -in 'Play', 'Maintenance') { Queue-Render } }
    if ($script:preparing) {
        if ($script:preparing.HasExited) { $script:preparing = $null }
        if ($script:tab -eq 'Play' -and -not $ui.Search.Text) { Queue-Render }
    }
    if ($script:moving -and $script:moving.proc.HasExited) {
        $mv = $script:moving; $script:moving = $null
        if ($mv.proc.ExitCode -lt 8) { Write-Launcher @{ cache_dir = $mv.to }; $values['launcher:cache_dir'] = $mv.to; $orig['launcher:cache_dir'] = $mv.to; Say "The shader cache is at`n$($mv.to)`nnow." }
        else { Say "The cache was not moved completely (robocopy said $($mv.proc.ExitCode)). It stays where it was; what was copied is at`n$($mv.to)." }
        Queue-Render
    }
})
# --- picture presets: several options set at once, from the benchmark runs of docs/perf (RX 6700 XT, 1080p) ---
# FSR 3.1 in place of FSR 4 on AMD cards: FSR 4 costs some 2 ms a frame on a card without its hardware (29.1
# against 27.8 fps on balanced). The internal size then matters again: native 26.2, quality 27.5, balanced 29.1.
# Thin lines far away (wires, fences) stay whole only with more pixels rendered, so Smooth lines renders native
# and lets FSR do the anti-aliasing alone. The game's own TAA stays on under the upscaler in all of them.
$presets = [ordered]@{
    performance = @{ mode = 'balanced'; sharpen = '0.2'; fsr = '3.1'; aniso = '8' }
    balanced    = @{ mode = 'quality'; sharpen = 'off'; fsr = '3.1'; aniso = '16' }
    quality     = @{ mode = 'quality'; sharpen = 'off'; fsr = ''; aniso = '16' }
    smooth      = @{ mode = 'native'; sharpen = 'off'; fsr = '3.1'; aniso = '16' }
}
# the launcher's advanced switches with NAME set to v, or taken out when v is empty; other switches are kept
function Set-Switch([string]$all, [string]$name, [string]$v) {
    $parts = @(($all -split ';') | ForEach-Object { $_.Trim() } | Where-Object { $_ -and $_ -ne 'none' -and $_ -notmatch "^(?i)(LARP_)?$name\s*=" })
    if ($v) { $parts += "$name=$v" }
    if ($parts.Count) { $parts -join ';' } else { 'none' }
}
function Get-Switch([string]$all, [string]$name) {
    foreach ($p in ($all -split ';')) { if ($p -match "^\s*(?i)(LARP_)?$name\s*=\s*(.*?)\s*$") { return $Matches[2] } }
    ''
}
function Preset-Wants([string]$name) {
    $p = $presets[$name]; $w = [ordered]@{}
    $w['settings:upscaler'] = $(if ($vendor -eq 'amd') { 'fsr' } elseif ($vendor -eq 'nvidia') { 'dlss' } else { 'default' })
    $w['settings:upscaler_mode'] = $p.mode
    $w['settings:upscaler_sharpening'] = $p.sharpen
    $w['options:game_taa'] = 'keep'
    if ($values.ContainsKey('launcher:advanced')) {
        $adv = [string]$values['launcher:advanced']
        if ($vendor -eq 'amd') { $adv = Set-Switch $adv 'FSR_VERSION' $p.fsr }
        $w['launcher:advanced'] = Set-Switch $adv 'ANISOTROPY' $p.aniso
    }
    $w
}
# the preset the options match now, or '' when they were set by hand
function Preset-Now {
    foreach ($name in $presets.Keys) {
        $w = Preset-Wants $name; $same = $true
        foreach ($id in $w.Keys) {
            if ($id -eq 'launcher:advanced') {
                $adv = [string]$values[$id]
                if ((Get-Switch $adv 'ANISOTROPY') -ne $presets[$name].aniso -or ($vendor -eq 'amd' -and (Get-Switch $adv 'FSR_VERSION') -ne $presets[$name].fsr)) { $same = $false }
            } elseif ($values.ContainsKey($id) -and (Real $id) -ne $w[$id]) { $same = $false }
        }
        if ($same) { return $name }
    }
    ''
}
function Take-Preset([string]$name) {
    $w = Preset-Wants $name
    foreach ($id in $w.Keys) { if ($values.ContainsKey($id)) { $values[$id] = $w[$id] } }
    Update-Status; Queue-Render
}
# --- Steam: the game as a shortcut of the Steam library ("GTA 6"), with its pictures, for Big Picture ---
# Steam keeps the shortcuts of games it does not sell in userdata\<account>\config\shortcuts.vdf, a binary
# key-value file, and their pictures in config\grid named by the shortcut's app id. Steam reads both only when it
# starts and writes the file again when it closes, so Steam is closed first and started again at the end. The
# shortcut runs "GTA 6.exe" beside launcher.cmd: a small program made here that starts the game as Play does,
# without a console window, and waits for it, so that Steam counts the time played and puts its overlay on it.
# The pictures are cut from the game's own (xbs_splash.png, xbs_logo_480.png in the game's folder).
$steamName = 'GTA 6'
function Steam-Dir {
    $p = (Get-ItemProperty 'HKCU:\Software\Valve\Steam' -ErrorAction SilentlyContinue).SteamPath
    if ($p) { $p = $p.Replace('/', '\') }
    if (-not $p -or -not (Test-Path (Join-Path $p 'steam.exe'))) { foreach ($d in "${env:ProgramFiles(x86)}\Steam", "$env:ProgramFiles\Steam") { if (Test-Path (Join-Path $d 'steam.exe')) { return $d } }; return '' }
    $p
}
# the account whose library gets the shortcut: the one signed in (or signed in last), else the only one there is
function Steam-Account([string]$dir) {
    $id = (Get-ItemProperty 'HKCU:\Software\Valve\Steam\ActiveProcess' -ErrorAction SilentlyContinue).ActiveUser
    if ($id -and (Test-Path (Join-Path $dir "userdata\$id"))) { return [string]$id }
    $login = Join-Path $dir 'config\loginusers.vdf'
    if (Test-Path $login) {
        $text = Get-Content $login -Raw
        foreach ($m in [regex]::Matches($text, '"(\d{17})"\s*\{([^}]*)\}')) {
            if ($m.Groups[2].Value -match '"MostRecent"\s*"1"') { $acc = [string]([uint64]$m.Groups[1].Value - 76561197960265728); if (Test-Path (Join-Path $dir "userdata\$acc")) { return $acc } }
        }
    }
    $all = @(Get-ChildItem (Join-Path $dir 'userdata') -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^\d+$' -and $_.Name -ne '0' })
    if ($all.Count -eq 1) { return $all[0].Name }
    ''
}
# shortcuts.vdf: a map is 0x00 name 0x00 ... 0x08; a string 0x01 name 0x00 text 0x00; a number 0x02 name 0x00 int32
function Read-Vdf([byte[]]$b) {
    $script:vdfAt = 0
    $str = { $s = $script:vdfAt; while ($b[$script:vdfAt] -ne 0) { $script:vdfAt++ }; $t = [Text.Encoding]::UTF8.GetString($b, $s, $script:vdfAt - $s); $script:vdfAt++; $t }
    $map = $null
    $map = {
        $o = [ordered]@{}
        while ($script:vdfAt -lt $b.Length) {
            $type = $b[$script:vdfAt]; $script:vdfAt++
            if ($type -eq 8) { break }
            $name = & $str
            switch ($type) {
                0 { $o[$name] = & $map }
                1 { $o[$name] = & $str }
                2 { $o[$name] = [BitConverter]::ToInt32($b, $script:vdfAt); $script:vdfAt += 4 }
                7 { $o[$name] = [BitConverter]::ToUInt64($b, $script:vdfAt); $script:vdfAt += 8 }
                default { throw "shortcuts.vdf: unknown field type $type" }
            }
        }
        $o
    }
    & $map
}
function Write-Vdf($o) {
    $ms = New-Object IO.MemoryStream
    $put = { param([byte[]]$x) $ms.Write($x, 0, $x.Length) }
    $name = { param([string]$s) & $put ([Text.Encoding]::UTF8.GetBytes($s)); $ms.WriteByte(0) }
    $map = $null
    $map = {
        param($m)
        foreach ($k in $m.Keys) {
            $v = $m[$k]
            if ($v -is [Collections.IDictionary]) { $ms.WriteByte(0); & $name $k; & $map $v }
            elseif ($v -is [int]) { $ms.WriteByte(2); & $name $k; & $put ([BitConverter]::GetBytes([int]$v)) }
            elseif ($v -is [uint64]) { $ms.WriteByte(7); & $name $k; & $put ([BitConverter]::GetBytes([uint64]$v)) }
            else { $ms.WriteByte(1); & $name $k; & $name ([string]$v) }
        }
        $ms.WriteByte(8)
    }
    & $map $o
    , $ms.ToArray()
}
function Crc32([string]$s) {
    [uint32]$crc = [uint32]::MaxValue
    foreach ($byte in [Text.Encoding]::UTF8.GetBytes($s)) {
        $crc = $crc -bxor $byte
        for ($i = 0; $i -lt 8; $i++) { if ($crc -band 1) { $crc = ($crc -shr 1) -bxor [uint32]3988292384 } else { $crc = $crc -shr 1 } }
    }
    [uint32]($crc -bxor [uint32]::MaxValue)
}
# a picture cut from $src (the part x, y, w, h of it) and drawn at $ow x $oh, as PNG
function Save-Cut($src, [int]$x, [int]$y, [int]$w, [int]$h, [int]$ow, [int]$oh, [string]$path) {
    Add-Type -AssemblyName System.Drawing
    $bmp = New-Object Drawing.Bitmap $ow, $oh
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'; $g.CompositingQuality = 'HighQuality'
    $g.DrawImage($src, (New-Object Drawing.Rectangle 0, 0, $ow, $oh), (New-Object Drawing.Rectangle $x, $y, $w, $h), 'Pixel')
    $g.Dispose(); $bmp.Save($path, [Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
# an .ico of one 256 x 256 PNG picture (Windows reads PNG pictures in icons since Vista)
function Save-Ico($src, [string]$path) {
    $png = "$path.png"; Save-Cut $src 0 0 $src.Width $src.Height 256 256 $png
    $data = [IO.File]::ReadAllBytes($png); Remove-Item -LiteralPath $png
    $ms = New-Object IO.MemoryStream; $w = New-Object IO.BinaryWriter $ms
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]1)
    $w.Write([byte]0); $w.Write([byte]0); $w.Write([byte]0); $w.Write([byte]0); $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$data.Length); $w.Write([uint32]22)
    $w.Write($data); $w.Flush(); [IO.File]::WriteAllBytes($path, $ms.ToArray())
}
# GTA 6.exe: starts the game as the Play button does (bin\launcher2.ps1 -Start, the console of launcher.ini's first
# line) with no window of its own, and waits until it ends; with --launcher it opens the launcher instead
function Make-SteamExe([string]$exe, [string]$ico) {
    $cs = @'
using System; using System.Diagnostics; using System.IO;
static class Program {
    [STAThread] static int Main(string[] args) {
        string root = Path.GetDirectoryName(Path.GetFullPath(System.Reflection.Assembly.GetExecutingAssembly().Location));
        string script = Path.Combine(root, "bin", "launcher2.ps1");
        bool window = Array.IndexOf(args, "--launcher") >= 0;
        string more = "";
        if (!window) {
            more = " -Start";
            try { string ini = Path.Combine(root, "launcher.ini"); if (File.Exists(ini) && File.ReadAllLines(ini)[0].Trim() == "s") more += " -StartArgs SeriesS"; } catch { }
        }
        var p = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe"),
            "-NoProfile -ExecutionPolicy Bypass -STA -WindowStyle Hidden -File \"" + script + "\" -Root \"" + root + "\"" + more);
        p.UseShellExecute = false; p.CreateNoWindow = true; p.WorkingDirectory = root;
        using (var run = Process.Start(p)) { run.WaitForExit(); return run.ExitCode; }
    }
}
'@
    $provider = New-Object Microsoft.CSharp.CSharpCodeProvider
    $opt = New-Object CodeDom.Compiler.CompilerParameters
    $opt.GenerateExecutable = $true; $opt.OutputAssembly = $exe; $opt.CompilerOptions = '/target:winexe /optimize'
    if ($ico) { $opt.CompilerOptions += " /win32icon:`"$ico`"" }
    [void]$opt.ReferencedAssemblies.Add('System.dll')
    $made = $provider.CompileAssemblyFromSource($opt, $cs)
    if ($made.Errors.HasErrors) { throw (@($made.Errors | ForEach-Object { $_.ToString() }) -join "`n") }
}
function Steam-Running { [bool](Get-Process steam -ErrorAction SilentlyContinue) }
function Stop-Steam([string]$dir) {
    Start-Process (Join-Path $dir 'steam.exe') -ArgumentList '-shutdown'
    $until = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $until -and (Get-Process steam, steamwebhelper -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500 }
    if (Get-Process steam -ErrorAction SilentlyContinue) { throw (Tr 'Steam did not close in 90 seconds.') }
    Start-Sleep -Seconds 1
}
# does the whole of it: asks once, closes Steam, writes the shortcut and pictures, opens Steam again, offers the
# desktop shortcut. With $elevated (the launcher started again as administrator to do this) it asks nothing twice.
function Add-ToSteam([bool]$elevated = $false) {
    if (-not (Game-Found)) { Say 'Choose the game''s folder first (Play page, Game files).'; return }
    $dir = Steam-Dir; if (-not $dir) { Say 'Steam was not found on this PC.'; return }
    $acc = Steam-Account $dir; if (-not $acc) { Say 'No Steam account was found: open Steam once and sign in, then try again.'; return }
    $splashFile = Join-Path (Game-Dir) 'xbs_splash.png'; $logoFile = Join-Path (Game-Dir) 'xbs_logo_480.png'
    $wasOpen = Steam-Running
    if (-not $elevated) {
        if (-not (Ask "Add $steamName to your Steam library, with its cover, background and icon?$(if ($wasOpen) { "`nSteam closes now and opens again when it is done." })")) { return }
    }
    $cfg = Join-Path $dir "userdata\$acc\config"; $grid = Join-Path $cfg 'grid'; $vdfFile = Join-Path $cfg 'shortcuts.vdf'
    # can this user write there? If not, the launcher asks Windows for administrator rights and does it all again there
    if (-not $elevated) {
        try { [void](New-Item -ItemType Directory -Force $grid); $probe = Join-Path $grid '.larp-write-test'; [IO.File]::WriteAllText($probe, 'x'); Remove-Item -LiteralPath $probe }
        catch {
            try { [void](Start-Process powershell -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList "-NoProfile -ExecutionPolicy Bypass -STA -File `"$PSCommandPath`" -Root `"$($Root.TrimEnd('\'))`" -AddToSteam") }
            catch { Say 'Windows did not give administrator rights: nothing was changed.'; return }
            # Steam is opened again from here, not from the administrator's window, so that it does not run as administrator
            if ($wasOpen -and -not (Steam-Running)) { Start-Process (Join-Path $dir 'steam.exe') }
            $script:steamHas = Steam-Has; Queue-Render
            return
        }
    }
    try {
        if (Steam-Running) { Stop-Steam $dir }
        # the program and its icon, beside launcher.cmd
        Add-Type -AssemblyName System.Drawing
        $exe = Join-Path $Root "$steamName.exe"; $ico = Join-Path $Root 'bin\gta6.ico'
        $logo = if (Test-Path $logoFile) { [Drawing.Image]::FromFile($logoFile) } else { $null }
        if ($logo) { Save-Ico $logo $ico }
        Make-SteamExe $exe $(if ($logo) { $ico } else { '' })
        # the shortcut: the one of the same name or program again, else a new one
        $all = if (Test-Path $vdfFile) { Read-Vdf ([IO.File]::ReadAllBytes($vdfFile)) } else { [ordered]@{ shortcuts = [ordered]@{} } }
        if (-not $all.Contains('shortcuts')) { $all['shortcuts'] = [ordered]@{} }
        $list = $all['shortcuts']
        $quoted = "`"$exe`""
        $key = $null
        foreach ($k in @($list.Keys)) { $e = $list[$k]; if ($e['AppName'] -eq $steamName -or $e['appname'] -eq $steamName -or $e['Exe'] -eq $quoted -or $e['exe'] -eq $quoted) { $key = $k; break } }
        [uint32]$appid = (Crc32 ($quoted + $steamName)) -bor [uint32]2147483648
        $signed = [int]([int64]$appid - 4294967296)
        if ($null -eq $key) { $key = [string]$list.Count; if (Test-Path $vdfFile) { Copy-Item -LiteralPath $vdfFile -Destination "$vdfFile.before-larp" -Force } }
        elseif ($list[$key].Contains('appid')) { $signed = [int]$list[$key]['appid']; $appid = [uint32]([int64]$signed -band 4294967295) }
        $tags = [ordered]@{ '0' = 'larp-amd' }
        $list[$key] = [ordered]@{
            appid = $signed; AppName = $steamName; Exe = $quoted; StartDir = "`"$($Root.TrimEnd('\'))\`""; icon = $(if ($logo) { $ico } else { '' })
            ShortcutPath = ''; LaunchOptions = ''; IsHidden = 0; AllowDesktopConfig = 1; AllowOverlay = 1; OpenVR = 0; Devkit = 0
            DevkitGameID = ''; DevkitOverrideAppID = 0; LastPlayTime = 0; FlatpakAppID = ''; sortas = ''; tags = $tags
        }
        [void](New-Item -ItemType Directory -Force $grid)
        [IO.File]::WriteAllBytes($vdfFile, (Write-Vdf $all))
        # the pictures: the library's cover (600 x 900), the wide one (920 x 430), the background over the game's page
        # (1920 x 620) and the icon; the background shows the game's own title, so the logo over it is left empty
        if (Test-Path $splashFile) {
            $splash = [Drawing.Image]::FromFile($splashFile)
            $sw = $splash.Width; $sh = $splash.Height
            $cw = [int]($sh * 2 / 3); $cx = [int][math]::Max(0, [math]::Min($sw - $cw, $sw * 0.48 - $cw / 2))
            Save-Cut $splash $cx 0 $cw $sh 600 900 (Join-Path $grid "$($appid)p.png")
            $wh = [int]($sw * 430 / 920); Save-Cut $splash 0 ([int](($sh - $wh) / 2)) $sw $wh 920 430 (Join-Path $grid "$appid.png")
            $hh = [int]($sw * 620 / 1920); Save-Cut $splash 0 ([int](($sh - $hh) / 2)) $sw $hh 1920 620 (Join-Path $grid "$($appid)_hero.png")
            $splash.Dispose()
            $blank = New-Object Drawing.Bitmap 16, 16; $blank.Save((Join-Path $grid "$($appid)_logo.png"), [Drawing.Imaging.ImageFormat]::Png); $blank.Dispose()
        }
        if ($logo) { Save-Cut $logo 0 0 $logo.Width $logo.Height 256 256 (Join-Path $grid "$($appid)_icon.png"); $logo.Dispose() }
    } catch {
        Say "Adding to Steam did not work: $($_.Exception.Message)"
        if ($wasOpen -and -not $elevated -and -not (Steam-Running)) { Start-Process (Join-Path $dir 'steam.exe') }
        return
    }
    # the desktop shortcut opens the game through Steam (steam://rungameid/), so the overlay and the time count too
    $gameId = ([uint64]$appid -shl 32) -bor [uint64]33554432
    if (Ask "$steamName is in your Steam library. Create a shortcut on the desktop too?") {
        $desk = [Environment]::GetFolderPath('Desktop')
        $url = "[InternetShortcut]`r`nURL=steam://rungameid/$gameId`r`nIconIndex=0`r`nIconFile=$ico`r`n"
        [IO.File]::WriteAllText((Join-Path $desk "$steamName.url"), $url, [Text.Encoding]::ASCII)
    }
    # started again here only by the launcher's own window: the administrator's leaves that to the window that asked for it
    if (-not $elevated) { Start-Process (Join-Path $dir 'steam.exe'); $script:steamHas = $true; Queue-Render }
    Say "Done: $steamName is in your Steam library, Big Picture included. It starts the game with the settings saved here."
}
function Steam-Has {
    $dir = Steam-Dir; if (-not $dir) { return $false }
    $acc = Steam-Account $dir; if (-not $acc) { return $false }
    $f = Join-Path $dir "userdata\$acc\config\shortcuts.vdf"
    (Test-Path $f) -and ([IO.File]::ReadAllText($f, [Text.Encoding]::UTF8).Contains($steamName))
}
function Show-Play {
    $c = $ui.Content
    $found = Game-Found
    # the head: what a start would run with
    $up = if ((Real 'settings:upscaler') -eq 'off') { Tr 'the game''s own upscaler' } else { ((Real 'settings:upscaler') -replace '^default$', 'auto').ToUpper() + ' ' + (Show-Name $rowsById['settings:upscaler_mode'] (Real 'settings:upscaler_mode')) }
    $fg = if ((Real 'settings:frame_generation') -eq 'off') { Tr 'no frame generation' } else { (Tr 'frame generation') + ' ' + (Real 'settings:frame_generation') }
    $lineText = @($(if ($values['state:console'] -eq 's') { 'Series S' } else { 'Series X' }), (Show-Name $rowsById['settings:resolution'] (Real 'settings:resolution')), $up, (Tr "cap $(Real 'settings:frame_rate') fps"), $fg) -join $dot
    $left = New-Object Windows.Controls.StackPanel
    [void]$left.Children.Add((Text $(if ($found) { 'Ready' } else { 'Choose the game''s folder' }) 26 $null 'SemiBold'))
    [void]$left.Children.Add((Text $lineText 14 $muted))
    $go = Btn 'Play' $null { Start-Game }; $go.Background = $accent; $go.BorderBrush = $accent; $go.Foreground = Brush '#101214'; $go.FontWeight = 'SemiBold'; $go.FontSize = 17; $go.MinHeight = 52; $go.Padding = '48,0'
    # beside Play: the game into the Steam library (Big Picture), or again when it is there already
    if ($null -eq $script:steamHas) { $script:steamHas = try { Steam-Has } catch { $false } }
    $heads = New-Object Windows.Controls.StackPanel; $heads.Orientation = 'Horizontal'
    if ($found -and (Steam-Dir)) {
        $st = Btn $(if ($script:steamHas) { 'Update in Steam' } else { 'Add to Steam' }) $null { Add-ToSteam }
        $st.MinHeight = 52; $st.Margin = '0,0,12,0'; $st.VerticalAlignment = 'Center'; [void]$heads.Children.Add($st)
    }
    [void]$heads.Children.Add($go)
    $headRow = Frame-Row $left $heads '0,22,0,18'; $headRow.BorderThickness = 0; [void]$c.Children.Add($headRow)
    if (-not $found -or $script:showFirst) {
        # the first start, three steps
        [void]$c.Children.Add((Heading 'First start'))
        $grid = New-Object Windows.Controls.Primitives.UniformGrid; $grid.Columns = 3
        $rec = if ($vram -and $vram -lt 12) { 'Series S' } else { 'Series X' }
        $steps = @(
            @('1 of 3', 'Where is the game?', 'Pick the folder that holds the game''s files. Nothing in it is changed.', 'Choose the folder', 'dir'),
            @('2 of 3', 'Settings for this PC', "$gpu$(if ($vram) { " with $vram GB" }): $rec and the recommended options of the pages at the left. You can change all of it later.", 'Take these', 'rec'),
            @('3 of 3', 'Build the shaders', 'About 20 minutes, once per version: now, with a progress bar, or at the first start of the game.', 'Build now', 'build'))
        $i = 0
        foreach ($st in $steps) {
            $card = New-Object Windows.Controls.Border
            $card.Background = Brush '#16191C'; $card.BorderBrush = $(if (($i -eq 0 -and -not $found) -or ($i -eq 1 -and $found)) { $ink } else { Brush '#2B2F35' }); $card.BorderThickness = 1; $card.CornerRadius = 6; $card.Padding = 16
            $card.Margin = "$(if ($i) { 8 } else { 0 }),0,$(if ($i -lt 2) { 8 } else { 0 }),0"
            $sp = New-Object Windows.Controls.DockPanel
            $b = Btn $st[3] $st[4] { param($s, $e) switch ($s.Tag) { 'dir' { Pick-GameDir } 'rec' { Take-Recommended } 'build' { Start-Prepare } } }
            $b.Margin = '0,12,0,0'; [Windows.Controls.DockPanel]::SetDock($b, 'Bottom'); [void]$sp.Children.Add($b)
            $in = New-Object Windows.Controls.StackPanel
            [void]$in.Children.Add((Mono $st[0] 12 $dim)); $h = Text $st[1] 16 $null 'SemiBold'; $h.Margin = '0,6,0,6'; [void]$in.Children.Add($h); [void]$in.Children.Add((Text $st[2] 13 $muted))
            [void]$sp.Children.Add($in); $card.Child = $sp; [void]$grid.Children.Add($card); $i++
        }
        [void]$c.Children.Add($grid)
    }
    [void]$c.Children.Add((Heading 'This PC'))
    if ($memoryShort) {
        $ms = New-Object Windows.Controls.StackPanel
        [void]$ms.Children.Add((Text "RAM plus page file: $commitGb GB, with a page file of a fixed size. That is too little." 14 (Brush '#E0A040')))
        $h = Text 'The game needs about 25 GB beside everything else that runs. When Windows runs out, the game crashes after some minutes or loads its textures late. Let Windows size the page file: in the window the button opens, Advanced, Virtual memory, Change, tick "Automatically manage paging file size for all drives", then restart Windows.' 13 $muted
        $h.Margin = '0,6,0,0'; $h.MaxWidth = 600; $h.HorizontalAlignment = 'Left'; [void]$ms.Children.Add($h)
        [void]$c.Children.Add((Info-Row 'Windows memory' $ms (Btn 'Open the setting' $null { try { Start-Process 'SystemPropertiesPerformance.exe' } catch { } })))
    } elseif ($memoryLow) {
        $ms = New-Object Windows.Controls.StackPanel
        [void]$ms.Children.Add((Text "RAM plus page file: $commitGb GB. The game needs about 40 GB with everything else that runs." 14 (Brush '#E0A040')))
        $h = Text 'Windows sizes the page file, but its drive has little room left, so the limit stays low and the game can crash a few seconds into the world. Add a page file on another drive (Maintenance, Windows memory), or close programs that hold memory.' 13 $muted
        $h.Margin = '0,6,0,0'; $h.MaxWidth = 600; $h.HorizontalAlignment = 'Left'; [void]$ms.Children.Add($h)
        [void]$c.Children.Add((Info-Row 'Windows memory' $ms (Btn 'Add a page file' $null { Run-Tool 'pagefile' })))
    }
    $gs = New-Object Windows.Controls.StackPanel
    [void]$gs.Children.Add((Text $(if ($found) { 'Found' } else { 'Not chosen yet: pick the folder with game_scarlett_master.exe' })))
    if (Game-Dir) { $p = Mono (Game-Dir); $p.Margin = '0,2,0,0'; [void]$gs.Children.Add($p) }
    [void]$c.Children.Add((Info-Row 'Game files' $gs (Btn 'Browse' $null { Pick-GameDir })))
    $cs = New-Object Windows.Controls.StackPanel
    [void]$cs.Children.Add((Text $gpu))
    $l1 = @(); if ($vram) { $l1 += (Tr "$vram GB video memory") }; if ($driver) { $l1 += (Tr "driver $driver") }
    if ($l1.Count) { $d = Mono ($l1 -join $dot); $d.Margin = '0,2,0,0'; [void]$cs.Children.Add($d) }
    if ($cpu) { $d = Mono ("$($cpu.Name.Trim())$($dot)$(Tr "$($cpu.NumberOfLogicalProcessors) threads")$(if ($ram) { "$($dot)$(Tr "$ram GB memory")" })"); $d.Margin = '0,2,0,0'; [void]$cs.Children.Add($d) }
    [void]$c.Children.Add((Info-Row 'Graphics card' $cs))
    $cw = New-Object Windows.Controls.StackPanel
    $seg = Segs @(@('x', 'Series X'), @('s', 'Series S')) $values['state:console'] { param($s, $e) Set-Value 'state:console' $s.Tag }
    $seg.Margin = '-4,0,0,0'; [void]$cw.Children.Add($seg)
    $h = Text 'Which console larp acts as. Series X: best picture, cards with 12 GB or more. Series S: lower detail, cards with 8 to 10 GB.' 13 $muted
    $h.Margin = '0,8,0,0'; $h.MaxWidth = 600; $h.HorizontalAlignment = 'Left'; [void]$cw.Children.Add($h)
    [void]$c.Children.Add((Info-Row 'Console profile' $cw))
    # the picture presets: several options at once, saved with the others (Save or Play)
    $pw = New-Object Windows.Controls.StackPanel
    $pseg = Segs @(@('performance', 'Performance'), @('balanced', 'Balanced'), @('quality', 'Quality'), @('smooth', 'Smooth lines')) (Preset-Now) { param($s, $e) if ($s.Tag -ne (Preset-Now)) { Take-Preset $s.Tag } }
    $pseg.Margin = '-4,0,0,0'; [void]$pw.Children.Add($pseg)
    $pnow = Preset-Now
    $pabout = switch ($pnow) {
        'performance' { 'Most frames: FSR balanced, a little sharpening, 8x texture filtering. Thin lines far away flicker the most.' }
        'balanced' { 'FSR quality with FSR 3.1 and 16x texture filtering: the frame rate of FSR 4 balanced with a steadier picture.' }
        'quality' { 'FSR 4 on quality and 16x texture filtering: the best reconstruction of fine detail, some 2 ms a frame more on cards without FSR 4 hardware.' }
        'smooth' { 'Renders at full size and lets FSR 3.1 only smooth the edges: wires and fences stay whole far away. About 10 % fewer frames than Balanced.' }
        default { 'Set by hand. A preset sets the upscaler, its mode and sharpening, the game''s anti-aliasing and texture filtering at once.' }
    }
    $h = Text $pabout 13 $muted
    $h.Margin = '0,8,0,0'; $h.MaxWidth = 600; $h.HorizontalAlignment = 'Left'; [void]$pw.Children.Add($h)
    [void]$c.Children.Add((Info-Row 'Picture preset' $pw))
    # the shaders
    $st = Prepare-State; $running = [bool]$script:preparing
    $sw = New-Object Windows.Controls.StackPanel
    $share = if ($st.total) { $st.done / $st.total } else { $st.read / 100 }
    $pct = [int][math]::Floor(100 * $share)
    $stateText = if ($running) { if ($st.total) { "Step 2 of 2, building: $pct % ($('{0:N0}' -f $st.done) of $('{0:N0}' -f $st.total) programs)" } else { "Step 1 of 2, reading the game's shaders: $pct %" } }
                 elseif ($st.total -and $st.done -ge $st.total) { "Built ahead on $($st.when.ToString('d MMM, HH:mm', $shownCulture))" }
                 elseif ($st.total) { "Stopped at $('{0:N0}' -f $st.done) of $('{0:N0}' -f $st.total) programs" }
                 else { 'Built at the first start of each version' }
    [void]$sw.Children.Add((Text $stateText))
    $about = Text "The game needs its shaders built once per version: about 20 minutes on a mid-range card. Build them here now, or let the first start do it.$(if ($script:sizeText) { " The cache holds $($script:sizeText)." })" 13 $muted
    $about.Margin = '0,4,0,0'; $about.MaxWidth = 600; $about.HorizontalAlignment = 'Left'; [void]$sw.Children.Add($about)
    if ($running) {
        $bar = New-Object Windows.Controls.Border; $bar.Height = 6; $bar.Width = 420; $bar.HorizontalAlignment = 'Left'; $bar.CornerRadius = 3; $bar.Background = Brush '#1C1F23'; $bar.Margin = '0,10,0,0'
        $fill = New-Object Windows.Controls.Border; $fill.Height = 6; $fill.CornerRadius = 3; $fill.Background = $accent; $fill.HorizontalAlignment = 'Left'; $fill.Width = [math]::Max(0, [math]::Min(420, 420 * $share))
        $bar.Child = $fill; [void]$sw.Children.Add($bar)
    }
    $build = Btn $(if ($running) { 'Stop' } elseif ($st.total -and $st.done -ge $st.total) { 'Build again' } else { 'Build shaders now' }) $null { if ($script:preparing) { Stop-Prepare } else { Start-Prepare } }
    $build.IsEnabled = $launchKnows
    [void]$c.Children.Add((Info-Row 'Shaders' $sw $build))
    $mine = $data.tabs | Where-Object { $_.hidden -and $_.name -eq 'Play' } | Select-Object -First 1
    if ($mine) { foreach ($s in $mine.sections) { foreach ($r in $s.rows) { if (For-Card $r) { [void]$c.Children.Add((New-Row $r '' $s)) } } } }
    if ($found) { [void]$c.Children.Add((Plain-Row 'The three steps of a first start' 'What the launcher shows while no game folder is chosen: the folder, settings for this PC, the shaders.' (Btn $(if ($script:showFirst) { 'Hide' } else { 'Show' }) $null { $script:showFirst = -not $script:showFirst; Render $true }))) }
}
function Start-Prepare {
    if (-not (Game-Found)) { Say 'Choose the game''s folder first.'; return }
    if (Get-Process larp -ErrorAction SilentlyContinue) { Say 'The game is running: close it first.'; return }
    Save-All
    if (Test-Path $prepareLog) { Remove-Item $prepareLog -Force -ErrorAction SilentlyContinue }
    $script:preparing = Start-Launch @('-PrepareShaders')
    Queue-Render
}
function Stop-Prepare {
    if (-not (Ask 'Stop building? What is built so far is kept.')) { return }
    Get-Process larp -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill() } catch { } }
    $script:preparing = $null; Queue-Render
}
# what the first start offers for this PC: the console by the card's memory, and each option's recommended value
function Take-Recommended {
    if ($vram) { $values['state:console'] = $(if ($vram -lt 12) { 's' } else { 'x' }) }
    foreach ($id in @($rowsById.Keys)) { $r = $rowsById[$id]; if ($r.rec -and (For-Card $r)) { $values[$id] = [string]$r.rec } }
    # the list of changes is not opened here: the three steps stay in view, and the footer says how many there are
    Update-Status; Queue-Render
}

# --- the benchmark page ---
function Stamp-File([string]$t) { $t.Replace(' ', '_').Replace(':', '-') }
function Read-Runs {
    $csv = Join-Path $benchDir 'results.csv'; $runs = @()
    if (Test-Path $csv) {
        foreach ($l in (@(Get-Content $csv) | Select-Object -Skip 1 | Select-Object -Last 12)) {
            $f = $l -split ','
            if ($f.Count -lt 6) { continue }
            $inv = [Globalization.CultureInfo]::InvariantCulture
            $run = @{ t = $f[0]; sec = [double]::Parse($f[1], $inv); frames = [int][double]::Parse($f[2], $inv); avg = [double]::Parse($f[3], $inv); low1 = [double]::Parse($f[4], $inv); low01 = [double]::Parse($f[5], $inv); route = $(if ($f.Count -gt 10) { $f[10] } else { '' }); curve = $null; worst = $null; set = $null }
            $cf = Join-Path $benchDir "curves\$(Stamp-File $f[0]).csv"
            if (Test-Path $cf) { $rows = @(@(Get-Content $cf) | Select-Object -Skip 1 | ForEach-Object { , ($_ -split ',') } | Where-Object { $_.Count -eq 3 }); $run.curve = @($rows | ForEach-Object { [int]$_[1] }); $run.worst = @($rows | ForEach-Object { [double]::Parse($_[2], $inv) }) }
            $sf = Join-Path $benchDir "settings\$(Stamp-File $f[0]).ini"
            if (Test-Path $sf) { $part = ''; $run.set = @{ settings = @(); switches = @() }; foreach ($x in Get-Content $sf) { if ($x.StartsWith('[')) { $part = $x.Trim('[', ']') } elseif ($x -match '^(.+?) = (.*)$' -and -not $x.StartsWith(';') -and $run.set.ContainsKey($part)) { $run.set[$part] += , @($Matches[1], $Matches[2]) } } }
            $runs += $run
        }
    }
    , $runs
}
function Read-Routes {
    $routes = @()
    foreach ($folder in $benchDir, $givenDir) {
        if (-not (Test-Path $folder)) { continue }
        foreach ($f in Get-ChildItem $folder -Filter 'route-*.txt') {
            if ($f.Name -notmatch '^route-(\d+)\.txt$') { continue }
            $n = [int]$Matches[1]; if (@($routes | Where-Object { $_.n -eq $n }).Count) { continue }
            $lines = @(Get-Content $f.FullName)
            $end = @($lines | Where-Object { $_ -match '^end (\d+)' } | Select-Object -Last 1)
            $name = @($lines | Where-Object { $_ -match '^#\s*name:\s*(.*)$' } | Select-Object -Last 1)
            $routes += @{ n = $n; file = $f.FullName; given = ($folder -eq $givenDir); sec = $(if ($end.Count -and $end[0] -match '^end (\d+)') { [double]$Matches[1] / 1e6 } else { 0 }); name = $(if ($name.Count -and $name[0] -match '^#\s*name:\s*(.*)$') { $Matches[1].Trim() } else { '' }) }
        }
    }
    , @($routes | Sort-Object { $_.n })
}
function Route-Name($r) { if ($r.name) { $r.name } else { "Route $($r.n)" } }
# a route's name is a line "# name: ..." of its file (the game passes over "#" lines), so it travels with an export
function Rename-Route($r, [string]$name) {
    $lines = [System.Collections.Generic.List[string]]::new(); $lines.AddRange([string[]]@(Get-Content $r.file))
    for ($i = $lines.Count - 1; $i -ge 0; $i--) { if ($lines[$i] -match '^#\s*name:') { $lines.RemoveAt($i) } }
    if ($name.Trim()) { $lines.Insert([math]::Min(1, $lines.Count), "# name: $($name.Trim())") }
    # a route given with the package is left as it came: its copy in the data folder gets the name
    $to = $r.file; if ($r.given) { New-Item -ItemType Directory -Force $benchDir | Out-Null; $to = Join-Path $benchDir (Split-Path -Leaf $r.file) }
    [IO.File]::WriteAllLines($to, [string[]]$lines, $utf8)
}
function Start-Bench([int]$route) {
    if (-not $launchKnows) { Say 'This package''s start script cannot start a benchmark by itself yet.'; return }
    $a = @('-BenchRuns', "$($script:benchRuns)"); if ($route -gt 0) { $a += @('-BenchRoute', "$route") }; if ($script:benchFixed) { $a += '-BenchFixed' }
    Start-Game $a 'Benchmark'
}
$series = @('#338CED', '#00B894')
function Draw-Chart($canvas) {
    $runs = @($canvas.Tag); $canvas.Children.Clear()
    $cw = $canvas.ActualWidth; $ch = $canvas.Height
    if ($cw -lt 200 -or -not $runs.Count) { return }
    $mL = 34; $mR = $(if ($runs.Count -eq 1) { 92 } else { 14 }); $mT = 10; $mB = 26
    $n = ($runs | ForEach-Object { $_.curve.Count } | Measure-Object -Maximum).Maximum
    $top = [math]::Max(20, [math]::Ceiling((($runs | ForEach-Object { $_.curve } | Measure-Object -Maximum).Maximum) / 10) * 10)
    $script:chart = @{ canvas = $canvas; runs = $runs; n = $n; L = $mL; R = $mR; T = $mT; B = $mB; W = $cw; H = $ch; top = $top }
    $x = { param($sec) $mL + ($cw - $mL - $mR) * ($sec - 1) / [math]::Max(1, $n - 1) }; $y = { param($f) $mT + ($ch - $mT - $mB) * (1 - $f / $top) }
    $addLine = { param($x1, $y1, $x2, $y2, $color, $dash) $l = New-Object Windows.Shapes.Line; $l.X1 = $x1; $l.Y1 = $y1; $l.X2 = $x2; $l.Y2 = $y2; $l.Stroke = (Brush $color); $l.StrokeThickness = 1; if ($dash) { $l.StrokeDashArray = New-Object Windows.Media.DoubleCollection (, [double[]]@(4, 4)) }; [void]$canvas.Children.Add($l); $l }
    $addText = { param($s, $px, $py, $anchor, $color) $t = Text ([string]$s) 11 $color; $t.TextWrapping = 'NoWrap'; $t.Measure((New-Object Windows.Size 400, 40)); $w = $t.DesiredSize.Width
        [Windows.Controls.Canvas]::SetLeft($t, $(if ($anchor -eq 'end') { $px - $w } elseif ($anchor -eq 'middle') { $px - $w / 2 } else { $px })); [Windows.Controls.Canvas]::SetTop($t, $py); [void]$canvas.Children.Add($t) }
    for ($f = 0; $f -le $top; $f += $(if ($top -gt 60) { 20 } else { 10 })) { [void](& $addLine $mL (& $y $f) ($cw - $mR) (& $y $f) '#23262B' $false); & $addText $f ($mL - 8) ((& $y $f) - 8) 'end' $dim }
    for ($sec = 10; $sec -le $n; $sec += 10) { & $addText "$sec s" (& $x $sec) ($ch - 20) 'middle' $dim }
    & $addText (Tr 'start') $mL ($ch - 20) 'start' $dim
    $i = 0
    foreach ($r in $runs) {
        $pl = New-Object Windows.Shapes.Polyline; $pl.Stroke = (Brush $series[$i]); $pl.StrokeThickness = 2; $pl.StrokeLineJoin = 'Round'
        for ($j = 0; $j -lt $r.curve.Count; $j++) { [void]$pl.Points.Add((New-Object Windows.Point (& $x ($j + 1)), (& $y $r.curve[$j]))) }
        [void]$canvas.Children.Add($pl); $i++
    }
    if ($runs.Count -eq 1) { [void](& $addLine $mL (& $y $runs[0].avg) ($cw - $mR) (& $y $runs[0].avg) '#8B9097' $true); & $addText ('average {0:N1}' -f $runs[0].avg) ($cw - $mR + 8) ((& $y $runs[0].avg) - 8) 'start' $muted }
    # under the pointer: the second, each run's frames in it and its longest frame
    $cross = & $addLine 0 $mT 0 ($ch - $mB) '#6B7078' $false; $cross.Visibility = 'Hidden'
    $tip = New-Object Windows.Controls.Border; $tip.Background = Brush '#16191C'; $tip.BorderBrush = Brush '#2B2F35'; $tip.BorderThickness = 1; $tip.CornerRadius = 6; $tip.Padding = '10,8'; $tip.Visibility = 'Hidden'; $tip.IsHitTestVisible = $false
    $tip.Child = New-Object Windows.Controls.StackPanel; [void]$canvas.Children.Add($tip); [Windows.Controls.Canvas]::SetTop($tip, 8)
    $script:chart.cross = $cross; $script:chart.tip = $tip
}
function Chart-Move($e) {
    $c = $script:chart; if (-not $c -or -not $c.cross) { return }
    $px = $e.GetPosition($c.canvas).X
    $sec = [int][math]::Min($c.n, [math]::Max(1, [math]::Round(1 + ($px - $c.L) / ($c.W - $c.L - $c.R) * ($c.n - 1))))
    $at = $c.L + ($c.W - $c.L - $c.R) * ($sec - 1) / [math]::Max(1, $c.n - 1)
    $c.cross.X1 = $at; $c.cross.X2 = $at; $c.cross.Visibility = 'Visible'
    $sp = $c.tip.Child; $sp.Children.Clear(); [void]$sp.Children.Add((Text "second $sec" 12 $ink 'Medium'))
    $i = 0
    foreach ($r in $c.runs) { if ($sec -le $r.curve.Count) { $t = Text "$($r.curve[$sec - 1]) fps$($dot)$(Tr "longest frame $([math]::Round($r.worst[$sec - 1])) ms")" 12 (Brush $series[$i]); $t.TextWrapping = 'NoWrap'; [void]$sp.Children.Add($t) }; $i++ }
    $c.tip.Visibility = 'Visible'; $c.tip.Measure((New-Object Windows.Size 600, 200))
    [Windows.Controls.Canvas]::SetLeft($c.tip, $(if ($at -lt $c.W / 2) { $at + 12 } else { $at - 12 - $c.tip.DesiredSize.Width }))
}
function Load-Run($run) {
    foreach ($pair in $run.set.settings) {
        $id = "settings:$($pair[0])"; $r = $rowsById[$id]; if (-not $r) { continue }
        $v = [string]$pair[1] -replace ' \(environment\)$', ''
        $has = @($r.c) -contains 'default'
        if ($v.StartsWith('title')) { $v = 'default' } elseif ($v.StartsWith('default (')) { $v = $(if ($has) { 'default' } elseif ($r.dflt) { [string]$r.dflt } else { $values[$id] }) }
        if ($v -eq 'default' -and -not $has -and -not $r.free) { $v = $(if ($r.dflt) { [string]$r.dflt } else { $values[$id] }) }
        if ($r.free -or @($r.c) -contains $v) { $values[$id] = $v }
    }
    if ((Changed-Ids).Count) { $script:showChanges = $true; Queue-Render } else { Say 'The launcher''s options are already those of this run.' }
    Update-Status; Queue-Render
}
function Key-Values($pairs) {
    $w = New-Object Windows.Controls.WrapPanel
    if (-not @($pairs).Count) { [void]$w.Children.Add((Mono 'none')); return $w }
    foreach ($p in $pairs) {
        $d = New-Object Windows.Controls.DockPanel; $d.Width = 250; $d.Margin = '0,0,28,0'
        $b = New-Object Windows.Controls.Border; $b.BorderBrush = $line; $b.BorderThickness = '0,0,0,1'; $b.Padding = '0,4'
        $v = Mono ([string]$p[1]) 12 $ink; $v.TextWrapping = 'NoWrap'; [Windows.Controls.DockPanel]::SetDock($v, 'Right'); [void]$d.Children.Add($v)
        $k = Mono ([string]$p[0]); $k.TextWrapping = 'NoWrap'; $k.TextTrimming = 'CharacterEllipsis'; $k.Margin = '0,0,12,0'; [void]$d.Children.Add($k)
        $b.Child = $d; [void]$w.Children.Add($b)
    }
    $w
}
function Show-Bench {
    $c = $ui.Content; $runs = Read-Runs; $routes = Read-Routes
    [void]$c.Children.Add((Heading 'Run'))
    [void]$c.Children.Add((Plain-Row 'Camera ride' 'Starts the game. Once you are in the world (Enter at the title screen), the rides start by themselves, with weather and time of day fixed; every frame is measured, and the game closes after the last ride. Nothing else should run meanwhile.' (Btn 'Start benchmark' 0 { param($s, $e) Start-Bench 0 } -Light)))
    [void]$c.Children.Add((Plain-Row 'Runs' 'Rides in a row. Three give a steadier average than one.' (Segs @(@(1, '1'), @(3, '3'), @(5, '5')) "$($script:benchRuns)" { param($s, $e) $script:benchRuns = [int]$s.Tag })))
    [void]$c.Children.Add((Plain-Row 'Settings for the run' 'Yours, or fixed ones to compare PCs and builds: 1920x1080, FSR native, 60 fps cap, no frame generation, full textures. Your own settings stay as they are.' (Segs @(@('mine', 'mine'), @('fixed', 'fixed for comparing')) $(if ($script:benchFixed) { 'fixed' } else { 'mine' }) { param($s, $e) $script:benchFixed = ($s.Tag -eq 'fixed') })))
    [void]$c.Children.Add((Heading 'Routes'))
    foreach ($r in $routes) {
        $left = New-Object Windows.Controls.StackPanel
        if ($script:renaming -eq $r.n) {
            $box = New-Object Windows.Controls.TextBox; $box.Style = $win.Resources['Box']; $box.Width = 300; $box.HorizontalAlignment = 'Left'; $box.Text = $r.name; $box.MaxLength = 40; $box.Tag = $r
            $box.Add_KeyDown({ param($s, $e) if ($e.Key -eq 'Return') { Rename-Route $s.Tag $s.Text; $script:renaming = 0; Queue-Render } elseif ($e.Key -eq 'Escape') { $script:renaming = 0; Queue-Render } })
            $box.Add_LostFocus({ param($s, $e) if ($script:renaming -eq $s.Tag.n) { Rename-Route $s.Tag $s.Text; $script:renaming = 0; Queue-Render } })
            $box.Add_Loaded({ param($s, $e) [void]$s.Focus(); $s.SelectAll() })
            [void]$left.Children.Add($box)
        } else { [void]$left.Children.Add((Text (Route-Name $r) 14 $null 'Medium')) }
        $a = Text "$(if ($r.name) { "$(Tr "Route $($r.n)")$($dot)" })$(Tr "$([math]::Round($r.sec)) seconds")" 13 $muted; $a.Margin = '0,2,0,0'; [void]$left.Children.Add($a)
        $bs = New-Object Windows.Controls.StackPanel; $bs.Orientation = 'Horizontal'
        [void]$bs.Children.Add((Btn 'Start' $r.n { param($s, $e) Start-Bench ([int]$s.Tag) } -Light))
        $b = Btn 'Rename' $r.n { param($s, $e) $script:renaming = [int]$s.Tag; Queue-Render }; $b.Margin = '4,0,0,0'; [void]$bs.Children.Add($b)
        $b = Btn 'Export' $r { param($s, $e)
            $dlg = New-Object System.Windows.Forms.SaveFileDialog; $dlg.Filter = (Tr 'larp benchmark route') + ' (*.txt)|*.txt'
            $dlg.FileName = (((Route-Name $s.Tag) -replace '[^A-Za-z0-9 _\-]', '').Trim() -replace ' +', '-').ToLowerInvariant() + '.txt'
            if ($dlg.ShowDialog() -eq 'OK') { Copy-Item -LiteralPath $s.Tag.file -Destination $dlg.FileName -Force } }
        $b.Margin = '4,0,0,0'; [void]$bs.Children.Add($b)
        [void]$c.Children.Add((Frame-Row $left $bs))
    }
    [void]$c.Children.Add((Plain-Row 'Add a route' 'Record your own in the game (F10, Benchmark, Record a new route; F11 ends it), or import a route file somebody gave you. There is no limit; a new route never replaces one that is there. A route''s name is kept in its file, so it goes along when you export it.' (Btn 'Import a route' $null {
        $dlg = New-Object System.Windows.Forms.OpenFileDialog; $dlg.Filter = (Tr 'larp benchmark route') + ' (*.txt)|*.txt'
        if ($dlg.ShowDialog() -ne 'OK') { return }
        $first = @(Get-Content -LiteralPath $dlg.FileName -TotalCount 1)
        if (-not ($first.Count -and $first[0] -match '^larp-benchmark-route \d+')) { Say 'That file is not a larp benchmark route.'; return }
        New-Item -ItemType Directory -Force $benchDir | Out-Null
        $next = 1 + ((Read-Routes | ForEach-Object { $_.n } | Measure-Object -Maximum).Maximum -as [int])
        Copy-Item -LiteralPath $dlg.FileName -Destination (Join-Path $benchDir "route-$next.txt"); Queue-Render })))
    if (-not $runs.Count) { $t = Text 'No run yet. Start a benchmark and its result is shown here.' 14 $muted; $t.Margin = '0,24,0,0'; [void]$c.Children.Add($t); return }
    # the last result: the runs of the newest start (those within three minutes of each other)
    [void]$c.Children.Add((Heading 'Last result'))
    $newest = @($runs); [array]::Reverse($newest); $group = @()
    foreach ($r in $newest) { if ($group.Count -and [math]::Abs(([datetime]$group[-1].t - [datetime]$r.t).TotalSeconds) -gt 180) { break }; $group += $r }
    $big = New-Object Windows.Controls.StackPanel; $big.Orientation = 'Horizontal'; $big.Margin = '0,6,0,10'
    foreach ($p in @(@(('{0:N1}' -f ($group | ForEach-Object { $_.avg } | Measure-Object -Average).Average), 'fps average'), @(('{0:N1}' -f ($group | ForEach-Object { $_.low1 } | Measure-Object -Average).Average), '1 % low'), @(('{0:N1}' -f ($group | ForEach-Object { $_.low01 } | Measure-Object -Average).Average), '0.1 % low'), @("$($group.Count)", $(if ($group.Count -eq 1) { 'run' } else { 'runs' })))) {
        $sp = New-Object Windows.Controls.StackPanel; $sp.Margin = '0,0,40,0'; [void]$sp.Children.Add((Mono $p[0] 32 $ink)); [void]$sp.Children.Add((Mono $p[1])); [void]$big.Children.Add($sp)
    }
    [void]$c.Children.Add($big)
    # the frame rate over the ride: the newest run, or the one or two picked below
    [void]$c.Children.Add((Heading 'Frame rate over the ride'))
    $shown = if ($script:drawn.Count) { @($runs | Where-Object { $script:drawn -contains $_.t -and $_.curve }) } else { @($newest | Where-Object { $_.curve } | Select-Object -First 1) }
    if ($shown.Count) {
        $legend = New-Object Windows.Controls.WrapPanel; $legend.Margin = '0,0,0,8'; $i = 0
        foreach ($r in $shown) {
            $sw = New-Object Windows.Controls.Border; $sw.Width = 16; $sw.Height = 2; $sw.Background = Brush $series[$i]; $sw.VerticalAlignment = 'Center'; $sw.Margin = '0,0,8,0'
            $t = Text ("$($r.t.Substring(5, 11)) UTC$($dot)" + (Tr ('{0:N1} fps average' -f $r.avg)) + $dot + (Tr ('1 % low {0:N1}' -f $r.low1))) 13 $muted; $t.Margin = '0,0,24,0'
            [void]$legend.Children.Add($sw); [void]$legend.Children.Add($t); $i++
        }
        [void]$c.Children.Add($legend)
        $canvas = New-Object Windows.Controls.Canvas; $canvas.Height = 230; $canvas.Background = [Windows.Media.Brushes]::Transparent; $canvas.Tag = $shown; $canvas.ClipToBounds = $true
        $canvas.Add_SizeChanged({ param($s, $e) Draw-Chart $s }); $canvas.Add_MouseMove({ param($s, $e) Chart-Move $e })
        $canvas.Add_MouseLeave({ if ($script:chart -and $script:chart.cross) { $script:chart.cross.Visibility = 'Hidden'; $script:chart.tip.Visibility = 'Hidden' } })
        [void]$c.Children.Add($canvas)
    } else { [void]$c.Children.Add((Text 'No run has its curve yet: the game writes one from this version on. Start a benchmark and its frame rate is drawn here second by second.' 13 $muted)) }
    $cmp = 'The newest run is drawn. "Draw" on a run below draws that one; two of them are compared. Runs of older versions have their numbers only.'
    if ($shown.Count -eq 2 -and $script:drawn.Count) {
        $a = $shown[0]; $b = $shown[1]; $d = $b.avg - $a.avg
        $cmp = ('The later run is {0:+0.0;-0.0} fps ({1:+0;-0} %) against the earlier one; 1 % low {2:N1} -> {3:N1}.' -f $d, (100 * $d / $a.avg), $a.low1, $b.low1)
        if ($a.set -and $b.set) {
            $xa = @{}; $xb = @{}; foreach ($p in @($a.set.settings) + @($a.set.switches)) { $xa[$p[0]] = $p[1] }; foreach ($p in @($b.set.settings) + @($b.set.switches)) { $xb[$p[0]] = $p[1] }
            $diff = @(@($xa.Keys) + @($xb.Keys) | Sort-Object -Unique | Where-Object { $xa[$_] -ne $xb[$_] } | ForEach-Object { "$($_ -replace '^LARP_', ''): $(if ($xa[$_]) { $xa[$_] } else { Tr 'not set' }) -> $(if ($xb[$_]) { $xb[$_] } else { Tr 'not set' })" })
            $cmp += $(if ($diff.Count) { " Set differently: $($diff -join ', ')." } else { ' Both were measured with the same settings.' })
        }
    } elseif ($script:drawn.Count -eq 1) { $cmp = 'One run drawn: pick a second one to compare.' }
    $ct = Text $cmp 13 $muted; $ct.Margin = '0,10,0,0'; [void]$c.Children.Add($ct)
    # the runs
    [void]$c.Children.Add((Heading 'Runs'))
    $widths = @(-1, 110, 90, 90, 80, 150, 190)
    $mk = { param($cells, $isHead)
        $g = New-Object Windows.Controls.Grid
        foreach ($w in $widths) { $cd = New-Object Windows.Controls.ColumnDefinition; $cd.Width = $(if ($w -lt 0) { New-Object Windows.GridLength 1, 'Star' } else { New-Object Windows.GridLength $w }); [void]$g.ColumnDefinitions.Add($cd) }
        for ($i = 0; $i -lt $cells.Count; $i++) {
            $x = $cells[$i]; if ($x -is [string]) { $x = $(if ($isHead) { Text (Tr $x).ToUpperInvariant() 12 $dim 'Medium' } elseif ($i -eq 1) { Mono $x 15 $ink } else { Text $x 14 $(if ($i -eq 0) { $muted } else { $ink }) }) }
            if ($i -gt 0) { $x.HorizontalAlignment = 'Right' }; $x.VerticalAlignment = 'Center'; [Windows.Controls.Grid]::SetColumn($x, $i); [void]$g.Children.Add($x)
        }
        $b = New-Object Windows.Controls.Border; $b.BorderBrush = $line; $b.BorderThickness = '0,0,0,1'; $b.Padding = '0,8'; $b.Child = $g; $b }
    [void]$c.Children.Add((& $mk @('When', 'Average fps', '1 % low', '0.1 % low', 'Frames', 'Route', '') $true))
    foreach ($r in $newest) {
        $route = if (-not $r.route) { '-' } elseif ($r.route -eq 'all') { if ($routes.Count -eq 1) { Route-Name $routes[0] } else { 'all routes' } } else { $m = @($routes | Where-Object { "$($_.n)" -eq $r.route }); if ($m.Count) { Route-Name $m[0] } else { "route $($r.route)" } }
        $act = New-Object Windows.Controls.StackPanel; $act.Orientation = 'Horizontal'
        if ($r.curve) { [void]$act.Children.Add((Btn $(if ($script:drawn -contains $r.t) { 'Drawn' } else { 'Draw' }) $r.t { param($s, $e) $script:drawn = $(if ($script:drawn -contains $s.Tag) { @($script:drawn | Where-Object { $_ -ne $s.Tag }) } else { @(@($script:drawn) + $s.Tag | Select-Object -Last 2) }); Queue-Render } -Small)) }
        if ($r.set) { $b = Btn 'Settings' $r.t { param($s, $e) $script:opened = $(if ($script:opened -contains $s.Tag) { @($script:opened | Where-Object { $_ -ne $s.Tag }) } else { @($script:opened) + $s.Tag }); Queue-Render } -Small; $b.Margin = '4,0,0,0'; [void]$act.Children.Add($b) }
        if (-not $r.curve -and -not $r.set) { [void]$act.Children.Add((Text 'numbers only' 12 $dim)) }
        $rowEl = & $mk @("$($r.t) UTC", ('{0:N2}' -f $r.avg), ('{0:N2}' -f $r.low1), ('{0:N2}' -f $r.low01), "$($r.frames)", $route, $act) $false
        if ($script:drawn -contains $r.t) { $rowEl.Background = Brush '#1C1F23' }
        [void]$c.Children.Add($rowEl)
        if ($r.set -and $script:opened -contains $r.t) {
            # what the run was measured with: the game writes it beside the result
            $d = New-Object Windows.Controls.StackPanel; $d.Margin = '0,10,0,14'
            $head = New-Object Windows.Controls.DockPanel
            $lb = Btn 'Load these settings' $r { param($s, $e) Load-Run $s.Tag } -Small; [Windows.Controls.DockPanel]::SetDock($lb, 'Right'); [void]$head.Children.Add($lb)
            [void]$head.Children.Add((Text 'What this run was measured with. Loading puts its options into the launcher as changes: nothing is written until you save.' 13 $muted)); [void]$d.Children.Add($head)
            $mine = @($r.set.settings | Where-Object { -not ([string]$_[1]).StartsWith('title') })
            $h = Text 'Options not left to the game' 13 $ink 'Medium'; $h.Margin = '0,8,0,2'; [void]$d.Children.Add($h); [void]$d.Children.Add((Key-Values $mine))
            $h = Text 'Switches larp was started with' 13 $ink 'Medium'; $h.Margin = '0,8,0,2'; [void]$d.Children.Add($h); [void]$d.Children.Add((Key-Values @($r.set.switches | ForEach-Object { , @(($_[0] -replace '^LARP_', ''), $_[1]) })))
            $ex = New-Object Windows.Controls.Expander; $ex.Header = (Tr "All $(@($r.set.settings).Count) options"); $ex.Foreground = $ink; $ex.Margin = '0,8,0,0'; $ex.Content = (Key-Values $r.set.settings); [void]$d.Children.Add($ex)
            [void]$c.Children.Add($d)
        }
    }
}

# --- the tools of the Maintenance page ---
# Settings to keep or to share: the options of these pages, as a small text file. Display, the keys, the console,
# the game's folder and the saves are not in it; neither are the tester's switches and the cache's folder,
# which a file from somebody else should not set.
$shareTabs = 'Graphics', 'Upscaling and frames', 'All graphics options', 'Maintenance'
function Share-Ids {
    $ids = @()
    foreach ($t in $data.tabs) { if ($shareTabs -contains $t.name) { foreach ($sec in $t.sections) { foreach ($r in $sec.rows) {
        $id = Row-Id $r
        if ((For-Card $r) -and $id -notin 'launcher:advanced', 'launcher:cache_dir' -and $ids -notcontains $id) { $ids += $id }
    } } } }
    $ids
}
function Export-Profile([string]$path) {
    $lines = @("; larp-amd settings: $($shareTabs -join ', ')", "; made $(Get-Date -Format 'yyyy-MM-dd') on $gpu. Import it in the launcher: Maintenance, Import settings.")
    foreach ($src in 'settings', 'options', 'launcher') {
        $mine = @(Share-Ids | Where-Object { $_.StartsWith("${src}:") } | Sort-Object)
        if ($mine.Count) { $lines += "[$src]"; foreach ($id in $mine) { $lines += "$($rowsById[$id].k) = $($values[$id])" } }
    }
    [IO.File]::WriteAllLines($path, [string[]]$lines, $utf8)
}
# How many options of the file were taken; each becomes a change to look over. A key that is not one of the
# four pages' options, or a value its option does not have, is passed over.
function Import-Profile([string]$path) {
    $allowed = Share-Ids; $src = ''; $taken = 0; $seen = 0
    foreach ($line in [IO.File]::ReadAllLines($path)) {
        $t = ($line -replace "^$([char]0xFEFF)", '' -replace ';.*$', '').Trim()
        if ($t -match '^\[(settings|options|launcher)\]$') { $src = $Matches[1]; continue }
        if (-not $src -or $t -notmatch '^([a-z0-9_]+)\s*=\s*(.*)$') { continue }
        $seen++; $id = "${src}:$($Matches[1])"; $v = $Matches[2].Trim(); $r = $rowsById[$id]
        if ($allowed -notcontains $id -or $v.Length -gt 200) { continue }
        if ($r.free -or @($r.c) -contains $v -or ($r.custom -and $v -match [string]$r.custom.pattern) -or ($v -eq 'default' -and $r.src -eq 'settings' -and -not $r.dflt)) { $values[$id] = $v; $taken++ }
    }
    @{ seen = $seen; taken = $taken }
}
function System-Info {
    $l = @("graphics: $gpu$(if ($vram) { ", $vram GB" })$(if ($driver) { ", driver $driver" })")
    if ($cpu) { $l += "cpu:      $($cpu.Name.Trim()), $($cpu.NumberOfLogicalProcessors) threads" }
    if ($ram) { $l += "ram:      $ram GB" }
    $l += "controls: $(if (Test-Path -LiteralPath $controlsFile) { $controlsFile.Substring($Root.Length).TrimStart('\') } else { 'no controls.ini (the Classic PC layout)' })"
    if ($commitGb) { $l += "commit:   $commitGb GB (RAM plus page file; page file $(if ($pageFixed) { 'of a fixed size' } else { 'sized by Windows' }))" }
    try { $os = Get-CimInstance Win32_OperatingSystem; $l += "windows:  $($os.Caption) (build $($os.BuildNumber))" } catch { }
    $l += "console:  Xbox Series $(if ($values['state:console'] -eq 's') { 'S' } else { 'X' })"
    if ($ui.Version.Text) { $l += "larp-amd: $($ui.Version.Text)" }
    $set = @($rowsById.Keys | Sort-Object | Where-Object { $values[$_] -ne (Default-Of $rowsById[$_]) -and $_ -ne 'launcher:cache_dir' } | ForEach-Object { "$($rowsById[$_].k)=$($values[$_])" })
    $l += "options not at their default: $(if ($set.Count) { $set -join ' ' } else { 'none' })"
    $l -join "`r`n"
}
# --- Windows memory (Maintenance): a page file on a second drive, and programs closed to free memory ---
$memoryKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
# The page files Windows is set to make, as its registry lists them ("C:\pagefile.sys 0 0": sized by Windows;
# "?:\pagefile.sys": "Automatically manage paging file size for all drives").
function Page-Files { @((Get-ItemProperty $memoryKey -Name PagingFiles -ErrorAction SilentlyContinue).PagingFiles | Where-Object { $_ }) }
# The local fixed drives other than Windows' own, the one with the most free room first.
function Page-Drives {
    $sys = $env:SystemDrive.TrimEnd('\').ToUpperInvariant()
    @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' -ErrorAction SilentlyContinue | Where-Object { $_.DeviceID.ToUpperInvariant() -ne $sys } | Sort-Object FreeSpace -Descending)
}
# Adds a page file sized by Windows on the drive with the most free room (20 GB at least) and keeps the system
# drive's, sized by Windows as well. The registry is written by a second PowerShell that Windows asks
# administrator rights for (UAC); the new limit counts after a restart, which is offered and never forced.
function Add-PageFile {
    $drive = @(Page-Drives | Where-Object { $_.FreeSpace -ge 20GB }) | Select-Object -First 1
    if (-not $drive) { Say 'No drive other than the system drive has 20 GB free for a page file.'; return }
    $d = $drive.DeviceID.ToUpperInvariant(); $now = Page-Files
    if (@($now | Where-Object { $_ -like "$d\pagefile.sys*" }).Count) { Say "Drive $d has a page file already. If Windows was not restarted since it was added, restart it now."; return }
    $free = [math]::Round($drive.FreeSpace / 1GB)
    if (-not (Ask "Add a page file sized by Windows on drive $d ($free GB free)?`nThe one of $($env:SystemDrive) stays. Windows asks for administrator rights, and the new limit counts after a restart.")) { return }
    $sys = $env:SystemDrive.ToUpperInvariant()
    $keep = @($now | Where-Object { $_ -notlike '?:\*' })
    if (-not @($keep | Where-Object { $_.ToUpperInvariant().StartsWith("$sys\") }).Count) { $keep = @("$sys\pagefile.sys 0 0") + $keep }
    $list = @($keep) + "$d\pagefile.sys 0 0"
    $quoted = (@($list | ForEach-Object { "'" + $_.Replace("'", "''") + "'" })) -join ','
    # The one command goes to the elevated PowerShell encoded on its command line: no script file is written that
    # another program of this user could swap before the administrator prompt runs it.
    $command = "Set-ItemProperty -Path '$memoryKey' -Name PagingFiles -Type MultiString -Value @($quoted)"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
    try { [void](Start-Process powershell -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList "-NoProfile -NonInteractive -EncodedCommand $encoded") }
    catch { Say 'Windows did not give administrator rights: nothing was changed.'; return }
    if (-not @(Page-Files | Where-Object { $_ -like "$d\pagefile.sys*" }).Count) { Say 'The page file could not be set: nothing was changed.'; return }
    if (Ask 'The page file is set. Restart Windows now? Save your work in other programs first.') { Start-Process shutdown.exe -ArgumentList '/r', '/t', '30' }
    else { Say 'Restart Windows before the game''s next start: the new limit counts only then.' }
}
# Windows' own processes, its shell, security and drivers' helpers, the larp processes, this launcher and the
# remote tools someone may be using this PC through: never offered for closing.
$keepRunning = @('System', 'Idle', 'Registry', 'Memory Compression', 'smss', 'csrss', 'wininit', 'winlogon', 'services', 'lsass', 'LsaIso',
    'svchost', 'dwm', 'explorer', 'fontdrvhost', 'sihost', 'ctfmon', 'taskhostw', 'RuntimeBroker', 'SearchHost', 'SearchIndexer',
    'StartMenuExperienceHost', 'ShellExperienceHost', 'ShellHost', 'TextInputHost', 'ApplicationFrameHost', 'LockApp', 'SystemSettings',
    'SecurityHealthSystray', 'SecurityHealthService', 'MsMpEng', 'NisSrv', 'smartscreen', 'audiodg', 'conhost', 'dllhost', 'spoolsv',
    'WmiPrvSE', 'WUDFHost', 'powershell', 'pwsh', 'larp', 'game_scarlett_master', 'claude', 'rustdesk', 'AnyDesk', 'TeamViewer',
    'msedgewebview2', 'RadeonSoftware', 'AMDRSServ', 'AMDRSSrcExt', 'amdfendrsr', 'atieclxx', 'atiesrxx', 'cncmd')
# The programs of this user that hold the most memory (300 MB or more, their processes added up), asked about one
# at a time: a program is asked to close as its X would, and only when it is still there 5 s later is ending it
# offered.
function Free-Memory {
    if (Get-Process larp -ErrorAction SilentlyContinue) { Say 'The game is running: close it first.'; return }
    $session = (Get-Process -Id $PID).SessionId
    $groups = @(Get-Process | Where-Object { $_.SessionId -eq $session -and $_.Id -ne $PID -and $keepRunning -notcontains $_.ProcessName } |
        Group-Object ProcessName | ForEach-Object { [pscustomobject]@{ name = $_.Name; procs = @($_.Group); mb = [math]::Round((($_.Group | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB) } } |
        Where-Object { $_.mb -ge 300 } | Sort-Object mb -Descending | Select-Object -First 12)
    if (-not $groups.Count) { Say 'No program of yours holds much memory.'; return }
    $freed = 0; $closed = 0
    foreach ($g in $groups) {
        $about = ''; try { $about = [string]$g.procs[0].Description } catch { }
        $who = if ($about -and $about -ne $g.name) { "$about ($($g.name))" } else { $g.name }
        if (-not (Ask "Close $($who)? It holds $($g.mb) MB of memory.`nWork not saved in it can be lost.")) { continue }
        foreach ($p in $g.procs) { try { [void]$p.CloseMainWindow() } catch { } }
        $left = @()
        for ($i = 0; $i -lt 10; $i++) { Start-Sleep -Milliseconds 500; $left = @($g.procs | Where-Object { try { $_.Refresh(); -not $_.HasExited } catch { $false } }); if (-not $left.Count) { break } }
        if ($left.Count -and (Ask "$who did not close by itself (it may sit in the notification area). End it?")) {
            foreach ($p in $left) { try { $p.Kill() } catch { } }
            Start-Sleep -Milliseconds 500
            $left = @($left | Where-Object { try { $_.Refresh(); -not $_.HasExited } catch { $false } })
        }
        if (-not $left.Count) { $freed += $g.mb; $closed++ }
    }
    if ($closed) { Say "Closed $closed program(s), about $freed MB of memory freed." }
}
function Run-Tool([string]$what) {
    switch ($what) {
        'pagefile' { Add-PageFile }
        'freemem' { Free-Memory }
        'repair' {
            if (Get-Process larp -ErrorAction SilentlyContinue) { Say 'The game is running: close it first.'; return }
            if (-not (Ask "Move the shader cache aside? The next start builds every shader again (about 20 minutes).`nThe old cache stays in the cache folder under a name ending in .aside-<time>, to delete when all is well.")) { return }
            $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'; $n = 0
            foreach ($d in 'shaders', 'pipelines') { $p = Join-Path (Cache-Dir) $d; if (Test-Path $p) { Rename-Item -LiteralPath $p -NewName "$d.aside-$stamp"; $n++ } }
            Say $(if ($n) { 'Done. The next start builds the shaders again.' } else { 'There is no shader cache yet.' }); $script:sizeTask = [LarpLauncher3.Native]::DirSizeAsync((Cache-Dir))
        }
        'movecache' {
            if (Get-Process larp -ErrorAction SilentlyContinue) { Say 'The game is running: close it first.'; return }
            $pick = New-Object System.Windows.Forms.FolderBrowserDialog; $pick.Description = (Tr 'The folder the shader cache moves to (an empty folder on a drive with room for it)')
            if ($pick.ShowDialog() -ne 'OK') { return }
            $to = $pick.SelectedPath; $from = Cache-Dir
            if ($to.TrimEnd('\') -ieq $from.TrimEnd('\')) { return }
            if (@(Get-ChildItem -LiteralPath $to -Force -ErrorAction SilentlyContinue).Count) { Say 'That folder is not empty: pick an empty one.'; return }
            if (-not (Ask "Move the shader cache$(if ($script:sizeText) { " ($($script:sizeText))" }) from`n$from`nto`n$to ?`nA window shows the copying; leave the launcher open until it is done.")) { return }
            Save-All
            $script:moving = @{ to = $to; proc = (Start-Process robocopy.exe -ArgumentList "`"$from`"", "`"$to`"", '/E', '/MOVE', '/R:1', '/W:1', '/NFL', '/NDL' -PassThru) }
        }
        'logszip' {
            # logs\*.log and *.err (the game's own lines are in play.log.err while it runs or after a hard stop),
            # options.ini and the game's settings in one zip, the Windows user name taken out. A file that cannot be
            # read (the game still holds it) says so in its place; nothing here may end the launcher.
            try {
                $files = @(Get-ChildItem $logsDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '\.(log|err)$' })
                $files += @(Get-Item $ini, $state -ErrorAction SilentlyContinue)
                $files += @(Get-ChildItem (Join-Path $Root 'data') -Recurse -Include settings.ini, crashes.log -ErrorAction SilentlyContinue)
                if (-not $files.Count) { Say 'No logs yet: start the game once.'; return }
                $tmp = Join-Path $env:TEMP ('larp-logs-' + [guid]::NewGuid().ToString('n')); New-Item -ItemType Directory -Force $tmp | Out-Null
                foreach ($f in $files) {
                    $text = try {
                        $fs = [IO.File]::Open($f.FullName, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
                        try { $sr = New-Object IO.StreamReader($fs); $sr.ReadToEnd() } finally { $fs.Dispose() }
                    } catch { "not read: $($_.Exception.Message)" }
                    $text = ([string]$text).Replace("\Users\$env:USERNAME", '\Users\<user>').Replace("/Users/$env:USERNAME", '/Users/<user>')
                    [IO.File]::WriteAllText((Join-Path $tmp $f.Name), $text)
                }
                [IO.File]::WriteAllText((Join-Path $tmp 'system-info.txt'), (System-Info))
                $made = Join-Path $Root ('larp-logs-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.zip')
                Compress-Archive -Path (Join-Path $tmp '*') -DestinationPath $made -Force
                Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
                Start-Process explorer.exe "/select,`"$made`""
            } catch {
                Say "The logs could not be zipped: $($_.Exception.Message)`nThe logs folder opens instead: attach play.log from it."
                try { New-Item -ItemType Directory -Force $logsDir | Out-Null; Start-Process explorer.exe $logsDir } catch { }
            }
        }
        'sysinfo' { [Windows.Clipboard]::SetText((System-Info)); Say 'Copied. Paste it into your report.' }
        'logs' { New-Item -ItemType Directory -Force $logsDir | Out-Null; Start-Process explorer.exe $logsDir }
        'export' {
            $dlg = New-Object System.Windows.Forms.SaveFileDialog; $dlg.Filter = (Tr 'larp-amd settings') + ' (*.ini)|*.ini'; $dlg.FileName = 'larp-amd-settings-' + (Get-Date -Format 'yyyyMMdd') + '.ini'
            if ($dlg.ShowDialog() -eq 'OK') { try { Export-Profile $dlg.FileName; Say "Saved to:`n$($dlg.FileName)`n`nIn it: the options of $(@($shareTabs | ForEach-Object { Tr $_ }) -join ', '). Display, keys, the game's folder and saves are not." } catch { Say "Not exported: $($_.Exception.Message)" } }
        }
        'import' {
            $dlg = New-Object System.Windows.Forms.OpenFileDialog; $dlg.Filter = (Tr 'larp-amd settings') + ' (*.ini)|*.ini'
            if ($dlg.ShowDialog() -ne 'OK') { return }
            try { $got = Import-Profile $dlg.FileName } catch { Say "Not imported: $($_.Exception.Message)"; return }
            if (-not $got.seen) { Say 'There are no larp-amd settings in that file.'; return }
            $n = (Changed-Ids).Count
            $script:showChanges = [bool]($n); Update-Status; Queue-Render
            Say $(if ($n) { "$($got.taken) of the file's $($got.seen) options were read; $n differ from yours and are listed below as changes. Nothing is written until you save." } else { "The file's options are the ones you have already." })
        }
        'save' {
            if (Get-Process larp -ErrorAction SilentlyContinue) { Say 'The game is running: close it first.'; return }
            $pick = New-Object System.Windows.Forms.FolderBrowserDialog; $pick.Description = (Tr 'The "saves" folder of another larp install (data\7952987A\saves)')
            if ($pick.ShowDialog() -ne 'OK') { return }
            $from = $pick.SelectedPath; $to = Join-Path $Root 'data\7952987A\saves'
            if ((Split-Path $from -Leaf) -ne 'saves' -or -not @(Get-ChildItem -LiteralPath $from -Recurse -File -ErrorAction SilentlyContinue).Count) { Say 'Pick a folder named "saves" that has a save in it.'; return }
            if ($from.TrimEnd('\') -ieq $to.TrimEnd('\')) { return }
            if (-not (Ask "Replace your save with the one in`n$from ?`nYours is kept beside it as saves-before-import-<time>.")) { return }
            if (Test-Path $to) { Rename-Item -LiteralPath $to -NewName ('saves-before-import-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
            Copy-Item -LiteralPath $from -Destination $to -Recurse
            Say 'The save is imported.'
        }
        'resetgame' { foreach ($id in @($rowsById.Keys)) { if ($rowsById[$id].src -eq 'settings') { $values[$id] = Default-Of $rowsById[$id] } }; $script:showChanges = [bool]((Changed-Ids).Count); Update-Status; Queue-Render }
        'resetall' { foreach ($id in @($rowsById.Keys)) { if ($id -ne 'launcher:cache_dir') { $values[$id] = Default-Of $rowsById[$id] } }; $script:showChanges = [bool]((Changed-Ids).Count); Update-Status; Queue-Render }
    }
}
function Show-Tools {
    $c = $ui.Content
    $cache = Cache-Dir
    $groups = @(
        @('Windows memory', @(
            @('Page file on another drive', "RAM plus page file now: $commitGb GB; the game needs about 40 GB with everything else that runs. With the system drive nearly full Windows cannot grow its page file, and the game crashes a few seconds into the world. This adds one sized by Windows on the drive with the most free room: Windows asks for administrator rights, and it counts after a restart.", 'Add', 'pagefile'),
            @('Free memory', 'Lists the programs of yours that hold the most memory and asks, one at a time, whether to close each. Windows itself, its services and remote-access tools are left alone. Save your work in them first.', 'Free', 'freemem'))),
        @('Shaders', @(
            @('Repair the shaders', 'For a picture that looks broken or a crash while loading: moves the shader cache aside. The next start builds everything again.', 'Repair', 'repair'),
            @('Shader cache folder', "Where the built shaders are kept$(if ($script:sizeText) { " ($($script:sizeText) now)" }): $cache. Pick an empty folder on another drive and the cache moves there; nothing is built again.", 'Move', 'movecache'))),
        @('Reports', @(
            @('Save logs as a zip', 'The newest logs, your settings and the system info in one zip, your Windows user name taken out, to attach to a report.', 'Save zip', 'logszip'),
            @('Copy system info', 'Card, driver, memory, console profile and every option that is not at its default, as text to paste into a report.', 'Copy', 'sysinfo'),
            @('Logs folder', 'Every run writes a log and the settings it used.', 'Open', 'logs'))),
        @('Settings and saves', @(
            @('Export settings', 'The options of Graphics, Upscaling and frames, All graphics options and Maintenance in one small file, to keep or to share. Display, keys, the game''s folder and saves are left out.', 'Export', 'export'),
            @('Import settings', 'Reads such a file and lists what differs from yours as changes to look over: nothing is written until you save.', 'Import', 'import'),
            @('Import a save', 'The saves folder of another install. The save you have now is kept beside it.', 'Import', 'save'),
            @('Reset the in-game options', 'Everything of F10 back to the game''s own values, as changes to look over: nothing is written until you save.', 'Reset', 'resetgame'),
            @('Reset everything', 'Every option back to its default, as changes to look over. The game''s folder, the shader cache and your saves stay.', 'Reset', 'resetall'))))
    foreach ($g in $groups) {
        [void]$c.Children.Add((Heading $g[0]))
        foreach ($t in $g[1]) { $b = Btn $t[2] $t[3] { param($s, $e) Run-Tool $s.Tag }; if ($t[3] -eq 'movecache' -and -not $launchKnows) { $b.IsEnabled = $false }; [void]$c.Children.Add((Plain-Row $t[0] $t[1] $b)) }
    }
}

# --- achievements: what the game reported (larp.exe writes it beside settings.ini), names the player gives them, the popup ---
$achDir = Join-Path $Root 'data\7952987A'
$script:achEditing = ''
function Read-Achievements {
    # achievements.log: time (seconds since 1970, UTC) <tab> id <tab> percent <tab> source; the highest percent of each id, and when it got there
    $all = @{}
    $file = Join-Path $achDir 'achievements.log'
    if (-not (Test-Path $file)) { return @() }
    foreach ($entry in [IO.File]::ReadAllLines($file)) {
        $p = $entry -split "`t"
        if ($p.Count -lt 3) { continue }
        $t = 0L; $pc = 0
        if (-not [long]::TryParse($p[0], [ref]$t) -or -not [int]::TryParse($p[2], [ref]$pc) -or -not $p[1].Trim()) { continue }
        $id = $p[1].Trim(); $o = $all[$id]
        if (-not $o) { $o = [pscustomobject]@{ id = $id; percent = -1; at = 0L; first = $t }; $all[$id] = $o }
        if ($pc -gt $o.percent) { $o.percent = $pc; $o.at = $t }
    }
    $names = Read-Ini (Join-Path $achDir 'achievement-names.ini') '^\s*[;#]'
    foreach ($o in $all.Values) {
        $n = [string]$names[$o.id.ToLowerInvariant()]; $name, $about = $n -split '\|', 2
        $o | Add-Member name ([string]$name).Trim(); $o | Add-Member about ([string]$about).Trim()
    }
    @($all.Values | Sort-Object @{ e = { $_.percent -ge 100 }; Descending = $true }, @{ e = { $_.at }; Descending = $true })
}
function Name-Achievement([string]$id, [string]$name, [string]$about) {
    $clean = { param($s) ($s -replace '[\r\n|=]', ' ').Trim() }
    $name = & $clean $name; $about = & $clean $about
    Write-Ini (Join-Path $achDir 'achievement-names.ini') @{ $id = $(if ($about) { "$name | $about" } else { $name }) }
}
function Achievement-Popup { -not ((Read-Ini (Join-Path $achDir 'achievements.ini'))['popup'] -in 'off', '0', 'false', 'no') }
# the popup's look: steam (the default), playstation or xbox
function Achievement-Sound { -not ((Read-Ini (Join-Path $achDir 'achievements.ini'))['sound'] -in 'off', '0', 'false', 'no') }
function Achievement-Style { $v = [string](Read-Ini (Join-Path $achDir 'achievements.ini'))['style']; if ($v -in 'playstation', 'xbox') { $v } else { 'steam' } }
# the sample popup on the desktop now, drawn by larp.exe as the game draws it, at the place it has in the game
function Preview-Achievement {
    $exe = Join-Path $PSScriptRoot 'larp.exe'
    if (-not (Test-Path $exe)) { Say 'larp.exe was not found beside the launcher.'; return }
    Start-Process -FilePath $exe -ArgumentList @('--lang', [LarpLauncher3.Lang]::Tag, 'achievement-preview', '--style', (Achievement-Style), '--sound', $(if (Achievement-Sound) { 'on' } else { 'off' })) -WindowStyle Hidden
}
function Plain([string]$s, $size = 14, $color = $null, $weight = 'Normal') { $t = Text '' $size $color $weight; $t.Text = $s; $t }
function Show-Achievements {
    $c = $ui.Content; $list = Read-Achievements
    $done = @($list | Where-Object { $_.percent -ge 100 })
    $big = New-Object Windows.Controls.StackPanel; $big.Orientation = 'Horizontal'; $big.Margin = '0,6,0,4'
    $n = Plain "$($done.Count)" 40 $ink 'SemiBold'; [void]$big.Children.Add($n)
    $l = Text 'unlocked' 15 $muted; $l.VerticalAlignment = 'Bottom'; $l.Margin = '10,0,0,9'; [void]$big.Children.Add($l)
    $going = @($list | Where-Object { $_.percent -lt 100 }).Count
    if ($going) { $g = Text "$going in progress" 15 $muted; $g.VerticalAlignment = 'Bottom'; $g.Margin = '24,0,0,9'; [void]$big.Children.Add($g) }
    [void]$c.Children.Add($big)
    $a = Text 'The game tells the Xbox service when you earn an achievement. larp keeps that offline, here, and shows a popup in the game. Steam does not see these: they are not Steam achievements.' 13 $muted; $a.MaxWidth = 640; $a.HorizontalAlignment = 'Left'; [void]$c.Children.Add($a)
    [void]$c.Children.Add((Heading 'Popup'))
    [void]$c.Children.Add((Plain-Row 'Popup in the game' 'A popup over the game when an achievement is unlocked. Saved at once, without the Save button.' (Segs @(@('on', 'on'), @('off', 'off')) $(if (Achievement-Popup) { 'on' } else { 'off' }) { param($s, $e) Write-Ini (Join-Path $achDir 'achievements.ini') @{ popup = $s.Tag } })))
    [void]$c.Children.Add((Plain-Row 'Popup style' 'Steam: a panel that slides up in the bottom right corner. PlayStation: a rounded panel that slides in at the top right. Xbox: a medallion that opens into a card in the middle of the bottom. Saved at once, and shown on this screen.' (Segs @(@('steam', 'Steam'), @('playstation', 'PlayStation'), @('xbox', 'Xbox')) (Achievement-Style) { param($s, $e) New-Item -ItemType Directory -Force $achDir | Out-Null; Write-Ini (Join-Path $achDir 'achievements.ini') @{ style = $s.Tag }; Preview-Achievement })))
    [void]$c.Children.Add((Plain-Row 'Popup sound' 'A short chime of our own with each popup, one for each style, with a soft low note under it. Saved at once.' (Segs @(@('on', 'on'), @('off', 'off')) $(if (Achievement-Sound) { 'on' } else { 'off' }) { param($s, $e) New-Item -ItemType Directory -Force $achDir | Out-Null; Write-Ini (Join-Path $achDir 'achievements.ini') @{ sound = $s.Tag }; if ($s.Tag -eq 'on') { Preview-Achievement } })))
    $tests = New-Object Windows.Controls.StackPanel; $tests.Orientation = 'Horizontal'
    [void]$tests.Children.Add((Btn 'Show now' $null { Preview-Achievement } -Light))
    $b = Btn 'In the game too' $null {
        New-Item -ItemType Directory -Force $achDir | Out-Null; [IO.File]::WriteAllText((Join-Path $achDir 'achievement-test'), '', $utf8)
        Say 'At the next start a sample popup shows about 40 seconds in.'
    }; $b.Margin = '4,0,0,0'; [void]$tests.Children.Add($b)
    [void]$c.Children.Add((Plain-Row 'Test the popup' 'Show now plays it on this screen, drawn by larp as the game draws it, at the same place and size. In the game too shows it about 40 seconds into the next start.' $tests))
    [void]$c.Children.Add((Heading 'Achievements'))
    if (-not $list.Count) {
        $t = Text 'None yet. Play with this version of larp and every achievement the game reports shows here, with the date.' 14 $muted; $t.Margin = '0,8,0,0'; [void]$c.Children.Add($t)
    }
    foreach ($o in $list) {
        $left = New-Object Windows.Controls.StackPanel
        if ($script:achEditing -eq $o.id) {
            $box = New-Object Windows.Controls.TextBox; $box.Style = $win.Resources['Box']; $box.Width = 320; $box.HorizontalAlignment = 'Left'; $box.Text = $o.name; $box.MaxLength = 60
            $box2 = New-Object Windows.Controls.TextBox; $box2.Style = $win.Resources['Box']; $box2.Width = 420; $box2.HorizontalAlignment = 'Left'; $box2.Text = $o.about; $box2.MaxLength = 140; $box2.Margin = '0,6,0,0'
            $box.Tag = @($o.id, $box, $box2); $box2.Tag = $box.Tag
            $keys = { param($s, $e) if ($e.Key -eq 'Return') { Name-Achievement $s.Tag[0] $s.Tag[1].Text $s.Tag[2].Text; $script:achEditing = ''; Queue-Render } elseif ($e.Key -eq 'Escape') { $script:achEditing = ''; Queue-Render } }
            $box.Add_KeyDown($keys); $box2.Add_KeyDown($keys)
            $box.Add_Loaded({ param($s, $e) [void]$s.Focus(); $s.SelectAll() })
            [void]$left.Children.Add((Text 'Name' 12 $dim)); [void]$left.Children.Add($box)
            $d = Text 'Description' 12 $dim; $d.Margin = '0,8,0,0'; [void]$left.Children.Add($d); [void]$left.Children.Add($box2)
            $right = Btn 'Save' $box.Tag { param($s, $e) Name-Achievement $s.Tag[0] $s.Tag[1].Text $s.Tag[2].Text; $script:achEditing = ''; Queue-Render } -Light
        } else {
            $title = $(if ($o.name) { Plain $o.name 15 $null 'Medium' } else { Text "Achievement $($o.id)" 15 $null 'Medium' })
            [void]$left.Children.Add($title)
            if ($o.about) { $t = Plain $o.about 13 $muted; $t.Margin = '0,2,0,0'; [void]$left.Children.Add($t) }
            $when = [DateTimeOffset]::FromUnixTimeSeconds($o.at).LocalDateTime.ToString('g')
            $state = $(if ($o.percent -ge 100) { Tr "Unlocked on {0}" } else { Tr "{0}% done" }) -replace '\{0\}', $(if ($o.percent -ge 100) { $when } else { "$($o.percent)" })
            $meta = Plain "$state$($dot)ID $($o.id)" 12 $(if ($o.percent -ge 100) { $accent } else { $dim }); $meta.Margin = '0,3,0,0'; [void]$left.Children.Add($meta)
            if ($o.percent -lt 100) {
                $bar = New-Object Windows.Controls.ProgressBar; $bar.Value = $o.percent; $bar.Height = 4; $bar.Width = 240; $bar.HorizontalAlignment = 'Left'; $bar.Margin = '0,6,0,0'; $bar.Foreground = $accent; $bar.Background = $line; $bar.BorderThickness = '0'
                [void]$left.Children.Add($bar)
            }
            $right = Btn 'Give a name' $o.id { param($s, $e) $script:achEditing = [string]$s.Tag; Queue-Render } -Small
        }
        [void]$c.Children.Add((Frame-Row $left $right '0,12'))
    }
    [void]$c.Children.Add((Heading 'Check'))
    $calls = Join-Path $achDir 'achievement-calls.log'
    $tail = @(); if (Test-Path $calls) { $tail = @([IO.File]::ReadAllLines($calls) | Select-Object -Last 12) }
    $box = New-Object Windows.Controls.StackPanel
    if ($tail.Count) {
        foreach ($entry in $tail) {
            $p = $entry -split "`t", 2; $t = 0L
            $at = $(if ($p.Count -eq 2 -and [long]::TryParse($p[0], [ref]$t)) { [DateTimeOffset]::FromUnixTimeSeconds($t).LocalDateTime.ToString('T') + '  ' } else { '' })
            $text = $at + $p[-1]; if ($text.Length -gt 160) { $text = $text.Substring(0, 160) + '...' }
            $m = Mono '' 11; $m.Text = $text; $m.TextWrapping = 'NoWrap'; [void]$box.Children.Add($m)
        }
    } else { [void]$box.Children.Add((Text 'Nothing yet. After you play, the online calls and game events the game made show here: an achievement shows as a call ending in /update.' 13 $muted)) }
    [void]$c.Children.Add((Info-Row 'What the game sent' $box (Btn 'Open folder' $null { New-Item -ItemType Directory -Force $achDir | Out-Null; Start-Process explorer.exe $achDir } -Small)))
}

# --- the pages ---
function Show-Rows($sections, [string]$q = '') {
    $c = $ui.Content
    if (-not @($sections).Count) { $t = Text 'No option matches that search.' 14 $muted; $t.Margin = '0,24,0,0'; [void]$c.Children.Add($t); return }
    $help = $true
    foreach ($s in $sections) {
        $rows = @($s.rows | Where-Object { For-Card $_ }); if (-not $rows.Count) { continue }
        [void]$c.Children.Add((Heading (Section-Name $s.name)))
        if ($help -and -not $q -and $rows[0].src -eq 'controls') { $help = $false; $h = Text 'Click a key and press the new one. + adds a second key, Delete removes one. A key used twice in one group is marked.' 13 $muted; $h.Margin = '0,0,0,8'; [void]$c.Children.Add($h) }
        foreach ($r in $rows) { [void]$c.Children.Add((New-Row $r $q $s)) }
    }
}
function Render([bool]$keep = $false) {
    $at = $ui.Scroll.VerticalOffset
    $q = $ui.Search.Text.Trim().ToLowerInvariant()
    $ui.Content.Children.Clear(); $script:chart = $null
    $list = $script:showChanges -and -not $q
    $ui.Title.Text = Tr $(if ($q) { 'Search' } elseif ($list) { 'Changes' } else { $script:tab })
    $ui.Play.Visibility = $(if (-not $q -and -not $list -and $script:tab -eq 'Play') { 'Collapsed' } else { 'Visible' })
    if ($list) { Show-Changes }
    elseif ($q) {
        $hits = @()
        foreach ($t in $data.tabs) { foreach ($s in $t.sections) {
            $rows = @($s.rows | Where-Object { (For-Card $_) -and ("$($_.l) $($_.k) $($_.a) $(Tr $_.l) $(Tr $_.a)").ToLowerInvariant().Contains($q) })
            if ($rows.Count) { $hits += [pscustomobject]@{ name = "$(Tr $t.name) - $(Section-Name $s.name)"; rows = $rows } }
        } }
        Show-Rows $hits $q
    } elseif ($script:tab -eq 'Play') { Show-Play }
    elseif ($script:tab -eq 'Benchmark') { Show-Bench }
    elseif ($script:tab -eq 'Achievements') { Show-Achievements }
    else {
        if ($script:tab -eq 'Maintenance') { Show-Tools }
        $t = $data.tabs | Where-Object { $_.name -eq $script:tab -and -not $_.hidden } | Select-Object -First 1
        Show-Rows @($t.sections)
    }
    if ($keep) { $ui.Scroll.ScrollToVerticalOffset($at) } else { $ui.Scroll.ScrollToTop() }
}
function Add-Nav([string]$name, [bool]$on = $false) {
    $rb = New-Object Windows.Controls.RadioButton
    $rb.Style = $win.Resources['Nav']; $rb.Content = (Tr $name); $rb.GroupName = 'nav'; $rb.Tag = $name; $rb.IsChecked = $on; $rb.Margin = '0,1'
    $rb.Add_Checked({ param($s, $e) $script:tab = $s.Tag; $script:showChanges = $false; Update-Status; if ($ui.Search.Text) { $ui.Search.Text = '' } else { Render } })
    # a click on the page that is chosen already leaves the list of changes too
    $rb.Add_Click({ param($s, $e) if ($script:showChanges) { $script:showChanges = $false; Update-Status; Render } })
    [void]$ui.Nav.Children.Add($rb)
}
# --- the game's keys, under the pages: a keycap and a short name, the details on hover ---
function Keycap([string]$k, $width = 34) {
    $c = New-Object Windows.Controls.Border
    $c.BorderBrush = Brush '#2B2F35'; $c.BorderThickness = '1'; $c.CornerRadius = '4'; $c.Width = $width; $c.Height = 19; $c.VerticalAlignment = 'Center'
    $t = Mono $k 11 $ink; $t.HorizontalAlignment = 'Center'; $t.VerticalAlignment = 'Center'; $t.TextWrapping = 'NoWrap'
    $c.Child = $t; $c
}
function Add-Key([string]$key, [string]$name, [string]$about) {
    $row = New-Object Windows.Controls.Border
    $row.CornerRadius = '6'; $row.Padding = '12,3'; $row.Margin = '0,0'; $row.Background = Brush '#000B0C0E'
    $p = New-Object Windows.Controls.DockPanel
    $cap = Keycap $key; [Windows.Controls.DockPanel]::SetDock($cap, 'Left'); [void]$p.Children.Add($cap)
    $n = Text $name 13 $muted; $n.TextWrapping = 'NoWrap'; $n.TextTrimming = 'CharacterEllipsis'; $n.VerticalAlignment = 'Center'; $n.Margin = '10,0,0,0'
    [void]$p.Children.Add($n); $row.Child = $p
    $tip = New-Object Windows.Controls.ToolTip; $tip.Style = $win.Resources['Tip']
    $body = New-Object Windows.Controls.StackPanel
    $head = New-Object Windows.Controls.StackPanel; $head.Orientation = 'Horizontal'; $head.Margin = '0,0,0,6'
    [void]$head.Children.Add((Keycap $key)); $h = Text $name 13 $ink 'SemiBold'; $h.Margin = '8,0,0,0'; $h.VerticalAlignment = 'Center'; [void]$head.Children.Add($h)
    [void]$body.Children.Add($head); [void]$body.Children.Add((Text $about 12 $muted))
    $tip.Content = $body; $row.ToolTip = $tip
    [Windows.Controls.ToolTipService]::SetInitialShowDelay($row, 250); [Windows.Controls.ToolTipService]::SetShowDuration($row, 60000)
    $row.Add_MouseEnter({ param($s, $e) $s.Background = Brush '#1C1F23'; $s.Child.Children[1].Foreground = $ink })
    $row.Add_MouseLeave({ param($s, $e) $s.Background = Brush '#000B0C0E'; $s.Child.Children[1].Foreground = $muted })
    $script:keyCells += $row
}
$keyHead = Text (Tr 'In-game keys').ToUpperInvariant() 12 $dim; $keyHead.Margin = '12,10,0,4'; [void]$ui.Keys.Children.Add($keyHead)
$script:keyCells = @()
Add-Key 'F5' 'On foot' 'Uses the on-foot mouse and keyboard scheme everywhere, in vehicles and aircraft too. Press again to go back.'
Add-Key 'F6' 'Free cursor' 'Frees the mouse cursor from the game window, to reach other windows. Press again to lock it.'
Add-Key 'F7' 'First person' 'Switches to the view from the character''s eyes, on foot and driving. Same as the first_person option in F10. Game build 1.0.2.1 only.'
Add-Key 'F8' 'Auto-center camera' 'Cycles the vehicle camera''s auto-center: auto, off, on.'
Add-Key 'F9' 'Performance panel' 'Shows the performance panel: fps, frame times, memory and VRAM. Each press: full panel, short panel, off.'
Add-Key 'F10' 'Settings' 'Opens the settings menu in the game: picture, upscaling, frame rate and controls, changed live.'
Add-Key 'F11' 'Stop benchmark' 'Ends a route recording, or stops a benchmark run (Esc stops a run too).'
foreach ($c in $script:keyCells) { [void]$ui.Keys.Children.Add($c) }
Add-Nav 'Play' $true; Add-Nav 'Benchmark'; Add-Nav 'Achievements'
$group = ''
foreach ($t in $data.tabs) {
    if ($t.hidden) { continue }
    if ($t.group -ne $group) { $group = $t.group; $g = Text (Tr $group).ToUpperInvariant() 12 $dim; $g.Margin = '12,18,0,6'; [void]$ui.Nav.Children.Add($g) }
    Add-Nav $t.name
}
function Save-All {
    $set = @{}; $o = @{}; $keys = @{}; $mine = @{}
    foreach ($id in @($values.Keys)) {
        if ($values[$id] -eq $orig[$id]) { continue }
        $src, $k = $id -split ':', 2
        switch ($src) { 'settings' { $set[$k] = $values[$id] } 'options' { $o[$k] = $values[$id] } 'controls' { $keys[$k] = $values[$id] } 'launcher' { $mine[$k] = $values[$id] } 'state' { $mine['console'] = $values[$id] } }
        $orig[$id] = $values[$id]
    }
    if ($set.Count) { Write-Ini $settingsFile $set '[picture]' }
    if ($o.Count) { Write-Ini $ini $o }
    if ($keys.Count) {
        if (-not $script:keysBound) {
            # the first key changed: the file gets the whole layout as shown, what the game's Classic PC layout binds
            # beyond the rows here, and keyboard driving as that layout has it
            foreach ($rid in @($rowsById.Keys)) { if ($rowsById[$rid].src -eq 'controls') { $keys[[string]$rowsById[$rid].k] = $values[$rid] } }
            if ($data.controlsClassic) { foreach ($p in $data.controlsClassic.PSObject.Properties) { if (-not $keys.ContainsKey($p.Name)) { $keys[$p.Name] = [string]$p.Value } } }
            if (-not $keySet.ContainsKey('keyboard_driving')) { $keys['keyboard_driving'] = '1' }
            $script:keysBound = $true
        }
        # an edited layout is the Custom profile, as the game's own menu marks it
        $keys['profile'] = 'custom'
        Write-Ini $controlsFile $keys
        foreach ($k in @($keys.Keys)) { $keySet[$k] = $keys[$k] }
    }
    if ($mine.Count -or -not (Test-Path $state)) { Write-Launcher $mine }
    Update-Status
}
$ui.Search.Add_TextChanged({ $ui.SearchHint.Visibility = if ($ui.Search.Text) { 'Collapsed' } else { 'Visible' }; if ($ui.Search.Text -and $script:showChanges) { $script:showChanges = $false; Update-Status }; Render })
$ui.Status.Add_Click({ $script:showChanges = -not $script:showChanges; Update-Status; Render })
$ui.Save.Add_Click({ Save-All; Render $true })
$ui.Discard.Add_Click({ foreach ($id in @($values.Keys)) { $values[$id] = $orig[$id] }; Update-Status; Render $true })
$ui.Play.Add_Click({ Start-Game })
Render; Update-Status
if ($TestUpdate) { $u = Find-Update; if ($u -is [string]) { $u } else { "offer: $($u.new) (have $($u.have)), $($u.mb) MB, sha $($u.sha), $($u.url)" }; return }
if ($AddToSteam) { Add-ToSteam $true; return }
if ($TestSet) {
    foreach ($pair in $TestSet -split ';') {
        $id, $v = $pair -split '=', 2
        if ($id -eq 'export') { Export-Profile $v; "exported: $(@(Share-Ids).Count) options"; continue }
        if ($id -eq 'import') { $got = Import-Profile $v; "imported: $($got.taken) of $($got.seen)"; continue }
        if (-not $values.ContainsKey($id)) { throw "unknown option $id" }; $values[$id] = $v
    }
    "changed: $((Changed-Ids).Count)"; Save-All; "saved; changed now: $((Changed-Ids).Count)"; return
}
if ($Shot) {
    # for checking the layout: the window as a picture, without showing it on the desktop
    $win.WindowStartupLocation = 'Manual'; $win.Left = -4000; $win.Top = 0; $win.ShowInTaskbar = $false
    $win.Add_ContentRendered({
        foreach ($n in $ui.Nav.Children) { if ($n -is [Windows.Controls.RadioButton] -and $n.Tag -eq $ShotTab) { $n.IsChecked = $true } }
        if ($ShotSearch) { $ui.Search.Text = $ShotSearch }
        switch ($ShotDo) {
            'changes' { $values['settings:upscaler'] = 'off'; $values['settings:frame_rate'] = '30'; $script:showChanges = $true; Update-Status; Render $true }
            'settings' { $r = @(Read-Runs | Where-Object { $_.set }); if ($r.Count) { $script:opened = @($r[-1].t) }; $two = @(Read-Runs | Where-Object { $_.curve } | Select-Object -Last 2 | ForEach-Object { $_.t }); $script:drawn = $two; Render $true }
            'first' { $script:showFirst = $true; Render $true }
            'changespage' {
                $said = @(); $idle = { $win.Dispatcher.Invoke([action]{}, 'ApplicationIdle') }
                $click = { param($b) $b.RaiseEvent((New-Object Windows.RoutedEventArgs ([Windows.Controls.Primitives.ButtonBase]::ClickEvent))); & $idle }
                $find = { param($e, $text) if ($e -is [Windows.Controls.Button] -and "$($e.Content)" -eq (Tr $text)) { return $e }; foreach ($k in [Windows.LogicalTreeHelper]::GetChildren($e)) { if ($k -is [Windows.DependencyObject]) { $r = & $find $k $text; if ($r) { return $r } } }; $null }
                $state = { "list=$($script:showChanges) title='$($ui.Title.Text)' changes=$((Changed-Ids).Count) status='$($ui.Status.Content)'" }
                $values['settings:upscaler'] = 'off'; $values['settings:frame_rate'] = '30'; Update-Status; Render $true; & $idle
                $said += "two changes, list closed: $(& $state)"
                & $click $ui.Status; $said += "status clicked: $(& $state) undo-buttons=$([bool](& $find $ui.Content 'Undo'))"
                $nav = @($ui.Nav.Children | Where-Object { $_ -is [Windows.Controls.RadioButton] -and $_.IsChecked })[0]
                & $click $nav; $said += "chosen page clicked: $(& $state)"
                & $click $ui.Status; & $click (& $find $ui.Content 'Undo'); $said += "one undone: $(& $state)"
                $ui.Search.Text = 'thread'; & $idle; $said += "search typed: $(& $state)"
                $ui.Search.Text = ''; & $idle; & $click $ui.Status; & $click (& $find $ui.Content 'Undo'); $said += "last undone: $(& $state)"
                [IO.File]::WriteAllLines("$Shot.txt", [string[]]$said)
            }
            'building' { $script:preparing = [Diagnostics.Process]::GetCurrentProcess(); Render $true }
        }
        $win.Dispatcher.Invoke([action]{}, 'ApplicationIdle')
        if ($ShotDo -eq 'settings') { $ui.Scroll.ScrollToVerticalOffset(520); $win.Dispatcher.Invoke([action]{}, 'ApplicationIdle') }
        $root = $win.Content
        $bmp = New-Object Windows.Media.Imaging.RenderTargetBitmap ([int]$root.ActualWidth), ([int]$root.ActualHeight), 96, 96, ([Windows.Media.PixelFormats]::Pbgra32)
        $bmp.Render($root)
        $enc = New-Object Windows.Media.Imaging.PngBitmapEncoder
        $enc.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bmp))
        $fs = [IO.File]::Create($Shot); $enc.Save($fs); $fs.Close()
        $win.Close()
    })
} else {
    $script:sizeTask = [LarpLauncher3.Native]::DirSizeAsync((Cache-Dir)); $timer.Start()
    if ($OpenOn) { $win.Add_ContentRendered({ foreach ($n in $ui.Nav.Children) { if ($n -is [Windows.Controls.RadioButton] -and $n.Tag -eq $OpenOn) { $n.IsChecked = $true } } }) }
}
[void]$win.ShowDialog()
