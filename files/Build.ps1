# Pibbys Glitching Trainer: builds the release exe (cargo package `larp`) with one progress line.
# Build.cmd runs this. The game must be closed: a running larp.exe is locked.
#   -Demo      fake build, nothing is compiled (-DemoFail: a failed one)
#   -NoPause   no keypress at the end
param([switch]$NoPause, [switch]$Demo, [switch]$DemoFail)

$ErrorActionPreference = 'Stop'
$name = 'Pibbys Glitching Trainer'
$isDemo = $Demo -or $DemoFail
$root = $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$exe = Join-Path $target 'release\larp.exe'
$stats = Join-Path $target 'larp-build-last.txt'
$logFile = Join-Path $target 'larp-build.log'
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}
$host.UI.RawUI.WindowTitle = $name

$e = [char]27
$R0 = "$e[0m"; $BOLD = "$e[1m"
$GREY = "$e[90m"; $GREEN = "$e[92m"; $RED = "$e[91m"; $YELLOW = "$e[93m"

function Say([string]$s) { [Console]::Write("$s`n") }
function Clock([double]$secs) { '{0}:{1:00}' -f [Math]::Floor($secs / 60), [Math]::Floor($secs % 60) }

function Quit([int]$code) {
    try { [Console]::CursorVisible = $true } catch {}
    if (-not $NoPause) {
        Say ''
        Write-Host '  press any key' -NoNewline
        try { $host.UI.RawUI.FlushInputBuffer() } catch {}
        $null = $host.UI.RawUI.ReadKey('NoEcho,IncludeKeyDown')
        Say ''
    }
    exit $code
}

Say ''
Say "  $BOLD$name$R0$GREY  build$(if ($isDemo) { ' (demo, nothing is compiled)' })$R0"
Say ''

# Cargo comes with Rust. A window opened before Rust was installed does not have it on PATH yet.
$cargo = 'cargo'
if (-not $isDemo -and -not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (-not (Test-Path $cargo)) {
        Say "  ${RED}Rust is not installed.$R0 The build needs it."
        Say ''
        Say '  1. Install it from https://rustup.rs (run rustup-init.exe, press Enter for the defaults).'
        Say '     If it asks for the Visual Studio C++ build tools, let it install them.'
        Say '  2. Close this window and run Build.cmd again.'
        Quit 1
    }
    $env:PATH = "$(Split-Path $cargo);$env:PATH"
}
if (-not $isDemo) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $tools = if (Test-Path $vswhere) { & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath }
    if (-not $tools) {
        Say "  ${RED}The Visual Studio C++ build tools are not installed.$R0 Rust needs them to build."
        Say ''
        Say '  1. Get them from https://aka.ms/vs/17/release/vs_BuildTools.exe and tick "Desktop development with C++".'
        Say '  2. Close this window and run Build.cmd again.'
        Quit 1
    }
}

# Only the larp.exe this build writes is locked; one running from elsewhere does not matter.
if (-not $isDemo) {
    $running = @(Get-Process -Name larp -ErrorAction SilentlyContinue | Where-Object { $_.Path -and ($_.Path -ieq $exe) })
    if ($running.Count -gt 0) {
        Say "  ${RED}The game is running.$R0 Close it, then run Build.cmd again."
        Quit 1
    }
}

# --- the build: cargo, or a fake one for -Demo --------------------------------------------------
$done = 0; $total = 0; $busy = ''; $compiled = 0; $warnings = 0; $errorCount = 0
$exited = $false; $exitCode = 0; $mode = ''; $pending = ''
$errorLines = New-Object 'System.Collections.Generic.List[string]'
$stopwatch = [Diagnostics.Stopwatch]::StartNew()

function Start-Cargo {
    $env:CARGO_TERM_COLOR = 'never'
    # Cargo's own "Building [===>  ] 57/98: crates" bar, kept even though stderr is a file: it has the real total.
    $env:CARGO_TERM_PROGRESS_WHEN = 'always'
    $env:CARGO_TERM_PROGRESS_WIDTH = '200'
    $script:errFile = [IO.Path]::GetTempFileName()
    $script:outFile = [IO.Path]::GetTempFileName()
    $script:proc = Start-Process -FilePath $cargo -ArgumentList @('build', '--release', '--locked', '-p', 'larp') `
        -WorkingDirectory $root -NoNewWindow -PassThru -RedirectStandardError $script:errFile -RedirectStandardOutput $script:outFile
    $null = $script:proc.Handle # so ExitCode is kept
    $stream = New-Object IO.FileStream($script:errFile, 'Open', 'Read', 'ReadWrite')
    $script:reader = New-Object IO.StreamReader($stream)
}

# One line of cargo's stderr. $overwritten: a piece ended by a bare CR, which only the progress bar writes.
function Take([string]$line, [bool]$overwritten) {
    if ($line -match '^\s+Building \[[^\]]*\]\s+(\d+)/(\d+)(?::\s*(.*))?') {
        $script:done = [int]$Matches[1]; $script:total = [int]$Matches[2]; $script:busy = "$($Matches[3])".Trim()
        return
    }
    if ($overwritten) { return }
    if ($line -match '^\s+Compiling ') { $script:compiled++; $script:mode = ''; return }
    if ($line -match '^warning: `[^`]+` \(.*\) generated') { $script:mode = ''; return }
    if ($line -match '^warning') { $script:warnings++; $script:mode = 'warn'; return }
    if ($line -match '^error') {
        if ($line -notmatch '^error: could not compile') { $script:errorCount++ }
        $script:mode = 'error'
        $script:errorLines.Add($line)
        return
    }
    if ($script:mode -eq 'error') {
        $script:errorLines.Add($line)
        if ($line.Trim() -eq '') { $script:mode = '' }
        return
    }
    if ($script:mode -eq 'warn' -and $line.Trim() -eq '') { $script:mode = '' }
}

function Drain {
    $chunk = $script:reader.ReadToEnd()
    if ($chunk.Length -eq 0) { return }
    $lines = ($script:pending + $chunk) -split "`r?`n"
    $script:pending = $lines[-1]
    for ($i = 0; $i -lt $lines.Count - 1; $i++) {
        $pieces = $lines[$i] -split "`r"
        for ($j = 0; $j -lt $pieces.Count - 1; $j++) { Take $pieces[$j] $true }
        Take $pieces[-1] $false
    }
    $pieces = $script:pending -split "`r"
    for ($j = 0; $j -lt $pieces.Count - 1; $j++) { Take $pieces[$j] $true }
    $script:pending = $pieces[-1]
}

function Poll-Cargo {
    $over = $script:proc.HasExited
    Drain
    if (-not $over) { return }
    $script:proc.WaitForExit()
    Drain
    if ($script:pending) { Take $script:pending $false }
    $script:reader.Close()
    $script:exitCode = $script:proc.ExitCode
    $script:exited = $true
    $null = New-Item -ItemType Directory -Force $target
    Copy-Item $script:errFile $logFile -Force
    Remove-Item $script:errFile, $script:outFile -ErrorAction SilentlyContinue
}

$demoCrates = @(Get-Content (Join-Path $root 'Cargo.lock') | Where-Object { $_ -match '^name = "(.+)"' } | ForEach-Object { $_.Substring(8).Trim('"') })
if ($demoCrates.Count -eq 0) { $demoCrates = @('serde', 'windows-sys', 'libc') }
$demoTotal = $demoCrates.Count
$demoSecs = 15.0

function Poll-Demo {
    $t = $stopwatch.Elapsed.TotalSeconds
    $script:total = $demoTotal
    $script:done = [Math]::Min($demoTotal - 1, [int][Math]::Floor($t / $demoSecs * $demoTotal))
    $script:compiled = $script:done
    $script:busy = $demoCrates[$script:done]
    if ($DemoFail -and $script:done -ge 0.6 * $demoTotal) {
        $script:errorLines.AddRange([string[]]@(
            'error[E0308]: mismatched types',
            '  --> crates/larp/src/demo.rs:12:23',
            '   |',
            '12 |     let glitches: u32 = "a lot";',
            '   |                   ---   ^^^^^^^ expected `u32`, found `&str`',
            '   |                   |',
            '   |                   expected due to this',
            '',
            'error: could not compile `larp` (bin "larp") due to 1 previous error'))
        $script:errorCount = 1; $script:exitCode = 101; $script:exited = $true
    } elseif ($t -ge $demoSecs) {
        $script:done = $demoTotal; $script:exited = $true
    }
}

# --- one progress line, rewritten in place ------------------------------------------------------
function Show {
    $secs = $stopwatch.Elapsed.TotalSeconds
    $width = 30
    $pct = if ($total -gt 0) { [Math]::Min(100, [int][Math]::Floor(100 * $done / $total)) } else { 0 }
    $fill = [int][Math]::Floor($pct / 100 * $width)
    $bar = "$GREEN" + ('#' * $fill) + "$GREY" + ('-' * ($width - $fill)) + $R0
    $count = if ($total -gt 0) { "$done/$total" } else { 'starting' }
    $line = "  [$bar] {0,3}%  $count  $(Clock $secs)" -f $pct
    $now = ($busy -split ',\s*')[0]
    if ($now) {
        $room = $(try { [Console]::WindowWidth } catch { 100 }) - 1 - (54 + $count.Length)
        if ($room -gt 8) {
            if ($now.Length -gt $room) { $now = $now.Substring(0, $room - 1) + '~' }
            $line += "  $GREY$now$R0"
        }
    }
    [Console]::Write("`r$e[2K$line")
    $host.UI.RawUI.WindowTitle = "$name - $pct%"
}

if (-not $isDemo) { Start-Cargo }
try {
    try { [Console]::CursorVisible = $false } catch {}
    while (-not $exited) {
        if ($isDemo) { Poll-Demo } else { Poll-Cargo }
        Show
        Start-Sleep -Milliseconds 100
    }
} finally {
    try { [Console]::CursorVisible = $true } catch {}
}
if ($exitCode -eq 0 -and $total -le 0) { $total = 1 }
if ($exitCode -eq 0) { $done = $total }
$busy = ''
Show
Say ''
Say ''
$secs = $stopwatch.Elapsed.TotalSeconds

# --- result -------------------------------------------------------------------------------------
if ($exitCode -ne 0) {
    $host.UI.RawUI.WindowTitle = "$name - build failed"
    Say "  ${RED}${BOLD}Build failed$R0 (cargo exit $exitCode, $errorCount error(s), $(Clock $secs))"
    Say ''
    $report = @($errorLines)
    if ($report.Count -eq 0 -and (Test-Path $logFile)) {
        $report = @(Get-Content $logFile | Where-Object { $_ -notmatch '^\s+Building \[' } | Select-Object -Last 40)
    }
    foreach ($line in $report) { Say $line }
    if (($report -join "`n") -match 'failed to remove file .*larp\.exe') {
        Say ''
        Say "  ${YELLOW}larp.exe was locked: the game started while it built. Close it and run Build.cmd again.$R0"
    }
    if (-not $isDemo) { Say ''; Say "  ${GREY}Full cargo output: $logFile$R0" }
    Quit $exitCode
}

if (-not $isDemo -and $compiled -gt 0) {
    Set-Content -Path $stats -Value $secs.ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)
}
$host.UI.RawUI.WindowTitle = "$name - built"
Say "  ${GREEN}${BOLD}Built$R0 in $(Clock $secs): $total crates, $compiled compiled, $warnings warning(s)."
if ($isDemo) {
    Say "  ${GREY}Demo: nothing was compiled.$R0"
} else {
    if ($compiled -eq 0) { Say "  ${GREY}Already up to date.$R0" }
    $f = Get-Item $exe
    Say ("  $exe " + ('({0:0.0} MB)' -f ($f.Length / 1MB)))
    $launcher = Join-Path $root 'trainer\steam-launcher.rs'
    if (Test-Path $launcher) {
        Push-Location $root
        & rustc --edition 2024 -O -C strip=symbols -C link-arg=/DEBUG:NONE -o (Join-Path $root 'Play-Test.exe') $launcher
        $built = $LASTEXITCODE -eq 0
        Pop-Location
        if ($built) { Say "  ${GREY}Play-Test.exe (for Steam) is beside Play-Test.cmd.$R0" }
        else { Say "  ${YELLOW}Play-Test.exe (for Steam) did not build; Play-Test.cmd still works.$R0" }
    }
}
Quit 0
