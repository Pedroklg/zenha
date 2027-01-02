<#
Measures the CPU, memory and GPU use of the Zenha client on this PC. See ../benchmark.md.
Needs a local server, ffplay in the PATH and the release builds of zenha-client and zenha-e2e.
It opens windows on the screen for about four minutes, with its own settings folder.
-Talking measures only the voice call, with the noise gate off: the noise suppression never rests, as while you talk.
#>
param(
  [Parameter(Mandatory)] [string]$Server,
  [Parameter(Mandatory)] [string]$Invite,
  [string]$Room = 'geral',
  [string]$Exe = "$PSScriptRoot\..\..\target\release\zenha.exe",
  [string]$Bot = "$PSScriptRoot\..\..\target\release\zenha-e2e.exe",
  [int]$Friends = 4,
  [int]$Seconds = 12,
  [int]$Left = 60,
  [int]$Top = 60,
  [switch]$Talking
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Win {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint flags);
  [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static IntPtr Find(int pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint owner; GetWindowThreadProcessId(h, out owner);
      var text = new StringBuilder(99); GetWindowText(h, text, 99);
      if (owner != pid || !IsWindowVisible(h) || text.ToString() != title) return true;
      found = h; return false;
    }, IntPtr.Zero);
    return found;
  }
}
'@
$NoActivate = 0x10
$KeepPlace = 0x13
$WmClose = 0x10
$BitrateRampSeconds = 25
$SettleSeconds = 10
$Work = Join-Path ([IO.Path]::GetTempPath()) "zenha-benchmark-$PID"
$Children = [Collections.Generic.List[Diagnostics.Process]]::new()
$Bots = [Collections.Generic.List[object]]::new()
$Results = [Collections.Generic.List[object]]::new()

function Start-Child($path, $arguments, $environment = @{}) {
  $log = Join-Path $Work "$($Children.Count).log"
  $child = Start-Process $path $arguments -PassThru -Environment $environment -RedirectStandardOutput $log -RedirectStandardError "$log.err"
  $Children.Add($child)
  $child
}
function Start-Bot($name, $extra = '') {
  $log = Join-Path $Work "$name.log"
  $start = [Diagnostics.ProcessStartInfo]::new($env:ComSpec)
  $start.Arguments = "/d /s /c `"`"$(Resolve-Path $Bot)`" bot --name $name --token-url $Server --invite $Invite --amplitude 0.0003 $extra > `"$log`" 2>&1`""
  $start.RedirectStandardInput = $true
  $start.UseShellExecute = $false
  $start.CreateNoWindow = $true
  $bot = [pscustomobject]@{ Input = [Diagnostics.Process]::Start($start).StandardInput; Log = $log }
  $Bots.Add($bot)
  Send-Bot $bot @{ cmd = 'join'; room = $Room }
  $bot
}
function Send-Bot($bot, $command) {
  $bot.Input.WriteLine(($command | ConvertTo-Json -Compress))
  $bot.Input.Flush()
}
function Find-Event($bot, $pattern, $after = 0, $seconds = 20) {
  for ($try = 0; $try -lt $seconds * 4; $try++) {
    $line = Select-String -Path $bot.Log -Pattern $pattern -ErrorAction SilentlyContinue | Where-Object LineNumber -gt $after | Select-Object -Last 1
    if ($line) { return $line }
    Start-Sleep -Milliseconds 250
  }
  throw "$($bot.Log) has no '$pattern'."
}
function Find-Identity($viewer, $name) {
  (Find-Event $viewer "`"identity`":`"([^`"]+)`",`"name`":`"$name`"").Matches[0].Groups[1].Value
}
function Measure-Frames($viewer, $name) {
  Send-Bot $viewer @{ cmd = 'watch'; identity = (Find-Identity $viewer $name) }
  Start-Sleep -Seconds 4
  $seen = (Get-Content $viewer.Log).Count
  Send-Bot $viewer @{ cmd = 'measure_frames'; duration_ms = 3000 }
  $frames = (Find-Event $viewer 'frame_measurement' $seen).Line | ConvertFrom-Json
  Write-Host ("{0}: {1}x{2} at {3:n1} fps" -f $name, $frames.width, $frames.height, $frames.fps)
}
function Wait-Window($process, $title) {
  for ($try = 0; $try -lt 100; $try++) {
    $window = [Win]::Find($process.Id, $title)
    if ($window -ne [IntPtr]::Zero) { return $window }
    Start-Sleep -Milliseconds 200
  }
  throw "The window '$title' did not open."
}
function Get-Nodes($window) {
  [Windows.Automation.AutomationElement]::FromHandle($window).FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)
}
function Find-Node($window, $name, $seconds = 10) {
  for ($try = 0; $try -lt $seconds * 2; $try++) {
    $node = Get-Nodes $window | Where-Object { $_.Current.Name -like $name } | Select-Object -First 1
    if ($node) { return $node }
    Start-Sleep -Milliseconds 500
  }
  throw "'$name' is not in the window: $((Get-Nodes $window | ForEach-Object { $_.Current.Name }) -join ' | ')"
}
function Push-Node($node) {
  $pattern = $null
  if ($node.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) { $pattern.Toggle() }
  else { $node.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
  Start-Sleep -Milliseconds 600
}
function Push-Button($window, $name) {
  Push-Node (Find-Node $window $name)
}
function Select-Tile($window, $title) {
  $label = (Find-Node $window $title 15).Current.BoundingRectangle
  $tile = Get-Nodes $window | Where-Object {
    $box = $_.Current.BoundingRectangle
    $box.Contains($label) -and $box.Width -lt 400 -and $box.Height -lt 400 -and $box -ne $label
  } | Sort-Object { $_.Current.BoundingRectangle.Width } | Select-Object -First 1
  Push-Node $tile
}
function Measure-Client($process, $scenario) {
  Start-Sleep -Seconds $SettleSeconds
  $memory = @(); $private = @(); $gpu = @()
  $process.Refresh()
  $before = $process.TotalProcessorTime
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
    Start-Sleep -Milliseconds 1500
    $row = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($process.Id)"
    $memory += $row.WorkingSetPrivate / 1MB
    $private += $row.PrivateBytes / 1MB
    $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid[_]$($process.Id)[_]%'"
    $gpu += ($engines | Measure-Object UtilizationPercentage -Maximum).Maximum
  }
  $process.Refresh()
  $core = 100 * ($process.TotalProcessorTime - $before).TotalSeconds / $clock.Elapsed.TotalSeconds
  $result = [pscustomobject]@{
    Scenario   = $scenario
    CpuPercent = [math]::Round($core / [Environment]::ProcessorCount, 2)
    CorePercent = [math]::Round($core, 1)
    MemoryMB   = [math]::Round(($memory | Measure-Object -Average).Average)
    PrivateMB  = [math]::Round(($private | Measure-Object -Average).Average)
    GpuPercent = [math]::Round(($gpu | Measure-Object -Average).Average, 1)
  }
  $Results.Add($result)
  Write-Host ($result | ConvertTo-Json -Compress)
}

$Secrets = 'zenha', 'zenha-device', 'Zenha.RecoveryCode' | ForEach-Object { "$Server.$_" }
if ((cmdkey /list) -match "=$([regex]::Escape($Server))\.") {
  throw "This PC already has an account on $Server. Use a local server made for the benchmark."
}
New-Item -ItemType Directory -Force "$Work\config", "$Work\temp" | Out-Null
$settings = @{ display_name = 'Benchmark'; token_server_url = $Server; room_sounds = $false; stream_volume = 0 }
if ($Talking) { $settings.noise_gate_threshold_db = $null }
$settings | ConvertTo-Json | Set-Content "$Work\config\settings.json"
$link = "zenha://entrar?servidor=$([uri]::EscapeDataString($Server))&senha=$([uri]::EscapeDataString($Invite))"
try {
  $client = Start-Child (Resolve-Path $Exe) "`"$link`"" @{ ZENHA_CONFIG_DIR = "$Work\config"; TEMP = "$Work\temp"; TMP = "$Work\temp" }
  $window = Wait-Window $client 'Zenha'
  [void][Win]::SetWindowPos($window, [IntPtr]::Zero, $Left, $Top, 1200, 800, $NoActivate)
  Push-Button $window 'Anotei ou salvei este c*'
  Push-Button $window 'J* guardei'
  Measure-Client $client 'Lobby, window open'

  $viewer = Start-Bot 'Amigo1' '--tone 400'
  for ($n = 2; $n -lt $Friends; $n++) { [void](Start-Bot "Amigo$n" "--tone $(300 + 100 * $n)") }
  $sharing = Start-Bot 'Transmissor' '--tone 300 --test-pattern --test-pattern-size 1920x1080 --video-codec h264'
  Push-Button $window "Entrar em $Room"
  Measure-Client $client "Voice call, $Friends friends talking"
  if ($Talking) { return }

  Send-Bot $sharing @{ cmd = 'start_share'; preset = '1080p60' }
  Push-Node (Find-Node $window 'Assistir*' 20)
  Measure-Client $client 'Watching a 1080p60 stream'
  Measure-Frames $viewer 'Transmissor'
  Send-Bot $viewer @{ cmd = 'stop_watching' }
  Send-Bot $sharing @{ cmd = 'stop_share' }
  Start-Sleep -Seconds 2

  $title = 'zenha-benchmark'
  $motion = Start-Child 'ffplay' "-hide_banner -loglevel error -an -noborder -left $Left -top $Top -window_title $title -f lavfi -i testsrc2=size=1920x1080:rate=120"
  $source = Wait-Window $motion $title
  [void][Win]::SetWindowPos($source, [IntPtr]::Zero, 0, 0, 0, 0, $KeepPlace)
  Push-Button $window 'Transmitir tela'
  Select-Tile $window $title
  Push-Button $window 'Iniciar'
  $watched = Find-Identity $viewer 'Benchmark'
  Send-Bot $viewer @{ cmd = 'watch'; identity = $watched }
  Start-Sleep -Seconds $BitrateRampSeconds
  Measure-Client $client 'Sharing a 1080p window'
  Measure-Frames $viewer 'Benchmark'
  Push-Button $window 'Parar transmiss*'
  Stop-Process -Id $motion.Id

  [void][Win]::PostMessage($window, $WmClose, [IntPtr]::Zero, [IntPtr]::Zero)
  Measure-Client $client "Voice call in the tray, $Friends friends talking"
  Stop-Process -Id $client.Id
  $client.WaitForExit()
  Start-Sleep -Seconds 1

  $client = Start-Child (Resolve-Path $Exe) @() @{ ZENHA_CONFIG_DIR = "$Work\config"; TEMP = "$Work\temp"; TMP = "$Work\temp" }
  $window = Wait-Window $client 'Zenha'
  Start-Sleep -Seconds 4
  [void][Win]::PostMessage($window, $WmClose, [IntPtr]::Zero, [IntPtr]::Zero)
  Measure-Client $client 'Idle in the tray'
} finally {
  $Bots | ForEach-Object { $_.Input.Close() }
  $Children | Where-Object { -not $_.HasExited } | Stop-Process -Force
  $Secrets | ForEach-Object { cmdkey "/delete:$_" } | Out-Null
}
$Results | Format-Table -AutoSize
