//! As ferramentas que funcionam em qualquer PC com Windows, sem o Tpyo:
//! `gravar_audio`, `parar_audio`, `transcrever` e `registar_minha_voz`.
//!
//! A gravação vive dentro deste processo (o servidor MCP fica aberto enquanto o agente o usa).
//! Ficheiros em `Documentos\tpyo-mcp` (ou `TPYO_MCP_DIR`):
//! - `Reunião <data hora>.wav` (a mistura), `.microfone.wav` e `.sistema.wav` (cada canal);
//! - `Reunião <data hora>.nomes.json` (quem a janela da reunião mostrou a falar);
//! - `Reunião <data hora>.ao-vivo.txt` (a transcrição feita durante a gravação, nomes provisórios);
//! - `Reunião <data hora>.txt` (a transcrição completa com os nomes, depois de parar);
//! - `minha-voz.wav` (a amostra da voz do dono, para o reconhecer na sala).

use crate::audio::{Channel, Finished, RATE, Recording, Source, energy_between, wav_header};
use crate::diarize::{self, Seg, voice_at};
use crate::label::{self, NameSample};
use crate::tools::Paths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Segundos da amostra da voz do dono.
const OWNER_SECS: u64 = 15;

struct Live {
    rec: Recording,
    names_stop: Arc<AtomicBool>,
    names: Option<JoinHandle<Vec<NameSample>>>,
    live: crate::live::LiveTranscript,
}

static CURRENT: Mutex<Option<Live>> = Mutex::new(None);
/// O ficheiro ao vivo da gravação atual ou da última, e as linhas escritas.
static LIVE_FILE: Mutex<Option<(PathBuf, Arc<std::sync::atomic::AtomicUsize>)>> = Mutex::new(None);

/// A transcrição em segundo plano (uma de cada vez). Antes, `parar_audio` só respondia no fim
/// da transcrição (10 a 20 min numa reunião de 1 h) e o servidor ficava parado (revisão 02/12/2026).
struct Job {
    name: String,
    phase: String,
    started: std::time::Instant,
    result: Option<Result<String, String>>,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

fn set_phase(phase: &str) {
    if let Ok(mut j) = JOB.lock()
        && let Some(job) = j.as_mut()
    {
        job.phase = phase.to_string();
    }
}

/// Corre `work` numa thread; o `estado` mostra a fase e, no fim, o resultado.
/// Recusa se já houver uma a correr.
pub fn run_in_background(name: &str, work: impl FnOnce() -> Result<String, String> + Send + 'static) -> Result<(), String> {
    let mut j = JOB.lock().map_err(|_| "estado da transcrição estragado".to_string())?;
    if j.as_ref().is_some_and(|job| job.result.is_none()) {
        return Err("Já há uma transcrição a correr: espere que acabe (veja estado).".into());
    }
    *j = Some(Job { name: name.to_string(), phase: "a começar".into(), started: std::time::Instant::now(), result: None });
    drop(j);
    std::thread::Builder::new()
        .name("tpyo-mcp-transcricao".into())
        .spawn(move || {
            let r = work();
            if let Ok(mut j) = JOB.lock()
                && let Some(job) = j.as_mut()
            {
                job.phase = if r.is_ok() { "feita".into() } else { "falhou".into() };
                job.result = Some(r);
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A transcrição ao vivo, para a ferramenta `estado`.
pub fn live_status() -> Value {
    match LIVE_FILE.lock().ok().and_then(|l| l.clone()) {
        Some((f, n)) => json!({
            "ficheiro": f.file_name().map(|n| n.to_string_lossy().into_owned()),
            "linhas": n.load(Ordering::SeqCst),
            "a_decorrer": CURRENT.lock().map(|c| c.is_some()).unwrap_or(false),
            "aviso": crate::live::warning(),
        }),
        None => json!({ "linhas": 0 }),
    }
}

/// `ler_ao_vivo`: as linhas da transcrição ao vivo a partir de `desde_linha` (0 = todas).
pub fn read_live(args: &Value) -> Result<String, String> {
    let (file, _) = LIVE_FILE.lock().ok().and_then(|l| l.clone()).ok_or("Ainda não houve nenhuma gravação nesta sessão.")?;
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let from = args.get("desde_linha").and_then(Value::as_u64).unwrap_or(0) as usize;
    Ok(live_page(&text, from, CURRENT.lock().map(|c| c.is_some()).unwrap_or(false)))
}

/// O texto devolvido por `ler_ao_vivo`: um cabeçalho e as linhas novas.
pub fn live_page(text: &str, from: usize, recording: bool) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let total = lines.len();
    let new: Vec<&str> = lines.into_iter().skip(from).collect();
    let state = if recording { "a gravar; o texto aparece a cada ~15 s de fala" } else { "gravação parada" };
    if new.is_empty() {
        return format!("Sem linhas novas ({total} no total; {state}).");
    }
    format!("Linhas {} a {} de {total} ({state}):\n{}", from + 1, total, new.join("\n"))
}

/// O estado da transcrição, para a ferramenta `estado`.
/// O que o agente deve fazer quando a transcrição acaba. O resumo é feito pelo próprio modelo
/// que usa este MCP (não há outro modelo aqui dentro para isso).
pub const SUMMARY_HINT: &str = "Quando a transcrição estiver feita: 1) leia-a com ler_transcricao; 2) se houver vozes só com número (\"Sala – Pessoa 2\"), pergunte à pessoa quem são e use nomear_voz; 3) escreva um resumo em Markdown (assunto, decisões, tarefas com responsável e prazo, pontos em aberto), só com o que está na transcrição; 4) guarde-o com guardar_resumo e mostre-o à pessoa.";

/// Guarda o resumo da reunião (escrito pelo agente) ao lado da transcrição: `<reunião>.resumo.md`.
pub fn save_summary(p: &Paths, args: &Value) -> Result<String, String> {
    let text = args.get("resumo").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if text.is_empty() {
        return Err("Indique resumo: o texto do resumo, em Markdown.".into());
    }
    if text.len() > 200_000 {
        return Err("O resumo é grande demais (máximo 200 KB).".into());
    }
    let mix = meeting_mix(p, args)?;
    let known = mix.is_file() || !meeting_texts(&mix).is_empty();
    if !known {
        return Err(format!("Não encontrei a reunião \"{}\". Veja os nomes em listar_reunioes.", mix.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()));
    }
    let file = mix.with_extension("resumo.md");
    std::fs::write(&file, format!("{text}\n")).map_err(|e| format!("Não consegui gravar o resumo: {e}"))?;
    Ok(format!("Resumo guardado em {} (o painel ao vivo também o mostra). Ler depois: ler_transcricao com esse nome.", file.display()))
}

pub fn job_status() -> Value {
    match JOB.lock().ok().as_deref().and_then(|j| j.as_ref()) {
        None => json!({ "ativa": false }),
        Some(j) => {
            let mut v = json!({
                "ativa": j.result.is_none(),
                "gravacao": j.name,
                "fase": j.phase,
                "ha_segundos": j.started.elapsed().as_secs(),
            });
            match &j.result {
                Some(Ok(txt)) => {
                    v["transcricao"] = json!(txt);
                    v["a_seguir"] = json!(SUMMARY_HINT);
                }
                Some(Err(e)) => v["erro"] = json!(e),
                None => {}
            }
            v
        }
    }
}
static LAST_WAV: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Nome do dono nas transcrições (`TPYO_MCP_NOME`, por omissão "Eu").
fn owner_name() -> String {
    std::env::var("TPYO_MCP_NOME").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Eu".into())
}

/// Data e hora locais para o nome do ficheiro: `2026-12-02 08h05`.
fn stamp() -> String {
    #[cfg(windows)]
    {
        // SAFETY: só preenche a estrutura.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!("{:04}-{:02}-{:02} {:02}h{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
    }
    #[cfg(not(windows))]
    {
        "gravacao".into()
    }
}

/// `dir\stem.ext`, ou `stem (2).ext`… se já existir.
pub fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..1000).map(|n| dir.join(format!("{stem} ({n}).{ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// A amostra da voz do dono.
fn owner_sample(p: &Paths) -> PathBuf {
    p.own.join("minha-voz.wav")
}

/// A linha do tempo de quem a janela da reunião mostra a falar (Teams, Zoom, Meet).
fn start_names_watch(
    started: std::time::Instant,
    stop: Arc<AtomicBool>,
    shared: crate::names_bridge::Shared,
) -> Option<JoinHandle<Vec<NameSample>>> {
    crate::names_bridge::watch(started, stop, shared)
}

/// O transcritor da fase ao vivo: o Whisper num bocado curto.
fn live_transcriber() -> crate::live::Transcriber {
    Box::new(|wav: &Path| crate::whisper::transcribe(wav, &wav.with_extension("")))
}

/// O separador de vozes da fase ao vivo (`TPYO_MCP_VOZES_AO_VIVO=0` desliga-o).
fn live_separator(p: &Paths) -> Option<crate::live::Separator> {
    if std::env::var("TPYO_MCP_VOZES_AO_VIVO").is_ok_and(|v| matches!(v.trim(), "0" | "nao" | "não" | "false")) {
        return None;
    }
    let mut voices = crate::voz::LiveVoices::new(&p.own, Some(owner_sample(p)), owner_name());
    Some(Box::new(move |source, wav: &Path| voices.turns(source, wav)))
}

fn live_engines(p: &Paths) -> crate::live::Engines {
    crate::live::Engines { one: live_transcriber(), many: Box::new(|files: &[PathBuf], secs| crate::whisper::transcribe_short(files, secs)), separator: live_separator(p) }
}

/// Teste sem som: passa um `.wav` (16 kHz mono) pela transcrição ao vivo, como se fosse o canal
/// `canal` de uma gravação, e escreve as linhas no stdout. Usa o Whisper e a separação de vozes
/// verdadeiros. `tpyo-mcp.exe --simular-ao-vivo <wav> [microfone|sistema]`.
pub fn simulate_live(p: &Paths, args: &[String]) -> i32 {
    let Some(wav) = args.first().map(PathBuf::from) else {
        eprintln!("uso: tpyo-mcp --simular-ao-vivo <wav 16 kHz mono> [microfone|sistema]");
        return 2;
    };
    let source = if args.get(1).is_some_and(|a| a.starts_with("mic")) { Source::Mic } else { Source::System };
    let Some(samples) = std::fs::read(&wav).ok().and_then(|b| crate::voz::wav_samples(&b)) else {
        eprintln!("não li {}", wav.display());
        return 1;
    };
    let dir = std::env::temp_dir().join(format!("tpyo-mcp-simular-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let (raw, out) = (dir.join("s.raw"), dir.join("s.ao-vivo.txt"));
    let bytes: Vec<u8> = samples.iter().flat_map(|x| x.to_le_bytes()).collect();
    if std::fs::write(&raw, bytes).is_err() {
        return 1;
    }
    let live = crate::live::LiveTranscript::start(
        vec![(source, raw)],
        out.clone(),
        Arc::new(Mutex::new(Vec::new())),
        Box::new(|| crate::whisper::ensure().map(|_| ())),
        live_engines(p),
    );
    live.stop(Duration::from_secs(1800));
    print!("{}", std::fs::read_to_string(&out).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&dir);
    0
}

/// Mostra no terminal a transcrição ao vivo mais recente e segue as linhas novas
/// (`tpyo-mcp.exe --ao-vivo`). Só lê; sai com Ctrl+C.
pub fn follow_live(p: &Paths) -> i32 {
    let newest = || -> Option<PathBuf> {
        let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&p.own)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|f| f.to_string_lossy().ends_with(".ao-vivo.txt"))
            .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
            .collect();
        v.sort();
        v.pop().map(|x| x.1)
    };
    println!("A seguir a transcrição ao vivo em {} (Ctrl+C para sair).", p.own.display());
    let (mut file, mut shown) = (None::<PathBuf>, 0usize);
    loop {
        let now = newest();
        if now != file {
            if let Some(f) = &now {
                println!("--- {} ---", f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
            (file, shown) = (now, 0);
        }
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            // Só linhas completas (a última pode estar a meio da escrita).
            let end = text.rfind('\n').map(|i| i + 1).unwrap_or(0);
            if end > shown && text.is_char_boundary(shown) {
                print!("{}", &text[shown..end]);
                let _ = std::io::Write::flush(&mut std::io::stdout());
                shown = end;
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Abre o painel ao vivo da gravação atual (ou da última) no navegador.
pub fn open_panel() -> Result<String, String> {
    let (file, _) = LIVE_FILE
        .lock()
        .ok()
        .and_then(|l| l.clone())
        .ok_or("Ainda não houve nenhuma gravação nesta sessão.")?;
    let url = crate::painel::open(file)?;
    Ok(format!("Painel aberto no navegador: {url} (atualiza a cada 2 s, só neste PC)."))
}

/// Vigia da gravação: para sozinha quando a reunião fecha (a janela deixa de aparecer durante 60 s,
/// depois de ter aparecido), e sempre ao fim de 4 horas. Sem ver reunião nenhuma, só para no limite.
/// Foi o caso de uma chamada que acabou e a gravação continuou a correr 20 minutos em silêncio.
fn spawn_auto_stop(p: &Paths) {
    let p = p.clone();
    let _ = std::thread::Builder::new().name("tpyo-mcp-auto-parar".into()).spawn(move || {
        let t0 = std::time::Instant::now();
        let mut seen = false;
        let mut gone: Option<std::time::Instant> = None;
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let recording = CURRENT.lock().map(|c| c.is_some()).unwrap_or(false);
            if !recording {
                return;
            }
            if crate::names::meeting_open() {
                seen = true;
                gone = None;
            } else if seen {
                gone.get_or_insert_with(std::time::Instant::now);
            }
            let gone_for = gone.map(|g| g.elapsed());
            if let Some(motivo) = auto_stop_reason(seen, gone_for, t0.elapsed()) {
                let _ = stop_with(&p, true, Some(motivo));
                return;
            }
        }
    });
}

/// A regra da paragem automática (função pura, para testar): `seen` = já apareceu uma janela de
/// reunião; `gone_for` = há quanto tempo ela não aparece; `elapsed` = desde o início da gravação.
pub fn auto_stop_reason(seen: bool, gone_for: Option<Duration>, elapsed: Duration) -> Option<&'static str> {
    if elapsed >= Duration::from_secs(4 * 3600) {
        return Some("limite de 4 horas");
    }
    if seen && gone_for.is_some_and(|g| g >= Duration::from_secs(60)) {
        return Some("a reunião fechou: a janela não aparece há 60 s");
    }
    None
}

/// Um balão do Windows para quem usa o PC. Corre à parte e não espera por ele.
fn balloon(text: &str) {
    let msg = text.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $n=New-Object System.Windows.Forms.NotifyIcon; $n.Icon=[System.Drawing.SystemIcons]::Information; $n.Visible=$true; $n.BalloonTipTitle='Tpyo MCP'; $n.BalloonTipText='{msg}'; $n.ShowBalloonTip(6000); Start-Sleep -Seconds 7; $n.Dispose()"
    );
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd.spawn();
}

pub fn status() -> Value {
    match CURRENT.lock().ok().as_deref().and_then(|c| c.as_ref()) {
        Some(l) => json!({
            "ativo": true,
            "ha_segundos": l.rec.started.elapsed().as_secs(),
            "fontes": l.rec.sources.iter().map(|s| s.word()).collect::<Vec<_>>(),
        }),
        None => json!({ "ativo": false }),
    }
}

pub fn start(p: &Paths, args: &Value) -> Result<String, String> {
    if args.get("confirmar").and_then(Value::as_bool) != Some(true) {
        return Err("Não gravei: é preciso confirmar=true, e só quando a pessoa pediu para gravar.".into());
    }
    let mut cur = CURRENT.lock().map_err(|_| "estado da gravação estragado".to_string())?;
    if cur.is_some() {
        return Err("Já há uma gravação de áudio a correr.".into());
    }
    std::fs::create_dir_all(&p.own).map_err(|e| format!("Não consegui criar {}: {e}", p.own.display()))?;
    let wav = free_path(&p.own, &format!("Reunião {}", stamp()), "wav");
    let with_mic = args.get("microfone").and_then(Value::as_bool).unwrap_or(true);
    let sources: Vec<Source> = if with_mic { vec![Source::System, Source::Mic] } else { vec![Source::System] };
    let rec = Recording::start(wav, &sources)?;
    let fontes: Vec<&str> = rec.sources.iter().map(|s| s.word()).collect();
    let names_stop = Arc::new(AtomicBool::new(false));
    let shared: crate::names_bridge::Shared = Arc::new(Mutex::new(Vec::new()));
    let names = start_names_watch(rec.started, names_stop.clone(), shared.clone());
    // Ao vivo: os downloads do Whisper começam já (não esperam pelo parar_audio).
    let live_file = rec.wav.with_extension("ao-vivo.txt");
    let live = crate::live::LiveTranscript::start(
        rec.raws(),
        live_file.clone(),
        shared,
        Box::new(|| {
            crate::whisper::ensure()?;
            // A separação de vozes também (falhar aqui não impede o texto ao vivo).
            let _ = crate::diarize::ensure();
            Ok(())
        }),
        live_engines(p),
    );
    if let Ok(mut l) = LIVE_FILE.lock() {
        *l = Some((live_file.clone(), live.lines.clone()));
    }
    let msg = format!(
        "A gravar o áudio ({}){}. A transcrição ao vivo vai para {} (ler com ler_ao_vivo, a cada ~15 s de fala). Para parar e fazer a transcrição completa: parar_audio.{}",
        fontes.join(" + "),
        if names.is_some() { ", e a seguir quem a janela da reunião mostra a falar" } else { "" },
        live_file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        if with_mic && fontes.len() == 1 { " O microfone não abriu: só o som do computador." } else { "" }
    );
    *cur = Some(Live { rec, names_stop, names, live });
    // Quem usa o PC vê que está a gravar; quem participa tem de ser avisado pela pessoa.
    balloon("Gravação do áudio em curso. Avise quem participa da reunião.");
    spawn_auto_stop(p);
    // O painel no navegador mostra o texto ao vivo (por omissão abre logo; `painel: false` não abre).
    if args.get("painel").and_then(Value::as_bool).unwrap_or(true) {
        if let Err(e) = crate::painel::open(live_file.clone()) {
            eprintln!("tpyo-mcp: {e}");
        }
    } else {
        crate::painel::set_file(live_file.clone());
    }
    Ok(msg)
}

pub fn stop(p: &Paths, args: &Value) -> Result<String, String> {
    let transcrever = args.get("transcrever").and_then(Value::as_bool).unwrap_or(true);
    stop_with(p, transcrever, None)
}

/// Para a gravação. `motivo`, se houver (ex.: a reunião fechou), fica escrito no ficheiro ao vivo.
pub fn stop_with(p: &Paths, transcrever: bool, motivo: Option<&str>) -> Result<String, String> {
    let live = CURRENT.lock().map_err(|_| "estado da gravação estragado".to_string())?.take();
    let Some(live) = live else {
        return Err("Não há gravação de áudio a correr.".into());
    };
    live.names_stop.store(true, Ordering::SeqCst);
    // A fase ao vivo transcreve o último bocado antes de a gravação fechar os ficheiros.
    // Só uma pequena espera: a transcrição ao vivo do último bocado acaba em segundo plano
    // (se ainda estiver a baixar o Whisper, não se espera por isso: foi o que dava 30 s).
    live.live.stop(Duration::from_secs(3));
    let samples = live.names.and_then(|h| h.join().ok()).unwrap_or_default();
    let done = live.rec.finish()?;
    save_samples(&done.mix, &samples);
    if let Some(m) = motivo {
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(done.mix.with_extension("ao-vivo.txt")) {
            let _ = std::io::Write::write_all(&mut f, format!("(Gravação parada: {m}.)\n").as_bytes());
        }
    }
    balloon("Gravação parada. A transcrição completa começa em segundo plano.");
    if let Ok(mut last) = LAST_WAV.lock() {
        *last = Some(done.mix.clone());
    }
    let mut msg = format!("Gravação parada: {:.0} s, em {}.", done.secs, done.mix.display());
    if transcrever {
        let name = done.mix.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let paths = p.clone();
        match run_in_background(&name, move || process(&paths, &done, &samples)) {
            Ok(()) => msg.push_str(" A transcrever com os nomes, em segundo plano: veja estado (campo transcricao). No fim: ler_transcricao, depois um resumo guardado com guardar_resumo."),
            Err(e) => msg.push_str(&format!(" Não comecei a transcrição: {e}")),
        }
    }
    Ok(msg)
}

/// Grava 15 s só do microfone e guarda como a voz do dono (substitui a anterior).
pub fn register_voice(p: &Paths, args: &Value) -> Result<String, String> {
    if args.get("confirmar").and_then(Value::as_bool) != Some(true) {
        return Err("Não gravei: é preciso confirmar=true. A pessoa deve falar normalmente durante 15 s.".into());
    }
    if CURRENT.lock().map(|c| c.is_some()).unwrap_or(true) {
        return Err("Há uma gravação a correr: pare-a antes de registar a voz.".into());
    }
    std::fs::create_dir_all(&p.own).map_err(|e| e.to_string())?;
    let tmp = p.own.join("minha-voz-nova.wav");
    let rec = Recording::start(tmp.clone(), &[Source::Mic])?;
    std::thread::sleep(Duration::from_secs(OWNER_SECS));
    let done = rec.finish()?;
    for c in &done.channels {
        let _ = std::fs::remove_file(&c.wav);
    }
    let loud = done.channels.first().map(|c| c.energy.iter().filter(|&&e| e > 0.01).count()).unwrap_or(0);
    if loud < 30 {
        let _ = std::fs::remove_file(&tmp);
        return Err("Quase não ouvi voz no microfone. Tente de novo, a falar durante os 15 s.".into());
    }
    std::fs::rename(&tmp, owner_sample(p)).map_err(|e| e.to_string())?;
    Ok(format!(
        "Voz registada ({OWNER_SECS} s, {:.1} s com fala). Nas próximas gravações, a sua voz no microfone aparece como \"{}\".",
        loud as f64 / 10.0,
        owner_name()
    ))
}

/// É um nome dado só pelo timbre ("Sala – Pessoa 2", "Online – Pessoa 1")?
pub fn is_numbered(who: &str) -> bool {
    ["Sala – Pessoa ", "Online – Pessoa "].iter().any(|p| who.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())))
}

/// Dá o nome guardado (`vozes.json`) às vozes deste canal que ainda só têm número (ou nenhum
/// nome). Uma voz que o Teams já nomeou, ou a do dono, fica como está.
fn apply_known(p: &Paths, wav: &Path, segs: &[Seg], labels: &mut std::collections::HashMap<String, String>) {
    let known = crate::voz::load_known(&p.own);
    let voices: Vec<String> = diarize::by_talk_time(segs).into_iter().filter(|v| labels.get(v).is_none_or(|l| is_numbered(l))).collect();
    if known.is_empty() || voices.is_empty() {
        return;
    }
    let Some(audio) = read_wav(wav) else { return };
    let groups: Vec<Vec<(f64, f64)>> = voices.iter().map(|v| segs.iter().filter(|s| &s.speaker == v).map(|s| (s.start, s.end)).collect()).collect();
    let threshold = crate::voz::same_voice_threshold();
    for (v, print) in voices.iter().zip(crate::voz::prints_of(&audio, &groups)) {
        if let Some(name) = print.and_then(|e| crate::voz::best_known(&known, &e, threshold).map(str::to_string)) {
            labels.insert(v.clone(), name);
        }
    }
}

/// As linhas `[mm:ss] Nome: texto` de uma transcrição: (segundo, nome).
pub fn speaker_lines(text: &str) -> Vec<(f64, String)> {
    text.lines()
        .filter_map(|l| {
            let (clock, rest) = l.strip_prefix('[')?.split_once("] ")?;
            let mut secs = 0.0;
            for part in clock.split(':') {
                secs = secs * 60.0 + part.parse::<u32>().ok()? as f64;
            }
            let (who, _) = rest.split_once(": ")?;
            Some((secs, who.to_string()))
        })
        .collect()
}

/// Os trechos (em segundos) em que `who` fala, segundo o texto: do início da linha dele até à
/// linha seguinte, no máximo 20 s.
pub fn ranges_of(lines: &[(f64, String)], who: &str) -> Vec<(f64, f64)> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.1 == who)
        .map(|(i, l)| (l.0, lines.get(i + 1).map(|n| n.0).filter(|&n| n > l.0).unwrap_or(l.0 + 15.0).min(l.0 + 20.0)))
        .collect()
}

/// Troca o nome `from` por `to` nas linhas `[mm:ss] from: …`. Devolve o texto novo e quantas trocou.
pub fn rename_in(text: &str, from: &str, to: &str) -> (String, usize) {
    let mut n = 0;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let hit = line.strip_prefix('[').and_then(|l| l.split_once("] ")).and_then(|(clock, rest)| Some((clock, rest.strip_prefix(from)?.strip_prefix(": ")?)));
        match hit {
            Some((clock, said)) => {
                n += 1;
                out.push_str(&format!("[{clock}] {to}: {said}"));
            }
            None => out.push_str(line),
        }
    }
    (out, n)
}

fn valid_who(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 60 && !s.contains([':', '[', ']', '\n', '\r', '"', '\\', '/'])
}

fn rewrite(file: &Path, from: &str, to: &str) -> usize {
    let _guard = crate::live::FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(text) = std::fs::read_to_string(file) else { return 0 };
    let (new, n) = rename_in(&text, from, to);
    if n > 0 && std::fs::write(file, new).is_err() {
        return 0;
    }
    n
}

/// O áudio de um canal da reunião: o `.wav` (depois de parar) ou o `.raw` (a gravar).
fn channel_audio(mix: &Path, source: Source) -> Option<Vec<i16>> {
    read_wav(&mix.with_extension(format!("{}.wav", source.word()))).or_else(|| {
        let b = std::fs::read(mix.with_extension(format!("{}.raw", source.word()))).ok()?;
        Some(b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect())
    })
}

/// A reunião de que se fala: a pedida pelo nome, a que está a gravar, ou a última.
fn meeting_mix(p: &Paths, args: &Value) -> Result<PathBuf, String> {
    if let Some(name) = args.get("reuniao").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        if name.contains(['/', '\\', ':']) || name.contains("..") {
            return Err("Em reuniao, indique só o nome do ficheiro, como aparece em listar_reunioes.".into());
        }
        // "Reunião X.txt", "Reunião X (2).txt" ou "Reunião X.ao-vivo.txt" -> "Reunião X.wav".
        let mut stem = name.trim_end_matches(".txt").trim_end_matches(".wav").trim_end_matches(".ao-vivo").to_string();
        if let Some(i) = stem.rfind(" (") {
            if stem.ends_with(')') && stem[i + 2..stem.len() - 1].chars().all(|c| c.is_ascii_digit()) {
                stem.truncate(i);
            }
        }
        return Ok(p.own.join(format!("{stem}.wav")));
    }
    if let Some(l) = CURRENT.lock().ok().and_then(|c| c.as_ref().map(|l| l.rec.wav.clone())) {
        return Ok(l);
    }
    if let Some(w) = LAST_WAV.lock().ok().and_then(|l| l.clone()) {
        return Ok(w);
    }
    LIVE_FILE.lock().ok().and_then(|l| l.clone()).map(|(f, _)| f.with_extension("").with_extension("wav")).ok_or_else(|| "Não sei de que reunião: indique reuniao (o nome em listar_reunioes).".to_string())
}

/// Os textos de uma reunião: o ao vivo e as transcrições completas ("X.txt", "X (2).txt").
fn meeting_texts(mix: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (mix.parent(), mix.file_stem().map(|s| s.to_string_lossy().into_owned())) else { return Vec::new() };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|f| {
            let n = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            n == format!("{stem}.txt") || n == format!("{stem}.ao-vivo.txt") || (n.starts_with(&format!("{stem} (")) && n.ends_with(").txt"))
        })
        .collect();
    v.sort();
    v
}

/// Dá nome a uma voz: troca o nome nos textos da reunião e guarda a impressão da voz, para a
/// reconhecer nas próximas reuniões.
pub fn name_voice(p: &Paths, args: &Value) -> Result<String, String> {
    let text_arg = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    let (from, to) = (text_arg("de"), text_arg("para"));
    if !valid_who(&from) || !valid_who(&to) {
        return Err("Indique de (o nome que aparece no texto, ex.: \"Sala – Pessoa 2\") e para (o nome certo, até 60 letras, sem : [ ] \" / \\).".into());
    }
    if from == to {
        return Err("de e para são iguais.".into());
    }
    let mix = meeting_mix(p, args)?;
    let files = meeting_texts(&mix);
    let recording = CURRENT.lock().map(|c| c.as_ref().is_some_and(|l| l.rec.wav == mix)).unwrap_or(false);
    // O texto que a pessoa está a ver: a gravar, o ao vivo; depois, a transcrição completa mais recente.
    let is_live = |f: &PathBuf| f.to_string_lossy().ends_with(".ao-vivo.txt");
    let has = |f: &PathBuf| std::fs::read_to_string(f).map(|t| speaker_lines(&t).iter().any(|l| l.1 == from)).unwrap_or(false);
    // O ficheiro pedido pelo nome manda; senão, a transcrição completa mais recente; senão, o ao vivo.
    let asked = args.get("reuniao").and_then(Value::as_str).map(|n| p.own.join(n.trim())).filter(|f| files.contains(f) && has(f));
    let mut full: Vec<&PathBuf> = files.iter().filter(|f| !recording && !is_live(f) && has(f)).collect();
    full.sort_by_key(|f| f.metadata().and_then(|m| m.modified()).ok());
    let main = asked.or_else(|| full.last().map(|f| (*f).clone())).or_else(|| files.iter().filter(|f| is_live(f)).find(|f| has(f)).cloned());
    let Some(main) = main else {
        let mut seen: Vec<String> = files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|t| speaker_lines(&t).into_iter().map(|l| l.1)).collect();
        seen.sort();
        seen.dedup();
        return Err(format!(
            "Não achei \"{from}\" nos textos de {}. Nomes que lá estão: {}.",
            mix.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            if seen.is_empty() { "nenhum".into() } else { seen.join(", ") }
        ));
    };
    // A impressão da voz, tirada das falas dela (antes de trocar o nome).
    let canal = text_arg("canal").to_lowercase();
    let source = if canal.starts_with("on") || (canal.is_empty() && from.starts_with("Online")) {
        Source::System
    } else if canal.is_empty() && !from.starts_with("Sala") && from != owner_name() && channel_audio(&mix, Source::Mic).is_none() {
        Source::System
    } else {
        Source::Mic
    };
    let audio = channel_audio(&mix, source);
    let lines = std::fs::read_to_string(&main).map(|t| speaker_lines(&t)).unwrap_or_default();
    let print = audio.as_ref().and_then(|a| crate::voz::prints_of(a, &[ranges_of(&lines, &from)]).pop().flatten());
    let mut changed = rewrite(&main, &from, &to);
    let threshold = crate::voz::same_voice_threshold();
    // Os outros textos da mesma reunião: troca-se pela voz, não pelo número (a "Pessoa 2" ao
    // vivo pode ser a "Pessoa 1" da transcrição completa).
    if let (Some(print), Some(audio)) = (&print, &audio) {
        let prefix = if source == Source::Mic { "Sala" } else { "Online" };
        for f in files.iter().filter(|f| **f != main) {
            let other = std::fs::read_to_string(f).map(|t| speaker_lines(&t)).unwrap_or_default();
            let mut whos: Vec<String> = other.iter().map(|l| l.1.clone()).filter(|w| is_numbered(w) && w.starts_with(prefix)).collect();
            whos.sort();
            whos.dedup();
            let groups: Vec<Vec<(f64, f64)>> = whos.iter().map(|w| ranges_of(&other, w)).collect();
            let best = whos
                .iter()
                .zip(crate::voz::prints_of(audio, &groups))
                .filter_map(|(w, e)| Some((crate::voz::cosine(&e?, print), w)))
                .filter(|(s, _)| *s >= threshold)
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, w)) = best {
                changed += rewrite(f, w, &to);
            }
        }
    }
    let mut msg = format!("Troquei \"{from}\" por \"{to}\" em {changed} linhas.");
    if args.get("guardar").and_then(Value::as_bool) == Some(false) {
        msg.push_str(" Não guardei a voz (guardar=false).");
    } else if let Some(print) = print {
        let mut known = crate::voz::load_known(&p.own);
        crate::voz::upsert_known(&mut known, &to, print, threshold);
        match crate::voz::save_known(&p.own, &known) {
            Ok(()) => msg.push_str(&format!(
                " Guardei a voz: nas próximas falas e reuniões ela aparece como \"{to}\". Para apagar: esquecer_voz. Guarde a voz de outra pessoa só com o consentimento dela."
            )),
            Err(e) => msg.push_str(&format!(" Não consegui guardar a voz: {e}.")),
        }
    } else {
        msg.push_str(" Não guardei a voz: não há áudio desse canal ou há menos de 2,5 s de fala dela.");
    }
    Ok(msg)
}

/// Apaga uma voz guardada. Sem nome, lista as que há.
pub fn forget_voice(p: &Paths, args: &Value) -> Result<String, String> {
    let name = args.get("nome").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let mut known = crate::voz::load_known(&p.own);
    let names = |k: &[crate::voz::Known]| if k.is_empty() { "nenhuma".to_string() } else { k.iter().map(|k| k.name.clone()).collect::<Vec<_>>().join(", ") };
    if name.is_empty() {
        return Ok(format!("Vozes guardadas: {}. Para apagar uma: esquecer_voz com nome.", names(&known)));
    }
    let before = known.len();
    known.retain(|k| k.name.to_lowercase() != name.to_lowercase());
    if known.len() == before {
        return Err(format!("Não há voz guardada com o nome \"{name}\". Guardadas: {}.", names(&known)));
    }
    crate::voz::save_known(&p.own, &known).map_err(|e| e.to_string())?;
    Ok(format!("Apaguei a voz de \"{name}\". Guardadas: {}.", names(&known)))
}

/// Formatos que o `whisper-cli` lê sem o FFmpeg.
pub fn audio_ok(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["wav", "mp3", "flac", "ogg"].contains(&e.to_ascii_lowercase().as_str()))
}

pub fn transcribe(p: &Paths, args: &Value) -> Result<String, String> {
    let given = args.get("caminho").and_then(Value::as_str).map(|s| s.trim().trim_matches('"')).filter(|s| !s.is_empty());
    let path = match given {
        Some(s) => PathBuf::from(s),
        None => LAST_WAV.lock().ok().and_then(|l| l.clone()).ok_or("Não há gravação recente: indique o caminho do áudio.")?,
    };
    if !path.is_file() {
        return Err(format!("Não encontrei o ficheiro \"{}\".", path.display()));
    }
    if !audio_ok(&path) {
        return Err("O Whisper deste MCP lê .wav, .mp3, .flac e .ogg. Para vídeo (.mp4) use transcrever_arquivo, que precisa do Tpyo.".into());
    }
    // Uma gravação deste MCP: refaz com os canais e os nomes guardados.
    let channels: Vec<Channel> = [Source::System, Source::Mic]
        .into_iter()
        .filter_map(|s| {
            let wav = path.with_extension(format!("{}.wav", s.word()));
            let energy = read_wav(&wav).map(|x| crate::audio::energy(&x))?;
            Some(Channel { source: s, wav, energy })
        })
        .collect();
    let done = Finished { mix: path.clone(), secs: 0.0, channels };
    let samples = load_samples(&path);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let paths = p.clone();
    run_in_background(&name, move || process(&paths, &done, &samples))?;
    Ok("A transcrever em segundo plano: veja estado (campo transcricao); no fim, use ler_transcricao.".into())
}

fn samples_path(mix: &Path) -> PathBuf {
    mix.with_extension("nomes.json")
}

fn save_samples(mix: &Path, samples: &[NameSample]) {
    if samples.is_empty() {
        return;
    }
    let v: Vec<Value> = samples.iter().map(|s| json!({ "t": s.at, "nomes": s.names })).collect();
    let _ = std::fs::write(samples_path(mix), Value::Array(v).to_string());
}

fn load_samples(mix: &Path) -> Vec<NameSample> {
    let Ok(text) = std::fs::read_to_string(samples_path(mix)) else { return Vec::new() };
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    a.iter()
        .filter_map(|v| {
            Some(NameSample {
                at: v.get("t")?.as_f64()?,
                // Lista de nomes; aceita também um nome só, como texto.
                names: match v.get("nomes")? {
                    Value::Array(a) => a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect(),
                    Value::String(s) if !s.trim().is_empty() => vec![s.clone()],
                    _ => Vec::new(),
                },
            })
        })
        .collect()
}

/// As amostras de um `.wav` 16 kHz mono deste MCP (salta o cabeçalho de 44 bytes).
fn read_wav(path: &Path) -> Option<Vec<i16>> {
    let b = std::fs::read(path).ok()?;
    (b.len() >= 44 && &b[..4] == b"RIFF").then(|| b[44..].chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect())
}

fn write_wav(path: &Path, samples: &[i16]) -> std::io::Result<()> {
    let mut b = wav_header(samples.len() as u32).to_vec();
    b.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(path, b)
}

/// Vozes do microfone; se houver amostra do dono, junta-a no início para saber qual é a dele.
/// Devolve (trechos, voz do dono).
fn diarize_room(p: &Paths, mic: &Path) -> Result<(Vec<Seg>, Option<String>), String> {
    let sample = owner_sample(p);
    let (Some(own), Some(room)) = (read_wav(&sample), read_wav(mic)) else {
        return Ok((diarize::run(mic)?, None));
    };
    let lead = own.len() as f64 / RATE as f64 + 1.0;
    let mut joined = own.clone();
    joined.extend(std::iter::repeat_n(0i16, RATE as usize));
    joined.extend(room);
    let tmp = mic.with_extension("com-dono.wav");
    write_wav(&tmp, &joined).map_err(|e| e.to_string())?;
    let segs = diarize::run(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let segs = segs?;
    let owner = voice_at(&segs, 0.0, lead - 1.0);
    let shifted = segs
        .into_iter()
        .filter(|s| s.end > lead)
        .map(|s| Seg { start: (s.start - lead).max(0.0), end: s.end - lead, speaker: s.speaker })
        .collect();
    Ok((shifted, owner))
}

/// Um canal já separado por vozes: o `.wav` dele, os trechos e o nome de cada voz.
struct Side {
    wav: PathBuf,
    segs: Vec<Seg>,
    labels: std::collections::HashMap<String, String>,
    room: bool,
}

/// Separa as vozes de cada canal, transcreve turno a turno, dá os nomes e grava o `.txt`.
fn process(p: &Paths, done: &Finished, samples: &[NameSample]) -> Result<String, String> {
    std::fs::create_dir_all(&p.own).map_err(|e| e.to_string())?;
    let stem = done.mix.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "audio".into());
    let txt = free_path(&p.own, &stem, "txt");
    let channel = |s: Source| done.channels.iter().find(|c| c.source == s);
    let (mic, sys) = (channel(Source::Mic), channel(Source::System));
    set_phase("a separar as vozes");
    let mut notes = Vec::new();
    let mut sides = Vec::new();
    if let Some(c) = mic {
        match diarize_room(p, &c.wav) {
            Ok((segs, owner)) => {
                let mut labels = label::label_room(&segs, owner.as_deref(), &owner_name());
                apply_known(p, &c.wav, &segs, &mut labels);
                sides.push(Side { wav: c.wav.clone(), segs, labels, room: true });
            }
            Err(e) => notes.push(format!("sem separação de vozes na sala ({e})")),
        }
    }
    if let Some(c) = sys {
        match diarize::run(&c.wav) {
            Ok(segs) => {
                let mut labels = label::label_online(&segs, samples);
                apply_known(p, &c.wav, &segs, &mut labels);
                sides.push(Side { wav: c.wav.clone(), segs, labels, room: false });
            }
            Err(e) => notes.push(format!("sem separação de vozes online ({e})")),
        }
    }
    let every_channel = !sides.is_empty() && sides.len() == mic.iter().count() + sys.iter().count();
    let rows = if every_channel {
        by_turns(&sides, samples)?
    } else {
        // Sem canais (ficheiro de fora) ou sem separação: o ficheiro inteiro, como antes.
        whole_file(done, &txt, &sides, samples)?
    };
    set_phase("a escrever a transcrição");
    let mut body = if rows.is_empty() { "(Não se ouviu fala nesta gravação.)\n".to_string() } else { label::render(&rows) };
    if !notes.is_empty() {
        body.push_str(&format!("\n(Nota: {}.)\n", notes.join("; ")));
    }
    std::fs::write(&txt, body).map_err(|e| e.to_string())?;
    Ok(txt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Corta cada canal nos turnos de cada voz e transcreve-os todos numa chamada do Whisper.
fn by_turns(sides: &[Side], samples: &[NameSample]) -> Result<Vec<(f64, String, String)>, String> {
    let tmp = std::env::temp_dir().join(format!(
        "tpyo-mcp-turnos-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut files = Vec::new();
        let mut meta: Vec<(f64, String)> = Vec::new();
        for side in sides {
            let audio = read_wav(&side.wav).ok_or("não consegui ler o canal gravado")?;
            for t in label::turns(&side.segs, 1.0, 30.0) {
                // 0,2 s de folga de cada lado, para não cortar a primeira e a última sílaba.
                let a = (((t.start - 0.2).max(0.0)) * RATE as f64) as usize;
                let b = (((t.end + 0.2) * RATE as f64) as usize).min(audio.len());
                if b <= a {
                    continue;
                }
                let f = tmp.join(format!("turno-{:05}.wav", files.len()));
                write_wav(&f, &audio[a..b]).map_err(|e| e.to_string())?;
                let voice = side.labels.get(&t.speaker).cloned();
                let name = if side.room {
                    voice.unwrap_or_else(|| "Sala".into())
                } else {
                    label::pick_online(voice, label::name_at(samples, t.start, t.end)).unwrap_or_else(|| "Online".into())
                };
                files.push(f);
                meta.push((t.start, name));
            }
        }
        set_phase(&format!("a transcrever a voz (Whisper), {} turnos", files.len()));
        let texts = if files.is_empty() { Vec::new() } else { crate::whisper::transcribe_many(&files)? };
        let mut rows: Vec<(f64, String, String)> =
            meta.into_iter().zip(texts).filter(|(_, t)| !t.trim().is_empty() && !crate::whisper::is_noise(t)).map(|((at, who), text)| (at, who, text)).collect();
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(rows)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Reserva: o Whisper no ficheiro inteiro; cada frase leva o nome da voz que mais fala nela.
fn whole_file(done: &Finished, txt: &Path, sides: &[Side], samples: &[NameSample]) -> Result<Vec<(f64, String, String)>, String> {
    set_phase("a transcrever a voz (Whisper)");
    let lines = crate::whisper::transcribe(&done.mix, &txt.with_extension(""))?;
    let channel = |s: Source| done.channels.iter().find(|c| c.source == s);
    let (mic, sys) = (channel(Source::Mic), channel(Source::System));
    let side = |room: bool| sides.iter().find(|s| s.room == room);
    let who = |line: &crate::whisper::Line| -> String {
        let from_room = match (mic, sys) {
            (Some(m), Some(s)) => energy_between(&m.energy, line.start, line.end) > energy_between(&s.energy, line.start, line.end),
            (Some(_), None) => true,
            _ => false,
        };
        let fallback = if from_room { "Sala" } else if mic.is_none() && sys.is_none() { "Pessoa" } else { "Online" };
        let voice = side(from_room).and_then(|s| voice_at(&s.segs, line.start, line.end).and_then(|v| s.labels.get(&v).cloned()));
        let voice = if from_room { voice } else { label::pick_online(voice, label::name_at(samples, line.start, line.end)) };
        voice.unwrap_or_else(|| fallback.to_string())
    };
    Ok(lines.iter().filter(|l| !crate::whisper::is_noise(&l.text)).map(|l| (l.start, who(l), l.text.clone())).collect())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naming_a_voice_rewrites_only_that_speaker_and_voices_can_be_forgotten() {
        let text = "[00:00] Dono: Olá.\n[00:04] Sala – Pessoa 2: Eu trouxe: os números.\n(Aviso: microfone fraco.)\n[00:30] Sala – Pessoa 21: Outra.\n[1:00:05] Sala – Pessoa 2: Fim.\n";
        let lines = speaker_lines(text);
        assert_eq!(lines.iter().map(|l| l.0).collect::<Vec<_>>(), vec![0.0, 4.0, 30.0, 3605.0]);
        // Do início da fala até à linha seguinte (máx. 20 s); a última: 15 s.
        assert_eq!(ranges_of(&lines, "Sala – Pessoa 2"), vec![(4.0, 24.0), (3605.0, 3620.0)]);
        assert_eq!(ranges_of(&lines, "Dono"), vec![(0.0, 4.0)]);
        let (new, n) = rename_in(text, "Sala – Pessoa 2", "Maria");
        assert_eq!(n, 2, "a Pessoa 21 não é a Pessoa 2");
        assert_eq!(new, text.replace("Sala – Pessoa 2:", "Maria:"));
        assert!(new.contains("Maria: Eu trouxe: os números.") && new.contains("Sala – Pessoa 21: Outra."));
        for (w, ok) in [("Sala – Pessoa 2", true), ("Online – Pessoa 10", true), ("Sala – Pessoa ", false), ("Maria", false), ("Sala", false)] {
            assert_eq!(is_numbered(w), ok, "caso: {w}");
        }
        for (w, ok) in [("Maria Silva", true), ("", false), ("a:b", false), ("a]b", false), ("a\nb", false), ("..\\x", false)] {
            assert_eq!(valid_who(w), ok, "caso: {w:?}");
        }
        // A ferramenta: troca no texto da reunião pedida; sem áudio, não guarda a voz e di-lo.
        let p = Paths::for_test("nomear");
        std::fs::create_dir_all(&p.own).unwrap();
        std::fs::write(p.own.join("Reunião A.txt"), text).unwrap();
        std::fs::write(p.own.join("Reunião A (2).txt"), text).unwrap();
        std::fs::write(p.own.join("Reunião AB.txt"), text).unwrap();
        let r = name_voice(&p, &json!({"de": "Sala – Pessoa 2", "para": "Maria", "reuniao": "Reunião A (2).txt"})).unwrap();
        assert!(r.contains("em 2 linhas") && r.contains("Não guardei a voz"), "{r}");
        assert!(std::fs::read_to_string(p.own.join("Reunião A (2).txt")).unwrap().contains("[00:04] Maria:"));
        assert_eq!(std::fs::read_to_string(p.own.join("Reunião A.txt")).unwrap(), text, "o outro texto só muda pela voz (sem áudio: não muda)");
        assert_eq!(std::fs::read_to_string(p.own.join("Reunião AB.txt")).unwrap(), text, "outra reunião: intocada");
        let e = name_voice(&p, &json!({"de": "Sala – Pessoa 9", "para": "Rui", "reuniao": "Reunião A.txt"})).unwrap_err();
        assert!(e.contains("Não achei") && e.contains("Dono") && e.contains("Maria"), "{e}");
        assert!(name_voice(&p, &json!({"de": "Dono", "para": "x", "reuniao": "..\\fora.txt"})).unwrap_err().contains("só o nome"));
        assert!(name_voice(&p, &json!({"de": "Dono", "para": "a:b"})).unwrap_err().contains("Indique de"));
        // Esquecer: lista, apaga pelo nome (sem olhar a maiúsculas), recusa quem não existe.
        let k = |n: &str| crate::voz::Known { name: n.into(), print: vec![0.5; 16] };
        crate::voz::save_known(&p.own, &[k("Maria"), k("Rui")]).unwrap();
        // O resumo fica ao lado da transcrição da reunião pedida; sem texto ou sem reunião, recusa.
        let r = save_summary(&p, &json!({"resumo": "# Resumo\n- Decisão: x", "reuniao": "Reunião A (2).txt"})).unwrap();
        assert!(r.contains("Reunião A.resumo.md"), "{r}");
        assert_eq!(std::fs::read_to_string(p.own.join("Reunião A.resumo.md")).unwrap(), "# Resumo\n- Decisão: x\n");
        assert!(save_summary(&p, &json!({"resumo": " ", "reuniao": "Reunião A.txt"})).unwrap_err().contains("Indique resumo"));
        assert!(save_summary(&p, &json!({"resumo": "x", "reuniao": "Não existe.txt"})).unwrap_err().contains("Não encontrei"));
        assert!(save_summary(&p, &json!({"resumo": "x", "reuniao": "..\\fora.txt"})).unwrap_err().contains("só o nome"));
        assert!(SUMMARY_HINT.contains("guardar_resumo") && SUMMARY_HINT.contains("nomear_voz"));
        assert!(forget_voice(&p, &json!({})).unwrap().contains("Maria, Rui"));
        assert!(forget_voice(&p, &json!({"nome": "maria"})).unwrap().contains("Guardadas: Rui"));
        assert!(forget_voice(&p, &json!({"nome": "Ana"})).unwrap_err().contains("Não há voz"));
        assert_eq!(crate::voz::load_known(&p.own).len(), 1);
        let _ = std::fs::remove_dir_all(&p.own);
    }

    #[test]
    fn generic_tools_validate_before_recording() {
        let p = Paths::for_test("generico");
        assert!(start(&p, &json!({})).unwrap_err().contains("confirmar=true"));
        assert!(stop(&p, &json!({})).unwrap_err().contains("Não há gravação"));
        assert!(register_voice(&p, &json!({})).unwrap_err().contains("confirmar=true"));
        assert!(transcribe(&p, &json!({"caminho": "C:\\nao\\existe.wav"})).unwrap_err().contains("Não encontrei"));
        std::fs::create_dir_all(&p.own).unwrap();
        let mp4 = p.own.join("v.mp4");
        std::fs::write(&mp4, b"x").unwrap();
        assert!(transcribe(&p, &json!({"caminho": mp4.to_string_lossy()})).unwrap_err().contains("transcrever_arquivo"));
        for (f, ok) in [("a.wav", true), ("a.MP3", true), ("a.flac", true), ("a.mp4", false), ("a", false)] {
            assert_eq!(audio_ok(Path::new(f)), ok, "caso: {f}");
        }
        std::fs::write(p.own.join("R.wav"), b"x").unwrap();
        assert_eq!(free_path(&p.own, "R", "wav"), p.own.join("R (2).wav"));
        assert_eq!(status()["ativo"], false);

        // Paragem automática: só depois de ter visto a reunião, e só ao fim de 60 s sem ela.
        let s = Duration::from_secs;
        assert_eq!(auto_stop_reason(false, Some(s(999)), s(10)), None, "nunca houve reunião: não para");
        assert_eq!(auto_stop_reason(true, None, s(10)), None, "a reunião ainda está aberta");
        assert_eq!(auto_stop_reason(true, Some(s(30)), s(10)), None, "trocou de separador: espera");
        assert!(auto_stop_reason(true, Some(s(60)), s(10)).unwrap().contains("reunião fechou"));
        assert!(auto_stop_reason(false, None, s(4 * 3600)).unwrap().contains("4 horas"));

        // ler_ao_vivo: cabeçalho, só as linhas novas, e aviso quando não há nada novo.
        let t = "[00:01] Ana: a\n[00:20] Online: b\n\n[00:40] Sala: c\n";
        assert_eq!(live_page(t, 1, true), "Linhas 2 a 3 de 3 (a gravar; o texto aparece a cada ~15 s de fala):\n[00:20] Online: b\n[00:40] Sala: c");
        assert_eq!(live_page(t, 3, false), "Sem linhas novas (3 no total; gravação parada).");
        assert_eq!(live_page("", 0, true), "Sem linhas novas (0 no total; a gravar; o texto aparece a cada ~15 s de fala).");

        // Os nomes da janela guardam-se ao lado da gravação e voltam iguais.
        let mix = p.own.join("Reunião X.wav");
        let s = vec![NameSample { at: 1.5, names: vec!["Ana".into()] }, NameSample { at: 2.3, names: vec![] }];
        save_samples(&mix, &s);
        assert_eq!(load_samples(&mix), s);
        // .wav deste MCP: escreve e lê igual.
        let w = p.own.join("w.wav");
        write_wav(&w, &[1, -2, 300]).unwrap();
        assert_eq!(read_wav(&w), Some(vec![1, -2, 300]));
        assert_eq!(read_wav(&mp4), None, "não é .wav");

        // Transcrição em segundo plano: responde logo, recusa uma segunda, e o estado mostra o fim.
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        run_in_background("teste.wav", move || {
            let _ = rx.recv();
            Ok("teste.txt".into())
        })
        .unwrap();
        assert_eq!(job_status()["ativa"], true);
        assert!(run_in_background("outra.wav", || Ok(String::new())).unwrap_err().contains("Já há"));
        tx.send(()).unwrap();
        let t0 = std::time::Instant::now();
        while job_status()["ativa"] == true && t0.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let s = job_status();
        assert_eq!((s["ativa"].clone(), s["transcricao"].clone(), s["fase"].clone()), (json!(false), json!("teste.txt"), json!("feita")));
    }
}
