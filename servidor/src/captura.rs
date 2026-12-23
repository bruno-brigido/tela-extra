//! Captura da imagem do monitor: Desktop Duplication (GPU) com reserva por GDI.
use crate::comum::*;
use crate::monitor;
use std::time::{Duration, Instant};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Forma { pub w: u32, pub h: u32, pub rgba: Vec<u8> }
#[derive(Default)]
pub struct Evento { pub imagem: bool }

pub enum Falha {
    /// Resolução mudou, tela bloqueada etc.: recriar a captura.
    Perdida,
    /// Área de trabalho segura (UAC, bloqueio): esperar.
    Negada,
    Outra(String),
}
impl From<windows::core::Error> for Falha {
    fn from(e: windows::core::Error) -> Self {
        match e.code() {
            DXGI_ERROR_ACCESS_LOST | DXGI_ERROR_INVALID_CALL | DXGI_ERROR_MODE_CHANGE_IN_PROGRESS | DXGI_ERROR_SESSION_DISCONNECTED => Falha::Perdida,
            E_ACCESSDENIED => Falha::Negada,
            _ => Falha::Outra(e.to_string()),
        }
    }
}

// ------------------------------------------------------------------ Desktop Duplication

pub struct Dda {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub luid: LUID,
    pub tela: ID3D11Texture2D,
    leitura: Option<ID3D11Texture2D>,
    dup: IDXGIOutputDuplication,
    primeira: bool,
    pub w: u32,
    pub h: u32,
}

impl Dda {
    pub fn nova(nome: &str) -> Result<Dda, Falha> {
        unsafe {
            let fab: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut ia = 0;
            while let Ok(ad) = fab.EnumAdapters1(ia) {
                ia += 1;
                let mut io = 0;
                while let Ok(saida) = ad.EnumOutputs(io) {
                    io += 1;
                    let d = saida.GetDesc()?;
                    if de_largo(&d.DeviceName) != nome { continue; }
                    let (mut dev, mut ctx) = (None, None);
                    let base = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
                    if D3D11CreateDevice(&ad, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), base | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).is_err() {
                        D3D11CreateDevice(&ad, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), base, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
                    }
                    let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
                    if let Ok(mt) = ctx.cast::<ID3D11Multithread>() { let _ = mt.SetMultithreadProtected(true); }
                    let dup = saida.cast::<IDXGIOutput1>()?.DuplicateOutput(&dev)?;
                    let dd = dup.GetDesc();
                    if dd.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM { return Err(Falha::Outra("formato de tela não suportado (HDR)".into())); }
                    let r = d.DesktopCoordinates;
                    let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
                    if (dd.ModeDesc.Width, dd.ModeDesc.Height) != (w, h) { return Err(Falha::Outra("tela girada".into())); }
                    let mut td = desc(w, h, DXGI_FORMAT_B8G8R8A8_UNORM);
                    td.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
                    let mut tela = None;
                    dev.CreateTexture2D(&td, None, Some(&mut tela))?;
                    return Ok(Dda { dev, ctx, luid: ad.GetDesc1()?.AdapterLuid, tela: tela.unwrap(), leitura: None, dup, primeira: true, w, h });
                }
            }
            Err(Falha::Outra(format!("monitor {nome} não encontrado na placa de vídeo")))
        }
    }

    fn proximo(&mut self, ms: u32) -> Result<Evento, Falha> {
        unsafe {
            let mut fi = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            match self.dup.AcquireNextFrame(ms, &mut fi, &mut res) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(Evento::default()),
                Err(e) => return Err(e.into()),
            }
            let r = self.trata(&fi, res);
            let _ = self.dup.ReleaseFrame();
            r
        }
    }

    unsafe fn trata(&mut self, fi: &DXGI_OUTDUPL_FRAME_INFO, res: Option<IDXGIResource>) -> Result<Evento, Falha> {
        let mut ev = Evento::default();
        // O monitor recém-criado pode estar parado: o primeiro quadro vem sem horário, e não viria outro tão cedo.
        if fi.LastPresentTime != 0 || (self.primeira && res.is_some()) {
            self.primeira = false;
            if let Some(t) = res {
                let t: ID3D11Texture2D = t.cast()?;
                self.ctx.CopyResource(&self.tela, &t);
                ev.imagem = true;
            }
        }
        Ok(ev)
    }

    /// Copia a imagem para a memória (só quando a codificação é pela CPU).
    pub fn ler(&mut self, bgra: &mut Vec<u8>) -> Res<()> {
        unsafe {
            if self.leitura.is_none() {
                let mut td = desc(self.w, self.h, DXGI_FORMAT_B8G8R8A8_UNORM);
                td.Usage = D3D11_USAGE_STAGING;
                td.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                self.dev.CreateTexture2D(&td, None, Some(&mut self.leitura))?;
            }
            let l = self.leitura.as_ref().unwrap();
            self.ctx.CopyResource(l, &self.tela);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(l, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let linha = self.w as usize * 4;
            bgra.resize(linha * self.h as usize, 0);
            for y in 0..self.h as usize {
                std::ptr::copy_nonoverlapping((m.pData as *const u8).add(y * m.RowPitch as usize), bgra.as_mut_ptr().add(y * linha), linha);
            }
            self.ctx.Unmap(l, 0);
        }
        Ok(())
    }
}

pub fn desc(w: u32, h: u32, f: DXGI_FORMAT) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: f, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, ..Default::default() }
}

/// Pixels que invertem a tela (ex.: cursor de texto) viram pretos com contorno branco, visíveis em qualquer fundo.
fn contorno(o: &mut [u8], w: usize, h: usize, inv: &[(usize, usize)]) {
    for &(x, y) in inv { o[(y * w + x) * 4 + 3] = 255; }
    for &(x, y) in inv {
        for dy in -1i32..=1 { for dx in -1i32..=1 {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 { continue; }
            let k = (ny as usize * w + nx as usize) * 4;
            if o[k + 3] == 0 { o[k..k + 4].fill(255); }
        } }
    }
}

// ------------------------------------------------------------------ GDI (reserva)

pub struct Gdi {
    nome: String,
    m: monitor::Modo,
    tela: HDC,
    mem: HDC,
    bmp: HBITMAP,
    bits: *mut u8,
    pub atual: Vec<u8>,
    prox: Instant,
    pub w: u32,
    pub h: u32,
}

impl Gdi {
    pub fn nova(nome: &str) -> Result<Gdi, Falha> {
        let m = monitor::modo_atual(nome).ok_or(Falha::Perdida)?;
        unsafe {
            let tela = GetDC(None);
            let mem = CreateCompatibleDC(Some(tela));
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: m.w as i32, biHeight: -(m.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(mem, bmp.into());
            Ok(Gdi { nome: nome.into(), m, tela, mem, bmp, bits: bits as _, atual: vec![], prox: Instant::now(), w: m.w, h: m.h })
        }
    }

    fn proximo(&mut self, ms: u32) -> Result<Evento, Falha> {
        let agora = Instant::now();
        if self.prox > agora { std::thread::sleep((self.prox - agora).min(Duration::from_millis(ms as u64))); }
        if self.prox > Instant::now() { return Ok(Evento::default()); }
        self.prox = Instant::now() + Duration::from_millis(16);
        let mut ev = Evento::default();
        unsafe {
            if monitor::modo_atual(&self.nome) != Some(self.m) { return Err(Falha::Perdida); }
            BitBlt(self.mem, 0, 0, self.w as i32, self.h as i32, Some(self.tela), self.m.x, self.m.y, SRCCOPY).map_err(|_| Falha::Negada)?;
            let _ = GdiFlush();
            let novo = std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize);
            if self.atual != novo {
                self.atual.clear();
                self.atual.extend_from_slice(novo);
                ev.imagem = true;
            }
        }
        Ok(ev)
    }
}
impl Drop for Gdi {
    fn drop(&mut self) {
        unsafe { let _ = DeleteDC(self.mem); let _ = DeleteObject(self.bmp.into()); ReleaseDC(None, self.tela); }
    }
}

/// Seta do mouse, lida direto do Windows. O monitor virtual usa ponteiro de hardware próprio:
/// ele não aparece na imagem capturada, nem o Desktop Duplication informa onde está.
#[derive(Default)]
pub struct Seta { pos: (bool, i32, i32), forma: isize }
impl Seta {
    /// Devolve o que mudou: desenho e posição (visível, x, y do canto do desenho) dentro do monitor.
    pub fn ver(&mut self, m: monitor::Modo) -> (Option<Forma>, Option<(bool, i32, i32)>) {
        let mut ci = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        if unsafe { GetCursorInfo(&mut ci) }.is_err() { return (None, None); }
        let (x, y) = (ci.ptScreenPos.x - m.x, ci.ptScreenPos.y - m.y);
        let dentro = x >= 0 && y >= 0 && x < m.w as i32 && y < m.h as i32;
        let mut p = (false, 0, 0);
        let mut nova = None;
        if dentro && ci.flags == CURSOR_SHOWING && !ci.hCursor.is_invalid() {
            if let Some((f, hx, hy)) = unsafe { forma_icone(ci.hCursor.into(), self.forma != ci.hCursor.0 as isize) } {
                if f.is_some() { nova = f; self.forma = ci.hCursor.0 as isize; }
                p = (true, x - hx, y - hy);
            }
        }
        if p == self.pos { return (nova, None); }
        self.pos = p;
        (nova, Some(p))
    }
}

/// Desenha o ponteiro sobre preto e sobre branco: a diferença dá a transparência e os pixels invertidos.
unsafe fn forma_icone(ic: HICON, desenhar: bool) -> Option<(Option<Forma>, i32, i32)> {
    let mut ii = ICONINFO::default();
    GetIconInfo(ic, &mut ii).ok()?;
    let mut bm = BITMAP::default();
    let cor = !ii.hbmColor.is_invalid();
    GetObjectW(if cor { ii.hbmColor } else { ii.hbmMask }.into(), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
    let _ = DeleteObject(ii.hbmMask.into());
    if cor { let _ = DeleteObject(ii.hbmColor.into()); }
    let (w, h) = (bm.bmWidth, if cor { bm.bmHeight } else { bm.bmHeight / 2 });
    let hot = (ii.xHotspot as i32, ii.yHotspot as i32);
    if !desenhar || w <= 0 || h <= 0 || w > 512 || h > 512 { return Some((None, hot.0, hot.1)); }
    let n = (w * h) as usize;
    let mut im = [vec![0u8; n * 4], vec![0u8; n * 4]];
    for (k, fundo) in [0u8, 255].into_iter().enumerate() {
        let dc = CreateCompatibleDC(None);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        if let Ok(b) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let ant = SelectObject(dc, b.into());
            std::ptr::write_bytes(bits as *mut u8, fundo, n * 4);
            let _ = DrawIconEx(dc, 0, 0, ic, w, h, 0, None, DI_NORMAL);
            let _ = GdiFlush();
            im[k].copy_from_slice(std::slice::from_raw_parts(bits as *const u8, n * 4));
            SelectObject(dc, ant);
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(dc);
    }
    let mut o = vec![0u8; n * 4];
    let mut inv = vec![];
    for i in 0..n {
        let (p, b) = (&im[0][i * 4..i * 4 + 3], &im[1][i * 4..i * 4 + 3]);
        let dif = (0..3).map(|c| b[c] as i32 - p[c] as i32).sum::<i32>() / 3;
        if dif < 0 { inv.push((i % w as usize, i / w as usize)); continue; }
        let a = 255 - dif.min(255);
        if a == 0 { continue; }
        for c in 0..3 { o[i * 4 + c] = (p[2 - c] as i32 * 255 / a).min(255) as u8; }
        o[i * 4 + 3] = a as u8;
    }
    contorno(&mut o, w as usize, h as usize, &inv);
    Some((Some(Forma { w: w as u32, h: h as u32, rgba: o }), hot.0, hot.1))
}

// ------------------------------------------------------------------ fonte única

/// Pede ao Windows que redesenhe tudo, para o monitor produzir uma imagem mesmo sem movimento.
pub fn redesenhar_mesa() {
    unsafe { let _ = RedrawWindow(None, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN); }
}

pub enum Fonte { Dda(Dda), Gdi(Gdi) }
impl Fonte {
    pub fn tamanho(&self) -> (u32, u32) { match self { Fonte::Dda(d) => (d.w, d.h), Fonte::Gdi(g) => (g.w, g.h) } }
    pub fn proximo(&mut self, ms: u32) -> Result<Evento, Falha> { match self { Fonte::Dda(d) => d.proximo(ms), Fonte::Gdi(g) => g.proximo(ms) } }
}

pub fn existe(nome: &str) -> bool {
    let mut i = 0;
    loop {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0) }.as_bool() { return false; }
        i += 1;
        if de_largo(&d.DeviceName) == nome { return d.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 != 0; }
    }
}
