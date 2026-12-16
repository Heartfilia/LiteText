# CI-only Mesa software OpenGL. Never place DLLs in target/ or release packages.
param([Parameter(Mandatory=$true)][string]$Binary, [ValidateSet('amd64','arm64')][string]$Arch = 'amd64')
$ErrorActionPreference = 'Stop'
# Mesa uses x64 in its own asset names.
$mesaArch = if ($Arch -eq 'amd64') { 'x64' } else { $Arch }
$version = '26.3.2'
$sha256 = @{
    amd64 = '904093888e5ddd8a07388929341a75499f45ff6c5c2927fe2ad071a6ad004de8'
    arm64 = 'b71d3817287eb3ef0f4306b777f68a11e3674e9c1e869e5c83717b60adc15576'
}[$Arch]
$work = Join-Path $env:RUNNER_TEMP ('litetext-smoke-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
$archive = Join-Path $work 'mesa.7z'
Invoke-WebRequest -Uri "https://github.com/mmozeiko/build-mesa/releases/download/$version/mesa-llvmpipe-$mesaArch-$version.7z" -OutFile $archive -MaximumRetryCount 3
if ((Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $sha256) {
    throw 'Mesa archive SHA-256 mismatch'
}
$mesa = Join-Path $work 'mesa'
& 7z x $archive "-o$mesa" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Mesa extraction failed' }
$gl = @(Get-ChildItem -LiteralPath $mesa -Filter 'opengl32.dll' -File -Recurse)
if ($gl.Count -ne 1) { throw "Expected a single Mesa $Arch OpenGL DLL" }
$runtime = $gl[0].DirectoryName
$launch = Join-Path $work 'launch'
New-Item -ItemType Directory -Path $launch | Out-Null
Copy-Item -LiteralPath (Resolve-Path $Binary).Path -Destination (Join-Path $launch 'litetext.exe')
Get-ChildItem -LiteralPath $runtime -Filter '*.dll' | Copy-Item -Destination $launch
"LITETEXT_SMOKE_BINARY=$(Join-Path $launch 'litetext.exe')" >> $env:GITHUB_ENV
'GALLIUM_DRIVER=llvmpipe' >> $env:GITHUB_ENV
'LIBGL_ALWAYS_SOFTWARE=1' >> $env:GITHUB_ENV
Write-Host "Prepared isolated Mesa $version software-rendered smoke binary"
