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

- [ ] Captura de áudio própria (sistema + microfone), com silêncio preenchido pelo relógio (o loopback não entrega pacotes quando nada toca).
- [ ] Mistura dos dois canais num `.wav` 16 kHz mono no fim.
- [ ] whisper.cpp: baixar o zip e o modelo na 1.ª vez (com `.part`), correr `whisper-cli`, gravar o `.txt`.
- [ ] Ferramentas: gravar_audio / parar_audio / transcrever sem o Tpyo; as do Tpyo avisam se ele falta.
- [ ] Testes: mistura, reamostragem, preenchimento de silêncio, argumentos do whisper.
- [ ] Teste real no PC do Eduardo: gravar 10 s do som do computador **sem o Tpyo** e transcrever.
- [ ] README, release 0.3.0 (exe sem o nome do utilizador).

## Fase 2: quem falou (proposta de 02/12/2026, à espera do Eduardo)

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

- [ ] Gravar os dois canais também em separado (hoje só sai a mistura).
- [ ] `registar_minha_voz`: guarda a impressão da voz do dono, para o reconhecer no microfone.
- [ ] Diarização no MCP (download na 1.ª vez, ~40 MB), sobre cada canal.
- [ ] Linha do tempo de nomes do Teams durante `gravar_audio` (só leitura da janela).
- [ ] Juntar: voz → nome por sobreposição no tempo; transcrição do Whisper com os nomes.
- [ ] Testes com linhas do tempo falsas; teste real numa reunião com autorização.

## Regras

- Gravar exige `confirmar: true`. Grave reuniões só com o consentimento de quem participa.
- Nada sai do PC, exceto os downloads do whisper.cpp (GitHub) e do modelo (Hugging Face), na 1.ª vez.
