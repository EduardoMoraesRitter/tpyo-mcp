//! Liga a linha do tempo de nomes (`names.rs`: quem a janela do Teams, Zoom ou Meet mostra a
//! falar) à gravação, no formato de `label.rs` (segundos desde o início).

use crate::label::NameSample;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;
use std::time::Instant;

pub fn watch(started: Instant, stop: Arc<AtomicBool>) -> Option<JoinHandle<Vec<NameSample>>> {
    std::thread::Builder::new()
        .name("tpyo-mcp-nomes".into())
        .spawn(move || {
            let h = crate::names::watch(started, stop);
            h.join()
                .unwrap_or_default()
                .into_iter()
                .map(|s| NameSample { at: s.at_ms as f64 / 1000.0, names: s.names })
                .collect()
        })
        .ok()
}
