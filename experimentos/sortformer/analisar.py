"""Compara as saídas (pasta resultados) com verdade.json.
Uso: python -I -X utf8 analisar.py"""
import json, re, unicodedata, itertools, collections, os
R = os.path.expanduser(r'~\tpyo-mcp-testes\resultados')
V = json.load(open(os.path.expanduser(r'~\tpyo-mcp-testes\4vozes\verdade.json'), encoding='utf-8-sig'))
STEP = 0.1

def norm(t):
    t = unicodedata.normalize('NFD', t.lower())
    t = ''.join(c for c in t if unicodedata.category(c) != 'Mn')
    return re.findall(r"[a-z0-9]+", t)

def ler(nome):
    p = os.path.join(R, nome + '.txt')
    return open(p, encoding='utf-8').read().splitlines() if os.path.exists(p) else None

# ---- leitores: devolvem (segmentos [(ini, fim, rotulo|None)], palavras [(t, rotulo, palavra)])
def seg_diar(linhas):
    segs = []
    for l in linhas:
        c = l.split('\t')
        if c[0] == 'SEG': segs.append((float(c[1]), float(c[2]), int(c[3])))
    return segs, []

def seg_mt(linhas):
    ws = []
    for l in linhas:
        c = l.split('\t')
        if c[0] == 'WORD': ws.append((float(c[2]), float(c[3]), int(c[1]), c[4]))
    ws.sort()
    segs = []
    for a, b, s, w in ws:
        segs.append((a, a + min(max(b - a, 0.2), 0.6), s))
    pal = [((a + b) / 2, s, w) for a, b, s, w in ws]
    return segs, pal

def espalhar(ini, fim, spk, texto):
    ws = texto.split()
    n = max(len(ws), 1)
    return [(ini + (i + .5) * (fim - ini) / n, spk, w) for i, w in enumerate(ws)]

def seg_tdt(linhas):
    segs, pal = [], []
    for l in linhas:
        c = l.split('\t')
        if c[0] == 'UTT':
            a, b, s = float(c[2]), float(c[3]), int(c[1])
            segs.append((a, b, s)); pal += espalhar(a, b, s, c[4])
    return segs, pal

def seg_atual(linhas):
    itens = []
    for l in linhas:
        m = re.match(r'\[(\d+):(\d+)\] Online(?: – Pessoa (\d+))?: (.*)', l)
        if m:
            itens.append((int(m[1]) * 60 + int(m[2]), int(m[3]) if m[3] else None, m[4]))
    segs, pal = [], []
    for i, (t, s, tx) in enumerate(itens):
        fim = itens[i + 1][0] if i + 1 < len(itens) else t + 6
        segs.append((t, fim, s)); pal += espalhar(t, fim, s, tx)
    return segs, pal

def quadros(segs):
    d = collections.defaultdict(set)
    for a, b, s in segs:
        if s is None: continue
        i = int(a / STEP)
        while i * STEP < b:
            d[i].add(s); i += 1
    return d

def tempo(sistema_segs):
    h = quadros(sistema_segs)
    tr = collections.defaultdict(list)  # quadro -> verdade
    tot = 0
    for t in V:
        i = int(t['inicio'] / STEP)
        while i * STEP < t['fim']:
            tr[i] = t['falante']; i += 1
    rotulos = sorted({r for s in h.values() for r in s})
    falantes = ['A', 'B', 'C', 'D']
    melhor = (-1, None)
    for perm in itertools.permutations(falantes + [None] * len(rotulos), len(rotulos)):
        m = dict(zip(rotulos, perm))
        ok = sum(1 for i, f in tr.items() if any(m.get(r) == f for r in h.get(i, ())))
        if ok > melhor[0]: melhor = (ok, m)
    com = sum(1 for i in tr if h.get(i))
    return len(tr) * STEP, melhor[0] / len(tr) * 100, com / len(tr) * 100, melhor[1]

def texto(palavras):
    res = {'pt': [], 'en': []}
    for t in V:
        ref = collections.Counter(norm(t['texto']))
        hyp = collections.Counter()
        for tm, s, w in palavras:
            if t['inicio'] - 0.3 <= tm <= t['fim'] + 0.3:
                hyp.update(norm(w))
        acertos = sum(min(n, hyp[w]) for w, n in ref.items())
        res[t['idioma']].append(acertos / sum(ref.values()) * 100)
    return {k: sum(v) / len(v) for k, v in res.items()}

def contar(segs):
    d = collections.Counter()
    for a, b, s in segs:
        if s is not None: d[s] += b - a
    return d

print('=== Sintético (4 vozes, 14 turnos, %.1f s de fala)' % sum(t['fim'] - t['inicio'] for t in V))
sist = [('Sortformer v3 offline', 'sint-diar-v3-offline', seg_diar), ('Sortformer v3 low (1,04 s)', 'sint-diar-v3-low', seg_diar),
        ('Multitalker streaming (en)', 'sint-mt-streaming', seg_mt), ('Multitalker streaming low', 'sint-mt-streaming-low', seg_mt),
        ('Multitalker TDT (25 idiomas)', 'sint-tdt', seg_tdt), ('Atual tpyo-mcp', 'sint-atual', seg_atual)]
for nome, f, fn in sist:
    l = ler(f)
    if l is None: print(nome, 'sem resultado'); continue
    segs, pal = fn(l)
    ct = contar(segs)
    tot, certo, com, mp = tempo(segs)
    linha = '%-30s falantes(>=3 s)=%d (rótulos=%d) tempo certo=%.0f%% com rótulo=%.0f%%' % (nome, sum(1 for v in ct.values() if v >= 3), len(ct), certo, com)
    if pal:
        t = texto(pal); linha += ' | palavras certas pt=%.0f%% en=%.0f%%' % (t['pt'], t['en'])
    print(linha)
    print('    mapa', mp)

print('\n=== Real (podcast, inglês, 300 s)')
for nome, f, fn in [('Sortformer v3 offline', 'real-diar-v3-offline', seg_diar), ('Sortformer v3 low', 'real-diar-v3-low', seg_diar),
                    ('Multitalker streaming', 'real-mt-streaming', seg_mt), ('Multitalker TDT', 'real-tdt', seg_tdt), ('Atual tpyo-mcp', 'real-atual', seg_atual)]:
    l = ler(f)
    if l is None: print(nome, 'sem resultado'); continue
    segs, pal = fn(l)
    ct = contar(segs)
    print('%-24s rótulos=%s palavras=%d' % (nome, {k: round(v) for k, v in sorted(ct.items())}, len(pal)))
