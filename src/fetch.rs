//! Downloads verificados (Whisper e separação de vozes).
//!
//! - `curl.exe` do Windows com `--ssl-revoke-best-effort`: nas redes de empresa o servidor de
//!   revogação dos certificados costuma estar bloqueado e o curl falhava com
//!   `CRYPT_E_NO_REVOCATION_CHECK` (visto no PC de um colega, 02/12/2026). Com a opção, um
//!   certificado revogado continua recusado; só se tolera o servidor de revogação calado.
//! - Cada ficheiro tem tamanho e SHA-256 fixos. Diferente: apaga-se e não se usa.
//! - Uma pasta instalada leva `verificado.txt` com a impressão do que foi instalado; sem ele (ou
//!   com outra), a pasta é apagada e instalada de novo (ex.: instalações da v0.3.0, sem verificação).

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const MARKER: &str = "verificado.txt";

/// Um ficheiro a baixar: endereço, tamanho e SHA-256 esperados.
#[derive(Clone, Copy, Debug)]
pub struct Asset {
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Argumentos do `curl.exe` (antes de `-o <destino> <url>`). Sem limite de tempo total (o modelo
/// grande tem 1,5 GB e numa rede lenta passava dos 30 min): só falha se a ligação cair de vez.
pub fn curl_args() -> [&'static str; 8] {
    ["-fsSL", "--ssl-revoke-best-effort", "--retry", "5", "--retry-delay", "10", "--connect-timeout", "60"]
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Confere tamanho e SHA-256. Se não bate, apaga o ficheiro.
pub fn verify(path: &Path, a: &Asset) -> Result<(), String> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ok = size == a.size && sha256_file(path).map(|h| h == a.sha256).unwrap_or(false);
    if ok {
        Ok(())
    } else {
        let _ = std::fs::remove_file(path);
        Err(format!("o ficheiro baixado não é o esperado (tamanho ou impressão diferentes); apaguei-o: {}", a.url))
    }
}

/// Baixa `a` para `dst` (por `.part`) e verifica. Só fica `dst` se estiver certo.
pub fn download(a: &Asset, dst: &Path) -> Result<(), String> {
    let part = dst.with_extension("part");
    // `-C -`: se ficou um .part de uma tentativa anterior, retoma a partir dele.
    let st = quiet(Command::new("curl.exe").args(curl_args()).args(["-C", "-", "-o"]).arg(&part).arg(a.url))
        .status()
        .map_err(|e| format!("não consegui correr o curl.exe: {e}"))?;
    if !st.success() {
        // O .part fica: a próxima tentativa continua daqui.
        return Err(format!(
            "o download falhou (código {} do curl). Se for uma rede de empresa, pode estar a bloquear o GitHub ou o Hugging Face: {}",
            st.code().unwrap_or(-1),
            a.url
        ));
    }
    verify(&part, a)?;
    std::fs::rename(&part, dst).map_err(|e| e.to_string())
}

/// A pasta foi instalada a partir destes ficheiros verificados?
pub fn is_verified(dir: &Path, assets: &[Asset]) -> bool {
    std::fs::read_to_string(dir.join(MARKER)).is_ok_and(|t| t.trim() == marker_text(assets))
}

pub fn mark_verified(dir: &Path, assets: &[Asset]) -> std::io::Result<()> {
    std::fs::write(dir.join(MARKER), marker_text(assets))
}

fn marker_text(assets: &[Asset]) -> String {
    assets.iter().map(|a| a.sha256).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_are_checked_by_size_and_fingerprint() {
        assert!(curl_args().contains(&"--ssl-revoke-best-effort"), "rede de empresa: CRYPT_E_NO_REVOCATION_CHECK");
        assert!(!curl_args().contains(&"--ssl-no-revoke"), "nunca desligar a verificação toda");
        assert!(!curl_args().contains(&"--max-time"), "sem limite total: o modelo grande demora mais de 30 min");
        let d = std::env::temp_dir().join(format!("tpyo-mcp-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a.bin");
        std::fs::write(&f, b"abc").unwrap();
        // SHA-256 de "abc".
        let good = Asset { url: "x", size: 3, sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" };
        assert_eq!(sha256_file(&f).unwrap(), good.sha256);
        assert!(verify(&f, &good).is_ok() && f.exists());
        let bad = Asset { sha256: "00", ..good };
        assert!(verify(&f, &bad).is_err());
        assert!(!f.exists(), "ficheiro errado é apagado");
        // A marca da pasta: sem ela, ou com outra, a pasta não conta como verificada.
        assert!(!is_verified(&d, &[good]));
        mark_verified(&d, &[good]).unwrap();
        assert!(is_verified(&d, &[good]));
        assert!(!is_verified(&d, &[bad]), "outra versão: instala de novo");
        let _ = std::fs::remove_dir_all(&d);
    }
}
