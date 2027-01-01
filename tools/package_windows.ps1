param(
    [string]$Profile = "release",
    [switch]$StaticCrt,
    [switch]$SkipBuild
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
$Asset = "Perforizon-windows-x64.zip"
$Target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "target" }
$Version = [regex]::Match((Get-Content -Raw crates\horizon-perforizon\Cargo.toml), '(?m)^version = "(.+?)"').Groups[1].Value

if (-not $SkipBuild) {
    $CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
    $Flags = @("--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$CargoHome=cargo", "--remap-path-prefix=$Root=perforizon", "--remap-path-prefix=\\?\$Root=perforizon")
    if ($StaticCrt) { $Flags += "-Ctarget-feature=+crt-static" }
    $env:CL = "/d1trimfile:$CargoHome\ $env:CL"
    $env:HORIZON_VERSION = $Version
    $env:PERFORIZON_SOURCE_DIR = "perforizon/crates/horizon-client-render"
    $env:CARGO_ENCODED_RUSTFLAGS = $Flags -join [char]0x1f
    cargo build --profile $Profile --locked -p horizon-perforizon --bin horizon-perforizon -p horizon-ctl --bin horizon-ctl -p horizon-prepare --bin horizon-prepare -p horizon-server --bin horizon-server -p horizon-media --bin perforizon-captions
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    Copy-Item -Force "$Target\$Profile\horizon-perforizon.exe" "$Target\$Profile\horizon-client.exe"
    cargo build --release --locked --manifest-path xbox-broadcast\Cargo.toml --target-dir "$Target\xbox-broadcast"
    if ($LASTEXITCODE -ne 0) { throw "xbox-broadcast build failed" }
}

$Out = Join-Path $Target $Profile
$Stage = Join-Path $Root "dist\Perforizon-windows-x64"
$Zip = Join-Path $Root "dist\$Asset"
if (-not $SkipBuild) {
    cargo run --locked -p cargo-horizon-mod -- wasm-std (Join-Path $Out "horizon-wasm-std.wasm")
    if ($LASTEXITCODE -ne 0) { throw "wasm-std build failed" }
}
cargo run --locked -p xtask -- package (Join-Path $Out "horizon-client.exe") $Stage
if ($LASTEXITCODE -ne 0) { throw "xtask package failed (docs/perforizon-install.md, 'Maintainers')" }
python tools\ci\fetch_dxc.py $Stage
if ($LASTEXITCODE -ne 0) { throw "DXC download failed" }
Copy-Item (Join-Path $Root "packaging\windows\PERFORIZON-README.txt") (Join-Path $Stage "README.txt")
Copy-Item (Join-Path $Root "NOTICE") (Join-Path $Stage "NOTICE.txt")
Copy-Item (Join-Path $Root "THIRD_PARTY_NOTICES.md") $Stage
Copy-Item (Join-Path $Root "LICENSE") $Stage
Copy-Item (Join-Path $Target "xbox-broadcast\release\perforizon-xbox-broadcast.exe") $Stage
Copy-Item (Join-Path $Root "xbox-broadcast\README.md") (Join-Path $Stage "LICENSES\XBOX-BROADCAST.md")
Copy-Item (Join-Path $Root "xbox-broadcast\LICENSES\Apache-2.0.txt") (Join-Path $Stage "LICENSES\Apache-2.0-CloudburstMC.txt")
$Captions = Join-Path $Stage "captions"
New-Item -ItemType Directory -Force $Captions | Out-Null
Copy-Item -Force (Join-Path $Out "perforizon-captions.exe"), (Join-Path $Root "crates\horizon-media\captions-host.ps1"), (Join-Path $Root "docs\youtube-captions.md") $Captions
Copy-Item -Force -Recurse (Join-Path $Root "crates\horizon-media\extension") $Captions

$Leaks = Get-ChildItem $Stage -File -Recurse | Where-Object {
    $Text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($_.FullName)).Replace('\', '/')
    $Text.IndexOf($env:USERPROFILE.Replace('\', '/'), [StringComparison]::OrdinalIgnoreCase) -ge 0
}
if ($Leaks) { throw "These files hold this computer's user folder: $($Leaks.Name -join ', ')" }

$Utf8 = New-Object Text.UTF8Encoding $false
$Lines = Get-ChildItem $Stage -File -Recurse | Sort-Object FullName | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLowerInvariant(), $_.FullName.Substring($Stage.Length + 1).Replace('\', '/')
}
[IO.File]::WriteAllText((Join-Path $Stage "SHA256SUMS"), (($Lines -join "`n") + "`n"), $Utf8)

if (Test-Path $Zip) { Remove-Item -Force $Zip }
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Zip

$ZipHash = (Get-FileHash -Algorithm SHA256 $Zip).Hash.ToLowerInvariant()
[IO.File]::WriteAllText((Join-Path $Root "dist\SHA256SUMS"), "$ZipHash  $Asset`n", $Utf8)
Write-Host "Wrote $Zip ($([math]::Round((Get-Item $Zip).Length / 1MB, 1)) MB)"
Write-Host "Wrote dist\SHA256SUMS (upload both to the release; sign it as docs/perforizon-install.md says)"
