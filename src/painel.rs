//! Painel ao vivo: uma página no navegador que mostra a transcrição enquanto a reunião decorre.
//!
//! Um servidor pequeno, só em 127.0.0.1 (não sai do PC), que serve duas coisas: a página e o
//! texto do ficheiro ao vivo da gravação atual (ou da última). Não aceita caminhos nos pedidos:
//! o ficheiro é o que o programa definiu, nunca o que o pedido pede.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// O ficheiro ao vivo que o painel mostra.
static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// A porta do servidor (só se abre uma vez por processo).
static PORT: OnceLock<u16> = OnceLock::new();

const PAGE: &str = r##"<!doctype html>
<html lang="pt-BR"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Transcrição ao vivo</title>
<style>
:root{color-scheme:light dark}
body{margin:0;font:16px/1.55 system-ui,"Segoe UI",sans-serif;background:#f6f6f4;color:#1d1d1b}
header{position:sticky;top:0;display:flex;justify-content:space-between;gap:16px;padding:12px 20px;background:inherit;border-bottom:1px solid #0002}
#estado{font-size:14px;opacity:.7}
main{padding:16px 20px;white-space:pre-wrap;overflow-wrap:anywhere}
@media (prefers-color-scheme:dark){body{background:#1b1b1a;color:#ececea}}
</style></head>
<body>
<header><strong>Transcrição ao vivo</strong><span id="estado">a ligar…</span></header>
<main id="texto">A aguardar…</main>
<script>
const t=document.getElementById('texto'), e=document.getElementById('estado');
let ultimo=null;
async function puxa(){
  try{
    const r=await fetch('/texto',{cache:'no-store'});
    const s=await r.text();
    if(s!==ultimo){
      const perto=(innerHeight+scrollY)>=document.body.scrollHeight-80;
      t.textContent=s||'A aguardar a primeira fala…';
      ultimo=s;
      if(perto) scrollTo(0,document.body.scrollHeight);
    }
    e.textContent='atualizado às '+new Date().toLocaleTimeString('pt-BR');
  }catch(err){ e.textContent='sem ligação ao tpyo-mcp (feche e reabra o painel)'; }
}
puxa(); setInterval(puxa,2000);
</script>
</body></html>
"##;

/// Diz ao painel qual é o ficheiro ao vivo a mostrar.
pub fn set_file(f: PathBuf) {
    if let Ok(mut g) = FILE.lock() {
        *g = Some(f);
    }
}

/// Arranca o servidor (uma vez) e devolve a porta. Só escuta em 127.0.0.1.
pub fn start_server() -> Result<u16, String> {
    if let Some(p) = PORT.get() {
        return Ok(*p);
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("não consegui abrir o painel: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    std::thread::Builder::new()
        .name("tpyo-mcp-painel".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || handle(stream));
            }
        })
        .map_err(|e| e.to_string())?;
    let _ = PORT.set(port);
    Ok(port)
}

/// Arranca o servidor e abre a página no navegador do PC. Devolve o endereço.
pub fn open(f: PathBuf) -> Result<String, String> {
    set_file(f);
    let port = start_server()?;
    let url = format!("http://127.0.0.1:{port}/");
    // O Explorador abre o endereço no navegador por omissão; não precisa de consola.
    let _ = std::process::Command::new("explorer.exe").arg(&url).spawn();
    Ok(url)
}

/// O texto atual do ficheiro ao vivo (vazio se ainda não há).
fn texto() -> String {
    let file = FILE.lock().ok().and_then(|g| g.clone());
    let Some(file) = file else { return String::new() };
    let mut text = std::fs::read_to_string(&file).unwrap_or_default();
    // O resumo da reunião (`guardar_resumo`), se já existir: "X.ao-vivo.txt" -> "X.resumo.md".
    if let Ok(summary) = std::fs::read_to_string(file.with_extension("").with_extension("resumo.md")) {
        text.push_str(&format!("\n──────── Resumo ────────\n{summary}"));
    }
    text
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let Ok(clone) = stream.try_clone() else { return };
    let mut line = String::new();
    let mut reader = BufReader::new(clone);
    if reader.read_line(&mut line).is_err() {
        return;
    }
    // Lê os cabeçalhos até à linha vazia (no máximo 100): fechar a ligação com dados por ler
    // faz o Windows cortá-la, e o navegador fica sem a resposta.
    for _ in 0..100 {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
            break;
        }
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    // Sem o query string (?x=1): o caminho é só para escolher o que servir.
    let path = parts.next().unwrap_or("").split('?').next().unwrap_or("");
    let text = "text/plain; charset=utf-8";
    let (status, ctype, body) = if method != "GET" {
        ("405 Method Not Allowed", text, "só GET".to_string())
    } else {
        match path {
            "/" => ("200 OK", "text/html; charset=utf-8", PAGE.to_string()),
            "/texto" => ("200 OK", text, texto()),
            _ => ("404 Not Found", text, "não encontrado".to_string()),
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
    // Fecho ordenado: primeiro a escrita, depois espera que o outro lado feche.
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = std::io::Read::read(&mut stream, &mut [0u8; 64]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(port: u16, request: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        // Um corte da ligação depois da resposta não conta: vale o que chegou.
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn the_panel_serves_only_the_page_and_the_live_text() {
        let port = start_server().unwrap();
        let f = std::env::temp_dir().join(format!("tpyo-painel-{}.ao-vivo.txt", std::process::id()));
        std::fs::write(&f, "[00:01] Ana: olá\n").unwrap();
        set_file(f.clone());
        let page = get(port, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("fetch('/texto'"), "a página");
        let txt = get(port, "GET /texto?x=1 HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(txt.starts_with("HTTP/1.1 200") && txt.contains("[00:01] Ana: olá"), "o texto ao vivo");
        std::fs::write(f.with_extension("").with_extension("resumo.md"), "# Decisões\n").unwrap();
        let txt = get(port, "GET /texto HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(txt.contains("[00:01] Ana: olá") && txt.contains("Resumo") && txt.contains("# Decisões"), "o resumo aparece por baixo: {txt}");
        let _ = std::fs::remove_file(f.with_extension("").with_extension("resumo.md"));
        assert!(get(port, "GET /../segredo HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"), "sem caminhos");
        assert!(get(port, "GET /caminho?f=C:\\x HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"), "sem parâmetros de ficheiro");
        assert!(get(port, "POST /texto HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405"), "só leitura");
        let _ = std::fs::remove_file(&f);
    }
}
