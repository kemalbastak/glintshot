param(
  [Parameter(Mandatory)][string]$Application,
  [Parameter(Mandatory)][string]$Logs
)

$ErrorActionPreference = 'Stop'
$StartLimitSeconds = 120
$SettleSeconds = 5

function Get-WebView([string]$Condition) {
  Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe' AND $Condition" |
    Select-Object -First 1
}

$watch = [System.Diagnostics.Stopwatch]::StartNew()
$app = Start-Process (Resolve-Path $Application).Path -PassThru `
  -RedirectStandardOutput "$Logs\app.out.log" -RedirectStandardError "$Logs\app.err.log"
$null = $app.Handle
try {
  $browser = $null
  $page = $null
  while (-not $page -and -not $app.HasExited -and $watch.Elapsed.TotalSeconds -lt $StartLimitSeconds) {
    Start-Sleep -Milliseconds 200
    if (-not $browser) {
      $browser = Get-WebView "ParentProcessId = $($app.Id)"
      if ($browser) { Write-Output "WebView2 started after $($watch.ElapsedMilliseconds) ms" }
    } else {
      $page = Get-WebView "ParentProcessId = $($browser.ProcessId) AND CommandLine LIKE '%--type=renderer%'"
      if ($page) { Write-Output "first page process after $($watch.ElapsedMilliseconds) ms" }
    }
  }
  if ($app.HasExited) {
    Write-Output "the app ended with code $($app.ExitCode) after $($watch.ElapsedMilliseconds) ms"
  } elseif (-not $page) {
    Write-Output "no page process within $StartLimitSeconds s"
  }
  Start-Sleep -Seconds $SettleSeconds
  $appLogs = "$env:APPDATA\app.glintshot.Glintshot\logs\*"
  & "$PSScriptRoot\windows-state.ps1" -Title 'app without a driver' `
    -Logs "$Logs\app.*.log", $appLogs -Screenshot:(-not $page)
} finally {
  if (-not $app.HasExited) {
    taskkill /PID $app.Id /T /F | Out-Null
    $null = $app.WaitForExit(10000)
  }
}
