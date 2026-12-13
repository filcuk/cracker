# Set up the cracker dev environment on Windows 10/11.
# Idempotent: safe to re-run. Usage (PowerShell): .\scripts\setup-windows.ps1
# Uses winget. WebView2 ships with Windows 10/11, so it is not installed here.
$ErrorActionPreference = 'Stop'
$Root = Resolve-Path (Join-Path $PSScriptRoot '..')

function Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Has($cmd) { [bool](Get-Command $cmd -ErrorAction SilentlyContinue) }
function Refresh-Path {
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
                [Environment]::GetEnvironmentVariable('Path', 'User')
}

if (-not (Has 'winget')) { throw 'winget not found. Install "App Installer" from the Microsoft Store.' }

# 1. MSVC build tools (C++ workload) - needed by the Rust MSVC toolchain
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$hasMsvc = (Test-Path $vswhere) -and
    (& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
if (-not $hasMsvc) {
    Step 'Installing Visual Studio Build Tools (C++ workload)'
    winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements `
        --override '--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
} else { Step 'MSVC build tools already installed' }

# 2. Rust via rustup (user-local); version pinned by rust-toolchain.toml
if (-not (Has 'rustup')) {
    Step 'Installing rustup'
    winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
    Refresh-Path
}
Step 'Installing pinned Rust toolchain'
Push-Location $Root; try { rustup toolchain install } finally { Pop-Location }

# 3. Node, major version pinned by .nvmrc (installed via fnm, which reads .nvmrc)
if (-not (Has 'fnm')) {
    Step 'Installing fnm (Node version manager)'
    winget install --id Schniz.fnm -e --accept-source-agreements --accept-package-agreements
    Refresh-Path
}
fnm env --use-on-cd --shell powershell | Out-String | Invoke-Expression
Step 'Installing pinned Node version'
Push-Location $Root
try {
    fnm install
    fnm use
} finally { Pop-Location }

# Hook fnm into the PowerShell profile so `cd` into the repo picks the pinned version.
# Guarded so shells whose PATH predates the install (e.g. editor terminals) don't error.
$oldHook = 'fnm env --use-on-cd --shell powershell | Out-String | Invoke-Expression'
$hook = "if (Get-Command fnm -ErrorAction SilentlyContinue) { $oldHook }"
if (-not (Test-Path $PROFILE)) { New-Item -ItemType File -Force -Path $PROFILE | Out-Null }
$profileText = Get-Content -Raw -Path $PROFILE
if (-not $profileText -or -not $profileText.Contains($hook)) {
    if ($profileText -and $profileText.Contains($oldHook)) {
        # Upgrade the unguarded hook written by earlier versions of this script
        Set-Content -Path $PROFILE -Value $profileText.Replace($oldHook, $hook) -NoNewline
    } else {
        Add-Content -Path $PROFILE -Value "`n$hook"
    }
}

# 4. Project dependencies (local to the repo)
if (Test-Path (Join-Path $Root 'package.json')) {
    Step 'Installing npm dependencies'
    Push-Location $Root; try { npm ci; if ($LASTEXITCODE) { npm install } } finally { Pop-Location }
}

Step 'Done. Open a new terminal (restart your editor if you use its built-in terminal), then: npm run tauri dev'
