# Modelos do tpyo-mcp e alternativas melhores

Consulta: 03/12/2026 (pesquisa na web; não corri nenhum destes modelos alternativos). Pedido do Eduardo: saber que modelo faz o quê e se há melhores.

## O que usamos hoje

| Parte | Modelo | O que faz | É IA? |
|---|---|---|---|
| Fala → texto | Whisper "small" (whisper.cpp, C++) | Transforma a fala em texto | Sim |
| Onde há fala e onde a voz muda | pyannote segmentation 3.0 (sherpa-onnx, C++) | Corta o áudio em trechos de fala | Sim |
| De quem é a voz | WeSpeaker ResNet34, VoxCeleb (sherpa-onnx) | Tira a impressão de voz de cada trecho (256 números) | Sim |
| Mesma pessoa ou não | Código Rust (`src/voz.rs`) | Compara a impressão com as vozes já conhecidas (cosseno, limiar 0,55) | Não, é só conta |
| Resumo | O modelo do agente que usa o MCP (Claude, etc.) | Lê a transcrição e escreve o resumo | Sim, mas fora do MCP |

## Alternativas

Marcação: **confere** (li na fonte primária), **em parte**, **não conferi** (só fonte secundária).

### Impressão de voz (quem fala)

| Modelo | O que dizem as fontes | Custo | Conferência |
|---|---|---|---|
| WeSpeaker ResNet293 (114 MB) | Menor erro na tabela do VoxSRC 2023: 0,447% contra 0,654% do CAM++ | ~4x o tamanho do atual (26 MB) | em parte: a pesquisa não mostrou os cabeçalhos da tabela |
| 3D-Speaker ERes2NetV2 | O melhor dos seis modelos do 3D-Speaker; ganhos em falas curtas | Um utilizador relata ~10x o tempo do CAM++ no CPU | em parte (artigos); o custo é relato de uma pessoa |
| 3D-Speaker CAM++ | Rápido; menor erro num teste com áudio abaixo de 1 s | Leve | em parte |

O sherpa-onnx já tem estes modelos convertidos (repositório `csukuangfj/speaker-embedding-models`). Trocar é mudar um ficheiro e o seu SHA-256 no `diarize.rs`, e medir de novo o limiar.

**Opinião minha:** para o nosso problema (falas curtas, ao vivo, CPU), o candidato a testar primeiro é o CAM++ ou o ERes2NetV2. O ResNet293 é mais preciso em falas longas, mas pesa mais. Sem medir no nosso teste, não dá para dizer qual ganha.

### Separação (onde a voz muda)

| Modelo | O que dizem as fontes | Conferência |
|---|---|---|
| pyannote community-1 | Erro menor que o 3.1 em todos os testes da ficha: AMI 22,7 → 19,9; AliMeeting 24,5 → 20,3; DIHARD 3 21,4 → 20,2. Troca o agrupamento por VBx | em parte (resumo da ficha do modelo) |
| pyannote Precision-2 / Precision-3 | 28% e 34% melhores que o community-1, segundo a própria empresa | não conferi; é serviço pago na nuvem, não corre no PC |

Não achei prova de que o community-1 já corra no sherpa-onnx. A maior parte do ganho dele vem do agrupamento (VBx), que nós já não usamos ao vivo: a identidade vem da nossa galeria.

### Fala → texto

| Modelo | O que dizem as fontes | Conferência |
|---|---|---|
| Whisper large-v3-turbo | Mais preciso que o "small"; já é opção nossa (`TPYO_MCP_WHISPER_MODEL`), mas mais lento no CPU | confere (já está no projeto) |
| NVIDIA Parakeet TDT 0.6b v3 | Multilíngue (inclui português); erro médio 6,34% contra ~7,4% do Whisper large-v3 no Open ASR Leaderboard; ~17x o tempo real num CPU antigo; corre no sherpa-onnx (630 a 680 MB) | não conferi: números de um blogue e de um projeto no GitHub; não há número só para português |

**Opinião minha:** o Parakeet v3 é o candidato mais interessante. Se os números se confirmarem em português, ele é mais rápido e mais preciso que o Whisper "small", e corre na mesma biblioteca que já usamos para as vozes. Precisa de teste nosso antes de trocar.

## Diarização: modelos pequenos e modelos que fazem tudo junto

Consulta: 03/12/2026, pesquisa na web. Não corri nenhum destes modelos.

### Só diarização (quem falou quando)

| Modelo | Tamanho | Ao vivo? | Roda no sherpa-onnx? | Conferência |
|---|---|---|---|---|
| pyannote segmentation 3.0 (o nosso) | ~6 MB | Sim, em bocados | Sim | confere |
| Reverb diarization v1 (Rev) | pequeno | Em bocados | Sim (`sherpa-onnx-reverb-diarization-v1`) | em parte; um espelho diz que é só para uso não comercial, não conferi na licença original |
| pyannote community-1 | pequeno | Não (lote) | Não achei prova | em parte |
| NVIDIA Sortformer 4spk v1 | 123 M parâmetros | Não (lote) | Não achei prova | em parte (ficha do modelo); máximo 4 falantes |
| NVIDIA Streaming Sortformer 4spk v2 / v2.1 | não achei o número | Sim | Não achei prova; há porte em Rust (`parakeet-rs`) | em parte; máximo 4 falantes |

### Tudo junto (texto + quem falou)

| Modelo | Tamanho | Ao vivo? | Português? | Conferência |
|---|---|---|---|---|
| NVIDIA Multitalker Parakeet Streaming 0.6B v1 | 0,6 B parâmetros | Sim | Não conferi; é baseado no Nemotron Speech Streaming, que pode ser só inglês | em parte; há ONNX int8 não oficial e porte em Rust (`parakeet-rs`, com Sortformer) |
| Microsoft VibeVoice-ASR | 7 B a 9 B (fontes divergem) | Não; até 60 min numa passada | GitHub diz mais de 50 línguas; ficha diz inglês e chinês | em parte; grande demais para o CPU deste PC |

Nenhum modelo "tudo junto" guarda nomes entre reuniões. Dão "falante 1, 2…". A galeria (`vozes.json`) continua a ser precisa para os nomes.

**Opinião minha:** o candidato mais próximo do que temos é o Streaming Sortformer + Multitalker Parakeet, via `parakeet-rs` (Rust). Antes de trocar, falta saber se fala português e quanto custa no CPU.

### Teste feito (03/12/2026)

Ver `experimentos/sortformer/RESULTADO.md`. Áudio sintético de 4 vozes: Multitalker TDT 68% do tempo no falante certo e 67% das palavras em português (3,5 GB, não é ao vivo); Multitalker streaming só faz inglês; Sortformer v3 sozinho 68% em 5,7 s; atual 45%. Nenhum achou as 4 vozes.

## Fontes

- Modelos de impressão de voz para o sherpa-onnx: https://huggingface.co/csukuangfj/speaker-embedding-models/tree/main
- WeSpeaker, VoxSRC 2023: https://arxiv.org/pdf/2306.15161
- ERes2NetV2: https://arxiv.org/pdf/2406.02167
- 3D-Speaker Toolkit: https://arxiv.org/pdf/2403.19971
- CAM++: https://arxiv.org/pdf/2303.00332
- Teste com áudio abaixo de 1 s: https://arxiv.org/pdf/2611.09516
- Relato do custo do ERes2NetV2: https://huggingface.co/phoenix124/kept-models
- pyannote community-1: https://huggingface.co/pyannote/speaker-diarization-community-1
- pyannote, modelos pagos: https://docs.pyannote.ai/models
- Parakeet TDT 0.6b v3: https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3/blob/main/README.md
- Parakeet em ONNX: https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx
- Open ASR Leaderboard: https://huggingface.co/blog/open-asr-leaderboard
- Blogue Parakeet vs Whisper: https://openwhispr.com/pt/blog/parakeet-vs-whisper-vs-nemotron
- Sortformer 4spk v1: https://huggingface.co/nvidia/diar_sortformer_4spk-v1
- Streaming Sortformer v2.1: https://huggingface.co/nvidia/diar_streaming_sortformer_4spk-v2.1
- Multitalker Parakeet Streaming: https://huggingface.co/nvidia/multitalker-parakeet-streaming-0.6b-v1
- ONNX int8 não oficial: https://huggingface.co/Recogment/parakeet-multitalker-int8-onnx
- parakeet-rs (Rust): https://docs.rs/crate/parakeet-rs
- Modelos de diarização do sherpa-onnx: https://csukuangfj.github.io/sherpa/onnx/speaker-diarization/models.html
- VibeVoice-ASR: https://huggingface.co/microsoft/VibeVoice-ASR e https://arxiv.org/abs/2601.18184
