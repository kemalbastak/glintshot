param(
  [Parameter(Mandatory)][string]$Title,
  [string[]]$Logs = @(),
  [switch]$Screenshot
)

$ErrorActionPreference = 'Continue'
$MaxLogLines = 600
$MaxLineLength = 600
$ScreenshotWidth = 1280
$ScreenshotQuality = 45
$Base64LineLength = 4000

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Smoke -Name Desktop -MemberDefinition @'
public delegate bool Visit(IntPtr window, IntPtr state);
[DllImport("user32.dll")]
public static extern bool EnumWindows(Visit visit, IntPtr state);
[DllImport("user32.dll")]
public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern int GetWindowText(IntPtr window, System.Text.StringBuilder text, int size);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern int GetClassName(IntPtr window, System.Text.StringBuilder text, int size);
[DllImport("user32.dll")]
public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);

public static string[] Windows() {
  var found = new System.Collections.Generic.List<string>();
  EnumWindows(delegate (IntPtr window, IntPtr state) {
    var title = new System.Text.StringBuilder(256);
    var kind = new System.Text.StringBuilder(256);
    uint process;
    GetWindowText(window, title, title.Capacity);
    GetClassName(window, kind, kind.Capacity);
    GetWindowThreadProcessId(window, out process);
    var shown = IsWindowVisible(window) ? "visible" : "hidden";
    if (shown == "visible" || title.Length > 0) {
      found.Add(process + " " + shown + " [" + kind + "] " + title);
    }
    return true;
  }, IntPtr.Zero);
  return found.ToArray();
}
'@

function Write-Group([string]$Name, [scriptblock]$Body) {
  Write-Output "::group::$Name"
  try {
    & $Body
  } catch {
    Write-Output "failed: $_"
  }
  Write-Output '::endgroup::'
}

function Limit-Line([string]$Line) {
  $Line.Substring(0, [Math]::Min($MaxLineLength, $Line.Length))
}

Write-Group "$Title, processes" {
  Get-CimInstance Win32_Process |
    Where-Object { $_.Name -match 'glintshot|msedge|tauri-driver|WerFault' } |
    ForEach-Object {
      Write-Output "$($_.ProcessId) parent $($_.ParentProcessId) session $($_.SessionId) $($_.Name)"
      Write-Output "  $(Limit-Line "$($_.CommandLine)")"
    }
}

Write-Group "$Title, windows" {
  [Smoke.Desktop]::Windows()
}

Write-Group "$Title, screens" {
  Write-Output "interactive $([Environment]::UserInteractive)"
  [System.Windows.Forms.Screen]::AllScreens |
    ForEach-Object { Write-Output "$($_.DeviceName) $($_.Bounds) primary $($_.Primary)" }
}

foreach ($log in Get-ChildItem -Path $Logs -File -ErrorAction SilentlyContinue) {
  Write-Group "$Title, $($log.Name), $($log.Length) bytes" {
    Get-Content $log.FullName -Tail $MaxLogLines | ForEach-Object { Limit-Line $_ }
  }
}

if ($Screenshot) {
  Write-Group "$Title, desktop as base64 of a JPEG" {
    $area = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $desktop = [System.Drawing.Bitmap]::new($area.Width, $area.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($desktop)
    $graphics.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $width = [Math]::Min($ScreenshotWidth, $area.Width)
    $height = [int]($area.Height * $width / $area.Width)
    $scaled = [System.Drawing.Bitmap]::new($desktop, $width, $height)
    $jpeg = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() |
      Where-Object MimeType -EQ 'image/jpeg'
    $options = [System.Drawing.Imaging.EncoderParameters]::new(1)
    $options.Param[0] = [System.Drawing.Imaging.EncoderParameter]::new(
      [System.Drawing.Imaging.Encoder]::Quality, [long]$ScreenshotQuality)
    $bytes = [System.IO.MemoryStream]::new()
    $scaled.Save($bytes, $jpeg, $options)
    $text = [Convert]::ToBase64String($bytes.ToArray())
    for ($at = 0; $at -lt $text.Length; $at += $Base64LineLength) {
      $length = [Math]::Min($Base64LineLength, $text.Length - $at)
      Write-Output "screenshot $($text.Substring($at, $length))"
    }
  }
}
