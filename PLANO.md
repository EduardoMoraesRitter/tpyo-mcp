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
## Fase 6: separar as vozes em tempo real (feito em 03/12/2026, versão 0.7.0)

Pedido do Eduardo: o texto ao vivo já deve dizer quem fala ("Pessoa 1", "Pessoa 2", nomes), sem esperar pelo fim.

### O que ficou

Por bocado e por canal: separação de vozes → impressão de voz de cada trecho (DLL `sherpa-onnx-c-api`, num processo auxiliar `--impressao`) → galeria das vozes da reunião (cosseno, limiar 0,7) → turnos → Whisper por turno.

| Canal | Galeria começa com | Nome ao vivo |
|---|---|---|
| Microfone (sala) | a voz do dono, se registada | o nome do dono, "Sala – Pessoa 1, 2…" |
| Som do PC (online) | vazia | nome do Teams quando ele mostra; a voz fica ligada a esse nome; sem nome: "Online – Pessoa N" |

### Itens

- [x] 1. Medir primeiro. A ideia inicial (regravar a galeria e separar `galeria + bocado`) levou 9,6 s para 55 s de áudio: acima do teto de 5 s. **Rejeitada.** A alternativa (impressões pela DLL) levou 2,0 s para 12 ficheiros.
- [x] 2. `voz.rs`: `Gallery` (cosseno, média por voz, máximo de 12 vozes, só trechos de 2,5 s ou mais criam pessoa), `LiveVoices`, auxiliar `--impressao`, leitura do bloco `data` do `.wav`.
- [x] 3. Ligado ao `live.rs`: `Engines` (bocado inteiro, turno a turno, separador). Com atraso acima de 45 s, salta a separação.
- [x] 4. Voz → nome do Teams ao vivo (`live_who`, `Bound`). **Não feito:** corrigir as linhas antigas no ficheiro; a transcrição completa já traz os nomes certos.
- [x] 5. Testes com separador falso; prova do medidor (uma voz em 6 bocados nunca vira 2 pessoas; trecho curto nunca cria pessoa).
- [x] 6. Teste integral, passos 15 e 16 (sem som, modo `--simular-ao-vivo`): uma voz → "1"; duas vozes → "1,2,1,2". 18 de 18 passos OK.
- [ ] 7. Teste com som (`-ComSom`) e numa reunião real, com consentimento. Vozes reais podem pedir outro limiar.

### Medições (03/12/2026, vozes sintéticas Maria e David)

| O quê | Resultado |
|---|---|
| Mesma voz, trechos de 0,7 a 7,5 s | 0,81 a 0,97 |
| Vozes diferentes | 0,43 a 0,63 |
| Limiar escolhido | 0,7 |
| Separação de um bocado de 25 s | 2,7 a 5,0 s |
| Whisper por turno, sem `-ac` / com `-ac` | 8,0 s / 5,9 s (turno de 9 s) |
| Bocado de 25 s, tudo | 15 a 17 s (PC com 70% do processador ocupado) |

### Erros achados no caminho

1. O Whisper no bocado inteiro saltou as falas da segunda voz (noutra língua). Correção: um turno por voz.
2. O agrupamento da separação juntou duas vozes num bocado de 19 s. Correção: a identidade vem da impressão de cada trecho contra a galeria, não do agrupamento.
3. A "Pessoa 1" era quem tinha o trecho mais longo. Correção: ordem de fala.
4. Teste do painel falhava 1 vez em 6 (ligação fechada com dados por ler). Correção: ler os cabeçalhos e fechar por ordem.

### Limites

- Atraso de 15 a 30 s (tamanho do bocado), mais o tempo de tratar.
- Falas curtas e pessoas a falar ao mesmo tempo saem mal atribuídas ao vivo.
- Medido só com vozes sintéticas. Vozes reais no mesmo microfone são mais parecidas entre si.

## Fase 7: dar nome a uma voz e lembrar-se dela (pedido de 03/12/2026)

Pedido do Eduardo (foto de outra sessão): depois de dizer quem é a "Sala – Pessoa 2", a ferramenta troca o nome sozinha e reconhece essa voz nas reuniões seguintes.

- [x] 1. `vozes.json` na pasta das gravações: nome + impressão de voz (`voz.rs`: `Known`, `load_known`, `save_known`, `upsert_known`, `best_known`).
- [x] 2. Galeria com nomes (`sync_known`, `who`): a voz conhecida aparece pelo nome; "Pessoa N" conta só as vozes sem nome. A voz do dono (`minha-voz.wav`) é uma voz com nome como as outras.
- [x] 3. Ferramenta `nomear_voz` (`de`, `para`, `guardar`, `canal`, `reuniao`). No texto principal troca pelo nome; nos outros textos da mesma reunião troca pela voz.
- [x] 4. Durante a gravação, as linhas seguintes saem com o nome novo: a thread ao vivo relê o `vozes.json` quando ele muda. **Testado só por teste unitário** (`sync_known`), não numa gravação real.
- [x] 5. Transcrição completa: vozes conhecidas saem com o nome (`apply_known`).
- [x] 6. Ferramenta `esquecer_voz`.
- [x] 7. Teste integral, passos 17 a 20: 22 de 22 passos OK. README. Release 0.8.0.

Prova do medidor: uma voz diferente da guardada nunca recebe o nome guardado.

Por testar: nomear uma voz a meio de uma gravação real; vozes reais (só medi com vozes sintéticas).

## Fase 8: resumo no fim, explicação dos modelos e limite 0,55 (pedido de 03/12/2026, versão 0.9.0)

- [x] 1. README: secção "Como funciona: que modelo faz o quê" (Whisper, pyannote, WeSpeaker, regra em Rust, resumo pelo agente).
- [x] 2. Pesquisa "há modelos melhores?" em `pesquisa-modelos.md`, com fontes e o que não foi conferido. Candidatos por testar: Parakeet TDT v3 (fala), CAM++ e ERes2NetV2 (impressão de voz).
- [x] 3. Resumo pelo próprio modelo do agente: `estado.transcricao.a_seguir` e as instruções do MCP dizem o que fazer; ferramenta `guardar_resumo` grava `<reunião>.resumo.md`; o painel mostra-o.
- [x] 4. Limite da mesma voz: 0,7 → 0,55. Motivo: no primeiro teste real (PC do colega), com 0,7 a mesma pessoa virava várias, e com 0,5 ficou melhor. 0,55 fica acima do máximo medido entre vozes diferentes (0,51).
- [x] 5. Teste integral: passo 13b. 23 de 23 passos OK.
- [ ] 6. Testar o Parakeet TDT v3 e o CAM++ no teste integral e numa gravação real, e comparar com os atuais.

## Fase 9: testar o Sortformer + Multitalker Parakeet e pegar um podcast do Spotify (pedido de 03/12/2026)

Pedido do Eduardo: "vamos fazer esse teste de 4 falantes e ver se compensa, ele roda junto com o próprio modelo que transcreve" e "pegar a transcrição do episódio do Spotify ou baixar o áudio".

- [x] 1. Subagente A: achar a transcrição ou o áudio público do episódio (RSS do podcast, não o áudio protegido do Spotify). Áudio fica fora do git em `C:\Users\eduar\tpyo-mcp-testes\spotify\`. Nota em `experimentos/spotify.md`.
- [x] 2. Subagente B: projeto de teste `experimentos/sortformer/` com `parakeet-rs` (Streaming Sortformer v2.1 + Multitalker Parakeet 0.6B). Modelos fora do git.
- [x] 3. Áudio sintético com 4 vozes (Maria, Daniel, David, Zira), gravado em ficheiro, sem tocar som.
- [x] 4. Comparar com o atual (`--simular-ao-vivo`): falantes certos, tempo, memória, qualidade do texto em português.
- [x] 5. Repetir no áudio real do podcast (primeiros minutos).
- [x] 6. Veredicto: compensa ou não. Resultado em `experimentos/sortformer/RESULTADO.md` e em `pesquisa-modelos.md`.

Prova do medidor: o áudio sintético tem 4 vozes conhecidas e turnos com tempos conhecidos; um modelo que diga 2 ou 3 falantes falha.

Resultado (03/12/2026): áudio público pelo RSS (podcast a16z, em inglês). O Sortformer 4spk v2.1 não abriu no parakeet-rs; usado o v3. Nenhum sistema achou as 4 vozes (todos 3). Melhor: Multitalker TDT, 68% do tempo no falante certo e 67% das palavras em português, mas 3,5 GB de memória e não é ao vivo. Atual: 45% e 50%. Veredicto: não trocar o ao vivo; o TDT é candidato só para refazer a reunião depois de gravada. Conferi: o `analisar.py` reproduz os números.

- [ ] 7. Investigar: no podcast real o sistema atual só deu rótulo a 52 s de 300 s (um só falante). Pode ser o salto da separação quando o atraso passa de 45 s (`MAX_LAG`).
- [ ] 8. Se o Eduardo quiser: testar o TDT como passo de `transcrever` depois da reunião (fora do ao vivo).
