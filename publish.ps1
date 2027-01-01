# Puts a finished version on GitHub, where every Sandio looks for updates.
# Run package.ps1 -Installer and build the phone app first. Needs the GitHub CLI, signed in.
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
$root = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
if ((Get-Content -LiteralPath "$root/Cargo.toml" -Raw) -notmatch '(?m)^version\s*=\s*"((\d+\.\d+)\.\d+)"') { throw 'Missing version' }
$version, $short = $Matches[1], $Matches[2]
$stage = "$root/target/Sandio-$short"
$record = Get-Content -LiteralPath "$stage/Sandio.release" -Raw | ConvertFrom-Json
if (!$record.signature -or ($record.version -join '.') -ne $version) { throw "Sandio.release is not signed for $version. Installed copies would refuse it." }
foreach ($part in @(@('Sandio.exe', $record.app), @('Sandio-Peer.exe', $record.peer))) {
    if ((Get-FileHash -LiteralPath "$stage/$($part[0])" -Algorithm SHA256).Hash -ne $part[1].sha256) { throw "$($part[0]) is not the signed one" }
}
$gradle = Get-Content -LiteralPath "$root/android/app/build.gradle.kts" -Raw
if ($gradle -notmatch "versionName = `"$([regex]::Escape($version))`"") { throw "The phone app is not $version" }
if ($gradle -notmatch 'versionCode = (\d+)') { throw 'Missing versionCode' }
$code = [int]$Matches[1]
$out = "$root/dist/release-$version"
New-Item -ItemType Directory -Force -Path $out | Out-Null
Copy-Item -LiteralPath "$stage/Sandio.exe", "$stage/Sandio-Peer.exe", "$stage/Sandio.release", "$root/dist/Sandio-Setup-$version-x64.exe" -Destination $out -Force
Copy-Item -LiteralPath "$root/android/app/build/outputs/apk/release/app-release.apk" -Destination "$out/Sandio.apk" -Force
Copy-Item -LiteralPath "$root/RELEASE.txt" -Destination "$out/notes.txt" -Force
$apk = Get-Item -LiteralPath "$out/Sandio.apk"
$phone = [ordered]@{ version = $version; code = $code; size = $apk.Length; sha256 = (Get-FileHash -LiteralPath $apk.FullName -Algorithm SHA256).Hash.ToLower() }
[IO.File]::WriteAllText("$out/Sandio-android.json", ($phone | ConvertTo-Json -Compress))
$lines = Get-Content -LiteralPath "$root/RELEASE.txt" -Encoding utf8 | Where-Object { $_.Trim() } | ForEach-Object { "- $_" }
$page = @("**Windows:** download and run ``Sandio-Setup-$version-x64.exe``", '', '**Android:** download and open `Sandio.apk`', '',
    'Sandio updates itself after that. The other files are for the updater.', '', '## New', '') + $lines
[IO.File]::WriteAllLines("$out/page.md", $page)
Get-ChildItem -LiteralPath $out | Select-Object Name, Length
if ($DryRun) { return }
# The release only becomes visible once every file is there.
$files = 'Sandio.exe', 'Sandio-Peer.exe', 'Sandio.release', "Sandio-Setup-$version-x64.exe", 'Sandio.apk', 'Sandio-android.json', 'notes.txt' | ForEach-Object { "$out/$_" }
gh release create "v$version" $files --repo whezzywee/sandio --target main --title "Sandio $version" --notes-file "$out/page.md"
if ($LASTEXITCODE -ne 0) { throw 'Publishing failed' }
