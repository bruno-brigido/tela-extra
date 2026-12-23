//! Toque do aparelho -> toque nativo do Windows (até 10 dedos).
use crate::comum::log;
use crate::monitor::Modo;
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::Pointer::*;
use windows::Win32::UI::WindowsAndMessaging::*;

enum Msg { Quadro(u32, Vec<(u8, u8, i32, i32)>), Soltar(u32) }

fn fila() -> &'static Mutex<Sender<Msg>> {
    static F: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
    F.get_or_init(|| {
        let (s, r) = channel();
        std::thread::spawn(move || {
            unsafe { if let Err(e) = InitializeTouchInjection(10, TOUCH_FEEDBACK_DEFAULT) { log(format!("toque indisponível: {e}")); } }
            // (sessão, dedo) -> (contato, x, y)
            let mut ativos: BTreeMap<(u32, u8), (u32, i32, i32)> = BTreeMap::new();
            loop {
                match r.recv_timeout(Duration::from_millis(if ativos.is_empty() { 3_600_000 } else { 30 })) {
                    Ok(Msg::Quadro(s, dedos)) => {
                        for (id, ac, x, y) in dedos {
                            let k = (s, id);
                            match ac {
                                0 => {
                                    if ativos.contains_key(&k) { continue; }
                                    let Some(n) = (0..10).find(|n| !ativos.values().any(|v| v.0 == *n)) else { continue };
                                    ativos.insert(k, (n, x, y));
                                    injetar(&mut ativos, Some((k, POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)));
                                }
                                1 => if let Some(v) = ativos.get_mut(&k) { v.1 = x; v.2 = y; },
                                _ => {
                                    let Some(v) = ativos.get_mut(&k) else { continue };
                                    // O Windows exige que o dedo suba onde estava na última atualização.
                                    if ac == 2 && (v.1, v.2) != (x, y) { v.1 = x; v.2 = y; injetar(&mut ativos, None); }
                                    injetar(&mut ativos, Some((k, if ac == 3 { POINTER_FLAG_UP | POINTER_FLAG_CANCELED } else { POINTER_FLAG_UP })));
                                    ativos.remove(&k);
                                }
                            }
                        }
                        if !ativos.is_empty() { injetar(&mut ativos, None); }
                    }
                    Ok(Msg::Soltar(s)) => {
                        let ks: Vec<_> = ativos.keys().filter(|k| k.0 == s).copied().collect();
                        for k in ks { injetar(&mut ativos, Some((k, POINTER_FLAG_UP | POINTER_FLAG_CANCELED))); ativos.remove(&k); }
                    }
                    // Dedo parado precisa ser reenviado, senão o Windows solta sozinho (e o toque longo não funciona).
                    Err(RecvTimeoutError::Timeout) => if !ativos.is_empty() { injetar(&mut ativos, None) },
                    Err(_) => return,
                }
            }
        });
        Mutex::new(s)
    })
}

fn injetar(a: &mut BTreeMap<(u32, u8), (u32, i32, i32)>, especial: Option<((u32, u8), POINTER_FLAGS)>) {
    let v: Vec<POINTER_TOUCH_INFO> = a.iter().map(|(k, (n, x, y))| {
        let fl = match especial { Some((e, f)) if e == *k => f, _ => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT };
        let mut p = POINTER_TOUCH_INFO::default();
        p.pointerInfo.pointerType = PT_TOUCH;
        p.pointerInfo.pointerId = *n;
        p.pointerInfo.pointerFlags = fl;
        p.pointerInfo.ptPixelLocation = POINT { x: *x, y: *y };
        p.touchMask = TOUCH_MASK_CONTACTAREA | TOUCH_MASK_PRESSURE;
        p.rcContact = RECT { left: x - 2, top: y - 2, right: x + 2, bottom: y + 2 };
        p.pressure = 512;
        p
    }).collect();
    if unsafe { InjectTouchInput(&v) }.is_err() && especial.is_none() { a.clear(); }
}

pub fn decodificar(m: Modo, d: &[u8]) -> Vec<(u8, u8, i32, i32)> {
    let n = d.first().copied().unwrap_or(0) as usize;
    d.get(1..).unwrap_or(&[]).chunks_exact(6).take(n.min(10)).map(|p| {
        let e = |h: u8, l: u8, t: u32| (u16::from_be_bytes([h, l]) as i64 * (t as i64 - 1) / 65535) as i32;
        (p[0], p[1], m.x + e(p[2], p[3], m.w), m.y + e(p[4], p[5], m.h))
    }).collect()
}

pub fn receber(sessao: u32, m: Modo, d: &[u8]) { let _ = crate::comum::trava(fila()).send(Msg::Quadro(sessao, decodificar(m, d))); }
pub fn soltar(sessao: u32) { let _ = crate::comum::trava(fila()).send(Msg::Soltar(sessao)); }

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn coordenadas() {
        let m = Modo { x: 1920, y: -100, w: 1200, h: 1920, hz: 60, girado: false };
        assert_eq!(decodificar(m, &[1, 3, 0, 0, 0, 0xff, 0xff]), [(3, 0, 1920, 1819)]);
        assert!(decodificar(m, &[]).is_empty());
        assert!(decodificar(m, &[5, 1]).is_empty());
    }
}
