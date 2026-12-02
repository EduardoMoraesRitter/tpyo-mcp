//! As ferramentas que funcionam em qualquer PC com Windows, sem o Tpyo:
//! `gravar_audio`, `parar_audio` e `transcrever`.
//!
//! A gravação vive dentro deste processo (o servidor MCP fica aberto enquanto o agente o usa).
//! Os ficheiros vão para `Documentos\tpyo-mcp` (ou `TPYO_MCP_DIR`): `Reunião <data hora>.wav` e
//! o `.txt` da transcrição ao lado.

use crate::audio::Recording;
use crate::tools::Paths;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static CURRENT: Mutex<Option<Recording>> = Mutex::new(None);
static LAST_WAV: Mutex<Option<PathBuf>> = Mutex::new(None);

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

pub fn status() -> Value {
    match CURRENT.lock().ok().as_deref().and_then(|c| c.as_ref()) {
        Some(r) => json!({
            "ativo": true,
            "ha_segundos": r.started.elapsed().as_secs(),
            "fontes": r.sources.iter().map(|s| s.word()).collect::<Vec<_>>(),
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
    let rec = Recording::start(wav, with_mic)?;
    let fontes: Vec<&str> = rec.sources.iter().map(|s| s.word()).collect();
    let msg = format!(
        "A gravar o áudio ({}). Para parar e transcrever: parar_audio.{}",
        fontes.join(" + "),
        if with_mic && fontes.len() == 1 { " O microfone não abriu: só o som do computador." } else { "" }
    );
    *cur = Some(rec);
    Ok(msg)
}

pub fn stop(p: &Paths, args: &Value) -> Result<String, String> {
    let rec = CURRENT.lock().map_err(|_| "estado da gravação estragado".to_string())?.take();
    let Some(rec) = rec else {
        return Err("Não há gravação de áudio a correr.".into());
    };
    let wav = rec.wav.clone();
    let secs = rec.finish()?;
    if let Ok(mut last) = LAST_WAV.lock() {
        *last = Some(wav.clone());
    }
    let mut msg = format!("Gravação parada: {:.0} s, em {}.", secs, wav.display());
    if args.get("transcrever").and_then(Value::as_bool).unwrap_or(true) {
        match transcribe_path(p, &wav) {
            Ok(txt) => msg.push_str(&format!(" Transcrição: {txt} (use ler_transcricao).")),
            Err(e) => msg.push_str(&format!(" Não transcrevi: {e}. Pode tentar de novo com transcrever.")),
        }
    }
    Ok(msg)
}

/// Formatos que o `whisper-cli` lê sem o FFmpeg.
pub fn audio_ok(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["wav", "mp3", "flac", "ogg"].contains(&e.to_ascii_lowercase().as_str()))
}

pub fn transcribe(p: &Paths, args: &Value) -> Result<String, String> {
    let given = args.get("caminho").and_then(Value::as_str).map(|s| s.trim().trim_matches('"')).filter(|s| !s.is_empty());
    let path = match given {
        Some(s) => PathBuf::from(s),
        None => LAST_WAV
            .lock()
            .ok()
            .and_then(|l| l.clone())
            .ok_or("Não há gravação recente: indique o caminho do áudio.")?,
    };
    if !path.is_file() {
        return Err(format!("Não encontrei o ficheiro \"{}\".", path.display()));
    }
    if !audio_ok(&path) {
        return Err("O Whisper deste MCP lê .wav, .mp3, .flac e .ogg. Para vídeo (.mp4) use transcrever_arquivo, que precisa do Tpyo.".into());
    }
    let txt = transcribe_path(p, &path)?;
    Ok(format!("Transcrição: {txt} (use ler_transcricao)."))
}

/// Transcreve e grava o `.txt` em `Documentos\tpyo-mcp`. Devolve o nome do `.txt`.
fn transcribe_path(p: &Paths, audio: &Path) -> Result<String, String> {
    std::fs::create_dir_all(&p.own).map_err(|e| e.to_string())?;
    let stem = audio.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "audio".into());
    let txt = free_path(&p.own, &stem, "txt");
    let base = txt.with_extension("");
    crate::whisper::transcribe(audio, &base)?;
    Ok(txt.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_tools_validate_before_recording() {
        let p = Paths::for_test("generico");
        assert!(start(&p, &json!({})).unwrap_err().contains("confirmar=true"));
        assert!(stop(&p, &json!({})).unwrap_err().contains("Não há gravação"));
        assert!(transcribe(&p, &json!({"caminho": "C:\\nao\\existe.wav"})).unwrap_err().contains("Não encontrei"));
        let mp4 = p.own.join("v.mp4");
        std::fs::create_dir_all(&p.own).unwrap();
        std::fs::write(&mp4, b"x").unwrap();
        assert!(transcribe(&p, &json!({"caminho": mp4.to_string_lossy()})).unwrap_err().contains("transcrever_arquivo"));
        for (f, ok) in [("a.wav", true), ("a.MP3", true), ("a.flac", true), ("a.mp4", false), ("a", false)] {
            assert_eq!(audio_ok(Path::new(f)), ok, "caso: {f}");
        }
        std::fs::write(p.own.join("R.wav"), b"x").unwrap();
        assert_eq!(free_path(&p.own, "R", "wav"), p.own.join("R (2).wav"));
        assert_eq!(status()["ativo"], false);
    }
}
