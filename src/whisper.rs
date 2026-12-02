//! Transcrição local com o whisper.cpp (sem o Tpyo).
//!
//! Na primeira vez baixa, para `%LOCALAPPDATA%\tpyo-mcp\whisper`:
//! - o `whisper-bin-x64.zip` oficial (versão fixa, GitHub ggml-org/whisper.cpp), com o `whisper-cli.exe`;
//! - o modelo `ggml-<nome>.bin` (Hugging Face ggerganov/whisper.cpp). Por omissão o "small".
//!
//! Usa o `curl.exe` e o `tar.exe` que vêm com o Windows 10 e 11: nenhuma dependência a mais.
//! Variáveis: `TPYO_MCP_WHISPER_MODEL` (tiny, base, small, medium…), `TPYO_MCP_LANG` (auto, pt, en…).

use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Versão fixa: as "latest" do whisper.cpp às vezes não trazem os executáveis.
pub const BIN_URL: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";

pub fn model_name() -> String {
    std::env::var("TPYO_MCP_WHISPER_MODEL")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.'))
        .unwrap_or_else(|| "small".into())
}

pub fn model_url(name: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{name}.bin")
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

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Baixa `url` para `dst` (por `.part`; só renomeia se o `curl` acabar bem).
fn download(url: &str, dst: &Path) -> Result<(), String> {
    let part = dst.with_extension("part");
    let st = quiet(Command::new("curl.exe").args(["-fsSL", "--retry", "3", "-o"]).arg(&part).arg(url))
        .status()
        .map_err(|e| format!("não consegui correr o curl.exe: {e}"))?;
    if !st.success() {
        let _ = std::fs::remove_file(&part);
        return Err(format!("o download falhou: {url}"));
    }
    std::fs::rename(&part, dst).map_err(|e| e.to_string())
}

/// O `whisper-cli.exe` e o modelo, baixando o que faltar. Devolve (cli, modelo).
pub fn ensure() -> Result<(PathBuf, PathBuf), String> {
    let d = dir();
    std::fs::create_dir_all(&d).map_err(|e| format!("não consegui criar {}: {e}", d.display()))?;
    let cli = match find_cli(&d) {
        Some(c) => c,
        None => {
            eprintln!("tpyo-mcp: a baixar o whisper.cpp (só na primeira vez)");
            let zip = d.join("whisper-bin-x64.zip");
            download(BIN_URL, &zip)?;
            let st = quiet(Command::new("tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&d)).status().map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&zip);
            if !st.success() {
                return Err("não consegui abrir o zip do whisper.cpp".into());
            }
            find_cli(&d).ok_or("o zip do whisper.cpp não tinha o whisper-cli.exe")?
        }
    };
    let name = model_name();
    let model = d.join(format!("ggml-{name}.bin"));
    if !model.is_file() {
        eprintln!("tpyo-mcp: a baixar o modelo {name} do Whisper (só na primeira vez)");
        download(&model_url(&name), &model)?;
    }
    Ok((cli, model))
}

/// Os argumentos do `whisper-cli` para transcrever `audio` e gravar `<saida>.txt`.
pub fn args(model: &Path, audio: &Path, out_base: &Path, lang: &str, threads: usize) -> Vec<std::ffi::OsString> {
    let mut v: Vec<std::ffi::OsString> = vec!["-m".into(), model.into(), "-f".into(), audio.into(), "-l".into(), lang.into()];
    v.extend(["-ocsv".into(), "-of".into(), out_base.into(), "-np".into(), "-t".into(), threads.to_string().into()]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_paths_names_and_arguments_keep_their_rules() {
        assert_eq!(model_url("small"), "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin");
        assert!(BIN_URL.starts_with("https://github.com/ggml-org/whisper.cpp/releases/download/"));
        let a = args(Path::new("m.bin"), Path::new("r.wav"), Path::new("r"), "pt", 4);
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["-m", "m.bin", "-f", "r.wav", "-l", "pt", "-ocsv", "-of", "r", "-np", "-t", "4"]);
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
