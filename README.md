# tpyo-mcp

Servidor **MCP** (Model Context Protocol) pequeno, em Rust, que deixa um agente de IA (Claude Code, Claude Desktop, Cursor…) **gravar o áudio de reuniões (Teams, Zoom, Meet) e transcrevê-lo com quem disse cada frase**, em qualquer PC com Windows. Com o **Tpyo** instalado, ganha também a gravação da tela, a reunião ao vivo e a transcrição feita pelo próprio Teams.

O protocolo MCP está escrito à mão (`src/protocol.rs`), só com `serde_json`, para se perceber como um MCP funciona.

## Como funciona: que modelo faz o quê

Não usa Python. O código é todo Rust. A fala e as vozes são tratadas por IA, mas a correr no próprio PC.

| Parte | Modelo | O que faz |
|---|---|---|
| 1. Fala → texto | **Whisper** (rede neural; corre com o `whisper.cpp`, em C++) | Transforma a fala em texto |
| 2a. Trechos de fala | **pyannote segmentation 3.0** (corre com o `sherpa-onnx`, em C++) | Acha quando alguém fala e quando a voz muda |
| 2b. Impressão de voz | **WeSpeaker ResNet34** (também no `sherpa-onnx`) | Cria a "impressão da voz" de cada trecho: uma lista de 256 números |
| 3. Regra de comparação | Sem IA, só conta: código Rust em `src/voz.rs` | Compara cada impressão com as vozes já conhecidas. Semelhança acima do limite (0,55): é a mesma pessoa. Abaixo: cria "Pessoa N" |
| 4. Resumo | O modelo do agente que usa o MCP (Claude, etc.) | Lê a transcrição, escreve o resumo e guarda-o com `guardar_resumo` |

Onde corre:

- Tudo no próprio PC. O áudio não vai para a internet.
- Só na primeira vez baixa os modelos (Whisper ~465 MB e vozes ~56 MB).
- O resumo é a exceção: é escrito pelo agente, por isso o texto da transcrição vai para o serviço desse agente, como qualquer conversa com ele.

Há modelos melhores? Há candidatos, ainda por testar aqui: o **Parakeet TDT v3** para a fala (mais rápido no CPU, segundo as fontes), e o **CAM++** ou o **ERes2NetV2** para a impressão de voz em falas curtas. A comparação, com fontes e o que não foi conferido, está em [pesquisa-modelos.md](pesquisa-modelos.md).

## Resumo no fim da reunião (versão 0.9.0)

Este MCP não tem um modelo de texto lá dentro. Quem resume é o próprio modelo do agente. Quando a transcrição acaba, o `estado` diz ao agente o que fazer a seguir (campo `a_seguir`):

1. Ler a transcrição (`ler_transcricao`).
2. Se houver vozes só com número, perguntar quem são e usar `nomear_voz`.
3. Escrever o resumo: assunto, decisões, tarefas com responsável e prazo, pontos em aberto.
4. Guardar com `guardar_resumo`: fica em `<reunião>.resumo.md`, ao lado da transcrição, e aparece no painel.

Basta pedir *"para e faz o resumo"*.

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

**Texto durante a reunião (versão 0.4.0):** enquanto grava, o texto vai aparecendo num ficheiro `<gravação>.ao-vivo.txt`. A cada ~15 s de fala nova, de cada canal, o Whisper transcreve esse bocado e a linha é acrescentada. A ferramenta `ler_ao_vivo` devolve só as linhas novas desde a última leitura (`desde_linha`).

- **Quem fala, já ao vivo (versão 0.7.0):** cada bocado passa pela separação de vozes. Na sala: o dono pelo nome (se registou a voz) e "Sala – Pessoa 1, 2…". Online: o nome que o Teams mostra nesse momento; a voz fica ligada a esse nome daí em diante; sem nome, "Online – Pessoa 1, 2…". A mesma pessoa mantém o mesmo número durante a reunião.
- Os nomes ao vivo continuam **provisórios**: a versão certa é a transcrição completa, depois de `parar_audio`. Se o PC não der conta (mais de 45 s de atraso), a linha sai só com "Sala"/"Online", para o texto não ficar para trás.
- O áudio é cortado num momento de silêncio, para não partir palavras. Bocados sem voz são saltados, porque o Whisper inventa frases no silêncio.
- O áudio fica sempre guardado (a mistura e cada canal), para poder conferir depois.
- Na primeira gravação, o texto ao vivo só começa quando os downloads do Whisper e dos modelos acabarem (cerca de 530 MB). O áudio começa a ser gravado logo.

## Ferramentas

**Em qualquer PC com Windows (sem o Tpyo):**

| Ferramenta | O que faz |
|---|---|
| `gravar_audio` | Grava o som do PC e, se `microfone: true` (padrão), o microfone. Segue a janela da reunião para os nomes. Exige `confirmar: true` |
| `parar_audio` | Para, grava os `.wav` e transcreve com os nomes (se `transcrever` não for `false`) |
| `ler_ao_vivo` | Lê o texto da transcrição feita durante a gravação. Com `desde_linha`, devolve só as linhas novas |
| `registar_minha_voz` | Grava 15 s da voz do dono, para o reconhecer na sala. Exige `confirmar: true` |
| `nomear_voz` | Dá o nome certo a uma voz ("Sala – Pessoa 2" → "Maria"): troca no texto e guarda a voz para as próximas reuniões |
| `esquecer_voz` | Apaga uma voz guardada; sem nome, lista as que há |
| `guardar_resumo` | Guarda o resumo que o agente escreveu, ao lado da transcrição |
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

## Dar nome a uma voz (versão 0.8.0)

Quando o texto mostra "Sala – Pessoa 2", diga ao agente quem é: *"a Pessoa 2 é a Maria"* ou *"a Pessoa 1 sou eu"*. A ferramenta `nomear_voz`:

1. Troca o nome no texto ao vivo e na transcrição da reunião. O painel atualiza sozinho.
2. Guarda a **impressão da voz** com esse nome, em `vozes.json` na pasta das gravações.
3. Nas falas seguintes da mesma reunião, e nas próximas reuniões, essa voz já aparece com o nome (ao vivo e na transcrição completa).

Para o dono do PC, isto substitui o `registar_minha_voz`: usa as falas já gravadas.

- A impressão de voz é um dado biométrico. **Guarde a voz de outra pessoa só com o consentimento dela.** Fica só neste PC.
- `esquecer_voz` apaga uma voz guardada; sem nome, lista as que há.
- `guardar: false` troca só o texto, sem guardar a voz.
- A voz precisa de pelo menos 2,5 s de fala na reunião para ser guardada.
- O nome que o Teams mostra continua a mandar no canal online.

## Quem fala em tempo real (versão 0.7.0)

Como funciona, por bocado de ~15 s e por canal:

1. A separação de vozes (pyannote) acha os trechos de fala e onde a voz muda.
2. De cada trecho tira-se a **impressão de voz** (WeSpeaker, pela biblioteca `sherpa-onnx-c-api.dll` que já vem no pacote baixado; sem download novo).
3. A impressão é comparada com a **galeria** das vozes já ouvidas na reunião. Parecida (0,55 ou mais): é essa pessoa. Diferente, num trecho de 2,5 s ou mais: pessoa nova.
4. Com mais de uma voz no bocado, cada turno é transcrito à parte, para o Whisper não saltar falas.

Medido em 03/12/2026 com vozes sintéticas: a mesma voz dá 0,81 a 0,97 de semelhança; vozes diferentes dão 0,43 a 0,63. O limite começou em 0,7; no primeiro teste com vozes reais, a mesma pessoa virava várias, e baixou para 0,55 (acima do máximo medido entre vozes diferentes contra a média de uma voz: 0,51). Num PC com 70% do processador ocupado por outros programas, um bocado de 25 s levou 15 a 17 s a tratar.

Ver o texto ao vivo num terminal (além do painel no navegador):

```powershell
C:\Ferramentas\tpyo-mcp.exe --ao-vivo
```

Testar sem som, com um `.wav` de 16 kHz mono (passa pela transcrição ao vivo verdadeira):

```powershell
C:\Ferramentas\tpyo-mcp.exe --simular-ao-vivo reuniao.wav sistema
```

| Variável | Padrão | Para quê |
|---|---|---|
| `TPYO_MCP_LIMIAR_IMPRESSAO` | `0.55` | Semelhança mínima para ser a mesma pessoa. Menor = junta mais; maior = cria mais pessoas |
| `TPYO_MCP_VOZES_AO_VIVO` | ligado | `0` desliga a separação ao vivo (volta a "Sala"/"Online") |
| `TPYO_MCP_DEBUG_VOZES` | desligado | Escreve no stderr as semelhanças e os tempos (só números) |

Limites: falas com menos de 2,5 s não criam pessoa nova (ficam com a voz mais parecida); pessoas a falar ao mesmo tempo saem mal atribuídas; falta testar com vozes reais numa reunião.

## Painel ao vivo no navegador (versão 0.6.0)

Ao começar a gravação, o programa abre no navegador uma página com a transcrição ao vivo, que se atualiza sozinha a cada 2 s. Não precisa de abrir nada: basta a gravação começar. Para não abrir, diga `painel: false` em `gravar_audio`. Para reabrir depois, a ferramenta `abrir_painel_ao_vivo`.

- O painel só escuta no próprio PC (127.0.0.1). Não aceita caminhos nos pedidos e não altera nada: só mostra o texto.
- A página fica disponível mesmo depois de parar: mostra a última gravação.

## Paragem automática, avisos e volume (versão 0.5.0)

- **Para sozinha** quando a reunião fecha: a janela do Teams, Zoom ou Meet deixa de aparecer durante 60 s (depois de ter aparecido). Sem reunião, só para ao fim de 4 horas ou quando pedir.
- **Avisa o microfone fraco:** se o microfone não chega a 0,01 nos primeiros 45 s, o `ao-vivo.txt` e o `estado` (`ao_vivo.aviso`) dizem-no. A deteção de fala depende do ruído de fundo, por isso um microfone fraco mas limpo ainda gera texto.
- **Não inventa texto em silêncio:** frases como "(upbeat music)" ou "Legendas pela comunidade" são descartadas, e o Whisper não tenta transcrever sons que não são fala.
- **Balão no PC de quem grava**, ao começar e ao parar. **Quem participa da reunião tem de ser avisado pela pessoa** (o balão só aparece no PC dela).
- **Downloads retomam:** os modelos grandes (até 1,5 GB) continuam de onde pararam, e não há limite de 30 minutos.
- **Pedidos em paralelo:** uma tarefa longa (ex.: transcrever) já não bloqueia as outras ferramentas.
- O `estado` mostra as pastas dos modelos (`modelos.whisper` e `modelos.separacao_de_vozes`), para conferir se há cópias duplicadas.
- Links do Teams: só aceita `https` dos domínios da Microsoft (SharePoint, Stream, Teams).

## Limites conhecidos

- Vozes muito parecidas podem juntar-se numa só pelo timbre. No canal online o nome da janela do Teams corrige isso; na sala, não há nome para corrigir.
- A janela da reunião tem de estar aberta (pode estar por baixo de outras) para os nomes. Se a Microsoft mudar o desenho do Teams, a leitura pode precisar de ajuste.
- Uma reunião de 1 h leva uns 10 a 20 minutos a transcrever sem placa de vídeo.

## Testes

```powershell
cargo test
```

Os testes usam pastas temporárias, um "Tpyo falso" e linhas do tempo de nomes inventadas. Não gravam nada.

**Teste integral** (usa o MCP pelo protocolo, como o Claude, num PC sem o Tpyo; 23 passos, ~3 min depois dos downloads):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\teste-integral.ps1 -Exe C:\Ferramentas\tpyo-mcp.exe
```

Grava 6 s do som do PC (sem microfone), monta uma reunião com duas vozes sintéticas do Windows e confere: transcrição em segundo plano, separação de vozes ("Pessoa 1, 2, 1") e nomes ("Ana, Bruno, Ana"). Escolhe as vozes instaladas no PC (prefere a Maria e a David; se só houver uma voz, os passos de duas pessoas ficam N/A, sem falhar). `-UmaVoz` força o modo de uma voz só. Com `-ComSom`, toca essa reunião nas colunas enquanto grava (só quando puder tocar som). Nesse modo, o passo 6b confirma que o texto ao vivo apareceu antes de parar. Os passos 15 e 16 testam quem fala **ao vivo**, sem som: uma voz em 4 falas tem de ficar uma pessoa só, e duas vozes a alternar têm de dar "Pessoa 1, 2, 1, 2". Os passos 17 a 20 dão nome a uma voz, conferem que ela sai com o nome noutra reunião (completa e ao vivo) e que a outra voz nunca recebe esse nome, e apagam-na.

## Licença

MIT
