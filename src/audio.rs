//! Gravação de áudio própria (sem o Tpyo), pela API WASAPI do Windows.
//!
//! Duas fontes ao mesmo tempo, cada uma numa thread:
//! - **sistema**: o que o computador toca (loopback) = as vozes dos outros na reunião;
//! - **microfone** (opcional): a voz de quem usa o PC.
//!
//! Cada fonte é convertida para 16 kHz mono e escrita num ficheiro `.raw` (i16). No fim, as duas
//! juntam-se num `.wav` 16 kHz mono, o formato que o whisper.cpp lê.
//!
//! O loopback não entrega pacotes enquanto nada toca: o silêncio preenche-se pelo relógio,
//! para o som do sistema e o do microfone ficarem alinhados.

use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const RATE: u32 = 16_000;
/// Silêncio sem pacotes durante mais do que isto passa a zeros (200 ms).
const PAD_AFTER: u64 = RATE as u64 / 5;
/// Margem que fica por preencher, para os pacotes atrasados não passarem à frente (50 ms).
const PAD_SLACK: u64 = RATE as u64 / 20;

/// Converte um pacote intercalado (`channels` canais a `rate` Hz) para 16 kHz mono.
pub struct Downmix {
    channels: usize,
    step: f64,
    pos: f64,
    pending: Vec<f32>,
}

impl Downmix {
    pub fn new(rate: u32, channels: u16) -> Self {
        Downmix { channels: channels.max(1) as usize, step: rate.max(1) as f64 / RATE as f64, pos: 0.0, pending: Vec::new() }
    }

    pub fn push(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        self.pending
            .extend(interleaved.chunks_exact(self.channels).map(|f| f.iter().sum::<f32>() / self.channels as f32));
        let width = self.step.max(1.0);
        while self.pos + width <= self.pending.len() as f64 {
            let a = self.pos.floor() as usize;
            let b = ((self.pos + width).ceil() as usize).min(self.pending.len());
            let span = &self.pending[a..b.max(a + 1)];
            out.push(span.iter().sum::<f32>() / span.len() as f32);
            self.pos += self.step;
        }
        let used = (self.pos.floor() as usize).min(self.pending.len());
        self.pending.drain(..used);
        self.pos -= used as f64;
    }
}

/// Quantas amostras de silêncio acrescentar: o relógio diz `expected`, já se escreveram
/// `written`. Só preenche se o atraso passar de `PAD_AFTER`, e deixa `PAD_SLACK` de margem.
pub fn pad_needed(expected: u64, written: u64) -> u64 {
    if expected > written + PAD_AFTER { expected - written - PAD_SLACK } else { 0 }
}

fn to_i16(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32_767.0) as i16
}

/// Cabeçalho WAV de 44 bytes, 16 kHz mono, 16 bits, com `samples` amostras.
pub fn wav_header(samples: u32) -> [u8; 44] {
    let data = samples * 2;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&1u16.to_le_bytes());
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

/// Junta os `.raw` (i16, 16 kHz) num `.wav`: soma amostra a amostra, cortada a i16. Devolve as
/// amostras escritas. Não apaga os `.raw` (quem chama decide).
pub fn mix_to_wav(raws: &[PathBuf], wav: &Path) -> std::io::Result<u32> {
    let mut readers: Vec<std::io::BufReader<std::fs::File>> = raws
        .iter()
        .filter(|p| p.is_file())
        .map(|p| std::fs::File::open(p).map(std::io::BufReader::new))
        .collect::<std::io::Result<_>>()?;
    let mut out = BufWriter::new(std::fs::File::create(wav)?);
    out.write_all(&wav_header(0))?;
    let mut n: u32 = 0;
    let mut buf = [0u8; 2];
    loop {
        let mut sum: i32 = 0;
        let mut any = false;
        for r in readers.iter_mut() {
            if r.read_exact(&mut buf).is_ok() {
                sum += i16::from_le_bytes(buf) as i32;
                any = true;
            }
        }
        if !any {
            break;
        }
        out.write_all(&(sum.clamp(i16::MIN as i32, i16::MAX as i32) as i16).to_le_bytes())?;
        n += 1;
    }
    out.flush()?;
    drop(out);
    let mut f = std::fs::OpenOptions::new().write(true).open(wav)?;
    f.write_all(&wav_header(n))?;
    drop(readers);
    Ok(n)
}

/// Amostras por janela de volume: 100 ms.
pub const ENERGY_WINDOW: usize = RATE as usize / 10;

/// Copia um `.raw` para `.wav` e devolve o volume (RMS) de cada janela de 100 ms.
pub fn raw_to_wav(raw: &Path, wav: &Path) -> std::io::Result<Vec<f32>> {
    let bytes = std::fs::read(raw)?;
    let samples: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let mut out = BufWriter::new(std::fs::File::create(wav)?);
    out.write_all(&wav_header(samples.len() as u32))?;
    out.write_all(&bytes[..samples.len() * 2])?;
    out.flush()?;
    Ok(energy(&samples))
}

/// Volume (RMS, 0..1) de cada janela de 100 ms.
pub fn energy(samples: &[i16]) -> Vec<f32> {
    samples
        .chunks(ENERGY_WINDOW)
        .map(|c| ((c.iter().map(|&s| (s as f64 / 32_768.0).powi(2)).sum::<f64>() / c.len() as f64).sqrt()) as f32)
        .collect()
}

/// Volume médio entre `from` e `to` (segundos).
pub fn energy_between(e: &[f32], from: f64, to: f64) -> f32 {
    let a = ((from * 10.0).floor().max(0.0) as usize).min(e.len());
    let b = ((to * 10.0).ceil().max(0.0) as usize).clamp(a, e.len());
    if a == b { 0.0 } else { e[a..b].iter().sum::<f32>() / (b - a) as f32 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    System,
    Mic,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::System => "sistema",
            Source::Mic => "microfone",
        }
    }
}

/// Um canal gravado: o `.wav` só dele e o volume a cada 100 ms.
pub struct Channel {
    pub source: Source,
    pub wav: PathBuf,
    pub energy: Vec<f32>,
}

/// O resultado de uma gravação.
pub struct Finished {
    pub mix: PathBuf,
    pub channels: Vec<Channel>,
    pub secs: f64,
}

/// Uma gravação a correr.
pub struct Recording {
    pub wav: PathBuf,
    pub started: Instant,
    pub sources: Vec<Source>,
    stop: Arc<AtomicBool>,
    threads: Vec<(PathBuf, JoinHandle<Result<(), String>>)>,
}

impl Recording {
    /// Começa a gravar para `wav`. Espera até 3 s para cada fonte abrir; erro se o sistema falhar.
    pub fn start(wav: PathBuf, wanted: &[Source]) -> Result<Recording, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let mut threads = Vec::new();
        let mut sources = Vec::new();
        for &s in wanted {
            let raw = wav.with_extension(format!("{}.raw", s.word()));
            let (tx, rx) = std::sync::mpsc::channel();
            let (st, raw2) = (stop.clone(), raw.clone());
            let h = std::thread::Builder::new()
                .name(format!("tpyo-mcp-{}", s.word()))
                .spawn(move || capture(s, &raw2, started, &st, tx))
                .map_err(|e| e.to_string())?;
            match rx.recv_timeout(Duration::from_secs(3)) {
                Ok(Ok(())) => {
                    sources.push(s);
                    threads.push((raw, h));
                }
                Ok(Err(e)) if s == Source::Mic && wanted.len() > 1 => eprintln!("tpyo-mcp: sem microfone: {e}"),
                Ok(Err(e)) => {
                    stop.store(true, Ordering::SeqCst);
                    return Err(match s {
                        Source::System => format!("não consegui gravar o som do computador: {e}"),
                        Source::Mic => format!("não consegui gravar o microfone: {e}"),
                    });
                }
                Err(_) => eprintln!("tpyo-mcp: a fonte {} não respondeu", s.word()),
            }
        }
        if sources.is_empty() {
            return Err("nenhuma fonte de som abriu".into());
        }
        Ok(Recording { wav, started, sources, stop, threads })
    }

    /// Os `.raw` de cada canal, que crescem durante a gravação (para a transcrição ao vivo).
    pub fn raws(&self) -> Vec<(Source, PathBuf)> {
        self.sources.iter().copied().zip(self.threads.iter().map(|(raw, _)| raw.clone())).collect()
    }

    /// Para, junta as fontes no `.wav` (a mistura) e guarda também cada canal em separado
    /// (`<nome>.sistema.wav`, `<nome>.microfone.wav`), com o volume de cada um.
    pub fn finish(self) -> Result<Finished, String> {
        self.stop.store(true, Ordering::SeqCst);
        let mut raws = Vec::new();
        let mut channels = Vec::new();
        for ((raw, h), &s) in self.threads.into_iter().zip(self.sources.iter()) {
            if let Ok(Err(e)) = h.join() {
                eprintln!("tpyo-mcp: fonte parou com erro: {e}");
            }
            let wav = self.wav.with_extension(format!("{}.wav", s.word()));
            let e = raw_to_wav(&raw, &wav).map_err(|e| format!("não consegui gravar o canal {}: {e}", s.word()))?;
            channels.push(Channel { source: s, wav, energy: e });
            raws.push(raw);
        }
        let n = mix_to_wav(&raws, &self.wav).map_err(|e| format!("não consegui gravar o .wav: {e}"));
        for r in &raws {
            let _ = std::fs::remove_file(r);
        }
        let n = n?;
        Ok(Finished { mix: self.wav, channels, secs: n as f64 / RATE as f64 })
    }
}

/// Thread de uma fonte: abre o dispositivo, avisa por `ready` e escreve até `stop`.
fn capture(source: Source, raw: &Path, started: Instant, stop: &AtomicBool, ready: std::sync::mpsc::Sender<Result<(), String>>) -> Result<(), String> {
    let file = std::fs::File::create(raw).map_err(|e| e.to_string())?;
    let mut out = BufWriter::new(file);
    let mut written: u64 = 0;
    let write = |samples: &[f32], out: &mut BufWriter<std::fs::File>, written: &mut u64| -> Result<(), String> {
        for &s in samples {
            out.write_all(&to_i16(s).to_le_bytes()).map_err(|e| e.to_string())?;
        }
        *written += samples.len() as u64;
        Ok(())
    };
    let mut conn = match wasapi::Conn::open(source) {
        Ok(c) => {
            let _ = ready.send(Ok(()));
            c
        }
        Err(e) => {
            let _ = ready.send(Err(e.clone()));
            return Err(e);
        }
    };
    let mut buf = Vec::new();
    let mut raw_buf = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        buf.clear();
        conn.read(&mut buf, &mut raw_buf)?;
        write(&buf, &mut out, &mut written)?;
        let expected = (started.elapsed().as_secs_f64() * RATE as f64) as u64;
        let pad = pad_needed(expected, written);
        if pad > 0 {
            write(&vec![0.0; pad as usize], &mut out, &mut written)?;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    conn.close();
    out.flush().map_err(|e| e.to_string())
}

#[cfg(windows)]
mod wasapi {
    use super::{Downmix, RATE, Source};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};

    const PCM: u16 = 1;
    const FLOAT: u16 = 3;
    const EXTENSIBLE: u16 = 0xFFFE;

    #[derive(Clone, Copy)]
    enum Sample {
        F32,
        I16,
        I24,
        I32,
    }

    pub struct Conn {
        client: IAudioClient,
        capture: IAudioCaptureClient,
        /// `None` = o Windows já entrega 16 kHz mono f32.
        mix: Option<(Sample, usize, usize, Downmix)>,
    }

    impl Conn {
        pub fn open(source: Source) -> Result<Conn, String> {
            let label = source.word();
            let loopback = if source == Source::System { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
            // SAFETY: COM nesta thread (a da fonte), que nunca muda.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let en: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("{label}: {e}"))?;
                let flow = if source == Source::System { eRender } else { eCapture };
                let dev = en.GetDefaultAudioEndpoint(flow, eConsole).map_err(|_| {
                    if source == Source::Mic { "sem microfone".to_string() } else { "sem colunas nem auscultadores ativos".to_string() }
                })?;
                let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(|e| format!("{label}: {e}"))?;
                let fmt = WAVEFORMATEX {
                    wFormatTag: FLOAT,
                    nChannels: 1,
                    nSamplesPerSec: RATE,
                    nAvgBytesPerSec: RATE * 4,
                    nBlockAlign: 4,
                    wBitsPerSample: 32,
                    cbSize: 0,
                };
                let direct = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | loopback,
                    2_000_000,
                    0,
                    &fmt,
                    None,
                );
                let (client, mix) = match direct {
                    Ok(()) => (client, None),
                    Err(_) => {
                        // Há controladores que recusam a conversão: usa-se o formato de mistura.
                        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(|e| format!("{label}: {e}"))?;
                        let p = client.GetMixFormat().map_err(|e| format!("{label}: {e}"))?;
                        let f = std::ptr::read_unaligned(p);
                        let tag = if f.wFormatTag == EXTENSIBLE && f.cbSize >= 22 {
                            std::ptr::read_unaligned((p as *const u8).add(24) as *const u32) as u16
                        } else {
                            f.wFormatTag
                        };
                        let sample = match (tag, f.wBitsPerSample) {
                            (FLOAT, 32) => Some(Sample::F32),
                            (PCM, 16) => Some(Sample::I16),
                            (PCM, 24) => Some(Sample::I24),
                            (PCM, 32) => Some(Sample::I32),
                            _ => None,
                        };
                        let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, loopback, 2_000_000, 0, p, None);
                        let (ch, rate, block) = (f.nChannels.max(1), f.nSamplesPerSec, f.nBlockAlign as usize);
                        CoTaskMemFree(Some(p as *const _));
                        let sample = sample.ok_or(format!("{label}: formato de áudio não suportado"))?;
                        init.map_err(|e| format!("{label}: {e}"))?;
                        (client, Some((sample, ch as usize, block, Downmix::new(rate, ch))))
                    }
                };
                let capture: IAudioCaptureClient = client.GetService().map_err(|e| format!("{label}: {e}"))?;
                client.Start().map_err(|e| format!("{label}: {e}"))?;
                Ok(Conn { client, capture, mix })
            }
        }

        /// Lê os pacotes que houver para `out` (16 kHz mono).
        pub fn read(&mut self, out: &mut Vec<f32>, raw: &mut Vec<f32>) -> Result<(), String> {
            loop {
                // SAFETY: pacote seguinte; o buffer vale até ao ReleaseBuffer.
                let n = unsafe { self.capture.GetNextPacketSize() }.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Ok(());
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                unsafe { self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }.map_err(|e| e.to_string())?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                match self.mix.as_mut() {
                    None if silent => out.extend(std::iter::repeat_n(0.0, frames as usize)),
                    // SAFETY: formato pedido = f32 mono; `frames` amostras válidas.
                    None => out.extend_from_slice(unsafe { std::slice::from_raw_parts(data as *const f32, frames as usize) }),
                    Some((sample, ch, block, dm)) => {
                        raw.clear();
                        if silent {
                            raw.extend(std::iter::repeat_n(0.0, frames as usize * *ch));
                        } else {
                            // SAFETY: `frames` blocos de `block` bytes válidos até ao ReleaseBuffer.
                            let b = unsafe { std::slice::from_raw_parts(data as *const u8, frames as usize * *block) };
                            match sample {
                                Sample::F32 => raw.extend(b.chunks_exact(4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))),
                                Sample::I16 => raw.extend(b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32_768.0)),
                                Sample::I24 => raw.extend(
                                    b.chunks_exact(3).map(|x| (i32::from_le_bytes([0, x[0], x[1], x[2]]) >> 8) as f32 / 8_388_608.0),
                                ),
                                Sample::I32 => raw.extend(
                                    b.chunks_exact(4).map(|x| i32::from_le_bytes([x[0], x[1], x[2], x[3]]) as f32 / 2_147_483_648.0),
                                ),
                            }
                        }
                        dm.push(raw, out);
                    }
                }
                unsafe { self.capture.ReleaseBuffer(frames) }.map_err(|e| e.to_string())?;
            }
        }

        pub fn close(self) {
            // SAFETY: cliente iniciado em `open`, nesta thread.
            unsafe {
                let _ = self.client.Stop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_conversion_padding_and_mixing_keep_their_rules() {
        // 48 kHz estéreo -> 16 kHz mono: 3 amostras de entrada por 1 de saída, média dos canais.
        let mut dm = Downmix::new(48_000, 2);
        let mut out = Vec::new();
        let input: Vec<f32> = (0..48_000).flat_map(|_| [0.5, -0.5]).chain((0..48_000).flat_map(|_| [1.0, 1.0])).collect();
        dm.push(&input, &mut out);
        assert!((out.len() as i64 - 32_000).abs() <= 1, "2 s a 16 kHz: {}", out.len());
        assert!(out[100].abs() < 1e-6 && (out[20_000] - 1.0).abs() < 1e-6);

        // Silêncio pelo relógio: só depois de 200 ms de atraso, e deixando 50 ms de margem.
        let cases = [(16_000, 16_000, 0), (16_000, 13_000, 0), (16_000, 12_700, 16_000 - 12_700 - 800), (0, 0, 0)];
        for (expected, written, pad) in cases {
            assert_eq!(pad_needed(expected, written), pad, "caso: esperado {expected}, escrito {written}");
        }

        // Mistura: soma cortada a i16; a fonte mais longa continua sozinha; os .raw são apagados.
        let d = std::env::temp_dir().join(format!("tpyo-mcp-audio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let raw = |name: &str, v: &[i16]| {
            let p = d.join(name);
            std::fs::write(&p, v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
            p
        };
        let a = raw("a.raw", &[1000, 30_000, -30_000]);
        let b = raw("b.raw", &[2000, 10_000, -10_000, 7]);
        let wav = d.join("r.wav");
        assert_eq!(mix_to_wav(&[a.clone(), b.clone()], &wav).unwrap(), 4);
        let bytes = std::fs::read(&wav).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 8, "tamanho dos dados no cabeçalho");
        let s: Vec<i16> = bytes[44..].chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect();
        assert_eq!(s, vec![3000, 32_767, -32_768, 7]);
        assert!(a.exists() && b.exists(), "quem chama é que apaga os .raw");
        // Canal em separado: .wav e volume por janela de 100 ms.
        let loud: Vec<i16> = (0..ENERGY_WINDOW).map(|_| 16_384).chain((0..ENERGY_WINDOW).map(|_| 0)).collect();
        let r = raw("c.raw", &loud);
        let e = raw_to_wav(&r, &d.join("c.wav")).unwrap();
        assert_eq!(e.len(), 2);
        assert!((e[0] - 0.5).abs() < 1e-3 && e[1] == 0.0);
        assert!((energy_between(&e, 0.0, 0.1) - 0.5).abs() < 1e-3 && energy_between(&e, 0.1, 0.2) == 0.0);
        assert_eq!(energy_between(&e, 5.0, 6.0), 0.0, "fora do fim");
        let _ = std::fs::remove_dir_all(&d);
    }
}
