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
mod protocol;
mod tools;
mod whisper;

use std::io::{BufRead, Write};

fn main() {
    let paths = tools::Paths::from_env();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = protocol::handle(&line, &paths) {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
}
