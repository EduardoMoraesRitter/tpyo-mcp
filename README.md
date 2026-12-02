# tpyo-mcp

Servidor **MCP** (Model Context Protocol) pequeno, em Rust, que deixa um agente de IA (Claude Code, Claude Desktop, Cursor…) controlar as gravações de reuniões do **Tpyo**: gravar a tela e o áudio de Zoom, Teams e Meet, e ler as transcrições.

É um exemplo para entender como um MCP funciona. O protocolo está escrito à mão em ~80 linhas (`src/protocol.rs`), só com `serde_json`.

## Como funciona

O MCP não grava nem transcreve sozinho. Ele fala com o Tpyo instalado pelos mesmos sinais que a bandeja do Tpyo usa:

```mermaid
flowchart LR
    A[Agente de IA] -- JSON-RPC por stdin/stdout --> M[tpyo-mcp]
    M -- "tpyo.exe --record-screen / --record-audio" --> T[Tpyo]
    M -- "escreve screen-rec.stop / audio-rec.stop" --> S[(pasta de estado<br>%LOCALAPPDATA%\tpyo)]
    T -- "cria/apaga *.state, escreve screen-rec.last" --> S
    M -- lê --> S
    T -- grava .txt --> R[(Transcrições\Reuniões)]
    M -- lê --> R
```

| Ferramenta | O que faz |
|---|---|
| `estado` | O que está a gravar agora (tela, áudio, reunião ao vivo) e há quanto tempo |
| `gravar_tela` | Começa a gravar a tela com o som do computador. Com uma reunião aberta, grava só a janela dela. Exige `confirmar: true` |
| `parar_tela` | Para e devolve o caminho do `.mp4` (imagem + som) |
| `gravar_audio` / `parar_audio` | O mesmo, só com o áudio. Exige `confirmar: true` |
| `listar_reunioes` | As transcrições mais recentes (nome, há quantas horas, tamanho) |
| `ler_transcricao` | O texto de uma transcrição (até 200 KB), pelo nome |
| `ultimo_video` | O caminho do último vídeo gravado |
| `iniciar_reuniao` | Grava o áudio da reunião (Teams, Zoom, Meet) e **transcreve ao vivo** na janela "Reunião ao vivo" do Tpyo. Exige `confirmar: true` |
| `parar_reuniao` | Para a gravação e devolve o nome da transcrição |
| `transcricao_do_teams` | Busca a **transcrição feita pelo próprio Teams**, a partir do link da gravação (SharePoint ou Stream). **Se a transcrição do Teams não estava ligada**, baixa o vídeo da gravação e transcreve pela voz; o campo `how` diz qual foi o caminho. Pode pedir para entrar na conta Microsoft |
| `transcrever_arquivo` | Transcreve no próprio computador um áudio ou vídeo gravado (por exemplo o `tela.mp4`) |

As transcrições (`iniciar_reuniao`, `transcricao_do_teams`, `transcrever_arquivo`) gravam um `.txt` em `Transcrições\Reuniões` e, se `nota` não for `false`, a nota no Obsidian.

## Regras de segurança

- **Gravar exige `confirmar: true`.** O agente só grava quando a pessoa pede. Grave reuniões só com o consentimento de quem participa.
- `ler_transcricao` só aceita um nome de ficheiro dentro da pasta das reuniões (sem `..`, `/`, `\`, `:`).
- Nada sai do computador. O stderr só diz o nome da ferramenta e se correu bem; nunca texto de reuniões.

## Instalar

Precisa do Tpyo instalado (Windows).

**Sem compilar (recomendado):** baixe o `tpyo-mcp.exe` (1 MB) da página de [Releases](https://github.com/EduardoMoraesRitter/tpyo-mcp/releases/latest). Não precisa do Rust nem do Cargo. Ponha-o numa pasta sua, por exemplo `C:\Ferramentas\tpyo-mcp.exe`.

Conferir o ficheiro (o valor tem de ser igual ao do `SHA256SUMS.txt` da release):

```powershell
Get-FileHash C:\Ferramentas\tpyo-mcp.exe
```

**Compilar você mesmo** (precisa do Rust):

```powershell
cargo build --release
```

Configuração por variáveis de ambiente (todas opcionais):

| Variável | Padrão |
|---|---|
| `TPYO_EXE` | `tpyo.exe` (no `PATH`) |
| `TPYO_STATE_DIR` | `%LOCALAPPDATA%\tpyo` |
| `TPYO_MEETINGS_DIR` | `%USERPROFILE%\Downloads\Transcrições\Reuniões` |

### Claude Code

```powershell
claude mcp add tpyo --env TPYO_EXE="C:\caminho\para\tpyo.exe" -- "C:\caminho\para\tpyo-mcp.exe"
```

Depois, por exemplo: *"o Tpyo está a gravar?"*, *"lista as minhas últimas reuniões"*, *"o que se decidiu na última reunião?"*.

## Testes

```powershell
cargo test
```

Os testes usam pastas temporárias e um "Tpyo falso" (uma thread que apaga o estado quando vê o pedido de parar). Não gravam nada.

Teste à mão pelo protocolo:

```powershell
'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"estado","arguments":{}}}' | .\target\release\tpyo-mcp.exe
```

## Licença

MIT
