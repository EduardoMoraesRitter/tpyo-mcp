//! Transcrição local com o whisper.cpp (sem o Tpyo).
//!
//! Na primeira vez baixa, para `%LOCALAPPDATA%\tpyo-mcp\whisper`, com tamanho e SHA-256 fixos
//! (`fetch.rs`):
//! - o `whisper-bin-x64.zip` oficial (GitHub ggml-org/whisper.cpp, versão `b5907`), com o
//!   `whisper-cli.exe`, para `bin\`;
//! - o modelo `ggml-<nome>.bin` do Hugging Face ggerganov/whisper.cpp, num commit fixo.
//!
//! Variáveis: `TPYO_MCP_WHISPER_MODEL` (tiny, base, small, medium, large-v3-turbo),
//! `TPYO_MCP_LANG` (auto, pt, en…).

use crate::fetch::{self, Asset, quiet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Versão fixa: as "latest" do whisper.cpp às vezes não trazem os executáveis.
pub const BIN: Asset = Asset {
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    size: 9_168_428,
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
};

/// Commit fixo do repositório dos modelos no Hugging Face (o `main` pode mudar).
const HF_COMMIT: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

/// Modelos conhecidos: (nome, tamanho, SHA-256 do Hugging Face). Outro nome é recusado.
const MODELS: [(&str, u64, &str); 5] = [
    ("tiny", 77_691_713, "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21"),
    ("base", 147_951_465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"),
    ("small", 487_601_967, "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b"),
    ("medium", 1_533_763_059, "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208"),
    ("large-v3-turbo", 1_624_555_275, "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69"),
];

pub fn model_name() -> String {
    std::env::var("TPYO_MCP_WHISPER_MODEL").ok().map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| "small".into())
}

/// O modelo como ficheiro a baixar (só os conhecidos, com impressão fixa).
pub fn model_asset(name: &str) -> Result<Asset, String> {
    let (n, size, sha256) = MODELS
        .iter()
        .find(|(n, ..)| *n == name)
        .ok_or_else(|| format!("modelo do Whisper desconhecido: \"{name}\" (use tiny, base, small, medium ou large-v3-turbo)"))?;
    let url: &'static str = Box::leak(format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/{HF_COMMIT}/ggml-{n}.bin").into_boxed_str());
    Ok(Asset { url, size: *size, sha256 })
}

pub fn language() -> String {
    std::env::var("TPYO_MCP_LANG").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "auto".into())
}

pub fn dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(r"tpyo-mcp\whisper")
}

/// O `whisper-cli.exe` em qualquer subpasta de `root`.
pub fn find_cli(root: &Path) -> Option<PathBuf> {
    let rd = std::fs::read_dir(root).ok()?;
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            dirs.push(p);
        } else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("whisper-cli.exe")) {
            return Some(p);
        }
    }
    dirs.into_iter().find_map(|d| find_cli(&d))
}

/// Os executáveis, de um zip verificado. Uma pasta sem a marca (ex.: v0.3.0) instala-se de novo.
fn ensure_bin(d: &Path) -> Result<PathBuf, String> {
    let bin = d.join("bin");
    if fetch::is_verified(&bin, &[BIN]) {
        if let Some(c) = find_cli(&bin) {
            return Ok(c);
        }
    }
    let _ = std::fs::remove_dir_all(&bin);
    let _ = std::fs::remove_dir_all(d.join("Release"));
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    eprintln!("tpyo-mcp: a baixar o whisper.cpp (só na primeira vez)");
    let zip = d.join("whisper-bin-x64.zip");
    fetch::download(&BIN, &zip)?;
    let ok = quiet(Command::new("tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&bin)).status().is_ok_and(|s| s.success());
    let _ = std::fs::remove_file(&zip);
    if !ok {
        return Err("não consegui abrir o zip do whisper.cpp".into());
    }
    let cli = find_cli(&bin).ok_or("o zip do whisper.cpp não tinha o whisper-cli.exe")?;
    fetch::mark_verified(&bin, &[BIN]).map_err(|e| e.to_string())?;
    Ok(cli)
}

/// O modelo, verificado uma vez (a marca `.ok` guarda a impressão conferida).
fn ensure_model(d: &Path, name: &str) -> Result<PathBuf, String> {
    let a = model_asset(name)?;
    let model = d.join(format!("ggml-{name}.bin"));
    let ok = model.with_extension("bin.ok");
    if model.is_file() && std::fs::read_to_string(&ok).is_ok_and(|t| t.trim() == a.sha256) {
        return Ok(model);
    }
    if model.is_file() && fetch::verify(&model, &a).is_ok() {
        // Baixado antes (v0.3.0) e certo: fica, agora com a marca.
    } else {
        eprintln!("tpyo-mcp: a baixar o modelo {name} do Whisper (só na primeira vez)");
        fetch::download(&a, &model)?;
    }
    std::fs::write(&ok, a.sha256).map_err(|e| e.to_string())?;
    Ok(model)
}

/// O `whisper-cli.exe` e o modelo, baixando o que faltar. Devolve (cli, modelo).
pub fn ensure() -> Result<(PathBuf, PathBuf), String> {
    // A fase ao vivo e a transcrição final podem pedir ao mesmo tempo: uma instala, a outra espera.
    static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INSTALL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir();
    std::fs::create_dir_all(&d).map_err(|e| format!("não consegui criar {}: {e}", d.display()))?;
    Ok((ensure_bin(&d)?, ensure_model(&d, &model_name())?))
}
/// Os argumentos do `whisper-cli` para transcrever `audio` e gravar `<saida>.txt`.
pub fn args(model: &Path, audio: &Path, out_base: &Path, lang: &str, threads: usize) -> Vec<std::ffi::OsString> {
    let mut v: Vec<std::ffi::OsString> = vec!["-m".into(), model.into(), "-f".into(), audio.into(), "-l".into(), lang.into()];
    // -mc 0: sem contexto entre janelas; o Whisper salta e inventa menos em áudio longo.
    v.extend(["-ocsv".into(), "-of".into(), out_base.into(), "-np".into(), "-sns".into(), "-mc".into(), "0".into(), "-t".into(), threads.to_string().into()]);
    v
}

/// Uma frase do Whisper: de `start` a `end` (segundos).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Lê o `.csv` do whisper-cli: `start,end,text` em milissegundos, texto entre aspas.
pub fn parse_csv(csv: &str) -> Vec<Line> {
    csv.lines()
        .filter_map(|l| {
            let (a, rest) = l.split_once(',')?;
            let (b, text) = rest.split_once(',')?;
            let start = a.trim().parse::<f64>().ok()? / 1000.0;
            let end = b.trim().parse::<f64>().ok()? / 1000.0;
            let t = text.trim();
            let t = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(t).replace("\"\"", "\"");
            let t = t.trim().to_string();
            (!t.is_empty()).then_some(Line { start, end, text: t })
        })
        .collect()
}

/// Frases que o Whisper inventa em silêncio ou em música ("(upbeat music)", "[música]", "♪",
/// "Legendas pela comunidade"). Só se apanham frases curtas: uma fala real com essas palavras passa.
pub fn is_noise(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    if (t.starts_with('(') && t.ends_with(')')) || (t.starts_with('[') && t.ends_with(']')) {
        return true;
    }
    if t.contains('♪') || t.contains('♫') {
        return true;
    }
    const KNOWN: [&str; 9] = [
        "upbeat music",
        "music playing",
        "background music",
        "legendas pela comunidade",
        "subtitles by",
        "thanks for watching",
        "obrigado por assistir",
        "amara.org",
        "transcribed by",
    ];
    let low = t.to_lowercase();
    low.split_whitespace().count() <= 8 && KNOWN.iter().any(|k| low.contains(k))
}

/// Transcreve `audio` (.wav, .mp3, .flac, .ogg) e devolve as frases com os tempos.
pub fn transcribe(audio: &Path, out_base: &Path) -> Result<Vec<Line>, String> {
    let (cli, model) = ensure()?;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    let out = quiet(Command::new(&cli).args(args(&model, audio, out_base, &language(), threads)))
        .output()
        .map_err(|e| format!("não consegui correr o whisper-cli: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("erro sem mensagem");
        return Err(format!("o whisper falhou: {}", line.trim()));
    }
    let csv_path = out_base.with_extension("csv");
    let csv = std::fs::read_to_string(&csv_path).map_err(|_| "o whisper acabou sem escrever o .csv".to_string())?;
    let _ = std::fs::remove_file(&csv_path);
    Ok(parse_csv(&csv))
}

/// Ficheiros por chamada do `whisper-cli` (a linha de comandos do Windows tem limite).
const BATCH: usize = 40;

/// Argumentos para transcrever vários ficheiros de uma vez (o modelo carrega uma só vez); o
/// `whisper-cli` escreve `<ficheiro>.csv` ao lado de cada um.
pub fn args_many(model: &Path, files: &[std::path::PathBuf], lang: &str, threads: usize, audio_ctx: Option<u32>) -> Vec<std::ffi::OsString> {
    let mut v: Vec<std::ffi::OsString> = vec!["-m".into(), model.into(), "-l".into(), lang.into()];
    v.extend(["-ocsv".into(), "-np".into(), "-sns".into(), "-mc".into(), "0".into(), "-t".into(), threads.to_string().into()]);
    if let Some(ac) = audio_ctx {
        v.extend(["-ac".into(), ac.to_string().into()]);
    }
    for f in files {
        v.push("-f".into());
        v.push(f.into());
    }
    v
}

/// A janela de áudio do Whisper para turnos de até `max_secs` (1500 = 30 s). Por omissão o
/// Whisper trata cada ficheiro como 30 s: um turno de 8 s custava o mesmo que um de 30 s
/// (medido em 03/12/2026: 8 s por turno). Com a janela à medida, mais 3 s de folga, custa menos.
pub fn audio_ctx_for(max_secs: f64) -> u32 {
    (((max_secs + 3.0) * 50.0).ceil() as u32).clamp(384, 1500)
}

/// Transcreve cada ficheiro (os turnos de cada pessoa). Devolve o texto de cada um, pela ordem.
pub fn transcribe_many(files: &[std::path::PathBuf]) -> Result<Vec<String>, String> {
    transcribe_many_with(files, None)
}

/// Como `transcribe_many`, para turnos curtos (ao vivo): `max_secs` é o turno mais longo.
pub fn transcribe_short(files: &[std::path::PathBuf], max_secs: f64) -> Result<Vec<String>, String> {
    transcribe_many_with(files, Some(audio_ctx_for(max_secs)))
}

fn transcribe_many_with(files: &[std::path::PathBuf], audio_ctx: Option<u32>) -> Result<Vec<String>, String> {
    let (cli, model) = ensure()?;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    let mut out = Vec::with_capacity(files.len());
    for chunk in files.chunks(BATCH) {
        let r = quiet(Command::new(&cli).args(args_many(&model, chunk, &language(), threads, audio_ctx)))
            .output()
            .map_err(|e| format!("não consegui correr o whisper-cli: {e}"))?;
        if !r.status.success() {
            let err = String::from_utf8_lossy(&r.stderr);
            return Err(format!("o whisper falhou: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim()));
        }
        for f in chunk {
            let mut csv_path = f.clone().into_os_string();
            csv_path.push(".csv");
            let csv = std::fs::read_to_string(&csv_path).unwrap_or_default();
            let _ = std::fs::remove_file(&csv_path);
            out.push(parse_csv(&csv).into_iter().map(|l| l.text).collect::<Vec<_>>().join(" "));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_paths_names_and_arguments_keep_their_rules() {
        let small = model_asset("small").unwrap();
        assert_eq!(small.url, format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/{HF_COMMIT}/ggml-small.bin"));
        assert!(!small.url.contains("/main/"), "nunca o main, que pode mudar");
        assert!(model_asset("../../x").is_err() && model_asset("enorme").is_err(), "só modelos conhecidos");
        assert!(BIN.url.contains("/b5907/") && BIN.sha256.len() == 64);
        let a = args(Path::new("m.bin"), Path::new("r.wav"), Path::new("r"), "pt", 4);
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["-m", "m.bin", "-f", "r.wav", "-l", "pt", "-ocsv", "-of", "r", "-np", "-sns", "-mc", "0", "-t", "4"]);
        assert!(is_noise("(upbeat music)") && is_noise("[música]") && is_noise("♪ la la ♪") && is_noise(""));
        assert!(is_noise("Legendas pela comunidade Amara.org"), "frase inventada conhecida");
        assert!(!is_noise("Bom dia a todos, vamos começar a reunião."));
        let many = args_many(Path::new("m.bin"), &[PathBuf::from("t1.wav"), PathBuf::from("t2.wav")], "pt", 4, None);
        assert!(!many.iter().any(|a| a == "-ac"), "na transcrição completa a janela é a normal");
        let short = args_many(Path::new("m.bin"), &[PathBuf::from("t1.wav")], "pt", 4, Some(audio_ctx_for(8.0)));
        assert!(short.windows(2).any(|w| w[0] == "-ac" && w[1] == "550"), "8 s + 3 s de folga = 550");
        assert_eq!((audio_ctx_for(1.0), audio_ctx_for(40.0)), (384, 1500), "nunca abaixo de 384 nem acima de 30 s");
        let many: Vec<String> = many.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(many, ["-m", "m.bin", "-l", "pt", "-ocsv", "-np", "-sns", "-mc", "0", "-t", "4", "-f", "t1.wav", "-f", "t2.wav"]);
        let csv = "start,end,text\n0,3480,\" Bom dia, Pedro.\"\n3480,5000,\" Ele disse \"\"ok\"\".\"\n5000,5100,\"\"\n";
        assert_eq!(
            parse_csv(csv),
            vec![
                Line { start: 0.0, end: 3.48, text: "Bom dia, Pedro.".into() },
                Line { start: 3.48, end: 5.0, text: "Ele disse \"ok\".".into() },
            ]
        );

        // O whisper-cli é achado em subpastas (o zip traz "Release\").
        let d = std::env::temp_dir().join(format!("tpyo-mcp-whisper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Release")).unwrap();
        assert_eq!(find_cli(&d), None);
        std::fs::write(d.join("Release").join("whisper-cli.exe"), b"x").unwrap();
        assert_eq!(find_cli(&d), Some(d.join("Release").join("whisper-cli.exe")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
