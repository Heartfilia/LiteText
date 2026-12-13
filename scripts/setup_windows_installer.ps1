# Install the same compiler and Simplified Chinese messages on both runner images.
# The latter are an upstream, unofficial translation not shipped in Inno Setup 6.
$ErrorActionPreference = 'Stop'
$tools = Join-Path $env:RUNNER_TEMP 'litetext-inno'
New-Item -ItemType Directory -Path $tools -Force | Out-Null
function Download-Verified($uri, $file, $sha256) {
    Invoke-WebRequest -Uri $uri -OutFile $file -MaximumRetryCount 3
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $sha256) {
        throw "SHA-256 mismatch for $uri"
    }
}
$setup = Join-Path $tools 'innosetup-6.7.3.exe'
Download-Verified 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_3/innosetup-6.7.3.exe' $setup '9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732'
$messages = Join-Path $tools 'ChineseSimplified.isl'
Download-Verified 'https://raw.githubusercontent.com/jrsoftware/issrc/is-6_7_3/Files/Languages/Unofficial/ChineseSimplified.isl' $messages '7d544b9bb1d142cfa11f2e5d3cc8abe2e55f8e066c5124e3772675aa236e1278'
$compiler = Join-Path $tools 'compiler'
$process = Start-Process -FilePath $setup -Wait -PassThru -ArgumentList @('/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', ('/DIR="' + $compiler + '"'))
$iscc = Join-Path $compiler 'ISCC.exe'
if ($process.ExitCode -ne 0 -or !(Test-Path -LiteralPath $iscc)) { throw 'Inno Setup installation failed' }
# Use the SDK resource compiler even outside a Visual Studio developer prompt.
$rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe" | Sort-Object FullName -Descending | Select-Object -First 1
if (!$rc) { throw 'Missing Windows SDK resource compiler' }
"LITETEXT_RC=$($rc.FullName)" >> $env:GITHUB_ENV
"LITETEXT_ISCC=$iscc" >> $env:GITHUB_ENV
"LITETEXT_CHINESE_ISL=$messages" >> $env:GITHUB_ENV
