param([switch]$Installer)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
# The finished program would otherwise name this PC's user folder in its error messages.
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$PSScriptRoot=sandio$([char]31)--remap-path-prefix=$HOME=~"
cargo build --locked --release
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$env:CARGO_ENCODED_RUSTFLAGS = $null
$inputs = (Get-Content -LiteralPath 'target/release/sandio-desktop.d' -Raw).Replace('\ ', ' ').Replace('/', '\')
if (!$inputs.Contains("$PSScriptRoot\src\main.rs")) {
    throw 'Cargo used a different source tree. Rebuild this package in its own target directory.'
}
$stage = Join-Path $PSScriptRoot 'target/Sandio-0.17'
New-Item -ItemType Directory -Force -Path "$stage/source/assets", "$stage/source/installer", 'dist' | Out-Null
Copy-Item -LiteralPath 'target/release/sandio-desktop.exe' -Destination "$stage/Sandio.exe" -Force
$engine = "$stage/Sandio-Peer.exe"
Push-Location -LiteralPath 'peer'
try {
    npm.cmd ci --prefer-offline --no-audit --no-fund --include=dev
    if ($LASTEXITCODE -ne 0) { throw 'Sandio-Peer install from package-lock.json failed' }
    $built = 'dist/win32-x64/Sandio-Peer.exe'
    if (Test-Path -LiteralPath $built) { Remove-Item -LiteralPath $built }
    node node_modules/bare-build/bin.js --host win32-x64 --format executable --base . --name Sandio-Peer --out dist index.js
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $built -PathType Leaf)) {
        throw 'Sandio-Peer build failed or did not produce Sandio-Peer.exe'
    }
    Copy-Item -LiteralPath $built -Destination $engine -Force
    $probe = @'
const { spawn } = require('node:child_process')
const crypto = require('hypercore-crypto')
const { Decoder, encode } = require('./lib/ipc')
const child = spawn(process.argv[2], [], { windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'] })
const seed = crypto.randomBytes(32)
const key = Buffer.from(crypto.keyPair(seed).publicKey).toString('hex')
let ready = false, initialized = false, quit = false
const decoder = new Decoder((kind, link, data) => {
  if (kind !== 0) throw Error('Unexpected engine packet')
  if (data.e === 'ready') ready = data.key === key
  if (data.e === 'reply' && data.n === 1) initialized = data.ok === true
  if (data.e === 'reply' && data.n === 2) quit = data.ok === true
})
const timer = setTimeout(() => { child.kill(); throw Error('Sandio-Peer timed out') }, 15000)
child.stdout.on('data', chunk => decoder.push(chunk))
child.on('close', code => {
  clearTimeout(timer)
  decoder.end()
  if (code !== 0 || !ready || !initialized || !quit) throw Error('Invalid Sandio-Peer startup or reply')
})
child.stdin.write(encode(0, 0, { c: 'init', n: 1, v: 1, seed: Buffer.from(seed).toString('hex'),
  rooms: [], active: null, lan: false, bootstrap: [] }))
child.stdin.write(encode(0, 0, { c: 'quit', n: 2 }))
'@
    $probe | node - $engine
    if ($LASTEXITCODE -ne 0) { throw 'Sandio-Peer.exe failed to start and answer init and quit' }
} finally {
    Pop-Location
}
$length = (Get-Item -LiteralPath "$stage/Sandio.exe").Length
$peerLength = (Get-Item -LiteralPath $engine).Length
if ($length -lt 1 -or $length -gt 48MB -or $peerLength -lt 1 -or $peerLength -gt 96MB) {
    throw 'Invalid update size. Maximum Sandio.exe 48 MiB, Sandio-Peer.exe 96 MiB.'
}
# The private key stays in the release user's Windows key store.
$record = '{}'
$keyName = 'Sandio.LanRelease.v1'
if ([Security.Cryptography.CngKey]::Exists($keyName)) {
    $key = [Security.Cryptography.CngKey]::Open($keyName)
    $signer = [Security.Cryptography.ECDsaCng]::new($key)
    try {
        $pub = $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
        if ([Convert]::ToBase64String([byte[]](@(4)+$pub[8..71])) -cne (Get-Content -LiteralPath 'src/release.pub' -Raw).Trim()) { throw 'Wrong release key' }
        if ((Get-Content -LiteralPath 'Cargo.toml' -Raw) -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') {throw 'Missing version'}
        $version = [version]$Matches[1]
        $digest = (Get-FileHash -LiteralPath "$stage/Sandio.exe" -Algorithm SHA256).Hash
        $peerDigest = (Get-FileHash -LiteralPath $engine -Algorithm SHA256).Hash
        $message = "Sandio-Windows-x64/v2`n$version`n$length`n$digest`n$peerLength`n$peerDigest"
        $sig = $signer.SignData([Text.Encoding]::UTF8.GetBytes($message), [Security.Cryptography.HashAlgorithmName]::SHA256)
        $record = [ordered]@{
            version=@($version.Major,$version.Minor,$version.Build)
            app=@{length=$length;sha256=$digest}
            peer=@{length=$peerLength;sha256=$peerDigest}
            signature=[Convert]::ToBase64String($sig)
        } | ConvertTo-Json -Compress
    } finally {
        $signer.Dispose()
        $key.Dispose()
    }
} else { Write-Warning 'Release key unavailable. This build cannot participate in peer updates.' }
[IO.File]::WriteAllText("$stage/Sandio.release", $record)
Copy-Item -LiteralPath 'START HERE.txt','THIRD-PARTY.md','LICENSE','GPUI-LICENSE.txt' -Destination $stage -Force
Copy-Item -LiteralPath 'installer/Sandio.iss','installer/compile.ps1','installer/mark.png','installer/lake.png' -Destination "$stage/source/installer" -Force
Copy-Item -LiteralPath 'assets/lake.svg','assets/icon.rc','assets/sandio.ico' -Destination "$stage/source/assets" -Force
Copy-Item -LiteralPath 'src','tests','docs' -Destination "$stage/source" -Recurse -Force
New-Item -ItemType Directory -Force -Path "$stage/source/peer" | Out-Null
Copy-Item -LiteralPath 'peer/index.js','peer/package.json','peer/package-lock.json','peer/lib','peer/test','peer/licenses.js','peer/NATIVE-LICENSES.txt' -Destination "$stage/source/peer" -Recurse -Force
Copy-Item -LiteralPath 'Cargo.toml','Cargo.lock','build.rs','README.md','CHANGELOG.md','package.ps1','START HERE.txt','THIRD-PARTY.md','LICENSE','GPUI-LICENSE.txt' -Destination "$stage/source" -Force
$cache = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME/.cargo" }
$tree = cargo tree --locked --offline --target x86_64-pc-windows-msvc --prefix none --edges normal -f '{p} | {l}'
if ($LASTEXITCODE -ne 0) { throw 'Could not list dependencies' }
$notices = foreach ($dep in ($tree | ForEach-Object { $_.Replace(' (*)','') } | Sort-Object -Unique)) {
    if ($dep -match '^([A-Za-z0-9_-]+) v([^ ]+) \|') {
        $crate = "$($Matches[1])-$($Matches[2])"
        "----- $dep -----"
        Get-Item -Path "$cache/registry/src/*/$crate" |
            ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -File } |
            Where-Object { $_.Name -match '^(LICENSE|COPYING|NOTICE)' } |
            ForEach-Object { Get-Content -LiteralPath $_.FullName -Raw -Encoding utf8 }
    }
}
$notices | Set-Content -LiteralPath "$stage/DEPENDENCIES.txt" -Encoding utf8
node peer/licenses.js $engine "$stage/DEPENDENCIES.txt"
if ($LASTEXITCODE -ne 0) { throw 'Could not list the licences of Sandio-Peer.exe' }
# Copy the app-local runtime from the Visual Studio redistributable directory.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$runtime = & $vswhere -products '*' -all -find 'VC\Redist\MSVC\**\x64\Microsoft.VC*.CRT\vcruntime140.dll' |
    Where-Object { $_ -match '\\MSVC\\[\d.]+\\x64\\Microsoft\.VC\d+\.CRT\\vcruntime140\.dll$' } |
    Sort-Object { [version]([IO.FileInfo]$_).VersionInfo.FileVersion } -Descending |
    Select-Object -First 1
if (!$runtime) { throw 'Missing x64 Visual C++ runtime' }
$runtime2 = Join-Path (Split-Path -Parent $runtime) 'vcruntime140_1.dll'
Copy-Item -LiteralPath $runtime,$runtime2,'Retro.html' -Destination $stage -Force
Copy-Item -LiteralPath 'Retro.html' -Destination "$stage/source" -Force
if ($Installer) {
    & "$PSScriptRoot/installer/compile.ps1"
    return
}
New-Item -ItemType Directory -Force -Path 'dist/Sandio-0.17' | Out-Null
Copy-Item -LiteralPath "$stage/Sandio.exe","$engine","$stage/Sandio.release",$runtime,$runtime2,'Retro.html' -Destination 'dist/Sandio-0.17' -Force
tar.exe -a -cf dist/Sandio-0.17-Windows-x64.zip -C $stage Sandio.exe Sandio-Peer.exe Sandio.release vcruntime140.dll vcruntime140_1.dll Retro.html 'START HERE.txt' LICENSE THIRD-PARTY.md GPUI-LICENSE.txt DEPENDENCIES.txt source
if ($LASTEXITCODE -ne 0) { throw 'Packaging failed' }
