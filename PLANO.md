# Plano: tpyo-mcp genérico (sem o Tpyo)

Pedido do Eduardo (02/12/2026): o MCP tem de correr no PC de um colega, sem o Tpyo instalado. O essencial é gravar o áudio da reunião e transcrevê-lo.

Decisão: transcrição local com **whisper.cpp + modelo "small"** (a recomendação; o Eduardo recusou a pergunta, por isso fica o padrão). Fácil de trocar por variável de ambiente.

## Como fica

| Ferramenta | Sem o Tpyo | Como |
|---|---|---|
| `gravar_audio` / `parar_audio` | **Sim** | WASAPI direto no Windows: som do computador (loopback) + microfone opcional, mistura em `.wav` 16 kHz mono |
| `transcrever` | **Sim** | whisper.cpp (`whisper-cli.exe`), baixado na 1.ª vez para `%LOCALAPPDATA%\tpyo-mcp\whisper`, com o modelo `ggml-small.bin` (488 MB) |
| `estado`, `listar_reunioes`, `ler_transcricao` | **Sim** | Pasta `Documentos\tpyo-mcp` |
| `gravar_tela`, `iniciar_reuniao`, `transcricao_do_teams`, `ultimo_video` | Só com o Tpyo | Dizem "precisa do Tpyo" quando ele não existe |

## Itens

- [x] Captura de áudio própria (sistema + microfone), com silêncio preenchido pelo relógio. Teste real: 10 s do som do PC → 10,1 s no .wav.
- [x] Mistura dos dois canais num `.wav` 16 kHz mono, e cada canal em separado.
- [x] whisper.cpp: baixou sozinho (9 MB + 465 MB) e transcreveu o áudio de teste em 25 s, com tempos (CSV).
- [x] Ferramentas genéricas sem o Tpyo; as do Tpyo avisam se ele falta.
- [x] Testes automáticos: 20, verdes.
- [x] Teste real sem o Tpyo (TPYO_EXE inexistente): gravar 10 s, parar, separar vozes, transcrever. Achado: o sherpa-onnx não abre caminhos com acentos ("Reunião") → cópia para %PUBLIC% e nomes curtos 8.3.
- [x] README e release 0.3.0 (exe de 1,5 MB, sem o nome do utilizador, 14 ferramentas).

## Fase 2: quem falou (aprovada e feita em 02/12/2026)

Juntar dois sinais, cada um cobre o buraco do outro:

| Sinal | Dá | Falha quando |
|---|---|---|
| **Timbre** (diarização: sherpa-onnx + pyannote + WeSpeaker, os mesmos modelos do Tpyo) | "Pessoa 1, 2, 3…" por voz | Não sabe os nomes |
| **Teams** (UI Automation: quem está a falar na janela, como o `speakers.rs` do Tpyo) | O nome real e a hora | Várias pessoas na mesma sala com um só computador aparecem com um nome só |

Junção: durante a gravação, guardar a linha do tempo "quem o Teams mostra a falar". No fim, a diarização separa as vozes; cada voz recebe o nome do Teams com que mais coincide no tempo. Vozes que nunca coincidem com um nome ficam "Pessoa da sala 1, 2…".

Reunião híbrida (Eduardo, 02/12/2026: "tem pessoas na mesma sala e pessoas online, precisa ter as duas opções"): separar **cada canal à parte**.

| Canal | Quem está lá | Como se nomeia |
|---|---|---|
| Microfone | Quem está **na sala** com o dono do PC | Timbre → "Sala: Pessoa 1, 2…"; o dono pelo timbre, se registou a voz (`registar_minha_voz`, 15 s) |
| Som do PC | Quem está **online** | Timbre + nome do Teams; duas vozes com o mesmo nome do Teams (sala do outro lado) → "João", "João (sala) 2" |

- [x] Os dois canais em separado, com o volume a cada 100 ms (decide de que canal veio cada frase).
- [x] `registar_minha_voz`. Teste com áudios do projeto: com a amostra sai "Eduardo"; sem ela, "Sala – Pessoa 1".
- [x] Diarização sobre cada canal (sherpa-onnx 1.13.8, 56 MB, baixada sozinha).
- [x] Linha do tempo de nomes (names.rs, adaptado do speakers.rs do Tpyo por um subagente). Só testada sem reunião aberta.
- [x] Junção. Achado no teste: duas vozes parecidas juntam-se pelo timbre; no canal online o nome do Teams naquele momento passa a mandar (pick_online). Teste com 2 vozes + nomes: Ana, Bruno, Ana.
- [x] Testes com linhas do tempo falsas.
- [ ] Teste numa reunião real do Teams com pessoas na sala e online (com o consentimento de quem participa).

## Regras

- Gravar exige `confirmar: true`. Grave reuniões só com o consentimento de quem participa.
- Nada sai do PC, exceto os downloads do whisper.cpp (GitHub) e do modelo (Hugging Face), na 1.ª vez.
