//! `tpyo-mcp`: servidor MCP (Model Context Protocol) por stdio.
//!
//! Lê um pedido JSON-RPC por linha no stdin e escreve uma resposta por linha no stdout.
//! Grava o áudio e transcreve sozinho, com quem disse cada frase (`generic.rs`, `audio.rs`,
//! `whisper.rs`, `diarize.rs`, `names.rs`, `label.rs`); as ferramentas de tela e de reunião ao
//! vivo falam com o Tpyo, se estiver instalado (`tools.rs`).
//! O stdout é só do protocolo; mensagens para pessoas vão para o stderr.

mod audio;
mod diarize;
mod fetch;
mod generic;
mod label;
mod live;
mod names;
mod names_bridge;
mod painel;
mod protocol;
mod tools;
mod voz;
mod whisper;

use std::io::{BufRead, Write};

fn main() {
    // Modo auxiliar: tira impressões de voz e sai (ver `voz.rs`).
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--impressao") {
        std::process::exit(voz::helper_main(&args[1..]));
    }
    let paths = tools::Paths::from_env();
    match args.first().map(String::as_str) {
        // Ver no terminal o texto ao vivo da gravação mais recente.
        Some("--ao-vivo") => std::process::exit(generic::follow_live(&paths)),
        // Teste sem som da transcrição ao vivo com separação de vozes.
        Some("--simular-ao-vivo") => std::process::exit(generic::simulate_live(&paths, &args[1..])),
        _ => {}
    }
    // As respostas podem chegar fora de ordem (cada uma leva o seu id): a escrita é uma só, com trinco.
    let out = std::sync::Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        // Só as chamadas de ferramentas correm em paralelo (podem demorar minutos). O resto, como
        // o `initialize`, responde logo e na ordem em que chegou.
        if line.contains("\"tools/call\"") {
            let (p, out) = (paths.clone(), out.clone());
            std::thread::spawn(move || write_reply(&out, protocol::handle(&line, &p)));
        } else {
            write_reply(&out, protocol::handle(&line, &paths));
        }
    }
}

fn write_reply(out: &std::sync::Arc<std::sync::Mutex<std::io::Stdout>>, reply: Option<String>) {
    if let Some(reply) = reply {
        if let Ok(mut o) = out.lock() {
            let _ = writeln!(o, "{reply}");
            let _ = o.flush();
        }
    }
}
