# Corre um exe, guarda stdout/stderr e mede tempo total e memória de pico (PeakWorkingSet64).
# Uso: medir.ps1 -Exe <exe> -ArgList <lista> -Saida <ficheiro>
param([string]$Exe, [string[]]$ArgList, [string]$Saida)
$free = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory
if (Test-Path "$env:LOCALAPPDATA\tpyo\recording.state") { throw 'gravacao em curso, parar' }
"memoria livre antes: {0:N0} MB" -f ($free/1024)
$env:ORT_DYLIB_PATH = "$env:USERPROFILE\tpyo-mcp-testes\modelos\ort\onnxruntime.dll"
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -ArgumentList $ArgList -NoNewWindow -PassThru -RedirectStandardOutput $Saida -RedirectStandardError "$Saida.err"
$pico = 0
# Soma o working set do processo e dos descendentes (o tpyo-mcp chama o whisper.cpp noutro processo).
$arvore = 0
while (-not $p.HasExited) {
  try { $p.Refresh(); if ($p.PeakWorkingSet64 -gt $pico) { $pico = $p.PeakWorkingSet64 } } catch {}
  $todos = Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,WorkingSetSize
  $ids = @($p.Id); $soma = 0; $mudou = $true
  while ($mudou) { $mudou = $false; foreach ($q in $todos) { if (($ids -contains $q.ParentProcessId) -and -not ($ids -contains $q.ProcessId)) { $ids += $q.ProcessId; $mudou = $true } } }
  foreach ($q in $todos) { if ($ids -contains $q.ProcessId) { $soma += [int64]$q.WorkingSetSize } }
  if ($soma -gt $arvore) { $arvore = $soma }
  Start-Sleep -Milliseconds 300
}
$sw.Stop()
"exit={0} tempo_total={1:N1}s pico_processo={2:N0}MB pico_arvore={3:N0}MB" -f $p.ExitCode, $sw.Elapsed.TotalSeconds, ($pico/1MB), ($arvore/1MB)
