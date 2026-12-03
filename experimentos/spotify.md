# Experimento: áudio de podcast a partir do link do Spotify

Data: 03/12/2026

## Resultado
Deu certo. O episódio tem MP3 público no feed RSS do editor. Não foi preciso usar o Spotify nem o MCP universal_content.

## Episódio
- Podcast: The a16z Show (Andreessen Horowitz)
- Episódio: "Why It Still Matters to Know What's AI | Pangram's Max Spero"
- Link Spotify: https://open.spotify.com/episode/2D2MSAzRhOB88jTQ8ZdBCz
- Idioma: inglês (não é português).
- Pessoas: 2 falam, pela descrição. Olivia Moore (a16z) entrevista Max Spero (CEO da Pangram).

## Origem do áudio
- Feed RSS: https://feeds.simplecast.com/JGE3yC0V
- Enclosure (MP3 do editor): https://mgln.ai/e/1344/afp-848985-injected.calisto.simplecastaudio.com/3f86df7b-51c6-4101-88a2-550dba782de8/episodes/f3af5f95-e6a7-464a-b42f-2d50daf046ff/audio/128/default.mp3 (com parâmetros de query do feed)
- Achado pelo Apple Podcasts lookup (iTunes search). GUID: 0d9fc9b0-00c9-46de-8741-f9fc93f0da49.
- O MP3 vem de um serviço com anúncios injetados ("injected"). Pode haver trecho de anúncio.

## Duração e tamanho
- Duração real: 3076 s (51 min 16 s). O feed diz 00:51:16.
- MP3: 49.221.068 bytes (cerca de 47 MB).

## Transcrição oficial
Não. O item do RSS não tem tag `podcast:transcript`.

## Arquivos locais (fora do git)
Pasta: %USERPROFILE%\tpyo-mcp-testes\spotify\
- episodio.mp3 (49,2 MB)
- episodio.wav (16 kHz, mono, 98,4 MB, 3076 s)
- episodio-5min.wav (16 kHz, mono, 9,6 MB, 300,0 s)
- feed.xml (feed RSS completo, 8,9 MB)

Conversão feita com o ffmpeg do Chocolatey (C:\ProgramData\chocolatey\bin\ffmpeg.exe). Nada novo foi instalado.

## Limites
- O áudio é em inglês, então não testa português.
- Não foi tocado som nem rodado modelo de transcrição.
