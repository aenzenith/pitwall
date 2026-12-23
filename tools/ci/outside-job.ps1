# Runs a program outside the job object a GitHub runner keeps its steps in, waits for it, prints
# what it said and ends with its exit code. That job lets no process leave, so what is to outlive
# its starter can't be tested inside it; a process WMI starts is in no job, as one the user starts
# from the desktop. The step's folder and environment go with it in a file that is deleted after.
#
#   pwsh tools/ci/outside-job.ps1 -Exe <program> -Log <file> [-Arguments "a b"] [-Minutes 10]
param(
  [string]$Exe,
  [string]$Log,
  [string]$Arguments = '',
  [int]$Minutes = 10,
  # The other side: what the process WMI started is told to run.
  [string]$Spec
)
$ErrorActionPreference = 'Stop'

if ($Spec) {
  $given = Get-Content -Raw -LiteralPath $Spec | ConvertFrom-Json
  $code = 1
  try {
    foreach ($each in $given.env) { [Environment]::SetEnvironmentVariable($each.name, $each.value) }
    Set-Location -LiteralPath $given.cwd
    $words = @($given.arguments)
    & $given.exe @words *> $given.log
    $code = $LASTEXITCODE
  } catch {
    Add-Content -LiteralPath $given.log -Value "outside-job: $_"
  }
  Set-Content -LiteralPath $given.code -Value $code
  exit $code
}

$temp = [IO.Path]::GetTempPath()
$Spec = Join-Path $temp "outside-job-$([guid]::NewGuid()).json"
$codeFile = "$Spec.code"
$here = (Get-Location).Path
$logFile = [IO.Path]::GetFullPath($Log, $here)
Set-Content -LiteralPath $logFile -Value '' -NoNewline
@{
  exe = $Exe
  arguments = @($Arguments -split ' ' | Where-Object { $_ })
  cwd = $here
  log = $logFile
  code = $codeFile
  env = @(Get-ChildItem env: | ForEach-Object { @{ name = $_.Name; value = $_.Value } })
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Spec

try {
  $shell = (Get-Process -Id $PID).Path
  $line = "`"$shell`" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Spec `"$Spec`""
  $made = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $line; CurrentDirectory = $here }
  if ($made.ReturnValue -ne 0) { throw "WMI started nothing: $($made.ReturnValue)" }
  $until = (Get-Date).AddMinutes($Minutes)
  while (Get-Process -Id $made.ProcessId -ErrorAction SilentlyContinue) {
    if ((Get-Date) -gt $until) {
      taskkill /T /F /PID $made.ProcessId | Out-Null
      Get-Content -LiteralPath $logFile
      throw "$Exe still ran after $Minutes minutes"
    }
    Start-Sleep -Milliseconds 500
  }
  Get-Content -LiteralPath $logFile
  if (-not (Test-Path -LiteralPath $codeFile)) { throw "$Exe left no exit code" }
  exit [int](Get-Content -LiteralPath $codeFile)
} finally {
  Remove-Item -LiteralPath $Spec, $codeFile -ErrorAction SilentlyContinue
}
