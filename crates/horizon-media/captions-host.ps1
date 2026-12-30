param(
    [Parameter(Mandatory = $true)][ValidateSet("register", "unregister")][string]$Action,
    [string]$Relay = (Join-Path $PSScriptRoot "perforizon-captions.exe")
)
$ErrorActionPreference = "Stop"
$Name = "com.perforizon.captions"
$Browsers = @{
    "Google\Chrome"  = "chromium"
    "Microsoft\Edge" = "chromium"
    "Mozilla"        = "firefox"
}
$Allowed = @{
    chromium = @{ allowed_origins = @("chrome-extension://lllcagcjbjnokclmcigflgodgfmnnnig/") }
    firefox  = @{ allowed_extensions = @("captions@perforizon") }
}



if ($Action -eq "register") {
    $Relay = (Resolve-Path -LiteralPath $Relay).ProviderPath
}
foreach ($Kind in $Allowed.Keys) {
    $Manifest = Join-Path $PSScriptRoot "$Name.$Kind.json"
    if ($Action -eq "register") {
        $Json = $Allowed[$Kind] + @{ name = $Name; description = "Perforizon captions relay"; path = $Relay; type = "stdio" }
        [IO.File]::WriteAllText($Manifest, (ConvertTo-Json $Json), (New-Object Text.UTF8Encoding $false))
    } elseif (Test-Path -LiteralPath $Manifest) {
        Remove-Item -LiteralPath $Manifest
    }
}
foreach ($Browser in $Browsers.Keys) {
    $Key = "HKCU:\Software\$Browser\NativeMessagingHosts\$Name"
    if ($Action -eq "register") {
        New-Item -Path $Key -Force | Out-Null
        Set-Item -Path $Key -Value (Join-Path $PSScriptRoot "$Name.$($Browsers[$Browser]).json")
    } elseif (Test-Path $Key) {
        Remove-Item -Path $Key
    }
}
Write-Host "Done: $Action $Name for Chrome, Edge and Firefox (this Windows user only)."
