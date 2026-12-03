// Experimento: Sortformer (diarização) e Multitalker (texto por falante) via parakeet-rs.
// Uso:
//   sortformer-teste diar <wav> <diar.onnx> [offline|low|very-low|ultra]
//   sortformer-teste mt   <wav> <dir-multitalker-streaming> <diar.onnx> [normal|low|very-low|ultra]
//   sortformer-teste tdt  <wav> <dir-multitalker-tdt> <diar.onnx>
// Saída (stdout), uma linha por item, campos separados por tab:
//   SEG início fim falante | WORD falante início fim palavra | UTT falante início fim texto | TEMPO segundos
use parakeet_rs::sortformer::{DiarizationConfig, Sortformer, StreamingProfile};
use parakeet_rs::{ExecutionConfig, LatencyMode, MultitalkerASR, MultitalkerTDT};
use std::time::Instant;

fn ler(p: &str) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let mut r = hound::WavReader::open(p)?;
    let s = r.spec();
    if s.sample_rate != 16000 || s.channels != 1 {
        return Err("esperado WAV 16 kHz mono".into());
    }
    Ok(match s.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => r.samples::<i16>().map(|x| x.map(|x| x as f32 / 32768.0)).collect::<Result<_, _>>()?,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().collect();
    let modo = a.get(1).ok_or("modo em falta")?.as_str();
    let audio = ler(a.get(2).ok_or("wav em falta")?)?;
    let cfg = ExecutionConfig::new().with_environment(parakeet_rs::ort::init().build()?);
    let t0 = Instant::now();
    match modo {
        "diar" => {
            let mut d = Sortformer::with_config(a.get(3).ok_or("onnx")?, Some(cfg), DiarizationConfig::default())?;
            d.set_profile(match a.get(4).map(String::as_str).unwrap_or("offline") {
                "low" => StreamingProfile::low_latency(),
                "very-low" => StreamingProfile::very_low_latency(),
                "ultra" => StreamingProfile::ultra_low_latency(),
                _ => StreamingProfile::offline(),
            })?;
            eprintln!("modelo carregado em {:.1}s", t0.elapsed().as_secs_f32());
            let t1 = Instant::now();
            let segs = d.diarize(audio, 16000, 1)?;
            for s in &segs {
                println!("SEG\t{:.2}\t{:.2}\t{}", s.start as f64 / 16000.0, s.end as f64 / 16000.0, s.speaker_id);
            }
            println!("TEMPO\t{:.2}", t1.elapsed().as_secs_f32());
        }
        "mt" => {
            let mut m = MultitalkerASR::from_pretrained(a.get(3).ok_or("dir")?, a.get(4).ok_or("onnx")?, Some(cfg))?;
            m.set_max_speakers(4);
            m.set_latency_mode(match a.get(5).map(String::as_str).unwrap_or("normal") {
                "low" => LatencyMode::Low,
                "very-low" => LatencyMode::VeryLow,
                "ultra" => LatencyMode::Ultra,
                _ => LatencyMode::Normal,
            });
            eprintln!("modelo carregado em {:.1}s", t0.elapsed().as_secs_f32());
            let t1 = Instant::now();
            let n = m.chunk_audio_samples();
            for c in audio.chunks(n) {
                let mut v = c.to_vec();
                v.resize(n, 0.0);
                m.transcribe_chunk(&v)?;
            }
            for _ in 0..3 {
                m.transcribe_chunk(&vec![0.0f32; n])?;
            }
            for t in m.get_transcripts() {
                for w in &t.words {
                    println!("WORD\t{}\t{:.2}\t{:.2}\t{}", t.speaker_id, w.start_secs, w.end_secs, w.word);
                }
            }
            println!("TEMPO\t{:.2}", t1.elapsed().as_secs_f32());
        }
        "tdt" => {
            let mut m = MultitalkerTDT::from_pretrained(a.get(3).ok_or("dir")?, a.get(4).ok_or("onnx")?, Some(cfg))?;
            eprintln!("modelo carregado em {:.1}s", t0.elapsed().as_secs_f32());
            let t1 = Instant::now();
            for u in m.transcribe(&audio, 16000, 1)? {
                println!("UTT\t{}\t{:.2}\t{:.2}\t{}", u.speaker_id, u.start, u.end, u.text);
            }
            println!("TEMPO\t{:.2}", t1.elapsed().as_secs_f32());
        }
        _ => return Err("modo desconhecido".into()),
    }
    Ok(())
}
