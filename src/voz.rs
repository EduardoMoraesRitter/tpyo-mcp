//! Impressão digital de voz (para separar as vozes em tempo real).
//!
//! Usa a biblioteca `sherpa-onnx-c-api.dll`, que vem no pacote da separação de vozes, com o
//! modelo WeSpeaker. A biblioteca corre num **processo auxiliar** (`tpyo-mcp.exe --impressao …`):
//! se ela falhar, a gravação e o servidor não caem.
//!
//! A parte pura (`Gallery`) decide se uma impressão é de uma voz já conhecida ou de uma nova.

use crate::audio::Source;
use crate::live::Turn;
use std::path::{Path, PathBuf};

/// Semelhança (cosseno) acima da qual duas impressões são a mesma pessoa. `TPYO_MCP_LIMIAR_IMPRESSAO`
/// muda-o (0,1 a 0,95). Histórico:
/// - 0,7 (03/12/2026, vozes sintéticas): a mesma voz dava 0,81 a 0,97; vozes diferentes, até 0,51
///   contra a média de uma voz (0,63 entre trechos soltos).
/// - 0,55 (03/12/2026, depois do primeiro teste numa reunião real, noutro PC): com 0,7 a mesma
///   pessoa virava várias; com 0,5 ficou melhor. Vozes reais variam mais do que as sintéticas.
///   0,55 fica acima do máximo medido entre vozes diferentes (0,51).
pub const SAME_VOICE: f32 = 0.55;

pub fn same_voice_threshold() -> f32 {
    std::env::var("TPYO_MCP_LIMIAR_IMPRESSAO")
        .ok()
        .and_then(|s| s.trim().replace(',', ".").parse::<f32>().ok())
        .filter(|t| (0.1..=0.95).contains(t))
        .unwrap_or(SAME_VOICE)
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let (na, nb) = (a.iter().map(|x| x * x).sum::<f32>().sqrt(), b.iter().map(|x| x * x).sum::<f32>().sqrt());
    if na == 0.0 || nb == 0.0 { 0.0 } else { dot / (na * nb) }
}

/// Uma voz com nome, guardada entre reuniões (`vozes.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub name: String,
    pub print: Vec<f32>,
}

/// O ficheiro das vozes com nome, na pasta das gravações.
pub fn known_path(dir: &Path) -> PathBuf {
    dir.join("vozes.json")
}

pub fn parse_known(text: &str) -> Vec<Known> {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    v.get("vozes")
        .and_then(|x| x.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|k| {
                    let name = k.get("nome")?.as_str()?.trim().to_string();
                    let print: Vec<f32> = k.get("impressao")?.as_array()?.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
                    (!name.is_empty() && print.len() >= 16).then_some(Known { name, print })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn load_known(dir: &Path) -> Vec<Known> {
    std::fs::read_to_string(known_path(dir)).map(|t| parse_known(&t)).unwrap_or_default()
}

pub fn save_known(dir: &Path, list: &[Known]) -> std::io::Result<()> {
    let vozes: Vec<serde_json::Value> = list.iter().map(|k| serde_json::json!({ "nome": k.name, "impressao": k.print })).collect();
    std::fs::write(known_path(dir), serde_json::json!({ "vozes": vozes }).to_string())
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Guarda (ou substitui) a voz com este nome. Se a impressão nova é da mesma voz que a
/// guardada, fica a média das duas (mais segura); se não, a nova substitui.
pub fn upsert_known(list: &mut Vec<Known>, name: &str, print: Vec<f32>, threshold: f32) {
    match list.iter_mut().find(|k| same_name(&k.name, name)) {
        Some(k) if cosine(&k.print, &print) >= threshold => {
            for (x, y) in k.print.iter_mut().zip(&print) {
                *x = (*x + y) / 2.0;
            }
        }
        Some(k) => k.print = print,
        None => list.push(Known { name: name.trim().to_string(), print }),
    }
}

/// O nome da voz guardada mais parecida com esta impressão, se passar o limiar.
pub fn best_known<'a>(list: &'a [Known], e: &[f32], threshold: f32) -> Option<&'a str> {
    list.iter().map(|k| (cosine(&k.print, e), k)).filter(|(s, _)| *s >= threshold).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k)| k.name.as_str())
}

struct Voice {
    /// A média das impressões desta voz.
    center: Vec<f32>,
    count: f32,
    name: Option<String>,
}

/// As vozes já ouvidas num canal: cada uma com a média das suas impressões e, se for
/// conhecida, o nome.
#[derive(Default)]
pub struct Gallery {
    voices: Vec<Voice>,
}

/// Máximo de vozes por canal: acima disto, uma voz nova fica com a mais parecida.
const MAX_VOICES: usize = 24;
/// Só um trecho com pelo menos estes segundos de fala cria uma voz nova: a impressão de um
/// trecho curto é pouco segura, e criaria pessoas que não existem.
pub const NEW_VOICE_SECS: f64 = 2.5;

impl Gallery {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.voices.len()
    }

    /// Junta as vozes com nome: uma voz já ouvida e ainda sem nome que seja a mesma ganha o
    /// nome; uma voz com esse nome é atualizada; senão entra como voz nova.
    pub fn sync_known(&mut self, known: &[Known], threshold: f32) {
        for k in known {
            if let Some(v) = self.voices.iter_mut().find(|v| v.name.as_deref().is_some_and(|n| same_name(n, &k.name))) {
                v.center = k.print.clone();
                continue;
            }
            let best = self
                .voices
                .iter_mut()
                .filter(|v| v.name.is_none())
                .map(|v| (cosine(&v.center, &k.print), v))
                .filter(|(s, _)| *s >= threshold)
                .max_by(|a, b| a.0.total_cmp(&b.0));
            match best {
                Some((_, v)) => v.name = Some(k.name.clone()),
                None => self.voices.push(Voice { center: k.print.clone(), count: 1.0, name: Some(k.name.clone()) }),
            }
        }
    }

    /// O nome da voz `i`: o guardado, ou `None` com o número dela entre as vozes sem nome
    /// (1, 2, 3…, pela ordem em que apareceram).
    pub fn who(&self, i: usize) -> Result<&str, usize> {
        match self.voices.get(i).and_then(|v| v.name.as_deref()) {
            Some(n) => Ok(n),
            None => Err(self.voices.iter().take(i + 1).filter(|v| v.name.is_none()).count().max(1)),
        }
    }

    fn similarities(&self, e: &[f32]) -> Vec<f32> {
        self.voices.iter().map(|v| cosine(&v.center, e)).collect()
    }

    /// O número da voz desta impressão: uma já conhecida (a mais parecida, se passar o limiar)
    /// ou uma nova. A média da voz conhecida é atualizada. Com `can_create` falso (trecho
    /// curto), nunca cria: fica com a mais parecida, se houver alguma.
    pub fn assign(&mut self, e: &[f32], threshold: f32, can_create: bool) -> usize {
        let best = self.similarities(e).into_iter().enumerate().max_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((i, sim)) if sim >= threshold || !can_create || self.voices.len() >= MAX_VOICES => {
                let v = &mut self.voices[i];
                // A impressão de uma voz com nome (guardada de propósito) não se mexe.
                if sim >= threshold && v.name.is_none() {
                    for (x, y) in v.center.iter_mut().zip(e) {
                        *x = (*x * v.count + y) / (v.count + 1.0);
                    }
                    v.count += 1.0;
                }
                i
            }
            _ => {
                self.voices.push(Voice { center: e.to_vec(), count: 1.0, name: None });
                self.voices.len() - 1
            }
        }
    }
}

/// A impressão de voz de cada conjunto de trechos (`ranges`, em segundos) de um áudio 16 kHz.
/// `None` onde há menos de `NEW_VOICE_SECS` de fala, ou se não deu.
pub fn prints_of(audio: &[i16], groups: &[Vec<(f64, f64)>]) -> Vec<Option<Vec<f32>>> {
    let none = || vec![None; groups.len()];
    let Ok((dll, model)) = crate::diarize::c_api() else { return none() };
    let tmp = crate::diarize::ascii_path(&std::env::temp_dir()).join(format!(
        "tpyo-mcp-impressoes-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    ));
    if std::fs::create_dir_all(&tmp).is_err() {
        return none();
    }
    let mut files = Vec::new();
    for (i, ranges) in groups.iter().enumerate() {
        let mut own: Vec<i16> = Vec::new();
        for &(a, b) in ranges {
            let (a, b) = ((a.max(0.0) * 16_000.0) as usize, ((b.max(0.0) * 16_000.0) as usize).min(audio.len()));
            // No máximo 60 s por voz: chega para a impressão.
            if a < b && own.len() < 60 * 16_000 {
                own.extend_from_slice(&audio[a..b]);
            }
        }
        if (own.len() as f64) < NEW_VOICE_SECS * 16_000.0 {
            own.clear();
        }
        let f = tmp.join(format!("g{i}.wav"));
        let mut bytes = crate::audio::wav_header(own.len() as u32).to_vec();
        bytes.extend(own.iter().flat_map(|x| x.to_le_bytes()));
        let _ = std::fs::write(&f, bytes);
        files.push(f);
    }
    let out = embed(&dll, &model, &files).unwrap_or_else(|_| none());
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

/// As amostras de um `.wav` PCM de 16 bits: procura o bloco `data` (o cabeçalho nem sempre tem
/// 44 bytes: os `.wav` da voz sintética do Windows têm 46).
pub fn wav_samples(bytes: &[u8]) -> Option<Vec<i16>> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let size = u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        let body = i + 8;
        if &bytes[i..i + 4] == b"data" {
            let end = body.saturating_add(size).min(bytes.len());
            return Some(bytes[body..end].chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect());
        }
        i = body.saturating_add(size + (size & 1));
    }
    None
}

/// As vozes de uma gravação a decorrer: uma galeria por canal. Dá a cada bocado os turnos de
/// cada voz, com o mesmo número de um bocado para o outro.
pub struct LiveVoices {
    room: Gallery,
    online: Gallery,
    /// A pasta das gravações (onde está o `vozes.json`).
    dir: PathBuf,
    /// A amostra da voz do dono, ainda por ler (só na primeira vez).
    owner_sample: Option<PathBuf>,
    owner_name: String,
    owner: Option<Known>,
    /// A data do `vozes.json` da última leitura: relê-se quando muda (ex.: `nomear_voz`).
    known_at: Option<std::time::SystemTime>,
    first: bool,
    threshold: f32,
    tmp: PathBuf,
}

impl LiveVoices {
    pub fn new(dir: &Path, owner_sample: Option<PathBuf>, owner_name: String) -> LiveVoices {
        let tmp = crate::diarize::ascii_path(&std::env::temp_dir()).join(format!("tpyo-mcp-vozes-vivo-{}", std::process::id()));
        LiveVoices {
            room: Gallery::default(),
            online: Gallery::default(),
            dir: dir.to_path_buf(),
            owner_sample: owner_sample.filter(|p| p.is_file()),
            owner_name,
            owner: None,
            known_at: None,
            first: true,
            threshold: same_voice_threshold(),
            tmp,
        }
    }

    /// Lê as vozes com nome (na primeira vez e sempre que o `vozes.json` muda).
    fn sync(&mut self, dll: &Path, model: &Path) {
        if let Some(sample) = self.owner_sample.take() {
            if let Some(print) = embed(dll, model, &[sample]).ok().and_then(|mut v| v.pop().flatten()) {
                self.owner = Some(Known { name: self.owner_name.clone(), print });
            }
        }
        let at = std::fs::metadata(known_path(&self.dir)).and_then(|m| m.modified()).ok();
        if !self.first && at == self.known_at {
            return;
        }
        (self.first, self.known_at) = (false, at);
        let mut known = load_known(&self.dir);
        // A voz registada com `registar_minha_voz` vale se não houver uma guardada com o nome do dono.
        if let Some(o) = &self.owner {
            if !known.iter().any(|k| same_name(&k.name, &o.name)) {
                known.push(o.clone());
            }
        }
        self.room.sync_known(&known, self.threshold);
        self.online.sync_known(&known, self.threshold);
    }

    /// Os turnos de um bocado (`.wav` 16 kHz mono). `None` se a separação não deu: a linha sai
    /// sem pessoa ("Sala"/"Online"), como antes.
    pub fn turns(&mut self, source: Source, wav: &Path) -> Option<Vec<Turn>> {
        let (dll, model) = crate::diarize::c_api().ok()?;
        self.sync(&dll, &model);
        // A separação dá os trechos de fala e onde a voz muda. Quem é quem decide-se trecho a
        // trecho, pela impressão de voz contra a galeria: num bocado curto (19 s), o agrupamento
        // da própria separação juntou duas vozes numa só (medido em 03/12/2026).
        let mut segs = crate::diarize::run(wav).ok()?;
        segs.sort_by(|a, b| a.start.total_cmp(&b.start));
        let all = wav_samples(&std::fs::read(wav).ok()?)?;
        if segs.is_empty() {
            return None;
        }
        std::fs::create_dir_all(&self.tmp).ok()?;
        let mut files = Vec::new();
        for (i, s) in segs.iter().enumerate() {
            let (a, b) = ((s.start * 16_000.0) as usize, ((s.end * 16_000.0) as usize).min(all.len()));
            let part = if a < b { &all[a..b] } else { &all[0..0] };
            let f = self.tmp.join(format!("v{i}.wav"));
            let mut bytes = crate::audio::wav_header(part.len() as u32).to_vec();
            bytes.extend(part.iter().flat_map(|x| x.to_le_bytes()));
            std::fs::write(&f, bytes).ok()?;
            files.push(f);
        }
        let prints = embed(&dll, &model, &files);
        let _ = std::fs::remove_dir_all(&self.tmp);
        let prints = prints.ok()?;
        let threshold = self.threshold;
        let gallery = if source == Source::Mic { &mut self.room } else { &mut self.online };
        let debug = std::env::var_os("TPYO_MCP_DEBUG_VOZES").is_some();
        // Primeiro os trechos longos (impressão mais segura; só eles criam vozes novas), pela
        // ordem em que falaram: a primeira pessoa a falar é a "Pessoa 1". Depois os curtos.
        let long = |i: &usize| segs[*i].end - segs[*i].start >= NEW_VOICE_SECS;
        let mut order: Vec<usize> = (0..segs.len()).filter(long).collect();
        order.extend((0..segs.len()).filter(|i| !long(i)));
        let mut ids: Vec<Option<usize>> = vec![None; segs.len()];
        for i in order {
            let Some(e) = prints[i].as_ref() else { continue };
            let secs = segs[i].end - segs[i].start;
            if debug {
                // Só números (sem nomes nem texto): semelhança com cada voz já conhecida.
                let sims: Vec<String> = gallery.similarities(e).iter().map(|x| format!("{x:.2}")).collect();
                eprintln!("tpyo-mcp: trecho de {secs:.1} s: semelhanças [{}]", sims.join(", "));
            }
            ids[i] = Some(gallery.assign(e, threshold, secs >= NEW_VOICE_SECS));
        }
        // Trecho curto demais para ter impressão: fica com a voz do trecho mais próximo no tempo.
        let known: Vec<(f64, usize)> = segs.iter().zip(&ids).filter_map(|(s, id)| Some(((s.start + s.end) / 2.0, (*id)?))).collect();
        let turns: Vec<Turn> = segs
            .iter()
            .zip(&ids)
            .filter_map(|(s, id)| {
                let mid = (s.start + s.end) / 2.0;
                let voice = id.or_else(|| known.iter().min_by(|a, b| (a.0 - mid).abs().total_cmp(&(b.0 - mid).abs())).map(|k| k.1))?;
                Some(Turn { start: s.start, end: s.end, voice, label: voice_label(source, gallery.who(voice)) })
            })
            .collect();
        (!turns.is_empty()).then_some(turns)
    }
}

/// O nome ao vivo de uma voz, só pelo timbre: o nome guardado, ou "Pessoa N".
pub fn voice_label(source: Source, who: Result<&str, usize>) -> String {
    match (who, source) {
        (Ok(name), _) => name.to_string(),
        (Err(n), Source::Mic) => format!("Sala – Pessoa {n}"),
        (Err(n), Source::System) => format!("Online – Pessoa {n}"),
    }
}

/// Tira a impressão de cada `.wav` (16 kHz mono), no processo auxiliar. `None` onde não deu
/// (áudio curto demais ou falha). Erro só se o auxiliar nem arrancou.
pub fn embed(dll: &Path, model: &Path, wavs: &[PathBuf]) -> Result<Vec<Option<Vec<f32>>>, String> {
    if wavs.is_empty() {
        return Ok(Vec::new());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--impressao").arg(dll).arg(model).args(wavs).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::fetch::quiet(&mut cmd);
    let out = cmd.output().map_err(|e| format!("não consegui correr o auxiliar das impressões: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut result: Vec<Option<Vec<f32>>> = text.lines().map(parse_line).collect();
    result.resize(wavs.len(), None);
    Ok(result)
}

/// Uma linha do auxiliar: números separados por espaços, ou `-` se não deu.
pub fn parse_line(line: &str) -> Option<Vec<f32>> {
    let v: Vec<f32> = line.split_whitespace().map(|x| x.parse::<f32>()).collect::<Result<_, _>>().ok()?;
    (v.len() >= 16).then_some(v)
}

/// O modo auxiliar: `tpyo-mcp.exe --impressao <dll> <modelo> <wav>...`. Uma linha por `.wav`.
pub fn helper_main(args: &[String]) -> i32 {
    if args.len() < 3 {
        return 2;
    }
    let wavs: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
    match ffi::embed_all(Path::new(&args[0]), Path::new(&args[1]), &wavs) {
        Ok(list) => {
            for e in list {
                match e {
                    Some(v) => println!("{}", v.iter().map(|x| format!("{x:.6}")).collect::<Vec<_>>().join(" ")),
                    None => println!("-"),
                }
            }
            0
        }
        Err(e) => {
            eprintln!("tpyo-mcp: impressões: {e}");
            1
        }
    }
}

#[cfg(windows)]
mod ffi {
    use std::ffi::{CString, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    use windows::core::{PCSTR, PCWSTR};

    #[repr(C)]
    struct Config {
        model: *const c_char,
        num_threads: i32,
        debug: i32,
        provider: *const c_char,
    }

    type Create = unsafe extern "C" fn(*const Config) -> *const c_void;
    type Destroy = unsafe extern "C" fn(*const c_void);
    type CreateStream = unsafe extern "C" fn(*const c_void) -> *const c_void;
    type Accept = unsafe extern "C" fn(*const c_void, i32, *const f32, i32);
    type Finished = unsafe extern "C" fn(*const c_void);
    type IsReady = unsafe extern "C" fn(*const c_void, *const c_void) -> i32;
    type Compute = unsafe extern "C" fn(*const c_void, *const c_void) -> *const f32;
    type Dim = unsafe extern "C" fn(*const c_void) -> i32;
    type FreeEmb = unsafe extern "C" fn(*const f32);

    /// SAFETY: `lib` é a biblioteca carregada; `name` termina em zero; `T` é o tipo certo da função.
    unsafe fn sym<T: Copy>(lib: HMODULE, name: &'static [u8]) -> Result<T, String> {
        let p = unsafe { GetProcAddress(lib, PCSTR(name.as_ptr())) }
            .ok_or_else(|| format!("a biblioteca não tem {}", String::from_utf8_lossy(&name[..name.len() - 1])))?;
        Ok(unsafe { std::mem::transmute_copy::<_, T>(&p) })
    }

    fn samples(wav: &Path) -> Option<Vec<f32>> {
        let b = std::fs::read(wav).ok()?;
        Some(super::wav_samples(&b)?.into_iter().map(|x| x as f32 / 32_768.0).collect())
    }

    pub fn embed_all(dll: &Path, model: &Path, wavs: &[PathBuf]) -> Result<Vec<Option<Vec<f32>>>, String> {
        let wide: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
        let model_c = CString::new(model.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let provider = CString::new("cpu").unwrap();
        // SAFETY: carrega a biblioteca oficial (verificada por SHA-256 na instalação) e chama as
        // funções com os tipos do cabeçalho `c-api.h` da versão 1.13.8. Tudo o que se cria é
        // destruído antes de sair.
        unsafe {
            // Com o caminho completo, as dependências (onnxruntime.dll) vêm da mesma pasta.
            let lib = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH)
                .map_err(|e| format!("não carreguei a biblioteca: {e}"))?;
            let create: Create = sym(lib, b"SherpaOnnxCreateSpeakerEmbeddingExtractor\0")?;
            let destroy: Destroy = sym(lib, b"SherpaOnnxDestroySpeakerEmbeddingExtractor\0")?;
            let create_stream: CreateStream = sym(lib, b"SherpaOnnxSpeakerEmbeddingExtractorCreateStream\0")?;
            let accept: Accept = sym(lib, b"SherpaOnnxOnlineStreamAcceptWaveform\0")?;
            let finished: Finished = sym(lib, b"SherpaOnnxOnlineStreamInputFinished\0")?;
            let is_ready: IsReady = sym(lib, b"SherpaOnnxSpeakerEmbeddingExtractorIsReady\0")?;
            let compute: Compute = sym(lib, b"SherpaOnnxSpeakerEmbeddingExtractorComputeEmbedding\0")?;
            let dim: Dim = sym(lib, b"SherpaOnnxSpeakerEmbeddingExtractorDim\0")?;
            let free_emb: FreeEmb = sym(lib, b"SherpaOnnxSpeakerEmbeddingExtractorDestroyEmbedding\0")?;
            let destroy_stream: Destroy = sym(lib, b"SherpaOnnxDestroyOnlineStream\0")?;

            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 4) as i32;
            let cfg = Config { model: model_c.as_ptr(), num_threads: threads, debug: 0, provider: provider.as_ptr() };
            let ex = create(&cfg);
            if ex.is_null() {
                return Err("não abri o modelo das impressões de voz".into());
            }
            let d = dim(ex).max(0) as usize;
            let mut out = Vec::with_capacity(wavs.len());
            for w in wavs {
                let Some(s) = samples(w).filter(|s| s.len() >= 8_000) else {
                    out.push(None);
                    continue;
                };
                let stream = create_stream(ex);
                if stream.is_null() {
                    out.push(None);
                    continue;
                }
                accept(stream, 16_000, s.as_ptr(), s.len() as i32);
                finished(stream);
                let mut e = None;
                if is_ready(ex, stream) != 0 {
                    let p = compute(ex, stream);
                    if !p.is_null() && d > 0 {
                        e = Some(std::slice::from_raw_parts(p, d).to_vec());
                        free_emb(p);
                    }
                }
                destroy_stream(stream);
                out.push(e);
            }
            destroy(ex);
            Ok(out)
        }
    }
}

#[cfg(not(windows))]
mod ffi {
    use std::path::{Path, PathBuf};
    pub fn embed_all(_: &Path, _: &Path, _: &[PathBuf]) -> Result<Vec<Option<Vec<f32>>>, String> {
        Err("só no Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_keeps_the_same_number_for_the_same_voice() {
        // Duas "vozes": impressões perto de dois eixos diferentes.
        let a = |k: f32| -> Vec<f32> { let mut v = vec![0.0; 16]; v[0] = 1.0; v[1] = k; v };
        let b = |k: f32| -> Vec<f32> { let mut v = vec![0.0; 16]; v[5] = 1.0; v[6] = k; v };
        assert!(cosine(&a(0.0), &a(0.3)) > 0.9 && cosine(&a(0.0), &b(0.0)) < 0.1);
        let mut g = Gallery::default();
        let ids: Vec<usize> = [a(0.0), b(0.1), a(0.2), b(0.3), a(0.1)].iter().map(|e| g.assign(e, 0.5, true)).collect();
        assert_eq!(ids, vec![0, 1, 0, 1, 0], "a mesma voz mantém o número; a nova ganha outro");
        // Prova do medidor: uma só voz em 6 bocados nunca vira 2 pessoas.
        let mut one = Gallery::default();
        let ids: Vec<usize> = (0..6).map(|i| one.assign(&a(i as f32 * 0.1), 0.5, true)).collect();
        assert_eq!((ids, one.len()), (vec![0; 6], 1));
        // Um trecho curto nunca cria uma pessoa: fica com a mais parecida.
        assert_eq!((g.assign(&a(0.9), 0.99, false), g.len()), (0, 2));
        let mut empty = Gallery::default();
        assert_eq!(empty.assign(&a(0.0), 0.5, false), 0, "galeria vazia: a primeira voz entra sempre");
        // Limiar medido: a mesma voz (0,81+) junta-se; vozes diferentes (até 0,51 contra a média) não.
        assert!(SAME_VOICE > 0.51 && SAME_VOICE < 0.81);
        // Vozes com nome: a conhecida sai pelo nome; "Pessoa N" conta só as sem nome.
        let c = |k: f32| -> Vec<f32> { let mut v = vec![0.0; 16]; v[9] = 1.0; v[10] = k; v };
        let mut room = Gallery::default();
        room.sync_known(&[Known { name: "Edu".into(), print: a(0.0) }], 0.5);
        let ids: Vec<usize> = [b(0.0), a(0.1), c(0.0)].iter().map(|e| room.assign(e, 0.5, true)).collect();
        assert_eq!(ids, vec![1, 0, 2]);
        assert_eq!((room.who(0), room.who(1), room.who(2)), (Ok("Edu"), Err(1), Err(2)));
        assert_eq!(voice_label(Source::Mic, room.who(0)), "Edu");
        assert_eq!(voice_label(Source::Mic, room.who(2)), "Sala – Pessoa 2");
        assert_eq!(voice_label(Source::System, Err(2)), "Online – Pessoa 2");
        // A meio da reunião, a "Pessoa 2" ganha nome (nomear_voz): a voz já ouvida fica com ele.
        room.sync_known(&[Known { name: "Edu".into(), print: a(0.0) }, Known { name: "Maria".into(), print: c(0.1) }], 0.5);
        assert_eq!((room.who(2), room.who(1), room.len()), (Ok("Maria"), Err(1), 3));
        // Prova do medidor: uma voz diferente da guardada nunca recebe o nome guardado.
        let known = vec![Known { name: "Maria".into(), print: c(0.0) }];
        assert_eq!(best_known(&known, &c(0.2), 0.7), Some("Maria"));
        assert_eq!(best_known(&known, &b(0.0), 0.7), None);
        // Guardar e ler; o mesmo nome (sem olhar a maiúsculas) atualiza em vez de duplicar.
        let mut list = parse_known(r#"{"vozes":[{"nome":" Maria ","impressao":[0,0,0,0,0,0,0,0,0,1,0,0,0,0,0,0]},{"nome":"","impressao":[1]},{"lixo":1}]}"#);
        assert_eq!(list, vec![Known { name: "Maria".into(), print: c(0.0) }]);
        upsert_known(&mut list, "maria", c(0.2), 0.7);
        upsert_known(&mut list, "Rui", b(0.0), 0.7);
        assert_eq!((list.len(), list[0].print[10]), (2, 0.1), "a mesma voz: média das duas impressões");
        upsert_known(&mut list, "Maria", b(0.0), 0.7);
        assert_eq!(list[0].print, b(0.0), "outra voz com o mesmo nome: substitui");
        assert_eq!(parse_known("lixo"), vec![]);
        // O bloco `data` pode não estar no byte 44 (voz sintética do Windows: 46).
        let mut w = b"RIFF\0\0\0\0WAVEfmt \x12\0\0\0".to_vec();
        w.extend([0u8; 18]);
        w.extend(b"data\x04\0\0\0\x01\0\x02\0");
        assert_eq!(wav_samples(&w), Some(vec![1, 2]));
        assert_eq!(wav_samples(b"lixo"), None);
        // Linhas do auxiliar.
        assert_eq!(parse_line("-"), None);
        assert_eq!(parse_line(&vec!["0.5"; 16].join(" ")).map(|v| v.len()), Some(16));
        assert_eq!(parse_line("0.1 abc"), None);
    }
}
