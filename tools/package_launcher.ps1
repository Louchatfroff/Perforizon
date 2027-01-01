$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Name = "Perforizon-launcher-windows-x64"
$Target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "launcher\target" }
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$env:CL = "/d1trimfile:$CargoHome\ $env:CL"
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$CargoHome=cargo", "--remap-path-prefix=$Root=perforizon", "--remap-path-prefix=\\?\$Root=perforizon") -join [char]0x1f
Set-Location (Join-Path $Root "launcher")
cargo build --release --locked --bin horizon-launcher
if ($LASTEXITCODE -ne 0) { throw "launcher build failed" }



$Stage = Join-Path $Root "dist\$Name"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force $Stage | Out-Null
Copy-Item (Join-Path $Target "release\horizon-launcher.exe"), (Join-Path $Root "LICENSE"), (Join-Path $Root "THIRD_PARTY_NOTICES.md") $Stage
Copy-Item (Join-Path $Root "NOTICE") (Join-Path $Stage "NOTICE.txt")
Copy-Item -Recurse (Join-Path $Root "LICENSES") $Stage



$Text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes((Join-Path $Stage "horizon-launcher.exe"))).Replace('\', '/')
if ($Text.IndexOf($env:USERPROFILE.Replace('\', '/'), [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "horizon-launcher.exe holds this computer's user folder" }



Compress-Archive -Force -Path (Join-Path $Stage "*") -DestinationPath "$Stage.zip"
Write-Host "Wrote $Stage.zip"
