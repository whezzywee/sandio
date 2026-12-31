# Invoked by package.ps1 -Installer after the release and source have been staged.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$toolDir = Join-Path $root 'target/tooling/inno-6.7.3'
$archive = Join-Path $toolDir 'compiler.zip'
$digest = 'F780898E402FF80612CC8D9FCB8C6E02932BD1CB4C900FFDAA31F9341CFB49F4'
New-Item -ItemType Directory -Force -Path $toolDir | Out-Null
if (!(Test-Path -LiteralPath $archive)) {
    $url = 'https://api.nuget.org/v3-flatcontainer/tools.innosetup/6.7.3/tools.innosetup.6.7.3.nupkg'
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $archive
}
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $digest) {
    throw "The installer compiler package failed its SHA256 check: $archive"
}
Expand-Archive -LiteralPath $archive -DestinationPath "$toolDir/tools" -Force
$compiler = Join-Path $toolDir 'tools/tools/ISCC.exe'


$manifest = Get-Content -LiteralPath "$root/Cargo.toml" -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing Sandio version.' }
$version = $Matches[1]
& $compiler /Qp "/DAppVersionNumber=$version" "$PSScriptRoot/Sandio.iss"
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup compilation failed.' }
Get-Item -LiteralPath "$root/dist/Sandio-Setup-$version-x64.exe"
