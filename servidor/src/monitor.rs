//! Monitor virtual (driver Parsec VDD, assinado) e modos de vídeo do Windows.
//! IOCTLs e comportamento: github.com/nomi-san/parsec-vdd (licença BSD/MIT).
use crate::comum::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::IO::*;

const INTERFACE: GUID = GUID::from_u128(0x00b41627_04c4_429e_a26e_0265cf50c8fa);
const CLASSE: GUID = GUID::from_u128(0x4d36e968_e325_11ce_bfc1_08002be10318);
const ADD: u32 = 0x22e004;
const REMOVE: u32 = 0x22a008;
const PING: u32 = 0x22a00c;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Driver { Ok, Ausente, Desativado, Reiniciar, Problema(u32) }

fn no_do_driver() -> Option<u32> {
    unsafe {
        let set = SetupDiGetClassDevsW(Some(&CLASSE), None, None, DIGCF_PRESENT).ok()?;
        let mut d = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        let mut achou = None;
        let mut i = 0;
        while SetupDiEnumDeviceInfo(set, i, &mut d).is_ok() {
            i += 1;
            let mut buf = [0u8; 1024];
            if SetupDiGetDeviceRegistryPropertyW(set, &d, SPDRP_HARDWAREID, None, Some(&mut buf), None).is_ok() {
                let w: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                if de_largo(&w).eq_ignore_ascii_case("Root\\Parsec\\VDA") { achou = Some(d.DevInst); break; }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        achou
    }
}

pub fn estado_driver() -> Driver {
    let Some(no) = no_do_driver() else { return Driver::Ausente };
    let (mut st, mut pr) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
    if unsafe { CM_Get_DevNode_Status(&mut st, &mut pr, no, 0) } != CR_SUCCESS { return Driver::Ausente; }
    if st.0 & DN_HAS_PROBLEM.0 != 0 {
        return match pr.0 { 0x0e => Driver::Reiniciar, 0x16 | 0x1d => Driver::Desativado, p => Driver::Problema(p) };
    }
    if st.0 & DN_STARTED.0 != 0 { Driver::Ok } else { Driver::Problema(0) }
}

struct Cabo(HANDLE);
unsafe impl Send for Cabo {}
unsafe impl Sync for Cabo {}
impl Drop for Cabo { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

impl Cabo {
    fn abrir() -> Res<Cabo> {
        unsafe {
            let set = SetupDiGetClassDevsW(Some(&INTERFACE), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)?;
            let mut r = Err("o driver do monitor virtual não respondeu".into());
            let mut i = 0;
            loop {
                let mut di = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
                if SetupDiEnumDeviceInterfaces(set, None, &INTERFACE, i, &mut di).is_err() { break; }
                i += 1;
                let mut buf = [0u64; 256]; // alinhado
                let det = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*det).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(set, &di, Some(det), 2048, None, None).is_err() { continue; }
                let h = CreateFileW(PCWSTR(&raw const (*det).DevicePath as *const u16), GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH, None);
                if let Ok(h) = h { r = Ok(Cabo(h)); break; }
            }
            let _ = SetupDiDestroyDeviceInfoList(set);
            r
        }
    }

    fn ioctl(&self, cod: u32, dados: &[u8], ms: u32) -> Res<u32> {
        unsafe {
            let mut ent = [0u8; 32];
            ent[..dados.len()].copy_from_slice(dados);
            let mut sai = 0u32;
            let mut n = 0u32;
            let ev = CreateEventW(None, true, false, None)?;
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let r = DeviceIoControl(self.0, cod, Some(ent.as_ptr() as _), 32, Some(&mut sai as *mut u32 as _), 4, None, Some(&mut ov));
            let r = match r {
                Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => Err(e),
                _ => match GetOverlappedResultEx(self.0, &ov, &mut n, ms, false) {
                    Ok(()) => Ok(sai),
                    Err(e) => {
                        // Não pode voltar com a operação pendente: o kernel ainda escreveria nesta pilha.
                        let _ = CancelIoEx(self.0, Some(&ov));
                        let _ = GetOverlappedResult(self.0, &ov, &mut n, true);
                        Err(e)
                    }
                },
            };
            let _ = CloseHandle(ev);
            Ok(r?)
        }
    }
}

struct Aberto { cabo: Arc<Cabo>, vivo: Arc<AtomicBool>, ativos: u32 }
/// Muda quando o adaptador reinicia: os monitores (e índices) anteriores deixam de valer.
static GERACAO: AtomicU32 = AtomicU32::new(0);
static VDD: Mutex<Option<Aberto>> = Mutex::new(None);

fn abrir_vdd(v: &mut Option<Aberto>) -> Res<()> {
    if v.is_some() { return Ok(()); }
    let cabo = Arc::new(Cabo::abrir()?);
    let vivo = Arc::new(AtomicBool::new(true));
    let (c, k) = (cabo.clone(), vivo.clone());
    std::thread::spawn(move || {
        while k.load(Ordering::Relaxed) {
            let _ = c.ioctl(PING, &[], 1000);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    *v = Some(Aberto { cabo, vivo, ativos: 0 });
    Ok(())
}

fn fechar_vdd(v: &mut Option<Aberto>) {
    if let Some(a) = v.take() {
        a.vivo.store(false, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(250)); // o fio do ping solta o identificador
    }
}

/// Monitor virtual que existe enquanto este objeto existir.
pub struct Virtual { indice: u32, geracao: u32 }

impl Virtual {
    /// Cria o monitor já com a resolução do aparelho disponível no Windows.
    pub fn novo(chave: &str, w: u32, h: u32, hz: u32) -> Res<Virtual> {
        match estado_driver() {
            Driver::Ok => {}
            Driver::Ausente => return Err("O driver do monitor virtual não está instalado. Instale-o na janela do Tela Extra no computador.".into()),
            Driver::Desativado => return Err("O driver do monitor virtual está desativado no Gerenciador de Dispositivos.".into()),
            Driver::Reiniciar => return Err("Reinicie o computador para concluir a instalação do driver.".into()),
            Driver::Problema(p) => return Err(format!("O driver do monitor virtual está com problema (código {p}).").into()),
        }
        let mut v = trava(&VDD);
        if !modos_registrados().iter().any(|m| (m.0, m.1) == (w, h)) || !modos_registrados().iter().any(|m| (m.0, m.1) == (h, w)) {
            registrar_modos(chave, w, h, hz)?;
            fechar_vdd(&mut v);
            reiniciar_adaptador()?;
        }
        let mut i = Self::somar(&mut v)?;
        // O driver só lê as resoluções extras quando o adaptador inicia. Se a nativa não apareceu, reinicia uma vez.
        let tem = |i: u32| nome_gdi(i).map(|n| modos(&n).iter().any(|m| (m.0, m.1) == (w, h))).unwrap_or(false);
        if !tem(i) {
            log("a resolução nativa não apareceu; reiniciando o adaptador virtual");
            registrar_modos(chave, w, h, hz)?;
            let _ = Self::tirar(&mut v, i);
            fechar_vdd(&mut v);
            reiniciar_adaptador()?;
            i = Self::somar(&mut v)?;
            if !tem(i) { log("a resolução nativa continua ausente"); }
        }
        Ok(Virtual { indice: i, geracao: GERACAO.load(Ordering::SeqCst) })
    }

    fn somar(v: &mut Option<Aberto>) -> Res<u32> {
        abrir_vdd(v)?;
        let a = v.as_mut().unwrap();
        let i = a.cabo.ioctl(ADD, &[], 5000)?;
        if i > 15 { return Err("limite de monitores virtuais atingido".into()); }
        a.ativos += 1;
        // Espera o Windows ativar o monitor; se ficar só detectado ou duplicado, pede "Estender".
        let ini = Instant::now();
        let mut pediu = false;
        while ini.elapsed() < Duration::from_secs(8) {
            match situacao(i) {
                Situacao::Estendido => { std::thread::sleep(Duration::from_millis(250)); return Ok(i); }
                _ if !pediu && ini.elapsed() > Duration::from_millis(1200) => {
                    pediu = true;
                    let r = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
                    log(format!("pedindo para estender a área de trabalho: {r}"));
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if situacao(i) == Situacao::Duplicado { return Ok(i); }
        let _ = Self::tirar(v, i);
        Err("O Windows não ativou o monitor virtual.".into())
    }

    fn tirar(v: &mut Option<Aberto>, i: u32) -> Res<()> {
        if let Some(a) = v.as_mut() {
            a.ativos = a.ativos.saturating_sub(1);
            // índice em 16 bits big-endian, a partir do byte 0 (= byte 1 para índices até 255)
            let r = a.cabo.ioctl(REMOVE, &(i as u16).to_be_bytes(), 6000);
            if a.ativos == 0 { fechar_vdd(v); }
            r?;
        }
        Ok(())
    }

    /// Nome GDI (\\.\DISPLAYn) atual. Pode mudar quando a topologia muda.
    pub fn nome(&self) -> Option<String> {
        if self.geracao != GERACAO.load(Ordering::SeqCst) { return None; }
        nome_gdi(self.indice)
    }
}

impl Drop for Virtual {
    fn drop(&mut self) {
        let mut v = trava(&VDD);
        if self.geracao != GERACAO.load(Ordering::SeqCst) { return; }
        if let Err(e) = Self::tirar(&mut v, self.indice) { log(format!("remover monitor: {e}")); }
    }
}

// ------------------------------------------------------------------ resoluções extras (registro)

const CHAVE_MODOS: &str = "SOFTWARE\\Parsec\\vdd";

fn modos_registrados() -> Vec<(u32, u32, u32)> {
    (0..5).filter_map(|i| {
        let k = largo(&format!("{CHAVE_MODOS}\\{i}"));
        let le = |n: &str| unsafe {
            let (mut v, mut t) = (0u32, 4u32);
            RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), PCWSTR(largo(n).as_ptr()), RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
                None, Some(&mut v as *mut u32 as _), Some(&mut t)).ok().ok().map(|_| v)
        };
        Some((le("width")?, le("height")?, le("hz")?))
    }).collect()
}

/// O driver aceita 5 resoluções extras: as deste aparelho primeiro, depois as dos usados recentemente.
pub fn escolher_modos(w: u32, h: u32, hz: u32, outros: &[(u32, u32)]) -> Vec<(u32, u32, u32)> {
    let par = |v: u32| v & !1;
    let mut m = vec![(w, h, 60), (h, w, 60)];
    for o in outros { m.push((o.0, o.1, 60)); m.push((o.1, o.0, 60)); }
    if hz > 65 { m.push((w, h, hz)); }
    m.push((par(w * 2 / 3), par(h * 2 / 3), 60));
    m.push((par(w / 2), par(h / 2), 60));
    m.push((par(w * 3 / 4), par(h * 3 / 4), 60));
    let mut r: Vec<(u32, u32, u32)> = vec![];
    for x in m { if x.0 >= 600 && x.1 >= 480 && !r.contains(&x) { r.push(x); } }
    r.truncate(5);
    r
}

fn registrar_modos(chave: &str, w: u32, h: u32, hz: u32) -> Res<()> {
    let mut ap: Vec<(u64, u32, u32)> = trava(&app().cfg).aparelhos.iter()
        .filter(|(k, a)| *k != chave && a.largura > 0 && (a.largura, a.altura) != (w, h)).map(|(_, a)| (a.usado, a.largura, a.altura)).collect();
    ap.sort_by(|a, b| b.cmp(a));
    let outros: Vec<(u32, u32)> = ap.into_iter().take(1).map(|a| (a.1, a.2)).collect();
    let m = escolher_modos(w, h, hz, &outros);
    log(format!("registrando resoluções {m:?}"));
    unsafe {
        for i in 0..5usize {
            let k = largo(&format!("{CHAVE_MODOS}\\{i}"));
            if let Some(x) = m.get(i) {
                let mut hk = HKEY::default();
                RegCreateKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE | KEY_WOW64_64KEY, None, &mut hk, None).ok()?;
                for (n, v) in [("width", x.0), ("height", x.1), ("hz", x.2)] {
                    let _ = RegSetValueExW(hk, PCWSTR(largo(n).as_ptr()), None, REG_DWORD, Some(&v.to_le_bytes()));
                }
                let _ = RegCloseKey(hk);
            } else {
                let _ = RegDeleteKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), KEY_WOW64_64KEY.0, None);
            }
        }
    }
    Ok(())
}

fn reiniciar_adaptador() -> Res<()> {
    GERACAO.fetch_add(1, Ordering::SeqCst);
    let no = no_do_driver().ok_or("driver do monitor virtual não encontrado")?;
    unsafe {
        let r = CM_Disable_DevNode(no, 0);
        if r != CR_SUCCESS { log(format!("desativar adaptador: {}", r.0)); }
        std::thread::sleep(Duration::from_millis(500));
        let r = CM_Enable_DevNode(no, 0);
        if r != CR_SUCCESS { return Err(format!("não foi possível reiniciar o adaptador virtual ({}). Abra o Tela Extra como administrador.", r.0).into()); }
    }
    let ini = Instant::now();
    while ini.elapsed() < Duration::from_secs(10) {
        if estado_driver() == Driver::Ok && Cabo::abrir().is_ok() { std::thread::sleep(Duration::from_millis(300)); return Ok(()); }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("o adaptador virtual não voltou depois de reiniciar".into())
}

// ------------------------------------------------------------------ topologia e modos do Windows

#[derive(PartialEq, Clone, Copy, Debug)]
enum Situacao { Ausente, Duplicado, Estendido }

fn caminhos() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    unsafe {
        for _ in 0..3 {
            let (mut np, mut nm) = (0, 0);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() { return vec![]; }
            let mut p = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
            let mut m = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
            let r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, p.as_mut_ptr(), &mut nm, m.as_mut_ptr(), None);
            if r == ERROR_INSUFFICIENT_BUFFER { continue; }
            if r.is_err() { return vec![]; }
            p.truncate(np as usize);
            return p;
        }
        vec![]
    }
}

fn eh_virtual(p: &DISPLAYCONFIG_PATH_INFO, i: u32) -> bool {
    if p.targetInfo.id != 0x100 + i { return false; }
    let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    t.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of_val(&t) as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
    unsafe { DisplayConfigGetDeviceInfo(&mut t.header) == 0 && de_largo(&t.monitorDevicePath).to_uppercase().contains("PSCCDD0") }
}

fn situacao(i: u32) -> Situacao {
    let c = caminhos();
    let Some(eu) = c.iter().find(|p| eh_virtual(p, i)) else { return Situacao::Ausente };
    let mesma = c.iter().filter(|p| p.sourceInfo.adapterId == eu.sourceInfo.adapterId && p.sourceInfo.id == eu.sourceInfo.id).count();
    if mesma > 1 { Situacao::Duplicado } else { Situacao::Estendido }
}

fn nome_gdi(i: u32) -> Option<String> {
    let c = caminhos();
    let p = c.iter().find(|p| eh_virtual(p, i))?;
    let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    s.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&s) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
    if unsafe { DisplayConfigGetDeviceInfo(&mut s.header) } != 0 { return None; }
    Some(de_largo(&s.viewGdiDeviceName))
}

fn dm() -> DEVMODEW { DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() } }

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Modo { pub x: i32, pub y: i32, pub w: u32, pub h: u32, pub hz: u32, pub girado: bool }

pub fn modo_atual(nome: &str) -> Option<Modo> {
    let mut d = dm();
    unsafe {
        if !EnumDisplaySettingsExW(PCWSTR(largo(nome).as_ptr()), ENUM_CURRENT_SETTINGS, &mut d, ENUM_DISPLAY_SETTINGS_FLAGS(0)).as_bool() || d.dmPelsWidth == 0 { return None; }
        let p = d.Anonymous1.Anonymous2;
        Some(Modo { x: p.dmPosition.x, y: p.dmPosition.y, w: d.dmPelsWidth, h: d.dmPelsHeight, hz: d.dmDisplayFrequency.max(1), girado: p.dmDisplayOrientation != DMDO_DEFAULT })
    }
}

pub fn modos(nome: &str) -> Vec<(u32, u32, u32)> {
    let n = largo(nome);
    let mut r = vec![];
    let mut i = 0;
    loop {
        let mut d = dm();
        if !unsafe { EnumDisplaySettingsExW(PCWSTR(n.as_ptr()), ENUM_DISPLAY_SETTINGS_MODE(i), &mut d, ENUM_DISPLAY_SETTINGS_FLAGS(0)) }.as_bool() { break; }
        r.push((d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency));
        i += 1;
    }
    r
}

pub fn mudar_modo(nome: &str, w: u32, h: u32, hz: u32) -> Res<()> {
    let lista = modos(nome);
    let hz = if lista.contains(&(w, h, hz)) { hz } else {
        lista.iter().filter(|m| (m.0, m.1) == (w, h)).map(|m| m.2).min_by_key(|f| f.abs_diff(hz)).ok_or(format!("resolução {w}x{h} indisponível"))?
    };
    let mut d = dm();
    d.dmPelsWidth = w;
    d.dmPelsHeight = h;
    d.dmDisplayFrequency = hz;
    d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR(largo(nome).as_ptr()), Some(&d), None, CDS_UPDATEREGISTRY, None) };
    if r != DISP_CHANGE_SUCCESSFUL { return Err(format!("o Windows recusou {w}x{h}@{hz} ({})", r.0).into()); }
    Ok(())
}

pub fn principal() -> Option<String> {
    let mut i = 0;
    loop {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(None, i, &mut d, 0) }.as_bool() { return None; }
        i += 1;
        if d.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE.0 != 0 { return Some(de_largo(&d.DeviceName)); }
    }
}

// ------------------------------------------------------------------ instalação do driver

pub fn instalar_driver() -> Res<()> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::Security::WinTrust::*;
    // 0.45 exige Windows 10 21H2 (19044); antes disso, a 0.41.
    let mut v = windows::Win32::System::SystemInformation::OSVERSIONINFOW { dwOSVersionInfoSize: 276, ..Default::default() };
    #[link(name = "ntdll")]
    extern "system" { fn RtlGetVersion(v: *mut windows::Win32::System::SystemInformation::OSVERSIONINFOW) -> i32; }
    unsafe { RtlGetVersion(&mut v); }
    let ver = if v.dwBuildNumber >= 19044 { "0.45.0.0" } else { "0.41.0.0" };
    let url = format!("https://builds.parsec.app/vdd/parsec-vdd-{ver}.exe");
    let arq = pasta().join(format!("parsec-vdd-{ver}.exe"));
    log(format!("baixando {url}"));
    #[link(name = "urlmon")]
    extern "system" { fn URLDownloadToFileW(c: *mut core::ffi::c_void, u: PCWSTR, f: PCWSTR, r: u32, cb: *mut core::ffi::c_void) -> i32; }
    let warq = largo(&arq.to_string_lossy());
    let r = unsafe { URLDownloadToFileW(std::ptr::null_mut(), PCWSTR(largo(&url).as_ptr()), PCWSTR(warq.as_ptr()), 0, std::ptr::null_mut()) };
    if r != 0 { return Err(format!("Não consegui baixar o driver (erro {:#x}). Confira a internet do computador.", r as u32).into()); }
    // Só executa se a assinatura digital for válida.
    unsafe {
        let mut fi = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(warq.as_ptr()), ..Default::default() };
        let mut wd = WINTRUST_DATA { cbStruct: size_of::<WINTRUST_DATA>() as u32, dwUIChoice: WTD_UI_NONE, fdwRevocationChecks: WTD_REVOKE_NONE, dwUnionChoice: WTD_CHOICE_FILE, dwStateAction: WTD_STATEACTION_VERIFY, ..Default::default() };
        wd.Anonymous.pFile = &mut fi;
        let mut acao = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let r = WinVerifyTrust(HWND(-1isize as _), &mut acao, &mut wd as *mut _ as _);
        wd.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND(-1isize as _), &mut acao, &mut wd as *mut _ as _);
        if r != 0 {
            let _ = std::fs::remove_file(&arq);
            return Err(format!("O arquivo do driver não tem assinatura válida ({:#x}) e não foi executado.", r as u32).into());
        }
    }
    let st = std::process::Command::new(&arq).arg("/S").creation_flags(0x0800_0000).status()?;
    log(format!("instalador do driver terminou: {st}"));
    let ini = Instant::now();
    while ini.elapsed() < Duration::from_secs(20) {
        match estado_driver() { Driver::Ok => return Ok(()), Driver::Reiniciar => return Err("Reinicie o computador para concluir a instalação do driver.".into()), _ => {} }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("O instalador terminou, mas o driver não ficou ativo. Reinicie o computador e abra o Tela Extra de novo.".into())
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn modos_escolhidos() {
        assert_eq!(escolher_modos(1920, 1200, 60, &[])[..2], [(1920, 1200, 60), (1200, 1920, 60)]);
        let m = escolher_modos(3120, 1440, 120, &[(1920, 1200)]);
        assert_eq!(m, [(3120, 1440, 60), (1440, 3120, 60), (1920, 1200, 60), (1200, 1920, 60), (3120, 1440, 120)]);
    }
}
