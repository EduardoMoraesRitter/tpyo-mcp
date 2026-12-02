//! Quem está a falar agora na janela da reunião (Teams, Zoom ou Meet no navegador), lido por UI
//! Automation, só leitura. Adaptado de `speakers.rs` do Tpyo.
//!
//! Sinais: Teams (classe DOM `vdi-frame-occlusion` no riquadro), Zoom (lista de participantes,
//! "active speaker" / "is speaking", ou eliminação), Meet (classe `kssMZb` no riquadro). As classes
//! ofuscadas podem vir de variáveis de ambiente `TPYO_UIA_*`. Os nomes nunca vão para o stderr.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible,
};
use windows::core::{BOOL, BSTR, Interface, PWSTR};

/// Pausa entre leituras.
const POLL: Duration = Duration::from_millis(800);
/// Limite de tempo de uma leitura de todas as janelas.
const READ_BUDGET: Duration = Duration::from_millis(1_500);

const BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "vivaldi.exe",
    "opera.exe",
    "arc.exe",
];
/// Classes Win32 das janelas do Zoom com a reunião ou a lista de participantes.
const ZOOM_CLASSES: &[&str] = &[
    "ZPContentViewWndClass",
    "zPlistWndClass",
    "ConfMultiTabContentWndClass",
    "VideoFrameWnd",
    "ZPFloatVideoWnd",
];

/// Classes DOM (ClassName da UIA) por omissão; cada lista pode ser trocada por variável de
/// ambiente (separada por espaços), para que uma classe ofuscada nova seja só configuração.
const TEAMS_SPEAKING: (&str, &[&str]) = ("TPYO_UIA_TEAMS_FALA", &["vdi-frame-occlusion"]);
const MEET_SPEAKING: (&str, &[&str]) = ("TPYO_UIA_MEET_FALA", &["kssMZb"]);
const MEET_TILE: (&str, &[&str]) = ("TPYO_UIA_MEET_RIQUADRO", &["dkjMxf", "oZRSLe"]);
const MEET_SELF: (&str, &[&str]) = ("TPYO_UIA_MEET_PROPRIO", &["aGWPv"]);

/// Texto que diz "a falar". As variantes em português ainda não foram vistas numa chamada real.
const SAYS_SPEAKING: &[&str] = &[
    "is speaking",
    ", speaking",
    "active speaker",
    "is talking",
    "currently speaking",
    "está a falar",
    "a falar",
    "orador ativo",
    "orador activo",
    "está falando",
    "falando",
    "palestrante ativo",
];
const NOT_SPEAKING: &[&str] = &["not speaking", "não está a falar", "não está falando"];
/// Estado do microfone. Testar UNMUTED antes de MUTED ("unmuted" contém "muted").
const UNMUTED: &[&str] = &[
    "unmuted",
    "microfone ativado",
    "microfone ligado",
    "som ativado",
    "com som",
    "áudio ativado",
];
const MUTED: &[&str] = &[
    "muted",
    "no audio connected",
    "microphone off",
    "mic off",
    "microfone desativado",
    "microfone desligado",
    "som desativado",
    "sem som",
    "silenciado",
    "sem áudio",
];
/// Marcas do próprio utilizador (o microfone já é "eu").
const SELF: &[&str] = &[
    "(me)",
    ", me)",
    "(you)",
    "(eu)",
    "(você)",
    "(tu)",
    "myself video",
];


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum App {
    Teams,
    Zoom,
    Meet,
}

#[derive(Clone, Debug)]
struct MeetingWindow {
    hwnd: HWND,
    class: String,
    title: String,
    app: App,
    minimized: bool,
}

/// Um elemento UIA, achatado. Os nós vêm em pré-ordem: a subárvore de `i` é contígua a seguir a `i`.
#[derive(Clone, Debug, Default)]
struct Node {
    depth: u16,
    parent: Option<u32>,
    name: String,
    /// `UIA_CONTROLTYPE_ID.0`.
    kind: i32,
    class: String,
    /// FullDescription (aria-description no Chromium).
    description: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Participant {
    name: String,
    speaking: bool,
    unmuted: Option<bool>,
    me: bool,
    /// De onde veio "a falar": "classe", "texto", "eliminação" ou "".
    signal: &'static str,
}

struct Limits {
    max_nodes: usize,
    max_depth: u16,
    max_siblings: usize,
    budget: Duration,
}

/// Para a leitura contínua.
const LIVE: Limits = Limits {
    max_nodes: 6_000,
    max_depth: 60,
    max_siblings: 400,
    budget: Duration::from_millis(1_500),
};

/// Cliente UIA. Cria-se e usa-se sempre na mesma thread (COM MTA).
struct Reader {
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
    /// As mesmas propriedades com TreeScope_Subtree: a subárvore inteira numa só chamada.
    cache_tree: IUIAutomationCacheRequest,
    /// Tem de ser o último campo: as interfaces largam-se antes do CoUninitialize.
    _com: ComGuard,
}

/// Equilibra o CoInitializeEx da thread do leitor (também o S_FALSE; não o RPC_E_CHANGED_MODE).
struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: par do CoInitializeEx bem-sucedido em `Reader::new`, na mesma thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

impl Reader {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: COM nesta thread; o leitor nunca sai dela.
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_err() && hr != RPC_E_CHANGED_MODE {
                hr.ok()?;
            }
            let com = ComGuard(hr.is_ok());
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))?;
            // Uma app pendurada não pode prender a leitura: cada chamada desiste ao fim de 1,2 s.
            if let Ok(uia2) = uia.cast::<IUIAutomation2>() {
                let _ = uia2.SetConnectionTimeout(2_000);
                let _ = uia2.SetTransactionTimeout(1_200);
            }
            // Vista RAW: no Chromium os <div> sem semântica (o contorno "a falar") não são controlos.
            let walker = uia.RawViewWalker()?;
            let request = |scope: TreeScope| -> windows::core::Result<IUIAutomationCacheRequest> {
                let c = uia.CreateCacheRequest()?;
                for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_ClassNamePropertyId] {
                    c.AddProperty(p)?;
                }
                // Não existe antes do Windows 10 1703: sem ela, segue-se.
                let _ = c.AddProperty(UIA_FullDescriptionPropertyId);
                c.SetTreeScope(scope)?;
                c.SetTreeFilter(&uia.CreateTrueCondition()?)?;
                Ok(c)
            };
            let cache = request(TreeScope_Element)?;
            let cache_tree = request(TreeScope_Subtree)?;
            let _ = cache_tree.SetAutomationElementMode(AutomationElementMode_None);
            Ok(Reader {
                uia,
                walker,
                cache,
                cache_tree,
                _com: com,
            })
        }
    }


    /// A árvore inteira numa chamada (rápido; limitado pelo prazo da transação).
    fn snapshot_batch(&self, hwnd: HWND, lim: &Limits) -> Option<Vec<Node>> {
        // SAFETY: chamadas COM na thread do leitor.
        let root = unsafe { self.uia.ElementFromHandleBuildCache(hwnd, &self.cache_tree) }.ok()?;
        let mut nodes = Vec::new();
        let mut stack: Vec<(IUIAutomationElement, u16, Option<u32>)> = vec![(root, 0, None)];
        while let Some((el, depth, parent)) = stack.pop() {
            if nodes.len() >= lim.max_nodes {
                break;
            }
            let idx = nodes.len() as u32;
            nodes.push(read_node(&el, depth, parent));
            if depth >= lim.max_depth {
                continue;
            }
            let Ok(kids) = (unsafe { el.GetCachedChildren() }) else {
                continue;
            };
            let n = unsafe { kids.Length() }.unwrap_or(0);
            for k in (0..n.min(lim.max_siblings as i32)).rev() {
                if let Ok(c) = unsafe { kids.GetElement(k) } {
                    stack.push((c, depth + 1, Some(idx)));
                }
            }
        }
        Some(nodes)
    }

    /// Passo a passo (uma chamada por nó), com limites de nós, profundidade, irmãos e tempo.
    fn snapshot_walk(&self, hwnd: HWND, lim: &Limits) -> Vec<Node> {
        let start = Instant::now();
        // SAFETY: chamadas COM na thread do leitor.
        let Ok(root) = (unsafe { self.uia.ElementFromHandleBuildCache(hwnd, &self.cache) }) else {
            return Vec::new();
        };
        let mut nodes = Vec::new();
        let mut stack: Vec<(IUIAutomationElement, u16, Option<u32>)> = vec![(root, 0, None)];
        while let Some((el, depth, parent)) = stack.pop() {
            if nodes.len() >= lim.max_nodes || start.elapsed() > lim.budget {
                break;
            }
            let idx = nodes.len() as u32;
            nodes.push(read_node(&el, depth, parent));
            if depth >= lim.max_depth {
                continue;
            }
            let mut kids = Vec::new();
            let mut kid =
                unsafe { self.walker.GetFirstChildElementBuildCache(&el, &self.cache) }.ok();
            while let Some(c) = kid {
                if kids.len() >= lim.max_siblings || start.elapsed() > lim.budget {
                    break;
                }
                kid = unsafe { self.walker.GetNextSiblingElementBuildCache(&c, &self.cache) }.ok();
                kids.push(c);
            }
            for c in kids.into_iter().rev() {
                stack.push((c, depth + 1, Some(idx)));
            }
        }
        nodes
    }

    /// O Chromium/WebView2 (Teams, Meet) só constrói a árvore web depois de um cliente pedir: a
    /// primeira leitura pode vir quase vazia. Aí repete uma vez depois de uma pausa curta.
    fn snapshot(&self, w: &MeetingWindow, lim: &Limits) -> Vec<Node> {
        let once = || {
            self.snapshot_batch(w.hwnd, lim)
                .unwrap_or_else(|| self.snapshot_walk(w.hwnd, lim))
        };
        let first = once();
        if first.len() >= 30 || w.app == App::Zoom {
            return first;
        }
        std::thread::sleep(Duration::from_millis(400));
        once()
    }


    /// Leitura de todas as reuniões abertas, com no máximo ~1,5 s no total. Devolve a app (da
    /// primeira com participantes) e as pessoas.
    fn read(&self) -> (Option<App>, Vec<Participant>) {
        let start = Instant::now();
        let mut by_app: HashMap<App, Vec<Participant>> = HashMap::new();
        for w in only_meetings(meeting_windows()) {
            if start.elapsed() > READ_BUDGET {
                break;
            }
            // Teams/Meet: a primeira janela com riquadros chega (a janela principal do Teams é enorme).
            if w.app != App::Zoom && by_app.get(&w.app).is_some_and(|v| !v.is_empty()) {
                continue;
            }
            let nodes = self.snapshot(&w, &LIVE);
            let found = match w.app {
                App::Teams => parse_teams(&nodes),
                App::Zoom => parse_zoom(&nodes),
                App::Meet => parse_meet(&nodes),
            };
            by_app.entry(w.app).or_default().extend(found);
        }
        let app = by_app.iter().find(|(_, v)| !v.is_empty()).map(|(a, _)| *a);
        let people = by_app
            .into_values()
            .flat_map(|v| eliminate(merge(v)))
            .collect();
        (app, people)
    }
}

fn read_node(el: &IUIAutomationElement, depth: u16, parent: Option<u32>) -> Node {
    let s = |r: windows::core::Result<BSTR>| r.map(|b| b.to_string()).unwrap_or_default();
    // SAFETY: propriedades já em cache no elemento.
    unsafe {
        Node {
            depth,
            parent,
            name: s(el.CachedName()),
            kind: el.CachedControlType().map(|t| t.0).unwrap_or(0),
            class: s(el.CachedClassName()),
            description: el
                .cast::<IUIAutomationElement6>()
                .ok()
                .map(|e| s(e.CachedFullDescription()))
                .unwrap_or_default(),
        }
    }
}


/// Janelas visíveis do Teams, do Zoom (só as da reunião/participantes) e separadores ATIVOS do
/// navegador com o Meet (ou o Teams web). Primeiro as que parecem a reunião.
fn meeting_windows() -> Vec<MeetingWindow> {
    let mut v: Vec<MeetingWindow> = top_windows()
        .into_iter()
        .filter_map(|(hwnd, exe, class, title, minimized)| {
            classify(&exe, &class, &title).map(|app| MeetingWindow {
                hwnd,
                class,
                title,
                app,
                minimized,
            })
        })
        .collect();
    // A maior primeiro: o Meet abre também uma janela pequena flutuante com o mesmo título,
    // e é na grande que estão os nomes e o conteúdo partilhado.
    v.sort_by_key(|w| (w.minimized, !looks_like_meeting(w), std::cmp::Reverse(window_area(w.hwnd))));
    v
}

fn window_area(hwnd: HWND) -> i64 {
    let mut r = windows::Win32::Foundation::RECT::default();
    // SAFETY: struct preenchida pelo Windows.
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r) }.is_err() {
        return 0;
    }
    (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64
}

/// (hwnd, exe, classe, título, minimizada) das janelas de topo visíveis.
fn top_windows() -> Vec<(HWND, String, String, String, bool)> {
    unsafe extern "system" fn cb(hwnd: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` é o &mut Vec passado abaixo, válido durante o EnumWindows.
        let v = unsafe { &mut *(l.0 as *mut Vec<(HWND, String, String, String, bool)>) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            let minimized = unsafe { IsIconic(hwnd) }.as_bool();
            v.push((
                hwnd,
                process_exe(pid),
                window_class(hwnd),
                window_title(hwnd),
                minimized,
            ));
        }
        true.into()
    }
    let mut v = Vec::new();
    // SAFETY: callback acima; o Vec vive até ao fim da chamada.
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

fn classify(exe: &str, class: &str, title: &str) -> Option<App> {
    let t = title.to_lowercase();
    match exe {
        "ms-teams.exe" | "teams.exe" if !title.trim().is_empty() => Some(App::Teams),
        "zoom.exe" => ZOOM_CLASSES.contains(&class).then_some(App::Zoom),
        e if BROWSERS.contains(&e) => {
            // A barra "meet.google.com está a partilhar uma janela." não é a reunião: o separador da
            // reunião chama-se "Meet - abc-defg-hij" (e só se lê se for o separador ativo).
            // Em 11/2026 o Chrome passou a mostrar "Meet: abc-defg-hij - Google Chrome".
            if t.starts_with("meet - ")
                || t.starts_with("meet – ")
                || t.starts_with("meet: ")
                || t.contains("google meet")
            {
                Some(App::Meet)
            } else if t.contains("| microsoft teams")
                || t.contains("teams.microsoft.com")
                || t.contains("teams.live.com")
            {
                Some(App::Teams)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Se há alguma janela que parece a reunião, só essas: a janela principal do chat do Teams é
/// enorme e não tem os riquadros (revisão de 02/12/2026). Sem nenhuma, ficam todas.
fn only_meetings(mut ws: Vec<MeetingWindow>) -> Vec<MeetingWindow> {
    if ws.iter().any(looks_like_meeting) {
        ws.retain(looks_like_meeting);
    }
    ws
}

/// Há uma janela de reunião aberta (Teams, Zoom ou Meet)? Para o `estado`.
pub fn meeting_open() -> bool {
    meeting_windows().iter().any(looks_like_meeting)
}

fn looks_like_meeting(w: &MeetingWindow) -> bool {
    let t = w.title.to_lowercase();
    match w.app {
        App::Zoom => w.class == "ZPContentViewWndClass",
        App::Meet => true,
        // A janela principal do Teams chama-se "Chat | ...", "Calendário | ..."; a da reunião não.
        // Só conta a secção inteira antes do separador: "Chatbot review | ..." é uma reunião.
        App::Teams => ![
            "chat",
            "activity",
            "atividade",
            "calendar",
            "calendário",
            "teams",
            "files",
            "ficheiros",
            "arquivos",
        ]
        .iter()
        .any(|section| is_teams_section(&t, section)),
    }
}

/// O título é exatamente a secção, ou começa por ela seguida de `|` (ignorando espaços).
fn is_teams_section(title_lower: &str, section: &str) -> bool {
    let t = title_lower.trim();
    t == section || t.strip_prefix(section).is_some_and(|rest| rest.trim_start().starts_with('|'))
}

fn window_title(hwnd: HWND) -> String {
    // SAFETY: buffer do tamanho pedido.
    unsafe {
        let n = GetWindowTextLengthW(hwnd);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        let c = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..c.max(0) as usize])
    }
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: buffer local.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn process_exe(pid: u32) -> String {
    // SAFETY: handle aberto e fechado aqui mesmo.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return String::new();
        }
        let p = String::from_utf16_lossy(&buf[..len as usize]);
        p.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_lowercase()
    }
}

/// Índices da subárvore de `i` (pré-ordem: contígua até voltar à profundidade de `i`).
fn subtree(nodes: &[Node], i: usize) -> std::ops::Range<usize> {
    let d = nodes[i].depth;
    let end = nodes[i + 1..]
        .iter()
        .position(|n| n.depth <= d)
        .map(|k| i + 1 + k)
        .unwrap_or(nodes.len());
    i + 1..end
}

fn has_class(class: &str, marks: &[String]) -> bool {
    class
        .split_whitespace()
        .any(|tok| marks.iter().any(|m| m == tok))
}

fn env_list(def: (&str, &[&str])) -> Vec<String> {
    match std::env::var(def.0) {
        Ok(v) if !v.trim().is_empty() => v.split_whitespace().map(str::to_string).collect(),
        _ => def.1.iter().map(|s| s.to_string()).collect(),
    }
}

/// Tira marcas de direção invisíveis e normaliza apóstrofos e espaços.
fn normalize(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if c == '\u{2019}' { '\'' } else { c })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `term` aparece em `lower` como palavra(s) inteira(s): "a falar" não apanha "para falar" e
/// "muted" não apanha "unmuted".
fn contains_term(lower: &str, term: &str) -> bool {
    let alnum_edge = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut from = 0;
    while let Some(pos) = lower[from..].find(term) {
        let start = from + pos;
        let end = start + term.len();
        let before_ok = !term.starts_with(char::is_alphanumeric)
            || !alnum_edge(lower[..start].chars().next_back());
        let after_ok =
            !term.ends_with(char::is_alphanumeric) || !alnum_edge(lower[end..].chars().next());
        if before_ok && after_ok {
            return true;
        }
        from = start + term.chars().next().map(char::len_utf8).unwrap_or(1);
    }
    false
}

fn contains_any(text: &str, patterns: &[&str]) -> bool {
    let l = text.to_lowercase();
    patterns.iter().any(|p| contains_term(&l, p))
}

/// "A falar" pelo texto da cauda (depois do nome: um nome como "Falando Silva" não conta).
fn says_speaking(tail: &str) -> bool {
    contains_any(tail, SAYS_SPEAKING) && !contains_any(tail, NOT_SPEAKING)
}

/// Some(true) = sem som, Some(false) = com som, None = não diz.
fn muted_state(tail: &str) -> Option<bool> {
    if contains_any(tail, UNMUTED) {
        Some(false)
    } else if contains_any(tail, MUTED) {
        Some(true)
    } else {
        None
    }
}

fn looks_like_name(n: &str) -> bool {
    let c = n.chars().count();
    (2..=80).contains(&c) && n.chars().any(char::is_alphabetic) && !n.contains(['\n', '\t'])
}

/// Teams: riquadros = MenuItem/ListItem/TreeItem/Group cujo Name começa por um Text interno
/// seguido de vírgula (o maior Text ganha, para "Rossi, Mario").
fn parse_teams(nodes: &[Node]) -> Vec<Participant> {
    let marks = env_list(TEAMS_SPEAKING);
    let kinds = [
        UIA_MenuItemControlTypeId.0,
        UIA_ListItemControlTypeId.0,
        UIA_TreeItemControlTypeId.0,
        UIA_GroupControlTypeId.0,
    ];
    let mut out = Vec::new();
    for i in 0..nodes.len() {
        let n = &nodes[i];
        if !kinds.contains(&n.kind) || !n.name.contains(',') {
            continue;
        }
        let label = normalize(&n.name);
        let sub = subtree(nodes, i);
        let Some(name) = sub
            .clone()
            .filter(|&j| nodes[j].kind == UIA_TextControlTypeId.0)
            .map(|j| normalize(&nodes[j].name))
            .filter(|t| looks_like_name(t) && label.starts_with(&format!("{t},")))
            .max_by_key(|t| t.chars().count())
        else {
            continue;
        };
        let tail = format!("{} {}", &label[name.len()..], n.description);
        // O contorno "a falar" é um filho direto do riquadro (até 3 níveis, por segurança).
        let by_class = sub
            .clone()
            .any(|j| nodes[j].depth <= n.depth + 3 && has_class(&nodes[j].class, &marks));
        let tile = n.kind == UIA_MenuItemControlTypeId.0;
        // Fora dos riquadros (MenuItem), o texto não conta como "a falar": a lista de chats também
        // tem "Nome, pré-visualização da mensagem" com o nome num Text, e a mensagem pode dizer
        // "está a falar". Aí só contam o contorno e o estado do microfone.
        let by_text = tile && says_speaking(&tail);
        let muted = muted_state(&tail);
        if !tile && muted.is_none() && !by_class {
            continue;
        }
        out.push(Participant {
            me: contains_any(&label, SELF),
            speaking: by_class || by_text,
            unmuted: muted.map(|m| !m),
            signal: if by_class {
                "classe"
            } else if by_text {
                "texto"
            } else {
                ""
            },
            name,
        });
    }
    out
}

/// Zoom (Windows): itens da lista de Participantes "Nome,(Host, me), Computer audio unmuted,Video on";
/// alguns builds: ", active speaker" ou "Nome is speaking". O nome é tudo o que vem antes do estado
/// do áudio (um nome pode ter vírgula: "Rossi, Mario"); o papel é o último ",(…)".
fn parse_zoom(nodes: &[Node]) -> Vec<Participant> {
    const AUDIO: &[&str] = &[
        ", computer audio",
        ", telephone",
        ", no audio connected",
        ", áudio do computador",
        ", telefone",
        ", sem áudio",
    ];
    let items = [
        UIA_ListItemControlTypeId.0,
        UIA_TreeItemControlTypeId.0,
        UIA_DataItemControlTypeId.0,
    ];
    let mut out = Vec::new();
    for n in nodes {
        for text in [&n.name, &n.description] {
            let t = normalize(text);
            if let Some(name) = t.strip_suffix(" is speaking") {
                if looks_like_name(name) {
                    out.push(Participant {
                        name: name.to_string(),
                        speaking: true,
                        unmuted: Some(true),
                        me: false,
                        signal: "texto",
                    });
                }
                continue;
            }
            let lower = t.to_lowercase();
            // Fora da lista (ex.: o chat), só o "active speaker" explícito conta.
            let item = items.contains(&n.kind);
            if !item && !contains_term(&lower, "active speaker") {
                continue;
            }
            let Some(cut) = AUDIO.iter().filter_map(|a| lower.find(a)).min() else {
                continue;
            };
            let mut head = t[..cut].trim();
            let mut role = "";
            if let Some(r) = head.rfind(",(").filter(|_| head.ends_with(')')) {
                role = &head[r..];
                head = head[..r].trim();
            }
            if !looks_like_name(head) {
                continue;
            }
            let tail = &t[cut..];
            let speaking = says_speaking(tail);
            out.push(Participant {
                me: contains_any(role, SELF) || contains_any(tail, SELF),
                speaking,
                unmuted: muted_state(tail).map(|m| !m),
                signal: if speaking { "texto" } else { "" },
                name: head.to_string(),
            });
        }
    }
    out
}

/// Google Meet: riquadros por classe DOM, nome = Text único dentro, classe de fala num descendente.
/// Microfone ligado: botão "Mute <nome>'s microphone" (só existe para os outros com som ligado).
fn parse_meet(nodes: &[Node]) -> Vec<Participant> {
    let (speaking_cls, tile, own) = (
        env_list(MEET_SPEAKING),
        env_list(MEET_TILE),
        env_list(MEET_SELF),
    );
    const YOU: &[&str] = &["you", "você", "tu", "eu"];
    let mut out: Vec<Participant> = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        if !has_class(&nodes[i].class, &tile) {
            i += 1;
            continue;
        }
        let sub = subtree(nodes, i);
        let mut names: Vec<String> = sub
            .clone()
            .filter(|&j| nodes[j].kind == UIA_TextControlTypeId.0)
            .map(|j| normalize(&nodes[j].name))
            .filter(|t| looks_like_name(t) && !YOU.contains(&t.to_lowercase().as_str()))
            .collect();
        names.sort();
        names.dedup();
        let me = std::iter::once(i)
            .chain(sub.clone())
            .any(|j| has_class(&nodes[j].class, &own))
            || ancestors(nodes, i).any(|j| has_class(&nodes[j].class, &own));
        let speaking = sub
            .clone()
            .any(|j| has_class(&nodes[j].class, &speaking_cls))
            || has_class(&nodes[i].class, &speaking_cls);
        if let [name] = names.as_slice() {
            out.push(Participant {
                name: name.clone(),
                speaking,
                unmuted: None,
                me,
                signal: if speaking { "classe" } else { "" },
            });
        }
        i = sub.end.max(i + 1); // riquadros não se encaixam uns nos outros
    }
    let known: Vec<String> = out.iter().map(|p| p.name.clone()).collect();
    for n in nodes.iter().filter(|n| n.kind == UIA_ButtonControlTypeId.0) {
        let label = normalize(&n.name);
        let l = label.to_lowercase();
        if !(l.contains("microphone") || l.contains("microfone") || l.contains("micrófono")) {
            continue;
        }
        let english = label
            .get(..5)
            .filter(|p| p.eq_ignore_ascii_case("mute "))
            .and_then(|_| label[5..].strip_suffix("'s microphone"))
            .map(str::to_string);
        let name = english.or_else(|| {
            known
                .iter()
                .filter(|c| label.contains(c.as_str()))
                .max_by_key(|c| c.len())
                .cloned()
        });
        if let Some(name) = name.filter(|n| looks_like_name(n)) {
            out.push(Participant {
                name,
                speaking: false,
                unmuted: Some(true),
                me: false,
                signal: "",
            });
        }
    }
    for n in nodes {
        let t = normalize(&n.name);
        if let Some(name) = t
            .strip_suffix(" is speaking")
            .or_else(|| t.strip_suffix(" está a falar"))
        {
            if looks_like_name(name) {
                out.push(Participant {
                    name: name.to_string(),
                    speaking: true,
                    unmuted: Some(true),
                    me: false,
                    signal: "texto",
                });
            }
        }
    }
    out
}

fn ancestors(nodes: &[Node], i: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(nodes[i].parent.map(|p| p as usize), move |&j| {
        nodes[j].parent.map(|p| p as usize)
    })
}

/// Junta entradas da mesma pessoa (riquadro + lista de participantes), mantendo os sinais positivos.
fn merge(v: Vec<Participant>) -> Vec<Participant> {
    let mut out: Vec<Participant> = Vec::new();
    for p in v {
        if let Some(q) = out
            .iter_mut()
            .find(|q| q.name.eq_ignore_ascii_case(&p.name))
        {
            if p.speaking && !q.speaking {
                q.speaking = true;
                q.signal = p.signal;
            }
            q.unmuted = match (q.unmuted, p.unmuted) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), _) | (_, Some(false)) => Some(false),
                _ => None,
            };
            q.me |= p.me;
        } else {
            out.push(p);
        }
    }
    out
}

/// Sem marca explícita de ninguém: se só um dos outros tem o microfone ligado, é ele que se ouve.
fn eliminate(mut v: Vec<Participant>) -> Vec<Participant> {
    if v.iter().any(|p| p.speaking && !p.me) {
        return v;
    }
    let on: Vec<usize> = (0..v.len())
        .filter(|&i| !v[i].me && v[i].unmuted == Some(true))
        .collect();
    if let [only] = on.as_slice() {
        v[*only].speaking = true;
        v[*only].signal = "eliminação";
    }
    v
}


/// Nomes de quem a janela da reunião mostra a falar agora (vazio se não há reunião ou ninguém
/// fala). Não inclui a própria pessoa.
#[allow(dead_code)]
pub fn speaking_now() -> Vec<String> {
    match Reader::new() {
        Ok(reader) => speaking_names(&reader),
        Err(e) => {
            eprintln!("names: UI Automation indisponível ({e})");
            Vec::new()
        }
    }
}

fn speaking_names(reader: &Reader) -> Vec<String> {
    let (_, people) = reader.read();
    let mut names: Vec<String> = Vec::new();
    for p in people.into_iter().filter(|p| p.speaking && !p.me) {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
            names.push(p.name);
        }
    }
    names
}

/// Uma amostra da linha do tempo.
#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub at_ms: u64,
    pub names: Vec<String>,
}

/// Thread que lê quem fala a cada ~800 ms até `stop`, e devolve as amostras (`at_ms` desde `started`).
/// `on_sample` recebe cada amostra assim que é lida (para a transcrição ao vivo).
pub fn watch(
    started: Instant,
    stop: Arc<AtomicBool>,
    on_sample: Box<dyn Fn(&Sample) + Send>,
) -> std::thread::JoinHandle<Vec<Sample>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let reader = match Reader::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("names: UI Automation indisponível ({e})");
                return out;
            }
        };
        while !stop.load(Ordering::SeqCst) {
            let t0 = started.elapsed();
            let began = Instant::now();
            let names = speaking_names(&reader);
            let took = began.elapsed();
            let s = Sample {
                // A leitura pode demorar: o instante é o meio dela.
                at_ms: ((t0 + started.elapsed()) / 2).as_millis() as u64,
                names,
            };
            on_sample(&s);
            out.push(s);
            // Leituras lentas pesam na app da reunião: espaça mais (até 8 s).
            let pause = if took > Duration::from_secs(1) {
                (took * 3).min(Duration::from_secs(8))
            } else {
                POLL
            };
            let end = Instant::now() + pause;
            while !stop.load(Ordering::SeqCst) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_a_meeting_window_the_chat_window_is_not_read() {
        let w = |title: &str| MeetingWindow { hwnd: HWND::default(), class: "TeamsWebView".into(), title: title.into(), app: App::Teams, minimized: false };
        let titles = |v: Vec<MeetingWindow>| v.into_iter().map(|w| w.title).collect::<Vec<_>>();
        assert_eq!(
            titles(only_meetings(vec![w("Chat | Microsoft Teams"), w("Reunião semanal | Microsoft Teams")])),
            vec!["Reunião semanal | Microsoft Teams"],
            "com a reunião aberta, o chat fica de fora"
        );
        assert_eq!(titles(only_meetings(vec![w("Chat | Microsoft Teams")])), vec!["Chat | Microsoft Teams"], "sem reunião, fica o que há");
    }

    #[test]
    #[ignore = "lê as janelas reais; não precisa de reunião aberta"]
    fn real_speaking_now_runs() {
        let t = Instant::now();
        let n = speaking_now().len();
        println!("nomes devolvidos: {n}, em {} ms", t.elapsed().as_millis());
    }

    #[test]
    fn watch_returns_at_once_when_already_stopped() {
        let stop = Arc::new(AtomicBool::new(true));
        let v = watch(Instant::now(), stop, Box::new(|_| {})).join().unwrap();
        assert!(v.is_empty());
    }


    fn node(
        depth: u16,
        parent: Option<u32>,
        kind: UIA_CONTROLTYPE_ID,
        name: &str,
        class: &str,
    ) -> Node {
        Node {
            depth,
            parent,
            kind: kind.0,
            name: name.into(),
            class: class.into(),
            ..Default::default()
        }
    }

    #[test]
    fn teams_tile_with_speaking_outline() {
        let nodes = vec![
            node(0, None, UIA_GroupControlTypeId, "", ""),
            node(
                1,
                Some(0),
                UIA_MenuItemControlTypeId,
                "Rossi, Mario, Context menu is available",
                "",
            ),
            node(
                2,
                Some(1),
                UIA_GroupControlTypeId,
                "",
                "fui-x vdi-frame-occlusion",
            ),
            node(2, Some(1), UIA_TextControlTypeId, "Rossi", ""),
            node(2, Some(1), UIA_TextControlTypeId, "Rossi, Mario", ""),
            node(
                1,
                Some(0),
                UIA_MenuItemControlTypeId,
                "Ana Lima, Muted, Context menu is available",
                "",
            ),
            node(2, Some(5), UIA_GroupControlTypeId, "", "fui-x"),
            node(2, Some(5), UIA_TextControlTypeId, "Ana Lima", ""),
            node(
                1,
                Some(0),
                UIA_MenuItemControlTypeId,
                "Partilhar, Ctrl+Shift+E",
                "",
            ),
        ];
        let p = parse_teams(&nodes);
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].name.as_str(), p[0].speaking, p[0].signal),
            ("Rossi, Mario", true, "classe")
        );
        assert_eq!(
            (p[1].name.as_str(), p[1].speaking, p[1].unmuted),
            ("Ana Lima", false, Some(false))
        );
    }

    #[test]
    fn zoom_participant_list() {
        let nodes = vec![
            node(
                0,
                None,
                UIA_WindowControlTypeId,
                "Participants (4)",
                "zPlistWndClass",
            ),
            node(
                1,
                Some(0),
                UIA_ListItemControlTypeId,
                "Crispy Chris,(Co-host, me), Computer audio unmuted,Video on",
                "",
            ),
            node(
                1,
                Some(0),
                UIA_ListItemControlTypeId,
                "UsherBot,(Host), No Audio Connected,Video on",
                "",
            ),
            node(
                1,
                Some(0),
                UIA_ListItemControlTypeId,
                "Laura (usher),(Co-host), Telephone muted,Video off",
                "",
            ),
            node(
                1,
                Some(0),
                UIA_ListItemControlTypeId,
                "Terri H, Computer audio unmuted,Video on",
                "",
            ),
        ];
        let p = eliminate(merge(parse_zoom(&nodes)));
        let summary: Vec<(&str, bool, Option<bool>, bool)> = p
            .iter()
            .map(|p| (p.name.as_str(), p.speaking, p.unmuted, p.me))
            .collect();
        assert_eq!(
            summary,
            [
                ("Crispy Chris", false, Some(true), true),
                ("UsherBot", false, Some(false), false),
                ("Laura (usher)", false, Some(false), false),
                ("Terri H", true, Some(true), false),
            ]
        );
    }

    #[test]
    fn zoom_explicit_active_speaker() {
        let nodes = vec![node(
            0,
            None,
            UIA_PaneControlTypeId,
            "Gui Lima, Computer audio unmuted, Video on, active speaker",
            "",
        )];
        let p = parse_zoom(&nodes);
        assert_eq!((p[0].name.as_str(), p[0].speaking), ("Gui Lima", true));
    }

    #[test]
    fn meet_classes_and_mute_button() {
        let nodes = vec![
            node(0, None, UIA_DocumentControlTypeId, "Meet", ""),
            node(1, Some(0), UIA_GroupControlTypeId, "", "dkjMxf"),
            node(2, Some(1), UIA_GroupControlTypeId, "", "kssMZb"),
            node(2, Some(1), UIA_TextControlTypeId, "Ahmed Ali", ""),
            node(1, Some(0), UIA_GroupControlTypeId, "", "dkjMxf aGWPv"),
            node(2, Some(4), UIA_TextControlTypeId, "Eduardo", ""),
            node(
                1,
                Some(0),
                UIA_ButtonControlTypeId,
                "Mute Zaid\u{2019}s microphone",
                "",
            ),
        ];
        let p = merge(parse_meet(&nodes));
        assert_eq!((p[0].name.as_str(), p[0].speaking), ("Ahmed Ali", true));
        assert!(p[1].me);
        assert_eq!((p[2].name.as_str(), p[2].unmuted), ("Zaid", Some(true)));
    }

    #[test]
    fn a_name_does_not_trigger_the_state() {
        let nodes = vec![
            node(
                0,
                None,
                UIA_MenuItemControlTypeId,
                "Falando Silva, Muted",
                "",
            ),
            node(1, Some(0), UIA_TextControlTypeId, "Falando Silva", ""),
        ];
        assert!(!parse_teams(&nodes)[0].speaking);
    }

    #[test]
    fn teams_chat_list_is_not_a_participant() {
        let nodes = vec![
            node(
                0,
                None,
                UIA_TreeItemControlTypeId,
                "Ana Lima, Disponível, olá, está a falar comigo?, 10:32",
                "",
            ),
            node(1, Some(0), UIA_TextControlTypeId, "Ana Lima", ""),
            node(
                0,
                None,
                UIA_TreeItemControlTypeId,
                "Rui Sá, Organizer, Muted",
                "",
            ),
            node(1, Some(2), UIA_TextControlTypeId, "Rui Sá", ""),
        ];
        let p = parse_teams(&nodes);
        assert!(
            p.iter().all(|x| x.name != "Ana Lima"),
            "uma mensagem de chat (mesmo a dizer \"está a falar\") não é participante: {p:?}"
        );
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].unmuted), ("Rui Sá", Some(false)));
    }

    #[test]
    fn classifies_windows() {
        assert_eq!(
            classify(
                "chrome.exe",
                "Chrome_WidgetWin_1",
                "meet.google.com está a partilhar uma janela."
            ),
            None
        );
        assert_eq!(
            classify(
                "chrome.exe",
                "Chrome_WidgetWin_1",
                "Meet - abc-defg-hij - Google Chrome"
            ),
            Some(App::Meet)
        );
        assert_eq!(
            classify(
                "msedge.exe",
                "Chrome_WidgetWin_1",
                "Meet – Diária - Microsoft Edge"
            ),
            Some(App::Meet)
        );
        assert_eq!(
            classify("ms-teams.exe", "TeamsWebView", "Reunião | Microsoft Teams"),
            Some(App::Teams)
        );
        assert_eq!(
            classify("zoom.exe", "ZPContentViewWndClass", "Zoom Meeting"),
            Some(App::Zoom)
        );
        assert_eq!(
            classify("zoom.exe", "ZPPTMainFrmWndClassEx", "Zoom Workplace"),
            None
        );
        assert_eq!(
            classify(
                "chrome.exe",
                "Chrome_WidgetWin_1",
                "YouTube - Google Chrome"
            ),
            None
        );
    }


    #[test]
    fn terms_match_whole_words_only() {
        assert!(contains_term("ana, a falar", "a falar"));
        assert!(!contains_term("prima para falar", "a falar"));
        assert!(contains_term("computer audio muted", "muted"));
        assert!(!contains_term("computer audio unmuted", "muted"));
        assert!(contains_term("chris,(co-host, me), x", ", me)"));
        assert!(!says_speaking(", prima para falar"));
        assert_eq!(muted_state(", Computer audio unmuted"), Some(false));
        assert_eq!(muted_state(", Telephone muted"), Some(true));
    }

    #[test]
    fn zoom_names_with_commas_and_chat_lines() {
        let nodes = vec![
            node(
                0,
                None,
                UIA_ListItemControlTypeId,
                "Rossi, Mario,(Host), Computer audio unmuted,Video on",
                "",
            ),
            node(
                0,
                None,
                UIA_TextControlTypeId,
                "Pedro: liga-me pelo telephone, computer audio está mau",
                "",
            ),
            node(
                0,
                None,
                UIA_ListItemControlTypeId,
                "Ana Lima, Telephone muted,Video off",
                "",
            ),
        ];
        let p = parse_zoom(&nodes);
        let names: Vec<&str> = p.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, vec!["Rossi, Mario", "Ana Lima"], "o chat não entra");
        assert_eq!(p[0].unmuted, Some(true));
        assert_eq!(p[1].unmuted, Some(false));
    }
}
