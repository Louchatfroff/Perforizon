$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$Short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($env:USERPROFILE).ShortPath
$ShortCargoHome = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($CargoHome).ShortPath



function Get-RemapFlags([string]$Root, [string]$Target) {
    @("--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$CargoHome=cargo", "--remap-path-prefix=$Root=perforizon", "--remap-path-prefix=\\?\$Root=perforizon", "--remap-path-prefix=$Target=target", "--remap-path-prefix=$($Target.Replace('\', '/'))=target")
}



function Test-UserFolder([string]$Path) {
    $Bytes = [IO.File]::ReadAllBytes($Path)
    $Text = [Text.Encoding]::GetEncoding(28591).GetString($Bytes).Replace("`0", "").Replace('\', '/')
    foreach ($Folder in $env:USERPROFILE, $Short) {
        if ($Text.IndexOf($Folder.Replace('\', '/'), [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
    }
    return $false
}



$env:CL = "/d1trimfile:$CargoHome\ /d1trimfile:$ShortCargoHome\ $env:CL"
