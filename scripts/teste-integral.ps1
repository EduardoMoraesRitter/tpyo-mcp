<#
.SYNOPSIS
  Teste integral do tpyo-mcp: fala com o servidor pelo protocolo MCP (como o Claude) e passa
  por gravar, parar, transcrever em segundo plano, separar vozes e dar nomes.

.DESCRIPTION
  Corre num PC SEM o Tpyo (simula o PC de um colega). Tudo vai para uma pasta temporária,
  apagada no fim (use -Manter para a guardar).

  Sem som (padrão): grava 6 s do som do PC sem microfone, e monta uma "reunião" com duas vozes
  sintéticas do Windows (Maria e David) para provar a separação de vozes e os nomes.
  Com -ComSom: toca a reunião sintética nas colunas enquanto grava (prova a captura real).
  Só use -ComSom quando puder tocar som (não numa chamada).

  Compatível com o Windows PowerShell 5.1:  powershell -ExecutionPolicy Bypass -File scripts\teste-integral.ps1
#>
param(
    [string]$Exe = "",
    [switch]$ComSom,
    [switch]$Manter,
    # Força uma só voz (para testar como num PC com uma voz só, como o de um colega).
    [switch]$UmaVoz
)
$ErrorActionPreference = 'Stop'
if (-not $Exe) {
    $cands = @("$PSScriptRoot\..\target\release\tpyo-mcp.exe", "$env:CARGO_TARGET_DIR\release\tpyo-mcp.exe")
    $Exe = ($cands | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1)
}
if (-not $Exe -or -not (Test-Path $Exe)) { throw "Não achei o tpyo-mcp.exe. Passe -Exe <caminho>." }

$tmp = Join-Path $env:TEMP ("tpyo-mcp-integral-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $tmp | Out-Null
$results = New-Object System.Collections.ArrayList
function Check([string]$step, [bool]$ok, [string]$detail) {
    [void]$results.Add([pscustomobject]@{ Passo = $step; Resultado = $(if ($ok) { 'OK' } else { 'FALHOU' }); Detalhe = $detail })
    Write-Host ("[{0}] {1}  {2}" -f $(if ($ok) { 'OK' } else { 'FALHOU' }), $step, $detail)
}
# Passo que não se aplica a este PC (ex.: separar duas vozes com uma voz só). Não conta como falha.
function Skip([string]$step, [string]$detail) {
    [void]$results.Add([pscustomobject]@{ Passo = $step; Resultado = 'N/A'; Detalhe = $detail })
    Write-Host ("[N/A] {0}  {1}" -f $step, $detail)
}

# --- voz sintética do Windows para .wav 16 kHz mono ---------------------------------------
Add-Type -AssemblyName System.Speech
function Get-Voices {
    $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
    try { @($s.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object { $_.VoiceInfo }) } finally { $s.Dispose() }
}
# A voz A (de preferência a Maria, senão uma pt-PT/pt-BR, senão a primeira) e a voz B (a David,
# senão outra diferente da A). Com -UmaVoz, B fica vazia.
function Pick-Voices {
    $v = @(Get-Voices)
    if ($v.Count -eq 0) { throw 'Não há nenhuma voz do Windows instalada (Definições > Hora e idioma > Fala).' }
    $a = $v | Where-Object { $_.Name -match 'Maria' } | Select-Object -First 1
    if (-not $a) { $a = $v | Where-Object { $_.Culture.Name -like 'pt-*' } | Select-Object -First 1 }
    if (-not $a) { $a = $v[0] }
    $b = $null
    if (-not $UmaVoz) {
        $b = $v | Where-Object { $_.Name -match 'David' } | Select-Object -First 1
        if (-not $b) { $b = $v | Where-Object { $_.Name -ne $a.Name } | Select-Object -First 1 }
    }
    [pscustomobject]@{ A = $a.Name; B = $(if ($b) { $b.Name } else { $null }) }
}

function Say([string]$voice, [string]$text, [string]$path) {
    $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
    $s.SelectVoice($voice)
    $fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
    $s.SetOutputToWaveFile($path, $fmt)
    $s.Speak($text)
    $s.Dispose()
}
function Pcm([string]$path) {
    $b = [IO.File]::ReadAllBytes($path)
    for ($i = 12; $i -lt $b.Length - 8; $i++) {
        if ($b[$i] -eq 0x64 -and $b[$i+1] -eq 0x61 -and $b[$i+2] -eq 0x74 -and $b[$i+3] -eq 0x61) {
            $len = [BitConverter]::ToInt32($b, $i + 4); return $b[($i + 8)..([Math]::Min($b.Length, $i + 8 + $len) - 1)]
        }
    }
    throw "sem bloco data em $path"
}
function WriteWav([string]$path, [byte[]]$data) {
    $h = New-Object byte[] 44
    [Text.Encoding]::ASCII.GetBytes('RIFF').CopyTo($h, 0); [BitConverter]::GetBytes([uint32](36 + $data.Length)).CopyTo($h, 4)
    [Text.Encoding]::ASCII.GetBytes('WAVEfmt ').CopyTo($h, 8); [BitConverter]::GetBytes([uint32]16).CopyTo($h, 16)
    [BitConverter]::GetBytes([uint16]1).CopyTo($h, 20); [BitConverter]::GetBytes([uint16]1).CopyTo($h, 22)
    [BitConverter]::GetBytes([uint32]16000).CopyTo($h, 24); [BitConverter]::GetBytes([uint32]32000).CopyTo($h, 28)
    [BitConverter]::GetBytes([uint16]2).CopyTo($h, 32); [BitConverter]::GetBytes([uint16]16).CopyTo($h, 34)
    [Text.Encoding]::ASCII.GetBytes('data').CopyTo($h, 36); [BitConverter]::GetBytes([uint32]$data.Length).CopyTo($h, 40)
    [IO.File]::WriteAllBytes($path, $h + $data)
}

# --- cliente MCP por stdio ---------------------------------------------------------------
$psi = New-Object System.Diagnostics.ProcessStartInfo $Exe
$psi.UseShellExecute = $false; $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
$psi.StandardOutputEncoding = [Text.Encoding]::UTF8
$psi.EnvironmentVariables['TPYO_MCP_DIR'] = $tmp
$psi.EnvironmentVariables['TPYO_EXE'] = 'C:\nao\existe\tpyo.exe'
$psi.EnvironmentVariables['TPYO_MCP_LANG'] = 'pt'
$psi.EnvironmentVariables['TPYO_MCP_NOME'] = 'Dono'
$proc = [System.Diagnostics.Process]::Start($psi)
$utf8 = New-Object System.Text.UTF8Encoding($false)
$stdin = New-Object System.IO.StreamWriter($proc.StandardInput.BaseStream, $utf8); $stdin.AutoFlush = $true
$errTask = $proc.StandardError.ReadToEndAsync()
$script:id = 0
function Rpc([string]$method, $params) {
    $script:id++
    $req = @{ jsonrpc = '2.0'; id = $script:id; method = $method }
    if ($null -ne $params) { $req.params = $params }
    $stdin.WriteLine(($req | ConvertTo-Json -Depth 6 -Compress))
    return ($proc.StandardOutput.ReadLine() | ConvertFrom-Json)
}
function Tool([string]$name, $arguments) {
    if ($null -eq $arguments) { $arguments = @{} }
    $r = Rpc 'tools/call' @{ name = $name; arguments = $arguments }
    if ($r.error) { return [pscustomobject]@{ Error = $true; Text = $r.error.message } }
    return [pscustomobject]@{ Error = [bool]$r.result.isError; Text = [string]$r.result.content[0].text }
}
function WaitTranscription([int]$maxSec) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt $maxSec) {
        $st = (Tool 'estado').Text | ConvertFrom-Json
        if (-not $st.transcricao.ativa) { return $st.transcricao }
        Start-Sleep -Seconds 3
    }
    return $null
}

try {
    # 1-3: protocolo e estado sem o Tpyo
    $init = Rpc 'initialize' @{ protocolVersion = '2025-06-18' }
    Check '1. initialize' ($init.result.serverInfo.name -eq 'tpyo-mcp') ("versão " + $init.result.serverInfo.version)
    $names = (Rpc 'tools/list' $null).result.tools | ForEach-Object { $_.name }
    $need = 'gravar_audio', 'parar_audio', 'registar_minha_voz', 'transcrever', 'estado', 'ler_transcricao'
    Check '2. ferramentas' (@($need | Where-Object { $names -notcontains $_ }).Count -eq 0) ("$($names.Count) ferramentas")
    $st = (Tool 'estado').Text | ConvertFrom-Json
    Check '3. estado sem o Tpyo' ((-not $st.tpyo_instalado.ativo) -and ($st.modelos.whisper -ne $null)) ("janela da reunião aberta: " + $st.janela_da_reuniao_aberta.ativo + "; pasta dos modelos: " + $st.modelos.whisper)

    # 4-5: recusas
    Check '4. ferramenta do Tpyo recusa sem ele' ((Tool 'gravar_tela' @{ confirmar = $true }).Text -match 'precisa do Tpyo') ''
    Check '5. gravar sem confirmar recusa' ((Tool 'gravar_audio' @{}).Text -match 'confirmar=true') ''

    # Vozes instaladas neste PC. Se não houver a Maria/David, usa as que houver; sem duas vozes,
    # os passos de duas pessoas ficam N/A (o PC do colega só tinha a Zira, 02/12/2026).
    $picked = Pick-Voices
    $duas = [bool]$picked.B
    Check '4b. vozes do Windows escolhidas' $true ("A: " + $picked.A + $(if ($duas) { ", B: " + $picked.B } else { " (uma voz só)" }))
    $voiceB = if ($duas) { $picked.B } else { $picked.A }

    # Reunião sintética: A (Ana) — B (Bruno) — A (Ana)
    Say $picked.A 'Bom dia a todos. Hoje vamos rever o relatório de vendas do trimestre e os prazos do projeto.' "$tmp\a1.wav"
    Say $voiceB 'Eu revi os números ontem e o contrato do cliente precisa de ser assinado antes de sexta-feira.' "$tmp\b1.wav"
    Say $picked.A 'Combinado. Eu envio a nova versão da proposta ainda hoje à tarde.' "$tmp\a2.wav"
    $sil = New-Object byte[] 32000
    $parts = @((Pcm "$tmp\a1.wav"), $sil, (Pcm "$tmp\b1.wav"), $sil, (Pcm "$tmp\a2.wav"))
    $all = New-Object System.Collections.Generic.List[byte]; foreach ($x in $parts) { $all.AddRange([byte[]]$x) }
    $durs = $parts | ForEach-Object { $_.Length / 32000.0 }
    WriteWav "$tmp\sintetica.wav" $all.ToArray()

    # 6-8: gravar o som do PC (sem microfone), parar já, transcrição em segundo plano
    $r = Tool 'gravar_audio' @{ confirmar = $true; microfone = $false; painel = $false }
    Check '6. gravar_audio (som do PC)' (-not $r.Error) $r.Text
    if ($ComSom) {
        # Toca a reunião sintética (~26 s) e confere que o texto aparece ANTES de parar.
        $player = New-Object System.Media.SoundPlayer "$tmp\sintetica.wav"; $player.Play()
        $playEnd = (Get-Date).AddSeconds(($all.Count / 32000.0) + 1); $liveLines = 0
        while ((Get-Date) -lt $playEnd.AddSeconds(25) -and $liveLines -eq 0) {
            Start-Sleep -Seconds 2
            $lv = (Tool 'ler_ao_vivo' @{}).Text
            if ($lv -match '^Linhas') { $liveLines = @($lv -split "`n" | Where-Object { $_ -match '^\[' }).Count }
        }
        Check '6b. texto ao vivo durante a gravação' ($liveLines -gt 0) "$liveLines linha(s) antes de parar"
        while ((Get-Date) -lt $playEnd) { Start-Sleep -Milliseconds 200 }
    } else {
        Start-Sleep -Seconds 6
        Check '6b. ler_ao_vivo responde a gravar' ((Tool 'ler_ao_vivo' @{}).Text -match 'a gravar') 'sem som: sem linhas'
    }
    $st = (Tool 'estado').Text | ConvertFrom-Json
    Check '7. estado a gravar' ([bool]$st.gravacao_do_audio_mcp.ativo) ("há " + $st.gravacao_do_audio_mcp.ha_segundos + " s")
    $t0 = Get-Date; $r = Tool 'parar_audio' @{}; $secs = [int]((Get-Date) - $t0).TotalSeconds
    Check '8. parar_audio responde logo' ((-not $r.Error) -and $secs -lt 15 -and $r.Text -match 'segundo plano') "$secs s"
    $job = WaitTranscription 900
    $txt1 = if ($job -and $job.transcricao) { Join-Path $tmp $job.transcricao } else { '' }
    Check '9. transcrição da gravação acabou' ($job -and -not $job.erro -and (Test-Path $txt1)) ("fase: " + $job.fase + $(if ($job.erro) { "; erro: " + $job.erro } else { '' }))
    if ($ComSom -and (Test-Path $txt1)) {
        $t = Get-Content $txt1 -Raw
        Check '9b. a captura ouviu a reunião tocada' ($t -match 'relat|vendas|proposta|contrato|sexta') ''
    }

    # 10-12: duas vozes + nomes da "janela" (inventados) -> Ana, Bruno, Ana
    $a1 = $durs[0]; $b0 = $a1 + $durs[1]; $b1 = $b0 + $durs[2]; $c0 = $b1 + $durs[3]; $c1 = $c0 + $durs[4]
    $samples = @(); for ($t = 0.4; $t -lt $c1; $t += 0.8) {
        $n = @(); if ($t -lt $a1 -or $t -ge $c0) { $n = @('Ana') } elseif ($t -ge $b0 -and $t -lt $b1) { $n = @('Bruno') }
        $samples += @{ t = [math]::Round($t, 1); nomes = $n }
    }
    Copy-Item "$tmp\sintetica.wav" "$tmp\Reuniao sintetica.wav"; Copy-Item "$tmp\sintetica.wav" "$tmp\Reuniao sintetica.sistema.wav"
    [IO.File]::WriteAllText("$tmp\Reuniao sintetica.nomes.json", (ConvertTo-Json -InputObject $samples -Depth 4 -Compress))
    $r = Tool 'transcrever' @{ caminho = "$tmp\Reuniao sintetica.wav" }
    Check '10. transcrever começa' (-not $r.Error) ''
    $job = WaitTranscription 900
    Check '11. transcrição acabou' ($job -and -not $job.erro) ("fase: " + $job.fase + $(if ($job.erro) { "; erro: " + $job.erro } else { '' }))
    $read = Tool 'ler_transcricao' @{ nome = $job.transcricao }
    $who = @([regex]::Matches($read.Text, '\] ([^:]+):') | ForEach-Object { $_.Groups[1].Value })
    if ($duas) {
        Check '12. nomes por ordem: Ana, Bruno, Ana' (($who -join ',') -eq 'Ana,Bruno,Ana') ($who -join ', ')
    } else {
        Skip '12. nomes por ordem' 'só uma voz neste PC: não há duas pessoas para separar'
    }

    # 13: a separação pelo timbre sozinha (sem nomes) também distingue as duas vozes
    if ($duas) {
        Remove-Item "$tmp\Reuniao sintetica.nomes.json"
        $r = Tool 'transcrever' @{ caminho = "$tmp\Reuniao sintetica.wav" }
        $job = WaitTranscription 900
        $read = Tool 'ler_transcricao' @{ nome = $job.transcricao }
        $who = @([regex]::Matches($read.Text, '\] ([^:]+):') | ForEach-Object { $_.Groups[1].Value })
        Check '13. só pelo timbre: duas vozes diferentes' ((@($who | Select-Object -Unique).Count -eq 2) -and $who[0] -eq $who[2] -and $who[0] -ne $who[1]) ($who -join ', ')
    } else {
        Skip '13. só pelo timbre' 'só uma voz neste PC: não há duas pessoas para separar'
    }

    # 13b: no fim, o estado diz ao agente para resumir; o resumo guarda-se ao lado da transcrição.
    $st = (Tool 'estado' @{}).Text | ConvertFrom-Json
    $r = Tool 'guardar_resumo' @{ resumo = "# Resumo de teste`n- Decisão: assinar o contrato até sexta-feira."; reuniao = $job.transcricao }
    Check '13b. resumo: o estado pede-o e guardar_resumo grava-o' (($st.transcricao.a_seguir -match 'guardar_resumo') -and (-not $r.Error) -and (Test-Path "$tmp\Reuniao sintetica.resumo.md")) $r.Text

    $list = (Tool 'listar_reunioes' @{ limite = 10 }).Text | ConvertFrom-Json
    Check '14. listar_reunioes' ($list.reunioes.Count -ge 2) ("$($list.reunioes.Count) transcrições")

    # 15-16: quem fala, AO VIVO e sem som. O modo --simular-ao-vivo passa um .wav pela transcrição
    # ao vivo verdadeira (Whisper + separação de vozes), como se fosse o som do PC.
    function LiveWho([byte[][]]$pieces, [string]$name) {
        $buf = New-Object System.Collections.Generic.List[byte]
        foreach ($x in $pieces) { $buf.AddRange([byte[]]$x); $buf.AddRange([byte[]]$sil) }
        WriteWav "$tmp\$name.wav" $buf.ToArray()
        $out = & $Exe --simular-ao-vivo "$tmp\$name.wav" sistema 2>$null
        # Só o número da pessoa de cada linha, sem repetir seguidos: "1,2,1,2".
        $seq = @(); foreach ($l in $out) { if ($l -match 'Pessoa (\d+):') { if ($seq.Count -eq 0 -or $seq[-1] -ne $Matches[1]) { $seq += $Matches[1] } } }
        return ($seq -join ',')
    }
    $pa1 = Pcm "$tmp\a1.wav"; $pa2 = Pcm "$tmp\a2.wav"; $pb1 = Pcm "$tmp\b1.wav"
    # Prova do medidor: uma só voz em 4 falas nunca vira 2 pessoas.
    $one = LiveWho @($pa1, $pa2, $pa1, $pa2) 'vivo-uma-voz'
    Check '15. ao vivo: uma voz fica uma pessoa' ($one -eq '1') ("pessoas: " + $one)
    if ($duas) {
        $two = LiveWho @($pa1, $pb1, $pa2, $pb1) 'vivo-duas-vozes'
        Check '16. ao vivo: Pessoa 1, 2, 1, 2' ($two -eq '1,2,1,2') ("pessoas: " + $two)
    } else {
        Skip '16. ao vivo: duas vozes' 'só uma voz neste PC: não há duas pessoas para separar'
    }

    # 17-20: dar nome a uma voz e reconhecê-la noutra reunião (sem som).
    if ($duas) {
        # A transcrição do passo 13 tem "Online – Pessoa 1, 2, 1": a 2 passa a chamar-se "Bruno Teste".
        $r = Tool 'nomear_voz' @{ de = 'Online – Pessoa 2'; para = 'Bruno Teste'; reuniao = $job.transcricao }
        $read = Tool 'ler_transcricao' @{ nome = $job.transcricao }
        Check '17. nomear_voz troca o nome e guarda a voz' ((-not $r.Error) -and $r.Text -match 'Guardei a voz' -and $read.Text -match '\] Bruno Teste:' -and $read.Text -notmatch 'Pessoa 2:') $r.Text
        # Segunda reunião, por outra ordem (B, A, B): a voz guardada sai com o nome; a outra, não.
        $buf = New-Object System.Collections.Generic.List[byte]
        foreach ($x in @($pb1, $pa2, $pb1)) { $buf.AddRange([byte[]]$x); $buf.AddRange([byte[]]$sil) }
        WriteWav "$tmp\Segunda reuniao.wav" $buf.ToArray(); Copy-Item "$tmp\Segunda reuniao.wav" "$tmp\Segunda reuniao.sistema.wav"
        $r = Tool 'transcrever' @{ caminho = "$tmp\Segunda reuniao.wav" }
        $job2 = WaitTranscription 900
        $read = Tool 'ler_transcricao' @{ nome = $job2.transcricao }
        $who = @([regex]::Matches($read.Text, '\] ([^:]+):') | ForEach-Object { $_.Groups[1].Value })
        Check '18. outra reunião: a voz guardada sai com o nome' ($who.Count -eq 3 -and $who[0] -eq 'Bruno Teste' -and $who[2] -eq 'Bruno Teste' -and $who[1] -match 'Pessoa') ($who -join ', ')
        # Ao vivo também, e a outra voz nunca recebe o nome guardado (prova do medidor).
        $env:TPYO_MCP_DIR = $tmp
        $out = & $Exe --simular-ao-vivo "$tmp\vivo-duas-vozes.wav" sistema 2>$null
        $env:TPYO_MCP_DIR = $null
        $seq = @(); foreach ($l in $out) { if ($l -match '\] (.+?): ') { $w = $(if ($Matches[1] -match 'Pessoa') { 'P' } elseif ($Matches[1] -eq 'Bruno Teste') { 'B' } else { '?' }); if ($seq.Count -eq 0 -or $seq[-1] -ne $w) { $seq += $w } } }
        Check '19. ao vivo: Pessoa, Bruno, Pessoa, Bruno' (($seq -join ',') -eq 'P,B,P,B') ($seq -join ',')
        $r = Tool 'esquecer_voz' @{ nome = 'Bruno Teste' }
        Check '20. esquecer_voz apaga a voz' ((-not $r.Error) -and $r.Text -match 'Guardadas: nenhuma') $r.Text
    } else {
        Skip '17-20. nomear e reconhecer uma voz' 'só uma voz neste PC: não há duas pessoas para separar'
    }
}
finally {
    try { $stdin.Close(); $proc.WaitForExit(10000) | Out-Null } catch {}
    if (-not $proc.HasExited) { $proc.Kill() }
    if ($Manter) { Write-Host "Ficheiros em $tmp" } else { Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue }
}
$fail = @($results | Where-Object { $_.Resultado -eq 'FALHOU' }).Count
$na = @($results | Where-Object { $_.Resultado -eq 'N/A' }).Count
Write-Host ""
$results | Format-Table -AutoSize | Out-String -Width 200 | Write-Host
Write-Host ("{0} de {1} passos OK ({2} não se aplicam a este PC)" -f ($results.Count - $fail - $na), $results.Count, $na)
exit $fail
