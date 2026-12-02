# tpyo-mcp

Servidor **MCP** (Model Context Protocol) pequeno, em Rust, que deixa um agente de IA (Claude Code, Claude Desktop, Cursor…) **gravar o áudio de reuniões (Teams, Zoom, Meet) e transcrevê-lo com quem disse cada frase**, em qualquer PC com Windows. Com o **Tpyo** instalado, ganha também a gravação da tela, a reunião ao vivo e a transcrição feita pelo próprio Teams.

O protocolo MCP está escrito à mão (`src/protocol.rs`), só com `serde_json`, para se perceber como um MCP funciona.

## Quem disse cada frase (reuniões híbridas)

Numa reunião há quem esteja **na sala** e quem esteja **online**. O MCP trata cada grupo pelo seu canal:

| Canal | Quem está lá | Como sabe quem é quem |
|---|---|---|
| **Microfone** | Quem está na sala, com o dono do PC | **Timbre** (separação de vozes): "Sala – Pessoa 1, 2…". O dono aparece pelo nome se registou a voz (`registar_minha_voz`) |
| **Som do PC** | Quem está online | **Nome da janela da reunião** (quem o Teams/Zoom/Meet mostra a falar) + timbre. Se o Teams mostra o mesmo nome para vozes diferentes (várias pessoas num só portátil), fica "João" e "João (sala) 2"; sem nome, "Online – Pessoa N" |

Exemplo:

```
[00:00] Eduardo: Vamos começar.
[00:04] Sala – Pessoa 1: Eu trouxe os números.
[00:09] Ana: Já vi o relatório.
[00:15] João: Concordo.
[00:18] João (sala) 2: Só uma correção…
```

```mermaid
flowchart LR
    M[Microfone] --> R1[.microfone.wav]
    S[Som do PC] --> R2[.sistema.wav]
    J[Janela do Teams/Zoom/Meet] -- quem fala, a cada ~0,8 s --> N[.nomes.json]
    R1 --> D1[timbre da sala + voz do dono]
    R2 --> D2[timbre online]
    D1 & D2 --> TU[turnos: cada voz à parte, até 30 s]
    TU --> W[Whisper: todos os turnos numa chamada]
    W & N --> T[.txt com os nomes]
```

A transcrição é feita **turno a turno**: no teste integral, o Whisper no ficheiro inteiro saltou 8 s de fala de uma segunda voz. Com os turnos separados, nenhuma fala se perde. O ficheiro inteiro só se usa se a separação de vozes falhar.

A transcrição corre **em segundo plano**: `parar_audio` responde logo, e o `estado` mostra a fase (`transcricao.fase`) até ficar `feita`.

## Ferramentas

**Em qualquer PC com Windows (sem o Tpyo):**

| Ferramenta | O que faz |
|---|---|
| `gravar_audio` | Grava o som do PC e, se `microfone: true` (padrão), o microfone. Segue a janela da reunião para os nomes. Exige `confirmar: true` |
| `parar_audio` | Para, grava os `.wav` e transcreve com os nomes (se `transcrever` não for `false`) |
| `registar_minha_voz` | Grava 15 s da voz do dono, para o reconhecer na sala. Exige `confirmar: true` |
| `transcrever` | Transcreve um áudio (`.wav`, `.mp3`, `.flac`, `.ogg`). Numa gravação deste MCP, refaz com os canais e os nomes |
| `estado` | O que está a gravar agora |
| `listar_reunioes` / `ler_transcricao` | As transcrições mais recentes e o texto de cada uma |

**Só com o Tpyo instalado** (sem ele, dizem o que usar em vez delas): `gravar_tela`, `parar_tela`, `ultimo_video`, `iniciar_reuniao`, `parar_reuniao`, `transcricao_do_teams` (com reserva pela voz quando o Teams não transcreveu) e `transcrever_arquivo`.

## O que se baixa na primeira vez

Com o `curl.exe` e o `tar.exe` que já vêm com o Windows 10 e 11. Cada ficheiro tem **tamanho e SHA-256 fixos**: um ficheiro diferente é apagado e não corre. O curl usa `--ssl-revoke-best-effort`, para funcionar em redes de empresa que bloqueiam a verificação de revogação dos certificados (continua a recusar certificados revogados).

| O quê | De onde | Tamanho | Pasta |
|---|---|---|---|
| whisper.cpp (`whisper-cli.exe`) | GitHub ggml-org/whisper.cpp, versão fixa `b5907` | 9 MB | `%LOCALAPPDATA%\tpyo-mcp\whisper` |
| Modelo Whisper "small" | Hugging Face ggerganov/whisper.cpp | 465 MB | idem |
| Separação de vozes (sherpa-onnx 1.13.8, pyannote 3.0, WeSpeaker ResNet34) | GitHub k2-fsa/sherpa-onnx | 56 MB | `%LOCALAPPDATA%\tpyo-mcp\diarization` |

Depois disso, tudo corre no PC: nenhum áudio nem texto sai da máquina.

## Regras de segurança

- **Gravar exige `confirmar: true`.** O agente só grava quando a pessoa pede. **Grave reuniões só com o consentimento de quem participa.**
- A leitura da janela da reunião é só leitura (UI Automation). Os nomes ficam no `.nomes.json` ao lado da gravação; nunca vão para o stderr.
- `ler_transcricao` só aceita um nome de ficheiro dentro das pastas das reuniões (sem `..`, `/`, `\`, `:`).

## Instalar

**Sem compilar (recomendado):** baixe o `tpyo-mcp.exe` da página de [Releases](https://github.com/EduardoMoraesRitter/tpyo-mcp/releases/latest). Não precisa do Rust nem do Cargo. Ponha-o numa pasta sua, por exemplo `C:\Ferramentas\tpyo-mcp.exe`, e confira o ficheiro com o `SHA256SUMS.txt` da release:

```powershell
Get-FileHash C:\Ferramentas\tpyo-mcp.exe
```

**Ligar ao Claude Code:**

```powershell
claude mcp add tpyo --env TPYO_MCP_NOME="O seu nome" -- "C:\Ferramentas\tpyo-mcp.exe"
```

Depois, por exemplo: *"grava o áudio desta reunião"*, *"para e transcreve"*, *"o que se decidiu na última reunião?"*. Da primeira vez, *"regista a minha voz"* (fale normalmente durante 15 s).

**Compilar você mesmo** (precisa do Rust): `cargo build --release`.

Variáveis de ambiente (todas opcionais):

| Variável | Padrão | Para quê |
|---|---|---|
| `TPYO_MCP_NOME` | `Eu` | O seu nome nas transcrições |
| `TPYO_MCP_DIR` | `Documentos\tpyo-mcp` | Pasta das gravações e transcrições |
| `TPYO_MCP_LANG` | `auto` | Língua do Whisper (`pt`, `en`…) |
| `TPYO_MCP_WHISPER_MODEL` | `small` | Modelo do Whisper: `tiny`, `base` (mais rápido), `small`, `medium`, `large-v3-turbo` (mais preciso). Só estes, com impressão fixa |
| `TPYO_MCP_LIMIAR_VOZES` | `0.6` | Separação de vozes: menor = mais pessoas. Medido: uma voz feminina e uma masculina só se separam com 0,6 ou menos; uma só voz fica uma até 0,9 |
| `TPYO_EXE` | `tpyo.exe` (no `PATH`) | O Tpyo, se estiver instalado |
| `TPYO_STATE_DIR` | `%LOCALAPPDATA%\tpyo` | Estado do Tpyo |
| `TPYO_MEETINGS_DIR` | `%USERPROFILE%\Downloads\Transcrições\Reuniões` | Transcrições do Tpyo |

## Limites conhecidos

- Vozes muito parecidas podem juntar-se numa só pelo timbre. No canal online o nome da janela do Teams corrige isso; na sala, não há nome para corrigir.
- A janela da reunião tem de estar aberta (pode estar por baixo de outras) para os nomes. Se a Microsoft mudar o desenho do Teams, a leitura pode precisar de ajuste.
- Uma reunião de 1 h leva uns 10 a 20 minutos a transcrever sem placa de vídeo.

## Testes

```powershell
cargo test
```

Os testes usam pastas temporárias, um "Tpyo falso" e linhas do tempo de nomes inventadas. Não gravam nada.

**Teste integral** (usa o MCP pelo protocolo, como o Claude, num PC sem o Tpyo; 14 passos, ~35 s depois dos downloads):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\teste-integral.ps1 -Exe C:\Ferramentas\tpyo-mcp.exe
```

Grava 6 s do som do PC (sem microfone), monta uma reunião com duas vozes sintéticas do Windows e confere: transcrição em segundo plano, separação de vozes ("Pessoa 1, 2, 1") e nomes ("Ana, Bruno, Ana"). Com `-ComSom`, toca essa reunião nas colunas enquanto grava (só quando puder tocar som).

## Licença

MIT
