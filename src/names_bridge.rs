//! Liga a linha do tempo de nomes (`names.rs`: quem a janela do Teams, Zoom ou Meet mostra a
//! falar) à gravação. Provisório: devolve `None` até o `names.rs` entrar.

use crate::label::NameSample;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread::JoinHandle;
use std::time::Instant;

pub fn watch(_started: Instant, _stop: Arc<AtomicBool>) -> Option<JoinHandle<Vec<NameSample>>> {
    None
}
