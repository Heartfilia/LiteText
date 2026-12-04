# CI-only Mesa software OpenGL. Never place DLLs in target/ or release packages.
param([Parameter(Mandatory=$true)][string]$Binary)
$ErrorActionPreference = 'Stop'
$version = '26.3.1'
$sha256 = '64e84cf13d67dd354640bf443ed0445e6a83afd06a5729f0750b3744d633b3f1'
$work = Join-Path $env:RUNNER_TEMP ('litetext-smoke-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$archive = Join-Path $work 'mesa.7z'
Invoke-WebRequest -Uri "https://github.com/pal1000/mesa-dist-win/releases/download/$version/mesa3d-$version-release-msvc.7z" -OutFile $archive
if ((Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $sha256) {
    throw 'Mesa archive SHA-256 mismatch'
}
$mesa = Join-Path $work 'mesa'
& 7z x $archive "-o$mesa" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Mesa extraction failed' }
$runtime = Join-Path $mesa 'x64'
if (!(Test-Path (Join-Path $runtime 'opengl32.dll'))) { throw 'Mesa x64 OpenGL DLL missing' }
$launch = Join-Path $work 'launch'
New-Item -ItemType Directory -Path $launch | Out-Null
Copy-Item -LiteralPath (Resolve-Path $Binary).Path -Destination (Join-Path $launch 'litetext.exe')
Get-ChildItem -LiteralPath $runtime -Filter '*.dll' | Copy-Item -Destination $launch
"LITETEXT_SMOKE_BINARY=$(Join-Path $launch 'litetext.exe')" >> $env:GITHUB_ENV
'GALLIUM_DRIVER=llvmpipe' >> $env:GITHUB_ENV
'LIBGL_ALWAYS_SOFTWARE=1' >> $env:GITHUB_ENV
Write-Host "Prepared isolated Mesa $version software-rendered smoke binary"
