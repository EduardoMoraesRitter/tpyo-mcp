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

## Regras

- Gravar exige `confirmar: true`. Grave reuniões só com o consentimento de quem participa.
- Nada sai do PC, exceto os downloads do whisper.cpp (GitHub) e do modelo (Hugging Face), na 1.ª vez.
