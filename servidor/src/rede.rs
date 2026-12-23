//! Conexão com os aparelhos: descoberta, TLS, autorização e sessão de vídeo.
use crate::captura::{self, Dda, Falha, Fonte, Forma, Gdi, Seta};
use crate::comum::*;
use crate::monitor::{self, Virtual};
use crate::video::{caber, Alvo, Codificador, Pacote};
use rustls::{ServerConfig, ServerConnection};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod tipo {
    pub const C_OLA: u8 = 1; pub const C_TOQUE: u8 = 2; pub const C_CHAVE: u8 = 4; pub const C_ACK: u8 = 5; pub const C_TCHAU: u8 = 6; pub const C_LIMITE: u8 = 7; pub const C_AVISO: u8 = 9;
    pub const S_ESTADO: u8 = 1; pub const S_CONFIG: u8 = 2; pub const S_VIDEO: u8 = 3; pub const S_FORMA: u8 = 4; pub const S_POS: u8 = 5; pub const S_TCHAU: u8 = 7; pub const S_VIVO: u8 = 8;
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Ola { versao: u32, nome: String, #[serde(default)] modelo: String, largura: u32, altura: u32, hz: u32, chave: String, max_lado: u32, max_area: u32, #[serde(default = "sem_limite")] max_curto: u32, #[serde(default)] cabo: bool }
fn sem_limite() -> u32 { 8192 }

// ------------------------------------------------------------------ TLS com leitura e escrita simultâneas

struct Canal { tcp: TcpStream, tls: Mutex<ServerConnection>, saida: Mutex<()>, vivo: AtomicBool }

impl Canal {
    fn novo(mut tcp: TcpStream, cfg: Arc<ServerConfig>) -> Res<Canal> {
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_secs(6)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(6)))?;
        let mut tls = ServerConnection::new(cfg)?;
        tls.set_buffer_limit(None);
        let ini = Instant::now();
        while tls.is_handshaking() {
            if ini.elapsed() > Duration::from_secs(8) { return Err("tempo esgotado".into()); }
            tls.complete_io(&mut tcp)?;
        }
        Ok(Canal { tcp, tls: Mutex::new(tls), saida: Mutex::new(()), vivo: AtomicBool::new(true) })
    }
    fn escoar(&self, partes: &[&[u8]]) -> Res<()> {
        let _s = trava(&self.saida);
        let mut b = Vec::with_capacity(partes.iter().map(|p| p.len()).sum::<usize>() * 101 / 100 + 256);
        {
            let mut t = trava(&self.tls);
            for p in partes { t.writer().write_all(p)?; }
            while t.wants_write() { t.write_tls(&mut b)?; }
        }
        if let Err(e) = (&self.tcp).write_all(&b) { self.fechar(); return Err(e.into()); }
        Ok(())
    }
    fn enviar(&self, tipo: u8, partes: &[&[u8]]) -> Res<()> {
        let n = partes.iter().map(|p| p.len()).sum::<usize>() as u32;
        let t = n.to_be_bytes();
        let mut v: Vec<&[u8]> = Vec::with_capacity(partes.len() + 1);
        let cab = [tipo, t[0], t[1], t[2], t[3]];
        v.push(&cab);
        v.extend_from_slice(partes);
        self.escoar(&v)
    }
    fn estado(&self, estado: &str, msg: &str) -> Res<()> {
        self.enviar(tipo::S_ESTADO, &[serde_json::json!({"estado": estado, "msg": msg}).to_string().as_bytes()])
    }
    fn fechar(&self) { self.vivo.store(false, SeqCst); let _ = self.tcp.shutdown(std::net::Shutdown::Both); }
    /// Lê mais dados e devolve o texto claro em `o`.
    fn receber(&self, bruto: &mut [u8], o: &mut Vec<u8>) -> Res<()> {
        let n = (&self.tcp).read(bruto)?;
        if n == 0 { return Err("conexão encerrada".into()); }
        let mut r = &bruto[..n];
        let quer = {
            let mut t = trava(&self.tls);
            while !r.is_empty() {
                t.read_tls(&mut r)?;
                t.process_new_packets()?;
                let mut b = [0u8; 4096];
                loop {
                    match t.reader().read(&mut b) {
                        Ok(0) => break,
                        Ok(k) => o.extend_from_slice(&b[..k]),
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            t.wants_write()
        };
        if quer { self.escoar(&[])?; }
        Ok(())
    }
}

fn quadro(b: &mut Vec<u8>) -> Res<Option<(u8, Vec<u8>)>> {
    if b.len() < 5 { return Ok(None); }
    let n = u32::from_be_bytes([b[1], b[2], b[3], b[4]]) as usize;
    if n > 65536 { return Err("quadro inválido".into()); }
    if b.len() < 5 + n { return Ok(None); }
    let r = (b[0], b[5..5 + n].to_vec());
    b.drain(..5 + n);
    Ok(Some(r))
}

fn certificado() -> Res<Arc<ServerConfig>> {
    let (pc, pk) = (pasta().join("certificado.der"), pasta().join("chave.der"));
    if !pc.exists() || !pk.exists() {
        let c = rcgen::generate_simple_self_signed(vec!["telaextra.local".into()])?;
        std::fs::write(&pk, c.signing_key.serialize_der())?;
        std::fs::write(&pc, c.cert.der())?;
    }
    // Só administradores e o sistema leem a chave (S-1-5-32-544 e S-1-5-18).
    ocultar(std::process::Command::new("icacls").arg(&pk).args(["/inheritance:r", "/grant:r", "*S-1-5-32-544:F", "*S-1-5-18:F"])).output().ok();
    let k = rustls::pki_types::PrivatePkcs8KeyDer::from(std::fs::read(&pk)?);
    #[allow(deprecated)]
    let prov = Arc::new(rustls::crypto::ring::default_provider());
    Ok(Arc::new(ServerConfig::builder_with_provider(prov).with_safe_default_protocol_versions()?.with_no_client_auth()
        .with_single_cert(vec![std::fs::read(&pc)?.into()], k.into())?))
}

pub fn ocultar(c: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000)
}

pub fn nome_pc() -> String { std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Computador".into()) }

pub fn iniciar() -> Res<()> {
    let cfg = certificado()?;
    let l = TcpListener::bind(("0.0.0.0", PORTA)).map_err(|e| format!("A porta {PORTA} está em uso ou bloqueada: {e}"))?;
    std::thread::spawn(|| {
        let r = (|| -> Res<()> {
            let s = UdpSocket::bind(("0.0.0.0", PORTA))?;
            let mut b = [0u8; 256];
            loop {
                let Ok((n, de)) = s.recv_from(&mut b) else { std::thread::sleep(Duration::from_millis(50)); continue };
                if &b[..n] == b"TELAEXTRA?1" { let _ = s.send_to(format!("TELAEXTRA!1|{}", nome_pc()).as_bytes(), de); }
            }
        })();
        if let Err(e) = r { log(format!("descoberta na rede: {e}")); }
    });
    std::thread::spawn(limpar_guardados);
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            if app().conexoes.load(SeqCst) >= 32 { continue; }
            let cfg = cfg.clone();
            app().conexoes.fetch_add(1, SeqCst);
            std::thread::spawn(move || {
                struct Conta;
                impl Drop for Conta { fn drop(&mut self) { app().conexoes.fetch_sub(1, SeqCst); } }
                let _c = Conta;
                let de = c.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                // Conexões que fecham sem falar nada são só o aplicativo verificando o cabo.
                let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
                if !matches!(c.peek(&mut [0u8; 1]), Ok(1)) { return; }
                match Canal::novo(c, cfg) {
                    Ok(k) => atender(Arc::new(k), de),
                    Err(e) => log(format!("{de}: {e}")),
                }
            });
        }
    });
    Ok(())
}

// ------------------------------------------------------------------ monitores guardados entre reconexões

type Guardados = Mutex<HashMap<String, (Virtual, Instant)>>;
fn guardados() -> &'static Guardados {
    static G: std::sync::OnceLock<Guardados> = std::sync::OnceLock::new();
    G.get_or_init(Default::default)
}
fn limpar_guardados() {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut velhos = vec![];
        {
            let mut g = trava(guardados());
            let ks: Vec<String> = g.iter().filter(|(_, v)| v.1.elapsed() > Duration::from_secs(20)).map(|(k, _)| k.clone()).collect();
            for k in ks { velhos.extend(g.remove(&k)); }
        }
        drop(velhos); // remove do Windows fora da trava
    }
}

// ------------------------------------------------------------------ atendimento

struct Entrada { ack: AtomicU32, chave: AtomicBool, area: AtomicU32, tchau: AtomicBool, ret: Mutex<Option<monitor::Modo>> }

static ATIVAS: Mutex<Vec<(String, Arc<Canal>)>> = Mutex::new(vec![]);

/// Derruba as conexões sem despedida: os aparelhos reconectam sozinhos com a opção nova.
pub fn reconectar_todos() {
    for a in trava(&ATIVAS).iter() { a.1.fechar(); }
    let g = std::mem::take(&mut *trava(guardados()));
    std::thread::spawn(move || drop(g));
}

fn atender(c: Arc<Canal>, de: String) {
    let mut b = vec![];
    let mut bruto = vec![0u8; 16384];
    let ola: Ola = loop {
        match quadro(&mut b) {
            Ok(Some((tipo::C_OLA, d))) => match serde_json::from_slice(&d) { Ok(o) => break o, Err(e) => { log(format!("{de}: {e}")); return c.fechar(); } },
            Ok(Some(_)) => {}
            Ok(None) => if c.receber(&mut bruto, &mut b).is_err() { return c.fechar(); },
            Err(_) => return c.fechar(),
        }
    };
    let ok = ola.versao == 1 && (320..=8192).contains(&ola.largura) && (240..=8192).contains(&ola.altura) && ola.chave.len() == 64 && ola.max_lado >= 320 && ola.max_curto >= 240 && ola.max_area >= 320 * 240;
    if !ok { let _ = c.estado("fim", "Atualize o aplicativo e o programa do computador para a mesma versão."); std::thread::sleep(Duration::from_millis(300)); return c.fechar(); }
    log(format!("{de}: {} ({}) {}x{}@{} decodifica até {}x{} / {}", ola.nome, ola.modelo, ola.largura, ola.altura, ola.hz, ola.max_lado, ola.max_curto, ola.max_area));

    let ent = Arc::new(Entrada { ack: AtomicU32::new(0), chave: AtomicBool::new(false), area: AtomicU32::new(ola.max_area), tchau: AtomicBool::new(false), ret: Mutex::new(None) });
    // sinal de vida nos dois sentidos
    let k = c.clone();
    std::thread::spawn(move || while k.vivo.load(SeqCst) { if k.enviar(tipo::S_VIVO, &[]).is_err() { break; } std::thread::sleep(Duration::from_millis(1500)); });
    // leitura
    let (k, e2) = (c.clone(), ent.clone());
    std::thread::spawn(move || {
        static SEQ: AtomicU32 = AtomicU32::new(1);
        let eu = SEQ.fetch_add(1, SeqCst);
        'f: while k.vivo.load(SeqCst) {
            loop {
                match quadro(&mut b) {
                    Ok(Some((t, d))) => {
                        let n = || d.get(..4).map(|x| u32::from_be_bytes(x.try_into().unwrap())).unwrap_or(0);
                        match t {
                            tipo::C_ACK => e2.ack.store(n(), SeqCst),
                            tipo::C_CHAVE => e2.chave.store(true, SeqCst),
                            tipo::C_LIMITE => { log(format!("aparelho pediu vídeo menor: {}", n())); e2.area.store(n().max(76800), SeqCst) }
                            tipo::C_AVISO => { let t = String::from_utf8_lossy(&d); log(format!("aparelho: {}", t.chars().filter(|c| !c.is_control()).take(300).collect::<String>())) }
                            tipo::C_TCHAU => { e2.tchau.store(true, SeqCst); break 'f; }
                            tipo::C_TOQUE => if let Some(m) = *trava(&e2.ret) { crate::toque::receber(eu, m, &d); },
                            _ => {}
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break 'f,
                }
            }
            if k.receber(&mut bruto, &mut b).is_err() { break; }
        }
        crate::toque::soltar(eu);
        k.fechar();
    });

    if !autorizado(&c, &ola) { std::thread::sleep(Duration::from_millis(400)); return c.fechar(); }

    let _ = c.estado("pc", &nome_pc());

    // Uma sessão por aparelho: a nova substitui a antiga.
    let velho = { let mut a = trava(&ATIVAS); let v = a.iter().find(|x| x.0 == ola.chave).map(|x| x.1.clone()); a.push((ola.chave.clone(), c.clone())); v };
    if let Some(v) = velho {
        v.fechar();
        for _ in 0..100 { if !trava(&ATIVAS).iter().any(|x| Arc::ptr_eq(&x.1, &v)) { break; } std::thread::sleep(Duration::from_millis(50)); }
    }
    let s = Arc::new(Sessao { nome: ola.nome.clone(), cabo: ola.cabo, info: Mutex::new(Info { situacao: "Criando o monitor…".into(), ..Default::default() }), comando: Mutex::new(Comando::Nenhum) });
    trava(&app().sessoes).push(s.clone());
    redesenhar();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sessao(&c, &ola, &ent, &s)));
    match r {
        Ok(Ok(())) => {}
        Ok(Err(e)) => { log(format!("{}: {e}", ola.nome)); if c.vivo.load(SeqCst) { let _ = c.estado("fim", &e.to_string()); std::thread::sleep(Duration::from_millis(400)); } }
        Err(_) => { log(format!("{}: falha interna", ola.nome)); let _ = c.estado("fim", "Erro interno no computador. Veja o registro do Tela Extra."); std::thread::sleep(Duration::from_millis(400)); }
    }
    c.fechar();
    trava(&ATIVAS).retain(|x| !Arc::ptr_eq(&x.1, &c));
    trava(&app().sessoes).retain(|x| !Arc::ptr_eq(x, &s));
    log(format!("{}: sessão encerrada", ola.nome));
    redesenhar();
}

fn autorizado(c: &Canal, o: &Ola) -> bool {
    let conhecido = trava(&app().cfg).aparelhos.contains_key(&o.chave);
    if !conhecido {
        if c.estado("aprovar", "").is_err() { return false; }
        let p = Arc::new(Pedido { nome: o.nome.clone(), modelo: o.modelo.clone(), codigo: codigo(&o.chave), cabo: o.cabo, resposta: Mutex::new(None) });
        {
            let mut ps = trava(&app().pedidos);
            if ps.len() >= 4 { return false; }
            ps.push(p.clone());
        }
        redesenhar();
        let ini = Instant::now();
        let r = loop {
            if let Some(r) = *trava(&p.resposta) { break r; }
            if !c.vivo.load(SeqCst) || ini.elapsed() > Duration::from_secs(120) { break false; }
            std::thread::sleep(Duration::from_millis(80));
        };
        trava(&app().pedidos).retain(|x| !Arc::ptr_eq(x, &p));
        redesenhar();
        if !r { let _ = c.estado("fim", "O computador não autorizou este aparelho."); return false; }
    }
    let mut g = trava(&app().cfg);
    let a = g.aparelhos.entry(o.chave.clone()).or_default();
    a.nome = o.nome.clone();
    if (a.largura, a.altura) != (o.largura, o.altura) { a.modo = None; }
    (a.largura, a.altura, a.usado) = (o.largura, o.altura, agora());
    drop(g);
    salvar_config();
    true
}

enum Alvo2 { Virtual(Virtual), Existente(String) }
impl Alvo2 { fn nome(&self) -> Option<String> { match self { Alvo2::Virtual(v) => v.nome(), Alvo2::Existente(n) => captura::existe(n).then(|| n.clone()) } } }

fn sessao(c: &Canal, o: &Ola, ent: &Entrada, s: &Sessao) -> Res<()> {
    crate::video::iniciar_mf();
    let espelhar = trava(&app().cfg).espelhar;
    let mut num = 0u32;
    let mut nivel = 0u8;
    ent.ack.store(0, SeqCst);
    while c.vivo.load(SeqCst) {
        let guardado = trava(guardados()).remove(&o.chave);
        let alvo = if espelhar { Alvo2::Existente(monitor::principal().ok_or("nenhum monitor principal")?) } else if let Some((v, _)) = guardado.filter(|g| g.0.nome().is_some()) {
            Alvo2::Virtual(v)
        } else {
            c.estado("preparando", "")?;
            let v = Virtual::novo(&o.chave, o.largura, o.altura, o.hz)?;
            let nome = v.nome().ok_or("o monitor virtual desapareceu")?;
            let m = trava(&app().cfg).aparelhos.get(&o.chave).and_then(|a| a.modo).unwrap_or((o.largura, o.altura, 60));
            if let Err(e) = monitor::mudar_modo(&nome, m.0, m.1, m.2) {
                log(format!("{e}"));
                if let Err(e) = monitor::mudar_modo(&nome, o.largura, o.altura, 60) { log(format!("resolução nativa: {e}")); }
            }
            Alvo2::Virtual(v)
        };
        let r = transmitir(c, o, ent, s, &alvo, &mut num, &mut nivel);
        *trava(&ent.ret) = None;
        let mandou = ent.tchau.load(SeqCst) || *trava(&s.comando) == Comando::Desconectar || app().saindo.load(SeqCst);
        if let Alvo2::Virtual(v) = alvo {
            // Queda de rede: guarda o monitor por 20 s para as janelas não saírem do lugar.
            if !mandou && v.nome().is_some() { trava(guardados()).insert(o.chave.clone(), (v, Instant::now())); }
        }
        if mandou {
            let m = if app().saindo.load(SeqCst) { "O Tela Extra foi fechado no computador." } else { "Desconectado pelo computador." };
            let _ = c.enviar(tipo::S_TCHAU, &[m.as_bytes()]);
            std::thread::sleep(Duration::from_millis(200));
            return Ok(());
        }
        r?;
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

/// Abre a captura, insistindo enquanto a resolução muda ou a tela está bloqueada.
fn abrir_fonte(c: &Canal, alvo: &Alvo2) -> Res<Option<Fonte>> {
    let mut falhas = 0;
    let mut sumiu = 0;
    while c.vivo.load(SeqCst) && !app().saindo.load(SeqCst) {
        let Some(nome) = alvo.nome() else {
            sumiu += 1;
            if sumiu > 30 { return Ok(None); }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        match Dda::nova(&nome) {
            Ok(d) => return Ok(Some(Fonte::Dda(d))),
            Err(Falha::Negada) => { std::thread::sleep(Duration::from_millis(400)); continue; }
            Err(f) => {
                falhas += 1;
                if falhas >= 6 {
                    if let Falha::Outra(m) = &f { log(format!("captura rápida indisponível ({m}); usando a compatível")); }
                    if let Ok(g) = Gdi::nova(&nome) { return Ok(Some(Fonte::Gdi(g))); }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Err("sessão encerrada".into())
}

fn bitrate(w: u32, h: u32, fps: u32, cabo: bool) -> u32 {
    let bpp = match trava(&app().cfg).qualidade { 1 => 0.045, 2 => 0.17, _ => if cabo { 0.13 } else { 0.08 } };
    ((w as f64 * h as f64 * fps as f64 * bpp) as u32).clamp(3_000_000, 80_000_000)
}

/// Transmite até o monitor sumir (Ok) ou a conexão cair (Err).
fn transmitir(c: &Canal, o: &Ola, ent: &Entrada, s: &Sessao, alvo: &Alvo2, num: &mut u32, nivel: &mut u8) -> Res<()> {
    loop {
        let Some(mut fonte) = abrir_fonte(c, alvo)? else { return Ok(()) };
        let Some(modo) = alvo.nome().and_then(|n| monitor::modo_atual(&n)) else { continue };
        if fonte.tamanho() != (modo.w, modo.h) { std::thread::sleep(Duration::from_millis(100)); continue; }
        *trava(&ent.ret) = Some(modo);
        if let Alvo2::Virtual(_) = alvo {
            // Lembra a resolução escolhida no Windows para a próxima conexão.
            let mut g = trava(&app().cfg);
            let m = (modo.w, modo.h, modo.hz);
            let mudou = !modo.girado && g.aparelhos.get(&o.chave).map(|a| a.modo != Some(m)).unwrap_or(false);
            if mudou { if let Some(a) = g.aparelhos.get_mut(&o.chave) { a.modo = Some(m); } }
            drop(g);
            if mudou { salvar_config(); }
        }
        let mut tem_imagem = false;
        let aberta = Instant::now();
        let (mut pediu, mut avisou) = (0u32, false);
        let (mut seta, mut seta_vista) = (Seta::default(), false);
        'cod: loop {
            let area = ent.area.load(SeqCst);
            let (w, h) = caber(modo.w, modo.h, o.max_lado, o.max_curto, area);
            let fps = trava(&app().cfg).fps.min(modo.hz.max(30));
            let pref = { let g = trava(&app().cfg); (g.qualidade, g.fps) };
            let mut cod = Codificador::novo(&fonte, *nivel, Alvo { w, h, fps, bitrate: bitrate(w, h, fps, o.cabo) })?;
            *nivel = cod.nivel();
            let a = cod.alvo;
            log(format!("{}: {}x{}@{} -> vídeo {}x{} {} qps {} kbps, {}, {}", s.nome, modo.w, modo.h, modo.hz, a.w, a.h, a.fps, a.bitrate / 1000, cod.nome, if matches!(fonte, Fonte::Dda(_)) { "GPU" } else { "GDI" }));
            *trava(&s.info) = Info { situacao: String::new(), w: modo.w, h: modo.h, hz: modo.hz, fps: 0.0, codificador: cod.nome.clone() };
            redesenhar();
            let conf: Vec<u8> = [a.w, a.h, modo.w, modo.h, a.fps].iter().flat_map(|v| v.to_be_bytes()).collect();
            c.enviar(tipo::S_CONFIG, &[&conf])?;

            let passo = Duration::from_secs_f64(1.0 / a.fps as f64);
            let mut prox = Instant::now();
            // só codifica depois da primeira imagem capturada (evita um quadro preto)
            let (mut suja, mut chave, mut repete) = (tem_imagem, true, 6u32);
            let mut parado = Instant::now();
            let (mut conta, mut ref_conta) = (0u32, Instant::now());
            let mut confere = Instant::now();
            let mut saida: Vec<Pacote> = vec![];
            let mut primeiro = true;
            loop {
                if !c.vivo.load(SeqCst) { return Err("conexão encerrada".into()); }
                if app().saindo.load(SeqCst) { return Ok(()); }
                let espera = if suja { prox.saturating_duration_since(Instant::now()).as_millis().clamp(1, 8) as u32 } else { 8 };
                let ev = match fonte.proximo(espera) {
                    Ok(e) => e,
                    Err(Falha::Outra(m)) => { log(format!("captura: {m}")); break 'cod; }
                    Err(_) => break 'cod,
                };
                let onde = *trava(&ent.ret);
                if let Some(m) = onde {
                    let (f, p) = seta.ver(m);
                    if let (false, Some(f), Some(p)) = (seta_vista, &f, &p) { seta_vista = true; log(format!("seta do mouse {}x{} em {},{}", f.w, f.h, p.1, p.2)); }
                    ponteiro(c, f, p)?;
                }
                // Sem imagem nova: insiste no redesenho; se ainda assim nada vier, avisa no registro.
                if !tem_imagem && pediu < 4 && aberta.elapsed() > Duration::from_millis(400 + 700 * pediu as u64) { pediu += 1; captura::redesenhar_mesa(); }
                if !tem_imagem && !avisou && aberta.elapsed() > Duration::from_secs(4) { avisou = true; log("a captura ainda não entregou nenhuma imagem"); }
                if ev.imagem { tem_imagem = true; suja = true; repete = 6; parado = Instant::now(); }
                if ent.chave.swap(false, SeqCst) { chave = true; suja = tem_imagem; }
                // Tela parada: alguns quadros extras deixam a imagem nítida e esvaziam o codificador; depois, um a cada 2 s.
                if tem_imagem && !suja && ((repete > 0 && parado.elapsed() > Duration::from_millis(60)) || parado.elapsed() > Duration::from_secs(2)) {
                    repete = repete.saturating_sub(1);
                    parado = Instant::now();
                    suja = true;
                }
                // Controle de atraso: no máximo 3 quadros em trânsito. Se a rede não acompanha, pula quadros.
                let voando = num.wrapping_sub(ent.ack.load(SeqCst));
                if suja && voando < 3 && Instant::now() >= prox {
                    prox = (prox + passo).max(Instant::now());
                    suja = false;
                    saida.clear();
                    if let Err(e) = cod.codificar(&mut fonte, chave, &mut saida) {
                        log(format!("{}: {e}", cod.nome));
                        if *nivel >= 2 { return Err(format!("Falha ao codificar o vídeo: {e}").into()); }
                        *nivel += 1;
                        continue 'cod;
                    }
                    if !saida.is_empty() { chave = false; } else if chave { repete = repete.max(2); }
                    if primeiro && !saida.is_empty() { primeiro = false; log(format!("primeiro quadro: {} bytes, completo: {}", saida[0].dados.len(), saida[0].chave)); }
                    for p in &saida {
                        *num = num.wrapping_add(1);
                        c.enviar(tipo::S_VIDEO, &[&num.to_be_bytes(), &[p.chave as u8], &p.dados])?;
                        conta += 1;
                    }
                }
                if ref_conta.elapsed() > Duration::from_secs(1) {
                    trava(&s.info).fps = conta as f32 / ref_conta.elapsed().as_secs_f32();
                    conta = 0;
                    ref_conta = Instant::now();
                    redesenhar();
                }
                if confere.elapsed() > Duration::from_millis(300) {
                    confere = Instant::now();
                    let nome = alvo.nome();
                    let Some(nome) = nome else { return Ok(()) };
                    let agora = monitor::modo_atual(&nome);
                    if agora != Some(modo) {
                        // só a posição mudou: basta atualizar o toque
                        match agora { Some(m) if (m.w, m.h, m.hz, m.girado) == (modo.w, modo.h, modo.hz, modo.girado) && matches!(fonte, Fonte::Dda(_)) => *trava(&ent.ret) = Some(m), _ => break 'cod }
                    }
                    let cmd = std::mem::replace(&mut *trava(&s.comando), Comando::Nenhum);
                    match cmd {
                        Comando::Nenhum => {}
                        Comando::Desconectar => { *trava(&s.comando) = Comando::Desconectar; return Ok(()); }
                        Comando::Nativa => if let Err(e) = monitor::mudar_modo(&nome, o.largura, o.altura, 60) { erro_ui(e) },
                        Comando::Girar => {
                            let (w, h) = if modo.w > modo.h { (o.altura, o.largura) } else { (o.largura, o.altura) };
                            if let Err(e) = monitor::mudar_modo(&nome, w, h, 60) { erro_ui(e) }
                        }
                    }
                    if ent.area.load(SeqCst) != area || pref != { let g = trava(&app().cfg); (g.qualidade, g.fps) } { continue 'cod; }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn erro_ui(e: impl ToString) { *trava(&app().erro) = Some(e.to_string()); redesenhar(); }

fn ponteiro(c: &Canal, forma: Option<Forma>, pos: Option<(bool, i32, i32)>) -> Res<()> {
    if let Some(f) = forma { c.enviar(tipo::S_FORMA, &[&f.w.to_be_bytes(), &f.h.to_be_bytes(), &f.rgba])?; }
    if let Some((v, x, y)) = pos { c.enviar(tipo::S_POS, &[&[v as u8], &x.to_be_bytes(), &y.to_be_bytes()])?; }
    Ok(())
}
