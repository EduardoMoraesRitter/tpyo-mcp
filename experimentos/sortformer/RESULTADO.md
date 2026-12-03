# Sortformer + Multitalker contra o sistema atual do tpyo-mcp

Data dos testes: 03/12/2026. PC com CPU, sem GPU. Memória livre no início de cada corrida: 4 a 8 GB. Nenhuma gravação em curso.

## Veredicto

**Não compensa trocar tudo. Compensa testar o Multitalker TDT como segundo passo, só para áudio com vozes sobrepostas.**

- O Sortformer v3 acha os falantes **mais depressa** que o sistema atual no modo offline (5,7 s para 108 s de áudio), mas **não vê ao vivo**: o perfil de 1,04 s é mais lento que o tempo real (fator 1,24 no sintético, 1,39 no real).
- Nos dois áudios ele acha 3 falantes. No sintético há 4 vozes: o Daniel não foi achado.
- O Multitalker em streaming (0,6B, 1,4 GB de memória) só escreve inglês. Em português saiu texto sem sentido (17% das palavras certas). Não serve para reuniões em português.
- O Multitalker TDT (25 idiomas, inclui português) acertou 67% das palavras em português, contra 50% do sistema atual. Em inglês, 100% contra 94%. Mas ocupa **3,5 GB de memória** e roda só depois da fala (por blocos de 20 s). No PC com cerca de 4 GB livres, isso é o limite.
- O sistema atual tem o custo menor (cerca de 0,8 GB) e funciona ao vivo. Ele só rotula os falantes depois de alguns turnos de aquecimento da galeria.

## Modelos baixados (fora do git)

Pasta: `%USERPROFILE%\tpyo-mcp-testes\modelos\`. Origem: https://huggingface.co/altunenes/parakeet-rs (indicado no README do parakeet-rs). Consulta em 03/12/2026.

| Ficheiro | Tamanho | Uso |
|---|---|---|
| `nemotron3_diar_v3.onnx` (pasta `nemotron-3-diarization`) | 383,5 MB | Sortformer v3, até 8 falantes. Único aceito pelo parakeet-rs 0.4.4. |
| `diar_streaming_sortformer_4spk-v2.1.onnx` | 469,4 MB | O modelo pedido (4 falantes). **Recusado** pelo crate: erro `this ONNX has no preds_diar/preds_hires outputs; it looks like a Sortformer v2 export`. |
| `multitalker-streaming/encoder.int8.onnx` + `decoder_joint.int8.onnx` + `tokenizer.model` + `multitalker_config.json` | 845,1 + 8,6 + 0,2 MB | Multitalker Parakeet Streaming 0,6B v1, int8, só inglês. |
| `multitalker-tdt/encoder-model.onnx` + `.data` + `decoder_joint-model.onnx` + `vocab.txt` | 3,7 + 2.389,9 + 69,2 + 0,1 MB | Multitalker TDT 0,6B v3, fp32, 25 idiomas. É um ajuste fino do autor do crate, não uma versão da NVIDIA. |
| `ort/onnxruntime.dll` (cópia do ONNX Runtime 1.28.2 do tpyo) | 17 MB | Necessário: o `ort` não tem binário pronto para o alvo `windows-gnu`. |

Modelos totais: cerca de 4,2 GB.

## Como foi feito

- Crate: `parakeet-rs` da branch principal do GitHub (commit 194b9799). A versão 0.4.4 do crates.io **não** roda o Multitalker TDT: o modelo novo exige a entrada `speaker_gate`, que o 0.4.4 não envia (erro `Missing Input: speaker_gate`). O Sortformer e o Multitalker streaming rodaram com as duas versões.
- Compilado com `windows-gnu` e `ort` em `load-dynamic` (sem MSVC instalado).
- Falantes: o Sortformer v3 foi usado para os três sistemas novos.

## Áudio sintético (4 vozes, 14 turnos, 107,6 s, 102 s de fala)

Verdade em `%USERPROFILE%\tpyo-mcp-testes\4vozes\verdade.json`. Vozes: Maria, Daniel (pt-BR), David, Zira (en-US). Os 12 primeiros turnos em português, os 2 últimos em inglês.

| Sistema | Falantes achados (de 4) | Tempo no falante certo | Tempo com algum rótulo | Palavras certas pt / en | Tempo de processamento (fator) | Memória de pico |
|---|---|---|---|---|---|---|
| Sortformer v3, offline | 3 | 68% | 87% | só diarização | 5,7 s (0,05) | 536 MB |
| Sortformer v3, low (1,04 s) | 3 | 66% | 87% | só diarização | 134 s (1,24) | 500 MB |
| Multitalker streaming (en), normal | 3 | 52% | 52% | 17% / 97% | 97 s (0,90) | 1.483 MB |
| Multitalker streaming, low | 3 | 52% | 52% | 17% / 97% | 168 s (1,56) | 1.484 MB |
| Multitalker TDT | 3 | 68% | 89% | 67% / 100% | 52 s (0,49) | 3.505 MB |
| **Atual** (pyannote + WeSpeaker + Whisper small) | 3 | 45% | 53% | 50% / 94% | 64 s (0,59) | 787 MB (soma dos processos) |

Notas de leitura:
- "Tempo certo" mapeia os rótulos de cada sistema para as vozes da melhor forma possível.
- "Palavras certas" é a fração das palavras do texto de referência que aparecem no texto do sistema dentro do turno (sem acentos, sem pontuação). O texto sintético com voz en-US lendo português é difícil: o limite é baixo para todos.
- Falhas comuns: os sistemas juntam o Daniel com a Maria ou outra voz. Vozes sintéticas de motor SAPI são parecidas entre si. O resultado em voz humana pode ser melhor ou pior.
- O sistema atual deixa os 4 primeiros turnos (cerca de 40 s) sem rótulo; por isso o tempo com rótulo é de só 53%.
- No Multitalker streaming, o "tempo certo" vem das palavras com tempo; texto errado em português reduz a contagem.
- O fator é tempo de processamento dividido pela duração do áudio. Abaixo de 1 acompanha o tempo real.

## Áudio real (podcast a16z, inglês, 300 s, entrevista com 2 pessoas)

Sem referência. Só contagem de falantes e aspeto do texto.

| Sistema | Falantes achados | Segundos por falante | Tempo (fator) | Memória de pico |
|---|---|---|---|---|
| Sortformer v3, offline | 3 | 131 / 107 / 28 | 22 s (0,07) | 558 MB |
| Sortformer v3, low | 3 | 131 / 107 / 28 | 420 s (1,40) | 535 MB |
| Multitalker streaming | 3 | 116 / 91 / 22 | 292 s (0,97) | 1.495 MB |
| Multitalker TDT | 3 | 152 / 117 / 28 | 125 s (0,42) | 3.527 MB |
| Atual | 1 rótulo (52 s) | só 52 s rotulados de 300 | 171 s (0,57) | 798 MB (soma) |

- Os dois falantes principais são achados por todos os sistemas novos. O terceiro (cerca de 28 s) pode ser o anúncio do início ou um erro. Não conferi.
- O sistema atual deu texto limpo e com pontuação, mas só rotulou 52 s de 300 s como "Pessoa 1". Os outros 250 s ficaram sem falante. Esse é o ganho real a buscar.
- Exemplo do Multitalker TDT: "The difference between like ninety five percent accuracy versus ninety nine point nine nine is just so huge." (números por extenso). O sistema atual escreve "95% accuracy versus 99.99".

## Limites

- Só 1 corrida de cada configuração. Memória medida por amostragem a cada 0,2 a 0,3 s; o pico pode estar um pouco subestimado.
- O áudio sintético é de voz SAPI: não representa reunião real com ruído e sobreposição. Não testei fala sobreposta.
- A "verdade" do áudio real não existe: o número de falantes certo é uma suposição (2).
- Não testei o Sortformer 4spk v2.1 (recusado pelo crate 0.4.4 e pela branch principal). Um caminho alternativo, o crate 0.3.x, não foi tentado.
- Não testei o Multitalker Ultra (`multitalker-parakeet-ultra`) nem GPU/DirectML.
- O Multitalker TDT roda por blocos de 20 s: não serve para transcrição ao vivo com atraso de 1 s. Seria só para refazer a reunião depois da gravação.
- Nenhuma medição da qualidade em português com voz humana real (só vozes sintéticas).

## Reproduzir

1. Gerar o áudio (pwsh, não o Windows PowerShell 5, que não vê a voz Daniel): `pwsh -File experimentos/sortformer/gerar-4vozes.ps1`
2. Compilar: `$env:CARGO_TARGET_DIR='%USERPROFILE%\.cargo-target\tpyo-sortformer'; cd experimentos\sortformer; cargo build --release -j 2`
3. Medir (copia o ONNX Runtime para `modelos\ort` antes): `pwsh -File medir.ps1 -Exe <sortformer-teste.exe> -ArgList @('diar', <wav>, <nemotron3_diar_v3.onnx>, 'offline') -Saida <ficheiro>`
   - `diar <wav> <onnx> [offline|low|very-low|ultra]`
   - `mt <wav> <pasta-multitalker-streaming> <onnx> [normal|low|very-low|ultra]`
   - `tdt <wav> <pasta-multitalker-tdt> <onnx>`
   - Sistema atual: `tpyo-mcp.exe --simular-ao-vivo <wav> sistema`
4. Comparar: `python -I -X utf8 analisar.py` (lê `%USERPROFILE%\tpyo-mcp-testes\resultados`).
