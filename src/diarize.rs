//! Separar as vozes pelo timbre (diarização), com os mesmos modelos do Tpyo:
//! sherpa-onnx `sherpa-onnx-offline-speaker-diarization.exe` + segmentação pyannote 3.0 +
//! impressão de voz WeSpeaker ResNet34.
//!
//! Na primeira vez baixa tudo (~56 MB) para `%LOCALAPPDATA%\tpyo-mcp\diarization`. Se o Tpyo já
//! tiver os mesmos ficheiros em `%LOCALAPPDATA%\tpyo\diarization`, usa esses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUNTIME_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts.tar.bz2";
const SEGMENTATION_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2";
const EMBEDDING_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_en_voxceleb_resnet34.onnx";
/// Tamanhos esperados (do script do Tpyo): um download partido não passa.
const SIZES: [u64; 3] = [23_271_851, 6_958_444, 26_534_365];
const EXE: &str = "sherpa-onnx-offline-speaker-diarization.exe";
const EMBEDDING: &str = "wespeaker_en_voxceleb_resnet34.onnx";

/// Um trecho de fala: de `start` a `end` (segundos), da voz `speaker`.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub start: f64,
    pub end: f64,
    pub speaker: String,
}

fn local(sub: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(sub)
}

fn find(root: &Path, pred: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let rd = std::fs::read_dir(root).ok()?;
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            dirs.push(p);
        } else if pred(&p) {
            return Some(p);
        }
    }
    dirs.into_iter().find_map(|d| find(&d, pred))
}

fn named(n: &'static str) -> impl Fn(&Path) -> bool {
    move |p: &Path| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n))
}

/// (executável, segmentação, impressão de voz) numa pasta, se estiverem lá todos.
fn assets_in(root: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let exe = find(root, &named(EXE))?;
    let seg = find(root, &|p: &Path| {
        p.file_name().is_some_and(|f| f.eq_ignore_ascii_case("model.onnx"))
            && p.to_string_lossy().to_ascii_lowercase().contains("pyannote")
    })?;
    let emb = find(root, &named(EMBEDDING))?;
    Some((exe, seg, emb))
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn fetch(url: &str, dst: &Path, size: u64) -> Result<(), String> {
    let st = quiet(Command::new("curl.exe").args(["-fsSL", "--retry", "3", "-o"]).arg(dst).arg(url))
        .status()
        .map_err(|e| format!("não consegui correr o curl.exe: {e}"))?;
    let got = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
    if !st.success() || got != size {
        let _ = std::fs::remove_file(dst);
        return Err(format!("o download falhou ou veio incompleto ({got} de {size} bytes): {url}"));
    }
    Ok(())
}

/// Os três ficheiros, baixando-os na primeira vez.
pub fn ensure() -> Result<(PathBuf, PathBuf, PathBuf), String> {
    for root in [local(r"tpyo-mcp\diarization"), local(r"tpyo\diarization")] {
        if let Some(a) = assets_in(&root) {
            return Ok(a);
        }
    }
    let root = local(r"tpyo-mcp\diarization");
    std::fs::create_dir_all(root.join("models")).map_err(|e| e.to_string())?;
    eprintln!("tpyo-mcp: a baixar a separação de vozes (só na primeira vez, ~56 MB)");
    let rt = root.join("runtime.tar.bz2");
    let sg = root.join("segmentation.tar.bz2");
    let result = (|| {
        fetch(RUNTIME_URL, &rt, SIZES[0])?;
        fetch(SEGMENTATION_URL, &sg, SIZES[1])?;
        fetch(EMBEDDING_URL, &root.join("models").join(EMBEDDING), SIZES[2])?;
        for f in [&rt, &sg] {
            let ok = quiet(Command::new("tar.exe").arg("-xjf").arg(f).arg("-C").arg(&root)).status().is_ok_and(|s| s.success());
            if !ok {
                return Err("não consegui abrir um dos pacotes da separação de vozes".to_string());
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&rt);
    let _ = std::fs::remove_file(&sg);
    result?;
    assets_in(&root).ok_or_else(|| "a instalação da separação de vozes ficou incompleta".into())
}

/// Lê as linhas `início -- fim speaker_NN` do sherpa-onnx (o resto ignora-se).
pub fn parse_output(text: &str) -> Vec<Seg> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            let start = f.next()?.parse::<f64>().ok()?;
            let _sep = f.next()?;
            let end = f.next()?.parse::<f64>().ok()?;
            let speaker = f.next()?.to_string();
            (end > start).then_some(Seg { start, end, speaker })
        })
        .collect()
}

/// O sherpa-onnx não abre caminhos com acentos ("Reunião", "João"): devolve o nome curto do
/// Windows (8.3, só ASCII) quando o caminho tem caracteres fora do ASCII. Teste real de 02/12/2026.
pub fn ascii_path(p: &Path) -> PathBuf {
    if p.to_string_lossy().is_ascii() {
        return p.to_path_buf();
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut buf = vec![0u16; 1024];
        // SAFETY: entrada terminada em zero; o Windows escreve no buffer até ao tamanho dado.
        let n = unsafe { GetShortPathNameW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
        if n > 0 && n < buf.len() {
            let short = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
            if short.to_string_lossy().is_ascii() {
                return short;
            }
        }
    }
    p.to_path_buf()
}

/// Uma cópia do áudio num caminho só ASCII (`%PUBLIC%`, ou a pasta temporária), apagada no fim.
struct AsciiCopy(PathBuf);

impl AsciiCopy {
    fn of(wav: &Path) -> Result<AsciiCopy, String> {
        let name = format!("tpyo-mcp-vozes-{}-{}.wav", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
        let dirs = [std::env::var_os("PUBLIC").map(PathBuf::from), Some(std::env::temp_dir())];
        for d in dirs.into_iter().flatten() {
            let dst = ascii_path(&d).join(&name);
            if dst.to_string_lossy().is_ascii() && std::fs::copy(wav, &dst).is_ok() {
                return Ok(AsciiCopy(dst));
            }
        }
        Err("não achei uma pasta sem acentos para a separação de vozes".into())
    }
}

impl Drop for AsciiCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Separa as vozes de um `.wav` 16 kHz mono. Vazio se não houver fala.
pub fn run(wav: &Path) -> Result<Vec<Seg>, String> {
    let (exe, seg, emb) = ensure()?;
    let (seg, emb) = (ascii_path(&seg), ascii_path(&emb));
    let copy = AsciiCopy::of(wav)?;
    let wav = copy.0.as_path();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    let out = quiet(
        Command::new(&exe)
            .arg(format!("--segmentation.pyannote-model={}", seg.display()))
            .arg(format!("--segmentation.num-threads={threads}"))
            .arg(format!("--embedding.model={}", emb.display()))
            .arg(format!("--embedding.num-threads={threads}"))
            // Limiar 0,9 e número de pessoas automático: o que o Tpyo mediu como melhor.
            .args(["--clustering.num-clusters=-1", "--clustering.cluster-threshold=0.9"])
            .arg(wav)
            .current_dir(exe.parent().unwrap_or(Path::new("."))),
    )
    .output()
    .map_err(|e| format!("não consegui correr a separação de vozes: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("a separação de vozes falhou: {}", err.lines().last().unwrap_or("").trim()));
    }
    Ok(parse_output(&String::from_utf8_lossy(&out.stdout)))
}

/// Segundos de fala de cada voz.
pub fn talk_time(segs: &[Seg]) -> HashMap<String, f64> {
    let mut m = HashMap::new();
    for s in segs {
        *m.entry(s.speaker.clone()).or_insert(0.0) += s.end - s.start;
    }
    m
}

/// As vozes ordenadas por quem fala mais (empate: pelo identificador, para ser estável).
pub fn by_talk_time(segs: &[Seg]) -> Vec<String> {
    let mut v: Vec<(String, f64)> = talk_time(segs).into_iter().collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
    v.into_iter().map(|(s, _)| s).collect()
}

/// A voz que mais fala no intervalo `[from, to]` (segundos), se alguma fala lá.
pub fn voice_at(segs: &[Seg], from: f64, to: f64) -> Option<String> {
    let mut m: HashMap<&str, f64> = HashMap::new();
    for s in segs {
        let o = s.end.min(to) - s.start.max(from);
        if o > 0.0 {
            *m.entry(&s.speaker).or_insert(0.0) += o;
        }
    }
    m.into_iter().max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)).map(|(s, _)| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: f64, b: f64, s: &str) -> Seg {
        Seg { start: a, end: b, speaker: s.into() }
    }

    #[test]
    fn diarization_output_and_voice_lookup_keep_their_rules() {
        let out = "progresso 10%\n0.000 -- 3.500 speaker_00\n3.600 -- 9.000 speaker_01\nlixo\n5 -- 5 speaker_02\n10.0 -- 12.0 speaker_00\n";
        let segs = parse_output(out);
        assert_eq!(segs, vec![seg(0.0, 3.5, "speaker_00"), seg(3.6, 9.0, "speaker_01"), seg(10.0, 12.0, "speaker_00")]);
        assert_eq!(by_talk_time(&segs), vec!["speaker_00", "speaker_01"], "5,5 s contra 5,4 s");
        let cases = [((0.0, 1.0), Some("speaker_00")), ((3.0, 5.0), Some("speaker_01")), ((9.2, 9.8), None), ((8.5, 11.0), Some("speaker_00"))];
        for ((a, b), esperado) in cases {
            assert_eq!(voice_at(&segs, a, b).as_deref(), esperado, "caso: {a}–{b}");
        }
        assert!(RUNTIME_URL.contains("v1.13.8") && EMBEDDING_URL.ends_with(EMBEDDING));
    }

    #[test]
    fn paths_with_accents_reach_the_voice_separation_without_accents() {
        assert_eq!(ascii_path(Path::new(r"C:\a\b.wav")), PathBuf::from(r"C:\a\b.wav"), "já ASCII: igual");
        let d = std::env::temp_dir().join(format!("tpyo-mcp-acentos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("Reunião João.wav");
        std::fs::write(&f, b"RIFF").unwrap();
        let copy = AsciiCopy::of(&f).unwrap();
        let path = copy.0.clone();
        assert!(path.to_string_lossy().is_ascii(), "{}", path.display());
        assert_eq!(std::fs::read(&path).unwrap(), b"RIFF");
        drop(copy);
        assert!(!path.exists(), "a cópia apaga-se");
        let _ = std::fs::remove_dir_all(&d);
    }
}
