//! Codificação H.264: placa de vídeo (Media Foundation) e, na falta dela, OpenH264.
#![allow(non_upper_case_globals)]
use crate::captura::{desc, Dda, Fonte};
use crate::comum::*;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;

pub struct Pacote { pub chave: bool, pub dados: Vec<u8> }

#[derive(Clone, Copy)]
pub struct Alvo { pub w: u32, pub h: u32, pub fps: u32, pub bitrate: u32 }

/// Reduz para caber no decodificador do aparelho, mantendo a proporção e dimensões pares.
/// O limite real do H.264 é em blocos de 16x16: 1864x1118 tem menos pixels que 1920x1088, mas ocupa mais blocos.
pub fn caber(w: u32, h: u32, lado: u32, curto: u32, area: u32) -> (u32, u32) {
    let blocos = area.div_ceil(256);
    let mut e = (lado as f64 / w.max(h) as f64).min(curto as f64 / w.min(h) as f64).min((area as f64 / (w as f64 * h as f64)).sqrt()).min(1.0);
    loop {
        let p = |v: u32| (((v as f64 * e).round() as u32) & !1).max(2);
        let (a, b) = (p(w), p(h));
        if (a.div_ceil(16) * b.div_ceil(16) <= blocos && a.max(b) <= lado && a.min(b) <= curto) || a <= 320 { return (a, b); }
        e *= 0.998;
    }
}

fn tem_nal(d: &[u8], tipo: u8) -> bool {
    d.windows(4).any(|j| j[0] == 0 && j[1] == 0 && j[2] == 1 && j[3] & 31 == tipo)
}

// ------------------------------------------------------------------ conversão BGRA -> NV12 na GPU

struct ConversorGpu {
    vctx: ID3D11VideoContext,
    vp: ID3D11VideoProcessor,
    ent: ID3D11VideoProcessorInputView,
    saidas: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    n: usize,
}
impl ConversorGpu {
    fn novo(d: &Dda, a: Alvo) -> Res<Self> {
        unsafe {
            let vdev: ID3D11VideoDevice = d.dev.cast()?;
            let vctx: ID3D11VideoContext = d.ctx.cast()?;
            let r = DXGI_RATIONAL { Numerator: a.fps, Denominator: 1 };
            let cd = D3D11_VIDEO_PROCESSOR_CONTENT_DESC { InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, InputFrameRate: r, InputWidth: d.w, InputHeight: d.h, OutputFrameRate: r, OutputWidth: a.w, OutputHeight: a.h, Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED };
            let en = vdev.CreateVideoProcessorEnumerator(&cd)?;
            let vp = vdev.CreateVideoProcessor(&en, 0)?;
            vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // entrada RGB completo; saída BT.709 limitado (bit 2 = matriz 709, bits 4-5 = faixa 16-235)
            vctx.VideoProcessorSetStreamColorSpace(&vp, 0, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 });
            vctx.VideoProcessorSetOutputColorSpace(&vp, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0x14 });
            let idesc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
            let mut ent = None;
            vdev.CreateVideoProcessorInputView(&d.tela, &en, &idesc, Some(&mut ent))?;
            let odesc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
            let mut saidas = vec![];
            for _ in 0..5 {
                let mut td = desc(a.w, a.h, DXGI_FORMAT_NV12);
                td.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32;
                let mut t = None;
                if d.dev.CreateTexture2D(&td, None, Some(&mut t)).is_err() {
                    td.BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
                    d.dev.CreateTexture2D(&td, None, Some(&mut t))?;
                }
                let t = t.unwrap();
                let mut v = None;
                vdev.CreateVideoProcessorOutputView(&t, &en, &odesc, Some(&mut v))?;
                saidas.push((t, v.unwrap()));
            }
            Ok(Self { vctx, vp, ent: ent.unwrap(), saidas, n: 0 })
        }
    }
    fn converter(&mut self) -> Res<ID3D11Texture2D> {
        self.n = (self.n + 1) % self.saidas.len();
        let (t, v) = &self.saidas[self.n];
        unsafe {
            let mut s = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(Some(self.ent.clone())), ..Default::default() };
            let r = self.vctx.VideoProcessorBlt(&self.vp, v, 0, std::slice::from_ref(&s));
            ManuallyDrop::drop(&mut s.pInputSurface);
            r?;
        }
        Ok(t.clone())
    }
}

// ------------------------------------------------------------------ conversão na CPU

/// Redimensiona (bilinear) se preciso e converte BGRA para Y + UV intercalado (NV12), BT.709 limitado.
pub fn bgra_para_nv12(src: &[u8], sw: usize, sh: usize, w: usize, h: usize, o: &mut Vec<u8>, tmp: &mut Vec<u8>) {
    let img: &[u8] = if (sw, sh) == (w, h) { src } else {
        tmp.resize(w * h * 4, 0);
        for y in 0..h {
            let fy = ((y * 2 + 1) * sh * 128 / h).saturating_sub(128);
            let (y0, py) = (fy >> 8, fy & 255);
            let y1 = (y0 + 1).min(sh - 1);
            let (l0, l1) = (&src[y0 * sw * 4..][..sw * 4], &src[y1 * sw * 4..][..sw * 4]);
            for (x, d) in tmp[y * w * 4..][..w * 4].chunks_exact_mut(4).enumerate() {
                let fx = ((x * 2 + 1) * sw * 128 / w).saturating_sub(128);
                let (x0, px) = (fx >> 8, fx & 255);
                let x1 = (x0 + 1).min(sw - 1);
                for c in 0..3 {
                    let a = l0[x0 * 4 + c] as usize * (256 - px) + l0[x1 * 4 + c] as usize * px;
                    let b = l1[x0 * 4 + c] as usize * (256 - px) + l1[x1 * 4 + c] as usize * px;
                    d[c] = ((a * (256 - py) + b * py + 32768) >> 16) as u8;
                }
            }
        }
        tmp
    };
    o.resize(w * h * 3 / 2, 0);
    let (ys, uvs) = o.split_at_mut(w * h);
    for (l, d) in img.chunks_exact(w * 4).zip(ys.chunks_exact_mut(w)) {
        for (p, y) in l.chunks_exact(4).zip(d.iter_mut()) {
            *y = ((p[2] as i32 * 47 + p[1] as i32 * 157 + p[0] as i32 * 16 + 128 + 4096) >> 8) as u8;
        }
    }
    for (par, d) in img.chunks_exact(w * 8).zip(uvs.chunks_exact_mut(w)) {
        let (a, b) = par.split_at(w * 4);
        for ((p, q), uv) in a.chunks_exact(8).zip(b.chunks_exact(8)).zip(d.chunks_exact_mut(2)) {
            let s = |c: usize| p[c] as i32 + p[c + 4] as i32 + q[c] as i32 + q[c + 4] as i32;
            let (bl, g, r) = (s(0), s(1), s(2));
            uv[0] = ((-26 * r - 86 * g + 112 * bl + 512 + (128 << 10)) >> 10) as u8;
            uv[1] = ((112 * r - 102 * g - 10 * bl + 512 + (128 << 10)) >> 10) as u8;
        }
    }
}

// ------------------------------------------------------------------ Media Foundation

enum Quadro<'a> { Gpu(&'a ID3D11Texture2D), Cpu(&'a [u8]) }

struct Mf {
    t: IMFTransform,
    ev: Option<IMFMediaEventGenerator>,
    api: Option<ICodecAPI>,
    _gerente: Option<IMFDXGIDeviceManager>,
    a: Alvo,
    nome: String,
    pede: u32,
    pronto: u32,
    n: i64,
    cab: Vec<u8>,
}

fn u32par(a: u32, b: u32) -> u64 { (a as u64) << 32 | b as u64 }

impl Mf {
    /// Tenta cada codificador de hardware. `gpu`: recebe texturas; senão, memória comum.
    fn novo(a: Alvo, gpu: Option<&Dda>) -> Res<Mf> {
        unsafe {
            let ent = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
            let sai = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
            let (mut p, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0u32);
            let fl = MFT_ENUM_FLAG(MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0);
            let mut feito = false;
            if let Some(d) = gpu {
                // Só codificadores da mesma placa que desenha o monitor virtual.
                let mut at = None;
                MFCreateAttributes(&mut at, 1)?;
                let at = at.unwrap();
                let b = std::slice::from_raw_parts(&d.luid as *const LUID as *const u8, 8);
                at.SetBlob(&MFT_ENUM_ADAPTER_LUID, b)?;
                feito = MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, fl, Some(&ent), Some(&sai), &at, &mut p, &mut n).is_ok() && n > 0;
            }
            if !feito { MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, fl, Some(&ent), Some(&sai), &mut p, &mut n)?; }
            let ativs: Vec<Option<IMFActivate>> = (0..n as usize).map(|i| std::ptr::read(p.add(i))).collect();
            if !p.is_null() { CoTaskMemFree(Some(p as _)); }
            let mut erro = String::from("nenhum codificador de hardware");
            for at in ativs.into_iter().flatten() {
                let mut b = [0u16; 128];
                let _ = at.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut b, None);
                let nome = de_largo(&b);
                match Self::configurar(&at, a, gpu, nome.clone()) {
                    Ok(m) => return Ok(m),
                    Err(e) => { erro = format!("{nome}: {e}"); log(format!("codificador {erro}")); let _ = at.ShutdownObject(); }
                }
            }
            Err(erro.into())
        }
    }

    unsafe fn configurar(at: &IMFActivate, a: Alvo, gpu: Option<&Dda>, nome: String) -> Res<Mf> {
        let t: IMFTransform = at.ActivateObject()?;
        let mut assinc = false;
        if let Ok(ats) = t.GetAttributes() {
            assinc = ats.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0;
            if assinc { ats.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?; }
            let _ = ats.SetUINT32(&MF_LOW_LATENCY, 1);
        }
        let mut ger = None;
        if let Some(d) = gpu {
            let mut tk = 0;
            MFCreateDXGIDeviceManager(&mut tk, &mut ger)?;
            let g = ger.as_ref().unwrap();
            g.ResetDevice(&d.dev, tk)?;
            t.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, g.as_raw() as usize)?;
        }
        let api: Option<ICodecAPI> = t.cast().ok();
        let por = |k: &windows::core::GUID, v: VARIANT| api.as_ref().map(|x| x.SetValue(k, &v).is_ok()).unwrap_or(false);
        por(&CODECAPI_AVLowLatencyMode, VARIANT::from(true));
        if !por(&CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_LowDelayVBR.0 as u32)) {
            if por(&CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32)) {
                por(&CODECAPI_AVEncCommonMaxBitRate, VARIANT::from(a.bitrate * 3 / 2));
            } else {
                por(&CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32));
            }
        }
        por(&CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(a.bitrate));
        por(&CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
        por(&CODECAPI_AVEncMPVGOPSize, VARIANT::from(a.fps * 20));

        let mut ultimo = None;
        // Sem quadros B nem reordenação, o aparelho mostra cada quadro assim que chega.
        for perfil in [Some(eAVEncH264VProfile_ConstrainedBase.0), Some(eAVEncH264VProfile_Base.0), Some(eAVEncH264VProfile_Main.0), None] {
            let o = MFCreateMediaType()?;
            o.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            o.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            o.SetUINT32(&MF_MT_AVG_BITRATE, a.bitrate)?;
            o.SetUINT64(&MF_MT_FRAME_SIZE, u32par(a.w, a.h))?;
            o.SetUINT64(&MF_MT_FRAME_RATE, u32par(a.fps, 1))?;
            o.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, u32par(1, 1))?;
            o.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            if let Some(p) = perfil { o.SetUINT32(&MF_MT_MPEG2_PROFILE, p as u32)?; }
            match t.SetOutputType(0, &o, 0) { Ok(()) => { ultimo = None; break; } Err(e) => ultimo = Some(e) }
        }
        if let Some(e) = ultimo { return Err(e.into()); }
        let i = MFCreateMediaType()?;
        i.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        i.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        i.SetUINT64(&MF_MT_FRAME_SIZE, u32par(a.w, a.h))?;
        i.SetUINT64(&MF_MT_FRAME_RATE, u32par(a.fps, 1))?;
        i.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, u32par(1, 1))?;
        i.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetInputType(0, &i, 0)?;
        let ev = if assinc { Some(t.cast()?) } else { None };
        t.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0).ok();
        t.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(Mf { t, ev, api, _gerente: ger, a, nome, pede: 0, pronto: 0, n: 0, cab: vec![] })
    }

    unsafe fn eventos(&mut self) -> Res<()> {
        let Some(g) = &self.ev else { return Ok(()) };
        loop {
            match g.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Ok(e) => match MF_EVENT_TYPE(e.GetType()? as i32) {
                    METransformNeedInput => self.pede += 1,
                    METransformHaveOutput => self.pronto += 1,
                    MEError => return Err(format!("codificador: {:?}", e.GetStatus()?).into()),
                    _ => {}
                },
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(()),
                Err(e) => return Err(e.into()),
            }
        }
    }

    unsafe fn retirar(&mut self, o: &mut Vec<Pacote>) -> Res<()> {
        self.eventos()?;
        while self.ev.is_none() || self.pronto > 0 {
            let info = self.t.GetOutputStreamInfo(0)?;
            let proprio = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 != 0;
            let mut b = MFT_OUTPUT_DATA_BUFFER::default();
            if !proprio {
                let s = MFCreateSample()?;
                s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(self.a.w * self.a.h * 2))?)?;
                b.pSample = ManuallyDrop::new(Some(s));
            }
            let mut st = 0;
            let r = self.t.ProcessOutput(0, std::slice::from_mut(&mut b), &mut st);
            let s = ManuallyDrop::take(&mut b.pSample);
            drop(ManuallyDrop::take(&mut b.pEvents));
            if self.pronto > 0 { self.pronto -= 1; }
            match r {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let ty = self.t.GetOutputAvailableType(0, 0)?;
                    self.t.SetOutputType(0, &ty, 0)?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            }
            let Some(s) = s else { continue };
            let buf = s.ConvertToContiguousBuffer()?;
            let (mut p, mut n) = (std::ptr::null_mut(), 0);
            buf.Lock(&mut p, None, Some(&mut n))?;
            let mut d = std::slice::from_raw_parts(p, n as usize).to_vec();
            buf.Unlock()?;
            if d.is_empty() { continue; }
            let chave = tem_nal(&d, 5);
            if chave && !tem_nal(&d, 7) {
                // Alguns codificadores entregam o cabeçalho só no tipo de mídia.
                if self.cab.is_empty() {
                    if let Ok(ty) = self.t.GetOutputCurrentType(0) {
                        if let Ok(t) = ty.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
                            let mut c = vec![0u8; t as usize];
                            if ty.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut c, None).is_ok() { self.cab = c; }
                        }
                    }
                }
                let mut j = self.cab.clone();
                j.append(&mut d);
                d = j;
            }
            o.push(Pacote { chave, dados: d });
        }
        Ok(())
    }

    fn codificar(&mut self, q: Quadro, chave: bool, o: &mut Vec<Pacote>) -> Res<()> {
        unsafe {
            let ini = Instant::now();
            self.retirar(o)?;
            while self.ev.is_some() && self.pede == 0 {
                if ini.elapsed() > Duration::from_millis(1500) { return Err("codificador não respondeu".into()); }
                std::thread::sleep(Duration::from_micros(500));
                self.retirar(o)?;
            }
            let buf = match q {
                Quadro::Gpu(t) => {
                    let b = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, t, 0, false)?;
                    if let Ok(b2) = b.cast::<IMF2DBuffer>() { let _ = b2.GetContiguousLength().and_then(|n| b.SetCurrentLength(n)); }
                    b
                }
                Quadro::Cpu(d) => {
                    let b = MFCreateMemoryBuffer(d.len() as u32)?;
                    let mut p = std::ptr::null_mut();
                    b.Lock(&mut p, None, None)?;
                    std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
                    b.Unlock()?;
                    b.SetCurrentLength(d.len() as u32)?;
                    b
                }
            };
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            let dur = 10_000_000 / self.a.fps as i64;
            s.SetSampleTime(self.n * dur)?;
            s.SetSampleDuration(dur)?;
            self.n += 1;
            if chave { if let Some(a) = &self.api { let _ = a.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32)); } }
            self.t.ProcessInput(0, &s, 0)?;
            if self.pede > 0 { self.pede -= 1; }
            // Normalmente sai em poucos milissegundos; se atrasar, é colhido na próxima volta.
            let ini = Instant::now();
            let antes = o.len();
            loop {
                self.retirar(o)?;
                if o.len() > antes || self.ev.is_none() || ini.elapsed() > Duration::from_millis(25) { return Ok(()); }
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    }
}
impl Drop for Mf {
    fn drop(&mut self) {
        unsafe {
            let _ = self.t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.t.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.t.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0);
            if let Ok(s) = self.t.cast::<IMFShutdown>() { let _ = s.Shutdown(); }
        }
    }
}

// ------------------------------------------------------------------ OpenH264

struct Soft { e: openh264::encoder::Encoder, planos: Vec<u8>, w: usize, h: usize }
impl Soft {
    fn novo(a: Alvo) -> Res<Soft> {
        use openh264::encoder::*;
        let c = EncoderConfig::new()
            .bitrate(BitRate::from_bps(a.bitrate))
            .max_frame_rate(FrameRate::from_hz(a.fps as f32))
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .skip_frames(false);
        Ok(Soft { e: Encoder::with_api_config(openh264::OpenH264API::from_source(), c)?, planos: vec![], w: a.w as usize, h: a.h as usize })
    }
    fn codificar(&mut self, nv12: &[u8], chave: bool, o: &mut Vec<Pacote>) -> Res<()> {
        let (w, h) = (self.w, self.h);
        let (y, uv) = nv12.split_at(w * h);
        self.planos.resize(w * h / 2, 0);
        let (u, v) = self.planos.split_at_mut(w * h / 4);
        for ((p, a), b) in uv.chunks_exact(2).zip(u.iter_mut()).zip(v.iter_mut()) { *a = p[0]; *b = p[1]; }
        if chave { self.e.force_intra_frame(); }
        let s = openh264::formats::YUVSlices::new((y, u, v), (w, h), (w, w / 2, w / 2));
        let d = self.e.encode(&s)?.to_vec();
        if !d.is_empty() { o.push(Pacote { chave: tem_nal(&d, 5), dados: d }); }
        Ok(())
    }
}

// ------------------------------------------------------------------ escolha

enum Motor { Gpu(ConversorGpu, Mf), Cpu(Mf), Soft(Soft) }

pub struct Codificador {
    motor: Motor,
    nivel: u8,
    pub alvo: Alvo,
    pub nome: String,
    bgra: Vec<u8>,
    nv12: Vec<u8>,
    tmp: Vec<u8>,
    sem_saida: u32,
}

impl Codificador {
    /// `nivel` mínimo: 0 = GPU inteira, 1 = placa codifica a partir da memória, 2 = processador.
    pub fn novo(f: &Fonte, nivel: u8, pedido: Alvo) -> Res<Codificador> {
        let mk = |motor, nivel, alvo, nome: String| Codificador { motor, nivel, alvo, nome, bgra: vec![], nv12: vec![], tmp: vec![], sem_saida: 0 };
        if nivel == 0 {
            if let Fonte::Dda(d) = f {
                match ConversorGpu::novo(d, pedido).and_then(|c| Ok((c, Mf::novo(pedido, Some(d))?))) {
                    Ok((c, m)) => { let n = m.nome.clone(); return Ok(mk(Motor::Gpu(c, m), 0, pedido, n)); }
                    Err(e) => log(format!("codificação direto na GPU indisponível: {e}")),
                }
            }
        }
        if nivel <= 1 {
            match Mf::novo(pedido, None) {
                Ok(m) => { let n = m.nome.clone(); return Ok(mk(Motor::Cpu(m), 1, pedido, n)); }
                Err(e) => log(format!("codificador de hardware indisponível: {e}")),
            }
        }
        // Pelo processador, limita a 1080p e 30 quadros por segundo.
        let (w, h) = caber(pedido.w, pedido.h, 1920, 1920, 1920 * 1200);
        let a = Alvo { w, h, fps: pedido.fps.min(30), bitrate: pedido.bitrate.min(16_000_000) };
        Ok(mk(Motor::Soft(Soft::novo(a)?), 2, a, "OpenH264 (processador)".into()))
    }

    pub fn nivel(&self) -> u8 { self.nivel }

    pub fn codificar(&mut self, f: &mut Fonte, chave: bool, o: &mut Vec<Pacote>) -> Res<()> {
        let (sw, sh) = f.tamanho();
        let (w, h) = (self.alvo.w as usize, self.alvo.h as usize);
        if let Motor::Gpu(c, m) = &mut self.motor {
            let t = c.converter()?;
            m.codificar(Quadro::Gpu(&t), chave, o)?;
        } else {
            let img: &[u8] = match f { Fonte::Dda(d) => { d.ler(&mut self.bgra)?; &self.bgra } Fonte::Gdi(g) => &g.atual };
            if img.is_empty() { return Ok(()); }
            bgra_para_nv12(img, sw as usize, sh as usize, w, h, &mut self.nv12, &mut self.tmp);
            match &mut self.motor {
                Motor::Cpu(m) => m.codificar(Quadro::Cpu(&self.nv12), chave, o)?,
                Motor::Soft(s) => s.codificar(&self.nv12, chave, o)?,
                Motor::Gpu(..) => {}
            }
        }
        // Codificador que aceita quadros e nunca devolve nada é tratado como defeito.
        if o.is_empty() { self.sem_saida += 1; } else { self.sem_saida = 0; }
        if self.sem_saida > 30 { return Err("codificador não produz imagem".into()); }
        Ok(())
    }
}

pub fn iniciar_mf() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_LITE) { log(format!("Media Foundation: {e}")); }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn cabe() {
        assert_eq!(caber(1920, 1200, 1920, 1920, 1920 * 1200), (1920, 1200));
        assert_eq!(caber(3840, 2160, 1920, 1920, 3840 * 2160), (1920, 1080));
        assert_eq!(caber(1920, 1080, 1920, 1088, 1920 * 1088), (1920, 1080));
        // Galaxy Tab A7: 2000x1200 num decodificador de 8160 blocos
        for (a, b) in [(2000, 1200), (1200, 2000), (1500, 900), (1920, 1200)] {
            let (w, h) = caber(a, b, 1920, 1920, 1920 * 1088);
            assert!(w.div_ceil(16) * h.div_ceil(16) <= 8160 && w % 2 == 0 && h % 2 == 0, "{w}x{h}");
            assert!((w as f64 / h as f64 / (a as f64 / b as f64) - 1.0).abs() < 0.003, "{w}x{h}");
            assert!(caber(a, b, 1920, 1088, 1920 * 1088).0.min(caber(a, b, 1920, 1088, 1920 * 1088).1) <= 1088);
        }
    }
    #[test]
    fn cores() {
        let (mut o, mut t) = (vec![], vec![]);
        for (bgr, yuv) in [([255u8, 255, 255], [235i32, 128, 128]), ([0, 0, 0], [16, 128, 128]), ([0, 0, 255], [63, 102, 240]), ([255, 0, 0], [32, 240, 118])] {
            let img: Vec<u8> = (0..16 * 16).flat_map(|_| [bgr[0], bgr[1], bgr[2], 0]).collect();
            for (w, h) in [(16, 16), (8, 8)] {
                bgra_para_nv12(&img, 16, 16, w, h, &mut o, &mut t);
                let g = [o[0] as i32, o[w * h] as i32, o[w * h + 1] as i32];
                assert!((0..3).all(|i| (g[i] - yuv[i]).abs() <= 2), "{bgr:?}: {g:?}");
            }
        }
    }
}
