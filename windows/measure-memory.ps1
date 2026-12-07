param(
    [ValidateSet('SwiftFox', 'Chrome', 'Edge')]
    [string]$Browser = 'SwiftFox',
    [string]$ProfilePath,
    [string]$Label = 'snapshot',
    [string]$CsvPath
)

$ErrorActionPreference = 'Stop'
$browserExe = @{ SwiftFox = 'swiftfox'; Chrome = 'chrome'; Edge = 'msedge' }[$Browser]
$profiles = if ($ProfilePath) {
    @([IO.Path]::GetFullPath($ProfilePath).TrimEnd('\'))
} elseif ($Browser -eq 'SwiftFox') {
    @(
        (Join-Path $env:LOCALAPPDATA 'SwiftFox\WebView2'),
        (Join-Path $env:LOCALAPPDATA 'SwiftFox\WebView2-Incognito')
    )
} else {
    throw 'Pass -ProfilePath and launch the browser with the same --user-data-dir.'
}
if ($Browser -eq 'SwiftFox') {
    $profiles = @($profiles) + @($profiles | ForEach-Object { Join-Path $_ 'EBWebView' })
}

$filter = "Name = '$browserExe.exe'"
if ($Browser -eq 'SwiftFox') {
    $filter += " OR Name = 'msedgewebview2.exe'"
}
$processes = @(Get-CimInstance Win32_Process -Filter $filter)
$included = [System.Collections.Generic.HashSet[int]]::new()
$roots = @($processes | Where-Object {
    if ($Browser -eq 'SwiftFox' -and $_.Name -eq 'swiftfox.exe') {
        return $true
    }
    # Seed the tree with browser processes using the requested user-data directory.
    $arg = [regex]::Match([string]$_.CommandLine, '(?:^|\s)(?:"--user-data-dir=([^"]+)"|--user-data-dir=(?:"([^"]+)"|([^\s"]+)))')
    if ($arg.Success) {
        $directory = ($arg.Groups[1..3] | Where-Object Success | Select-Object -First 1).Value
        return $profiles -contains $directory.TrimEnd('\')
    }
    return $false
})
foreach ($root in $roots) {
    [void]$included.Add($root.ProcessId)
}
do {
    $count = $included.Count
    foreach ($item in $processes) {
        if ($included.Contains($item.ParentProcessId)) {
            [void]$included.Add($item.ProcessId)
        }
    }
} while ($included.Count -gt $count)

if ($included.Count -eq 0) {
    throw "No matching $Browser processes are running."
}
$stats = @(Get-Process -Id @($included) -ErrorAction SilentlyContinue)
if ($stats.Count -eq 0) {
    throw "The matching $Browser processes exited during sampling."
}
$privateBytes = ($stats | Measure-Object PrivateMemorySize64 -Sum).Sum
$workingSet = ($stats | Measure-Object WorkingSet64 -Sum).Sum
$result = [pscustomobject]@{
    Timestamp = Get-Date -Format o
    Browser = $Browser
    Label = $Label
    Processes = $stats.Count
    PrivateMiB = [math]::Round($privateBytes / 1MB, 1)
    WorkingSetMiB = [math]::Round($workingSet / 1MB, 1)
}
if ($CsvPath) {
    $result | Export-Csv -Path $CsvPath -Append -NoTypeInformation -Encoding UTF8
}
$result
