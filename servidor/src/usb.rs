//! Cabo USB: usa o adb para levar a porta do computador até o aparelho e, se preciso, instalar o aplicativo.
use crate::comum::*;
use std::collections::HashSet;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;

const PACOTE: &str = "br.com.brigido.telaextra";
static NOSSO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ABRIR: Mutex<Vec<String>> = Mutex::new(vec![]);
static INSTALAR: Mutex<Vec<String>> = Mutex::new(vec![]);

fn ao_lado(n: &str) -> std::path::PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(n))).unwrap_or_else(|| n.into()) }

fn adb(args: &[&str]) -> Res<String> {
    let mut c = Command::new(ao_lado("adb.exe"));
    crate::rede::ocultar(c.args(args).stdin(std::process::Stdio::null()));
    let o = c.output()?;
    let t = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() { Ok(t) } else { Err(t.trim().to_string().into()) }
}

/// Linhas de `adb devices -l`: (série, estado, modelo). Ignora aparelhos por Wi-Fi e emuladores.
pub fn ler_lista(t: &str) -> Vec<(String, String, String)> {
    t.lines().filter_map(|l| {
        let mut p = l.split_whitespace();
        let (s, e) = (p.next()?, p.next()?);
        if !matches!(e, "device" | "unauthorized" | "authorizing" | "connecting" | "offline") || s.contains(':') || s.contains("._tcp") || s.starts_with("emulator-") { return None; }
        let m = l.split_whitespace().find_map(|x| x.strip_prefix("model:")).unwrap_or("Aparelho Android").replace('_', " ");
        Some((s.into(), e.into(), m))
    }).collect()
}

/// versionCode do aplicativo que acompanha este programa (AndroidManifest.xml).
const VERSAO_APK: u32 = { // definido em build.rs
    let b = env!("VERSAO_APK").as_bytes();
    let (mut n, mut i) = (0, 0);
    while i < b.len() { n = n * 10 + (b[i] - b'0') as u32; i += 1; }
    n
};
fn versao(serie: &str) -> u32 { adb(&["-s", serie, "shell", "dumpsys", "package", PACOTE]).map(|t| ler_versao(&t)).unwrap_or(VERSAO_APK) }
/// Sem conseguir ler, considera atual para não travar o uso.
pub fn ler_versao(t: &str) -> u32 {
    t.split("versionCode=").nth(1).and_then(|x| x.split(|c: char| !c.is_ascii_digit()).next()).and_then(|x| x.parse().ok()).unwrap_or(VERSAO_APK)
}

pub fn iniciar() {
    if !ao_lado("adb.exe").exists() { log("adb.exe não encontrado"); return; }
    std::thread::spawn(|| {
        let ja = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], 5037).into(), Duration::from_millis(300)).is_ok();
        NOSSO.store(!ja, Ordering::SeqCst);
        let mut prontos: HashSet<String> = HashSet::new();
        let mut versoes: std::collections::HashMap<String, u32> = Default::default();
        let mut erro_antes = String::new();
        while !app().saindo.load(Ordering::SeqCst) {
            let lista = match adb(&["devices", "-l"]) {
                Ok(t) => ler_lista(&t),
                Err(e) => { if e.to_string() != erro_antes { erro_antes = e.to_string(); log(format!("adb: {e}")); } vec![] }
            };
            prontos.retain(|s| lista.iter().any(|l| &l.0 == s && l.1 == "device"));
            let mut novo = vec![];
            for (serie, est, nome) in lista {
                let estado = if est != "device" { EstadoUsb::Autorizar } else {
                    let tem = adb(&["-s", &serie, "shell", "pm", "path", PACOTE]).map(|t| t.contains("package:")).unwrap_or(false);
                    if !tem { versoes.remove(&serie); EstadoUsb::SemApp }
                    else if *versoes.entry(serie.clone()).or_insert_with(|| versao(&serie)) < VERSAO_APK { EstadoUsb::Antigo }
                    else {
                        // refaz sempre: o encaminhamento some se o adb ou o aparelho reiniciar
                        let p = format!("tcp:{PORTA}");
                        match adb(&["-s", &serie, "reverse", &p, &p]) {
                            Ok(_) => {
                                if prontos.insert(serie.clone()) && trava(&app().cfg).abrir_no_cabo { trava(&ABRIR).push(serie.clone()); }
                                EstadoUsb::Pronto
                            }
                            Err(e) => EstadoUsb::Erro(e.to_string()),
                        }
                    }
                };
                novo.push(Usb { serie, nome, estado });
            }
            let mudou = { let mut u = trava(&app().usb); let m = *u != novo; *u = novo.clone(); m };
            if mudou { redesenhar(); }
            for _ in 0..25 {
                let ins = trava(&INSTALAR).pop();
                if let Some(s) = ins {
                    for u in trava(&app().usb).iter_mut().filter(|u| u.serie == s) { u.estado = EstadoUsb::Instalando; }
                    redesenhar();
                    versoes.remove(&s);
                    let apk = ao_lado("TelaExtra.apk");
                    if let Err(e) = adb(&["-s", &s, "install", "-r", &apk.to_string_lossy()]) {
                        log(format!("instalar: {e}"));
                        *trava(&app().erro) = Some(format!("Não consegui instalar o aplicativo pelo cabo. Desbloqueie o aparelho e tente de novo, ou copie o arquivo TelaExtra.apk para ele. ({})", e.to_string().lines().last().unwrap_or("")));
                    }
                    break;
                }
                let ab = trava(&ABRIR).pop();
                if let Some(s) = ab {
                    let _ = adb(&["-s", &s, "shell", "am", "start", "-n", &format!("{PACOTE}/.MainActivity"), "-f", "0x10020000", "--ez", "cabo", "true"]);
                }
                std::thread::sleep(Duration::from_millis(100));
                if app().saindo.load(Ordering::SeqCst) { break; }
            }
        }
    });
}

pub fn instalar(s: &str) { trava(&INSTALAR).push(s.into()); }
pub fn abrir(s: &str) { trava(&ABRIR).push(s.into()); }
pub fn encerrar() { if NOSSO.load(Ordering::SeqCst) { let _ = adb(&["kill-server"]); } }

#[cfg(test)]
mod testes {
    #[test]
    fn versao() {
        assert_eq!(super::ler_versao("  Packages:\n    versionCode=1 minSdk=24 targetSdk=35\n"), 1);
        assert_eq!(super::ler_versao("nada"), super::VERSAO_APK);
    }
    #[test]
    fn lista() {
        let t = "* daemon started successfully\nList of devices attached\nR52M80ABC\tdevice product:gta2xlltexx model:SM_T595 device:gta2xllte transport_id:1\nRFCY123 unauthorized transport_id:2\n192.168.0.5:5555 device model:X\n\n";
        let l = super::ler_lista(t);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], ("R52M80ABC".into(), "device".into(), "SM T595".into()));
        assert_eq!(l[1].1, "unauthorized");
    }
}
