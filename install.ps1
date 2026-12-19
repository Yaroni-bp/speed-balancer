# Speed Balancer one-line installer: downloads the latest release installer and launches it.
# Usage: powershell -ep bypass -c "irm https://raw.githubusercontent.com/Yaroni-bp/download-balancer/main/install.ps1|iex"
# Changes no system settings; the official installer asks for UAC itself.

$SbReleaseApi = 'https://api.github.com/repos/Yaroni-bp/download-balancer/releases/latest'
$SbAssetPatterns = @('*_x64-setup.exe', '*-setup.exe')
$SbDigestPrefix = 'sha256:'

function Get-SbLatestAsset {
    $release = Invoke-RestMethod -Uri $SbReleaseApi -UseBasicParsing -Headers @{ 'User-Agent' = 'download-balancer-installer' }
    foreach ($pattern in $SbAssetPatterns) {
        $asset = $release.assets | Where-Object { $_.name -like $pattern } | Select-Object -First 1
        if ($asset) { return $asset }
    }
    throw "No Windows installer (*-setup.exe) found in release $($release.tag_name)."
}

function Save-SbAsset($asset) {
    $target = Join-Path $env:TEMP $asset.name
    $savedProgress = $ProgressPreference
    # The progress bar slows Invoke-WebRequest down dramatically on Windows PowerShell 5.1.
    $ProgressPreference = 'SilentlyContinue'
    try {
        Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $target -UseBasicParsing
    } finally {
        $ProgressPreference = $savedProgress
    }
    return $target
}

function Test-SbDownload($asset, $path) {
    $actualSize = (Get-Item -LiteralPath $path).Length
    if ($actualSize -ne [long]$asset.size) {
        throw "Size mismatch: expected $($asset.size) bytes, got $actualSize."
    }
    # GitHub publishes "sha256:<hex>" for newer assets; older ones have no digest.
    $digest = [string]$asset.digest
    if (-not $digest.StartsWith($SbDigestPrefix)) { return }
    $expected = $digest.Substring($SbDigestPrefix.Length)
    $actual = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
    if ($actual -ne $expected) {
        throw "SHA-256 mismatch: expected $expected, got $actual."
    }
    Write-Host 'SHA-256 verified.'
}

function Install-SpeedBalancer {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    Write-Host 'Looking up the latest Speed Balancer release...'
    $asset = Get-SbLatestAsset
    Write-Host "Downloading $($asset.name) ($([math]::Round($asset.size / 1MB, 1)) MB)..."
    $path = Save-SbAsset $asset
    Test-SbDownload $asset $path
    Write-Host 'Starting the installer...'
    Start-Process -FilePath $path -Wait
    Write-Host 'Done. Speed Balancer is installed - find it in the Start menu.'
}

# No `exit`: under `iex` it would close the user's shell, so errors are reported and we return.
try {
    Install-SpeedBalancer
} catch {
    Write-Host "Install failed: $($_.Exception.Message)" -ForegroundColor Red
    Write-Host 'Download the installer manually: https://github.com/Yaroni-bp/download-balancer/releases/latest'
}
