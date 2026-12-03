# Gera 4vozes.wav (16 kHz mono) e verdade.json. Só escreve ficheiros, nunca toca som.
param([string]$Out = "$env:USERPROFILE\tpyo-mcp-testes\4vozes")
Add-Type -AssemblyName System.Speech
New-Item -ItemType Directory -Force $Out | Out-Null
$V = @{ A='Microsoft Maria Desktop'; B='Microsoft Daniel'; C='Microsoft David Desktop'; D='Microsoft Zira Desktop' }
$turnos = @(
 @('A','Bom dia a todos, vamos começar a reunião de hoje falando sobre o orçamento do próximo trimestre.'),
 @('B','Obrigado Maria, eu revisei os números e a despesa com infraestrutura subiu quinze por cento neste mês.'),
 @('C','Eu concordo com o Daniel, precisamos reduzir os custos dos servidores antes do fim do ano.'),
 @('D','Posso apresentar uma proposta para migrar os serviços antigos para uma plataforma mais barata.'),
 @('A','Ótima ideia, por favor envie o documento com os detalhes até sexta-feira para toda a equipe.'),
 @('B','Vou preparar uma planilha comparando os preços atuais com as três opções que encontramos.'),
 @('C','Também devemos conversar com os clientes sobre as janelas de manutenção que vão acontecer.'),
 @('D','Os clientes já foram avisados por email e ninguém reclamou até agora, o que é bom sinal.'),
 @('A','Perfeito, então o próximo passo é marcar uma nova reunião na semana que vem para decidir.'),
 @('B','Eu sugiro terça-feira de manhã, porque na segunda ainda estarei viajando para o Rio de Janeiro.'),
 @('C','Terça-feira de manhã funciona bem para mim, e eu levo os resultados dos testes de desempenho.'),
 @('D','Para mim também está ótimo, vou reservar a sala grande no segundo andar do prédio principal.'),
 @('C','Let us make sure that everyone has read the report before the meeting on Tuesday morning.'),
 @('D','I agree, and I will send a short summary of the main risks to the whole team today.')
)
$sr = 16000; $pausa = [byte[]]::new([int]($sr*0.4)*2)
$pcm = New-Object System.IO.MemoryStream; $meta = @(); $t = 0.0
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$i = 0
foreach ($tn in $turnos) {
  $i++; Write-Host "turno $i $($V[$tn[0]])"; $tmp = Join-Path $env:TEMP "t$i.wav"
  $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $s.SelectVoice($V[$tn[0]]); $s.SetOutputToWaveFile($tmp, $fmt); $s.Speak($tn[1]); $s.Dispose()
  $b = [IO.File]::ReadAllBytes($tmp); Remove-Item $tmp
  $dados = $b[44..($b.Length-1)]; $dur = $dados.Length / 2 / $sr
  $pcm.Write($dados,0,$dados.Length); $pcm.Write($pausa,0,$pausa.Length)
  $meta += [ordered]@{ inicio=[math]::Round($t,2); fim=[math]::Round($t+$dur,2); voz=$V[$tn[0]]; falante=$tn[0]; texto=$tn[1]; idioma=$(if($i -ge 13){'en'}else{'pt'}) }
  $t += $dur + 0.4
}
$dados = $pcm.ToArray()
$h = New-Object System.IO.MemoryStream; $w = New-Object System.IO.BinaryWriter($h)
$w.Write([Text.Encoding]::ASCII.GetBytes('RIFF')); $w.Write([int](36+$dados.Length)); $w.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '))
$w.Write([int]16); $w.Write([int16]1); $w.Write([int16]1); $w.Write([int]$sr); $w.Write([int]($sr*2)); $w.Write([int16]2); $w.Write([int16]16)
$w.Write([Text.Encoding]::ASCII.GetBytes('data')); $w.Write([int]$dados.Length); $w.Write($dados)
[IO.File]::WriteAllBytes((Join-Path $Out '4vozes.wav'), $h.ToArray())
$meta | ConvertTo-Json -Depth 3 | Set-Content (Join-Path $Out 'verdade.json') -Encoding utf8
"{0} turnos, {1:N1} s" -f $meta.Count, $t
