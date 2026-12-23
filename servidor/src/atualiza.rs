//! Atualização a pedido do usuário e histórico de alterações.
//! Nunca procura nem instala sozinho: só quando a pessoa clica.
use crate::comum::*;
use serde::Deserialize;
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub const VERSAO: &str = env!("CARGO_PKG_VERSION");
/// Trocável só na compilação, para testar com um servidor local.
const BASE: &str = match option_env!("TELAEXTRA_BASE_TESTE") { Some(b) => b, None => "https://github.com/bruno-brigido/tela-extra/releases" };
const CHAVE: &[u8] = include_bytes!("../res/atualizacao.pub");
const INSTALADOR: &str = "TelaExtra-Instalador.exe";

#[derive(Deserialize, Clone, PartialEq)]
pub struct Item { pub tipo: String, pub texto: String }
#[derive(Deserialize, Clone, PartialEq)]
pub struct Mudanca { pub versao: String, pub data: String, pub itens: Vec<Item> }

#[derive(Deserialize)]
struct Arquivo { sha256: String, tamanho: u64 }
#[derive(Deserialize)]
struct Manifesto { versao: String, windows: Arquivo, mudancas: Vec<Mudanca> }

#[derive(Clone, PartialEq, Default)]
pub enum Estado { #[default] Parado, Procurando, EmDia, Disponivel(Vec<Mudanca>), Baixando(u8), Fechar, Falha(String) }
static ESTADO: Mutex<Estado> = Mutex::new(Estado::Parado);
static ACHADO: Mutex<Option<Manifesto>> = Mutex::new(None);

pub fn estado() -> Estado { trava(&ESTADO).clone() }
fn mudar(e: Estado) { *trava(&ESTADO) = e; redesenhar(); }

pub fn historico() -> &'static [Mudanca] {
    static H: std::sync::OnceLock<Vec<Mudanca>> = std::sync::OnceLock::new();
    H.get_or_init(|| serde_json::from_str(include_str!("../../mudancas.json")).unwrap_or_default())
}

/// Só aceita versões no formato 1.2.3 (o número entra no endereço do arquivo).
fn numeros(v: &str) -> Option<[u32; 3]> {
    let p: Vec<u32> = v.split('.').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    p.try_into().ok()
}
pub fn mais_nova(a: &str, b: &str) -> bool { matches!((numeros(a), numeros(b)), (Some(a), Some(b)) if a > b) }

struct H(*mut core::ffi::c_void);
impl Drop for H { fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } } }
impl H { fn novo(p: *mut core::ffi::c_void) -> Res<H> { if p.is_null() { Err(windows::core::Error::from_win32().into()) } else { Ok(H(p)) } } }

/// Baixa para a memória. Ok(None) = endereço não existe (404).
fn baixar(url: &str, limite: usize, mut andamento: impl FnMut(usize)) -> Res<Option<Vec<u8>>> {
    let (seguro, resto) = if let Some(r) = url.strip_prefix("https://") { (true, r) } else { (false, url.strip_prefix("http://").ok_or("endereço inválido")?) };
    let (servidor, caminho) = resto.split_once('/').ok_or("endereço inválido")?;
    let (nome, porta) = match servidor.split_once(':') { Some((n, p)) => (n, p.parse()?), None => (servidor, if seguro { 443 } else { 80 }) };
    let (nome, caminho) = (largo(nome), largo(&format!("/{caminho}")));
    unsafe {
        let s = H::novo(WinHttpOpen(w!("TelaExtra"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 20_000, 30_000)?;
        let c = H::novo(WinHttpConnect(s.0, PCWSTR(nome.as_ptr()), porta, 0))?;
        let r = H::novo(WinHttpOpenRequest(c.0, w!("GET"), PCWSTR(caminho.as_ptr()), None, None, std::ptr::null(), WINHTTP_OPEN_REQUEST_FLAGS(if seguro { WINHTTP_FLAG_SECURE.0 } else { 0 })))?;
        WinHttpSendRequest(r.0, Some(&largo("Cache-Control: no-cache")[..23]), None, 0, 0, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut st, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut st as *mut u32 as _), &mut n, std::ptr::null_mut())?;
        if st == 404 { return Ok(None); }
        if st != 200 { return Err(format!("o servidor respondeu {st}").into()); }
        let mut o = vec![];
        let mut b = vec![0u8; 65536];
        loop {
            let mut k = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut k)?;
            if k == 0 { return Ok(Some(o)); }
            o.extend_from_slice(&b[..k as usize]);
            if o.len() > limite { return Err("arquivo maior que o esperado".into()); }
            andamento(o.len());
        }
    }
}

fn de_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 || !s.is_ascii() { return None; }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// O manifesto só vale se foi assinado com a chave do projeto.
fn conferir(json: &[u8], ass: &str) -> Res<Manifesto> {
    let a = de_hex(ass).ok_or("assinatura ilegível")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, CHAVE).verify(json, &a).map_err(|_| "a assinatura da atualização não confere")?;
    let m: Manifesto = serde_json::from_slice(json)?;
    if numeros(&m.versao).is_none() { return Err("versão inválida".into()); }
    Ok(m)
}

fn procurar_agora() -> Res<Estado> {
    let sem = || Estado::Falha("Ainda não há nenhuma versão publicada para baixar.".into());
    let Some(j) = baixar(&format!("{BASE}/latest/download/atualizacao.json"), 1 << 20, |_| {})? else { return Ok(sem()) };
    let Some(a) = baixar(&format!("{BASE}/latest/download/atualizacao.sig"), 4096, |_| {})? else { return Ok(sem()) };
    let m = conferir(&j, &String::from_utf8_lossy(&a))?;
    if !mais_nova(&m.versao, VERSAO) { return Ok(Estado::EmDia); }
    // Quem pulou versões vê tudo que mudou desde a sua.
    let novas = m.mudancas.iter().filter(|x| mais_nova(&x.versao, VERSAO)).cloned().collect();
    *trava(&ACHADO) = Some(m);
    Ok(Estado::Disponivel(novas))
}

pub fn procurar() {
    if matches!(estado(), Estado::Procurando | Estado::Baixando(_) | Estado::Fechar) { return; }
    mudar(Estado::Procurando);
    std::thread::spawn(|| mudar(procurar_agora().unwrap_or_else(|e| {
        log(format!("procurar atualização: {e}"));
        Estado::Falha(format!("Não consegui procurar atualização. Confira a internet e tente de novo. ({e})"))
    })));
}

fn instalar_agora() -> Res<()> {
    let (versao, sha, tam) = { let g = trava(&ACHADO); let m = g.as_ref().ok_or("procure a atualização de novo")?; (m.versao.clone(), m.windows.sha256.clone(), m.windows.tamanho) };
    let mut ult = 255;
    let d = baixar(&format!("{BASE}/download/v{versao}/{INSTALADOR}"), tam as usize, |n| {
        let p = (n as u64 * 100 / tam.max(1)).min(100) as u8;
        if p != ult { ult = p; mudar(Estado::Baixando(p)); }
    })?.ok_or("o instalador desta versão não foi encontrado")?;
    if Some(ring::digest::digest(&ring::digest::SHA256, &d).as_ref().to_vec()) != de_hex(&sha) { return Err("o arquivo baixado veio incompleto ou alterado".into()); }
    // Pasta que só administradores alteram: ninguém troca o arquivo entre a conferência e a execução.
    let exe = std::env::current_exe()?;
    let arq = exe.parent().ok_or("pasta do programa")?.join("atualizacao.exe");
    std::fs::write(&arq, &d)?;
    { let mut c = trava(&app().cfg); c.atualizando = Some(versao.clone()); }
    salvar_config();
    log(format!("instalando a versão {versao}"));
    std::process::Command::new(&arq).args(["/S", "/ATUALIZAR"]).current_dir(std::env::temp_dir()).spawn()?;
    Ok(())
}

pub fn instalar() {
    if matches!(estado(), Estado::Baixando(_) | Estado::Fechar) { return; }
    mudar(Estado::Baixando(0));
    std::thread::spawn(|| mudar(match instalar_agora() {
        Ok(()) => Estado::Fechar, // a janela fecha e o instalador reabre o programa
        Err(e) => { log(format!("atualizar: {e}")); { trava(&app().cfg).atualizando = None; } salvar_config(); Estado::Falha(format!("A atualização não foi instalada: {e}.")) }
    }));
}

/// Na abertura: diz se acabou de atualizar (true = mostrar novidades) ou se a tentativa falhou.
pub fn ao_abrir() -> bool {
    if let Ok(e) = std::env::current_exe() { let _ = std::fs::remove_file(e.with_file_name("atualizacao.exe")); }
    let (antes, tentou) = { let mut c = trava(&app().cfg); (std::mem::replace(&mut c.versao, VERSAO.into()), c.atualizando.take()) };
    salvar_config();
    if let Some(t) = tentou {
        if mais_nova(&t, VERSAO) {
            log(format!("a versão {t} não foi instalada"));
            mudar(Estado::Falha(format!("A versão {t} não foi instalada. Tente de novo ou baixe o instalador pelo site.")));
            return false;
        }
    }
    !antes.is_empty() && mais_nova(VERSAO, &antes)
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn versoes() {
        assert!(mais_nova("1.10.0", "1.9.9") && mais_nova("2.0.0", "1.99.99"));
        assert!(!mais_nova("1.4.0", "1.4.0") && !mais_nova("1.3.0", "1.4.0") && !mais_nova("../x", "1.0.0") && !mais_nova("1.4", "1.0.0"));
    }
    #[test]
    fn historico_em_dia() {
        let h = historico();
        assert_eq!(h[0].versao, VERSAO, "falta descrever esta versão em mudancas.json");
        assert!(h.windows(2).all(|p| mais_nova(&p[0].versao, &p[1].versao)));
        assert!(h.iter().all(|m| !m.itens.is_empty() && m.itens.iter().all(|i| ["novo", "corrigido", "mudou"].contains(&i.tipo.as_str()))));
    }
    #[test]
    fn assinatura_errada() { assert!(conferir(b"{}", &"00".repeat(64)).is_err()); assert!(conferir(b"{}", "zz").is_err()); }
}
