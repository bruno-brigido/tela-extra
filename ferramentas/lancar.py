#!/usr/bin/env python3
"""Gera uma versão completa: python3 ferramentas/lancar.py 1.5.0
Antes, descreva a versão no topo de mudancas.json. O script espalha o número, compila tudo,
assina o manifesto e deixa em publicar/ os arquivos da Release v<versão> do GitHub."""
import hashlib, json, os, re, shutil, subprocess, sys
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__))); os.chdir(R)
v = sys.argv[1]; assert re.fullmatch(r'\d+\.\d+\.\d+', v)
M = json.load(open('mudancas.json', encoding='utf-8'))
assert M[0]['versao'] == v, 'descreva esta versão em mudancas.json'
def troca(arq, *pares):
    s = open(arq, encoding='utf-8').read()
    for a, b in pares:
        s, n = re.subn(a, b, s, flags=re.M); assert n, (arq, a)
    open(arq, 'w', encoding='utf-8').write(s)
cod = sum(int(x) * k for x, k in zip(v.split('.'), (10000, 100, 1)))
troca('servidor/Cargo.toml', (r'\A(\[package\]\nname = "telaextra"\nversion = )"[^"]+"', rf'\1"{v}"'))
troca('servidor/res/app.rc', (r'\d+\.\d+\.\d+', v), (r'(VERSION) \d+,\d+,\d+,0', rf'\1 {v.replace(".", ",")},0'))
troca('instalador/instalador.nsi', (r'(VIProductVersion|"FileVersion"|"DisplayVersion") "[\d.]+"', lambda m: f'{m[1]} "{v}{".0" if m[1][0] == "V" else ""}"'))
troca('android/AndroidManifest.xml', (r'versionCode="\d+" android:versionName="[^"]+"', f'versionCode="{cod}" android:versionName="{v}"'))
troca('LEIA-ME.md', (r'\A# Tela Extra .*', f'# Tela Extra {v}'))
os.makedirs('android/assets', exist_ok=True); shutil.copy('mudancas.json', 'android/assets/mudancas.json')
def roda(*c, **k): subprocess.run(c, check=True, **k)
roda('bash', 'android/compilar.sh')
roda('cargo', 'build', '--release', '--target', 'x86_64-pc-windows-gnu', cwd='servidor')
roda('makensis', '-V2', 'instalador.nsi', cwd='instalador')
P = 'publicar'; shutil.rmtree(P, ignore_errors=True); os.makedirs(P)
shutil.copy('instalador/TelaExtra-Instalador.exe', P); shutil.copy('android/TelaExtra.apk', P)
def inf(n): d = open(f'{P}/{n}', 'rb').read(); return {'sha256': hashlib.sha256(d).hexdigest(), 'tamanho': len(d)}
json.dump({'versao': v, 'codigo': cod, 'windows': inf('TelaExtra-Instalador.exe'), 'android': inf('TelaExtra.apk'), 'mudancas': M}, open(f'{P}/atualizacao.json', 'w', encoding='utf-8'), ensure_ascii=False, indent=1)
roda('openssl', 'pkeyutl', '-sign', '-rawin', '-inkey', 'chave/atualizacao.pem', '-in', f'{P}/atualizacao.json', '-out', '/tmp/sig.bin')
open(f'{P}/atualizacao.sig', 'w').write(open('/tmp/sig.bin', 'rb').read().hex())
T = {'novo': 'Novo', 'corrigido': 'Corrigido', 'mudou': 'Mudou'}
nota = lambda m: '\n'.join(f"- **{T[i['tipo']]}:** {i['texto']}" for i in m['itens'])
open(f'{P}/texto-da-release.md', 'w', encoding='utf-8').write(nota(M[0]) + '\n')
open('ALTERACOES.md', 'w', encoding='utf-8').write('# Histórico de alterações\n\n' + '\n\n'.join(f"## {m['versao']} ({m['data']})\n\n{nota(m)}" for m in M) + '\n')
print('pronto:', os.listdir(P))
