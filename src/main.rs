//! `tpyo-mcp`: servidor MCP (Model Context Protocol) por stdio.
//!
//! Lê um pedido JSON-RPC por linha no stdin e escreve uma resposta por linha no stdout.
//! Não grava nada sozinho: fala com o Tpyo instalado (ver `tools.rs`).
//! O stdout é só do protocolo; mensagens para pessoas vão para o stderr.

mod protocol;
mod tools;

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
