//! As ferramentas do MCP. Nenhuma grava ou transcreve por si: falam com o Tpyo instalado.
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
pub struct Paths {
    pub exe: PathBuf,
    pub state: PathBuf,
    pub meetings: PathBuf,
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
        }
    }

    /// Pastas temporárias vazias, só para os testes.
    #[cfg(test)]
    pub fn for_test(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("tpyo-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let p = Paths { exe: root.join("nao-existe.exe"), state: root.join("estado"), meetings: root.join("reunioes") };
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
        { "name": "gravar_audio", "description": "Começa a gravar só o áudio da reunião (o som do computador).",
          "inputSchema": { "type": "object", "properties": { "confirmar": confirm }, "required": ["confirmar"] } },
        { "name": "parar_audio", "description": "Para a gravação só do áudio.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "listar_reunioes", "description": "Lista as transcrições de reuniões mais recentes (nome, data, tamanho).",
          "inputSchema": { "type": "object", "properties": { "limite": { "type": "integer", "minimum": 1, "maximum": 100, "default": 10 } } } },
        { "name": "ler_transcricao", "description": "Devolve o texto de uma transcrição, pelo nome dado por listar_reunioes (com o resumo, se o Tpyo o escreveu no ficheiro).",
          "inputSchema": { "type": "object", "properties": { "nome": { "type": "string" } }, "required": ["nome"] } },
        { "name": "ultimo_video", "description": "Caminho do último vídeo gravado pelo Tpyo.",
          "inputSchema": { "type": "object", "properties": {} } }
    ])
}

/// Corre uma ferramenta. `None` se o nome não existe; `Err` com a mensagem para o agente.
pub fn call(name: &str, args: &Value, p: &Paths) -> Option<Result<String, String>> {
    let r = match name {
        "estado" => Ok(status(p)),
        "gravar_tela" => start(p, args, Kind::Screen),
        "parar_tela" => stop(p, Kind::Screen),
        "gravar_audio" => start(p, args, Kind::Audio),
        "parar_audio" => stop(p, Kind::Audio),
        "listar_reunioes" => list_meetings(p, args),
        "ler_transcricao" => read_transcript(p, args),
        "ultimo_video" => last_video(p).ok_or_else(|| "Ainda não há vídeo gravado.".to_string()),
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

fn status(p: &Paths) -> String {
    let item = |file: &str| match since(&p.state.join(file)) {
        Some(s) => json!({ "ativo": true, "ha_segundos": s }),
        None => json!({ "ativo": false }),
    };
    json!({
        "gravacao_da_tela": item(Kind::Screen.state()),
        "gravacao_do_audio": item(Kind::Audio.state()),
        "reuniao_ao_vivo_a_transcrever": item("recording.state"),
        "janela_da_reuniao_aberta": item("meeting.window"),
    })
    .to_string()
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
    let rd = std::fs::read_dir(&p.meetings).map_err(|_| format!("Não encontrei a pasta das reuniões: {}", p.meetings.display()))?;
    let mut items: Vec<(SystemTime, String, u64)> = rd
        .flatten()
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

/// Até 200 KB de texto: chega para uma reunião longa e não enche o contexto do agente.
const MAX_TEXT: usize = 200 * 1024;

fn read_transcript(p: &Paths, args: &Value) -> Result<String, String> {
    let name = args.get("nome").and_then(Value::as_str).unwrap_or("").trim();
    // Só um nome de ficheiro dentro da pasta das reuniões: nada de caminhos.
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") {
        return Err("Indique só o nome do ficheiro, como aparece em listar_reunioes.".into());
    }
    let path = p.meetings.join(name);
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
        let p = Paths::for_test("ferramentas");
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
}
