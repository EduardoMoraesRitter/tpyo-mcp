//! Quem disse cada frase, numa reunião híbrida (pessoas na sala + pessoas online).
//!
//! Três sinais:
//! 1. **canal**: o microfone = quem está na sala; o som do PC = quem está online;
//! 2. **timbre** (diarização), em cada canal à parte: separa as vozes ("Pessoa 1, 2…");
//! 3. **nomes do Teams/Zoom/Meet**: a linha do tempo de quem a janela mostra a falar.
//!
//! Microfone: a voz que bate com a amostra registada do dono leva o nome do dono; as outras são
//! "Sala – Pessoa N". Online: cada voz leva o nome que a janela mais mostrou enquanto ela falava;
//! duas vozes com o mesmo nome (várias pessoas num só portátil do outro lado) ficam "Nome" e
//! "Nome (sala) 2"; vozes sem nome ficam "Online – Pessoa N".

use crate::diarize::{Seg, by_talk_time};
use std::collections::HashMap;

/// Uma amostra da janela da reunião: em `at` segundos, estas pessoas estavam a falar.
#[derive(Clone, Debug, PartialEq)]
pub struct NameSample {
    pub at: f64,
    pub names: Vec<String>,
}

/// Mínimo de amostras (~0,8 s cada) para um nome pegar numa voz.
const MIN_HITS: usize = 2;

/// Nomes das vozes do microfone (a sala).
pub fn label_room(segs: &[Seg], owner_voice: Option<&str>, owner_name: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut n = 0;
    for v in by_talk_time(segs) {
        if Some(v.as_str()) == owner_voice {
            out.insert(v, owner_name.to_string());
        } else {
            n += 1;
            out.insert(v, format!("Sala – Pessoa {n}"));
        }
    }
    out
}

/// Nomes das vozes do som do PC (quem está online), pela janela da reunião.
pub fn label_online(segs: &[Seg], samples: &[NameSample]) -> HashMap<String, String> {
    // Para cada voz, quantas vezes cada nome apareceu a falar enquanto ela falava.
    let mut votes: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    for s in samples {
        for seg in segs.iter().filter(|g| g.start <= s.at && s.at <= g.end) {
            for name in &s.names {
                *votes.entry(&seg.speaker).or_default().entry(name).or_default() += 1;
            }
        }
    }
    // O melhor nome de cada voz (com votos suficientes), e a força desse voto.
    let mut best: Vec<(String, String, usize)> = votes
        .iter()
        .filter_map(|(v, names)| {
            names
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
                .filter(|(_, c)| **c >= MIN_HITS)
                .map(|(n, c)| (v.to_string(), n.to_string(), *c))
        })
        .collect();
    // A voz com mais votos fica com o nome; as outras com o mesmo nome são da sala de lá.
    best.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let mut out = HashMap::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    for (voice, name, _) in best {
        let k = used.entry(name.clone()).or_insert(0);
        *k += 1;
        out.insert(voice, if *k == 1 { name } else { format!("{name} (sala) {k}") });
    }
    let mut n = 0;
    for v in by_talk_time(segs) {
        if !out.contains_key(&v) {
            n += 1;
            out.insert(v, format!("Online – Pessoa {n}"));
        }
    }
    out
}

/// O nome que a janela da reunião mais mostrou a falar entre `from` e `to` (segundos).
pub fn name_at(samples: &[NameSample], from: f64, to: f64) -> Option<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for s in samples.iter().filter(|s| s.at >= from - 0.4 && s.at <= to + 0.4) {
        for n in &s.names {
            *count.entry(n).or_default() += 1;
        }
    }
    count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0))).map(|(n, _)| n.to_string())
}

/// Nome de uma frase do canal online. O Teams manda: se mostrou alguém a falar, é essa pessoa.
/// O timbre só decide quando o Teams mostra o mesmo nome para vozes diferentes (a voz já se
/// chama "João (sala) 2") ou quando não mostrou ninguém. Teste de 02/12/2026: duas vozes
/// parecidas juntaram-se numa só pelo timbre, e só o nome do Teams as separava.
pub fn pick_online(voice: Option<String>, teams: Option<String>) -> Option<String> {
    match (voice, teams) {
        (Some(v), Some(t)) if v == t || v.starts_with(&format!("{t} (sala)")) => Some(v),
        (_, Some(t)) => Some(t),
        (v, None) => v,
    }
}

/// Um turno: um bocado seguido de uma só voz, para transcrever à parte.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub speaker: String,
}

/// Junta trechos seguidos da mesma voz (pausa até `gap` s) em turnos de até `max_len` s.
/// Transcrever turno a turno evita o que o teste integral mostrou (02/12/2026): com o ficheiro
/// inteiro, o Whisper saltou 8 s de fala de uma segunda voz.
pub fn turns(segs: &[Seg], gap: f64, max_len: f64) -> Vec<Turn> {
    let mut sorted: Vec<&Seg> = segs.iter().collect();
    sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<Turn> = Vec::new();
    for s in sorted {
        match out.last_mut() {
            Some(t) if t.speaker == s.speaker && s.start - t.end <= gap && s.end - t.start <= max_len => t.end = t.end.max(s.end),
            _ => out.push(Turn { start: s.start, end: s.end, speaker: s.speaker.clone() }),
        }
    }
    out
}

/// `mm:ss` (ou `h:mm:ss`).
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

/// Junta frases seguidas da mesma pessoa e escreve `[mm:ss] Nome: texto`.
pub fn render(lines: &[(f64, String, String)]) -> String {
    let mut out = String::new();
    let mut last: Option<&str> = None;
    for (at, who, text) in lines {
        if last == Some(who.as_str()) {
            out.push(' ');
            out.push_str(text);
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("[{}] {who}: {text}", clock(*at)));
            last = Some(who);
        }
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: f64, b: f64, s: &str) -> Seg {
        Seg { start: a, end: b, speaker: s.into() }
    }
    fn at(t: f64, names: &[&str]) -> NameSample {
        NameSample { at: t, names: names.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn a_hybrid_meeting_gets_room_and_online_names() {
        // Sala: o dono (voz registada) e duas colegas; numera-se por quem fala mais.
        let room = [seg(0.0, 10.0, "s0"), seg(10.0, 30.0, "s1"), seg(30.0, 33.0, "s2")];
        let l = label_room(&room, Some("s0"), "Eduardo");
        assert_eq!(l["s0"], "Eduardo");
        assert_eq!(l["s1"], "Sala – Pessoa 1");
        assert_eq!(l["s2"], "Sala – Pessoa 2");
        assert_eq!(label_room(&room, None, "Eduardo")["s0"], "Sala – Pessoa 2", "sem voz registada ninguém é o dono");

        // Online: Ana sozinha; João e uma colega no mesmo portátil (o Teams mostra "João" às duas);
        // uma voz que o Teams nunca nomeou.
        let online = [seg(0.0, 10.0, "a"), seg(10.0, 20.0, "j"), seg(20.0, 25.0, "k"), seg(25.0, 30.0, "x")];
        let mut samples = Vec::new();
        for t in [1.0, 3.0, 5.0, 7.0] {
            samples.push(at(t, &["Ana"]));
        }
        for t in [11.0, 13.0, 15.0, 17.0, 19.0] {
            samples.push(at(t, &["João"]));
        }
        for t in [21.0, 23.0] {
            samples.push(at(t, &["João"]));
        }
        samples.push(at(27.0, &[]));
        samples.push(at(28.0, &["Ana"]), );
        let l = label_online(&online, &samples);
        assert_eq!(l["a"], "Ana");
        assert_eq!(l["j"], "João", "quem tem mais votos fica com o nome");
        assert_eq!(l["k"], "João (sala) 2", "a segunda voz do mesmo portátil");
        assert_eq!(l["x"], "Online – Pessoa 1", "um só voto não chega para dar nome");

        let text = render(&[
            (0.0, "Eduardo".into(), "Vamos começar.".into()),
            (2.0, "Eduardo".into(), "Primeiro os números.".into()),
            (65.0, "Ana".into(), "Já vi.".into()),
        ]);
        assert_eq!(text, "[00:00] Eduardo: Vamos começar. Primeiro os números.\n[01:05] Ana: Já vi.\n");
        assert_eq!(clock(3725.0), "1:02:05");

        // O Teams manda no canal online; o timbre só desempata o mesmo nome.
        assert_eq!(name_at(&samples, 10.0, 14.0).as_deref(), Some("João"));
        assert_eq!(name_at(&samples, 26.5, 27.5), None, "ninguém a falar na janela");
        let s = |x: &str| Some(x.to_string());
        let cases = [
            ("vozes parecidas juntas: o Teams separa", s("Ana"), s("Bruno"), s("Bruno")),
            ("mesmo nome: fica o rótulo da voz", s("João (sala) 2"), s("João"), s("João (sala) 2")),
            ("o Teams não mostrou ninguém", s("Online – Pessoa 1"), None, s("Online – Pessoa 1")),
            ("sem voz separada", None, s("Ana"), s("Ana")),
            ("nada", None, None, None),
        ];
        for (nome, voz, teams, esperado) in cases {
            assert_eq!(pick_online(voz, teams), esperado, "caso: {nome}");
        }

        // Turnos: junta a mesma voz com pausas curtas, corta noutra voz, numa pausa longa ou aos 30 s.
        let segs = [seg(0.0, 2.0, "a"), seg(2.5, 8.0, "a"), seg(10.0, 16.0, "b"), seg(18.0, 19.0, "a"), seg(25.0, 30.0, "a"), seg(30.5, 60.0, "a")];
        let t = turns(&segs, 1.0, 30.0);
        let got: Vec<(f64, f64, &str)> = t.iter().map(|t| (t.start, t.end, t.speaker.as_str())).collect();
        assert_eq!(got, vec![(0.0, 8.0, "a"), (10.0, 16.0, "b"), (18.0, 19.0, "a"), (25.0, 30.0, "a"), (30.5, 60.0, "a")]);
    }
}
