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

## Fase 3: correções da revisão feita no PC do colega (02/12/2026, feitas)

Análise de cada ponto contra o código, antes de executar:

| # | Ponto da revisão | Confere? | Prova no código | Correção |
|---|---|---|---|---|
| 1 | `curl.exe` falha na rede da empresa (`CRYPT_E_NO_REVOCATION_CHECK`) | Sim, e bloqueia toda a transcrição | `whisper.rs:64`, `diarize.rs:75`: `curl -fsSL` sem opção de revogação | `--ssl-revoke-best-effort` (recusa certificado revogado; só tolera o servidor de revogação calado) |
| 2 | `estado` diz `janela_da_reuniao_aberta: false` sem o Tpyo | Sim | `tools.rs:198` lê `meeting.window`, que só o Tpyo escreve | Sem o Tpyo, perguntar ao `names.rs` se há janela de reunião |
| 3 | Downloads sem verificação do conteúdo | Sim (só o tamanho do sherpa-onnx é conferido; o modelo usa `resolve/main`, que pode mudar) | `whisper.rs:29`, `diarize.rs:21` | SHA-256 fixo dos 5 ficheiros e o modelo num commit fixo do Hugging Face; ficheiro diferente é apagado e não corre |
| 4 | Cópia do áudio em `C:\Users\Public` | Sim: essa pasta é legível por todas as contas do PC | `diarize.rs:160` tenta `%PUBLIC%` primeiro | Primeiro `%TEMP%` (com nome curto 8.3 se tiver acentos); `%PUBLIC%` só em último caso |
| 5 | Janela errada do Teams | Em parte: a janela da reunião já vem primeiro (`names.rs:371`), mas se ela não mostrar riquadros, a janela principal do chat é lida a cada 0,8 s | `names.rs:309-324` | Se há janela que parece reunião, não ler as outras |
| 6 | O servidor bloqueia durante a transcrição (10 a 20 min) | Sim, e o cliente MCP pode desistir por tempo | `generic.rs` `stop()` transcreve dentro do pedido | Transcrever numa thread; `parar_audio` responde já; `estado` mostra o progresso; `listar_reunioes` mostra quando acaba |
| — | Sessão com a v0.2.1 | Não é código | Processos abertos antes da troca | Abrir sessão nova no Claude do PC do colega |

- [x] 1. `--ssl-revoke-best-effort` em `fetch.rs` (comum aos dois); mensagem diz que a rede da empresa pode bloquear.
- [x] 2. `estado` sem o Tpyo usa `names::meeting_open`; mostra também a transcrição em curso.
- [x] 3. SHA-256 e tamanho fixos dos 5 ficheiros; modelo no commit 5359861 do Hugging Face; só modelos conhecidos; marca `verificado.txt` (instalação sem marca, como a v0.3.0, faz-se de novo). O modelo já baixado bateu com o hash publicado.
- [x] 4. Cópia do áudio em `%TEMP%` (privada) primeiro; `%PUBLIC%` só em último caso.
- [x] 5. `only_meetings`: com janela de reunião, o chat do Teams não é lido.
- [x] 6. Transcrição em segundo plano; `parar_audio` responde em 0 s; `estado` mostra a fase.
- [x] Testes de cada ponto (22 automáticos) e release 0.3.1.
- [x] Teste integral `scripts/teste-integral.ps1` (14 passos, pelo protocolo, sem o Tpyo, vozes sintéticas do Windows): 14/14 em 35 s.
- [x] Achados do teste integral, corrigidos: (a) o PowerShell 5.1 manda o BOM no 1.º pedido → o servidor ignora-o; (b) o limiar 0,9 do Tpyo juntava uma voz feminina e uma masculina; medido: separam só com ≤ 0,6, e uma só voz fica uma de 0,5 a 0,9 → 0,6 (`TPYO_MCP_LIMIAR_VOZES`); (c) o Whisper no ficheiro inteiro saltou 8 s de fala da 2.ª voz → transcrição por turnos (cada voz à parte, todas numa chamada), com o ficheiro inteiro só como reserva, e `-mc 0`.
- [ ] Teste com som (`-ComSom`: toca a reunião sintética nas colunas e grava-a) — precisa de autorização para tocar som.
- [ ] Levar o limiar 0,6 e a transcrição por turnos ao Tpyo (o Tpyo usa 0,9) — decisão do Eduardo.

## Fase 4: transcrição ao vivo sem o Tpyo (pedido de 02/12/2026)

Pedido: "preciso que ele mostre a transcrição durante o processo e também grave o áudio, assim posso validar depois".

- [x] `live.rs`: thread que, a cada ~15 s de áudio novo de cada canal, corta num ponto de silêncio, salta bocados sem voz, transcreve com o Whisper e acrescenta `[mm:ss] Nome: texto` a `<gravação>.ao-vivo.txt`.
- [x] Nome ao vivo: o do Teams naquele momento (online) ou "Sala"/"Online"; os nomes finais continuam a vir da transcrição completa.
- [x] Os downloads do Whisper começam ao começar a gravar (com trinco: a fase ao vivo e a final não baixam o mesmo ficheiro ao mesmo tempo).
- [x] Ferramenta `ler_ao_vivo` (a partir da linha N) e `estado.ao_vivo`.
- [x] O áudio fica guardado (mistura e cada canal) para validar.
- [x] Testes do corte em silêncio, do salto de silêncio e da thread com um transcritor falso (24 automáticos); teste integral sem som 15/15.
- [ ] Teste integral com som (`-ComSom`): texto ao vivo antes de parar, com o Whisper real. Só depois: release 0.4.0.

## Regras

- Gravar exige `confirmar: true`. Grave reuniões só com o consentimento de quem participa.
- Nada sai do PC, exceto os downloads do whisper.cpp (GitHub) e do modelo (Hugging Face), na 1.ª vez.

## Fase 5: correções do teste no PC do colega (02/12/2026)

- [x] 1. Microfone fraco: a deteção de fala passou a ser relativa ao ruído de fundo (era um 0,01 fixo). Teste: microfone a 0,006 com fala conta; zumbido constante não.
- [x] 2. Aviso de volume baixo: ao fim de 45 s, uma linha no `ao-vivo.txt` e `estado.ao_vivo.aviso`.
- [x] 3. Gravação para sozinha: quando a reunião fecha (60 s sem a janela, depois de ter aparecido); limite de 4 h. Teste da regra (função pura).
- [x] 4. `parar_audio` demorava 30 s: a espera pela transcrição ao vivo passou a 3 s; o resto acaba em segundo plano.
- [x] 5. Frases inventadas em silêncio ou música: filtro `is_noise` e `-sns` no Whisper. Teste com os exemplos.
- [x] 6. Aviso de gravação: balão no PC de quem grava, ao começar e ao parar. Quem participa tem de ser avisado pela pessoa (não há forma técnica de avisar os outros participantes).
- [x] 7. Pedidos bloqueados: as chamadas de ferramentas correm em paralelo; `initialize` e o resto continuam na ordem.
- [x] 8. `estado` com formatos misturados: agora tudo é `{ "ativo": ... }`.
- [x] 9. Download com limite de 30 min: sem limite total; retoma de onde parou (`-C -`); o `.part` fica se a ligação cair.
- [~] 10. Pasta de modelos duplicada (caminho real e virtual da app Claude): não consegui confirmar, porque é o PC do colega. O `estado` agora mostra os caminhos para conferir.
- [x] 11. Validação do link do Teams: só https, e só domínios da Microsoft; sem utilizador no endereço. Teste com casos que devem falhar.
- [ ] 12. Testes com som real, com duas vozes e com uma reunião real com várias pessoas: continuam por fazer (precisam de som e de uma reunião real, com autorização).
## Fase 6: separar as vozes em tempo real (plano de 03/12/2026, à espera do "sim")

Pedido do Eduardo: o texto ao vivo já deve dizer quem fala ("Pessoa 1", "Pessoa 2", nomes), sem esperar pelo fim.

### Ideia: a "galeria de vozes"

Hoje a separação pelo timbre só corre depois de parar, sobre a gravação inteira. Ao vivo, cada bocado de ~15 s é separado à parte, e o problema é manter a mesma pessoa com o mesmo número de um bocado para o outro. Solução com as ferramentas que já temos (sem download novo):

1. Guardar uma **galeria**: ~5 s da voz de cada pessoa já ouvida (em memória e num `.wav` temporário privado).
2. Para cada bocado novo: juntar `galeria + bocado` num só áudio e correr a separação (sherpa-onnx, a mesma já instalada).
3. Cada voz do bocado que cai no mesmo grupo de uma voz da galeria **é essa pessoa**. Voz que não cai em nenhum grupo é **pessoa nova**: ganha número e entra na galeria.
4. É o mesmo truque que já reconhece a voz do dono (`diarize_room`), que foi testado.

| Canal | Galeria começa com | Nome ao vivo |
|---|---|---|
| Microfone (sala) | a voz do dono, se registada | "Eduardo", "Sala – Pessoa 1, 2…" |
| Som do PC (online) | vazia | nome do Teams quando ele mostra; a voz fica ligada a esse nome daí em diante; sem nome: "Online – Pessoa N" |

Quando uma voz ganha nome mais tarde (o Teams mostra "Ana" enquanto a "Pessoa 2" fala), as linhas antigas dessa voz são corrigidas no ficheiro ao vivo e no painel.

### Itens

- [ ] 1. Medir primeiro (antes de escrever a função): tempo da separação em `galeria (até 8 vozes × 5 s) + 15 s` e uso de CPU com o Whisper a correr ao mesmo tempo. Teto: a separação de um bocado tem de levar menos de 5 s.
- [ ] 2. `galeria.rs` (funções puras + testes): escolher os 5 s mais limpos de uma voz; mapear grupos do bocado para pessoas da galeria; criar pessoa nova; limite de 12 vozes por canal.
- [ ] 3. Ligar ao `live.rs`: por bocado, separar → cortar em turnos → Whisper por turno → linha com o nome. Se a separação falhar ou demorar, a linha sai como hoje ("Sala"/"Online"): o texto nunca fica à espera.
- [ ] 4. Voz → nome do Teams ao vivo, com correção das linhas antigas; o painel mostra os nomes atualizados.
- [ ] 5. Testes automáticos com separador falso: mesma pessoa em bocados diferentes mantém o número; pessoa nova ganha número novo; **prova do medidor**: uma só voz em 6 bocados nunca vira 2 pessoas.
- [ ] 6. Teste integral ao vivo com as duas vozes sintéticas a alternar em 4 bocados: esperado "Pessoa 1, 2, 1, 2" e, com nomes, "Ana, Bruno, Ana, Bruno". Com uma voz só no PC: N/A.
- [ ] 7. Teste com som (`-ComSom`) e depois numa reunião real, com consentimento. Só então release 0.7.0.

### Limites que já se conhecem

- O atraso continua em 15 a 30 s (é o tamanho do bocado). Baixar para ~8 s é possível, mas a separação erra mais com pouca fala.
- Falas com menos de ~2 s e pessoas a falar ao mesmo tempo saem mal atribuídas ao vivo; a transcrição completa, no fim, continua a ser a versão certa.
- Vozes muito parecidas podem juntar-se (limiar 0,6); online, o nome do Teams corrige.

### Alternativa mais forte, se a galeria não chegar

Usar a biblioteca do sherpa-onnx (DLL `sherpa-onnx-c-api`, que vem no mesmo pacote já baixado) para tirar a "impressão digital" de cada voz e comparar diretamente, sem regravar a galeria. É mais rápido e mais preciso, mas exige ligar o Rust à DLL e novos testes. Fica para depois de medir o item 1 e o 6. Por confirmar: que a DLL vem mesmo no pacote `shared-MT-Release-no-tts` 1.13.8.

Teto: 3 rodadas. Se o item 6 não passar em 3 tentativas, parar e relatar.
