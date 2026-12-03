//! Transcrição ao vivo, sem o Tpyo (pedido de 02/12/2026: ver o texto durante a reunião).
//!
//! Uma thread lê os `.raw` de cada canal enquanto a gravação os escreve. Quando há ~15 s de
//! áudio novo, corta no ponto mais calado dos últimos segundos (para não partir palavras),
//! salta bocados sem voz (o Whisper inventa frases no silêncio), transcreve e acrescenta
//! `[mm:ss] Nome: texto` ao `<gravação>.ao-vivo.txt`.
//!
//! Quem fala (versão 0.7.0): cada bocado passa pelo separador de vozes (`voz.rs`), que dá os
//! turnos de cada voz com o mesmo número de um bocado para o outro. Na sala: o dono pelo nome e
//! "Sala – Pessoa N". Online: o nome que o Teams mostra nesse momento; a voz fica ligada a esse
//! nome daí em diante; sem nome, "Online – Pessoa N". Se o separador falhar ou a transcrição
//! estiver atrasada, a linha sai só com "Sala"/"Online". A versão certa continua a ser a
//! transcrição completa, depois de parar.

use crate::audio::{RATE, Source, wav_header};
use crate::label::{NameSample, clock, name_at};
use crate::names_bridge::Shared;
use crate::whisper::Line;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SR: usize = RATE as usize;
/// Áudio novo que dispara uma transcrição.
pub const MIN_CHUNK: usize = 15 * SR;
/// Nunca mais do que isto de uma vez.
pub const MAX_CHUNK: usize = 25 * SR;
/// Janela de procura do ponto calado: os últimos segundos do bocado.
const SEARCH: usize = 6 * SR;
/// Janela de medição do silêncio (0,3 s).
const QUIET_WIN: usize = SR * 3 / 10;
/// Volume mínimo (RMS, 0..1) de uma janela de 0,5 s para contar como voz. Antes era 0,01 fixo: um
/// microfone fraco (0,006) não passava e o texto ao vivo ficava vazio (teste de 02/12/2026).
const MIN_RMS: f64 = 0.0015;
/// Acima disto conta como voz, mesmo sem contraste com o ruído de fundo.
const LOUD_RMS: f64 = 0.05;
/// Aviso para quem usa o PC (microfone fraco). Lido pelo `estado`.
pub static WARNING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Trinco das escritas no ficheiro ao vivo: a thread acrescenta linhas e o `nomear_voz` reescreve
/// o ficheiro; sem o trinco, uma linha acrescentada a meio da troca perdia-se.
pub static FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// O aviso atual (ex.: microfone fraco), se houver.
pub fn warning() -> Option<String> {
    WARNING.lock().ok().and_then(|w| w.clone())
}

/// Transcreve um `.wav` 16 kHz mono e devolve as frases (tempos relativos ao início dele).
pub type Transcriber = Box<dyn Fn(&Path) -> Result<Vec<Line>, String> + Send>;

/// Um turno de uma voz num bocado (segundos desde o início do bocado). `voice` é o número da
/// voz na reunião; `label` é o nome dela só pelo timbre.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub voice: usize,
    pub label: String,
}

/// Separa as vozes de um bocado (`.wav` 16 kHz mono). `None` se não deu.
pub type Separator = Box<dyn FnMut(Source, &Path) -> Option<Vec<Turn>> + Send>;

/// Transcreve vários `.wav` (um por turno; o mais longo tem os segundos dados) e devolve o
/// texto de cada um, pela ordem.
pub type ManyTranscriber = Box<dyn Fn(&[PathBuf], f64) -> Result<Vec<String>, String> + Send>;

/// O que a fase ao vivo usa para transformar áudio em linhas.
pub struct Engines {
    /// O bocado inteiro (quando não há separação de vozes).
    pub one: Transcriber,
    /// Turno a turno (quando há): cada voz à parte, para o Whisper não saltar falas.
    pub many: ManyTranscriber,
    pub separator: Option<Separator>,
}

/// Junta turnos seguidos da mesma voz (pausa até 1 s) em turnos de até 30 s.
pub fn merge_turns(turns: &[Turn]) -> Vec<Turn> {
    let mut sorted: Vec<&Turn> = turns.iter().collect();
    sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out: Vec<Turn> = Vec::new();
    for t in sorted {
        match out.last_mut() {
            Some(l) if l.voice == t.voice && t.start - l.end <= 1.0 && t.end - l.start <= 30.0 => l.end = l.end.max(t.end),
            _ => out.push(t.clone()),
        }
    }
    out
}

/// Com mais atraso do que isto, salta a separação de vozes: o texto não pode ficar para trás.
const MAX_LAG: usize = 45 * SR;

/// Os nomes que o Teams já mostrou enquanto cada voz online falava (voz -> nome -> vezes).
pub type Bound = HashMap<usize, HashMap<String, u32>>;

/// Quem disse uma frase ao vivo. Online: o nome do Teams nesse momento manda, e fica ligado à
/// voz; sem nome no ecrã, vale o nome já ligado a essa voz; senão o do timbre.
pub fn live_who(source: Source, names: &[NameSample], from: f64, to: f64, turn: Option<&Turn>, bound: &mut Bound) -> String {
    match (source, turn) {
        (Source::Mic, Some(t)) => t.label.clone(),
        (Source::Mic, None) => "Sala".into(),
        (Source::System, turn) => match (name_at(names, from, to), turn) {
            (Some(n), Some(t)) => {
                *bound.entry(t.voice).or_default().entry(n.clone()).or_insert(0) += 1;
                n
            }
            (Some(n), None) => n,
            (None, Some(t)) => bound
                .get(&t.voice)
                .and_then(|m| m.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(n, _)| n.clone()))
                .unwrap_or_else(|| t.label.clone()),
            (None, None) => "Online".into(),
        },
    }
}

fn rms(s: &[i16]) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    (s.iter().map(|&x| (x as f64 / 32_768.0).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
}

/// Onde cortar o áudio novo `chunk` (amostras desde a última transcrição).
/// No fim da gravação (`last`), leva tudo o que houver (se tiver pelo menos 1 s).
/// Antes disso, só com 15 s ou mais, no ponto mais calado dos últimos 6 s (até 25 s).
pub fn choose_cut(chunk: &[i16], last: bool) -> Option<usize> {
    if last {
        return (chunk.len() >= SR).then_some(chunk.len().min(MAX_CHUNK));
    }
    if chunk.len() < MIN_CHUNK {
        return None;
    }
    let len = chunk.len().min(MAX_CHUNK);
    let from = len.saturating_sub(SEARCH).max(10 * SR);
    let mut best = (f64::MAX, len);
    let mut i = from;
    while i + QUIET_WIN <= len {
        let e = rms(&chunk[i..i + QUIET_WIN]);
        if e < best.0 {
            best = (e, i + QUIET_WIN / 2);
        }
        i += QUIET_WIN / 3;
    }
    Some(best.1)
}

/// Há voz em algum meio segundo do bocado?
pub fn has_voice(chunk: &[i16]) -> bool {
    let windows: Vec<f64> = chunk.chunks(SR / 2).map(rms).collect();
    if windows.is_empty() {
        return false;
    }
    let mut sorted = windows;
    sorted.sort_by(f64::total_cmp);
    // O ruído de fundo é o décimo percentil; a fala tem de se destacar dele, ou ser alta.
    let floor = sorted[sorted.len() / 10];
    let peak = sorted[sorted.len() - 1];
    peak > MIN_RMS && (peak > floor * 2.0 || peak > LOUD_RMS)
}

/// Uma linha do ficheiro ao vivo.
pub fn line_text(at: f64, who: &str, text: &str) -> String {
    format!("[{}] {who}: {}\n", clock(at), text.trim())
}

/// Lê amostras de `raw` a partir de `pos` (até `max`). O ficheiro está a ser escrito.
fn read_from(raw: &Path, pos: usize, max: usize) -> Vec<i16> {
    let Ok(mut f) = std::fs::File::open(raw) else { return Vec::new() };
    if f.seek(SeekFrom::Start(pos as u64 * 2)).is_err() {
        return Vec::new();
    }
    let mut b = Vec::new();
    let _ = f.take(max as u64 * 2).read_to_end(&mut b);
    b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect()
}

struct Channel {
    source: Source,
    raw: PathBuf,
    pos: usize,
    /// Volume máximo visto até agora (RMS por janela de 0,5 s).
    peak: f64,
    /// O aviso de microfone fraco já foi escrito?
    warned: bool,
    /// Nomes do Teams ligados a cada voz deste canal.
    bound: Bound,
}

/// A transcrição ao vivo a correr.
pub struct LiveTranscript {
    pub lines: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LiveTranscript {
    /// Começa. `prepare` corre primeiro na thread (ex.: baixar o Whisper na primeira vez).
    pub fn start(
        raws: Vec<(Source, PathBuf)>,
        file: PathBuf,
        names: Shared,
        prepare: Box<dyn FnOnce() -> Result<(), String> + Send>,
        mut engines: Engines,
    ) -> LiveTranscript {
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut w) = WARNING.lock() {
            *w = None;
        }
        let lines = Arc::new(AtomicUsize::new(0));
        let (st, ln, f) = (stop.clone(), lines.clone(), file.clone());
        let handle = std::thread::Builder::new()
            .name("tpyo-mcp-ao-vivo".into())
            .spawn(move || {
                let _ = std::fs::write(&f, "");
                if let Err(e) = prepare() {
                    let _ = std::fs::write(&f, format!("(Sem transcrição ao vivo: {e}. O áudio continua a ser gravado.)\n"));
                    return;
                }
                let tmp = std::env::temp_dir().join(format!("tpyo-mcp-ao-vivo-{}", std::process::id()));
                let _ = std::fs::create_dir_all(&tmp);
                let mut chans: Vec<Channel> =
                    raws.into_iter().map(|(source, raw)| Channel { source, raw, pos: 0, peak: 0.0, warned: false, bound: Bound::new() }).collect();
                loop {
                    let last = st.load(Ordering::SeqCst);
                    for c in chans.iter_mut() {
                        step(c, last, &tmp, &f, &names, &mut engines, &ln);
                    }
                    if last {
                        break;
                    }
                    let end = Instant::now() + Duration::from_secs(2);
                    while !st.load(Ordering::SeqCst) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                let _ = std::fs::remove_dir_all(&tmp);
            })
            .ok();
        LiveTranscript { lines, stop, handle }
    }

    /// Pede para parar (transcreve o último bocado) e espera até `wait`. Se não acabar a tempo
    /// (ex.: ainda a baixar o Whisper), segue sozinha e acaba depois.
    pub fn stop(mut self, wait: Duration) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let t0 = Instant::now();
            while !h.is_finished() && t0.elapsed() < wait {
                std::thread::sleep(Duration::from_millis(100));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

/// Uma volta num canal: se há áudio suficiente, transcreve um bocado e escreve as linhas.
fn step(
    c: &mut Channel,
    last: bool,
    tmp: &Path,
    out: &Path,
    names: &Shared,
    engines: &mut Engines,
    lines: &AtomicUsize,
) {
    // Ao parar pode haver mais do que um bocado por transcrever.
    loop {
        let chunk = read_from(&c.raw, c.pos, MAX_CHUNK);
        let Some(cut) = choose_cut(&chunk, last) else { return };
        let piece = &chunk[..cut.min(chunk.len())];
        let start = c.pos as f64 / SR as f64;
        c.pos += piece.len();
        // Volume: se o microfone não chega a 0,01 nos primeiros 45 s, avisa no ficheiro (uma vez).
        c.peak = c.peak.max(piece.chunks(SR / 2).map(rms).fold(0.0_f64, f64::max));
        if !c.warned && c.source == Source::Mic && c.pos >= 45 * SR && c.peak < 0.01 {
            c.warned = true;
            let msg = format!(
                "(Aviso: o microfone está muito fraco; o volume máximo até agora é {:.4}. Aproxime-se ou suba o volume de entrada, senão o texto da sala fica vazio.)",
                c.peak
            );
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(out) {
                let _ = f.write_all(format!("{msg}\n").as_bytes());
            }
            if let Ok(mut w) = WARNING.lock() {
                *w = Some(msg);
            }
        }
        if has_voice(piece) {
            let wav = tmp.join(format!("{}-{}.wav", c.source.word(), c.pos));
            let mut b = wav_header(piece.len() as u32).to_vec();
            b.extend(piece.iter().flat_map(|s| s.to_le_bytes()));
            if std::fs::write(&wav, b).is_ok() {
                let snapshot: Vec<NameSample> = names.lock().map(|v| v.clone()).unwrap_or_default();
                // Quem fala: só se a transcrição não estiver atrasada.
                let lag = std::fs::metadata(&c.raw).map(|m| (m.len() / 2) as usize).unwrap_or(0).saturating_sub(c.pos);
                let debug = std::env::var_os("TPYO_MCP_DEBUG_VOZES").is_some();
                let t0 = Instant::now();
                let turns = match &mut engines.separator {
                    Some(sep) if lag <= MAX_LAG => merge_turns(&sep(c.source, &wav).unwrap_or_default()),
                    _ => Vec::new(),
                };
                let t_sep = t0.elapsed();
                let mut text = String::new();
                // Com as vozes separadas: cada turno é transcrito à parte e leva o nome da sua voz.
                // Uma só voz no bocado (o caso comum): transcreve-se de uma vez, que é mais barato.
                let single = turns.first().filter(|f| turns.iter().all(|t| t.voice == f.voice)).cloned();
                let mut by_turn = false;
                if single.is_none() && !turns.is_empty() {
                    let mut files = Vec::new();
                    for (i, t) in turns.iter().enumerate() {
                        // 0,2 s de folga de cada lado, para não cortar a primeira e a última sílaba.
                        let a = ((t.start - 0.2).max(0.0) * SR as f64) as usize;
                        let b = (((t.end + 0.2) * SR as f64) as usize).min(piece.len());
                        let f = tmp.join(format!("{}-{}-t{i}.wav", c.source.word(), c.pos));
                        let part = if a < b { &piece[a..b] } else { &piece[0..0] };
                        let mut bytes = wav_header(part.len() as u32).to_vec();
                        bytes.extend(part.iter().flat_map(|s| s.to_le_bytes()));
                        let _ = std::fs::write(&f, bytes);
                        files.push(f);
                    }
                    let longest = turns.iter().map(|t| t.end - t.start + 0.4).fold(0.0_f64, f64::max);
                    if let Ok(texts) = (engines.many)(&files, longest) {
                        by_turn = true;
                        for (t, said) in turns.iter().zip(texts) {
                            // Sem as frases que o Whisper inventa em silêncio ou em música.
                            if said.trim().is_empty() || crate::whisper::is_noise(&said) {
                                continue;
                            }
                            let (a, b) = (start + t.start, start + t.end);
                            let who = live_who(c.source, &snapshot, a, b, Some(t), &mut c.bound);
                            text.push_str(&line_text(a, &who, &said));
                            lines.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    for f in files {
                        let _ = std::fs::remove_file(f);
                    }
                }
                // Sem separação (ou se ela falhou): o bocado inteiro, com "Sala"/"Online" ou o nome do Teams.
                if !by_turn {
                    if let Ok(found) = (engines.one)(&wav) {
                        for l in found.iter().filter(|l| !l.text.trim().is_empty() && !crate::whisper::is_noise(&l.text)) {
                            let (a, b) = (start + l.start, start + l.end);
                            let who = live_who(c.source, &snapshot, a, b, single.as_ref(), &mut c.bound);
                            text.push_str(&line_text(a, &who, &l.text));
                            lines.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }
                if debug {
                    // Só tempos e contagens (sem nomes nem texto).
                    eprintln!(
                        "tpyo-mcp: bocado de {:.1} s: separar {:.1} s, transcrever {:.1} s, {} turnos",
                        piece.len() as f64 / SR as f64,
                        t_sep.as_secs_f64(),
                        (t0.elapsed() - t_sep).as_secs_f64(),
                        turns.len()
                    );
                }
                if !text.is_empty() {
                    let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(out) {
                        let _ = f.write_all(text.as_bytes());
                    }
                }
                let _ = std::fs::remove_file(&wav);
            }
        }
        if !last {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn tone(secs: f64) -> Vec<i16> {
        (0..(secs * SR as f64) as usize).map(|i| ((i as f64 * 0.05).sin() * 8000.0) as i16).collect()
    }
    fn quiet(secs: f64) -> Vec<i16> {
        vec![0; (secs * SR as f64) as usize]
    }

    #[test]
    fn live_chunks_cut_in_silence_skip_silence_and_label_lines() {
        // Menos de 15 s: espera. No fim: leva o que houver (≥ 1 s).
        assert_eq!(choose_cut(&tone(10.0), false), None);
        assert_eq!(choose_cut(&tone(0.5), true), None);
        assert_eq!(choose_cut(&tone(3.0), true), Some(3 * SR));
        // 17 s com um silêncio entre 12,5 s e 13,5 s: corta lá dentro, não a meio da fala.
        let mut a = tone(12.5);
        a.extend(quiet(1.0));
        a.extend(tone(3.5));
        let cut = choose_cut(&a, false).unwrap() as f64 / SR as f64;
        assert!((12.5..=13.5).contains(&cut), "cortou aos {cut} s");
        // Mais de 25 s: nunca passa de 25 s.
        assert!(choose_cut(&tone(40.0), false).unwrap() <= MAX_CHUNK);
        assert!(has_voice(&tone(1.0)) && !has_voice(&quiet(5.0)));
        // Microfone fraco (0,006) com fala alternada: conta como voz. Zumbido constante (0,003): não.
        let weak: Vec<i16> = (0..4 * SR).map(|i| if (i / (SR / 2)) % 2 == 0 { (0.006 * 32767.0) as i16 } else { 0 }).collect();
        let hum: Vec<i16> = vec![(0.003 * 32767.0) as i16; 4 * SR];
        assert!(has_voice(&weak), "microfone fraco com fala");
        assert!(!has_voice(&hum), "zumbido constante não é fala");
        // Nomes ao vivo: online pelo Teams naquele momento; sala sempre "Sala".
        let names = vec![NameSample { at: 31.0, names: vec!["Ana".into()] }, NameSample { at: 31.8, names: vec!["Ana".into()] }];
        let mut bound = Bound::new();
        assert_eq!(live_who(Source::System, &names, 30.0, 33.0, None, &mut bound), "Ana");
        assert_eq!(live_who(Source::System, &names, 50.0, 53.0, None, &mut bound), "Online");
        assert_eq!(live_who(Source::Mic, &names, 30.0, 33.0, None, &mut bound), "Sala");
        // Com as vozes separadas: a sala pelo timbre; online, o nome do Teams fica ligado à voz.
        let t = |a: f64, b: f64, voice: usize, label: &str| Turn { start: a, end: b, voice, label: label.into() };
        let turns = vec![t(0.0, 4.0, 0, "Online – Pessoa 1"), t(4.0, 9.0, 1, "Online – Pessoa 2"), t(9.0, 10.0, 0, "Online – Pessoa 1")];
        assert_eq!(live_who(Source::Mic, &names, 0.0, 1.0, Some(&t(0.0, 1.0, 0, "Edu")), &mut bound), "Edu");
        assert_eq!(live_who(Source::System, &names, 50.0, 53.0, Some(&turns[1]), &mut bound), "Online – Pessoa 2", "sem nome ainda");
        assert_eq!(live_who(Source::System, &names, 30.0, 33.0, Some(&turns[1]), &mut bound), "Ana", "o Teams mostra a Ana");
        assert_eq!(live_who(Source::System, &names, 50.0, 53.0, Some(&turns[1]), &mut bound), "Ana", "a voz 2 ficou ligada à Ana");
        assert_eq!(live_who(Source::System, &names, 50.0, 53.0, Some(&turns[0]), &mut bound), "Online – Pessoa 1", "a outra voz não");
        assert_eq!(line_text(65.0, "Ana", " Bom dia. "), "[01:05] Ana: Bom dia.\n");
    }

    #[test]
    fn the_live_thread_writes_lines_while_the_raw_grows_and_finishes_on_stop() {
        let d = std::env::temp_dir().join(format!("tpyo-mcp-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let raw = d.join("r.sistema.raw");
        let bytes = |v: &[i16]| v.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
        // 16 s com fala, 1 s calado no meio: o primeiro bocado sai logo.
        let mut a = tone(12.0);
        a.extend(quiet(1.0));
        a.extend(tone(3.0));
        std::fs::write(&raw, bytes(&a)).unwrap();
        let out = d.join("r.ao-vivo.txt");
        let shared: Shared = Arc::new(Mutex::new(vec![NameSample { at: 2.0, names: vec!["Ana".into()] }, NameSample { at: 3.0, names: vec!["Ana".into()] }]));
        let calls = Arc::new(AtomicUsize::new(0));
        let c2 = calls.clone();
        // Transcritor falso: uma frase por bocado, do segundo 1 ao 4 dele.
        let fake: Transcriber = Box::new(move |_wav: &Path| {
            let n = c2.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(vec![Line { start: 1.0, end: 4.0, text: format!("frase {n}") }])
        });
        // Separador falso: só no segundo bocado, duas vozes (a 2 e a 1, por esta ordem no tempo).
        let seen = Arc::new(AtomicUsize::new(0));
        let s2 = seen.clone();
        let sep: Separator = Box::new(move |_src, _wav: &Path| {
            let t = |a: f64, b: f64, voice: usize| Turn { start: a, end: b, voice, label: format!("Online – Pessoa {}", voice + 1) };
            (s2.fetch_add(1, Ordering::SeqCst) == 1).then(|| vec![t(0.0, 1.5, 1), t(1.6, 2.4, 1), t(3.0, 5.0, 0)])
        });
        let many: ManyTranscriber = Box::new(|files: &[PathBuf], _secs| Ok(files.iter().enumerate().map(|(i, _)| format!("turno {i}")).collect()));
        let engines = Engines { one: fake, many, separator: Some(sep) };
        let live = LiveTranscript::start(vec![(Source::System, raw.clone())], out.clone(), shared, Box::new(|| Ok(())), engines);
        let t0 = Instant::now();
        while live.lines.load(Ordering::SeqCst) < 1 && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "[00:01] Ana: frase 1\n", "a primeira linha aparece durante a gravação");
        // Mais 4 s de fala e parar: o resto (menos de 15 s) é transcrito no fim.
        let mut f = std::fs::OpenOptions::new().append(true).open(&raw).unwrap();
        f.write_all(&bytes(&tone(4.0))).unwrap();
        drop(f);
        live.stop(Duration::from_secs(10));
        let text = std::fs::read_to_string(&out).unwrap();
        // O segundo bocado começa aos 12,5 s: dois turnos (os dois trechos da voz 2 juntam-se), cada um com a sua voz.
        let got: Vec<&str> = text.lines().skip(1).map(|l| l.split_once("] ").unwrap().1).collect();
        assert_eq!(got, vec!["Online – Pessoa 2: turno 0", "Online – Pessoa 1: turno 1"], "{text}");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "com turnos, o bocado inteiro não é transcrito outra vez");
        let _ = std::fs::remove_dir_all(&d);
    }
}
