//! Liga a linha do tempo de nomes (`names.rs`: quem a janela do Teams, Zoom ou Meet mostra a
//! falar) à gravação, no formato de `label.rs` (segundos desde o início). As amostras vão também
//! para `shared` à medida que chegam, para a transcrição ao vivo.

use crate::label::NameSample;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

pub type Shared = Arc<Mutex<Vec<NameSample>>>;

fn convert(s: &crate::names::Sample) -> NameSample {
    NameSample { at: s.at_ms as f64 / 1000.0, names: s.names.clone() }
}

pub fn watch(started: Instant, stop: Arc<AtomicBool>, shared: Shared) -> Option<JoinHandle<Vec<NameSample>>> {
    std::thread::Builder::new()
        .name("tpyo-mcp-nomes".into())
        .spawn(move || {
            let sink = shared.clone();
            let on_sample = Box::new(move |s: &crate::names::Sample| {
                if let Ok(mut v) = sink.lock() {
                    v.push(convert(s));
                }
            });
            let h = crate::names::watch(started, stop, on_sample);
            h.join().unwrap_or_default().iter().map(convert).collect()
        })
        .ok()
}
