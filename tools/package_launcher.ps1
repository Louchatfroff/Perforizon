$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Name = "Perforizon-launcher-windows-x64"
$Target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "launcher\target" }
. (Join-Path $PSScriptRoot "package_paths.ps1")
$env:CARGO_ENCODED_RUSTFLAGS = (Get-RemapFlags $Root $Target) -join [char]0x1f
Set-Location (Join-Path $Root "launcher")
cargo build --release --locked --bin horizon-launcher
if ($LASTEXITCODE -ne 0) { throw "launcher build failed" }



$Stage = Join-Path $Root "dist\$Name"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force $Stage | Out-Null
Copy-Item (Join-Path $Target "release\horizon-launcher.exe"), (Join-Path $Root "LICENSE"), (Join-Path $Root "THIRD_PARTY_NOTICES.md") $Stage
Copy-Item (Join-Path $Root "NOTICE") (Join-Path $Stage "NOTICE.txt")
Copy-Item -Recurse (Join-Path $Root "LICENSES") $Stage



if (Test-UserFolder (Join-Path $Stage "horizon-launcher.exe")) { throw "horizon-launcher.exe holds this computer's user folder" }



Compress-Archive -Force -Path (Join-Path $Stage "*") -DestinationPath "$Stage.zip"
Write-Host "Wrote $Stage.zip"
