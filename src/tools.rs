//! As ferramentas do MCP.
//!
//! **Genéricas (qualquer PC com Windows):** `gravar_audio`, `parar_audio`, `transcrever`,
//! `estado`, `listar_reunioes`, `ler_transcricao`. Gravam e transcrevem sozinhas (ver `generic.rs`).
//!
//! **Só com o Tpyo instalado:** `gravar_tela`, `parar_tela`, `ultimo_video`, `iniciar_reuniao`,
//! `parar_reuniao`, `transcricao_do_teams`, `transcrever_arquivo`.
//!
//! Como o Tpyo é controlado (o mesmo que a bandeja dele usa):
//! - **começar**: lançar `tpyo.exe --record-screen` ou `tpyo.exe --record-audio`;
//! - **saber o estado**: existe `screen-rec.state` / `audio-rec.state` / `recording.state` /
//!   `meeting.window` na pasta de estado (`%LOCALAPPDATA%\tpyo`);
//! - **parar**: escrever `screen-rec.stop` / `audio-rec.stop` nessa pasta;
//! - **resultado**: `screen-rec.last` diz onde ficou o último vídeo;
//! - **transcrições**: os `.txt` das reuniões em `Transcrições\Reuniões`.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Onde estão o Tpyo, o estado dele e as transcrições. Cada um pode vir de uma variável de
/// ambiente (`TPYO_EXE`, `TPYO_STATE_DIR`, `TPYO_MEETINGS_DIR`).
#[derive(Clone)]
pub struct Paths {
    pub exe: PathBuf,
    pub state: PathBuf,
    pub meetings: PathBuf,
    /// Pasta das gravações e transcrições do próprio MCP (`TPYO_MCP_DIR`, por omissão
    /// `Documentos\tpyo-mcp`).
    pub own: PathBuf,
}

impl Paths {
    pub fn from_env() -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let local = env("LOCALAPPDATA").unwrap_or_default();
        let home = env("USERPROFILE").unwrap_or_default();
        Paths {
            exe: env("TPYO_EXE").unwrap_or_else(|| PathBuf::from("tpyo.exe")),
            state: env("TPYO_STATE_DIR").unwrap_or_else(|| local.join("tpyo")),
            meetings: env("TPYO_MEETINGS_DIR").unwrap_or_else(|| home.join(r"Downloads\Transcrições\Reuniões")),
            own: env("TPYO_MCP_DIR").unwrap_or_else(|| home.join(r"Documents\tpyo-mcp")),
        }
    }

    /// Pastas temporárias vazias, só para os testes.
    #[cfg(test)]
    pub fn for_test(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("tpyo-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let p = Paths {
            exe: root.join("nao-existe.exe"),
            state: root.join("estado"),
            meetings: root.join("reunioes"),
            own: root.join("proprias"),
        };
        std::fs::create_dir_all(&p.state).unwrap();
        std::fs::create_dir_all(&p.meetings).unwrap();
        p
    }
}

/// A descrição das ferramentas para `tools/list`.
pub fn list() -> Value {
    let confirm = json!({ "type": "boolean", "description": "Tem de ser true: só se grava quando a pessoa pediu." });
    json!([
        { "name": "estado", "description": "Diz o que o Tpyo está a gravar agora (tela, áudio, reunião ao vivo) e desde quando.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "gravar_tela", "description": "Começa a gravar a tela com o som do computador. Se houver uma reunião (Zoom, Teams, Meet) aberta, grava só a janela dela.",
          "inputSchema": { "type": "object", "properties": { "confirmar": confirm }, "required": ["confirmar"] } },
        { "name": "parar_tela", "description": "Para a gravação da tela e devolve o caminho do vídeo (.mp4 com imagem e som).",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "gravar_audio", "description": "Começa a gravar o áudio da reunião (Teams, Zoom, Meet…): o som do computador (as vozes dos outros) e, se microfone=true, a voz de quem usa o PC. Funciona sem o Tpyo. Grave só com o consentimento de quem participa.",
          "inputSchema": { "type": "object", "properties": {
              "confirmar": confirm,
              "microfone": { "type": "boolean", "default": true, "description": "Gravar também o microfone deste PC." },
              "painel": { "type": "boolean", "default": true, "description": "Abrir no navegador o painel com o texto ao vivo." } },
            "required": ["confirmar"] } },
        { "name": "parar_audio", "description": "Para a gravação do áudio e grava o .wav. Se transcrever=true (padrão), transcreve no próprio PC com o Whisper e escreve quem disse cada frase: quem está na sala (microfone, separado pelo timbre; o dono pelo nome, se registou a voz) e quem está online (som do PC, com os nomes do Teams/Zoom/Meet). Devolve o nome da transcrição (para ler_transcricao). A primeira vez baixa o Whisper e a separação de vozes (~550 MB).",
          "inputSchema": { "type": "object", "properties": {
              "transcrever": { "type": "boolean", "default": true } } } },
        { "name": "abrir_painel_ao_vivo", "description": "Abre no navegador do PC uma página que mostra a transcrição ao vivo da gravação (atualiza sozinha a cada 2 s). Já abre sozinha quando a gravação começa; use esta para reabri-la.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "ler_ao_vivo","description": "Lê a transcrição feita DURANTE a gravação (a cada ~15 s de fala, nomes provisórios: online o nome do Teams naquele momento, na sala \"Sala\"). Use desde_linha com o total da leitura anterior para receber só as linhas novas. Os nomes certos vêm na transcrição completa, depois de parar_audio.",
          "inputSchema": { "type": "object", "properties": { "desde_linha": { "type": "integer", "minimum": 0, "default": 0 } } } },
        { "name": "registar_minha_voz", "description": "Grava 15 s só do microfone com a voz de quem usa o PC (a pessoa deve falar normalmente), para a reconhecer nas próximas gravações. Substitui a amostra anterior.",
          "inputSchema": { "type": "object", "properties": { "confirmar": confirm }, "required": ["confirmar"] } },
        { "name": "nomear_voz", "description": "Dá o nome certo a uma voz que o texto mostra só com número (ex.: de \"Sala – Pessoa 2\" para \"Maria\"). Troca o nome no texto ao vivo e na transcrição da reunião (a que está a gravar, ou a última) e guarda a impressão da voz: nas falas seguintes e nas próximas reuniões ela já aparece com o nome. Use quando a pessoa disser quem é quem (\"a Pessoa 1 sou eu\"). Guarde a voz de outra pessoa só com o consentimento dela.",
          "inputSchema": { "type": "object", "properties": {
              "de": { "type": "string", "description": "O nome como aparece no texto, ex.: \"Sala – Pessoa 2\"." },
              "para": { "type": "string", "description": "O nome certo." },
              "guardar": { "type": "boolean", "default": true, "description": "false: só troca o texto, não guarda a voz." },
              "canal": { "type": "string", "enum": ["sala", "online"], "description": "Só se o nome antigo não começar por Sala/Online." },
              "reuniao": { "type": "string", "description": "Nome do ficheiro da reunião (opcional), como em listar_reunioes." } },
            "required": ["de", "para"] } },
        { "name": "esquecer_voz", "description": "Apaga a voz guardada de uma pessoa (nomear_voz). Sem nome, lista as vozes guardadas.",
          "inputSchema": { "type": "object", "properties": { "nome": { "type": "string" } } } },
        { "name": "guardar_resumo", "description": "Guarda o resumo da reunião, escrito por si (o agente), ao lado da transcrição. Use no fim de cada reunião: depois de a transcrição estar feita (estado), leia-a com ler_transcricao, escreva o resumo em Markdown (assunto, decisões, tarefas com responsável e prazo, pontos em aberto), só com o que lá está, e guarde-o aqui.",
          "inputSchema": { "type": "object", "properties": {
              "resumo": { "type": "string", "description": "O resumo, em Markdown." },
              "reuniao": { "type": "string", "description": "Nome do ficheiro da reunião (opcional; por omissão, a última), como em listar_reunioes." } },
            "required": ["resumo"] } },
        { "name": "transcrever", "description": "Transcreve no próprio PC, com o Whisper, um áudio (.wav, .mp3, .flac, .ogg). Sem caminho, usa a última gravação de gravar_audio. Funciona sem o Tpyo.",
          "inputSchema": { "type": "object", "properties": {
              "caminho": { "type": "string", "description": "Caminho completo do áudio (opcional)." } } } },
        { "name": "listar_reunioes", "description": "Lista as transcrições de reuniões mais recentes (nome, data, tamanho).",
          "inputSchema": { "type": "object", "properties": { "limite": { "type": "integer", "minimum": 1, "maximum": 100, "default": 10 } } } },
        { "name": "ler_transcricao", "description": "Devolve o texto de uma transcrição, pelo nome dado por listar_reunioes (com o resumo, se o Tpyo o escreveu no ficheiro).",
          "inputSchema": { "type": "object", "properties": { "nome": { "type": "string" } }, "required": ["nome"] } },
        { "name": "ultimo_video", "description": "Caminho do último vídeo gravado pelo Tpyo.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "iniciar_reuniao", "description": "Grava o áudio da reunião (Teams, Zoom, Meet: a voz de quem fala e o som do computador) e transcreve ao vivo, na janela 'Reunião ao vivo' do Tpyo.",
          "inputSchema": { "type": "object", "properties": { "confirmar": confirm }, "required": ["confirmar"] } },
        { "name": "parar_reuniao", "description": "Para a gravação e a transcrição ao vivo e devolve o nome da transcrição (para ler_transcricao).",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "transcricao_do_teams", "description": "Busca a transcrição que o próprio Teams fez de uma reunião gravada, a partir do link da gravação (SharePoint ou Stream). Se a transcrição do Teams não estava ligada nessa reunião, baixa o vídeo da gravação e transcreve pela voz (o campo how diz qual foi o caminho). Pode abrir uma janela para entrar na conta Microsoft. Grava o .txt e, se nota=true, a nota no Obsidian.",
          "inputSchema": { "type": "object", "properties": {
              "link": { "type": "string", "description": "Link da gravação da reunião do Teams (SharePoint/Stream)." },
              "nota": { "type": "boolean", "default": true, "description": "Criar também a nota no Obsidian." } },
            "required": ["link"] } },
        { "name": "transcrever_arquivo", "description": "Transcreve o áudio de um ficheiro de vídeo ou áudio já gravado (por exemplo o tela.mp4 de ultimo_video), no próprio computador. Pode levar vários minutos.",
          "inputSchema": { "type": "object", "properties": {
              "caminho": { "type": "string", "description": "Caminho completo do ficheiro (.mp4, .mkv, .wav, .m4a…)." },
              "nota": { "type": "boolean", "default": true, "description": "Criar também a nota no Obsidian." } },
            "required": ["caminho"] } }
    ])
}

/// Corre uma ferramenta. `None` se o nome não existe; `Err` com a mensagem para o agente.
pub fn call(name: &str, args: &Value, p: &Paths) -> Option<Result<String, String>> {
    let r = match name {
        "estado" => Ok(status(p)),
        "gravar_audio" => crate::generic::start(p, args),
        "parar_audio" => crate::generic::stop(p, args),
        "transcrever" => crate::generic::transcribe(p, args),
        "registar_minha_voz" => crate::generic::register_voice(p, args),
        "nomear_voz" => crate::generic::name_voice(p, args),
        "esquecer_voz" => crate::generic::forget_voice(p, args),
        "guardar_resumo" => crate::generic::save_summary(p, args),
        "ler_ao_vivo" => crate::generic::read_live(args),
        "abrir_painel_ao_vivo" => crate::generic::open_panel(),
        "listar_reunioes" => list_meetings(p, args),
        "ler_transcricao" => read_transcript(p, args),
        // Estas precisam do Tpyo instalado neste PC.
        "gravar_tela" => need_tpyo(p).and_then(|()| start(p, args, Kind::Screen)),
        "parar_tela" => need_tpyo(p).and_then(|()| stop(p, Kind::Screen)),
        "ultimo_video" => last_video(p).ok_or_else(|| "Ainda não há vídeo gravado (precisa do Tpyo).".to_string()),
        "iniciar_reuniao" => need_tpyo(p).and_then(|()| start_meeting(p, args)),
        "parar_reuniao" => stop_meeting(p),
        "transcricao_do_teams" => need_tpyo(p).and_then(|()| teams_transcript(p, args)),
        "transcrever_arquivo" => need_tpyo(p).and_then(|()| transcribe_file(p, args)),
        _ => return None,
    };
    eprintln!("tpyo-mcp: {name}: {}", if r.is_ok() { "ok" } else { "recusado" });
    Some(r)
}

#[derive(Clone, Copy)]
enum Kind {
    Screen,
    Audio,
}

impl Kind {
    fn state(self) -> &'static str {
        match self {
            Kind::Screen => "screen-rec.state",
            Kind::Audio => "audio-rec.state",
        }
    }
    fn stop_file(self) -> &'static str {
        match self {
            Kind::Screen => "screen-rec.stop",
            Kind::Audio => "audio-rec.stop",
        }
    }
    fn arg(self) -> &'static str {
        match self {
            Kind::Screen => "--record-screen",
            Kind::Audio => "--record-audio",
        }
    }
    fn word(self) -> &'static str {
        match self {
            Kind::Screen => "da tela",
            Kind::Audio => "do áudio",
        }
    }
}

/// Há quanto tempo existe o ficheiro de estado (`None` se não existe).
fn since(p: &Path) -> Option<u64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(m).map(|d| d.as_secs()).unwrap_or(0))
}

/// O Tpyo está instalado neste PC? (`TPYO_EXE` existe, ou há um `tpyo.exe` no `PATH`.)
pub fn tpyo_installed(p: &Paths) -> bool {
    if p.exe.is_absolute() || p.exe.components().count() > 1 {
        return p.exe.is_file();
    }
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(&p.exe).is_file()))
}

fn need_tpyo(p: &Paths) -> Result<(), String> {
    if tpyo_installed(p) {
        Ok(())
    } else {
        Err("Esta ferramenta precisa do Tpyo instalado neste PC, e ele não está. Sem o Tpyo use gravar_audio, parar_audio e transcrever.".into())
    }
}

fn status(p: &Paths) -> String {
    let item = |file: &str| match since(&p.state.join(file)) {
        Some(s) => json!({ "ativo": true, "ha_segundos": s }),
        None => json!({ "ativo": false }),
    };
    let tpyo = tpyo_installed(p);
    json!({
        "gravacao_do_audio_mcp": crate::generic::status(),
        "ao_vivo": crate::generic::live_status(),
        "transcricao": crate::generic::job_status(),
        "tpyo_instalado": { "ativo": tpyo },
        "modelos": {
            "whisper": crate::whisper::dir().display().to_string(),
            "separacao_de_vozes": crate::diarize::root().display().to_string()
        },
        "gravacao_da_tela": item(Kind::Screen.state()),
        "gravacao_do_audio_tpyo": item(Kind::Audio.state()),
        "reuniao_ao_vivo_a_transcrever": item("recording.state"),
        "janela_da_reuniao_aberta": { "ativo": meeting_window_flag(tpyo, p.state.join("meeting.window").exists(), crate::names::meeting_open) },
    })
    .to_string()
}

/// Há janela de reunião aberta? Com o Tpyo, o ficheiro dele; sem o Tpyo, a própria janela
/// (o ficheiro só o Tpyo escreve, e o `estado` dizia sempre "não"; revisão de 02/12/2026).
fn meeting_window_flag(tpyo: bool, tpyo_file: bool, window_open: impl Fn() -> bool) -> bool {
    if tpyo { tpyo_file || window_open() } else { window_open() }
}

fn start(p: &Paths, args: &Value, kind: Kind) -> Result<String, String> {
    if args.get("confirmar").and_then(Value::as_bool) != Some(true) {
        return Err("Não gravei: é preciso confirmar=true, e só quando a pessoa pediu para gravar.".into());
    }
    if p.state.join(kind.state()).exists() {
        return Err(format!("Já há uma gravação {} a correr.", kind.word()));
    }
    let mut cmd = std::process::Command::new(&p.exe);
    cmd.arg(kind.arg());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Sem janela de consola e sem ficar preso a este processo.
        cmd.creation_flags(0x0800_0000 | 0x0000_0008);
    }
    cmd.spawn().map_err(|e| format!("Não consegui abrir o Tpyo ({}): {e}", p.exe.display()))?;
    // Espera o Tpyo criar o ficheiro de estado: é o sinal de que começou mesmo.
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if p.state.join(kind.state()).exists() {
            return Ok(format!("A gravação {} começou.", kind.word()));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(format!("Lancei o Tpyo, mas a gravação {} não começou em 20 s. Veja o registo do Tpyo.", kind.word()))
}

fn stop(p: &Paths, kind: Kind) -> Result<String, String> {
    let state = p.state.join(kind.state());
    if !state.exists() {
        return Err(format!("Não há gravação {} a correr.", kind.word()));
    }
    std::fs::write(p.state.join(kind.stop_file()), b"1").map_err(|e| format!("Não consegui pedir para parar: {e}"))?;
    // O Tpyo junta o vídeo e o som antes de apagar o estado: pode levar uns segundos.
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        if !state.exists() {
            return Ok(match (kind, last_video(p)) {
                (Kind::Screen, Some(v)) => format!("Gravação da tela parada. Vídeo: {v}"),
                _ => format!("Gravação {} parada.", kind.word()),
            });
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("Pedi para parar a gravação {}, mas ela ainda não acabou.", kind.word()))
}

/// O vídeo indicado em `screen-rec.last` (2.ª linha = pasta): o `tela.mp4`, ou a pasta.
fn last_video(p: &Paths) -> Option<String> {
    let text = std::fs::read_to_string(p.state.join("screen-rec.last")).ok()?;
    let folder = PathBuf::from(text.lines().nth(1)?.trim().replace('/', "\\"));
    if folder.as_os_str().is_empty() {
        return None;
    }
    let mp4 = folder.join("tela.mp4");
    Some(if mp4.is_file() { mp4 } else { folder }.to_string_lossy().into_owned())
}

fn list_meetings(p: &Paths, args: &Value) -> Result<String, String> {
    let limit = args.get("limite").and_then(Value::as_u64).unwrap_or(10).clamp(1, 100) as usize;
    // As do MCP (Documentos\tpyo-mcp) e as do Tpyo, se houver.
    let entries: Vec<std::fs::DirEntry> =
        [&p.own, &p.meetings].iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|rd| rd.flatten()).collect();
    let mut items: Vec<(SystemTime, String, u64)> = entries
        .into_iter()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, e.file_name().to_string_lossy().into_owned(), m.len()))
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0));
    let out: Vec<Value> = items
        .into_iter()
        .take(limit)
        .map(|(t, name, len)| {
            let ago = SystemTime::now().duration_since(t).map(|d| d.as_secs() / 3600).unwrap_or(0);
            json!({ "nome": name, "ha_horas": ago, "tamanho_kb": len / 1024 })
        })
        .collect();
    Ok(json!({ "reunioes": out }).to_string())
}

// ---------------------------------------------------------------------------------------------
// Reunião ao vivo: áudio + transcrição (a janela "Reunião ao vivo" do Tpyo)
// ---------------------------------------------------------------------------------------------

const MEETING_STATE: &str = "recording.state";
const MEETING_WINDOW: &str = "meeting.window";
const MEETING_START: &str = "recording.start";
const MEETING_STOP: &str = "recording.stop";

fn start_meeting(p: &Paths, args: &Value) -> Result<String, String> {
    if args.get("confirmar").and_then(Value::as_bool) != Some(true) {
        return Err("Não gravei: é preciso confirmar=true, e só quando a pessoa pediu para gravar.".into());
    }
    if p.state.join(MEETING_STATE).exists() {
        return Err("A reunião já está a ser gravada e transcrita.".into());
    }
    if p.state.join(MEETING_WINDOW).exists() {
        // A janela já está aberta: pede-lhe que comece (o mesmo que o botão Iniciar).
        std::fs::write(p.state.join(MEETING_START), b"mcp").map_err(|e| format!("Não consegui pedir para começar: {e}"))?;
    } else {
        spawn_detached(p, &["--meeting", "--start"])?;
    }
    // O modelo de voz demora a carregar: até 60 s para o estado aparecer.
    if wait_for(|| p.state.join(MEETING_STATE).exists(), Duration::from_secs(60)) {
        Ok("A reunião está a ser gravada e transcrita ao vivo (janela 'Reunião ao vivo' do Tpyo).".into())
    } else {
        Err("Pedi ao Tpyo para começar, mas a gravação não arrancou em 60 s. Veja a janela 'Reunião ao vivo'.".into())
    }
}

fn stop_meeting(p: &Paths) -> Result<String, String> {
    if !p.state.join(MEETING_STATE).exists() {
        return Err("Não há reunião a ser gravada.".into());
    }
    let asked = SystemTime::now();
    std::fs::write(p.state.join(MEETING_STOP), b"mcp").map_err(|e| format!("Não consegui pedir para parar: {e}"))?;
    // O Tpyo acaba de transcrever e grava o .txt antes de apagar o estado.
    if !wait_for(|| !p.state.join(MEETING_STATE).exists(), Duration::from_secs(180)) {
        return Err("Pedi para parar, mas a reunião ainda está a acabar de ser transcrita. Tente listar_reunioes daqui a pouco.".into());
    }
    let newest = newest_transcript_since(&p.meetings, asked - Duration::from_secs(5));
    Ok(match newest {
        Some(n) => format!("Reunião parada. Transcrição: {n} (use ler_transcricao)."),
        None => "Reunião parada. A transcrição ainda não apareceu na pasta; tente listar_reunioes.".into(),
    })
}

/// O `.txt` mais recente da pasta das reuniões, se mudou depois de `since`.
fn newest_transcript_since(dir: &Path, since: SystemTime) -> Option<String> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.file_name().to_string_lossy().into_owned())))
        .filter(|(t, _)| *t >= since)
        .max_by_key(|(t, _)| *t)
        .map(|(_, n)| n)
}

// ---------------------------------------------------------------------------------------------
// Transcrições: a do Teams (pelo link da gravação) e a de um ficheiro gravado
// ---------------------------------------------------------------------------------------------

/// Só links das gravações da Microsoft (SharePoint, Stream, Teams), em https, sem utilizador no
/// endereço. Antes bastava a palavra "stream" ou "microsoft" em qualquer parte do link.
pub fn is_teams_link(link: &str) -> bool {
    let low = link.trim().to_ascii_lowercase();
    let Some(rest) = low.strip_prefix("https://") else { return false };
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host_port.contains('@') {
        return false;
    }
    let host = host_port.split(':').next().unwrap_or("");
    const ALLOWED: [&str; 4] = ["sharepoint.com", "stream.microsoft.com", "teams.microsoft.com", "teams.live.com"];
    ALLOWED.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

fn teams_transcript(p: &Paths, args: &Value) -> Result<String, String> {
    let link = args.get("link").and_then(Value::as_str).unwrap_or("").trim();
    if !is_teams_link(link) {
        return Err("Dê o link da gravação da reunião do Teams (SharePoint ou Stream), começado por https://.".into());
    }
    let mut a = vec!["--fetch-transcript", link];
    if args.get("nota").and_then(Value::as_bool) == Some(false) {
        a.push("--no-note");
    }
    // Sem transcrição do Teams, o Tpyo baixa o vídeo e transcreve pela voz: pode levar muito.
    run_tpyo(p, &a, Duration::from_secs(90 * 60))
}

fn transcribe_file(p: &Paths, args: &Value) -> Result<String, String> {
    let path = args.get("caminho").and_then(Value::as_str).unwrap_or("").trim().trim_matches('"');
    if path.is_empty() || !Path::new(path).is_file() {
        return Err(format!("Não encontrei o ficheiro \"{path}\". Dê o caminho completo (por exemplo o de ultimo_video)."));
    }
    let mut a = vec!["--transcribe-video", path];
    if args.get("nota").and_then(Value::as_bool) == Some(false) {
        a.push("--no-note");
    }
    run_tpyo(p, &a, Duration::from_secs(90 * 60))
}

/// Corre o Tpyo e devolve a última linha JSON que ele escreve (`{"ok": …}`). `ok:false` vira erro.
fn run_tpyo(p: &Paths, args: &[&str], timeout: Duration) -> Result<String, String> {
    use std::process::Stdio;
    let mut cmd = std::process::Command::new(&p.exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Não consegui abrir o Tpyo ({}): {e}", p.exe.display()))?;
    let mut out = child.stdout.take().expect("stdout");
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err(format!("O Tpyo não acabou em {} min; parei-o.", timeout.as_secs() / 60));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let text = reader.join().unwrap_or_default();
    let last = text.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or("").trim().to_string();
    match serde_json::from_str::<Value>(&last) {
        Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => Ok(last),
        Ok(_) => Err(last),
        Err(_) => Err("O Tpyo acabou sem dizer o resultado. Veja o registo do Tpyo.".into()),
    }
}

/// Lança o Tpyo solto (sem consola e sem ficar preso a este processo).
fn spawn_detached(p: &Paths, args: &[&str]) -> Result<(), String> {
    let mut cmd = std::process::Command::new(&p.exe);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0008);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("Não consegui abrir o Tpyo ({}): {e}", p.exe.display()))
}

fn wait_for(cond: impl Fn() -> bool, max: Duration) -> bool {
    let deadline = Instant::now() + max;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    cond()
}

/// Até 200 KB de texto: chega para uma reunião longa e não enche o contexto do agente.
const MAX_TEXT: usize = 200 * 1024;

fn read_transcript(p: &Paths, args: &Value) -> Result<String, String> {
    let name = args.get("nome").and_then(Value::as_str).unwrap_or("").trim();
    // Só um nome de ficheiro dentro da pasta das reuniões: nada de caminhos.
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") {
        return Err("Indique só o nome do ficheiro, como aparece em listar_reunioes.".into());
    }
    let path = [&p.own, &p.meetings].iter().map(|d| d.join(name)).find(|f| f.is_file()).unwrap_or_else(|| p.own.join(name));
    let text = std::fs::read_to_string(&path).map_err(|_| format!("Não encontrei a transcrição \"{name}\"."))?;
    if text.len() <= MAX_TEXT {
        return Ok(text);
    }
    let mut cut = MAX_TEXT;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    Ok(format!("{}\n\n[cortado: o ficheiro tem {} KB; mostrei os primeiros 200 KB]", &text[..cut], text.len() / 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_follow_the_tpyo_files() {
        // A janela da reunião: sem o Tpyo conta a janela; com ele, o ficheiro ou a janela.
        let cases = [(false, false, true, true), (false, true, false, false), (true, true, false, true), (true, false, true, true), (true, false, false, false)];
        for (tpyo, file, window, esperado) in cases {
            assert_eq!(meeting_window_flag(tpyo, file, || window), esperado, "caso: tpyo {tpyo}, ficheiro {file}, janela {window}");
        }
        let mut p = Paths::for_test("ferramentas");
        // Sem o Tpyo instalado, as ferramentas dele dizem o que usar em vez delas.
        assert!(call("gravar_tela", &json!({"confirmar": true}), &p).unwrap().unwrap_err().contains("precisa do Tpyo"));
        assert!(call("transcricao_do_teams", &json!({"link": "https://a.sharepoint.com/x"}), &p).unwrap().unwrap_err().contains("gravar_audio"));
        // Um "Tpyo" falso: existe, mas não abre (não é um programa).
        p.exe = p.state.join("tpyo.exe");
        std::fs::write(&p.exe, b"nao e um programa").unwrap();
        assert!(tpyo_installed(&p));
        // Estado: nada a gravar.
        let s: Value = serde_json::from_str(&status(&p)).unwrap();
        assert_eq!(s["gravacao_da_tela"]["ativo"], false);

        // Gravar exige confirmar=true, e não arranca outra se já há uma.
        assert!(call("gravar_tela", &json!({}), &p).unwrap().unwrap_err().contains("confirmar=true"));
        assert!(call("gravar_tela", &json!({"confirmar": false}), &p).unwrap().is_err());
        std::fs::write(p.state.join("screen-rec.state"), "1").unwrap();
        assert!(call("gravar_tela", &json!({"confirmar": true}), &p).unwrap().unwrap_err().contains("Já há"));
        let s: Value = serde_json::from_str(&status(&p)).unwrap();
        assert_eq!(s["gravacao_da_tela"]["ativo"], true);

        // Sem o Tpyo instalado, gravar diz porquê.
        std::fs::remove_file(p.state.join("screen-rec.state")).unwrap();
        assert!(call("gravar_tela", &json!({"confirmar": true}), &p).unwrap().unwrap_err().contains("Não consegui abrir o Tpyo"));

        // Parar sem gravação.
        assert!(call("parar_audio", &json!({}), &p).unwrap().unwrap_err().contains("Não há gravação"));

        // Parar: escreve o pedido; um "Tpyo falso" apaga o estado e escreve o resultado.
        std::fs::write(p.state.join("screen-rec.state"), "1").unwrap();
        let video_dir = p.state.join("Video 2026-12-01 12h10");
        std::fs::create_dir_all(&video_dir).unwrap();
        std::fs::write(video_dir.join("tela.mp4"), b"x").unwrap();
        let state = p.state.clone();
        let last = format!("1796138866 saved 1 0\n{}", video_dir.display());
        let fake = std::thread::spawn(move || {
            while !state.join("screen-rec.stop").exists() {
                std::thread::sleep(Duration::from_millis(50));
            }
            std::fs::write(state.join("screen-rec.last"), last).unwrap();
            std::fs::remove_file(state.join("screen-rec.state")).unwrap();
        });
        let r = call("parar_tela", &json!({}), &p).unwrap().unwrap();
        fake.join().unwrap();
        assert!(r.ends_with("tela.mp4"), "{r}");
        assert!(call("ultimo_video", &json!({}), &p).unwrap().unwrap().ends_with("tela.mp4"));

        // Reuniões: lista e leitura, sem sair da pasta.
        std::fs::write(p.meetings.join("Reunião A — 2026-11-27.txt"), "olá").unwrap();
        std::fs::write(p.meetings.join("nota.md"), "não é transcrição").unwrap();
        let l: Value = serde_json::from_str(&call("listar_reunioes", &json!({}), &p).unwrap().unwrap()).unwrap();
        assert_eq!(l["reunioes"].as_array().unwrap().len(), 1);
        assert_eq!(l["reunioes"][0]["nome"], "Reunião A — 2026-11-27.txt");
        assert_eq!(call("ler_transcricao", &json!({"nome": "Reunião A — 2026-11-27.txt"}), &p).unwrap().unwrap(), "olá");
        for bad in ["..\\estado\\x.txt", "C:\\Windows\\win.ini", "", "a/b.txt"] {
            assert!(call("ler_transcricao", &json!({"nome": bad}), &p).unwrap().is_err(), "caso: {bad:?}");
        }
        let big = "é".repeat(150 * 1024);
        std::fs::write(p.meetings.join("grande.txt"), &big).unwrap();
        let t = call("ler_transcricao", &json!({"nome": "grande.txt"}), &p).unwrap().unwrap();
        assert!(t.contains("[cortado") && t.len() < big.len());
        assert!(call("nao_existe", &json!({}), &p).is_none());
    }

    #[test]
    fn teams_links_only_from_microsoft_recording_hosts() {
        let ok = ["https://empresa.sharepoint.com/:v:/g/abc", "https://web.stream.microsoft.com/video/x", "https://teams.microsoft.com/l/meetup-join/x", "HTTPS://EMPRESA.SHAREPOINT.COM/x"];
        for l in ok {
            assert!(is_teams_link(l), "caso: {l}");
        }
        for l in [
            "http://empresa.sharepoint.com/x",
            "https://sharepoint.com.evil.com/x",
            "https://evil.com/sharepoint.com",
            "https://evil.com/stream",
            "https://a.b@sharepoint.com/x",
            "https://fakesharepoint.com/x",
        ] {
            assert!(!is_teams_link(l), "caso: {l}");
        }
    }

    #[test]
    fn the_live_meeting_and_the_transcriptions_follow_the_tpyo() {
        let mut p = Paths::for_test("reuniao");
        p.exe = p.state.join("tpyo.exe");
        std::fs::write(&p.exe, b"nao e um programa").unwrap();
        // Gravar exige confirmar; parar sem reunião diz porquê.
        assert!(call("iniciar_reuniao", &json!({}), &p).unwrap().unwrap_err().contains("confirmar=true"));
        assert!(call("parar_reuniao", &json!({}), &p).unwrap().unwrap_err().contains("Não há reunião"));

        // Janela aberta: o MCP pede "começar"; um Tpyo falso vê o pedido e cria o estado.
        std::fs::write(p.state.join(MEETING_WINDOW), "1").unwrap();
        let state = p.state.clone();
        let fake = std::thread::spawn(move || {
            while !state.join(MEETING_START).exists() {
                std::thread::sleep(Duration::from_millis(50));
            }
            std::fs::write(state.join(MEETING_STATE), "1").unwrap();
        });
        assert!(call("iniciar_reuniao", &json!({"confirmar": true}), &p).unwrap().unwrap().contains("ao vivo"));
        fake.join().unwrap();
        assert!(call("iniciar_reuniao", &json!({"confirmar": true}), &p).unwrap().unwrap_err().contains("já está"));

        // Parar: o Tpyo falso grava o .txt e apaga o estado; o MCP devolve o nome.
        let (state, meetings) = (p.state.clone(), p.meetings.clone());
        let fake = std::thread::spawn(move || {
            while !state.join(MEETING_STOP).exists() {
                std::thread::sleep(Duration::from_millis(50));
            }
            std::fs::write(meetings.join("Reunião ao vivo — 2026-12-02.txt"), "texto").unwrap();
            std::fs::remove_file(state.join(MEETING_STATE)).unwrap();
        });
        let r = call("parar_reuniao", &json!({}), &p).unwrap().unwrap();
        fake.join().unwrap();
        assert!(r.contains("Reunião ao vivo — 2026-12-02.txt"), "{r}");

        // Transcrições: validam o pedido antes de chamar o Tpyo.
        for bad in [json!({}), json!({"link": "http://x.com"}), json!({"link": "https://exemplo.com/video"})] {
            assert!(call("transcricao_do_teams", &bad, &p).unwrap().unwrap_err().contains("link da gravação"), "caso: {bad}");
        }
        assert!(call("transcrever_arquivo", &json!({"caminho": "C:\\nao\\existe.mp4"}), &p).unwrap().unwrap_err().contains("Não encontrei"));
        // Com um link certo mas sem o Tpyo instalado, diz que não o abriu.
        let r = call("transcricao_do_teams", &json!({"link": "https://empresa.sharepoint.com/:v:/g/abc"}), &p).unwrap();
        assert!(r.unwrap_err().contains("Não consegui abrir o Tpyo"));
    }

    #[test]
    fn the_tpyo_result_line_decides_success_or_error() {
        // Um .cmd faz de Tpyo: escreve linhas de progresso e, no fim, a linha JSON que decide.
        let mut p = Paths::for_test("resultado");
        let fake = p.state.join("tpyo-falso.cmd");
        std::fs::write(
            &fake,
            "@echo off\r\necho etapa 1\r\nif \"%1\"==\"ok\" echo {\"ok\": true, \"txt\": \"a.txt\"}\r\n\
             if \"%1\"==\"erro\" echo {\"ok\": false, \"error\": \"sem login\"}\r\nif \"%1\"==\"nada\" echo sem json\r\n",
        )
        .unwrap();
        p.exe = fake;
        let t = Duration::from_secs(20);
        assert_eq!(run_tpyo(&p, &["ok"], t).unwrap(), "{\"ok\": true, \"txt\": \"a.txt\"}");
        assert!(run_tpyo(&p, &["erro"], t).unwrap_err().contains("sem login"));
        assert!(run_tpyo(&p, &["nada"], t).unwrap_err().contains("sem dizer o resultado"));
    }
}
