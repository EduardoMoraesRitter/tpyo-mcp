//! A parte do MCP: `initialize`, `tools/list`, `tools/call` e `ping`, em JSON-RPC 2.0.
//! Escrito à mão (só `serde_json`) para se ler de uma vez.

use crate::tools::{self, Paths};
use serde_json::{Value, json};

const PROTOCOL_VERSION: &str = "2025-06-18";

/// Trata uma linha. `None` para notificações (pedidos sem `id`), que não levam resposta.
pub fn handle(line: &str, paths: &Paths) -> Option<String> {
    // O Windows PowerShell 5.1 (e outros clientes no Windows) põe o BOM UTF-8 no início do
    // primeiro pedido; sem isto, o `initialize` dava "JSON inválido" (teste integral, 02/12/2026).
    let line = line.trim_start_matches('\u{feff}');
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => return Some(error(Value::Null, -32700, "JSON inválido").to_string()),
    };
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let id = id?;
    let reply = match method {
        "initialize" => ok(
            id,
            json!({
                "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "tpyo-mcp", "version": env!("CARGO_PKG_VERSION") },
                "instructions": format!("Grava o áudio de reuniões, transcreve no próprio PC com quem disse cada frase, e lê as transcrições. Só grave quando a pessoa pedir; as ferramentas de gravar exigem confirmar=true. {}", crate::generic::SUMMARY_HINT)
            }),
        ),
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({ "tools": tools::list() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match tools::call(name, &args, paths) {
                Some(Ok(text)) => ok(id, json!({ "content": [{ "type": "text", "text": text }], "isError": false })),
                Some(Err(text)) => ok(id, json!({ "content": [{ "type": "text", "text": text }], "isError": true })),
                None => error(id, -32602, &format!("ferramenta desconhecida: {name}")),
            }
        }
        _ => error(id, -32601, &format!("método desconhecido: {method}")),
    };
    Some(reply.to_string())
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Value {
        let p = Paths::for_test("protocolo");
        serde_json::from_str(&handle(line, &p).expect("resposta")).unwrap()
    }

    #[test]
    fn the_protocol_answers_each_method() {
        let r = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#);
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26", "devolve a versão do cliente");
        assert_eq!(r["result"]["serverInfo"]["name"], "tpyo-mcp");
        let r = ask("\u{feff}{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}");
        assert_eq!(r["id"], 9, "o BOM do PowerShell 5.1 no início não estraga o pedido");

        let r = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "estado",
                "gravar_tela",
                "parar_tela",
                "gravar_audio",
                "parar_audio",
                "abrir_painel_ao_vivo",
                "ler_ao_vivo",
                "registar_minha_voz",
                "nomear_voz",
                "esquecer_voz",
                "guardar_resumo",
                "transcrever",
                "listar_reunioes",
                "ler_transcricao",
                "ultimo_video",
                "iniciar_reuniao",
                "parar_reuniao",
                "transcricao_do_teams",
                "transcrever_arquivo"
            ]
        );

        let r = ask(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nao_existe"}}"#);
        assert_eq!(r["error"]["code"], -32602);
        let r = ask(r#"{"jsonrpc":"2.0","id":4,"method":"outra/coisa"}"#);
        assert_eq!(r["error"]["code"], -32601);
        let r = ask("isto não é json");
        assert_eq!(r["error"]["code"], -32700);
        assert_eq!(ask(r#"{"jsonrpc":"2.0","id":"x","method":"ping"}"#)["id"], "x");

        let p = Paths::for_test("notificacao");
        assert!(handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, &p).is_none(), "notificação sem resposta");
    }
}
