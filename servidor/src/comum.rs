//! Estado compartilhado, configuração e utilidades.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub const PORTA: u16 = 48620;
pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Aparelho {
    pub nome: String,
    pub largura: u32,
    pub altura: u32,
    /// Última resolução escolhida no Windows (largura, altura, Hz). Vazio = nativa.
    #[serde(default)]
    pub modo: Option<(u32, u32, u32)>,
    #[serde(default)]
    pub usado: u64,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub espelhar: bool,
    pub qualidade: u8, // 0 automática, 1 economia, 2 máxima
    pub fps: u32,
    pub abrir_no_cabo: bool,
    pub claro: bool,
    /// Última versão aberta e versão que estava sendo instalada.
    pub versao: String,
    pub atualizando: Option<String>,
    pub aparelhos: BTreeMap<String, Aparelho>,
}
impl Default for Config {
    fn default() -> Self {
        Config { espelhar: false, qualidade: 0, fps: 60, abrir_no_cabo: true, claro: false, versao: String::new(), atualizando: None, aparelhos: BTreeMap::new() }
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum Comando { Nenhum, Desconectar, Nativa, Girar }

pub struct Sessao {
    pub nome: String,
    pub cabo: bool,
    pub info: Mutex<Info>,
    pub comando: Mutex<Comando>,
}
#[derive(Default, Clone)]
pub struct Info {
    pub situacao: String,
    pub w: u32,
    pub h: u32,
    pub hz: u32,
    pub fps: f32,
    pub codificador: String,
}

pub struct Pedido {
    pub nome: String,
    pub modelo: String,
    pub codigo: String,
    pub cabo: bool,
    pub resposta: Mutex<Option<bool>>,
}

#[derive(Clone, PartialEq)]
pub enum EstadoUsb { Autorizar, SemApp, Antigo, Pronto, Instalando, Erro(String) }
#[derive(Clone, PartialEq)]
pub struct Usb { pub serie: String, pub nome: String, pub estado: EstadoUsb }

pub struct App {
    pub cfg: Mutex<Config>,
    pub sessoes: Mutex<Vec<Arc<Sessao>>>,
    pub pedidos: Mutex<Vec<Arc<Pedido>>>,
    pub usb: Mutex<Vec<Usb>>,
    pub erro: Mutex<Option<String>>,
    pub driver: Mutex<crate::monitor::Driver>,
    pub driver_ocupado: AtomicBool,
    pub saindo: AtomicBool,
    pub conexoes: AtomicU32,
    pub ui: OnceLock<eframe::egui::Context>,
}

pub fn app() -> &'static App {
    static A: OnceLock<App> = OnceLock::new();
    A.get_or_init(|| App {
        cfg: Mutex::new(ler_config()),
        sessoes: Default::default(),
        pedidos: Default::default(),
        usb: Default::default(),
        erro: Default::default(),
        driver: Mutex::new(crate::monitor::Driver::Ausente),
        driver_ocupado: AtomicBool::new(false),
        saindo: AtomicBool::new(false),
        conexoes: AtomicU32::new(0),
        ui: OnceLock::new(),
    })
}

pub fn trava<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn redesenhar() { if let Some(c) = app().ui.get() { c.request_repaint(); } }

pub fn pasta() -> PathBuf {
    let p = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| "C:\\ProgramData".into()).join("TelaExtra");
    let _ = std::fs::create_dir_all(&p);
    p
}

fn ler_config() -> Config {
    std::fs::read(pasta().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn salvar_config() {
    let c = trava(&app().cfg).clone();
    if let Ok(b) = serde_json::to_vec_pretty(&c) { let _ = std::fs::write(pasta().join("config.json"), b); }
}

pub fn log(s: impl AsRef<str>) {
    use std::io::Write;
    static T: Mutex<()> = Mutex::new(());
    let _g = trava(&T);
    let p = pasta().join("registro.txt");
    if std::fs::metadata(&p).map(|m| m.len() > 1_000_000).unwrap_or(false) { let _ = std::fs::rename(&p, pasta().join("registro-antigo.txt")); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let _ = writeln!(f, "{:02}/{:02} {:02}:{:02}:{:02}.{:03} {}", t.wDay, t.wMonth, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds, s.as_ref());
    }
}

pub fn largo(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
pub fn de_largo(s: &[u16]) -> String { String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]) }
pub fn agora() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

/// Igual ao cálculo do aplicativo Android.
pub fn codigo(chave: &str) -> String {
    let h = ring::digest::digest(&ring::digest::SHA256, chave.as_bytes());
    let n = u32::from_be_bytes(h.as_ref()[..4].try_into().unwrap()) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}
