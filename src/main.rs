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
mod whisper;

use std::io::{BufRead, Write};

fn main() {
    let paths = tools::Paths::from_env();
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
